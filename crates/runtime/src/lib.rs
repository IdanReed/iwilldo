//! `iwilldo-runtime`: the desktop runtime every desktop process runs on (the
//! TUI, the GUI, `iwilldo add`, testkit devices). PLAN §1 "Desktop shells",
//! ADR 0003 §Effects; `docs/runtime.md` is the guide.
//!
//! It runs [`iwilldo_core::IWillDo`] in process (crux's [`Core`], no FFI)
//! and performs every effect once, for both Rust shells:
//!
//! | Effect | Here |
//! |---|---|
//! | `Render` | the shell's [`Shell::render`] gets the new [`ViewModel`] |
//! | `Store` | [`store`]: `iwilldo_store::DeviceStore` on the profile's shared replica |
//! | `Http` | [`http`]: reqwest (rustls); a sync round holds `sync.lock` from building its request to its ack |
//! | `Time` | [`time`]: the [`Clock`] and timers |
//! | `Auth` | [`auth`]: OIDC + PKCE on a loopback redirect; the session in [`session`] |
//! | `Platform` | [`Shell::platform`] first, then [`platform`] (clipboard, `xdg-open`) and [`sse`] |
//! | `Widgets` | ignored (no desktop widget) |
//!
//! **Threads.** One thread owns the core. The store worker owns the SQLite
//! connection and runs requests in order; HTTP, auth and the event stream
//! run on a small tokio runtime; timers on a timer thread. Results come back
//! over the core thread's channel and the core thread resolves them, so the
//! core only ever runs there. The [`watch`]er asks the store worker whether
//! the replica changed, and a change becomes `AppEvent::ReplicaChanged`.

pub mod auth;
pub mod dev;
pub mod http;
pub mod inline;
pub mod lock;
pub mod paths;
pub mod platform;
pub mod session;
pub mod sse;
pub mod store;
pub mod time;
pub mod watch;
#[cfg(windows)]
pub mod windows;

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use crux_core::{Core, Request, RequestHandle};
use crux_http::protocol::{HttpRequest, HttpResult};
use iwilldo_core::{
    Effect, Event, IWillDo, ViewModel,
    effects::{
        AuthOperation, AuthResult, PlatformOperation, StoreOperation, StoreResult, TimeOperation,
        TimeResult,
    },
    event::{AppEvent, PlatformInfo, PlatformKind},
};

pub use auth::{AuthOptions, Browser};
pub use inline::InlineRuntime;
pub use lock::SyncLock;
pub use paths::{Profile, replica_path};
pub use session::{Keyring, SessionStorage};
pub use time::{Clock, ManualClock, Timers};

/// What the runtime needs from its shell.
pub trait Shell: Send + 'static {
    /// A new view model (on the core thread).
    fn render(&mut self, view: ViewModel);

    /// Every `Platform` request, before the runtime performs it. Return true
    /// when the shell performed it itself (the GUI's own clipboard, closing
    /// the quick-add window); the runtime then skips it. `CloseWindow` is
    /// only ever performed here.
    fn platform(&mut self, operation: &PlatformOperation) -> bool {
        let _ = operation;
        false
    }
}

impl<F: FnMut(ViewModel) + Send + 'static> Shell for F {
    fn render(&mut self, view: ViewModel) {
        self(view);
    }
}

/// How to run a process of a profile.
#[derive(Clone, Debug)]
pub struct Options {
    pub profile: Profile,
    pub kind: PlatformKind,
    /// `iwilldo add` and the quick-add popup: capture only, no periodic
    /// sync or event stream.
    pub capture_only: bool,
    /// Lets the core accept a server URL and issuer override (PLAN §4).
    pub debug: bool,
    pub system_dark: bool,
    pub auth: AuthOptions,
    pub clock: Clock,
    pub timers: Timers,
    /// Watch the replica for other processes' writes.
    pub watch: bool,
}

