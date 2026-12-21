//! Connection setup and `PRAGMA user_version` migrations (copied from
//! Idid's `habits-store`, adapted).
//!
//! Each database kind (device, server) has its own `application_id`, so a
//! device file is never opened as a server database or the other way round,
//! and its own ordered list of migrations. Migration `i` (0-based) moves the
//! schema from `user_version = i` to `i + 1` inside one transaction.

use std::time::Duration;

use rusqlite::{Connection, TransactionBehavior};

use crate::{StoreError, StoreResult};

/// Which database a connection holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Device,
    Server,
}

const DEVICE_MIGRATIONS: &[&str] = &[include_str!("sql/device_v1.sql")];
const SERVER_MIGRATIONS: &[&str] = &[include_str!("sql/server_v1.sql")];

/// How long a writer waits for another connection's lock (the shared
/// desktop replica has several processes on one file).
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

impl Kind {
    /// `PRAGMA application_id`: "IWDV" / "IWSV".
    fn application_id(self) -> i32 {
        match self {
            Kind::Device => 0x4957_4456,
            Kind::Server => 0x4957_5356,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Device => "device",
            Kind::Server => "server",
        }
    }

    const fn migrations(self) -> &'static [&'static str] {
        match self {
            Kind::Device => DEVICE_MIGRATIONS,
            Kind::Server => SERVER_MIGRATIONS,
        }
    }

    /// Device commits survive an app crash; the server's must also survive
    /// power loss, because a 2xx sync response promises durability.
    fn synchronous(self) -> &'static str {
        match self {
            Kind::Device => "NORMAL",
            Kind::Server => "FULL",
        }
    }
}

/// Latest schema version for `kind`.
pub(crate) const fn latest_version(kind: Kind) -> i64 {
    kind.migrations().len() as i64
}

/// Pragmas, kind check and migrations. `file` is false for in-memory
/// databases (WAL does not apply to them).
pub(crate) fn prepare(conn: &mut Connection, kind: Kind, file: bool) -> StoreResult<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.execute_batch(&format!(
        "PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA synchronous = {};",
        kind.synchronous()
    ))?;
    if file {
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Sqlite(format!(
                "could not enable WAL (journal_mode is {mode})"
            )));
        }
    }
    migrate(conn, kind)
}

fn migrate(conn: &mut Connection, kind: Kind) -> StoreResult<()> {
    // Exclusive: two processes opening a fresh shared replica at once must
    // not both run the first migration.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Exclusive)?;
    let app_id: i32 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if app_id != kind.application_id() && (app_id != 0 || version != 0) {
        return Err(StoreError::Conflict(format!(
            "not an IWillDo {} database (application_id {app_id:#x}, user_version {version})",
            kind.name()
        )));
    }
    let migrations = kind.migrations();
    if version > migrations.len() as i64 {
        return Err(StoreError::TooNew(version));
    }
    for (i, sql) in migrations.iter().enumerate().skip(version as usize) {
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!(
            "PRAGMA application_id = {}; PRAGMA user_version = {};",
            kind.application_id(),
            i + 1
        ))?;
    }
    tx.commit()?;
    Ok(())
}
