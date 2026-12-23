//! The view-model parts the data half owns (ADR 0003 §View models): the
//! phase, the theme, the space, the sync status, the toast and the Today
//! widget; plus the toast's display timer and the widget push.

use crux_core::Command;
use iwilldo_domain::{Nature, SpaceData, TaskState, UserId, query};

use super::cmd::{self, TimerKind};
use super::prefs::keys;
use super::sync::{self, Problem};
use super::{account, format};
use crate::effects::WidgetsOperation;
use crate::event::ThemeChoice;
use crate::view_model::{
    ChipVm, NatureVm, Phase, SpaceChoiceVm, SpaceVm, SyncState, SyncVm, ThemeVm, ToastVm,
    TodayWidgetVm, WidgetRowVm,
};
use crate::{Cmd, Model};

/// How long a toast stays (the fork's undo toast: 5 s).
pub const TOAST_MS: u64 = 5_000;

#[derive(Debug, Default)]
pub(crate) struct Toasts {
    current: Option<ToastVm>,
    next: u32,
    /// The toast whose timer is armed.
    armed: u32,
}

impl Toasts {
    pub fn show(&mut self, message: String, undo: bool) {
        self.next += 1;
        self.current = Some(ToastVm {
            message,
            undo,
            id: self.next,
        });
    }

    /// History changed: an older toast's Undo would undo something else.
    pub fn clear_undo(&mut self) {
        if let Some(t) = &mut self.current {
            t.undo = false;
        }
    }

    pub fn expire(&mut self) {
        self.current = None;
    }
}

/// Arms the display timer of a toast shown during this update.
pub(crate) fn arm_toast_timer(model: &mut Model) -> Cmd {
    let Some(id) = model.data.toasts.current.as_ref().map(|t| t.id) else {
        return Command::done();
    };
    if id == model.data.toasts.armed || !model.data.life.started {
        return Command::done();
    }
    model.data.toasts.armed = id;
    cmd::timer(model, TimerKind::Toast, TOAST_MS)
}

pub(crate) fn toast(model: &Model) -> Option<ToastVm> {
    model.data.toasts.current.clone()
}

// ───────────────────────────── the widget ─────────────────────────────

/// What the widget was last pushed with, and when to recompute it.
#[derive(Debug, Default)]
pub(crate) struct WidgetState {
    last: Option<TodayWidgetVm>,
    /// What the widget depends on, when it was last computed.
    key: Option<WidgetKey>,
    touched: bool,
    forced: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct WidgetKey {
    version: u64,
    today: iwilldo_domain::LocalDate,
    space: Option<iwilldo_domain::SpaceId>,
    yours: bool,
    me: Option<UserId>,
    signed_in: bool,
}

impl WidgetState {
    /// Something the widget may show changed.
    pub fn touch(&mut self) {
        self.touched = true;
    }

