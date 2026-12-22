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
//! Internally the core is two halves with one seam (M2 tracks B1a, B1b):
//! - [`data`] (B1a): lifecycle, the replica and its batches ([`data::commit`]),
//!   undo/redo, recurring generation, auth, sync, settings and the management
//!   API, widgets, toasts. It handles `App`, `Settings`, `Widget` and
//!   internal events.
//! - [`ui`] (B1b): navigation, focus and selection, the command set,
//!   editing, dialogs, drops, capture, search and trash views, and the whole
//!   view model. It handles `Command`, `Pointer`, `Edit`, `Nav`, `Dialog` and
//!   `Capture` events, and changes data only through [`data::commit`].
//! - Every multi-step flow is a chain of single-await requests and internal
//!   events (Crux #577; Idid ADR 0005 task discipline).

pub mod data;
pub mod effects;
pub mod event;
pub mod palette;
pub mod ui;
pub mod view_model;

use crux_core::{App, Command, render::render};

/// The fake shell (B1a's), for this crate's tests and other crates' (feature `testing`).
#[cfg(any(test, feature = "testing"))]
pub use data::testing;
pub use effects::Effect;
pub use event::{CommandId, Event};
pub use view_model::ViewModel;

pub type Cmd = Command<Effect, Event>;

/// The app.
#[derive(Default)]
pub struct IWillDo;

/// The core's state: B1a's half and B1b's half.
#[derive(Default, Debug)]
pub struct Model {
    pub data: data::Data,
    pub ui: ui::Ui,
}

/// Replies of multi-step flows (never cross the FFI).
#[derive(Clone, Debug, PartialEq)]
pub enum Internal {
    /// B1a's internal events.
    Data(data::DataInternal),
    /// B1b's internal events (if it needs any).
    Ui(ui::UiInternal),
}

impl Event {
    // Used by B1a/B1b's flows (M2); unused in the bare contract.
    #[allow(dead_code)]
    pub(crate) fn internal(internal: Internal) -> Event {
        Event::Internal(Box::new(internal))
    }
}

/// Routes an event to the half that handles it.
pub(crate) fn dispatch(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::App(_) | Event::Settings(_) | Event::Widget(_) | Event::Internal(_) => {
            data::update(event, model)
        }
        Event::Command { .. }
        | Event::Pointer(_)
        | Event::Edit(_)
        | Event::Nav(_)
        | Event::Dialog(_)
        | Event::Capture { .. } => ui::update(event, model),
    }
}

impl App for IWillDo {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewModel;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Cmd {
        if data::holds(&event, model) {
            // Nothing changed yet: the event runs on the clock's answer.
            return data::hold(event, model);
        }
        dispatch(event, model)
            .and(data::after_update(model))
            .and(render())
    }

    fn view(&self, model: &Model) -> ViewModel {
        ui::view(model)
    }
}
