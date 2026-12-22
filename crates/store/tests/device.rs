//! `DeviceStore`: schema, outbox, local feed, responses, identity changes.

mod common;

use common::*;
use iwilldo_domain::{
    Field, Id, Kind, MemberProfile, ProjectField, Role, SpaceInfo, TaskField, TemplateField,
};
use iwilldo_store::{
    DEVICE_SCHEMA_VERSION, DeviceStore, ExportedChange, LocalFeed, ServerStore, StoreError,
};
use iwilldo_sync::{Applied, Change, Hlc, HlcClock, SpaceReplica, SpaceSyncResponse, SyncResponse};

fn response(server_id: &str, dataset_id: &str, spaces: Vec<SpaceSyncResponse>) -> SyncResponse {
    SyncResponse {
        server_id: server_id.into(),
        dataset_id: dataset_id.into(),
        spaces,
        memberships: vec![],
        profiles: vec![],
        agents: vec![],
    }
}

fn pulled(space: iwilldo_domain::SpaceId, cursor: u64, changes: Vec<Change>) -> SpaceSyncResponse {
    SpaceSyncResponse {
        space,
        cursor,
        changes,
        forbidden: false,
    }
}

fn replica_of(store: &DeviceStore, space: iwilldo_domain::SpaceId) -> SpaceReplica {
    store
        .load()
        .unwrap()
        .spaces
        .get(&space)
        .map(|s| s.replica.clone())
        .unwrap_or_else(|| SpaceReplica::new(space))
}

#[test]
fn a_fresh_store_has_a_node_and_nothing_else() {
    let store = DeviceStore::open_in_memory().unwrap();
    let snap = store.load().unwrap();
    assert_ne!(snap.node, 0);
    assert!(snap.node < (1 << 63));
    assert_eq!(
        snap.last_hlc,
        Hlc {
            wall_ms: 0,
            counter: 0,
            node: snap.node
        }
    );
    assert_eq!(snap.server_id, "");
    assert_eq!(snap.dataset_id, "");
    assert!(snap.spaces.is_empty() && snap.memberships.is_empty());
    assert_eq!(snap.outbox_len, 0);
    assert_eq!(snap.local_seq, 0);
    assert_ne!(
        DeviceStore::open_in_memory().unwrap().load().unwrap().node,
        snap.node,
        "nodes are random per install"
    );
}

#[test]
fn schema_is_versioned_and_kind_checked() {
    let dir = scratch_dir();
    let path = dir.path().join("device.db");
    drop(DeviceStore::open(&path).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, DEVICE_SCHEMA_VERSION);
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    drop(conn);
    // A device file is not a server database.
    assert!(matches!(
        ServerStore::open(&path),
        Err(StoreError::Conflict(_))
    ));
    // A newer schema is refused.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&format!(
        "PRAGMA user_version = {}",
        DEVICE_SCHEMA_VERSION + 1
    ))
    .unwrap();
    drop(conn);
    assert!(matches!(
        DeviceStore::open(&path),
        Err(StoreError::TooNew(v)) if v == DEVICE_SCHEMA_VERSION + 1
    ));
}

#[test]
fn local_writes_are_merged_queued_and_persisted() {
    let dir = scratch_dir();
    let path = dir.path().join("device.db");
    let space = id(0x5);
    let t = id(0x7);
    let mut store = DeviceStore::open(&path).unwrap();
    let node = store.load().unwrap().node;
    let mut clock = HlcClock::new(node);
    let h1 = clock.tick(NOW);
    let seq1 = store
        .apply_local(space, &create_task(t, "milk", h1), clock.last())
        .unwrap();
    assert_eq!(seq1, 3, "one local_seq per winning register");
    let h2 = clock.tick(NOW);
    let seq2 = store
        .apply_local(space, &[title(t, "oat milk", h2)], clock.last())
        .unwrap();
    assert_eq!(seq2, 4);
    let outbox = store.outbox(10).unwrap();
    assert_eq!(outbox.len(), 4);
    assert!(outbox.windows(2).all(|w| w[0].id < w[1].id));
    assert!(outbox.iter().all(|e| e.space == space));
    assert_eq!(store.outbox(2).unwrap().len(), 2);

    drop(store);
    let store = DeviceStore::open(&path).unwrap();
    let snap = store.load().unwrap();
    assert_eq!(snap.node, node);
    assert_eq!(snap.outbox_len, 4);
    assert_eq!(snap.local_seq, 4);
    assert_eq!(snap.last_hlc, h2);
    let replica = &snap.spaces[&space].replica;
    assert_eq!(
        replica
            .get(t, TaskField::Title(String::new()).key_of())
            .unwrap()
            .field,
        Field::Task(TaskField::Title("oat milk".into()))
    );
    assert_eq!(snap.spaces[&space].cursor, 0);
}

