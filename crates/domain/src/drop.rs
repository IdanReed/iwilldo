//! Drop rules (ADR 0002 §Gestures): the fork's `canDropModel` and
//! `appHandleDrop`/`appHandleDropMany` (`docs/fork/ordering-and-moves.md`
//! §5), owned by the domain so every shell and every gesture (pointer drag,
//! `Ctrl-hjkl`, cut + paste, the mobile schedule sheet) decides the same way.
//! Shells report `(sources, target, edge)`; nothing else.

use crate::date::LocalDate;
use crate::error::DomainResult;
use crate::fields::{Field, TaskField, Write};
use crate::ids::Id;
use crate::model::{ChecklistParent, TaskState};
use crate::ops::place::{
    Batch, checklist_keys, compact, day_keys, project_section_keys, section_keys, stash_keys,
};
use crate::ops::{
    Ctx, checklist_writes, day_writes, duplicate, home_writes, section_order_writes, stash_writes,
};
use crate::space::SpaceData;

/// A dragged row, as the list it is shown in sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropSource {
    /// A task row in a section (or a search result, the trash excluded).
    Task(Id),
    /// A task's row in its day (`id` = the task).
    DayEntry(Id),
    /// A task's row in the stash (`id` = the task).
    StashEntry(Id),
    Template(Id),
    Checklist(Id),
    Section(Id),
}

/// Where it was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropTarget {
    Task(Id),
    DayEntry(Id),
    StashEntry(Id),
    Template(Id),
    Checklist(Id),
    /// The checklist container of a task or template (`role: "checklist"`).
    TaskChecklist(Id),
    TemplateChecklist(Id),
    /// A section header.
    Section(Id),
    /// A project in the sidebar: its first section.
    Project(Id),
    /// A day column / header.
    Day(LocalDate),
    /// The stash column / header.
    Stash,
}

/// Row targets: `Top` = before, `Bottom` = after. Containers (section,
/// project, day, stash, checklist container): `Top` = prepend, `Bottom` =
/// append.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Edge {
    #[default]
    Top,
    Bottom,
}

// ───────────────────── the facts a drop is decided on ─────────────────────

/// The fork's `modelType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelType {
    Task,
    DayEntry,
    StashEntry,
    Template,
    Checklist,
    Section,
    Project,
    Day,
    Stash,
}

/// The fork's `modelId` (entries are keyed by their task here, but their
/// model type tells them apart from the task row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelId {
    Id(Id),
    Date(LocalDate),
    Stash,
}

/// `DropModelData`: what a row shows about itself.
#[derive(Clone, Copy, Debug)]
struct Data {
    model: ModelType,
    id: ModelId,
    /// `task: {id, state, projectSectionId}` on task, entry and task
    /// checklist rows.
    task: Option<(Id, TaskState, Id)>,
    /// `dailyListId`: the day the row's task is planned for.
    day: Option<LocalDate>,
    /// A template's section.
    section: Option<Id>,
    /// A section's project.
    project: Option<Id>,
    /// `role: "checklist"`.
    checklist_role: bool,
}

impl Data {
    fn new(model: ModelType, id: ModelId) -> Data {
        Data {
            model,
            id,
            task: None,
            day: None,
            section: None,
            project: None,
            checklist_role: false,
        }
    }
}

/// A live task's facts as a `model` row; `None` if the task is gone or
/// trashed, or the row doesn't exist (an entry needs a day / stash key).
fn task_data(space: &SpaceData, id: Id, model: ModelType) -> Option<Data> {
    let task = space.tasks.get(&id).filter(|t| t.trashed_at.is_none())?;
    match model {
        ModelType::DayEntry if task.day.is_none() => return None,
        ModelType::StashEntry if task.stash.is_none() => return None,
        _ => {}
    }
    Some(Data {
        task: Some((id, task.state, space.home_section(&task.home))),
        day: task.day.as_ref().map(|d| d.date),
        ..Data::new(model, ModelId::Id(id))
    })
}

fn template_data(space: &SpaceData, id: Id) -> Option<Data> {
    let template = space.templates.get(&id)?;
    Some(Data {
        section: Some(space.home_section(&template.home)),
        ..Data::new(ModelType::Template, ModelId::Id(id))
    })
}

fn source_data(space: &SpaceData, source: DropSource) -> Option<Data> {
    match source {
        DropSource::Task(id) => task_data(space, id, ModelType::Task),
        DropSource::DayEntry(id) => task_data(space, id, ModelType::DayEntry),
        DropSource::StashEntry(id) => task_data(space, id, ModelType::StashEntry),
        DropSource::Template(id) => template_data(space, id),
        DropSource::Checklist(id) => space
            .checklist
            .contains_key(&id)
            .then(|| Data::new(ModelType::Checklist, ModelId::Id(id))),
        DropSource::Section(id) => section_data(space, id),
    }
}

