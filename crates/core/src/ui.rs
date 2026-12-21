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
//! - `rows`: row identity (`RowRef` ⇄ ids), drop sources and targets.
//! - `screen`: what every pane shows, in order, and the focus geometry
//!   (columns of stacked lists) computed from it; the view model and the
//!   commands both read it, so focus moves over exactly what is shown.
//! - `commands`, `edit`, `dialogs`, `pointer`, `nav`: the event handlers.
//! - `view`, `format`: the view model.

mod commands;
mod dialogs;
mod edit;
mod format;
mod host;
mod nav;
mod pointer;
mod rows;
mod screen;
mod state;
mod view;

#[cfg(test)]
mod tests;

use crate::view_model::ViewModel;
use crate::{Cmd, Event, Model};

pub use state::{ConfirmAction, ConfirmRequest, Ui};

/// B1b's internal events (none: every ui flow is synchronous).
#[derive(Clone, Debug, PartialEq)]
pub enum UiInternal {}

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

/// Asks the user to confirm, then sends `request.event` back through
/// [`crate::data::update`] (seam for B1a's settings confirmations: deleting
/// the space, removing a member). The dialog is `DialogVm::Confirm`.
pub fn confirm(model: &mut Model, request: ConfirmRequest) {
    dialogs::ask(model, request);
}

pub(crate) fn handle(h: &mut dyn host::Host, event: Event) -> Cmd {
    // Before the replica is loaded: keep a capture (`iwilldo add` sends it
    // right after `Start`; a popup may submit before the load) for later.
    if !h.is_ready() {
        let capture = match &event {
            Event::Capture { .. } => true,
            Event::Edit(crate::event::EditEvent::Submit { .. }) => {
                h.ui().editing.is_none() && h.capture_only()
            }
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
        // Routed to `data` by `lib.rs`; nothing to do here.
        Event::App(_) | Event::Settings(_) | Event::Widget(_) | Event::Internal(_) => Cmd::done(),
    }
}
