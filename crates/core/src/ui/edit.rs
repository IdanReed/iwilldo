//! Editing: titles, descriptions, new tasks, sections, folders and
//! projects, checklist items (with `SubmitAndNext`), and quick capture.
//! Validation errors land in `EditingVm::error` and keep the editor open.

use crux_core::Command;
use iwilldo_domain::capture::{Capture, parse_capture};
use iwilldo_domain::ops::{
    self, Ctx, NewProject, NewTask, Position, ProjectPatch, TaskPatch, TemplatePatch, TreePlacement,
};
use iwilldo_domain::{
    ChecklistParent, Creator, DomainResult, Field, Id, IdSource, Nature, SpaceData, TaskField,
    Write,
};

use crate::data::DataInternal;
use crate::effects::{PlatformOperation, StoreResult};
use crate::event::{EditEvent, ItemRef, ListRef, RowRef, Source};
use crate::view_model::EditKind;
use crate::{Cmd, Event, Internal};

use super::UiInternal;
use super::capture::{self as sheet, Picks};
use super::commands::{self, set_focus};
use super::host::{Host, commit_with};
use super::placing;
use super::rows::{self, Item, ListKey, Row, TaskList, row_ref};
use super::screen::{self, Screen};
use super::state::{Dialog, EditTarget, Editing, Focus, NewTaskAt, Pane, keys, prefs, set_flag};

pub(crate) fn handle(h: &mut dyn Host, event: EditEvent) -> Cmd {
    match event {
        EditEvent::Submit { text } => submit(h, &text, false),
        EditEvent::SubmitAndNext { text } => submit(h, &text, true),
        EditEvent::Cancel => cancel(h),
    }
}

/// In a `capture_only` process this closes the window, but not over a task
/// that is still to be saved.
pub(crate) fn cancel(h: &mut dyn Host) -> Cmd {
    if h.capture_only() {
        if !h.is_ready() {
            // After what else waits for the replica: it may be a `Submit`.
            h.defer(Event::Edit(EditEvent::Cancel));
            return Cmd::done();
        }
        if sheet::saving(h) {
            return Cmd::done();
        }
    }
    let ui = h.ui_mut();
    if let Some(editing) = ui.editing.take()
        && editing.target == EditTarget::Capture
        && matches!(ui.dialog, Some(Dialog::Capture { .. }))
    {
        ui.dialog = None;
    }
    if h.capture_only() {
        return close_window();
    }
    Cmd::done()
}

fn focused(h: &dyn Host) -> Option<Focus> {
    if !h.ui().selection.is_empty() {
        // The fork: O, I, E, C and Shift+T aren't available with a selection.
        return None;
    }
    h.ui().focus.clone()
}

fn open(
    h: &mut dyn Host,
    kind: EditKind,
    row: RowRef,
    text: String,
    target: EditTarget,
    pane: Pane,
) {
    h.ui_mut().editing = Some(Editing {
        kind,
        row,
        text,
        error: None,
        target,
        pane,
    });
}

// ───────────────────────────── opening ─────────────────────────────