impl Options {
    /// A desktop process of `profile`: the system clock and timers, the
    /// system browser, the session in the Secret Service or the profile's
    /// 0600 file; debug builds allow the server override (and so does
    /// `IWILLDO_DEBUG=1`).
    pub fn new(profile: Profile, kind: PlatformKind) -> Options {
        let storage = SessionStorage::Auto {
            file: profile.session_file.clone(),
            keyring: Keyring::new(&profile.name),
        };
        Options {
            profile,
            kind,
            capture_only: false,
            debug: cfg!(debug_assertions) || std::env::var("IWILLDO_DEBUG").is_ok_and(|v| v == "1"),
            system_dark: false,
            auth: AuthOptions::new(storage, Browser::System),
            clock: Clock::System,
            timers: Timers::Real,
            watch: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("can't start the network worker: {0}")]
    Net(String),
}

// Messages are moved once, from a worker to the core thread; boxing the
// auth answers would buy nothing.
#[allow(clippy::large_enum_variant)]
enum Msg {
    Event(Event),
    Store(Request<StoreOperation>, StoreResult),
    Http(Request<HttpRequest>, HttpResult, Option<SyncLock>),
    /// `sync.lock` was taken (or the wait gave up) for a round's
    /// `Store::SyncRequest`, which can run now.
    Locked(Request<StoreOperation>, Option<SyncLock>),
    Time(Request<TimeOperation>, TimeResult),
    Auth(Request<AuthOperation>, AuthResult),
    /// Run once every request made so far (and everything it led to) has
    /// been answered (timers excepted).
    WhenIdle(Box<dyn FnOnce() + Send>),
    /// Run once no `Store` request is in flight.
    WhenStored(Box<dyn FnOnce() + Send>),
    View(Sender<ViewModel>),
    /// Fire the held timers ([`Timers::Manual`]): all of them, or (true)
    /// only those due by the clock; replies with their delays.
    FireTimers(Sender<Vec<u64>>, bool),
    /// The held timers' delays.
    Timers(Sender<Vec<u64>>),
    Shutdown,
}

enum StoreJob {
    /// A request, and the sync lock to release once it has run.
    Op(Request<StoreOperation>, Option<SyncLock>),
    /// Did the replica change? If so, tell the core.
    Check,
    /// Finish the jobs queued before this one, then stop. (Other senders,
    /// like the watcher's, may outlive the core thread.)
    Stop,
}

/// A running core plus its effect workers. Dropping it lets queued writes
/// finish, then stops every thread.
pub struct Runtime {
    tx: Sender<Msg>,
    core: Option<JoinHandle<()>>,
    watcher: Option<watch::ReplicaWatcher>,
    profile: Profile,
    platform: PlatformInfo,
    replica_error: Option<String>,
}

impl Runtime {
    /// Opens the profile's replica and starts the core thread and the
    /// workers. Call [`Runtime::start_core`] next.
    ///
    /// A replica that can't be opened doesn't stop the runtime: the core
    /// runs in memory and says so ([`Runtime::replica_error`]).
    ///
    /// # Errors
    /// If the network worker can't start.
    ///
    /// # Panics
    /// If a thread can't be spawned.
    pub fn start(options: Options, shell: impl Shell) -> Result<Runtime, RuntimeError> {
        let net = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("iwilldo-net")
            .enable_all()
            .build()
            .map_err(|e| RuntimeError::Net(e.to_string()))?;
        let http_client = http::client().map_err(|e| RuntimeError::Net(e.to_string()))?;
        // Every process of the profile shares the stored session.
        let auth = auth::AuthHandler::new(options.auth.clone())
            .map_err(|e| RuntimeError::Net(e.to_string()))?
            .with_lock_dir(options.profile.session_dir().to_path_buf());

        let profile = options.profile.clone();
        let store = store::StoreHandler::open(&profile.replica, &profile.files_dir);
        let replica_error = store.error().map(str::to_owned);

        let (tx, rx) = mpsc::channel::<Msg>();
        let (store_tx, store_rx) = mpsc::channel::<StoreJob>();
        let store_thread = {
            let core_tx = tx.clone();
            thread::Builder::new()
                .name("iwilldo-store".into())
                .spawn(move || store_worker(store, &store_rx, &core_tx))
                .expect("spawn the store worker")
        };
        let watcher = options.watch.then(|| {
            let store_tx = store_tx.clone();
            watch::watch(&profile.replica, move || {
                let _ = store_tx.send(StoreJob::Check);
            })
        });

        let platform = PlatformInfo {
            kind: options.kind,
            process_node: random_node(),
            files_dir: profile.files_dir.to_string_lossy().into_owned(),
            system_dark: options.system_dark,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            debug: options.debug,
            capture_only: options.capture_only,
        };

        let core = {
            let tx = tx.clone();
            let lock_dir = profile.replica_dir().to_path_buf();
            let clock = options.clock.clone();
            let timers = match options.timers {
                Timers::Real => TimerMode::Real(time::TimerThread::start_with(clock.clone())),
                Timers::Manual => TimerMode::Manual(Vec::new()),
            };
            thread::Builder::new()
                .name("iwilldo-core".into())
                .spawn(move || {
                    CoreThread {
                        core: Core::new(),
                        tx,
                        store: store_tx,
                        net,
                        http: http_client,
                        auth: Arc::new(auth),
                        clock,
                        timers,
                        shell: Box::new(shell),
                        events: None,
                        lock_dir,
                        round_lock: None,
                        locking: false,
                        in_flight: 0,
                        store_in_flight: 0,
                        idle: Vec::new(),
                        stored: Vec::new(),
                    }
                    .serve(&rx, store_thread);
                })
                .expect("spawn the core thread")
        };

        Ok(Runtime {
            tx,
            core: Some(core),
            watcher,
            profile,
            platform,
            replica_error,
        })
    }

