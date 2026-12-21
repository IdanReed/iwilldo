//! The IWillDo Crux core (`iwilldo-core`), PLAN §1–2, ADR 0003.
//!
//! It owns every behaviour of the app: the sources, plan and detail panes,
//! the command set, focus and selection, edits, drops, undo/redo, quick
//! capture, recurring generation on the device, trash, search, settings,
//! auth and sync. Shells render the [`ViewModel`] and perform effects; they
//! report commands ([`Event::Command`]), pointer gestures
//! ([`event::PointerEvent`]) and submitted text, never deciding what they
//! mean.
//!
//! - Domain rules come from `iwilldo-domain` (operations, drop rules,
//!   queries, recurrence, capture, search); replication from `iwilldo-sync`.
//! - Every local edit is one batch: the domain's writes, stamped with one
//!   HLC tick, applied to the in-memory replica, persisted with
//!   `Store::ApplyLocal`, recorded for undo, and followed by a debounced sync.
//! - Every multi-step flow is a chain of single-await requests and internal
//!   events (Crux #577; Idid ADR 0005 task discipline).

pub mod effects;
pub mod event;
pub mod view_model;

use crux_core::{App, Command};

pub use effects::Effect;
pub use event::{CommandId, Event};
pub use view_model::ViewModel;

/// The app.
#[derive(Default)]
pub struct IWillDo;

/// The core's state. Its fields are B1's (M2) to design; ADR 0003 §Model
/// lists what it holds.
#[derive(Default, Debug)]
pub struct Model {
    _private: (),
}

/// Replies of multi-step flows (never cross the FFI). B1's to design.
#[derive(Clone, Debug, PartialEq)]
pub enum Internal {}

impl App for IWillDo {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewModel;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        let _ = (event, model);
        todo!("M2 B1")
    }

    fn view(&self, model: &Model) -> ViewModel {
        let _ = model;
        todo!("M2 B1")
    }
}