/// `o` / `O`: a new row next to the focused one, in the same list.
pub(crate) fn new_next_to(h: &mut dyn Host, screen: &Screen, below: bool) {
    let Some(focus) = focused(h) else {
        return;
    };
    let Some(space) = h.space() else {
        return;
    };
    let anchor = |id: Id| {
        if below {
            Position::After(id)
        } else {
            Position::Before(id)
        }
    };
    let row = rows::parse(&focus.row);
    let at = match row {
        Some(Row::Task { id, at }) => {
            let Some(task) = space.tasks.get(&id) else {
                return;
            };
            if !commands::is_todo(space, id) {
                return; // never on done rows
            }
            let section = Some(space.home_section(&task.home));
            match at {
                TaskList::Section(_) => NewTaskAt {
                    section,
                    position: anchor(id),
                    day: None,
                    stash: None,
                    list: rows::list_ref(ListKey::Section(space.home_section(&task.home))),
                },
                TaskList::Day(_) | TaskList::Overdue => {
                    let Some(day) = task.day.as_ref() else {
                        return;
                    };
                    NewTaskAt {
                        section,
                        position: anchor(id),
                        day: Some((day.date, anchor(id))),
                        stash: None,
                        list: focus.row.list.clone(),
                    }
                }
                TaskList::Stash => NewTaskAt {
                    section,
                    position: anchor(id),
                    day: None,
                    stash: Some(anchor(id)),
                    list: ListRef::Stash,
                },
                TaskList::Search | TaskList::Trash => return,
            }
        }
        Some(Row::Template(id)) => {
            let Some(template) = space.templates.get(&id) else {
                return;
            };
            let section = space.home_section(&template.home);
            NewTaskAt {
                section: Some(section),
                position: anchor(id),
                day: None,
                stash: None,
                list: rows::list_ref(ListKey::Section(section)),
            }
        }
        Some(Row::Placeholder(list)) => {
            new_in_list(h, screen, list, focus);
            return;
        }
        Some(Row::Checklist { id, parent }) => {
            let Some(parent) = rows::checklist_parent(space, parent) else {
                return;
            };
            open(
                h,
                EditKind::NewChecklistItem,
                focus.row.clone(),
                String::new(),
                EditTarget::NewChecklistItem {
                    parent,
                    position: anchor(id),
                },
                focus.pane,
            );
            return;
        }
        Some(Row::Project(id)) if id == rows::inbox(space) => {
            new_tree_node(
                h,
                &focus,
                TreePlacement::Under {
                    parent: None,
                    last: false,
                },
                false,
            );
            return;
        }
        Some(Row::Project(id) | Row::Folder(id)) => {
            new_tree_node(
                h,
                &focus,
                TreePlacement::Beside {
                    sibling: id,
                    after: below,
                },
                false,
            );
            return;
        }
        Some(Row::StashEntry) => {
            new_in_list(h, screen, ListKey::Stash, focus);
            return;
        }
        Some(Row::Upcoming { .. }) | None => return,
    };
    open(
        h,
        EditKind::NewTask,
        focus.row.clone(),
        String::new(),
        EditTarget::NewTask(at),
        focus.pane,
    );
}

/// A new task in a list (its placeholder): a section; a day (the inbox,
/// scheduled); the stash (the inbox, stashed); a checklist item.
fn new_in_list(h: &mut dyn Host, screen: &Screen, list: ListKey, focus: Focus) {
    let _ = screen;
    let Some(space) = h.space() else {
        return;
    };
    let at = match list {
        ListKey::Section(section) => NewTaskAt {
            section: Some(section),
            position: Position::Last,
            day: None,
            stash: None,
            list: rows::list_ref(list),
        },
        ListKey::Day(date) => NewTaskAt {
            section: None,
            position: Position::Last,
            day: Some((date, Position::Last)),
            stash: None,
            list: rows::list_ref(list),
        },
        ListKey::Stash => NewTaskAt {
            section: None,
            position: Position::Last,
            day: None,
            stash: Some(Position::Last),
            list: rows::list_ref(list),
        },
        ListKey::Checklist(parent) => {
            let Some(parent) = rows::checklist_parent(space, parent) else {
                return;
            };
            open(
                h,
                EditKind::NewChecklistItem,
                focus.row.clone(),
                String::new(),
                EditTarget::NewChecklistItem {
                    parent,
                    position: Position::Last,
                },
                focus.pane,
            );
            return;
        }
        _ => return,
    };
    open(
        h,
        EditKind::NewTask,
        focus.row.clone(),
        String::new(),
        EditTarget::NewTask(at),
        focus.pane,
    );
}

/// A new project (or folder) at `placement`.
pub(crate) fn new_tree_node(
    h: &mut dyn Host,
    focus: &Focus,
    placement: TreePlacement,
    folder: bool,
) {
    let (kind, target) = if folder {
        (EditKind::NewFolder, EditTarget::NewFolder(placement))
    } else {
        (EditKind::NewProject, EditTarget::NewProject(placement))
    };
    open(
        h,
        kind,
        focus.row.clone(),
        String::new(),
        target,
        focus.pane,
    );
}