    /// Sends an event to the core.
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(Msg::Event(event));
    }

    /// Sends `AppEvent::Start` with this process's [`PlatformInfo`].
    pub fn start_core(&self) {
        self.send(Event::App(AppEvent::Start {
            platform: self.platform.clone(),
        }));
    }

    /// What the core was told about this process.
    pub fn platform(&self) -> &PlatformInfo {
        &self.platform
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Blocks until every request made so far (and everything they led to)
    /// has been answered, timers excepted (a sync round in progress
    /// included).
    pub fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        self.when_idle(move || {
            let _ = tx.send(());
        });
        let _ = rx.recv();
    }

    /// Calls `f` (on the core thread) once every request made so far has
    /// been answered, timers excepted.
    pub fn when_idle(&self, f: impl FnOnce() + Send + 'static) {
        let _ = self.tx.send(Msg::WhenIdle(Box::new(f)));
    }

    /// Blocks until every `Store` request made so far has run: after the
    /// core has handled an edit, it is in the replica file.
    pub fn flush_store(&self) {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(Msg::WhenStored(Box::new(move || {
            let _ = tx.send(());
        })));
        let _ = rx.recv();
    }

    /// The core's current view model.
    ///
    /// # Panics
    /// If the core thread has died.
    pub fn view(&self) -> ViewModel {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Msg::View(tx)).expect("core thread is running");
        rx.recv().expect("core thread is running")
    }

    /// With [`Timers::Manual`]: fires every held timer (as if its time had
    /// come) and returns their delays.
    ///
    /// # Panics
    /// If the core thread has died.
    pub fn fire_timers(&self) -> Vec<u64> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Msg::FireTimers(tx, false))
            .expect("core thread is running");
        rx.recv().expect("core thread is running")
    }

    /// With [`Timers::Manual`]: fires the held timers whose time has come
    /// by the [`Clock`] (armed at least their delay ago, as the clock reads
    /// now; a test moves a [`ManualClock`] forward, then calls this), in the
    /// order they fall due, and returns their delays. Timers they arm wait
    /// for the next call.
    ///
    /// # Panics
    /// If the core thread has died.
    pub fn fire_due_timers(&self) -> Vec<u64> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Msg::FireTimers(tx, true))
            .expect("core thread is running");
        rx.recv().expect("core thread is running")
    }

    /// With [`Timers::Manual`]: the held timers' delays (ms).
    ///
    /// # Panics
    /// If the core thread has died.
    pub fn held_timers(&self) -> Vec<u64> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Msg::Timers(tx))
            .expect("core thread is running");
        rx.recv().expect("core thread is running")
    }

    /// Why the replica couldn't be opened, if it couldn't.
    pub fn replica_error(&self) -> Option<&str> {
        self.replica_error.as_deref()
    }

    /// Why the inotify watcher isn't running, if it isn't (other processes'
    /// writes then show up within the fallback poll interval instead).
    pub fn watcher_degraded(&self) -> Option<&str> {
        self.watcher.as_ref().and_then(|w| w.degraded.as_deref())
    }

    /// Takes the profile's single-flight sync lock, if no other process
    /// holds it.
    ///
    /// # Errors
    /// If the lock file can't be created or locked.
    pub fn try_sync_lock(&self) -> std::io::Result<Option<SyncLock>> {
        SyncLock::try_acquire(self.profile.replica_dir())
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(core) = self.core.take() {
            let _ = core.join();
        }
    }
}

