//! B1a's half of the core (ADR 0003 §Behaviour): lifecycle, the replica and
//! its edit batches, undo/redo, recurring generation, auth, sync, settings
//! and the management API, widgets and toasts.
//!
//! The seam with [`crate::ui`] is the `pub` API below: `ui` reads the
//! current space and clock through it, and changes data only with
//! [`commit`] (one undoable batch), [`undo`]/[`redo`] and the settings
//! helpers. B1a may add to this API (additively); changing an existing
//! signature needs the orchestrator.
//!
//! Additions to the contract's seam (all additive, documented in
//! `docs/core.md`): [`keys`] (the preference keys this half reads),
//! [`is_ready`]/[`defer`] (events that arrive before the replica is
//! loaded), [`me`], [`yours_only`], [`platform`], [`search`],
//! [`confirm_dialog`]/[`answer_confirm`] (settings confirmations),
//! [`refresh_settings`] (load the token and invite lists when Settings
//! opens), [`current_id`] (ids re-created by undo/redo), [`commit_in`],
//! [`toast_with_undo`], [`member_chip`], [`search_index`], [`utc_offset_ms`]
//! and [`local_date`].
//!
//! Internals live in private modules under `data/`: `replica` (spaces,
//! batches, merges, generation), `undo`, `lifecycle` (start, clock,
//! timers), `account` (sign-in, tokens, authorized requests), `sync`
//! (rounds), `api` and `settings` (the management API), `vm` (the view-model
//! parts) and `prefs`.

mod account;
mod api;
mod cmd;
mod format;
mod lifecycle;
mod prefs;
mod replica;
mod settings;
mod sync;
#[cfg(any(test, feature = "testing"))]
#[path = "testing.rs"]
pub mod testing;
mod undo;
mod vm;

use crux_core::Command;
use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{Creator, DomainResult, Id, LocalDate, SpaceData, SpaceId, UserId, Write};

use crate::event::{AppEvent, PlatformInfo, SettingsEvent, WidgetEvent};
use crate::view_model::{
    AccountSummaryVm, DialogVm, Phase, SettingsVm, SpaceVm, SyncVm, ThemeVm, ToastVm, TodayWidgetVm,
};
use crate::{Cmd, Event, Model};

pub use prefs::keys;

/// B1a's state (ADR 0003 §Model: lifecycle, clock, account, replicas,
/// server-owned data, prefs, undo stacks, sync state, toasts).
#[derive(Default, Debug)]
pub struct Data {
    pub(crate) life: lifecycle::Life,
    pub(crate) clock: lifecycle::Clock,
    pub(crate) timers: cmd::Timers,
    pub(crate) replica: replica::Replica,
    pub(crate) prefs: prefs::Prefs,
    pub(crate) account: account::Account,
    pub(crate) sync: sync::SyncState,
    pub(crate) history: undo::History,
    pub(crate) settings: settings::SettingsState,
    pub(crate) toasts: vm::Toasts,
    pub(crate) widget: vm::WidgetState,
}

/// B1a's internal events (replies of single-await requests; ADR 0005 task
/// discipline). Their payload types are private to the data half.
#[derive(Clone, Debug, PartialEq)]
pub enum DataInternal {
    /// `Store::Load` (start, reload).
    Loaded(u64, effects::StoreResult),
    /// `Time::Now`, and what the reading is for.
    Now(effects::TimeResult, lifecycle::Pending),
    /// A timer elapsed: its kind and the generation it was armed with.
    Timer(cmd::TimerKind, u64),
    /// `Store::ApplyLocal` / `Store::SetPref` answered.
    Saved(effects::StoreResult),
    /// `Auth::Load`.
    AuthLoaded(Box<effects::AuthResult>),
    /// `Auth::SignIn`.
    SignedIn(u64, Box<effects::AuthResult>),
    /// `Auth::Store` / an expiry's `Auth::SignOut` (nothing to do).
    AuthDone(Box<effects::AuthResult>),
    /// A confirmed sign-out's `Auth::SignOut`.
    SignedOut(u64, Box<effects::AuthResult>),
    /// `Store::Reset` (then a fresh load).
    ResetDone(u64, effects::StoreResult),
    /// The token endpoint answered a refresh.
    Refreshed(
        account::RefreshTag,
        Box<cmd::HttpOutcome<account::TokenResponse>>,
    ),
    /// The stored session, read after the identity provider refused this
    /// refresh token (the refused token travels along).
    RefusalLoaded(account::RefreshTag, String, Box<effects::AuthResult>),
    /// A sync round's steps.
    RequestRead(sync::RoundTag, effects::StoreResult),
    SyncAnswered(
        sync::RoundTag,
        Box<cmd::HttpOutcome<iwilldo_sync::SyncResponse>>,
        /// The response's `Date` header (the server's clock), Unix ms.
        Option<i64>,
    ),
    /// `Store::Restamp` answered (after a `clock_drift`).
    Restamped(sync::RoundTag, effects::StoreResult),
    ResponseApplied(sync::RoundTag, effects::StoreResult),
    Acked(sync::RoundTag, effects::StoreResult),
    /// `Store::ChangesSince` (another desktop process wrote the replica).
    Feed(u64, effects::StoreResult),
    /// A management API call answered.
    Api(Box<api::ApiTag>, Box<cmd::HttpOutcome<Vec<u8>>>),
}

