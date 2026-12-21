//! Device clocks set days wrong, either way (review M1 #2, M2 #5), against
//! the real server: everything still syncs and converges, and the device
//! says its clock is off.

use iwilldo_core::view_model::SyncState;
use iwilldo_testkit::TestEnv;

const DAY_MS: i64 = 86_400_000;

/// A device 3 days fast: its first push is refused (`clock_drift`), it
/// re-stamps from the server's time and retries; later edits sync at once.
#[test]
fn a_device_clock_days_fast_syncs_after_restamping() {
    let env = TestEnv::start();
    // Its first sync (at sign-in) pushes its inbox, stamped 3 days ahead.
    let fast = env.device_with_clock("alice", "fast", 3 * DAY_MS);
    let vm = fast.view();
    assert_eq!(vm.sync.state, SyncState::Idle, "{:?}", vm.sync);
    assert!(
        vm.toast
            .as_ref()
            .is_some_and(|t| t.message.contains("clock is 72 hours ahead")),
        "{:?}",
        vm.toast
    );
    let right = env.device("alice", "right");
    fast.capture("From the future");
    fast.sync();
    assert_eq!(fast.view().sync.state, SyncState::Idle);
    fast.capture("Also from the future");
    env.converge(&[&fast, &right]);
    assert!(right.all_titles().contains("From the future"));
    assert!(right.all_titles().contains("Also from the future"));
    // An edit on the right device after both wins: the fast one's stamps
    // are no longer days ahead.
    right.rename("From the future", "Renamed on time");
    env.converge(&[&fast, &right]);
    assert!(fast.all_titles().contains("Renamed on time"));
}

/// A device 3 days slow: it observes real stamps, its own edits still
/// commit and sync, and it says its clock is behind.
#[test]
fn a_device_clock_days_slow_edits_syncs_and_says_so() {
    let env = TestEnv::start();
    let right = env.device("alice", "right");
    let slow = env.device_with_clock("alice", "slow", -3 * DAY_MS);
    right.capture("On time");
    env.converge(&[&right, &slow]);
    assert!(
        slow.view()
            .toast
            .as_ref()
            .is_some_and(|t| t.message.contains("clock is 72 hours behind")),
        "{:?}",
        slow.view().toast
    );
    slow.capture("From the past");
    slow.rename("On time", "Renamed by the slow one");
    env.converge(&[&right, &slow]);
    assert!(right.all_titles().contains("From the past"));
    assert!(right.all_titles().contains("Renamed by the slow one"));
}
