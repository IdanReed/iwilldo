//! The account (PLAN §4, ADR 0003 §Behaviour "Sync"): the stored session,
//! sign-in and sign-out, and the access token every server request needs.
//!
//! - `Auth::Load` at start; a session found starts syncing and listening.
//! - Sign-in is the shell's OIDC flow (`Auth::SignIn`); sign-out
//!   (confirmed) forgets the tokens (`Auth::SignOut`) and wipes the replica
//!   (`Store::Reset`).
//! - Tokens are refreshed 60 s before they expire, and after a 401 (once
//!   per request, then the request is retried once). One refresh runs at a
//!   time — Authentik rotates refresh tokens, so two concurrent refreshes
//!   would kill the session — and every request that needs it waits for it.
//! - While a process listens to the event stream it also refreshes ahead of
//!   expiry on a timer, and re-listens with the fresh token; a stream the
//!   server refused (`AppEvent::EventsRefused`, its token expired) gets a
//!   refresh too (review M2 #2).
//! - A refresh the identity provider refuses (400/401) may only mean that
//!   another process of this desktop profile rotated the shared refresh
//!   token: the stored session is read again, and adopted if it holds
//!   another refresh token of the same user. Otherwise the session ends:
//!   the stored one is forgotten only if it still holds the refused token,
//!   and the signed-out state keeps the replica and its outbox for the next
//!   sign-in (review M2 #1; the runtime serialises refreshes across
//!   processes).
//! - Capture-only processes never refresh, sync or listen.
//! - Every reply carries the account epoch it was asked under; replies for
//!   an older account (signed out, expired, signed in again) are dropped.

use crux_core::Command;
use iwilldo_domain::UserId;
use serde::{Deserialize, Serialize};

use super::cmd::{self, Http, HttpOutcome, TimerKind};
use super::prefs::{self, keys};
use super::sync::{self, Problem, RoundTag};
use super::{DataInternal, api, lifecycle};
use crate::effects::{AuthOperation, AuthResult, AuthSession, PlatformOperation, StoreOperation};
use crate::{Cmd, Model};

/// Refresh when the access token expires within this margin.
pub const TOKEN_MARGIN_MS: i64 = 60_000;
/// The refresh timer never fires sooner than this after it is armed (a
/// token living less than the margin is refreshed at half its life).
pub const MIN_REFRESH_DELAY_MS: i64 = 1_000;
/// Stored sessions adopted in a row after refusals, before giving up.
const MAX_ADOPTIONS: u32 = 2;

#[derive(Debug, Default)]
pub(crate) struct Account {
    /// `Auth::Load` answered.
    pub loaded: bool,
    pub session: Option<AuthSession>,
    pub signing_in: bool,
    /// Between a confirmed sign-out and the wiped replica's reload.
    pub signing_out: bool,
    /// The identity provider refused the refresh token.
    pub expired: bool,
    /// Bumped whenever the session changes hands (load, sign-in, sign-out,
    /// expiry); a token refresh keeps it.
    pub epoch: u64,
    refresh: Option<u64>,
    refreshes: u64,
    waiters: Vec<Waiter>,
    /// Stored sessions adopted since the last successful refresh.
    adoptions: u32,
    /// `preferred_username`, from `GET /api/v1/me`.
    pub username: Option<String>,
}

/// A request waiting for a fresh access token.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Waiter {
    Sync(RoundTag),
    Api(api::ApiTag),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshTag {
    pub id: u64,
    pub epoch: u64,
}

/// An OAuth 2.0 token endpoint response (RFC 6749 §5.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
}

/// The refresh request (RFC 6749 §6), form-encoded.
#[derive(Serialize)]
struct RefreshForm<'a> {
    grant_type: &'a str,
    refresh_token: &'a str,
    client_id: &'a str,
}

/// The signed-in user's id: from `GET /api/v1/me` (kept in the prefs), or
/// before that the profile with the session's email.
pub(crate) fn me(data: &super::Data) -> Option<UserId> {
    if let Some(id) = data.prefs.get(keys::ME).and_then(|s| s.parse().ok()) {
        return Some(id);
    }
    let email = data.account.session.as_ref()?.email.to_lowercase();
    if email.is_empty() {
        return None;
    }
    data.replica
        .profiles
        .iter()
        .find(|p| p.email.to_lowercase() == email)
        .map(|p| p.user)
}

