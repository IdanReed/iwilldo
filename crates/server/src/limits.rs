//! Abuse limits (review S1 #4, `docs/server.md` §Limits):
//!
//! - **A rate limit per client address, before authentication.** Every
//!   request is counted against its client's address when it arrives
//!   (before its body is read or its token checked), as the fork's global
//!   limit is: `IWILLDO_RATE_LIMIT` per minute, default the fork's 300. A
//!   request that then authenticates is given back to the address, so one
//!   address (a household behind one NAT, or Caddy without a trusted
//!   `X-Forwarded-For`) never limits its signed-in users together.
//! - **A rate limit per authenticated caller** (a user, or an agent), the
//!   same number, counted where the caller is authenticated.
//! - **A cap on each user's event streams** (`IWILLDO_MAX_EVENT_STREAMS`).
//!
//! Every 429 has the fork's body (`@fastify/rate-limit` behind Fastify's
//! error handler) and headers. Windows are fixed, as the fork's: the count
//! starts at a window's first request and resets a window later.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use iwilldo_domain::{AgentId, UserId};

use crate::config::IpNet;
use crate::{ApiFailure, AppState, Caller, SharedState};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a rate limit counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RateKey {
    Ip(IpAddr),
    User(UserId),
    Agent(AgentId),
}

impl RateKey {
    fn of(caller: &Caller) -> RateKey {
        match caller {
            Caller::User { user } => RateKey::User(*user),
            Caller::Agent { agent, .. } => RateKey::Agent(*agent),
        }
    }
}

struct Bucket {
    start: Instant,
    count: u32,
}

/// A request counted in the window that started at `start`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Charge {
    start: Instant,
}

/// Over the limit until the window ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limited {
    retry_after: Duration,
    /// The window's first refused request (the only one logged, so a flood
    /// of 429s doesn't flood the log).
    first: bool,
}

impl Limited {
    /// Whole seconds until the window ends (rounded up, as the fork's).
    fn secs(self) -> u64 {
        (self.retry_after.as_millis().div_ceil(1000)) as u64
    }

    /// The fork's message: `Rate limit exceeded, retry in 1 minute`.
    fn message(self) -> String {
        format!(
            "Rate limit exceeded, retry in {}",
            long_ms(self.secs() * 1000)
        )
    }
}

/// The `ms` package's long format, as `@fastify/rate-limit` prints it.
fn long_ms(ms: u64) -> String {
    let abs = ms as f64;
    for (unit, name) in [
        (86_400_000.0, "day"),
        (3_600_000.0, "hour"),
        (60_000.0, "minute"),
        (1_000.0, "second"),
    ] {
        if abs >= unit {
            let plural = if abs >= unit * 1.5 { "s" } else { "" };
            return format!("{} {name}{plural}", (abs / unit).round() as u64);
        }
    }
    format!("{ms} ms")
}

/// Distinct addresses and callers kept at most; past it, finished windows
/// go, and if that isn't enough everything does (the limit fails open
/// rather than grow without bound).
const MAX_BUCKETS: usize = 65_536;

/// Fixed-window counters, as the fork's `@fastify/rate-limit` keeps them.
pub(crate) struct RateLimiter {
    max: u32,
    window: Duration,
    buckets: Mutex<HashMap<RateKey, Bucket>>,
}