enum TimerMode {
    Real(time::TimerThread),
    Manual(Vec<HeldTimer>),
}

/// A `Time::After` held by [`Timers::Manual`].
struct HeldTimer {
    millis: u64,
    /// The clock's reading when it was armed.
    armed_at: i64,
    request: Request<TimeOperation>,
}

impl HeldTimer {
    /// When the clock says it should fire.
    fn due_at(&self) -> i64 {
        self.armed_at
            .saturating_add(i64::try_from(self.millis).unwrap_or(i64::MAX))
    }
}

struct CoreThread {
    core: Core<IWillDo>,
    tx: Sender<Msg>,
    store: Sender<StoreJob>,
    net: tokio::runtime::Runtime,
    http: reqwest::Client,
    auth: Arc<auth::AuthHandler>,
    clock: Clock,
    timers: TimerMode,
    shell: Box<dyn Shell>,
    /// The open event stream (`ListenEvents`).
    events: Option<sse::Listener>,
    lock_dir: PathBuf,
    /// `sync.lock`, held from a round's `Store::SyncRequest` (taken before
    /// the request is built from the replica) until its `Store::Ack` has
    /// run, or released when the POST fails or the core goes idle.
    round_lock: Option<SyncLock>,
    /// A round's request is waiting for `sync.lock`.
    locking: bool,
    /// Store, HTTP and auth requests not answered yet.
    in_flight: usize,
    store_in_flight: usize,
    idle: Vec<Box<dyn FnOnce() + Send>>,
    stored: Vec<Box<dyn FnOnce() + Send>>,
}

