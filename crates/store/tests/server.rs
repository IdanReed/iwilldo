//! `ServerStore`: users, invites, profiles, agents, sync, the compacted log,
//! server identity (Idid ADR 0004 Amendment 1) and datasets.

mod common;

use common::*;
use iwilldo_domain::{
    AgentProfile, Field, Member, MemberProfile, ProjectField, Role, SpaceInfo, TaskField,
};
use iwilldo_store::{
    AgentRecord, ImportData, SERVER_SCHEMA_VERSION, ServerStore, StoreError, SyncError, TokenHash,
    UserRecord,
};
use iwilldo_sync::{API_VERSION, Change, Hlc, MAX_CLOCK_DRIFT_MS, SpaceReplica, SyncRequest};

fn token(n: u8) -> TokenHash {
    [n; 32]
}

// ─────────────────────────────── users ───────────────────────────────

#[test]
fn users_are_created_on_first_sign_in_and_refreshed_after() {
    let mut s = ServerStore::open_in_memory().unwrap();
    let u = s
        .upsert_user("sub-1", "idan", "idan@example.com", true)
        .unwrap();
    assert_eq!(u.sub.as_deref(), Some("sub-1"));
    assert_eq!(u.name, "idan", "the email's local part");
    assert_eq!(u.color, None);
    assert_eq!(u.id.0.get_version_num(), 7);
    let again = s
        .upsert_user("sub-1", "idan.r", "new@example.com", true)
        .unwrap();
    assert_eq!(again.id, u.id);
    assert_eq!(
        (again.username.as_str(), again.email.as_str()),
        ("idan.r", "new@example.com")
    );
    assert_eq!(again.name, "idan", "a refresh keeps the chosen name");
    assert_eq!(s.user(u.id).unwrap(), Some(again));
    let other = s.upsert_user("sub-2", "p", "", true).unwrap();
    assert_ne!(other.id, u.id);
    assert_eq!(other.name, "p", "no email: the username");
    assert_eq!(s.user(id(0xdead)).unwrap(), None);
}

#[test]
fn imported_users_bind_by_email_on_first_sign_in() {
    let mut s = ServerStore::open_in_memory().unwrap();
    let imported = UserRecord {
        id: id(0x1),
        sub: None,
        username: "old".into(),
        email: "Partner@Example.com".into(),
        name: "Partner".into(),
        color: Some("pink".into()),
    };
    s.import_dataset(&ImportData {
        users: vec![imported.clone()],
        ..ImportData::default()
    })
    .unwrap();
    let bound = s
        .upsert_user("sub-p", "partner", "partner@example.com", true)
        .unwrap();
    assert_eq!(bound.id, imported.id, "bound by email, ignoring case");
    assert_eq!(bound.sub.as_deref(), Some("sub-p"));
    assert_eq!(
        (bound.name.as_str(), bound.color.as_deref()),
        ("Partner", Some("pink"))
    );
    // Once bound, the subject is the key: a second account with the same
    // email doesn't take it over.
    let other = s
        .upsert_user("sub-q", "q", "partner@example.com", true)
        .unwrap();
    assert_ne!(other.id, imported.id);
}

/// Review M1 #7: an imported user (no subject yet) was bound to whoever
/// first signed in with the same email, verified or not. Now only a
/// verified email binds; an unverified one is refused rather than given a
/// second, empty account for the same address.
#[test]
fn imported_users_bind_by_email_only_when_it_is_verified() {
    let mut s = ServerStore::open_in_memory().unwrap();
    let imported = UserRecord {
        id: id(0x1),
        sub: None,
        username: "partner".into(),
        email: "partner@example.com".into(),
        name: "Partner".into(),
        color: None,
    };
    s.import_dataset(&ImportData {
        users: vec![imported.clone()],
        ..ImportData::default()
    })
    .unwrap();
    let err = s.upsert_user("sub-mallory", "mallory", "Partner@example.com", false);
    assert!(matches!(err, Err(StoreError::Conflict(_))), "{err:?}");
    assert_eq!(
        s.user(imported.id).unwrap(),
        Some(imported.clone()),
        "not bound"
    );
    assert_eq!(
        s.user_by_username("mallory").unwrap(),
        None,
        "no new account"
    );
    // An unverified email that matches no imported user is an ordinary
    // first sign-in.
    let fresh = s
        .upsert_user("sub-new", "new", "new@example.com", false)
        .unwrap();
    assert_eq!(fresh.sub.as_deref(), Some("sub-new"));
    // The verified owner of the address binds it.
    let bound = s
        .upsert_user("sub-p", "partner", "partner@example.com", true)
        .unwrap();
    assert_eq!(bound.id, imported.id);
    assert_eq!(bound.sub.as_deref(), Some("sub-p"));
    // Once bound, the subject is the key, verified or not.
    let again = s
        .upsert_user("sub-p", "partner", "partner@example.com", false)
        .unwrap();
    assert_eq!(again.id, imported.id);
}

/// Review M1 #7: usernames have no uniqueness constraint (an imported
/// placeholder can equal a real Authentik username), and `user_by_username`
/// picked an arbitrary row. An ambiguous name is now an error, so the admin
/// CLI can't mint a token for the wrong account.
#[test]
fn an_ambiguous_username_is_an_error() {
    let mut s = ServerStore::open_in_memory().unwrap();
    s.import_dataset(&ImportData {
        users: vec![UserRecord {
            id: id(0x1),
            sub: None,
            username: "alice".into(),
            email: "alice@a.example".into(),
            name: "Alice A".into(),
            color: None,
        }],
        ..ImportData::default()
    })
    .unwrap();
    let real = s
        .upsert_user("sub-alice", "alice", "alice@b.example", true)
        .unwrap();
    assert_ne!(real.id, id(0x1));
    let err = s.user_by_username("alice");
    assert!(matches!(err, Err(StoreError::Conflict(_))), "{err:?}");
    assert_eq!(s.user_by_username("nobody").unwrap(), None);
}

