//! Offline-first replication (PLAN §3, ADR 0002 §Registers and §Sync).
//!
//! Every replica (device or server) holds one [`SpaceReplica`] per space:
//! one LWW register per `(id, FieldKey)`, each stamped with an [`Hlc`].
//! Replicas exchange [`Change`]s (a domain `Write` plus its stamp); applying
//! the same set of changes in any order, any number of times, yields the
//! same state.
//!
//! Invariant callers keep: a node never stamps two different values for the
//! same register with the same `Hlc` (one [`HlcClock::tick`] per local batch,
//! at most one change per register per batch). The only shared stamps are
//! [`Hlc::generated`] ones, whose values are deterministic; equal stamps are
//! broken by the value anyway ([`wins`]).

pub mod api;
mod hlc;
mod replica;
mod validate;

pub use hlc::{Hlc, HlcClock};
pub use replica::{Applied, Register, SpaceReplica, canonical_value, deleted_key, wins};
pub use validate::{
    COLOR_PRESETS, InvalidChange, MAX_CLOCK_DRIFT_MS, MAX_TEXT_LEN, MAX_TITLE_LEN, is_valid_color,
    max_timestamp_ms, min_timestamp_ms,
};

use iwilldo_domain::{AgentProfile, Field, FieldKey, Id, MemberProfile, SpaceId, SpaceInfo, Write};
use serde::{Deserialize, Serialize};

/// One replicated write: a field of an entity, its value, and its stamp.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Change {
    pub id: Id,
    pub field: Field,
    pub hlc: Hlc,
}

impl Change {
    pub fn stamp(write: Write, hlc: Hlc) -> Change {
        Change {
            id: write.id,
            field: write.field,
            hlc,
        }
    }

    /// The register this change writes.
    pub fn key(&self) -> (Id, FieldKey) {
        (self.id, self.field.key())
    }

    pub fn write(&self) -> Write {
        Write {
            id: self.id,
            field: self.field.clone(),
        }
    }
}

/// Wire version of `/api/v1/sync`.
pub const API_VERSION: u32 = 1;

/// `POST /api/v1/sync`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRequest {
    pub api_version: u32,
    pub node: u64,
    /// The server database the device's cursors belong to ("" before the
    /// first response).
    #[serde(default)]
    pub server_id: String,
    /// The dataset the device's replica belongs to ("" before the first
    /// response).
    #[serde(default)]
    pub dataset_id: String,
    pub spaces: Vec<SpaceSyncRequest>,
}

/// One space the device knows: its cursor and unacknowledged local writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceSyncRequest {
    pub space: SpaceId,
    pub cursor: u64,
    pub changes: Vec<Change>,
}

/// The answer: every change after each cursor, for every space the caller
/// is a member of (unknown spaces from 0), plus the server-owned data.
/// Receiving it means every change in the request is durable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResponse {
    pub server_id: String,
    pub dataset_id: String,
    pub spaces: Vec<SpaceSyncResponse>,
    /// The caller's spaces (name, members and roles).
    pub memberships: Vec<SpaceInfo>,
    /// Profiles of every user sharing a space with the caller, former
    /// members of those spaces included.
    pub profiles: Vec<MemberProfile>,
    /// Agents of those users (for "created by" attribution).
    pub agents: Vec<AgentProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceSyncResponse {
    pub space: SpaceId,
    /// The space's log position after this response (0 when forbidden).
    pub cursor: u64,
    pub changes: Vec<Change>,
    /// The caller asked for a space it isn't a member of: it must drop that
    /// space's replica and outbox. Nothing of the request's changes for it
    /// was applied.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forbidden: bool,
}

/// The SSE hint on `GET /api/v1/events`: a space changed; sync now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventHint {
    pub space: SpaceId,
    pub seq: u64,
}

/// Whether a response from server database `seen` comes from a different
/// database than the one the device's cursors belong to (`stored`): the
/// device resets its cursors to 0 and re-queues its whole state (Idid ADR
/// 0004 Amendment 1). Never true before the device has stored an id.
pub fn server_changed(stored: &str, seen: &str) -> bool {
    !stored.is_empty() && !seen.is_empty() && stored != seen
}

/// Whether the server's data was replaced (`import-wbd`, `reset-dataset`):
/// the device exports its unsynced outbox, discards its replica and pulls
/// from 0 without re-sending (ADR 0002).
pub fn dataset_changed(stored: &str, seen: &str) -> bool {
    !stored.is_empty() && !seen.is_empty() && stored != seen
}
