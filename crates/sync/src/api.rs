//! Management API wire types (ADR 0003 §Server API), shared by the core
//! (which calls them through `Http`) and the server. All routes take the
//! user's OIDC bearer; agent tokens are refused here (PLAN §4: agent tokens
//! are accepted only by `/api/mcp` and the REST subset). Errors are
//! `{"code": "...", "message": "..."}` with 400/401/403/404/409.
//!
//! | Method, path | Body | Answer |
//! |---|---|---|
//! | `GET /api/v1/me` | — | [`Me`] |
//! | `PUT /api/v1/me/profile` | [`ProfileBody`] | [`Me`] |
//! | `POST /api/v1/spaces` | [`SpaceNameBody`] | `SpaceInfo` (201) |
//! | `PATCH /api/v1/spaces/{space}` | [`SpaceNameBody`] | `SpaceInfo` (owner) |
//! | `DELETE /api/v1/spaces/{space}` | — | 204 (owner) |
//! | `GET /api/v1/spaces/{space}/invites` | — | `[Invite]` |
//! | `POST /api/v1/spaces/{space}/invites` | [`InviteBody`] | [`Invite`] (201, owner) |
//! | `DELETE /api/v1/spaces/{space}/invites/{username}` | — | 204 (owner) |
//! | `DELETE /api/v1/spaces/{space}/members/{user}` | — | 204 (owner; not the owner) |
//! | `GET /api/v1/agents` | — | `[Agent]` (the caller's) |
//! | `POST /api/v1/agents` | [`AgentBody`] | [`NewAgent`] (201; the token is shown once) |
//! | `DELETE /api/v1/agents/{agent}` | — | 204 |
//! | `GET /api/v1/events` | — | SSE: `data: EventHint` per changed space (the caller's spaces) |
//! | `POST /api/v1/sync` | `SyncRequest` | `SyncResponse` |
//! | `GET /api/health` | — | `{"ok":true}` (unauthenticated, like the fork) |

use iwilldo_domain::{AgentId, MemberProfile, SpaceId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub profile: MemberProfile,
    pub username: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileBody {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceNameBody {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteBody {
    /// An Authentik username; bound at that user's next request.
    pub username: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub space: SpaceId,
    pub username: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBody {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub id: AgentId,
    pub name: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgent {
    pub agent: Agent,
    /// The bearer token; the server stores only its SHA-256.
    pub token: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

/// The `code` of a sync 400 whose changes are stamped more than
/// `MAX_CLOCK_DRIFT_MS` ahead of the server's clock (review M1 #2).
pub const CLOCK_DRIFT: &str = "clock_drift";

/// The body of that 400: the server's time, so the device can re-stamp its
/// unsynced changes from it (`DeviceStore::restamp`) and send them again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockDrift {
    /// [`CLOCK_DRIFT`].
    pub code: String,
    pub message: String,
    /// Unix ms.
    pub server_time: i64,
}
