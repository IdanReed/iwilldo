//! Read models (ADR 0002 §Queries): what each list shows, in order. Shared
//! by the core's view models, the server's MCP/REST outputs and T4, so the
//! apps and Claude Code see the same lists. Trashed tasks appear only in
//! [`trash_list`]. A task or template shows where
//! [`SpaceData::home_section`] puts it: the inbox also lists rows whose home
//! section or project was deleted concurrently (review M1 #1).

use std::cmp::Reverse;

use crate::date::LocalDate;
use crate::error::{DomainError, DomainResult};
use crate::ids::{Id, UserId};
use crate::model::{Assignee, ChecklistParent, Task, TaskState};
use crate::ops::tree;
use crate::space::SpaceData;

/// The fork's `get_agenda` limit.
pub const MAX_AGENDA_DAYS: i32 = 62;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionItem {
    Task(Id),
    Template(Id),
}

impl SectionItem {
    pub fn id(self) -> Id {
        match self {
            SectionItem::Task(id) | SectionItem::Template(id) => id,
        }
    }
}

/// A list's todo part (by key, then id) and done part (by `toggled_at`
/// descending, then as the fork orders each list: §3 of
/// `docs/fork/ordering-and-moves.md`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListView<T> {
    pub todo: Vec<T>,
    pub done: Vec<Id>,
}

fn live(task: &Task) -> bool {
    task.trashed_at.is_none()
}

/// Todo tasks and templates of a section by `(key, id)` (deviation
/// `order-1`: no task-before-template rule on equal keys), done tasks by
/// `toggled_at` desc then id desc. Rows are where
/// [`SpaceData::home_section`] shows them: the inbox section also lists
/// rows whose home section or project is gone, and a section whose project
/// is gone lists nothing.
pub fn section_items(space: &SpaceData, section: Id) -> ListView<SectionItem> {
    let in_section = |home: &crate::model::Home| space.home_section(home) == section;
    let mut todo: Vec<(&str, Id, SectionItem)> = space
        .tasks
        .values()
        .filter(|t| live(t) && t.state == TaskState::Todo && in_section(&t.home))
        .map(|t| (t.home.key.as_str(), t.id, SectionItem::Task(t.id)))
        .chain(
            space
                .templates
                .values()
                .filter(|t| in_section(&t.home))
                .map(|t| (t.home.key.as_str(), t.id, SectionItem::Template(t.id))),
        )
        .collect();
    todo.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut done: Vec<&Task> = space
        .tasks
        .values()
        .filter(|t| live(t) && t.state == TaskState::Done && in_section(&t.home))
        .collect();
    done.sort_by_key(|t| Reverse((t.toggled_at, t.id)));
    ListView {
        todo: todo.into_iter().map(|(_, _, item)| item).collect(),
        done: done.into_iter().map(|t| t.id).collect(),
    }
}

/// A project's sections by `(key, id)`.
pub fn project_sections(space: &SpaceData, project: Id) -> Vec<Id> {
    let mut sections: Vec<(&str, Id)> = space
        .sections
        .values()
        .filter(|s| s.project == project)
        .map(|s| (s.key.as_str(), s.id))
        .collect();
    sections.sort();
    sections.into_iter().map(|(_, id)| id).collect()
}

/// Done part: `toggled_at` desc, then the list order (day key, id), as the
/// fork's stable sort over the entry order.
pub fn day_list(space: &SpaceData, date: LocalDate) -> ListView<Id> {
    let mut tasks: Vec<(&str, &Task)> = space
        .tasks
        .values()
        .filter(|t| live(t))
        .filter_map(|t| {
            let day = t.day.as_ref()?;
            (day.date == date).then_some((day.key.as_str(), t))
        })
        .collect();
    tasks.sort_by(|a, b| (a.0, a.1.id).cmp(&(b.0, b.1.id)));
    let todo = tasks
        .iter()
        .filter(|(_, t)| t.state == TaskState::Todo)
        .map(|(_, t)| t.id)
        .collect();
    let mut done: Vec<&Task> = tasks
        .iter()
        .filter(|(_, t)| t.state == TaskState::Done)
        .map(|(_, t)| *t)
        .collect();
    done.sort_by_key(|t| Reverse(t.toggled_at)); // stable: keeps the list order on ties
    ListView {
        todo,
        done: done.into_iter().map(|t| t.id).collect(),
    }
}

