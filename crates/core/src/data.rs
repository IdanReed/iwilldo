//! B1a's half of the core (ADR 0003 §Behaviour): lifecycle, the replica and
//! its edit batches, undo/redo, recurring generation, auth, sync, settings
//! and the management API, widgets and toasts.
//!
//! The seam with [`crate::ui`] is the `pub` API below: `ui` reads the
//! current space and clock through it, and changes data only with
//! [`commit`] (one undoable batch), [`undo`]/[`redo`] and the settings
//! helpers. B1a may add to this API (additively); changing an existing
//! signature needs the orchestrator.

use iwilldo_domain::{Creator, DomainResult, LocalDate, SpaceData, SpaceId, Write};

use crate::view_model::{Phase, SettingsVm, SpaceVm, SyncVm, ThemeVm, ToastVm, TodayWidgetVm};
use crate::{Cmd, Event, Model};

/// B1a's state (ADR 0003 §Model: lifecycle, clock, account, replicas,
/// server-owned data, prefs, undo stacks, sync state, toasts).
#[derive(Default, Debug)]
pub struct Data {
    _private: (),
}

/// B1a's internal events.
#[derive(Clone, Debug, PartialEq)]
pub enum DataInternal {}

/// `App`, `Settings`, `Widget` and internal events.
pub fn update(event: Event, model: &mut Model) -> Cmd {
    let _ = (event, model);
    todo!("M2 B1a")
}

/// Runs after every update: persists changed prefs, pushes the widget when
/// its view model changed, arms timers. Must be cheap when nothing changed.
pub fn after_update(model: &mut Model) -> Cmd {
    let _ = model;
    todo!("M2 B1a")
}

/// The current space's data (`None` before load or without a space).
pub fn space(model: &Model) -> Option<&SpaceData> {
    let _ = model;
    todo!("M2 B1a")
}

/// The current space's id.
pub fn space_id(model: &Model) -> Option<SpaceId> {
    let _ = model;
    todo!("M2 B1a")
}

/// The local date now (the shell's zone), and the wall clock.
pub fn today(model: &Model) -> LocalDate {
    let _ = model;
    todo!("M2 B1a")
}

pub fn now_ms(model: &Model) -> i64 {
    let _ = model;
    todo!("M2 B1a")
}

/// The signed-in user and the acting creator (for `Ctx::actor`).
pub fn actor(model: &Model) -> Creator {
    let _ = model;
    todo!("M2 B1a")
}

/// Runs a domain operation in the current space with a fresh `Ctx` (ids
/// from the HLC, `now`, `today`, the actor) and commits its writes as one
/// undoable batch labelled `undo_label` (the toast text, e.g. "Moved 2
/// tasks"; `None` = no toast, still undoable). On `Err` nothing changes
/// and the error is shown as a toast. Returns the batch's command (persist,
/// sync debounce, toast).
pub fn commit<T>(
    model: &mut Model,
    undo_label: Option<String>,
    op: impl FnOnce(&SpaceData, &mut iwilldo_domain::ops::Ctx) -> DomainResult<(T, Vec<Write>)>,
) -> (Option<T>, Cmd) {
    let _ = (model, undo_label, op);
    todo!("M2 B1a")
}

pub fn undo(model: &mut Model) -> Cmd {
    let _ = model;
    todo!("M2 B1a")
}

pub fn redo(model: &mut Model) -> Cmd {
    let _ = model;
    todo!("M2 B1a")
}

/// Shows a toast (no undo).
pub fn toast(model: &mut Model, message: String) {
    let _ = (model, message);
    todo!("M2 B1a")
}

// ── view-model parts B1a owns (B1b composes them into the ViewModel) ──

pub fn phase(model: &Model) -> Phase {
    let _ = model;
    todo!("M2 B1a")
}

pub fn theme_vm(model: &Model) -> ThemeVm {
    let _ = model;
    todo!("M2 B1a")
}

pub fn space_vm(model: &Model) -> Option<SpaceVm> {
    let _ = model;
    todo!("M2 B1a")
}

pub fn sync_vm(model: &Model) -> SyncVm {
    let _ = model;
    todo!("M2 B1a")
}

pub fn settings_vm(model: &Model) -> SettingsVm {
    let _ = model;
    todo!("M2 B1a")
}

pub fn toast_vm(model: &Model) -> Option<ToastVm> {
    let _ = model;
    todo!("M2 B1a")
}

pub fn widget_vm(model: &Model) -> TodayWidgetVm {
    let _ = model;
    todo!("M2 B1a")
}

/// Device preferences B1b owns the meaning of (plan mode, panes, zen,
/// expanded tree nodes, the selected source …), persisted by B1a with
/// `Store::SetPref` in `after_update`.
pub fn pref(model: &Model, key: &str) -> Option<String> {
    let _ = (model, key);
    todo!("M2 B1a")
}

pub fn set_pref(model: &mut Model, key: &str, value: String) {
    let _ = (model, key, value);
    todo!("M2 B1a")
}