// ───────────────────────────── load, sign in, sign out ─────────────────────────────

pub(crate) fn on_auth_loaded(result: AuthResult, model: &mut Model) -> Cmd {
    let account = &mut model.data.account;
    account.loaded = true;
    model.data.widget.touch();
    match result {
        AuthResult::Session { session } if account.session.is_none() && !account.signing_out => {
            account.session = Some(session);
            account.epoch += 1;
            if account.expired {
                // Another process of this profile signed in again.
                account.expired = false;
                model.data.sync.problem = None;
                model.data.sync.failures = 0;
            }
            signed_in(model)
        }
        _ => Command::done(),
    }
}

/// After an expiry, the stored session may be a new one another process
/// of this profile signed in with: read it (on foreground).
pub(crate) fn reload_if_expired(model: &mut Model) -> Cmd {
    let account = &model.data.account;
    if !account.expired || account.session.is_some() || account.signing_in {
        return Command::done();
    }
    cmd::auth(AuthOperation::Load, DataInternal::AuthLoaded)
}

pub(crate) fn sign_in(model: &mut Model) -> Cmd {
    let account = &model.data.account;
    if account.signing_in || account.signing_out || account.session.is_some() {
        return Command::done();
    }
    model.data.account.signing_in = true;
    model.data.settings.error = None;
    let redirect_uri = if model.data.life.mobile() {
        prefs::MOBILE_REDIRECT_URI.to_owned()
    } else {
        String::new()
    };
    let epoch = model.data.account.epoch;
    cmd::auth(
        AuthOperation::SignIn {
            issuer: model.data.prefs.issuer(),
            client_id: prefs::CLIENT_ID.to_owned(),
            redirect_uri,
            scopes: prefs::SCOPES.iter().map(|s| (*s).to_owned()).collect(),
        },
        move |r| DataInternal::SignedIn(epoch, r),
    )
}

pub(crate) fn on_signed_in(epoch: u64, result: AuthResult, model: &mut Model) -> Cmd {
    model.data.account.signing_in = false;
    if epoch != model.data.account.epoch {
        return Command::done();
    }
    match result {
        AuthResult::Session { session } => {
            let account = &mut model.data.account;
            account.session = Some(session);
            account.loaded = true;
            account.expired = false;
            account.epoch += 1;
            model.data.sync.problem = None;
            model.data.sync.failures = 0;
            signed_in(model)
        }
        AuthResult::Error { message } => {
            model.data.settings.error = Some(format!("Couldn't sign in: {message}"));
            model
                .data
                .toasts
                .show(format!("Couldn't sign in: {message}"), false);
            Command::done()
        }
        AuthResult::Cancelled | AuthResult::None | AuthResult::Done => Command::done(),
    }
}

/// A session arrived (stored or new): who am I, sync, listen (and keep
/// the token fresh for the stream). A capture-only process does none of
/// it: it writes the replica and exits.
fn signed_in(model: &mut Model) -> Cmd {
    model.data.widget.touch();
    if model.data.life.capture_only() {
        return Command::done();
    }
    Command::all([
        api::call(model, api::ApiCall::Me),
        sync::trigger(model),
        sync::periodic(model),
        listen(model),
        arm_refresh(model),
    ])
}

/// Sign-out (confirmed): forget the tokens, then wipe the replica; the
/// preferences stay (`DeviceStore::reset`). A running round ends here: its
/// replies are dropped when they come back.
pub(crate) fn sign_out(model: &mut Model) -> Cmd {
    let account = &mut model.data.account;
    let listening = account.session.is_some();
    account.session = None;
    account.epoch += 1;
    account.signing_out = true;
    account.expired = false;
    account.refresh = None;
    account.waiters.clear();
    account.username = None;
    model.data.sync.reset();
    for kind in [
        TimerKind::SyncDebounce,
        TimerKind::SyncRetry,
        TimerKind::SyncPeriodic,
        TimerKind::TokenRefresh,
    ] {
        model.data.timers.cancel(kind);
    }
    model.data.prefs.set(keys::ME, String::new());
    model.data.prefs.set(keys::LAST_SYNC, String::new());
    model.data.settings.signed_out();
    model.data.widget.touch();
    let epoch = model.data.account.epoch;
    let stop = if listening {
        cmd::platform(PlatformOperation::StopEvents)
    } else {
        Command::done()
    };
    stop.and(cmd::auth(AuthOperation::SignOut, move |r| {
        DataInternal::SignedOut(epoch, r)
    }))
}