/// Done part: `toggled_at` desc, then id asc (the fork's stash order).
pub fn stash_list(space: &SpaceData) -> ListView<Id> {
    let mut todo: Vec<(&str, Id)> = space
        .tasks
        .values()
        .filter(|t| live(t) && t.state == TaskState::Todo)
        .filter_map(|t| Some((t.stash.as_deref()?, t.id)))
        .collect();
    todo.sort();
    let mut done: Vec<&Task> = space
        .tasks
        .values()
        .filter(|t| live(t) && t.state == TaskState::Done && t.stash.is_some())
        .collect();
    done.sort_by(|a, b| b.toggled_at.cmp(&a.toggled_at).then(a.id.cmp(&b.id)));
    ListView {
        todo: todo.into_iter().map(|(_, id)| id).collect(),
        done: done.into_iter().map(|t| t.id).collect(),
    }
}

/// Todo tasks scheduled before `today`, by (date, key, id).
pub fn overdue(space: &SpaceData, today: LocalDate) -> Vec<Id> {
    let mut tasks: Vec<(LocalDate, &str, Id)> = space
        .tasks
        .values()
        .filter(|t| live(t) && t.state == TaskState::Todo)
        .filter_map(|t| {
            let day = t.day.as_ref()?;
            (day.date < today).then_some((day.date, day.key.as_str(), t.id))
        })
        .collect();
    tasks.sort();
    tasks.into_iter().map(|(_, _, id)| id).collect()
}

/// The Today source (PLAN §5, new): overdue todo tasks, then today's list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodayView {
    pub overdue: Vec<Id>,
    pub today: ListView<Id>,
}

pub fn today_view(space: &SpaceData, today: LocalDate) -> TodayView {
    TodayView {
        overdue: overdue(space, today),
        today: day_list(space, today),
    }
}

/// A not-yet-generated occurrence, shown greyed in plan views (never in MCP
/// or REST output, like the fork).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Upcoming {
    pub template: Id,
    pub date: LocalDate,
    /// The id the instance will get (`ids::instance_id`).
    pub id: Id,
}

/// Occurrences in `from..=to` that haven't been generated yet, from the
/// template's checkpoint day on (the fork's `taskTemplateUpcomingOccurrences`).
pub fn upcoming(space: &SpaceData, from: LocalDate, to: LocalDate) -> Vec<Upcoming> {
    crate::recurrence::upcoming(space, from, to)
}

/// One day of a plan or agenda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanDay {
    pub date: LocalDate,
    pub list: ListView<Id>,
    pub upcoming: Vec<Upcoming>,
}

/// `days` consecutive days from `from` (the plan's 2 weeks: `from` = a
/// Monday, `days` = 14; Today mode: `days` = 1). Stops at `LocalDate::MAX`.
pub fn plan(space: &SpaceData, from: LocalDate, days: u32) -> Vec<PlanDay> {
    let dates: Vec<LocalDate> = (0..days)
        .map_while(|i| LocalDate::from_days_since_epoch(from.days_since_epoch() + i as i32))
        .collect();
    let (Some(&first), Some(&last)) = (dates.first(), dates.last()) else {
        return Vec::new();
    };
    // Projections only exist for templates; skip the expansion without any.
    let upcoming = if space.templates.is_empty() {
        Vec::new()
    } else {
        upcoming(space, first, last)
    };
    dates
        .into_iter()
        .map(|date| PlanDay {
            date,
            list: day_list(space, date),
            upcoming: upcoming
                .iter()
                .filter(|u| u.date == date)
                .copied()
                .collect(),
        })
        .collect()
}

/// MCP `get_agenda`: the days `from..=to` (at most [`MAX_AGENDA_DAYS`],
/// else `Invalid("from..to must span 1 to 62 days")`) and the overdue part:
/// as the fork's `renderAgenda`, every todo task scheduled before `from`,
/// ordered by (date, id) — whatever `today` is (the fork has no such
/// condition, and T4 diffs it). No upcoming projections.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agenda {
    pub overdue: Vec<Id>,
    pub days: Vec<PlanDay>,
}

