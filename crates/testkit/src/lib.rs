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
        AppEvent, DialogEvent, DropAt, Edge, EditEvent, ListRef, Modifiers, NavEvent, PlatformKind,
        PointerEvent, RowRef, RuleEnd, RuleFreq, RuleSpec, SettingsEvent, Source,
    },
    view_model::{OverlayVm, Phase, RowKind, SyncState},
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
    /// The server's clock (the system's, or a test's manual one).
    clock: iwilldo_server::Clock,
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
        TestEnv::start_at(iwilldo_server::Clock::system(), tweak)
    }

    /// [`TestEnv::start_with`] on a given server clock (a test's
    /// `iwilldo_server::ManualClock`, for midnight and DST: the server's
    /// "today" in `IWILLDO_TZ`, its recurring generation and its drift
    /// check follow it; tokens and event streams keep the real time, as the
    /// issuer does).
    ///
    /// # Panics
    /// If either can't start.
    pub fn start_at(clock: iwilldo_server::Clock, tweak: impl FnOnce(&mut Config)) -> TestEnv {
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
            .block_on(start_server(config.clone(), clock.clone()))
            .expect("server starts");
        let upstream = Upstream::new(server.addr);
        TestEnv {
            rt,
            oidc,
            server: Some(server),
            upstream,
            config,
            clock,
            dir,
            databases: 0,
        }
    }

    /// The tokio runtime the server, the issuer and the proxies run on.
    pub fn handle(&self) -> &tokio::runtime::Handle {
        self.rt.handle()
    }

    /// The running server's state (for the in-process seam: `read_space`,
    /// `write_space`, `now`).
    pub fn server_state(&self) -> iwilldo_server::SharedState {
        self.server().state.clone()
    }

    /// Runs a future on the environment's runtime.
    pub fn block_on<F: std::future::Future>(&self, f: F) -> F::Output {
        self.rt.block_on(f)
    }

    /// The server's data of `space` as `username` reads it through the
    /// seam MCP and REST use: the upkeep runs first (the inbox, the due
    /// recurring instances in `IWILLDO_TZ`, the trash purge).
    ///
    /// # Panics
    /// If the user or the space is unknown, or the read fails.
    pub fn read_space_as(&self, username: &str, space: SpaceId) -> iwilldo_domain::SpaceData {
        let user = self
            .with_store(|s| s.user_by_username(username))
            .expect("the user lookup")
            .unwrap_or_else(|| panic!("no user {username}"));
        let state = self.server_state();
        self.rt
            .block_on(iwilldo_server::read_space(
                &state,
                &iwilldo_server::Caller::User { user: user.id },
                space,
            ))
            .unwrap_or_else(|e| panic!("read_space: {e:?}"))
            .into()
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
        self.device_with(user, name, move |o: &mut Options| {
            if offset_ms != 0 {
                o.clock = iwilldo_runtime::Clock::Offset(offset_ms);
            }
        })
    }

    /// [`TestEnv::device`] with its runtime's options adjusted (a manual
    /// clock, real timers, the platform kind …). Its later processes
    /// ([`Device::restart`], [`Device::second_process`],
    /// [`Device::capture_process`]) get the same adjustment.
    pub fn device_with(
        &self,
        user: &str,
        name: &str,
        tweak: impl Fn(&mut Options) + Send + Sync + 'static,
    ) -> Device {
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
            Arc::new(tweak),
        );
        device.wait_until("signed in with a space", |vm| {
            vm.phase == Phase::Ready && vm.space.is_some() && vm.sync.state == SyncState::Idle
        });
        device
    }

    /// A network link (a [`Proxy`] to the server) for a device this
    /// environment doesn't run: a real binary, an emulator. `bind` is its
    /// local address (`127.0.0.1:0` for any port; a fixed one for `adb
    /// reverse`).
    pub fn network(&self, bind: &str) -> Arc<Proxy> {
        Arc::new(Proxy::start_on(
            self.rt.handle(),
            self.upstream.clone(),
            bind,
        ))
    }

    /// Prepares the profile of a real desktop binary (`iwilldo`,
    /// `iwilldo-desktop --replica <replica>`) as signing in would leave it:
    /// a process on that replica points the core at `network` (a debug
    /// override, so run the binary with `IWILLDO_DEBUG=1`), signs `user` in
    /// through dev-oidc and stores the session in the replica's session file
    /// (where the binary reads it when no Secret Service runs), syncs once,
    /// and exits.
    ///
    /// # Panics
    /// If the sign-in or the first sync doesn't finish.
    pub fn enrol(&self, user: &str, replica: &Path, network: &Arc<Proxy>) {
        let profile = Profile::at_replica(replica);
        if let Some(dir) = replica.parent() {
            std::fs::create_dir_all(dir).expect("the profile's directory");
        }
        let storage = SessionStorage::File(profile.session_file.clone());
        let device = Device::open(
            "enrol",
            user,
            replica,
            Arc::clone(network),
            storage,
            Arc::new(()),
            Some(self.oidc.url()),
            Arc::new(|_: &mut Options| {}),
        );
        device.wait_until("signed in with a space", |vm| {
            vm.phase == Phase::Ready && vm.space.is_some() && vm.sync.state == SyncState::Idle
        });
        device.runtime.flush_store();
    }

    /// The issuer's URL (as tokens name it).
    pub fn issuer_url(&self) -> &str {
        self.oidc.url()
    }

    /// The directory this environment keeps its files in.
    pub fn dir(&self) -> &Path {
        self.dir.path()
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
            .block_on(start_server(self.config.clone(), self.clock.clone()))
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
                    let states: Vec<String> = devices
                        .iter()
                        .map(|d| {
                            let snap = d.snapshot();
                            format!(
                                "{}/{}: {:?}; cursors {:?}; requests {:?}; held timers {:?}",
                                d.user,
                                d.name,
                                d.view().sync,
                                snap.spaces
                                    .iter()
                                    .map(|(s, h)| (s.to_string(), h.cursor))
                                    .collect::<Vec<_>>(),
                                d.network().stats().requests(),
                                d.runtime.held_timers(),
                            )
                        })
                        .collect();
                    panic!(
                        "not converged after {PATIENCE:?}: {problem}\n{}",
                        states.join("\n")
                    )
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

    /// How a replica (as a process loads it from its file) differs from the
    /// server: another server or dataset, unsent changes, no space, or a
    /// held space whose registers aren't the server's. `None` when equal.
    pub fn snapshot_divergence(
        &self,
        name: &str,
        snap: &iwilldo_store::DeviceSnapshot,
    ) -> Option<String> {
        if snap.server_id != self.server_id() || snap.dataset_id != self.dataset_id() {
            return Some(format!("{name}: synced with another server or dataset"));
        }
        if snap.outbox_len != 0 {
            return Some(format!("{name}: {} unsent changes", snap.outbox_len));
        }
        if snap.spaces.is_empty() {
            return Some(format!("{name}: holds no space"));
        }
        for (space, held) in &snap.spaces {
            let server = self.server_replica(*space);
            if held.replica != server {
                let mine = held.replica.materialize();
                let theirs = server.materialize();
                let titles = |d: &iwilldo_domain::SpaceData| -> BTreeSet<String> {
                    d.tasks.values().map(|t| t.title.clone()).collect()
                };
                return Some(format!(
                    "{name}: space {space} differs from the server (tasks here {:?}, there {:?})",
                    titles(&mine),
                    titles(&theirs)
                ));
            }
        }
        None
    }

    /// [`TestEnv::snapshot_divergence`] of the replica file at `replica`.
    ///
    /// # Panics
    /// If the file can't be opened as a replica.
    pub fn replica_divergence(&self, name: &str, replica: &Path) -> Option<String> {
        let snap = DeviceStore::open(replica)
            .and_then(|s| s.load())
            .unwrap_or_else(|e| panic!("{name}: the replica {} loads: {e}", replica.display()));
        self.snapshot_divergence(name, &snap)
    }

    fn divergence(&self, devices: &[&Device]) -> Option<String> {
        for d in devices {
            let snap = d.snapshot();
            let name = format!("{}/{}", d.user, d.name);
            if let Some(problem) = self.snapshot_divergence(&name, &snap) {
                return Some(problem);
            }
            let vm = d.view();
            // The pending count is the store's, carried by the local feed
            // (F2), so it is right with several processes on one replica.
            if vm.sync.pending != 0 {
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

async fn start_server(
    config: Config,
    clock: iwilldo_server::Clock,
) -> Result<Running, Box<dyn std::error::Error + Send + Sync>> {
    std::fs::create_dir_all(&config.data_dir)?;
    let store = ServerStore::open(&config.db_path())?;
    iwilldo_server::start_with(
        config,
        store,
        // The whole HTTP surface, as deployed (MCP and REST included).
        ServerOptions {
            clock,
            ..ServerOptions::default()
        },
    )
    .await
}

/// How a device's processes adjust their runtime options.
pub type Tweak = Arc<dyn Fn(&mut Options) + Send + Sync>;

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
    /// Applied to every process of this device.
    tweak: Tweak,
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
        tweak: Tweak,
    ) -> Device {
        Device::open_as(
            name,
            user,
            replica,
            proxy,
            sessions,
            processes,
            sign_in_at,
            tweak,
            &|_| {},
        )
    }

    // Every argument is a different part of a device.
    #[allow(clippy::too_many_arguments)]
    fn open_as(
        name: &str,
        user: &str,
        replica: &Path,
        proxy: Arc<Proxy>,
        sessions: SessionStorage,
        processes: Arc<()>,
        sign_in_at: Option<&str>,
        tweak: Tweak,
        this_process: &dyn Fn(&mut Options),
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
        this_process(&mut options);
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
            tweak,
        };
        device.select(Source::Inbox);
        device
    }

    /// Another process on this device's replica (the desktop's shared
    /// replica: the TUI next to the GUI), signed in through the same
    /// session, on the same network.
    pub fn second_process(&self, name: &str) -> Device {
        self.second_process_with(name, |_| {})
    }

    /// [`Device::second_process`] with this process's options adjusted
    /// further (e.g. real timers).
    pub fn second_process_with(&self, name: &str, adjust: impl Fn(&mut Options)) -> Device {
        Device::open_as(
            name,
            &self.user,
            &self.replica,
            Arc::clone(&self.proxy),
            self.sessions.clone(),
            Arc::clone(&self.processes),
            None,
            Arc::clone(&self.tweak),
            &adjust,
        )
    }

    /// A capture-only process on this device's replica and session, as
    /// `iwilldo add` and the quick-add popup run: it captures `text` and
    /// exits once the capture is in the replica (never waiting for the
    /// network: it doesn't use it).
    pub fn capture_process(&self, text: &str) {
        let process = Device::open_as(
            "capture",
            &self.user,
            &self.replica,
            Arc::clone(&self.proxy),
            self.sessions.clone(),
            Arc::clone(&self.processes),
            None,
            Arc::clone(&self.tweak),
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
            tweak,
        } = self;
        runtime.flush_store();
        drop(runtime);
        Device::open(
            &name, &user, &replica, proxy, sessions, processes, None, tweak,
        )
    }

    /// The device's network (shared by its processes): offline switch,
    /// faults, request counts.
    pub fn network(&self) -> &Proxy {
        &self.proxy
    }

    /// Fires every held timer (debounce, retry, refresh, periodic …) as if
    /// its time had come, and waits for what they led to. Returns how many
    /// fired.
    pub fn fire_timers(&self) -> usize {
        let fired = self.runtime.fire_timers().len();
        self.settle();
        fired
    }

    /// Fires the held timers that are due by the device's clock (a manual
    /// clock the test moved), again until none is, waiting for what they
    /// led to. Returns their delays (ms), in firing order.
    pub fn fire_due_timers(&self) -> Vec<u64> {
        let mut all = Vec::new();
        loop {
            let fired = self.runtime.fire_due_timers();
            if fired.is_empty() {
                return all;
            }
            self.settle();
            all.extend(fired);
        }
    }

    /// The app leaves the screen (an unfocused window, a phone's home
    /// screen).
    pub fn background(&self) {
        self.send(Event::App(AppEvent::Background));
        self.settle();
    }

    /// The app is on the screen again.
    pub fn foreground(&self) {
        self.send(Event::App(AppEvent::Foreground));
        self.settle();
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

    /// Drags the task titled `title` onto the end of `date`'s list in the
    /// plan (a move across days).
    pub fn move_to_day(&self, title: &str, date: &str) {
        let row = self.row(title);
        self.send(Event::Pointer(PointerEvent::Drop {
            rows: vec![row],
            at: DropAt::List {
                list: ListRef::Day {
                    date: date.to_owned(),
                },
                edge: Edge::Bottom,
            },
        }));
        self.settle();
    }

    /// Restores the trashed task titled `title` (the trash overlay's
    /// restore), then closes the overlay.
    pub fn restore(&self, title: &str) {
        self.send(Event::Command {
            command: CommandId::OpenTrash,
        });
        self.settle();
        let Some(OverlayVm::Trash { rows, .. }) = self.view().overlay else {
            panic!("{}/{}: the trash didn't open", self.user, self.name);
        };
        let row = rows
            .into_iter()
            .find(|r| r.title == title)
            .unwrap_or_else(|| panic!("{}/{}: {title:?} isn't in the trash", self.user, self.name))
            .row;
        self.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Modifiers::default(),
        }));
        self.send(Event::Command {
            command: CommandId::RestoreFromTrash,
        });
        self.send(Event::Command {
            command: CommandId::Escape,
        });
        self.settle();
    }

    /// Makes the task titled `title` a recurring template (the repeat-rule
    /// editor), starting today.
    pub fn make_template(&self, title: &str, rule: RuleSpec) {
        self.command_on(title, CommandId::ConvertToTemplate);
        self.send(Event::Dialog(DialogEvent::Rule { rule }));
        self.settle();
    }

    /// Edits the rule of the template titled `title` (its row in the
    /// sources pane).
    pub fn edit_template(&self, title: &str, rule: RuleSpec) {
        let row = self.template_row(title);
        self.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Modifiers::default(),
        }));
        self.send(Event::Command {
            command: CommandId::ConvertToTemplate,
        });
        self.send(Event::Dialog(DialogEvent::Rule { rule }));
        self.settle();
    }

    /// The row of the template titled `title` in the sources pane.
    ///
    /// # Panics
    /// If nothing shows it.
    pub fn template_row(&self, title: &str) -> RowRef {
        self.view()
            .sources
            .lists
            .iter()
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .find(|r| r.kind == RowKind::Template && r.title == title)
            .map(|r| r.row.clone())
            .unwrap_or_else(|| panic!("{}/{}: no template {title:?}", self.user, self.name))
    }
}

/// A daily rule (every `interval` days).
pub fn daily(interval: u32) -> RuleSpec {
    RuleSpec {
        freq: RuleFreq::Daily,
        interval,
        weekdays: Vec::new(),
        month_day: None,
        month: None,
        end: RuleEnd::Never,
    }
}

/// A weekly rule on `weekdays` (0 = Monday … 6 = Sunday).
pub fn weekly(weekdays: &[u32]) -> RuleSpec {
    RuleSpec {
        freq: RuleFreq::Weekly,
        interval: 1,
        weekdays: weekdays.to_vec(),
        month_day: None,
        month: None,
        end: RuleEnd::Never,
    }
}