pub(crate) fn new_section(
    h: &mut dyn Host,
    row: RowRef,
    project: Id,
    position: Position,
    pane: Pane,
) {
    open(
        h,
        EditKind::NewSection,
        row,
        String::new(),
        EditTarget::NewSection { project, position },
        pane,
    );
}

pub(crate) fn rename_section(h: &mut dyn Host, row: RowRef, section: Id, pane: Pane) {
    let Some(title) = h
        .space()
        .and_then(|s| s.sections.get(&section))
        .map(|s| s.title.clone())
    else {
        return;
    };
    open(
        h,
        EditKind::TreeTitle,
        row,
        title,
        EditTarget::SectionTitle(section),
        pane,
    );
}

/// `i` / Enter: edit the focused row's title (a placeholder: a new task).
pub(crate) fn edit_title(h: &mut dyn Host, screen: &Screen) {
    let Some(focus) = focused(h) else {
        return;
    };
    let Some(space) = h.space() else {
        return;
    };
    let (kind, text, target) = match rows::parse(&focus.row) {
        Some(Row::Task { id, at }) if at != TaskList::Trash => match space.tasks.get(&id) {
            Some(t) => (EditKind::Title, t.title.clone(), EditTarget::TaskTitle(id)),
            None => return,
        },
        Some(Row::Template(id)) => match space.templates.get(&id) {
            Some(t) => (
                EditKind::Title,
                t.title.clone(),
                EditTarget::TemplateTitle(id),
            ),
            None => return,
        },
        Some(Row::Checklist { id, .. }) => match space.checklist.get(&id) {
            Some(c) => (
                EditKind::ChecklistItem,
                c.text.clone(),
                EditTarget::ChecklistText(id),
            ),
            None => return,
        },
        Some(Row::Project(id)) => match space.projects.get(&id) {
            Some(p) => (
                EditKind::TreeTitle,
                p.title.clone(),
                EditTarget::ProjectTitle(id),
            ),
            None => return,
        },
        Some(Row::Folder(id)) => match space.folders.get(&id) {
            Some(f) => (
                EditKind::TreeTitle,
                f.title.clone(),
                EditTarget::FolderTitle(id),
            ),
            None => return,
        },
        Some(Row::Placeholder(list)) => {
            new_in_list(h, screen, list, focus);
            return;
        }
        _ => return,
    };
    open(h, kind, focus.row.clone(), text, target, focus.pane);
}

/// Shows the detail pane for `row` (leaving zen).
pub(crate) fn show_detail(h: &mut dyn Host, row: RowRef) {
    h.ui_mut().detail = Some(row);
    let p = prefs(h);
    if !p.detail_pane {
        set_flag(h, keys::DETAIL_PANE, true);
    }
    if p.zen {
        set_flag(h, keys::ZEN, false);
    }
}

/// `e`: the detail pane, editing the description.
pub(crate) fn edit_description(h: &mut dyn Host, screen: &Screen) {
    let _ = screen;
    let Some(focus) = focused(h) else {
        return;
    };
    let Some(space) = h.space() else {
        return;
    };
    let (text, target) = match rows::parse(&focus.row) {
        Some(Row::Task { id, at }) if at != TaskList::Trash => match space.tasks.get(&id) {
            Some(t) => (t.description.clone(), EditTarget::TaskDescription(id)),
            None => return,
        },
        Some(Row::Template(id)) => match space.templates.get(&id) {
            Some(t) => (t.description.clone(), EditTarget::TemplateDescription(id)),
            None => return,
        },
        _ => return,
    };
    show_detail(h, focus.row.clone());
    open(
        h,
        EditKind::Description,
        focus.row,
        text,
        target,
        Pane::Detail,
    );
}