/// `TaskField` → its register key, for lookups.
trait KeyOf {
    fn key_of(self) -> iwilldo_domain::FieldKey;
}

impl KeyOf for TaskField {
    fn key_of(self) -> iwilldo_domain::FieldKey {
        Field::Task(self).key()
    }
}

#[test]
fn ack_drops_exactly_the_sent_entries() {
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let mut clock = HlcClock::new(9);
    for i in 0..5 {
        let h = clock.tick(NOW + i);
        store
            .apply_local(space, &[title(id(0x10 + i as u128), "t", h)], h)
            .unwrap();
    }
    let sent = store.outbox(3).unwrap();
    store.ack(sent.last().unwrap().id).unwrap();
    let rest = store.outbox(10).unwrap();
    assert_eq!(rest.len(), 2);
    assert!(rest.iter().all(|e| e.id > sent[2].id));
    // A late, repeated ack drops nothing new.
    store.ack(sent[1].id).unwrap();
    assert_eq!(store.outbox(10).unwrap().len(), 2);
    // Outbox ids are never reused, even after everything was acked.
    store.ack(i64::MAX).unwrap();
    let h = clock.tick(NOW + 10);
    store
        .apply_local(space, &[title(id(0x99), "t", h)], h)
        .unwrap();
    assert!(store.outbox(1).unwrap()[0].id > rest[1].id);
}

#[test]
fn invalid_local_changes_are_refused_and_nothing_is_written() {
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let h = at(NOW, 3);
    let bad = vec![title(id(1), "fine", h), title(id(2), &"x".repeat(2000), h)];
    assert!(matches!(
        store.apply_local(space, &bad, h),
        Err(StoreError::Invalid(_))
    ));
    let snap = store.load().unwrap();
    assert_eq!(snap.outbox_len, 0);
    assert!(snap.spaces.is_empty());
}

#[test]
fn kind_conflicts_and_writes_to_tombstones_are_not_queued() {
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let t = id(0x7);
    store
        .apply_local(space, &create_task(t, "x", at(NOW, 3)), at(NOW, 3))
        .unwrap();
    let as_project = Change {
        id: t,
        field: Field::Project(ProjectField::Title("p".into())),
        hlc: at(NOW + 1, 3),
    };
    // A kind conflict refuses the batch (review M1 #11, below); writes to a
    // tombstoned id are dropped in silence, as `SpaceReplica::apply` does.
    assert!(matches!(
        store.apply_local(space, &[as_project], at(NOW + 1, 3)),
        Err(StoreError::Invalid(_))
    ));
    let tombstone = task(t, TaskField::Deleted(true), at(NOW + 2, 3));
    store
        .apply_local(space, std::slice::from_ref(&tombstone), at(NOW + 2, 3))
        .unwrap();
    store
        .apply_local(space, &[title(t, "late", at(NOW + 3, 3))], at(NOW + 3, 3))
        .unwrap();
    let queued: Vec<Change> = store
        .outbox(100)
        .unwrap()
        .into_iter()
        .map(|e| e.change)
        .collect();
    assert_eq!(queued.len(), 4, "the creation and the tombstone");
    assert_eq!(queued.last(), Some(&tombstone));
    let r = replica_of(&store, space);
    assert!(r.is_tombstoned(t));
    assert_eq!(r.registers_of(t).count(), 1);
}

