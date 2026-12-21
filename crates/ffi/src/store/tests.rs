//! Every `StoreOperation` reaches `DeviceStore` and comes back in the core's
//! types; the replica survives reopening; an unusable file answers errors.

use iwilldo_domain::{Field, FolderField, Id, Member, Role, SpaceId, SpaceInfo};
use iwilldo_sync::{API_VERSION, Change, Hlc, SpaceSyncResponse, SyncResponse};

use super::*;

fn id(n: u8) -> Id {
    Id::v7(1_700_000_000_000 + u64::from(n), [n; 10])
}

fn loaded(result: StoreResult) -> Snapshot {
    match result {
        StoreResult::Loaded(s) => *s,
        other => panic!("expected a snapshot, got {other:?}"),
    }
}

fn hlc(node: u64, wall_ms: i64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 0,
        node,
    }
}

/// A folder title written by `node` at `wall_ms`.
fn title(folder: Id, text: &str, stamp: Hlc) -> Change {
    Change {
        id: folder,
        field: Field::Folder(FolderField::Title(text.to_owned())),
        hlc: stamp,
    }
}

fn response(space: SpaceId, cursor: u64, changes: Vec<Change>, dataset: &str) -> SyncResponse {
    SyncResponse {
        server_id: "server-1".to_owned(),
        dataset_id: dataset.to_owned(),
        spaces: vec![SpaceSyncResponse {
            space,
            cursor,
            changes,
            forbidden: false,
        }],
        memberships: vec![SpaceInfo {
            id: space,
            name: "Personal".to_owned(),
            members: vec![Member {
                user: id(90),
                role: Role::Owner,
            }],
        }],
        profiles: Vec::new(),
        agents: Vec::new(),
    }
}

fn apply_response(store: &mut Store, response: SyncResponse, last_hlc: Hlc) -> ResponseOutcome {
    match store.execute(&StoreOperation::ApplyResponse {
        response: Box::new(response),
        last_hlc,
    }) {
        StoreResult::Responded(outcome) => outcome,
        other => panic!("expected an outcome, got {other:?}"),
    }
}

#[test]
fn every_operation_reaches_the_device_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/dir/iwilldo.db");
    let files = dir.path().join("files");
    let mut store = Store::open(&path, &files);
    let first = loaded(store.execute(&StoreOperation::Load));
    assert_ne!(first.node, 0);
    assert!(first.spaces.is_empty());
    assert_eq!(first.outbox_len, 0);

    // A space arrives with the first response.
    let space = id(1);
    let outcome = apply_response(
        &mut store,
        response(space, 3, Vec::new(), "dataset-1"),
        first.last_hlc,
    );
    assert_eq!(outcome, ResponseOutcome::default());

    // A local edit: merged, queued, the feed moves.
    let mine = hlc(first.node, 2_000);
    let edit = title(id(2), "Home", mine);
    let StoreResult::Applied(seq) = store.execute(&StoreOperation::ApplyLocal {
        space,
        changes: vec![edit.clone()],
        last_hlc: mine,
    }) else {
        panic!("applied");
    };
    assert!(seq > first.local_seq);
    let StoreResult::Outbox(outbox) = store.execute(&StoreOperation::Outbox { limit: 10 }) else {
        panic!("an outbox");
    };
    assert_eq!(outbox.len(), 1);
    assert_eq!((outbox[0].1, &outbox[0].2), (space, &edit));

    // The sync request is built from the file: cursor, ids, the outbox.
    let StoreResult::Request(request, last) =
        store.execute(&StoreOperation::SyncRequest { limit: 500 })
    else {
        panic!("a request");
    };
    assert_eq!(request.api_version, API_VERSION);
    assert_eq!(request.node, first.node);
    assert_eq!(
        (request.server_id.as_str(), request.dataset_id.as_str()),
        ("server-1", "dataset-1")
    );
    assert_eq!(request.spaces.len(), 1);
    assert_eq!(
        (request.spaces[0].space, request.spaces[0].cursor),
        (space, 3)
    );
    assert_eq!(request.spaces[0].changes, std::slice::from_ref(&edit));
    assert_eq!(last, Some(outbox[0].0));

    // The response is applied, then the batch acked.
    let theirs = title(id(3), "Work", hlc(99, 3_000));
    apply_response(
        &mut store,
        response(space, 5, vec![theirs.clone()], "dataset-1"),
        mine,
    );
    assert_eq!(
        store.execute(&StoreOperation::Ack {
            up_to: last.unwrap()
        }),
        StoreResult::Done
    );
    let StoreResult::Outbox(outbox) = store.execute(&StoreOperation::Outbox { limit: 10 }) else {
        panic!("an outbox");
    };
    assert!(outbox.is_empty());

    // Another process reads what was written since its local_seq.
    let StoreResult::Feed(now_seq, changes, reload, _) =
        store.execute(&StoreOperation::ChangesSince { local_seq: seq })
    else {
        panic!("a feed");
    };
    assert!(now_seq > seq);
    assert!(!reload);
    assert_eq!(changes, [(space, theirs.clone())]);

    assert_eq!(
        store.execute(&StoreOperation::SetPref {
            key: "theme".to_owned(),
            value: "dark".to_owned(),
        }),
        StoreResult::Done
    );
    drop(store);

    // Reopened: everything came from the file.
    let mut reopened = Store::open(&path, &files);
    let again = loaded(reopened.execute(&StoreOperation::Load));
    assert_eq!(again.node, first.node);
    assert_eq!(again.server_id, "server-1");
    assert_eq!(again.dataset_id, "dataset-1");
    assert_eq!(again.spaces[&space].0, 5);
    let mut held = again.spaces[&space].1.to_changes();
    held.sort_by_key(|c| c.hlc.wall_ms);
    assert_eq!(held, [edit, theirs]);
    assert_eq!(again.memberships.len(), 1);
    assert_eq!(again.prefs.get("theme").map(String::as_str), Some("dark"));

    // Reset (sign-out): the replica goes, the node and the prefs stay, and
    // the answer is a fresh load.
    let reset = loaded(reopened.execute(&StoreOperation::Reset));
    assert_eq!(reset.node, first.node);
    assert!(reset.spaces.is_empty());
    assert!(reset.memberships.is_empty());
    assert_eq!(reset.server_id, "");
    assert_eq!(reset.prefs.get("theme").map(String::as_str), Some("dark"));
    // Other processes see the reset as a reload marker.
    let StoreResult::Feed(_, _, reload, _) =
        reopened.execute(&StoreOperation::ChangesSince { local_seq: seq })
    else {
        panic!("a feed");
    };
    assert!(reload);
}

