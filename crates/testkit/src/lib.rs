//! `iwilldo-testkit`: headless multi-device tests (PLAN §2 "testkit", §9 M2
//! gate "2 testkit clients and the server converge").
//!
//! - [`TestEnv`] runs the real `iwilldo-server` (a temp database, its own
//!   tokio runtime) and a `dev-oidc` issuer in process, and can back the
//!   server up, restart it from a backup (a restore: new server id) or reset
//!   its dataset under the devices' feet.
//! - [`Device`] is one app install with no UI: `iwilldo-runtime` running the
//!   real core on its own replica file, exactly as the TUI and the GUI do,
//!   signed in through dev-oidc's non-interactive Authorization Code + PKCE
//!   (the runtime's headless browser), syncing over HTTP through its own
//!   [`proxy::Proxy`], which can take it offline. Timers are held (no 2 s
//!   debounce or periodic sync firing behind a test's back); syncs run when
//!   the test asks ([`Device::sync`]) or when the server's event stream says
//!   so.
//! - [`Device::second_process`] opens another process on the same replica
//!   (the desktop's shared replica).
//! - [`TestEnv::assert_converged`] checks that every device's replica file
//!   equals the server's state, register for register, with nothing left to
//!   send, and that each core shows the server's tasks.
//!
//! Tests are plain `#[test]`s: devices block on their runtimes, and the
//! environment's tokio runtime runs the server, the issuer and the proxies.

pub mod proxy;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use iwilldo_core::{
    CommandId, Event, ViewModel,
    event::{
        AppEvent, EditEvent, Modifiers, NavEvent, PlatformKind, PointerEvent, RowRef,
        SettingsEvent, Source,
    },
    view_model::{Phase, RowKind, SyncState},
};
use iwilldo_dev_oidc::Alg;
use iwilldo_domain::SpaceId;
use iwilldo_runtime::{AuthOptions, Browser, Options, Profile, Runtime, SessionStorage, Timers};
use iwilldo_server::{Config, Running, ServerOptions};
use iwilldo_store::{DeviceStore, ServerStore};
use iwilldo_sync::SpaceReplica;
use proxy::{Proxy, Upstream};

/// How long helpers wait for something that should happen.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// The server, the issuer and their runtime.
pub struct TestEnv {
    rt: tokio::runtime::Runtime,
    pub oidc: iwilldo_dev_oidc::Running,
    server: Option<Running>,
    upstream: Upstream,
    config: Config,
    dir: tempfile::TempDir,
    /// Server databases (data dirs) created so far.
    databases: usize,
}

impl TestEnv {
    /// Starts dev-oidc and an empty server.
    ///
    /// # Panics
    /// If either can't start.
    pub fn start() -> TestEnv {
        TestEnv::start_with(|_| {})
    }

    /// [`TestEnv::start`] with the server's configuration adjusted first
    /// (e.g. no JWT leeway, so short-lived tokens expire on the server as
    /// soon as on the device).
    ///
    /// # Panics
    /// If either can't start.
    pub fn start_with(tweak: impl FnOnce(&mut Config)) -> TestEnv {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("testkit")
            .enable_all()
            .build()
            .expect("tokio runtime");
        let oidc = rt
            .block_on(iwilldo_dev_oidc::spawn(Alg::RS256))
            .expect("dev-oidc starts");
        let dir = tempfile::tempdir().expect("temp dir");
        let issuer = oidc.url().to_owned();
        let audience = oidc.issuer.audience().to_owned();
        let data = dir.path().join("server-0").to_string_lossy().into_owned();
        let mut config = Config::from_lookup(|k| match k {
            "IWILLDO_OIDC_ISSUER" => Some(issuer.clone()),
            "IWILLDO_OIDC_AUDIENCE" => Some(audience.clone()),
            "IWILLDO_LISTEN" => Some("127.0.0.1:0".into()),
            "IWILLDO_DATA_DIR" => Some(data.clone()),
            "IWILLDO_JWKS_REFRESH_COOLDOWN_SECS" => Some("0".into()),
            "IWILLDO_SSE_KEEPALIVE_SECS" => Some("1".into()),
            _ => None,
        })
        .expect("server config");
        tweak(&mut config);
        let server = rt
            .block_on(start_server(config.clone()))
            .expect("server starts");
        let upstream = Upstream::new(server.addr);
        TestEnv {
            rt,
            oidc,
            server: Some(server),
            upstream,
            config,
            dir,
            databases: 0,
        }
    }

