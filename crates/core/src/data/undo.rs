//! Undo/redo (ADR 0003 §Behaviour; the fork's `docs/fork/trash-search-undo.md`
//! §3, with deviation `undo-1`: text edits are undoable too).
//!
//! Per device, never synced, 100 steps each way. A step is one committed
//! batch: its writes, and what they replaced (`SpaceData::value` before the
//! batch). Undo and redo apply them as new local edits with fresh stamps, so
//! they sync like any edit.
//!
//! Tombstones are final, so:
//! - undoing a creation tombstones the entity, and redoing it re-creates it
//!   under a new id;
//! - undoing a deletion re-creates the entity (every register it had)
//!   under a new id, and redoing it tombstones that one.
//!
//! A re-created entity's references are rewritten (tasks' sections,
//! sections' projects, checklists' parents, …), and the old id is remapped
//! to the new one for every later step ([`History::resolve`]).
//!
//! Removing a project, a section or a folder — undoing its creation, or
//! redoing its deletion — goes through the domain's delete rules on the
//! current data (`ops::delete_projects`, `delete_sections`,
//! `delete_folders`), since others may have put things in it since: their
//! tasks go to the trash, a container holding a template refuses (the step
//! stays, with a toast saying why), and children lift into its place
//! (review M2 #3).
//!
//! As in the fork, a step is checked before it is replayed: every register
//! it wrote must still hold what it wrote (what undo restored, for redo).
//! Otherwise it was changed on another device: the step is dropped with a
//! toast, and the next press goes to the step before it.

use std::collections::{BTreeMap, BTreeSet};

use crux_core::Command;
use iwilldo_domain::ops::{self, Ctx};
use iwilldo_domain::{
    ChecklistField, ChecklistParent, DomainResult, Field, FieldKey, FolderField, Home, Id, Kind,
    ProjectField, SectionField, SpaceData, SpaceId, TaskField, TemplateField, TemplateLink, Write,
};

use super::{replica, strings, sync};
use crate::{Cmd, Model};

/// The fork's `maxUndoLevels`.
pub const MAX_STEPS: usize = 100;

/// One undoable batch.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub space: SpaceId,
    pub label: Option<String>,
    /// The batch's writes, one per register.
    pub writes: Vec<Write>,
    /// For each register written on an entity that existed (and wasn't
    /// deleted by the batch): its value before.
    pub before: Vec<(Id, FieldKey, Option<Field>)>,
    /// Ids the batch created.
    pub created: BTreeSet<Id>,
    /// Ids the batch tombstoned, with every register they had.
    pub deleted: BTreeMap<Id, Vec<Field>>,
}

impl Step {
    pub fn record(
        space: SpaceId,
        label: Option<String>,
        data: &SpaceData,
        writes: &[Write],
    ) -> Step {
        let mut created = BTreeSet::new();
        let mut deleted = BTreeMap::new();
        let writes: Vec<Write> = writes
            .iter()
            .filter(|w| !data.tombstones.contains(&w.id))
            .cloned()
            .collect();
        for w in &writes {
            if !data.knows(w.id) {
                created.insert(w.id);
            } else if w.field.deleted_value() == Some(true) {
                deleted.insert(w.id, all_fields(data, w.id));
            }
        }
        let before = writes
            .iter()
            .filter(|w| !created.contains(&w.id) && !deleted.contains_key(&w.id))
            .map(|w| (w.id, w.field.key(), data.value(w.id, w.field.key())))
            .collect();
        Step {
            space,
            label,
            writes,
            before,
            created,
            deleted,
        }
    }
}

impl Step {
    /// Folds a follow-up batch recorded on the data between the two (the
    /// generation a template edit triggers) into this step: one undo
    /// removes both. A register keeps its value from before the first.
    pub fn absorb(&mut self, next: Step) {
        let written: BTreeSet<(Id, FieldKey)> =
            self.writes.iter().map(|w| (w.id, w.field.key())).collect();
        // Entities this step created or deleted are re-created whole.
        let whole: BTreeSet<Id> = self
            .created
            .iter()
            .chain(self.deleted.keys())
            .copied()
            .collect();
        self.before.extend(
            next.before
                .into_iter()
                .filter(|(id, key, _)| !written.contains(&(*id, *key)) && !whole.contains(id)),
        );
        self.created.extend(next.created);
        for (id, fields) in next.deleted {
            self.deleted.entry(id).or_insert(fields);
        }
        self.writes = super::replica::compact(
            std::mem::take(&mut self.writes)
                .into_iter()
                .chain(next.writes)
                .collect(),
        );
    }
}

