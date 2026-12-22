//! Sync orchestration (ADR 0002 §Sync protocol, ADR 0003 §Behaviour
//! "Sync"; Idid ADR 0005's flow, per space).
//!
//! A round: a fresh clock → a token valid for a minute (refresh first if
//! not) → `Store::SyncRequest` (the request built from the replica file:
//! every space with its stored cursor, the stored ids, the oldest outbox
//! batch — so desktop processes sharing a replica never send stale
//! cursors) → `POST /api/v1/sync` → `Store::ApplyResponse` → merge into
//! memory (or reload on a new dataset) → `Store::Ack` → again while the
//! batch was full.
//!
//! - 401: refresh once and retry the same batch once. A second 401 means
//!   the server refuses a token the identity provider just issued (a
//!   misconfigured audience or issuer, a server clock off by more than the
//!   token's lifetime): the session stays, the status says "Server refused
//!   the session", and the round is retried with backoff. Only the identity
//!   provider refusing the refresh token signs out (`account`).
//! - 400 (an invalid change): an error; that batch isn't retried until the
//!   next trigger. A 400 `clock_drift` (this device's stamps are more than a
//!   day ahead of the server's clock) instead re-stamps what the fast clock
//!   wrote from the server's time (`Store::Restamp`), corrects the HLC's
//!   wall clock by the difference, says "This device's clock is N hours
//!   ahead", and retries once (review M1 #2).
//! - The `Date` of every answer is compared with this device's clock: more
//!   than an hour apart, a toast says the device's clock is N hours behind
//!   (or ahead). A slow clock needs nothing else: the HLC moves past every
//!   stamp it observes (review M2 #5).
//! - Transport errors and other statuses: offline/error, retried with
//!   backoff 30 s · 2ⁿ up to 15 min.
//! - A lost response acks nothing: the next round re-sends (the server is
//!   idempotent).
//! - New server id (a restore): the store re-queued the whole replica and
//!   reset the cursors; another round sends it.
//! - New dataset id (`import-wbd`, `reset-dataset`): the store exported the
//!   unsynced outbox and replaced the replica; the core reloads it and
//!   names the export file in a toast and the sync status.
//! - Forbidden spaces are dropped (store and memory) with a toast.
//!
//! Every step's reply carries its round's [`RoundTag`] and is dropped
//! unless that round is still running for the same account and replica
//! (Idid's F2 lesson: a stale response never merges into a replaced
//! replica).

use std::collections::BTreeMap;

use crux_core::Command;
use iwilldo_domain::SpaceId;
use iwilldo_sync::{SyncRequest, SyncResponse};

use super::account::{self, Waiter};
use super::cmd::{self, Http, HttpOutcome, TimerKind};
use super::lifecycle::{self, Pending};
use super::prefs::keys;
use super::{DataInternal, api, replica};
use crate::effects::{ResponseOutcome, StoreOperation, StoreResult};
use crate::{Cmd, Model};

/// Outbox changes pushed per request.
pub const BATCH_LIMIT: usize = 500;
/// Quiet time after a local edit before syncing.
pub const DEBOUNCE_MS: u64 = 2_000;
/// Periodic sync while running.
pub const PERIODIC_MS: u64 = 15 * 60_000;
/// First retry delay after a failure; doubles up to [`MAX_BACKOFF_MS`].
pub const BACKOFF_MS: u64 = 30_000;
pub const MAX_BACKOFF_MS: u64 = 15 * 60_000;
/// The space a user without any gets after their first sync.
pub const FIRST_SPACE_NAME: &str = "Personal";

/// Which round a reply belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundTag {
    pub round: u64,
    /// `Account::epoch` when the round started.
    pub account: u64,
    /// `Replica::epoch` when the round started.
    pub replica: u64,
}

#[derive(Debug)]
pub(crate) struct Round {
    pub tag: RoundTag,
    /// The request being pushed, once the store built it (a refresh then
    /// resumes with the POST).
    request: Option<Box<SyncRequest>>,
    /// The last outbox id it carries (acked after the response).
    up_to: Option<i64>,
    /// How many outbox changes it carries.
    sent: usize,
    /// A 401 already led to a refresh and a retry.
    retried: bool,
    /// A `clock_drift` already led to a re-stamp and a retry.
    restamped: bool,
    /// The response, between `ApplyResponse` and the in-memory merge.
    response: Option<Box<SyncResponse>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The server was unreachable.
    Offline,
    /// The server (or the token endpoint) answered with an error.
    Failed(String),
    /// HTTP 400: the server rejected a change.
    Rejected,
    /// The refresh token was refused: sign in again.
    SessionExpired,
    /// The server answered 401 to a token the identity provider had just
    /// refreshed: the session is kept and the round retried.
    ServerRefused,
}

