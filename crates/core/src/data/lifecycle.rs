//! Lifecycle (ADR 0003 §Behaviour "Start"): start, load, the clock and its
//! timers, foreground/background, the shared desktop replica's feed, and
//! the events that arrived before the replica was ready.

use std::collections::VecDeque;

use crux_core::Command;
use iwilldo_domain::{DAY_MS, LocalDate};

use super::cmd::{self, TimerKind};
use super::sync::RoundTag;
use super::{DataInternal, account, replica, strings, sync, vm};
use crate::effects::{AuthOperation, PlatformOperation, StoreOperation, StoreResult, TimeResult};
use crate::event::{PlatformInfo, PlatformKind};
use crate::{Cmd, Event, Model};

/// The next minute's clock reading while in the foreground.
pub const TICK_MS: u64 = 60_000;

#[derive(Debug, Default)]
pub(crate) struct Life {
    pub platform: Option<PlatformInfo>,
    pub started: bool,
    /// The replica is loaded and the clock read: events are handled.
    pub ready: bool,
    pub foreground: bool,
    pub system_dark: bool,
    /// Events that arrived before `ready`, handled in order after.
    pub queued: Vec<Event>,
    /// What the user did, waiting for its clock reading (`data::hold`).
    pub held: VecDeque<Event>,
    /// Bumped by every `Store::Load`; only the newest answer is installed.
    pub load_epoch: u64,
}

impl Life {
    pub fn capture_only(&self) -> bool {
        self.platform.as_ref().is_some_and(|p| p.capture_only)
    }

    pub fn debug(&self) -> bool {
        self.platform.as_ref().is_some_and(|p| p.debug)
    }

    pub fn mobile(&self) -> bool {
        self.platform
            .as_ref()
            .is_some_and(|p| matches!(p.kind, PlatformKind::Android | PlatformKind::Ios))
    }
}

/// A wall-clock reading and the zone's offset then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Now {
    pub epoch_ms: i64,
    pub utc_offset_ms: i64,
}

impl Now {
    pub fn local_ms(self) -> i64 {
        self.epoch_ms + self.utc_offset_ms
    }

    pub fn today(self) -> LocalDate {
        LocalDate::from_utc_ms(self.local_ms()).unwrap_or(if self.local_ms() < 0 {
            LocalDate::MIN
        } else {
            LocalDate::MAX
        })
    }

    /// Milliseconds until the next local midnight, plus a second's margin.
    pub fn millis_until_tomorrow(self) -> u64 {
        let local = self.local_ms();
        let next = (local.div_euclid(DAY_MS) + 1) * DAY_MS;
        (next - local).max(0) as u64 + 1_000
    }
}

#[derive(Debug, Default)]
pub(crate) struct Clock {
    pub now: Option<Now>,
    /// The `now` of the last batch: batches get strictly increasing times,
    /// so toggles between two clock readings keep their order.
    last_stamp: i64,
}

impl Clock {
    pub fn today(&self) -> LocalDate {
        self.now.map_or(
            LocalDate::from_days_since_epoch(0).expect("1970-01-01 is in range"),
            Now::today,
        )
    }

    pub fn now_ms(&self) -> i64 {
        self.now.map_or(0, |n| n.epoch_ms)
    }

    pub fn offset_ms(&self) -> i64 {
        self.now.map_or(0, |n| n.utc_offset_ms)
    }

    /// The time a batch acts at: the last reading (a user's event has one
    /// of its own, `data::hold`), strictly after the previous batch's.
    pub fn stamp_now(&mut self) -> i64 {
        let now = self.now_ms().max(self.last_stamp + 1);
        self.last_stamp = now;
        now
    }
}

/// What a `Time::Now` reading is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    /// The first reading after the load with this epoch.
    Startup(u64),
    Foreground,
    Midnight,
    /// Two hours before midnight, a reading that re-arms it (DST).
    MidnightCheck,
    Tick,
    /// A sync round starts with a fresh clock (token expiry).
    Sync(RoundTag),
    /// The access token's refresh timer fired, or the event stream was
    /// refused: decide with a fresh clock.
    Refresh {
        /// The event stream was refused (else the timer fired).
        refused: bool,
    },
    /// The oldest held event runs now (`data::hold`).
    Held,
}

// ───────────────────────────── start and load ─────────────────────────────

pub(crate) fn start(platform: PlatformInfo, model: &mut Model) -> Cmd {
    let life = &mut model.data.life;
    if life.started {
        return Command::done();
    }
    life.started = true;
    life.foreground = true;
    life.system_dark = platform.system_dark;
    life.platform = Some(platform);
    load(model)
}

/// `Store::Load`; only the newest load's answer is installed.
pub(crate) fn load(model: &mut Model) -> Cmd {
    model.data.life.load_epoch += 1;
    let epoch = model.data.life.load_epoch;
    cmd::store(StoreOperation::Load, move |r| {
        DataInternal::Loaded(epoch, r)
    })
}

