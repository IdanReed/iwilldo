//! `DeviceStore` internals (docs/sync.md §Device).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use iwilldo_domain::{AgentProfile, MemberProfile, SpaceId, SpaceInfo};
use iwilldo_sync::{API_VERSION, Applied, Change, Hlc, HlcClock, SpaceSyncRequest, SyncRequest};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::registers::{self, hlc_from_row, parse_id};
use crate::{DeviceSpace, OutboxEntry, StoreError, StoreResult};

/// A fresh random node id: non-zero and below 2^63, so it survives an `i64`
/// round trip through SQLite and signed 64-bit integers on the shells.
pub(crate) fn new_node_id() -> StoreResult<u64> {
    loop {
        let n = getrandom::u64()
            .map_err(|e| StoreError::Sqlite(format!("no OS randomness: {e}")))?
            & (i64::MAX as u64);
        if n != 0 {
            return Ok(n);
        }
    }
}

pub(crate) fn init(conn: &Connection) -> StoreResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO meta (id, node) VALUES (1, ?1)",
        params![new_node_id()? as i64],
    )?;
    Ok(())
}

pub(crate) struct Meta {
    pub node: u64,
    pub last_hlc: Hlc,
    pub server_id: String,
    pub dataset_id: String,
    pub local_seq: i64,
    pub reload_seq: i64,
}

pub(crate) fn meta(conn: &Connection) -> StoreResult<Meta> {
    let row = conn.query_row(
        "SELECT node, hlc_wall, hlc_counter, server_id, dataset_id, local_seq, reload_seq
         FROM meta WHERE id = 1",
        [],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
            ))
        },
    )?;
    let (node, wall, counter, server_id, dataset_id, local_seq, reload_seq) = row;
    Ok(Meta {
        node: node as u64,
        last_hlc: hlc_from_row(wall, counter, node)?,
        server_id,
        dataset_id,
        local_seq,
        reload_seq,
    })
}

/// `(wall_ms, counter)` of the later of two stamps, ignoring the node.
pub(crate) fn later_clock(a: Hlc, b: Hlc) -> (i64, u32) {
    (a.wall_ms, a.counter).max((b.wall_ms, b.counter))
}

/// Moves the stored clock forward to `last`; never backwards.
pub(crate) fn store_last_hlc(conn: &Connection, last: Hlc) -> StoreResult<()> {
    let m = meta(conn)?;
    let (wall, counter) = later_clock(m.last_hlc, last);
    conn.execute(
        "UPDATE meta SET hlc_wall = ?1, hlc_counter = ?2 WHERE id = 1",
        params![wall, i64::from(counter)],
    )?;
    Ok(())
}

/// [`crate::DeviceStore::restamp`]'s body.
pub(crate) fn restamp(conn: &Connection, node: u64, server_now_ms: i64) -> StoreResult<usize> {
    let limit = server_now_ms.saturating_add(iwilldo_sync::MAX_CLOCK_DRIFT_MS);
    let ahead = |h: Hlc| !h.is_generated() && h.wall_ms > limit;
    let entries = outbox(conn, usize::MAX)?;
    let mut stmt = conn.prepare(
        "SELECT space, id, field, hlc_wall, hlc_counter, hlc_node FROM registers
         WHERE hlc_wall > ?1",
    )?;
    let mut rows = stmt.query(params![limit])?;
    let mut registers = Vec::new();
    while let Some(r) = rows.next()? {
        let hlc = crate::registers::hlc_from_row(r.get(3)?, r.get(4)?, r.get(5)?)?;
        if ahead(hlc) {
            let key: (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            registers.push((key, hlc));
        }
    }
    drop(rows);
    drop(stmt);
    // Every stamp to replace, oldest first; one fresh stamp each, so
    // batches keep their order and a change and its register stay equal.
    let mut old: Vec<Hlc> = entries
        .iter()
        .map(|e| e.change.hlc)
        .filter(|h| ahead(*h))
        .chain(registers.iter().map(|(_, h)| *h))
        .collect();
    old.sort();
    old.dedup();
    if old.is_empty() {
        return Ok(0);
    }
    let kept: i64 = conn.query_row(
        "SELECT COALESCE(MAX(hlc_wall), 0) FROM registers WHERE hlc_wall <= ?1",
        params![limit],
        |r| r.get(0),
    )?;
    let base = server_now_ms.max(kept);
    let mut clock = HlcClock::restore(Hlc {
        wall_ms: base,
        counter: 0,
        node,
    });
    let fresh: BTreeMap<Hlc, Hlc> = old.into_iter().map(|h| (h, clock.tick(base))).collect();
    let mut count = 0;
    for entry in entries.iter().filter(|e| ahead(e.change.hlc)) {
        let mut change = entry.change.clone();
        change.hlc = fresh[&change.hlc];
        conn.execute(
            "UPDATE outbox SET change = ?1 WHERE id = ?2",
            params![serde_json::to_string(&change)?, entry.id],
        )?;
        count += 1;
    }
    let mut seq = meta(conn)?.local_seq;
    for ((space, id, field), hlc) in registers {
        let (wall, counter, node) = crate::registers::hlc_cols(fresh[&hlc]);
        seq += 1;
        conn.execute(
            "UPDATE registers SET hlc_wall = ?1, hlc_counter = ?2, hlc_node = ?3, seq = ?4
             WHERE space = ?5 AND id = ?6 AND field = ?7",
            params![wall, counter, node, seq, space, id, field],
        )?;
        count += 1;
    }
    set_local_seq(conn, seq)?;
    let last = clock.last();
    conn.execute(
        "UPDATE meta SET hlc_wall = ?1, hlc_counter = ?2 WHERE id = 1",
        params![last.wall_ms, i64::from(last.counter)],
    )?;
    Ok(count)
}

pub(crate) fn set_local_seq(conn: &Connection, seq: i64) -> StoreResult<()> {
    conn.execute("UPDATE meta SET local_seq = ?1 WHERE id = 1", params![seq])?;
    Ok(())
}

/// Bumps `local_seq` and marks it as a reload point for `changes_since`.
pub(crate) fn mark_reload(conn: &Connection, local_seq: &mut i64) -> StoreResult<()> {
    *local_seq += 1;
    conn.execute(
        "UPDATE meta SET local_seq = ?1, reload_seq = ?1 WHERE id = 1",
        params![*local_seq],
    )?;
    Ok(())
}

pub(crate) fn ensure_space(conn: &Connection, space: SpaceId) -> StoreResult<()> {
    conn.prepare_cached("INSERT OR IGNORE INTO spaces (space, cursor) VALUES (?1, 0)")?
        .execute(params![space.to_string()])?;
    Ok(())
}

pub(crate) fn set_cursor(conn: &Connection, space: SpaceId, cursor: u64) -> StoreResult<()> {
    let cursor = i64::try_from(cursor)
        .map_err(|_| StoreError::Conflict(format!("cursor out of range: {cursor}")))?;
    conn.prepare_cached("UPDATE spaces SET cursor = ?2 WHERE space = ?1")?
        .execute(params![space.to_string(), cursor])?;
    Ok(())
}

pub(crate) fn spaces(conn: &Connection) -> StoreResult<Vec<(SpaceId, u64)>> {
    let mut stmt = conn.prepare_cached("SELECT space, cursor FROM spaces ORDER BY space")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(s, c)| Ok((parse_id(&s)?, c as u64)))
        .collect()
}

