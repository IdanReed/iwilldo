//! `iwilldo-migrate`: reads the Ido fork's storage for `iwilldo-server import-wbd`
//! (PLAN.md §3, "Migration from the live Ido").
//!
//! The fork (Will Be Done + OIDC + assignees, `251ba447`) stores everything in
//! SQLite files written by HyperDB: `main-main.sqlite` (accounts, tokens,
//! agents, memberships), one `user-<id>.sqlite` per user (their space list) and
//! one `space-<id>.sqlite` per space (the tasks). Every table is
//! `(id TEXT PRIMARY KEY, data TEXT NOT NULL, <index sort-key BLOBs>)` and the
//! row is the JSON in `data`; see `docs/spikes/s4-old-ido.md`.
//!
//! The reader:
//! - [`hyperdb`] opens one file and lists its tables and raw rows;
//! - [`model`] has typed structs for the entities IWillDo keeps and for the
//!   cut features the legacy archive keeps;
//! - [`dump`] opens a whole dump directory, decodes those tables strictly
//!   (an unknown field is an error, so nothing is silently dropped) and keeps
//!   every other table as raw JSON;
//! - [`legacy`] replays the fork's open-time storage migrations on a space
//!   file that predates them.
//!
//! The import (`docs/migration.md`):
//! - [`import`] maps a dump to [`iwilldo_store::ImportData`]: users, spaces
//!   and members, agents with hashed tokens, and every register as a
//!   `Change` with one import stamp;
//! - [`archive`] writes the cut data (notes, comments, attachments,
//!   mindmaps, times and durations) to the legacy archive;
//! - [`report`] counts what was imported, archived and skipped, with the
//!   warnings;
//! - [`golden`] renders `ImportData` as normalised JSON (goldens, dry runs).

pub mod archive;
pub mod dump;
pub mod golden;
pub mod hyperdb;
pub mod import;
pub mod legacy;
pub mod model;
pub mod report;

pub use archive::Archive;
pub use dump::{MainDb, SpaceDb, UserDb, WbdDump};
pub use hyperdb::{HyperDbFile, RawRow, TableInfo};
pub use import::{ImportOptions, Migration, migrate};
pub use report::Report;

use std::fmt;
use std::path::PathBuf;

/// Everything that can go wrong reading a dump. Each variant names the file,
/// and decoding errors also name the table and row.
#[derive(Debug)]
pub enum Error {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Sqlite {
        path: PathBuf,
        source: rusqlite::Error,
    },
    /// A `-wal` file sits next to the database: its last writes may not be in
    /// the main file. Dump with `old-ido dump` (or checkpoint) first.
    UncheckpointedWal(PathBuf),
    /// The directory has no `main-main.sqlite` (directly or under `db/`).
    NotADump(PathBuf),
    /// A row's `id` column differs from the `id` in its JSON.
    IdMismatch {
        path: PathBuf,
        table: String,
        id: String,
        data_id: Option<String>,
    },
    /// A row's `data` is not JSON.
    Json {
        path: PathBuf,
        table: String,
        id: String,
        source: serde_json::Error,
    },
    /// A row of a kept table doesn't match its typed struct (an unknown or
    /// missing field, or a wrong type).
    Decode {
        path: PathBuf,
        table: String,
        id: String,
        source: serde_json::Error,
    },
    /// A row's `type` discriminator isn't the one its table holds.
    WrongType {
        path: PathBuf,
        table: String,
        id: String,
        expected: &'static str,
        found: Option<String>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Sqlite { path, source } => write!(f, "{}: {source}", path.display()),
            Error::UncheckpointedWal(path) => write!(
                f,
                "{}: has a -wal file; dump it with `old-ido dump` or checkpoint it first",
                path.display()
            ),
            Error::NotADump(path) => write!(
                f,
                "{}: no main-main.sqlite here or under db/; not a fork storage dump",
                path.display()
            ),
            Error::IdMismatch {
                path,
                table,
                id,
                data_id,
            } => write!(f, "{} {table} {id}: data.id is {data_id:?}", path.display()),
            Error::Json {
                path,
                table,
                id,
                source,
            } => write!(
                f,
                "{} {table} {id}: data is not JSON: {source}",
                path.display()
            ),
            Error::Decode {
                path,
                table,
                id,
                source,
            } => write!(f, "{} {table} {id}: {source}", path.display()),
            Error::WrongType {
                path,
                table,
                id,
                expected,
                found,
            } => write!(
                f,
                "{} {table} {id}: type is {found:?}, expected {expected:?}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            Error::Sqlite { source, .. } => Some(source),
            Error::Json { source, .. } | Error::Decode { source, .. } => Some(source),
            _ => None,
        }
    }
}
