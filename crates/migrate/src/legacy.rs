//! The fork's open-time storage migrations (`docs/fork/data-model.md` §1.4),
//! replayed on a space file the fork server hasn't opened since they were
//! added.
//!
//! The fork runs three rewrites when it opens a space whose
//! `space_migrations` table lacks their ids
//! (`apps/slices/src/space/spaceStorageMigrations.ts`):
//!
//! 1. `project-section-storage-v1`: `project_categories` rows become
//!    `project_sections` (type `projectSection`) unless a section with that
//!    id exists, and tasks and templates move `projectCategoryId` to
//!    `projectSectionId` (`projectSectionStorageMigration.ts`).
//! 2. `entry-storage-v1`: `task_projections` / `stash_projections` rows
//!    become `daily_entries` / `stash_entries` (types `dailyEntry` /
//!    `stashEntry`) unless an entry with that id exists. A legacy entry's id
//!    was its task's id (`entryStorageMigration.ts`).
//! 3. `entry-identity-v2`: entries without `taskId` get
//!    `id = uuidv5("<dailyEntry|stashEntry>-identity-v2/<old id>", space)` and
//!    `taskId = <old id>`.
//!
//! The importer applies each rewrite exactly when the fork would, i.e. only
//! when its marker is missing: the fork leaves the legacy tables in place
//! after migrating, so replaying a rewrite on a migrated space would bring
//! back sections and entries deleted since. The sync bookkeeping the fork
//! also rewrites (`changes`) is not imported, so it is left alone.

use std::collections::{BTreeMap, BTreeSet};

use iwilldo_domain::Id;
use serde_json::Value;

use crate::hyperdb::RawRow;

pub const PROJECT_SECTION_STORAGE: &str = "project-section-storage-v1";
pub const ENTRY_STORAGE: &str = "entry-storage-v1";
pub const ENTRY_IDENTITY: &str = "entry-identity-v2";

/// The tables the rewrites read: the legacy ones are kept raw by the reader.
pub const LEGACY_SECTIONS: &str = "project_categories";
pub const LEGACY_DAILY_ENTRIES: &str = "task_projections";
pub const LEGACY_STASH_ENTRIES: &str = "stash_projections";
pub const SPACE_MIGRATIONS: &str = "space_migrations";

/// What was rewritten, for the import report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// The migration ids that were missing (and so replayed), in order.
    pub migrations: Vec<&'static str>,
    pub sections_from_categories: usize,
    pub items_rehomed: usize,
    pub daily_entries_from_projections: usize,
    pub stash_entries_from_projections: usize,
    pub entries_reidentified: usize,
}

impl Applied {
    pub fn is_empty(&self) -> bool {
        self.migrations.is_empty()
    }
}

/// Replays the missing rewrites on one space's rows, keyed by table name.
/// `space` is the space id, the uuidv5 namespace of the identity rewrite.
pub fn migrate_space(space: &str, tables: &mut BTreeMap<String, Vec<RawRow>>) -> Applied {
    let applied_ids: BTreeSet<String> = tables
        .get(SPACE_MIGRATIONS)
        .map(|rows| rows.iter().map(|r| r.id.clone()).collect())
        .unwrap_or_default();
    let mut out = Applied::default();

    if !applied_ids.contains(PROJECT_SECTION_STORAGE) {
        out.migrations.push(PROJECT_SECTION_STORAGE);
        out.sections_from_categories = copy_missing(
            tables,
            LEGACY_SECTIONS,
            "project_sections",
            "projectSection",
        );
        for table in ["tasks", "task_templates"] {
            for row in tables.get_mut(table).into_iter().flatten() {
                if move_property(&mut row.data, "projectCategoryId", "projectSectionId") {
                    out.items_rehomed += 1;
                }
            }
        }
    }

    if !applied_ids.contains(ENTRY_STORAGE) {
        out.migrations.push(ENTRY_STORAGE);
        out.daily_entries_from_projections =
            copy_missing(tables, LEGACY_DAILY_ENTRIES, "daily_entries", "dailyEntry");
        out.stash_entries_from_projections =
            copy_missing(tables, LEGACY_STASH_ENTRIES, "stash_entries", "stashEntry");
    }

    if !applied_ids.contains(ENTRY_IDENTITY) {
        out.migrations.push(ENTRY_IDENTITY);
        for (table, model) in [
            ("daily_entries", "dailyEntry"),
            ("stash_entries", "stashEntry"),
        ] {
            for row in tables.get_mut(table).into_iter().flatten() {
                if row.data.get("taskId").is_some() {
                    continue;
                }
                let old = row.id.clone();
                let new = identity_v2(space, model, &old);
                if let Some(obj) = row.data.as_object_mut() {
                    obj.insert("id".into(), Value::String(new.clone()));
                    obj.insert("taskId".into(), Value::String(old));
                }
                row.id = new;
                out.entries_reidentified += 1;
            }
            if let Some(rows) = tables.get_mut(table) {
                rows.sort_by(|a, b| a.id.cmp(&b.id));
            }
        }
    }
    out
}

