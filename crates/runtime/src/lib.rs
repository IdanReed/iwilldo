//! `iwilldo-runtime`: the desktop runtime every desktop process runs on (the
//! TUI, the GUI, `iwilldo add`, tests).
//!
//! It runs [`iwilldo_spike_core::IWillDo`] in process (crux's [`Core`], no FFI) and
//! performs every effect once:
//!
//! - `Store` on rusqlite ([`store`]), at the profile's shared replica
//!   ([`paths`]);
//! - `Http` on reqwest ([`http`]);
//! - `Render` by handing the new [`ViewModel`] to the shell's callback.
//!
//! **Threads.** One thread owns the core. The store worker owns the SQLite
//! connection; the HTTP worker is a small tokio runtime. Workers send results
//! back over the core thread's channel, and the core thread resolves them, so
//! the core only ever runs on its own thread. The [`watch`]er asks the store
//! worker to check for other processes' commits, and a foreign commit becomes
//! [`Event::ReplicaChanged`].

pub mod http;
pub mod inline;
pub mod lock;
pub mod paths;
pub mod store;
pub mod watch;

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

use crux_core::{Core, Request};
use crux_http::protocol::{HttpRequest, HttpResult};
use iwilldo_spike_core::{Effect, Event, IWillDo, StoreOperation, StoreResult, ViewModel};

pub use inline::InlineRuntime;
pub use lock::SyncLock;
pub use paths::replica_path;

/// Something went wrong starting the runtime.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("can't open the replica at {path}: {source}")]
    Replica {
        path: PathBuf,
        source: rusqlite::Error,
    },
    #[error("can't start the HTTP worker: {0}")]
    Http(std::io::Error),
}

/// The shell's render callback: called on the core thread with each new
/// view model.
pub type OnRender = Box<dyn FnMut(ViewModel) + Send>;

enum Msg {
    Event(Event),
    Store(Request<StoreOperation>, StoreResult),
    Http(Request<HttpRequest>, HttpResult),
    /// Reply once every effect requested so far has completed.
    Flush(Sender<()>),
    View(Sender<ViewModel>),
    Shutdown,
}

enum StoreJob {
    Op(Request<StoreOperation>),
    /// Did another connection commit? If so, tell the core.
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
    watcher: watch::ReplicaWatcher,
    replica: PathBuf,
    node: u64,
}

impl Runtime {
    /// Opens the replica at `replica` and starts the core thread and the
    /// workers. Send [`Event::Start`] (see [`Runtime::start_core`]) next.
    ///
    /// # Errors
    /// If the replica can't be opened or the HTTP worker can't start.
    ///
    /// # Panics
    /// If a thread can't be spawned.
    pub fn start(
        replica: &Path,
        on_render: impl FnMut(ViewModel) + Send + 'static,
    ) -> Result<Runtime, RuntimeError> {
        let store = store::Store::open(replica).map_err(|source| RuntimeError::Replica {
            path: replica.to_path_buf(),
            source,
        })?;
        let http = http::HttpWorker::new().map_err(RuntimeError::Http)?;
        let (tx, rx) = mpsc::channel::<Msg>();

        let (store_tx, store_rx) = mpsc::channel::<StoreJob>();
        let store_thread = {
            let core_tx = tx.clone();
            thread::Builder::new()
                .name("iwilldo-store".into())
                .spawn(move || store_worker(store, &store_rx, &core_tx))
                .expect("spawn the store worker")
        };

        let watcher = {
            let store_tx = store_tx.clone();
            watch::watch(replica, move || {
                let _ = store_tx.send(StoreJob::Check);
            })
        };

        let core = {
            let tx = tx.clone();
            let on_render: OnRender = Box::new(on_render);
            thread::Builder::new()
                .name("iwilldo-core".into())
                .spawn(move || {
                    CoreThread {
                        core: Core::new(),
                        tx,
                        store: store_tx,
                        http,
                        on_render,
                        in_flight: 0,
                        puts_in_flight: 0,
                        stale_load: false,
                        flushes: Vec::new(),
                    }
                    .run(&rx, store_thread);
                })
                .expect("spawn the core thread")
        };

        Ok(Runtime {
            tx,
            core: Some(core),
            watcher,
            replica: replica.to_path_buf(),
            node: random_node(),
        })
    }

