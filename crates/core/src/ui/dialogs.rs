//! Dialogs: the date picker, the project picker (filtered by path and
//! title), "Move to…" for tree nodes, the action menu (the fork's list with
//! enabled flags, `docs/fork/ui-commands.md` §6), the assignee list, the
//! mobile schedule sheet, the repeat-rule editor, the project form and
//! confirmations.

use iwilldo_domain::drop::{self, DropTarget};
use iwilldo_domain::ops::{self, Position, ProjectPatch, TaskPatch, TemplatePatch, TreePlacement};
use iwilldo_domain::query::{self, TreeKind};
use iwilldo_domain::recurrence::{rule_text, validate_rule};
use iwilldo_domain::{Assignee, Id, LocalDate, SpaceData, TaskState};

use crate::Cmd;
use crate::event::{
    CommandId, DialogEvent, DropAt, Edge, ProjectForm, RowRef, RuleEnd, RuleFreq, RuleSpec, Source,
};

use super::capture;
use super::commands::{self, Chain, Follow, select_source, set_focus, task_ids, template_ids};
use super::edit;
use super::format;
use super::host::{Host, commit_with};
use super::rows::{self, Item, ListKey, Row, TaskList, row_ref};
use super::screen;
use super::state::{
    ConfirmAction, ConfirmRequest, Dialog, EditTarget, Focus, Pane, RuleTarget, prefs,
};

/// Colour presets offered by the project form.
pub(crate) const COLORS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

/// Opens a list dialog on its first entry that can be chosen.
pub(crate) fn open(h: &mut dyn Host, mut dialog: Dialog) {
    let first = choices(h, &dialog).iter().position(|c| c.enabled);
    if let Some(highlighted) = highlighted_mut(&mut dialog) {
        *highlighted = first.unwrap_or(0) as u32;
    }
    h.ui_mut().dialog = Some(dialog);
}

pub(crate) fn ask(h: &mut dyn Host, request: ConfirmRequest) {
    h.ui_mut().dialog = Some(Dialog::Confirm(request));
}

/// One entry of a list dialog.
#[derive(Clone, Debug)]
pub(crate) struct Choice {
    pub label: String,
    pub detail: String,
    pub icon: String,
    pub color: Option<String>,
    pub enabled: bool,
    pub checked: bool,
    pub action: Action,
    pub hint: String,
}

impl Choice {
    fn new(label: impl Into<String>, action: Action) -> Choice {
        Choice {
            label: label.into(),
            detail: String::new(),
            icon: String::new(),
            color: None,
            enabled: true,
            checked: false,
            action,
            hint: String::new(),
        }
    }

    fn hint(mut self, command: CommandId) -> Choice {
        self.hint = format::hint(command);
        self
    }

    fn enabled(mut self, on: bool) -> Choice {
        self.enabled = on;
        self
    }
}

/// What choosing an entry does.
#[derive(Clone, Debug)]
pub(crate) enum Action {
    Command(CommandId),
    Details(RowRef),
    GoToTemplate(Id),
    MoveTo(Id),
    TreeParent(Option<Id>),
    Assign(Assignee),
    /// The schedule sheet: drop the row there.
    Drop(DropAt),
    SheetPickDate,
    SheetMoveToProject,
    ConvertToTask(Id),
    EditProject(Id),
    NewProject(TreePlacement),
    NewFolder(TreePlacement),
    NewSection {
        project: Id,
        position: Position,
    },
    RenameSection(Id),
    MoveSection {
        section: Id,
        up: bool,
    },
    DeleteSection(Id),
    SelectSource(Source),
}

// ───────────────────────────── choices ─────────────────────────────

pub(crate) fn choices(h: &dyn Host, dialog: &Dialog) -> Vec<Choice> {
    let Some(space) = h.space() else {
        return Vec::new();
    };
    match dialog {
        Dialog::Projects { rows, filter, .. } => project_choices(space, rows, filter),
        Dialog::TreeParent { node, filter, .. } => tree_parent_choices(space, *node, filter),
        Dialog::Actions { rows, .. } => menu(space, rows),
        Dialog::Assignee { rows, .. } => assignee_choices(h, space, rows),
        Dialog::Sheet { row, .. } => sheet_choices(space, h.today(), row),
        _ => Vec::new(),
    }
}