#[derive(Debug, Default)]
pub(crate) struct SyncState {
    pub round: Option<Round>,
    /// A trigger arrived during a round: run again after it.
    pub again: bool,
    pub problem: Option<Problem>,
    /// Consecutive failed rounds (the backoff exponent).
    pub failures: u32,
    rounds: u64,
    /// The first-space creation was asked for (once per session).
    first_space: bool,
    /// The last dataset change's export: (file, changes).
    pub exported: Option<(String, usize)>,
    /// The clock skew (whole hours, signed: + = this device is behind) a
    /// toast last reported, so it isn't repeated every round.
    warned_skew: Option<i64>,
    /// After a failed round, an event-stream hint (the server is reachable
    /// again) may start one round before the backoff timer: once per
    /// backoff period, so a flapping link can't turn hints into a loop.
    hint_retry: bool,
}

impl SyncState {
    pub fn reset(&mut self) {
        let rounds = self.rounds;
        *self = SyncState {
            rounds,
            ..SyncState::default()
        };
    }

    pub fn running(&self) -> bool {
        self.round.is_some()
    }
}

// ───────────────────────────── triggers ─────────────────────────────

/// Start a round now if possible, or right after the running one.
pub(crate) fn trigger(model: &mut Model) -> Cmd {
    let data = &mut model.data;
    // A capture-only process (`iwilldo add`, the quick-add popup) writes
    // the replica and exits; the running app or the next start syncs. It
    // never syncs, so it never refreshes the shared session either (it
    // could rotate the refresh token and exit before storing the new one).
    if !data.life.ready
        || !data.account.loaded
        || data.account.session.is_none()
        || data.account.signing_out
        || !data.replica.persisted
        || data.life.capture_only()
    {
        return Command::done();
    }
    if data.sync.round.is_some() {
        data.sync.again = true;
        return Command::done();
    }
    data.sync.rounds += 1;
    let tag = RoundTag {
        round: data.sync.rounds,
        account: data.account.epoch,
        replica: data.replica.epoch,
    };
    data.sync.round = Some(Round {
        tag,
        request: None,
        up_to: None,
        sent: 0,
        retried: false,
        restamped: false,
        response: None,
    });
    data.widget.touch();
    cmd::now(Pending::Sync(tag))
}

/// After a local edit: sync once edits pause (signed in only).
pub(crate) fn debounce(model: &mut Model) -> Cmd {
    if model.data.account.session.is_none() || model.data.life.capture_only() {
        return Command::done();
    }
    cmd::timer(model, TimerKind::SyncDebounce, DEBOUNCE_MS)
}

/// The periodic timer (desktop and mobile foreground).
pub(crate) fn periodic(model: &mut Model) -> Cmd {
    if model.data.life.capture_only() || model.data.account.session.is_none() {
        return Command::done();
    }
    cmd::timer(model, TimerKind::SyncPeriodic, PERIODIC_MS)
}

pub(crate) fn on_periodic(model: &mut Model) -> Cmd {
    if model.data.account.session.is_none() {
        return Command::done();
    }
    let sync = trigger(model);
    sync.and(periodic(model))
}

/// `AppEvent::ServerHint`: sync when the hint is past the space's cursor,
/// or names a space this device doesn't hold yet (a new membership). After
/// a round failed (offline, a server error), any hint also means the server
/// is reachable again (the stream reconnected and sent the heads): sync
/// then instead of waiting out the backoff, once per backoff period.
pub(crate) fn on_hint(space: &str, seq: u64, model: &mut Model) -> Cmd {
    let Ok(space) = space.parse::<SpaceId>() else {
        return Command::done();
    };
    if let Some(held) = model.data.replica.spaces.get(&space)
        && seq <= held.cursor
    {
        let sync = &mut model.data.sync;
        let failed = matches!(
            sync.problem,
            Some(Problem::Offline | Problem::Failed(_) | Problem::ServerRefused)
        );
        if !(failed && sync.hint_retry && sync.round.is_none()) {
            return Command::done();
        }
        sync.hint_retry = false;
    }
    trigger(model)
}