/// Snapshot rows are never migrated by the fork; give them the shape the
/// reader expects: a task's `projectCategoryId` becomes `projectSectionId`,
/// and an entry without `taskId` (whose id was the task's) gets it.
pub fn migrate_snapshot(snapshot: &mut Value) {
    let task_id = snapshot
        .get("task")
        .and_then(|t| t.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(task) = snapshot.get_mut("task") {
        move_property(task, "projectCategoryId", "projectSectionId");
    }
    for key in ["dailyEntry", "stashEntry"] {
        if let Some(entry) = snapshot.get_mut(key).and_then(Value::as_object_mut)
            && !entry.contains_key("taskId")
        {
            let id = task_id
                .clone()
                .or_else(|| entry.get("id").and_then(Value::as_str).map(str::to_owned));
            if let Some(id) = id {
                entry.insert("taskId".into(), Value::String(id));
            }
        }
    }
}

/// The fork's `genUUIDV5("<model>-identity-v2", oldId)`. A space id that is
/// not a UUID (never written by the fork) leaves the id unchanged.
pub fn identity_v2(space: &str, model: &str, old: &str) -> String {
    match space.parse::<Id>() {
        Ok(space) => Id::v5(space, &format!("{model}-identity-v2"), old).to_string(),
        Err(_) => old.to_owned(),
    }
}

/// Copies `from` rows whose id `to` doesn't hold into `to`, with the new
/// `type`. Returns how many.
fn copy_missing(
    tables: &mut BTreeMap<String, Vec<RawRow>>,
    from: &str,
    to: &str,
    kind: &str,
) -> usize {
    let Some(legacy) = tables.get(from).cloned() else {
        return 0;
    };
    let target = tables.entry(to.to_owned()).or_default();
    let existing: BTreeSet<String> = target.iter().map(|r| r.id.clone()).collect();
    let mut copied = 0;
    for mut row in legacy {
        if existing.contains(&row.id) {
            continue;
        }
        if let Some(obj) = row.data.as_object_mut() {
            obj.insert("type".into(), Value::String(kind.to_owned()));
        }
        target.push(row);
        copied += 1;
    }
    target.sort_by(|a, b| a.id.cmp(&b.id));
    copied
}

/// The fork's `moveProperty`: `legacy` is removed and its value kept under
/// `next` unless `next` is already set. Returns whether `legacy` was there.
fn move_property(row: &mut Value, legacy: &str, next: &str) -> bool {
    let Some(obj) = row.as_object_mut() else {
        return false;
    };
    let Some(value) = obj.remove(legacy) else {
        return false;
    };
    obj.entry(next.to_owned()).or_insert(value);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, data: Value) -> RawRow {
        RawRow {
            id: id.to_owned(),
            data,
        }
    }

    #[test]
    fn identity_matches_the_fork_formula() {
        let space = "0190f5a4-1b2c-7d3e-8f40-123456789abc";
        let got = identity_v2(space, "dailyEntry", "task-1");
        let ns: Id = space.parse().unwrap();
        assert_eq!(
            got,
            Id::v5(ns, "dailyEntry-identity-v2", "task-1").to_string()
        );
        assert_ne!(got, identity_v2(space, "stashEntry", "task-1"));
    }

    #[test]
    fn markers_stop_replays() {
        let space = "0190f5a4-1b2c-7d3e-8f40-123456789abc";
        let mut tables = BTreeMap::from([
            (
                SPACE_MIGRATIONS.to_owned(),
                [PROJECT_SECTION_STORAGE, ENTRY_STORAGE, ENTRY_IDENTITY]
                    .iter()
                    .map(|id| row(id, json!({ "id": id, "appliedAt": 1 })))
                    .collect(),
            ),
            (
                LEGACY_SECTIONS.to_owned(),
                vec![row(
                    "gone",
                    json!({ "id": "gone", "type": "projectCategory" }),
                )],
            ),
        ]);
        let applied = migrate_space(space, &mut tables);
        assert!(applied.is_empty());
        assert!(!tables.contains_key("project_sections"));
    }

    #[test]
    fn snapshot_entries_get_their_task() {
        let mut snap = json!({
            "task": { "id": "t", "projectCategoryId": "c" },
            "dailyEntry": { "id": "t", "dailyListId": "l" },
            "stashEntry": null,
        });
        migrate_snapshot(&mut snap);
        assert_eq!(snap["task"]["projectSectionId"], "c");
        assert!(snap["task"].get("projectCategoryId").is_none());
        assert_eq!(snap["dailyEntry"]["taskId"], "t");
    }
}