/// Replaces the in-memory replica with the stored one (a dataset change, a
/// reset, another process's reload marker). A running sync round ends: its
/// late replies are dropped, and it runs again after the load.
pub(crate) fn reload(model: &mut Model) -> Cmd {
    if model.data.sync.round.take().is_some() {
        model.data.sync.again = true;
    }
    load(model)
}

pub(crate) fn on_loaded(epoch: u64, result: StoreResult, model: &mut Model) -> Cmd {
    if epoch != model.data.life.load_epoch {
        return Command::done();
    }
    let problem = install(result, model);
    if !model.data.life.ready {
        problem.and(cmd::now(Pending::Startup(epoch)))
    } else {
        problem.and(after_reload(model))
    }
}

/// Installs a snapshot; an unusable database runs unpersisted (S2 note:
/// a failed load must not leave the app loading forever).
pub(crate) fn install(result: StoreResult, model: &mut Model) -> Cmd {
    let process_node = model
        .data
        .life
        .platform
        .as_ref()
        .map_or(0, |p| p.process_node);
    match result {
        StoreResult::Loaded(snapshot) => {
            let snapshot = *snapshot;
            model.data.prefs.install(snapshot.prefs.clone());
            model.data.replica.install(snapshot, process_node);
            Command::done()
        }
        _ => {
            model.data.replica.install_unpersisted(process_node);
            model
                .data
                .toasts
                .show(strings::DB_UNAVAILABLE.to_owned(), false);
            Command::done()
        }
    }
}

/// The first clock reading after the first load: maintenance, then the
/// account, then whatever waited.
fn startup(model: &mut Model) -> Cmd {
    model.data.life.ready = true;
    model.data.widget.touch();
    let spaces = model.data.replica.space_ids();
    let mut commands = vec![
        replica::maintain(model, &spaces),
        cmd::auth(AuthOperation::Load, DataInternal::AuthLoaded),
        midnight_timer(model),
        tick_timer(model),
    ];
    for event in std::mem::take(&mut model.data.life.queued) {
        commands.push(Command::event(event));
    }
    Command::all(commands)
}

/// After a reload: the undo history belongs to the old replica.
fn after_reload(model: &mut Model) -> Cmd {
    model.data.history.clear();
    model.data.widget.touch();
    let spaces = model.data.replica.space_ids();
    let maintain = replica::maintain(model, &spaces);
    let again = if std::mem::take(&mut model.data.sync.again) {
        sync::trigger(model)
    } else {
        Command::done()
    };
    maintain.and(again)
}

// ───────────────────────────── the clock ─────────────────────────────

pub(crate) fn on_now(time: TimeResult, pending: Pending, model: &mut Model) -> Cmd {
    let TimeResult::Now {
        epoch_ms,
        utc_offset_ms,
    } = time
    else {
        return Command::done();
    };
    let before = model.data.clock.now.map(|n| (n.today(), n.utc_offset_ms));
    let now = Now {
        epoch_ms,
        utc_offset_ms,
    };
    model.data.clock.now = Some(now);
    // Another day or another zone than the last reading (travel, DST, a
    // device asleep over midnight): the midnight timer was armed for a
    // boundary that passed or moved; act as if it fired.
    let day_changed = before.is_some_and(|b| b != (now.today(), now.utc_offset_ms));
    if day_changed || pending != Pending::Held {
        model.data.widget.touch();
    }
    let catch_up = day_changed
        && model.data.life.ready
        && !matches!(pending, Pending::Startup(_) | Pending::Midnight);
    let command = match pending {
        Pending::Startup(epoch) => {
            if epoch != model.data.life.load_epoch || model.data.life.ready {
                Command::done()
            } else {
                startup(model)
            }
        }
        Pending::Foreground => foreground_now(model),
        Pending::Midnight => new_day(model),
        // Still the same day (else the catch-up below runs a new day, which
        // arms the timers): midnight again, from this reading's offset.
        Pending::MidnightCheck if !catch_up => midnight_timer(model),
        Pending::MidnightCheck | Pending::Tick => Command::done(),
        Pending::Sync(tag) => sync::start_round(tag, model),
        Pending::Refresh { refused } => account::on_refresh_due(refused, model),
        Pending::Held => match model.data.life.held.pop_front() {
            Some(event) => crate::dispatch(event, model),
            None => Command::done(),
        },
    };
    if catch_up {
        command.and(new_day(model))
    } else {
        command
    }
}

/// A new local day: due recurring instances, the widget's Today, the next
/// midnight.
fn new_day(model: &mut Model) -> Cmd {
    model.data.widget.touch();
    let spaces = model.data.replica.space_ids();
    let maintain = replica::maintain(model, &spaces);
    maintain.and(midnight_timer(model))
}

