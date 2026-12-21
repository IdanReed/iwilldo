//! The FFI surface over `iwilldo-core`, exported with BoltFFI (PLAN §1, §2;
//! ADR 0003 §Effects).
//!
//! An [`EffectRouter`] wraps the Crux [`Core`]:
//! - `Store` requests go to the store worker ([`store::Store`] over
//!   `iwilldo_store::DeviceStore`, on its own thread);
//! - everything else (`Render`, `Http`, `Time`, `Auth`, `Platform`,
//!   `Widgets`) is serialized (bincode) as the shell-facing [`Effect`] and
//!   handed to the shell through [`CruxShell::process_effects`].
//!
//! All effects reach the shell through that callback, asynchronously and
//! possibly from a Rust worker thread, so [`CoreFfi::update`] and
//! [`CoreFfi::resolve`] return nothing. Shells must hop to their UI thread.
//! `Platform` and `Widgets` are notifications: the shell performs them and
//! never resolves them.

mod dev;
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
use iwilldo_core::IWillDo;
use iwilldo_core::effects::{
    AuthOperation, PlatformOperation, StoreOperation, StoreResult, TimeOperation, WidgetsOperation,
};

pub use crate::dev::seed_local_space;
use crate::worker::{AfterPanic, Worker};

/// The effects a shell performs. This, not `iwilldo_core::Effect`, is what
/// gets serialized and what gets foreign types, so the Rust-handled `Store`
/// never appears in shell code (Idid S2 gotcha 4). Each shell-bound core
/// effect is mapped onto it explicitly in the routing closure below. The
/// variant order is the wire format: append, never reorder.
#[effect(facet_typegen)]
#[derive(Debug)]
pub enum Effect {
    Render(RenderOperation),
    Http(HttpRequest),
    Time(TimeOperation),
    Auth(AuthOperation),
    Platform(PlatformOperation),
    Widgets(WidgetsOperation),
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
    /// Create a core over the replica at `db_path` (created if missing,
    /// parent directories included). `files_dir` is where the store may
    /// write files the core asks for (the unsynced changes it exports when
    /// the server's dataset was replaced); pass the same directory as
    /// `PlatformInfo.files_dir`. Send `AppEvent::Start` next.
    ///
    /// # Panics
    /// If the store's worker thread can't be spawned.
    pub fn new(shell: Arc<dyn CruxShell>, db_path: String, files_dir: String) -> Self {
        let mut slot = None;
        let out = &mut slot;
        // The route builder is `FnOnce` with no `'static` bound, so it can hand
        // the worker back out through `out` (Idid S2 gotcha 17).
        let router = EffectRouter::new(Core::new(), move |routes: EffectRoutes| {
            let path = PathBuf::from(db_path);
            let files = PathBuf::from(files_dir);
            // A panic answers its request with an error rather than killing
            // the thread (which would leave every later request unresolved).
            // The store may be mid-transaction then, so it stops for good.
            let store = Arc::new(Worker::spawn(
                "iwilldo-store",
                routes.router.clone(),
                AfterPanic::Fail,
                move || store::Store::open(&path, &files),
                store::Store::execute,
                StoreResult::Error,
            ));
            *out = Some(Arc::clone(&store));

            move |effect| {
                let to_shell = match effect {
                    iwilldo_core::Effect::Store(request) => return store.handle(request),
                    iwilldo_core::Effect::Render(r) => Effect::Render(r),
                    iwilldo_core::Effect::Http(r) => Effect::Http(r),
                    iwilldo_core::Effect::Time(r) => Effect::Time(r),
                    iwilldo_core::Effect::Auth(r) => Effect::Auth(r),
                    iwilldo_core::Effect::Platform(r) => Effect::Platform(r),
                    iwilldo_core::Effect::Widgets(r) => Effect::Widgets(r),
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
    /// Only `Http`, `Time` and `Auth` requests are resolved; `Platform` and
    /// `Widgets` are notifications.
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
