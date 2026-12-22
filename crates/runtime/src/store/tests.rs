//! The `Store` handler against a real `DeviceStore` file: every operation's
//! answer, and the change signal the watcher relies on.

use iwilldo_core::effects::{StoreOperation, StoreResult};
use iwilldo_domain::{Field, Home, Id, SpaceId, TaskField};
use iwilldo_sync::{Change, Hlc, SpaceSyncResponse, SyncResponse};

use super::StoreHandler;

const NOW: i64 = 1_800_000_000_000;

fn id(n: u128) -> Id {
    format!("{n:032x}").parse().unwrap()
}

fn space() -> SpaceId {
    id(0x5ace)
}

fn hlc(wall_ms: i64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 0,
        node: 7,
    }
}

fn create_task(t: Id, title: &str, at: Hlc) -> Vec<Change> {
    let field = |f| Change {
        id: t,
        field: Field::Task(f),
        hlc: at,
    };
    vec![
        field(TaskField::CreatedAt(NOW)),
        field(TaskField::Title(title.into())),
        field(TaskField::Home(Home {
            section: id(0x5ec),
            key: "V".into(),
        })),
    ]
}

fn open(dir: &tempfile::TempDir) -> StoreHandler {
    StoreHandler::open(&dir.path().join("p/replica.db"), dir.path())
}

fn apply_local(store: &mut StoreHandler, t: u128, title: &str, wall: i64) -> StoreResult {
    store.execute(&StoreOperation::ApplyLocal {
        space: space(),
        changes: create_task(id(t), title, hlc(wall)),
        last_hlc: hlc(wall),
    })
}

#[test]
fn load_apply_outbox_ack() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    assert_eq!(store.error(), None);
    let StoreResult::Loaded(empty) = store.execute(&StoreOperation::Load) else {
        panic!("load");
    };
    assert!(empty.spaces.is_empty());
    assert_eq!(empty.outbox_len, 0);

    let StoreResult::Applied(seq) = apply_local(&mut store, 1, "Buy milk", NOW) else {
        panic!("apply_local");
    };
    assert!(seq > empty.local_seq);

    let StoreResult::Outbox(outbox) = store.execute(&StoreOperation::Outbox { limit: 10 }) else {
        panic!("outbox");
    };
    assert_eq!(outbox.len(), 3);
    assert!(outbox.iter().all(|(_, s, _)| *s == space()));

    let StoreResult::Request(request, last) =
        store.execute(&StoreOperation::SyncRequest { limit: 2 })
    else {
        panic!("sync_request");
    };
    assert_eq!(request.spaces.len(), 1);
    assert_eq!(request.spaces[0].changes.len(), 2);
    assert_eq!(last, Some(outbox[1].0));

    assert_eq!(
        store.execute(&StoreOperation::Ack { up_to: outbox[2].0 }),
        StoreResult::Done
    );
    let StoreResult::Loaded(snapshot) = store.execute(&StoreOperation::Load) else {
        panic!("load");
    };
    assert_eq!(snapshot.outbox_len, 0);
    assert_eq!(snapshot.local_seq, seq);
    let (cursor, replica) = &snapshot.spaces[&space()];
    assert_eq!(*cursor, 0);
    assert_eq!(
        replica
            .materialize()
            .tasks
            .get(&id(1))
            .map(|t| t.title.clone()),
        Some("Buy milk".into())
    );
}

#[test]
fn prefs_feed_and_reset() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    assert_eq!(
        store.execute(&StoreOperation::SetPref {
            key: "theme".into(),
            value: "dark".into()
        }),
        StoreResult::Done
    );
    apply_local(&mut store, 1, "one", NOW);
    apply_local(&mut store, 2, "two", NOW + 1);

    let StoreResult::Feed(seq, changes, reload, _) =
        store.execute(&StoreOperation::ChangesSince { local_seq: 0 })
    else {
        panic!("feed");
    };
    assert!(!reload);
    assert_eq!(changes.len(), 6);
    let StoreResult::Feed(same, none, false, _) =
        store.execute(&StoreOperation::ChangesSince { local_seq: seq })
    else {
        panic!("feed");
    };
    assert_eq!((same, none.len()), (seq, 0));

    // Reset answers the fresh load: no spaces, prefs kept.
    let StoreResult::Loaded(after) = store.execute(&StoreOperation::Reset) else {
        panic!("reset");
    };
    assert!(after.spaces.is_empty());
    assert_eq!(after.prefs.get("theme").map(String::as_str), Some("dark"));
    let StoreResult::Feed(_, changes, reload, _) =
        store.execute(&StoreOperation::ChangesSince { local_seq: seq })
    else {
        panic!("feed");
    };
    assert!(reload && changes.is_empty());
}

