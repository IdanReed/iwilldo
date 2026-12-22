//! `ServerStore` internals (docs/sync.md §Server).

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use iwilldo_domain::{
    AgentId, AgentProfile, Id, Member, MemberProfile, Role, SpaceId, SpaceInfo, UserId,
};
use iwilldo_sync::{API_VERSION, Change, SpaceSyncResponse, SyncRequest, SyncResponse};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::registers::{self, CheckError, check_kinds, parse_id};
use crate::{
    AgentRecord, ImportData, ImportReport, InviteRecord, StoreError, StoreResult, SyncError,
    TokenHash, UserRecord,
};

fn random_bytes<const N: usize>() -> StoreResult<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| StoreError::Sqlite(format!("no OS randomness: {e}")))?;
    Ok(buf)
}

/// A fresh random identity: 32 hex characters.
pub(crate) fn new_identity() -> StoreResult<String> {
    Ok(random_bytes::<16>()?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// A uuidv7 from the system clock and the OS random source.
pub(crate) fn new_id() -> StoreResult<Id> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(Id::v7(now, random_bytes::<10>()?))
}

/// The database and its WAL files hold every user's tasks and email:
/// owner-only (review S1 #6). Creates `path` empty with mode 0600 if it is
/// missing (SQLite then gives its `-wal` and `-shm` files the same mode) and
/// takes group and other access away from an existing database and its
/// leftover WAL files.
#[cfg(unix)]
pub(crate) fn make_private(path: &std::path::Path) -> StoreResult<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let failed = |p: &std::path::Path, e: std::io::Error| {
        StoreError::Sqlite(format!("can't make {} private: {e}", p.display()))
    };
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|e| failed(path, e))?;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let file = std::path::PathBuf::from(name);
        let Ok(meta) = std::fs::metadata(&file) else {
            continue;
        };
        if meta.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| failed(&file, e))?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn make_private(_path: &std::path::Path) -> StoreResult<()> {
    Ok(())
}

/// An empty owner-only file at `path` for `VACUUM INTO` (which keeps an
/// empty file's mode), unless something is there already. Whether it made
/// one.
#[cfg(unix)]
pub(crate) fn private_target(path: &std::path::Path) -> StoreResult<bool> {
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => Ok(true),
        // VACUUM INTO refuses a file that isn't empty.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(StoreError::Sqlite(format!("{}: {e}", path.display()))),
    }
}

#[cfg(not(unix))]
pub(crate) fn private_target(_path: &std::path::Path) -> StoreResult<bool> {
    Ok(false)
}

pub(crate) fn init(conn: &Connection) -> StoreResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO meta (id, server_id, dataset_id) VALUES (1, ?1, ?2)",
        params![new_identity()?, new_identity()?],
    )?;
    Ok(())
}

pub(crate) fn identities(conn: &Connection) -> StoreResult<(String, String)> {
    Ok(conn.query_row(
        "SELECT server_id, dataset_id FROM meta WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

pub(crate) fn rotate_server_id(conn: &Connection) -> StoreResult<String> {
    let id = new_identity()?;
    conn.execute("UPDATE meta SET server_id = ?1 WHERE id = 1", params![id])?;
    Ok(id)
}

pub(crate) fn new_dataset_id(conn: &Connection) -> StoreResult<String> {
    let id = new_identity()?;
    conn.execute("UPDATE meta SET dataset_id = ?1 WHERE id = 1", params![id])?;
    Ok(id)
}

// ─────────────────────────────── users ───────────────────────────────

const USER_COLS: &str = "id, sub, username, email, name, color";

/// `users` columns: id, sub, username, email, name, color.
type UserRow = (
    String,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
);

fn user_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<UserRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
    ))
}

fn to_user(row: UserRow) -> StoreResult<UserRecord> {
    let (id, sub, username, email, name, color) = row;
    Ok(UserRecord {
        id: parse_id(&id)?,
        sub,
        username,
        email,
        name,
        color,
    })
}

pub(crate) fn user(conn: &Connection, id: UserId) -> StoreResult<Option<UserRecord>> {
    conn.prepare_cached(&format!("SELECT {USER_COLS} FROM users WHERE id = ?1"))?
        .query_row(params![id.to_string()], user_from_row)
        .optional()?
        .map(to_user)
        .transpose()
}

