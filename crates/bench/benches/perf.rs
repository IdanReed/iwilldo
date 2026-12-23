//! The scenarios of `docs/perf.md`: `nix run .#bench [-- <filter>]`.
//!
//! The core runs in `testing::Shell`, with every Store request answered by
//! the shells' real SQLite handler (`iwilldo_runtime::store::StoreHandler`).

use std::path::Path;

use axum::http::{HeaderMap, HeaderValue};
use iwilldo_bench::harness::{Bench, Clock};
use iwilldo_bench::{Dataset, Names, SEED, dataset, remote_edits};
use iwilldo_core::event::{
    AppEvent, DropAt, Edge, ListRef, NavEvent, PlanMode, PointerEvent, RowRef, Source,
};
use iwilldo_core::testing::{
    FakeServer, Shell, fixture_id, me_id, me_profile, noon, partner_profile, test_today,
};
use iwilldo_core::view_model::{ListVm, Phase, ViewModel};
use iwilldo_core::{CommandId, Event};
use iwilldo_domain::MemberProfile;
use iwilldo_runtime::store::StoreHandler;
use iwilldo_server::{AppState, Config, ManualClock};
use iwilldo_store::{ImportData, ServerStore, UserRecord};
use iwilldo_sync::{API_VERSION, SyncRequest};
use ratatui::{Terminal, backend::TestBackend};

fn big() -> Dataset {
    dataset(
        SEED,
        test_today(),
        &Names {
            personal: fixture_id(9_001),
            shared: fixture_id(9_002),
            me: me_profile(),
            partner: partner_profile(),
        },
    )
}

// ── the core over a real replica ──

struct Device {
    shell: Shell,
    store: StoreHandler,
}

impl Device {
    /// Opens the replica and starts the core, up to its first settled state.
    fn start(replica: &Path) -> Device {
        let mut device = Device::closed(replica);
        device.launch();
        device
    }

    fn closed(replica: &Path) -> Device {
        let dir = replica.parent().expect("a directory");
        let mut shell = Shell::new().signed_in();
        shell.park_store = true;
        Device {
            shell,
            store: StoreHandler::open(replica, dir),
        }
    }

    fn launch(&mut self) {
        let platform = self.shell.platform.clone();
        self.shell.send(Event::App(AppEvent::Start { platform }));
        self.drain();
    }

    /// Answers one round of parked Store requests; whether there were any.
    fn answer(&mut self) -> bool {
        let parked = std::mem::take(&mut self.shell.parked_store);
        let any = !parked.is_empty();
        for mut request in parked {
            let output = self.store.execute(&request.operation);
            request.resolve(output).expect("store request resolves");
        }
        self.shell.settle();
        any
    }

    fn drain(&mut self) {
        while self.answer() {}
    }

    fn send(&mut self, event: Event) {
        self.shell.send(event);
        self.drain();
    }

    fn serve(&mut self, server: &mut FakeServer) {
        for _ in 0..50 {
            self.shell.serve(server);
            if !self.answer() && self.shell.http.is_empty() {
                return;
            }
        }
        panic!("the core kept syncing");
    }

    fn show(&mut self, mode: PlanMode) {
        self.send(Event::Nav(NavEvent::SetPlanMode { mode }));
    }
}

/// The dataset pulled from a server into a new replica at `path`.
fn seed_replica(data: &Dataset, path: &Path) -> FakeServer {
    let mut server = FakeServer::new(noon(data.today));
    for space in [&data.personal, &data.shared] {
        let users: Vec<_> = space.info.members.iter().map(|m| m.user).collect();
        server.add_space(space.info.id, &space.info.name, &users);
        server.write(space.info.id, &space.changes);
    }
    let mut device = Device::start(path);
    device.serve(&mut server);
    let view = device.shell.view();
    assert_eq!(view.phase, Phase::Ready);
    assert_eq!(view.space.map(|s| s.name).as_deref(), Some("Personal"));
    server
}

