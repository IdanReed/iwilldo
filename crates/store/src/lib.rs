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
use rusqlite::{Connection, TransactionBehavior, params};

mod device;
mod registers;
mod schema;
mod server;

pub use device::ExportedChange;

/// Latest device schema version (`PRAGMA user_version`).
pub const DEVICE_SCHEMA_VERSION: i64 = schema::latest_version(schema::Kind::Device);
/// Latest server schema version (`PRAGMA user_version`).
pub const SERVER_SCHEMA_VERSION: i64 = schema::latest_version(schema::Kind::Server);

#[derive(Debug)]
pub enum StoreError {
    Sqlite(String),
    /// A change fails validation or conflicts with an id's kind: nothing was
    /// written (an invalid change must never reach an outbox or a log).
    Invalid(InvalidChange),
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
            StoreError::Invalid(e) => write!(f, "{e}"),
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
    /// Outbox entries (registers).
    pub outbox_len: usize,
    /// Entities the outbox holds changes for (the pending count users see).
    pub outbox_items: usize,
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
    /// Entities the outbox holds changes for now, written by any process
    /// (F2: the pending count is right with several processes).
    pub outbox_items: usize,
}

pub struct DeviceStore {
    conn: Connection,
}

impl DeviceStore {
    pub fn open(path: &Path) -> StoreResult<DeviceStore> {
        DeviceStore::init(Connection::open(path)?, true)
    }

    pub fn open_in_memory() -> StoreResult<DeviceStore> {
        DeviceStore::init(Connection::open_in_memory()?, false)
    }

    pub fn load(&self) -> StoreResult<DeviceSnapshot> {
        let tx = self.conn.unchecked_transaction()?;
        let m = device::meta(&tx)?;
        let spaces = device::load_spaces(&tx)?;
        let newest = spaces
            .values()
            .map(|s| s.replica.max_hlc())
            .max()
            .unwrap_or(Hlc::ZERO);
        // Never behind a stored stamp, so a restored clock never re-issues
        // one (another process may have written newer stamps).
        let (wall_ms, counter) = device::later_clock(m.last_hlc, newest);
        let owned = device::server_owned(&tx)?;
        let snapshot = DeviceSnapshot {
            node: m.node,
            last_hlc: Hlc {
                wall_ms,
                counter,
                node: m.node,
            },
            server_id: m.server_id,
            dataset_id: m.dataset_id,
            spaces,
            memberships: owned.memberships,
            profiles: owned.profiles,
            agents: owned.agents,
            outbox_len: device::outbox_len(&tx)?,
            outbox_items: device::outbox_items(&tx)?,
            local_seq: m.local_seq as u64,
            prefs: device::prefs(&tx)?,
        };
        tx.commit()?;
        Ok(snapshot)
    }