/// A user by Authentik username (exact match); several is a `Conflict`.
pub(crate) fn user_by_username(
    conn: &Connection,
    username: &str,
) -> StoreResult<Option<UserRecord>> {
    let rows: Vec<UserRow> = conn
        .prepare_cached(&format!(
            "SELECT {USER_COLS} FROM users WHERE username = ?1 ORDER BY id LIMIT 2"
        ))?
        .query_map(params![username], user_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    match <[UserRow; 1]>::try_from(rows) {
        Ok([row]) => to_user(row).map(Some),
        Err(rows) if rows.is_empty() => Ok(None),
        Err(_) => Err(StoreError::Conflict(format!(
            "the username {username:?} names more than one user"
        ))),
    }
}

/// Every space id, in id order.
pub(crate) fn space_ids(conn: &Connection) -> StoreResult<Vec<SpaceId>> {
    let mut stmt = conn.prepare_cached("SELECT id FROM spaces ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        let text = row?;
        out.push(
            text.parse()
                .map_err(|_| StoreError::Sqlite(format!("corrupt space id {text:?}")))?,
        );
    }
    Ok(out)
}

fn user_by_sub(conn: &Connection, sub: &str) -> StoreResult<Option<UserRecord>> {
    conn.prepare_cached(&format!("SELECT {USER_COLS} FROM users WHERE sub = ?1"))?
        .query_row(params![sub], user_from_row)
        .optional()?
        .map(to_user)
        .transpose()
}

/// An imported user (no subject yet) with this email, ignoring case.
fn unbound_user_by_email(conn: &Connection, email: &str) -> StoreResult<Option<UserRecord>> {
    if email.is_empty() {
        return Ok(None);
    }
    conn.prepare_cached(&format!(
        "SELECT {USER_COLS} FROM users WHERE sub IS NULL AND email = ?1 COLLATE NOCASE
         ORDER BY id LIMIT 1"
    ))?
    .query_row(params![email], user_from_row)
    .optional()?
    .map(to_user)
    .transpose()
}

/// The email's local part (the fork's `defaultMemberName`), else the
/// username.
pub(crate) fn default_name(username: &str, email: &str) -> String {
    match email.split('@').next() {
        Some(local) if !local.is_empty() => local.to_owned(),
        _ if !email.is_empty() => email.to_owned(),
        _ => username.to_owned(),
    }
}

pub(crate) fn insert_user(conn: &Connection, u: &UserRecord) -> StoreResult<()> {
    conn.prepare_cached(
        "INSERT INTO users (id, sub, username, email, name, color) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        u.id.to_string(),
        u.sub,
        u.username,
        u.email,
        u.name,
        u.color
    ])?;
    Ok(())
}

pub(crate) fn upsert_user(
    conn: &Connection,
    sub: &str,
    username: &str,
    email: &str,
    email_verified: bool,
) -> StoreResult<UserRecord> {
    let user = if let Some(mut u) = user_by_sub(conn, sub)? {
        if u.username != username || u.email != email {
            conn.execute(
                "UPDATE users SET username = ?2, email = ?3 WHERE id = ?1",
                params![u.id.to_string(), username, email],
            )?;
            u.username = username.to_owned();
            u.email = email.to_owned();
        }
        u
    } else if let Some(mut u) = unbound_user_by_email(conn, email)? {
        if !email_verified {
            return Err(StoreError::Conflict(format!(
                "the email {email} belongs to an imported account, which binds only once \
                 the identity provider reports the address as verified"
            )));
        }
        conn.execute(
            "UPDATE users SET sub = ?2, username = ?3, email = ?4 WHERE id = ?1",
            params![u.id.to_string(), sub, username, email],
        )?;
        u.sub = Some(sub.to_owned());
        u.username = username.to_owned();
        u.email = email.to_owned();
        u
    } else {
        let u = UserRecord {
            id: new_id()?,
            sub: Some(sub.to_owned()),
            username: username.to_owned(),
            email: email.to_owned(),
            name: default_name(username, email),
            color: None,
        };
        insert_user(conn, &u)?;
        u
    };
    bind_invites(conn, user.id, username)?;
    Ok(user)
}

