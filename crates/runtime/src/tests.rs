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

/// `fire_due_timers` fires only what the (manual) clock says is due: the
/// minute tick after a minute, the midnight timer once the clock passed
/// local midnight in the clock's zone, whose offset follows the reading.
#[test]
fn manual_timers_fire_when_the_clock_says_so() {
    use crate::{Clock, ManualClock};
    const HOUR: i64 = 3_600_000;
    let (_dir, replica) = seeded();
    // 22:00 UTC, in a zone 2 h east (00:00 the next day there)... until
    // 23:00 UTC, when it moves to 3 h east.
    let switch = 23 * HOUR;
    let zone: crate::time::Zone = Arc::new(move |ms| if ms < switch { 2 * HOUR } else { 3 * HOUR });
    let clock = ManualClock::in_zone(22 * HOUR - 1_000, zone);
    assert_eq!(clock.offset_ms(), 2 * HOUR);
    let mut options = options(&replica);
    options.clock = Clock::Manual(clock.clone());
    let (rt, _rx) = start_with(options);
    assert_eq!(
        rt.fire_due_timers(),
        Vec::<u64>::new(),
        "nothing is due yet"
    );
    // 2 s later: local midnight (+1 s margin) has passed; the tick hasn't.
    clock.advance(Duration::from_secs(2));
    assert_eq!(rt.fire_due_timers(), [2_000]);
    rt.flush();
    clock.advance(Duration::from_secs(60));
    assert_eq!(rt.fire_due_timers(), [60_000], "the minute tick");
    rt.flush();
    clock.set(switch + 1);
    assert_eq!(
        clock.offset_ms(),
        3 * HOUR,
        "the zone's offset at the reading"
    );
    assert_eq!(Clock::Manual(clock.clone()).now(), (switch + 1, 3 * HOUR));
}

/// A laptop asleep over midnight: its timers wait on the monotonic clock,
/// which stops while it sleeps, so a midnight timer armed at 23:00 for an
/// hour would fire an hour after it wakes at 07:00. An unfocused window
/// (no tick, no focus event) must still move Today within seconds of the
/// wall clock passing the timer's time. The manual clock stands in for the
/// wall clock jumping on resume.
#[test]
fn real_timers_follow_the_wall_clock_across_a_sleep() {
    use crate::{Clock, ManualClock};
    const HOUR: i64 = 3_600_000;
    let (_dir, replica) = seeded();
    let day = iwilldo_domain::LocalDate::from_ymd(2027, 1, 14).unwrap();
    let clock = ManualClock::new(day.utc_midnight_ms() + 23 * HOUR, 0);
    let mut options = options(&replica);
    options.clock = Clock::Manual(clock.clone());
    options.timers = Timers::Real;
    let (rt, _rx) = start_with(options);
    rt.send(Event::App(AppEvent::Background));
    rt.flush();
    assert!(
        rt.view().widget.title.contains("14 Jan"),
        "{}",
        rt.view().widget.title
    );
    // Asleep until 07:00.
    clock.set(day.utc_midnight_ms() + 31 * HOUR);
    let woke = Instant::now();
    let mut title = String::new();
    while woke.elapsed() < Duration::from_secs(15) {
        title = rt.view().widget.title;
        if title.contains("15 Jan") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        title.contains("15 Jan"),
        "Today hasn't moved {:?} after waking: {title}",
        woke.elapsed()
    );
    let took = woke.elapsed();
    eprintln!("Today moved {took:?} after waking");
    // The timer thread looks at the wall clock every WALL_CHECK.
    assert!(
        took <= crate::time::WALL_CHECK + Duration::from_secs(2),
        "{took:?}"
    );
}

type Syncs = Arc<Mutex<Vec<iwilldo_sync::SyncRequest>>>;