    /// The server's (direct) base URL.
    pub fn base_url(&self) -> String {
        self.server().base_url()
    }

    fn server(&self) -> &Running {
        self.server.as_ref().expect("the server is running")
    }

    /// The server's store.
    pub fn with_store<T>(&self, f: impl FnOnce(&ServerStore) -> T) -> T {
        f(&self.server().state.store())
    }

    /// A fresh app install for `user` (dev-oidc's ad-hoc user: `sub` and
    /// username `user`, email `user@example.com`), signed in and synced
    /// once. Its first sync creates the user's "Personal" space if they
    /// have none.
    pub fn device(&self, user: &str, name: &str) -> Device {
        self.device_with_clock(user, name, 0)
    }

    /// [`TestEnv::device`] on a device whose clock is `offset_ms` off (the
    /// system clock moved by it; the server and the issuer keep the real
    /// time).
    pub fn device_with_clock(&self, user: &str, name: &str, offset_ms: i64) -> Device {
        let dir = self
            .dir
            .path()
            .join("devices")
            .join(format!("{user}-{name}"));
        let proxy = Arc::new(Proxy::start(self.rt.handle(), self.upstream.clone()));
        let device = Device::open(
            name,
            user,
            &dir.join("replica.db"),
            proxy,
            SessionStorage::memory(None),
            Arc::new(()),
            Some(self.oidc.url()),
            &|o: &mut Options| {
                if offset_ms != 0 {
                    o.clock = iwilldo_runtime::Clock::Offset(offset_ms);
                }
            },
        );
        device.wait_until("signed in with a space", |vm| {
            vm.phase == Phase::Ready && vm.space.is_some() && vm.sync.state == SyncState::Idle
        });
        device
    }

    /// A backup of the server database, taken while it serves (as the
    /// nightly `sqlite3 .backup` is).
    ///
    /// # Panics
    /// If the backup fails.
    pub fn snapshot_server(&mut self) -> PathBuf {
        self.databases += 1;
        let path = self
            .dir
            .path()
            .join(format!("snapshot-{}.db", self.databases));
        self.with_store(|s| s.backup_to(&path))
            .expect("server backup");
        path
    }

    /// Stops the server cleanly and starts it again on a copy of
    /// `snapshot` (a restore from backup). Devices notice only through the
    /// protocol (a new server id).
    ///
    /// # Panics
    /// If the server can't stop or start.
    pub fn restore_server(&mut self, snapshot: &Path) {
        self.stop_server();
        self.databases += 1;
        let data = self.dir.path().join(format!("server-{}", self.databases));
        std::fs::create_dir_all(&data).expect("data dir");
        self.config.data_dir = data;
        std::fs::copy(snapshot, self.config.db_path()).expect("copy the snapshot");
        self.start_again();
    }

    /// `iwilldo-server reset-dataset`: stops the server, empties every space
    /// under a new dataset id, starts it again.
    ///
    /// # Panics
    /// If the server can't stop, reset or start.
    pub fn reset_dataset(&mut self) -> String {
        self.stop_server();
        let dataset = ServerStore::open(&self.config.db_path())
            .and_then(|mut s| s.reset_dataset())
            .expect("reset the dataset");
        self.start_again();
        dataset
    }

    fn stop_server(&mut self) {
        if let Some(mut server) = self.server.take() {
            self.rt.block_on(server.stop()).expect("server stops");
        }
    }

