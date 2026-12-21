//! Ordered lists and positions, shared by operations, drops and queries.
//!
//! A destination list for key computation holds **every** row that carries a
//! key in it, todo, done and trashed alike, sorted by `(key, id)`. Display
//! order of the todo part is that order restricted to todo rows, so a key
//! placed by index in the full list lands at the same place on screen, and
//! new keys never collide with a done or trashed row's key (which would tie
//! once that row is undone or restored). Anchors, on the other hand, must be
//! rows the destination list shows.

use crate::date::LocalDate;
use crate::error::{DomainError, DomainResult};
use crate::fields::{FieldKey, Write};
use crate::ids::Id;
use crate::model::{ChecklistParent, TaskState};
use crate::ops::Position;
use crate::order_key::plan_move_by;
use crate::space::SpaceData;

pub(crate) const ANCHOR_NOT_IN_LIST: &str =
    "Placement anchor must be an entity in the destination collection";
pub(crate) const ANCHOR_NOT_IN_STASH: &str =
    "Placement anchor must be a task in the destination stash";

/// A list in display order: `(id, key)` sorted by key, then id.
pub(crate) type Keyed<'a> = Vec<(Id, &'a str)>;

fn sorted(mut list: Keyed<'_>) -> Keyed<'_> {
    list.sort_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)));
    list
}

/// Every task (todo, done, trashed) and template shown in `section`
/// ([`SpaceData::home_section`]: the inbox includes rows whose home is gone).
pub(crate) fn section_keys(space: &SpaceData, section: Id) -> Keyed<'_> {
    let tasks = space
        .tasks
        .values()
        .filter(|t| space.home_section(&t.home) == section)
        .map(|t| (t.id, t.home.key.as_str()));
    let templates = space
        .templates
        .values()
        .filter(|t| space.home_section(&t.home) == section)
        .map(|t| (t.id, t.home.key.as_str()));
    sorted(tasks.chain(templates).collect())
}

/// Whether `id` shows in `section`'s todo part (an anchor there).
pub(crate) fn shows_in_section(space: &SpaceData, section: Id, id: Id) -> bool {
    space.tasks.get(&id).is_some_and(|t| {
        t.trashed_at.is_none()
            && t.state == TaskState::Todo
            && space.home_section(&t.home) == section
    }) || space
        .templates
        .get(&id)
        .is_some_and(|t| space.home_section(&t.home) == section)
}

/// Every task (todo, done, trashed) planned for `date`.
pub(crate) fn day_keys(space: &SpaceData, date: LocalDate) -> Keyed<'_> {
    sorted(
        space
            .tasks
            .values()
            .filter_map(|t| {
                let day = t.day.as_ref()?;
                (day.date == date).then_some((t.id, day.key.as_str()))
            })
            .collect(),
    )
}

pub(crate) fn shows_in_day(space: &SpaceData, date: LocalDate, id: Id) -> bool {
    space
        .tasks
        .get(&id)
        .is_some_and(|t| t.trashed_at.is_none() && t.day.as_ref().is_some_and(|d| d.date == date))
}

/// Every stashed task (todo, done, trashed).
pub(crate) fn stash_keys(space: &SpaceData) -> Keyed<'_> {
    sorted(
        space
            .tasks
            .values()
            .filter_map(|t| Some((t.id, t.stash.as_deref()?)))
            .collect(),
    )
}

pub(crate) fn shows_in_stash(space: &SpaceData, id: Id) -> bool {
    space
        .tasks
        .get(&id)
        .is_some_and(|t| t.trashed_at.is_none() && t.stash.is_some())
}

/// The sections of `project`.
pub(crate) fn project_section_keys(space: &SpaceData, project: Id) -> Keyed<'_> {
    sorted(
        space
            .sections
            .values()
            .filter(|s| s.project == project)
            .map(|s| (s.id, s.key.as_str()))
            .collect(),
    )
}

/// The checklist of `parent`, done items included.
pub(crate) fn checklist_keys(space: &SpaceData, parent: ChecklistParent) -> Keyed<'_> {
    sorted(
        space
            .checklist
            .values()
            .filter(|c| c.parent == parent)
            .map(|c| (c.id, c.key.as_str()))
            .collect(),
    )
}

