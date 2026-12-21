//! [`InlineRuntime`]: the core on the calling thread, for deterministic shell
//! tests.
//!
//! gpui's test scheduler treats a wake from another thread as
//! non-determinism, so its `test-support` tests can't use [`crate::Runtime`]'s
//! threads. This runs the same core against the same `DeviceStore` replica,
//! performing each request synchronously inside [`InlineRuntime::send`] and
//! rendering before it returns:
//!
//! - `Store` and `Time::Now`: performed at once (the [`Clock`] of its
//!   options);
//! - `Auth`: `Load`, `Store` and `SignOut` on the session storage; `SignIn`
//!   is held (there is no browser);
//! - `Http` requests and `Time::After` timers are held: tests answer or fire
//!   them;
//! - `Platform`: the shell's hook only (tests never touch the real
//!   clipboard or browser).

use crux_core::{Core, Request, RequestHandle};
use crux_http::protocol::{HttpRequest, HttpResult};
use iwilldo_core::{
    Effect, Event, IWillDo, ViewModel,
    effects::{AuthOperation, AuthResult, TimeOperation, TimeResult},
    event::{AppEvent, PlatformInfo},
};

use crate::{Clock, Options, SessionStorage, Shell, store::StoreHandler};

pub struct InlineRuntime {
    core: Core<IWillDo>,
    store: StoreHandler,
    sessions: SessionStorage,
    clock: Clock,
    shell: Box<dyn Shell>,
    platform: PlatformInfo,
    http: Vec<Request<HttpRequest>>,
    sign_ins: Vec<Request<AuthOperation>>,
    timers: Vec<(u64, Request<TimeOperation>)>,
}

impl InlineRuntime {
    /// Opens the profile's replica. Call [`InlineRuntime::start_core`] next.
    pub fn open(options: &Options, shell: impl Shell) -> InlineRuntime {
        let profile = &options.profile;
        InlineRuntime {
            core: Core::new(),
            store: StoreHandler::open(&profile.replica, &profile.files_dir),
            sessions: options.auth.storage.clone(),
            clock: options.clock.clone(),
            shell: Box::new(shell),
            platform: PlatformInfo {
                kind: options.kind,
                process_node: crate::random_node(),
                files_dir: profile.files_dir.to_string_lossy().into_owned(),
                system_dark: options.system_dark,
                app_version: env!("CARGO_PKG_VERSION").to_owned(),
                debug: options.debug,
                capture_only: options.capture_only,
            },
            http: Vec::new(),
            sign_ins: Vec::new(),
            timers: Vec::new(),
        }
    }

    /// Sends `AppEvent::Start`.
    pub fn start_core(&mut self) {
        let platform = self.platform.clone();
        self.send(Event::App(AppEvent::Start { platform }));
    }

    /// Processes `event` and everything it leads to, then renders (if the
    /// core asked to) before returning.
    pub fn send(&mut self, event: Event) {
        let effects = self.core.process_event(event);
        self.run(effects);
    }

    /// If the replica changed (another process or runtime wrote it), tells
    /// the core, as the threaded runtime's watcher would.
    pub fn check_replica(&mut self) {
        if self.store.foreign_commit() {
            self.send(Event::App(AppEvent::ReplicaChanged));
        }
    }

    pub fn view(&self) -> ViewModel {
        self.core.view()
    }

    /// HTTP requests the core made, unanswered.
    pub fn pending_http(&self) -> Vec<HttpRequest> {
        self.http.iter().map(|r| r.operation.clone()).collect()
    }

    /// Answers the oldest held HTTP request.
    ///
    /// # Panics
    /// If none is held.
    pub fn answer_http(&mut self, result: HttpResult) {
        assert!(!self.http.is_empty(), "no HTTP request is pending");
        let mut request = self.http.remove(0);
        let effects = self.resolve(&mut request, result);
        self.run(effects);
    }

    /// Answers the held `SignIn`.
    ///
    /// # Panics
    /// If none is held.
    pub fn answer_sign_in(&mut self, result: AuthResult) {
        assert!(!self.sign_ins.is_empty(), "no sign-in is pending");
        let mut request = self.sign_ins.remove(0);
        let effects = self.resolve(&mut request, result);
        self.run(effects);
    }

    /// Fires every held timer; returns their delays.
    pub fn fire_timers(&mut self) -> Vec<u64> {
        let held = std::mem::take(&mut self.timers);
        let delays = held.iter().map(|(ms, _)| *ms).collect();
        for (_, mut request) in held {
            let effects = self.resolve(&mut request, TimeResult::Elapsed);
            self.run(effects);
        }
        delays
    }

    /// The held timers' delays.
    pub fn held_timers(&self) -> Vec<u64> {
        self.timers.iter().map(|(ms, _)| *ms).collect()
    }

    fn resolve<Op>(&mut self, request: &mut Request<Op>, output: Op::Output) -> Vec<Effect>
    where
        Op: crux_core::capability::Operation,
    {
        self.core
            .resolve(request, output)
            .expect("requests resolve once")
    }

    fn run(&mut self, effects: Vec<Effect>) {
        let mut queue: std::collections::VecDeque<Effect> = effects.into();
        let mut render = false;
        while let Some(effect) = queue.pop_front() {
            match effect {
                Effect::Render(_) => render = true,
                Effect::Store(mut request) => {
                    let result = self.store.execute(&request.operation);
                    queue.extend(self.resolve(&mut request, result));
                }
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
                    TimeOperation::After { millis } => self.timers.push((millis, request)),
                },
                Effect::Auth(mut request) => {
                    let result = match &request.operation {
                        AuthOperation::Load => match self.sessions.load() {
                            Ok(Some(session)) => AuthResult::Session { session },
                            Ok(None) => AuthResult::None,
                            Err(message) => AuthResult::Error { message },
                        },
                        AuthOperation::Store { session } => match self.sessions.store(session) {
                            Ok(()) => AuthResult::Done,
                            Err(message) => AuthResult::Error { message },
                        },
                        AuthOperation::SignOut => match self.sessions.clear() {
                            Ok(()) => AuthResult::Done,
                            Err(message) => AuthResult::Error { message },
                        },
                        AuthOperation::SignIn { .. } => {
                            self.sign_ins.push(request);
                            continue;
                        }
                    };
                    queue.extend(self.resolve(&mut request, result));
                }
                Effect::Http(request) => self.http.push(request),
                Effect::Platform(mut request) => {
                    self.shell.platform(&request.operation);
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
        if render {
            self.shell.render(self.core.view());
        }
    }
}
