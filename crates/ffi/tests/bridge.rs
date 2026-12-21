//! Drives the FFI surface exactly as a mobile shell would — bincode bytes
//! in, `process_effects` callbacks out, `resolve` for the shell-bound
//! requests — against real SQLite files. The shell here answers `Time` with
//! a fixed clock, `Auth` from its own "secure storage", and `Http` with the
//! core's in-memory sync server (`iwilldo_core::testing::FakeServer`), so
//! every `Store` operation runs on the real worker over the real
//! `DeviceStore`: load, local edits, sync requests, responses, acks, resets.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use crux_core::bridge::{BincodeFfiFormat, EffectId, FfiFormat, Request};
use crux_http::{
    HttpError,
    protocol::{HttpRequest, HttpResponse, HttpResult},
};
use iwilldo_core::effects::{
    AuthOperation, AuthResult, AuthSession, PlatformOperation, TimeOperation, TimeResult,
    WidgetsOperation,
};
use iwilldo_core::event::{
    AppEvent, DialogEvent, DropAt, Edge, ItemRef, ListRef, NavEvent, PlatformInfo, PlatformKind,
    PointerEvent, RowRef, SettingsEvent, Source,
};
use iwilldo_core::testing::{self, FakeServer};
use iwilldo_core::view_model::{Phase, RowKind, RowVm, SyncState, TodayWidgetVm};
use iwilldo_core::{CommandId, Event, ViewModel};
use iwilldo_ffi::{CoreFfi, CruxShell, EffectFfi, seed_local_space};

/// A shell that forwards every `process_effects` call.
struct RecordingShell(Sender<Vec<u8>>);

impl CruxShell for RecordingShell {
    fn process_effects(&self, bytes: Vec<u8>) {
        let _ = self.0.send(bytes);
    }
}

fn encode<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let mut bytes = Vec::new();
    BincodeFfiFormat::serialize(&mut bytes, value).unwrap();
    bytes
}

/// Noon UTC on Sunday 2026-12-20 (the core's test day): the plan shows
/// Monday 14 to Sunday 27 December.
fn noon() -> i64 {
    testing::noon(testing::test_today())
}

const TODAY: &str = "2026-12-20";
const TOMORROW: &str = "2026-12-21";

struct Shell {
    core: CoreFfi,
    effects: Receiver<Vec<u8>>,
    files_dir: PathBuf,
    node: u64,
    renders: usize,
    /// What `Auth::Load` answers: the shell's stored session.
    session: Option<AuthSession>,
    /// Answers `Http` when set; otherwise requests wait in `http`.
    server: Option<FakeServer>,
    http: Vec<(EffectId, HttpRequest)>,
    timers: Vec<(EffectId, u64)>,
    auth_log: Vec<AuthOperation>,
    platform: Vec<PlatformOperation>,
    widgets: Vec<TodayWidgetVm>,
}

impl Shell {
    fn open(db: &Path, node: u64) -> Self {
        let (tx, effects) = channel();
        let files_dir = db.parent().unwrap().join("files");
        let core = CoreFfi::new(
            Arc::new(RecordingShell(tx)),
            db.to_str().unwrap().to_owned(),
            files_dir.to_str().unwrap().to_owned(),
        );
        Shell {
            core,
            effects,
            files_dir,
            node,
            renders: 0,
            session: None,
            server: None,
            http: Vec::new(),
            timers: Vec::new(),
            auth_log: Vec::new(),
            platform: Vec::new(),
            widgets: Vec::new(),
        }
    }

    fn signed_in(mut self, server: FakeServer) -> Self {
        self.session = Some(testing::session(noon() + 3_600_000));
        self.server = Some(server);
        self
    }