#[test]
fn a_new_dataset_exports_unsynced_changes_into_the_files_dir() {
    let dir = tempfile::tempdir().unwrap();
    let files = dir.path().join("files/not/yet/there");
    let mut store = Store::open(&dir.path().join("iwilldo.db"), &files);
    let first = loaded(store.execute(&StoreOperation::Load));
    let space = id(1);
    apply_response(
        &mut store,
        response(space, 1, Vec::new(), "dataset-1"),
        first.last_hlc,
    );
    let mine = hlc(first.node, 2_000);
    store.execute(&StoreOperation::ApplyLocal {
        space,
        changes: vec![title(id(2), "Unsynced", mine)],
        last_hlc: mine,
    });

    // The server's data was replaced (`import-wbd`): the outbox is exported
    // before the replica is replaced.
    let outcome = apply_response(
        &mut store,
        response(space, 0, Vec::new(), "dataset-2"),
        mine,
    );
    assert!(outcome.dataset_changed);
    let (path, count) = outcome.exported.expect("an export");
    assert_eq!(count, 1);
    assert!(
        std::path::Path::new(&path).starts_with(&files),
        "{path} is in the files dir"
    );
    assert!(std::fs::read_to_string(&path).unwrap().contains("Unsynced"));
    let after = loaded(store.execute(&StoreOperation::Load));
    assert_eq!(after.dataset_id, "dataset-2");
    assert_eq!(after.outbox_len, 0);
}

#[test]
fn an_unopenable_store_answers_errors() {
    let dir = tempfile::tempdir().unwrap();
    // A directory where the database file should be.
    let mut store = Store::open(dir.path(), dir.path());
    for op in [
        StoreOperation::Load,
        StoreOperation::SetPref {
            key: "k".to_owned(),
            value: "v".to_owned(),
        },
        StoreOperation::SyncRequest { limit: 1 },
        StoreOperation::Reset,
    ] {
        assert!(
            matches!(store.execute(&op), StoreResult::Error(_)),
            "{op:?}"
        );
    }
}

#[test]
fn an_invalid_local_change_is_an_error_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("iwilldo.db"), dir.path());
    let first = loaded(store.execute(&StoreOperation::Load));
    let space = id(1);
    apply_response(
        &mut store,
        response(space, 1, Vec::new(), "dataset-1"),
        first.last_hlc,
    );
    let mine = hlc(first.node, 2_000);
    // Titles are bounded (PLAN §3 validation).
    let result = store.execute(&StoreOperation::ApplyLocal {
        space,
        changes: vec![title(id(2), &"x".repeat(100_000), mine)],
        last_hlc: mine,
    });
    assert!(matches!(result, StoreResult::Error(_)), "{result:?}");
    assert_eq!(loaded(store.execute(&StoreOperation::Load)).outbox_len, 0);
}