pub(crate) fn load_spaces(conn: &Connection) -> StoreResult<BTreeMap<SpaceId, DeviceSpace>> {
    let mut out = BTreeMap::new();
    for (space, cursor) in spaces(conn)? {
        let replica = registers::load_replica(conn, space)?;
        out.insert(space, DeviceSpace { cursor, replica });
    }
    Ok(out)
}

pub(crate) fn queue(conn: &Connection, space: SpaceId, change: &Change) -> StoreResult<()> {
    let json = serde_json::to_string(change)?;
    conn.prepare_cached("INSERT INTO outbox (space, change) VALUES (?1, ?2)")?
        .execute(params![space.to_string(), json])?;
    Ok(())
}

pub(crate) fn outbox(conn: &Connection, limit: usize) -> StoreResult<Vec<OutboxEntry>> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt =
        conn.prepare_cached("SELECT id, space, change FROM outbox ORDER BY id LIMIT ?1")?;
    let mut rows = stmt.query(params![limit])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let space: String = r.get(1)?;
        let json: String = r.get(2)?;
        out.push(OutboxEntry {
            id,
            space: parse_id(&space)?,
            change: serde_json::from_str(&json)?,
        });
    }
    Ok(out)
}

pub(crate) fn outbox_len(conn: &Connection) -> StoreResult<usize> {
    let n: i64 = conn.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))?;
    Ok(n as usize)
}

/// How many entities the outbox holds changes for (what a user calls
/// "changes waiting": one capture is one, not one per register).
pub(crate) fn outbox_items(conn: &Connection) -> StoreResult<usize> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM (SELECT DISTINCT space, json_extract(change, '$.id') FROM outbox)",
        [],
        |r| r.get(0),
    )?;
    Ok(n as usize)
}

/// Queues every register of every space (a full re-send after a new server
/// id); returns how many changes it queued.
pub(crate) fn enqueue_full_state(conn: &Connection) -> StoreResult<usize> {
    let mut n = 0;
    for (space, _) in spaces(conn)? {
        for change in registers::load_replica(conn, space)?.to_changes() {
            queue(conn, space, &change)?;
            n += 1;
        }
    }
    Ok(n)
}

/// One line of an outbox export: the space and the discarded change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedChange {
    pub space: SpaceId,
    pub change: Change,
}