impl RateLimiter {
    pub(crate) fn new(max: u32, window: Duration) -> RateLimiter {
        RateLimiter {
            max,
            window,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Counts one request for `key` (an over-limit one too, as the fork).
    pub(crate) fn charge(&self, key: RateKey) -> Result<Charge, Limited> {
        let now = Instant::now();
        let mut buckets = lock(&self.buckets);
        if buckets.len() >= MAX_BUCKETS && !buckets.contains_key(&key) {
            buckets.retain(|_, b| now.duration_since(b.start) < self.window);
            if buckets.len() >= MAX_BUCKETS {
                buckets.clear();
            }
        }
        let bucket = buckets.entry(key).or_insert(Bucket {
            start: now,
            count: 0,
        });
        if now.duration_since(bucket.start) >= self.window {
            bucket.start = now;
            bucket.count = 0;
        }
        bucket.count = bucket.count.saturating_add(1);
        if bucket.count > self.max {
            Err(Limited {
                retry_after: self.window - now.duration_since(bucket.start),
                first: bucket.count == self.max + 1,
            })
        } else {
            Ok(Charge {
                start: bucket.start,
            })
        }
    }

    /// Gives a request back, if its window is still the current one.
    pub(crate) fn refund(&self, key: RateKey, charge: Charge) {
        if let Some(bucket) = lock(&self.buckets).get_mut(&key)
            && bucket.start == charge.start
        {
            bucket.count = bucket.count.saturating_sub(1);
        }
    }
}

/// The fork's 429: `{"statusCode":429,"error":"Too Many Requests",
/// "message":…}` with `x-ratelimit-*` and `retry-after`.
fn too_many_requests(max: u32, limited: Limited) -> Response {
    let secs = limited.secs().to_string();
    let mut response = fork_429(&limited.message());
    let headers = response.headers_mut();
    for (name, value) in [
        ("x-ratelimit-limit", max.to_string()),
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", secs.clone()),
        ("retry-after", secs),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    }
    response
}

fn fork_429(message: &str) -> Response {
    let body = format!(
        r#"{{"statusCode":429,"error":"Too Many Requests","message":{}}}"#,
        serde_json::to_string(message).expect("strings serialise")
    );
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body,
    )
        .into_response()
}

// ─────────────────────────── per request ───────────────────────────

/// What a request's authentication told the rate limit.
#[derive(Default)]
struct Scope {
    caller: Mutex<Option<RateKey>>,
    limited: Mutex<Option<Limited>>,
}

tokio::task_local! {
    static REQUEST: Arc<Scope>;
}

/// The client's address: the peer's, or, when the peer is a trusted proxy,
/// the last address in `X-Forwarded-For` that isn't one (Caddy replaces
/// the header for untrusted clients and appends to it). `None` without a
/// peer address (a router served without `serve.rs`).
pub(crate) fn client_ip(req: &Request, trusted: &[IpNet]) -> Option<IpAddr> {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()?
        .0
        .ip()
        .to_canonical();
    let is_trusted = |ip: IpAddr| trusted.iter().any(|net| net.contains(ip));
    if !is_trusted(peer) {
        return Some(peer);
    }
    let hops: Vec<&str> = req
        .headers()
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let mut client = peer;
    for hop in hops.iter().rev() {
        let Ok(ip) = hop.parse::<IpAddr>() else {
            break;
        };
        client = ip.to_canonical();
        if !is_trusted(client) {
            break;
        }
    }
    Some(client)
}

/// The rate limit around every route: the client's address is charged
/// before anything else runs (429 at once over the limit), given back if
/// the request authenticates; a caller over their own limit gets the same
/// 429 whichever surface they called.
pub(crate) async fn middleware(
    State(state): State<SharedState>,
    req: Request,
    next: Next,
) -> Response {
    let Some(limiter) = state.limiter.as_ref() else {
        return next.run(req).await;
    };
    let ip = client_ip(&req, &state.config.limits.trusted_proxies);
    let charged = match ip {
        Some(ip) => match limiter.charge(RateKey::Ip(ip)) {
            Ok(charge) => Some((ip, charge)),
            Err(limited) => {
                if limited.first {
                    tracing::warn!(%ip, "rate limited (logged once a window)");
                }
                return too_many_requests(limiter.max, limited);
            }
        },
        None => None,
    };
    let scope = Arc::new(Scope::default());
    let response = REQUEST.scope(scope.clone(), next.run(req)).await;
    if lock(&scope.caller).is_some()
        && let Some((ip, charge)) = charged
    {
        limiter.refund(RateKey::Ip(ip), charge);
    }
    if let Some(limited) = *lock(&scope.limited) {
        return too_many_requests(limiter.max, limited);
    }
    response
}

/// Counts an authenticated request against its caller's limit, once per
/// request (429 over it). Outside an HTTP request (the seam called in
/// process) nothing is counted.
pub(crate) fn admit(state: &AppState, caller: &Caller) -> Result<(), ApiFailure> {
    let Some(limiter) = state.limiter.as_ref() else {
        return Ok(());
    };
    let Ok(scope) = REQUEST.try_with(Arc::clone) else {
        return Ok(());
    };
    let key = RateKey::of(caller);
    {
        let mut counted = lock(&scope.caller);
        if counted.is_some() {
            return Ok(());
        }
        *counted = Some(key);
    }
    match limiter.charge(key) {
        Ok(_) => Ok(()),
        Err(limited) => {
            if limited.first {
                tracing::warn!(caller = ?key, "rate limited (logged once a window)");
            }
            *lock(&scope.limited) = Some(limited);
            Err(ApiFailure::new(429, "rate_limited", limited.message()))
        }
    }
}

// ─────────────────────────── event streams ───────────────────────────

/// Each user's open event streams.
pub(crate) struct Streams {
    max: usize,
    open: Mutex<HashMap<UserId, usize>>,
}

/// One open stream; dropping it (the stream ended or its client went away)
/// frees the place.
pub(crate) struct StreamSlot {
    streams: Arc<Streams>,
    user: UserId,
}

impl Streams {
    pub(crate) fn new(max: usize) -> Arc<Streams> {
        Arc::new(Streams {
            max,
            open: Mutex::new(HashMap::new()),
        })
    }

