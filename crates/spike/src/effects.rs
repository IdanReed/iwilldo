//! The core's effects (M0 spike contract).
//!
//! `Store` is handled in Rust: by `iwilldo-ffi`'s `EffectRouter` on mobile and
//! by `iwilldo-runtime` on the desktop. Its payloads are plain Rust types and
//! never cross the FFI. `Render` and `Http` go to the shell (mobile) or to the
//! runtime (desktop). The FFI crate defines its own shell-visible `Effect`
//! with only the shell-bound variants (Idid S2 gotcha 4).

use crux_core::{capability::Operation, macros::effect, render::RenderOperation};
use crux_http::protocol::HttpRequest;

use crate::event::ListId;

#[effect]
#[derive(Debug)]
pub enum Effect {
    Render(RenderOperation),
    Store(StoreOperation),
    Http(HttpRequest),
}

/// One stored task row. The spike stores whole rows; M1's DeviceStore
/// replaces this with per-field registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    pub id: String,
    pub title: String,
    pub done: bool,
    pub list: ListId,
    /// Position in `list`, ascending.
    pub ord: i64,
}

/// A request to the device replica.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreOperation {
    /// Every row.
    Load,
    /// Upsert these rows (by id), in one transaction.
    Put { rows: Vec<TaskRow> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreResult {
    Loaded { rows: Vec<TaskRow> },
    Written,
    Error { message: String },
}

impl Operation for StoreOperation {
    type Output = StoreResult;
}
