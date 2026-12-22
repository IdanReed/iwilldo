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
//!   as displayed (todo items; ties by id), so a move is usually one write;
//!   a tie or exhausted keys re-key only the smallest run of rows around
//!   the insertion point that makes room (review M1 #3).
//!   The key bounds also count the list's done and trashed rows (which keep
//!   their keys), so a new key never ties with one of them; a move that
//!   leaves an item where it already is writes nothing.
//! - Texts stay within the sync bounds (`crate::text`), so what an
//!   operation writes always passes `validate_shape`: one-line texts
//!   (titles, checklist text, icons) have their line breaks joined with
//!   spaces (as the importer, mig-5) and are trimmed; a title, checklist
//!   item or icon over 1 KiB, or a description or rule over 16 KiB, is
//!   `Invalid("Title is too long (max 1024 bytes)")` and the like.
//! - A task or template is where `SpaceData::home_section` shows it: in its
//!   home section while that section and its project exist, else in the
//!   inbox section (a delete racing a create, move or restore on another
//!   device, review M1 #1). Its `home` register keeps its value until an
//!   operation moves it; sections whose project is gone are `NotFound`.
//! - Getting a day while having none stamps the project default assignee
//!   onto an `Unset` assignee (`assign_project_default`), on every path.
//! - Returned writes are compacted: one write per register (the last), and
//!   none that leaves the space unchanged.
//! - Ids that no longer exist, and trashed tasks for everything but
//!   `restore`/`purge`, are `NotFound` with the fork's MCP wording
//!   (`task <id> not found`); see each function for its other messages.

pub(crate) mod place;
pub(crate) mod tree;

use std::collections::BTreeSet;

use crate::date::LocalDate;
use crate::error::{DomainError, DomainResult};
use crate::fields::{
    ChecklistField, Field, FolderField, ProjectField, SectionField, TaskField, TemplateField, Write,
};
use crate::ids::{Id, IdSource, UserId, inbox_project_id, inbox_section_id};
use crate::model::{
    Assignee, ChecklistParent, Creator, DayPlacement, Home, Nature, Task, TaskState, Template,
};
use crate::order_key::key_between;
use crate::space::SpaceData;
use crate::text::{MAX_TEXT_LEN, MAX_TITLE_LEN, check_len, one_line};
use place::{
    ANCHOR_NOT_IN_LIST, ANCHOR_NOT_IN_STASH, Batch, batch_order, checklist_keys, compact, day_keys,
    distinct, index_of, place, project_section_keys, section_keys, shows_in_day, shows_in_section,
    shows_in_stash, stash_keys,
};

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

// ───────────────────────────── helpers ─────────────────────────────

fn task_w(id: Id, field: TaskField) -> Write {
    Write {
        id,
        field: Field::Task(field),
    }
}

fn template_w(id: Id, field: TemplateField) -> Write {
    Write {
        id,
        field: Field::Template(field),
    }
}

fn checklist_w(id: Id, field: ChecklistField) -> Write {
    Write {
        id,
        field: Field::Checklist(field),
    }
}

fn section_w(id: Id, field: SectionField) -> Write {
    Write {
        id,
        field: Field::Section(field),
    }
}

fn project_w(id: Id, field: ProjectField) -> Write {
    Write {
        id,
        field: Field::Project(field),
    }
}

fn folder_w(id: Id, field: FolderField) -> Write {
    Write {
        id,
        field: Field::Folder(field),
    }
}

fn task_not_found(id: Id) -> DomainError {
    DomainError::not_found(format!("task {id} not found"))
}

/// A task that exists and is not in the trash.
pub(crate) fn live_task(space: &SpaceData, id: Id) -> DomainResult<&Task> {
    space
        .tasks
        .get(&id)
        .filter(|t| t.trashed_at.is_none())
        .ok_or_else(|| task_not_found(id))
}

fn template(space: &SpaceData, id: Id) -> DomainResult<&Template> {
    space
        .templates
        .get(&id)
        .ok_or_else(|| DomainError::not_found(format!("template {id} not found")))
}

/// A live section ([`SpaceData::section_is_live`]): one whose project is
/// gone shows nowhere, so it is `NotFound` too.
fn require_section(space: &SpaceData, id: Id) -> DomainResult<()> {
    if space.section_is_live(id) {
        Ok(())
    } else {
        Err(DomainError::not_found(format!("section {id} not found")))
    }
}

/// One line (line breaks become spaces, as the importer's mig-5), trimmed;
/// empty is `Invalid("title is empty")`, longer than [`MAX_TITLE_LEN`]
/// bytes `Invalid("Title is too long (max 1024 bytes)")`. Every title an
/// operation writes passes the sync bounds (review M1 #5).
fn title(text: &str) -> DomainResult<String> {
    let text = one_line(text);
    let text = text.trim();
    if text.is_empty() {
        return Err(DomainError::invalid("title is empty"));
    }
    check_len(text, MAX_TITLE_LEN, "Title")?;
    Ok(text.to_owned())
}

/// A description (Markdown, any lines): at most [`MAX_TEXT_LEN`] bytes, else
/// `Invalid("Description is too long (max 16384 bytes)")`.
fn description(text: String) -> DomainResult<String> {
    check_len(&text, MAX_TEXT_LEN, "Description")?;
    Ok(text)
}

/// Checklist text: one line, trimmed, may be empty; at most
/// [`MAX_TITLE_LEN`] bytes, else `Invalid("Checklist item is too long (max
/// 1024 bytes)")`.
fn checklist_text(text: &str) -> DomainResult<String> {
    let text = one_line(text);
    let text = text.trim();
    check_len(text, MAX_TITLE_LEN, "Checklist item")?;
    Ok(text.to_owned())
}

/// A project icon: one line, trimmed, may be empty; at most
/// [`MAX_TITLE_LEN`] bytes, else `Invalid("Icon is too long (max 1024
/// bytes)")`.
fn icon(text: &str) -> DomainResult<String> {
    let text = one_line(text);
    let text = text.trim();
    check_len(text, MAX_TITLE_LEN, "Icon")?;
    Ok(text.to_owned())
}

/// A rule: at most [`MAX_TEXT_LEN`] bytes (`Invalid("Rule is too long (max
/// 16384 bytes)")`) and `recurrence::validate_rule`.
fn rule(text: &str) -> DomainResult<()> {
    check_len(text, MAX_TEXT_LEN, "Rule")?;
    crate::recurrence::validate_rule(text)
}

const COLOR_PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

