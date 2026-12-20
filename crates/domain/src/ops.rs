//! Operations: every mutation, as a pure function from a [`SpaceData`] to the
//! [`Write`]s it makes (ADR 0002 §Operations). The core, the server's MCP and
//! REST handlers, and the importer all go through these, so every surface
//! applies the same rules. Semantics follow `docs/fork/ordering-and-moves.md`,
//! `recurrence.md`, `assignees-and-members.md` and `trash-search-undo.md`,
//! except where `docs/deviations.md` says otherwise.
//!
//! Conventions:
//! - Operations validate against current rows and return `Err` without
//!   writes when anything is invalid; batch operations are all or nothing.
//! - A creation writes `CreatedAt = ctx.now_ms`, `CreatedBy = ctx.actor`, the
//!   required registers, and every field that differs from the defaults.
//! - Order keys come from `order_key::plan_move` over the destination list
//!   as displayed (todo items; ties by id), so a move is usually one write.
//! - Getting a day while having none stamps the project default assignee
//!   onto an `Unset` assignee (`assign_project_default`), on every path.

use crate::date::LocalDate;
use crate::error::DomainResult;
use crate::fields::Write;
use crate::ids::{Id, IdSource, UserId};
use crate::model::{Assignee, ChecklistParent, Creator, Nature, TaskState};
use crate::space::SpaceData;

/// What every operation knows about its caller and the moment.
pub struct Ctx<'a> {
    /// Wall clock (Unix ms) for `created_at`, `toggled_at`, `trashed_at`,
    /// `checked_at`.
    pub now_ms: i64,
    /// The caller's local date (devices: the shell's time zone; the server:
    /// `IWILLDO_TZ`).
    pub today: LocalDate,
    pub actor: Creator,
    pub ids: &'a mut dyn IdSource,
}

/// A position in an ordered destination list (the REST `placement`). Anchors
/// are ids of items in the destination list (a task for days and the stash,
/// a task or template for sections, a section for a project's sections);
/// another anchor is `Conflict("Placement anchor must be an entity in the
/// destination collection")`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Position {
    First,
    #[default]
    Last,
    Before(Id),
    After(Id),
}

/// A position in the sidebar tree (`docs/fork/ordering-and-moves.md` §4.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreePlacement {
    /// First or last child of `parent` (`None` = the root).
    Under { parent: Option<Id>, last: bool },
    /// Next to a sibling.
    Beside { sibling: Id, after: bool },
}

/// The writes of a creation, and the new id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    pub id: Id,
    pub writes: Vec<Write>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewTask {
    pub title: String,
    pub description: String,
    pub nature: Nature,
    pub assignee: Assignee,
    /// `None`: the inbox section.
    pub section: Option<Id>,
    pub position: Position,
    pub day: Option<(LocalDate, Position)>,
    pub stash: Option<Position>,
}

/// `None` leaves a field alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    /// A change sets `toggled_at = ctx.now_ms`.
    pub state: Option<TaskState>,
    pub nature: Option<Nature>,
    pub assignee: Option<Assignee>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplatePatch {
    pub title: Option<String>,
    pub description: Option<String>,
    /// Validated with `recurrence::validate_rule`.
    pub rule: Option<String>,
    pub start: Option<LocalDate>,
    pub nature: Option<Nature>,
    pub assignee: Option<Assignee>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewProject {
    pub title: String,
    pub icon: String,
    pub color: Option<String>,
    pub placement: TreePlacement,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectPatch {
    pub title: Option<String>,
    pub icon: Option<String>,
    pub color: Option<Option<String>>,
    pub default_assignee: Option<Option<UserId>>,
}

// ───────────────────────────── tasks ─────────────────────────────

/// Creates a task in its section (default: the inbox section), optionally
/// scheduled and/or stashed. Title trimmed; empty is `Invalid`.
pub fn create_task(space: &SpaceData, ctx: &mut Ctx, new: NewTask) -> DomainResult<Created> {
    let _ = (space, ctx, new);
    todo!("A-domain")
}

/// Edits tasks; all or nothing.
pub fn update_tasks(
    space: &SpaceData,
    ctx: &mut Ctx,
    patches: &[(Id, TaskPatch)],
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, patches);
    todo!("A-domain")
}

/// The selection toggle: every task becomes done if any is todo, else todo;
/// the changed ones share one `toggled_at`.
pub fn toggle_done(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// Schedules each task to `date` at `position` (in order); a task already on
/// `date` doesn't move unless `position` names an anchor. Keeps the stash
/// ("scheduling never unstashes"). Done tasks may be scheduled.
pub fn schedule(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    date: LocalDate,
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids, date, position);
    todo!("A-domain")
}

pub fn unschedule(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// Stashes each task at `position`; already stashed tasks stay put unless
/// `position` names an anchor. Keeps the day. Done tasks: `Conflict`.
pub fn stash(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids, position);
    todo!("A-domain")
}

pub fn unstash(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// Moves tasks into `section` at `position`, keeping day and stash. Done
/// tasks: `Conflict("Completed tasks cannot be moved")`.
pub fn move_to_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    section: Id,
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids, section, position);
    todo!("A-domain")
}

/// The move dialog: to the project's first section, appended in the given
/// order (deviation `move-1`: the fork's single-task dialog keeps the old key).
pub fn move_to_project(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    project: Id,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids, project);
    todo!("A-domain")
}