use crate::effects;

// ───────────────────────────── update ─────────────────────────────

/// Whether `event` is something the user did, on a replica that is ready:
/// it waits for a clock reading of its own ([`hold`]). Everything else is
/// handled at once.
pub(crate) fn holds(event: &Event, model: &Model) -> bool {
    !matches!(event, Event::App(_) | Event::Internal(_)) && is_ready(model)
}

/// Keeps `event` until the clock is read, and asks for that reading, so an
/// edit carries the time it was made and not the last reading's (which can
/// be a minute old). Held events run in the order they came, one per
/// reading.
pub(crate) fn hold(event: Event, model: &mut Model) -> Cmd {
    model.data.life.held.push_back(event);
    cmd::now(lifecycle::Pending::Held)
}

/// `App`, `Settings`, `Widget` and internal events.
pub fn update(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::App(event) => app_event(event, model),
        Event::Settings(event) => {
            let look = matches!(
                event,
                SettingsEvent::SetTheme { .. } | SettingsEvent::SetPalette { .. }
            );
            if !is_ready(model) && !look {
                defer(model, Event::Settings(event));
                return Command::done();
            }
            settings::update(event, model)
        }
        Event::Widget(event) => widget_event(event, model),
        Event::Internal(internal) => match *internal {
            crate::Internal::Data(internal) => internal_event(internal, model),
            // `ui` handles its own internal events; `lib.rs` routes every
            // internal event here, so pass B1b's on.
            other @ crate::Internal::Ui(_) => crate::ui::update(Event::internal(other), model),
        },
        // Routed to `ui` by `lib.rs`.
        other => crate::ui::update(other, model),
    }
}

fn app_event(event: AppEvent, model: &mut Model) -> Cmd {
    match event {
        AppEvent::Start { platform } => lifecycle::start(platform, model),
        AppEvent::Foreground => lifecycle::foreground(model),
        AppEvent::Background => lifecycle::background(model),
        AppEvent::SystemTheme { dark } => {
            model.data.life.system_dark = dark;
            model.data.widget.touch();
            Command::done()
        }
        AppEvent::ServerHint { space, seq } => {
            if !is_ready(model) {
                defer(model, Event::App(AppEvent::ServerHint { space, seq }));
                return Command::done();
            }
            sync::on_hint(&space, seq, model)
        }
        AppEvent::ReplicaChanged => {
            if !is_ready(model) {
                // The load that is running (or ran) reads the change.
                return Command::done();
            }
            lifecycle::replica_changed(model)
        }
        AppEvent::BackgroundSync => {
            if !is_ready(model) {
                defer(model, Event::App(AppEvent::BackgroundSync));
                return Command::done();
            }
            sync::trigger(model)
        }
        // Before the replica is ready nothing listens yet: startup opens
        // the stream with a fresh token.
        AppEvent::EventsRefused if !is_ready(model) => Command::done(),
        AppEvent::EventsRefused => account::events_refused(model),
    }
}

fn widget_event(event: WidgetEvent, model: &mut Model) -> Cmd {
    if !is_ready(model) {
        defer(model, Event::Widget(event));
        return Command::done();
    }
    match event {
        WidgetEvent::ToggleDone { task } => {
            let Ok(task) = task.parse::<Id>() else {
                return Command::done();
            };
            let Some(space) = model.data.replica.space_of_task(task, space_id(model)) else {
                return Command::done();
            };
            let (_, cmd) = commit_in(model, space, None, |data, ctx| {
                iwilldo_domain::ops::toggle_done(data, ctx, &[task]).map(|w| ((), w))
            });
            cmd
        }
        WidgetEvent::Refresh => {
            model.data.widget.force();
            Command::done()
        }
    }
}

