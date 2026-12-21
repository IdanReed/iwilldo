//! `iwilldo-server` (ADR 0003 §Server). Two M2 tracks share this crate:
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

pub mod mcp;
pub mod rest;

use std::sync::Arc;

use axum::Router;
use axum::http::HeaderMap;
use iwilldo_domain::{AgentId, SpaceData, SpaceId, UserId, Write};

/// What the server needs at run time (B2 designs its fields: the store,
/// the JWKS verifier, settings such as `IWILLDO_TZ`, the SSE broadcaster,
/// the generation throttle, the server's HLC clock and node id).
pub struct AppState {
    _private: (),
}

pub type SharedState = Arc<AppState>;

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
/// JSON-RPC error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiFailure {
    pub status: u16,
    pub code: String,
    pub message: String,
}

/// Authenticates a request (401 without valid credentials of an accepted
/// kind; 503 when the issuer's JWKS can't be fetched).
pub async fn authenticate(
    state: &AppState,
    headers: &HeaderMap,
    accept: Accept,
) -> Result<Caller, ApiFailure> {
    let _ = (state, headers, accept);
    todo!("M2 B2")
}

/// The caller's spaces (for MCP/REST tools that span spaces).
pub async fn spaces_of(state: &AppState, caller: &Caller) -> Result<Vec<SpaceId>, ApiFailure> {
    let _ = (state, caller);
    todo!("M2 B2")
}

/// A space's current data for a read (403 if the caller isn't a member;
/// runs due recurring generation first, at most once a minute per space,
/// in `IWILLDO_TZ`), with its server-owned parts filled in.
pub async fn read_space(
    state: &AppState,
    caller: &Caller,
    space: SpaceId,
) -> Result<SpaceData, ApiFailure> {
    let _ = (state, caller, space);
    todo!("M2 B2")
}

/// The server's notion of now for a space operation: (Unix ms, local date
/// in `IWILLDO_TZ`).
pub fn now(state: &AppState) -> (i64, iwilldo_domain::LocalDate) {
    let _ = state;
    todo!("M2 B2")
}

/// Runs a domain operation against the space's current data and, if it
/// succeeds, stamps its writes with the server's clock and node, applies
/// them (merge + log), and notifies SSE listeners: all or nothing. The
/// `Ctx` it passes has the caller as actor (`Creator { user, agent }`).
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
    let _ = (state, caller, space, op);
    todo!("M2 B2")
}

/// The whole HTTP surface: B2's routes plus `mcp::router` at `/api/mcp` and
/// `rest::router` under `/api/v1`.
pub fn router(state: SharedState) -> Router {
    let _ = state;
    todo!("M2 B2")
}