pub(crate) fn on_signed_out(epoch: u64, model: &mut Model) -> Cmd {
    if epoch != model.data.account.epoch {
        return Command::done();
    }
    // Loads started before the reset must not install the old replica.
    model.data.life.load_epoch += 1;
    cmd::store(StoreOperation::Reset, move |r| {
        DataInternal::ResetDone(epoch, r)
    })
}

pub(crate) fn on_reset(epoch: u64, result: crate::effects::StoreResult, model: &mut Model) -> Cmd {
    model.data.account.signing_out = false;
    if epoch != model.data.account.epoch {
        return Command::done();
    }
    model.data.history.clear();
    model.data.widget.touch();
    match result {
        crate::effects::StoreResult::Done => lifecycle::load(model),
        other => lifecycle::install(other, model),
    }
}

/// The identity provider refused the refresh token: signed out, the
/// replica and its outbox kept for the next sign-in. `forget`: the stored
/// session still holds the refused token, so the shell forgets it (another
/// process's newer session is never cleared).
pub(crate) fn expire(model: &mut Model, forget: bool) -> Cmd {
    let account = &mut model.data.account;
    let listening = account.session.is_some();
    account.session = None;
    account.epoch += 1;
    account.expired = true;
    account.refresh = None;
    account.waiters.clear();
    account.adoptions = 0;
    model.data.timers.cancel(TimerKind::TokenRefresh);
    model.data.sync.round = None;
    model.data.sync.again = false;
    model.data.sync.problem = Some(Problem::SessionExpired);
    model.data.widget.touch();
    let stop = if listening {
        cmd::platform(PlatformOperation::StopEvents)
    } else {
        Command::done()
    };
    if forget {
        stop.and(cmd::auth(AuthOperation::SignOut, DataInternal::AuthDone))
    } else {
        stop
    }
}

/// Whether this process keeps its session alive for the event stream: a
/// session, not capture-only, and on mobile only in the foreground.
fn keeps_alive(model: &Model) -> bool {
    let life = &model.data.life;
    model.data.account.session.is_some()
        && !life.capture_only()
        && !(life.mobile() && !life.foreground)
}

/// The access token has expired: no use opening the stream with it. (Not
/// the refresh margin, nor any slack: a token issued for less than that is
/// fresh right after its refresh, and must not trigger another one.)
fn expired(model: &Model) -> bool {
    model
        .data
        .account
        .session
        .as_ref()
        .is_some_and(|s| s.expires_at <= model.data.clock.now_ms())
}

/// Arms the refresh ahead of the token's expiry (`TOKEN_MARGIN_MS` before
/// it; half its remaining life when that is shorter), while the process
/// keeps its session alive.
pub(crate) fn arm_refresh(model: &mut Model) -> Cmd {
    if !keeps_alive(model) {
        model.data.timers.cancel(TimerKind::TokenRefresh);
        return Command::done();
    }
    let Some(session) = &model.data.account.session else {
        return Command::done();
    };
    let left = session.expires_at - model.data.clock.now_ms();
    let due = (left - TOKEN_MARGIN_MS)
        .max(left / 2)
        .max(MIN_REFRESH_DELAY_MS);
    cmd::timer(
        model,
        TimerKind::TokenRefresh,
        u64::try_from(due).unwrap_or(u64::MAX),
    )
}

/// The refresh timer fired, or the stream was refused (with a fresh clock).
/// A refused stream whose token hasn't expired was refused for another
/// reason (the server's configuration): no refresh then, so a server
/// refusing good tokens can't make it loop; the timer still runs.
pub(crate) fn on_refresh_due(refused: bool, model: &mut Model) -> Cmd {
    if !keeps_alive(model) {
        return Command::done();
    }
    if refused && !expired(model) {
        return arm_refresh(model);
    }
    refresh_now(model)
}

