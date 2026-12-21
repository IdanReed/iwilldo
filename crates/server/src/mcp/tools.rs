//! The 16 tools: space resolution (`openSpace`), the batch rules (all or
//! nothing, entries see the earlier ones, `Nothing was applied. Entry #N:`),
//! the domain operations each write runs through `write_space`, and the
//! read-back after a write (`docs/mcp.md`; the fork's `server.ts`/`bulk.ts`).
//!
//! Each surface's exact error texts are checked here before the domain
//! runs, since the domain's messages can't match both MCP and REST.

use std::collections::BTreeMap;

use iwilldo_domain::ops::{self, Ctx, Position, TaskPatch, TreePlacement};
use iwilldo_domain::{
    Assignee, ChecklistParent, Field, Id, IdSource, LocalDate, Nature, SpaceData, SpaceId,
    TaskState, Write, query,
};
use serde_json::Value;

use super::args::{self, Patch, Placement, typed};
use super::backend::Backend;
use super::render::{View, Viewer};
use crate::{ApiFailure, Caller};

/// A tool's text, or an `isError` text.
pub type ToolResult = Result<String, String>;

/// `Nothing was applied. <where>: <message>` (the fork's `BatchEntryError`).
#[derive(Clone, Debug)]
pub enum Entry {
    /// `Entry #<n+1>`.
    Index(usize),
    /// A nested create: `project #2, section #1, task #3`.
    Path(String),
}

fn entry_error(entry: &Entry, message: impl std::fmt::Display) -> String {
    match entry {
        Entry::Index(i) => format!("Nothing was applied. Entry #{}: {message}", i + 1),
        Entry::Path(p) => format!("Nothing was applied. {p}: {message}"),
    }
}

/// How a seam failure reads as a tool error (`toolError` in the fork).
fn failure_text(failure: &ApiFailure) -> String {
    match failure.status {
        403 => "You do not have access to this space".to_owned(),
        404 => "Space not found".to_owned(),
        400 | 409 => failure.message.clone(),
        _ => "Internal server error".to_owned(),
    }
}

fn viewer(caller: &Caller) -> Viewer {
    match caller {
        Caller::Agent { agent, user } => Viewer {
            user: *user,
            agent: Some(*agent),
        },
        Caller::User { user } => Viewer {
            user: *user,
            agent: None,
        },
    }
}

/// The fork's `openSpace`: the given space if it is one of the caller's,
/// else the only one.
pub async fn open_space<B: Backend>(
    backend: &B,
    caller: &Caller,
    space_id: Option<&str>,
) -> Result<SpaceId, String> {
    let mut spaces = backend
        .spaces_of(caller)
        .await
        .map_err(|f| failure_text(&f))?;
    spaces.sort_by_key(|s| s.to_string());
    match space_id {
        Some(raw) => raw
            .parse::<Id>()
            .ok()
            .filter(|id| spaces.contains(id))
            .ok_or_else(|| "Space not found".to_owned()),
        None => match spaces.as_slice() {
            [] => Err("This account has no spaces".to_owned()),
            [only] => Ok(*only),
            several => {
                let mut named = Vec::new();
                for id in several {
                    let name = match backend.read_space(caller, *id).await {
                        Ok(data) => data.name,
                        Err(f) => return Err(failure_text(&f)),
                    };
                    named.push(format!("{name} ({id})"));
                }
                Err(format!(
                    "Pass spaceId. This account has several spaces: {}",
                    named.join(", ")
                ))
            }
        },
    }
}

/// Keeps only the last write to each register, in first-write order: one
/// HLC tick stamps a whole batch, so a register gets at most one change.
pub fn compact(writes: Vec<Write>) -> Vec<Write> {
    let mut last: BTreeMap<(Id, String), usize> = BTreeMap::new();
    for (i, w) in writes.iter().enumerate() {
        last.insert((w.id, w.field.key().as_string()), i);
    }
    let keep: std::collections::BTreeSet<usize> = last.into_values().collect();
    writes
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep.contains(i))
        .map(|(_, w)| w)
        .collect()
}

/// A batch's working copy: each entry sees the earlier ones.
struct Work {
    space: SpaceData,
    writes: Vec<Write>,
}