    /// What a mobile shell does on launch: `Start`, `Foreground`, then
    /// effects until the core is past loading.
    fn launch(mut self) -> Self {
        assert_eq!(self.view().phase, Phase::Loading);
        let platform = PlatformInfo {
            kind: PlatformKind::Android,
            process_node: self.node,
            files_dir: self.files_dir.to_str().unwrap().to_owned(),
            system_dark: false,
            app_version: "0.1.0".to_owned(),
            debug: true,
            capture_only: false,
        };
        self.send(&Event::App(AppEvent::Start { platform }));
        self.send(&Event::App(AppEvent::Foreground));
        self.wait("the replica loads", |vm| vm.phase != Phase::Loading);
        self
    }

    fn send(&mut self, event: &Event) {
        self.core.update(&encode(event));
    }

    fn resolve<T: serde::Serialize>(&mut self, id: EffectId, output: &T) {
        self.core.resolve(id.0, &encode(output));
    }

    /// Performs the effects that have arrived so far, waiting up to `wait`
    /// for the first.
    fn pump(&mut self, wait: Duration) {
        let mut timeout = wait;
        loop {
            let bytes = match self.effects.recv_timeout(timeout) {
                Ok(bytes) => bytes,
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => panic!("core dropped"),
            };
            let batch: Vec<Request<EffectFfi>> =
                BincodeFfiFormat::deserialize(&bytes).expect("shell-visible effects decode");
            for Request { id, effect } in batch {
                self.perform(id, effect);
            }
            timeout = Duration::ZERO;
        }
    }

    fn perform(&mut self, id: EffectId, effect: EffectFfi) {
        match effect {
            EffectFfi::Render(_) => self.renders += 1,
            EffectFfi::Time(TimeOperation::Now) => self.resolve(
                id,
                &TimeResult::Now {
                    epoch_ms: noon(),
                    utc_offset_ms: 0,
                },
            ),
            EffectFfi::Time(TimeOperation::After { millis }) => self.timers.push((id, millis)),
            EffectFfi::Auth(op) => {
                let answer = match &op {
                    AuthOperation::Load => match &self.session {
                        Some(session) => AuthResult::Session {
                            session: session.clone(),
                        },
                        None => AuthResult::None,
                    },
                    AuthOperation::Store { session } => {
                        self.session = Some(session.clone());
                        AuthResult::Done
                    }
                    AuthOperation::SignOut => {
                        self.session = None;
                        AuthResult::Done
                    }
                    AuthOperation::SignIn { .. } => AuthResult::Cancelled,
                };
                self.auth_log.push(op);
                self.resolve(id, &answer);
            }
            EffectFfi::Http(request) => match &mut self.server {
                Some(server) => {
                    let answer = server.handle(&request);
                    self.resolve(id, &answer);
                }
                None => self.http.push((id, request)),
            },
            // Notifications: performed, never resolved.
            EffectFfi::Platform(op) => self.platform.push(op),
            EffectFfi::Widgets(WidgetsOperation::Update { today }) => self.widgets.push(today),
        }
    }

    /// Pumps effects until `done` holds for the view (or fails the test).
    fn wait(&mut self, what: &str, done: impl Fn(&ViewModel) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.pump(Duration::from_millis(20));
            if done(&self.view()) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting: {what}\n{:#?}",
                self.view()
            );
        }
    }

    /// Sends `event` and performs what follows until nothing more comes.
    fn settle(&mut self, event: &Event) {
        self.send(event);
        self.pump(Duration::from_millis(200));
    }

    /// The next Http request the core makes (with no server to answer it).
    fn next_http(&mut self) -> (EffectId, HttpRequest) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.http.is_empty() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for an Http request"
            );
            self.pump(Duration::from_millis(20));
        }
        self.http.remove(0)
    }

    /// Fires every timer armed so far (the sync debounce among them).
    fn fire_timers(&mut self) {
        for (id, _) in std::mem::take(&mut self.timers) {
            self.resolve(id, &TimeResult::Elapsed);
        }
        self.pump(Duration::from_millis(200));
    }

    fn view(&self) -> ViewModel {
        BincodeFfiFormat::deserialize(&self.core.view()).unwrap()
    }

    fn capture(&mut self, text: &str) {
        self.send(&Event::Capture {
            text: text.to_owned(),
        });
        let title = text.split(" @").next().unwrap().to_owned();
        self.wait(&format!("{title} is created"), |vm| {
            vm.toast
                .as_ref()
                .is_some_and(|t| t.message.contains(&format!("“{title}”")))
        });
    }

    fn show(&mut self, source: Source) {
        let wanted = source.clone();
        self.send(&Event::Nav(NavEvent::SelectSource { source }));
        self.wait("the source is shown", |vm| vm.sources.selected == wanted);
    }
}

