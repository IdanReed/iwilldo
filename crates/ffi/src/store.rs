//! The Rust-side handler for `iwilldo_spike_core::Effect::Store` (the M0 spike
//! replica): one SQLite file with a `tasks` table. It runs on the store
//! worker, which owns the connection. M1's `crates/store` (DeviceStore)
//! replaces it behind the same worker.

use std::path::Path;

use iwilldo_spike_core::{ListId, StoreOperation, StoreResult, TaskRow};
use rusqlite::{Connection, params};

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS tasks (
        id    TEXT PRIMARY KEY NOT NULL,
        title TEXT NOT NULL,
        done  INTEGER NOT NULL,
        list  TEXT NOT NULL,
        ord   INTEGER NOT NULL
    );
";

/// The device database, or why it couldn't be opened. An unusable database
/// answers every operation with `StoreResult::Error`; the core then runs
/// unpersisted and shows the error.
pub struct Store {
    db: Result<Connection, String>,
}

impl Store {
    /// Open (creating if needed, parent directories included) the database at
    /// `path`, in WAL mode.
    pub fn open(path: &Path) -> Self {
        let db = (|| -> Result<Connection, String> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            let db = Connection::open(path).map_err(|e| e.to_string())?;
            db.pragma_update(None, "journal_mode", "WAL")
                .map_err(|e| e.to_string())?;
            db.pragma_update(None, "synchronous", "NORMAL")
                .map_err(|e| e.to_string())?;
            db.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
            Ok(db)
        })()
        .map_err(|e| format!("open {}: {e}", path.display()));
        Store { db }
    }

    /// Perform one operation.
    pub fn execute(&mut self, operation: &StoreOperation) -> StoreResult {
        let db = match &mut self.db {
            Ok(db) => db,
            Err(message) => {
                return StoreResult::Error {
                    message: message.clone(),
                };
            }
        };
        let result = match operation {
            StoreOperation::Load => load(db).map(|rows| StoreResult::Loaded { rows }),
            StoreOperation::Put { rows } => put(db, rows).map(|()| StoreResult::Written),
        };
        result.unwrap_or_else(|message| StoreResult::Error { message })
    }
}

fn load(db: &Connection) -> Result<Vec<TaskRow>, String> {
    let mut statement = db
        .prepare("SELECT id, title, done, list, ord FROM tasks ORDER BY list, ord, id")
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, title, done, list, ord) = row.map_err(|e| e.to_string())?;
        let list =
            ListId::parse(&list).ok_or_else(|| format!("task {id}: unknown list {list:?}"))?;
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

fn put(db: &mut Connection, rows: &[TaskRow]) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    {
        let mut upsert = tx
            .prepare_cached(
                "INSERT INTO tasks (id, title, done, list, ord) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                   title = excluded.title, done = excluded.done,
                   list = excluded.list, ord = excluded.ord",
            )
            .map_err(|e| e.to_string())?;
        for row in rows {
            upsert
                .execute(params![
                    row.id,
                    row.title,
                    row.done,
                    row.list.as_str(),
                    row.ord
                ])
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, done: bool, list: ListId, ord: i64) -> TaskRow {
        TaskRow {
            id: id.to_owned(),
            title: format!("title {id}"),
            done,
            list,
            ord,
        }
    }

    fn loaded(result: StoreResult) -> Vec<TaskRow> {
        match result {
            StoreResult::Loaded { rows } => rows,
            other => panic!("expected rows, got {other:?}"),
        }
    }

    #[test]
    fn put_upserts_and_load_returns_every_row_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/dir/iwilldo.db");
        let mut store = Store::open(&path);
        assert!(loaded(store.execute(&StoreOperation::Load)).is_empty());

        let a = row("a", false, ListId::Inbox, 0);
        let b = row("b", false, ListId::Today, 0);
        assert_eq!(
            store.execute(&StoreOperation::Put {
                rows: vec![a.clone(), b.clone()]
            }),
            StoreResult::Written
        );
        // An upsert by id: moved and done.
        let a2 = TaskRow {
            done: true,
            list: ListId::Today,
            ord: 1,
            ..a
        };
        store.execute(&StoreOperation::Put {
            rows: vec![a2.clone()],
        });
        drop(store);

        let mut reopened = Store::open(&path);
        let mut rows = loaded(reopened.execute(&StoreOperation::Load));
        rows.sort_by(|x, y| x.id.cmp(&y.id));
        assert_eq!(rows, [a2, b]);
    }

    #[test]
    fn the_database_is_in_wal_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iwilldo.db");
        let store = Store::open(&path);
        let mode: String = store
            .db
            .as_ref()
            .unwrap()
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn a_put_is_one_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iwilldo.db");
        let mut store = Store::open(&path);
        store.execute(&StoreOperation::Put {
            rows: vec![row("keep", false, ListId::Inbox, 0)],
        });
        // A trigger refuses the second row of the batch: the first must roll
        // back with it.
        store
            .db
            .as_ref()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON tasks WHEN NEW.id = 'bad'
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        let result = store.execute(&StoreOperation::Put {
            rows: vec![
                row("first", false, ListId::Inbox, 1),
                row("bad", false, ListId::Inbox, 2),
            ],
        });
        assert!(
            matches!(&result, StoreResult::Error { message } if message.contains("refused")),
            "{result:?}"
        );
        let ids: Vec<String> = loaded(store.execute(&StoreOperation::Load))
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, ["keep"]);
    }

    #[test]
    fn unopenable_store_answers_errors() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the database file should be.
        let mut store = Store::open(dir.path());
        assert!(matches!(
            store.execute(&StoreOperation::Load),
            StoreResult::Error { .. }
        ));
        assert!(matches!(
            store.execute(&StoreOperation::Put { rows: vec![] }),
            StoreResult::Error { .. }
        ));
    }
}