/// Turns every pending invite for `username` into a membership of `user`.
fn bind_invites(conn: &Connection, user: UserId, username: &str) -> StoreResult<()> {
    let spaces: Vec<String> = conn
        .prepare_cached("SELECT space FROM invites WHERE username = ?1")?
        .query_map(params![username], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for space in spaces {
        conn.prepare_cached(
            "INSERT INTO members (space, user_id, role, active) VALUES (?1, ?2, 'member', 1)
             ON CONFLICT (space, user_id) DO UPDATE SET active = 1",
        )?
        .execute(params![space, user.to_string()])?;
        conn.prepare_cached("DELETE FROM invites WHERE space = ?1 AND username = ?2")?
            .execute(params![space, username])?;
    }
    Ok(())
}

pub(crate) fn set_profile(
    conn: &Connection,
    user: UserId,
    name: &str,
    color: Option<&str>,
) -> StoreResult<()> {
    let n = conn.execute(
        "UPDATE users SET name = ?2, color = ?3 WHERE id = ?1",
        params![user.to_string(), name, color],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound(format!("user {user}")));
    }
    Ok(())
}

// ─────────────────────── spaces, members, invites ───────────────────────

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Member => "member",
    }
}

fn parse_role(s: &str) -> StoreResult<Role> {
    match s {
        "owner" => Ok(Role::Owner),
        "member" => Ok(Role::Member),
        other => Err(StoreError::Sqlite(format!("stored role {other:?}"))),
    }
}

pub(crate) fn space_exists(conn: &Connection, space: SpaceId) -> StoreResult<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM spaces WHERE id = ?1")?
        .query_row(params![space.to_string()], |_| Ok(()))
        .optional()?
        .is_some())
}

pub(crate) fn require_space(conn: &Connection, space: SpaceId) -> StoreResult<()> {
    if space_exists(conn, space)? {
        Ok(())
    } else {
        Err(StoreError::NotFound(format!("space {space}")))
    }
}

pub(crate) fn space_seq(conn: &Connection, space: SpaceId) -> StoreResult<i64> {
    conn.prepare_cached("SELECT seq FROM spaces WHERE id = ?1")?
        .query_row(params![space.to_string()], |r| r.get(0))
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("space {space}")))
}

pub(crate) fn set_space_seq(conn: &Connection, space: SpaceId, seq: i64) -> StoreResult<()> {
    conn.prepare_cached("UPDATE spaces SET seq = ?2 WHERE id = ?1")?
        .execute(params![space.to_string(), seq])?;
    Ok(())
}

pub(crate) fn insert_space(conn: &Connection, info: &SpaceInfo) -> StoreResult<()> {
    conn.execute(
        "INSERT INTO spaces (id, name, seq) VALUES (?1, ?2, 0)",
        params![info.id.to_string(), info.name],
    )?;
    for m in &info.members {
        conn.execute(
            "INSERT INTO members (space, user_id, role, active) VALUES (?1, ?2, ?3, 1)",
            params![info.id.to_string(), m.user.to_string(), role_name(m.role)],
        )?;
    }
    Ok(())
}