/// Reads one HTTP request: (head, lowercased; body).
fn read_request(stream: &mut std::net::TcpStream) -> Option<(String, Vec<u8>)> {
    use std::io::Read;
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let head_end = loop {
        let n = stream.read(&mut buf).ok().filter(|n| *n > 0)?;
        data.extend_from_slice(&buf[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_lowercase();
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    while data.len() < head_end + length {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => data.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    Some((head, data[head_end..].to_vec()))
}

/// A stand-in sync server: answers `POST /api/v1/sync` with an empty pull
/// for every requested space (recording each request), anything else 404.
fn fake_sync_server(space: iwilldo_domain::SpaceId) -> (String, Syncs) {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let syncs = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&syncs);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let Some((head, body)) = read_request(&mut stream) else {
                continue;
            };
            let (status, answer) = if head.starts_with("post /api/v1/sync") {
                let request: iwilldo_sync::SyncRequest = serde_json::from_slice(&body).unwrap();
                let response = iwilldo_sync::SyncResponse {
                    server_id: String::new(),
                    dataset_id: String::new(),
                    spaces: request
                        .spaces
                        .iter()
                        .map(|s| iwilldo_sync::SpaceSyncResponse {
                            space: s.space,
                            cursor: s.cursor + 1,
                            changes: Vec::new(),
                            forbidden: false,
                        })
                        .collect(),
                    memberships: vec![iwilldo_domain::SpaceInfo {
                        id: space,
                        name: "Personal".into(),
                        members: Vec::new(),
                    }],
                    profiles: Vec::new(),
                    agents: Vec::new(),
                };
                log.lock().unwrap().push(request);
                (200, serde_json::to_string(&response).unwrap())
            } else {
                (
                    404,
                    r#"{"code":"not_found","message":"Not found"}"#.to_owned(),
                )
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (base, syncs)
}

/// The task titles a sync request pushes.
fn pushed_titles(request: &iwilldo_sync::SyncRequest) -> Vec<String> {
    request
        .spaces
        .iter()
        .flat_map(|s| &s.changes)
        .filter_map(|c| match &c.field {
            iwilldo_domain::Field::Task(iwilldo_domain::TaskField::Title(t)) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

/// `sync.lock` covers building the request (review M2 #8): a round waiting
/// for another process's round builds its request from the replica only
/// once it has the lock, so it sees what was written meanwhile (and, after
/// a real round, that round's cursors and acks) instead of re-sending a
/// stale batch.
#[test]
fn a_round_builds_its_request_once_it_holds_the_sync_lock() {
    let dir = tempfile::tempdir().unwrap();
    let replica = dir.path().join("p/replica.db");
    let space = seed_local_space(&replica, "Personal").unwrap();
    let (base, syncs) = fake_sync_server(space);
    {
        let mut store = iwilldo_store::DeviceStore::open(&replica).unwrap();
        store.set_pref("server_url", &base).unwrap();
    }
    // Another process's round holds the lock.
    let profile = Profile::at_replica(&replica);
    let held = crate::SyncLock::acquire(profile.replica_dir()).unwrap();

    let mut opts = options(&replica);
    opts.debug = true;
    opts.auth.storage = SessionStorage::memory(Some(iwilldo_core::effects::AuthSession {
        issuer: format!("{base}/application/o/iwilldo/"),
        client_id: "iwilldo".into(),
        token_endpoint: format!("{base}/application/o/token/"),
        access_token: "access".into(),
        refresh_token: "refresh".into(),
        expires_at: i64::MAX / 2,
        subject: "me".into(),
        username: "me".into(),
        email: "me@example.com".into(),
    }));
    let syncing = Runtime::start(opts, |_| {}).unwrap();
    // Signed in: the start syncs, and the round waits for the lock.
    syncing.start_core();
    std::thread::sleep(Duration::from_millis(300));
    assert!(syncs.lock().unwrap().is_empty(), "the round waits");

    // Meanwhile a capture lands in the shared replica.
    let mut capture_opts = options(&replica);
    capture_opts.capture_only = true;
    let adder = Runtime::start(capture_opts, |_| {}).unwrap();
    adder.start_core();
    adder.flush();
    capture(&adder, "Written while waiting");
    adder.flush_store();
    drop(adder);

    drop(held);
    syncing.flush();
    let syncs = syncs.lock().unwrap();
    assert!(!syncs.is_empty(), "the round ran");
    assert!(
        pushed_titles(&syncs[0]).contains(&"Written while waiting".to_owned()),
        "the request was built after the lock: {:?}",
        pushed_titles(&syncs[0])
    );
    assert!(
        crate::SyncLock::try_acquire(profile.replica_dir())
            .unwrap()
            .is_some(),
        "released after the round"
    );
}