/// Review M1 #11: `apply_local` merged and queued the rest of a batch
/// holding a kind conflict. `StoreError::Invalid` means nothing was written,
/// as `ServerStore::apply_server_changes` already does.
#[test]
fn a_kind_conflict_refuses_the_whole_local_batch() {
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let t = id(0x7);
    store
        .apply_local(space, &create_task(t, "x", at(NOW, 3)), at(NOW, 3))
        .unwrap();
    let before = store.load().unwrap();
    let other = id(0x8);
    let conflicting = |hlc| Change {
        id: t,
        field: Field::Project(ProjectField::Title("p".into())),
        hlc,
    };
    // Against the stored kind, after a valid change in the same batch.
    let batch = vec![
        title(t, "renamed", at(NOW + 1, 3)),
        project_title(other, "fine", at(NOW + 1, 3)),
        conflicting(at(NOW + 1, 3)),
    ];
    let err = store.apply_local(space, &batch, at(NOW + 1, 3));
    assert!(
        matches!(err, Err(StoreError::Invalid(ref e)) if e.id == t),
        "{err:?}"
    );
    // Within the batch itself: a new id written as two kinds.
    let fresh = id(0x9);
    let batch = vec![
        title(fresh, "a task", at(NOW + 2, 3)),
        project_title(fresh, "and a project", at(NOW + 2, 3)),
    ];
    let err = store.apply_local(space, &batch, at(NOW + 2, 3));
    assert!(
        matches!(err, Err(StoreError::Invalid(ref e)) if e.id == fresh),
        "{err:?}"
    );
    // Nothing of either batch was written, queued or fed.
    let after = store.load().unwrap();
    assert_eq!(after.outbox_len, before.outbox_len);
    assert_eq!(after.local_seq, before.local_seq);
    assert_eq!(after.last_hlc, before.last_hlc);
    assert_eq!(after.spaces, before.spaces);
    assert!(
        store
            .changes_since(before.local_seq)
            .unwrap()
            .changes
            .is_empty()
    );
}

#[test]
fn the_store_rebuilds_the_same_replica_as_memory() {
    // The SQL merge is SpaceReplica::apply rule for rule.
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let mut memory = SpaceReplica::new(space);
    let t = id(0x7);
    let g = Hlc::generated(iwilldo_domain::LocalDate::from_ymd(2026, 12, 20).unwrap());
    let batches: Vec<Vec<Change>> = vec![
        create_task(t, "a", at(NOW, 1)),
        vec![title(t, "b", at(NOW, 2)), title(t, "c", at(NOW, 2))],
        vec![title(id(8), "gen-a", g), title(id(8), "gen-b", g)],
        vec![task(t, TaskField::Deleted(false), at(NOW + 5, 1))],
        vec![
            task(t, TaskField::Deleted(true), at(NOW - 5, 2)),
            title(t, "z", at(NOW + 9, 1)),
        ],
    ];
    for b in &batches {
        memory.apply_all(b);
        store.apply_local(space, b, at(NOW + 9, 1)).unwrap();
    }
    assert_eq!(replica_of(&store, space), memory);
}

#[test]
fn load_never_returns_a_clock_behind_a_stored_stamp() {
    // syncClock.test.ts:188 "makes the first local write observe a newer
    // sync-state clock" and hlc.test.ts:105: another process (or a
    // response) stored stamps newer than this process's clock; a clock
    // restored from `load` ticks after all of them.
    let dir = scratch_dir();
    let path = dir.path().join("device.db");
    let space = id(0x5);
    let mut a = DeviceStore::open(&path).unwrap();
    let node = a.load().unwrap().node;
    let other = Hlc {
        wall_ms: NOW + 50_000,
        counter: 7,
        node: node ^ 1,
    };
    let resp = response(
        "srv",
        "data",
        vec![pulled(space, 1, vec![title(id(1), "theirs", other)])],
    );
    // The response is applied with an older clock value.
    a.apply_response(&resp, at(NOW, node), dir.path()).unwrap();
    let snap = DeviceStore::open(&path).unwrap().load().unwrap();
    assert_eq!(snap.last_hlc.node, node);
    let mut clock = HlcClock::restore(snap.last_hlc);
    assert!(clock.tick(NOW) > other);
}

