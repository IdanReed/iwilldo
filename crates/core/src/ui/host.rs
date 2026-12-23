//! The seam with `data`, as a trait. [`Model`] implements it with
//! `crate::data`'s functions; the unit tests implement it over a bare
//! `SpaceData` (`ui/tests/fake.rs`), so this half is tested on its own.

use iwilldo_domain::ops::Ctx;
use iwilldo_domain::{DomainResult, Id, LocalDate, SpaceData, UserId, Write};

use crate::view_model::{
    AccountSummaryVm, ChipVm, DialogVm, Phase, SettingsVm, SpaceVm, SyncVm, ThemeVm, ToastVm,
    TodayWidgetVm,
};
use crate::{Cmd, Event, Model, data};

use super::Ui;

/// A domain operation run by [`Host::commit`].
pub(crate) type Op<'a> = Box<dyn FnOnce(&SpaceData, &mut Ctx<'_>) -> DomainResult<Vec<Write>> + 'a>;

pub(crate) trait Host {
    fn ui(&self) -> &Ui;
    fn ui_mut(&mut self) -> &mut Ui;

    /// The current space (`None` before load or without a space).
    fn space(&self) -> Option<&SpaceData>;
    fn today(&self) -> LocalDate;
    fn now_ms(&self) -> i64;
    /// The signed-in user (Yours/All, "you").
    fn me(&self) -> Option<UserId>;
    /// The local date of a Unix-ms instant in the shell's zone.
    fn local_date(&self, ms: i64) -> LocalDate;
    /// Whether lists show only the user's tasks (data owns the toggle's
    /// preference, `data::keys::YOURS_ONLY`; the widget filters with it too).
    fn yours_only(&self) -> bool;
    /// A member's chip (name, initials, colour).
    fn member_chip(&self, user: UserId) -> ChipVm;
    /// The id an entity has now (undo/redo re-create deleted entities under
    /// new ids).
    fn current_id(&self, id: Id) -> Id;
    /// The replica is loaded: events may be handled.
    fn is_ready(&self) -> bool;
    /// Keeps an event until [`Host::is_ready`].
    fn defer(&mut self, event: Event);

    fn pref(&self, key: &str) -> Option<String>;
    fn set_pref(&mut self, key: &str, value: String);

    /// One undoable batch (`data::commit`): `true` if it was applied.
    fn commit(&mut self, label: Option<String>, op: Op<'_>) -> (bool, Cmd);
    fn undo(&mut self) -> Cmd;
    fn redo(&mut self) -> Cmd;
    fn toast(&mut self, message: String);
    /// Hands an event to `data::update` (`CommandId::Sync`, confirmed
    /// settings actions).
    fn forward(&mut self, event: Event) -> Cmd;

    /// Task ids in the fork's rank order (the replica's index).
    fn search(&self, query: &str, limit: usize) -> Vec<Id>;
    /// Loads the token and invite lists (Settings opened).
    fn refresh_settings(&mut self) -> Cmd;
    /// `data`'s pending settings confirmation (sign out, delete the space,
    /// remove a member), shown over any dialog of ui's own.
    fn data_confirm(&self) -> Option<DialogVm>;
    fn answer_confirm(&mut self, confirmed: bool) -> Cmd;
    /// The quick-add popup: only the capture editor (ADR 0003 §Quick capture).
    fn capture_only(&self) -> bool;
    /// An Android or iOS shell.
    fn mobile(&self) -> bool;

    // view-model parts `data` owns
    fn phase(&self) -> Phase;
    fn theme_vm(&self) -> ThemeVm;
    fn account_vm(&self) -> AccountSummaryVm;
    fn space_vm(&self) -> Option<SpaceVm>;
    fn sync_vm(&self) -> SyncVm;
    fn settings_vm(&self) -> SettingsVm;
    fn toast_vm(&self) -> Option<ToastVm>;
    fn widget_vm(&self) -> TodayWidgetVm;
}

/// Runs `op` as one batch and returns its value when it was applied.
pub(crate) fn commit_with<T>(
    h: &mut dyn Host,
    label: Option<String>,
    op: impl FnOnce(&SpaceData, &mut Ctx<'_>) -> DomainResult<(T, Vec<Write>)>,
) -> (Option<T>, Cmd) {
    let mut out = None;
    let slot = &mut out;
    let (applied, cmd) = h.commit(
        label,
        Box::new(move |space, ctx| {
            let (value, writes) = op(space, ctx)?;
            *slot = Some(value);
            Ok(writes)
        }),
    );
    (if applied { out } else { None }, cmd)
}

impl Host for Model {
    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn space(&self) -> Option<&SpaceData> {
        data::space(self)
    }

    fn today(&self) -> LocalDate {
        data::today(self)
    }

    fn now_ms(&self) -> i64 {
        data::now_ms(self)
    }

    fn me(&self) -> Option<UserId> {
        data::me(self)
    }

    fn local_date(&self, ms: i64) -> LocalDate {
        data::local_date(self, ms)
    }

    fn yours_only(&self) -> bool {
        data::yours_only(self)
    }

    fn member_chip(&self, user: UserId) -> ChipVm {
        data::member_chip(self, user)
    }

    fn current_id(&self, id: Id) -> Id {
        data::current_id(self, id)
    }

    fn is_ready(&self) -> bool {
        data::is_ready(self)
    }

    fn defer(&mut self, event: Event) {
        data::defer(self, event);
    }

    fn pref(&self, key: &str) -> Option<String> {
        data::pref(self, key)
    }

    fn set_pref(&mut self, key: &str, value: String) {
        data::set_pref(self, key, value);
    }

    fn commit(&mut self, label: Option<String>, op: Op<'_>) -> (bool, Cmd) {
        let (applied, cmd) = data::commit(self, label, move |space, ctx| {
            op(space, ctx).map(|writes| ((), writes))
        });
        (applied.is_some(), cmd)
    }

    fn undo(&mut self) -> Cmd {
        data::undo(self)
    }

    fn redo(&mut self) -> Cmd {
        data::redo(self)
    }

    fn toast(&mut self, message: String) {
        data::toast(self, message);
    }

    fn forward(&mut self, event: Event) -> Cmd {
        data::update(event, self)
    }

    fn search(&self, query: &str, limit: usize) -> Vec<Id> {
        data::search(self, query, limit)
    }

    fn refresh_settings(&mut self) -> Cmd {
        data::refresh_settings(self)
    }

    fn data_confirm(&self) -> Option<DialogVm> {
        data::confirm_dialog(self)
    }

    fn answer_confirm(&mut self, confirmed: bool) -> Cmd {
        data::answer_confirm(self, confirmed)
    }

    fn capture_only(&self) -> bool {
        data::platform(self).is_some_and(|p| p.capture_only)
    }

    fn mobile(&self) -> bool {
        data::mobile(self)
    }

    fn phase(&self) -> Phase {
        data::phase(self)
    }

    fn theme_vm(&self) -> ThemeVm {
        data::theme_vm(self)
    }

    fn account_vm(&self) -> AccountSummaryVm {
        data::account_vm(self)
    }

    fn space_vm(&self) -> Option<SpaceVm> {
        data::space_vm(self)
    }

    fn sync_vm(&self) -> SyncVm {
        data::sync_vm(self)
    }

    fn settings_vm(&self) -> SettingsVm {
        data::settings_vm(self)
    }

    fn toast_vm(&self) -> Option<ToastVm> {
        data::toast_vm(self)
    }

    fn widget_vm(&self) -> TodayWidgetVm {
        data::widget_vm(self)
    }
}