/// The backoff timer fired: a round now, and a hint may start one early
/// again if it fails.
pub(crate) fn on_retry_timer(model: &mut Model) -> Cmd {
    model.data.sync.hint_retry = true;
    trigger(model)
}

// ───────────────────────────── the round ─────────────────────────────

/// Whether a reply tagged `tag` belongs to the running round, for the
/// account and the replica that started it.
fn is_current(tag: RoundTag, model: &Model) -> bool {
    let data = &model.data;
    data.account.epoch == tag.account
        && data.replica.epoch == tag.replica
        && data.sync.round.as_ref().is_some_and(|r| r.tag == tag)
}

/// A reply that can't go on: its round ended, or the account or the
/// replica it started with was replaced (a reload's `Store::Load` answered
/// between two of its steps). In the last case it is still the running
/// round, and nothing else will end it: it ends here and runs again for the
/// current account and replica.
fn abandon(tag: RoundTag, model: &mut Model) -> Cmd {
    if model.data.sync.round.as_ref().is_some_and(|r| r.tag == tag) {
        model.data.sync.round = None;
        return trigger(model);
    }
    Command::done()
}

/// The clock is fresh: get a valid token, then go on.
pub(crate) fn start_round(tag: RoundTag, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    if model.data.account.session.is_none() {
        model.data.sync.round = None;
        return Command::done();
    }
    account::with_token(model, Waiter::Sync(tag))
}

/// The token is valid: build the request, or re-post the one built before
/// a refresh.
pub(crate) fn resume(tag: RoundTag, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    let built = model
        .data
        .sync
        .round
        .as_ref()
        .is_some_and(|r| r.request.is_some());
    if built {
        post(model)
    } else {
        read_request(tag)
    }
}

fn read_request(tag: RoundTag) -> Cmd {
    cmd::store(
        StoreOperation::SyncRequest { limit: BATCH_LIMIT },
        move |r| DataInternal::RequestRead(tag, r),
    )
}

pub(crate) fn on_request(tag: RoundTag, result: StoreResult, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    let StoreResult::Request(request, up_to) = result else {
        return fail(
            Problem::Failed("couldn't read the outbox".to_owned()),
            model,
        );
    };
    if let Some(round) = &mut model.data.sync.round {
        round.sent = request.spaces.iter().map(|s| s.changes.len()).sum();
        round.request = Some(request);
        round.up_to = up_to;
    }
    post(model)
}

fn post(model: &mut Model) -> Cmd {
    let (Some(session), Some(round)) = (&model.data.account.session, &model.data.sync.round) else {
        return Command::done();
    };
    let tag = round.tag;
    let url = format!("{}/api/v1/sync", model.data.prefs.server_url());
    let Ok(parsed) = crux_http::Url::parse(&url) else {
        return fail(Problem::Failed(format!("invalid server URL {url}")), model);
    };
    if !cmd::scheme_allowed(&parsed, model.data.life.debug()) {
        // Never the token and the data in the clear. Retrying can't help;
        // the next trigger (after the URL is fixed) tries again.
        record_failure(
            Problem::Failed("the server address isn't https".to_owned()),
            model,
        );
        return Command::done();
    }
    let Some(bearer) = cmd::bearer(&session.access_token) else {
        return fail(Problem::Failed("invalid access token".to_owned()), model);
    };
    let Some(body) = round.request.clone() else {
        return fail(Problem::Failed("no request to send".to_owned()), model);
    };
    match Http::request(crux_http::http::Method::POST, parsed)
        .header("Authorization", &bearer)
        .body_json(&*body)
    {
        Ok(builder) => builder
            .expect_json::<SyncResponse>()
            .build()
            .then_send(move |r| {
                let date = server_date(&r);
                cmd::event(DataInternal::SyncAnswered(tag, Box::new(r.into()), date))
            }),
        Err(e) => fail(Problem::Failed(e.to_string()), model),
    }
}

