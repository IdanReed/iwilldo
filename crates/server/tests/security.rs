//! Regression tests for the M4 server security review (S1,
//! `docs/reviews/m4-security.md`): each reviewer scenario, inverted, so it
//! now passes only while the fix holds. The memory bound of finding #1 is in
//! `memory.rs` (it measures the whole process), the timeouts of #3 in
//! `timeouts.rs` and the limits of #4 in `limits.rs`.

mod common;

use std::process::Command;

use common::*;
use iwilldo_dev_oidc::Alg;
use reqwest::StatusCode;
use serde_json::{Value, json};

// ─────────── #1: bodies are checked, not parsed, before auth ───────────

async fn raw_post(
    env: &Env,
    path: &str,
    token: Option<&str>,
    body: impl Into<reqwest::Body>,
) -> (StatusCode, String) {
    let mut req = env
        .http
        .post(env.url(path))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body);
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.unwrap();
    (resp.status(), resp.text().await.unwrap())
}

const INVALID_JSON: &str = r#"{"statusCode":400,"code":"FST_ERR_CTP_INVALID_JSON_BODY","error":"Bad Request","message":"Body is not valid JSON but content-type is set to 'application/json'"}"#;

/// Before authentication the body is only checked, yet every answer is the
/// fork's: bad JSON is 400 before the 401, MCP answers a valid body without
/// a token 401, and REST still validates it first (400) and only then
/// answers 401.
#[tokio::test]
async fn bodies_are_checked_before_auth_and_parsed_after() {
    let env = env().await;
    let alice = env.user("alice").await;
    let (_, agent) = env
        .post(&alice.token, "/api/v1/agents", json!({ "name": "Claude" }))
        .await;
    let agent = agent["token"].as_str().unwrap().to_owned();
    let space = env.create_space(&alice, "Home").await.id;
    let task = add_task(&env, &alice.caller(), space, "a task").await;

    assert_eq!(
        raw_post(&env, "/api/mcp", None, "{oops").await,
        (StatusCode::BAD_REQUEST, INVALID_JSON.into())
    );
    assert_eq!(
        raw_post(&env, "/api/mcp", None, "[0,0,0]").await.0,
        StatusCode::UNAUTHORIZED
    );
    // Valid syntax that doesn't parse (invalid UTF-8 in a string): an
    // authenticated caller still gets the body parser's 400, as before.
    let bad_utf8 =
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{\"x\":\"\xff\"}}".to_vec();
    assert_eq!(
        raw_post(&env, "/api/mcp", Some(&agent), bad_utf8.clone()).await,
        (StatusCode::BAD_REQUEST, INVALID_JSON.into())
    );
    let (status, ping) = raw_post(
        &env,
        "/api/mcp",
        Some(&agent),
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ping}");

    let path = format!("/api/v1/spaces/{space}/tasks/{task}/move");
    let invalid = json!({"projectSectionId": "", "placement": {"kind": "middle"}, "extra": [0, 0, {"a": [1]}]});
    let validation = json!({"code": "BAD_REQUEST", "message": "body/projectSectionId Too small: expected string to have >=1 characters, body/placement/kind Invalid discriminator value. Expected 'first' | 'last' | 'before' | 'after', body/ Unrecognized key: \"extra\""}).to_string();
    for token in [None, Some(agent.as_str())] {
        assert_eq!(
            raw_post(&env, &path, token, invalid.to_string()).await,
            (StatusCode::BAD_REQUEST, validation.clone()),
            "{token:?}"
        );
        let (status, body) = raw_post(&env, &path, token, "{oops").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            serde_json::from_str::<Value>(INVALID_JSON).unwrap()
        );
    }
    let section = *env.server_data(space).sections.keys().next().unwrap();
    let valid = json!({"projectSectionId": section.to_string(), "placement": {"kind": "last"}});
    assert_eq!(
        raw_post(&env, &path, None, valid.to_string()).await,
        (
            StatusCode::UNAUTHORIZED,
            r#"{"code":"UNAUTHORIZED","message":"A valid bearer token is required"}"#.into()
        )
    );
    assert_eq!(
        raw_post(&env, &path, Some(&agent), valid.to_string())
            .await
            .0,
        StatusCode::OK
    );
}