/// A preset key or `#rrggbb` (the fork's `projectColors` / custom colour).
pub(crate) fn valid_color(color: &str) -> bool {
    COLOR_PRESETS.contains(&color)
        || (color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

fn check_color(color: &Option<String>) -> DomainResult<()> {
    match color {
        Some(c) if !valid_color(c) => Err(DomainError::invalid(format!("invalid colour {c:?}"))),
        _ => Ok(()),
    }
}

/// `assignProjectDefaultOwner`: a task getting a day while it has none takes
/// its project's default assignee if its own is `Unset`.
fn default_assignee_stamp(space: &SpaceData, task: Id) -> Option<Write> {
    let t = space.tasks.get(&task)?;
    if t.day.is_some() || t.assignee != Assignee::Unset {
        return None;
    }
    let user = space
        .project_of_section(space.home_section(&t.home))?
        .default_assignee?;
    Some(task_w(task, TaskField::Assignee(Assignee::User(user))))
}

/// Home writes putting task or template `item` at `to` of `section`.
pub(crate) fn home_writes(space: &SpaceData, item: Id, section: Id, to: usize) -> Vec<Write> {
    let list = section_keys(space, section);
    place(&list, item, to)
        .into_iter()
        .map(|(id, key)| {
            let home = Home { section, key };
            if space.templates.contains_key(&id) {
                template_w(id, TemplateField::Home(home))
            } else {
                task_w(id, TaskField::Home(home))
            }
        })
        .collect()
}

/// Index of `position` in `section` for `item` (anchors: its todo items).
pub(crate) fn section_index(
    space: &SpaceData,
    item: Id,
    section: Id,
    position: Position,
) -> DomainResult<usize> {
    let list = section_keys(space, section);
    index_of(
        &list,
        item,
        position,
        |a| shows_in_section(space, section, a),
        ANCHOR_NOT_IN_LIST,
    )
}

/// Day writes putting `task` at `to` of `date`'s list, with the default
/// assignee stamp when it had no day.
pub(crate) fn day_writes(space: &SpaceData, task: Id, date: LocalDate, to: usize) -> Vec<Write> {
    let list = day_keys(space, date);
    let mut writes: Vec<Write> = place(&list, task, to)
        .into_iter()
        .map(|(id, key)| task_w(id, TaskField::Day(Some(DayPlacement { date, key }))))
        .collect();
    writes.extend(default_assignee_stamp(space, task));
    writes
}

pub(crate) fn day_index(
    space: &SpaceData,
    task: Id,
    date: LocalDate,
    position: Position,
) -> DomainResult<usize> {
    let list = day_keys(space, date);
    index_of(
        &list,
        task,
        position,
        |a| shows_in_day(space, date, a),
        ANCHOR_NOT_IN_LIST,
    )
}

pub(crate) fn stash_writes(space: &SpaceData, task: Id, to: usize) -> Vec<Write> {
    let list = stash_keys(space);
    place(&list, task, to)
        .into_iter()
        .map(|(id, key)| task_w(id, TaskField::Stash(Some(key))))
        .collect()
}

pub(crate) fn stash_index(space: &SpaceData, task: Id, position: Position) -> DomainResult<usize> {
    let list = stash_keys(space);
    index_of(
        &list,
        task,
        position,
        |a| shows_in_stash(space, a),
        ANCHOR_NOT_IN_STASH,
    )
}

/// Checklist writes putting `item` at `to` of `parent`'s checklist (and
/// under `parent` if it was elsewhere).
pub(crate) fn checklist_writes(
    space: &SpaceData,
    item: Id,
    parent: ChecklistParent,
    to: usize,
) -> Vec<Write> {
    let list = checklist_keys(space, parent);
    let mut writes: Vec<Write> = place(&list, item, to)
        .into_iter()
        .map(|(id, key)| checklist_w(id, ChecklistField::Key(key)))
        .collect();
    if space
        .checklist
        .get(&item)
        .is_some_and(|c| c.parent != parent)
    {
        writes.push(checklist_w(item, ChecklistField::Parent(parent)));
    }
    writes
}

/// Section-order writes putting `section` at `to` of `project`'s sections
/// (and into `project` if it was elsewhere).
pub(crate) fn section_order_writes(
    space: &SpaceData,
    section: Id,
    project: Id,
    to: usize,
) -> Vec<Write> {
    let list = project_section_keys(space, project);
    let mut writes: Vec<Write> = place(&list, section, to)
        .into_iter()
        .map(|(id, key)| section_w(id, SectionField::Key(key)))
        .collect();
    if space
        .sections
        .get(&section)
        .is_some_and(|s| s.project != project)
    {
        writes.push(section_w(section, SectionField::Project(project)));
    }
    writes
}

/// The inbox's section for tasks without one: the deterministic inbox
/// section, written first (with the inbox) if missing. If that id was ever
/// tombstoned, the inbox's first section, else a fresh one (the fork
/// re-creates an inbox section when its last one was deleted).
fn inbox_section(batch: &mut Batch, ctx: &mut Ctx) -> DomainResult<Id> {
    let id = inbox_section_id(batch.work.id);
    if !batch.work.sections.contains_key(&id) {
        let writes = ensure_inbox(&batch.work, ctx.now_ms);
        batch.push(writes);
    }
    if batch.work.sections.contains_key(&id) {
        return Ok(id);
    }
    let inbox = inbox_project_id(batch.work.id);
    if !batch.work.projects.contains_key(&inbox) {
        return Err(DomainError::not_found(format!("section {id} not found")));
    }
    if let Some(&(first, _)) = project_section_keys(&batch.work, inbox).first() {
        return Ok(first);
    }
    let fresh = ctx.ids.next_id();
    batch.push(vec![
        section_w(fresh, SectionField::CreatedAt(ctx.now_ms)),
        section_w(fresh, SectionField::Project(inbox)),
        section_w(fresh, SectionField::Title("Inbox".to_owned())),
        section_w(fresh, SectionField::Key(first_key())),
    ]);
    Ok(fresh)
}

fn first_key() -> String {
    key_between(None, None).expect("open bounds always have room")
}

fn creator_w(actor: Creator) -> Option<TaskField> {
    (actor != Creator::default()).then_some(TaskField::CreatedBy(actor))
}

// ───────────────────────────── tasks ─────────────────────────────

/// Creates a task in its section (default: the inbox section), optionally
/// scheduled and/or stashed. Title trimmed; empty is `Invalid`. A missing
/// section is `NotFound("section <id> not found")`.
pub fn create_task(space: &SpaceData, ctx: &mut Ctx, new: NewTask) -> DomainResult<Created> {
    let title = title(&new.title)?;
    let description = description(new.description)?;
    let mut batch = Batch::new(space);
    let section = match new.section {
        Some(section) => {
            require_section(space, section)?;
            section
        }
        None => inbox_section(&mut batch, ctx)?,
    };
    let id = ctx.ids.next_id();
    let to = section_index(&batch.work, id, section, new.position)?;
    let mut fields = vec![TaskField::CreatedAt(ctx.now_ms), TaskField::Title(title)];
    fields.extend(creator_w(ctx.actor));
    if !description.is_empty() {
        fields.push(TaskField::Description(description));
    }
    if new.nature != Nature::Unknown {
        fields.push(TaskField::Nature(new.nature));
    }
    if new.assignee != Assignee::Unset {
        fields.push(TaskField::Assignee(new.assignee));
    }
    let mut writes: Vec<Write> = fields.into_iter().map(|f| task_w(id, f)).collect();
    // Placeholder home so the task materialises; `home_writes` sets the key.
    writes.push(task_w(
        id,
        TaskField::Home(Home {
            section,
            key: String::new(),
        }),
    ));
    let homes = home_writes(&batch.work, id, section, to);
    batch.push(writes);
    batch.push(homes);
    if let Some((date, position)) = new.day {
        let to = day_index(&batch.work, id, date, position)?;
        let writes = day_writes(&batch.work, id, date, to);
        batch.push(writes);
    }
    if let Some(position) = new.stash {
        let to = stash_index(&batch.work, id, position)?;
        let writes = stash_writes(&batch.work, id, to);
        batch.push(writes);
    }
    Ok(Created {
        id,
        writes: batch.finish(space),
    })
}

/// Edits tasks; all or nothing.
pub fn update_tasks(
    space: &SpaceData,
    ctx: &mut Ctx,
    patches: &[(Id, TaskPatch)],
) -> DomainResult<Vec<Write>> {
    let mut batch = Batch::new(space);
    for (id, patch) in patches {
        let task = live_task(&batch.work, *id)?;
        let mut fields = Vec::new();
        if let Some(text) = &patch.title {
            fields.push(TaskField::Title(title(text)?));
        }
        if let Some(text) = &patch.description {
            fields.push(TaskField::Description(description(text.clone())?));
        }
        if let Some(state) = patch.state
            && state != task.state
        {
            fields.push(TaskField::State(state));
            fields.push(TaskField::ToggledAt(ctx.now_ms));
        }
        if let Some(nature) = patch.nature {
            fields.push(TaskField::Nature(nature));
        }
        if let Some(assignee) = patch.assignee {
            fields.push(TaskField::Assignee(assignee));
        }
        batch.push(fields.into_iter().map(|f| task_w(*id, f)).collect());
    }
    Ok(batch.finish(space))
}

/// The selection toggle: every task becomes done if any is todo, else todo;
/// the changed ones share one `toggled_at`.
pub fn toggle_done(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let ids = distinct(ids);
    let tasks = ids
        .iter()
        .map(|&id| live_task(space, id))
        .collect::<DomainResult<Vec<_>>>()?;
    let state = if tasks.iter().any(|t| t.state == TaskState::Todo) {
        TaskState::Done
    } else {
        TaskState::Todo
    };
    Ok(tasks
        .iter()
        .filter(|t| t.state != state)
        .flat_map(|t| {
            [
                task_w(t.id, TaskField::State(state)),
                task_w(t.id, TaskField::ToggledAt(ctx.now_ms)),
            ]
        })
        .collect())
}

/// Schedules each task to `date` at `position` (in order), also a task
/// already on `date` (the fork's REST: `last` on its own day moves it to the
/// end; callers with no position in mind leave such a task alone, as MCP and
/// REST without a placement do). Keeps the stash ("scheduling never
/// unstashes"). Done tasks may be scheduled.
pub fn schedule(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    date: LocalDate,
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let ids = distinct(ids);
    for &id in &ids {
        live_task(space, id)?;
    }
    let mut batch = Batch::new(space);
    for id in batch_order(&ids, position) {
        let to = day_index(&batch.work, id, date, position)?;
        let writes = day_writes(&batch.work, id, date, to);
        batch.push(writes);
    }
    Ok(batch.finish(space))
}

pub fn unschedule(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let mut writes = Vec::new();
    for id in distinct(ids) {
        if live_task(space, id)?.day.is_some() {
            writes.push(task_w(id, TaskField::Day(None)));
        }
    }
    Ok(writes)
}

/// Stashes each task at `position`; already stashed tasks stay put unless
/// `position` names an anchor. Keeps the day. Done tasks:
/// `Conflict("completed tasks cannot be stashed")` (the MCP wording); an
/// anchor that isn't a stashed task: `Conflict("Placement anchor must be a
/// task in the destination stash")`.
pub fn stash(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let ids = distinct(ids);
    for &id in &ids {
        if live_task(space, id)?.state == TaskState::Done {
            return Err(DomainError::conflict("completed tasks cannot be stashed"));
        }
    }
    let mut batch = Batch::new(space);
    for id in batch_order(&ids, position) {
        let stashed = batch.work.tasks[&id].stash.is_some();
        if stashed && matches!(position, Position::First | Position::Last) {
            continue;
        }
        let to = stash_index(&batch.work, id, position)?;
        let writes = stash_writes(&batch.work, id, to);
        batch.push(writes);
    }
    Ok(batch.finish(space))
}

pub fn unstash(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let mut writes = Vec::new();
    for id in distinct(ids) {
        if live_task(space, id)?.stash.is_some() {
            writes.push(task_w(id, TaskField::Stash(None)));
        }
    }
    Ok(writes)
}

/// Moves tasks into `section` at `position`, keeping day and stash. Done
/// tasks: `Conflict("Completed tasks cannot be moved")`; a missing section:
/// `NotFound("section <id> not found")` (checked per task in order, as the
/// fork's MCP does).
pub fn move_to_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    section: Id,
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let ids = distinct(ids);
    for &id in &ids {
        if live_task(space, id)?.state == TaskState::Done {
            return Err(DomainError::conflict("Completed tasks cannot be moved"));
        }
        require_section(space, section)?;
    }
    let mut batch = Batch::new(space);
    for id in batch_order(&ids, position) {
        let to = section_index(&batch.work, id, section, position)?;
        let writes = home_writes(&batch.work, id, section, to);
        batch.push(writes);
    }
    Ok(batch.finish(space))
}

/// The move dialog: to the project's first section, appended in the given
/// order (deviation `move-1`: the fork's single-task dialog keeps the old key).
/// Takes tasks (done ones too, as the fork's dialog) and templates; keeps
/// days and stash. `NotFound("project <id> not found")`, `Conflict("No
/// sections found")`.
pub fn move_to_project(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    project: Id,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    if !space.projects.contains_key(&project) {
        return Err(DomainError::not_found(format!(
            "project {project} not found"
        )));
    }
    let Some(&(section, _)) = project_section_keys(space, project).first() else {
        return Err(DomainError::conflict("No sections found"));
    };
    let ids = distinct(ids);
    for &id in &ids {
        if !space.templates.contains_key(&id) {
            live_task(space, id)?;
        }
    }
    let mut batch = Batch::new(space);
    for id in ids {
        let to = section_index(&batch.work, id, section, Position::Last)?;
        let writes = home_writes(&batch.work, id, section, to);
        batch.push(writes);
    }
    Ok(batch.finish(space))
}

/// Puts tasks in the trash (`trashed_at = now`; day, stash and checklist
/// kept for restore). Unknown ids: `NotFound`.
pub fn trash(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let ids = distinct(ids);
    for &id in &ids {
        live_task(space, id)?;
    }
    Ok(ids
        .into_iter()
        .map(|id| task_w(id, TaskField::TrashedAt(Some(ctx.now_ms))))
        .collect())
}

/// Takes tasks out of the trash. A home section that no longer exists sends
/// the task to the inbox section (keeping its key, as the fork); a template
/// that no longer exists detaches. Tasks not in the trash are left alone;
/// unknown ids are `NotFound`.
pub fn restore(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let ids = distinct(ids);
    for &id in &ids {
        if !space.tasks.contains_key(&id) {
            return Err(task_not_found(id));
        }
    }
    let mut batch = Batch::new(space);
    for id in ids {
        let task = batch.work.tasks[&id].clone();
        if task.trashed_at.is_none() {
            continue;
        }
        let mut writes = vec![task_w(id, TaskField::TrashedAt(None))];
        if !batch.work.section_is_live(task.home.section) {
            let section = inbox_section(&mut batch, ctx)?;
            writes.push(task_w(
                id,
                TaskField::Home(Home {
                    section,
                    key: task.home.key.clone(),
                }),
            ));
        }
        if let Some(link) = task.template
            && !batch.work.templates.contains_key(&link.template)
        {
            writes.push(task_w(id, TaskField::Template(None)));
        }
        batch.push(writes);
    }
    Ok(batch.finish(space))
}

/// "Delete forever" / "Empty trash" (trashed tasks only): tombstones the
/// tasks and their checklists. A task not in the trash:
/// `Conflict("task <id> is not in the trash")`.
pub fn purge(space: &SpaceData, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let ids = distinct(ids);
    for &id in &ids {
        let task = space.tasks.get(&id).ok_or_else(|| task_not_found(id))?;
        if task.trashed_at.is_none() {
            return Err(DomainError::conflict(format!(
                "task {id} is not in the trash"
            )));
        }
    }
    Ok(tombstone_tasks(space, &ids))
}

fn tombstone_tasks(space: &SpaceData, ids: &[Id]) -> Vec<Write> {
    let mut writes = Vec::new();
    for &id in ids {
        for item in crate::query::checklist(space, ChecklistParent::Task(id)) {
            writes.push(checklist_w(item, ChecklistField::Deleted(true)));
        }
        writes.push(task_w(id, TaskField::Deleted(true)));
    }
    writes
}

/// The server's 30-day purge: every task with `trashed_at < now - 30 days`
/// (strict), as `purge`.
pub fn purge_expired(space: &SpaceData, now_ms: i64) -> Vec<Write> {
    let cutoff = now_ms - crate::TRASH_RETENTION_MS;
    let expired: Vec<Id> = space
        .tasks
        .values()
        .filter(|t| t.trashed_at.is_some_and(|at| at < cutoff))
        .map(|t| t.id)
        .collect();
    tombstone_tasks(space, &expired)
}

/// New IWillDo behaviour (PLAN §5): schedules every overdue todo task to
/// `ctx.today`, appended in overdue order (date, then day order).
pub fn roll_overdue(space: &SpaceData, ctx: &mut Ctx) -> Vec<Write> {
    let today = ctx.today;
    let mut batch = Batch::new(space);
    for id in crate::query::overdue(space, today) {
        let to = day_keys(&batch.work, today)
            .iter()
            .filter(|(other, _)| *other != id)
            .count();
        let writes = day_writes(&batch.work, id, today, to);
        batch.push(writes);
    }
    batch.finish(space)
}

/// Copy + paste: one copy per distinct task or template, right after its
/// original in the original's section, with copies of its checklist (todo).
/// Task copies are todo, untrashed, unlinked from templates, with no day or
/// stash; the caller then drops them on the paste target
/// (`drop::paste_copies` does both, as the fork's `pasteListItemCopies`).
/// Copies belong to `ctx.actor` (`created_by`), as the fork's.
pub fn duplicate(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Created>> {
    let ids = distinct(ids);
    for &id in &ids {
        if !space.templates.contains_key(&id) {
            live_task(space, id)?;
        }
    }
    let mut batch = Batch::new(space);
    let mut created = Vec::new();
    for original in ids {
        let copy = ctx.ids.next_id();
        let (section, mut writes) = if let Some(task) = batch.work.tasks.get(&original) {
            let home = batch.work.shown_home(&task.home);
            let section = home.section;
            let mut fields = vec![
                TaskField::CreatedAt(ctx.now_ms),
                TaskField::Title(task.title.clone()),
                TaskField::Home(home),
            ];
            fields.extend(creator_w(ctx.actor));
            if !task.description.is_empty() {
                fields.push(TaskField::Description(task.description.clone()));
            }
            if task.nature != Nature::Unknown {
                fields.push(TaskField::Nature(task.nature));
            }
            if task.assignee != Assignee::Unset {
                fields.push(TaskField::Assignee(task.assignee));
            }
            let writes: Vec<Write> = fields.into_iter().map(|f| task_w(copy, f)).collect();
            (section, writes)
        } else {
            let t = &batch.work.templates[&original];
            let home = batch.work.shown_home(&t.home);
            let section = home.section;
            let mut fields = vec![
                TemplateField::CreatedAt(ctx.now_ms),
                TemplateField::Title(t.title.clone()),
                TemplateField::Rule(t.rule.clone()),
                TemplateField::Start(t.start),
                TemplateField::Home(home),
                TemplateField::Checkpoint(ctx.today),
            ];
            if ctx.actor != Creator::default() {
                fields.push(TemplateField::CreatedBy(ctx.actor));
            }
            if !t.description.is_empty() {
                fields.push(TemplateField::Description(t.description.clone()));
            }
            if t.nature != Nature::Unknown {
                fields.push(TemplateField::Nature(t.nature));
            }
            if t.assignee != Assignee::Unset {
                fields.push(TemplateField::Assignee(t.assignee));
            }
            let writes: Vec<Write> = fields.into_iter().map(|f| template_w(copy, f)).collect();
            (section, writes)
        };
        // Right after the original: the index after it in the full list.
        let list = section_keys(&batch.work, section);
        let to = list
            .iter()
            .position(|(id, _)| *id == original)
            .map_or(list.len(), |i| i + 1);
        let parent = if batch.work.tasks.contains_key(&original) {
            ChecklistParent::Task(original)
        } else {
            ChecklistParent::Template(original)
        };
        let checklist = copy_checklist(&batch.work, ctx, parent, copy_parent(parent, copy), true);
        // Keyed before the copy exists, so it never ties with its original.
        let homes = home_writes(&batch.work, copy, section, to);
        batch.push(writes.clone());
        batch.push(homes.clone());
        batch.push(checklist.clone());
        writes.extend(homes);
        writes.extend(checklist);
        created.push(Created {
            id: copy,
            writes: compact(space, writes),
        });
    }
    Ok(created)
}

fn copy_parent(parent: ChecklistParent, id: Id) -> ChecklistParent {
    match parent {
        ChecklistParent::Task(_) => ChecklistParent::Task(id),
        ChecklistParent::Template(_) => ChecklistParent::Template(id),
    }
}

/// Copies of `from`'s checklist under `to`, todo, keeping their keys. A
/// paste copy belongs to `ctx.actor`; a conversion keeps each item's creator.
fn copy_checklist(
    space: &SpaceData,
    ctx: &mut Ctx,
    from: ChecklistParent,
    to: ChecklistParent,
    copier_owns: bool,
) -> Vec<Write> {
    let mut writes = Vec::new();
    for item_id in crate::query::checklist(space, from) {
        let item = &space.checklist[&item_id];
        let id = ctx.ids.next_id();
        let creator = if copier_owns {
            ctx.actor
        } else {
            item.created_by
        };
        writes.push(checklist_w(id, ChecklistField::CreatedAt(ctx.now_ms)));
        writes.push(checklist_w(id, ChecklistField::Parent(to)));
        writes.push(checklist_w(id, ChecklistField::Key(item.key.clone())));
        if !item.text.is_empty() {
            writes.push(checklist_w(id, ChecklistField::Text(item.text.clone())));
        }
        if creator != Creator::default() {
            writes.push(checklist_w(id, ChecklistField::CreatedBy(creator)));
        }
    }
    writes
}

/// Task → template (`docs/fork/recurrence.md` §7.1): a new template with the
/// task's title, description, nature, assignee, home and checklist;
/// `start = checkpoint = ctx.today`; the task is tombstoned (not trashed).
/// Refused for a recurring instance. The caller runs generation after.
/// The template keeps the task's `created_at` and creator (`keepCreatedBy`).
pub fn convert_to_template(
    space: &SpaceData,
    ctx: &mut Ctx,
    task: Id,
    rule: &str,
) -> DomainResult<Created> {
    let t = live_task(space, task)?.clone();
    if t.template.is_some() {
        return Err(DomainError::conflict(
            "a recurring task can't become a template",
        ));
    }
    self::rule(rule)?;
    let id = ctx.ids.next_id();
    if id == task {
        return Err(DomainError::invalid("Conversion needs a new ID"));
    }
    let mut fields = vec![
        TemplateField::CreatedAt(t.created_at),
        TemplateField::Title(t.title.clone()),
        TemplateField::Rule(rule.to_owned()),
        TemplateField::Start(ctx.today),
        TemplateField::Home(space.shown_home(&t.home)),
    ];
    if t.created_by != Creator::default() {
        fields.push(TemplateField::CreatedBy(t.created_by));
    }
    if !t.description.is_empty() {
        fields.push(TemplateField::Description(t.description.clone()));
    }
    if t.nature != Nature::Unknown {
        fields.push(TemplateField::Nature(t.nature));
    }
    if t.assignee != Assignee::Unset {
        fields.push(TemplateField::Assignee(t.assignee));
    }
    let mut writes: Vec<Write> = fields.into_iter().map(|f| template_w(id, f)).collect();
    writes.extend(copy_checklist(
        space,
        ctx,
        ChecklistParent::Task(task),
        ChecklistParent::Template(id),
        false,
    ));
    writes.extend(tombstone_tasks(space, &[task]));
    Ok(Created {
        id,
        writes: compact(space, writes),
    })
}

/// Template → task (§7.2): a todo task with the template's fields and
/// checklist, no day or stash; the template is deleted as `delete_templates`.
/// The task keeps the template's `created_at` and creator.
pub fn convert_to_task(space: &SpaceData, ctx: &mut Ctx, template_id: Id) -> DomainResult<Created> {
    let t = template(space, template_id)?.clone();
    let id = ctx.ids.next_id();
    if id == template_id {
        return Err(DomainError::invalid("Conversion needs a new ID"));
    }
    let mut fields = vec![
        TaskField::CreatedAt(t.created_at),
        TaskField::Title(t.title.clone()),
        TaskField::Home(space.shown_home(&t.home)),
        TaskField::ToggledAt(ctx.now_ms),
    ];
    if t.created_by != Creator::default() {
        fields.push(TaskField::CreatedBy(t.created_by));
    }
    if !t.description.is_empty() {
        fields.push(TaskField::Description(t.description.clone()));
    }
    if t.nature != Nature::Unknown {
        fields.push(TaskField::Nature(t.nature));
    }
    if t.assignee != Assignee::Unset {
        fields.push(TaskField::Assignee(t.assignee));
    }
    let mut writes: Vec<Write> = fields.into_iter().map(|f| task_w(id, f)).collect();
    writes.extend(copy_checklist(
        space,
        ctx,
        ChecklistParent::Template(template_id),
        ChecklistParent::Task(id),
        false,
    ));
    writes.extend(delete_templates(space, ctx, &[template_id])?);
    Ok(Created {
        id,
        writes: compact(space, writes),
    })
}

// ─────────────────────────── checklists ───────────────────────────

fn checklist_parent_exists(space: &SpaceData, parent: ChecklistParent) -> DomainResult<()> {
    match parent {
        ChecklistParent::Task(id) => live_task(space, id).map(|_| ()),
        ChecklistParent::Template(id) => template(space, id).map(|_| ()),
    }
}

/// A new item (text trimmed, may be empty) at `position` in its parent's
/// checklist (anchors: items of that checklist).
pub fn add_checklist_item(
    space: &SpaceData,
    ctx: &mut Ctx,
    parent: ChecklistParent,
    text: &str,
    position: Position,
) -> DomainResult<Created> {
    checklist_parent_exists(space, parent)?;
    let text = checklist_text(text)?;
    let id = ctx.ids.next_id();
    let list = checklist_keys(space, parent);
    let to = index_of(
        &list,
        id,
        position,
        |a| space.checklist.get(&a).is_some_and(|c| c.parent == parent),
        ANCHOR_NOT_IN_LIST,
    )?;
    let mut writes = vec![
        checklist_w(id, ChecklistField::CreatedAt(ctx.now_ms)),
        checklist_w(id, ChecklistField::Parent(parent)),
    ];
    if ctx.actor != Creator::default() {
        writes.push(checklist_w(id, ChecklistField::CreatedBy(ctx.actor)));
    }
    if !text.is_empty() {
        writes.push(checklist_w(id, ChecklistField::Text(text)));
    }
    // Keyed before the item exists (it would sit first with the default key).
    writes.extend(checklist_writes(space, id, parent, to));
    Ok(Created {
        id,
        writes: compact(space, writes),
    })
}

/// Sets an item's text (trimmed). An edit that arrives after the item was
/// deleted is ignored, as the fork ignores a stale editor save; an id that
/// never existed is `NotFound("Checklist item not found")`.
pub fn edit_checklist_item(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    text: &str,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    if space.tombstones.contains(&id) {
        return Ok(Vec::new());
    }
    if !space.checklist.contains_key(&id) {
        return Err(DomainError::not_found("Checklist item not found"));
    }
    Ok(compact(
        space,
        vec![checklist_w(id, ChecklistField::Text(checklist_text(text)?))],
    ))
}

/// Checking moves the item to the top of the done group and sets
/// `checked_at`; unchecking keeps its key and clears it.
pub fn toggle_checklist_item(space: &SpaceData, ctx: &mut Ctx, id: Id) -> DomainResult<Vec<Write>> {
    let item = space
        .checklist
        .get(&id)
        .ok_or_else(|| DomainError::not_found("Checklist item not found"))?;
    if item.done {
        return Ok(vec![
            checklist_w(id, ChecklistField::Done(false)),
            checklist_w(id, ChecklistField::CheckedAt(None)),
        ]);
    }
    let siblings: Vec<Id> = crate::query::checklist(space, item.parent)
        .into_iter()
        .filter(|other| *other != id)
        .collect();
    let to = siblings
        .iter()
        .position(|other| space.checklist[other].done)
        .unwrap_or(siblings.len());
    let mut writes = vec![
        checklist_w(id, ChecklistField::Done(true)),
        checklist_w(id, ChecklistField::CheckedAt(Some(ctx.now_ms))),
    ];
    writes.extend(checklist_writes(space, id, item.parent, to));
    Ok(writes)
}

pub fn delete_checklist_items(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let mut writes = Vec::new();
    for id in distinct(ids) {
        if space.tombstones.contains(&id) {
            continue;
        }
        if !space.checklist.contains_key(&id) {
            return Err(DomainError::not_found("Checklist item not found"));
        }
        writes.push(checklist_w(id, ChecklistField::Deleted(true)));
    }
    Ok(writes)
}

// ─────────────────────────── templates ───────────────────────────

/// Edits never touch generated instances, nor the checkpoint (a new rule
/// applies from the checkpoint day on, as the fork).
pub fn update_template(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    patch: TemplatePatch,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    template(space, id)?;
    let mut fields = Vec::new();
    if let Some(text) = &patch.title {
        fields.push(TemplateField::Title(title(text)?));
    }
    if let Some(text) = patch.description {
        fields.push(TemplateField::Description(description(text)?));
    }
    if let Some(text) = patch.rule {
        rule(&text)?;
        fields.push(TemplateField::Rule(text));
    }
    if let Some(start) = patch.start {
        fields.push(TemplateField::Start(start));
    }
    if let Some(nature) = patch.nature {
        fields.push(TemplateField::Nature(nature));
    }
    if let Some(assignee) = patch.assignee {
        fields.push(TemplateField::Assignee(assignee));
    }
    Ok(compact(
        space,
        fields.into_iter().map(|f| template_w(id, f)).collect(),
    ))
}

/// Tombstones templates and their checklists and detaches their instances
/// (`template = None`). Templates are never trashed.
pub fn delete_templates(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let ids = distinct(ids);
    for &id in &ids {
        template(space, id)?;
    }
    let mut writes = Vec::new();
    for id in ids {
        for task in space.tasks.values() {
            if task.template.is_some_and(|link| link.template == id) {
                writes.push(task_w(task.id, TaskField::Template(None)));
            }
        }
        for item in crate::query::checklist(space, ChecklistParent::Template(id)) {
            writes.push(checklist_w(item, ChecklistField::Deleted(true)));
        }
        writes.push(template_w(id, TemplateField::Deleted(true)));
    }
    Ok(writes)
}

// ─────────────────── projects, folders and sections ───────────────────

/// Writes the inbox project and its section (deterministic ids) if missing.
pub fn ensure_inbox(space: &SpaceData, now_ms: i64) -> Vec<Write> {
    let project = inbox_project_id(space.id);
    let section = inbox_section_id(space.id);
    let mut writes = Vec::new();
    if !space.projects.contains_key(&project) {
        if space.tombstones.contains(&project) {
            return writes;
        }
        writes.extend([
            project_w(project, ProjectField::CreatedAt(now_ms)),
            project_w(project, ProjectField::Title("Inbox".to_owned())),
            project_w(project, ProjectField::Inbox(true)),
            project_w(project, ProjectField::Key(first_key())),
        ]);
    }
    if !space.sections.contains_key(&section) && !space.tombstones.contains(&section) {
        writes.extend([
            section_w(section, SectionField::CreatedAt(now_ms)),
            section_w(section, SectionField::Project(project)),
            section_w(section, SectionField::Title("Inbox".to_owned())),
            section_w(section, SectionField::Key(first_key())),
        ]);
    }
    writes
}

/// The parent and the index a new or moved tree node goes to. `Under` a
/// parent that is not a folder or non-inbox project:
/// `NotFound("folder or project <id> not found")`; `Beside` an unknown
/// sibling: `NotFound("Sibling not found")`.
fn new_tree_slot(
    tree: &tree::Tree,
    placement: TreePlacement,
) -> DomainResult<(Option<Id>, Vec<Id>, usize)> {
    match placement {
        TreePlacement::Under { parent, last } => {
            if let Some(p) = parent
                && !tree.parent.contains_key(&p)
            {
                return Err(DomainError::not_found(format!(
                    "folder or project {p} not found"
                )));
            }
            let siblings = tree.children_of(parent).to_vec();
            let to = if last { siblings.len() } else { 0 };
            Ok((parent, siblings, to))
        }
        TreePlacement::Beside { sibling, after } => {
            let parent = *tree
                .parent
                .get(&sibling)
                .ok_or_else(|| DomainError::not_found("Sibling not found"))?;
            let siblings = tree.children_of(parent).to_vec();
            let at = siblings
                .iter()
                .position(|s| *s == sibling)
                .expect("a node is among its parent's children");
            Ok((parent, siblings, at + usize::from(after)))
        }
    }
}

/// Key writes for a new tree node `id` at `to` among `siblings`.
fn new_tree_key(space: &SpaceData, id: Id, siblings: &[Id], to: usize) -> Vec<(Id, String)> {
    let list: Vec<(Id, &str)> = siblings.iter().map(|&s| (s, tree::key(space, s))).collect();
    place(&list, id, to)
}

fn tree_key_w(space: &SpaceData, id: Id, key: String) -> Write {
    if space.folders.contains_key(&id) {
        folder_w(id, FolderField::Key(key))
    } else {
        project_w(id, ProjectField::Key(key))
    }
}

/// A project with the default sections `Week`, `Month`, `Ideas`. Title
/// trimmed and required; the colour must be a preset key or `#rrggbb`.
pub fn create_project(space: &SpaceData, ctx: &mut Ctx, new: NewProject) -> DomainResult<Created> {
    let Created { id, mut writes } = create_bare_project(space, ctx, new)?;
    let mut key = None::<String>;
    for name in ["Week", "Month", "Ideas"] {
        let section = ctx.ids.next_id();
        let next = key_between(key.as_deref(), None).expect("an open end has room");
        writes.extend([
            section_w(section, SectionField::CreatedAt(ctx.now_ms)),
            section_w(section, SectionField::Project(id)),
            section_w(section, SectionField::Title(name.to_owned())),
            section_w(section, SectionField::Key(next.clone())),
        ]);
        if ctx.actor != Creator::default() {
            writes.push(section_w(section, SectionField::CreatedBy(ctx.actor)));
        }
        key = Some(next);
    }
    Ok(Created { id, writes })
}

/// [`create_project`] without the default sections ("Week", "Month",
/// "Ideas"): for callers that give the project sections of their own (MCP's
/// `create_project` with `sections`, which replace the defaults), followed
/// by [`create_section`]s.
pub fn create_bare_project(
    space: &SpaceData,
    ctx: &mut Ctx,
    new: NewProject,
) -> DomainResult<Created> {
    let title = title(&new.title)?;
    let icon = icon(&new.icon)?;
    check_color(&new.color)?;
    let tree = tree::build(space);
    let (parent, siblings, to) = new_tree_slot(&tree, new.placement)?;
    let id = ctx.ids.next_id();
    let mut writes = vec![
        project_w(id, ProjectField::CreatedAt(ctx.now_ms)),
        project_w(id, ProjectField::Title(title)),
    ];
    if ctx.actor != Creator::default() {
        writes.push(project_w(id, ProjectField::CreatedBy(ctx.actor)));
    }
    if !icon.is_empty() {
        writes.push(project_w(id, ProjectField::Icon(icon)));
    }
    if new.color.is_some() {
        writes.push(project_w(id, ProjectField::Color(new.color)));
    }
    if parent.is_some() {
        writes.push(project_w(id, ProjectField::Parent(parent)));
    }
    for (node, key) in new_tree_key(space, id, &siblings, to) {
        writes.push(if node == id {
            project_w(id, ProjectField::Key(key))
        } else {
            tree_key_w(space, node, key)
        });
    }
    Ok(Created { id, writes })
}

/// `NotFound("project <id> not found")`; a title is trimmed and required, a
/// colour must be a preset key or `#rrggbb`. The inbox may be renamed.
pub fn update_project(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    patch: ProjectPatch,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    if !space.projects.contains_key(&id) {
        return Err(DomainError::not_found(format!("project {id} not found")));
    }
    let mut writes = Vec::new();
    if let Some(text) = &patch.title {
        writes.push(project_w(id, ProjectField::Title(title(text)?)));
    }
    if let Some(text) = patch.icon {
        writes.push(project_w(id, ProjectField::Icon(icon(&text)?)));
    }
    if let Some(color) = patch.color {
        check_color(&color)?;
        writes.push(project_w(id, ProjectField::Color(color)));
    }
    if let Some(user) = patch.default_assignee {
        writes.push(project_w(id, ProjectField::DefaultAssignee(user)));
    }
    Ok(compact(space, writes))
}

/// The tasks shown in `section`, live or trashed.
fn section_tasks(space: &SpaceData, section: Id) -> impl Iterator<Item = &Task> {
    space
        .tasks
        .values()
        .filter(move |t| space.home_section(&t.home) == section)
}

fn has_templates(space: &SpaceData, section: Id) -> bool {
    space
        .templates
        .values()
        .any(|t| space.home_section(&t.home) == section)
}

/// MCP semantics on every surface (deviation `del-1`): refused for the inbox
/// (`"the inbox cannot be deleted"`) and for a project holding templates;
/// otherwise its tasks go to the trash, its sections and the project are
/// tombstoned, and nested folders/projects lift into its place.
pub fn delete_projects(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let ids = distinct(ids);
    for &id in &ids {
        let project = space
            .projects
            .get(&id)
            .ok_or_else(|| DomainError::not_found(format!("project {id} not found")))?;
        if project.inbox {
            return Err(DomainError::conflict("the inbox cannot be deleted"));
        }
        if crate::query::project_sections(space, id)
            .into_iter()
            .any(|s| has_templates(space, s))
        {
            return Err(DomainError::conflict(format!(
                "project \"{}\" has recurring templates; delete or move them in the app first",
                project.title
            )));
        }
    }
    let mut writes = Vec::new();
    for &id in &ids {
        for section in crate::query::project_sections(space, id) {
            for task in section_tasks(space, section).filter(|t| t.trashed_at.is_none()) {
                writes.push(task_w(task.id, TaskField::TrashedAt(Some(ctx.now_ms))));
            }
            writes.push(section_w(section, SectionField::Deleted(true)));
        }
    }
    writes.extend(lift_and_tombstone(space, &ids));
    Ok(compact(space, writes))
}

/// Stores cycle repairs, lifts the children of the deleted tree nodes into
/// their place, and tombstones the nodes.
fn lift_and_tombstone(space: &SpaceData, ids: &[Id]) -> Vec<Write> {
    let tree = tree::build(space);
    let deleted: BTreeSet<Id> = ids.iter().copied().collect();
    let mut writes = tree::repair_writes(space, &tree);
    writes.extend(tree::lift_children(space, &tree, &deleted));
    for &id in ids {
        writes.push(if space.folders.contains_key(&id) {
            folder_w(id, FolderField::Deleted(true))
        } else {
            project_w(id, ProjectField::Deleted(true))
        });
    }
    writes
}

/// A folder (title trimmed and required) at `placement`.
pub fn create_folder(
    space: &SpaceData,
    ctx: &mut Ctx,
    title_text: &str,
    placement: TreePlacement,
) -> DomainResult<Created> {
    let title = title(title_text)?;
    let tree = tree::build(space);
    let (parent, siblings, to) = new_tree_slot(&tree, placement)?;
    let id = ctx.ids.next_id();
    let mut writes = vec![
        folder_w(id, FolderField::CreatedAt(ctx.now_ms)),
        folder_w(id, FolderField::Title(title)),
    ];
    if parent.is_some() {
        writes.push(folder_w(id, FolderField::Parent(parent)));
    }
    for (node, key) in new_tree_key(space, id, &siblings, to) {
        writes.push(if node == id {
            folder_w(id, FolderField::Key(key))
        } else {
            tree_key_w(space, node, key)
        });
    }
    Ok(Created { id, writes })
}

/// `NotFound("folder <id> not found")`; the title is trimmed and required.
pub fn rename_folder(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    title_text: &str,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    if !space.folders.contains_key(&id) {
        return Err(DomainError::not_found(format!("folder {id} not found")));
    }
    Ok(compact(
        space,
        vec![folder_w(id, FolderField::Title(title(title_text)?))],
    ))
}

/// Tombstones folders; their children lift into their place.
pub fn delete_folders(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    let ids = distinct(ids);
    for &id in &ids {
        if !space.folders.contains_key(&id) {
            return Err(DomainError::not_found(format!("folder {id} not found")));
        }
    }
    Ok(compact(space, lift_and_tombstone(space, &ids)))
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
    let _ = ctx;
    let tree = tree::build(space);
    if !tree.parent.contains_key(&id) {
        return Err(DomainError::not_found("Project or folder not found"));
    }
    let repairs = tree::repair_writes(space, &tree);
    let (parent, siblings, index) = match placement {
        TreePlacement::Beside { sibling, after } => {
            if sibling == id {
                return Ok(compact(space, repairs));
            }
            let parent = *tree
                .parent
                .get(&sibling)
                .ok_or_else(|| DomainError::not_found("Sibling not found"))?;
            let siblings: Vec<Id> = tree
                .children_of(parent)
                .iter()
                .copied()
                .filter(|s| *s != id)
                .collect();
            let at = siblings
                .iter()
                .position(|s| *s == sibling)
                .expect("a node is among its parent's children");
            (parent, siblings, at + usize::from(after))
        }
        TreePlacement::Under { parent, last } => {
            if let Some(p) = parent
                && !tree.parent.contains_key(&p)
            {
                return Err(DomainError::not_found("Parent not found"));
            }
            let siblings: Vec<Id> = tree
                .children_of(parent)
                .iter()
                .copied()
                .filter(|s| *s != id)
                .collect();
            let index = if last { siblings.len() } else { 0 };
            (parent, siblings, index)
        }
    };
    if let Some(p) = parent
        && tree.is_within(id, p)
    {
        return Err(DomainError::invalid(
            "Cannot move a folder or project into itself",
        ));
    }
    let mut ordered = siblings;
    ordered.insert(index, id);
    let mut writes = repairs;
    writes.extend(tree::write_children(
        space,
        parent,
        &ordered,
        &BTreeSet::from([id]),
    ));
    Ok(compact(space, writes))
}

/// A section (title trimmed and required) at `position` among `project`'s
/// sections. `NotFound("project <id> not found")`; the inbox:
/// `Conflict("Inbox project cannot contain project sections")`.
pub fn create_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    project: Id,
    title_text: &str,
    position: Position,
) -> DomainResult<Created> {
    let p = space
        .projects
        .get(&project)
        .ok_or_else(|| DomainError::not_found(format!("project {project} not found")))?;
    if p.inbox {
        return Err(DomainError::conflict(
            "Inbox project cannot contain project sections",
        ));
    }
    let title = title(title_text)?;
    let id = ctx.ids.next_id();
    let list = project_section_keys(space, project);
    let to = index_of(
        &list,
        id,
        position,
        |a| space.sections.get(&a).is_some_and(|s| s.project == project),
        ANCHOR_NOT_IN_LIST,
    )?;
    let mut writes = vec![
        section_w(id, SectionField::CreatedAt(ctx.now_ms)),
        section_w(id, SectionField::Project(project)),
        section_w(id, SectionField::Title(title)),
    ];
    if ctx.actor != Creator::default() {
        writes.push(section_w(id, SectionField::CreatedBy(ctx.actor)));
    }
    writes.extend(
        place(&list, id, to)
            .into_iter()
            .map(|(s, key)| section_w(s, SectionField::Key(key))),
    );
    Ok(Created { id, writes })
}

/// `NotFound("section <id> not found")`; the title is trimmed and required.
pub fn rename_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    title_text: &str,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    require_section(space, id)?;
    Ok(compact(
        space,
        vec![section_w(id, SectionField::Title(title(title_text)?))],
    ))
}