/// The `Date` header of a completed exchange, as Unix ms.
fn server_date<T>(r: &crux_http::Result<crux_http::Response<T>>) -> Option<i64> {
    let date = r.as_ref().ok()?.header("date")?.to_str().ok()?;
    super::format::parse_http_date(date)
}

/// A server time an hour or more away from this device's clock: a toast,
/// once per whole-hour skew.
fn check_skew(server_ms: i64, model: &mut Model) {
    const HOUR_MS: i64 = 3_600_000;
    let skew = server_ms - model.data.clock.now_ms();
    if skew.abs() < HOUR_MS {
        model.data.sync.warned_skew = None;
        return;
    }
    let hours = (skew.abs() + HOUR_MS / 2) / HOUR_MS * skew.signum();
    if model.data.sync.warned_skew == Some(hours) {
        return;
    }
    model.data.sync.warned_skew = Some(hours);
    let text = if hours > 0 {
        format!(
            "This device's clock is {} behind; set it right so edits keep their order",
            super::format::hours(hours)
        )
    } else {
        format!(
            "This device's clock is {} ahead; set it right so edits keep their order",
            super::format::hours(-hours)
        )
    };
    model.data.toasts.show(text, false);
}

/// The `server_time` of a 400 `clock_drift` answer.
fn clock_drift(body: &str) -> Option<i64> {
    serde_json::from_str::<iwilldo_sync::api::ClockDrift>(body)
        .ok()
        .filter(|d| d.code == iwilldo_sync::api::CLOCK_DRIFT)
        .map(|d| d.server_time)
}

/// The server refused this round's stamps as more than a day ahead of its
/// clock: correct the HLC's wall clock, re-stamp what the fast clock wrote
/// (once per round), then build the request again.
fn drifted(tag: RoundTag, server_ms: i64, model: &mut Model) -> Cmd {
    let now = model.data.clock.now_ms();
    model.data.replica.hlc_offset_ms = server_ms - now;
    check_skew(server_ms, model);
    let again = model.data.sync.round.as_ref().is_some_and(|r| r.restamped);
    if again || !model.data.replica.persisted {
        record_failure(Problem::Rejected, model);
        return Command::done();
    }
    if let Some(round) = &mut model.data.sync.round {
        round.restamped = true;
    }
    cmd::store(
        StoreOperation::Restamp {
            server_now_ms: server_ms,
        },
        move |r| DataInternal::Restamped(tag, r),
    )
}

/// The re-stamped replica: install it (the undo history stays: its steps
/// hold values, not stamps), then build and send the request again.
pub(crate) fn on_restamped(tag: RoundTag, result: StoreResult, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    if !matches!(result, StoreResult::Loaded(_)) {
        return fail(
            Problem::Failed("couldn't re-stamp this device's changes".to_owned()),
            model,
        );
    }
    let install = lifecycle::install(result, model);
    let epoch = model.data.replica.epoch;
    let Some(round) = &mut model.data.sync.round else {
        return install;
    };
    round.tag.replica = epoch;
    round.request = None;
    round.up_to = None;
    round.sent = 0;
    round.retried = false;
    let tag = round.tag;
    model.data.widget.touch();
    install.and(read_request(tag))
}

pub(crate) fn on_response(
    tag: RoundTag,
    outcome: HttpOutcome<SyncResponse>,
    date: Option<i64>,
    model: &mut Model,
) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    if let Some(server_ms) = date {
        check_skew(server_ms, model);
    }
    match outcome {
        HttpOutcome::Ok(response) => persist_response(tag, response, model),
        HttpOutcome::Status { code: 401, .. } => {
            let retried = model.data.sync.round.as_ref().is_some_and(|r| r.retried);
            if retried {
                // The refresh worked, so the session is fine: the server is
                // the one refusing it. Keep the refresh token; retry later.
                fail(Problem::ServerRefused, model)
            } else {
                if let Some(round) = &mut model.data.sync.round {
                    round.retried = true;
                }
                account::refresh_for(model, Waiter::Sync(tag))
            }
        }
        // An invalid change: re-sending the same batch would fail the same
        // way, so no automatic retry; the next trigger tries again.
        HttpOutcome::Status { code: 400, body } => match clock_drift(&body) {
            Some(server_ms) => drifted(tag, server_ms, model),
            None => {
                record_failure(Problem::Rejected, model);
                Command::done()
            }
        },
        HttpOutcome::Status { code, .. } => fail(Problem::Failed(format!("HTTP {code}")), model),
        HttpOutcome::Transport(_) => fail(Problem::Offline, model),
        HttpOutcome::Invalid(m) => fail(Problem::Failed(m), model),
    }
}

