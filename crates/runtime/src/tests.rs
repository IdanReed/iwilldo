//! Runtime tests: real threads, a real replica file, the real core. Two
//! runtimes in one process stand in for two processes (each has its own
//! connection); the multi-process test lives in `iwilldo-tui`, next to the
//! `iwilldo` binary, and sync against the real server in `iwilldo-testkit`.

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

use iwilldo_core::{
    Event, ViewModel,
    effects::PlatformOperation,
    event::{AppEvent, Modifiers, NavEvent, PlatformKind, PointerEvent, Source},
    view_model::RowKind,
};

use crate::{
    Options, Profile, Runtime, SessionStorage, Shell, Timers, dev::seed_local_space, random_node,
};

fn options(replica: &Path) -> Options {
    let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Tui);
    options.auth.storage = SessionStorage::memory(None);
    options.timers = Timers::Manual;
    options
}

/// A runtime on `replica` with the Inbox source selected, loaded.
fn start(replica: &Path) -> (Runtime, Receiver<ViewModel>) {
    start_with(options(replica))
}

fn start_with(options: Options) -> (Runtime, Receiver<ViewModel>) {
    let (tx, rx) = mpsc::channel();
    let runtime = Runtime::start(options, move |vm| {
        let _ = tx.send(vm);
    })
    .unwrap();
    runtime.start_core();
    runtime.send(Event::App(AppEvent::Foreground));
    runtime.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Inbox,
    }));
    runtime.flush();
    (runtime, rx)
}

/// The task titles the sources pane shows, in order.
fn titles(vm: &ViewModel) -> Vec<String> {
    vm.sources
        .lists
        .iter()
        .flat_map(|l| l.rows.iter().chain(&l.done))
        .filter(|r| r.kind == RowKind::Task)
        .map(|r| r.title.clone())
        .collect()
}

fn capture(runtime: &Runtime, text: &str) {
    runtime.send(Event::Capture { text: text.into() });
}

fn seeded() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("p/replica.db");
    seed_local_space(&replica, "Personal").unwrap();
    (dir, replica)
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
    let (rt, _rx) = start(&replica);
    assert!(rt.replica_error().is_some());
    // The core runs in memory and says so; it never stays loading.
    let vm = rt.view();
    assert_ne!(vm.phase, iwilldo_core::view_model::Phase::Loading);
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

#[test]
fn a_fresh_signed_out_replica_welcomes() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _rx) = start(&dir.path().join("replica.db"));
    assert_eq!(rt.view().phase, iwilldo_core::view_model::Phase::Welcome);
}

#[test]
fn captures_land_render_and_persist() {
    let (_dir, replica) = seeded();
    {
        let (rt, rx) = start(&replica);
        assert_eq!(rt.view().space.unwrap().name, "Personal");
        capture(&rt, "Buy milk");
        capture(&rt, "Call the plumber @today !r");
        rt.flush();
        let last = rx.try_iter().last().expect("renders reached the shell");
        assert_eq!(titles(&last), ["Buy milk", "Call the plumber"]);
        assert_eq!(
            last.toast.map(|t| t.message).as_deref(),
            Some("Added “Call the plumber”")
        );
    }
    // A new process loads them from the file.
    let (rt, _rx) = start(&replica);
    let vm = rt.view();
    assert_eq!(titles(&vm), ["Buy milk", "Call the plumber"]);
    let today: Vec<&str> = vm
        .plan
        .days
        .iter()
        .filter(|d| d.is_today)
        .flat_map(|d| &d.list.rows)
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(today, ["Call the plumber"]);
}

