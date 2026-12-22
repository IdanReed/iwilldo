//! A sync round whose replica is replaced under it (M4 H1: found by the
//! testkit convergence scenario, about 1 run in 20): a round started while
//! a reload's `Store::Load` is pending gets a tag of the old replica, and
//! the reload's answer replaces the replica. Every later step of that
//! round is dropped as stale; the round must not stay "running" (it did:
//! the device never synced again, "Syncing…" for good).

use iwilldo_core::data::{self, testing::*};
use iwilldo_core::effects::{StoreOperation, StoreResult};
use iwilldo_core::event::{AppEvent, Event, SettingsEvent};
use iwilldo_core::view_model::SyncState;
use iwilldo_domain::SpaceId;

const SYNC_URL: &str = "https://iwilldo.svc.idanreed.com/api/v1/sync";

fn personal() -> SpaceId {
    fixture_id(0x5_0001)
}

fn sync_posts(shell: &Shell) -> usize {
    shell.http_log.iter().filter(|r| r.url == SYNC_URL).count()
}

/// Answers the first parked Store request whose operation `is`, then
/// settles (the others stay parked).
fn answer_one(shell: &mut Shell, is: impl Fn(&StoreOperation) -> bool) -> StoreResult {
    let i = shell
        .parked_store
        .iter()
        .position(|r| is(&r.operation))
        .expect("a parked store request of that kind");
    let mut request = shell.parked_store.remove(i);
    let output = shell.store.handle(&request.operation);
    request
        .resolve(output.clone())
        .expect("store request resolves");
    shell.settle();
    output
}

#[test]
fn a_round_started_during_a_reload_isnt_orphaned() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .signed_in()
        .start();
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);

    // Another process left a reload point (it saw new server-owned data):
    // this one reads the feed, which says reload.
    shell.store.reload_seq = shell.store.local_seq + 1;
    shell.store.local_seq += 1;
    shell.park_store = true;
    shell.send(Event::App(AppEvent::ReplicaChanged));
    answer_one(&mut shell, |op| {
        matches!(op, StoreOperation::ChangesSince { .. })
    });
    assert!(
        shell
            .parked_store
            .iter()
            .any(|r| r.operation == StoreOperation::Load),
        "the reload's Load is pending"
    );

    // A sync starts meanwhile (a hint, the user): its request is built
    // after the reload's Load in the store's order.
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    assert!(
        shell
            .parked_store
            .iter()
            .any(|r| matches!(r.operation, StoreOperation::SyncRequest { .. }))
    );
    answer_one(&mut shell, |op| *op == StoreOperation::Load);
    shell.resolve_store();
    shell.serve(&mut server);

    // The round went on (again, for the new replica) and finished.
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::Idle, "{sync:?}");
    let posts = sync_posts(&shell);
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    assert_eq!(sync_posts(&shell), posts + 1, "the next sync runs");
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}