#[test]
fn apply_response_merges_and_exports_on_a_new_dataset() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let response = |dataset: &str, changes: Vec<Change>| {
        Box::new(SyncResponse {
            server_id: "server-a".into(),
            dataset_id: dataset.into(),
            spaces: vec![SpaceSyncResponse {
                space: space(),
                cursor: 5,
                changes,
                forbidden: false,
            }],
            memberships: Vec::new(),
            profiles: Vec::new(),
            agents: Vec::new(),
        })
    };
    let StoreResult::Responded(outcome) = store.execute(&StoreOperation::ApplyResponse {
        response: response("data-1", create_task(id(9), "from the server", hlc(NOW))),
        last_hlc: hlc(NOW),
    }) else {
        panic!("apply_response");
    };
    assert!(!outcome.dataset_changed && outcome.exported.is_none());

    // An unsynced local edit, then the dataset is replaced: it is exported
    // to the files dir and the replica pulls the new data.
    apply_local(&mut store, 1, "unsynced", NOW + 10);
    let StoreResult::Responded(outcome) = store.execute(&StoreOperation::ApplyResponse {
        response: response("data-2", create_task(id(10), "new dataset", hlc(NOW + 20))),
        last_hlc: hlc(NOW + 20),
    }) else {
        panic!("apply_response");
    };
    assert!(outcome.dataset_changed);
    let (path, count) = outcome.exported.expect("exported");
    assert_eq!(count, 3);
    assert!(path.starts_with(&*dir.path().to_string_lossy()), "{path}");
    assert!(std::path::Path::new(&path).exists());
    let StoreResult::Loaded(snapshot) = store.execute(&StoreOperation::Load) else {
        panic!("load");
    };
    let tasks = snapshot.spaces[&space()].1.materialize().tasks;
    assert!(tasks.contains_key(&id(10)) && !tasks.contains_key(&id(1)));
    assert_eq!(snapshot.dataset_id, "data-2");
}

#[test]
fn invalid_changes_are_errors_not_panics() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(&dir);
    let mut changes = create_task(id(1), "x", hlc(NOW));
    changes[1].field = Field::Task(TaskField::Title("t".repeat(5000)));
    let result = store.execute(&StoreOperation::ApplyLocal {
        space: space(),
        changes,
        last_hlc: hlc(NOW),
    });
    assert!(matches!(result, StoreResult::Error(_)), "{result:?}");
}

#[test]
fn an_unopenable_replica_answers_errors() {
    let dir = tempfile::tempdir().unwrap();
    // A directory where the file should be.
    let replica = dir.path().join("replica.db");
    std::fs::create_dir(&replica).unwrap();
    let mut store = StoreHandler::open(&replica, dir.path());
    assert!(store.error().is_some());
    assert!(matches!(
        store.execute(&StoreOperation::Load),
        StoreResult::Error(m) if m.contains("can't be opened")
    ));
    assert!(!store.foreign_commit());
}

#[test]
fn foreign_commit_follows_local_seq() {
    let dir = tempfile::tempdir().unwrap();
    let mut ours = open(&dir);
    let mut theirs = open(&dir);
    assert!(!ours.foreign_commit());

    apply_local(&mut theirs, 1, "theirs", NOW);
    assert!(ours.foreign_commit(), "another process wrote");
    assert!(!ours.foreign_commit(), "reported once");

    // Our own writes are reported too; the core re-reads them harmlessly.
    apply_local(&mut ours, 2, "ours", NOW + 1);
    assert!(ours.foreign_commit());

    // Writes that don't touch the feed don't wake anyone.
    theirs.execute(&StoreOperation::SetPref {
        key: "k".into(),
        value: "v".into(),
    });
    assert!(!ours.foreign_commit());
}
