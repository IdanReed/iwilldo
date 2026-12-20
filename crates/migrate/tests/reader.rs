//! The reader's strictness on hand-made HyperDB files: nothing it doesn't
//! understand passes silently.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use iwilldo_migrate::model::{Assignee, Task};
use iwilldo_migrate::{Error, HyperDbFile, WbdDump};
use rusqlite::Connection;
use serde_json::{Value, json};

/// A fresh directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "iwilldo-migrate-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes a HyperDB-shaped file: `table → [(id, data)]`.
fn write_db(path: &Path, tables: &[(&str, Vec<(&str, Value)>)]) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE _hyperdb_schema_metadata (table_name TEXT PRIMARY KEY, signature TEXT NOT NULL, verified_schema_version INTEGER NOT NULL);",
    )
    .unwrap();
    for (table, rows) in tables {
        conn.execute_batch(&format!(
            "CREATE TABLE {table} (id TEXT PRIMARY KEY, data TEXT NOT NULL, idx_byIds_sort_key_v2 BLOB);"
        ))
        .unwrap();
        for (id, data) in rows {
            conn.execute(
                &format!("INSERT INTO {table} (id, data) VALUES (?1, ?2)"),
                (id, data.to_string()),
            )
            .unwrap();
        }
    }
}

fn task(id: &str, extra: Value) -> Value {
    let mut task = json!({
        "type": "task", "id": id, "title": "T", "state": "todo",
        "projectSectionId": "s", "orderToken": "a0", "lastToggledAt": 1, "createdAt": 1,
        "templateId": null, "templateDate": null
    });
    task.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    task
}

fn space_dump(rows: Vec<(&str, Value)>) -> (TempDir, Result<WbdDump, Error>) {
    let dir = TempDir::new();
    let db = dir.0.join("db");
    std::fs::create_dir_all(&db).unwrap();
    write_db(&db.join("main-main.sqlite"), &[("users", vec![])]);
    write_db(&db.join("space-s1.sqlite"), &[("tasks", rows)]);
    let dump = WbdDump::open(&dir.0);
    (dir, dump)
}

#[test]
fn assignee_has_three_states() {
    let (_dir, dump) = space_dump(vec![
        ("a", task("a", json!({}))),
        ("b", task("b", json!({ "assignee": null }))),
        ("c", task("c", json!({ "assignee": "u1" }))),
    ]);
    let dump = dump.unwrap();
    let tasks: &[Task] = &dump.spaces[0].tasks;
    assert_eq!(tasks[0].assignee, Assignee::Unset);
    assert_eq!(tasks[1].assignee, Assignee::Anyone);
    assert_eq!(tasks[2].assignee, Assignee::Member("u1".into()));
}

#[test]
fn an_unknown_field_is_an_error() {
    let (_dir, dump) = space_dump(vec![("a", task("a", json!({ "dueDate": "2026-01-01" })))]);
    match dump {
        Err(Error::Decode {
            table, id, source, ..
        }) => {
            assert_eq!((table.as_str(), id.as_str()), ("tasks", "a"));
            assert!(source.to_string().contains("dueDate"), "{source}");
        }
        other => panic!("expected a decode error, got {other:?}"),
    }
}

#[test]
fn a_wrong_type_tag_is_an_error() {
    let (_dir, dump) = space_dump(vec![("a", task("a", json!({ "type": "note" })))]);
    assert!(
        matches!(
            dump,
            Err(Error::WrongType {
                expected: "task",
                ..
            })
        ),
        "{dump:?}"
    );
}

#[test]
fn a_row_whose_data_id_differs_is_an_error() {
    let (_dir, dump) = space_dump(vec![("a", task("b", json!({})))]);
    assert!(matches!(dump, Err(Error::IdMismatch { .. })), "{dump:?}");
}

#[test]
fn unknown_tables_are_kept_raw_and_missing_ones_read_empty() {
    let dir = TempDir::new();
    write_db(
        &dir.0.join("main-main.sqlite"),
        &[("future_table", vec![("x", json!({ "id": "x", "n": 1 }))])],
    );
    let dump = WbdDump::open(&dir.0).unwrap();
    assert!(dump.main.users.is_empty());
    assert_eq!(dump.main.raw["future_table"][0].data["n"], 1);
    assert_eq!(dump.rows_read()["main-main.sqlite"]["future_table"], 1);
}

#[test]
fn a_file_with_a_wal_is_refused() {
    let dir = TempDir::new();
    let path = dir.0.join("main-main.sqlite");
    write_db(&path, &[("users", vec![])]);
    std::fs::write(dir.0.join("main-main.sqlite-wal"), b"not checkpointed").unwrap();
    assert!(matches!(
        HyperDbFile::open(&path),
        Err(Error::UncheckpointedWal(_))
    ));
    assert!(matches!(
        WbdDump::open(&dir.0),
        Err(Error::UncheckpointedWal(_))
    ));
}

#[test]
fn a_directory_without_main_is_not_a_dump() {
    let dir = TempDir::new();
    assert!(matches!(WbdDump::open(&dir.0), Err(Error::NotADump(_))));
}

#[test]
fn a_trash_snapshot_that_does_not_decode_is_an_error() {
    let dir = TempDir::new();
    let db = dir.0.join("db");
    std::fs::create_dir_all(&db).unwrap();
    write_db(&db.join("main-main.sqlite"), &[]);
    let snapshot = json!({ "task": task("t", json!({ "surprise": true })), "checklistItems": [],
                           "dailyEntry": null, "stashEntry": null });
    write_db(
        &db.join("space-s1.sqlite"),
        &[(
            "trashed_tasks",
            vec![(
                "t",
                json!({ "type": "trashedTask", "id": "t", "trashedAt": 1, "snapshot": snapshot.to_string() }),
            )],
        )],
    );
    assert!(
        matches!(WbdDump::open(&dir.0), Err(Error::Decode { table, .. }) if table == "trashed_tasks")
    );
}