impl Work {
    fn new(space: &SpaceData) -> Work {
        Work {
            space: space.clone(),
            writes: Vec::new(),
        }
    }

    fn push(&mut self, writes: Vec<Write>) {
        self.space.apply(&writes);
        self.writes.extend(writes);
    }

    fn finish(self) -> Vec<Write> {
        compact(self.writes)
    }
}

fn parse_id(raw: &str) -> Option<Id> {
    raw.parse().ok()
}

fn nature(raw: &str) -> Nature {
    match raw {
        "red" => Nature::Red,
        "green" => Nature::Green,
        _ => Nature::Unknown,
    }
}

/// A validated `YYYY-MM-DD` inside the domain's range (1900–2199).
fn local_date(raw: &str) -> Result<LocalDate, String> {
    raw.parse()
        .map_err(|_| format!("date {raw} is outside 1900-01-01..2199-12-31"))
}

/// A REST placement as a domain position; an anchor that isn't an id can't
/// be in any list.
pub fn position(placement: Option<&Placement>) -> Result<Position, String> {
    let anchor = |raw: &str| {
        parse_id(raw).ok_or_else(|| {
            "Placement anchor must be an entity in the destination collection".to_owned()
        })
    };
    Ok(match placement {
        None | Some(Placement::Last) => Position::Last,
        Some(Placement::First) => Position::First,
        Some(Placement::Before { anchor_id }) => Position::Before(anchor(anchor_id)?),
        Some(Placement::After { anchor_id }) => Position::After(anchor(anchor_id)?),
    })
}

fn live(space: &SpaceData, raw: &str) -> Option<Id> {
    parse_id(raw).filter(|id| space.tasks.get(id).is_some_and(|t| t.trashed_at.is_none()))
}

/// A folder or a non-inbox project (`requireTreeParent`).
fn tree_parent(space: &SpaceData, raw: &str) -> Option<Id> {
    parse_id(raw).filter(|id| {
        space.folders.contains_key(id) || space.projects.get(id).is_some_and(|p| !p.inbox)
    })
}

/// The fork's `createOneTask`: one task in its section (default: the
/// inbox section), stashed, scheduled and given its checklist.
fn create_one_task(
    work: &mut Work,
    ctx: &mut Ctx,
    entry: &Entry,
    draft: &args::NewTask,
    section: Option<Id>,
) -> Result<Id, String> {
    let section = match (section, &draft.section_id) {
        (Some(section), _) => section,
        (None, Some(raw)) => parse_id(raw)
            .filter(|id| work.space.sections.contains_key(id))
            .ok_or_else(|| entry_error(entry, format!("section {raw} not found")))?,
        (None, None) => {
            let inbox = iwilldo_domain::ids::inbox_section_id(work.space.id);
            if !work.space.sections.contains_key(&inbox) {
                return Err(entry_error(entry, format!("section {inbox} not found")));
            }
            inbox
        }
    };
    let day = match &draft.date {
        Some(raw) => Some((
            local_date(raw).map_err(|e| entry_error(entry, e))?,
            Position::Last,
        )),
        None => None,
    };
    let created = ops::create_task(
        &work.space,
        ctx,
        ops::NewTask {
            title: draft.title.clone(),
            description: draft.content.clone().unwrap_or_default(),
            nature: draft.nature.as_deref().map_or(Nature::Unknown, nature),
            assignee: Assignee::Unset,
            section: Some(section),
            position: Position::Last,
            day,
            stash: draft.stash.unwrap_or(false).then_some(Position::Last),
        },
    )
    .map_err(|e| entry_error(entry, e))?;
    work.push(created.writes);
    for text in draft.checklist.iter().flatten() {
        let item = ops::add_checklist_item(
            &work.space,
            ctx,
            ChecklistParent::Task(created.id),
            text,
            Position::Last,
        )
        .map_err(|e| entry_error(entry, e))?;
        work.push(item.writes);
    }
    Ok(created.id)
}