    /// Merges local changes into `space`, queues them in the outbox and
    /// stores `last_hlc`, in one transaction. Returns the new `local_seq`.
    ///
    /// All or nothing: a change that fails `validate_shape`, gives an id a
    /// second kind (against the stored kinds or the batch itself) or
    /// tombstones the inbox or its section is [`StoreError::Invalid`] and
    /// nothing is written. A write to a
    /// tombstoned id is not an error: it loses to the tombstone, as in
    /// `SpaceReplica::apply`, and is neither stored nor queued.
    pub fn apply_local(
        &mut self,
        space: SpaceId,
        changes: &[Change],
        last_hlc: Hlc,
    ) -> StoreResult<u64> {
        for change in changes {
            change.validate_shape().map_err(StoreError::Invalid)?;
            registers::check_inbox(space, change).map_err(StoreError::Invalid)?;
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        registers::check_kinds(&tx, changes.iter().map(|c| (space, c)))?;
        let mut seq = device::meta(&tx)?.local_seq;
        device::merge_local(&tx, space, changes, &mut seq)?;
        device::set_local_seq(&tx, seq)?;
        device::store_last_hlc(&tx, last_hlc)?;
        tx.commit()?;
        Ok(seq as u64)
    }

    /// The oldest unacknowledged changes, at most `limit`.
    pub fn outbox(&self, limit: usize) -> StoreResult<Vec<OutboxEntry>> {
        device::outbox(&self.conn, limit)
    }

    /// Acknowledges outbox entries up to and including `up_to`.
    pub fn ack(&mut self, up_to: i64) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM outbox WHERE id <= ?1", params![up_to])?;
        Ok(())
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
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let m = device::meta(&tx)?;
        let mut seq = m.local_seq;
        let mut out = ResponseOutcome::default();
        if iwilldo_sync::dataset_changed(&m.dataset_id, &response.dataset_id) {
            // Written and synced to disk before anything is discarded; if the
            // transaction then fails, the file is a harmless duplicate.
            out.exported = device::export_outbox(&tx, export_dir, &m.dataset_id)?;
            device::clear_replica(&tx)?;
            device::mark_reload(&tx, &mut seq)?;
            out.dataset_changed = true;
        }
        let server_changed =
            !out.dataset_changed && iwilldo_sync::server_changed(&m.server_id, &response.server_id);
        for s in &response.spaces {
            if s.forbidden {
                device::drop_space(&tx, s.space)?;
                out.dropped.push(s.space);
                continue;
            }
            device::ensure_space(&tx, s.space)?;
            for change in &s.changes {
                // Devices drop remote changes that fail validation.
                if change.validate_shape().is_ok() {
                    registers::merge(&tx, s.space, change, &mut seq)?;
                }
            }
            device::set_cursor(&tx, s.space, if server_changed { 0 } else { s.cursor })?;
        }
        if !out.dropped.is_empty() {
            device::mark_reload(&tx, &mut seq)?;
        }
        if server_changed {
            tx.execute("UPDATE spaces SET cursor = 0", [])?;
            out.requeued = device::enqueue_full_state(&tx)?;
            out.server_changed = true;
        }
        if !response.server_id.is_empty() {
            tx.execute(
                "UPDATE meta SET server_id = ?1 WHERE id = 1",
                params![response.server_id],
            )?;
        }
        if !response.dataset_id.is_empty() {
            tx.execute(
                "UPDATE meta SET dataset_id = ?1 WHERE id = 1",
                params![response.dataset_id],
            )?;
        }
        if device::store_server_owned(
            &tx,
            &response.memberships,
            &response.profiles,
            &response.agents,
        )? {
            device::mark_reload(&tx, &mut seq)?;
        }
        device::set_local_seq(&tx, seq)?;
        device::store_last_hlc(&tx, last_hlc)?;
        tx.commit()?;
        Ok(out)
    }

    /// Changes written after `local_seq` by any process (local edits and
    /// applied responses), in write order.
    pub fn changes_since(&self, local_seq: u64) -> StoreResult<LocalFeed> {
        let tx = self.conn.unchecked_transaction()?;
        let m = device::meta(&tx)?;
        let since = i64::try_from(local_seq).unwrap_or(i64::MAX);
        let mut feed = LocalFeed {
            local_seq: m.local_seq as u64,
            changes: Vec::new(),
            reload: m.reload_seq > since,
            outbox_items: device::outbox_items(&tx)?,
        };
        if !feed.reload {
            let mut stmt = tx.prepare_cached(
                "SELECT space, id, value, hlc_wall, hlc_counter, hlc_node FROM registers
                 WHERE seq > ?1 ORDER BY seq",
            )?;
            let mut rows = stmt.query(params![since])?;
            while let Some(r) = rows.next()? {
                let space: String = r.get(0)?;
                feed.changes.push((
                    registers::parse_id(&space)?,
                    registers::change_from_row(r, 1)?,
                ));
            }
        }
        drop(tx);
        Ok(feed)
    }

    pub fn local_seq(&self) -> StoreResult<u64> {
        Ok(device::meta(&self.conn)?.local_seq as u64)
    }

    pub fn set_pref(&mut self, key: &str, value: &str) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO prefs (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Sign-out: forgets every space, the outbox, cursors and ids; keeps the
    /// node id and the preferences.
    pub fn reset(&mut self) -> StoreResult<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut seq = device::meta(&tx)?.local_seq;
        device::clear_replica(&tx)?;
        tx.execute(
            "UPDATE meta SET server_id = '', dataset_id = '', memberships = '[]',
                 profiles = '[]', agents = '[]' WHERE id = 1",
            [],
        )?;
        device::mark_reload(&tx, &mut seq)?;
        tx.commit()?;
        Ok(())
    }