    fn start_again(&mut self) {
        let server = self
            .rt
            .block_on(start_server(self.config.clone()))
            .expect("server restarts");
        self.upstream.set(server.addr);
        self.server = Some(server);
    }

    pub fn server_id(&self) -> String {
        self.with_store(ServerStore::server_id).expect("server id")
    }

    pub fn dataset_id(&self) -> String {
        self.with_store(ServerStore::dataset_id)
            .expect("dataset id")
    }

    /// A space's registers on the server.
    pub fn server_replica(&self, space: SpaceId) -> SpaceReplica {
        self.with_store(|s| s.space_replica(space))
            .expect("the server's replica")
    }

    /// Syncs every device (several rounds, so each one's changes reach
    /// the others), then checks they converged.
    pub fn converge(&self, devices: &[&Device]) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            for d in devices {
                d.sync();
            }
            match self.divergence(devices) {
                None => return,
                Some(problem) if Instant::now() > deadline => {
                    panic!("not converged after {PATIENCE:?}: {problem}")
                }
                Some(_) => {}
            }
        }
    }

    /// Every device equals the server: its replica file (every held space,
    /// register for register), an empty outbox, the server's ids, and its
    /// core showing the current space's tasks as the server has them.
    ///
    /// # Panics
    /// If they don't.
    pub fn assert_converged(&self, devices: &[&Device]) {
        if let Some(problem) = self.divergence(devices) {
            panic!("{problem}");
        }
    }

    fn divergence(&self, devices: &[&Device]) -> Option<String> {
        let server_id = self.server_id();
        let dataset_id = self.dataset_id();
        for d in devices {
            let snap = d.snapshot();
            let name = format!("{}/{}", d.user, d.name);
            if snap.server_id != server_id || snap.dataset_id != dataset_id {
                return Some(format!("{name}: synced with another server or dataset"));
            }
            if snap.outbox_len != 0 {
                return Some(format!("{name}: {} unsent changes", snap.outbox_len));
            }
            if snap.spaces.is_empty() {
                return Some(format!("{name}: holds no space"));
            }
            for (space, held) in &snap.spaces {
                if held.replica != self.server_replica(*space) {
                    return Some(format!("{name}: space {space} differs from the server"));
                }
            }
            let vm = d.view();
            // The core counts the outbox from its own writes and acks, so
            // with two processes on one replica each one's count misses the
            // other's (a contract request in B4's report); the file's
            // outbox, checked above, is the truth there.
            if d.sole_process() && vm.sync.pending != 0 {
                return Some(format!(
                    "{name}: the core counts {} pending",
                    vm.sync.pending
                ));
            }
            let Some(space) = vm.space.as_ref().and_then(|s| s.id.parse::<SpaceId>().ok()) else {
                return Some(format!("{name}: no current space"));
            };
            let on_server: BTreeSet<String> = self
                .server_replica(space)
                .materialize()
                .tasks
                .into_values()
                .filter(|t| t.trashed_at.is_none())
                .map(|t| t.title)
                .collect();
            let shown = d.all_titles();
            if shown != on_server {
                return Some(format!(
                    "{name}: the core shows {shown:?}, the server has {on_server:?}"
                ));
            }
        }
        None
    }
}

async fn start_server(config: Config) -> Result<Running, Box<dyn std::error::Error + Send + Sync>> {
    std::fs::create_dir_all(&config.data_dir)?;
    let store = ServerStore::open(&config.db_path())?;
    iwilldo_server::start_with(
        config,
        store,
        // The whole HTTP surface, as deployed (MCP and REST included).
        ServerOptions::default(),
    )
    .await
}

/// One app install (or one desktop process of it), headless.
pub struct Device {
    pub name: String,
    pub user: String,
    runtime: Runtime,
    replica: PathBuf,
    /// The device's network (shared by its processes).
    proxy: Arc<Proxy>,
    sessions: SessionStorage,
    /// Shared by the processes on this replica.
    processes: Arc<()>,
}

