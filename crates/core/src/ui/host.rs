//! The seam with `data`, as a trait. [`Model`] implements it with
//! `crate::data`'s functions; the unit tests implement it over a bare
//! `SpaceData` (`ui/tests/fake.rs`), so this half is tested on its own.

use iwilldo_domain::ops::Ctx;
use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{DomainResult, Id, LocalDate, SpaceData, UserId, Write};

use crate::view_model::{Phase, SettingsVm, SpaceVm, SyncVm, ThemeVm, ToastVm, TodayWidgetVm};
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

    /// Task ids in the fork's rank order.
    fn search(&self, query: &str, limit: usize) -> Vec<Id>;
    /// The quick-add popup: only the capture editor (ADR 0003 §Quick capture).
    fn capture_only(&self) -> bool;

    // view-model parts `data` owns
    fn phase(&self) -> Phase;
    fn theme_vm(&self) -> ThemeVm;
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
        data::actor(self).user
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
        // `data` keeps no index accessor in the seam yet: build one per
        // query (contract request in B1b's report).
        match self.space() {
            Some(space) => SearchIndex::build(space).search(space, query, limit),
            None => Vec::new(),
        }
    }

    fn capture_only(&self) -> bool {
        // The platform info lives in `data` and the seam doesn't expose it
        // yet (contract request in B1b's report).
        false
    }

    fn phase(&self) -> Phase {
        data::phase(self)
    }

    fn theme_vm(&self) -> ThemeVm {
        data::theme_vm(self)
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