/// `c`: a new checklist item at the end of the task's or template's
/// checklist (in the detail pane).
pub(crate) fn add_checklist_item(h: &mut dyn Host, screen: &Screen) {
    let _ = screen;
    let Some(focus) = focused(h) else {
        return;
    };
    let Some(space) = h.space() else {
        return;
    };
    let (parent, detail) = match rows::parse(&focus.row) {
        Some(Row::Task { id, at }) if at != TaskList::Trash => {
            (ChecklistParent::Task(id), Some(focus.row.clone()))
        }
        Some(Row::Template(id)) => (ChecklistParent::Template(id), Some(focus.row.clone())),
        Some(Row::Checklist { parent, .. }) => match rows::checklist_parent(space, parent) {
            Some(p) => (p, None),
            None => return,
        },
        _ => return,
    };
    let items = iwilldo_domain::query::checklist(space, parent);
    let row = match items.last() {
        Some(&last) => row_ref(ListKey::Checklist(parent.id()), Item::Checklist(last)),
        None => row_ref(ListKey::Checklist(parent.id()), Item::Placeholder),
    };
    if let Some(detail) = detail {
        show_detail(h, detail);
    }
    open(
        h,
        EditKind::NewChecklistItem,
        row,
        String::new(),
        EditTarget::NewChecklistItem {
            parent,
            position: Position::Last,
        },
        Pane::Detail,
    );
}

/// `Ctrl-a`: the quick-add line with its live preview; `text` when placing
/// went back to it.
pub(crate) fn open_capture(h: &mut dyn Host, text: &str) {
    let row = RowRef {
        list: ListRef::Tree,
        item: ItemRef::Placeholder,
    };
    let pane = h.ui().focus.as_ref().map_or(Pane::Plan, |f| f.pane);
    open(
        h,
        EditKind::Capture,
        row,
        text.to_owned(),
        EditTarget::Capture,
        pane,
    );
    h.ui_mut().dialog = Some(Dialog::Capture {
        text: text.to_owned(),
        picks: Picks::default(),
    });
}

// ───────────────────────────── submitting ─────────────────────────────

/// Ids for a dry run (never written).
struct Probe(u64);

impl IdSource for Probe {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        let mut unique = [0u8; 10];
        unique[2..].copy_from_slice(&self.0.to_be_bytes());
        Id::v7(0, unique)
    }
}

