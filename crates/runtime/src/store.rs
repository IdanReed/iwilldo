//! The device replica on rusqlite: the core's `Store` effect.
//!
//! One connection per process, owned by the store worker thread. WAL mode
//! with a `busy_timeout` lets several processes share the file; writes take
//! the write lock up front (`BEGIN IMMEDIATE`) so two writers wait for each
//! other instead of failing a lock upgrade.
//!
//! `PRAGMA data_version` changes for a connection only when *another*
//! connection commits, which is how the watcher tells other processes'
//! writes from our own.

use std::{path::Path, time::Duration};

use iwilldo_spike_core::{ListId, StoreOperation, StoreResult, TaskRow};
use rusqlite::{Connection, TransactionBehavior, params};

/// How long a statement waits for another process's lock before failing.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS tasks (
    id    TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    done  INTEGER NOT NULL,
    list  TEXT NOT NULL,
    ord   INTEGER NOT NULL
)";

pub struct Store {
    conn: Connection,
    data_version: i64,
}

impl Store {
    /// Opens (creating if needed, parent directories included) the replica at
    /// `path`.
    ///
    /// # Errors
    /// If the directory or database can't be created or opened.
    pub fn open(path: &Path) -> rusqlite::Result<Store> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| {
                rusqlite::Error::InvalidPath(format!("{}: {e}", dir.display()).into())
            })?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(rusqlite::Error::InvalidQuery);
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        let data_version = read_data_version(&conn)?;
        Ok(Store { conn, data_version })
    }

    /// Performs one `Store` request.
    pub fn execute(&mut self, operation: &StoreOperation) -> StoreResult {
        let result = match operation {
            StoreOperation::Load => self.load().map(|rows| StoreResult::Loaded { rows }),
            StoreOperation::Put { rows } => self.put(rows).map(|()| StoreResult::Written),
        };
        result.unwrap_or_else(|e| StoreResult::Error {
            message: e.to_string(),
        })
    }

    /// True if another connection (another process, or another runtime in
    /// this one) committed since the last call.
    ///
    /// # Errors
    /// If the database can't be read.
    pub fn foreign_commit(&mut self) -> rusqlite::Result<bool> {
        let version = read_data_version(&self.conn)?;
        let changed = version != self.data_version;
        self.data_version = version;
        Ok(changed)
    }

    fn load(&mut self) -> Result<Vec<TaskRow>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, title, done, list, ord FROM tasks")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, done, list, ord) = row?;
            let list = ListId::parse(&list).ok_or(StoreError::UnknownList(list))?;
            out.push(TaskRow {
                id,
                title,
                done,
                list,
                ord,
            });
        }
        Ok(out)
    }

    fn put(&mut self, rows: &[TaskRow]) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO tasks (id, title, done, list, ord) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                   title = excluded.title, done = excluded.done,
                   list = excluded.list, ord = excluded.ord",
            )?;
            for row in rows {
                stmt.execute(params![
                    row.id,
                    row.title,
                    row.done,
                    row.list.as_str(),
                    row.ord
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

fn read_data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA data_version", [], |row| row.get(0))
}

#[derive(Debug, thiserror::Error)]
enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("replica row has unknown list {0:?}")]
    UnknownList(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, list: ListId, ord: i64) -> TaskRow {
        TaskRow {
            id: id.to_owned(),
            title: format!("task {id}"),
            done: false,
            list,
            ord,
        }
    }

    #[test]
    fn put_then_load_round_trips_and_upserts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("p/replica.db")).unwrap();
        let mut a = row("a", ListId::Inbox, 0);
        let b = row("b", ListId::Today, 0);
        assert_eq!(
            store.execute(&StoreOperation::Put {
                rows: vec![a.clone(), b.clone()]
            }),
            StoreResult::Written
        );
        a.done = true;
        a.list = ListId::Today;
        a.ord = 1;
        store.execute(&StoreOperation::Put {
            rows: vec![a.clone()],
        });
        let StoreResult::Loaded { mut rows } = store.execute(&StoreOperation::Load) else {
            panic!("load failed");
        };
        rows.sort_by(|x, y| x.id.cmp(&y.id));
        assert_eq!(rows, vec![a, b]);
    }

    #[test]
    fn data_version_tells_foreign_commits_from_our_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("replica.db");
        let mut ours = Store::open(&path).unwrap();
        let mut theirs = Store::open(&path).unwrap();
        assert!(!ours.foreign_commit().unwrap());

        ours.execute(&StoreOperation::Put {
            rows: vec![row("mine", ListId::Inbox, 0)],
        });
        assert!(!ours.foreign_commit().unwrap(), "our own commit");
        assert!(theirs.foreign_commit().unwrap(), "seen from the other side");

        theirs.execute(&StoreOperation::Put {
            rows: vec![row("theirs", ListId::Inbox, 1)],
        });
        assert!(ours.foreign_commit().unwrap());
        assert!(!ours.foreign_commit().unwrap(), "reported once");
    }

    #[test]
    fn unknown_list_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("replica.db");
        let mut store = Store::open(&path).unwrap();
        store
            .conn
            .execute("INSERT INTO tasks VALUES ('x', 't', 0, 'someday', 0)", [])
            .unwrap();
        assert!(matches!(
            store.execute(&StoreOperation::Load),
            StoreResult::Error { message } if message.contains("someday")
        ));
    }
}