    /// The shell asked for the widget (`WidgetEvent::Refresh`).
    pub fn force(&mut self) {
        self.forced = true;
    }
}

pub(crate) fn touch(model: &mut Model) {
    model.data.widget.touch();
}

fn widget_key(model: &Model) -> WidgetKey {
    WidgetKey {
        version: model.data.replica.version,
        today: model.data.clock.today(),
        space: super::space_id(model),
        yours: yours_only(model),
        me: super::me(model),
        signed_in: model.data.account.session.is_some(),
    }
}

/// `Widgets::Update` when the Today widget's view model changed (or the
/// shell asked for it).
pub(crate) fn push_widget(model: &mut Model) -> Cmd {
    if !model.data.life.ready {
        return Command::done();
    }
    let key = widget_key(model);
    let state = &model.data.widget;
    if !state.forced && !state.touched && state.key.as_ref() == Some(&key) {
        return Command::done();
    }
    let vm = widget(model);
    let state = &mut model.data.widget;
    state.key = Some(key);
    state.touched = false;
    let changed = state.last.as_ref() != Some(&vm);
    if !changed && !std::mem::take(&mut state.forced) {
        return Command::done();
    }
    state.forced = false;
    state.last = Some(vm.clone());
    cmd::widgets(WidgetsOperation::Update { today: vm })
}

fn nature(n: Nature) -> NatureVm {
    match n {
        Nature::Red => NatureVm::Red,
        Nature::Green => NatureVm::Green,
        Nature::Unknown => NatureVm::Unknown,
    }
}

/// Today's tasks of the current space (todo in day order, then done, most
/// recently toggled first) and the overdue count, through the Yours filter.
pub(crate) fn widget(model: &Model) -> TodayWidgetVm {
    let today = model.data.clock.today();
    // Before the first clock reading the date is unknown (the clock still
    // reads the epoch): no date rather than 1 Jan 1970.
    let title = if model.data.clock.now.is_some() {
        format!("Today · {}", format::short_date(today))
    } else {
        "Today".to_owned()
    };
    let Some(space) = super::space(model) else {
        let empty = if phase(model) == Phase::Welcome {
            "Sign in to see today's tasks"
        } else {
            "Nothing planned for today"
        };
        return TodayWidgetVm {
            title,
            rows: Vec::new(),
            overdue: String::new(),
            empty: empty.to_owned(),
        };
    };
    let visible = |id: &iwilldo_domain::Id| is_visible(model, space, *id);
    let list = query::day_list(space, today);
    let rows: Vec<WidgetRowVm> = list
        .todo
        .iter()
        .chain(list.done.iter())
        .filter(|id| visible(id))
        .filter_map(|id| space.tasks.get(id))
        .map(|t| WidgetRowVm {
            task: t.id.to_string(),
            title: t.title.clone(),
            done: t.state == TaskState::Done,
            nature: nature(t.nature),
        })
        .collect();
    let overdue = query::overdue(space, today)
        .iter()
        .filter(|id| visible(id))
        .count();
    TodayWidgetVm {
        title,
        empty: if rows.is_empty() {
            "Nothing planned for today".to_owned()
        } else {
            String::new()
        },
        rows,
        overdue: if overdue == 0 {
            String::new()
        } else {
            format!("{overdue} overdue")
        },
    }
}

fn is_visible(model: &Model, space: &SpaceData, id: iwilldo_domain::Id) -> bool {
    let Some(task) = space.tasks.get(&id) else {
        return false;
    };
    match super::me(model) {
        Some(me) => query::visible(task.assignee, me, yours_only(model)),
        None => true,
    }
}

// ───────────────────────────── chrome ─────────────────────────────

pub(crate) fn phase(model: &Model) -> Phase {
    let data = &model.data;
    if !data.replica.loaded || !data.life.ready {
        return Phase::Loading;
    }
    if data.account.session.is_some() || data.account.signing_out {
        return if data.account.signing_out && data.replica.spaces.is_empty() {
            Phase::Welcome
        } else {
            Phase::Ready
        };
    }
    if data.replica.spaces.is_empty() {
        if !data.account.loaded {
            Phase::Loading
        } else {
            Phase::Welcome
        }
    } else {
        Phase::Ready
    }
}

pub(crate) fn theme_choice(model: &Model) -> ThemeChoice {
    match model.data.prefs.get(keys::THEME) {
        Some("light") => ThemeChoice::Light,
        Some("dark") => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    }
}

pub(crate) fn theme(model: &Model) -> ThemeVm {
    let choice = theme_choice(model);
    let dark = match choice {
        ThemeChoice::System => model.data.life.system_dark,
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
    };
    let side = if dark {
        keys::PALETTE_DARK
    } else {
        keys::PALETTE_LIGHT
    };
    let name = model
        .data
        .prefs
        .get(side)
        .and_then(crate::palette::from_pref)
        .filter(|&name| crate::palette::is_dark(name) == dark)
        .unwrap_or(crate::palette::default_name(dark));
    ThemeVm {
        choice,
        dark,
        name,
        palette: crate::palette::palette(name),
    }
}

fn shared(space: &SpaceData) -> bool {
    space.members.len() > 1
}

pub(crate) fn yours_only(model: &Model) -> bool {
    model.data.prefs.get(keys::YOURS_ONLY) == Some("true")
        && super::space(model).is_some_and(shared)
        && super::me(model).is_some()
}

pub(crate) fn space_name(name: &str) -> String {
    if name.is_empty() {
        "Untitled space".to_owned()
    } else {
        name.to_owned()
    }
}

pub(crate) fn space(model: &Model) -> Option<SpaceVm> {
    let id = super::space_id(model)?;
    let data = super::space(model)?;
    let others = model
        .data
        .replica
        .memberships
        .iter()
        .filter(|m| m.id != id)
        .map(|m| SpaceChoiceVm {
            id: m.id.to_string(),
            name: space_name(&m.name),
        })
        .collect();
    Some(SpaceVm {
        id: id.to_string(),
        name: space_name(&data.name),
        shared: shared(data),
        yours_only: yours_only(model),
        others,
    })
}

/// A member's chip: their name (or their email's local part), initials and
/// colour; "Unknown member" for a user without a profile.
pub(crate) fn member_chip(model: &Model, user: UserId) -> ChipVm {
    let profile = model.data.replica.profiles.iter().find(|p| p.user == user);
    let label = match profile {
        Some(p) if !p.name.is_empty() => p.name.clone(),
        Some(p) => query::default_member_name(&p.email),
        None => "Unknown member".to_owned(),
    };
    ChipVm {
        short: format::initials(&label),
        color: profile.and_then(|p| p.color.clone()),
        label,
    }
}

pub(crate) fn sync(model: &Model) -> SyncVm {
    let data = &model.data;
    let pending = data.replica.outbox_items;
    let waiting = if pending > 0 {
        format!(" · {} waiting", format::changes(pending))
    } else {
        String::new()
    };
    let pending_u32 = u32::try_from(pending).unwrap_or(u32::MAX);
    let vm = |state, label: String| SyncVm {
        state,
        label,
        pending: pending_u32,
    };
    if !data.account.loaded {
        return vm(SyncState::Idle, "Starting…".to_owned());
    }
    if data.account.session.is_none() {
        let label = if data.account.expired {
            "Session expired · sign in again"
        } else {
            "Sign in to sync"
        };
        return vm(SyncState::SignedOut, format!("{label}{waiting}"));
    }
    if !data.replica.persisted {
        return vm(
            SyncState::Error,
            "Not syncing: this device's storage is unavailable".to_owned(),
        );
    }
    if data.sync.running() {
        return vm(SyncState::Syncing, "Syncing…".to_owned());
    }
    match &data.sync.problem {
        Some(Problem::Offline) => vm(SyncState::Offline, format!("Offline{waiting}")),
        Some(Problem::Failed(m)) => vm(SyncState::Error, format!("Sync failed: {m}{waiting}")),
        Some(Problem::Rejected) => vm(
            SyncState::Error,
            format!("The server rejected a change{waiting}"),
        ),
        Some(Problem::SessionExpired) => vm(
            SyncState::SignedOut,
            format!("Session expired · sign in again{waiting}"),
        ),
        Some(Problem::ServerRefused) => vm(
            SyncState::Error,
            format!("Server refused the session · retrying{waiting}"),
        ),
        None => {
            let synced = sync::last_synced(model)
                .map(|at| format::ago(data.clock.now_ms(), at, data.clock.offset_ms()));
            // With changes waiting, "Synced just now" would deny them.
            let mut label = match (synced, pending) {
                (Some(ago), 0) => format!("Synced {ago}"),
                (None, 0) => "Not synced yet".to_owned(),
                (Some(ago), n) => format!("{} waiting · last synced {ago}", format::changes(n)),
                (None, n) => format!("{} waiting · not synced yet", format::changes(n)),
            };
            if let Some((path, n)) = &data.sync.exported {
                label.push_str(&format!(
                    " · {} from before the server's reset saved to {path}",
                    format::changes(*n)
                ));
            }
            vm(SyncState::Idle, label)
        }
    }
}

/// The user's own profile name, for the account row.
pub(crate) fn my_name(model: &Model) -> Option<String> {
    let me = account::me(&model.data)?;
    Some(member_chip(model, me).label)
}
