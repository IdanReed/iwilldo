//! `POST /api/v1/sync` (ADR 0002 §Sync protocol) end to end: real device
//! stores, the server's identities, validation and server-owned data.

mod common;

use common::{Device, env, env_with, now_ms, sync_request};
use iwilldo_dev_oidc::Alg;
use iwilldo_domain::{Field, Id, TaskField, ids};
use iwilldo_server::ServerOptions;
use iwilldo_store::ServerStore;
use iwilldo_sync::{Change, Hlc, MAX_TITLE_LEN};
use reqwest::StatusCode;
use serde_json::json;

fn title(id: Id, s: &str, hlc: Hlc) -> Change {
    Change {
        id,
        field: Field::Task(TaskField::Title(s.into())),
        hlc,
    }
}

fn at(wall_ms: i64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 0,
        node: 7,
    }
}

#[tokio::test]
async fn two_devices_converge_through_the_server() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;

    let mut phone = Device::new(&alice, 1);
    let (resp, _) = phone.sync(&env).await;
    assert_eq!(resp.memberships.len(), 1);
    assert_eq!(resp.memberships[0].id, home.id);
    // The server wrote the inbox when it created the space.
    let inbox = ids::inbox_project_id(home.id);
    assert!(phone.data(home.id).projects.contains_key(&inbox));

    let task = phone.add_task(home.id, "Buy milk");
    let (resp, _) = phone.sync(&env).await;
    let cursor = resp.spaces[0].cursor;
    assert!(cursor > 0);
    assert_eq!(env.server_data(home.id).tasks[&task].title, "Buy milk");

    let mut laptop = Device::new(&alice, 2);
    laptop.sync(&env).await;
    assert_eq!(laptop.data(home.id).tasks[&task].title, "Buy milk");

    // An edit on the laptop reaches the phone; re-sending is harmless.
    laptop.edit(home.id, |data, ctx| {
        iwilldo_domain::ops::toggle_done(data, ctx, &[task])
    });
    let (req, _) = laptop.request();
    laptop.sync(&env).await;
    let again = env.sync_ok(&alice.token, &req).await;
    assert_eq!(again.spaces[0].cursor, laptop.request().0.spaces[0].cursor);
    phone.sync(&env).await;
    assert_eq!(
        phone.data(home.id).tasks[&task].state,
        iwilldo_domain::TaskState::Done
    );
    assert_eq!(phone.data(home.id), laptop.data(home.id));
}