fn copy(replica: &Path, name: &str) -> std::path::PathBuf {
    let to = replica.with_file_name(name);
    for suffix in ["", "-wal", "-shm"] {
        let with = |p: &Path| std::path::PathBuf::from(format!("{}{suffix}", p.display()));
        let _ = std::fs::remove_file(with(&to));
        if with(replica).exists() {
            std::fs::copy(with(replica), with(&to)).expect("copies");
        }
    }
    to
}

// ── picking rows ──

/// Rows of tasks that can be edited, in every list shown.
fn plan_rows(vm: &ViewModel) -> Vec<RowRef> {
    vm.plan.days.iter().flat_map(|d| todo(&d.list)).collect()
}

fn todo(list: &ListVm) -> Vec<RowRef> {
    list.rows
        .iter()
        .filter(|r| r.draggable && !r.done)
        .map(|r| r.row.clone())
        .collect()
}

fn source_rows(vm: &ViewModel) -> Vec<RowRef> {
    vm.sources.lists.iter().flat_map(todo).collect()
}

/// A task of the selected source that is on no day yet.
fn unplanned(vm: &ViewModel) -> RowRef {
    let mut rows = vm.sources.lists.iter().flat_map(|l| &l.rows);
    rows.find(|r| r.draggable && !r.done && r.day.is_none())
        .expect("an unplanned task")
        .row
        .clone()
}

/// One edit to the next view: the event, everything the core does before it
/// asks the store, and the view. What the store answers is drained untimed.
fn edits(
    bench: &Bench,
    name: &str,
    replica: &Path,
    mode: PlanMode,
    event: impl Fn(&ViewModel) -> Event,
) {
    if !bench.wants(name) {
        return;
    }
    let mut device = Device::start(&copy(replica, "edit.db"));
    device.show(mode);
    bench.row(name, Some(16.0), 15, |_, clock| {
        let before = device.shell.view();
        let event = event(&before);
        let after = clock.time(|| {
            device.shell.send(event);
            device.shell.view()
        });
        assert!(after != before, "{name}: the edit shows");
        device.drain();
    });
}