impl Device {
    // Every argument is a different part of a device.
    #[allow(clippy::too_many_arguments)]
    fn open(
        name: &str,
        user: &str,
        replica: &Path,
        proxy: Arc<Proxy>,
        sessions: SessionStorage,
        processes: Arc<()>,
        sign_in_at: Option<&str>,
        tweak: &dyn Fn(&mut Options),
    ) -> Device {
        let mut options = Options::new(Profile::at_replica(replica), PlatformKind::Tui);
        options.debug = true;
        options.timers = Timers::Manual;
        options.auth = AuthOptions::new(
            sessions.clone(),
            Browser::Headless {
                login_hint: user.to_owned(),
            },
        );
        tweak(&mut options);
        let runtime = Runtime::start(options, |_| {}).expect("the runtime starts");
        runtime.start_core();
        runtime.send(Event::App(AppEvent::Foreground));
        runtime.flush();
        if let Some(issuer) = sign_in_at {
            runtime.send(Event::Settings(SettingsEvent::SetServer {
                url: proxy.url(),
                issuer: issuer.to_owned(),
            }));
            runtime.send(Event::Settings(SettingsEvent::SignIn));
            runtime.flush();
        }
        let device = Device {
            name: name.to_owned(),
            user: user.to_owned(),
            runtime,
            replica: replica.to_path_buf(),
            proxy,
            sessions,
            processes,
        };
        device.select(Source::Inbox);
        device
    }

    /// Another process on this device's replica (the desktop's shared
    /// replica: the TUI next to the GUI), signed in through the same
    /// session, on the same network.
    pub fn second_process(&self, name: &str) -> Device {
        Device::open(
            name,
            &self.user,
            &self.replica,
            Arc::clone(&self.proxy),
            self.sessions.clone(),
            Arc::clone(&self.processes),
            None,
            &|_| {},
        )
    }

    /// A capture-only process on this device's replica and session, as
    /// `iwilldo add` and the quick-add popup run: it captures `text` and
    /// exits once the capture is in the replica (never waiting for the
    /// network: it doesn't use it).
    pub fn capture_process(&self, text: &str) {
        let process = Device::open(
            "capture",
            &self.user,
            &self.replica,
            Arc::clone(&self.proxy),
            self.sessions.clone(),
            Arc::clone(&self.processes),
            None,
            &|o: &mut Options| o.capture_only = true,
        );
        process.capture(text);
        process.runtime.flush_store();
    }

    /// App restart: a new process on the same replica and session.
    pub fn restart(self) -> Device {
        let Device {
            name,
            user,
            runtime,
            replica,
            proxy,
            sessions,
            processes,
        } = self;
        runtime.flush_store();
        drop(runtime);
        Device::open(
            &name,
            &user,
            &replica,
            proxy,
            sessions,
            processes,
            None,
            &|_| {},
        )
    }