/// "Folder / Parent" above a tree node.
pub(crate) fn path(space: &SpaceData, id: Id) -> String {
    query::ancestors(space, id)
        .into_iter()
        .filter_map(|a| {
            space
                .folders
                .get(&a)
                .map(|f| f.title.clone())
                .or_else(|| space.projects.get(&a).map(|p| p.title.clone()))
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

fn matches_filter(path: &str, title: &str, filter: &str) -> bool {
    let haystack = if path.is_empty() {
        title.to_lowercase()
    } else {
        format!("{path} / {title}").to_lowercase()
    };
    haystack.contains(&filter.trim().to_lowercase())
}

/// The inbox, then the tree depth-first (projects only), minus the project
/// every row already lives in; filtered on "path / title".
fn project_choices(space: &SpaceData, rows: &[RowRef], filter: &str) -> Vec<Choice> {
    let homes: Vec<Option<Id>> = rows
        .iter()
        .filter_map(|r| rows::parse(r)?.item_id())
        .map(|id| {
            let section = space
                .tasks
                .get(&id)
                .map(|t| space.home_section(&t.home))
                .or_else(|| {
                    space
                        .templates
                        .get(&id)
                        .map(|t| space.home_section(&t.home))
                })?;
            space.project_of_section(section).map(|p| p.id)
        })
        .collect();
    let except = match homes.first() {
        Some(first) if homes.iter().all(|h| h == first) => *first,
        _ => None,
    };
    let mut ids = vec![rows::inbox(space)];
    ids.extend(
        query::tree(space)
            .into_iter()
            .filter(|n| n.kind == TreeKind::Project)
            .map(|n| n.id),
    );
    ids.into_iter()
        .filter(|id| Some(*id) != except)
        .filter_map(|id| {
            let project = space.projects.get(&id)?;
            let path = path(space, id);
            matches_filter(&path, &project.title, filter).then(|| Choice {
                label: project.title.clone(),
                detail: path,
                icon: project.icon.clone(),
                color: project.color.clone(),
                ..Choice::new("", Action::MoveTo(id))
            })
        })
        .collect()
}

/// "Top level", then every folder and project but the node and what it holds.
fn tree_parent_choices(space: &SpaceData, node: Id, filter: &str) -> Vec<Choice> {
    let nodes = query::tree(space);
    let mut inside = vec![node];
    let mut out = Vec::new();
    if matches_filter("", "Top level", filter) {
        out.push(Choice::new("Top level", Action::TreeParent(None)));
    }
    for n in &nodes {
        if n.parent.is_some_and(|p| inside.contains(&p)) {
            inside.push(n.id);
        }
        if inside.contains(&n.id) {
            continue;
        }
        let (title, icon, color) = match n.kind {
            TreeKind::Folder => (space.folders[&n.id].title.clone(), "📁".to_owned(), None),
            TreeKind::Project => {
                let p = &space.projects[&n.id];
                (p.title.clone(), p.icon.clone(), p.color.clone())
            }
        };
        let path = path(space, n.id);
        if matches_filter(&path, &title, filter) {
            out.push(Choice {
                label: title,
                detail: path,
                icon,
                color,
                ..Choice::new("", Action::TreeParent(Some(n.id)))
            });
        }
    }
    out
}

/// Anyone, then each member; the rows' common assignee is checked (unset
/// and Anyone both show as Anyone, as the fork).
fn assignee_choices(h: &dyn Host, space: &SpaceData, rows: &[RowRef]) -> Vec<Choice> {
    let current: Vec<Assignee> = rows
        .iter()
        .filter_map(|r| rows::parse(r)?.item_id())
        .filter_map(|id| {
            space
                .tasks
                .get(&id)
                .map(|t| t.assignee)
                .or_else(|| space.templates.get(&id).map(|t| t.assignee))
        })
        .map(|a| match a {
            Assignee::Unset => Assignee::Anyone,
            other => other,
        })
        .collect();
    let common = match current.first() {
        Some(first) if current.iter().all(|a| a == first) => Some(*first),
        _ => None,
    };
    let mut out = vec![Choice {
        checked: common == Some(Assignee::Anyone),
        ..Choice::new(format::ANYONE, Action::Assign(Assignee::Anyone))
    }];
    for member in &space.members {
        let profile = space.profiles.iter().find(|p| p.user == member.user);
        let chip = h.member_chip(member.user);
        out.push(Choice {
            label: chip.label,
            detail: profile.map(|p| p.email.clone()).unwrap_or_default(),
            color: chip.color,
            checked: common == Some(Assignee::User(member.user)),
            ..Choice::new("", Action::Assign(Assignee::User(member.user)))
        });
    }
    out
}

/// The mobile schedule sheet (PLAN §5): Today, Tomorrow, the rest of this
/// week, Next Monday, Stash, Inbox, Pick date…, Move to project…; each a
/// drop of the row there, as a drag between panes would be.
fn sheet_choices(space: &SpaceData, today: LocalDate, row: &RowRef) -> Vec<Choice> {
    let source = rows::drop_source(row);
    let accepts = |target: DropTarget| source.is_some_and(|s| drop::can_drop(space, s, target));
    let day = |label: String, date: LocalDate| Choice {
        detail: format::day_month(date),
        ..Choice::new(
            label,
            Action::Drop(DropAt::List {
                list: rows::list_ref(ListKey::Day(date)),
                edge: Edge::Bottom,
            }),
        )
        .enabled(accepts(DropTarget::Day(date)))
    };
    let stashed = rows::parse(row)
        .and_then(Row::task)
        .and_then(|id| space.tasks.get(&id))
        .is_some_and(|t| t.stash.is_some());
    let mut out = vec![
        day("Today".to_owned(), today),
        day("Tomorrow".to_owned(), today.add_days(1)),
    ];
    let next_monday = today.monday().add_days(7);
    let mut date = today.add_days(2);
    while date < next_monday {
        out.push(day(format::weekday_long(date.weekday()).to_owned(), date));
        date = date.add_days(1);
    }
    if next_monday != today.add_days(1) {
        out.push(day("Next Monday".to_owned(), next_monday));
    }
    out.push(
        Choice::new(
            "Stash",
            Action::Drop(DropAt::List {
                list: crate::event::ListRef::Stash,
                edge: Edge::Top,
            }),
        )
        .enabled(!stashed && accepts(DropTarget::Stash)),
    );
    let inbox = rows::inbox(space);
    let in_inbox = rows::parse(row)
        .and_then(Row::item_id)
        .and_then(|id| space.tasks.get(&id).map(|t| space.home_section(&t.home)))
        .and_then(|s| space.project_of_section(s))
        .is_some_and(|p| p.id == inbox);
    out.push(
        Choice::new(
            "Inbox",
            Action::Drop(DropAt::Project {
                id: inbox.to_string(),
                edge: Edge::Bottom,
            }),
        )
        .enabled(!in_inbox && accepts(DropTarget::Project(inbox))),
    );
    let task = rows::parse(row).and_then(Row::task).is_some();
    out.push(Choice::new("Pick date…", Action::SheetPickDate).enabled(task));
    out.push(Choice::new("Move to project…", Action::SheetMoveToProject).enabled(task));
    out
}

/// The action menu: the fork's list for tasks and templates, plus what a
/// row of another kind offers (tree nodes, checklist items, the trash,
/// sections in a project).
fn menu(space: &SpaceData, rows: &[RowRef]) -> Vec<Choice> {
    use CommandId::*;
    let parsed: Vec<Row> = rows.iter().filter_map(rows::parse).collect();
    let bulk = rows.len() > 1;
    let tasks: Vec<&iwilldo_domain::Task> = task_ids(rows)
        .iter()
        .filter_map(|id| space.tasks.get(id))
        .collect();
    let templates = template_ids(rows);
    let shared = space.members.len() > 1;
    let single = parsed.first().copied().filter(|_| !bulk);
    let mut out = Vec::new();
    match single {
        Some(Row::Project(id)) => return project_menu(space, id, &rows[0]),
        Some(Row::Folder(id)) => return folder_menu(id),
        Some(Row::StashEntry) => {
            return vec![Choice::new("Open", Action::SelectSource(Source::Stash)).hint(Open)];
        }
        Some(Row::Checklist { .. }) => {
            return vec![
                Choice::new("Toggle done", Action::Command(ToggleDone)).hint(ToggleDone),
                Choice::new("Edit", Action::Command(EditTitle)).hint(EditTitle),
                Choice::new("Add item after", Action::Command(NewBelow)).hint(NewBelow),
                Choice::new("Move up", Action::Command(MoveUp)).hint(MoveUp),
                Choice::new("Move down", Action::Command(MoveDown)).hint(MoveDown),
                Choice::new("Delete", Action::Command(RemoveFromList)).hint(RemoveFromList),
            ];
        }
        Some(Row::Task {
            at: TaskList::Trash,
            ..
        }) => {
            return trash_menu();
        }
        Some(Row::Upcoming { template, .. }) => {
            return vec![
                Choice::new("Details", Action::Details(rows[0].clone())),
                Choice::new("Go to template", Action::GoToTemplate(template)),
            ];
        }
        Some(Row::Placeholder(list)) => {
            let mut out = vec![Choice::new("Add task", Action::Command(NewBelow)).hint(NewBelow)];
            if let ListKey::Section(section) = list {
                out.extend(section_menu(space, section));
            }
            return out;
        }
        _ => {}
    }
    if parsed.iter().all(|r| {
        matches!(
            r,
            Row::Task {
                at: TaskList::Trash,
                ..
            }
        )
    }) {
        return trash_menu();
    }
    let any_task = !tasks.is_empty();
    let any_todo = tasks.iter().any(|t| t.state == TaskState::Todo);
    if let Some(row) = single.filter(|r| r.item_id().is_some()) {
        let _ = row;
        out.push(Choice::new("Details", Action::Details(rows[0].clone())).hint(ToggleDetail));
    }
    if let Some(Row::Task {
        at: TaskList::Search,
        ..
    }) = single
    {
        out.push(Choice::new("Go to task", Action::Command(Open)).hint(Open));
    }
    let done_label = if bulk {
        "Toggle done"
    } else if any_todo {
        "Mark as done"
    } else {
        "Mark as todo"
    };
    out.push(
        Choice::new(done_label, Action::Command(ToggleDone))
            .hint(ToggleDone)
            .enabled(any_task),
    );
    out.push(Choice::new("Move to project", Action::Command(MoveToProject)).hint(MoveToProject));
    out.push(
        Choice::new("Assign to…", Action::Command(Assign))
            .hint(Assign)
            .enabled(shared && (any_task || !templates.is_empty())),
    );
    let stashable = parsed.iter().zip(rows).any(|(r, _)| {
        !r.is_stash_row()
            && r.task()
                .and_then(|id| space.tasks.get(&id))
                .is_some_and(|t| t.state == TaskState::Todo)
    });
    out.push(
        Choice::new(
            if bulk { "Stash tasks" } else { "Stash task" },
            Action::Command(Stash),
        )
        .hint(Stash)
        .enabled(stashable),
    );
    out.push(
        Choice::new("Schedule date", Action::Command(PickDate))
            .hint(PickDate)
            .enabled(any_task),
    );
    out.push(
        Choice::new("Schedule today", Action::Command(ScheduleToday))
            .hint(ScheduleToday)
            .enabled(any_task),
    );
    out.push(
        Choice::new("Reset schedule", Action::Command(Unschedule))
            .hint(Unschedule)
            .enabled(tasks.iter().any(|t| t.day.is_some())),
    );
    if !bulk {
        out.push(
            Choice::new("Add checklist item", Action::Command(AddChecklistItem))
                .hint(AddChecklistItem),
        );
        match single {
            Some(Row::Template(id)) => {
                out.push(
                    Choice::new("Edit repeat…", Action::Command(ConvertToTemplate))
                        .hint(ConvertToTemplate),
                );
                out.push(Choice::new("Convert to task", Action::ConvertToTask(id)));
            }
            _ => out.push(
                Choice::new("Convert to template", Action::Command(ConvertToTemplate))
                    .hint(ConvertToTemplate)
                    .enabled(tasks.first().is_some_and(|t| t.template.is_none())),
            ),
        }
        let not_done = !matches!(single, Some(Row::Task { .. })) || any_todo;
        out.push(
            Choice::new("Add task after", Action::Command(NewBelow))
                .hint(NewBelow)
                .enabled(not_done),
        );
        out.push(
            Choice::new("Add task before", Action::Command(NewAbove))
                .hint(NewAbove)
                .enabled(not_done),
        );
    }
    let remove = if bulk {
        format::remove_items_label(rows)
    } else {
        format::remove_label(rows).to_owned()
    };
    for command in [MoveUp, MoveDown, MoveLeft, MoveRight] {
        out.push(Choice::new(format::label(command), Action::Command(command)).hint(command));
    }
    out.push(Choice::new(remove, Action::Command(RemoveFromList)).hint(RemoveFromList));
    if any_task {
        out.push(Choice::new(format::label(Trash), Action::Command(Trash)).hint(Trash));
    }
    if !bulk
        && let Some(Row::Task {
            at: TaskList::Section(s),
            ..
        }) = single
    {
        out.extend(section_menu(space, s));
    }
    if !bulk
        && let Some(Row::Template(id)) = single
        && let Some(template) = space.templates.get(&id)
    {
        out.extend(section_menu(space, space.home_section(&template.home)));
    }
    out
}

fn trash_menu() -> Vec<Choice> {
    vec![
        Choice::new("Restore", Action::Command(CommandId::RestoreFromTrash))
            .hint(CommandId::RestoreFromTrash),
        Choice::new("Delete forever", Action::Command(CommandId::RemoveFromList))
            .hint(CommandId::RemoveFromList),
    ]
}

/// Section management, offered on a section's rows in a project.
fn section_menu(space: &SpaceData, section: Id) -> Vec<Choice> {
    let Some(project) = space.project_of_section(section) else {
        return Vec::new();
    };
    if project.inbox {
        return Vec::new();
    }
    let sections = query::project_sections(space, project.id);
    let at = sections.iter().position(|&s| s == section).unwrap_or(0);
    vec![
        Choice::new(
            "New section below",
            Action::NewSection {
                project: project.id,
                position: Position::After(section),
            },
        ),
        Choice::new("Rename section", Action::RenameSection(section)),
        Choice::new("Move section up", Action::MoveSection { section, up: true }).enabled(at > 0),
        Choice::new(
            "Move section down",
            Action::MoveSection { section, up: false },
        )
        .enabled(at + 1 < sections.len()),
        Choice::new("Delete section", Action::DeleteSection(section)),
    ]
}

fn project_menu(space: &SpaceData, id: Id, row: &RowRef) -> Vec<Choice> {
    use CommandId::*;
    let _ = row;
    let inbox = id == rows::inbox(space);
    let open = Choice::new(
        "Open",
        Action::SelectSource(if inbox {
            Source::Inbox
        } else {
            Source::Project { id: id.to_string() }
        }),
    )
    .hint(Open);
    let mut out = vec![
        open,
        Choice::new("Edit project…", Action::EditProject(id)),
        Choice::new("Rename", Action::Command(EditTitle)).hint(EditTitle),
    ];
    if inbox {
        out.push(Choice::new(
            "New project",
            Action::NewProject(TreePlacement::Under {
                parent: None,
                last: false,
            }),
        ));
        out.push(Choice::new(
            "New folder",
            Action::NewFolder(TreePlacement::Under {
                parent: None,
                last: false,
            }),
        ));
        return out;
    }
    let beside = TreePlacement::Beside {
        sibling: id,
        after: true,
    };
    out.extend([
        Choice::new("New project below", Action::NewProject(beside)).hint(NewBelow),
        Choice::new(
            "New sub-project",
            Action::NewProject(TreePlacement::Under {
                parent: Some(id),
                last: true,
            }),
        ),
        Choice::new("New folder below", Action::NewFolder(beside)),
        Choice::new(
            "New section",
            Action::NewSection {
                project: id,
                position: Position::Last,
            },
        ),
        Choice::new("Move to…", Action::Command(MoveToProject)).hint(MoveToProject),
        Choice::new("Move up", Action::Command(MoveUp)).hint(MoveUp),
        Choice::new("Move down", Action::Command(MoveDown)).hint(MoveDown),
        Choice::new("Delete project", Action::Command(RemoveFromList)).hint(RemoveFromList),
    ]);
    out
}

fn folder_menu(id: Id) -> Vec<Choice> {
    use CommandId::*;
    let inside = TreePlacement::Under {
        parent: Some(id),
        last: true,
    };
    vec![
        Choice::new("Rename", Action::Command(EditTitle)).hint(EditTitle),
        Choice::new("New project inside", Action::NewProject(inside)),
        Choice::new("New folder inside", Action::NewFolder(inside)),
        Choice::new(
            "New folder below",
            Action::NewFolder(TreePlacement::Beside {
                sibling: id,
                after: true,
            }),
        ),
        Choice::new("Move to…", Action::Command(MoveToProject)).hint(MoveToProject),
        Choice::new("Move up", Action::Command(MoveUp)).hint(MoveUp),
        Choice::new("Move down", Action::Command(MoveDown)).hint(MoveDown),
        Choice::new("Delete folder", Action::Command(RemoveFromList)).hint(RemoveFromList),
    ]
}

// ───────────────────────────── events ─────────────────────────────

fn highlighted_mut(dialog: &mut Dialog) -> Option<&mut u32> {
    match dialog {
        Dialog::Projects { highlighted, .. }
        | Dialog::TreeParent { highlighted, .. }
        | Dialog::Actions { highlighted, .. }
        | Dialog::Assignee { highlighted, .. }
        | Dialog::Sheet { highlighted, .. } => Some(highlighted),
        _ => None,
    }
}

pub(crate) fn highlighted(dialog: &Dialog) -> u32 {
    match dialog {
        Dialog::Projects { highlighted, .. }
        | Dialog::TreeParent { highlighted, .. }
        | Dialog::Actions { highlighted, .. }
        | Dialog::Assignee { highlighted, .. }
        | Dialog::Sheet { highlighted, .. } => *highlighted,
        _ => 0,
    }
}

/// Commands while a dialog is open: `j`/`k` move the highlight (clamped),
/// Enter picks, Esc closes; in the action menu any other command closes it
/// and runs on its rows (the fork forwards keys to the row).
pub(crate) fn command(h: &mut dyn Host, command: CommandId) -> Cmd {
    let Some(dialog) = h.ui().dialog.clone() else {
        return Cmd::done();
    };
    match command {
        CommandId::Escape => cancel(h),
        CommandId::FocusDown | CommandId::FocusUp => {
            let n = choices(h, &dialog).len() as u32;
            if let Some(dialog) = h.ui_mut().dialog.as_mut()
                && let Some(hl) = highlighted_mut(dialog)
            {
                *hl = if command == CommandId::FocusDown {
                    (*hl + 1).min(n.saturating_sub(1))
                } else {
                    hl.saturating_sub(1)
                };
            }
            Cmd::done()
        }
        CommandId::Open => {
            let index = highlighted(&dialog);
            handle(h, DialogEvent::Choose { index })
        }
        CommandId::Undo => commands::undo(h, false),
        CommandId::Redo => commands::undo(h, true),
        other if matches!(dialog, Dialog::Actions { .. }) => {
            h.ui_mut().dialog = None;
            commands::run(h, other)
        }
        _ => Cmd::done(),
    }
}

fn cancel(h: &mut dyn Host) -> Cmd {
    let ui = h.ui_mut();
    if matches!(ui.dialog.take(), Some(Dialog::Capture { .. }))
        && ui
            .editing
            .as_ref()
            .is_some_and(|e| e.target == EditTarget::Capture)
    {
        ui.editing = None;
    }
    Cmd::done()
}

pub(crate) fn handle(h: &mut dyn Host, event: DialogEvent) -> Cmd {
    // data's settings confirmation shows over ui's dialogs and gets the
    // answer first.
    if h.data_confirm().is_some() {
        return match event {
            DialogEvent::Confirm => h.answer_confirm(true),
            DialogEvent::Cancel => h.answer_confirm(false),
            _ => Cmd::done(),
        };
    }
    capture::ensure_open(h);
    let Some(dialog) = h.ui().dialog.clone() else {
        return Cmd::done();
    };
    match event {
        DialogEvent::Cancel if capture::close_picker(h) => Cmd::done(),
        DialogEvent::Cancel => cancel(h),
        DialogEvent::Choose { index } => {
            let list = choices(h, &dialog);
            match list.get(index as usize) {
                Some(choice) if choice.enabled => {
                    h.ui_mut().dialog = None;
                    act(h, &dialog, choice.action.clone())
                }
                _ => Cmd::done(),
            }
        }
        DialogEvent::Filter { text } => {
            let mut clear_error = false;
            if let Some(dialog) = h.ui_mut().dialog.as_mut() {
                match dialog {
                    Dialog::Projects {
                        filter,
                        highlighted,
                        ..
                    }
                    | Dialog::TreeParent {
                        filter,
                        highlighted,
                        ..
                    } => {
                        *filter = text;
                        *highlighted = 0;
                    }
                    Dialog::Capture { text: live, .. } => {
                        *live = text;
                        clear_error = true;
                    }
                    _ => {}
                }
            }
            if clear_error && let Some(editing) = h.ui_mut().editing.as_mut() {
                editing.error = None;
            }
            Cmd::done()
        }
        DialogEvent::Date { date } => {
            let Dialog::Date { rows, sheet, .. } = dialog else {
                return Cmd::done();
            };
            let date = match date.as_deref().map(|d| (d, d.trim().parse::<LocalDate>())) {
                Some((_, Ok(d))) => Some(d),
                Some((typed, Err(_))) => {
                    // A typed date that doesn't read: say so, keep the picker.
                    if let Some(Dialog::Date { error, .. }) = h.ui_mut().dialog.as_mut() {
                        *error = Some(format!("Not a date: {}", typed.trim()));
                    }
                    return Cmd::done();
                }
                None => None,
            };
            h.ui_mut().dialog = None;
            match (sheet, date) {
                (true, Some(date)) => {
                    let before = screen::build(h);
                    let at = DropAt::List {
                        list: rows::list_ref(ListKey::Day(date)),
                        edge: Edge::Bottom,
                    };
                    commands::drop_rows(h, &before, &rows, &at, Follow::Moved, None)
                }
                _ => commands::schedule_on(h, &rows, date),
            }
        }
        DialogEvent::Rule { rule } => submit_rule(h, dialog, rule),
        DialogEvent::Project { form } => submit_project(h, dialog, form),
        DialogEvent::Confirm => {
            let Dialog::Confirm(request) = dialog else {
                return Cmd::done();
            };
            h.ui_mut().dialog = None;
            confirmed(h, request.action)
        }
        DialogEvent::CaptureWhen { .. }
        | DialogEvent::CaptureWhere { .. }
        | DialogEvent::CaptureFilter { .. }
        | DialogEvent::CaptureStep { .. } => {
            capture::handle(h, event);
            Cmd::done()
        }
    }
}

fn act(h: &mut dyn Host, dialog: &Dialog, action: Action) -> Cmd {
    let rows: Vec<RowRef> = match dialog {
        Dialog::Projects { rows, .. }
        | Dialog::Actions { rows, .. }
        | Dialog::Assignee { rows, .. } => rows.clone(),
        Dialog::Sheet { row, .. } => vec![row.clone()],
        _ => Vec::new(),
    };
    let pane = h.ui().focus.as_ref().map_or(Pane::Sources, |f| f.pane);
    match action {
        Action::Command(command) => commands::run(h, command),
        Action::Details(row) => {
            edit::show_detail(h, row);
            Cmd::done()
        }
        Action::GoToTemplate(id) => {
            commands::go_to_template(h, id);
            Cmd::done()
        }
        Action::MoveTo(project) => commands::move_rows_to_project(h, &rows, project),
        Action::TreeParent(parent) => {
            let Dialog::TreeParent { node, .. } = dialog else {
                return Cmd::done();
            };
            let node = *node;
            h.commit(
                Some("Moved".to_owned()),
                Box::new(move |s, c| {
                    ops::move_tree_node(s, c, node, TreePlacement::Under { parent, last: true })
                }),
            )
            .1
        }
        Action::Assign(assignee) => {
            let tasks = task_ids(&rows);
            let templates = template_ids(&rows);
            h.commit(
                None,
                Box::new(move |space, ctx| {
                    let patches: Vec<(Id, TaskPatch)> = tasks
                        .iter()
                        .map(|&id| {
                            (
                                id,
                                TaskPatch {
                                    assignee: Some(assignee),
                                    ..TaskPatch::default()
                                },
                            )
                        })
                        .collect();
                    let mut batch = Chain::new(space);
                    batch.run(|s| ops::update_tasks(s, ctx, &patches))?;
                    for &id in &templates {
                        batch.run(|s| {
                            ops::update_template(
                                s,
                                ctx,
                                id,
                                TemplatePatch {
                                    assignee: Some(assignee),
                                    ..TemplatePatch::default()
                                },
                            )
                        })?;
                    }
                    Ok(batch.finish())
                }),
            )
            .1
        }
        Action::Drop(at) => {
            let before = screen::build(h);
            commands::drop_rows(h, &before, &rows, &at, Follow::Moved, None)
        }
        Action::SheetPickDate => {
            h.ui_mut().dialog = Some(Dialog::Date {
                rows,
                sheet: true,
                error: None,
            });
            Cmd::done()
        }
        Action::SheetMoveToProject => {
            open(
                h,
                Dialog::Projects {
                    rows,
                    filter: String::new(),
                    highlighted: 0,
                },
            );
            Cmd::done()
        }
        Action::ConvertToTask(id) => {
            let before = screen::build(h);
            let (created, cmd) =
                commit_with(h, Some("Converted to a task".to_owned()), move |s, c| {
                    let created = ops::convert_to_task(s, c, id)?;
                    Ok((created.id, created.writes))
                });
            if let Some(task) = created
                && let Some(section) = h
                    .space()
                    .and_then(|s| s.tasks.get(&task).map(|t| s.home_section(&t.home)))
            {
                set_focus(
                    h,
                    Some(Focus {
                        row: row_ref(ListKey::Section(section), Item::Task(task)),
                        pane,
                    }),
                );
            } else {
                commands::repair(h, &before);
            }
            cmd
        }
        Action::EditProject(id) => {
            let Some(project) = h.space().and_then(|s| s.projects.get(&id)).cloned() else {
                return Cmd::done();
            };
            h.ui_mut().dialog = Some(Dialog::Project {
                project: Some(id),
                placement: None,
                form: ProjectForm {
                    title: project.title,
                    icon: project.icon,
                    color: project.color.unwrap_or_default(),
                    default_assignee: project
                        .default_assignee
                        .map(|u| u.to_string())
                        .unwrap_or_default(),
                },
            });
            Cmd::done()
        }
        Action::NewProject(placement) | Action::NewFolder(placement) => {
            let folder = matches!(action, Action::NewFolder(_));
            let focus = h.ui().focus.clone().unwrap_or(Focus {
                row: row_ref(ListKey::Tree, Item::Placeholder),
                pane: Pane::Sources,
            });
            edit::new_tree_node(h, &focus, placement, folder);
            Cmd::done()
        }
        Action::NewSection { project, position } => {
            let row = rows
                .first()
                .cloned()
                .unwrap_or_else(|| row_ref(ListKey::Tree, Item::Placeholder));
            edit::new_section(h, row, project, position, pane);
            Cmd::done()
        }
        Action::RenameSection(section) => {
            let row = rows
                .first()
                .cloned()
                .unwrap_or_else(|| row_ref(ListKey::Section(section), Item::Placeholder));
            edit::rename_section(h, row, section, pane);
            Cmd::done()
        }
        Action::MoveSection { section, up } => {
            let Some(space) = h.space() else {
                return Cmd::done();
            };
            let Some(project) = space.sections.get(&section).map(|s| s.project) else {
                return Cmd::done();
            };
            let sections = query::project_sections(space, project);
            let at = sections.iter().position(|&s| s == section).unwrap_or(0);
            let position = if up {
                match at.checked_sub(1) {
                    Some(i) => Position::Before(sections[i]),
                    None => return Cmd::done(),
                }
            } else {
                match sections.get(at + 1) {
                    Some(&next) => Position::After(next),
                    None => return Cmd::done(),
                }
            };
            h.commit(
                Some("Moved section".to_owned()),
                Box::new(move |s, c| ops::move_section(s, c, section, project, position)),
            )
            .1
        }
        Action::DeleteSection(section) => {
            confirm_delete_section(h, section);
            Cmd::done()
        }
        Action::SelectSource(source) => {
            select_source(h, source);
            Cmd::done()
        }
    }
}

fn confirmed(h: &mut dyn Host, action: ConfirmAction) -> Cmd {
    let before = screen::build(h);
    let cmd = match action {
        ConfirmAction::Purge(ids) => {
            let label = format!("Deleted {} forever", format::tasks(ids.len()));
            h.commit(Some(label), Box::new(move |s, _| ops::purge(s, &ids)))
                .1
        }
        ConfirmAction::DeleteProject(id) => {
            let title = h
                .space()
                .and_then(|s| s.projects.get(&id))
                .map(|p| p.title.clone())
                .unwrap_or_default();
            let cmd = h
                .commit(
                    Some(format!("Deleted “{title}”")),
                    Box::new(move |s, c| ops::delete_projects(s, c, &[id])),
                )
                .1;
            if prefs(h).source == (Source::Project { id: id.to_string() })
                && h.space().is_some_and(|s| !s.projects.contains_key(&id))
            {
                select_source(h, Source::Inbox);
            }
            cmd
        }
        ConfirmAction::DeleteFolder(id) => {
            let title = h
                .space()
                .and_then(|s| s.folders.get(&id))
                .map(|f| f.title.clone())
                .unwrap_or_default();
            h.commit(
                Some(format!("Deleted “{title}”")),
                Box::new(move |s, c| ops::delete_folders(s, c, &[id])),
            )
            .1
        }
        ConfirmAction::DeleteSection(id) => {
            let title = h
                .space()
                .and_then(|s| s.sections.get(&id))
                .map(|s| s.title.clone())
                .unwrap_or_default();
            h.commit(
                Some(format!("Deleted “{title}”")),
                Box::new(move |s, c| ops::delete_sections(s, c, &[id])),
            )
            .1
        }
    };
    commands::repair(h, &before);
    cmd
}

// ───────────────────────────── confirmations ─────────────────────────────

pub(crate) fn confirm_purge(h: &mut dyn Host, ids: Vec<Id>) {
    let n = ids.len();
    ask(
        h,
        ConfirmRequest {
            title: "Delete forever?".to_owned(),
            message: format!(
                "{} will be deleted forever. This can't be undone.",
                if n == 1 {
                    "This task".to_owned()
                } else {
                    format::tasks(n)
                }
            ),
            confirm: "Delete forever".to_owned(),
            destructive: true,
            action: ConfirmAction::Purge(ids),
        },
    );
}

/// A refusal (the inbox, templates) shows as a toast instead of a question.
fn refused(h: &mut dyn Host, check: Result<(), String>) -> bool {
    match check {
        Ok(()) => false,
        Err(message) => {
            h.toast(message);
            true
        }
    }
}

pub(crate) fn confirm_delete_project(h: &mut dyn Host, id: Id) {
    let check = edit::check(h, |s, c| ops::delete_projects(s, c, &[id]));
    if refused(h, check) {
        return;
    }
    let Some(space) = h.space() else {
        return;
    };
    let Some(project) = space.projects.get(&id) else {
        return;
    };
    let message = format!(
        "“{}” and its sections will be deleted; its {} go to the trash.",
        project.title,
        format::plural(
            query::project_counts(space, id, h.today()).todo,
            "open task",
            "open tasks"
        )
    );
    ask(
        h,
        ConfirmRequest {
            title: "Delete project?".to_owned(),
            message,
            confirm: "Delete".to_owned(),
            destructive: true,
            action: ConfirmAction::DeleteProject(id),
        },
    );
}

pub(crate) fn confirm_delete_folder(h: &mut dyn Host, id: Id) {
    let Some(title) = h
        .space()
        .and_then(|s| s.folders.get(&id))
        .map(|f| f.title.clone())
    else {
        return;
    };
    ask(
        h,
        ConfirmRequest {
            title: "Delete folder?".to_owned(),
            message: format!("“{title}” will be deleted; what it holds moves up a level."),
            confirm: "Delete".to_owned(),
            destructive: true,
            action: ConfirmAction::DeleteFolder(id),
        },
    );
}

pub(crate) fn confirm_delete_section(h: &mut dyn Host, id: Id) {
    let check = edit::check(h, |s, c| ops::delete_sections(s, c, &[id]));
    if refused(h, check) {
        return;
    }
    let Some(space) = h.space() else {
        return;
    };
    let Some(section) = space.sections.get(&id) else {
        return;
    };
    let tasks = query::section_items(space, id)
        .todo
        .iter()
        .filter(|i| matches!(i, query::SectionItem::Task(_)))
        .count();
    let message = format!(
        "“{}” will be deleted; its {} go to the trash.",
        section.title,
        format::plural(tasks, "open task", "open tasks")
    );
    ask(
        h,
        ConfirmRequest {
            title: "Delete section?".to_owned(),
            message,
            confirm: "Delete".to_owned(),
            destructive: true,
            action: ConfirmAction::DeleteSection(id),
        },
    );
}

// ───────────────────────────── the rule editor ─────────────────────────────

/// The fork's default rule: every day.
pub(crate) fn default_rule() -> RuleSpec {
    RuleSpec {
        freq: RuleFreq::Daily,
        interval: 1,
        weekdays: Vec::new(),
        month_day: None,
        month: None,
        end: RuleEnd::Never,
    }
}

const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

/// RuleSpec → RRULE.
pub(crate) fn rrule(spec: &RuleSpec) -> String {
    let freq = match spec.freq {
        RuleFreq::Daily => "DAILY",
        RuleFreq::Weekly => "WEEKLY",
        RuleFreq::Monthly => "MONTHLY",
        RuleFreq::Yearly => "YEARLY",
    };
    let mut parts = vec![
        format!("FREQ={freq}"),
        format!("INTERVAL={}", spec.interval),
    ];
    match spec.freq {
        RuleFreq::Weekly if !spec.weekdays.is_empty() => {
            let mut days = spec.weekdays.clone();
            days.sort_unstable();
            days.dedup();
            let days: Vec<&str> = days
                .iter()
                .filter_map(|&d| WEEKDAYS.get(d as usize).copied())
                .collect();
            parts.push(format!("BYDAY={}", days.join(",")));
        }
        RuleFreq::Monthly => {
            if let Some(d) = spec.month_day {
                parts.push(format!("BYMONTHDAY={d}"));
            }
        }
        RuleFreq::Yearly => {
            if let Some(m) = spec.month {
                parts.push(format!("BYMONTH={m}"));
            }
            if let Some(d) = spec.month_day {
                parts.push(format!("BYMONTHDAY={d}"));
            }
        }
        _ => {}
    }
    match &spec.end {
        RuleEnd::Never => {}
        RuleEnd::Count { count } => parts.push(format!("COUNT={count}")),
        RuleEnd::Until { date } => parts.push(format!("UNTIL={}", date.replace('-', ""))),
    }
    parts.join(";")
}

/// RRULE → RuleSpec, best effort (the editor's starting point; parts the
/// editor can't show are dropped when it is saved).
pub(crate) fn rule_spec(rule: &str) -> RuleSpec {
    let mut spec = default_rule();
    let line = rule
        .lines()
        .map(str::trim)
        .find(|l| !l.to_ascii_uppercase().starts_with("DTSTART"))
        .unwrap_or("");
    let line = line
        .strip_prefix("RRULE:")
        .or_else(|| line.strip_prefix("rrule:"))
        .unwrap_or(line);
    for part in line.split(';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                spec.freq = match value.to_ascii_uppercase().as_str() {
                    "WEEKLY" => RuleFreq::Weekly,
                    "MONTHLY" => RuleFreq::Monthly,
                    "YEARLY" => RuleFreq::Yearly,
                    _ => RuleFreq::Daily,
                }
            }
            "INTERVAL" => spec.interval = value.parse().unwrap_or(1).max(1),
            "BYDAY" => {
                spec.weekdays = value
                    .split(',')
                    .filter_map(|d| {
                        let code = d.trim().to_ascii_uppercase();
                        let code = &code[code.len().saturating_sub(2)..];
                        WEEKDAYS.iter().position(|w| *w == code).map(|i| i as u32)
                    })
                    .collect()
            }
            "BYMONTHDAY" => spec.month_day = value.split(',').next().and_then(|v| v.parse().ok()),
            "BYMONTH" => spec.month = value.split(',').next().and_then(|v| v.parse().ok()),
            "COUNT" => {
                if let Ok(count) = value.parse() {
                    spec.end = RuleEnd::Count { count };
                }
            }
            "UNTIL" => {
                let digits: String = value.chars().take(8).collect();
                if digits.len() == 8 {
                    spec.end = RuleEnd::Until {
                        date: format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..8]),
                    };
                }
            }
            _ => {}
        }
    }
    spec
}