fn core(bench: &Bench, data: &Dataset, dir: &Path) {
    let replica = dir.join("replica.db");
    let mut server = seed_replica(data, &replica);

    bench.row(
        "start: replica to the first view",
        Some(300.0),
        9,
        |_, clock| {
            let path = copy(&replica, "start.db");
            let view = clock.time(|| {
                let mut device = Device::closed(&path);
                let platform = device.shell.platform.clone();
                device.shell.send(Event::App(AppEvent::Start { platform }));
                loop {
                    let view = device.shell.view();
                    if view.phase == Phase::Ready {
                        break view;
                    }
                    assert!(device.answer(), "the core never got ready");
                }
            });
            assert!(!view.plan.days.is_empty());
        },
    );
    bench.row("start: of which the store's load", None, 9, |_, clock| {
        let path = copy(&replica, "load.db");
        clock.time(|| {
            let store = iwilldo_store::DeviceStore::open(&path).expect("opens");
            store.load().expect("loads")
        });
    });

    for (name, mode) in [
        ("view: today", PlanMode::Today),
        ("view: two weeks", PlanMode::TwoWeeks),
        ("view: month", PlanMode::Month),
    ] {
        if bench.wants(name) {
            let mut device = Device::start(&copy(&replica, "view.db"));
            device.show(mode);
            bench.row(name, Some(8.0), 25, |_, clock| {
                clock.time(|| device.shell.view());
            });
        }
    }
    if bench.wants("view: largest project") {
        let mut device = Device::start(&copy(&replica, "view.db"));
        device.show(PlanMode::TwoWeeks);
        let largest = device
            .shell
            .view()
            .sources
            .entries
            .iter()
            .filter(|e| matches!(e.source, Some(Source::Project { .. })))
            .max_by_key(|e| e.count.parse::<u32>().unwrap_or(0))
            .and_then(|e| e.source.clone())
            .expect("a project");
        device.send(Event::Nav(NavEvent::SelectSource { source: largest }));
        bench.row("view: largest project", Some(8.0), 25, |_, clock| {
            clock.time(|| device.shell.view());
        });
    }

    let toggle = |vm: &ViewModel| {
        // The next open task; once a day has none left, a done one again.
        let done = vm.plan.days.iter().flat_map(|d| &d.list.done);
        let row = plan_rows(vm)
            .into_iter()
            .chain(done.map(|r| r.row.clone()))
            .next()
            .expect("a planned task");
        Event::Pointer(PointerEvent::ToggleDone { row })
    };
    let drop = |vm: &ViewModel| {
        let day = vm.plan.days.last().expect("a day").date.clone();
        Event::Pointer(PointerEvent::Drop {
            rows: vec![unplanned(vm)],
            at: DropAt::List {
                list: ListRef::Day { date: day },
                edge: Edge::Top,
            },
        })
    };
    let plan = |vm: &ViewModel| {
        Event::Pointer(PointerEvent::Run {
            row: unplanned(vm),
            command: CommandId::ScheduleToday,
        })
    };
    let two = PlanMode::TwoWeeks;
    edits(
        bench,
        "edit: toggle, today",
        &replica,
        PlanMode::Today,
        toggle,
    );
    edits(bench, "edit: toggle, two weeks", &replica, two, toggle);
    edits(
        bench,
        "edit: toggle, month",
        &replica,
        PlanMode::Month,
        toggle,
    );
    edits(
        bench,
        "edit: plan for today, two weeks",
        &replica,
        two,
        plan,
    );
    edits(bench, "edit: drop on a day, two weeks", &replica, two, drop);
    if bench.wants("edit: move down, two weeks") {
        let mut device = Device::start(&copy(&replica, "move.db"));
        device.show(two);
        let row = source_rows(&device.shell.view()).remove(0);
        device.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Default::default(),
        }));
        bench.row("edit: move down, two weeks", Some(16.0), 15, |_, clock| {
            clock.time(|| {
                device.shell.send(Event::Command {
                    command: CommandId::MoveDown,
                });
                device.shell.view()
            });
            device.drain();
        });
    }

    for (name, query) in [
        ("search: one letter", "p"),
        ("search: a word", "garden"),
        ("search: two words", "garden week"),
    ] {
        if bench.wants(name) {
            let mut device = Device::start(&copy(&replica, "search.db"));
            device.send(Event::Nav(NavEvent::OpenSearch));
            bench.row(name, Some(10.0), 25, |_, clock| {
                let empty = NavEvent::SearchQuery {
                    query: String::new(),
                };
                device.send(Event::Nav(empty));
                let query = query.to_owned();
                clock.time(|| {
                    device
                        .shell
                        .send(Event::Nav(NavEvent::SearchQuery { query }));
                    device.shell.view()
                });
            });
        }
    }

    let name = "sync: 1,000 remote changes to the next view";
    if bench.wants(name) {
        let mut device = Device::start(&copy(&replica, "sync.db"));
        device.show(two);
        device.serve(&mut server);
        bench.row(name, Some(200.0), 7, |i, clock| {
            let now = device.shell.now_ms + i as i64 * 10_000;
            device.shell.now_ms = now;
            let edits = remote_edits(i as u64, &data.personal, data.today, now, 1_000);
            server.write(data.personal.info.id, &edits);
            device.send(Event::Command {
                command: CommandId::Sync,
            });
            server.now_ms = now;
            // The server's own time isn't the device's.
            let answers: Vec<_> = std::mem::take(&mut device.shell.http)
                .into_iter()
                .map(|request| (server.handle(&request.operation), request))
                .collect();
            assert!(!answers.is_empty(), "a sync request");
            clock.time(|| {
                for (answer, mut request) in answers {
                    request.resolve(answer).expect("http request resolves");
                }
                device.shell.settle();
                device.drain();
                device.shell.view()
            });
            device.serve(&mut server);
            let title = device.shell.space().tasks.len();
            assert!(title >= iwilldo_bench::TASKS);
        });
    }
}

