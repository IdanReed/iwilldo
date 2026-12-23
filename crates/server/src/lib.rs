//! `iwilldo-server` (ADR 0003 §Server, `docs/server.md`). Two M2 tracks share
//! this crate:
//!
//! - **B2** owns everything but `mcp/` and `rest/`: config, auth (OIDC JWT
//!   via JWKS, agent tokens), `/api/v1/sync`, `/api/v1/events` (SSE), the
//!   management API, `/api/health`, the admin CLI, jobs, and the seam below
//!   ([`AppState`], [`Caller`], [`authenticate`], [`read_space`], [`write_space`]).
//! - **B3** owns `mcp/` (`/api/mcp`) and `rest/` (the `ido-api` subset),
//!   built only on the seam, plus the `wbd-diff` runner.
//!
//! Server-side writes go through the domain with the server's node id, so
//! devices receive them like any other change (ADR 0002).
//!
//! Modules: [`config`] (environment), [`auth`] (bearer tokens), [`http`]
//! (B2's routes), [`space`] (reads, writes and upkeep of one space),
//! [`jobs`] (the trash purge), [`cli`] (the admin commands), [`logging`].

pub mod auth;
pub mod cli;
pub mod config;
pub mod http;
pub mod jobs;
mod limits;
pub mod logging;
pub mod mcp;
pub mod rest;
mod serve;
pub mod space;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::HeaderMap;
use chrono_tz::Tz;
use iwilldo_domain::{AgentId, LocalDate, SpaceData, SpaceId, UserId, Write};
use iwilldo_store::{ServerStore, StoreError};
use iwilldo_sync::{EventHint, Hlc, HlcClock};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, watch};

pub use auth::{AuthError, Identity, Verifier};
pub use config::{Config, ConfigError, OidcConfig};
pub use space::SpaceRead;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

// ─────────────────────────────── clock ───────────────────────────────

/// Where the server's "now" comes from: the system clock, or a
/// [`ManualClock`] in tests (generation, the purge and HLC stamps follow
/// it; JWT expiry is checked against the system clock).
#[derive(Clone)]
pub struct Clock(Arc<dyn Fn() -> i64 + Send + Sync>);

impl Clock {
    pub fn system() -> Clock {
        Clock(Arc::new(system_ms))
    }

    /// Unix ms.
    pub fn now_ms(&self) -> i64 {
        (self.0)()
    }
}

impl std::fmt::Debug for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Clock({})", self.now_ms())
    }
}

fn system_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A clock tests set and advance.
#[derive(Clone, Debug)]
pub struct ManualClock(Arc<AtomicI64>);

impl ManualClock {
    pub fn new(ms: i64) -> ManualClock {
        ManualClock(Arc::new(AtomicI64::new(ms)))
    }

    /// Starting at the system time.
    pub fn at_system_time() -> ManualClock {
        ManualClock::new(system_ms())
    }

    pub fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn set(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }

    pub fn advance(&self, by: Duration) {
        self.0.fetch_add(by.as_millis() as i64, Ordering::SeqCst);
    }

    pub fn clock(&self) -> Clock {
        let cell = self.0.clone();
        Clock(Arc::new(move || cell.load(Ordering::SeqCst)))
    }
}

/// The local date of `now_ms` in `tz`.
pub fn local_date(now_ms: i64, tz: Tz) -> LocalDate {
    use chrono::Datelike;
    let date = chrono::DateTime::from_timestamp_millis(now_ms)
        .unwrap_or_default()
        .with_timezone(&tz)
        .date_naive();
    LocalDate::from_ymd(date.year(), date.month(), date.day())
        .unwrap_or_else(|| LocalDate::from_utc_ms(now_ms).unwrap_or(LocalDate::MIN))
}

/// The server's HLC node: derived from the database's server id, so a
/// restored copy (which gets a new server id) also stamps as a new node.
/// Never 0 (reserved for `Hlc::generated`).
pub fn server_node(server_id: &str) -> u64 {
    let digest = Sha256::digest(format!("iwilldo-server-node/{server_id}").as_bytes());
    let node = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes"));
    node.max(1)
}

// ─────────────────────────────── state ───────────────────────────────

