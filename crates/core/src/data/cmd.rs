//! Command builders. Every request is a single-await task that answers with
//! one internal event (ADR 0005 task discipline); timers use generation
//! counters instead of cancellation.

use std::collections::BTreeMap;

use crux_core::Command;

use super::DataInternal;
use super::lifecycle::Pending;
use crate::effects::{
    AuthOperation, AuthResult, Effect, PlatformOperation, StoreOperation, StoreResult,
    TimeOperation, TimeResult, WidgetsOperation,
};
use crate::{Cmd, Event, Internal, Model};

pub(crate) type Http = crux_http::command::Http<Effect, Event>;

pub(crate) fn event(internal: DataInternal) -> Event {
    Event::internal(Internal::Data(internal))
}

pub(crate) fn store(
    op: StoreOperation,
    then: impl FnOnce(StoreResult) -> DataInternal + Send + 'static,
) -> Cmd {
    Command::request_from_shell(op).then_send(move |r| event(then(r)))
}

pub(crate) fn auth(
    op: AuthOperation,
    then: impl FnOnce(Box<AuthResult>) -> DataInternal + Send + 'static,
) -> Cmd {
    Command::request_from_shell(op).then_send(move |r| event(then(Box::new(r))))
}

/// Ask for the time, then continue with `pending`.
pub(crate) fn now(pending: Pending) -> Cmd {
    Command::request_from_shell(TimeOperation::Now)
        .then_send(move |t: TimeResult| event(DataInternal::Now(t, pending)))
}

pub(crate) fn platform(op: PlatformOperation) -> Cmd {
    Command::notify_shell(op).into()
}

pub(crate) fn widgets(op: WidgetsOperation) -> Cmd {
    Command::notify_shell(op).into()
}

/// The timers the data half arms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TimerKind {
    /// The next local midnight (new day: generation, widget, Today).
    Midnight,
    /// A clock reading two hours before midnight, which arms it again
    /// from the offset then (a DST change in the night moves it).
    MidnightCheck,
    /// A minute while in the foreground (relative labels, a fresh clock).
    Tick,
    /// 2 s after the last local edit.
    SyncDebounce,
    /// The backoff after a failed round.
    SyncRetry,
    /// Every 15 minutes while running.
    SyncPeriodic,
    /// A toast's display time.
    Toast,
    /// The access token's refresh ahead of its expiry (while listening).
    TokenRefresh,
}

/// Generation counters: a timer's expiry carries the generation it was
/// armed with, and only the current one acts.
#[derive(Debug, Default)]
pub(crate) struct Timers {
    generations: BTreeMap<TimerKind, u64>,
}

impl Timers {
    pub fn bump(&mut self, kind: TimerKind) -> u64 {
        let g = self.generations.entry(kind).or_default();
        *g += 1;
        *g
    }

    pub fn current(&self, kind: TimerKind) -> u64 {
        self.generations.get(&kind).copied().unwrap_or_default()
    }

    /// Disarms every timer of `kind` (their expiries are ignored).
    pub fn cancel(&mut self, kind: TimerKind) {
        self.bump(kind);
    }
}

/// Arm a timer; its expiry carries the generation it was armed with.
pub(crate) fn timer(model: &mut Model, kind: TimerKind, millis: u64) -> Cmd {
    let generation = model.data.timers.bump(kind);
    Command::request_from_shell(TimeOperation::After { millis })
        .then_send(move |_| event(DataInternal::Timer(kind, generation)))
}

// ───────────────────────────── HTTP ─────────────────────────────

/// An HTTP exchange's result, as the core needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum HttpOutcome<T> {
    Ok(T),
    /// The server answered with an error status.
    Status {
        code: u16,
        body: String,
    },
    /// The request never completed (offline, timeout, bad URL).
    Transport(String),
    /// A success status whose body didn't decode.
    Invalid(String),
}

impl<T> From<crux_http::Result<crux_http::Response<T>>> for HttpOutcome<T> {
    fn from(result: crux_http::Result<crux_http::Response<T>>) -> Self {
        match result {
            Ok(mut response) => match response.take_body() {
                Some(body) => HttpOutcome::Ok(body),
                None => HttpOutcome::Invalid("empty body".to_owned()),
            },
            Err(error) => match error.code() {
                Some(code) => HttpOutcome::Status {
                    code,
                    body: String::from_utf8_lossy(error.body().unwrap_or_default()).into_owned(),
                },
                None => match error {
                    crux_http::HttpError::Json(m) => HttpOutcome::Invalid(m),
                    other => HttpOutcome::Transport(other.to_string()),
                },
            },
        }
    }
}

/// Whether the core may send tokens or data to `url`: https, or http in
/// debug builds (a local server and dev-oidc).
pub(crate) fn scheme_allowed(url: &crux_http::Url, debug: bool) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => debug,
        _ => false,
    }
}

/// Why `url` can't be a server or issuer URL, if it can't.
pub(crate) fn url_error(url: &str, debug: bool) -> Option<&'static str> {
    let ok = crux_http::Url::parse(url)
        .is_ok_and(|u| scheme_allowed(&u, debug) && u.host_str().is_some_and(|h| !h.is_empty()));
    match (ok, debug) {
        (true, _) => None,
        (false, false) => Some("Use an https:// address"),
        (false, true) => Some("Use an http:// or https:// address"),
    }
}

/// A valid `Authorization` header value for `token`, if it is one.
pub(crate) fn bearer(token: &str) -> Option<String> {
    let value = format!("Bearer {token}");
    crux_http::http::HeaderValue::from_str(&value)
        .is_ok()
        .then_some(value)
}

/// The `message` of a server's `{"code","message"}` error body, else a
/// generic text for the status.
pub(crate) fn error_message(code: u16, body: &str) -> String {
    serde_json::from_str::<iwilldo_sync::api::ApiError>(body)
        .map(|e| e.message)
        .ok()
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| match code {
            403 => "You don't have permission to do that".to_owned(),
            404 => "Not found".to_owned(),
            409 => "That conflicts with the server's data".to_owned(),
            _ => format!("The server answered HTTP {code}"),
        })
}