    /// A place for one more of `user`'s streams, or the 429 response.
    pub(crate) fn open(self: &Arc<Self>, user: UserId) -> Result<StreamSlot, Response> {
        let mut open = lock(&self.open);
        let count = open.entry(user).or_insert(0);
        if *count >= self.max {
            tracing::info!(%user, max = self.max, "too many event streams");
            return Err(fork_429(&format!(
                "Too many event streams: at most {} per user",
                self.max
            )));
        }
        *count += 1;
        Ok(StreamSlot {
            streams: self.clone(),
            user,
        })
    }
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut open = lock(&self.streams.open);
        if let Some(count) = open.get_mut(&self.user) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.user);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_follow_the_ms_package() {
        let after = |ms: u64| long_ms(ms);
        assert_eq!(after(60_000), "1 minute");
        assert_eq!(after(59_000), "59 seconds");
        assert_eq!(after(1_000), "1 second");
        assert_eq!(after(89_000), "1 minute");
        assert_eq!(after(90_000), "2 minutes");
        assert_eq!(after(500), "500 ms");
        let limited = Limited {
            retry_after: Duration::from_millis(58_001),
            first: true,
        };
        assert_eq!(limited.secs(), 59);
        assert_eq!(
            limited.message(),
            "Rate limit exceeded, retry in 59 seconds"
        );
    }

    #[test]
    fn windows_are_fixed_and_refunds_count_once() {
        let limiter = RateLimiter::new(3, Duration::from_millis(300));
        let key = RateKey::Ip("10.0.0.1".parse().unwrap());
        let other = RateKey::Ip("10.0.0.2".parse().unwrap());
        let first = limiter.charge(key).unwrap();
        limiter.charge(key).unwrap();
        limiter.charge(key).unwrap();
        assert!(limiter.charge(key).unwrap_err().first, "logged");
        assert!(!limiter.charge(key).unwrap_err().first, "not logged again");
        limiter.refund(key, first);
        assert!(limiter.charge(other).is_ok(), "keys are apart");
        // Over the limit, a refund makes room for one more.
        limiter.refund(key, first);
        limiter.refund(key, first);
        assert!(limiter.charge(key).is_ok());
        assert!(limiter.charge(key).is_err());
        std::thread::sleep(Duration::from_millis(320));
        // A refund of the last window doesn't touch the new one.
        let fresh = limiter.charge(key).unwrap();
        limiter.refund(key, first);
        limiter.charge(key).unwrap();
        limiter.refund(key, fresh);
        limiter.charge(key).unwrap();
        limiter.charge(key).unwrap();
        assert!(limiter.charge(key).is_err());
    }

    #[test]
    fn the_client_is_the_peer_unless_it_is_a_trusted_proxy() {
        let request = |peer: &str, xff: &[&str]| {
            let mut req = Request::new(axum::body::Body::empty());
            req.extensions_mut()
                .insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
            for v in xff {
                req.headers_mut()
                    .append("x-forwarded-for", v.parse().unwrap());
            }
            req
        };
        let ip = |s: &str| Some(s.parse::<IpAddr>().unwrap());
        let caddy: Vec<IpNet> = vec!["172.16.0.0/12".parse().unwrap()];
        // Untrusted peers can't name anyone.
        assert_eq!(
            client_ip(&request("100.64.0.7:5000", &["1.2.3.4"]), &caddy),
            ip("100.64.0.7")
        );
        assert_eq!(
            client_ip(&request("172.18.0.3:5000", &["1.2.3.4"]), &[]),
            ip("172.18.0.3")
        );
        // Through Caddy: the last address it didn't add itself.
        assert_eq!(
            client_ip(&request("172.18.0.3:5000", &["100.64.0.9"]), &caddy),
            ip("100.64.0.9")
        );
        assert_eq!(
            client_ip(
                &request("172.18.0.3:5000", &["6.6.6.6, 100.64.0.9", "172.18.0.4"]),
                &caddy
            ),
            ip("100.64.0.9"),
            "a forged first hop is ignored"
        );
        assert_eq!(
            client_ip(
                &request("172.18.0.3:5000", &["garbage, 100.64.0.9"]),
                &caddy
            ),
            ip("100.64.0.9")
        );
        assert_eq!(
            client_ip(
                &request("172.18.0.3:5000", &["100.64.0.9, garbage"]),
                &caddy
            ),
            ip("172.18.0.3"),
            "an unreadable hop stops at the last trusted one"
        );
        assert_eq!(
            client_ip(&request("172.18.0.3:5000", &[]), &caddy),
            ip("172.18.0.3")
        );
        assert_eq!(
            client_ip(&request("[::ffff:100.64.0.7]:5000", &[]), &caddy),
            ip("100.64.0.7")
        );
        assert_eq!(
            client_ip(&Request::new(axum::body::Body::empty()), &caddy),
            None
        );
    }
}