/// `/api/mcp` and the REST subset take at most 1 MiB (with the fork's 413
/// bodies); sync, which authenticates first, keeps its 16 MiB.
#[tokio::test]
async fn mcp_and_rest_bodies_are_limited_to_a_mebibyte() {
    let env = env().await;
    let alice = env.user("alice").await;
    let space = env.create_space(&alice, "Home").await.id;
    let limit = iwilldo_server::config::MAX_MCP_REST_BODY_BYTES;
    let string = |len: usize| format!("\"{}\"", "a".repeat(len - 2));
    assert_eq!(
        raw_post(&env, "/api/mcp", None, string(limit + 1)).await,
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            r#"{"statusCode":413,"code":"FST_ERR_CTP_BODY_TOO_LARGE","error":"Payload Too Large","message":"Request body is too large"}"#.into()
        )
    );
    assert_eq!(
        raw_post(&env, "/api/mcp", None, string(limit)).await.0,
        StatusCode::UNAUTHORIZED
    );
    let path = format!("/api/v1/spaces/{space}/tasks/{space}/schedule");
    assert_eq!(
        raw_post(&env, &path, Some(&alice.token), string(limit + 1)).await,
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            r#"{"code":"BAD_REQUEST","message":"Request body is too large"}"#.into()
        )
    );
    let big_sync = format!(
        r#"{{"api_version":1,"node":1,"spaces":[],"padding":{}}}"#,
        string(2 * limit)
    );
    let (status, body) = raw_post(&env, "/api/v1/sync", Some(&alice.token), big_sync).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

// ───────────────────── #7: the 503 names nothing ─────────────────────

/// The JWKS can't be fetched (nothing listens at the configured, internal
/// URL): the 503 says only that the identity provider is unavailable; the
/// URL and the fetch error go to the log.
#[tokio::test]
async fn the_503_names_neither_the_jwks_url_nor_the_error() {
    let env = env_with(Alg::RS256, |c| {
        c.oidc.jwks_url = Some("http://127.0.0.1:9/internal/jwks/".into());
    })
    .await;
    let token = env.token("alice");
    let (status, body) = env.get(&token, "/api/v1/me").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body,
        json!({"code": "auth_unavailable", "message": "identity provider unavailable"})
    );

    // MCP passes the same text on as its JSON-RPC error.
    let resp = env
        .http
        .post(env.url("/api/mcp"))
        .bearer_auth(&token)
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = resp.text().await.unwrap();
    assert_eq!(
        text,
        r#"{"jsonrpc":"2.0","error":{"code":-32603,"message":"identity provider unavailable"},"id":null}"#
    );
}

// ─────────────── #8: names without control characters ───────────────

const ESCAPES: &str = "Claude\u{1b}]0;owned\u{7}\u{1b}[2J";