impl CoreThread {
    fn serve(mut self, rx: &Receiver<Msg>, store_thread: JoinHandle<()>) {
        'outer: while let Ok(first) = rx.recv() {
            // Drain whatever is queued before rendering once.
            let mut render = false;
            let mut next = Some(first);
            while let Some(msg) = next {
                match msg {
                    Msg::Shutdown => break 'outer,
                    msg => render |= self.handle(msg),
                }
                next = rx.try_recv().ok();
            }
            if render {
                self.shell.render(self.core.view());
            }
            if self.store_in_flight == 0 {
                for f in self.stored.drain(..) {
                    f();
                }
            }
            if self.in_flight == 0 {
                // No round can be waiting on anything: whatever ended it
                // (an error, a stale reply, a reload), the lock goes.
                self.round_lock = None;
                for f in self.idle.drain(..) {
                    f();
                }
            }
        }
        self.events = None;
        // Let queued writes finish before the process can exit.
        let _ = self.store.send(StoreJob::Stop);
        let _ = store_thread.join();
        self.net.shutdown_background();
    }

    /// Handles one message; true if the core asked to render.
    fn handle(&mut self, msg: Msg) -> bool {
        let effects = match msg {
            Msg::Event(event) => self.core.process_event(event),
            Msg::Store(mut request, result) => {
                self.in_flight -= 1;
                self.store_in_flight -= 1;
                self.resolve(&mut request, result)
            }
            Msg::Http(mut request, result, lock) => {
                self.in_flight -= 1;
                if http::is_sync_post(&request.operation) {
                    let ok = matches!(&result, HttpResult::Ok(r) if (200..300).contains(&r.status));
                    if lock.is_some() {
                        self.round_lock = lock;
                    } else if !ok {
                        // The core applies no response: the round is over
                        // (a 401's retry re-posts the same request).
                        self.round_lock = None;
                    }
                }
                self.resolve(&mut request, result)
            }
            Msg::Locked(request, lock) => {
                self.locking = false;
                if lock.is_some() {
                    self.round_lock = lock;
                }
                let _ = self.store.send(StoreJob::Op(request, None));
                return false;
            }
            Msg::Auth(mut request, result) => {
                self.in_flight -= 1;
                self.resolve(&mut request, result)
            }
            Msg::Time(mut request, result) => self.resolve(&mut request, result),
            Msg::WhenIdle(f) => {
                self.idle.push(f);
                return false;
            }
            Msg::WhenStored(f) => {
                self.stored.push(f);
                return false;
            }
            Msg::View(reply) => {
                let _ = reply.send(self.core.view());
                return false;
            }
            Msg::FireTimers(reply, due_only) => {
                let now = self.clock.now().0;
                let fire = match &mut self.timers {
                    TimerMode::Manual(held) if due_only => {
                        let (mut due, wait): (Vec<_>, Vec<_>) = std::mem::take(held)
                            .into_iter()
                            .partition(|t| t.due_at() <= now);
                        *held = wait;
                        // In the order they fall due.
                        due.sort_by_key(HeldTimer::due_at);
                        due
                    }
                    // In the order they were armed.
                    TimerMode::Manual(held) => std::mem::take(held),
                    TimerMode::Real(_) => Vec::new(),
                };
                let _ = reply.send(fire.iter().map(|t| t.millis).collect());
                let mut effects = Vec::new();
                for mut timer in fire {
                    effects.extend(self.resolve(&mut timer.request, TimeResult::Elapsed));
                }
                effects
            }
            Msg::Timers(reply) => {
                let held = match &self.timers {
                    TimerMode::Manual(held) => held.iter().map(|t| t.millis).collect(),
                    TimerMode::Real(_) => Vec::new(),
                };
                let _ = reply.send(held);
                return false;
            }
            Msg::Shutdown => unreachable!("handled by run"),
        };
        self.run(effects)
    }

    fn resolve<Op>(&mut self, request: &mut Request<Op>, output: Op::Output) -> Vec<Effect>
    where
        Op: crux_core::capability::Operation,
    {
        self.core
            .resolve(request, output)
            .expect("requests resolve once")
    }

    /// Routes effects (and what synchronous answers lead to); true if the
    /// core asked to render.
    fn run(&mut self, effects: Vec<Effect>) -> bool {
        let mut queue: VecDeque<Effect> = effects.into();
        let mut render = false;
        while let Some(effect) = queue.pop_front() {
            match effect {
                Effect::Render(_) => render = true,
                Effect::Time(mut request) => match request.operation {
                    TimeOperation::Now => {
                        let (epoch_ms, utc_offset_ms) = self.clock.now();
                        queue.extend(self.resolve(
                            &mut request,
                            TimeResult::Now {
                                epoch_ms,
                                utc_offset_ms,
                            },
                        ));
                    }
                    TimeOperation::After { millis } => match &mut self.timers {
                        TimerMode::Real(timers) => {
                            let tx = self.tx.clone();
                            timers.after(std::time::Duration::from_millis(millis), move || {
                                let _ = tx.send(Msg::Time(request, TimeResult::Elapsed));
                            });
                        }
                        TimerMode::Manual(held) => held.push(HeldTimer {
                            millis,
                            armed_at: self.clock.now().0,
                            request,
                        }),
                    },
                },
                Effect::Store(request) => {
                    self.in_flight += 1;
                    self.store_in_flight += 1;
                    match request.operation {
                        // Single-flight sync: the round takes `sync.lock`
                        // before its request is built from the replica, so
                        // it sees what another process's round pushed,
                        // pulled and acked (current cursors, a smaller
                        // outbox). Other operations don't wait meanwhile.
                        StoreOperation::SyncRequest { .. }
                            if self.round_lock.is_none() && !self.locking =>
                        {
                            self.locking = true;
                            let tx = self.tx.clone();
                            let dir = self.lock_dir.clone();
                            self.net.spawn(async move {
                                let lock = http::acquire_file(dir, lock::LOCK_FILE).await;
                                let _ = tx.send(Msg::Locked(request, lock));
                            });
                        }
                        // The round's last step: the lock goes once it ran.
                        StoreOperation::Ack { .. } => {
                            let lock = self.round_lock.take();
                            let _ = self.store.send(StoreJob::Op(request, lock));
                        }
                        _ => {
                            let _ = self.store.send(StoreJob::Op(request, None));
                        }
                    }
                }
                Effect::Http(request) => {
                    self.in_flight += 1;
                    let tx = self.tx.clone();
                    let client = self.http.clone();
                    // A token refresh goes through the shared session.
                    let refresh = http::is_refresh_post(&request.operation)
                        .then(|| (Arc::clone(&self.auth), self.clock.now().0));
                    self.net.spawn(async move {
                        let result = match refresh {
                            Some((auth, now_ms)) => {
                                auth.refresh(&client, &request.operation, now_ms).await
                            }
                            None => http::perform(&client, &request.operation).await,
                        };
                        let _ = tx.send(Msg::Http(request, result, None));
                    });
                }
                Effect::Auth(request) => {
                    self.in_flight += 1;
                    let tx = self.tx.clone();
                    let auth = Arc::clone(&self.auth);
                    let now_ms = self.clock.now().0;
                    self.net.spawn(async move {
                        let result = auth.perform(request.operation.clone(), now_ms).await;
                        let _ = tx.send(Msg::Auth(request, result));
                    });
                }
                Effect::Platform(mut request) => {
                    self.platform(&request.operation);
                    if !matches!(request.handle, RequestHandle::Never) {
                        queue.extend(self.resolve(&mut request, ()));
                    }
                }
                Effect::Widgets(mut request) => {
                    if !matches!(request.handle, RequestHandle::Never) {
                        queue.extend(self.resolve(&mut request, ()));
                    }
                }
            }
        }
        render
    }

    fn platform(&mut self, operation: &PlatformOperation) {
        if self.shell.platform(operation) {
            return;
        }
        match operation {
            PlatformOperation::OpenUrl { url } => {
                let _ = auth::xdg_open(url);
            }
            PlatformOperation::CopyText { text } => {
                let _ = platform::copy_text(text);
            }
            PlatformOperation::ListenEvents { url, bearer } => {
                let tx = self.tx.clone();
                let refused = self.tx.clone();
                // Replaces (and so closes) the previous stream.
                self.events = Some(sse::listen(
                    self.net.handle(),
                    url.clone(),
                    bearer.clone(),
                    move |hint| {
                        let _ = tx.send(Msg::Event(Event::App(AppEvent::ServerHint {
                            space: hint.space.to_string(),
                            seq: hint.seq,
                        })));
                    },
                    // The token went stale (the server ends a stream at its
                    // expiry): the core refreshes and listens again.
                    move || {
                        let _ = refused.send(Msg::Event(Event::App(AppEvent::EventsRefused)));
                    },
                ));
            }
            PlatformOperation::StopEvents => self.events = None,
            PlatformOperation::Haptic | PlatformOperation::CloseWindow => {}
        }
    }
}