#[tokio::test]
async fn the_response_carries_memberships_profiles_and_agents() {
    let env = env().await;
    let alice = env.user("alice").await;
    let shared = env.create_space(&alice, "Shared").await;
    let bob = env.share(&alice, shared.id, "bob").await;
    let (status, _) = env
        .post(&bob.token, "/api/v1/agents", json!({ "name": "Claude" }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let resp = env.sync_ok(&alice.token, &sync_request(vec![])).await;
    assert_eq!(resp.memberships.len(), 1);
    let members: Vec<_> = resp.memberships[0].members.iter().map(|m| m.user).collect();
    assert!(members.contains(&alice.id) && members.contains(&bob.id));
    let mut profiles: Vec<_> = resp.profiles.iter().map(|p| p.email.clone()).collect();
    profiles.sort();
    assert_eq!(profiles, ["alice@example.com", "bob@example.com"]);
    assert_eq!(resp.agents.len(), 1);
    assert_eq!(resp.agents[0].user, bob.id);
    assert_eq!(resp.agents[0].name, "Claude");
    // Every member space comes back, from 0 when not asked for.
    assert_eq!(resp.spaces.len(), 1);
    assert!(!resp.spaces[0].changes.is_empty());
    assert!(!resp.server_id.is_empty() && !resp.dataset_id.is_empty());
}

#[tokio::test]
async fn an_invalid_change_rejects_the_whole_request() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let before = env.state().store().log_since(home.id, 0).unwrap();
    let task = Id::v7(now_ms() as u64, [9; 10]);
    let day = 24 * 3600 * 1000;
    let invalid: Vec<(&str, Change)> = vec![
        (
            "oversized title",
            title(task, &"x".repeat(MAX_TITLE_LEN + 1), at(now_ms())),
        ),
        (
            "HLC two days ahead",
            title(task, "x", at(now_ms() + 2 * day)),
        ),
        (
            "zero node",
            title(
                task,
                "x",
                Hlc {
                    node: 0,
                    ..at(now_ms())
                },
            ),
        ),
    ];
    for (what, bad) in invalid {
        let req = sync_request(vec![(
            home.id,
            0,
            vec![title(task, "valid", at(now_ms())), bad],
        )]);
        let (status, body) = env
            .sync_raw(&alice.token, &serde_json::to_value(&req).unwrap())
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {body}");
        // A stamp too far ahead is the device's clock: the answer says so,
        // with the server's time to re-stamp from (review M1 #2).
        if what == "HLC two days ahead" {
            assert_eq!(body["code"], "clock_drift", "{what}: {body}");
            let server_time = body["server_time"].as_i64().expect("the server's time");
            assert_eq!(server_time, env.clock.now_ms());
        } else {
            assert_eq!(body["code"], "invalid_change", "{what}");
        }
    }
    // Nothing was applied, not even the valid change before the bad one.
    assert_eq!(env.state().store().log_since(home.id, 0).unwrap(), before);
}

#[tokio::test]
async fn api_version_and_body_shape_are_checked() {
    let env = env().await;
    let alice = env.user("alice").await;
    let bad = |body: serde_json::Value| {
        let env = &env;
        let token = alice.token.clone();
        async move {
            let (status, answer) = env.sync_raw(&token, &body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            answer["code"].as_str().unwrap().to_owned()
        }
    };
    assert_eq!(
        bad(json!({ "api_version": 2, "spaces": "a future shape" })).await,
        "unsupported_api_version"
    );
    assert_eq!(
        bad(json!({ "node": 1, "spaces": [] })).await,
        "invalid_body"
    );
    assert_eq!(bad(json!([1, 2])).await, "invalid_body");
    assert_eq!(
        bad(json!({ "api_version": 1, "node": 1, "spaces": [{ "space": "nope" }] })).await,
        "invalid_body"
    );
    let resp = env
        .http
        .post(env.url("/api/v1/sync"))
        .bearer_auth(&alice.token)
        .body("{not json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_oversized_body_is_413() {
    let env = env_with(Alg::RS256, |c| c.max_body_bytes = 4096).await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let task = Id::v7(now_ms() as u64, [9; 10]);
    let big = sync_request(vec![(
        home.id,
        0,
        vec![title(task, &"x".repeat(5000), at(now_ms()))],
    )]);
    let (status, body) = env
        .sync_raw(&alice.token, &serde_json::to_value(&big).unwrap())
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(body["code"], "payload_too_large");
    env.sync_ok(&alice.token, &sync_request(vec![])).await;
}

/// A device that asks for a space it isn't in gets `forbidden` for it (and
/// drops it), while the rest of the request goes through.
#[tokio::test]
async fn foreign_spaces_are_forbidden_without_failing_the_request() {
    let env = env().await;
    let alice = env.user("alice").await;
    let mallory = env.user("mallory").await;
    let home = env.create_space(&alice, "Home").await;
    let own = env.create_space(&mallory, "Mine").await;
    let task = Id::v7(now_ms() as u64, [9; 10]);
    let req = sync_request(vec![
        (home.id, 0, vec![title(task, "sneaky", at(now_ms()))]),
        (own.id, 0, vec![]),
    ]);
    let resp = env.sync_ok(&mallory.token, &req).await;
    let foreign = resp.spaces.iter().find(|s| s.space == home.id).unwrap();
    assert!(foreign.forbidden);
    assert!(foreign.changes.is_empty());
    assert!(
        resp.spaces
            .iter()
            .any(|s| s.space == own.id && !s.forbidden)
    );
    assert!(resp.memberships.iter().all(|s| s.id != home.id));
    assert!(
        env.server_register(
            home.id,
            task,
            Field::Task(TaskField::Title(String::new())).key()
        )
        .is_none()
    );
}

/// `reset-dataset` (and `import-wbd`) give the server a new dataset id: a
/// device exports its unsynced edits, discards its replica and pulls the new
/// data, without re-sending the old.
#[tokio::test]
async fn a_dataset_reset_is_seen_by_the_device() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let mut phone = Device::new(&alice, 1);
    let synced = phone.add_task(home.id, "Synced");
    let (first, _) = phone.sync(&env).await;
    let unsynced = phone.add_task(home.id, "Not yet synced");

    let new_dataset = env.state().store().reset_dataset().unwrap();
    assert_ne!(new_dataset, first.dataset_id);

    let (resp, outcome) = phone.sync(&env).await;
    assert_eq!(resp.dataset_id, new_dataset);
    assert!(outcome.dataset_changed);
    let (path, count) = outcome.exported.expect("the unsynced edit was exported");
    assert!(count > 0 && path.exists());
    let data = phone.data(home.id);
    assert!(!data.tasks.contains_key(&synced));
    assert!(!data.tasks.contains_key(&unsynced));
    // And nothing old went back to the server.
    assert!(env.server_data(home.id).tasks.is_empty());
}

/// A server that wasn't stopped cleanly (a crash, or a restored copy) gets a
/// new server id at start; devices then re-send their state. A clean stop
/// keeps it.
#[tokio::test]
async fn an_unclean_restart_rotates_the_server_id() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let mut phone = Device::new(&alice, 1);
    let task = phone.add_task(home.id, "Survives");
    let (first, _) = phone.sync(&env).await;

    let common::Env {
        oidc,
        mut server,
        clock,
        dir,
        ..
    } = env;
    let config = common::config(&oidc, dir.path());

    // A clean stop and start: same id.
    server.stop().await.unwrap();
    let store = ServerStore::open(&config.db_path()).unwrap();
    let restarted = iwilldo_server::start_with(
        config.clone(),
        store,
        ServerOptions {
            clock: clock.clock(),
            router: common::surface(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        restarted.state.store().server_id().unwrap(),
        first.server_id
    );

    // A crash (no clean stop): a new id at the next start, and the phone
    // re-sends its whole state.
    drop(restarted);
    let store = ServerStore::open(&config.db_path()).unwrap();
    let crashed = iwilldo_server::start_with(
        config,
        store,
        ServerOptions {
            clock: clock.clock(),
            router: common::surface(),
        },
    )
    .await
    .unwrap();
    let server_id = crashed.state.store().server_id().unwrap();
    assert_ne!(server_id, first.server_id);

    let env = common::Env {
        oidc,
        server: crashed,
        http: reqwest::Client::new(),
        clock,
        dir,
    };
    let (resp, outcome) = phone.sync(&env).await;
    assert_eq!(resp.server_id, server_id);
    assert!(outcome.server_changed);
    assert!(outcome.requeued > 0);
    phone.sync(&env).await;
    assert_eq!(env.server_data(home.id).tasks[&task].title, "Survives");
}