/// A live section ([`SpaceData::section_is_live`]): an orphaned one shows
/// nowhere, so it is no drop's source or target.
fn section_data(space: &SpaceData, id: Id) -> Option<Data> {
    let section = space
        .sections
        .get(&id)
        .filter(|_| space.section_is_live(id))?;
    Some(Data {
        project: Some(section.project),
        ..Data::new(ModelType::Section, ModelId::Id(id))
    })
}

fn target_data(space: &SpaceData, target: DropTarget) -> Option<Data> {
    match target {
        DropTarget::Task(id) => task_data(space, id, ModelType::Task),
        DropTarget::DayEntry(id) => task_data(space, id, ModelType::DayEntry),
        DropTarget::StashEntry(id) => task_data(space, id, ModelType::StashEntry),
        DropTarget::Template(id) => template_data(space, id),
        DropTarget::Checklist(id) => space
            .checklist
            .contains_key(&id)
            .then(|| Data::new(ModelType::Checklist, ModelId::Id(id))),
        DropTarget::TaskChecklist(id) => Some(Data {
            checklist_role: true,
            ..task_data(space, id, ModelType::Task)?
        }),
        DropTarget::TemplateChecklist(id) => Some(Data {
            checklist_role: true,
            ..template_data(space, id)?
        }),
        DropTarget::Section(id) => section_data(space, id),
        DropTarget::Project(id) => space
            .projects
            .contains_key(&id)
            .then(|| Data::new(ModelType::Project, ModelId::Id(id))),
        DropTarget::Day(date) => Some(Data::new(ModelType::Day, ModelId::Date(date))),
        DropTarget::Stash => Some(Data::new(ModelType::Stash, ModelId::Stash)),
    }
}

/// `shouldMoveOutOfStash`: a stash row dropped anywhere but the stash.
fn leaves_stash(source: ModelType, target: ModelType) -> bool {
    source == ModelType::StashEntry && !matches!(target, ModelType::StashEntry | ModelType::Stash)
}

/// `canDropModel` (`dropRules.ts:192-282`), verbatim in structure.
fn can_drop_data(source: &Data, target: &Data) -> bool {
    if source.model == target.model && source.id == target.id {
        return false;
    }
    // Another appearance of the same task.
    if let (Some(s), Some(t)) = (source.task, target.task)
        && s.0 == t.0
    {
        return false;
    }
    if target.checklist_role && source.model != ModelType::Checklist {
        return false;
    }
    // Already on that day.
    if target.model == ModelType::Day
        && source.task.is_some()
        && source.day.is_some()
        && source.day.map(ModelId::Date) == Some(target.id)
    {
        return false;
    }
    if target.model == ModelType::Section {
        if source.model == ModelType::Section {
            return source.project == target.project;
        }
        let section = match (source.task, source.model) {
            (Some((_, _, section)), _) => Some(section),
            (None, ModelType::Template) => source.section,
            _ => None,
        };
        // Already in that section.
        if section.is_some() && section.map(ModelId::Id) == Some(target.id) {
            return false;
        }
    }

    // Leaving the stash moves the underlying task, then removes its entry.
    let dropped = if leaves_stash(source.model, target.model) {
        ModelType::Task
    } else {
        source.model
    };
    let is_todo_task = matches!(
        dropped,
        ModelType::Task | ModelType::DayEntry | ModelType::StashEntry
    ) && source.task.is_some_and(|t| t.1 == TaskState::Todo);
    let is_section_item = is_todo_task || dropped == ModelType::Template;
    let target_todo = target.task.is_some_and(|t| t.1 == TaskState::Todo);

    match target.model {
        ModelType::Task => target_todo && (is_section_item || dropped == ModelType::Checklist),
        ModelType::Template => is_section_item || dropped == ModelType::Checklist,
        ModelType::DayEntry | ModelType::StashEntry => target_todo && is_todo_task,
        ModelType::Day | ModelType::Stash => is_todo_task,
        ModelType::Project | ModelType::Section => {
            matches!(dropped, ModelType::Task | ModelType::Template)
                || (dropped == ModelType::DayEntry && is_todo_task)
                || dropped == target.model
        }
        ModelType::Checklist => dropped == ModelType::Checklist,
    }
}

/// `canDropModel` over current rows: false if either side is missing or the
/// fork's acceptance matrix rejects it (§5.2), including "already in that
/// section/day", self drops and drops onto another appearance of the same
/// task. A stash entry dropped anywhere but the stash is judged as its task.
/// Trashed tasks are missing rows.
pub fn can_drop(space: &SpaceData, source: DropSource, target: DropTarget) -> bool {
    match (source_data(space, source), target_data(space, target)) {
        (Some(source), Some(target)) => can_drop_data(&source, &target),
        _ => false,
    }
}