/// The fork's `createOneProject`: a project at the top (`prepend`) or the
/// end (`append`) of its parent; given sections replace the default ones.
fn create_one_project(
    work: &mut Work,
    ctx: &mut Ctx,
    entry: Entry,
    draft: &args::NewProject,
    parent: Option<Id>,
    last: bool,
) -> Result<Id, String> {
    let parent = match (parent, &draft.parent_id) {
        (Some(parent), _) => Some(parent),
        (None, Some(raw)) => Some(
            tree_parent(&work.space, raw)
                .ok_or_else(|| entry_error(&entry, format!("folder or project {raw} not found")))?,
        ),
        (None, None) => None,
    };
    let created = ops::create_project(
        &work.space,
        ctx,
        ops::NewProject {
            title: draft.title.clone(),
            icon: draft.icon.clone().unwrap_or_default(),
            color: None,
            placement: TreePlacement::Under { parent, last },
        },
    )
    .map_err(|e| entry_error(&entry, e))?;
    let project = created.id;
    let sections = draft.sections.as_deref().unwrap_or_default();
    if sections.is_empty() {
        work.push(created.writes);
        return Ok(project);
    }
    // Given sections replace the defaults: leave the default sections out
    // of the creation altogether instead of creating and deleting them.
    let defaults: Vec<Id> = {
        let mut scratch = work.space.clone();
        scratch.apply(&created.writes);
        query::project_sections(&scratch, project)
    };
    work.push(
        created
            .writes
            .into_iter()
            .filter(|w| !(matches!(w.field, Field::Section(_)) && defaults.contains(&w.id)))
            .collect(),
    );
    let prefix = match &entry {
        Entry::Index(_) => String::new(),
        Entry::Path(p) => format!("{p}, "),
    };
    for (i, section_draft) in sections.iter().enumerate() {
        let section = ops::create_section(
            &work.space,
            ctx,
            project,
            &section_draft.title,
            Position::Last,
        )
        .map_err(|e| entry_error(&entry, e))?;
        let section_id = section.id;
        work.push(section.writes);
        for (j, task) in section_draft.tasks.iter().flatten().enumerate() {
            let path = Entry::Path(format!("{prefix}section #{}, task #{}", i + 1, j + 1));
            create_one_task(work, ctx, &path, task, Some(section_id))?;
        }
    }
    Ok(project)
}

/// The fork's `moveInTree`: first among the new parent's children.
fn move_in_tree(
    work: &mut Work,
    ctx: &mut Ctx,
    entry: &Entry,
    id: Id,
    parent: &Patch<String>,
) -> Result<(), String> {
    let parent = match parent {
        Patch::Absent => return Ok(()),
        Patch::Null => None,
        Patch::Value(raw) => Some(
            tree_parent(&work.space, raw)
                .ok_or_else(|| entry_error(entry, format!("folder or project {raw} not found")))?,
        ),
    };
    let writes = ops::move_tree_node(
        &work.space,
        ctx,
        id,
        TreePlacement::Under {
            parent,
            last: false,
        },
    )
    .map_err(|e| entry_error(entry, e))?;
    work.push(writes);
    Ok(())
}

/// Runs a batch: the op returns the ids to read back, or an error text;
/// nothing is written on an error.
async fn write_batch<B: Backend, T: Send + 'static>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    op: impl FnOnce(&SpaceData, &mut Ctx) -> Result<(T, Vec<Write>), String> + Send + 'static,
) -> Result<T, String> {
    backend
        .write_space(caller, space, move |data: &SpaceData, ctx: &mut Ctx| {
            let mut ids = Monotonic {
                inner: &mut *ctx.ids,
                last: None,
            };
            let mut ctx = Ctx {
                now_ms: ctx.now_ms,
                today: ctx.today,
                actor: ctx.actor,
                ids: &mut ids,
            };
            Ok(match op(data, &mut ctx) {
                Ok((out, writes)) => (Ok(out), writes),
                Err(text) => (Err(text), Vec::new()),
            })
        })
        .await
        .map_err(|f| failure_text(&f))?
}

/// New ids in creation order within a call: the server's uuidv7s share the
/// call's millisecond and differ only by random bits, while the fork's are
/// monotonic, and lists order equal dates (overdue) and equal keys by id.
/// An id not above the previous one becomes the previous one plus one (the
/// random bits; version and variant stay).
pub struct Monotonic<'a> {
    pub inner: &'a mut dyn IdSource,
    pub last: Option<Id>,
}

