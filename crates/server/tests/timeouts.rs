//! Review S1 #3: header, body and idle timeouts (`src/serve.rs`). The
//! reviewer's scratch tests held 200 half-sent request heads, and a body
//! stalled after one byte, for 40 s: all were still open. Here the timeouts
//! are short (header 1 s, body 1 s, idle 2 s) and every such connection is
//! closed; an event stream outlives them all.

mod common;

use std::time::{Duration, Instant};

use common::*;
use iwilldo_dev_oidc::Alg;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn short() -> Env {
    env_with(Alg::RS256, |c| {
        c.limits.header_timeout = Duration::from_secs(1);
        c.limits.body_timeout = Duration::from_secs(1);
        c.limits.idle_timeout = Duration::from_secs(2);
        c.sse_keepalive = Duration::from_secs(60);
    })
    .await
}

/// Everything the server sends until it closes the connection, and how long
/// that took; `None` if it is still open after `within`.
async fn until_closed(s: &mut TcpStream, within: Duration) -> Option<(String, Duration)> {
    let started = Instant::now();
    let mut buf = Vec::new();
    match tokio::time::timeout(within, s.read_to_end(&mut buf)).await {
        Ok(_) => Some((
            String::from_utf8_lossy(&buf).into_owned(),
            started.elapsed(),
        )),
        Err(_) => None,
    }
}

async fn connect(env: &Env) -> TcpStream {
    TcpStream::connect(env.server.addr).await.unwrap()
}

/// The reviewer's 200 connections that each sent half a request head:
/// closed at the header timeout, not served.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn half_sent_heads_are_closed_at_the_header_timeout() {
    let env = short().await;
    let mut conns = Vec::new();
    for _ in 0..200 {
        let mut s = connect(&env).await;
        s.write_all(b"GET /api/health HTTP/1.1\r\nHost: x\r\n")
            .await
            .unwrap();
        conns.push(s);
    }
    let mut closed = 0;
    for s in &mut conns {
        let (answer, _) = until_closed(s, Duration::from_secs(6))
            .await
            .expect("closed within the timeouts");
        assert!(!answer.contains("200 OK"), "{answer}");
        closed += 1;
    }
    assert_eq!(closed, 200);
    // The server still serves.
    let resp = env.http.get(env.url("/api/health")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
}

/// The header timeout runs from a request's first byte: a slow head is cut
/// at 1 s even though the idle timeout (2 s) has not passed.
#[tokio::test]
async fn a_slow_head_is_cut_from_its_first_byte() {
    let env = short().await;
    let mut s = connect(&env).await;
    s.write_all(b"GET /api/he").await.unwrap();
    let (_, took) = until_closed(&mut s, Duration::from_secs(5))
        .await
        .expect("closed");
    assert!(
        took >= Duration::from_millis(900) && took < Duration::from_millis(1900),
        "{took:?}"
    );
}

/// A connection that sends nothing is closed at the idle timeout, not the
/// (shorter) header one; so is a kept-alive one after its response.
#[tokio::test]
async fn idle_connections_are_closed_at_the_idle_timeout() {
    let env = short().await;
    let mut silent = connect(&env).await;
    let (answer, took) = until_closed(&mut silent, Duration::from_secs(6))
        .await
        .expect("closed");
    assert_eq!(answer, "", "nothing was asked");
    assert!(
        took >= Duration::from_millis(1900) && took < Duration::from_millis(3500),
        "{took:?}"
    );

    let mut kept = connect(&env).await;
    kept.write_all(b"GET /api/health HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let first = read_until(&mut kept, r#"{"ok":true}"#).await;
    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    // A second request within the idle timeout is served on it.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    kept.write_all(b"GET /api/health HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let (answer, took) = until_closed(&mut kept, Duration::from_secs(6))
        .await
        .expect("closed after the second response");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(took >= Duration::from_millis(1900), "{took:?}");
}

/// Reads until `needle` has arrived.
async fn read_until(s: &mut TcpStream, needle: &str) -> String {
    let mut buf = Vec::new();
    while !String::from_utf8_lossy(&buf).contains(needle) {
        let mut chunk = [0u8; 1024];
        let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut chunk))
            .await
            .unwrap()
            .unwrap();
        assert!(n > 0, "closed early: {}", String::from_utf8_lossy(&buf));
        buf.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// The reviewer's stalled body (one byte of an unauthenticated MCP post):
/// 408 at the body timeout, and the connection closes.
#[tokio::test]
async fn a_stalled_body_gets_408() {
    let env = short().await;
    let body = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    for path in ["/api/mcp", "/api/v1/sync", "/api/v1/agents"] {
        let mut s = connect(&env).await;
        s.write_all(
            format!(
                "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        s.write_all(&body[..1]).await.unwrap();
        let (answer, took) = until_closed(&mut s, Duration::from_secs(5))
            .await
            .expect("closed");
        let path_and = format!("{path}: {answer}");
        if path == "/api/mcp" {
            // MCP reads its body before it authenticates.
            assert!(answer.starts_with("HTTP/1.1 408"), "{path_and}");
            assert!(answer.contains("request_timeout"), "{path_and}");
            assert!(took < Duration::from_millis(2500), "{took:?}");
        } else {
            // User-only routes refuse the missing bearer before the body.
            assert!(answer.starts_with("HTTP/1.1 401"), "{path_and}");
        }
    }
    // An authenticated stalled body too.
    let alice = env.user("alice").await;
    let mut s = connect(&env).await;
    s.write_all(
        format!(
            "POST /api/v1/sync HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{{",
            alice.token
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let (answer, _) = until_closed(&mut s, Duration::from_secs(5))
        .await
        .expect("closed");
    assert!(answer.starts_with("HTTP/1.1 408"), "{answer}");
}

/// A body that arrives in time is unaffected, however slowly within it.
#[tokio::test]
async fn a_slow_body_within_the_timeout_is_served() {
    let env = short().await;
    let alice = env.user("alice").await;
    let body = br#"{"name":"Home"}"#;
    let mut s = connect(&env).await;
    s.write_all(
        format!(
            "POST /api/v1/spaces HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            alice.token,
            body.len()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    for chunk in body.chunks(5) {
        tokio::time::sleep(Duration::from_millis(200)).await;
        s.write_all(chunk).await.unwrap();
    }
    let (answer, _) = until_closed(&mut s, Duration::from_secs(5))
        .await
        .expect("answered");
    assert!(answer.starts_with("HTTP/1.1 201"), "{answer}");
}

/// An event stream is a request in flight: it outlives the idle and body
/// timeouts (here with no keep-alive comment for a minute) and still
/// delivers hints.
#[tokio::test]
async fn event_streams_outlive_the_timeouts() {
    let env = short().await;
    let alice = env.user("alice").await;
    let space = env.create_space(&alice, "Home").await.id;
    let mut events = Events::open(&env, &alice.token).await;
    events
        .until(Duration::from_secs(2), |h| h.space == space)
        .await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    add_task(&env, &alice.caller(), space, "later").await;
    events
        .until(Duration::from_secs(2), |h| h.space == space)
        .await;
}
