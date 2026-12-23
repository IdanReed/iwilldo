//! B1b's half of the core (ADR 0003 §Behaviour): navigation, focus and
//! selection, the command set, editing, dialogs, drops, quick capture,
//! search and trash views, and the whole view model. Data changes go
//! through [`crate::data::commit`], [`crate::data::undo`]/[`crate::data::redo`].
//!
//! Layout of the half:
//! - `host`: the seam with `data` as a trait ([`host::Host`]), implemented
//!   for [`Model`] with `crate::data`'s functions; the unit tests implement
//!   it over a bare `SpaceData`.
//! - `state`: [`Ui`] (what isn't persisted) and the device preferences this
//!   half owns the meaning of (persisted through `data::set_pref`).
//! - `period`: the days each plan mode shows, and stepping through them.
//! - `rows`: row identity (`RowRef` ⇄ ids), drop sources and targets.
//! - `screen`: what every pane shows, in order, and the focus geometry
//!   (columns of stacked lists) computed from it; the view model and the
//!   commands both read it, so focus moves over exactly what is shown.
//! - `placing`: quick add's second step, a target moved over the lists.
//! - `capture`: the capture sheet, quick add where there are no panes.
//! - `commands`, `edit`, `dialogs`, `pointer`, `nav`: the event handlers.
//! - `view`, `format`: the view model.

mod capture;
mod commands;
mod dialogs;
mod edit;
pub(crate) mod format;
mod host;
mod nav;
mod period;
mod placing;
mod pointer;
mod rows;
mod screen;
pub(crate) mod state;
mod view;

#[cfg(test)]
mod tests;

use crate::view_model::ViewModel;
use crate::{Cmd, Event, Model};

pub use state::Ui;

/// B1b's internal events.
#[derive(Clone, Debug, PartialEq)]
pub enum UiInternal {
    /// The store answered the save of a `capture_only` process's task.
    CaptureSaved(crate::effects::StoreResult),
}

/// `Command`, `Pointer`, `Edit`, `Nav`, `Dialog` and `Capture` events.
pub fn update(event: Event, model: &mut Model) -> Cmd {
    handle(model, event)
}

/// The whole view model, including the parts B1a's state feeds (sync
/// status, settings, toasts, the widget): B1a exposes what B1b needs
/// through `crate::data`'s API.
pub fn view(model: &Model) -> ViewModel {
    view::view(model)
}

pub(crate) fn handle(h: &mut dyn host::Host, event: Event) -> Cmd {
    // Before the replica is loaded: keep a capture (`iwilldo add` sends it
    // right after `Start`; a popup may submit before the load) for later.
    if !h.is_ready() {
        let capture = match &event {
            Event::Capture { .. } => true,
            Event::Edit(crate::event::EditEvent::Submit { .. }) => h.capture_only(),
            _ => false,
        };
        if capture {
            h.defer(event);
            return Cmd::done();
        }
    }
    match event {
        Event::Command { command } => commands::run(h, command),
        Event::Pointer(event) => pointer::handle(h, event),
        Event::Edit(event) => edit::handle(h, event),
        Event::Nav(event) => nav::handle(h, event),
        Event::Dialog(event) => dialogs::handle(h, event),
        Event::Capture { text } => edit::capture(h, &text),
        Event::Internal(internal) => match *internal {
            crate::Internal::Ui(UiInternal::CaptureSaved(result)) => edit::capture_saved(h, result),
            crate::Internal::Data(_) => Cmd::done(),
        },
        // Routed to `data` by `lib.rs`; nothing to do here.
        Event::App(_) | Event::Settings(_) | Event::Widget(_) => Cmd::done(),
    }
}