// ── the TUI ──

fn tui(bench: &Bench, dir: &Path) {
    let replica = dir.join("replica.db");
    for (name, mode) in [
        ("tui: full redraw 200x60, today", PlanMode::Today),
        ("tui: full redraw 200x60, two weeks", PlanMode::TwoWeeks),
    ] {
        if !bench.wants(name) {
            continue;
        }
        let mut device = Device::start(&copy(&replica, "tui.db"));
        device.show(mode);
        let mut app = iwilldo_tui::App::new(iwilldo_config::Config::default(), Vec::new());
        app.set_view(device.shell.view());
        bench.row(name, Some(8.0), 25, |_, clock| {
            let mut terminal = Terminal::new(TestBackend::new(200, 60)).expect("a terminal");
            clock.time(|| {
                terminal
                    .draw(|f| iwilldo_tui::ui::draw(f, &app))
                    .expect("draws");
            });
        });
    }
    let name = "tui: one step down the plan, two weeks";
    if bench.wants(name) {
        let mut device = Device::start(&copy(&replica, "tui.db"));
        device.show(PlanMode::TwoWeeks);
        let row = plan_rows(&device.shell.view()).remove(0);
        device.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Default::default(),
        }));
        let mut app = iwilldo_tui::App::new(iwilldo_config::Config::default(), Vec::new());
        let mut terminal = Terminal::new(TestBackend::new(200, 60)).expect("a terminal");
        bench.row(name, Some(16.0), 25, |_, clock| {
            clock.time(|| {
                device.shell.send(Event::Command {
                    command: CommandId::FocusDown,
                });
                app.set_view(device.shell.view());
                terminal
                    .draw(|f| iwilldo_tui::ui::draw(f, &app))
                    .expect("draws");
            });
            device.drain();
        });
    }
}

// ── the server ──

fn user(profile: &MemberProfile) -> UserRecord {
    UserRecord {
        id: profile.user,
        sub: None,
        username: profile.name.to_lowercase(),
        email: profile.email.clone(),
        name: profile.name.clone(),
        color: profile.color.clone(),
    }
}