/// Reorders a section, or moves it to another project (REST); the inbox
/// section can't move and the inbox can't receive sections. Errors (the
/// fork's REST wording): `NotFound("section <id> not found")`,
/// `Conflict("Inbox section cannot be moved")`, `NotFound("project <id> not
/// found")`, `Conflict("Inbox project cannot contain project sections")`,
/// anchors that aren't sections of the destination project.
pub fn move_section(
    space: &SpaceData,
    ctx: &mut Ctx,
    id: Id,
    project: Id,
    position: Position,
) -> DomainResult<Vec<Write>> {
    let _ = ctx;
    require_section(space, id)?;
    if space.project_of_section(id).is_some_and(|p| p.inbox) {
        return Err(DomainError::conflict("Inbox section cannot be moved"));
    }
    let destination = space
        .projects
        .get(&project)
        .ok_or_else(|| DomainError::not_found(format!("project {project} not found")))?;
    if destination.inbox {
        return Err(DomainError::conflict(
            "Inbox project cannot contain project sections",
        ));
    }
    let list = project_section_keys(space, project);
    let to = index_of(
        &list,
        id,
        position,
        |a| space.sections.get(&a).is_some_and(|s| s.project == project),
        ANCHOR_NOT_IN_LIST,
    )?;
    Ok(compact(space, section_order_writes(space, id, project, to)))
}