    /// Sends an event to the core.
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(Msg::Event(event));
    }

    /// Sends [`Event::Start`] with this process's node id.
    pub fn start_core(&self) {
        self.send(Event::Start { node: self.node });
    }

    /// This process's random node id (task ids minted here can't collide
    /// with another process's).
    pub fn node(&self) -> u64 {
        self.node
    }

    /// Blocks until every effect requested so far (and everything they led
    /// to) has completed: after `send(Add)` + `flush()`, the write is
    /// committed.
    pub fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Msg::Flush(tx)).is_ok() {
            let _ = rx.recv();
        }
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

    pub fn replica(&self) -> &Path {
        &self.replica
    }

    /// Why the inotify watcher isn't running, if it isn't (other processes'
    /// writes then show up within the fallback poll interval instead).
    pub fn watcher_degraded(&self) -> Option<&str> {
        self.watcher.degraded.as_deref()
    }

    /// Takes the profile's single-flight sync lock, if no other process
    /// holds it.
    ///
    /// # Errors
    /// If the lock file can't be created or locked.
    pub fn try_sync_lock(&self) -> std::io::Result<Option<SyncLock>> {
        let dir = self
            .replica
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        SyncLock::try_acquire(dir)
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

struct CoreThread {
    core: Core<IWillDo>,
    tx: Sender<Msg>,
    store: Sender<StoreJob>,
    http: http::HttpWorker,
    on_render: OnRender,
    /// Store and HTTP requests not answered yet.
    in_flight: usize,
    puts_in_flight: usize,
    /// A load was answered while one of our writes was still queued behind
    /// it, so the loaded rows may lack that write.
    stale_load: bool,
    flushes: Vec<Sender<()>>,
}

impl CoreThread {
    fn run(mut self, rx: &Receiver<Msg>, store_thread: JoinHandle<()>) {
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
                (self.on_render)(self.core.view());
            }
            if self.in_flight == 0 {
                for flush in self.flushes.drain(..) {
                    let _ = flush.send(());
                }
            }
        }
        // Let queued writes finish before the process can exit.
        let _ = self.store.send(StoreJob::Stop);
        let _ = store_thread.join();
        self.http.shutdown();
    }

    /// Handles one message; true if the core asked to render.
    fn handle(&mut self, msg: Msg) -> bool {
        let effects = match msg {
            Msg::Event(event) => self.core.process_event(event),
            Msg::Store(mut request, result) => {
                self.in_flight -= 1;
                let was_put = matches!(request.operation, StoreOperation::Put { .. });
                if was_put {
                    self.puts_in_flight -= 1;
                } else if self.puts_in_flight > 0 {
                    self.stale_load = true;
                }
                let mut effects = self
                    .core
                    .resolve(&mut request, result)
                    .expect("store requests resolve once");
                if was_put && self.puts_in_flight == 0 && self.stale_load {
                    // The spike core replaces its rows with whatever a load
                    // returns, so a load answered before our own write landed
                    // would hide that write until the next reload: reload now.
                    self.stale_load = false;
                    effects.extend(self.core.process_event(Event::ReplicaChanged));
                }
                effects
            }
            Msg::Http(mut request, result) => {
                self.in_flight -= 1;
                self.core
                    .resolve(&mut request, result)
                    .expect("http requests resolve once")
            }
            Msg::Flush(reply) => {
                self.flushes.push(reply);
                return false;
            }
            Msg::View(reply) => {
                let _ = reply.send(self.core.view());
                return false;
            }
            Msg::Shutdown => unreachable!("handled by run"),
        };
        let mut render = false;
        for effect in effects {
            render |= self.route(effect);
        }
        render
    }

    fn route(&mut self, effect: Effect) -> bool {
        match effect {
            Effect::Render(_) => return true,
            Effect::Store(request) => {
                self.in_flight += 1;
                if matches!(request.operation, StoreOperation::Put { .. }) {
                    self.puts_in_flight += 1;
                }
                let _ = self.store.send(StoreJob::Op(request));
            }
            Effect::Http(request) => {
                self.in_flight += 1;
                let tx = self.tx.clone();
                let operation = request.operation.clone();
                self.http.spawn(operation, move |result| {
                    let _ = tx.send(Msg::Http(request, result));
                });
            }
        }
        false
    }
}

fn store_worker(mut store: store::Store, rx: &Receiver<StoreJob>, core: &Sender<Msg>) {
    let mut queued = None;
    loop {
        let Some(job) = queued.take().or_else(|| rx.recv().ok()) else {
            return;
        };
        match job {
            StoreJob::Op(request) => {
                let result = store.execute(&request.operation);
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
                if store.foreign_commit().unwrap_or(false) {
                    let _ = core.send(Msg::Event(Event::ReplicaChanged));
                }
            }
        }
    }
}

/// A random per-process node id.
fn random_node() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    hasher.finish()
}

#[cfg(test)]
mod tests;