#[test]
fn two_stores_on_one_file_see_each_others_writes() {
    // The shared desktop replica: two processes, two connections.
    let dir = scratch_dir();
    let path = dir.path().join("replica.db");
    let space = id(0x5);
    let mut tui = DeviceStore::open(&path).unwrap();
    let mut add = DeviceStore::open(&path).unwrap();
    let node = tui.load().unwrap().node;
    assert_eq!(add.load().unwrap().node, node, "one replica, one node");

    let start = tui.local_seq().unwrap();
    let t = id(0x7);
    let h = at(NOW, node);
    let seq = add
        .apply_local(space, &create_task(t, "from iwilldo add", h), h)
        .unwrap();
    let feed = tui.changes_since(start).unwrap();
    assert_eq!(feed.local_seq, seq);
    assert!(!feed.reload);
    assert_eq!(feed.changes.len(), 3);
    assert!(feed.changes.iter().all(|(s, _)| *s == space));

    // The TUI writes too; the other process sees only what's new.
    let h2 = at(NOW + 1, node);
    let seq2 = tui
        .apply_local(space, &[title(t, "edited in the TUI", h2)], h2)
        .unwrap();
    let feed2 = add.changes_since(seq).unwrap();
    assert_eq!(feed2.local_seq, seq2);
    assert_eq!(
        feed2.changes,
        vec![(space, title(t, "edited in the TUI", h2))]
    );
    assert_eq!(
        add.changes_since(seq2).unwrap(),
        LocalFeed {
            local_seq: seq2,
            // One task waits in the shared outbox (F2: the count of
            // entities, for the pending label of every process).
            outbox_items: 1,
            ..LocalFeed::default()
        }
    );

    // Applied responses are in the feed too, newest value per register.
    let remote = at(NOW + 2, 77);
    let resp = response(
        "srv",
        "data",
        vec![pulled(
            space,
            5,
            vec![title(t, "remote", remote), title(id(9), "new", remote)],
        )],
    );
    tui.apply_response(&resp, h2, dir.path()).unwrap();
    let feed3 = add.changes_since(seq2).unwrap();
    assert_eq!(feed3.changes.len(), 2);
    assert!(!feed3.reload);
    // Replaying the feed into the other process's memory gives the same replica.
    let mut memory = SpaceReplica::new(space);
    for (_, c) in add.changes_since(0).unwrap().changes {
        memory.apply(&c);
    }
    assert_eq!(memory, replica_of(&tui, space));

    // A reset in one process tells the other to reload.
    let before = add.local_seq().unwrap();
    tui.reset().unwrap();
    let feed4 = add.changes_since(before).unwrap();
    assert!(feed4.reload);
    assert!(add.load().unwrap().spaces.is_empty());
}

#[test]
fn a_feed_carries_tombstones_that_drop_registers_in_memory() {
    let dir = scratch_dir();
    let path = dir.path().join("replica.db");
    let space = id(0x5);
    let mut a = DeviceStore::open(&path).unwrap();
    let b = DeviceStore::open(&path).unwrap();
    let t = id(0x7);
    a.apply_local(space, &create_task(t, "x", at(NOW, 1)), at(NOW, 1))
        .unwrap();
    let mut memory = SpaceReplica::new(space);
    let feed = b.changes_since(0).unwrap();
    for (_, c) in &feed.changes {
        memory.apply(c);
    }
    a.apply_local(
        space,
        &[task(t, TaskField::Deleted(true), at(NOW + 1, 1))],
        at(NOW + 1, 1),
    )
    .unwrap();
    for (_, c) in b.changes_since(feed.local_seq).unwrap().changes {
        assert_eq!(memory.apply(&c), Applied::Won);
    }
    assert!(memory.is_tombstoned(t));
    assert_eq!(memory, replica_of(&b, space));
}

#[test]
fn responses_merge_set_cursors_and_server_owned_data() {
    let dir = scratch_dir();
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let alice = id(0xa);
    let mut resp = response(
        "srv-1",
        "data-1",
        vec![pulled(space, 12, create_task(id(7), "remote", at(NOW, 4)))],
    );
    resp.memberships = vec![SpaceInfo {
        id: space,
        name: "Home".into(),
        members: vec![iwilldo_domain::Member {
            user: alice,
            role: Role::Owner,
        }],
    }];
    resp.profiles = vec![MemberProfile {
        user: alice,
        name: "alice".into(),
        email: "alice@example.com".into(),
        color: Some("teal".into()),
    }];
    let before = store.local_seq().unwrap();
    let out = store.apply_response(&resp, at(NOW, 1), dir.path()).unwrap();
    assert!(!out.server_changed && !out.dataset_changed);
    assert_eq!(out.requeued, 0);
    assert!(out.exported.is_none() && out.dropped.is_empty());
    let snap = store.load().unwrap();
    assert_eq!(snap.server_id, "srv-1");
    assert_eq!(snap.dataset_id, "data-1");
    assert_eq!(snap.spaces[&space].cursor, 12);
    assert_eq!(snap.spaces[&space].replica.len(), 3);
    assert_eq!(snap.memberships, resp.memberships);
    assert_eq!(snap.profiles, resp.profiles);
    assert_eq!(snap.outbox_len, 0, "pulled changes are not queued");
    // New server-owned data asks other processes to reload.
    assert!(store.changes_since(before).unwrap().reload);
    // The same server-owned data again does not.
    let seq = store.local_seq().unwrap();
    store.apply_response(&resp, at(NOW, 1), dir.path()).unwrap();
    assert!(!store.changes_since(seq).unwrap().reload);
}