/// Refused for the inbox section and for a section holding templates
/// (deviation `del-1`); otherwise its tasks go to the trash and it is
/// tombstoned. Errors: `NotFound("section <id> not found")`,
/// `Conflict("Inbox section cannot be deleted")`, `Conflict("section
/// \"<title>\" has recurring templates; delete or move them in the app
/// first")`.
pub fn delete_sections(space: &SpaceData, ctx: &mut Ctx, ids: &[Id]) -> DomainResult<Vec<Write>> {
    let ids = distinct(ids);
    for &id in &ids {
        require_section(space, id)?;
        if space.project_of_section(id).is_some_and(|p| p.inbox) {
            return Err(DomainError::conflict("Inbox section cannot be deleted"));
        }
        if has_templates(space, id) {
            return Err(DomainError::conflict(format!(
                "section \"{}\" has recurring templates; delete or move them in the app first",
                space.sections[&id].title
            )));
        }
    }
    let mut writes = Vec::new();
    for id in ids {
        for task in section_tasks(space, id).filter(|t| t.trashed_at.is_none()) {
            writes.push(task_w(task.id, TaskField::TrashedAt(Some(ctx.now_ms))));
        }
        writes.push(section_w(id, SectionField::Deleted(true)));
    }
    Ok(writes)
}