/// The editor's checks, then the domain's (`validate_rule`).
pub(crate) fn rule_error(spec: &RuleSpec) -> Option<String> {
    if spec.interval == 0 {
        return Some("Repeat at least every 1".to_owned());
    }
    if spec.weekdays.iter().any(|&d| d > 6) {
        return Some("Unknown weekday".to_owned());
    }
    if spec.month_day.is_some_and(|d| !(1..=31).contains(&d)) {
        return Some("Day of month must be 1 to 31".to_owned());
    }
    if spec.month.is_some_and(|m| !(1..=12).contains(&m)) {
        return Some("Month must be 1 to 12".to_owned());
    }
    match &spec.end {
        RuleEnd::Count { count: 0 } => return Some("Repeat at least once".to_owned()),
        RuleEnd::Until { date } if date.parse::<LocalDate>().is_err() => {
            return Some("End date must be YYYY-MM-DD".to_owned());
        }
        _ => {}
    }
    validate_rule(&rrule(spec)).err().map(|e| e.message)
}

pub(crate) fn rule_words(spec: &RuleSpec) -> String {
    rule_text(&rrule(spec))
}

fn submit_rule(h: &mut dyn Host, dialog: Dialog, rule: RuleSpec) -> Cmd {
    let Dialog::Rule { target, .. } = dialog else {
        return Cmd::done();
    };
    if let Some(error) = rule_error(&rule) {
        h.ui_mut().dialog = Some(Dialog::Rule {
            target,
            rule,
            error: Some(error),
        });
        return Cmd::done();
    }
    let text = rrule(&rule);
    h.ui_mut().dialog = None;
    let pane = h.ui().focus.as_ref().map_or(Pane::Sources, |f| f.pane);
    match target {
        RuleTarget::Task(id) => {
            let before = screen::build(h);
            let (created, cmd) = commit_with(
                h,
                Some("Converted to a template".to_owned()),
                move |s, c| {
                    let created = ops::convert_to_template(s, c, id, &text)?;
                    Ok((created.id, created.writes))
                },
            );
            match created.and_then(|t| {
                h.space()
                    .and_then(|s| s.templates.get(&t).map(|tp| (t, s.home_section(&tp.home))))
            }) {
                Some((template, section)) => set_focus(
                    h,
                    Some(Focus {
                        row: row_ref(ListKey::Section(section), Item::Template(template)),
                        pane,
                    }),
                ),
                None => commands::repair(h, &before),
            }
            cmd
        }
        RuleTarget::Template(id) => {
            h.commit(
                None,
                Box::new(move |s, c| {
                    ops::update_template(
                        s,
                        c,
                        id,
                        TemplatePatch {
                            rule: Some(text.clone()),
                            ..TemplatePatch::default()
                        },
                    )
                }),
            )
            .1
        }
    }
}

