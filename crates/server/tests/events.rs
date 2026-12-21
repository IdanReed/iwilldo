//! `GET /api/v1/events`: SSE hints for the caller's spaces.

mod common;

use std::time::Duration;

use common::{Device, Events, add_task, env, env_with};
use iwilldo_dev_oidc::{Alg, TokenSpec};

const WAIT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn a_write_through_any_path_hints_every_member() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let bob = env.share(&alice, home.id, "bob").await;
    let mut alices = Events::open(&env, &alice.token).await;
    let mut bobs = Events::open(&env, &bob.token).await;

    // On connect: each space at its current seq.
    let head = env.state().store().log_since(home.id, u64::MAX).unwrap().0;
    for stream in [&mut alices, &mut bobs] {
        let hint = stream.next_within(WAIT).await.unwrap();
        assert_eq!((hint.space, hint.seq), (home.id, head));
    }

    // A device's push.
    let mut phone = Device::new(&alice, 1);
    phone.add_task(home.id, "Milk");
    let (resp, _) = phone.sync(&env).await;
    let seq = resp.spaces[0].cursor;
    assert!(seq > head);
    for stream in [&mut alices, &mut bobs] {
        let hint = stream.until(WAIT, |h| h.seq >= seq).await;
        assert_eq!((hint.space, hint.seq), (home.id, seq));
    }

    // A server-side write (MCP/REST).
    add_task(&env, &bob.caller(), home.id, "Eggs").await;
    for stream in [&mut alices, &mut bobs] {
        let hint = stream.until(WAIT, |h| h.seq > seq).await;
        assert_eq!(hint.space, home.id);
    }

    // A pull that writes nothing hints nothing.
    phone.sync(&env).await;
    assert_eq!(alices.next_within(Duration::from_millis(300)).await, None);
}

#[tokio::test]
async fn a_removed_member_stops_hearing_about_the_space() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let bob = env.share(&alice, home.id, "bob").await;
    let mut bobs = Events::open(&env, &bob.token).await;
    bobs.next_within(WAIT).await.unwrap();
    let (status, _) = env
        .delete(
            &alice.token,
            &format!("/api/v1/spaces/{}/members/{}", home.id, bob.id),
        )
        .await;
    assert_eq!(status, 204);
    add_task(&env, &alice.caller(), home.id, "Private now").await;
    assert_eq!(bobs.next_within(Duration::from_millis(500)).await, None);
}

#[tokio::test]
async fn the_stream_ends_when_the_server_stops() {
    let mut env = env().await;
    let alice = env.user("alice").await;
    env.create_space(&alice, "Home").await;
    let mut stream = Events::open(&env, &alice.token).await;
    stream.next_within(WAIT).await.unwrap();
    tokio::time::timeout(WAIT, env.server.stop())
        .await
        .expect("a stop doesn't wait for event streams")
        .unwrap();
    assert_eq!(
        tokio::time::timeout(WAIT, stream.next()).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn the_stream_ends_when_its_token_expires() {
    let env = env_with(Alg::RS256, |c| c.oidc.leeway = Duration::ZERO).await;
    let alice = env.user("alice").await;
    env.create_space(&alice, "Home").await;
    let short = env.oidc.issuer.mint(
        &TokenSpec::new("sub-alice")
            .username("alice")
            .email("alice@example.com")
            .ttl_secs(2),
    );
    let mut stream = Events::open(&env, &short).await;
    stream.next_within(WAIT).await.unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("the stream outlived its token");
    assert_eq!(ended, None);
}

#[tokio::test]
async fn keep_alives_keep_quiet_streams_open() {
    let env = env_with(Alg::RS256, |c| c.sse_keepalive = Duration::from_millis(100)).await;
    let alice = env.user("alice").await;
    let resp = env
        .http
        .get(env.url("/api/v1/events"))
        .bearer_auth(&alice.token)
        .send()
        .await
        .unwrap();
    let mut resp = resp;
    // No spaces, so nothing but keep-alive comments.
    let chunk = tokio::time::timeout(WAIT, resp.chunk())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(std::str::from_utf8(&chunk).unwrap().starts_with(':'));
}