// ───────────────────────────── effects ─────────────────────────────

fn is_container(target: DropTarget) -> bool {
    matches!(
        target,
        DropTarget::Section(_)
            | DropTarget::Project(_)
            | DropTarget::Day(_)
            | DropTarget::Stash
            | DropTarget::TaskChecklist(_)
            | DropTarget::TemplateChecklist(_)
    )
}

/// The index after `edge` of `target` in `list` without `moved`.
fn next_to(list: &[(Id, &str)], moved: Id, target: Id, edge: Edge) -> usize {
    let at = list
        .iter()
        .filter(|(id, _)| *id != moved)
        .position(|(id, _)| *id == target)
        .expect("a validated drop target is in its list");
    match edge {
        Edge::Top => at,
        Edge::Bottom => at + 1,
    }
}

/// Prepend (`Top`) or append (`Bottom`) in `list` without `moved`.
fn end(list: &[(Id, &str)], moved: Id, edge: Edge) -> usize {
    match edge {
        Edge::Top => 0,
        Edge::Bottom => list.iter().filter(|(id, _)| *id != moved).count(),
    }
}

/// The section a task or template row shows in.
fn row_section(space: &SpaceData, id: Id) -> Id {
    space
        .tasks
        .get(&id)
        .map(|t| space.home_section(&t.home))
        .or_else(|| {
            space
                .templates
                .get(&id)
                .map(|t| space.home_section(&t.home))
        })
        .expect("a validated row exists")
}

/// Moves task or template `item` into `section`: next to `row` or, without
/// a row, to the section's start/end.
fn move_home(space: &SpaceData, item: Id, section: Id, row: Option<Id>, edge: Edge) -> Vec<Write> {
    let list = section_keys(space, section);
    let to = match row {
        Some(row) => next_to(&list, item, row, edge),
        None => end(&list, item, edge),
    };
    home_writes(space, item, section, to)
}

fn move_checklist_item(
    space: &SpaceData,
    item: Id,
    parent: ChecklistParent,
    row: Option<Id>,
    edge: Edge,
) -> Vec<Write> {
    let list = checklist_keys(space, parent);
    let to = match row {
        Some(row) => next_to(&list, item, row, edge),
        None => end(&list, item, edge),
    };
    checklist_writes(space, item, parent, to)
}

fn unschedule(task: Id) -> Write {
    Write {
        id: task,
        field: Field::Task(TaskField::Day(None)),
    }
}

fn unstash(task: Id) -> Write {
    Write {
        id: task,
        field: Field::Task(TaskField::Stash(None)),
    }
}

/// `appHandleDrop` after validation: the target type's `handleDrop` with
/// the stash entry unwrapped, then the stash entry removed.
fn handle_drop(
    space: &SpaceData,
    source: DropSource,
    target: DropTarget,
    edge: Edge,
) -> Vec<Write> {
    let target_model = target_data(space, target).map(|t| t.model);
    let leaving = matches!(source, DropSource::StashEntry(_))
        && target_model.is_some_and(|t| leaves_stash(ModelType::StashEntry, t));
    let source = match source {
        DropSource::StashEntry(id) if leaving => DropSource::Task(id),
        other => other,
    };

    let mut writes = match (target, source) {
        // Section rows: next to the row, in the row's section. A day entry
        // moves its task and keeps the day.
        (
            DropTarget::Task(row) | DropTarget::Template(row),
            DropSource::Task(item) | DropSource::DayEntry(item) | DropSource::Template(item),
        ) => move_home(space, item, row_section(space, row), Some(row), edge),
        (DropTarget::Task(row), DropSource::Checklist(item))
        | (DropTarget::TaskChecklist(row), DropSource::Checklist(item)) => {
            move_checklist_item(space, item, ChecklistParent::Task(row), None, edge)
        }
        (DropTarget::Template(row), DropSource::Checklist(item))
        | (DropTarget::TemplateChecklist(row), DropSource::Checklist(item)) => {
            move_checklist_item(space, item, ChecklistParent::Template(row), None, edge)
        }
        (DropTarget::Checklist(row), DropSource::Checklist(item)) => {
            let parent = space.checklist[&row].parent;
            move_checklist_item(space, item, parent, Some(row), edge)
        }
        // Section headers: sections reorder; items go first or last.
        (DropTarget::Section(row), DropSource::Section(section)) => {
            let project = space.sections[&row].project;
            let list = project_section_keys(space, project);
            let to = next_to(&list, section, row, edge);
            section_order_writes(space, section, project, to)
        }
        (
            DropTarget::Section(section),
            DropSource::Task(item) | DropSource::DayEntry(item) | DropSource::Template(item),
        ) => move_home(space, item, section, None, edge),
        // A project: its first section.
        (
            DropTarget::Project(project),
            DropSource::Task(item) | DropSource::DayEntry(item) | DropSource::Template(item),
        ) => match project_section_keys(space, project).first() {
            Some(&(section, _)) => move_home(space, item, section, None, edge),
            None => Vec::new(),
        },
        // Days.
        (DropTarget::Day(date), DropSource::Task(task) | DropSource::DayEntry(task)) => {
            let list = day_keys(space, date);
            day_writes(space, task, date, end(&list, task, edge))
        }
        (DropTarget::DayEntry(row), DropSource::Task(task) | DropSource::DayEntry(task)) => {
            let date = space.tasks[&row].day.as_ref().expect("validated").date;
            let list = day_keys(space, date);
            day_writes(space, task, date, next_to(&list, task, row, edge))
        }
        // The stash; a day entry leaves its day.
        (
            DropTarget::Stash,
            DropSource::Task(task) | DropSource::DayEntry(task) | DropSource::StashEntry(task),
        ) => {
            let list = stash_keys(space);
            let mut writes = stash_writes(space, task, end(&list, task, edge));
            if matches!(source, DropSource::DayEntry(_)) {
                writes.push(unschedule(task));
            }
            writes
        }
        (
            DropTarget::StashEntry(row),
            DropSource::Task(task) | DropSource::DayEntry(task) | DropSource::StashEntry(task),
        ) => {
            let list = stash_keys(space);
            let mut writes = stash_writes(space, task, next_to(&list, task, row, edge));
            if matches!(source, DropSource::DayEntry(_)) {
                writes.push(unschedule(task));
            }
            writes
        }
        _ => Vec::new(),
    };
    if leaving && let DropSource::Task(task) = source {
        writes.push(unstash(task));
    }
    writes
}