#[test]
fn profiles_come_from_the_user_record() {
    let mut st = setup();
    st.server
        .set_profile(st.bob, "Bobby", Some("teal"))
        .unwrap();
    let profiles = st.server.profiles_for(st.alice).unwrap();
    let bob = profiles.iter().find(|p| p.user == st.bob).unwrap();
    assert_eq!(
        bob,
        &MemberProfile {
            user: st.bob,
            name: "Bobby".into(),
            email: "bob@example.com".into(),
            color: Some("teal".into()),
        }
    );
    assert!(matches!(
        st.server.set_profile(id(0xdead), "x", None),
        Err(StoreError::NotFound(_))
    ));
}

// ─────────────────────── spaces, members, invites ───────────────────────

#[test]
fn spaces_have_an_owner_and_members() {
    let mut st = setup();
    let spaces = st.server.spaces_of(st.alice).unwrap();
    assert_eq!(spaces.len(), 2);
    let shared = spaces.iter().find(|s| s.id == st.shared).unwrap();
    assert_eq!(shared.name, "Shared");
    let mut members = shared.members.clone();
    members.sort_by_key(|m| m.user);
    let mut expected = vec![
        Member {
            user: st.alice,
            role: Role::Owner,
        },
        Member {
            user: st.bob,
            role: Role::Member,
        },
    ];
    expected.sort_by_key(|m| m.user);
    assert_eq!(members, expected);
    assert_eq!(st.server.spaces_of(st.bob).unwrap().len(), 1);
    assert_eq!(
        st.server.role(st.shared, st.alice).unwrap(),
        Some(Role::Owner)
    );
    assert_eq!(st.server.role(st.private, st.bob).unwrap(), None);

    st.server.rename_space(st.shared, "Home").unwrap();
    assert_eq!(st.server.spaces_of(st.bob).unwrap()[0].name, "Home");
    assert!(matches!(
        st.server.rename_space(id(0xdead), "x"),
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        st.server.create_space(id(0xdead), "x"),
        Err(StoreError::NotFound(_))
    ));

    st.server.delete_space(st.shared).unwrap();
    assert!(st.server.spaces_of(st.bob).unwrap().is_empty());
    assert!(matches!(
        st.server.space_replica(st.shared),
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        st.server.delete_space(st.shared),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn invites_bind_at_the_invitees_next_request() {
    let mut st = setup();
    let inv = st
        .server
        .invite(st.private, "carol", st.alice, NOW)
        .unwrap();
    assert_eq!(
        (
            inv.space,
            inv.username.as_str(),
            inv.invited_by,
            inv.created_at
        ),
        (st.private, "carol", st.alice, NOW)
    );
    // Idempotent: the first invite stays.
    assert_eq!(
        st.server
            .invite(st.private, "carol", st.bob, NOW + 5)
            .unwrap(),
        inv
    );
    assert_eq!(st.server.invites(st.private).unwrap(), vec![inv.clone()]);
    assert_eq!(st.server.invites_for("carol").unwrap(), vec![inv]);
    let carol = st
        .server
        .upsert_user("sub-carol", "carol", "carol@example.com", true)
        .unwrap()
        .id;
    assert_eq!(
        st.server.role(st.private, carol).unwrap(),
        Some(Role::Member)
    );
    assert!(st.server.invites(st.private).unwrap().is_empty());
    // Members can't be invited again; unknown spaces can't be invited to.
    assert!(matches!(
        st.server.invite(st.private, "carol", st.alice, NOW),
        Err(StoreError::Conflict(_))
    ));
    assert!(matches!(
        st.server.invite(id(0xdead), "dave", st.alice, NOW),
        Err(StoreError::NotFound(_))
    ));
    // Cancelled invites never bind.
    st.server.invite(st.private, "dave", st.alice, NOW).unwrap();
    st.server.cancel_invite(st.private, "dave").unwrap();
    assert!(matches!(
        st.server.cancel_invite(st.private, "dave"),
        Err(StoreError::NotFound(_))
    ));
    let dave = st
        .server
        .upsert_user("sub-dave", "dave", "", true)
        .unwrap()
        .id;
    assert_eq!(st.server.role(st.private, dave).unwrap(), None);
}

#[test]
fn removed_members_lose_access_but_keep_their_profile() {
    let mut st = setup();
    assert!(matches!(
        st.server.remove_member(st.shared, st.alice),
        Err(StoreError::Conflict(_))
    ));
    st.server.remove_member(st.shared, st.bob).unwrap();
    assert!(matches!(
        st.server.remove_member(st.shared, st.bob),
        Err(StoreError::NotFound(_))
    ));
    assert_eq!(st.server.role(st.shared, st.bob).unwrap(), None);
    assert!(st.server.spaces_of(st.bob).unwrap().is_empty());
    // Former members' chips still resolve for the space's members.
    assert!(
        st.server
            .profiles_for(st.alice)
            .unwrap()
            .iter()
            .any(|p| p.user == st.bob)
    );
    // A removed member can be invited back.
    st.server.invite(st.shared, "bob", st.alice, NOW).unwrap();
    st.server
        .upsert_user("sub-bob", "bob", "bob@example.com", true)
        .unwrap();
    assert_eq!(
        st.server.role(st.shared, st.bob).unwrap(),
        Some(Role::Member)
    );
}

#[test]
fn profiles_cover_exactly_the_people_sharing_a_space() {
    let mut st = setup();
    let stranger = st
        .server
        .upsert_user("sub-x", "x", "x@example.com", true)
        .unwrap()
        .id;
    let users = |s: &ServerStore, u| -> Vec<_> {
        s.profiles_for(u)
            .unwrap()
            .into_iter()
            .map(|p| p.user)
            .collect()
    };
    let mut both = vec![st.alice, st.bob];
    both.sort();
    assert_eq!(users(&st.server, st.alice), both);
    assert_eq!(users(&st.server, st.bob), both);
    assert_eq!(users(&st.server, stranger), vec![stranger], "only itself");
}

// ─────────────────────────────── agents ───────────────────────────────

#[test]
fn agents_hold_token_hashes_and_can_be_revoked() {
    let mut st = setup();
    let agent = st
        .server
        .create_agent(st.alice, "Claude Code", token(1), NOW)
        .unwrap();
    assert_eq!(agent.user, st.alice);
    assert!(!agent.revoked);
    assert_eq!(
        st.server.agent_by_token(&token(1)).unwrap(),
        Some(agent.clone())
    );
    assert_eq!(st.server.agent_by_token(&token(2)).unwrap(), None);
    assert!(matches!(
        st.server.create_agent(st.bob, "dup", token(1), NOW),
        Err(StoreError::Conflict(_))
    ));
    assert!(matches!(
        st.server.create_agent(id(0xdead), "x", token(3), NOW),
        Err(StoreError::NotFound(_))
    ));
    // Bob sees alice's agent (for "created by"), a stranger doesn't.
    assert_eq!(
        st.server.agent_profiles_for(st.bob).unwrap(),
        vec![AgentProfile {
            agent: agent.id,
            user: st.alice,
            name: "Claude Code".into()
        }]
    );
    let stranger = st.server.upsert_user("sub-x", "x", "", true).unwrap().id;
    assert!(st.server.agent_profiles_for(stranger).unwrap().is_empty());

    st.server.revoke_agent(agent.id).unwrap();
    assert_eq!(st.server.agent_by_token(&token(1)).unwrap(), None);
    let listed = st.server.agents_of(st.alice).unwrap();
    assert_eq!(
        listed,
        vec![AgentRecord {
            revoked: true,
            ..agent.clone()
        }]
    );
    // Revoked agents stay named.
    assert_eq!(st.server.agent_profiles_for(st.alice).unwrap().len(), 1);
    assert!(matches!(
        st.server.revoke_agent(id(0xdead)),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn tokens_are_never_stored() {
    let dir = scratch_dir();
    let path = dir.path().join("server.db");
    let mut s = ServerStore::open(&path).unwrap();
    let u = s.upsert_user("sub", "u", "u@example.com", true).unwrap().id;
    let hash: TokenHash = *b"0123456789abcdef0123456789abcdef";
    s.create_agent(u, "agent", hash, NOW).unwrap();
    drop(s);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let stored: Vec<u8> = conn
        .query_row("SELECT hash FROM agent_tokens", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, hash.to_vec(), "only the hash the caller computed");
}

// ─────────────────────────────── sync ───────────────────────────────

#[test]
fn sync_merges_logs_and_answers_every_member_space() {
    let mut st = setup();
    let t = id(0x7);
    let resp = st
        .server
        .sync(
            st.alice,
            &request(vec![(st.shared, 0, create_task(t, "milk", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    assert_eq!(resp.server_id, st.server.server_id().unwrap());
    assert_eq!(resp.dataset_id, st.server.dataset_id().unwrap());
    // Both of alice's spaces, the private one from 0 though not requested.
    assert_eq!(
        resp.spaces
            .iter()
            .map(|s| s.space)
            .collect::<Vec<_>>()
            .len(),
        2
    );
    let shared = space_of(&resp, st.shared);
    assert_eq!(shared.cursor, 3);
    assert_eq!(
        shared.changes,
        create_task(t, "milk", at(NOW, 1)),
        "the caller's own winners"
    );
    assert_eq!(space_of(&resp, st.private).cursor, 0);
    assert_eq!(resp.memberships, st.server.spaces_of(st.alice).unwrap());
    assert_eq!(resp.profiles, st.server.profiles_for(st.alice).unwrap());

    // Bob pulls from 3: nothing; from 0: everything.
    let from3 = st
        .server
        .sync(st.bob, &request(vec![(st.shared, 3, vec![])]), NOW)
        .unwrap();
    assert!(space_of(&from3, st.shared).changes.is_empty());
    let from0 = st.server.sync(st.bob, &request(vec![]), NOW).unwrap();
    assert_eq!(space_of(&from0, st.shared).changes.len(), 3);
    assert_eq!(from0.spaces.len(), 1, "never alice's private space");
}

#[test]
fn the_log_keeps_only_the_newest_winner_per_register() {
    let mut st = setup();
    let t = id(0x7);
    st.server
        .sync(
            st.alice,
            &request(vec![(st.shared, 0, create_task(t, "a", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    st.server
        .sync(
            st.bob,
            &request(vec![(st.shared, 0, vec![title(t, "b", at(NOW + 1, 2))])]),
            NOW,
        )
        .unwrap();
    // A losing write is not logged.
    st.server
        .sync(
            st.bob,
            &request(vec![(
                st.shared,
                0,
                vec![title(t, "stale", at(NOW - 1, 2))],
            )]),
            NOW,
        )
        .unwrap();
    let (seq, log) = st.server.log_since(st.shared, 0).unwrap();
    assert_eq!(seq, 4);
    assert_eq!(log.len(), 3, "created_at, home, the newest title");
    assert_eq!(log.last(), Some(&title(t, "b", at(NOW + 1, 2))));
    let (_, tail) = st.server.log_since(st.shared, 3).unwrap();
    assert_eq!(tail, vec![title(t, "b", at(NOW + 1, 2))]);
    // A pull from 0 is exactly the state.
    let mut pulled = SpaceReplica::new(st.shared);
    pulled.apply_all(&log);
    assert_eq!(pulled, st.server.space_replica(st.shared).unwrap());
    // A tombstone takes its entity's other registers out of the log.
    st.server
        .sync(
            st.alice,
            &request(vec![(
                st.shared,
                0,
                vec![task(t, TaskField::Deleted(true), at(NOW + 2, 1))],
            )]),
            NOW,
        )
        .unwrap();
    let (seq, log) = st.server.log_since(st.shared, 0).unwrap();
    assert_eq!(seq, 5);
    assert_eq!(log, vec![task(t, TaskField::Deleted(true), at(NOW + 2, 1))]);
    assert!(matches!(
        st.server.log_since(id(0xdead), 0),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn one_invalid_change_rejects_the_whole_request() {
    let mut st = setup();
    let good = create_task(id(7), "ok", at(NOW, 1));
    let cases: Vec<Vec<Change>> = vec![
        vec![title(id(8), &"x".repeat(1025), at(NOW, 1))],
        vec![title(id(8), "x", at(NOW + MAX_CLOCK_DRIFT_MS + 1, 1))],
        vec![title(id(8), "x", at(NOW, 0))],
        vec![Change {
            id: id(8),
            field: Field::Project(ProjectField::Color(Some("magenta".into()))),
            hlc: at(NOW, 1),
        }],
    ];
    for bad in cases {
        let req = request(vec![(st.shared, 0, good.clone()), (st.private, 0, bad)]);
        assert!(matches!(
            st.server.sync(st.alice, &req, NOW),
            Err(SyncError::Invalid(_))
        ));
    }
    // Invalid changes to a space the caller isn't in are rejected too.
    let req = request(vec![(
        st.private,
        0,
        vec![title(id(8), "a\nb", at(NOW, 1))],
    )]);
    assert!(matches!(
        st.server.sync(st.bob, &req, NOW),
        Err(SyncError::Invalid(_))
    ));
    // An id that changes kind, against the log or within the request.
    st.server
        .sync(st.alice, &request(vec![(st.shared, 0, good.clone())]), NOW)
        .unwrap();
    let as_project = Change {
        id: id(7),
        field: Field::Project(ProjectField::Title("p".into())),
        hlc: at(NOW + 1, 1),
    };
    let err = st.server.sync(
        st.alice,
        &request(vec![(
            st.shared,
            0,
            vec![title(id(9), "fine", at(NOW, 1)), as_project.clone()],
        )]),
        NOW,
    );
    assert!(
        matches!(err, Err(SyncError::Invalid(ref e)) if e.reason.contains("task")),
        "{err:?}"
    );
    let within = vec![
        title(id(10), "t", at(NOW, 1)),
        Change {
            id: id(10),
            ..as_project
        },
    ];
    assert!(matches!(
        st.server
            .sync(st.alice, &request(vec![(st.shared, 0, within)]), NOW),
        Err(SyncError::Invalid(_))
    ));
    // Nothing of the rejected requests was applied.
    let (seq, log) = st.server.log_since(st.shared, 0).unwrap();
    assert_eq!((seq, log.len()), (3, 3));
    assert_eq!(st.server.log_since(st.private, 0).unwrap().0, 0);
    // Unknown API versions are refused.
    let mut req = request(vec![]);
    req.api_version = API_VERSION + 1;
    assert!(
        matches!(st.server.sync(st.alice, &req, NOW), Err(SyncError::ApiVersion(v)) if v == API_VERSION + 1)
    );
}

/// Review M1 #6: a forged or buggy `Deleted(true)` on the deterministic
/// inbox project or section was accepted, and a tombstone is final: the
/// Inbox vanished for every member and captured tasks became invisible.
/// The server refuses it (400, nothing applied) on every write path, and so
/// does a device's own store; any other tombstone is still accepted.
#[test]
fn the_inbox_can_never_be_tombstoned() {
    use iwilldo_domain::SectionField;
    use iwilldo_domain::ids::{inbox_project_id, inbox_section_id};
    let mut st = setup();
    let inbox_writes = |space| {
        iwilldo_domain::ops::ensure_inbox(&iwilldo_domain::SpaceData::new(space), NOW)
            .into_iter()
            .map(|w| Change::stamp(w, at(NOW, 1)))
            .collect::<Vec<_>>()
    };
    st.server
        .apply_server_changes(st.shared, &inbox_writes(st.shared))
        .unwrap();
    let before = st.server.log_since(st.shared, 0).unwrap();
    let tombstones = |space| {
        vec![
            Change {
                id: inbox_project_id(space),
                field: Field::Project(ProjectField::Deleted(true)),
                hlc: at(NOW + 1, 1),
            },
            Change {
                id: inbox_section_id(space),
                field: Field::Section(SectionField::Deleted(true)),
                hlc: at(NOW + 1, 1),
            },
        ]
    };
    for tombstone in tombstones(st.shared) {
        let good = title(id(7), "ok", at(NOW + 1, 1));
        let req = request(vec![(st.shared, 0, vec![good.clone(), tombstone.clone()])]);
        let err = st.server.sync(st.alice, &req, NOW);
        assert!(
            matches!(err, Err(SyncError::Invalid(ref e)) if e.id == tombstone.id),
            "{err:?}"
        );
        let err = st
            .server
            .apply_server_changes(st.shared, &[good, tombstone.clone()]);
        assert!(
            matches!(err, Err(StoreError::Invalid(ref e)) if e.id == tombstone.id),
            "{err:?}"
        );
        // A device's store refuses its own (buggy) inbox tombstone.
        let mut device = iwilldo_store::DeviceStore::open_in_memory().unwrap();
        device
            .apply_local(st.shared, &inbox_writes(st.shared), at(NOW, 2))
            .unwrap();
        let err = device.apply_local(st.shared, std::slice::from_ref(&tombstone), at(NOW + 1, 2));
        assert!(matches!(err, Err(StoreError::Invalid(_))), "{err:?}");
        let replica = &device.load().unwrap().spaces[&st.shared].replica;
        assert!(!replica.is_tombstoned(tombstone.id));
    }
    // Nothing was applied: the inbox is still there.
    assert_eq!(st.server.log_since(st.shared, 0).unwrap(), before);
    let space = st.server.space_replica(st.shared).unwrap().materialize();
    assert!(space.inbox().is_some());
    assert!(space.sections.contains_key(&inbox_section_id(st.shared)));
    // Tasks may still be tombstoned by any member (there is no permission
    // model).
    let t = id(0x77);
    let mut create = create_task(t, "doomed", at(NOW + 2, 1));
    create.push(task(t, TaskField::Deleted(true), at(NOW + 3, 1)));
    st.server
        .sync(st.bob, &request(vec![(st.shared, 0, create)]), NOW)
        .unwrap();
    assert!(st.server.space_replica(st.shared).unwrap().is_tombstoned(t));
}

/// The inbox's other registers (F2): the inbox project can't be made a
/// plain project, nor its section moved to another project, on any write
/// path; an import can't do it either. Moving the section within the inbox
/// (its own project) and renaming it stay fine.
#[test]
fn the_inbox_stays_the_inbox() {
    use iwilldo_domain::SectionField;
    use iwilldo_domain::ids::{inbox_project_id, inbox_section_id};
    let mut st = setup();
    let inbox_writes = |space| {
        iwilldo_domain::ops::ensure_inbox(&iwilldo_domain::SpaceData::new(space), NOW)
            .into_iter()
            .map(|w| Change::stamp(w, at(NOW, 1)))
            .collect::<Vec<_>>()
    };
    st.server
        .apply_server_changes(st.shared, &inbox_writes(st.shared))
        .unwrap();
    let before = st.server.log_since(st.shared, 0).unwrap();
    let other = id(0x99);
    let refused = [
        Change {
            id: inbox_project_id(st.shared),
            field: Field::Project(ProjectField::Inbox(false)),
            hlc: at(NOW + 1, 1),
        },
        Change {
            id: inbox_section_id(st.shared),
            field: Field::Section(SectionField::Project(other)),
            hlc: at(NOW + 1, 1),
        },
    ];
    for change in refused {
        let req = request(vec![(st.shared, 0, vec![change.clone()])]);
        let err = st.server.sync(st.alice, &req, NOW);
        assert!(
            matches!(err, Err(SyncError::Invalid(ref e)) if e.id == change.id),
            "{err:?}"
        );
        let err = st
            .server
            .apply_server_changes(st.shared, std::slice::from_ref(&change));
        assert!(matches!(err, Err(StoreError::Invalid(_))), "{err:?}");
        let mut device = iwilldo_store::DeviceStore::open_in_memory().unwrap();
        device
            .apply_local(st.shared, &inbox_writes(st.shared), at(NOW, 2))
            .unwrap();
        let err = device.apply_local(st.shared, std::slice::from_ref(&change), at(NOW + 1, 2));
        assert!(matches!(err, Err(StoreError::Invalid(_))), "{err:?}");
        // An import holding it is refused before anything is replaced.
        let import = iwilldo_store::ImportData {
            spaces: vec![(
                iwilldo_domain::SpaceInfo {
                    id: st.shared,
                    name: "Shared".into(),
                    members: Vec::new(),
                },
                [inbox_writes(st.shared), vec![change.clone()]].concat(),
            )],
            ..Default::default()
        };
        let err = st.server.import_dataset(&import);
        assert!(matches!(err, Err(StoreError::Invalid(_))), "{err:?}");
    }
    assert_eq!(st.server.log_since(st.shared, 0).unwrap(), before);
    // Still fine: the section within its own project, renamed.
    let fine = vec![
        Change {
            id: inbox_section_id(st.shared),
            field: Field::Section(SectionField::Project(inbox_project_id(st.shared))),
            hlc: at(NOW + 2, 1),
        },
        Change {
            id: inbox_section_id(st.shared),
            field: Field::Section(SectionField::Title("Inbox, renamed".into())),
            hlc: at(NOW + 2, 1),
        },
        Change {
            id: inbox_project_id(st.shared),
            field: Field::Project(ProjectField::Inbox(true)),
            hlc: at(NOW + 2, 1),
        },
    ];
    st.server
        .sync(st.alice, &request(vec![(st.shared, 0, fine)]), NOW)
        .unwrap();
}

#[test]
fn replays_mint_no_seq_and_resend_nothing() {
    // changes.test.ts:1893 "does not rebroadcast a creation whose response
    // was lost", :1946 / :2020 "does not mint a new server clock when
    // replaying an update / a deletion".
    let mut st = setup();
    let t = id(7);
    let batches = vec![
        create_task(t, "created offline", at(NOW, 1)),
        vec![title(t, "after", at(NOW + 1, 1))],
        vec![task(t, TaskField::Deleted(true), at(NOW + 2, 1))],
    ];
    for batch in batches {
        let first = st
            .server
            .sync(st.alice, &request(vec![(st.shared, 0, batch.clone())]), NOW)
            .unwrap();
        let cursor = space_of(&first, st.shared).cursor;
        let log = st.server.log_since(st.shared, 0).unwrap();
        // The response was lost: the device sends the same batch again.
        let retry = st
            .server
            .sync(st.alice, &request(vec![(st.shared, cursor, batch)]), NOW)
            .unwrap();
        assert_eq!(space_of(&retry, st.shared).cursor, cursor, "no new seq");
        assert!(
            space_of(&retry, st.shared).changes.is_empty(),
            "nothing re-broadcast"
        );
        assert_eq!(st.server.log_since(st.shared, 0).unwrap(), log);
    }
}

#[test]
fn a_batch_merges_like_the_same_changes_one_by_one() {
    // changes.property.test.ts:554, on the server: one request with every
    // change, or one request per change, gives the same state.
    let mut one = setup();
    let mut many = setup();
    let t = id(7);
    let changes: Vec<Change> = vec![
        title(t, "a", at(NOW, 2)),
        task(t, TaskField::CreatedAt(NOW), at(NOW, 1)),
        title(t, "b", at(NOW, 1)),
        title(t, "c", at(NOW, 2)),
        task(t, TaskField::Stash(Some("V".into())), at(NOW + 1, 1)),
    ];
    one.server
        .sync(
            one.alice,
            &request(vec![(one.shared, 0, changes.clone())]),
            NOW,
        )
        .unwrap();
    for c in &changes {
        many.server
            .sync(
                many.alice,
                &request(vec![(many.shared, 0, vec![c.clone()])]),
                NOW,
            )
            .unwrap();
    }
    let a: Vec<Change> = one.server.space_replica(one.shared).unwrap().to_changes();
    let b: Vec<Change> = many.server.space_replica(many.shared).unwrap().to_changes();
    assert_eq!(a, b);
}

#[test]
fn server_writes_are_logged_like_pushes() {
    let mut st = setup();
    let p = id(0x70);
    let server_node = 1 << 40;
    let seq = st
        .server
        .apply_server_changes(
            st.shared,
            &[project_title(p, "From MCP", at(NOW, server_node))],
        )
        .unwrap();
    assert_eq!(seq, 1);
    let resp = st
        .server
        .sync(st.bob, &request(vec![(st.shared, 0, vec![])]), NOW)
        .unwrap();
    assert_eq!(
        space_of(&resp, st.shared).changes,
        vec![project_title(p, "From MCP", at(NOW, server_node))]
    );
    // All or nothing: one invalid change or kind conflict refuses the batch.
    assert!(
        st.server
            .apply_server_changes(
                st.shared,
                &[
                    project_title(id(1), "ok", at(NOW, 1)),
                    project_title(id(2), "a\nb", at(NOW, 1))
                ]
            )
            .is_err()
    );
    assert!(
        st.server
            .apply_server_changes(
                st.shared,
                &[folder_title(p, "now a folder", at(NOW + 1, 1))]
            )
            .is_err()
    );
    assert_eq!(st.server.log_since(st.shared, 0).unwrap().0, 1);
    assert!(matches!(
        st.server.apply_server_changes(id(0xdead), &[]),
        Err(StoreError::NotFound(_))
    ));
}

// ─────────────────────────────── identity ───────────────────────────────

#[test]
fn a_new_database_has_fresh_identities_and_a_versioned_schema() {
    let dir = scratch_dir();
    let path = dir.path().join("server.db");
    let s = ServerStore::open(&path).unwrap();
    let (server_id, dataset_id) = (s.server_id().unwrap(), s.dataset_id().unwrap());
    assert_eq!(server_id.len(), 32);
    assert!(server_id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(server_id, dataset_id);
    assert_ne!(
        ServerStore::open_in_memory().unwrap().server_id().unwrap(),
        server_id
    );
    drop(s);
    let s = ServerStore::open(&path).unwrap();
    assert_eq!(s.server_id().unwrap(), server_id, "stable across restarts");
    s.health_check().unwrap();
    drop(s);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let v: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, SERVER_SCHEMA_VERSION);
}

#[test]
fn a_crash_or_an_online_backup_rotates_the_server_id_at_start() {
    let dir = scratch_dir();
    let path = dir.path().join("server.db");
    let mut s = ServerStore::open(&path).unwrap();
    assert!(!s.begin_serving().unwrap(), "a clean start keeps the id");
    let id0 = s.server_id().unwrap();
    // The nightly backup is taken while serving.
    let backup = dir.path().join("backup.db");
    s.backup_to(&backup).unwrap();
    s.end_serving().unwrap();
    drop(s);
    let mut s = ServerStore::open(&path).unwrap();
    assert!(!s.begin_serving().unwrap(), "after a clean shutdown");
    assert_eq!(s.server_id().unwrap(), id0);
    drop(s); // a crash: no end_serving
    let mut s = ServerStore::open(&path).unwrap();
    assert!(s.begin_serving().unwrap(), "after a crash");
    let id1 = s.server_id().unwrap();
    assert_ne!(id1, id0);
    // Restoring the online backup: it is still marked as served.
    let mut restored = ServerStore::open(&backup).unwrap();
    assert_eq!(restored.server_id().unwrap(), id0);
    assert!(restored.begin_serving().unwrap());
    assert_ne!(restored.server_id().unwrap(), id0);
    // By hand.
    let id2 = s.rotate_server_id().unwrap();
    assert_ne!(id2, id1);
    assert_eq!(s.server_id().unwrap(), id2);
}

#[cfg(unix)]
fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Review S1 #6: the database holds every task and email, so it and its
/// WAL files are owner-only, new or left over from before.
#[cfg(unix)]
#[test]
fn the_database_and_its_wal_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch_dir();
    let path = dir.path().join("server.db");
    let mut s = ServerStore::open(&path).unwrap();
    s.upsert_user("sub-a", "a", "a@example.com", true).unwrap();
    for suffix in ["", "-wal", "-shm"] {
        let file = dir.path().join(format!("server.db{suffix}"));
        assert_eq!(mode(&file), 0o600, "{}", file.display());
    }
    // A database written before the fix, and a WAL left by a crash.
    drop(s);
    let wal = dir.path().join("server.db-wal");
    std::fs::write(&wal, b"").unwrap();
    for file in [&path, &wal] {
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let s = ServerStore::open(&path).unwrap();
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(&wal), 0o600);
    // Backups too.
    let backup = dir.path().join("backup.db");
    s.backup_to(&backup).unwrap();
    assert_eq!(mode(&backup), 0o600);
    ServerStore::open(&backup).unwrap().health_check().unwrap();
    // A failed backup leaves no empty file behind.
    let nowhere = dir.path().join("missing/backup.db");
    assert!(s.backup_to(&nowhere).is_err());
    let taken = dir.path().join("taken.db");
    std::fs::write(&taken, b"not empty").unwrap();
    assert!(s.backup_to(&taken).is_err());
    assert_eq!(std::fs::read(&taken).unwrap(), b"not empty");
}

/// The part of the test above that isn't about file modes.
#[cfg(windows)]
#[test]
fn a_failed_backup_leaves_the_files_alone() {
    let dir = scratch_dir();
    let s = ServerStore::open(&dir.path().join("server.db")).unwrap();
    let backup = dir.path().join("backup.db");
    s.backup_to(&backup).unwrap();
    ServerStore::open(&backup).unwrap().health_check().unwrap();
    assert!(s.backup_to(&dir.path().join("missing/backup.db")).is_err());
    let taken = dir.path().join("taken.db");
    std::fs::write(&taken, b"not empty").unwrap();
    assert!(s.backup_to(&taken).is_err());
    assert_eq!(std::fs::read(&taken).unwrap(), b"not empty");
}

#[test]
fn a_cursor_past_the_log_end_rotates_the_id_and_serves_from_zero() {
    let mut st = setup();
    st.server
        .sync(
            st.alice,
            &request(vec![(st.shared, 0, create_task(id(7), "x", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    let id0 = st.server.server_id().unwrap();
    let mut req = request(vec![(
        st.shared,
        9,
        vec![title(id(7), "pushed", at(NOW + 1, 1))],
    )]);
    req.server_id = id0.clone();
    let resp = st.server.sync(st.alice, &req, NOW).unwrap();
    assert_ne!(resp.server_id, id0, "the log went back: devices re-send");
    assert_eq!(st.server.server_id().unwrap(), resp.server_id);
    // Served from 0 (the end is taken before the request's own push).
    assert_eq!(space_of(&resp, st.shared).changes.len(), 3);
    assert_eq!(space_of(&resp, st.shared).cursor, 4);
}

/// Review S1 #2: any member can send a cursor past their own space's log
/// end, and a rotation makes every device of every user re-send. The rule
/// rotates at most once an hour per open database (the throttled requests
/// are served from 0, as for a foreign server id); a reopened database (a
/// restore) rotates on its first such request.
#[test]
fn a_cursor_past_the_end_rotates_at_most_once_an_hour() {
    use iwilldo_store::{PAST_END_ROTATION_INTERVAL_MS as HOUR, PastEnd};
    let dir = scratch_dir();
    let path = dir.path().join("server.db");
    let mut server = ServerStore::open(&path).unwrap();
    let alice = server
        .upsert_user("sub-alice", "alice", "alice@example.com", true)
        .unwrap()
        .id;
    let space = server.create_space(alice, "Alice").unwrap().id;
    server
        .sync(
            alice,
            &request(vec![(space, 0, create_task(id(7), "x", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    let past_end = |server: &mut ServerStore, now: i64| {
        let mut req = request(vec![(space, u64::MAX, vec![])]);
        req.server_id = server.server_id().unwrap();
        req.dataset_id = server.dataset_id().unwrap();
        server.sync_outcome(alice, &req, now).unwrap()
    };
    let id0 = server.server_id().unwrap();
    let first = past_end(&mut server, NOW);
    assert_eq!(
        first.past_end,
        Some(PastEnd::Rotated {
            spaces: vec![space],
            previous: id0.clone()
        })
    );
    let id1 = first.response.server_id;
    assert_ne!(id1, id0);

    for later in [NOW + 1, NOW + HOUR - 1] {
        let again = past_end(&mut server, later);
        assert_eq!(
            again.past_end,
            Some(PastEnd::Throttled {
                spaces: vec![space],
                last_ms: NOW
            })
        );
        assert_eq!(again.response.server_id, id1, "no rotation within the hour");
        assert_eq!(server.server_id().unwrap(), id1);
        let pulled = space_of(&again.response, space);
        assert_eq!(pulled.changes.len(), 3, "served from 0");
    }
    // An ordinary request says nothing.
    let mut req = request(vec![(space, 0, vec![])]);
    req.server_id = id1.clone();
    assert_eq!(
        server.sync_outcome(alice, &req, NOW + 2).unwrap().past_end,
        None
    );

    // An hour later it may rotate again.
    let after = past_end(&mut server, NOW + HOUR);
    assert!(matches!(after.past_end, Some(PastEnd::Rotated { .. })));
    let id2 = after.response.server_id;
    assert_ne!(id2, id1);

    // A restored database is reopened: its first such request rotates.
    drop(server);
    let mut reopened = ServerStore::open(&path).unwrap();
    let restored = past_end(&mut reopened, NOW + HOUR + 1);
    assert!(matches!(restored.past_end, Some(PastEnd::Rotated { .. })));
    assert_ne!(restored.response.server_id, id2);
}

#[test]
fn a_request_naming_another_server_is_served_from_zero_without_rotating() {
    let mut st = setup();
    st.server
        .sync(
            st.alice,
            &request(vec![(st.shared, 0, create_task(id(7), "x", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    let id0 = st.server.server_id().unwrap();
    let mut req = request(vec![(st.shared, 99, vec![])]);
    req.server_id = "some-other-database".into();
    let resp = st.server.sync(st.alice, &req, NOW).unwrap();
    assert_eq!(resp.server_id, id0, "that device already knows");
    assert_eq!(space_of(&resp, st.shared).changes.len(), 3);
}

// ─────────────────────────────── datasets ───────────────────────────────

#[test]
fn reset_dataset_empties_the_data_but_keeps_people() {
    let mut st = setup();
    st.server
        .sync(
            st.alice,
            &request(vec![(st.shared, 0, create_task(id(7), "x", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    let agent = st
        .server
        .create_agent(st.alice, "a", token(1), NOW)
        .unwrap();
    let (server_id, dataset_id) = (
        st.server.server_id().unwrap(),
        st.server.dataset_id().unwrap(),
    );
    let new = st.server.reset_dataset().unwrap();
    assert_ne!(new, dataset_id);
    assert_eq!(st.server.dataset_id().unwrap(), new);
    assert_eq!(st.server.server_id().unwrap(), server_id);
    assert_eq!(st.server.log_since(st.shared, 0).unwrap(), (0, vec![]));
    assert!(st.server.space_replica(st.shared).unwrap().is_empty());
    assert_eq!(st.server.spaces_of(st.bob).unwrap().len(), 1);
    assert_eq!(st.server.agent_by_token(&token(1)).unwrap(), Some(agent));
}

#[test]
fn a_request_for_a_replaced_dataset_is_not_merged() {
    let mut st = setup();
    let old = st.server.dataset_id().unwrap();
    st.server
        .sync(
            st.alice,
            &request(vec![(
                st.shared,
                0,
                create_task(id(7), "review data", at(NOW, 1)),
            )]),
            NOW,
        )
        .unwrap();
    st.server.reset_dataset().unwrap();
    st.server
        .apply_server_changes(
            st.shared,
            &[project_title(id(0x70), "Inbox", at(NOW, 1 << 40))],
        )
        .unwrap();
    let mut req = request(vec![(
        st.shared,
        3,
        vec![title(id(7), "edited during review", at(NOW + 1, 1))],
    )]);
    req.dataset_id = old;
    req.server_id = st.server.server_id().unwrap();
    let id0 = st.server.server_id().unwrap();
    let resp = st.server.sync(st.alice, &req, NOW).unwrap();
    assert_eq!(
        resp.server_id, id0,
        "no rotation for an old dataset's cursor"
    );
    assert_eq!(
        space_of(&resp, st.shared).changes,
        vec![project_title(id(0x70), "Inbox", at(NOW, 1 << 40))],
        "a full pull of the new data"
    );
    assert_eq!(
        st.server.log_since(st.shared, 0).unwrap().1.len(),
        1,
        "nothing of the old data came back"
    );
}

#[test]
fn import_replaces_everything_under_a_new_dataset() {
    let mut st = setup();
    st.server
        .sync(
            st.alice,
            &request(vec![(st.shared, 0, create_task(id(7), "x", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    st.server
        .create_agent(st.alice, "old agent", token(1), NOW)
        .unwrap();
    st.server
        .invite(st.private, "carol", st.alice, NOW)
        .unwrap();
    let old_dataset = st.server.dataset_id().unwrap();

    let idan = UserRecord {
        id: id(0x1),
        sub: Some("sub-idan".into()),
        username: "idan".into(),
        email: "idan@example.com".into(),
        name: "Idan".into(),
        color: Some("blue".into()),
    };
    let partner = UserRecord {
        id: id(0x2),
        sub: None,
        username: "p".into(),
        email: "p@example.com".into(),
        name: "P".into(),
        color: None,
    };
    let space = SpaceInfo {
        id: id(0x50),
        name: "Home".into(),
        members: vec![
            Member {
                user: idan.id,
                role: Role::Owner,
            },
            Member {
                user: partner.id,
                role: Role::Member,
            },
        ],
    };
    let import_stamp = Hlc {
        wall_ms: NOW - 1,
        counter: 0,
        node: 0xfeed,
    };
    let mut changes = create_task(id(0x100), "imported", import_stamp);
    changes.push(project_title(id(0x101), "Project", import_stamp));
    let agent = AgentRecord {
        id: id(0x60),
        user: idan.id,
        name: "Claude Code".into(),
        created_at: NOW - 5,
        revoked: false,
    };
    let data = ImportData {
        users: vec![idan.clone(), partner.clone()],
        spaces: vec![(space.clone(), changes.clone())],
        agents: vec![(agent.clone(), vec![token(9)])],
    };
    let report = st.server.import_dataset(&data).unwrap();
    assert_eq!(
        (report.users, report.spaces, report.agents, report.changes),
        (2, 1, 1, 4)
    );
    assert_ne!(report.dataset_id, old_dataset);
    assert_eq!(st.server.dataset_id().unwrap(), report.dataset_id);
    assert_eq!(
        st.server.user(st.alice).unwrap(),
        None,
        "everything replaced"
    );
    assert_eq!(st.server.agent_by_token(&token(1)).unwrap(), None);
    assert_eq!(
        st.server.agent_by_token(&token(9)).unwrap(),
        Some(agent),
        "the imported token keeps working"
    );
    assert_eq!(st.server.spaces_of(idan.id).unwrap(), vec![space.clone()]);
    let mut expected = SpaceReplica::new(space.id);
    expected.apply_all(&changes);
    assert_eq!(st.server.space_replica(space.id).unwrap(), expected);
    // The importer's users sign in: by subject, and by email.
    assert_eq!(
        st.server
            .upsert_user("sub-idan", "idan", "idan@example.com", true)
            .unwrap()
            .id,
        idan.id
    );
    assert_eq!(
        st.server
            .upsert_user("sub-p", "p", "P@example.com", true)
            .unwrap()
            .id,
        partner.id
    );

    // A broken import replaces nothing.
    let mut bad = data.clone();
    bad.spaces[0]
        .1
        .push(title(id(0x102), "two\nlines", import_stamp));
    assert!(st.server.import_dataset(&bad).is_err());
    assert_eq!(st.server.dataset_id().unwrap(), report.dataset_id);
    let mut conflicting = data.clone();
    conflicting.spaces[0]
        .1
        .push(folder_title(id(0x100), "a folder now", import_stamp));
    assert!(st.server.import_dataset(&conflicting).is_err());
    assert_eq!(st.server.space_replica(space.id).unwrap(), expected);
}

#[test]
fn forbidden_spaces_are_marked_not_failed() {
    let mut st = setup();
    let resp = st
        .server
        .sync(
            st.bob,
            &request(vec![
                (st.private, 0, vec![title(id(7), "sneaky", at(NOW, 2))]),
                (st.shared, 0, vec![]),
            ]),
            NOW,
        )
        .unwrap();
    let private = space_of(&resp, st.private);
    assert!(private.forbidden && private.changes.is_empty() && private.cursor == 0);
    assert!(!space_of(&resp, st.shared).forbidden);
    assert_eq!(
        st.server.log_since(st.private, 0).unwrap().0,
        0,
        "nothing applied"
    );
    // Deleted spaces are forbidden too.
    let gone = id(0xdead);
    let resp = st
        .server
        .sync(st.bob, &request(vec![(gone, 4, vec![])]), NOW)
        .unwrap();
    assert!(space_of(&resp, gone).forbidden);
}

#[test]
fn sync_requests_round_trip_as_json() {
    let req: SyncRequest =
        serde_json::from_str(r#"{"api_version":1,"node":7,"spaces":[]}"#).unwrap();
    assert_eq!((req.server_id.as_str(), req.dataset_id.as_str()), ("", ""));
}

#[test]
fn users_are_found_by_username_and_every_space_is_listed() {
    let mut s = ServerStore::open_in_memory().unwrap();
    let idan = s
        .upsert_user("sub-1", "idan", "idan@example.com", true)
        .unwrap();
    let partner = s
        .upsert_user("sub-2", "partner", "partner@example.com", true)
        .unwrap();
    assert_eq!(s.user_by_username("idan").unwrap(), Some(idan.clone()));
    assert_eq!(
        s.user_by_username("partner").unwrap(),
        Some(partner.clone())
    );
    assert_eq!(s.user_by_username("Idan").unwrap(), None, "exact match");
    assert!(s.space_ids().unwrap().is_empty());
    let a = s.create_space(idan.id, "Mine").unwrap().id;
    let b = s.create_space(partner.id, "Theirs").unwrap().id;
    let mut expected = vec![a, b];
    expected.sort();
    assert_eq!(s.space_ids().unwrap(), expected);
}