#[test]
fn another_runtimes_write_is_seen_within_a_second() {
    let (_dir, replica) = seeded();
    let (watcher, rx) = start(&replica);
    let (writer, _wrx) = start(&replica);
    for i in 0..5 {
        let title = format!("from elsewhere {i}");
        let t0 = Instant::now();
        capture(&writer, &title);
        loop {
            let vm = rx
                .recv_timeout(Duration::from_secs(1).saturating_sub(t0.elapsed()))
                .unwrap_or_else(|_| panic!("{title} not seen within 1 s"));
            if titles(&vm).contains(&title) {
                break;
            }
        }
    }
    // Both processes show the same list, in the same order.
    writer.flush();
    watcher.flush();
    assert_eq!(titles(&watcher.view()), titles(&writer.view()));
}

#[test]
fn concurrent_writers_on_one_replica_converge() {
    let (_dir, replica) = seeded();
    let (a, _arx) = start(&replica);
    let (b, _brx) = start(&replica);
    for i in 0..20 {
        capture(&a, &format!("a{i}"));
        capture(&b, &format!("b{i}"));
    }
    a.flush();
    b.flush();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut expected: Vec<String> = (0..20)
        .flat_map(|i| [format!("a{i}"), format!("b{i}")])
        .collect();
    expected.sort();
    loop {
        let mut seen_a = titles(&a.view());
        let mut seen_b = titles(&b.view());
        seen_a.sort();
        seen_b.sort();
        if seen_a == expected && seen_b == expected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "not converged: a has {}, b has {}",
            seen_a.len(),
            seen_b.len()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        titles(&a.view()),
        titles(&b.view()),
        "same order everywhere"
    );
    // And the file holds all 40.
    drop((a, b));
    let (fresh, _rx) = start(&replica);
    assert_eq!(titles(&fresh.view()).len(), 40);
}

/// A shell recording `Platform` requests, performing `CloseWindow` and
/// `CopyText` itself.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<PlatformOperation>>>);

impl Shell for Recorder {
    fn render(&mut self, _: ViewModel) {}

    fn platform(&mut self, operation: &PlatformOperation) -> bool {
        self.0.lock().unwrap().push(operation.clone());
        matches!(
            operation,
            PlatformOperation::CloseWindow | PlatformOperation::CopyText { .. }
        )
    }
}

#[test]
fn platform_requests_go_to_the_shell_first() {
    let (_dir, replica) = seeded();
    let recorder = Recorder::default();
    let rt = Runtime::start(options(&replica), recorder.clone()).unwrap();
    rt.start_core();
    rt.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Inbox,
    }));
    rt.flush();
    capture(&rt, "Copy me");
    rt.flush();
    let row = rt.view().sources.lists[0].rows[0].row.clone();
    rt.send(Event::Pointer(PointerEvent::Click {
        row,
        modifiers: Modifiers::default(),
    }));
    rt.send(Event::Command {
        command: iwilldo_core::CommandId::Copy,
    });
    rt.flush();
    let seen = recorder.0.lock().unwrap().clone();
    assert!(
        seen.contains(&PlatformOperation::CopyText {
            text: "Copy me".into()
        }),
        "{seen:?}"
    );
}

#[test]
fn a_capture_only_process_closes_after_capturing() {
    let (_dir, replica) = seeded();
    let recorder = Recorder::default();
    let mut opts = options(&replica);
    opts.capture_only = true;
    let rt = Runtime::start(opts, recorder.clone()).unwrap();
    rt.start_core();
    rt.flush();
    capture(&rt, "Quick one #Inbox");
    rt.flush_store();
    rt.flush();
    assert!(
        recorder
            .0
            .lock()
            .unwrap()
            .contains(&PlatformOperation::CloseWindow)
    );
    drop(rt);
    let (rt, _rx) = start(&replica);
    assert_eq!(titles(&rt.view()), ["Quick one"]);
}

#[test]
fn manual_timers_wait_to_be_fired() {
    let (_dir, replica) = seeded();
    let (rt, _rx) = start(&replica);
    let held = rt.held_timers();
    assert!(!held.is_empty(), "the core arms its clock tick at least");
    let fired = rt.fire_timers();
    assert_eq!(fired, held);
    rt.flush();
}