/// `AppEvent::EventsRefused`: decide with a fresh clock.
pub(crate) fn events_refused(model: &mut Model) -> Cmd {
    if !keeps_alive(model) {
        return Command::done();
    }
    cmd::now(super::lifecycle::Pending::Refresh { refused: true })
}

/// A refresh nobody waits for (ahead of expiry, for the stream); joins the
/// one in flight.
fn refresh_now(model: &mut Model) -> Cmd {
    if model.data.account.refresh.is_some() {
        return Command::done();
    }
    start_refresh(model)
}

/// (Re)opens the server-sent events stream with the current token (after
/// sign-in, every refresh, and on foreground); a token about to expire is
/// refreshed first (the refresh listens). Not for capture-only processes.
pub(crate) fn listen(model: &mut Model) -> Cmd {
    if !keeps_alive(model) {
        return Command::done();
    }
    if expired(model) {
        return refresh_now(model);
    }
    let Some(session) = &model.data.account.session else {
        return Command::done();
    };
    let url = format!("{}/api/v1/events", model.data.prefs.server_url());
    let allowed =
        crux_http::Url::parse(&url).is_ok_and(|u| cmd::scheme_allowed(&u, model.data.life.debug()));
    if !allowed {
        return Command::done();
    }
    cmd::platform(PlatformOperation::ListenEvents {
        url,
        bearer: session.access_token.clone(),
    })
}

// ───────────────────────────── tokens ─────────────────────────────

/// Runs `waiter` with a token that is valid for at least a minute,
/// refreshing first if needed.
pub(crate) fn with_token(model: &mut Model, waiter: Waiter) -> Cmd {
    let Some(session) = &model.data.account.session else {
        return Command::done();
    };
    if session.expires_at > model.data.clock.now_ms() + TOKEN_MARGIN_MS {
        run(model, waiter)
    } else {
        refresh_for(model, waiter)
    }
}

/// Refreshes the token (or joins the refresh in flight), then runs
/// `waiter` (after a 401).
pub(crate) fn refresh_for(model: &mut Model, waiter: Waiter) -> Cmd {
    model.data.account.waiters.push(waiter);
    if model.data.account.refresh.is_some() {
        return Command::done();
    }
    start_refresh(model)
}

fn run(model: &mut Model, waiter: Waiter) -> Cmd {
    match waiter {
        Waiter::Sync(tag) => sync::resume(tag, model),
        Waiter::Api(tag) => api::send(tag, model),
    }
}

fn start_refresh(model: &mut Model) -> Cmd {
    let Some(session) = &model.data.account.session else {
        return Command::done();
    };
    let endpoint = match crux_http::Url::parse(&session.token_endpoint) {
        Ok(url) => url,
        // A stored session that can't be refreshed: signing in again fixes
        // it.
        Err(_) => return expire(model, true),
    };
    if !cmd::scheme_allowed(&endpoint, model.data.life.debug()) {
        // Never a refresh token in the clear; signing in again fixes it.
        return fail_waiters(
            model,
            Problem::Failed("the sign-in server isn't https".to_owned()),
        );
    }
    let form = RefreshForm {
        grant_type: "refresh_token",
        refresh_token: &session.refresh_token,
        client_id: if session.client_id.is_empty() {
            prefs::CLIENT_ID
        } else {
            &session.client_id
        },
    };
    let request = Http::request(crux_http::http::Method::POST, endpoint).body_form(&form);
    let account = &mut model.data.account;
    account.refreshes += 1;
    let tag = RefreshTag {
        id: account.refreshes,
        epoch: account.epoch,
    };
    match request {
        Ok(builder) => {
            account.refresh = Some(tag.id);
            builder
                .expect_json::<TokenResponse>()
                .build()
                .then_send(move |r| cmd::event(DataInternal::Refreshed(tag, Box::new(r.into()))))
        }
        Err(e) => fail_waiters(model, Problem::Failed(e.to_string())),
    }
}