/// The task rows of a list (no placeholder), todo then done.
fn tasks(rows: &[RowVm], done: &[RowVm]) -> Vec<(String, bool)> {
    rows.iter()
        .chain(done)
        .filter(|r| r.kind == RowKind::Task)
        .map(|r| (r.title.clone(), r.done))
        .collect()
}

/// Whether the plan shows `date` (it is empty while no space is held).
fn has_day(vm: &ViewModel, date: &str) -> bool {
    vm.plan.days.iter().any(|d| d.date == date)
}

/// A plan day's tasks, todo then done.
fn day(vm: &ViewModel, date: &str) -> Vec<(String, bool)> {
    let day = vm
        .plan
        .days
        .iter()
        .find(|d| d.date == date)
        .unwrap_or_else(|| panic!("no day {date} in the plan"));
    tasks(&day.list.rows, &day.list.done)
}

fn row<'a>(vm: &'a ViewModel, date: &str, title: &str) -> &'a RowVm {
    let day = vm.plan.days.iter().find(|d| d.date == date).unwrap();
    day.list
        .rows
        .iter()
        .chain(&day.list.done)
        .find(|r| r.title == title)
        .unwrap_or_else(|| panic!("no {title} on {date}"))
}

/// The selected source's tasks (one list: the Inbox).
fn listed(vm: &ViewModel) -> Vec<(String, bool)> {
    vm.sources
        .lists
        .iter()
        .flat_map(|l| tasks(&l.rows, &l.done))
        .collect()
}

fn owned(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
    rows.iter().map(|(t, d)| ((*t).to_owned(), *d)).collect()
}

/// A replica with one local space (no server), as the on-device tests make.
fn seeded(dir: &Path) -> PathBuf {
    let db = dir.join("files/databases/iwilldo.db");
    let space = seed_local_space(db.to_str().unwrap().to_owned(), "Personal".to_owned());
    assert!(!space.is_empty(), "the space is seeded");
    db
}

// ───────────────────────────── lifecycle ─────────────────────────────

#[test]
fn a_fresh_device_welcomes_and_a_seeded_one_is_ready() {
    let dir = tempfile::tempdir().unwrap();
    let shell = Shell::open(&dir.path().join("empty/iwilldo.db"), 1).launch();
    assert_eq!(shell.view().phase, Phase::Welcome);
    assert_eq!(shell.auth_log, [AuthOperation::Load]);
    assert!(shell.renders > 0);
    drop(shell);

    let shell = Shell::open(&seeded(dir.path()), 2).launch();
    let vm = shell.view();
    assert_eq!(vm.phase, Phase::Ready);
    assert_eq!(vm.space.as_ref().map(|s| s.name.as_str()), Some("Personal"));
    assert_eq!(vm.plan.days.len(), 14);
    assert_eq!(vm.plan.days[0].date, "2026-12-14");
    assert!(vm.plan.days.iter().any(|d| d.is_today && d.date == TODAY));
    assert_eq!(vm.sync.state, SyncState::SignedOut);
    // The core's clock runs on shell timers (midnight, the minute tick).
    assert!(!shell.timers.is_empty());
}