/// What the server needs at run time: the store, the JWKS verifier,
/// settings such as `IWILLDO_TZ`, the SSE broadcaster, the generation
/// throttle, the server's HLC clock and node id.
pub struct AppState {
    pub(crate) inner: Arc<Inner>,
    pub(crate) verifier: Verifier,
    pub(crate) config: Config,
    pub(crate) events: broadcast::Sender<EventHint>,
    pub(crate) shutdown: watch::Sender<bool>,
    /// `None` when `IWILLDO_RATE_LIMIT=off`.
    pub(crate) limiter: Option<limits::RateLimiter>,
    /// Each user's open event streams.
    pub(crate) streams: Arc<limits::Streams>,
}

pub type SharedState = Arc<AppState>;

/// The parts blocking tasks (`spawn_blocking`) need.
pub(crate) struct Inner {
    store: Mutex<ServerStore>,
    pub(crate) clock: Clock,
    pub(crate) tz: Tz,
    pub(crate) node: u64,
    /// One HLC per space, created from the space's newest stamp: a space's
    /// stamps (one member's accepted clock skew included) only ever reach
    /// server writes in that space (review S1 #5). Order matters only
    /// within a space; the node keeps every stamp unique.
    clocks: Mutex<HashMap<SpaceId, HlcClock>>,
    /// When each space last had its throttled upkeep (generation, purge).
    upkept_at: Mutex<HashMap<SpaceId, i64>>,
    /// Spaces kept materialised; locked only while the store is.
    spaces: Mutex<space::Spaces>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while holding the lock rolled its transaction back; carry on.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    pub(crate) fn store(&self) -> MutexGuard<'_, ServerStore> {
        lock(&self.store)
    }

    pub(crate) fn spaces(&self) -> MutexGuard<'_, space::Spaces> {
        lock(&self.spaces)
    }

    /// One stamp for a server-side batch in `space`, from that space's
    /// clock: newer than `newest` (the space's newest register) and than
    /// every stamp the server gave in that space before.
    pub(crate) fn tick(&self, space: SpaceId, newest: Hlc, now_ms: i64) -> Hlc {
        let mut clocks = lock(&self.clocks);
        let clock = clocks
            .entry(space)
            .or_insert_with(|| HlcClock::new(self.node));
        clock.observe(newest, now_ms);
        clock.tick(now_ms)
    }

    pub(crate) fn now(&self) -> (i64, LocalDate) {
        let ms = self.clock.now_ms();
        (ms, local_date(ms, self.tz))
    }

    /// Whether `space`'s throttled upkeep is due at `now_ms` (and marks it
    /// done).
    pub(crate) fn upkeep_due(&self, space: SpaceId, now_ms: i64) -> bool {
        let mut at = lock(&self.upkept_at);
        match at.get(&space) {
            Some(last) if now_ms - last < config::GENERATION_INTERVAL_MS && now_ms >= *last => {
                false
            }
            _ => {
                at.insert(space, now_ms);
                true
            }
        }
    }

    /// A space that no longer exists: drop its upkeep throttle and clock.
    pub(crate) fn forget(&self, space: SpaceId) {
        lock(&self.upkept_at).remove(&space);
        lock(&self.clocks).remove(&space);
        self.spaces().forget(space);
    }
}

impl AppState {
    /// The state over an open store (already marked as served, see
    /// [`start_with`]).
    pub fn new(config: Config, store: ServerStore, clock: Clock) -> Result<AppState, StoreError> {
        let node = server_node(&store.server_id()?);
        let (events, _) = broadcast::channel(256);
        let (shutdown, _) = watch::channel(false);
        Ok(AppState {
            inner: Arc::new(Inner {
                store: Mutex::new(store),
                clock,
                tz: config.tz,
                node,
                clocks: Mutex::new(HashMap::new()),
                upkept_at: Mutex::new(HashMap::new()),
                spaces: Mutex::default(),
            }),
            verifier: Verifier::new(config.oidc.clone()),
            limiter: config
                .limits
                .rate_limit
                .map(|max| limits::RateLimiter::new(max, config.limits.rate_window)),
            streams: limits::Streams::new(config.limits.max_event_streams),
            config,
            events,
            shutdown,
        })
    }

    /// The store (blocking; hold it briefly).
    pub fn store(&self) -> MutexGuard<'_, ServerStore> {
        self.inner.store()
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn clock(&self) -> &Clock {
        &self.inner.clock
    }