pub(crate) fn on_refreshed(
    tag: RefreshTag,
    outcome: HttpOutcome<TokenResponse>,
    model: &mut Model,
) -> Cmd {
    let account = &mut model.data.account;
    // A refresh for an account that is gone must not touch the current one.
    if tag.epoch != account.epoch || account.refresh != Some(tag.id) {
        return Command::done();
    }
    account.refresh = None;
    match outcome {
        HttpOutcome::Ok(token) => {
            let now = model.data.clock.now_ms();
            let Some(session) = &mut model.data.account.session else {
                return Command::done();
            };
            session.access_token = token.access_token;
            if let Some(refresh) = token.refresh_token {
                session.refresh_token = refresh;
            }
            session.expires_at = now + token.expires_in.unwrap_or(300) * 1000;
            let store = cmd::auth(
                AuthOperation::Store {
                    session: session.clone(),
                },
                DataInternal::AuthDone,
            );
            model.data.account.adoptions = 0;
            Command::all([store, refreshed(model)])
        }
        // invalid_grant & co: this refresh token is dead. Another process
        // of this profile may have rotated it: read the stored session
        // before giving up (still "refreshing" meanwhile, so nothing else
        // starts one).
        HttpOutcome::Status {
            code: 400 | 401, ..
        } => {
            let Some(session) = &model.data.account.session else {
                return Command::done();
            };
            let refused = session.refresh_token.clone();
            model.data.account.refresh = Some(tag.id);
            cmd::auth(AuthOperation::Load, move |r| {
                DataInternal::RefusalLoaded(tag, refused, r)
            })
        }
        HttpOutcome::Status { code, .. } => {
            fail_waiters(model, Problem::Failed(format!("HTTP {code}")))
        }
        HttpOutcome::Transport(_) => fail_waiters(model, Problem::Offline),
        HttpOutcome::Invalid(m) => fail_waiters(model, Problem::Failed(m)),
    }
}

/// A fresh token is in memory: listen with it, arm the next refresh, run
/// whatever waited for it.
fn refreshed(model: &mut Model) -> Cmd {
    let waiters = std::mem::take(&mut model.data.account.waiters);
    let mut commands = vec![listen(model), arm_refresh(model)];
    for waiter in waiters {
        commands.push(run(model, waiter));
    }
    Command::all(commands)
}

/// The stored session, read after the identity provider refused
/// `refused`. Another refresh token of the same user is adopted (another
/// process rotated it, or signed in again) and used; otherwise the session
/// ends, forgetting the stored one only if it holds the refused token.
pub(crate) fn on_refusal_loaded(
    tag: RefreshTag,
    refused: &str,
    result: AuthResult,
    model: &mut Model,
) -> Cmd {
    let account = &mut model.data.account;
    if tag.epoch != account.epoch || account.refresh != Some(tag.id) {
        return Command::done();
    }
    account.refresh = None;
    let Some(current) = &account.session else {
        return Command::done();
    };
    let stored = match result {
        AuthResult::Session { session } => Some(session),
        _ => None,
    };
    let same_user = |s: &AuthSession| s.subject == current.subject && s.issuer == current.issuer;
    match stored {
        Some(stored)
            if same_user(&stored)
                && stored.refresh_token != refused
                && !stored.refresh_token.is_empty()
                && account.adoptions < MAX_ADOPTIONS =>
        {
            account.adoptions += 1;
            account.session = Some(stored);
            if expired(model) {
                start_refresh(model)
            } else {
                refreshed(model)
            }
        }
        Some(stored) if stored.refresh_token == refused => expire(model, true),
        // Gone (another process already forgot it) or someone else's.
        _ => expire(model, false),
    }
}

/// The refresh failed without ending the session: the waiting round backs
/// off, the waiting management calls report the error.
fn fail_waiters(model: &mut Model, problem: Problem) -> Cmd {
    model.data.account.refresh = None;
    let waiters = std::mem::take(&mut model.data.account.waiters);
    let mut commands = Vec::new();
    for waiter in waiters {
        commands.push(match waiter {
            Waiter::Sync(tag) => sync::fail_round(tag, problem.clone(), model),
            Waiter::Api(tag) => api::failed(tag, &problem, model),
        });
    }
    Command::all(commands)
}