#[test]
fn tasks_persist_across_cores_through_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let db = seeded(dir.path());
    let mut shell = Shell::open(&db, 1).launch();
    shell.capture("Buy milk");
    shell.capture("Call mum @today");
    let call = row(&shell.view(), TODAY, "Call mum").row.clone();
    shell.send(&Event::Pointer(PointerEvent::ToggleDone { row: call }));
    shell.wait("Call mum is done", |vm| {
        day(vm, TODAY) == owned(&[("Call mum", true)])
    });
    // Drop right away: closing must flush the queued writes.
    drop(shell);

    // A new core: the tasks can only come from the file.
    let mut shell = Shell::open(&db, 2).launch();
    assert_eq!(day(&shell.view(), TODAY), owned(&[("Call mum", true)]));
    shell.show(Source::Inbox);
    assert_eq!(
        listed(&shell.view()),
        owned(&[("Buy milk", false), ("Call mum", true)])
    );
    assert!(shell.view().toast.is_none(), "no error toast");
}

#[test]
fn a_drop_names_rows_by_id_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    let db = seeded(dir.path());
    let mut shell = Shell::open(&db, 1).launch();
    for text in ["a @today", "b @today", "x @tomorrow", "y @tomorrow"] {
        shell.capture(text);
    }
    let vm = shell.view();
    let b = row(&vm, TODAY, "b").row.clone();
    let x = row(&vm, TOMORROW, "x").row.clone();
    assert_eq!(
        b,
        RowRef {
            list: ListRef::Day {
                date: TODAY.to_owned()
            },
            item: b.item.clone(),
        }
    );
    assert!(matches!(b.item, ItemRef::Task { .. }));
    // b dragged across tomorrow's header, below x: one gesture, one event.
    shell.send(&Event::Pointer(PointerEvent::Drop {
        rows: vec![b],
        at: DropAt::Row {
            row: x,
            edge: Edge::Bottom,
        },
    }));
    shell.wait("b moved to tomorrow", |vm| {
        day(vm, TOMORROW) == owned(&[("x", false), ("b", false), ("y", false)])
    });
    let vm = shell.view();
    assert_eq!(day(&vm, TODAY), owned(&[("a", false)]));
    let toast = vm.toast.expect("a toast with Undo");
    assert!(toast.undo, "{toast:?}");

    // An empty day takes a drop on its placeholder row.
    let empty = shell.view().plan.days[0].list.rows[0].clone();
    assert_eq!(empty.kind, RowKind::Placeholder);
    let a = row(&shell.view(), TODAY, "a").row.clone();
    shell.send(&Event::Pointer(PointerEvent::Drop {
        rows: vec![a],
        at: DropAt::Row {
            row: empty.row,
            edge: Edge::Top,
        },
    }));
    shell.wait("a moved to Monday 14", |vm| {
        day(vm, "2026-12-14") == owned(&[("a", false)])
    });
    drop(shell);

    let shell = Shell::open(&db, 2).launch();
    let vm = shell.view();
    assert_eq!(day(&vm, "2026-12-14"), owned(&[("a", false)]));
    assert_eq!(day(&vm, TODAY), owned(&[]));
    assert_eq!(
        day(&vm, TOMORROW),
        owned(&[("x", false), ("b", false), ("y", false)])
    );
}

#[test]
fn undo_reverts_a_drop_through_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = seeded(dir.path());
    let mut shell = Shell::open(&db, 1).launch();
    shell.capture("a @today");
    shell.capture("x @tomorrow");
    let vm = shell.view();
    shell.send(&Event::Pointer(PointerEvent::Drop {
        rows: vec![row(&vm, TODAY, "a").row.clone()],
        at: DropAt::List {
            list: ListRef::Day {
                date: TOMORROW.to_owned(),
            },
            edge: Edge::Top,
        },
    }));
    shell.wait("a moved", |vm| {
        day(vm, TOMORROW) == owned(&[("a", false), ("x", false)])
    });
    shell.send(&Event::Command {
        command: CommandId::Undo,
    });
    shell.wait("a is back", |vm| day(vm, TODAY) == owned(&[("a", false)]));
    drop(shell);
    let shell = Shell::open(&db, 2).launch();
    assert_eq!(day(&shell.view(), TODAY), owned(&[("a", false)]));
    assert_eq!(day(&shell.view(), TOMORROW), owned(&[("x", false)]));
}