fn store_worker(mut store: store::StoreHandler, rx: &Receiver<StoreJob>, core: &Sender<Msg>) {
    let mut queued = None;
    loop {
        let Some(job) = queued.take().or_else(|| rx.recv().ok()) else {
            return;
        };
        match job {
            StoreJob::Op(request, lock) => {
                let result = store.execute(&request.operation);
                drop(lock);
                let _ = core.send(Msg::Store(request, result));
            }
            StoreJob::Stop => return,
            StoreJob::Check => {
                // A burst of checks needs only one query.
                while let Ok(next) = rx.try_recv() {
                    if !matches!(next, StoreJob::Check) {
                        queued = Some(next);
                        break;
                    }
                }
                if store.foreign_commit() {
                    let _ = core.send(Msg::Event(Event::App(AppEvent::ReplicaChanged)));
                }
            }
        }
    }
}

/// A view model for before the core's first render (phase `Loading`,
/// everything empty), for shells to start from.
pub fn loading_view() -> ViewModel {
    use iwilldo_core::{
        event::{Flow, MobileTab, PaletteName, PlanMode, Source, SplitDirection, ThemeChoice},
        view_model::{
            AccountSummaryVm, AccountVm, LayoutVm, PaneSizesVm, Phase, PlanVm, SelectionVm,
            SourcesVm, SyncState, SyncVm, ThemeVm, TodayWidgetVm,
        },
    };
    ViewModel {
        phase: Phase::Loading,
        theme: ThemeVm {
            choice: ThemeChoice::System,
            dark: false,
            name: PaletteName::ClaudeLight,
            palette: iwilldo_core::palette::palette(PaletteName::ClaudeLight),
        },
        account: AccountSummaryVm {
            account: AccountVm::SignedOut,
            server_url: String::new(),
        },
        welcome: None,
        space: None,
        sources: SourcesVm {
            entries: Vec::new(),
            selected: Source::Inbox,
            lists: Vec::new(),
            stash: None,
        },
        plan: PlanVm {
            mode: PlanMode::Today,
            title: String::new(),
            overdue: None,
            overdue_label: String::new(),
            days: Vec::new(),
        },
        detail: None,
        editing: None,
        dialog: None,
        placing: None,
        overlay: None,
        layout: LayoutVm {
            sources_visible: true,
            split: SplitDirection::SideBySide,
            plan_share: 30,
            sources_flow: Flow::Across,
            plan_flow: Flow::Down,
            sizes: PaneSizesVm::default(),
            detail_visible: false,
            zen: false,
            mobile_tab: MobileTab::Plan,
            select_mode: false,
        },
        selection: SelectionVm {
            focus: None,
            label: String::new(),
            count: 0,
            actions: Vec::new(),
            clipboard: None,
        },
        sync: SyncVm {
            state: SyncState::SignedOut,
            label: String::new(),
            pending: 0,
        },
        toast: None,
        widget: TodayWidgetVm {
            title: String::new(),
            rows: Vec::new(),
            overdue: String::new(),
            empty: String::new(),
        },
    }
}

/// A random per-process HLC node for the ids this process mints.
pub fn random_node() -> u64 {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("OS randomness");
    // Below 2^63 and never 0 (reserved for generated stamps).
    (u64::from_le_bytes(bytes) >> 1).max(1)
}

#[cfg(test)]
mod tests;
