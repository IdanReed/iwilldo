//! Review S1 #1, measured: an unauthenticated body of the largest accepted
//! size costs about its own size, never a JSON tree. The reviewer's scratch
//! test showed 16 MiB of `[0,0,…]` costing ~270 MiB per request (8 in
//! parallel: over 1 GiB). This file holds one test: it reads the whole
//! process's peak RSS (Linux `VmHWM`), so nothing else may run beside it.

mod common;

use std::time::Duration;

use common::*;
use reqwest::StatusCode;

/// `config::MAX_MCP_REST_BODY_BYTES` (`security.rs` checks the limit).
const MAX_MCP_REST_BODY_BYTES: usize = 1024 * 1024;

fn vm(field: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status
        .lines()
        .find(|l| l.starts_with(field))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
        .unwrap()
}

/// Resets `VmHWM` to the current RSS (Linux ≥ 4.0).
fn reset_peak() {
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
}

/// `[0,0,0,…]` of `bytes` bytes: one tree node per two bytes.
fn zeros(bytes: usize) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes);
    body.push(b'[');
    while body.len() + 3 < bytes {
        body.extend_from_slice(b"0,");
    }
    body.extend_from_slice(b"0]");
    body
}

/// The control: a JSON string of `bytes` bytes, one allocation.
fn one_string(bytes: usize) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes);
    body.push(b'"');
    body.resize(bytes - 1, b'a');
    body.push(b'"');
    body
}

/// (status, peak RSS growth in KiB) of `bodies` posted in parallel without
/// a token.
async fn peak_for(env: &Env, path: &str, bodies: Vec<Vec<u8>>) -> (Vec<StatusCode>, u64) {
    tokio::time::sleep(Duration::from_millis(200)).await;
    reset_peak();
    let before = vm("VmRSS:");
    let mut sent = Vec::new();
    for body in bodies {
        let req = env
            .http
            .post(env.url(path))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body);
        sent.push(tokio::spawn(async move {
            let resp = req.send().await.unwrap();
            let status = resp.status();
            let _ = resp.bytes().await;
            status
        }));
    }
    let mut statuses = Vec::new();
    for s in sent {
        statuses.push(s.await.unwrap());
    }
    (statuses, vm("VmHWM:").saturating_sub(before))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unauthenticated_body_is_never_built_into_a_tree() {
    let env = env().await;
    let size = MAX_MCP_REST_BODY_BYTES - 64;
    let space = "0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b";
    let task = "0192a3b4-5c6d-7e8f-9a0b-1c2d3e4f5a6c";
    let rest = format!("/api/v1/spaces/{space}/tasks/{task}/move");
    // A first request warms the server up (threads, buffers).
    peak_for(&env, "/api/mcp", vec![one_string(size)]).await;

    let (status, control) = peak_for(&env, "/api/mcp", vec![one_string(size)]).await;
    assert_eq!(status, [StatusCode::UNAUTHORIZED]);
    eprintln!("control (one string, no token): {control} KiB");

    let (status, mcp) = peak_for(&env, "/api/mcp", vec![zeros(size)]).await;
    assert_eq!(status, [StatusCode::UNAUTHORIZED]);
    eprintln!("/api/mcp, [0,0,…], no token: {mcp} KiB");

    // REST validates before its 401: the body's shape is read, not built.
    let (status, rest_array) = peak_for(&env, &rest, vec![zeros(size)]).await;
    assert_eq!(status, [StatusCode::BAD_REQUEST]);
    let mut nested =
        b"{\"projectSectionId\":\"s\",\"placement\":{\"kind\":\"last\",\"x\":".to_vec();
    nested.extend(zeros(size - nested.len() - 2));
    nested.extend_from_slice(b"}}");
    let (status, rest_nested) = peak_for(&env, &rest, vec![nested]).await;
    assert_eq!(status, [StatusCode::BAD_REQUEST]);
    eprintln!("REST move, no token: {rest_array} KiB ([0,0,…]), {rest_nested} KiB (nested)");

    // A tree of the body would be 16 times its size (a 32-byte node per
    // two bytes) and more while its vector grows: allow a quarter of that.
    let bound = control + 4 * 1024;
    assert!(mcp <= bound, "/api/mcp: {mcp} KiB vs control {control} KiB");
    assert!(
        rest_array <= bound,
        "REST: {rest_array} KiB vs control {control} KiB"
    );
    assert!(
        rest_nested <= bound,
        "REST: {rest_nested} KiB vs control {control} KiB"
    );

    // Eight at once, as the reviewer sent them.
    let (status, parallel) = peak_for(&env, "/api/mcp", vec![zeros(size); 8]).await;
    assert_eq!(status, [StatusCode::UNAUTHORIZED; 8]);
    eprintln!("8 × /api/mcp in parallel: {parallel} KiB");
    assert!(
        parallel <= 8 * control + 8 * 1024,
        "{parallel} KiB vs control {control} KiB"
    );
}