pub(crate) fn space_info(conn: &Connection, space: SpaceId) -> StoreResult<SpaceInfo> {
    let name: String = conn
        .prepare_cached("SELECT name FROM spaces WHERE id = ?1")?
        .query_row(params![space.to_string()], |r| r.get(0))
        .optional()?
        .ok_or_else(|| StoreError::NotFound(format!("space {space}")))?;
    let rows: Vec<(String, String)> = conn
        .prepare_cached(
            "SELECT user_id, role FROM members WHERE space = ?1 AND active = 1 ORDER BY user_id",
        )?
        .query_map(params![space.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let members = rows
        .into_iter()
        .map(|(u, role)| {
            Ok(Member {
                user: parse_id(&u)?,
                role: parse_role(&role)?,
            })
        })
        .collect::<StoreResult<Vec<_>>>()?;
    Ok(SpaceInfo {
        id: space,
        name,
        members,
    })
}

/// Spaces `user` is an active member of, by id.
pub(crate) fn member_spaces(conn: &Connection, user: UserId) -> StoreResult<Vec<SpaceId>> {
    let rows: Vec<String> = conn
        .prepare_cached(
            "SELECT space FROM members WHERE user_id = ?1 AND active = 1 ORDER BY space",
        )?
        .query_map(params![user.to_string()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    rows.iter().map(|s| parse_id(s)).collect()
}

pub(crate) fn spaces_of(conn: &Connection, user: UserId) -> StoreResult<Vec<SpaceInfo>> {
    member_spaces(conn, user)?
        .into_iter()
        .map(|s| space_info(conn, s))
        .collect()
}

pub(crate) fn role(conn: &Connection, space: SpaceId, user: UserId) -> StoreResult<Option<Role>> {
    conn.prepare_cached(
        "SELECT role FROM members WHERE space = ?1 AND user_id = ?2 AND active = 1",
    )?
    .query_row(params![space.to_string(), user.to_string()], |r| {
        r.get::<_, String>(0)
    })
    .optional()?
    .map(|r| parse_role(&r))
    .transpose()
}

fn invite_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, String, i64)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}

fn to_invite(row: (String, String, String, i64)) -> StoreResult<InviteRecord> {
    Ok(InviteRecord {
        space: parse_id(&row.0)?,
        username: row.1,
        invited_by: parse_id(&row.2)?,
        created_at: row.3,
    })
}

pub(crate) fn invite(
    conn: &Connection,
    space: SpaceId,
    username: &str,
    by: UserId,
    now_ms: i64,
) -> StoreResult<InviteRecord> {
    require_space(conn, space)?;
    let already: Option<i64> = conn
        .prepare_cached(
            "SELECT 1 FROM members m JOIN users u ON u.id = m.user_id
             WHERE m.space = ?1 AND m.active = 1 AND u.username = ?2",
        )?
        .query_row(params![space.to_string(), username], |r| r.get(0))
        .optional()?;
    if already.is_some() {
        return Err(StoreError::Conflict(format!(
            "{username} is already a member of the space"
        )));
    }
    conn.prepare_cached(
        "INSERT OR IGNORE INTO invites (space, username, invited_by, created_at)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![space.to_string(), username, by.to_string(), now_ms])?;
    let row = conn
        .prepare_cached(
            "SELECT space, username, invited_by, created_at FROM invites
             WHERE space = ?1 AND username = ?2",
        )?
        .query_row(params![space.to_string(), username], invite_from_row)?;
    to_invite(row)
}

pub(crate) fn invites(conn: &Connection, space: SpaceId) -> StoreResult<Vec<InviteRecord>> {
    let rows: Vec<_> = conn
        .prepare_cached(
            "SELECT space, username, invited_by, created_at FROM invites
             WHERE space = ?1 ORDER BY username",
        )?
        .query_map(params![space.to_string()], invite_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter().map(to_invite).collect()
}

pub(crate) fn remove_member(conn: &Connection, space: SpaceId, user: UserId) -> StoreResult<()> {
    match role(conn, space, user)? {
        None => Err(StoreError::NotFound(format!(
            "member {user} of space {space}"
        ))),
        Some(Role::Owner) => Err(StoreError::Conflict(
            "the owner can't be removed from the space".into(),
        )),
        Some(Role::Member) => {
            conn.execute(
                "UPDATE members SET active = 0 WHERE space = ?1 AND user_id = ?2",
                params![space.to_string(), user.to_string()],
            )?;
            Ok(())
        }
    }
}

/// Everyone sharing an active space with `user` (former members of those
/// spaces included), and `user`.
fn co_members(conn: &Connection, user: UserId) -> StoreResult<Vec<String>> {
    let rows: Vec<String> = conn
        .prepare_cached(
            "SELECT ?1 UNION
             SELECT m.user_id FROM members m
             WHERE m.space IN (SELECT space FROM members WHERE user_id = ?1 AND active = 1)
             ORDER BY 1",
        )?
        .query_map(params![user.to_string()], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub(crate) fn profiles_for(conn: &Connection, user: UserId) -> StoreResult<Vec<MemberProfile>> {
    let mut out = Vec::new();
    for id in co_members(conn, user)? {
        if let Some(u) = self::user(conn, parse_id(&id)?)? {
            out.push(MemberProfile {
                user: u.id,
                name: u.name,
                email: u.email,
                color: u.color,
            });
        }
    }
    Ok(out)
}

// ─────────────────────────────── agents ───────────────────────────────

fn agent_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, String, i64, i64)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

fn to_agent(row: (String, String, String, i64, i64)) -> StoreResult<AgentRecord> {
    Ok(AgentRecord {
        id: parse_id(&row.0)?,
        user: parse_id(&row.1)?,
        name: row.2,
        created_at: row.3,
        revoked: row.4 != 0,
    })
}

const AGENT_COLS: &str = "a.id, a.user_id, a.name, a.created_at, a.revoked";

pub(crate) fn insert_agent(conn: &Connection, a: &AgentRecord) -> StoreResult<()> {
    conn.prepare_cached(
        "INSERT INTO agents (id, user_id, name, created_at, revoked) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        a.id.to_string(),
        a.user.to_string(),
        a.name,
        a.created_at,
        a.revoked as i64
    ])?;
    Ok(())
}

pub(crate) fn insert_token(
    conn: &Connection,
    agent: AgentId,
    token: &TokenHash,
) -> StoreResult<()> {
    let taken: Option<i64> = conn
        .prepare_cached("SELECT 1 FROM agent_tokens WHERE hash = ?1")?
        .query_row(params![&token[..]], |r| r.get(0))
        .optional()?;
    if taken.is_some() {
        return Err(StoreError::Conflict("the token is already in use".into()));
    }
    conn.prepare_cached("INSERT INTO agent_tokens (hash, agent) VALUES (?1, ?2)")?
        .execute(params![&token[..], agent.to_string()])?;
    Ok(())
}

pub(crate) fn create_agent(
    conn: &Connection,
    user: UserId,
    name: &str,
    token: &TokenHash,
    now_ms: i64,
) -> StoreResult<AgentRecord> {
    if self::user(conn, user)?.is_none() {
        return Err(StoreError::NotFound(format!("user {user}")));
    }
    let agent = AgentRecord {
        id: new_id()?,
        user,
        name: name.to_owned(),
        created_at: now_ms,
        revoked: false,
    };
    insert_agent(conn, &agent)?;
    insert_token(conn, agent.id, token)?;
    Ok(agent)
}

pub(crate) fn agents_of(conn: &Connection, user: UserId) -> StoreResult<Vec<AgentRecord>> {
    let rows: Vec<_> = conn
        .prepare_cached(&format!(
            "SELECT {AGENT_COLS} FROM agents a WHERE a.user_id = ?1 ORDER BY a.id"
        ))?
        .query_map(params![user.to_string()], agent_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter().map(to_agent).collect()
}

pub(crate) fn agent_by_token(
    conn: &Connection,
    token: &TokenHash,
) -> StoreResult<Option<AgentRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {AGENT_COLS} FROM agent_tokens t JOIN agents a ON a.id = t.agent
         WHERE t.hash = ?1 AND a.revoked = 0"
    ))?
    .query_row(params![&token[..]], agent_from_row)
    .optional()?
    .map(to_agent)
    .transpose()
}

pub(crate) fn revoke_agent(conn: &Connection, agent: AgentId) -> StoreResult<()> {
    let n = conn.execute(
        "UPDATE agents SET revoked = 1 WHERE id = ?1",
        params![agent.to_string()],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound(format!("agent {agent}")));
    }
    conn.execute(
        "DELETE FROM agent_tokens WHERE agent = ?1",
        params![agent.to_string()],
    )?;
    Ok(())
}

pub(crate) fn agent_profiles_for(
    conn: &Connection,
    user: UserId,
) -> StoreResult<Vec<AgentProfile>> {
    let mut out = Vec::new();
    for id in co_members(conn, user)? {
        for a in agents_of(conn, parse_id(&id)?)? {
            out.push(AgentProfile {
                agent: a.id,
                user: a.user,
                name: a.name,
            });
        }
    }
    Ok(out)
}

// ─────────────────────────────── data ───────────────────────────────

/// Merges `changes` into `space`'s log; returns the new seq.
pub(crate) fn append(conn: &Connection, space: SpaceId, changes: &[Change]) -> StoreResult<i64> {
    let mut seq = space_seq(conn, space)?;
    let before = seq;
    for change in changes {
        registers::merge(conn, space, change, &mut seq)?;
    }
    if seq != before {
        set_space_seq(conn, space, seq)?;
    }
    Ok(seq)
}

pub(crate) fn log_since(
    conn: &Connection,
    space: SpaceId,
    cursor: u64,
) -> StoreResult<(u64, Vec<Change>)> {
    let seq = space_seq(conn, space)?;
    let from = i64::try_from(cursor).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare_cached(
        "SELECT id, value, hlc_wall, hlc_counter, hlc_node FROM registers
         WHERE space = ?1 AND seq > ?2 ORDER BY seq",
    )?;
    let mut rows = stmt.query(params![space.to_string(), from])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        out.push(registers::change_from_row(r, 0)?);
    }
    Ok((seq as u64, out))
}