/// The index `position` names in `list` without `moved`. Anchors must be
/// `shown` (and not `moved` itself), else `Conflict(anchor_error)`.
pub(crate) fn index_of(
    list: &[(Id, &str)],
    moved: Id,
    position: Position,
    shown: impl Fn(Id) -> bool,
    anchor_error: &str,
) -> DomainResult<usize> {
    let rest = || list.iter().filter(|(id, _)| *id != moved);
    let anchor = |anchor: Id| {
        if anchor == moved || !shown(anchor) {
            return Err(DomainError::conflict(anchor_error));
        }
        rest()
            .position(|(id, _)| *id == anchor)
            .ok_or_else(|| DomainError::conflict(anchor_error))
    };
    Ok(match position {
        Position::First => 0,
        Position::Last => rest().count(),
        Position::Before(a) => anchor(a)?,
        Position::After(a) => anchor(a)? + 1,
    })
}

/// The keys that put `moved` at index `to` of `list` (indexing the list
/// without `moved`): usually one; on a tie or exhausted keys, also those of
/// the smallest run of rows around `to` that makes room (`plan_move_by`), so
/// no other row's register is rewritten; none when `moved` already sits
/// there between its neighbours.
pub(crate) fn place(list: &[(Id, &str)], moved: Id, to: usize) -> Vec<(Id, String)> {
    if let Some(at) = list.iter().position(|(id, _)| *id == moved)
        && at == to
    {
        let key = list[at].1;
        let prev = at.checked_sub(1).map(|i| list[i].1);
        let next = list.get(at + 1).map(|(_, k)| *k);
        if prev.is_none_or(|p| p < key) && next.is_none_or(|n| key < n) {
            return Vec::new();
        }
    }
    plan_move_by(list, &moved, to)
}

/// Where a batch of moves lands, in order: forward, or reversed when each
/// move would land in front of the previous one (prepending, or inserting
/// after an anchor), so the batch keeps its given order.
pub(crate) fn batch_order<T: Copy>(items: &[T], position: Position) -> Vec<T> {
    match position {
        Position::First | Position::After(_) => items.iter().rev().copied().collect(),
        Position::Last | Position::Before(_) => items.to_vec(),
    }
}

/// Distinct ids, first occurrence order.
pub(crate) fn distinct(ids: &[Id]) -> Vec<Id> {
    let mut seen = std::collections::BTreeSet::new();
    ids.iter().copied().filter(|id| seen.insert(*id)).collect()
}

/// A batch's working copy and the writes made so far.
pub(crate) struct Batch {
    pub work: SpaceData,
    pub writes: Vec<Write>,
}

impl Batch {
    pub fn new(space: &SpaceData) -> Batch {
        Batch {
            work: space.clone(),
            writes: Vec::new(),
        }
    }

    pub fn push(&mut self, writes: Vec<Write>) {
        self.work.apply(&writes);
        self.writes.extend(writes);
    }

    /// The batch's writes, compacted against `base` (see [`compact`]).
    pub fn finish(self, base: &SpaceData) -> Vec<Write> {
        compact(base, self.writes)
    }
}

/// Keeps the last write to each register (in the order of those last
/// writes) and drops the ones that leave `base` unchanged. Applying the
/// result to `base` gives the same state as applying `writes` in order.
pub(crate) fn compact(base: &SpaceData, writes: Vec<Write>) -> Vec<Write> {
    let mut last: std::collections::HashMap<(Id, FieldKey), usize> =
        std::collections::HashMap::new();
    for (i, write) in writes.iter().enumerate() {
        last.insert((write.id, write.field.key()), i);
    }
    writes
        .into_iter()
        .enumerate()
        .filter(|(i, write)| last[&(write.id, write.field.key())] == *i)
        .map(|(_, write)| write)
        .filter(|write| base.value(write.id, write.field.key()).as_ref() != Some(&write.field))
        .collect()
}