pub fn agenda(
    space: &SpaceData,
    from: LocalDate,
    to: LocalDate,
    today: LocalDate,
) -> DomainResult<Agenda> {
    // Kept for callers that show "overdue" relative to today themselves.
    let _ = today;
    let days = from.days_until(to) + 1;
    if !(1..=MAX_AGENDA_DAYS).contains(&days) {
        return Err(DomainError::invalid("from..to must span 1 to 62 days"));
    }
    let mut overdue: Vec<(LocalDate, Id)> = space
        .tasks
        .values()
        .filter(|t| live(t) && t.state == TaskState::Todo)
        .filter_map(|t| {
            let day = t.day.as_ref()?;
            (day.date < from).then_some((day.date, t.id))
        })
        .collect();
    overdue.sort();
    Ok(Agenda {
        overdue: overdue.into_iter().map(|(_, id)| id).collect(),
        days: (0..days)
            .map(|i| {
                let date = from.add_days(i);
                PlanDay {
                    date,
                    list: day_list(space, date),
                    upcoming: Vec::new(),
                }
            })
            .collect(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TreeKind {
    Folder,
    Project,
}

/// A sidebar row, depth-first in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TreeNode {
    pub id: Id,
    pub kind: TreeKind,
    pub depth: u32,
    pub parent: Option<Id>,
}

/// The sidebar tree without the inbox, repaired on read like the fork's
/// `projectTreeParentsOf`: a missing or inbox parent puts a node at the root,
/// and a cycle is broken at its smallest id. Siblings by `(key, id)`.
pub fn tree(space: &SpaceData) -> Vec<TreeNode> {
    tree::build(space)
        .flatten()
        .into_iter()
        .map(|(id, depth, parent)| TreeNode {
            id,
            kind: if space.folders.contains_key(&id) {
                TreeKind::Folder
            } else {
                TreeKind::Project
            },
            depth,
            parent,
        })
        .collect()
}

/// The folders and projects above a tree node, root first (the fork's
/// `projectAncestors`); empty for a root node, the inbox or an unknown id.
pub fn ancestors(space: &SpaceData, id: Id) -> Vec<Id> {
    let tree = tree::build(space);
    let mut out = Vec::new();
    let mut current = tree.parent.get(&id).copied().flatten();
    while let Some(p) = current {
        out.push(p);
        current = tree.parent.get(&p).copied().flatten();
    }
    out.reverse();
    out
}

/// A task or template checklist by `(key, id)`.
pub fn checklist(space: &SpaceData, parent: ChecklistParent) -> Vec<Id> {
    let mut items: Vec<(&str, Id)> = space
        .checklist
        .values()
        .filter(|c| c.parent == parent)
        .map(|c| (c.key.as_str(), c.id))
        .collect();
    items.sort();
    items.into_iter().map(|(_, id)| id).collect()
}

/// Trashed tasks, newest first (ties by id desc).
pub fn trash_list(space: &SpaceData) -> Vec<Id> {
    let mut trashed: Vec<(i64, Id)> = space
        .tasks
        .values()
        .filter_map(|t| Some((t.trashed_at?, t.id)))
        .collect();
    trashed.sort_by_key(|&entry| Reverse(entry));
    trashed.into_iter().map(|(_, id)| id).collect()
}

/// The Yours/All filter (`docs/fork/assignees-and-members.md` §5): "Yours"
/// hides only tasks assigned to another member.
pub fn visible(assignee: Assignee, me: UserId, yours_only: bool) -> bool {
    !yours_only || !matches!(assignee, Assignee::User(u) if u != me)
}

// ─────────────────────────── derived counts ───────────────────────────
//
// The fork caches these in derived tables (`project_section_task_stats`,
// `scheduled_todo_tasks`, `daily_task_counts`); PLAN §3 recomputes them on
// every replica, so here they are plain reads.

/// A project's live todo tasks, and how many of them are overdue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectCounts {
    pub todo: usize,
    pub overdue: usize,
}

/// The fork's `projectsWithTaskStats` (`notDoneCount`, `overdueCount`) for
/// one project: live todo tasks in its sections, and those scheduled before
/// `today`.
pub fn project_counts(space: &SpaceData, project: Id, today: LocalDate) -> ProjectCounts {
    let mut counts = ProjectCounts::default();
    for task in space.tasks.values() {
        if !live(task)
            || task.state != TaskState::Todo
            || space
                .sections
                .get(&space.home_section(&task.home))
                .map(|s| s.project)
                != Some(project)
        {
            continue;
        }
        counts.todo += 1;
        if task.day.as_ref().is_some_and(|d| d.date < today) {
            counts.overdue += 1;
        }
    }
    counts
}

/// The live tasks planned for one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayCount {
    pub date: LocalDate,
    pub todo: usize,
    pub done: usize,
}

/// The fork's `dailyTaskCountsInRange`: per day in `from..=to` with at least
/// one live task, its todo and done counts, by date.
pub fn day_counts(space: &SpaceData, from: LocalDate, to: LocalDate) -> Vec<DayCount> {
    let mut counts: std::collections::BTreeMap<LocalDate, DayCount> = Default::default();
    for task in space.tasks.values().filter(|t| live(t)) {
        let Some(day) = task.day.as_ref().filter(|d| (from..=to).contains(&d.date)) else {
            continue;
        };
        let count = counts.entry(day.date).or_insert(DayCount {
            date: day.date,
            todo: 0,
            done: 0,
        });
        match task.state {
            TaskState::Todo => count.todo += 1,
            TaskState::Done => count.done += 1,
        }
    }
    counts.into_values().collect()
}

/// The fork's `defaultMemberName`: a member's name before they pick one is
/// their email's local part (the whole address if it has none).
pub fn default_member_name(email: &str) -> String {
    match email.split('@').next() {
        Some(local) if !local.is_empty() => local.to_owned(),
        _ => email.to_owned(),
    }
}