fn internal_event(event: DataInternal, model: &mut Model) -> Cmd {
    match event {
        DataInternal::Loaded(epoch, result) => lifecycle::on_loaded(epoch, result, model),
        DataInternal::Now(time, pending) => lifecycle::on_now(time, pending, model),
        DataInternal::Timer(kind, generation) => lifecycle::on_timer(kind, generation, model),
        DataInternal::Saved(result) => replica::on_saved(result, model),
        DataInternal::AuthLoaded(result) => account::on_auth_loaded(*result, model),
        DataInternal::SignedIn(epoch, result) => account::on_signed_in(epoch, *result, model),
        DataInternal::AuthDone(_) => Command::done(),
        DataInternal::SignedOut(epoch, _) => account::on_signed_out(epoch, model),
        DataInternal::ResetDone(epoch, result) => account::on_reset(epoch, result, model),
        DataInternal::Refreshed(tag, outcome) => account::on_refreshed(tag, *outcome, model),
        DataInternal::RefusalLoaded(tag, refused, result) => {
            account::on_refusal_loaded(tag, &refused, *result, model)
        }
        DataInternal::RequestRead(tag, result) => sync::on_request(tag, result, model),
        DataInternal::SyncAnswered(tag, outcome, date) => {
            sync::on_response(tag, *outcome, date, model)
        }
        DataInternal::Restamped(tag, result) => sync::on_restamped(tag, result, model),
        DataInternal::ResponseApplied(tag, result) => sync::on_applied(tag, result, model),
        DataInternal::Acked(tag, result) => sync::on_acked(tag, result, model),
        DataInternal::Feed(epoch, result) => lifecycle::on_feed(epoch, result, model),
        DataInternal::Api(tag, outcome) => api::on_answer(*tag, *outcome, model),
    }
}

/// Runs after every update: persists changed prefs, pushes the widget when
/// its view model changed, arms timers. Must be cheap when nothing changed.
pub fn after_update(model: &mut Model) -> Cmd {
    let prefs = prefs::persist(model);
    let toast = vm::arm_toast_timer(model);
    let widget = vm::push_widget(model);
    prefs.and(toast).and(widget)
}

// ───────────────────────────── reads ─────────────────────────────

/// The current space's data (`None` before load or without a space).
pub fn space(model: &Model) -> Option<&SpaceData> {
    let id = space_id(model)?;
    model.data.replica.spaces.get(&id).map(|s| &s.data)
}

/// The current space's id.
pub fn space_id(model: &Model) -> Option<SpaceId> {
    replica::current_space(&model.data)
}

/// The local date now (the shell's zone), and the wall clock.
pub fn today(model: &Model) -> LocalDate {
    model.data.clock.today()
}

pub fn now_ms(model: &Model) -> i64 {
    model.data.clock.now_ms()
}

/// The shell zone's UTC offset at the last clock reading (ms).
pub fn utc_offset_ms(model: &Model) -> i64 {
    model.data.clock.offset_ms()
}

/// The local date of a Unix-ms instant in the shell's zone (for labels
/// such as "Created … · 3 Dec" and "Deleted 3 days ago").
pub fn local_date(model: &Model, ms: i64) -> LocalDate {
    format::local_date(ms, model.data.clock.offset_ms())
}

/// The signed-in user and the acting creator (for `Ctx::actor`).
pub fn actor(model: &Model) -> Creator {
    Creator {
        user: me(model),
        agent: None,
    }
}

/// The signed-in user's id, once known (`GET /api/v1/me`, cached in the
/// prefs; before that, the profile whose email is the session's).
pub fn me(model: &Model) -> Option<UserId> {
    account::me(&model.data)
}

/// Whether the plan and lists show only the user's tasks (the Yours/All
/// toggle, `keys::YOURS_ONLY`), in a shared space with a known user.
pub fn yours_only(model: &Model) -> bool {
    vm::yours_only(model)
}

/// A member's chip (their name or email's local part, initials, colour),
/// for assignee chips and member lists.
pub fn member_chip(model: &Model, user: UserId) -> crate::view_model::ChipVm {
    vm::member_chip(model, user)
}

/// What the shell said about itself at `Start`.
pub fn platform(model: &Model) -> Option<&PlatformInfo> {
    model.data.life.platform.as_ref()
}

/// Whether the shell is a phone's or tablet's.
pub fn mobile(model: &Model) -> bool {
    model.data.life.mobile()
}

/// The replica is loaded and the first clock reading is in: events may be
/// handled. Before that, [`defer`] them.
pub fn is_ready(model: &Model) -> bool {
    model.data.life.ready
}

/// Keeps an event that arrived before [`is_ready`] and handles it (in
/// order) once the replica is loaded: `iwilldo add` sends `Capture` right
/// after `Start`, a widget may be tapped before the UI is shown.
pub fn defer(model: &mut Model, event: Event) {
    model.data.life.queued.push(event);
}

/// Task ids matching `query` in the current space, in rank order (the
/// domain's search over the replica's index).
pub fn search(model: &Model, query: &str, limit: usize) -> Vec<Id> {
    let Some(id) = space_id(model) else {
        return Vec::new();
    };
    match model.data.replica.spaces.get(&id) {
        Some(space) => space.search.search(&space.data, query, limit),
        None => Vec::new(),
    }
}