#[test]
fn many_cores_can_come_and_go() {
    let dir = tempfile::tempdir().unwrap();
    let db = seeded(dir.path());
    for n in 0..10 {
        let mut shell = Shell::open(&db, n + 1).launch();
        shell.show(Source::Inbox);
        assert_eq!(listed(&shell.view()).len(), n as usize);
        shell.capture(&format!("Task {n}"));
    }
}

#[test]
fn an_unusable_database_runs_in_memory_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    // The database path is a directory: every Store operation answers Error.
    let shell = Shell::open(dir.path(), 1).launch();
    let vm = shell.view();
    assert_ne!(vm.phase, Phase::Loading, "never stuck loading");
    let toast = vm.toast.expect("a toast");
    assert!(
        toast
            .message
            .contains("Couldn't open this device's database"),
        "{toast:?}"
    );
}

// ───────────────────────────── sync ─────────────────────────────

/// A server where the fixture user owns "Personal".
fn server() -> FakeServer {
    let mut server = FakeServer::new(noon());
    server.add_space(
        testing::fixture_id(0x7_0001),
        "Personal",
        &[testing::me_id()],
    );
    server
}

#[test]
fn two_devices_sync_through_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let mut phone = Shell::open(&dir.path().join("phone/iwilldo.db"), 1)
        .signed_in(server())
        .launch();
    phone.wait("the first sync brings the space", |vm| {
        vm.phase == Phase::Ready
            && vm.space.as_ref().is_some_and(|s| s.name == "Personal")
            && vm.sync.state == SyncState::Idle
    });
    // Signed in: live updates, and the widget.
    assert!(
        phone.platform.iter().any(|op| matches!(
            op,
            PlatformOperation::ListenEvents { url, bearer }
                if url == "https://iwilldo.svc.idanreed.com/api/v1/events" && bearer == "access-1"
        )),
        "{:?}",
        phone.platform
    );
    assert!(!phone.widgets.is_empty());

    phone.capture("Buy milk @today");
    // Every register the creation wrote waits in the outbox.
    assert!(phone.view().sync.pending > 0);
    // The 2 s debounce: the outbox goes up and is acked.
    phone.fire_timers();
    phone.wait("the outbox is acked", |vm| vm.sync.pending == 0);
    let server = phone.server.take().unwrap();
    // Every timer fired (the periodic sync and the debounces among them), so
    // a round with nothing left may follow the one that pushed (F2).
    let pushed = server
        .syncs
        .iter()
        .rev()
        .find(|r| r.spaces.iter().any(|s| !s.changes.is_empty()))
        .expect("a sync request pushed the capture");
    assert_eq!(pushed.node, phone.view_node());

    // Another device of the same user pulls it.
    let tablet = Shell::open(&dir.path().join("tablet/iwilldo.db"), 2)
        .signed_in(server)
        .launch();
    let mut tablet = tablet;
    tablet.wait("the task arrives", |vm| {
        has_day(vm, TODAY) && day(vm, TODAY) == owned(&[("Buy milk", false)])
    });
    drop(phone);
    drop(tablet);

    // The tablet's replica (cursor, server and dataset ids) was persisted.
    let reopened = iwilldo_store::DeviceStore::open(&dir.path().join("tablet/iwilldo.db"))
        .unwrap()
        .load()
        .unwrap();
    assert_eq!(reopened.server_id, "server-1");
    assert_eq!(reopened.dataset_id, "dataset-1");
    assert!(reopened.spaces.values().all(|s| s.cursor > 0));
}

impl Shell {
    /// The replica's node id (what sync requests carry), read from the file.
    fn view_node(&self) -> u64 {
        let db = self.files_dir.parent().unwrap().join("iwilldo.db");
        iwilldo_store::DeviceStore::open(&db)
            .unwrap()
            .load()
            .unwrap()
            .node
    }
}