    /// The node id server-side writes are stamped with.
    pub fn node(&self) -> u64 {
        self.inner.node
    }

    /// Every hint `/api/v1/events` streams (before the per-listener
    /// membership filter).
    pub fn subscribe(&self) -> broadcast::Receiver<EventHint> {
        self.events.subscribe()
    }

    pub(crate) fn notify(&self, space: SpaceId, seq: u64) {
        // No listener is fine.
        let _ = self.events.send(EventHint { space, seq });
    }

    /// Runs `f` on a blocking thread with the shared parts.
    pub(crate) async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Inner) -> Result<T, ApiFailure> + Send + 'static,
    ) -> Result<T, ApiFailure> {
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || f(&inner))
            .await
            .map_err(|e| {
                tracing::error!(error = %e, "blocking task failed");
                ApiFailure::internal("internal error")
            })?
    }
}

// ─────────────────────────────── the seam ───────────────────────────────

/// An authenticated caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// An OIDC bearer (apps and the management API).
    User { user: UserId },
    /// An agent token (MCP and the REST subset), acting for its user.
    Agent { agent: AgentId, user: UserId },
}

impl Caller {
    pub fn user(&self) -> UserId {
        match self {
            Caller::User { user } | Caller::Agent { user, .. } => *user,
        }
    }

    pub fn agent(&self) -> Option<AgentId> {
        match self {
            Caller::User { .. } => None,
            Caller::Agent { agent, .. } => Some(*agent),
        }
    }
}

/// Which credentials a route accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accept {
    /// OIDC bearers only (sync, events, the management API).
    UserOnly,
    /// OIDC bearers or agent tokens (MCP, the REST subset).
    UserOrAgent,
}

/// A request failure, rendered by each surface in its own format (REST:
/// `{"code","message"}` with the status; MCP: an `isError` result or a
/// JSON-RPC error). B2's routes answer `{"code","message"}` with the codes
/// below (`docs/server.md` §Errors).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiFailure {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl ApiFailure {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> ApiFailure {
        ApiFailure {
            status,
            code: code.to_owned(),
            message: message.into(),
        }
    }

    pub fn bad_request(code: &str, message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(400, code, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(401, "unauthorized", message)
    }

    pub fn forbidden(message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(403, "forbidden", message)
    }

    /// The caller isn't a member of the space (or it doesn't exist).
    pub fn not_a_member() -> ApiFailure {
        ApiFailure::forbidden("you are not a member of this space")
    }

    pub fn not_found(message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(404, "not_found", message)
    }

    pub fn conflict(message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(409, "conflict", message)
    }

    pub fn unavailable(message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(503, "auth_unavailable", message)
    }

    pub fn internal(message: impl Into<String>) -> ApiFailure {
        ApiFailure::new(500, "internal", message)
    }
}

impl From<StoreError> for ApiFailure {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound(what) => ApiFailure::not_found(format!("{what} not found")),
            StoreError::Conflict(message) => ApiFailure::conflict(message),
            StoreError::Invalid(e) => ApiFailure::bad_request("invalid_change", e.to_string()),
            e @ (StoreError::Sqlite(_) | StoreError::TooNew(_)) => {
                tracing::error!(error = %e, "store failed");
                ApiFailure::internal("storage error")
            }
        }
    }
}

impl From<iwilldo_domain::DomainError> for ApiFailure {
    fn from(e: iwilldo_domain::DomainError) -> Self {
        use iwilldo_domain::ErrorKind;
        match e.kind {
            ErrorKind::NotFound => ApiFailure::not_found(e.message),
            ErrorKind::Invalid => ApiFailure::bad_request("bad_request", e.message),
            ErrorKind::Conflict => ApiFailure::conflict(e.message),
        }
    }
}

impl From<AuthError> for ApiFailure {
    fn from(e: AuthError) -> Self {
        match e {
            // The JWKS URL and the fetch error stay in the log (`auth.rs`
            // warns with them); callers learn only to retry (review S1 #7).
            AuthError::Unavailable(_) => ApiFailure::unavailable(IDP_UNAVAILABLE),
            AuthError::Missing | AuthError::Invalid(_) => ApiFailure::unauthorized(e.to_string()),
        }
    }
}

/// The 503 message: fixed, so it names no internal address.
pub const IDP_UNAVAILABLE: &str = "identity provider unavailable";