/// Every user-visible name the management API takes refuses control
/// characters and line breaks with 400; nothing is stored.
#[tokio::test]
async fn names_with_control_characters_are_refused() {
    let env = env().await;
    let alice = env.user("alice").await;
    let space = env.create_space(&alice, "Home").await.id;
    for bad in [
        ESCAPES,
        "Al\u{1b}[31mice",
        "two\nlines",
        "tab\there",
        "nul\0",
        "c1\u{9b}2J",
    ] {
        let cases: [(&str, reqwest::Method, String, Value); 5] = [
            (
                "agent",
                reqwest::Method::POST,
                "/api/v1/agents".into(),
                json!({ "name": bad }),
            ),
            (
                "profile",
                reqwest::Method::PUT,
                "/api/v1/me/profile".into(),
                json!({ "name": bad }),
            ),
            (
                "new space",
                reqwest::Method::POST,
                "/api/v1/spaces".into(),
                json!({ "name": bad }),
            ),
            (
                "space rename",
                reqwest::Method::PATCH,
                format!("/api/v1/spaces/{space}"),
                json!({ "name": bad }),
            ),
            (
                "invite",
                reqwest::Method::POST,
                format!("/api/v1/spaces/{space}/invites"),
                json!({ "username": bad }),
            ),
        ];
        for (what, method, path, body) in cases {
            let (status, answer) = env
                .request(method, Some(&alice.token), &path, Some(body))
                .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{what} {bad:?}: {answer}");
            assert_eq!(answer["code"], "bad_request", "{what}");
        }
    }
    // Nothing of it was stored.
    let (_, agents) = env.get(&alice.token, "/api/v1/agents").await;
    assert_eq!(agents, json!([]));
    let me: iwilldo_sync::api::Me = env.get_ok(&alice.token, "/api/v1/me").await;
    assert_eq!(me.profile.name, "alice");
    let spaces = env.state().store().spaces_of(alice.id).unwrap();
    assert_eq!(spaces.len(), 1);
    assert_eq!(spaces[0].name, "Home");
    assert!(env.state().store().invites(space).unwrap().is_empty());
    // Other scripts and spaces inside a name are fine.
    let (status, _) = env
        .put(
            &alice.token,
            "/api/v1/me/profile",
            json!({ "name": "Ålice  עליס 🌱" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

/// `iwilldo-server agent list` escapes what the database holds (a name
/// stored before this fix, or written by hand), so it can't retitle or clear
/// the admin's terminal or fake a row; `agent create` refuses such a name.
#[test]
fn the_cli_escapes_what_it_prints() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("iwilldo.db");
    let mut store = iwilldo_store::ServerStore::open(&db).unwrap();
    let user = store
        .upsert_user("sub-alice", "alice", "alice@example.com", true)
        .unwrap();
    let name = format!("{ESCAPES}\nfake\trow");
    store
        .create_agent(user.id, &name, iwilldo_server::auth::token_hash("t"), 1)
        .unwrap();
    drop(store);

    let out = iwilldo_server::cli::agent_list(dir.path(), "alice").unwrap();
    assert!(!out.contains('\u{1b}') && !out.contains('\u{7}'), "{out:?}");
    assert_eq!(out.lines().count(), 1, "{out:?}");
    assert!(
        out.contains(r"Claude\u{1b}]0;owned\u{7}\u{1b}[2J\nfake\trow"),
        "{out:?}"
    );

    let bin = env!("CARGO_BIN_EXE_iwilldo-server");
    let run = |args: &[&str]| {
        Command::new(bin)
            .args(args)
            .env("IWILLDO_DATA_DIR", dir.path())
            .output()
            .unwrap()
    };
    let listed = run(&["agent", "list", "--user", "alice"]);
    assert!(listed.status.success());
    assert!(!listed.stdout.contains(&0x1b), "{listed:?}");
    let created = run(&["agent", "create", "--user", "alice", ESCAPES]);
    assert_eq!(created.status.code(), Some(2), "{created:?}");
    assert!(!created.stderr.contains(&0x1b));
    // An unknown user named with escapes is echoed escaped.
    let unknown = run(&["agent", "list", "--user", "\u{1b}[2J"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(!unknown.stderr.contains(&0x1b), "{unknown:?}");
}

// ──────────────────── #6: owner-only data at rest ────────────────────

fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Everything under `dir`.
fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        out.push(path.clone());
        if path.is_dir() {
            out.extend(walk(&path));
        }
    }
    out
}

/// The reviewer's scenario: after a write, `iwilldo.db`, `-wal` and `-shm`
/// were 644. They are 600, and a data directory the server creates is 700.
#[tokio::test]
async fn the_database_is_owner_only() {
    let env = env().await;
    let alice = env.user("alice").await;
    env.create_space(&alice, "Home").await;
    let dir = env.data_dir();
    for name in ["iwilldo.db", "iwilldo.db-wal", "iwilldo.db-shm"] {
        assert_eq!(mode(&dir.join(name)), 0o600, "{name}");
    }
    let fresh = dir.join("new/data");
    iwilldo_server::prepare_data_dir(&fresh).unwrap();
    assert_eq!(mode(&fresh), 0o700);
    assert_eq!(mode(&dir.join("new")), 0o700);
}

/// The reviewer's scenario: `import-wbd` of `fixtures/wbd/m1-shared` wrote
/// all 16 archive files world-readable. Every archive file is 600, every
/// directory 700, and so are the data directory and database it creates.
#[test]
fn the_legacy_archive_is_owner_only() {
    let dir = tempfile::tempdir().unwrap();
    let dump =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/wbd/m1-shared");
    let archive = dir.path().join("archive");
    let data = dir.path().join("data");
    iwilldo_server::cli::import_wbd(&data, &dump, &archive, chrono_tz::Tz::UTC, now_ms()).unwrap();
    let entries = walk(&archive);
    let files = entries.iter().filter(|p| p.is_file()).count();
    assert!(files >= 16, "{files} files");
    assert_eq!(mode(&archive), 0o700);
    for path in entries {
        let want = if path.is_dir() { 0o700 } else { 0o600 };
        assert_eq!(mode(&path), want, "{}", path.display());
    }
    assert_eq!(mode(&data), 0o700);
    assert_eq!(mode(&data.join("iwilldo.db")), 0o600);
}

// ──────────────── #5: a space's clock skew stays in it ────────────────

fn rename(
    task: iwilldo_domain::Id,
    title: &'static str,
) -> impl FnOnce(
    &iwilldo_domain::SpaceData,
    &mut iwilldo_domain::ops::Ctx,
) -> iwilldo_domain::DomainResult<Vec<iwilldo_domain::Write>>
+ Send
+ 'static {
    move |data, ctx| {
        iwilldo_domain::ops::update_tasks(
            data,
            ctx,
            &[(
                task,
                iwilldo_domain::ops::TaskPatch {
                    title: Some(title.into()),
                    ..Default::default()
                },
            )],
        )
    }
}

/// The reviewer's scenario: Alice's device runs 23 h fast (accepted, up to a
/// day) and a server write follows in her space A. Bob's agent then renames a
/// task in his space B, and Bob renames it on his phone a little later. The
/// agent's stamp in B is not ahead, so the phone's later edit wins; in A the
/// server still stamps after the fast device (the documented allowance).
#[tokio::test]
async fn one_spaces_clock_skew_stays_in_that_space() {
    use iwilldo_domain::{Field, TaskField, ops};
    let env = env().await;
    let alice = env.user("alice").await;
    let bob = env.user("bob").await;
    let a = env.create_space(&alice, "A").await.id;
    let b = env.create_space(&bob, "B").await.id;

    let mut phone = Device::new(&bob, 2);
    phone.sync(&env).await;
    let task = phone.add_task(b, "original");
    phone.sync(&env).await;

    let mut fast = Device::new(&alice, 3);
    fast.sync(&env).await;
    let ahead = now_ms() + 23 * 3_600_000;
    fast.edit_at(a, ahead, |data, ctx| {
        Ok(ops::create_task(
            data,
            ctx,
            ops::NewTask {
                title: "fast".into(),
                ..Default::default()
            },
        )?
        .writes)
    });
    fast.sync(&env).await;
    let in_a = add_task(&env, &alice.caller(), a, "server write in A").await;
    let key = Field::Task(TaskField::Title(String::new())).key();
    let stamp_a = env.server_register(a, in_a, key).unwrap().hlc;
    assert!(stamp_a.wall_ms >= ahead, "within A, after the fast device");

    write(&env, &bob.caller(), b, rename(task, "agent, earlier"))
        .await
        .unwrap();
    let stamp_b = env.server_register(b, task, key).unwrap().hlc;
    assert!(
        stamp_b.wall_ms <= now_ms() + 1_000,
        "B's stamp is {} ms ahead",
        stamp_b.wall_ms - now_ms()
    );

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    phone.edit(b, rename(task, "phone, later"));
    phone.sync(&env).await;
    assert_eq!(env.server_data(b).tasks[&task].title, "phone, later");
}

/// The control: without anyone's skew, the phone's later edit wins too.
#[tokio::test]
async fn without_skew_the_later_edit_wins() {
    let env = env().await;
    let bob = env.user("bob").await;
    let b = env.create_space(&bob, "B").await.id;
    let mut phone = Device::new(&bob, 2);
    phone.sync(&env).await;
    let task = phone.add_task(b, "original");
    phone.sync(&env).await;
    write(&env, &bob.caller(), b, rename(task, "agent, earlier"))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    phone.edit(b, rename(task, "phone, later"));
    phone.sync(&env).await;
    assert_eq!(env.server_data(b).tasks[&task].title, "phone, later");
}

// ────────── #2: a member forces at most one rotation an hour ──────────

/// The reviewer's scenario: Alice sends the current server id with a cursor
/// past her own space's log end, three times in a row. Before, each one
/// rotated the server id and Bob's device re-sent everything each time.
/// The rule (it detects restores) now rotates once an hour at most: the
/// first request still rotates, the next ones within the hour are served
/// from 0 without rotating, and Bob's device re-sends once.
#[tokio::test]
async fn a_member_rotates_the_server_id_at_most_once_an_hour() {
    let env = env().await;
    let alice = env.user("alice").await;
    let bob = env.user("bob").await;
    let a_space = env.create_space(&alice, "Alice's").await;
    let b_space = env.create_space(&bob, "Bob's").await;

    let mut bob_phone = Device::new(&bob, 2);
    bob_phone.sync(&env).await;
    for i in 0..50 {
        bob_phone.add_task(b_space.id, &format!("bob task {i}"));
    }
    bob_phone.sync(&env).await;
    let (_, settled) = bob_phone.sync(&env).await;
    assert!(!settled.server_changed);

    let past_end = || async {
        let mut req = sync_request(vec![(a_space.id, u64::MAX, Vec::new())]);
        req.server_id = env.state().store().server_id().unwrap();
        req.dataset_id = env.state().store().dataset_id().unwrap();
        let resp = env.sync_ok(&alice.token, &req).await;
        // Served from 0 either way.
        let space = resp.spaces.iter().find(|s| s.space == a_space.id).unwrap();
        assert!(!space.changes.is_empty());
        resp.server_id
    };
    let before = env.state().store().server_id().unwrap();
    let rotated = past_end().await;
    assert_ne!(rotated, before, "the first one rotates");
    let (_, outcome) = bob_phone.sync(&env).await;
    assert!(outcome.server_changed);
    assert!(outcome.requeued > 50);
    bob_phone.sync(&env).await;

    for round in 0..3 {
        assert_eq!(past_end().await, rotated, "round {round}: no rotation");
        let (_, outcome) = bob_phone.sync(&env).await;
        assert!(!outcome.server_changed, "round {round}");
        assert_eq!(outcome.requeued, 0, "round {round}");
    }

    // An hour later, once more.
    env.clock.advance(std::time::Duration::from_secs(3600));
    assert_ne!(past_end().await, rotated);
}