/// Writes the whole outbox to a new JSON-lines file in `dir` (created if
/// missing) and syncs it to disk. `None` when the outbox is empty.
pub(crate) fn export_outbox(
    conn: &Connection,
    dir: &Path,
    dataset_id: &str,
) -> StoreResult<Option<(PathBuf, usize)>> {
    let entries = outbox(conn, usize::MAX)?;
    let (Some(first), Some(last)) = (entries.first(), entries.last()) else {
        return Ok(None);
    };
    let io = |e: std::io::Error| StoreError::Sqlite(format!("exporting the outbox: {e}"));
    std::fs::create_dir_all(dir).map_err(io)?;
    let tag = if dataset_id.is_empty() {
        "none"
    } else {
        dataset_id
    };
    let stem = format!("iwilldo-unsynced-{tag}-{}-{}", first.id, last.id);
    let mut path = dir.join(format!("{stem}.jsonl"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{stem}-{n}.jsonl"));
    }
    let mut body = String::new();
    for e in &entries {
        body.push_str(&serde_json::to_string(&ExportedChange {
            space: e.space,
            change: e.change.clone(),
        })?);
        body.push('\n');
    }
    let mut file = std::fs::File::create_new(&path).map_err(io)?;
    file.write_all(body.as_bytes()).map_err(io)?;
    file.sync_all().map_err(io)?;
    Ok(Some((path, entries.len())))
}

/// Forgets one space: registers, kinds, cursor and its outbox entries.
pub(crate) fn drop_space(conn: &Connection, space: SpaceId) -> StoreResult<()> {
    registers::drop_space(conn, space)?;
    let s = space.to_string();
    conn.execute("DELETE FROM outbox WHERE space = ?1", params![s])?;
    conn.execute("DELETE FROM spaces WHERE space = ?1", params![s])?;
    Ok(())
}

/// Forgets every space and the outbox.
pub(crate) fn clear_replica(conn: &Connection) -> StoreResult<()> {
    conn.execute_batch(
        "DELETE FROM registers; DELETE FROM entities; DELETE FROM outbox; DELETE FROM spaces;",
    )?;
    Ok(())
}

pub(crate) struct ServerOwned {
    pub memberships: Vec<SpaceInfo>,
    pub profiles: Vec<MemberProfile>,
    pub agents: Vec<AgentProfile>,
}

pub(crate) fn server_owned(conn: &Connection) -> StoreResult<ServerOwned> {
    let (m, p, a): (String, String, String) = conn.query_row(
        "SELECT memberships, profiles, agents FROM meta WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(ServerOwned {
        memberships: serde_json::from_str(&m)?,
        profiles: serde_json::from_str(&p)?,
        agents: serde_json::from_str(&a)?,
    })
}

/// Stores the response's server-owned data; returns whether it changed.
pub(crate) fn store_server_owned(
    conn: &Connection,
    memberships: &[SpaceInfo],
    profiles: &[MemberProfile],
    agents: &[AgentProfile],
) -> StoreResult<bool> {
    let new = (
        serde_json::to_string(memberships)?,
        serde_json::to_string(profiles)?,
        serde_json::to_string(agents)?,
    );
    let old: (String, String, String) = conn.query_row(
        "SELECT memberships, profiles, agents FROM meta WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if old == new {
        return Ok(false);
    }
    conn.execute(
        "UPDATE meta SET memberships = ?1, profiles = ?2, agents = ?3 WHERE id = 1",
        params![new.0, new.1, new.2],
    )?;
    Ok(true)
}

pub(crate) fn prefs(conn: &Connection) -> StoreResult<BTreeMap<String, String>> {
    let mut stmt = conn.prepare_cached("SELECT key, value FROM prefs ORDER BY key")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    Ok(rows)
}

pub(crate) fn pref(conn: &Connection, key: &str) -> StoreResult<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM prefs WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

/// Merges `changes` into `space` as local writes (the caller has refused
/// kind conflicts): winners take the next `local_seq`s, and everything but
/// writes to tombstoned ids is queued.
pub(crate) fn merge_local(
    conn: &Connection,
    space: SpaceId,
    changes: &[Change],
    local_seq: &mut i64,
) -> StoreResult<()> {
    ensure_space(conn, space)?;
    for change in changes {
        if registers::merge(conn, space, change, local_seq)? != Applied::Rejected {
            queue(conn, space, change)?;
        }
    }
    Ok(())
}

/// `POST /api/v1/sync` for the stored state: every known space with its
/// cursor, and the oldest `limit` outbox entries.
pub(crate) fn sync_request(
    conn: &Connection,
    limit: usize,
) -> StoreResult<(SyncRequest, Option<i64>)> {
    let m = meta(conn)?;
    let mut spaces: BTreeMap<SpaceId, SpaceSyncRequest> = self::spaces(conn)?
        .into_iter()
        .map(|(space, cursor)| {
            (
                space,
                SpaceSyncRequest {
                    space,
                    cursor,
                    changes: Vec::new(),
                },
            )
        })
        .collect();
    let batch = outbox(conn, limit)?;
    for e in &batch {
        spaces
            .entry(e.space)
            .or_insert_with(|| SpaceSyncRequest {
                space: e.space,
                cursor: 0,
                changes: Vec::new(),
            })
            .changes
            .push(e.change.clone());
    }
    Ok((
        SyncRequest {
            api_version: API_VERSION,
            node: m.node,
            server_id: m.server_id,
            dataset_id: m.dataset_id,
            spaces: spaces.into_values().collect(),
        },
        batch.last().map(|e| e.id),
    ))
}
