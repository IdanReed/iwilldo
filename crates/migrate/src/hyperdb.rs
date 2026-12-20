//! One HyperDB SQLite file.
//!
//! HyperDB (`@will-be-done/hyperdb` 0.15) creates each table as
//! `CREATE TABLE <name> (id TEXT PRIMARY KEY, data TEXT NOT NULL,
//! idx_<index>_sort_key_v2 BLOB, …)`. The row is the JSON in `data`; the BLOB
//! columns are index sort keys derived from it, so the reader ignores them.
//! `_hyperdb_schema_metadata(table_name, signature, verified_schema_version)`
//! records each table's index layout and is the only table without `data`.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::Error;

/// HyperDB's own bookkeeping table (no `data` column).
pub const SCHEMA_METADATA_TABLE: &str = "_hyperdb_schema_metadata";

/// A row as stored: the primary key and the parsed `data` JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct RawRow {
    pub id: String,
    pub data: Value,
}

/// A table and its row count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    pub name: String,
    pub rows: u64,
    /// Whether it is a HyperDB row table (`id` + `data` columns).
    pub has_rows: bool,
}

/// A read-only connection to one file.
pub struct HyperDbFile {
    path: PathBuf,
    conn: Connection,
}

impl HyperDbFile {
    /// Opens `path` read-only. Refuses a file with a non-empty `-wal` next to
    /// it, whose newest writes might be missing from the main file.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let wal = PathBuf::from(wal);
        if let Ok(meta) = std::fs::metadata(&wal)
            && meta.len() > 0
        {
            return Err(Error::UncheckpointedWal(path.to_path_buf()));
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|source| sql_error(path, source))?;
        // Opening is lazy; touch the schema so a non-database fails here.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(|source| sql_error(path, source))?;
        Ok(Self {
            path: path.to_path_buf(),
            conn,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every table, sorted by name, with its row count.
    pub fn tables(&self) -> Result<Vec<TableInfo>, Error> {
        let names: Vec<String> = self
            .query(
                "SELECT name FROM sqlite_master WHERE type = 'table' \
                 AND name NOT LIKE 'sqlite_%' ORDER BY name",
                |row| row.get(0),
            )?
            .into_iter()
            .collect();
        names
            .into_iter()
            .map(|name| {
                let columns: Vec<String> = self
                    .query(&format!("PRAGMA table_info({})", quote(&name)), |row| {
                        row.get(1)
                    })?;
                let has_rows =
                    columns.iter().any(|c| c == "id") && columns.iter().any(|c| c == "data");
                let rows = self
                    .conn
                    .query_row(
                        &format!("SELECT count(*) FROM {}", quote(&name)),
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|source| sql_error(&self.path, source))?;
                Ok(TableInfo {
                    name,
                    rows: u64::try_from(rows).unwrap_or(0),
                    has_rows,
                })
            })
            .collect()
    }

    /// The rows of a HyperDB table, ordered by id, with `data` parsed. A row
    /// whose `data.id` differs from its key is an error (except tables keyed
    /// otherwise, which HyperDB never writes).
    pub fn rows(&self, table: &str) -> Result<Vec<RawRow>, Error> {
        let pairs: Vec<(String, String)> = self.query(
            &format!("SELECT id, data FROM {} ORDER BY id", quote(table)),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        pairs
            .into_iter()
            .map(|(id, text)| {
                let data: Value = serde_json::from_str(&text).map_err(|source| Error::Json {
                    path: self.path.clone(),
                    table: table.to_owned(),
                    id: id.clone(),
                    source,
                })?;
                let data_id = data.get("id").and_then(Value::as_str);
                if data_id != Some(id.as_str()) {
                    return Err(Error::IdMismatch {
                        path: self.path.clone(),
                        table: table.to_owned(),
                        id,
                        data_id: data_id.map(str::to_owned),
                    });
                }
                Ok(RawRow { id, data })
            })
            .collect()
    }

    /// `_hyperdb_schema_metadata`: table name → its parsed signature.
    pub fn schema_signatures(&self) -> Result<Vec<(String, Value)>, Error> {
        let has_table: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [SCHEMA_METADATA_TABLE],
                |row| row.get(0),
            )
            .map_err(|source| sql_error(&self.path, source))?;
        if has_table == 0 {
            return Ok(Vec::new());
        }
        let pairs: Vec<(String, String)> = self.query(
            &format!(
                "SELECT table_name, signature FROM {} ORDER BY table_name",
                quote(SCHEMA_METADATA_TABLE)
            ),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(pairs
            .into_iter()
            .map(|(name, sig)| {
                let value = serde_json::from_str(&sig).unwrap_or(Value::String(sig));
                (name, value)
            })
            .collect())
    }

    fn query<T>(
        &self,
        sql: &str,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, Error> {
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|source| sql_error(&self.path, source))?;
        stmt.query_map([], map)
            .and_then(|rows| rows.collect())
            .map_err(|source| sql_error(&self.path, source))
    }
}

fn sql_error(path: &Path, source: rusqlite::Error) -> Error {
    Error::Sqlite {
        path: path.to_path_buf(),
        source,
    }
}

/// SQLite identifier quoting (table names come from `sqlite_master`).
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
