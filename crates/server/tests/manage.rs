//! The management API (`crates/sync/src/api.rs`): profile, spaces, invites,
//! members and agents, with the owner checks and per-space isolation.

mod common;

use common::{Device, Events, env, sync_request};
use iwilldo_domain::ids;
use iwilldo_sync::api::{Agent, Invite, Me, NewAgent};
use reqwest::StatusCode;
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn me_and_the_profile() {
    let env = env().await;
    let alice = env.user("alice").await;
    let me: Me = env.get_ok(&alice.token, "/api/v1/me").await;
    assert_eq!(me.username, "alice");
    assert_eq!(me.profile.user, alice.id);
    assert_eq!(me.profile.email, "alice@example.com");
    assert!(!me.profile.name.is_empty());
    assert_eq!(me.profile.color, None);

    let (status, body) = env
        .put(
            &alice.token,
            "/api/v1/me/profile",
            json!({ "name": "  Alice A.  ", "color": "teal" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let me: Me = serde_json::from_value(body).unwrap();
    assert_eq!(me.profile.name, "Alice A.");
    assert_eq!(me.profile.color.as_deref(), Some("teal"));
    let (_, body) = env
        .put(
            &alice.token,
            "/api/v1/me/profile",
            json!({ "name": "Alice", "color": "#00aaff" }),
        )
        .await;
    assert_eq!(body["profile"]["color"], "#00aaff");
    let (_, body) = env
        .put(
            &alice.token,
            "/api/v1/me/profile",
            json!({ "name": "Alice", "color": null }),
        )
        .await;
    assert_eq!(body["profile"]["color"], serde_json::Value::Null);

    for bad in [
        json!({ "name": " ", "color": null }),
        json!({ "name": "A", "color": "chartreuse" }),
        json!({ "name": "A", "color": "#12345" }),
        json!({ "color": "red" }),
    ] {
        let (status, body) = env
            .put(&alice.token, "/api/v1/me/profile", bad.clone())
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
    }
    // Profiles reach the other members through sync.
    let home = env.create_space(&alice, "Home").await;
    let bob = env.share(&alice, home.id, "bob").await;
    let resp = env.sync_ok(&bob.token, &sync_request(vec![])).await;
    let alice_profile = resp.profiles.iter().find(|p| p.user == alice.id).unwrap();
    assert_eq!(alice_profile.name, "Alice");
}

#[tokio::test]
async fn spaces_are_created_with_their_inbox_and_managed_by_the_owner() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "  Home ").await;
    assert_eq!(home.name, "Home");
    assert_eq!(home.members.len(), 1);
    assert_eq!(home.members[0].user, alice.id);
    assert_eq!(home.members[0].role, iwilldo_domain::Role::Owner);
    let data = env.server_data(home.id);
    let inbox = &data.projects[&ids::inbox_project_id(home.id)];
    assert!(inbox.inbox);
    assert!(data.sections.contains_key(&ids::inbox_section_id(home.id)));
    for bad in [
        json!({ "name": "" }),
        json!({}),
        json!({ "name": "x".repeat(1025) }),
    ] {
        let (status, _) = env.post(&alice.token, "/api/v1/spaces", bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }

    let bob = env.share(&alice, home.id, "bob").await;
    let path = format!("/api/v1/spaces/{}", home.id);
    // A member can't rename or delete; the owner can.
    let (status, body) = env
        .patch(&bob.token, &path, json!({ "name": "Bob's" }))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], "forbidden");
    assert_eq!(env.delete(&bob.token, &path).await.0, StatusCode::FORBIDDEN);
    let (status, body) = env
        .patch(&alice.token, &path, json!({ "name": "Ours" }))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Ours");
    assert_eq!(body["members"].as_array().unwrap().len(), 2);
    let (status, _) = env
        .patch(
            &alice.token,
            "/api/v1/spaces/not-a-uuid",
            json!({ "name": "x" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Deleting: bob's device sees it forbidden at its next sync.
    let mut bobs = Device::new(&bob, 2);
    bobs.sync(&env).await;
    assert_eq!(
        env.delete(&alice.token, &path).await.0,
        StatusCode::NO_CONTENT
    );
    let (resp, outcome) = bobs.sync(&env).await;
    assert!(resp.memberships.is_empty());
    assert_eq!(outcome.dropped, vec![home.id]);
    assert_eq!(
        env.delete(&alice.token, &path).await.0,
        StatusCode::FORBIDDEN,
        "gone"
    );
}

#[tokio::test]
async fn invites_bind_at_the_invitees_next_request() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let invites = format!("/api/v1/spaces/{}/invites", home.id);
    // Carol hasn't signed in yet; the invite waits for her username.
    let (status, body) = env
        .post(&alice.token, &invites, json!({ "username": " carol " }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let invite: Invite = serde_json::from_value(body).unwrap();
    assert_eq!(invite.username, "carol");
    assert_eq!(invite.space, home.id);
    let listed: Vec<Invite> = env.get_ok(&alice.token, &invites).await;
    assert_eq!(listed, vec![invite.clone()]);

    let carol = env.user("carol").await;
    let resp = env.sync_ok(&carol.token, &sync_request(vec![])).await;
    assert_eq!(resp.memberships.len(), 1);
    assert_eq!(resp.memberships[0].id, home.id);
    let listed: Vec<Invite> = env.get_ok(&alice.token, &invites).await;
    assert!(listed.is_empty(), "bound invites are gone");

    // Inviting a member again is a conflict; only the owner invites.
    let (status, _) = env
        .post(&alice.token, &invites, json!({ "username": "carol" }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = env
        .post(&carol.token, &invites, json!({ "username": "dave" }))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Members may see the pending invites.
    let (status, _) = env
        .post(&alice.token, &invites, json!({ "username": "dave" }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let listed: Vec<Invite> = env.get_ok(&carol.token, &invites).await;
    assert_eq!(listed.len(), 1);

    // Cancelling: owner only, 404 when there is none.
    let dave = format!("{invites}/dave");
    assert_eq!(
        env.delete(&carol.token, &dave).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        env.delete(&alice.token, &dave).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        env.delete(&alice.token, &dave).await.0,
        StatusCode::NOT_FOUND
    );
    let dave = env.user("dave").await;
    let resp = env.sync_ok(&dave.token, &sync_request(vec![])).await;
    assert!(
        resp.memberships.is_empty(),
        "a cancelled invite never binds"
    );
    // A username with characters that need escaping in the path.
    let (status, _) = env
        .post(&alice.token, &invites, json!({ "username": "e f@x" }))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        env.delete(&alice.token, &format!("{invites}/e%20f@x"))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn members_are_removed_by_the_owner_but_the_owner_stays() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let bob = env.share(&alice, home.id, "bob").await;
    let members =
        |user: iwilldo_domain::UserId| format!("/api/v1/spaces/{}/members/{user}", home.id);
    assert_eq!(
        env.delete(&bob.token, &members(alice.id)).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, body) = env.delete(&alice.token, &members(alice.id)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        env.delete(&alice.token, &members(bob.id)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        env.delete(&alice.token, &members(bob.id)).await.0,
        StatusCode::NOT_FOUND
    );
    // Bob is out; his profile still resolves for alice (former member).
    let resp = env
        .sync_ok(&bob.token, &sync_request(vec![(home.id, 0, vec![])]))
        .await;
    assert!(resp.memberships.is_empty());
    assert!(
        resp.spaces
            .iter()
            .any(|s| s.space == home.id && s.forbidden)
    );
    let resp = env.sync_ok(&alice.token, &sync_request(vec![])).await;
    assert!(resp.profiles.iter().any(|p| p.user == bob.id));
    assert_eq!(resp.memberships[0].members.len(), 1);
}

#[tokio::test]
async fn agents_are_created_listed_and_revoked_by_their_user() {
    let env = env().await;
    let alice = env.user("alice").await;
    let bob = env.user("bob").await;
    let (status, body) = env
        .post(
            &alice.token,
            "/api/v1/agents",
            json!({ "name": " Claude Code " }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let created: NewAgent = serde_json::from_value(body).unwrap();
    assert_eq!(created.agent.name, "Claude Code");
    assert!(created.token.starts_with("iwd_"));
    let listed: Vec<Agent> = env.get_ok(&alice.token, "/api/v1/agents").await;
    assert_eq!(listed, vec![created.agent.clone()]);
    let listed: Vec<Agent> = env.get_ok(&bob.token, "/api/v1/agents").await;
    assert!(listed.is_empty());
    let (status, _) = env
        .post(&alice.token, "/api/v1/agents", json!({ "name": "" }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let path = format!("/api/v1/agents/{}", created.agent.id);
    assert_eq!(env.delete(&bob.token, &path).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        env.delete(&alice.token, &path).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        env.delete(&alice.token, &path).await.0,
        StatusCode::NOT_FOUND
    );
    let listed: Vec<Agent> = env.get_ok(&alice.token, "/api/v1/agents").await;
    assert!(listed.is_empty());
    // The token hash is what the store knows; the token itself never is.
    let stored = env.state().store().agents_of(alice.id).unwrap();
    assert!(stored[0].revoked);
}

/// A non-member can neither read nor write a space, through any surface.
#[tokio::test]
async fn a_non_member_can_neither_read_nor_write_a_space() {
    let env = env().await;
    let alice = env.user("alice").await;
    let mallory = env.user("mallory").await;
    let home = env.create_space(&alice, "Home").await;
    let mut phone = Device::new(&alice, 1);
    phone.add_task(home.id, "Private");
    phone.sync(&env).await;
    let before = env.server_data(home.id);

    // Sync: nothing comes back, nothing is applied.
    let mut evil = Device::new(&mallory, 9);
    let (resp, _) = evil.sync(&env).await;
    assert!(resp.spaces.is_empty() && resp.memberships.is_empty());
    assert!(resp.profiles.iter().all(|p| p.user != alice.id));
    let resp = env
        .sync_ok(&mallory.token, &sync_request(vec![(home.id, 0, vec![])]))
        .await;
    assert!(resp.spaces[0].forbidden && resp.spaces[0].changes.is_empty());

    // The management API: 403 for every space route.
    let space = format!("/api/v1/spaces/{}", home.id);
    let calls = [
        ("PATCH", space.clone(), Some(json!({ "name": "pwned" }))),
        ("DELETE", space.clone(), None),
        ("GET", format!("{space}/invites"), None),
        (
            "POST",
            format!("{space}/invites"),
            Some(json!({ "username": "mallory" })),
        ),
        ("DELETE", format!("{space}/invites/bob"), None),
        ("DELETE", format!("{space}/members/{}", alice.id), None),
    ];
    for (method, path, body) in calls {
        let (status, answer) = env
            .request(method.parse().unwrap(), Some(&mallory.token), &path, body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {answer}");
    }

    // The seam (MCP and REST build on it): 403 for reads and writes.
    let read = iwilldo_server::read_space(env.state(), &mallory.caller(), home.id)
        .await
        .unwrap_err();
    assert_eq!(read.status, 403);
    let write = common::write(&env, &mallory.caller(), home.id, |_, _| Ok(vec![]))
        .await
        .unwrap_err();
    assert_eq!(write.status, 403);
    assert_eq!(
        iwilldo_server::spaces_of(env.state(), &mallory.caller())
            .await
            .unwrap(),
        vec![]
    );

    // Events: alice's writes never reach mallory's stream.
    let mut stream = Events::open(&env, &mallory.token).await;
    common::add_task(&env, &alice.caller(), home.id, "Still private").await;
    phone.add_task(home.id, "And this");
    phone.sync(&env).await;
    assert_eq!(stream.next_within(Duration::from_millis(500)).await, None);

    let after = env.server_data(home.id);
    assert_eq!(after.tasks.len(), before.tasks.len() + 2);
    let spaces = env.state().store().spaces_of(alice.id).unwrap();
    assert_eq!(spaces[0].name, "Home");
    assert_eq!(spaces[0].members.len(), 1);
}
