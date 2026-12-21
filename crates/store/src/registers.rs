//! LWW registers in SQL, shared by the device and server schemas (both have
//! the same `entities` and `registers` tables, keyed by space).
//!
//! [`merge`] is `SpaceReplica::apply` over the tables, rule for rule: the
//! kind check, final tombstones that drop their entity's other registers,
//! and `iwilldo_sync::wins`. Loading the tables into a fresh `SpaceReplica`
//! therefore gives the same state as applying the changes in memory.
//! HLCs are compared in Rust (the stored node is a bit-cast `u64`).

use std::collections::BTreeMap;

use iwilldo_domain::ids::{inbox_project_id, inbox_section_id};
use iwilldo_domain::{Field, Id, Kind, ProjectField, SectionField, SpaceId};
use iwilldo_sync::{Applied, Change, Hlc, InvalidChange, Register, SpaceReplica, wins};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{StoreError, StoreResult};

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        StoreError::Sqlite(format!("stored JSON: {e}"))
    }
}

pub(crate) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Folder => "folder",
        Kind::Project => "project",
        Kind::Section => "section",
        Kind::Task => "task",
        Kind::Checklist => "checklist",
        Kind::Template => "template",
    }
}

pub(crate) fn hlc_from_row(wall: i64, counter: i64, node: i64) -> StoreResult<Hlc> {
    let counter = u32::try_from(counter)
        .map_err(|_| StoreError::Sqlite(format!("HLC counter out of range: {counter}")))?;
    Ok(Hlc {
        wall_ms: wall,
        counter,
        node: node as u64,
    })
}

pub(crate) fn hlc_cols(hlc: Hlc) -> (i64, i64, i64) {
    (hlc.wall_ms, i64::from(hlc.counter), hlc.node as i64)
}

pub(crate) fn parse_id(s: &str) -> StoreResult<Id> {
    s.parse()
        .map_err(|e| StoreError::Sqlite(format!("stored id {s:?}: {e}")))
}

/// The id's kind and tombstone flag, if any register of it was written.
fn entity(conn: &Connection, space: &str, id: &str) -> StoreResult<Option<(String, bool)>> {
    Ok(conn
        .prepare_cached("SELECT kind, deleted FROM entities WHERE space = ?1 AND id = ?2")?
        .query_row(params![space, id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
        })
        .optional()?)
}

pub(crate) fn kind_conflict_error(change: &Change, existing: &str) -> InvalidChange {
    InvalidChange {
        id: change.id,
        field: change.field.key().as_string(),
        reason: format!(
            "the id is a {existing}, not a {}",
            kind_name(change.field.kind())
        ),
    }
}

/// The stored kind of `id` in `space`, if any.
pub(crate) fn kind_of(conn: &Connection, space: SpaceId, id: Id) -> StoreResult<Option<String>> {
    Ok(entity(conn, &space.to_string(), &id.to_string())?.map(|(k, _)| k))
}

/// The inbox project and its section are permanent (review M1 #6): a
/// tombstone for either deterministic id of `space` is invalid on every
/// write path (a sync push, a server-side write, a device's own write), so a
/// buggy or forged request can't remove the Inbox for good. Every other
/// tombstone is accepted from any member (there is no permission model);
/// `SpaceReplica::apply` itself stays generic.
///
/// The inbox's other registers too (F2): the inbox project can't stop being
/// the inbox (`inbox = false`), and its section can't move to another
/// project.
pub(crate) fn check_inbox(space: SpaceId, change: &Change) -> Result<(), InvalidChange> {
    let project = inbox_project_id(space);
    let section = inbox_section_id(space);
    let invalid = |reason: &str| InvalidChange {
        id: change.id,
        field: change.field.key().as_string(),
        reason: reason.into(),
    };
    if (change.id == project || change.id == section) && change.field.deleted_value() == Some(true)
    {
        return Err(invalid("the inbox and its section can't be deleted"));
    }
    match &change.field {
        Field::Project(ProjectField::Inbox(false)) if change.id == project => {
            Err(invalid("the inbox project stays the inbox"))
        }
        Field::Section(SectionField::Project(p)) if change.id == section && *p != project => {
            Err(invalid("the inbox section stays in the inbox"))
        }
        _ => Ok(()),
    }
}

/// Checks that no change gives an id a second kind, against the stored
/// kinds and the batch itself.
pub(crate) fn check_kinds<'a>(
    conn: &Connection,
    batch: impl IntoIterator<Item = (SpaceId, &'a Change)>,
) -> Result<(), CheckError> {
    let mut seen: BTreeMap<(SpaceId, Id), &'static str> = BTreeMap::new();
    for (space, change) in batch {
        let kind = kind_name(change.field.kind());
        let known = match seen.get(&(space, change.id)) {
            Some(k) => Some((*k).to_owned()),
            None => kind_of(conn, space, change.id)?,
        };
        if let Some(k) = known
            && k != kind
        {
            return Err(CheckError::Invalid(kind_conflict_error(change, &k)));
        }
        seen.insert((space, change.id), kind);
    }
    Ok(())
}