/// Puts tasks in the trash (`trashed_at = now`; day, stash and checklist
/// kept for restore). Unknown ids: `NotFound`.
pub fn trash(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// Takes tasks out of the trash. A home section that no longer exists sends
/// the task to the inbox section; a template that no longer exists detaches.
pub fn restore(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// "Delete forever" / "Empty trash" (trashed tasks only): tombstones the
/// tasks and their checklists.
pub fn purge(space: &SpaceData, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ids);
    todo!("A-domain")
}

/// The server's 30-day purge: every task with `trashed_at < now - 30 days`
/// (strict), as `purge`.
pub fn purge_expired(space: &SpaceData, now_ms: i64) -> Vec<Write> {
    let _ = (space, now_ms);
    todo!("A-domain")
}

/// New IWillDo behaviour (PLAN §5): schedules every overdue todo task to
/// `ctx.today`, appended in overdue order (date, then day order).
pub fn roll_overdue(space: &SpaceData, ctx: &mut Ctx) -> Vec<Write> {
    let _ = (space, ctx);
    todo!("A-domain")
}

/// Copy + paste: one copy per distinct task or template, right after its
/// original in the original's section, with copies of its checklist (todo).
/// Task copies are todo, untrashed, unlinked from templates, with no day or
/// stash; the caller then drops them on the paste target.
pub fn duplicate(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Created>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// Task → template (`docs/fork/recurrence.md` §7.1): a new template with the
/// task's title, description, nature, assignee, home and checklist;
/// `start = checkpoint = ctx.today`; the task is tombstoned (not trashed).
/// Refused for a recurring instance. The caller runs generation after.
pub fn convert_to_template(
    space: &SpaceData,
    ctx: &mut Ctx,
    task: Id,
    rule: &str,
) -> DomainResult<Created> {
    let _ = (space, ctx, task, rule);
    todo!("A-domain")
}

/// Template → task (§7.2): a todo task with the template's fields and
/// checklist, no day or stash; the template is deleted as `delete_templates`.
pub fn convert_to_task(space: &SpaceData, ctx: &mut Ctx, template: Id) -> DomainResult<Created> {
    let _ = (space, ctx, template);
    todo!("A-domain")
}

// ─────────────────────────── checklists ───────────────────────────

pub fn add_checklist_item(
    space: &SpaceData,
    ctx: &mut Ctx,
    parent: ChecklistParent,
    text: &str,
    position: Position,
) -> DomainResult<Created> {
    let _ = (space, ctx, parent, text, position);
    todo!("A-domain")
}

pub fn edit_checklist_item(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    text: &str,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, text);
    todo!("A-domain")
}

/// Checking moves the item to the top of the done group and sets
/// `checked_at`; unchecking keeps its key and clears it.
pub fn toggle_checklist_item(space: &SpaceData, ctx: &mut Ctx, id: Id) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id);
    todo!("A-domain")
}

pub fn delete_checklist_items(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

// ─────────────────────────── templates ───────────────────────────

/// Edits never touch generated instances.
pub fn update_template(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    patch: TemplatePatch,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, patch);
    todo!("A-domain")
}

/// Tombstones templates and their checklists and detaches their instances
/// (`template = None`). Templates are never trashed.
pub fn delete_templates(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

// ─────────────────── projects, folders and sections ───────────────────

/// Writes the inbox project and its section (deterministic ids) if missing.
pub fn ensure_inbox(space: &SpaceData, now_ms: i64) -> Vec<Write> {
    let _ = (space, now_ms);
    todo!("A-domain")
}

/// A project with the default sections `Week`, `Month`, `Ideas`.
pub fn create_project(space: &SpaceData, ctx: &mut Ctx, new: NewProject) -> DomainResult<Created> {
    let _ = (space, ctx, new);
    todo!("A-domain")
}

pub fn update_project(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    patch: ProjectPatch,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, patch);
    todo!("A-domain")
}

/// MCP semantics on every surface (deviation `del-1`): refused for the inbox
/// (`"the inbox cannot be deleted"`) and for a project holding templates;
/// otherwise its tasks go to the trash, its sections and the project are
/// tombstoned, and nested folders/projects lift into its place.
pub fn delete_projects(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

pub fn create_folder(
    space: &SpaceData,
    ctx: &mut Ctx,
    title: &str,
    placement: TreePlacement,
) -> DomainResult<Created> {
    let _ = (space, ctx, title, placement);
    todo!("A-domain")
}

pub fn rename_folder(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    title: &str,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, title);
    todo!("A-domain")
}

/// Tombstones folders; their children lift into their place.
pub fn delete_folders(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}

/// `moveProjectTreeNode` with its errors (`"Project or folder not found"`,
/// `"Sibling not found"`, `"Parent not found"`, `"Cannot move a folder or
/// project into itself"`); re-keys siblings only on ties.
pub fn move_tree_node(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    placement: TreePlacement,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, placement);
    todo!("A-domain")
}

pub fn create_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    project: Id,
    title: &str,
    position: Position,
) -> DomainResult<Created> {
    let _ = (space, ctx, project, title, position);
    todo!("A-domain")
}

pub fn rename_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    title: &str,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, title);
    todo!("A-domain")
}

/// Reorders a section, or moves it to another project (REST); the inbox
/// section can't move and the inbox can't receive sections.
pub fn move_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    project: Id,
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, id, project, position);
    todo!("A-domain")
}

/// Refused for the inbox section and for a section holding templates
/// (deviation `del-1`); otherwise its tasks go to the trash and it is
/// tombstoned.
pub fn delete_sections(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = (space, ctx, ids);
    todo!("A-domain")
}