    pub fn view(&self) -> ViewModel {
        self.runtime.view()
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    pub fn send(&self, event: Event) {
        self.runtime.send(event);
    }

    /// Waits for every request in flight (the event stream may still start
    /// more rounds later).
    pub fn settle(&self) {
        self.runtime.flush();
    }

    /// Asks the core to sync now and waits for the round(s).
    pub fn sync(&self) {
        self.send(Event::Settings(SettingsEvent::SyncNow));
        self.settle();
    }

    /// Takes the device offline (its connections refused and cut) or back.
    pub fn set_online(&self, online: bool) {
        self.proxy.set_online(online);
    }

    /// Waits until the view satisfies `done`, syncing meanwhile.
    ///
    /// # Panics
    /// After [`PATIENCE`].
    pub fn wait_until(&self, what: &str, done: impl Fn(&ViewModel) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.settle();
            let vm = self.view();
            if done(&vm) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{}/{}: not {what} after {PATIENCE:?}: phase {:?}, sync {:?}, toast {:?}",
                self.user,
                self.name,
                vm.phase,
                vm.sync,
                vm.toast
            );
            std::thread::sleep(Duration::from_millis(50));
            self.sync();
        }
    }

    /// The replica file as another process would load it.
    pub fn snapshot(&self) -> iwilldo_store::DeviceSnapshot {
        self.runtime.flush_store();
        DeviceStore::open(&self.replica)
            .and_then(|s| s.load())
            .expect("the device's replica loads")
    }

    /// No other process of this device is open.
    pub fn sole_process(&self) -> bool {
        Arc::strong_count(&self.processes) == 1
    }

    /// The stored session (the runtime keeps refreshed ones here).
    pub fn session(&self) -> Option<iwilldo_core::effects::AuthSession> {
        self.sessions.load().expect("the session storage")
    }

    pub fn replica(&self) -> &Path {
        &self.replica
    }

    /// Files of unsynced changes exported on a dataset change.
    pub fn exports(&self) -> Vec<PathBuf> {
        let dir = self.replica.parent().unwrap_or(Path::new("."));
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.extension().is_some_and(|e| e == "jsonl")
                            || p.file_name()
                                .is_some_and(|n| n.to_string_lossy().contains("unsynced"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }

    // ── what a user does ──

    pub fn select(&self, source: Source) {
        self.send(Event::Nav(NavEvent::SelectSource { source }));
        self.settle();
    }

    /// Quick capture (PLAN §5 syntax), in the current space.
    pub fn capture(&self, text: &str) {
        self.send(Event::Capture { text: text.into() });
        self.settle();
    }

    /// The current space's id.
    ///
    /// # Panics
    /// Without one.
    pub fn space_id(&self) -> String {
        self.view().space.expect("a current space").id
    }

    /// Switches to the space `id`.
    pub fn switch_space(&self, id: &str) {
        self.send(Event::Settings(SettingsEvent::SwitchSpace {
            space: id.into(),
        }));
        self.select(Source::Inbox);
    }

    /// Invites `username` to the current space (owner only).
    pub fn invite(&self, username: &str) {
        self.send(Event::Settings(SettingsEvent::Invite {
            username: username.into(),
        }));
        self.settle();
    }

    /// Every task title the Inbox source and the plan show (todo and done).
    pub fn all_titles(&self) -> BTreeSet<String> {
        let vm = self.view();
        let lists = vm
            .sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list));
        lists
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .filter(|r| r.kind == RowKind::Task)
            .map(|r| r.title.clone())
            .collect()
    }

    /// The row showing `title` (the Inbox source first, then the plan).
    ///
    /// # Panics
    /// If nothing shows it.
    pub fn row(&self, title: &str) -> RowRef {
        let vm = self.view();
        let lists = vm
            .sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list));
        lists
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .find(|r| r.kind == RowKind::Task && r.title == title)
            .map(|r| r.row.clone())
            .unwrap_or_else(|| panic!("{}/{}: no row {title:?}", self.user, self.name))
    }

    /// Whether `title` shows as done.
    pub fn is_done(&self, title: &str) -> bool {
        let vm = self.view();
        let lists = vm
            .sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list));
        lists
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .any(|r| r.title == title && r.done)
    }

    fn focus(&self, title: &str) {
        let row = self.row(title);
        self.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Modifiers::default(),
        }));
    }

    /// Runs `command` on the task titled `title`.
    pub fn command_on(&self, title: &str, command: CommandId) {
        self.focus(title);
        self.send(Event::Command { command });
        self.settle();
    }

    pub fn toggle_done(&self, title: &str) {
        let row = self.row(title);
        self.send(Event::Pointer(PointerEvent::ToggleDone { row }));
        self.settle();
    }

    pub fn rename(&self, title: &str, to: &str) {
        self.focus(title);
        self.send(Event::Command {
            command: CommandId::EditTitle,
        });
        self.send(Event::Edit(EditEvent::Submit { text: to.into() }));
        self.settle();
    }

    pub fn trash(&self, title: &str) {
        self.command_on(title, CommandId::Trash);
    }

    pub fn schedule_today(&self, title: &str) {
        self.command_on(title, CommandId::ScheduleToday);
    }
}