fn server(bench: &Bench, data: &Dataset, dir: &Path) {
    if !SERVER_ROWS.iter().any(|row| bench.wants(row)) {
        return;
    }
    const TOKEN: &str = "iwd_bench-agent-token";
    let now = noon(data.today);
    let path = dir.join("server.db");
    let mut store = ServerStore::open(&path).expect("opens");
    store
        .import_dataset(&ImportData {
            users: data.profiles.iter().map(user).collect(),
            spaces: [&data.personal, &data.shared]
                .map(|s| (s.info.clone(), s.changes.clone()))
                .to_vec(),
            agents: Vec::new(),
        })
        .expect("imports");
    store
        .create_agent(
            me_id(),
            "bench",
            iwilldo_server::auth::token_hash(TOKEN),
            now,
        )
        .expect("an agent");
    let data_dir = dir.to_string_lossy().into_owned();
    let config = Config::from_lookup(|k| match k {
        "IWILLDO_OIDC_ISSUER" => Some("http://127.0.0.1:9/".into()),
        "IWILLDO_OIDC_AUDIENCE" => Some("bench".into()),
        "IWILLDO_DATA_DIR" => Some(data_dir.clone()),
        "IWILLDO_RATE_LIMIT" => Some("off".into()),
        _ => None,
    })
    .expect("a config");
    let state = AppState::new(config.clone(), store, ManualClock::new(now).clock());
    let state = state.expect("a server");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("authorization", format!("Bearer {TOKEN}")),
        ("content-type", "application/json".to_owned()),
        ("accept", "application/json, text/event-stream".to_owned()),
    ] {
        headers.insert(name, HeaderValue::from_str(&value).expect("a header"));
    }
    let space = data.personal.info.id.to_string();
    let to = data.today.add_days(61).to_string();
    let from = data.today.to_string();
    let past = data.today.add_days(-61).to_string();
    let call = |tool: &str, args: serde_json::Value| {
        serde_json::to_vec(&serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": args},
        }))
        .expect("json")
    };
    let rows = [
        call(
            "get_agenda",
            serde_json::json!({"spaceId": space, "from": from, "to": to}),
        ),
        call(
            "get_agenda",
            serde_json::json!({"spaceId": space, "from": past, "to": from, "includeDone": true}),
        ),
        call(
            "search",
            serde_json::json!({"spaceId": space, "query": "garden"}),
        ),
    ];
    for (name, body) in SERVER_ROWS.iter().zip(&rows) {
        bench.row(name, Some(50.0), 15, |_, clock| {
            let answer = clock
                .time(|| rt.block_on(iwilldo_server::mcp::transport::post(&state, &headers, body)));
            assert_eq!(answer.status, 200, "{}", answer.body);
            assert!(!answer.body.contains("\"isError\":true"), "{}", answer.body);
        });
    }
    // A process's first read of a space loads it; a device's sync in between
    // costs what it wrote.
    for (name, body) in [(SERVER_ROWS[4], &rows[0]), (SERVER_ROWS[5], &rows[2])] {
        bench.row(name, None, 7, |_, clock| {
            let store = ServerStore::open(&path).expect("opens");
            let state = AppState::new(config.clone(), store, ManualClock::new(now).clock());
            let state = state.expect("a server");
            clock
                .time(|| rt.block_on(iwilldo_server::mcp::transport::post(&state, &headers, body)));
        });
    }
    bench.row(SERVER_ROWS[6], Some(50.0), 9, |i, clock| {
        let edits = remote_edits(
            i as u64,
            &data.personal,
            data.today,
            now + i as i64 * 2_000,
            100,
        );
        let mut store = state.store();
        store
            .apply_server_changes(data.personal.info.id, &edits)
            .expect("applies");
        drop(store);
        clock.time(|| {
            rt.block_on(iwilldo_server::mcp::transport::post(
                &state, &headers, &rows[2],
            ))
        });
    });
    let request = SyncRequest {
        api_version: API_VERSION,
        node: 0x55,
        server_id: String::new(),
        dataset_id: String::new(),
        spaces: Vec::new(),
    };
    bench.row(SERVER_ROWS[3], Some(1_000.0), 7, |_, clock: &mut Clock| {
        let bytes = clock.time(|| {
            let answer = state
                .store()
                .sync(me_id(), &request, now)
                .expect("a response");
            assert_eq!(answer.spaces.len(), 2);
            serde_json::to_vec(&answer).expect("json").len()
        });
        assert!(bytes > 1_000_000, "{bytes} bytes");
    });
}

const SERVER_ROWS: [&str; 7] = [
    "server: get_agenda, the next 62 days",
    "server: get_agenda, the last 62 days with done",
    "server: search",
    "server: sync pull from 0",
    "server: get_agenda, first of the process",
    "server: search, first of the process",
    "server: search after 100 changes",
];

fn main() {
    // `cargo test --benches` runs this too: it measures nothing then.
    if !std::env::args().any(|a| a == "--bench") {
        return;
    }
    let data = big();
    // For `nix run .#android-perf`: the replica, to push to a device.
    if let Some(path) =
        std::env::args().find_map(|a| Some(a.strip_prefix("--replica=")?.to_owned()))
    {
        seed_replica(&data, Path::new(&path));
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    println!(
        "{} + {} registers; {} build; load {}\n",
        data.personal.changes.len(),
        data.shared.changes.len(),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        iwilldo_bench::harness::load(),
    );
    let bench = Bench::from_args();
    core(&bench, &data, dir.path());
    tui(&bench, dir.path());
    server(&bench, &data, dir.path());
}
