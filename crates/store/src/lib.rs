//! SQLite storage (ADR 0002 §Store signatures). One schema per side, both on
//! rusqlite (bundled), WAL, `busy_timeout`, migrations by `user_version`.
//!
//! - [`DeviceStore`]: one per app install or desktop profile. The desktop
//!   replica is shared by every process of a profile (TUI, GUI, `iwilldo
//!   add`), so every write bumps `local_seq` and other processes tail
//!   [`DeviceStore::changes_since`].
//! - [`ServerStore`]: the server's database: users, spaces, members,
//!   invites, profiles, agents and token hashes, per-space change logs, the
//!   server and dataset ids.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use iwilldo_domain::{AgentId, AgentProfile, MemberProfile, Role, SpaceId, SpaceInfo, UserId};
use iwilldo_sync::{Change, Hlc, InvalidChange, SpaceReplica, SyncRequest, SyncResponse};

#[derive(Debug)]
pub enum StoreError {
    Sqlite(String),
    /// The database's schema is newer than this build.
    TooNew(i64),
    NotFound(String),
    Conflict(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Sqlite(m) => write!(f, "sqlite: {m}"),
            StoreError::TooNew(v) => write!(f, "database schema {v} is newer than this build"),
            StoreError::NotFound(m) => write!(f, "{m} not found"),
            StoreError::Conflict(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for StoreError {}

pub type StoreResult<T> = Result<T, StoreError>;

// ─────────────────────────────── device ───────────────────────────────

/// One space as a device holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSpace {
    pub cursor: u64,
    pub replica: SpaceReplica,
}

/// Everything a core needs at start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceSnapshot {
    /// Random per install, created with the database.
    pub node: u64,
    pub last_hlc: Hlc,
    pub server_id: String,
    pub dataset_id: String,
    pub spaces: BTreeMap<SpaceId, DeviceSpace>,
    /// The last response's server-owned data.
    pub memberships: Vec<SpaceInfo>,
    pub profiles: Vec<MemberProfile>,
    pub agents: Vec<AgentProfile>,
    pub outbox_len: usize,
    pub local_seq: u64,
    pub prefs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEntry {
    pub id: i64,
    pub space: SpaceId,
    pub change: Change,
}

/// What `apply_response` did besides merging.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponseOutcome {
    /// New server id: cursors reset to 0 and the full state re-queued.
    pub server_changed: bool,
    /// New dataset id: the replica and outbox were replaced by the response.
    pub dataset_changed: bool,
    pub requeued: usize,
    /// Where the discarded unsynced outbox was exported, and how many changes.
    pub exported: Option<(PathBuf, usize)>,
    /// Spaces the server called forbidden: dropped with their outbox.
    pub dropped: Vec<SpaceId>,
}

/// What other processes wrote since a `local_seq`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalFeed {
    pub local_seq: u64,
    pub changes: Vec<(SpaceId, Change)>,
    /// The replica was reset, replaced or had spaces dropped: reload fully.
    pub reload: bool,
}

pub struct DeviceStore {
    _private: (),
}

impl DeviceStore {
    pub fn open(path: &Path) -> StoreResult<DeviceStore> {
        let _ = path;
        todo!("A-sync")
    }

    pub fn open_in_memory() -> StoreResult<DeviceStore> {
        todo!("A-sync")
    }

    pub fn load(&self) -> StoreResult<DeviceSnapshot> {
        todo!("A-sync")
    }

    /// Merges local changes into `space`, queues them in the outbox and
    /// stores `last_hlc`, in one transaction. Returns the new `local_seq`.
    pub fn apply_local(
        &mut self,
        space: SpaceId,
        changes: &[Change],
        last_hlc: Hlc,
    ) -> StoreResult<u64> {
        let _ = (space, changes, last_hlc);
        todo!("A-sync")
    }

    /// The oldest unacknowledged changes, at most `limit`.
    pub fn outbox(&self, limit: usize) -> StoreResult<Vec<OutboxEntry>> {
        let _ = limit;
        todo!("A-sync")
    }

    /// Acknowledges outbox entries up to and including `up_to`.
    pub fn ack(&mut self, up_to: i64) -> StoreResult<()> {
        let _ = up_to;
        todo!("A-sync")
    }

    /// Applies a sync response in one transaction: the dataset check first
    /// (on a new dataset id: export the outbox to a file in `export_dir`,
    /// clear replica, outbox and cursors, then apply the response as a pull
    /// from 0); then the server id check (on a new server id: cursors to 0
    /// and the full state re-queued); then merge, cursors, server-owned
    /// data, forbidden spaces dropped, `last_hlc`, `local_seq`.
    pub fn apply_response(
        &mut self,
        response: &SyncResponse,
        last_hlc: Hlc,
        export_dir: &Path,
    ) -> StoreResult<ResponseOutcome> {
        let _ = (response, last_hlc, export_dir);
        todo!("A-sync")
    }