impl IdSource for Monotonic<'_> {
    fn next_id(&mut self) -> Id {
        let mut id = self.inner.next_id();
        if let Some(last) = self.last
            && id <= last
        {
            let next = (last.0.as_u128() + 1).to_be_bytes();
            let ms =
                u64::from_be_bytes([0, 0, next[0], next[1], next[2], next[3], next[4], next[5]]);
            let unique: [u8; 10] = next[6..].try_into().expect("10 bytes");
            // The v7 builder rewrites the version and variant bits, which
            // `last + 1` already has.
            id = Id::v7(ms, unique);
        }
        self.last = Some(id);
        id
    }
}

/// The fork's `readBack`: the committed write, rendered from a fresh read;
/// a failed read must not look like a failed write.
async fn read_back<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    done: &str,
    ids: &[Id],
    render: impl FnOnce(&View) -> Result<String, String>,
) -> String {
    let rendered = match backend.read_space(caller, space).await {
        Ok(data) => render(&View::new(&data, viewer(caller))),
        Err(f) => Err(failure_text(&f)),
    };
    match rendered {
        Ok(text) => format!("{done}:\n{text}"),
        Err(_) => {
            let created = if ids.is_empty() {
                String::new()
            } else {
                let ids: Vec<String> = ids.iter().map(Id::to_string).collect();
                format!(" ({})", ids.join(", "))
            };
            format!(
                "{done}{created}. The change is saved, but reading it back failed; do not repeat the call."
            )
        }
    }
}

