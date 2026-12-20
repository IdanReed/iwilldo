//! Read models (ADR 0002 §Queries): what each list shows, in order. Shared
//! by the core's view models, the server's MCP/REST outputs and T4, so the
//! apps and Claude Code see the same lists. Trashed tasks appear only in
//! [`trash_list`].

use crate::date::LocalDate;
use crate::error::DomainResult;
use crate::ids::{Id, UserId};
use crate::model::{Assignee, ChecklistParent};
use crate::space::SpaceData;

/// The fork's `get_agenda` limit.
pub const MAX_AGENDA_DAYS: i32 = 62;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionItem {
    Task(Id),
    Template(Id),
}

/// A list's todo part (by key, then id) and done part (by `toggled_at`
/// descending, then as the fork orders each list: §3 of
/// `docs/fork/ordering-and-moves.md`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListView<T> {
    pub todo: Vec<T>,
    pub done: Vec<Id>,
}

/// Todo tasks and templates of a section by `(key, id)` (deviation
/// `order-1`: no task-before-template rule on equal keys), done tasks by
/// `toggled_at` desc then id desc.
pub fn section_items(space: &SpaceData, section: Id) -> ListView<SectionItem> {
    let _ = (space, section);
    todo!("A-domain")
}

/// A project's sections by `(key, id)`.
pub fn project_sections(space: &SpaceData, project: Id) -> Vec<Id> {
    let _ = (space, project);
    todo!("A-domain")
}

pub fn day_list(space: &SpaceData, date: LocalDate) -> ListView<Id> {
    let _ = (space, date);
    todo!("A-domain")
}

/// Done part: `toggled_at` desc, then id asc (the fork's stash order).
pub fn stash_list(space: &SpaceData) -> ListView<Id> {
    let _ = space;
    todo!("A-domain")
}

/// Todo tasks scheduled before `today`, by (date, key, id).
pub fn overdue(space: &SpaceData, today: LocalDate) -> Vec<Id> {
    let _ = (space, today);
    todo!("A-domain")
}

/// The Today source (PLAN §5, new): overdue todo tasks, then today's list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodayView {
    pub overdue: Vec<Id>,
    pub today: ListView<Id>,
}

pub fn today_view(space: &SpaceData, today: LocalDate) -> TodayView {
    let _ = (space, today);
    todo!("A-domain")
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
    let _ = (space, from, to);
    todo!("A-domain")
}

/// One day of a plan or agenda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanDay {
    pub date: LocalDate,
    pub list: ListView<Id>,
    pub upcoming: Vec<Upcoming>,
}

/// `days` consecutive days from `from` (the plan's 2 weeks: `from` = a
/// Monday, `days` = 14; Today mode: `days` = 1).
pub fn plan(space: &SpaceData, from: LocalDate, days: u32) -> Vec<PlanDay> {
    let _ = (space, from, days);
    todo!("A-domain")
}

/// MCP `get_agenda`: the days `from..=to` (at most [`MAX_AGENDA_DAYS`],
/// else `Invalid`) and, when `from <= today`, the overdue tasks scheduled
/// before `from`. No upcoming projections.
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
    let _ = (space, from, to, today);
    todo!("A-domain")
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
    let _ = space;
    todo!("A-domain")
}

/// A task or template checklist by `(key, id)`.
pub fn checklist(space: &SpaceData, parent: ChecklistParent) -> Vec<Id> {
    let _ = (space, parent);
    todo!("A-domain")
}

/// Trashed tasks, newest first (ties by id desc).
pub fn trash_list(space: &SpaceData) -> Vec<Id> {
    let _ = space;
    todo!("A-domain")
}

/// The Yours/All filter (`docs/fork/assignees-and-members.md` §5): "Yours"
/// hides only tasks assigned to another member.
pub fn visible(assignee: Assignee, me: UserId, yours_only: bool) -> bool {
    !yours_only || !matches!(assignee, Assignee::User(u) if u != me)
}
