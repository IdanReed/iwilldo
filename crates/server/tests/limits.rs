//! Review S1 #4: the rate limit (per client address before authentication,
//! per caller after it) and the cap on a user's event streams. The
//! reviewer's scratch tests sent 1,000 unauthenticated MCP posts and 1,000
//! health probes with no 429, and opened 300 event streams for one user.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::*;
use iwilldo_dev_oidc::Alg;
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn limited(limit: u32, tweak: impl FnOnce(&mut iwilldo_server::Config)) -> Env {
    env_with(Alg::RS256, |c| {
        c.limits.rate_limit = Some(limit);
        tweak(c);
    })
    .await
}

async fn mcp_ping(env: &Env, token: Option<&str>) -> reqwest::Response {
    let mut req = env
        .http
        .post(env.url("/api/mcp"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    req.send().await.unwrap()
}

async fn status_of(env: &Env, token: Option<&str>, path: &str) -> StatusCode {
    let mut req = env.http.get(env.url(path));
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    req.send().await.unwrap().status()
}

/// The fork's 429: body and headers.
async fn assert_fork_429(resp: reqwest::Response, limit: u32) {
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    let headers = resp.headers().clone();
    assert_eq!(headers["x-ratelimit-limit"], limit.to_string().as_str());
    assert_eq!(headers["x-ratelimit-remaining"], "0");
    let reset: u64 = headers["x-ratelimit-reset"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&reset), "{reset}");
    assert_eq!(headers["retry-after"], headers["x-ratelimit-reset"]);
    assert_eq!(headers["content-type"], "application/json; charset=utf-8");
    let body: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
    let after = if reset == 60 {
        "1 minute".to_owned()
    } else if reset == 1 {
        "1 second".to_owned()
    } else {
        format!("{reset} seconds")
    };
    assert_eq!(
        body,
        json!({
            "statusCode": 429,
            "error": "Too Many Requests",
            "message": format!("Rate limit exceeded, retry in {after}"),
        })
    );
}

/// The reviewer's scenario, at the default (the fork's 300 a minute): of
/// 1,000 unauthenticated MCP posts and 1,000 health probes from one
/// address, the first 300 are answered and every later one is 429.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unauthenticated_requests_are_limited_per_address() {
    let env = env().await;
    assert_eq!(env.state().config().limits.rate_limit, Some(300));
    let mut answered = BTreeMap::new();
    let mut first_429 = None;
    for i in 0..2000 {
        let status = if i % 2 == 0 {
            mcp_ping(&env, None).await.status()
        } else {
            status_of(&env, None, "/api/health").await
        };
        if status == StatusCode::TOO_MANY_REQUESTS {
            first_429.get_or_insert(i);
        } else {
            assert!(first_429.is_none(), "{i}: {status} after a 429");
        }
        *answered.entry(status.as_u16()).or_insert(0) += 1;
    }
    assert_eq!(
        answered,
        BTreeMap::from([(200, 150), (401, 150), (429, 1700)])
    );
    assert_fork_429(mcp_ping(&env, None).await, 300).await;
    let health = env.http.get(env.url("/api/health")).send().await.unwrap();
    assert_fork_429(health, 300).await;
}

/// Signed-in callers count against themselves, not their address: two
/// users and an agent from one address each get the whole limit, and the
/// address still has its own for unauthenticated requests.
#[tokio::test]
async fn authenticated_requests_count_per_caller() {
    let env = limited(20, |_| {}).await;
    let alice = env.user("alice").await;
    let bob = env.user("bob").await;
    let (_, agent) = env
        .post(&alice.token, "/api/v1/agents", json!({ "name": "Claude" }))
        .await;
    let agent = agent["token"].as_str().unwrap().to_owned();
    // `user` and the agent creation took 1 each of alice's, 1 of bob's.
    for _ in 0..17 {
        assert_eq!(status_of(&env, Some(&alice.token), "/api/v1/me").await, 200);
        assert_eq!(status_of(&env, Some(&bob.token), "/api/v1/me").await, 200);
    }
    assert_eq!(status_of(&env, Some(&alice.token), "/api/v1/me").await, 200);
    let over = env
        .http
        .get(env.url("/api/v1/me"))
        .bearer_auth(&alice.token)
        .send()
        .await
        .unwrap();
    assert_fork_429(over, 20).await;
    assert_eq!(status_of(&env, Some(&bob.token), "/api/v1/me").await, 200);
    // Every surface answers the fork's 429: sync, REST, events.
    let (status, _) = env
        .sync_raw(
            &alice.token,
            &json!({"api_version": 1, "node": 1, "spaces": []}),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        status_of(&env, Some(&alice.token), "/api/v1/spaces").await,
        429
    );
    assert_eq!(
        status_of(&env, Some(&alice.token), "/api/v1/events").await,
        429
    );

    // The agent has its own budget, and MCP answers the fork's 429 too.
    for i in 0..20 {
        assert_eq!(mcp_ping(&env, Some(&agent)).await.status(), 200, "{i}");
    }
    assert_fork_429(mcp_ping(&env, Some(&agent)).await, 20).await;

    // The address gave every authenticated request back.
    for _ in 0..20 {
        assert_eq!(status_of(&env, None, "/api/health").await, 200);
    }
    assert_eq!(status_of(&env, None, "/api/health").await, 429);
}

