//! Runtime tests: real threads, a real replica file. Two runtimes in one
//! process stand in for two processes (each has its own connection); the
//! multi-process test lives in `iwilldo-tui`, next to the `iwilldo` binary.

use std::path::Path;

use iwilldo_core::event::PlatformKind;

use crate::{Options, Profile, Runtime, SessionStorage, Timers, random_node};

fn options(replica: &Path) -> Options {
    let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Tui);
    options.auth.storage = SessionStorage::memory(None);
    options.timers = Timers::Manual;
    options
}

#[test]
fn process_nodes_are_random_and_valid() {
    let a = random_node();
    let b = random_node();
    assert_ne!(a, b);
    for node in [a, b] {
        assert!(node > 0 && node < 1 << 63);
    }
}

#[test]
fn the_platform_info_describes_this_process() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("p/replica.db");
    let mut opts = options(&replica);
    opts.capture_only = true;
    opts.debug = true;
    let a = Runtime::start(opts.clone(), |_| {}).unwrap();
    let b = Runtime::start(opts, |_| {}).unwrap();
    assert_eq!(a.replica_error(), None);
    assert_eq!(a.watcher_degraded(), None);
    let info = a.platform();
    assert_eq!(info.kind, PlatformKind::Tui);
    assert!(info.capture_only && info.debug);
    assert_eq!(Path::new(&info.files_dir), dir.path().join("p"));
    assert_ne!(
        info.process_node,
        b.platform().process_node,
        "each process mints its own ids"
    );
}

#[test]
fn an_unopenable_replica_is_reported_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    std::fs::create_dir(&replica).unwrap();
    let rt = Runtime::start(options(&replica), |_| {}).unwrap();
    assert!(rt.replica_error().is_some());
    rt.flush();
}

#[test]
fn sync_lock_is_single_flight_per_replica_dir() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("replica.db");
    let a = Runtime::start(options(&replica), |_| {}).unwrap();
    let b = Runtime::start(options(&replica), |_| {}).unwrap();
    let held = a.try_sync_lock().unwrap().expect("free");
    assert!(b.try_sync_lock().unwrap().is_none());
    drop(held);
    assert!(b.try_sync_lock().unwrap().is_some());
}