#[test]
fn invalid_and_conflicting_remote_changes_are_dropped() {
    let dir = scratch_dir();
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let t = id(7);
    let resp = response(
        "srv",
        "data",
        vec![pulled(
            space,
            3,
            vec![
                title(t, "ok", at(NOW, 4)),
                title(id(8), "two\nlines", at(NOW, 4)),
                title(id(9), "no node", at(NOW, 0)),
                Change {
                    id: t,
                    field: Field::Project(ProjectField::Title("other kind".into())),
                    hlc: at(NOW + 1, 4),
                },
            ],
        )],
    );
    store.apply_response(&resp, at(NOW, 1), dir.path()).unwrap();
    let r = replica_of(&store, space);
    assert_eq!(r.len(), 1);
    assert_eq!(r.kind_of(t), Some(Kind::Task));
}

#[test]
fn forbidden_spaces_are_dropped_with_their_outbox() {
    let dir = scratch_dir();
    let (kept, revoked) = (id(0x5), id(0x6));
    let mut store = DeviceStore::open_in_memory().unwrap();
    store
        .apply_local(kept, &[title(id(1), "k", at(NOW, 1))], at(NOW, 1))
        .unwrap();
    store
        .apply_local(revoked, &[title(id(2), "r", at(NOW, 1))], at(NOW, 1))
        .unwrap();
    let before = store.local_seq().unwrap();
    let resp = response(
        "srv",
        "data",
        vec![
            pulled(kept, 1, vec![]),
            SpaceSyncResponse {
                space: revoked,
                cursor: 0,
                changes: vec![],
                forbidden: true,
            },
        ],
    );
    let out = store.apply_response(&resp, at(NOW, 1), dir.path()).unwrap();
    assert_eq!(out.dropped, vec![revoked]);
    let snap = store.load().unwrap();
    assert_eq!(snap.spaces.keys().copied().collect::<Vec<_>>(), vec![kept]);
    let outbox = store.outbox(10).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].space, kept);
    assert!(store.changes_since(before).unwrap().reload);
}

#[test]
fn a_new_server_id_resets_cursors_and_requeues_the_whole_state() {
    let dir = scratch_dir();
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    store
        .apply_response(
            &response(
                "srv-1",
                "data",
                vec![pulled(space, 40, create_task(id(7), "x", at(NOW, 4)))],
            ),
            at(NOW, 1),
            dir.path(),
        )
        .unwrap();
    store
        .apply_local(
            id(0x6),
            &[title(id(8), "mine", at(NOW + 1, 1))],
            at(NOW + 1, 1),
        )
        .unwrap();
    let (_, up_to) = store.sync_request(usize::MAX).unwrap();
    // The restored server answers with a cursor that can't be trusted.
    let out = store
        .apply_response(
            &response(
                "srv-2",
                "data",
                vec![pulled(space, 3, vec![title(id(7), "y", at(NOW + 2, 4))])],
            ),
            at(NOW + 2, 1),
            dir.path(),
        )
        .unwrap();
    store.ack(up_to.unwrap()).unwrap();
    assert!(out.server_changed && !out.dataset_changed);
    assert_eq!(out.requeued, 4, "every register of every space");
    let snap = store.load().unwrap();
    assert_eq!(snap.server_id, "srv-2");
    assert!(snap.spaces.values().all(|s| s.cursor == 0));
    let queued: Vec<Change> = store
        .outbox(100)
        .unwrap()
        .into_iter()
        .map(|e| e.change)
        .collect();
    assert_eq!(queued.len(), 4, "the re-queued state survives the ack");
    assert!(queued.contains(&title(id(7), "y", at(NOW + 2, 4))));
    assert!(queued.contains(&title(id(8), "mine", at(NOW + 1, 1))));
    // The first id ever seen is adopted without a reset.
    let mut fresh = DeviceStore::open_in_memory().unwrap();
    let out = fresh
        .apply_response(
            &response("srv-9", "d", vec![pulled(space, 9, vec![])]),
            at(NOW, 1),
            dir.path(),
        )
        .unwrap();
    assert!(!out.server_changed);
    assert_eq!(fresh.load().unwrap().spaces[&space].cursor, 9);
}