/// `Store::ApplyResponse` first (with the HLC moved past the response),
/// then the in-memory merge once it is durable.
fn persist_response(tag: RoundTag, response: SyncResponse, model: &mut Model) -> Cmd {
    let now = model.data.replica.hlc_now(model.data.clock.now_ms());
    for space in &response.spaces {
        for change in &space.changes {
            if !change.hlc.is_generated() && change.validate_shape().is_ok() {
                model.data.replica.hlc.observe(change.hlc, now);
            }
        }
    }
    let last_hlc = model.data.replica.hlc.last();
    if let Some(round) = &mut model.data.sync.round {
        round.response = Some(Box::new(response.clone()));
    }
    cmd::store(
        StoreOperation::ApplyResponse {
            response: Box::new(response),
            last_hlc,
        },
        move |r| DataInternal::ResponseApplied(tag, r),
    )
}

pub(crate) fn on_applied(tag: RoundTag, result: StoreResult, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    let outcome = match result {
        StoreResult::Responded(outcome) => outcome,
        StoreResult::Error(e) => return fail(Problem::Failed(e), model),
        _ => return fail(Problem::Failed("unexpected store answer".to_owned()), model),
    };
    let Some(response) = model
        .data
        .sync
        .round
        .as_mut()
        .and_then(|r| r.response.take())
    else {
        return fail(Problem::Failed("lost response".to_owned()), model);
    };
    if outcome.dataset_changed {
        return dataset_changed(outcome, model);
    }
    let maintain = merge_response(*response, &outcome, model);
    let up_to = model.data.sync.round.as_ref().and_then(|r| r.up_to);
    let next = match up_to {
        Some(up_to) => cmd::store(StoreOperation::Ack { up_to }, move |r| {
            DataInternal::Acked(tag, r)
        }),
        None => finish(model),
    };
    maintain.and(next)
}

/// The server's data was replaced: the store exported what wasn't synced
/// and holds the new data; this process reloads it. Nothing to ack (the
/// outbox was replaced too).
fn dataset_changed(outcome: ResponseOutcome, model: &mut Model) -> Cmd {
    let text = match &outcome.exported {
        Some((path, n)) => {
            model.data.sync.exported = Some((path.clone(), *n));
            format!(
                "The server's data was replaced. {n} unsynced {} saved to {path}",
                if *n == 1 {
                    "change was"
                } else {
                    "changes were"
                }
            )
        }
        None => "The server's data was replaced; this device now shows it".to_owned(),
    };
    model.data.toasts.show(text, false);
    end_round(model);
    lifecycle::reload(model)
}

/// Merges a persisted response into memory, as the store did: forbidden
/// spaces dropped, the others merged with their cursors (all 0 after a new
/// server id, with the whole replica re-queued), server-owned data
/// replaced. Returns the upkeep of new spaces and changed templates.
fn merge_response(response: SyncResponse, outcome: &ResponseOutcome, model: &mut Model) -> Cmd {
    let now = model.data.clock.now_ms();
    let SyncResponse {
        server_id,
        dataset_id,
        spaces,
        memberships,
        profiles,
        agents,
    } = response;
    let old_names: BTreeMap<SpaceId, String> = model
        .data
        .replica
        .memberships
        .iter()
        .map(|m| (m.id, m.name.clone()))
        .collect();
    let mut upkeep = Vec::new();
    let mut dropped = Vec::new();
    for space in spaces {
        if space.forbidden || outcome.dropped.contains(&space.space) {
            dropped.push(space.space);
            continue;
        }
        let new = !model.data.replica.spaces.contains_key(&space.space);
        let touched = model
            .data
            .replica
            .merge_remote(space.space, &space.changes, now);
        let state = model
            .data
            .replica
            .spaces
            .entry(space.space)
            .or_insert_with(|| replica::SpaceState::new(space.space));
        state.cursor = if outcome.server_changed {
            0
        } else {
            space.cursor
        };
        if new || touched.templates {
            upkeep.push(space.space);
        }
    }
    let replica = &mut model.data.replica;
    for space in &dropped {
        replica.spaces.remove(space);
        model.data.history.forget_space(*space);
    }
    if outcome.server_changed {
        for state in replica.spaces.values_mut() {
            state.cursor = 0;
        }
        replica.outbox_len += outcome.requeued;
        model.data.sync.again = true;
        model.data.widget.touch();
    }
    if !server_id.is_empty() {
        replica.server_id = server_id;
    }
    if !dataset_id.is_empty() {
        replica.dataset_id = dataset_id;
    }
    replica.memberships = memberships;
    replica.profiles = profiles;
    replica.agents = agents;
    replica.refresh_server_owned();
    for space in &dropped {
        if model.data.settings.deleted.remove(space) {
            continue;
        }
        let name = old_names.get(space).cloned().unwrap_or_default();
        let text = if name.is_empty() {
            "You no longer have access to a space".to_owned()
        } else {
            format!("You no longer have access to “{name}”")
        };
        model.data.toasts.show(text, false);
    }
    model.data.widget.touch();
    replica::maintain(model, &upkeep)
}