    fn init(mut conn: Connection, file: bool) -> StoreResult<DeviceStore> {
        schema::prepare(&mut conn, schema::Kind::Device, file)?;
        device::init(&conn)?;
        Ok(DeviceStore { conn })
    }

    /// The `/api/v1/sync` request for the stored state: every known space
    /// with its cursor, the stored server and dataset ids, and the oldest
    /// `limit` outbox entries; plus the last outbox id included, to
    /// [`ack`](DeviceStore::ack) once the response is applied. Built from
    /// the database, so it is current even when another process synced.
    pub fn sync_request(&self, limit: usize) -> StoreResult<(SyncRequest, Option<i64>)> {
        let tx = self.conn.unchecked_transaction()?;
        let out = device::sync_request(&tx, limit)?;
        drop(tx);
        Ok(out)
    }

    /// Recovers from a clock that ran more than a day fast (review M1 #2):
    /// the server refused this device's changes (`clock_drift`) and said its
    /// time, `server_now_ms`. In one transaction, every stamp the server
    /// would refuse (more than `MAX_CLOCK_DRIFT_MS` ahead of it) — in the
    /// outbox and in the registers those changes wrote — is replaced by a
    /// fresh one from a clock reset to the server's time (just after the
    /// newest stamp that stays), in the original order; the stored clock
    /// goes back to the last of them; other processes reload. Lowering
    /// stamps nobody else has seen is safe: the server never accepted them.
    /// Returns how many registers and outbox entries were re-stamped.
    pub fn restamp(&mut self, server_now_ms: i64) -> StoreResult<usize> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let m = device::meta(&tx)?;
        let count = device::restamp(&tx, m.node, server_now_ms)?;
        let mut seq = m.local_seq;
        if count > 0 {
            device::mark_reload(&tx, &mut seq)?;
        }
        tx.commit()?;
        Ok(count)
    }

    /// One device preference.
    pub fn pref(&self, key: &str) -> StoreResult<Option<String>> {
        device::pref(&self.conn, key)
    }

    /// Writes the unacknowledged outbox to a JSON-lines file in `dir`
    /// ([`ExportedChange`] per line) without discarding it (before a
    /// sign-out with unsynced changes). `None` when the outbox is empty.
    pub fn export_unsynced(&self, dir: &Path) -> StoreResult<Option<(PathBuf, usize)>> {
        let m = device::meta(&self.conn)?;
        device::export_outbox(&self.conn, dir, &m.dataset_id)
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

/// The "cursor past the end" rule rotates the server id at most this often
/// (review S1 #2): any member can trigger it, and every device of every
/// user then re-sends its whole replica.
pub const PAST_END_ROTATION_INTERVAL_MS: i64 = 60 * 60 * 1000;

/// What a sync did about requested cursors past their space's log end
/// (`docs/sync.md` §When the server id changes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PastEnd {
    /// The server id rotated from `previous` (to the response's id).
    Rotated {
        spaces: Vec<SpaceId>,
        previous: String,
    },
    /// Answered from 0 without rotating: this store rotated for the rule
    /// less than [`PAST_END_ROTATION_INTERVAL_MS`] ago, at `last_ms`.
    Throttled { spaces: Vec<SpaceId>, last_ms: i64 },
}

/// A sync's response and what it did about cursors past the end.
#[derive(Clone, Debug)]
pub struct SyncOutcome {
    pub response: SyncResponse,
    pub past_end: Option<PastEnd>,
}

pub struct ServerStore {
    conn: Connection,
    /// When this open database last rotated its server id for a cursor
    /// past the end. In memory on purpose: a restore always reopens the
    /// database, so the first such request after it always rotates.
    past_end_rotated_at: Option<i64>,
}

impl ServerStore {
    /// Opens (or creates) the database at `path`, owner-only: the file and
    /// its WAL files are 0600.
    pub fn open(path: &Path) -> StoreResult<ServerStore> {
        server::make_private(path)?;
        ServerStore::init(Connection::open(path)?, true)
    }

    pub fn open_in_memory() -> StoreResult<ServerStore> {
        ServerStore::init(Connection::open_in_memory()?, false)
    }