#[test]
fn a_new_dataset_exports_the_outbox_and_replaces_the_replica() {
    let dir = scratch_dir();
    let exports = dir.path().join("exports");
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    store.set_pref("theme", "dark").unwrap();
    store
        .apply_response(
            &response(
                "srv",
                "review",
                vec![pulled(space, 40, create_task(id(7), "old", at(NOW, 4)))],
            ),
            at(NOW, 1),
            dir.path(),
        )
        .unwrap();
    let unsynced = vec![
        title(id(7), "unsynced edit", at(NOW + 1, 1)),
        title(id(8), "new", at(NOW + 1, 1)),
    ];
    store.apply_local(space, &unsynced, at(NOW + 1, 1)).unwrap();
    let before = store.local_seq().unwrap();
    let node = store.load().unwrap().node;

    let imported = create_task(id(0x100), "imported", at(NOW - 1_000, 99));
    let out = store
        .apply_response(
            &response("srv", "migrated", vec![pulled(space, 3, imported.clone())]),
            at(NOW + 1, 1),
            &exports,
        )
        .unwrap();
    assert!(out.dataset_changed && !out.server_changed);
    assert_eq!(out.requeued, 0, "nothing of the old data is re-sent");
    let (path, n) = out
        .exported
        .clone()
        .expect("the unsynced outbox was exported");
    assert_eq!(n, 2);
    assert!(path.starts_with(&exports));
    let lines: Vec<ExportedChange> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines,
        unsynced
            .iter()
            .map(|c| ExportedChange {
                space,
                change: c.clone()
            })
            .collect::<Vec<_>>()
    );
    let snap = store.load().unwrap();
    assert_eq!(snap.dataset_id, "migrated");
    assert_eq!(snap.outbox_len, 0);
    assert_eq!(snap.node, node);
    assert_eq!(snap.prefs.get("theme").map(String::as_str), Some("dark"));
    let mut expected = SpaceReplica::new(space);
    expected.apply_all(&imported);
    assert_eq!(
        snap.spaces[&space].replica, expected,
        "only the new dataset"
    );
    assert_eq!(snap.spaces[&space].cursor, 3);
    assert!(store.changes_since(before).unwrap().reload);

    // Nothing to export the next time: no file.
    let out = store
        .apply_response(
            &response("srv", "again", vec![pulled(space, 1, vec![])]),
            at(NOW + 2, 1),
            &exports,
        )
        .unwrap();
    assert!(out.dataset_changed && out.exported.is_none());
}

#[test]
fn reset_forgets_the_account_but_keeps_node_clock_and_prefs() {
    let dir = scratch_dir();
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    store.set_pref("yours", "true").unwrap();
    store.set_pref("yours", "false").unwrap();
    let h = at(NOW + 9, 1);
    store
        .apply_response(
            &response(
                "srv",
                "data",
                vec![pulled(space, 4, create_task(id(7), "x", h))],
            ),
            h,
            dir.path(),
        )
        .unwrap();
    store
        .apply_local(
            space,
            &[title(id(7), "y", at(NOW + 10, 1))],
            at(NOW + 10, 1),
        )
        .unwrap();
    let before = store.load().unwrap();
    store.reset().unwrap();
    let after = store.load().unwrap();
    assert_eq!(after.node, before.node);
    assert_eq!(after.last_hlc, before.last_hlc, "the clock never goes back");
    assert_eq!(after.prefs.get("yours").map(String::as_str), Some("false"));
    assert_eq!(store.pref("yours").unwrap().as_deref(), Some("false"));
    assert!(after.spaces.is_empty() && after.memberships.is_empty());
    assert_eq!(
        (after.server_id.as_str(), after.dataset_id.as_str()),
        ("", "")
    );
    assert_eq!(after.outbox_len, 0);
    assert!(after.local_seq > before.local_seq);
}

