//! B1b's half of the core (ADR 0003 §Behaviour): navigation, focus and
//! selection, the command set, editing, dialogs, drops, quick capture,
//! search and trash views, and the whole view model. Data changes go
//! through [`crate::data::commit`], [`crate::data::undo`]/[`crate::data::redo`].

use crate::view_model::ViewModel;
use crate::{Cmd, Event, Model};

/// B1b's state (ADR 0003 §Model: navigation, focus, selection, select
/// mode, editing, dialog, clipboard, overlays, panes).
#[derive(Default, Debug)]
pub struct Ui {
    _private: (),
}

/// B1b's internal events (if any).
#[derive(Clone, Debug, PartialEq)]
pub enum UiInternal {}

/// `Command`, `Pointer`, `Edit`, `Nav`, `Dialog` and `Capture` events.
pub fn update(event: Event, model: &mut Model) -> Cmd {
    let _ = (event, model);
    todo!("M2 B1b")
}

/// The whole view model, including the parts B1a's state feeds (sync
/// status, settings, toasts, the widget): B1a exposes what B1b needs
/// through `crate::data`'s API.
pub fn view(model: &Model) -> ViewModel {
    let _ = model;
    todo!("M2 B1b")
}