    // ── identity (Idid ADR 0004 Amendment 1, ADR 0002) ──

    /// Marks the database as served; a database already marked (a crash, or
    /// an online backup restored) gets a new server id first. Returns
    /// whether it rotated.
    pub fn begin_serving(&mut self) -> StoreResult<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let serving: bool = tx.query_row("SELECT serving FROM meta WHERE id = 1", [], |r| {
            r.get::<_, i64>(0).map(|v| v != 0)
        })?;
        if serving {
            server::rotate_server_id(&tx)?;
        }
        tx.execute("UPDATE meta SET serving = 1 WHERE id = 1", [])?;
        tx.commit()?;
        Ok(serving)
    }

    pub fn end_serving(&mut self) -> StoreResult<()> {
        self.conn
            .execute("UPDATE meta SET serving = 0 WHERE id = 1", [])?;
        Ok(())
    }

    pub fn server_id(&self) -> StoreResult<String> {
        Ok(server::identities(&self.conn)?.0)
    }

    pub fn dataset_id(&self) -> StoreResult<String> {
        Ok(server::identities(&self.conn)?.1)
    }

    pub fn rotate_server_id(&mut self) -> StoreResult<String> {
        server::rotate_server_id(&self.conn)
    }

    /// Empties every space's data and starts a new dataset id (users,
    /// spaces, members and agents stay).
    pub fn reset_dataset(&mut self) -> StoreResult<String> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "DELETE FROM registers; DELETE FROM entities; UPDATE spaces SET seq = 0;",
        )?;
        let id = server::new_dataset_id(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    // ── users and profiles ──

    /// On every authenticated request: creates the user on first sign-in
    /// (or binds an imported user by email), updates username/email, and
    /// binds pending invites for the username.
    ///
    /// `email_verified` is the token's `email_verified` claim. An imported
    /// user (no subject yet) is bound by email only when it is true; an
    /// unverified email that matches one is a [`StoreError::Conflict`] (the
    /// caller answers 403), so nobody takes an imported account with an
    /// address they haven't proven, and its owner doesn't end up with a
    /// second, empty account. A user with a subject is found by it alone.
    pub fn upsert_user(
        &mut self,
        sub: &str,
        username: &str,
        email: &str,
        email_verified: bool,
    ) -> StoreResult<UserRecord> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let user = server::upsert_user(&tx, sub, username, email, email_verified)?;
        tx.commit()?;
        Ok(user)
    }

    pub fn user(&self, id: UserId) -> StoreResult<Option<UserRecord>> {
        server::user(&self.conn, id)
    }

    /// A user by Authentik username (the admin CLI's agent commands), exact
    /// match. Usernames aren't unique (an imported placeholder can equal a
    /// real username until its user signs in): more than one match is a
    /// [`StoreError::Conflict`], never an arbitrary pick.
    pub fn user_by_username(&self, username: &str) -> StoreResult<Option<UserRecord>> {
        server::user_by_username(&self.conn, username)
    }

    /// Every space (the purge job, `reset-dataset`'s inboxes).
    pub fn space_ids(&self) -> StoreResult<Vec<SpaceId>> {
        server::space_ids(&self.conn)
    }

    pub fn set_profile(
        &mut self,
        user: UserId,
        name: &str,
        color: Option<&str>,
    ) -> StoreResult<()> {
        server::set_profile(&self.conn, user, name, color)
    }

    // ── spaces, members, invites ──

    /// A new space owned by `owner` (the caller then writes `ensure_inbox`
    /// through `apply_server_changes`).
    pub fn create_space(&mut self, owner: UserId, name: &str) -> StoreResult<SpaceInfo> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if server::user(&tx, owner)?.is_none() {
            return Err(StoreError::NotFound(format!("user {owner}")));
        }
        let info = SpaceInfo {
            id: server::new_id()?,
            name: name.to_owned(),
            members: vec![iwilldo_domain::Member {
                user: owner,
                role: Role::Owner,
            }],
        };
        server::insert_space(&tx, &info)?;
        tx.commit()?;
        Ok(info)
    }

    pub fn rename_space(&mut self, space: SpaceId, name: &str) -> StoreResult<()> {
        let n = self.conn.execute(
            "UPDATE spaces SET name = ?2 WHERE id = ?1",
            params![space.to_string(), name],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("space {space}")));
        }
        Ok(())
    }

    pub fn delete_space(&mut self, space: SpaceId) -> StoreResult<()> {
        // Members, invites, kinds and registers go with it (ON DELETE CASCADE).
        let n = self.conn.execute(
            "DELETE FROM spaces WHERE id = ?1",
            params![space.to_string()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("space {space}")));
        }
        Ok(())
    }

    pub fn spaces_of(&self, user: UserId) -> StoreResult<Vec<SpaceInfo>> {
        let tx = self.conn.unchecked_transaction()?;
        let out = server::spaces_of(&tx, user)?;
        drop(tx);
        Ok(out)
    }

    pub fn role(&self, space: SpaceId, user: UserId) -> StoreResult<Option<Role>> {
        server::role(&self.conn, space, user)
    }

    /// An invite by Authentik username; bound at that user's next request.
    pub fn invite(
        &mut self,
        space: SpaceId,
        username: &str,
        by: UserId,
        now_ms: i64,
    ) -> StoreResult<InviteRecord> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let invite = server::invite(&tx, space, username, by, now_ms)?;
        tx.commit()?;
        Ok(invite)
    }

    pub fn invites(&self, space: SpaceId) -> StoreResult<Vec<InviteRecord>> {
        server::invites(&self.conn, space)
    }

    pub fn cancel_invite(&mut self, space: SpaceId, username: &str) -> StoreResult<()> {
        let n = self.conn.execute(
            "DELETE FROM invites WHERE space = ?1 AND username = ?2",
            params![space.to_string(), username],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!(
                "invite of {username} to space {space}"
            )));
        }
        Ok(())
    }

    /// The owner can't be removed.
    pub fn remove_member(&mut self, space: SpaceId, user: UserId) -> StoreResult<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        server::remove_member(&tx, space, user)?;
        tx.commit()?;
        Ok(())
    }

    /// Profiles of everyone sharing a space with `user` (former members of
    /// those spaces included).
    pub fn profiles_for(&self, user: UserId) -> StoreResult<Vec<MemberProfile>> {
        let tx = self.conn.unchecked_transaction()?;
        let out = server::profiles_for(&tx, user)?;
        drop(tx);
        Ok(out)
    }

    // ── agents ──

    pub fn create_agent(
        &mut self,
        user: UserId,
        name: &str,
        token: TokenHash,
        now_ms: i64,
    ) -> StoreResult<AgentRecord> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let agent = server::create_agent(&tx, user, name, &token, now_ms)?;
        tx.commit()?;
        Ok(agent)
    }

    pub fn agents_of(&self, user: UserId) -> StoreResult<Vec<AgentRecord>> {
        server::agents_of(&self.conn, user)
    }

    /// A live (not revoked) agent holding this token.
    pub fn agent_by_token(&self, token: &TokenHash) -> StoreResult<Option<AgentRecord>> {
        server::agent_by_token(&self.conn, token)
    }

    /// Revokes the agent and all its tokens.
    pub fn revoke_agent(&mut self, agent: AgentId) -> StoreResult<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        server::revoke_agent(&tx, agent)?;
        tx.commit()?;
        Ok(())
    }

    /// Agents of everyone sharing a space with `user`.
    pub fn agent_profiles_for(&self, user: UserId) -> StoreResult<Vec<AgentProfile>> {
        let tx = self.conn.unchecked_transaction()?;
        let out = server::agent_profiles_for(&tx, user)?;
        drop(tx);
        Ok(out)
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
        Ok(self.sync_outcome(user, request, now_ms)?.response)
    }

    /// [`ServerStore::sync`], also saying what it did about cursors past
    /// their space's log end, so the server can log who triggered it. Such
    /// a request rotates the server id at most once per
    /// [`PAST_END_ROTATION_INTERVAL_MS`] (by `now_ms`) per open database;
    /// within that, it is answered from 0 without rotating.
    pub fn sync_outcome(
        &mut self,
        user: UserId,
        request: &SyncRequest,
        now_ms: i64,
    ) -> Result<SyncOutcome, SyncError> {
        let last = self.past_end_rotated_at;
        let may_rotate =
            last.is_none_or(|last| now_ms < last || now_ms - last >= PAST_END_ROTATION_INTERVAL_MS);
        let (response, past_end) = server::sync(&mut self.conn, user, request, now_ms, may_rotate)?;
        let past_end = past_end.map(|(spaces, previous)| match previous {
            Some(previous) => {
                self.past_end_rotated_at = Some(now_ms);
                PastEnd::Rotated { spaces, previous }
            }
            None => PastEnd::Throttled {
                spaces,
                last_ms: last.unwrap_or_default(),
            },
        });
        Ok(SyncOutcome { response, past_end })
    }

    /// Server-side writes (MCP, REST, generation, purge), already stamped
    /// with the server's node; merged and logged like a device push.
    /// Returns the space's new `seq`.
    ///
    /// All or nothing, as a push: an invalid change, a kind conflict or a
    /// tombstone of the inbox or its section is [`StoreError::Invalid`].
    pub fn apply_server_changes(&mut self, space: SpaceId, changes: &[Change]) -> StoreResult<u64> {
        for change in changes {
            change.validate_shape().map_err(StoreError::Invalid)?;
            registers::check_inbox(space, change).map_err(StoreError::Invalid)?;
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        server::require_space(&tx, space)?;
        registers::check_kinds(&tx, changes.iter().map(|c| (space, c)))?;
        let seq = server::append(&tx, space, changes)?;
        tx.commit()?;
        Ok(seq as u64)
    }

    pub fn space_replica(&self, space: SpaceId) -> StoreResult<SpaceReplica> {
        Ok(self.space_replica_at(space)?.1)
    }

    /// The space's `seq` and its registers as of it: [`Self::log_since`]
    /// from there continues them.
    pub fn space_replica_at(&self, space: SpaceId) -> StoreResult<(u64, SpaceReplica)> {
        let tx = self.conn.unchecked_transaction()?;
        server::require_space(&tx, space)?;
        let seq = server::space_seq(&tx, space)?;
        let replica = registers::load_replica(&tx, space)?;
        drop(tx);
        Ok((seq as u64, replica))
    }

    /// The log after `cursor`: (new cursor, newest winning change per
    /// register).
    pub fn log_since(&self, space: SpaceId, cursor: u64) -> StoreResult<(u64, Vec<Change>)> {
        let tx = self.conn.unchecked_transaction()?;
        let out = server::log_since(&tx, space, cursor)?;
        drop(tx);
        Ok(out)
    }

    /// Replaces everything with an import, under a new dataset id.
    pub fn import_dataset(&mut self, data: &ImportData) -> StoreResult<ImportReport> {
        server::import_dataset(&mut self.conn, data)
    }

    fn init(mut conn: Connection, file: bool) -> StoreResult<ServerStore> {
        schema::prepare(&mut conn, schema::Kind::Server, file)?;
        server::init(&conn)?;
        Ok(ServerStore {
            conn,
            past_end_rotated_at: None,
        })
    }

    /// Writes a consistent copy of the database to `path` (`VACUUM INTO`),
    /// like `sqlite3 .backup`; `path` must not exist yet. The copy keeps the
    /// serving mark, so starting a server on it rotates the server id. The
    /// copy is owner-only (0600), like the database.
    pub fn backup_to(&self, path: &Path) -> StoreResult<()> {
        let name = path
            .to_str()
            .ok_or_else(|| StoreError::Conflict(format!("not a UTF-8 path: {}", path.display())))?;
        let made = server::private_target(path)?;
        if let Err(e) = self.conn.execute("VACUUM INTO ?1", params![name]) {
            if made {
                let _ = std::fs::remove_file(path);
            }
            return Err(e.into());
        }
        Ok(())
    }

    /// Liveness probe for `/api/health`: the database answers a query.
    pub fn health_check(&self) -> StoreResult<()> {
        self.conn
            .query_row("SELECT 1", [], |r| r.get::<_, i64>(0))?;
        Ok(())
    }

    /// The pending invites for `username`, in every space.
    pub fn invites_for(&self, username: &str) -> StoreResult<Vec<InviteRecord>> {
        server::invites_for(&self.conn, username)
    }
}
