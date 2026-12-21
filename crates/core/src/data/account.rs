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
//! - A refresh the identity provider refuses (400/401) ends the session:
//!   the signed-out state keeps the replica and its outbox for the next
//!   sign-in.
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
        AuthResult::Session { session } if account.session.is_none() => {
            account.session = Some(session);
            account.epoch += 1;
            signed_in(model)
        }
        _ => Command::done(),
    }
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

/// A session arrived (stored or new): who am I, sync, listen.
fn signed_in(model: &mut Model) -> Cmd {
    model.data.widget.touch();
    Command::all([
        api::call(model, api::ApiCall::Me),
        sync::trigger(model),
        sync::periodic(model),
        listen(model),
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
/// replica and its outbox kept for the next sign-in.
pub(crate) fn expire(model: &mut Model) -> Cmd {
    let account = &mut model.data.account;
    let listening = account.session.is_some();
    account.session = None;
    account.epoch += 1;
    account.expired = true;
    account.refresh = None;
    account.waiters.clear();
    model.data.sync.round = None;
    model.data.sync.again = false;
    model.data.sync.problem = Some(Problem::SessionExpired);
    model.data.widget.touch();
    let stop = if listening {
        cmd::platform(PlatformOperation::StopEvents)
    } else {
        Command::done()
    };
    stop.and(cmd::auth(AuthOperation::SignOut, DataInternal::AuthDone))
}

/// (Re)opens the server-sent events stream with the current token (after
/// sign-in, every refresh, and on foreground). Not for capture-only
/// processes.
pub(crate) fn listen(model: &mut Model) -> Cmd {
    let Some(session) = &model.data.account.session else {
        return Command::done();
    };
    // Mobile shells listen only in the foreground; a desktop window that
    // lost focus keeps its stream (and needs the refreshed token).
    let life = &model.data.life;
    if life.capture_only() || (life.mobile() && !life.foreground) {
        return Command::done();
    }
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
        Err(_) => return expire(model),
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
            let waiters = std::mem::take(&mut model.data.account.waiters);
            let mut commands = vec![store, listen(model)];
            for waiter in waiters {
                commands.push(run(model, waiter));
            }
            Command::all(commands)
        }
        // invalid_grant & co: the refresh token is dead.
        HttpOutcome::Status {
            code: 400 | 401, ..
        } => expire(model),
        HttpOutcome::Status { code, .. } => {
            fail_waiters(model, Problem::Failed(format!("HTTP {code}")))
        }
        HttpOutcome::Transport(_) => fail_waiters(model, Problem::Offline),
        HttpOutcome::Invalid(m) => fail_waiters(model, Problem::Failed(m)),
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