/// Calls a kept tool with validated arguments.
pub async fn call<B: Backend>(backend: &B, caller: &Caller, tool: &str, args: Value) -> ToolResult {
    let space_arg: args::SpaceArg = typed(&args);
    let space = open_space(backend, caller, space_arg.space_id.as_deref()).await?;
    let read = || async {
        backend
            .read_space(caller, space)
            .await
            .map_err(|f| failure_text(&f))
    };
    let me = viewer(caller);
    match tool {
        "list_projects" => Ok(View::new(&read().await?, me).projects()),
        "get_project" => {
            let a: args::GetProject = typed(&args);
            let data = read().await?;
            let page = a
                .section_id
                .as_deref()
                .map(|s| (s, a.offset.unwrap_or(0) as usize));
            View::new(&data, me)
                .project(&a.project_id, page)
                .map_err(|e| e.0.to_owned())
        }
        "get_agenda" => {
            let a: args::GetAgenda = typed(&args);
            let data = read().await?;
            let (from, to) = (local_date(&a.from)?, local_date(&a.to)?);
            let today = backend.now().1;
            query::agenda(&data, from, to, today).map_err(|e| e.message)?;
            Ok(View::new(&data, me).agenda(
                from,
                to,
                a.include_overdue,
                a.include_stash,
                a.include_done,
            ))
        }
        "search" => {
            let a: args::Search = typed(&args);
            Ok(View::new(&read().await?, me).search(&a.query, a.limit))
        }
        "get_items" => {
            let a: args::Ids = typed(&args);
            Ok(View::new(&read().await?, me).items(&a.ids))
        }
        "create_tasks" => {
            let a: args::CreateTasks = typed(&args);
            let ids = write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                let mut ids = Vec::new();
                for (i, draft) in a.tasks.iter().enumerate() {
                    ids.push(create_one_task(
                        &mut work,
                        ctx,
                        &Entry::Index(i),
                        draft,
                        None,
                    )?);
                }
                Ok((ids, work.finish()))
            })
            .await?;
            let done = format!("Created {} tasks", ids.len());
            Ok(read_back(backend, caller, space, &done, &ids, |v| Ok(v.tasks(&ids))).await)
        }
        "update_tasks" => {
            let a: args::UpdateTasks = typed(&args);
            let n = a.updates.len();
            let ids = write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                let mut ids = Vec::new();
                for (i, u) in a.updates.iter().enumerate() {
                    let entry = Entry::Index(i);
                    let id = live(&work.space, &u.id)
                        .ok_or_else(|| entry_error(&entry, format!("task {} not found", u.id)))?;
                    let assignee = match &u.assignee {
                        Patch::Absent => None,
                        Patch::Null => Some(Assignee::Anyone),
                        Patch::Value(email) => {
                            let wanted = email.to_lowercase();
                            let member = work
                                .space
                                .profiles
                                .iter()
                                .find(|p| p.email.to_lowercase() == wanted)
                                .ok_or_else(|| {
                                    entry_error(&entry, format!("no member has email {email}"))
                                })?;
                            Some(Assignee::User(member.user))
                        }
                    };
                    let patch = TaskPatch {
                        title: u.title.clone(),
                        description: match &u.content {
                            Patch::Absent => None,
                            Patch::Null => Some(String::new()),
                            Patch::Value(text) => Some(text.clone()),
                        },
                        state: u.state.as_deref().map(|s| {
                            if s == "done" {
                                TaskState::Done
                            } else {
                                TaskState::Todo
                            }
                        }),
                        nature: match &u.nature {
                            Patch::Absent => None,
                            Patch::Null => Some(Nature::Unknown),
                            Patch::Value(raw) => Some(nature(raw)),
                        },
                        assignee,
                    };
                    let writes = ops::update_tasks(&work.space, ctx, &[(id, patch)])
                        .map_err(|e| entry_error(&entry, e))?;
                    work.push(writes);
                    ids.push(id);
                }
                Ok((ids, work.finish()))
            })
            .await?;
            let done = format!("Updated {n} tasks");
            Ok(read_back(backend, caller, space, &done, &[], |v| Ok(v.tasks(&ids))).await)
        }
        "schedule_tasks" => {
            let a: args::ScheduleTasks = typed(&args);
            let n = a.changes.len();
            let ids = write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                let mut ids = Vec::new();
                for (i, c) in a.changes.iter().enumerate() {
                    let entry = Entry::Index(i);
                    let id = live(&work.space, &c.id)
                        .ok_or_else(|| entry_error(&entry, format!("task {} not found", c.id)))?;
                    if c.date.is_absent() && c.stash.is_none() {
                        return Err(entry_error(&entry, "pass date or stash"));
                    }
                    if c.placement.is_some() && !matches!(c.date, Patch::Value(_)) {
                        return Err(entry_error(&entry, "placement needs a date"));
                    }
                    match &c.date {
                        Patch::Absent => {}
                        Patch::Null => {
                            let w = ops::unschedule(&work.space, ctx, &[id])
                                .map_err(|e| entry_error(&entry, e))?;
                            work.push(w);
                        }
                        Patch::Value(raw) => {
                            let date = local_date(raw).map_err(|e| entry_error(&entry, e))?;
                            let at = position(c.placement.as_ref())
                                .map_err(|e| entry_error(&entry, e))?;
                            // No placement and already on that day: it stays
                            // where it is (the fork's MCP); an explicit one
                            // moves it (the fork's REST).
                            let on_day = work.space.tasks[&id]
                                .day
                                .as_ref()
                                .is_some_and(|d| d.date == date);
                            if c.placement.is_some() || !on_day {
                                let w = ops::schedule(&work.space, ctx, &[id], date, at)
                                    .map_err(|e| entry_error(&entry, e))?;
                                work.push(w);
                            }
                        }
                    }
                    match c.stash {
                        Some(true) => {
                            let task = &work.space.tasks[&id];
                            if task.state == TaskState::Done {
                                return Err(entry_error(
                                    &entry,
                                    "completed tasks cannot be stashed",
                                ));
                            }
                            if task.stash.is_none() {
                                let w = ops::stash(&work.space, ctx, &[id], Position::Last)
                                    .map_err(|e| entry_error(&entry, e))?;
                                work.push(w);
                            }
                        }
                        Some(false) => {
                            let w = ops::unstash(&work.space, ctx, &[id])
                                .map_err(|e| entry_error(&entry, e))?;
                            work.push(w);
                        }
                        None => {}
                    }
                    ids.push(id);
                }
                Ok((ids, work.finish()))
            })
            .await?;
            let done = format!("Changed {n} tasks");
            Ok(read_back(backend, caller, space, &done, &[], |v| Ok(v.tasks(&ids))).await)
        }
        "move_tasks" => {
            let a: args::MoveTasks = typed(&args);
            let n = a.moves.len();
            let ids = write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                let mut ids = Vec::new();
                for (i, m) in a.moves.iter().enumerate() {
                    let entry = Entry::Index(i);
                    let id = live(&work.space, &m.id)
                        .ok_or_else(|| entry_error(&entry, format!("task {} not found", m.id)))?;
                    if work.space.tasks[&id].state == TaskState::Done {
                        return Err(entry_error(&entry, "completed tasks cannot be moved"));
                    }
                    let section = parse_id(&m.section_id)
                        .filter(|s| work.space.sections.contains_key(s))
                        .ok_or_else(|| {
                            entry_error(&entry, format!("section {} not found", m.section_id))
                        })?;
                    let at = position(m.placement.as_ref()).map_err(|e| entry_error(&entry, e))?;
                    let w = ops::move_to_section(&work.space, ctx, &[id], section, at)
                        .map_err(|e| entry_error(&entry, e))?;
                    work.push(w);
                    ids.push(id);
                }
                Ok((ids, work.finish()))
            })
            .await?;
            let done = format!("Moved {n} tasks");
            Ok(read_back(backend, caller, space, &done, &[], |v| Ok(v.tasks(&ids))).await)
        }
        "delete_tasks" => {
            let a: args::Ids = typed(&args);
            let n = a.ids.len();
            write_batch(backend, caller, space, move |data, ctx| {
                let mut ids = Vec::new();
                for (i, raw) in a.ids.iter().enumerate() {
                    ids.push(live(data, raw).ok_or_else(|| {
                        entry_error(&Entry::Index(i), format!("task {raw} not found"))
                    })?);
                }
                let writes = ops::trash(data, ctx, &ids).map_err(|e| e.message)?;
                Ok(((), writes))
            })
            .await?;
            Ok(format!("Moved {n} tasks to the trash."))
        }
        "create_project" => {
            let a: args::NewProject = typed(&args);
            let id = write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                let id = create_one_project(&mut work, ctx, Entry::Index(0), &a, None, false)?;
                Ok((id, work.finish()))
            })
            .await?;
            let project = id.to_string();
            Ok(
                read_back(backend, caller, space, "Created project", &[id], |v| {
                    v.project(&project, None).map_err(|e| e.0.to_owned())
                })
                .await,
            )
        }
        "create_folder" => {
            let a: args::CreateFolder = typed(&args);
            let id = write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                let parent = match &a.parent_id {
                    Some(raw) => Some(tree_parent(&work.space, raw).ok_or_else(|| {
                        entry_error(
                            &Entry::Index(0),
                            format!("folder or project {raw} not found"),
                        )
                    })?),
                    None => None,
                };
                let folder = ops::create_folder(
                    &work.space,
                    ctx,
                    &a.title,
                    TreePlacement::Under {
                        parent,
                        last: false,
                    },
                )
                .map_err(|e| entry_error(&Entry::Index(0), e))?;
                let id = folder.id;
                work.push(folder.writes);
                for (k, project) in a.projects.iter().flatten().enumerate() {
                    let entry = Entry::Path(format!("project #{}", k + 1));
                    create_one_project(&mut work, ctx, entry, project, Some(id), true)?;
                }
                Ok((id, work.finish()))
            })
            .await?;
            Ok(
                read_back(backend, caller, space, "Created folder", &[id], |v| {
                    Ok(v.projects())
                })
                .await,
            )
        }
        "update_projects" => {
            let a: args::UpdateProjects = typed(&args);
            let n = a.updates.len();
            write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                for (i, u) in a.updates.iter().enumerate() {
                    let entry = Entry::Index(i);
                    let id = parse_id(&u.id)
                        .filter(|id| work.space.projects.contains_key(id))
                        .ok_or_else(|| {
                            entry_error(&entry, format!("project {} not found", u.id))
                        })?;
                    if u.title.is_none() && u.icon.is_none() && u.parent_id.is_absent() {
                        return Err(entry_error(&entry, "nothing to change"));
                    }
                    if work.space.projects[&id].inbox && !u.parent_id.is_absent() {
                        return Err(entry_error(&entry, "the inbox cannot be moved"));
                    }
                    if u.title.is_some() || u.icon.is_some() {
                        let w = ops::update_project(
                            &work.space,
                            ctx,
                            id,
                            ops::ProjectPatch {
                                title: u.title.clone(),
                                icon: u.icon.clone(),
                                ..Default::default()
                            },
                        )
                        .map_err(|e| entry_error(&entry, e))?;
                        work.push(w);
                    }
                    move_in_tree(&mut work, ctx, &entry, id, &u.parent_id)?;
                }
                Ok(((), work.finish()))
            })
            .await?;
            let done = format!("Updated {n} projects");
            Ok(read_back(backend, caller, space, &done, &[], |v| Ok(v.projects())).await)
        }
        "update_folders" => {
            let a: args::UpdateFolders = typed(&args);
            let n = a.updates.len();
            write_batch(backend, caller, space, move |data, ctx| {
                let mut work = Work::new(data);
                for (i, u) in a.updates.iter().enumerate() {
                    let entry = Entry::Index(i);
                    let id = parse_id(&u.id)
                        .filter(|id| work.space.folders.contains_key(id))
                        .ok_or_else(|| entry_error(&entry, format!("folder {} not found", u.id)))?;
                    if u.title.is_none() && u.parent_id.is_absent() {
                        return Err(entry_error(&entry, "nothing to change"));
                    }
                    if let Some(title) = &u.title {
                        let w = ops::rename_folder(&work.space, ctx, id, title)
                            .map_err(|e| entry_error(&entry, e))?;
                        work.push(w);
                    }
                    move_in_tree(&mut work, ctx, &entry, id, &u.parent_id)?;
                }
                Ok(((), work.finish()))
            })
            .await?;
            let done = format!("Updated {n} folders");
            Ok(read_back(backend, caller, space, &done, &[], |v| Ok(v.projects())).await)
        }
        "delete_projects" => {
            let a: args::Ids = typed(&args);
            let n = a.ids.len();
            write_batch(backend, caller, space, move |data, ctx| {
                let mut ids = Vec::new();
                for (i, raw) in a.ids.iter().enumerate() {
                    let entry = Entry::Index(i);
                    let project = parse_id(raw)
                        .and_then(|id| data.projects.get(&id))
                        .ok_or_else(|| entry_error(&entry, format!("project {raw} not found")))?;
                    if project.inbox {
                        return Err(entry_error(&entry, "the inbox cannot be deleted"));
                    }
                    let templates = query::project_sections(data, project.id)
                        .into_iter()
                        .any(|s| data.templates.values().any(|t| t.home.section == s));
                    if templates {
                        return Err(entry_error(
                            &entry,
                            format!(
                                "project \"{}\" has recurring templates; delete or move them in the app first",
                                project.title
                            ),
                        ));
                    }
                    ids.push(project.id);
                }
                let writes = ops::delete_projects(data, ctx, &ids).map_err(|e| e.message)?;
                Ok(((), writes))
            })
            .await?;
            Ok(format!(
                "Deleted {n} projects; their tasks are in the trash."
            ))
        }
        "delete_folders" => {
            let a: args::Ids = typed(&args);
            let n = a.ids.len();
            write_batch(backend, caller, space, move |data, ctx| {
                let mut ids = Vec::new();
                for (i, raw) in a.ids.iter().enumerate() {
                    ids.push(
                        parse_id(raw)
                            .filter(|id| data.folders.contains_key(id))
                            .ok_or_else(|| {
                                entry_error(&Entry::Index(i), format!("folder {raw} not found"))
                            })?,
                    );
                }
                let writes = ops::delete_folders(data, ctx, &ids).map_err(|e| e.message)?;
                Ok(((), writes))
            })
            .await?;
            Ok(format!("Deleted {n} folders."))
        }
        _ => Err("Internal server error".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same-millisecond uuidv7s in falling order, as random bits can be.
    struct Falling(u8);

    impl IdSource for Falling {
        fn next_id(&mut self) -> Id {
            self.0 -= 1;
            Id::v7(1_797_724_800_123, [self.0; 10])
        }
    }

    #[test]
    fn ids_of_one_call_rise_in_creation_order() {
        let mut inner = Falling(200);
        let mut ids = Monotonic {
            inner: &mut inner,
            last: None,
        };
        let made: Vec<Id> = (0..5).map(|_| ids.next_id()).collect();
        assert!(made.windows(2).all(|w| w[0] < w[1]), "{made:?}");
        for id in made {
            assert_eq!(id.0.get_version_num(), 7);
            assert_eq!(id.to_string()[..13], made_prefix());
        }
    }

    fn made_prefix() -> String {
        Id::v7(1_797_724_800_123, [0; 10]).to_string()[..13].to_owned()
    }
}