#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Re-created entities: old id → the id it was re-created under.
    remap: BTreeMap<Id, Id>,
}

impl History {
    /// A new step: on top of the undo stack; the redo stack is cleared.
    pub fn push(&mut self, step: Step) {
        self.push_undo(step);
        self.redo.clear();
    }

    fn push_undo(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
    }

    fn push_redo(&mut self, step: Step) {
        self.redo.push(step);
        if self.redo.len() > MAX_STEPS {
            self.redo.remove(0);
        }
    }

    pub fn clear(&mut self) {
        *self = History::default();
    }

    /// Drops the steps of a space the device no longer holds.
    pub fn forget_space(&mut self, space: SpaceId) {
        self.undo.retain(|s| s.space != space);
        self.redo.retain(|s| s.space != space);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    // Only the fake shell's tests read the stack sizes.
    #[cfg(any(test, feature = "testing"))]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// The id an entity has now (following re-creations).
    pub fn resolve(&self, mut id: Id) -> Id {
        for _ in 0..=self.remap.len() {
            match self.remap.get(&id) {
                Some(next) => id = *next,
                None => break,
            }
        }
        id
    }

    /// Every remapped id, resolved, as strings (for rewriting values).
    fn mapping(&self) -> BTreeMap<String, String> {
        self.mapping_with(&BTreeMap::new())
    }

    /// [`History::mapping`] plus the ids a replay is about to re-create
    /// (`current id → new id`), chased through both.
    fn mapping_with(&self, new_ids: &BTreeMap<Id, Id>) -> BTreeMap<String, String> {
        let full = |id: Id| {
            let current = self.resolve(id);
            new_ids.get(&current).copied().unwrap_or(current)
        };
        self.remap
            .keys()
            .chain(new_ids.keys())
            .map(|old| (old.to_string(), full(*old).to_string()))
            .filter(|(old, new)| old != new)
            .collect()
    }
}

// ───────────────────────────── undo / redo ─────────────────────────────

pub(crate) fn undo(model: &mut Model) -> Cmd {
    loop {
        let Some(step) = model.data.history.undo.pop() else {
            model
                .data
                .toasts
                .show(strings::NOTHING_TO_UNDO.to_owned(), false);
            return Command::done();
        };
        if model.data.replica.spaces.contains_key(&step.space) {
            return replay(model, step, Direction::Undo);
        }
    }
}

pub(crate) fn redo(model: &mut Model) -> Cmd {
    loop {
        let Some(step) = model.data.history.redo.pop() else {
            model
                .data
                .toasts
                .show(strings::NOTHING_TO_REDO.to_owned(), false);
            return Command::done();
        };
        if model.data.replica.spaces.contains_key(&step.space) {
            return replay(model, step, Direction::Redo);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Undo,
    Redo,
}

/// Why a replay can't run.
enum Refusal {
    /// A register the step wrote changed since (the step is dropped).
    Changed,
    /// The domain's delete rules refuse it now (the step is kept).
    Rule(String),
}

fn replay(model: &mut Model, step: Step, direction: Direction) -> Cmd {
    let actor = super::actor(model);
    let today = model.data.clock.today();
    let now = model.data.clock.stamp_now();
    // Fresh ids for what this replay re-creates (unused if it conflicts).
    let recreated: Vec<Id> = match direction {
        Direction::Undo => step.deleted.keys().copied().collect(),
        Direction::Redo => step.created.iter().copied().collect(),
    };
    let new_ids: BTreeMap<Id, Id> = recreated
        .iter()
        .map(|id| {
            let old = model.data.history.resolve(*id);
            (old, model.data.replica.fresh_id(now))
        })
        .collect();
    let built = {
        let history = &model.data.history;
        let replica = &mut model.data.replica;
        let data = &replica.spaces[&step.space].data;
        let map = history.mapping();
        let conflict = match direction {
            Direction::Undo => undo_conflicts(&step, data, history, &map),
            Direction::Redo => redo_conflicts(&step, data, history, &map),
        };
        if conflict {
            Err(Refusal::Changed)
        } else {
            let map = history.mapping_with(&new_ids);
            let mut ids = replica::IdGen::new(&mut replica.ids, now, replica.process_node);
            let mut ctx = Ctx {
                now_ms: now,
                today,
                actor,
                ids: &mut ids,
            };
            let writes = match direction {
                Direction::Undo => undo_writes(&step, data, history, &map, &new_ids, &mut ctx),
                Direction::Redo => redo_writes(&step, data, history, &map, &new_ids, &mut ctx),
            };
            writes
                .map(|mut writes| {
                    writes.extend(checkpoints(data, &writes, &new_ids));
                    (writes, new_ids)
                })
                .map_err(|e| Refusal::Rule(e.message))
        }
    };
    let (writes, new_ids) = match built {
        Ok(built) => built,
        Err(Refusal::Changed) => {
            let text = match direction {
                Direction::Undo => strings::UNDO_CONFLICT,
                Direction::Redo => strings::REDO_CONFLICT,
            };
            model.data.toasts.show(text.to_owned(), false);
            return Command::done();
        }
        Err(Refusal::Rule(reason)) => {
            // Nothing changed: the step stays where it was, so it can run
            // once whatever blocks it is gone.
            let verb = match direction {
                Direction::Undo => "undo",
                Direction::Redo => "redo",
            };
            model
                .data
                .toasts
                .show(format!("Couldn't {verb}: {reason}"), false);
            match direction {
                Direction::Undo => model.data.history.push_undo(step),
                Direction::Redo => model.data.history.push_redo(step),
            }
            return Command::done();
        }
    };
    let space = step.space;
    match replica::local_batch(model, space, writes, now) {
        Err(reason) => {
            model.data.toasts.show(reason, false);
            Command::done()
        }
        Ok((save, touched)) => {
            model.data.history.remap.extend(new_ids);
            let verb = match direction {
                Direction::Undo => "Undone",
                Direction::Redo => "Redone",
            };
            let text = match &step.label {
                Some(label) => format!("{verb}: {label}"),
                None => verb.to_owned(),
            };
            match direction {
                Direction::Undo => model.data.history.push_redo(step),
                Direction::Redo => model.data.history.push_undo(step),
            }
            model.data.toasts.show(text, false);
            let generate = if touched.templates {
                replica::maintain(model, &[space])
            } else {
                Command::done()
            };
            let debounce = sync::debounce(model);
            save.and(generate).and(debounce)
        }
    }
}

/// Registers background upkeep moves on its own (a template's generation
/// checkpoint): no conflict when they changed.
fn upkept(key: FieldKey) -> bool {
    key.kind == Kind::Template && key.name == "checkpoint"
}

/// Undo is refused when a register the step wrote no longer holds what it
/// wrote (a deleted entity stays deleted: tombstones are final).
fn undo_conflicts(
    step: &Step,
    data: &SpaceData,
    history: &History,
    map: &BTreeMap<String, String>,
) -> bool {
    step.writes.iter().any(|w| {
        if step.deleted.contains_key(&w.id) || upkept(w.field.key()) {
            return false;
        }
        let id = history.resolve(w.id);
        data.value(id, w.field.key()) != Some(remap_field(&w.field, map))
    })
}

/// Redo is refused when a register undo restored changed since, or an
/// entity undo re-created is gone again.
fn redo_conflicts(
    step: &Step,
    data: &SpaceData,
    history: &History,
    map: &BTreeMap<String, String>,
) -> bool {
    let changed = step.before.iter().any(|(id, key, value)| {
        let Some(value) = value.as_ref().filter(|_| !upkept(*key)) else {
            return false;
        };
        data.value(history.resolve(*id), *key) != Some(remap_field(value, map))
    });
    let gone = step
        .deleted
        .keys()
        .any(|id| data.kind_of(history.resolve(*id)).is_none());
    changed || gone
}

/// The kinds whose removal follows the domain's delete rules.
fn is_container(kind: Kind) -> bool {
    matches!(kind, Kind::Project | Kind::Section | Kind::Folder)
}

/// The writes removing these containers (current ids) under the domain's
/// delete rules, on the current data: their tasks go to the trash, a
/// template in one refuses, nested nodes lift into their place. Projects
/// first (with their sections), then other sections, then folders, each on
/// the data the previous ones left. Tasks in `dropped` (tombstoned by the
/// same replay) aren't trashed.
fn delete_containers(
    data: &SpaceData,
    ctx: &mut Ctx,
    ids: &BTreeSet<Id>,
    dropped: &BTreeSet<Id>,
) -> DomainResult<Vec<Write>> {
    let of_kind = |kind: Kind, data: &SpaceData| -> Vec<Id> {
        ids.iter()
            .copied()
            .filter(|id| data.kind_of(*id) == Some(kind))
            .collect()
    };
    if !ids
        .iter()
        .any(|id| data.kind_of(*id).is_some_and(is_container))
    {
        return Ok(Vec::new());
    }
    let projects = of_kind(Kind::Project, data);
    let folders = of_kind(Kind::Folder, data);
    let mut work = data.clone();
    let mut writes = Vec::new();
    if !projects.is_empty() {
        let w = ops::delete_projects(&work, ctx, &projects)?;
        work.apply(&w);
        writes.extend(w);
    }
    // Sections of a deleted project went with it.
    let sections = of_kind(Kind::Section, &work);
    if !sections.is_empty() {
        let w = ops::delete_sections(&work, ctx, &sections)?;
        work.apply(&w);
        writes.extend(w);
    }
    let folders: Vec<Id> = folders
        .into_iter()
        .filter(|f| work.folders.contains_key(f))
        .collect();
    if !folders.is_empty() {
        writes.extend(ops::delete_folders(&work, ctx, &folders)?);
    }
    writes.retain(|w| !dropped.contains(&w.id));
    Ok(writes)
}

fn undo_writes(
    step: &Step,
    data: &SpaceData,
    history: &History,
    map: &BTreeMap<String, String>,
    new_ids: &BTreeMap<Id, Id>,
    ctx: &mut Ctx,
) -> DomainResult<Vec<Write>> {
    let mut writes = Vec::new();
    for (old, new) in new_ids {
        writes.extend(rewrite_refs(data, *old, *new));
    }
    // Created containers are deleted by the rules (below); everything else
    // the step created is tombstoned.
    let mut containers = BTreeSet::new();
    let mut dropped = BTreeSet::new();
    for id in &step.created {
        if let Some(kind) = step
            .writes
            .iter()
            .find(|w| w.id == *id)
            .map(|w| w.field.kind())
        {
            let current = history.resolve(*id);
            if is_container(kind) {
                containers.insert(current);
                continue;
            }
            dropped.insert(current);
            writes.push(Write {
                id: current,
                field: deleted_field(kind),
            });
        }
    }
    for (id, _, value) in &step.before {
        if let Some(value) = value {
            writes.push(Write {
                id: history.resolve(*id),
                field: remap_field(value, map),
            });
        }
    }
    for (id, fields) in &step.deleted {
        let old = history.resolve(*id);
        let Some(&new) = new_ids.get(&old) else {
            continue;
        };
        for field in fields {
            writes.push(Write {
                id: new,
                field: remap_field(field, map),
            });
        }
    }
    writes.extend(delete_containers(data, ctx, &containers, &dropped)?);
    Ok(writes)
}

fn redo_writes(
    step: &Step,
    data: &SpaceData,
    history: &History,
    map: &BTreeMap<String, String>,
    new_ids: &BTreeMap<Id, Id>,
    ctx: &mut Ctx,
) -> DomainResult<Vec<Write>> {
    let mut writes = Vec::new();
    for (old, new) in new_ids {
        writes.extend(rewrite_refs(data, *old, *new));
    }
    // Containers the step deleted are deleted again by the rules: others may
    // have put things in them since undo brought them back. The step's own
    // writes come after, so what it did itself (its trash times, its lifts)
    // is re-applied as it was.
    let containers: BTreeSet<Id> = step
        .writes
        .iter()
        .filter(|w| w.field.deleted_value() == Some(true) && is_container(w.field.kind()))
        .filter(|w| !step.created.contains(&w.id))
        .map(|w| history.resolve(w.id))
        .collect();
    writes.extend(delete_containers(data, ctx, &containers, &BTreeSet::new())?);
    for w in &step.writes {
        let current = history.resolve(w.id);
        let id = if step.created.contains(&w.id) {
            match new_ids.get(&current) {
                Some(new) => *new,
                None => continue,
            }
        } else {
            current
        };
        if containers.contains(&id) && w.field.deleted_value() == Some(true) {
            continue;
        }
        writes.push(Write {
            id,
            field: remap_field(&w.field, map),
        });
    }
    Ok(writes)
}

/// A re-created template must not generate again an occurrence one of its
/// instances already covers (instances now linked to it: the current ones
/// of the old id, which the batch relinks, and those the batch writes):
/// its checkpoint moves past the newest one.
fn checkpoints(data: &SpaceData, writes: &[Write], new_ids: &BTreeMap<Id, Id>) -> Vec<Write> {
    let mut out = Vec::new();
    for (old, new) in new_ids {
        let checkpoint = writes.iter().rev().find_map(|w| match &w.field {
            Field::Template(TemplateField::Checkpoint(d)) if w.id == *new => Some(*d),
            _ => None,
        });
        let Some(checkpoint) = checkpoint else {
            continue;
        };
        let linked_now = data
            .tasks
            .values()
            .filter_map(|t| t.template.filter(|l| l.template == *old).map(|l| l.date));
        let linked_in_batch = writes.iter().filter_map(|w| match &w.field {
            Field::Task(TaskField::Template(Some(l))) if l.template == *new => Some(l.date),
            _ => None,
        });
        if let Some(newest) = linked_now.chain(linked_in_batch).max() {
            let after = newest.add_days(1);
            if after > checkpoint {
                out.push(Write {
                    id: *new,
                    field: Field::Template(TemplateField::Checkpoint(after)),
                });
            }
        }
    }
    out
}

// ───────────────────────────── helpers ─────────────────────────────

/// The registers an entity of each kind can have (besides `deleted`).
fn field_names(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Folder => &["title", "parent", "key", "created_at"],
        Kind::Project => &[
            "title",
            "icon",
            "color",
            "inbox",
            "parent",
            "default_assignee",
            "key",
            "created_at",
            "created_by",
        ],
        Kind::Section => &["project", "title", "key", "created_at", "created_by"],
        Kind::Task => &[
            "title",
            "description",
            "state",
            "nature",
            "home",
            "day",
            "stash",
            "assignee",
            "toggled_at",
            "template",
            "created_at",
            "created_by",
            "trashed_at",
        ],
        Kind::Checklist => &[
            "parent",
            "text",
            "done",
            "checked_at",
            "key",
            "created_at",
            "created_by",
        ],
        Kind::Template => &[
            "title",
            "description",
            "rule",
            "start",
            "home",
            "nature",
            "assignee",
            "checkpoint",
            "created_at",
            "created_by",
        ],
    }
}

/// Every register value of an entity (written or default).
fn all_fields(data: &SpaceData, id: Id) -> Vec<Field> {
    let Some(kind) = data.kind_of(id) else {
        return Vec::new();
    };
    field_names(kind)
        .iter()
        .filter_map(|name| data.value(id, FieldKey { kind, name }))
        .collect()
}

pub(crate) fn deleted_field(kind: Kind) -> Field {
    match kind {
        Kind::Folder => Field::Folder(FolderField::Deleted(true)),
        Kind::Project => Field::Project(ProjectField::Deleted(true)),
        Kind::Section => Field::Section(SectionField::Deleted(true)),
        Kind::Task => Field::Task(TaskField::Deleted(true)),
        Kind::Checklist => Field::Checklist(ChecklistField::Deleted(true)),
        Kind::Template => Field::Template(TemplateField::Deleted(true)),
    }
}

/// The registers whose values hold entity ids.
const REFERENCES: [&str; 4] = ["home", "template", "project", "parent"];

/// `field` with every id `map` names replaced, in the registers that hold
/// entity ids (ids are hyphenated strings in a value's JSON, and object
/// keys are field names, never ids).
fn remap_field(field: &Field, map: &BTreeMap<String, String>) -> Field {
    if map.is_empty() || !REFERENCES.contains(&field.key().name) {
        return field.clone();
    }
    let Ok(mut value) = serde_json::to_value(field) else {
        return field.clone();
    };
    if !rewrite_ids(&mut value, map) {
        return field.clone();
    }
    serde_json::from_value(value).unwrap_or_else(|_| field.clone())
}

fn rewrite_ids(value: &mut serde_json::Value, map: &BTreeMap<String, String>) -> bool {
    match value {
        serde_json::Value::String(s) => match map.get(s.as_str()) {
            Some(new) => {
                *s = new.clone();
                true
            }
            None => false,
        },
        // Every element is rewritten (no short-circuit).
        serde_json::Value::Array(items) => {
            let mut changed = false;
            for v in items {
                changed |= rewrite_ids(v, map);
            }
            changed
        }
        serde_json::Value::Object(fields) => {
            let mut changed = false;
            for v in fields.values_mut() {
                changed |= rewrite_ids(v, map);
            }
            changed
        }
        _ => false,
    }
}

/// Writes pointing every reference to `old` at `new`.
fn rewrite_refs(data: &SpaceData, old: Id, new: Id) -> Vec<Write> {
    let mut writes = Vec::new();
    for task in data.tasks.values() {
        if task.home.section == old {
            writes.push(Write {
                id: task.id,
                field: Field::Task(TaskField::Home(Home {
                    section: new,
                    key: task.home.key.clone(),
                })),
            });
        }
        if let Some(link) = task.template.filter(|l| l.template == old) {
            writes.push(Write {
                id: task.id,
                field: Field::Task(TaskField::Template(Some(TemplateLink {
                    template: new,
                    date: link.date,
                }))),
            });
        }
    }
    for template in data.templates.values() {
        if template.home.section == old {
            writes.push(Write {
                id: template.id,
                field: Field::Template(TemplateField::Home(Home {
                    section: new,
                    key: template.home.key.clone(),
                })),
            });
        }
    }
    for section in data.sections.values() {
        if section.project == old {
            writes.push(Write {
                id: section.id,
                field: Field::Section(SectionField::Project(new)),
            });
        }
    }
    for project in data.projects.values() {
        if project.parent == Some(old) {
            writes.push(Write {
                id: project.id,
                field: Field::Project(ProjectField::Parent(Some(new))),
            });
        }
    }
    for folder in data.folders.values() {
        if folder.parent == Some(old) {
            writes.push(Write {
                id: folder.id,
                field: Field::Folder(FolderField::Parent(Some(new))),
            });
        }
    }
    for item in data.checklist.values() {
        if item.parent.id() == old {
            let parent = match item.parent {
                ChecklistParent::Task(_) => ChecklistParent::Task(new),
                ChecklistParent::Template(_) => ChecklistParent::Template(new),
            };
            writes.push(Write {
                id: item.id,
                field: Field::Checklist(ChecklistField::Parent(parent)),
            });
        }
    }
    writes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remap_rewrites_ids_inside_values() {
        let old: Id = "0190f5a4-1b2c-7d3e-8f40-000000000001".parse().unwrap();
        let new: Id = "0190f5a4-1b2c-7d3e-8f40-000000000002".parse().unwrap();
        let map = BTreeMap::from([(old.to_string(), new.to_string())]);
        let field = Field::Task(TaskField::Home(Home {
            section: old,
            key: "V".into(),
        }));
        assert_eq!(
            remap_field(&field, &map),
            Field::Task(TaskField::Home(Home {
                section: new,
                key: "V".into()
            }))
        );
        // Text registers never hold references, even one that reads as an id.
        let title = Field::Task(TaskField::Title(old.to_string()));
        assert_eq!(remap_field(&title, &map), title);
    }

    #[test]
    fn resolve_follows_chains() {
        let a: Id = "0190f5a4-1b2c-7d3e-8f40-00000000000a".parse().unwrap();
        let b: Id = "0190f5a4-1b2c-7d3e-8f40-00000000000b".parse().unwrap();
        let c: Id = "0190f5a4-1b2c-7d3e-8f40-00000000000c".parse().unwrap();
        let mut h = History::default();
        h.remap.insert(a, b);
        h.remap.insert(b, c);
        assert_eq!(h.resolve(a), c);
        assert_eq!(h.resolve(c), c);
    }
}