pub(crate) fn on_acked(tag: RoundTag, result: StoreResult, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    if let StoreResult::Error(e) = result {
        return fail(Problem::Failed(e), model);
    }
    let sent = model.data.sync.round.as_ref().map_or(0, |r| r.sent);
    model.data.replica.outbox_len = model.data.replica.outbox_len.saturating_sub(sent);
    // Count what is left (the feed carries the store's count).
    let count = lifecycle::replica_changed(model);
    if sent >= BATCH_LIMIT {
        // More in the outbox: the next batch, same round.
        if let Some(round) = &mut model.data.sync.round {
            round.request = None;
            round.up_to = None;
            round.sent = 0;
            round.retried = false;
            round.restamped = false;
        }
        return count.and(read_request(tag));
    }
    count.and(finish(model))
}

fn end_round(model: &mut Model) {
    let data = &mut model.data;
    data.sync.round = None;
    data.sync.problem = None;
    data.sync.failures = 0;
    let now = data.clock.now_ms();
    data.prefs.set(keys::LAST_SYNC, now.to_string());
    data.widget.touch();
}

fn finish(model: &mut Model) -> Cmd {
    end_round(model);
    let first_space = if model.data.replica.memberships.is_empty() && !model.data.sync.first_space {
        model.data.sync.first_space = true;
        api::call(
            model,
            api::ApiCall::CreateSpace {
                name: FIRST_SPACE_NAME.to_owned(),
                first: true,
            },
        )
    } else {
        Command::done()
    };
    let again = if std::mem::take(&mut model.data.sync.again) {
        trigger(model)
    } else {
        Command::done()
    };
    first_space.and(again)
}

/// Ends the round with `problem`, without a retry.
fn record_failure(problem: Problem, model: &mut Model) {
    let sync = &mut model.data.sync;
    sync.round = None;
    sync.again = false;
    sync.failures += 1;
    sync.problem = Some(problem);
    model.data.widget.touch();
}

/// Ends the round with `problem` and retries with exponential backoff.
fn fail(problem: Problem, model: &mut Model) -> Cmd {
    record_failure(problem, model);
    if model.data.sync.failures == 1 {
        // The first failure of a streak: the stream's next hint may retry
        // before the backoff (then not again until the timer fires).
        model.data.sync.hint_retry = true;
    }
    let exponent = model.data.sync.failures.saturating_sub(1).min(16);
    let delay = BACKOFF_MS.saturating_mul(1 << exponent).min(MAX_BACKOFF_MS);
    cmd::timer(model, TimerKind::SyncRetry, delay)
}

/// A refresh for the round failed (offline, a server error).
pub(crate) fn fail_round(tag: RoundTag, problem: Problem, model: &mut Model) -> Cmd {
    if !is_current(tag, model) {
        return abandon(tag, model);
    }
    fail(problem, model)
}

/// The last finished round's time (the prefs keep it across launches).
pub(crate) fn last_synced(model: &Model) -> Option<i64> {
    model
        .data
        .prefs
        .get(keys::LAST_SYNC)
        .and_then(|s| s.parse().ok())
}