#[test]
fn an_edit_is_stamped_after_the_register_it_overwrites() {
    // syncClock.test.ts:221 "stamps an edit after the clocks of the record
    // it overwrites (update / delete / restore)": another process of the
    // shared replica wrote a register with a clock this process never
    // observed; once the feed is observed, this process's edit wins.
    for op in ["update", "delete", "restore"] {
        let dir = scratch_dir();
        let path = dir.path().join("replica.db");
        let space = id(0x5);
        let t = id(0x7);
        let mut other = DeviceStore::open(&path).unwrap();
        let mut this = DeviceStore::open(&path).unwrap();
        let node = this.load().unwrap().node;
        let mut clock = HlcClock::restore(this.load().unwrap().last_hlc);
        let since = this.local_seq().unwrap();
        // The other process's clock runs far ahead.
        let theirs = Hlc {
            wall_ms: NOW + 3_600_000,
            counter: 3,
            node,
        };
        let mut seed = create_task(t, "theirs", theirs);
        seed.push(task(t, TaskField::TrashedAt(Some(NOW)), theirs));
        other.apply_local(space, &seed, theirs).unwrap();
        for (_, c) in this.changes_since(since).unwrap().changes {
            clock.observe(c.hlc, NOW);
        }
        let hlc = clock.tick(NOW);
        assert!(hlc > theirs, "{op}");
        let edit = match op {
            "update" => title(t, "mine", hlc),
            "delete" => task(t, TaskField::Deleted(true), hlc),
            _ => task(t, TaskField::TrashedAt(None), hlc),
        };
        this.apply_local(space, std::slice::from_ref(&edit), clock.last())
            .unwrap();
        let r = replica_of(&this, space);
        assert_eq!(
            r.get(t, edit.field.key()).map(|r| &r.field),
            Some(&edit.field),
            "{op}"
        );
    }
}

/// Review M1 #2: a device whose clock ran 3 days fast stamped edits the
/// server refuses (the whole request), and fixing the clock didn't help
/// because the stored clock kept the skew. `restamp` with the server's time
/// re-stamps exactly what the server would refuse, in order, keeps what it
/// accepts, lowers the stored clock, marks a reload for other processes,
/// and the next round goes through.
#[test]
fn restamping_from_the_server_time_unblocks_a_device_that_ran_fast() {
    let mut s = setup();
    let dir = scratch_dir();
    let mut device = DeviceStore::open(&dir.path().join("replica.db")).unwrap();
    let node = device.load().unwrap().node;
    let space = s.private;
    round(&mut s.server, s.alice, &mut device, dir.path());
    // An edit within the day the server allows, then two batches 3 days
    // ahead (the second overwriting the first's title).
    let near = at(NOW + 3_600_000, node);
    let a = id(0xa1);
    device
        .apply_local(space, &create_task(a, "near", near), near)
        .unwrap();
    let fast = NOW + 3 * 86_400_000;
    let b = id(0xb1);
    let first = at(fast, node);
    device
        .apply_local(space, &create_task(b, "fast", first), first)
        .unwrap();
    let second = at(fast + 10, node);
    device
        .apply_local(space, &[title(b, "fast, renamed", second)], second)
        .unwrap();
    let (req, _) = device.sync_request(usize::MAX).unwrap();
    assert!(
        s.server.sync(s.alice, &req, NOW).is_err(),
        "the server refuses the request"
    );
    let before = device.load().unwrap();
    assert!(before.last_hlc.wall_ms >= fast);

    let restamped = device.restamp(NOW).unwrap();
    assert!(restamped > 0);
    let after = device.load().unwrap();
    assert!(
        after.last_hlc.wall_ms < NOW + 3_600_000 + 1_000,
        "the clock came back"
    );
    assert!(after.local_seq > before.local_seq);
    let feed = device.changes_since(before.local_seq).unwrap();
    assert!(feed.reload, "other processes reload");
    // Only the refused stamps changed, the near one stayed, the order holds.
    let outbox = device.outbox(usize::MAX).unwrap();
    assert!(outbox.iter().all(|e| !e.change.drifted(NOW)));
    let stamp_of = |t: Id, f: &str| {
        outbox
            .iter()
            .filter(|e| e.change.id == t && e.change.field.key().name == f)
            .map(|e| e.change.hlc)
            .max()
            .unwrap()
    };
    assert_eq!(stamp_of(a, "title"), near);
    assert!(stamp_of(b, "title") > stamp_of(b, "created_at"));
    assert!(stamp_of(b, "created_at") > near);
    let replica = replica_of(&device, space);
    let register = replica
        .get(b, Field::Task(TaskField::Title(String::new())).key())
        .unwrap();
    assert_eq!(
        register.field,
        Field::Task(TaskField::Title("fast, renamed".into()))
    );
    assert_eq!(
        register.hlc,
        stamp_of(b, "title"),
        "register and change agree"
    );
    // Nothing left to re-stamp.
    assert_eq!(device.restamp(NOW).unwrap(), 0);

    let (resp, _) = round(&mut s.server, s.alice, &mut device, dir.path());
    assert!(resp.spaces.iter().all(|sp| !sp.forbidden));
    assert!(device.outbox(usize::MAX).unwrap().is_empty());
    let on_server = s.server.space_replica(space).unwrap().materialize();
    assert_eq!(on_server.tasks[&b].title, "fast, renamed");
    assert_eq!(on_server.tasks[&a].title, "near");
}