/// Runs `op` against the current space without writing, so a validation
/// error can show in the editor instead of a toast.
pub(crate) fn check<T>(
    h: &dyn Host,
    op: impl FnOnce(&SpaceData, &mut Ctx<'_>) -> DomainResult<T>,
) -> Result<(), String> {
    let Some(space) = h.space() else {
        return Err("No space".to_owned());
    };
    let mut ids = Probe(0);
    let mut ctx = Ctx {
        now_ms: h.now_ms(),
        today: h.today(),
        actor: Creator {
            user: h.me(),
            agent: None,
        },
        ids: &mut ids,
    };
    op(space, &mut ctx)
        .map(|_| ())
        .map_err(|e| sentence(&e.message))
}

pub(crate) fn sentence(message: &str) -> String {
    match message {
        "title is empty" | "Title is empty" => "Title can't be empty".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

pub(crate) fn fail(h: &mut dyn Host, message: String) -> Cmd {
    set_error(h, message);
    Cmd::done()
}

pub(crate) fn set_error(h: &mut dyn Host, message: String) {
    if let Some(editing) = h.ui_mut().editing.as_mut() {
        editing.error = Some(message);
    }
}

/// Validates with a dry run, then commits; the editor stays open with the
/// error when the operation is refused.
fn save<T: 'static>(
    h: &mut dyn Host,
    label: Option<String>,
    op: impl Fn(&SpaceData, &mut Ctx<'_>) -> DomainResult<(T, Vec<Write>)> + Clone,
) -> Option<(Option<T>, Cmd)> {
    let probe = op.clone();
    if let Err(message) = check(h, probe) {
        set_error(h, message);
        return None;
    }
    Some(commit_with(h, label, op))
}

fn submit(h: &mut dyn Host, text: &str, next: bool) -> Cmd {
    sheet::ensure_open(h);
    let Some(editing) = h.ui().editing.clone() else {
        return Cmd::done();
    };
    let trimmed = text.trim().to_owned();
    let pane = editing.pane;
    match editing.target {
        EditTarget::TaskTitle(id) => {
            let patch = TaskPatch {
                title: Some(trimmed),
                ..TaskPatch::default()
            };
            {
                let result = save(h, None, move |s, c| {
                    Ok(((), ops::update_tasks(s, c, &[(id, patch.clone())])?))
                });
                finish(h, result)
            }
        }
        EditTarget::TemplateTitle(id) => {
            let patch = TemplatePatch {
                title: Some(trimmed),
                ..TemplatePatch::default()
            };
            {
                let result = save(h, None, move |s, c| {
                    Ok(((), ops::update_template(s, c, id, patch.clone())?))
                });
                finish(h, result)
            }
        }
        EditTarget::TaskDescription(id) => {
            let patch = TaskPatch {
                description: Some(text.trim_end().to_owned()),
                ..TaskPatch::default()
            };
            {
                let result = save(h, None, move |s, c| {
                    Ok(((), ops::update_tasks(s, c, &[(id, patch.clone())])?))
                });
                finish(h, result)
            }
        }
        EditTarget::TemplateDescription(id) => {
            let patch = TemplatePatch {
                description: Some(text.trim_end().to_owned()),
                ..TemplatePatch::default()
            };
            {
                let result = save(h, None, move |s, c| {
                    Ok(((), ops::update_template(s, c, id, patch.clone())?))
                });
                finish(h, result)
            }
        }
        EditTarget::NewTask(at) => {
            if trimmed.is_empty() {
                h.ui_mut().editing = None;
                return Cmd::done();
            }
            let new = NewTask {
                title: trimmed,
                section: at.section,
                position: at.position,
                day: at.day,
                stash: at.stash,
                ..NewTask::default()
            };
            let (created, cmd) = match save(h, None, move |s, c| {
                let created = ops::create_task(s, c, new.clone())?;
                Ok((created.id, created.writes))
            }) {
                Some(done) => done,
                None => return Cmd::done(),
            };
            h.ui_mut().editing = None;
            if let Some(id) = created {
                let row = RowRef {
                    list: at.list.clone(),
                    item: rows::item_ref(Item::Task(id)),
                };
                focus_new(h, row.clone());
                if next {
                    let after = Position::After(id);
                    let at = NewTaskAt {
                        position: after,
                        day: at.day.map(|(d, _)| (d, after)),
                        stash: at.stash.map(|_| after),
                        ..at
                    };
                    open(
                        h,
                        EditKind::NewTask,
                        row,
                        String::new(),
                        EditTarget::NewTask(at),
                        pane,
                    );
                }
            }
            cmd
        }
        EditTarget::ChecklistText(id) => {
            if trimmed.is_empty() {
                h.ui_mut().editing = None;
                let before = screen::build(h);
                let cmd = h
                    .commit(
                        None,
                        Box::new(move |s, c| ops::delete_checklist_items(s, c, &[id])),
                    )
                    .1;
                commands::repair(h, &before);
                return cmd;
            }
            let result = save(h, None, move |s, c| {
                Ok(((), ops::edit_checklist_item(s, c, id, &trimmed)?))
            });
            let cmd = match result {
                Some((_, cmd)) => cmd,
                None => return Cmd::done(),
            };
            h.ui_mut().editing = None;
            if next
                && let Some(parent) = h
                    .space()
                    .and_then(|s| s.checklist.get(&id))
                    .map(|c| c.parent)
            {
                open(
                    h,
                    EditKind::NewChecklistItem,
                    editing.row,
                    String::new(),
                    EditTarget::NewChecklistItem {
                        parent,
                        position: Position::After(id),
                    },
                    pane,
                );
            }
            cmd
        }
        EditTarget::NewChecklistItem { parent, position } => {
            if trimmed.is_empty() {
                h.ui_mut().editing = None;
                return Cmd::done();
            }
            let (created, cmd) = match save(h, None, move |s, c| {
                let created = ops::add_checklist_item(s, c, parent, &trimmed, position)?;
                Ok((created.id, created.writes))
            }) {
                Some(done) => done,
                None => return Cmd::done(),
            };
            h.ui_mut().editing = None;
            if let Some(id) = created {
                let row = row_ref(ListKey::Checklist(parent.id()), Item::Checklist(id));
                focus_new(h, row.clone());
                if next {
                    open(
                        h,
                        EditKind::NewChecklistItem,
                        row,
                        String::new(),
                        EditTarget::NewChecklistItem {
                            parent,
                            position: Position::After(id),
                        },
                        pane,
                    );
                }
            }
            cmd
        }
        EditTarget::ProjectTitle(id) => {
            let patch = ProjectPatch {
                title: Some(trimmed),
                ..ProjectPatch::default()
            };
            {
                let result = save(h, None, move |s, c| {
                    Ok(((), ops::update_project(s, c, id, patch.clone())?))
                });
                finish(h, result)
            }
        }
        EditTarget::FolderTitle(id) => {
            let result = save(h, None, move |s, c| {
                Ok(((), ops::rename_folder(s, c, id, &trimmed)?))
            });
            finish(h, result)
        }
        EditTarget::SectionTitle(id) => {
            let result = save(h, None, move |s, c| {
                Ok(((), ops::rename_section(s, c, id, &trimmed)?))
            });
            finish(h, result)
        }
        EditTarget::NewSection { project, position } => {
            if trimmed.is_empty() {
                h.ui_mut().editing = None;
                return Cmd::done();
            }
            let result = save(h, Some("Added a section".to_owned()), move |s, c| {
                let created = ops::create_section(s, c, project, &trimmed, position)?;
                Ok((created.id, created.writes))
            });
            match result {
                Some((created, cmd)) => {
                    h.ui_mut().editing = None;
                    if let Some(id) = created {
                        let row = row_ref(ListKey::Section(id), Item::Placeholder);
                        focus_new(h, row);
                    }
                    cmd
                }
                None => Cmd::done(),
            }
        }
        EditTarget::NewProject(placement) | EditTarget::NewFolder(placement) => {
            if trimmed.is_empty() {
                h.ui_mut().editing = None;
                return Cmd::done();
            }
            let folder = matches!(editing.target, EditTarget::NewFolder(_));
            let result = save(h, None, move |s, c| {
                let created = if folder {
                    ops::create_folder(s, c, &trimmed, placement)?
                } else {
                    ops::create_project(
                        s,
                        c,
                        NewProject {
                            title: trimmed.clone(),
                            icon: String::new(),
                            color: None,
                            placement,
                        },
                    )?
                };
                Ok((created.id, created.writes))
            });
            match result {
                Some((created, cmd)) => {
                    h.ui_mut().editing = None;
                    if let Some(id) = created {
                        let item = if folder {
                            Item::Folder(id)
                        } else {
                            Item::Project(id)
                        };
                        focus_new(h, row_ref(ListKey::Tree, item));
                        if !folder {
                            commands::select_source(h, Source::Project { id: id.to_string() });
                        }
                    }
                    cmd
                }
                None => Cmd::done(),
            }
        }
        EditTarget::Capture => submit_capture(h, text),
    }
}

fn finish(h: &mut dyn Host, result: Option<(Option<()>, Cmd)>) -> Cmd {
    match result {
        Some((_, cmd)) => {
            h.ui_mut().editing = None;
            cmd
        }
        None => Cmd::done(),
    }
}

/// Focuses a new row where it shows (else leaves the focus).
fn focus_new(h: &mut dyn Host, row: RowRef) {
    let screen = screen::build(h);
    if let Some(pos) = screen.find(&row) {
        h.ui_mut().selection.clear();
        set_focus(h, Some(screen.focus_at(pos)));
    }
}

// ───────────────────────────── capture ─────────────────────────────

/// `Event::Capture` (PLAN §5 syntax): adds the task at once, whatever is
/// open.
pub(crate) fn capture(h: &mut dyn Host, text: &str) -> Cmd {
    match parse_new(h, text) {
        Ok(Some(parsed)) => add_captured(h, parsed.into_new_task(), None).1,
        Ok(None) => Cmd::done(),
        Err(message) => {
            h.toast(message);
            Cmd::done()
        }
    }
}

/// The capture editor's line: the sheet adds the task; where there are panes
/// it goes on to placing it.
fn submit_capture(h: &mut dyn Host, text: &str) -> Cmd {
    if sheet::available(h) {
        return sheet::add(h, text);
    }
    match parse_new(h, text) {
        Ok(Some(parsed)) => {
            placing::start(h, text, &parsed);
            Cmd::done()
        }
        Ok(None) => Cmd::done(),
        Err(message) => fail(h, message),
    }
}

/// The parsed line, if a task can be made of it; `None` without a space.
fn parse_new(h: &dyn Host, text: &str) -> Result<Option<Capture>, String> {
    let Some(space) = h.space() else {
        return Ok(None);
    };
    let parsed = parse_capture(text, h.today(), space).map_err(|e| sentence(&e.message))?;
    let probe = parsed.clone().into_new_task();
    check(h, move |s, c| ops::create_task(s, c, probe))?;
    Ok(Some(parsed))
}

/// Creates a captured task and says so; its id, if it was added. In a
/// `capture_only` process the store's answer comes to [`capture_saved`].
/// `again` is the task of a save the store refused.
pub(crate) fn add_captured(h: &mut dyn Host, new: NewTask, again: Option<Id>) -> (Option<Id>, Cmd) {
    let label = format!("Added “{}”", new.title);
    let (added, cmd) = commit_with(h, Some(label), move |s, c| match again {
        Some(id) => Ok((id, create_again(s, c, id, new)?)),
        None => ops::create_task(s, c, new).map(|created| (created.id, created.writes)),
    });
    if !h.capture_only() {
        return (added, cmd);
    }
    let cmd = cmd.map_event(|event| match event {
        Event::Internal(internal) => Event::internal(match *internal {
            Internal::Data(DataInternal::Saved(result)) => {
                Internal::Ui(UiInternal::CaptureSaved(result))
            }
            other => other,
        }),
        other => other,
    });
    (added, cmd)
}

/// The writes of `new` as the task `id`, whose first save failed, or landed
/// though it was reported as failed: every register that one may have
/// written is written again.
fn create_again(
    space: &SpaceData,
    ctx: &mut Ctx<'_>,
    id: Id,
    new: NewTask,
) -> DomainResult<Vec<Write>> {
    struct Again(Id);
    impl IdSource for Again {
        fn next_id(&mut self) -> Id {
            self.0
        }
    }
    let mut space = space.clone();
    space.tasks.remove(&id);
    let mut ctx = Ctx {
        now_ms: ctx.now_ms,
        today: ctx.today,
        actor: ctx.actor,
        ids: &mut Again(id),
    };
    let cleared = [
        TaskField::Nature(Nature::default()),
        TaskField::Day(None),
        TaskField::Stash(None),
    ];
    let cleared = cleared.map(|field| Write {
        id,
        field: Field::Task(field),
    });
    // A batch keeps the last write of each register.
    let created = ops::create_task(&space, &mut ctx, new)?;
    Ok(cleared.into_iter().chain(created.writes).collect())
}

/// The store's answer to a `capture_only` process's save: it is done, or
/// keeps its sheet for another try. `data` handles it as any save.
pub(crate) fn capture_saved(h: &mut dyn Host, result: StoreResult) -> Cmd {
    let failed = matches!(result, StoreResult::Error(_));
    let cmd = h.forward(Event::internal(Internal::Data(DataInternal::Saved(result))));
    if failed {
        sheet::save_failed(h);
        return cmd;
    }
    cmd.and(close_window())
}

fn close_window() -> Cmd {
    Command::notify_shell(PlatformOperation::CloseWindow).into()
}