pub(crate) enum CheckError {
    Invalid(InvalidChange),
    Store(StoreError),
}

impl From<StoreError> for CheckError {
    fn from(e: StoreError) -> Self {
        CheckError::Store(e)
    }
}

impl From<CheckError> for StoreError {
    fn from(e: CheckError) -> Self {
        match e {
            CheckError::Invalid(e) => StoreError::Invalid(e),
            CheckError::Store(e) => e,
        }
    }
}

/// LWW-merges one change into `space`'s registers. A winning change is
/// stored with seq `*seq + 1` (and `*seq` moves there).
pub(crate) fn merge(
    conn: &Connection,
    space: SpaceId,
    change: &Change,
    seq: &mut i64,
) -> StoreResult<Applied> {
    let space = space.to_string();
    let id = change.id.to_string();
    let kind = kind_name(change.field.kind());
    let tombstone = change.field.deleted_value() == Some(true);
    let existing = entity(conn, &space, &id)?;
    if let Some((k, deleted)) = &existing
        && (k != kind || (*deleted && !tombstone))
    {
        return Ok(Applied::Rejected);
    }
    let key = change.field.key().as_string();
    let current = conn
        .prepare_cached(
            "SELECT value, hlc_wall, hlc_counter, hlc_node FROM registers
             WHERE space = ?1 AND id = ?2 AND field = ?3",
        )?
        .query_row(params![space, id, key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .optional()?;
    let new = Register {
        field: change.field.clone(),
        hlc: change.hlc,
    };
    if let Some((value, w, c, n)) = current {
        let old = Register {
            field: serde_json::from_str::<Field>(&value)?,
            hlc: hlc_from_row(w, c, n)?,
        };
        if !wins(&new, &old) {
            return Ok(Applied::Lost);
        }
    }
    *seq += 1;
    let (w, c, n) = hlc_cols(change.hlc);
    let value = serde_json::to_string(&change.field)?;
    conn.prepare_cached(
        "INSERT INTO registers (space, id, field, value, hlc_wall, hlc_counter, hlc_node, seq)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (space, id, field) DO UPDATE SET value = excluded.value,
             hlc_wall = excluded.hlc_wall, hlc_counter = excluded.hlc_counter,
             hlc_node = excluded.hlc_node, seq = excluded.seq",
    )?
    .execute(params![space, id, key, value, w, c, n, *seq])?;
    conn.prepare_cached(
        "INSERT INTO entities (space, id, kind, deleted) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (space, id) DO UPDATE SET deleted = max(deleted, excluded.deleted)",
    )?
    .execute(params![space, id, kind, tombstone as i64])?;
    if tombstone {
        conn.prepare_cached("DELETE FROM registers WHERE space = ?1 AND id = ?2 AND field != ?3")?
            .execute(params![space, id, key])?;
    }
    Ok(Applied::Won)
}

/// Decodes one `registers` row (`id, value, hlc_wall, hlc_counter,
/// hlc_node` in columns `first..first + 5`).
pub(crate) fn change_from_row(r: &rusqlite::Row<'_>, first: usize) -> StoreResult<Change> {
    let id: String = r.get(first)?;
    let value: String = r.get(first + 1)?;
    Ok(Change {
        id: parse_id(&id)?,
        field: serde_json::from_str(&value)?,
        hlc: hlc_from_row(r.get(first + 2)?, r.get(first + 3)?, r.get(first + 4)?)?,
    })
}

/// Every register of `space` as a replica.
pub(crate) fn load_replica(conn: &Connection, space: SpaceId) -> StoreResult<SpaceReplica> {
    let mut replica = SpaceReplica::new(space);
    let mut stmt = conn.prepare_cached(
        "SELECT id, value, hlc_wall, hlc_counter, hlc_node FROM registers
         WHERE space = ?1 ORDER BY seq",
    )?;
    let mut rows = stmt.query(params![space.to_string()])?;
    while let Some(r) = rows.next()? {
        let change = change_from_row(r, 0)?;
        if replica.apply(&change) != Applied::Won {
            return Err(StoreError::Sqlite(format!(
                "stored register {} {} does not rebuild",
                change.id,
                change.field.key().as_string()
            )));
        }
    }
    Ok(replica)
}

/// Deletes everything `space` holds in the register tables.
pub(crate) fn drop_space(conn: &Connection, space: SpaceId) -> StoreResult<()> {
    let s = space.to_string();
    conn.execute("DELETE FROM registers WHERE space = ?1", params![s])?;
    conn.execute("DELETE FROM entities WHERE space = ?1", params![s])?;
    Ok(())
}