#[test]
fn the_cursor_moves_only_with_a_durable_apply() {
    // syncer.test.ts:869 "waits for durable download apply before
    // acknowledging the server": a response whose apply fails leaves both
    // the replica and the cursor where they were.
    let dir = scratch_dir();
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    store
        .apply_response(
            &response("srv", "data", vec![pulled(space, 4, vec![])]),
            at(NOW, 1),
            dir.path(),
        )
        .unwrap();
    let before = store.load().unwrap();
    let broken = response(
        "srv",
        "data",
        vec![pulled(space, u64::MAX, create_task(id(7), "x", at(NOW, 4)))],
    );
    assert!(
        store
            .apply_response(&broken, at(NOW, 1), dir.path())
            .is_err()
    );
    assert_eq!(store.load().unwrap(), before);
}

#[test]
fn sync_requests_carry_every_known_space_and_the_outbox() {
    let dir = scratch_dir();
    let (a, b, c) = (id(0x5), id(0x6), id(0x7));
    let mut store = DeviceStore::open_in_memory().unwrap();
    let node = store.load().unwrap().node;
    store
        .apply_response(
            &response(
                "srv",
                "data",
                vec![pulled(a, 4, vec![]), pulled(b, 2, vec![])],
            ),
            at(NOW, 1),
            dir.path(),
        )
        .unwrap();
    store
        .apply_local(c, &[title(id(1), "x", at(NOW, 1))], at(NOW, 1))
        .unwrap();
    store
        .apply_local(
            b,
            &[title(id(2), "y", at(NOW, 1)), title(id(3), "z", at(NOW, 1))],
            at(NOW, 1),
        )
        .unwrap();
    let (req, up_to) = store.sync_request(2).unwrap();
    assert_eq!(req.node, node);
    assert_eq!(
        (req.server_id.as_str(), req.dataset_id.as_str()),
        ("srv", "data")
    );
    let summary: Vec<_> = req
        .spaces
        .iter()
        .map(|s| (s.space, s.cursor, s.changes.len()))
        .collect();
    assert_eq!(summary, vec![(a, 4, 0), (b, 2, 1), (c, 0, 1)]);
    assert_eq!(up_to, Some(store.outbox(2).unwrap()[1].id));
    let (empty, none) = DeviceStore::open_in_memory()
        .unwrap()
        .sync_request(10)
        .unwrap();
    assert!(empty.spaces.is_empty() && none.is_none());
}

#[test]
fn export_unsynced_keeps_the_outbox() {
    let dir = scratch_dir();
    let mut store = DeviceStore::open_in_memory().unwrap();
    assert_eq!(store.export_unsynced(dir.path()).unwrap(), None);
    store
        .apply_local(id(5), &[title(id(1), "x", at(NOW, 1))], at(NOW, 1))
        .unwrap();
    let (p1, n) = store.export_unsynced(dir.path()).unwrap().unwrap();
    let (p2, _) = store.export_unsynced(dir.path()).unwrap().unwrap();
    assert_eq!(n, 1);
    assert_ne!(p1, p2, "a second export never overwrites the first");
    assert_eq!(store.outbox(10).unwrap().len(), 1);
}

#[test]
fn templates_round_trip_through_the_store() {
    let space = id(0x5);
    let mut store = DeviceStore::open_in_memory().unwrap();
    let tpl = id(0x77);
    let start = iwilldo_domain::LocalDate::from_ymd(2026, 12, 1).unwrap();
    let c = Change {
        id: tpl,
        field: Field::Template(TemplateField::Start(start)),
        hlc: at(NOW, 1),
    };
    store
        .apply_local(space, std::slice::from_ref(&c), at(NOW, 1))
        .unwrap();
    assert_eq!(replica_of(&store, space).to_changes(), vec![c]);
}