// ───────────────────────────── the project form ─────────────────────────────

fn submit_project(h: &mut dyn Host, dialog: Dialog, form: ProjectForm) -> Cmd {
    let Dialog::Project {
        project, placement, ..
    } = dialog.clone()
    else {
        return Cmd::done();
    };
    let color = (!form.color.trim().is_empty()).then(|| form.color.trim().to_owned());
    let assignee = match form.default_assignee.trim() {
        "" => None,
        user => match user.parse::<Id>() {
            Ok(id) => Some(id),
            Err(_) => return keep(h, dialog, form, "Unknown member".to_owned()),
        },
    };
    match project {
        Some(id) => {
            let patch = ProjectPatch {
                title: Some(form.title.clone()),
                icon: Some(form.icon.trim().to_owned()),
                color: Some(color),
                default_assignee: Some(assignee),
            };
            let probe = patch.clone();
            if let Err(message) = edit::check(h, move |s, c| ops::update_project(s, c, id, probe)) {
                return keep(h, dialog, form, message);
            }
            h.ui_mut().dialog = None;
            h.commit(
                None,
                Box::new(move |s, c| ops::update_project(s, c, id, patch)),
            )
            .1
        }
        None => {
            let new = ops::NewProject {
                title: form.title.clone(),
                icon: form.icon.trim().to_owned(),
                color,
                placement: placement.unwrap_or(TreePlacement::Under {
                    parent: None,
                    last: true,
                }),
            };
            let probe = new.clone();
            if let Err(message) = edit::check(h, move |s, c| ops::create_project(s, c, probe)) {
                return keep(h, dialog, form, message);
            }
            h.ui_mut().dialog = None;
            let (created, cmd) = commit_with(h, None, move |s, c| {
                let created = ops::create_project(s, c, new)?;
                let mut writes = created.writes;
                if let Some(user) = assignee {
                    let space = s.applied(&writes);
                    writes.extend(ops::update_project(
                        &space,
                        c,
                        created.id,
                        ProjectPatch {
                            default_assignee: Some(Some(user)),
                            ..ProjectPatch::default()
                        },
                    )?);
                }
                Ok((created.id, writes))
            });
            if let Some(id) = created {
                select_source(h, Source::Project { id: id.to_string() });
            }
            cmd
        }
    }
}