/// A token that doesn't authenticate is the address's: once that is spent,
/// the address waits, valid tokens too (the fork's per-address limit),
/// until its window ends.
#[tokio::test]
async fn rejected_tokens_count_against_the_address() {
    let env = limited(10, |c| c.limits.rate_window = Duration::from_secs(2)).await;
    let alice = env.user("alice").await;
    for i in 0..10 {
        assert_eq!(
            status_of(&env, Some("garbage"), "/api/v1/me").await,
            401,
            "{i}"
        );
    }
    assert_eq!(status_of(&env, Some("garbage"), "/api/v1/me").await, 429);
    assert_eq!(status_of(&env, Some(&alice.token), "/api/v1/me").await, 429);
    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert_eq!(status_of(&env, Some(&alice.token), "/api/v1/me").await, 200);
    assert_eq!(status_of(&env, Some("garbage"), "/api/v1/me").await, 401);
}

/// `X-Forwarded-For` names the client only when the peer is a trusted
/// proxy; otherwise anyone could pick a fresh address per request.
#[tokio::test]
async fn forwarded_addresses_count_only_from_a_trusted_proxy() {
    let get = |env: &Env, xff: &'static str| {
        env.http
            .get(env.url("/api/health"))
            .header("x-forwarded-for", xff)
            .send()
    };
    let behind_caddy = limited(3, |c| {
        c.limits.trusted_proxies = vec!["127.0.0.1".parse().unwrap()];
    })
    .await;
    for _ in 0..3 {
        assert_eq!(
            get(&behind_caddy, "100.64.0.1").await.unwrap().status(),
            200
        );
    }
    assert_eq!(
        get(&behind_caddy, "100.64.0.1").await.unwrap().status(),
        429
    );
    assert_eq!(
        get(&behind_caddy, "100.64.0.2").await.unwrap().status(),
        200
    );
    assert_eq!(
        get(&behind_caddy, "6.6.6.6, 100.64.0.1")
            .await
            .unwrap()
            .status(),
        429,
        "a forged first hop changes nothing"
    );

    let direct = limited(3, |_| {}).await;
    for xff in ["100.64.0.1", "100.64.0.2", "100.64.0.3"] {
        assert_eq!(get(&direct, xff).await.unwrap().status(), 200);
    }
    assert_eq!(get(&direct, "100.64.0.4").await.unwrap().status(), 429);
}

/// `IWILLDO_RATE_LIMIT=off` (T4 runs so, as its fork container does).
#[tokio::test]
async fn the_rate_limit_can_be_turned_off() {
    let env = env_with(Alg::RS256, |c| c.limits.rate_limit = None).await;
    for _ in 0..400 {
        assert_eq!(status_of(&env, None, "/api/health").await, 200);
    }
}

/// The reviewer's scenario: 300 concurrent event streams for one user, all
/// accepted. At most 8 are open at once; the 9th is 429 until one closes,
/// and other users are unaffected.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn event_streams_are_capped_per_user() {
    let env = env_with(Alg::RS256, |c| {
        c.sse_keepalive = Duration::from_millis(200);
    })
    .await;
    let alice = env.user("alice").await;
    let bob = env.user("bob").await;
    let mut streams = Vec::new();
    for _ in 0..8 {
        streams.push(Events::open(&env, &alice.token).await);
    }
    let ninth = env
        .http
        .get(env.url("/api/v1/events"))
        .bearer_auth(&alice.token)
        .send()
        .await
        .unwrap();
    assert_eq!(ninth.status(), StatusCode::TOO_MANY_REQUESTS);
    let body: Value = ninth.json().await.unwrap();
    assert_eq!(
        body,
        json!({
            "statusCode": 429,
            "error": "Too Many Requests",
            "message": "Too many event streams: at most 8 per user",
        })
    );
    let _bob = Events::open(&env, &bob.token).await;
    // A closed stream frees its place (the server notices at its next
    // keep-alive).
    drop(streams.pop());
    let mut reopened = None;
    for _ in 0..50 {
        let resp = env
            .http
            .get(env.url("/api/v1/events"))
            .bearer_auth(&alice.token)
            .send()
            .await
            .unwrap();
        if resp.status() == StatusCode::OK {
            reopened = Some(resp);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(reopened.is_some(), "the place was never freed");
}