    /// Changes written after `local_seq` by any process (local edits and
    /// applied responses), in write order.
    pub fn changes_since(&self, local_seq: u64) -> StoreResult<LocalFeed> {
        let _ = local_seq;
        todo!("A-sync")
    }

    pub fn local_seq(&self) -> StoreResult<u64> {
        todo!("A-sync")
    }

    pub fn set_pref(&mut self, key: &str, value: &str) -> StoreResult<()> {
        let _ = (key, value);
        todo!("A-sync")
    }

    /// Sign-out: forgets every space, the outbox, cursors and ids; keeps the
    /// node id and the preferences.
    pub fn reset(&mut self) -> StoreResult<()> {
        todo!("A-sync")
    }
}

// ─────────────────────────────── server ───────────────────────────────

/// SHA-256 of an agent token (tokens are never stored).
pub type TokenHash = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub id: UserId,
    /// The OIDC subject (`None` for an imported user who hasn't signed in).
    pub sub: Option<String>,
    /// Authentik's `preferred_username` (invites bind by it).
    pub username: String,
    pub email: String,
    /// Shown to other members; defaults to the email's local part.
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRecord {
    pub id: AgentId,
    pub user: UserId,
    pub name: String,
    pub created_at: i64,
    /// Revoked agents keep their row so what they created stays named.
    pub revoked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteRecord {
    pub space: SpaceId,
    pub username: String,
    pub invited_by: UserId,
    pub created_at: i64,
}

#[derive(Debug)]
pub enum SyncError {
    /// 400: nothing applied.
    Invalid(InvalidChange),
    /// 400: unknown `api_version`.
    ApiVersion(u32),
    Store(StoreError),
}

impl From<StoreError> for SyncError {
    fn from(e: StoreError) -> Self {
        SyncError::Store(e)
    }
}

/// What `import-wbd` writes (from `iwilldo-migrate`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportData {
    pub users: Vec<UserRecord>,
    /// Each space with its members and every register (one import stamp).
    pub spaces: Vec<(SpaceInfo, Vec<Change>)>,
    pub agents: Vec<(AgentRecord, Vec<TokenHash>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub dataset_id: String,
    pub users: usize,
    pub spaces: usize,
    pub agents: usize,
    pub changes: usize,
}

pub struct ServerStore {
    _private: (),
}

impl ServerStore {
    pub fn open(path: &Path) -> StoreResult<ServerStore> {
        let _ = path;
        todo!("A-sync")
    }

    pub fn open_in_memory() -> StoreResult<ServerStore> {
        todo!("A-sync")
    }

    // ── identity (Idid ADR 0004 Amendment 1, ADR 0002) ──

    /// Marks the database as served; a database already marked (a crash, or
    /// an online backup restored) gets a new server id first. Returns
    /// whether it rotated.
    pub fn begin_serving(&mut self) -> StoreResult<bool> {
        todo!("A-sync")
    }

    pub fn end_serving(&mut self) -> StoreResult<()> {
        todo!("A-sync")
    }

    pub fn server_id(&self) -> StoreResult<String> {
        todo!("A-sync")
    }

    pub fn dataset_id(&self) -> StoreResult<String> {
        todo!("A-sync")
    }

    pub fn rotate_server_id(&mut self) -> StoreResult<String> {
        todo!("A-sync")
    }

    /// Empties every space's data and starts a new dataset id (users,
    /// spaces, members and agents stay).
    pub fn reset_dataset(&mut self) -> StoreResult<String> {
        todo!("A-sync")
    }

    // ── users and profiles ──

    /// On every authenticated request: creates the user on first sign-in
    /// (or binds an imported user by email), updates username/email, and
    /// binds pending invites for the username.
    pub fn upsert_user(
        &mut self,
        sub: &str,
        username: &str,
        email: &str,
    ) -> StoreResult<UserRecord> {
        let _ = (sub, username, email);
        todo!("A-sync")
    }

    pub fn user(&self, id: UserId) -> StoreResult<Option<UserRecord>> {
        let _ = id;
        todo!("A-sync")
    }

    pub fn set_profile(
        &mut self,
        user: UserId,
        name: &str,
        color: Option<&str>,
    ) -> StoreResult<()> {
        let _ = (user, name, color);
        todo!("A-sync")
    }

    // ── spaces, members, invites ──

    /// A new space owned by `owner` (the caller then writes `ensure_inbox`
    /// through `apply_server_changes`).
    pub fn create_space(&mut self, owner: UserId, name: &str) -> StoreResult<SpaceInfo> {
        let _ = (owner, name);
        todo!("A-sync")
    }

    pub fn rename_space(&mut self, space: SpaceId, name: &str) -> StoreResult<()> {
        let _ = (space, name);
        todo!("A-sync")
    }

    pub fn delete_space(&mut self, space: SpaceId) -> StoreResult<()> {
        let _ = space;
        todo!("A-sync")
    }

    pub fn spaces_of(&self, user: UserId) -> StoreResult<Vec<SpaceInfo>> {
        let _ = user;
        todo!("A-sync")
    }

    pub fn role(&self, space: SpaceId, user: UserId) -> StoreResult<Option<Role>> {
        let _ = (space, user);
        todo!("A-sync")
    }

    /// An invite by Authentik username; bound at that user's next request.
    pub fn invite(
        &mut self,
        space: SpaceId,
        username: &str,
        by: UserId,
        now_ms: i64,
    ) -> StoreResult<InviteRecord> {
        let _ = (space, username, by, now_ms);
        todo!("A-sync")
    }

    pub fn invites(&self, space: SpaceId) -> StoreResult<Vec<InviteRecord>> {
        let _ = space;
        todo!("A-sync")
    }

    pub fn cancel_invite(&mut self, space: SpaceId, username: &str) -> StoreResult<()> {
        let _ = (space, username);
        todo!("A-sync")
    }

    /// The owner can't be removed.
    pub fn remove_member(&mut self, space: SpaceId, user: UserId) -> StoreResult<()> {
        let _ = (space, user);
        todo!("A-sync")
    }

    /// Profiles of everyone sharing a space with `user` (former members of
    /// those spaces included).
    pub fn profiles_for(&self, user: UserId) -> StoreResult<Vec<MemberProfile>> {
        let _ = user;
        todo!("A-sync")
    }

    // ── agents ──

    pub fn create_agent(
        &mut self,
        user: UserId,
        name: &str,
        token: TokenHash,
        now_ms: i64,
    ) -> StoreResult<AgentRecord> {
        let _ = (user, name, token, now_ms);
        todo!("A-sync")
    }

    pub fn agents_of(&self, user: UserId) -> StoreResult<Vec<AgentRecord>> {
        let _ = user;
        todo!("A-sync")
    }

    /// A live (not revoked) agent holding this token.
    pub fn agent_by_token(&self, token: &TokenHash) -> StoreResult<Option<AgentRecord>> {
        let _ = token;
        todo!("A-sync")
    }

    /// Revokes the agent and all its tokens.
    pub fn revoke_agent(&mut self, agent: AgentId) -> StoreResult<()> {
        let _ = agent;
        todo!("A-sync")
    }

    /// Agents of everyone sharing a space with `user`.
    pub fn agent_profiles_for(&self, user: UserId) -> StoreResult<Vec<AgentProfile>> {
        let _ = user;
        todo!("A-sync")
    }

    // ── data ──

    /// `/api/v1/sync` for `user` (ADR 0002 §Sync): validates everything
    /// first, then per space in one transaction merges, appends winners to
    /// the log, and answers with the changes after each cursor.
    pub fn sync(
        &mut self,
        user: UserId,
        request: &SyncRequest,
        now_ms: i64,
    ) -> Result<SyncResponse, SyncError> {
        let _ = (user, request, now_ms);
        todo!("A-sync")
    }

    /// Server-side writes (MCP, REST, generation, purge), already stamped
    /// with the server's node; merged and logged like a device push.
    /// Returns the space's new `seq`.
    pub fn apply_server_changes(&mut self, space: SpaceId, changes: &[Change]) -> StoreResult<u64> {
        let _ = (space, changes);
        todo!("A-sync")
    }

    pub fn space_replica(&self, space: SpaceId) -> StoreResult<SpaceReplica> {
        let _ = space;
        todo!("A-sync")
    }

    /// The log after `cursor`: (new cursor, newest winning change per
    /// register).
    pub fn log_since(&self, space: SpaceId, cursor: u64) -> StoreResult<(u64, Vec<Change>)> {
        let _ = (space, cursor);
        todo!("A-sync")
    }

    /// Replaces everything with an import, under a new dataset id.
    pub fn import_dataset(&mut self, data: &ImportData) -> StoreResult<ImportReport> {
        let _ = data;
        todo!("A-sync")
    }
}