/// The current space's search index (for callers that need more than ids).
pub fn search_index(model: &Model) -> Option<&SearchIndex> {
    let id = space_id(model)?;
    model.data.replica.spaces.get(&id).map(|s| &s.search)
}

/// The id an entity has now: undo of a deletion and redo of a creation
/// re-create it under a new id (tombstones are final), so ids `ui` holds
/// (focus, selection) may need following.
pub fn current_id(model: &Model, id: Id) -> Id {
    model.data.history.resolve(id)
}

// ───────────────────────────── writes ─────────────────────────────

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
    let Some(space) = space_id(model) else {
        toast(model, strings::NO_SPACE.to_owned());
        return (None, Command::done());
    };
    commit_in(model, space, undo_label, op)
}

/// [`commit`] in a given space (the widget toggles a task wherever it is).
pub fn commit_in<T>(
    model: &mut Model,
    space: SpaceId,
    undo_label: Option<String>,
    op: impl FnOnce(&SpaceData, &mut iwilldo_domain::ops::Ctx) -> DomainResult<(T, Vec<Write>)>,
) -> (Option<T>, Cmd) {
    replica::commit(model, space, undo_label, op)
}

pub fn undo(model: &mut Model) -> Cmd {
    undo::undo(model)
}

pub fn redo(model: &mut Model) -> Cmd {
    undo::redo(model)
}

/// Shows a toast (no undo).
pub fn toast(model: &mut Model, message: String) {
    model.data.toasts.show(message, false);
}

/// Shows a toast with an Undo button for the last undo step (what
/// [`commit`] does with a label; for flows that commit several batches and
/// label the last).
pub fn toast_with_undo(model: &mut Model, message: String) {
    let undo = model.data.history.can_undo();
    model.data.toasts.show(message, undo);
}

// ── view-model parts B1a owns (B1b composes them into the ViewModel) ──

pub fn phase(model: &Model) -> Phase {
    vm::phase(model)
}

pub fn theme_vm(model: &Model) -> ThemeVm {
    vm::theme(model)
}

pub fn space_vm(model: &Model) -> Option<SpaceVm> {
    vm::space(model)
}

pub fn sync_vm(model: &Model) -> SyncVm {
    vm::sync(model)
}

pub fn account_vm(model: &Model) -> AccountSummaryVm {
    AccountSummaryVm {
        account: settings::account(model),
        server_url: model.data.prefs.server_url(),
    }
}

pub fn settings_vm(model: &Model) -> SettingsVm {
    settings::view(model)
}

pub fn toast_vm(model: &Model) -> Option<ToastVm> {
    vm::toast(model)
}

pub fn widget_vm(model: &Model) -> TodayWidgetVm {
    vm::widget(model)
}

/// A settings action waiting for confirmation (sign out, delete the space,
/// remove a member), as the dialog to show. `ui` shows it over any dialog
/// of its own and answers it with [`answer_confirm`].
pub fn confirm_dialog(model: &Model) -> Option<DialogVm> {
    settings::confirm_dialog(model)
}

/// The answer to [`confirm_dialog`] (`DialogEvent::Confirm`/`Cancel`, or
/// `NavEvent::Back`).
pub fn answer_confirm(model: &mut Model, confirmed: bool) -> Cmd {
    settings::answer_confirm(model, confirmed)
}

/// Loads the agent tokens and the current space's invites (call when
/// Settings opens).
pub fn refresh_settings(model: &mut Model) -> Cmd {
    settings::refresh(model)
}

/// Device preferences B1b owns the meaning of (plan mode, panes, zen,
/// expanded tree nodes, the selected source …), persisted by B1a with
/// `Store::SetPref` in `after_update`.
pub fn pref(model: &Model, key: &str) -> Option<String> {
    model.data.prefs.get(key).map(str::to_owned)
}

pub fn set_pref(model: &mut Model, key: &str, value: String) {
    if model.data.prefs.set(key, value) {
        model.data.widget.touch();
    }
}

/// User-visible texts of the data half.
pub(crate) mod strings {
    pub const NO_SPACE: &str = "No space yet: sign in and sync first";
    pub const SAVE_FAILED: &str = "Couldn't save your changes on this device";
    pub const DB_UNAVAILABLE: &str =
        "Couldn't open this device's database; changes won't be kept after you close the app";
    pub const NOTHING_TO_UNDO: &str = "Nothing to undo";
    pub const NOTHING_TO_REDO: &str = "Nothing to redo";
    pub const UNDO_CONFLICT: &str = "Couldn't undo: it was changed on another device";
    pub const REDO_CONFLICT: &str = "Couldn't redo: it was changed on another device";
}