/// Authenticates a request (401 without valid credentials of an accepted
/// kind; 503 when the issuer's JWKS can't be fetched). A user is upserted
/// from the token's `sub`, `preferred_username` and `email` on every request,
/// which also binds their pending invites.
pub async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
    accept: Accept,
) -> Result<Caller, ApiFailure> {
    let caller = identify(state, headers, accept).await?;
    // The caller's own rate limit (429 over it; review S1 #4).
    limits::admit(state, &caller)?;
    Ok(caller)
}

/// [`authenticate`] without the rate limit.
async fn identify(
    state: &AppState,
    headers: &HeaderMap,
    accept: Accept,
) -> Result<Caller, ApiFailure> {
    let token = bearer_token(headers)?;
    if !auth::is_jwt(&token) {
        let hash = auth::token_hash(&token);
        let agent = state
            .blocking(move |inner| Ok(inner.store().agent_by_token(&hash)?))
            .await?;
        return match (agent, accept) {
            (Some(agent), Accept::UserOrAgent) => Ok(Caller::Agent {
                agent: agent.id,
                user: agent.user,
            }),
            (Some(_), Accept::UserOnly) => Err(ApiFailure::unauthorized(
                "agent tokens are accepted only by /api/mcp and the REST subset",
            )),
            (None, _) => Err(ApiFailure::unauthorized("invalid token: unknown token")),
        };
    }
    let (user, _) = authenticate_user(state, &token).await?;
    Ok(Caller::User { user })
}

/// The `Authorization: Bearer` token.
pub(crate) fn bearer_token(headers: &HeaderMap) -> Result<String, ApiFailure> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    Ok(auth::bearer(value)?.to_owned())
}

/// An OIDC access token → the upserted user and the token's identity.
pub(crate) async fn authenticate_user(
    state: &AppState,
    token: &str,
) -> Result<(UserId, Identity), ApiFailure> {
    let identity = state.verifier.verify(token).await.inspect_err(|e| {
        tracing::info!(error = %e, "rejected bearer token");
    })?;
    let who = identity.clone();
    let user = state
        .blocking(move |inner| {
            match inner
                .store()
                .upsert_user(&who.sub, &who.username, &who.email, who.email_verified)
            {
                // An imported account whose email isn't verified yet.
                Err(StoreError::Conflict(message)) => Err(ApiFailure::forbidden(message)),
                other => Ok(other?),
            }
        })
        .await?;
    Ok((user.id, identity))
}

/// The caller's spaces with their names and members (for MCP/REST tools
/// that span spaces), without reading their data.
pub async fn spaces_of(
    state: &AppState,
    caller: &Caller,
) -> Result<Vec<iwilldo_domain::SpaceInfo>, ApiFailure> {
    let user = caller.user();
    state
        .blocking(move |inner| {
            let spaces = inner.store().spaces_of(user)?;
            Ok(spaces)
        })
        .await
}

/// A space's current data for a read (403 if the caller isn't a member;
/// runs due recurring generation first, at most once a minute per space,
/// in `IWILLDO_TZ`), with its server-owned parts filled in.
pub async fn read_space(
    state: &AppState,
    caller: &Caller,
    space: SpaceId,
) -> Result<SpaceRead, ApiFailure> {
    let user = caller.user();
    let outcome = state
        .blocking(move |inner| Ok(space::read(inner, user, space)))
        .await?;
    if let Some(seq) = outcome.seq {
        state.notify(space, seq);
    }
    outcome.result
}

/// The server's notion of now for a space operation: (Unix ms, local date
/// in `IWILLDO_TZ`).
pub fn now(state: &AppState) -> (i64, LocalDate) {
    state.inner.now()
}

