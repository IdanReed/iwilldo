//! The FFI surface over `iwilldo-core`, exported with BoltFFI (PLAN §1, §2).
//!
//! An [`EffectRouter`] wraps the Crux [`Core`]:
//! - `Store` requests go to the store worker ([`store::Store`], rusqlite on its
//!   own thread);
//! - everything else (`Render`, `Http`) is serialized (bincode) as the
//!   shell-facing [`Effect`] and handed to the shell through
//!   [`CruxShell::process_effects`].
//!
//! All effects reach the shell through that callback, asynchronously and
//! possibly from a Rust worker thread, so [`CoreFfi::update`] and
//! [`CoreFfi::resolve`] return nothing. Shells must hop to their UI thread.

mod log;
pub mod store;
pub mod worker;

use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};

use crux_core::{
    Core,
    bridge::{BincodeFfiFormat, EffectId},
    effects::{EffectRouter, Routes, routes::Serialized},
    macros::effect,
    render::RenderOperation,
};
use crux_http::protocol::HttpRequest;
use iwilldo_spike_core::{IWillDo, StoreOperation, StoreResult};

use crate::worker::{AfterPanic, Worker};

/// The effects a shell performs. This, not `iwilldo_spike_core::Effect`, is what
/// gets serialized and what gets foreign types, so the Rust-handled `Store`
/// never appears in shell code (Idid S2 gotcha 4). Each shell-bound core
/// effect is mapped onto it explicitly in the routing closure below.
#[effect(facet_typegen)]
#[derive(Debug)]
pub enum Effect {
    Render(RenderOperation),
    Http(HttpRequest),
}

/// Implemented by the shell.
///
/// `boltffi` parses the source without evaluating `#[cfg]`, so FFI-visible
/// signatures must not be cfg-dependent.
#[boltffi::export]
pub trait CruxShell: Send + Sync {
    /// Effects for the shell to perform: bincode `Vec<Request<Effect>>`.
    /// May be called on any thread.
    fn process_effects(&self, bytes: Vec<u8>);
}

#[derive(Clone)]
struct EffectRoutes {
    serialized: Arc<Serialized<IWillDo, Self, BincodeFfiFormat>>,
    router: Weak<EffectRouter<IWillDo, Self>>,
}

impl Routes<IWillDo> for EffectRoutes {
    fn new(router: Weak<EffectRouter<IWillDo, Self>>) -> Self {
        Self {
            serialized: Arc::new(Serialized::new(router.clone())),
            router,
        }
    }
}

/// The core, as the shell sees it.
///
/// Dropping it (Kotlin: `close()`, Swift: releasing it) finishes pending
/// writes before returning, so a new core on the same file never races the
/// previous one.
pub struct CoreFfi {
    router: Arc<EffectRouter<IWillDo, EffectRoutes>>,
    store: Arc<Worker<StoreOperation>>,
}

impl Drop for CoreFfi {
    fn drop(&mut self) {
        self.store.shutdown();
    }
}

#[boltffi::export]
#[allow(clippy::needless_pass_by_value)] // FFI signatures take owned values
impl CoreFfi {
    /// Create a core persisting to the SQLite file at `db_path` (created if
    /// missing, parent directories included). Send `Event::Start` next.
    ///
    /// # Panics
    /// If the store's worker thread can't be spawned.
    pub fn new(shell: Arc<dyn CruxShell>, db_path: String) -> Self {
        let mut slot = None;
        let out = &mut slot;
        // The route builder is `FnOnce` with no `'static` bound, so it can hand
        // the worker back out through `out` (Idid S2 gotcha 17).
        let router = EffectRouter::new(Core::new(), move |routes: EffectRoutes| {
            let path = PathBuf::from(db_path);
            // A panic answers its request with an error rather than killing
            // the thread (which would leave every later request unresolved).
            // The store may be mid-transaction then, so it stops for good.
            let store = Arc::new(Worker::spawn(
                "iwilldo-store",
                routes.router.clone(),
                AfterPanic::Fail,
                move || store::Store::open(&path),
                store::Store::execute,
                |message| StoreResult::Error { message },
            ));
            *out = Some(Arc::clone(&store));

            move |effect| {
                let to_shell = match effect {
                    iwilldo_spike_core::Effect::Store(request) => return store.handle(request),
                    iwilldo_spike_core::Effect::Render(r) => Effect::Render(r),
                    iwilldo_spike_core::Effect::Http(r) => Effect::Http(r),
                };
                let bytes = routes
                    .serialized
                    .serialize(to_shell)
                    .expect("shell-bound requests always serialize");
                shell.process_effects(bytes);
            }
        });
        let store = slot.expect("EffectRouter::new runs the route builder");
        Self { router, store }
    }

    /// Send a bincode-serialized `Event`.
    ///
    /// # Panics
    /// If `event` is not a valid serialized `Event` (a shell bug).
    pub fn update(&self, event: &[u8]) {
        self.router
            .routes
            .serialized
            .update(event)
            .expect("shell sent an undecodable event");
    }

    /// Resolve the request `effect_id` with a bincode-serialized output.
    ///
    /// # Panics
    /// If the id is unknown or already resolved, or `output` doesn't decode.
    pub fn resolve(&self, effect_id: u32, output: &[u8]) {
        self.router
            .routes
            .serialized
            .resolve(EffectId(effect_id), output)
            .expect("shell resolved an unknown request or sent an undecodable output");
    }

    /// The current `ViewModel`, bincode-serialized.
    ///
    /// # Panics
    /// Never in practice: a `ViewModel` always serializes.
    #[must_use]
    pub fn view(&self) -> Vec<u8> {
        self.router
            .routes
            .serialized
            .view()
            .expect("a ViewModel always serializes")
    }
}