#[test]
fn offline_edits_wait_and_a_replaced_dataset_exports_them_to_the_files_dir() {
    let dir = tempfile::tempdir().unwrap();
    let mut phone = Shell::open(&dir.path().join("phone/iwilldo.db"), 1)
        .signed_in(server())
        .launch();
    phone.wait("synced", |vm| {
        vm.space.is_some() && vm.sync.state == SyncState::Idle
    });

    // Offline: requests fail in transport; the edit waits in the outbox.
    let mut server = phone.server.take().unwrap();
    phone.capture("Offline edit @today");
    phone.fire_timers();
    // Every timer fired, the token's refresh ahead of expiry among them
    // (F2): it fails offline too; the sync round is what this test follows.
    let (id, request) = loop {
        let (id, request) = phone.next_http();
        if request.url.ends_with("/api/v1/sync") {
            break (id, request);
        }
        phone.resolve(
            id,
            &HttpResult::Err(HttpError::Io("unreachable".to_owned())),
        );
    };
    assert!(request.url.ends_with("/api/v1/sync"), "{}", request.url);
    phone.resolve(
        id,
        &HttpResult::Err(HttpError::Io("unreachable".to_owned())),
    );
    phone.wait("offline", |vm| {
        vm.sync.state == SyncState::Offline && vm.sync.pending > 0
    });

    // Meanwhile the server's data was replaced (`import-wbd`).
    server.dataset_id = "dataset-2".to_owned();
    phone.server = Some(server);
    phone.settle(&Event::Settings(SettingsEvent::SyncNow));
    // (Pending afterwards: the inbox the core re-creates in the new data.)
    phone.wait("the new dataset is in", |vm| {
        vm.sync.state == SyncState::Idle && vm.sync.label.contains("saved to")
    });
    // The unsynced edit was exported into the shell's files directory first.
    let exports: Vec<_> = std::fs::read_dir(&phone.files_dir)
        .expect("the files dir exists")
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(exports.len(), 1, "{exports:?}");
    assert!(
        std::fs::read_to_string(&exports[0])
            .unwrap()
            .contains("Offline edit")
    );
    assert!(
        phone
            .view()
            .sync
            .label
            .contains(&*exports[0].to_string_lossy()),
        "{}",
        phone.view().sync.label
    );
    assert_eq!(day(&phone.view(), TODAY), owned(&[]));
}

#[test]
fn sign_out_resets_the_replica_and_forgets_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("phone/iwilldo.db");
    let mut phone = Shell::open(&db, 1).signed_in(server()).launch();
    phone.wait("synced", |vm| {
        vm.space.is_some() && vm.sync.state == SyncState::Idle
    });
    phone.capture("Buy milk @today");
    phone.settle(&Event::Settings(SettingsEvent::SignOut));
    assert!(phone.view().dialog.is_some(), "sign-out asks first");
    phone.send(&Event::Dialog(DialogEvent::Confirm));
    phone.wait("signed out", |vm| vm.phase == Phase::Welcome);
    assert!(phone.auth_log.contains(&AuthOperation::SignOut));
    assert!(phone.session.is_none());
    drop(phone);

    let reopened = iwilldo_store::DeviceStore::open(&db)
        .unwrap()
        .load()
        .unwrap();
    assert!(reopened.spaces.is_empty());
    assert_eq!(reopened.outbox_len, 0);
}

// ───────────────────────────── the wire ─────────────────────────────