/// Runs a domain operation against the space's current data and, if it
/// succeeds, stamps its writes with the server's clock and node, applies
/// them (merge + log), and notifies SSE listeners: all or nothing. The
/// `Ctx` it passes has the caller as actor (`Creator { user, agent }`).
///
/// Before the operation, the space gets the same upkeep as [`read_space`].
/// The writes are stamped with one HLC tick newer than every register the
/// space holds, so a server-side edit always wins over what it read.
/// Invalid writes (`Change::validate`, e.g. a title over 1 KiB) fail with
/// 400 and nothing is applied.
pub async fn write_space<T: Send + 'static>(
    state: &AppState,
    caller: &Caller,
    space: SpaceId,
    op: impl FnOnce(
        &SpaceData,
        &mut iwilldo_domain::ops::Ctx,
    ) -> iwilldo_domain::DomainResult<(T, Vec<Write>)>
    + Send
    + 'static,
) -> Result<T, ApiFailure> {
    let caller = caller.clone();
    let outcome = state
        .blocking(move |inner| Ok(space::write(inner, &caller, space, op)))
        .await?;
    // The upkeep commits before the operation runs: announce it even when
    // the operation then fails.
    if let Some(seq) = outcome.seq {
        state.notify(space, seq);
    }
    outcome.result
}

/// The whole HTTP surface: B2's routes plus `mcp::router` at `/api/mcp` and
/// `rest::router` under `/api/v1`.
pub fn router(state: SharedState) -> Router {
    let limit = state.config.max_body_bytes;
    http::routes(state.clone())
        .nest("/api/mcp", mcp::router(state.clone()))
        .nest("/api/v1", rest::router(state.clone()))
        .layer(DefaultBodyLimit::max(limit))
        .layer(axum::middleware::from_fn_with_state(
            state,
            limits::middleware,
        ))
}

/// B2's routes alone: health, sync, events and the management API, without
/// MCP and the REST subset.
pub fn api_router(state: SharedState) -> Router {
    let limit = state.config.max_body_bytes;
    http::routes(state.clone())
        .layer(DefaultBodyLimit::max(limit))
        .layer(axum::middleware::from_fn_with_state(
            state,
            limits::middleware,
        ))
}

// ─────────────────────────────── running ───────────────────────────────

/// Resolves once the server is shutting down (or its state is gone).
pub(crate) async fn stopped(rx: &mut watch::Receiver<bool>) {
    // The guard `wait_for` returns isn't `Send`: drop it here.
    let _ = rx.wait_for(|s| *s).await.map(|_| ());
}

/// How [`start_with`] runs the server.
pub struct ServerOptions {
    pub clock: Clock,
    /// The HTTP surface over the state: [`router`], or [`api_router`].
    pub router: fn(SharedState) -> Router,
}

impl Default for ServerOptions {
    fn default() -> Self {
        ServerOptions {
            clock: Clock::system(),
            router,
        }
    }
}

/// A server running in the background until [`Running::stop`] or drop.
pub struct Running {
    pub addr: SocketAddr,
    pub state: SharedState,
    server: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
    jobs: Option<tokio::task::JoinHandle<()>>,
}

impl Running {
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Stops accepting connections, ends the event streams, waits for
    /// in-flight requests and the jobs, then marks the database as cleanly
    /// closed ([`ServerStore::end_serving`]). Without that (a crash, or a
    /// drop), the next start rotates the server id.
    pub async fn stop(&mut self) -> Result<(), BoxError> {
        self.state.shutdown.send_replace(true);
        if let Some(jobs) = self.jobs.take() {
            jobs.await?;
        }
        let Some(server) = self.server.take() else {
            return Ok(());
        };
        server.await??;
        let state = self.state.clone();
        tokio::task::spawn_blocking(move || state.store().end_serving()).await??;
        Ok(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.state.shutdown.send_replace(true);
    }
}

/// Creates the data directory owner-only (0700) if it is missing, and warns
/// when an existing one lets other users in: it holds every user's data
/// (review S1 #6). The database files are 0600 either way
/// ([`ServerStore::open`]).
pub fn prepare_data_dir(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let mode = std::fs::metadata(dir)?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            tracing::warn!(
                dir = %dir.display(),
                mode = format!("{mode:o}"),
                "the data directory is open to other users; chmod 700 it"
            );
        }
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)?;
    Ok(())
}

/// Opens `<data dir>/iwilldo.db` (creating the directory), binds
/// `config.listen` and serves.
pub async fn start(config: Config) -> Result<Running, BoxError> {
    prepare_data_dir(&config.data_dir)?;
    let store = ServerStore::open(&config.db_path())?;
    start_with(config, store, ServerOptions::default()).await
}