/// `appHandleDropMany`: each accepted source is dropped in turn (order
/// preserved as the fork does, iterating in reverse when prepending into a
/// container or inserting after a row), each against the working copy left
/// by the previous one; rejected sources are skipped. Effects per target are
/// §5.3's table: a stash entry leaving the stash loses its stash position; a
/// day entry dropped into the stash loses its day; a day entry dropped on a
/// section/project/task row moves its task and keeps the day.
///
/// Checklist containers count as containers, and so does a task or template
/// row receiving only checklist items (it prepends/appends them to its
/// checklist), so a multi-item drop keeps its order there too.
pub fn drop(
    space: &SpaceData,
    ctx: &mut Ctx,
    sources: &[DropSource],
    target: DropTarget,
    edge: Edge,
) -> Vec<Write> {
    let _ = ctx;
    let container = is_container(target)
        || (matches!(target, DropTarget::Task(_) | DropTarget::Template(_))
            && !sources.is_empty()
            && sources
                .iter()
                .all(|s| matches!(s, DropSource::Checklist(_))));
    let ordered: Vec<DropSource> = if container == (edge == Edge::Top) {
        sources.iter().rev().copied().collect()
    } else {
        sources.to_vec()
    };
    let mut batch = Batch::new(space);
    for source in ordered {
        // Validate current rows before moving anything or removing a stash entry.
        if !can_drop(&batch.work, source, target) {
            continue;
        }
        let writes = handle_drop(&batch.work, source, target, edge);
        batch.push(writes);
    }
    batch.finish(space)
}

/// Copy + paste (`pasteListItemCopies`): a copy of each distinct task or
/// template right after its original (`ops::duplicate`), the copies the
/// target would reject discarded before anything is written, then the rest
/// dropped on the target in order. Returns the kept copies' ids and all the
/// writes; nothing when the target rejects every copy.
pub fn paste_copies(
    space: &SpaceData,
    ctx: &mut Ctx,
    ids: &[Id],
    target: DropTarget,
    edge: Edge,
) -> DomainResult<(Vec<Id>, Vec<Write>)> {
    let created = duplicate(space, ctx, ids)?;
    let all: Vec<Write> = created.iter().flat_map(|c| c.writes.clone()).collect();
    let probe = space.applied(&all);
    let source_of = |id: Id| {
        if probe.templates.contains_key(&id) {
            DropSource::Template(id)
        } else {
            DropSource::Task(id)
        }
    };
    let kept: Vec<_> = created
        .into_iter()
        .filter(|c| can_drop(&probe, source_of(c.id), target))
        .collect();
    if kept.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut writes: Vec<Write> = kept.iter().flat_map(|c| c.writes.clone()).collect();
    let work = space.applied(&writes);
    let sources: Vec<DropSource> = kept.iter().map(|c| source_of(c.id)).collect();
    writes.extend(drop(&work, ctx, &sources, target, edge));
    Ok((kept.iter().map(|c| c.id).collect(), compact(space, writes)))
}