/// The distinct spaces of a request, in order of first appearance.
pub(crate) fn distinct<T: Ord + Copy>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = BTreeSet::new();
    items.into_iter().filter(|i| seen.insert(*i)).collect()
}

pub(crate) fn invites_for(conn: &Connection, username: &str) -> StoreResult<Vec<InviteRecord>> {
    let rows: Vec<_> = conn
        .prepare_cached(
            "SELECT space, username, invited_by, created_at FROM invites
             WHERE username = ?1 ORDER BY space",
        )?
        .query_map(params![username], invite_from_row)?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter().map(to_invite).collect()
}

/// The spaces whose cursors were past their log end, and the server id it
/// rotated from (`None`: not rotated).
pub(crate) type PastEndSeen = (Vec<SpaceId>, Option<String>);

/// `/api/v1/sync` (ADR 0002 §Sync protocol, docs/sync.md):
/// 1. the API version, every change's bounds (`Change::validate`) and no
///    tombstone of a space's inbox or inbox section, before anything is
///    read;
/// 2. in one transaction: the kind check (an id never changes kind); the
///    identity rules: a request naming another server id, or one whose
///    cursor is past a space's log end (the log went back: the server id
///    rotates), or naming another dataset is answered from 0; a request for
///    another dataset is not merged at all (its changes belong to replaced
///    data);
/// 3. per requested space: `forbidden` unless the caller is a member, else
///    its changes merged and the winners appended to the log;
/// 4. every member space's log after its cursor, the server-owned data.
///
/// A cursor past the end rotates only when `may_rotate` (the caller's
/// throttle, review S1 #2); otherwise the request is answered from 0 as for
/// a foreign server id. The second value is what it saw (see [`PastEndSeen`]).
pub(crate) fn sync(
    conn: &mut Connection,
    user: UserId,
    req: &SyncRequest,
    now_ms: i64,
    may_rotate: bool,
) -> Result<(SyncResponse, Option<PastEndSeen>), SyncError> {
    if req.api_version != API_VERSION {
        return Err(SyncError::ApiVersion(req.api_version));
    }
    for s in &req.spaces {
        for change in &s.changes {
            change.validate(now_ms).map_err(SyncError::Invalid)?;
            registers::check_inbox(s.space, change).map_err(SyncError::Invalid)?;
        }
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(StoreError::from)?;
    let (mut server_id, dataset_id) = identities(&tx)?;
    let member: BTreeSet<SpaceId> = member_spaces(&tx, user)?.into_iter().collect();
    let foreign_server = !req.server_id.is_empty() && req.server_id != server_id;
    let foreign_dataset = !req.dataset_id.is_empty() && req.dataset_id != dataset_id;

    // The cursor each requested member space is served from (the lowest, if
    // a space is listed twice), checked against the log end before this
    // request's own pushes (which could otherwise hide the gap).
    let mut cursors: BTreeMap<SpaceId, u64> = BTreeMap::new();
    for s in req.spaces.iter().filter(|s| member.contains(&s.space)) {
        let c = cursors.entry(s.space).or_insert(s.cursor);
        *c = (*c).min(s.cursor);
    }
    let mut past_end = Vec::new();
    for (space, cursor) in &cursors {
        if *cursor > space_seq(&tx, *space)? as u64 {
            past_end.push(*space);
        }
    }
    let seen = !past_end.is_empty() && !foreign_server && !foreign_dataset;
    let rotate = seen && may_rotate;
    let from_zero = foreign_server || foreign_dataset || seen;
    let previous_id = server_id.clone();

    if !foreign_dataset {
        let pushed = req
            .spaces
            .iter()
            .filter(|s| member.contains(&s.space))
            .flat_map(|s| s.changes.iter().map(move |c| (s.space, c)));
        match check_kinds(&tx, pushed) {
            Ok(()) => {}
            Err(CheckError::Invalid(e)) => return Err(SyncError::Invalid(e)),
            Err(CheckError::Store(e)) => return Err(SyncError::Store(e)),
        }
        for s in req.spaces.iter().filter(|s| member.contains(&s.space)) {
            append(&tx, s.space, &s.changes)?;
        }
    }
    if rotate {
        server_id = rotate_server_id(&tx)?;
    }

    let mut spaces = Vec::new();
    for space in &member {
        let cursor = if from_zero {
            0
        } else {
            cursors.get(space).copied().unwrap_or(0)
        };
        let (seq, changes) = log_since(&tx, *space, cursor)?;
        spaces.push(SpaceSyncResponse {
            space: *space,
            cursor: seq,
            changes,
            forbidden: false,
        });
    }
    for space in distinct(req.spaces.iter().map(|s| s.space)) {
        if !member.contains(&space) {
            spaces.push(SpaceSyncResponse {
                space,
                cursor: 0,
                changes: Vec::new(),
                forbidden: true,
            });
        }
    }
    spaces.sort_by_key(|s| s.space);
    let response = SyncResponse {
        server_id,
        dataset_id,
        spaces,
        memberships: spaces_of(&tx, user)?,
        profiles: profiles_for(&tx, user)?,
        agents: agent_profiles_for(&tx, user)?,
    };
    tx.commit().map_err(StoreError::from)?;
    let past_end = seen.then(|| (past_end, rotate.then_some(previous_id)));
    Ok((response, past_end))
}

/// Replaces every user, space, membership, invite, agent and register with
/// `data`, under a new dataset id, in one transaction. Every change must
/// pass `Change::validate_shape` and keep its id's kind (an importer bug
/// otherwise: nothing is replaced).
pub(crate) fn import_dataset(
    conn: &mut Connection,
    data: &ImportData,
) -> StoreResult<ImportReport> {
    for (info, changes) in &data.spaces {
        for change in changes {
            change.validate_shape().map_err(StoreError::Invalid)?;
            // The inbox rules hold for imported data too (F2).
            registers::check_inbox(info.id, change).map_err(StoreError::Invalid)?;
        }
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "DELETE FROM registers; DELETE FROM entities; DELETE FROM invites;
         DELETE FROM members; DELETE FROM spaces; DELETE FROM agent_tokens;
         DELETE FROM agents; DELETE FROM users;",
    )?;
    for u in &data.users {
        insert_user(&tx, u)?;
    }
    let mut changes = 0;
    for (info, space_changes) in &data.spaces {
        insert_space(&tx, info)?;
        check_kinds(&tx, space_changes.iter().map(|c| (info.id, c)))?;
        append(&tx, info.id, space_changes)?;
        changes += space_changes.len();
    }
    for (agent, tokens) in &data.agents {
        insert_agent(&tx, agent)?;
        for token in tokens {
            insert_token(&tx, agent.id, token)?;
        }
    }
    let dataset_id = new_dataset_id(&tx)?;
    tx.commit()?;
    Ok(ImportReport {
        dataset_id,
        users: data.users.len(),
        spaces: data.spaces.len(),
        agents: data.agents.len(),
        changes,
    })
}