/// Like [`start`], over an already open store.
///
/// Marks the database as served ([`ServerStore::begin_serving`]); if the
/// previous process did not stop cleanly, or the file is a restored copy of
/// a running database, that gives it a new server id, so devices re-send
/// what it may lack (Idid ADR 0004 Amendment 1).
pub async fn start_with(
    config: Config,
    mut store: ServerStore,
    options: ServerOptions,
) -> Result<Running, BoxError> {
    let rotated = store.begin_serving()?;
    let server_id = store.server_id()?;
    let dataset_id = store.dataset_id()?;
    if rotated {
        tracing::warn!(
            %server_id,
            "database was not shut down cleanly or is a restored copy: new server id, \
             devices will re-send their data"
        );
    } else {
        tracing::info!(%server_id, %dataset_id, "database opened");
    }
    let listener = tokio::net::TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    let state = Arc::new(AppState::new(config, store, options.clock)?);
    let app = (options.router)(state.clone());
    let stop = state.shutdown.subscribe();
    let limits = state.config.limits.clone();
    let server = tokio::spawn(async move { serve::run(listener, app, &limits, stop).await });
    let jobs = tokio::spawn(jobs::run(state.clone()));
    Ok(Running {
        addr,
        state,
        server: Some(server),
        jobs: Some(jobs),
    })
}

/// Serves until SIGINT/SIGTERM.
pub async fn run(config: Config) -> Result<(), BoxError> {
    let mut running = start(config).await?;
    tracing::info!(addr = %running.addr, "iwilldo-server listening");
    shutdown_signal().await;
    tracing::info!("shutting down");
    running.stop().await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
}

/// `GET /api/health` on the server listening at `listen` (a wildcard
/// address means loopback). For the container healthcheck: the image has no
/// curl.
pub fn healthcheck(listen: SocketAddr) -> Result<(), String> {
    use std::io::{Read, Write};
    let mut target = listen;
    if target.ip().is_unspecified() {
        target.set_ip(match target {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    let timeout = Duration::from_secs(5);
    let mut conn = std::net::TcpStream::connect_timeout(&target, timeout)
        .map_err(|e| format!("connect {target}: {e}"))?;
    conn.set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    conn.set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    conn.write_all(
        format!("GET /api/health HTTP/1.1\r\nHost: {target}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .map_err(|e| format!("send: {e}"))?;
    let mut buf = Vec::new();
    conn.take(4096)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read: {e}"))?;
    let response = String::from_utf8_lossy(&buf);
    let status = response.lines().next().unwrap_or_default();
    if status.split_whitespace().nth(1) == Some("200") {
        Ok(())
    } else {
        Err(format!("unhealthy: {status:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_follows_the_zone() {
        // 2026-03-01 10:30 UTC is still 28 February west of UTC-10:30 and
        // already 2 March east of UTC+13:30.
        let ms = 1_772_361_000_000;
        let day = |tz: &str| local_date(ms, tz.parse().unwrap());
        assert_eq!(day("UTC"), LocalDate::from_ymd(2026, 3, 1).unwrap());
        assert_eq!(
            day("Pacific/Pago_Pago"),
            LocalDate::from_ymd(2026, 2, 28).unwrap()
        );
        assert_eq!(
            day("Pacific/Kiritimati"),
            LocalDate::from_ymd(2026, 3, 2).unwrap()
        );
    }

    #[test]
    fn dst_transition_day() {
        // Jerusalem springs forward on Friday 2026-03-27 at 02:00.
        let tz: Tz = "Asia/Jerusalem".parse().unwrap();
        let before = 1_774_562_399_000; // 2026-03-26T21:59:59Z = 23:59:59 IST
        assert_eq!(
            local_date(before, tz),
            LocalDate::from_ymd(2026, 3, 26).unwrap()
        );
        assert_eq!(
            local_date(before + 1000, tz),
            LocalDate::from_ymd(2026, 3, 27).unwrap()
        );
    }

    #[test]
    fn the_node_is_stable_per_server_id_and_never_zero() {
        assert_eq!(server_node("a"), server_node("a"));
        assert_ne!(server_node("a"), server_node("b"));
        assert_ne!(server_node(""), 0);
    }

    #[test]
    fn manual_clock_moves() {
        let c = ManualClock::new(1000);
        let clock = c.clock();
        c.advance(Duration::from_secs(2));
        assert_eq!(clock.now_ms(), 3000);
        c.set(5);
        assert_eq!(clock.now_ms(), 5);
    }
}