/// The same byte fixtures as the Kotlin shell's `WireFormatTest`
/// (shells/android/app/src/test/.../WireFormatTest.kt) and the Swift shell's
/// `WireFormatTests` (shells/ios/Tests/IWillDoKitTests). Change all three
/// together.
#[test]
fn wire_format_fixtures() {
    // Event::App = 0, AppEvent::Foreground = 1
    assert_eq!(
        encode(&Event::App(AppEvent::Foreground)),
        [0, 0, 0, 0, 1, 0, 0, 0]
    );
    // Event::Command = 1, CommandId::ToggleDone = 19
    assert_eq!(
        encode(&Event::Command {
            command: CommandId::ToggleDone
        }),
        [1, 0, 0, 0, 19, 0, 0, 0]
    );
    // Event::Capture = 7, text "a" (u64 length + UTF-8)
    assert_eq!(
        encode(&Event::Capture {
            text: "a".to_owned()
        }),
        [7, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 97]
    );
    // Event::Pointer = 2, PointerEvent::Drop = 3, rows: Vec len 1 of
    // RowRef { list: ListRef::Day = 1 { date "d" }, item: ItemRef::Task = 0
    // { id "t" } }, at: DropAt::Row = 0 { row: { Day "d", Task "u" },
    // edge: Edge::Bottom = 1 }
    assert_eq!(
        encode(&Event::Pointer(PointerEvent::Drop {
            rows: vec![RowRef {
                list: ListRef::Day {
                    date: "d".to_owned()
                },
                item: ItemRef::Task { id: "t".to_owned() },
            }],
            at: DropAt::Row {
                row: RowRef {
                    list: ListRef::Day {
                        date: "d".to_owned()
                    },
                    item: ItemRef::Task { id: "u".to_owned() },
                },
                edge: Edge::Bottom,
            },
        })),
        [
            2, 0, 0, 0, 3, 0, 0, 0, // Pointer, Drop
            1, 0, 0, 0, 0, 0, 0, 0, // one row
            1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 100, // Day "d"
            0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 116, // Task "t"
            0, 0, 0, 0, // DropAt::Row
            1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 100, // Day "d"
            0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 117, // Task "u"
            1, 0, 0, 0, // Bottom
        ]
    );
    // TimeResult::Now = 0, epoch_ms i64 1, utc_offset_ms i64 -1
    assert_eq!(
        encode(&TimeResult::Now {
            epoch_ms: 1,
            utc_offset_ms: -1
        }),
        [
            0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255
        ]
    );
    // AuthResult::None = 1
    assert_eq!(encode(&AuthResult::None), [1, 0, 0, 0]);
    // HttpResult::Ok = 0, status u16 200, no headers (u64 0), body "ok"
    assert_eq!(
        encode(&HttpResult::Ok(
            HttpResponse::status(200).body("ok").build()
        )),
        [
            0, 0, 0, 0, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 111, 107
        ]
    );

    // What `process_effects` receives for one Http GET of "u" with id 3:
    // Vec len 1 (u64), id 3 (u32), Effect::Http = 1, method "GET", url "u",
    // no headers, empty body.
    let batch: Vec<Request<EffectFfi>> = BincodeFfiFormat::deserialize(&[
        1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 71, 69, 84, 1, 0,
        0, 0, 0, 0, 0, 0, 117, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ])
    .unwrap();
    assert!(matches!(
        batch.as_slice(),
        [Request {
            id: EffectId(3),
            effect: EffectFfi::Http(HttpRequest { method, url, headers, body }),
        }] if method == "GET" && url == "u" && headers.is_empty() && body.is_empty()
    ));

    // Two requests: Time::After { millis: 2000 } with id 4 (Effect::Time = 2,
    // After = 1, u64 millis), then Platform::Haptic with id 5
    // (Effect::Platform = 4, Haptic = 2).
    let batch: Vec<Request<EffectFfi>> = BincodeFfiFormat::deserialize(&[
        2, 0, 0, 0, 0, 0, 0, 0, // two requests
        4, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 208, 7, 0, 0, 0, 0, 0, 0, // After 2000
        5, 0, 0, 0, 4, 0, 0, 0, 2, 0, 0, 0, // Haptic
    ])
    .unwrap();
    assert!(matches!(
        batch.as_slice(),
        [
            Request {
                id: EffectId(4),
                effect: EffectFfi::Time(TimeOperation::After { millis: 2000 }),
            },
            Request {
                id: EffectId(5),
                effect: EffectFfi::Platform(PlatformOperation::Haptic),
            },
        ]
    ));
}