/// The next local midnight, as the current offset puts it. A DST change
/// during the night moves the real midnight up to two hours earlier
/// (spring forward), which only a later reading knows: so when it is
/// further off than that, a check reads the clock [`MIDNIGHT_CHECK_MS`]
/// before it and arms the midnight timer again from the fresh offset.
fn midnight_timer(model: &mut Model) -> Cmd {
    let Some(now) = model.data.clock.now else {
        return Command::done();
    };
    let until = now.millis_until_tomorrow();
    let check = if until > MIDNIGHT_CHECK_MS {
        cmd::timer(model, TimerKind::MidnightCheck, until - MIDNIGHT_CHECK_MS)
    } else {
        model.data.timers.cancel(TimerKind::MidnightCheck);
        Command::done()
    };
    cmd::timer(model, TimerKind::Midnight, until).and(check)
}

/// How long before the next local midnight the clock is read again (the
/// largest DST shift in use is two hours: Antarctica/Troll).
pub const MIDNIGHT_CHECK_MS: u64 = 2 * 3_600_000;

fn tick_timer(model: &mut Model) -> Cmd {
    if !model.data.life.foreground || model.data.life.capture_only() {
        model.data.timers.cancel(TimerKind::Tick);
        return Command::done();
    }
    cmd::timer(model, TimerKind::Tick, TICK_MS)
}

pub(crate) fn on_timer(kind: TimerKind, generation: u64, model: &mut Model) -> Cmd {
    if model.data.timers.current(kind) != generation {
        return Command::done();
    }
    match kind {
        TimerKind::Midnight => cmd::now(Pending::Midnight),
        TimerKind::MidnightCheck => cmd::now(Pending::MidnightCheck),
        TimerKind::Tick => tick_timer(model).and(cmd::now(Pending::Tick)),
        TimerKind::SyncDebounce => sync::trigger(model),
        TimerKind::SyncRetry => sync::on_retry_timer(model),
        TimerKind::SyncPeriodic => sync::on_periodic(model),
        TimerKind::Toast => {
            model.data.toasts.expire();
            Command::done()
        }
        TimerKind::TokenRefresh => cmd::now(Pending::Refresh { refused: false }),
    }
}

// ───────────────────────────── foreground ─────────────────────────────

pub(crate) fn foreground(model: &mut Model) -> Cmd {
    model.data.life.foreground = true;
    if !model.data.life.ready {
        // The startup that is running does everything a foreground does.
        return Command::done();
    }
    cmd::now(Pending::Foreground)
}

/// On the screen again: generation, a sync, live updates (and the token's
/// refresh ahead of expiry), the timers. A session another process of this
/// profile signed in again since this one's expired is picked up.
fn foreground_now(model: &mut Model) -> Cmd {
    let spaces = model.data.replica.space_ids();
    Command::all([
        replica::maintain(model, &spaces),
        account::reload_if_expired(model),
        sync::trigger(model),
        account::listen(model),
        account::arm_refresh(model),
        tick_timer(model),
        midnight_timer(model),
    ])
}

pub(crate) fn background(model: &mut Model) -> Cmd {
    model.data.life.foreground = false;
    model.data.timers.cancel(TimerKind::Tick);
    if model.data.life.mobile() {
        // Mobile listens only in the foreground: no refresh to keep it.
        model.data.timers.cancel(TimerKind::TokenRefresh);
    }
    if model.data.life.mobile() && model.data.account.session.is_some() {
        // Mobile shells listen only in the foreground (PLAN §1 Live updates).
        cmd::platform(PlatformOperation::StopEvents)
    } else {
        Command::done()
    }
}

// ───────────────────────────── the shared replica ─────────────────────────────

/// Another process wrote the shared desktop replica, or this one changed the
/// outbox: read what changed (and the outbox's count).
pub(crate) fn replica_changed(model: &mut Model) -> Cmd {
    if !model.data.replica.persisted {
        return Command::done();
    }
    let epoch = model.data.replica.epoch;
    cmd::store(
        StoreOperation::ChangesSince {
            local_seq: model.data.replica.local_seq,
        },
        move |r| DataInternal::Feed(epoch, r),
    )
}

pub(crate) fn on_feed(epoch: u64, result: StoreResult, model: &mut Model) -> Cmd {
    if epoch != model.data.replica.epoch {
        return Command::done();
    }
    let StoreResult::Feed(local_seq, changes, reload_needed, outbox_items) = result else {
        return Command::done();
    };
    model.data.replica.outbox_items = outbox_items;
    // A space this process doesn't hold came with server-owned data the
    // feed doesn't carry (name, members): read everything.
    let unknown = changes
        .iter()
        .any(|(space, _)| !model.data.replica.spaces.contains_key(space));
    if reload_needed || unknown {
        return reload(model);
    }
    let now = model.data.clock.now_ms();
    for (space, change) in changes {
        model
            .data
            .replica
            .merge_remote(space, std::slice::from_ref(&change), now);
    }
    model.data.replica.local_seq = model.data.replica.local_seq.max(local_seq);
    vm::touch(model);
    Command::done()
}