/// `DialogVm::Project` has no error field: the form stays open and the
/// error shows as a toast.
fn keep(h: &mut dyn Host, dialog: Dialog, form: ProjectForm, message: String) -> Cmd {
    if let Dialog::Project {
        project, placement, ..
    } = dialog
    {
        h.ui_mut().dialog = Some(Dialog::Project {
            project,
            placement,
            form,
        });
    }
    h.toast(message);
    Cmd::done()
}

/// "Must do" or "Nice to do", for quick add.
pub(crate) fn nature_note(nature: iwilldo_domain::Nature) -> Option<String> {
    match nature {
        iwilldo_domain::Nature::Red => Some("Must do".to_owned()),
        iwilldo_domain::Nature::Green => Some("Nice to do".to_owned()),
        iwilldo_domain::Nature::Unknown => None,
    }
}

/// The quick-add preview of `text`, placed in the panes next.
pub(crate) fn capture_preview(h: &dyn Host, text: &str) -> Vec<String> {
    let Some(space) = h.space() else {
        return Vec::new();
    };
    if text.trim().is_empty() {
        return vec!["Type a task: title @today #project/section !r +stash".to_owned()];
    }
    let today = h.today();
    match iwilldo_domain::capture::parse_capture(text, today, space) {
        Err(e) => vec![e.message],
        Ok(c) => {
            let mut out = vec![format!("Task: {}", c.title)];
            // Without one typed, placing asks for it.
            if let Some(section) = c.section {
                out.push(format!("In: {}", format::home(space, section)));
            }
            if let Some(date) = c.date {
                out.push(format!("On: {}", format::row_day(date, today, false)));
            }
            out.extend(c.nature.and_then(nature_note));
            if c.stash {
                out.push("Stashed".to_owned());
            }
            out.extend(c.warnings);
            out
        }
    }
}
