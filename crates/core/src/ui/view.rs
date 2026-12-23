//! The whole view model. Everything is pre-formatted; shells lay it out.
//!
//! Rendering order within a day column: `list.rows` (todo, or the
//! placeholder), then `upcoming`, then `list.done` — the order focus moves
//! in. The sources pane: the entries, then `lists` in order.

use std::collections::BTreeMap;

use iwilldo_domain::query::{self, TreeKind};
use iwilldo_domain::recurrence::rule_text;
use iwilldo_domain::{Assignee, Creator, Id, LocalDate, SpaceData, TaskState};

use crate::event::{CommandId, ListRef, PlanMode, RowRef};
use crate::view_model::{
    ActionVm, ChipVm, ChoiceVm, DateChoiceVm, DayVm, DetailVm, DialogVm, EditKind, EditingVm,
    HelpGroupVm, LayoutVm, ListVm, NatureVm, OverlayVm, Phase, PlanVm, RowKind, RowVm, SelectionVm,
    SourceEntryVm, SourcesVm, TrashRowVm, ViewModel, WelcomeVm,
};

use super::Ui;
use super::capture::{self, Picks};
use super::dialogs::{self, COLORS, choices, rule_words};
use super::format;
use super::host::Host;
use super::placing;
use super::rows::{self, Item, ListKey, Row, TaskList, row_ref};
use super::screen::{self, Counts, Entry, ListModel, Screen};
use super::state::{ClipMode, Dialog, EditTarget, Overlay, Pane, RuleTarget};

struct Ctx<'a> {
    h: &'a dyn Host,
    space: &'a SpaceData,
    today: LocalDate,
    now: i64,
    ui: &'a Ui,
    screen: &'a Screen,
    /// (done, all) checklist items of each task and template that has any,
    /// by its id: counted once, not by a scan of every item per row.
    checklists: BTreeMap<Id, (usize, usize)>,
}

pub(crate) fn view(h: &dyn Host) -> ViewModel {
    let screen = screen::build(h);
    let ui = h.ui();
    let prefs = &screen.prefs;
    let zen = prefs.zen;
    let space_vm = h.space_vm();
    let layout = LayoutVm {
        sources_visible: prefs.sources_pane && !zen && !screen.capture_only,
        split: prefs.split,
        plan_share: prefs.arrangement.plan_share,
        sources_flow: prefs.arrangement.sources,
        plan_flow: prefs.arrangement.plan,
        sizes: prefs.sizes.clone(),
        detail_visible: prefs.detail_pane && !zen && !screen.capture_only,
        zen,
        mobile_tab: prefs.mobile_tab,
        select_mode: ui.select_mode,
    };
    let mut vm = ViewModel {
        phase: h.phase(),
        theme: h.theme_vm(),
        account: h.account_vm(),
        welcome: (h.phase() == Phase::Welcome).then(|| WelcomeVm {
            title: "Welcome to IWillDo".to_owned(),
            message: "Plan your week, together. Sign in to sync your spaces.".to_owned(),
            sign_in: "Sign in".to_owned(),
        }),
        space: space_vm,
        sources: SourcesVm {
            entries: Vec::new(),
            selected: screen.source.clone(),
            lists: Vec::new(),
            stash: None,
        },
        plan: PlanVm {
            mode: screen.plan_mode,
            title: String::new(),
            overdue: None,
            overdue_label: String::new(),
            days: Vec::new(),
        },
        detail: None,
        editing: editing_vm(h),
        dialog: None,
        placing: None,
        overlay: None,
        layout,
        selection: SelectionVm {
            focus: ui.focus.as_ref().map(|f| f.row.clone()),
            label: String::new(),
            count: 0,
            actions: Vec::new(),
            clipboard: None,
        },
        sync: h.sync_vm(),
        toast: h.toast_vm(),
        widget: h.widget_vm(),
    };
    if screen.capture_only {
        if vm.editing.is_none() {
            vm.editing = Some(EditingVm {
                kind: EditKind::Capture,
                row: row_ref(ListKey::Tree, Item::Placeholder),
                text: String::new(),
                multiline: false,
                placeholder: placeholder(h, EditKind::Capture).to_owned(),
                error: None,
                above: false,
            });
        }
        vm.dialog = Some(match &ui.dialog {
            Some(Dialog::Capture { text, picks }) => capture_vm(h, text, picks),
            _ => capture_vm(h, "", &Picks::default()),
        });
        return vm;
    }
    let Some(space) = h.space() else {
        vm.overlay = overlay_vm(h, None);
        return vm;
    };
    let c = Ctx {
        h,
        space,
        today: screen.today,
        now: h.now_ms(),
        ui,
        screen: &screen,
        checklists: checklist_counts(space),
    };
    let counts = screen::counts(space, c.today, &screen.filter());
    vm.sources.entries = screen
        .entries
        .iter()
        .map(|e| entry_vm(&c, e, &counts))
        .collect();
    vm.sources.lists = screen
        .source_lists
        .iter()
        .map(|l| list_vm(&c, l, Pane::Sources))
        .collect();
    vm.sources.stash = screen.stash.as_ref().map(|l| list_vm(&c, l, Pane::Sources));
    vm.plan = plan_vm(&c, &counts);
    vm.placing = ui.placing.as_ref().map(|p| placing::vm(p, &screen, space));
    if vm.layout.detail_visible {
        vm.detail = detail_vm(h, &c);
    }
    vm.dialog = h
        .data_confirm()
        .or_else(|| ui.dialog.as_ref().map(|d| dialog_vm(h, &c, d)));
    vm.overlay = overlay_vm(h, Some(&c));
    vm.selection = selection_vm(h, &c);
    vm
}

// ───────────────────────────── rows ─────────────────────────────

fn nature_vm(n: iwilldo_domain::Nature) -> NatureVm {
    match n {
        iwilldo_domain::Nature::Red => NatureVm::Red,
        iwilldo_domain::Nature::Green => NatureVm::Green,
        iwilldo_domain::Nature::Unknown => NatureVm::Unknown,
    }
}

fn assignee_chip(c: &Ctx, assignee: Assignee) -> Option<ChipVm> {
    match assignee {
        Assignee::User(user) => Some(c.h.member_chip(user)),
        Assignee::Unset | Assignee::Anyone => None,
    }
}

fn home_chip(space: &SpaceData, section: Id) -> ChipVm {
    let project = space.project_of_section(section);
    let label = format::home(space, section);
    let short = match project {
        Some(p) if !p.icon.is_empty() => p.icon.clone(),
        _ => label.chars().next().map(String::from).unwrap_or_default(),
    };
    ChipVm {
        label,
        short,
        color: project.and_then(|p| p.color.clone()),
    }
}

fn checklist_counts(space: &SpaceData) -> BTreeMap<Id, (usize, usize)> {
    let mut counts: BTreeMap<Id, (usize, usize)> = BTreeMap::new();
    for item in space.checklist.values() {
        let parent = item.parent.id();
        if rows::checklist_parent(space, parent) != Some(item.parent) {
            continue;
        }
        let (done, all) = counts.entry(parent).or_default();
        *done += usize::from(item.done);
        *all += 1;
    }
    counts
}

fn checklist_label(c: &Ctx, parent: Id) -> Option<String> {
    let (done, all) = c.checklists.get(&parent)?;
    Some(format!("{done}/{all}"))
}

fn placeholder_title(list: ListKey) -> &'static str {
    match list {
        ListKey::Day(_) => "Nothing planned",
        ListKey::Stash => "Nothing stashed",
        ListKey::Checklist(_) => "No items",
        _ => "No tasks",
    }
}

fn is_focused(c: &Ctx, row: &RowRef, pane: Pane) -> bool {
    c.ui.focus
        .as_ref()
        .is_some_and(|f| f.pane == pane && f.row == *row)
}

fn row_vm(c: &Ctx, list: ListKey, item: Item, pane: Pane) -> RowVm {
    let row = row_ref(list, item);
    let space = c.space;
    let mut vm = RowVm {
        title: String::new(),
        kind: RowKind::Placeholder,
        done: false,
        nature: NatureVm::Unknown,
        assignee: None,
        home: None,
        day: None,
        stashed: false,
        recurring: false,
        has_description: false,
        checklist: None,
        focused: is_focused(c, &row, pane),
        selected: c.ui.selection.contains(&row),
        cut: c
            .ui
            .clipboard
            .as_ref()
            .is_some_and(|clip| clip.mode == ClipMode::Cut && clip.rows.contains(&row)),
        draggable: false,
        row,
    };
    match item {
        Item::Task(id) => {
            let Some(t) = space.tasks.get(&id) else {
                return vm;
            };
            vm.title = t.title.clone();
            vm.kind = RowKind::Task;
            vm.done = t.state == TaskState::Done;
            vm.nature = nature_vm(t.nature);
            vm.assignee = assignee_chip(c, t.assignee);
            if list != ListKey::Section(space.home_section(&t.home)) {
                vm.home = Some(home_chip(space, space.home_section(&t.home)));
            }
            if !matches!(list, ListKey::Day(_)) {
                vm.day = t
                    .day
                    .as_ref()
                    .map(|d| format::row_day(d.date, c.today, vm.done));
            }
            vm.stashed = t.stash.is_some() && list != ListKey::Stash;
            vm.recurring = t.template.is_some();
            vm.has_description = !t.description.trim().is_empty();
            vm.checklist = checklist_label(c, id);
            vm.draggable = !matches!(list, ListKey::Search | ListKey::Trash);
        }
        Item::Template(id) => {
            let Some(t) = space.templates.get(&id) else {
                return vm;
            };
            vm.title = t.title.clone();
            vm.kind = RowKind::Template;
            vm.nature = nature_vm(t.nature);
            vm.assignee = assignee_chip(c, t.assignee);
            if list != ListKey::Section(space.home_section(&t.home)) {
                vm.home = Some(home_chip(space, space.home_section(&t.home)));
            }
            vm.recurring = true;
            vm.has_description = !t.description.trim().is_empty();
            vm.checklist = checklist_label(c, id);
            vm.draggable = true;
        }
        Item::Upcoming(template, _) => {
            let Some(t) = space.templates.get(&template) else {
                return vm;
            };
            vm.title = t.title.clone();
            vm.kind = RowKind::Upcoming;
            vm.nature = nature_vm(t.nature);
            vm.assignee = assignee_chip(c, screen::upcoming_assignee(space, template));
            vm.home = Some(home_chip(space, space.home_section(&t.home)));
            vm.recurring = true;
            vm.checklist = checklist_label(c, template);
        }
        Item::Checklist(id) => {
            let Some(item) = space.checklist.get(&id) else {
                return vm;
            };
            vm.title = item.text.clone();
            vm.kind = RowKind::ChecklistItem;
            vm.done = item.done;
            vm.draggable = true;
        }
        Item::Placeholder => {
            vm.title = placeholder_title(list).to_owned();
        }
        Item::Folder(_) | Item::Project(_) => {}
    }
    vm
}

fn todo_tasks(list: &ListModel) -> usize {
    list.todo
        .iter()
        .filter(|i| matches!(i, Item::Task(_)))
        .count()
}

fn list_vm(c: &Ctx, list: &ListModel, pane: Pane) -> ListVm {
    let space = c.space;
    let (title, subtitle) = match list.key {
        ListKey::Section(id) => {
            let title = match space.project_of_section(id) {
                Some(p) if p.inbox => p.title.clone(),
                _ => space
                    .sections
                    .get(&id)
                    .map(|s| s.title.clone())
                    .unwrap_or_default(),
            };
            (title, format::left(todo_tasks(list)))
        }
        ListKey::Day(date) => {
            let title = if date == c.today {
                "Today".to_owned()
            } else {
                format::day_label(date)
            };
            (title, format::left(todo_tasks(list)))
        }
        ListKey::Overdue => ("Overdue".to_owned(), format::tasks(list.todo.len())),
        ListKey::Stash => ("Stash".to_owned(), format::left(todo_tasks(list))),
        ListKey::Checklist(parent) => (
            "Checklist".to_owned(),
            checklist_label(c, parent).unwrap_or_default(),
        ),
        ListKey::Search | ListKey::Trash | ListKey::Tree => (String::new(), String::new()),
    };
    let mut rows: Vec<RowVm> = list
        .todo
        .iter()
        .map(|&i| row_vm(c, list.key, i, pane))
        .collect();
    if list.placeholder() {
        let mut slot = row_vm(c, list.key, Item::Placeholder, pane);
        // A day that shows something isn't "Nothing planned": the slot
        // stays, to add and drop on.
        let shows_done = !list.done.is_empty() && !list.folded;
        if matches!(list.key, ListKey::Day(_)) && (shows_done || !list.upcoming.is_empty()) {
            slot.title.clear();
        }
        rows.push(slot);
    }
    ListVm {
        list: rows::list_ref(list.key),
        title,
        subtitle,
        rows,
        done: list
            .done
            .iter()
            .map(|&i| row_vm(c, list.key, i, pane))
            .collect(),
        done_folded: list.folded,
        accepts_drops: matches!(
            list.key,
            ListKey::Section(_) | ListKey::Day(_) | ListKey::Stash | ListKey::Checklist(_)
        ),
        target: c.screen.target.list == Some(list.key),
    }
}

// ───────────────────────────── panes ─────────────────────────────

/// Folders sum the projects they hold.
fn folder_counts(space: &SpaceData, counts: &Counts) -> BTreeMap<Id, (usize, usize)> {
    let mut out: BTreeMap<Id, (usize, usize)> = BTreeMap::new();
    let mut stack: Vec<(u32, Id)> = Vec::new();
    for node in query::tree(space) {
        while stack.last().is_some_and(|&(d, _)| d >= node.depth) {
            stack.pop();
        }
        if node.kind == TreeKind::Project
            && let Some(&(todo, overdue)) = counts.projects.get(&node.id)
        {
            for (_, ancestor) in &stack {
                if space.folders.contains_key(ancestor) {
                    let entry = out.entry(*ancestor).or_default();
                    entry.0 += todo;
                    entry.1 += overdue;
                }
            }
        }
        stack.push((node.depth, node.id));
    }
    out
}

fn entry_vm(c: &Ctx, entry: &Entry, counts: &Counts) -> SourceEntryVm {
    let space = c.space;
    let row = entry.row_ref();
    let (title, icon, color, is_folder, (todo, overdue)) = match entry.row {
        Row::StashEntry => (
            "Stash".to_owned(),
            String::new(),
            None,
            false,
            (counts.stash, 0),
        ),
        Row::Project(id) => {
            let p = &space.projects[&id];
            (
                p.title.clone(),
                p.icon.clone(),
                p.color.clone(),
                false,
                counts.projects.get(&id).copied().unwrap_or_default(),
            )
        }
        Row::Folder(id) => (
            space.folders[&id].title.clone(),
            String::new(),
            None,
            true,
            folder_counts(space, counts)
                .get(&id)
                .copied()
                .unwrap_or_default(),
        ),
        _ => (String::new(), String::new(), None, false, (0, 0)),
    };
    SourceEntryVm {
        focused: is_focused(c, &row, Pane::Sources),
        selected: entry.source.as_ref() == Some(&c.screen.source),
        row,
        source: entry.source.clone(),
        title,
        icon,
        color,
        depth: entry.depth,
        is_folder,
        expanded: entry.expanded,
        has_children: entry.has_children,
        count: format::count(todo),
        overdue: format::count(overdue),
        draggable: match entry.row {
            Row::StashEntry => false,
            Row::Project(id) => space.projects.get(&id).is_some_and(|p| !p.inbox),
            _ => true,
        },
        target: c.screen.target.entry == Some(entry.row),
    }
}

fn plan_vm(c: &Ctx, counts: &Counts) -> PlanVm {
    let screen = c.screen;
    let title = match (
        screen.plan_mode,
        screen.plan_days.first(),
        screen.plan_days.last(),
    ) {
        (PlanMode::Today, Some(day), _) => format!("Today, {}", format::day_month(day.date)),
        (PlanMode::Month, _, _) => screen
            .plan_days
            .iter()
            .find(|d| d.in_period)
            .map(|d| format::month_title(d.date))
            .unwrap_or_default(),
        (_, Some(first), Some(last)) => format::range_title(first.date, last.date),
        _ => String::new(),
    };
    PlanVm {
        mode: screen.plan_mode,
        title,
        overdue: screen.overdue.as_ref().map(|l| list_vm(c, l, Pane::Plan)),
        overdue_label: format::overdue(counts.overdue),
        days: screen
            .plan_days
            .iter()
            .map(|day| DayVm {
                date: day.date.to_string(),
                label: format::day_label(day.date),
                long_label: format::long_label(day.date),
                is_today: day.date == c.today,
                is_past: day.date < c.today,
                in_period: day.in_period,
                list: list_vm(c, &day.list, Pane::Plan),
                upcoming: day
                    .list
                    .upcoming
                    .iter()
                    .map(|&i| row_vm(c, day.list.key, i, Pane::Plan))
                    .collect(),
            })
            .collect(),
    }
}

fn action(command: CommandId, label: &str, enabled: bool) -> ActionVm {
    ActionVm {
        command,
        label: label.to_owned(),
        hint: format::hint(command),
        enabled,
    }
}

fn created(c: &Ctx, at: i64, by: Creator) -> String {
    let date = format::short_date(c.h.local_date(at), c.today);
    let who = by
        .user
        .filter(|u| c.space.profiles.iter().any(|p| p.user == *u))
        .map(|u| c.h.member_chip(u).label);
    let agent = by.agent.and_then(|a| {
        c.space
            .agents
            .iter()
            .find(|p| p.agent == a)
            .map(|p| p.name.clone())
    });
    match (who, agent) {
        (Some(who), Some(agent)) => format!("Created by {who} via {agent} · {date}"),
        (Some(who), None) => format!("Created by {who} · {date}"),
        (None, Some(agent)) => format!("Created via {agent} · {date}"),
        (None, None) => format!("Created {date}"),
    }
}

fn detail_vm(h: &dyn Host, c: &Ctx) -> Option<DetailVm> {
    use CommandId::*;
    let row = c.screen.detail.clone()?;
    let space = c.space;
    let shared = space.members.len() > 1;
    let checklist = c
        .screen
        .checklist
        .as_ref()
        .map(|l| list_vm(c, l, Pane::Detail));
    let empty_checklist = |parent: Id| ListVm {
        list: ListRef::Checklist {
            parent: parent.to_string(),
        },
        title: "Checklist".to_owned(),
        subtitle: String::new(),
        rows: Vec::new(),
        done: Vec::new(),
        done_folded: false,
        accepts_drops: false,
        target: false,
    };
    let _ = h;
    // The one it has already is disabled.
    let nature = |command: CommandId, now: iwilldo_domain::Nature| {
        let sets = match command {
            NatureRed => iwilldo_domain::Nature::Red,
            NatureGreen => iwilldo_domain::Nature::Green,
            _ => iwilldo_domain::Nature::Unknown,
        };
        action(command, format::label(command), now != sets)
    };
    Some(match rows::parse(&row)? {
        Row::Task { id, .. } => {
            let t = space.tasks.get(&id)?;
            let done = t.state == TaskState::Done;
            DetailVm {
                kind: RowKind::Task,
                title: t.title.clone(),
                description: t.description.clone(),
                done,
                nature: nature_vm(t.nature),
                assignee: assignee_chip(c, t.assignee),
                home: format::home(space, space.home_section(&t.home)),
                day: t
                    .day
                    .as_ref()
                    .map(|d| format::row_day(d.date, c.today, done)),
                stashed: t.stash.is_some(),
                recurrence: t
                    .template
                    .and_then(|l| space.templates.get(&l.template))
                    .map(|tp| rule_text(&tp.rule)),
                checklist: checklist.unwrap_or_else(|| empty_checklist(id)),
                created: created(c, t.created_at, t.created_by),
                actions: vec![
                    action(
                        ToggleDone,
                        if done { "Mark as todo" } else { "Mark as done" },
                        true,
                    ),
                    nature(NatureRed, t.nature),
                    nature(NatureGreen, t.nature),
                    nature(NatureUnknown, t.nature),
                    action(PickDate, "Schedule date", true),
                    action(ScheduleToday, "Schedule today", true),
                    action(Unschedule, "Reset schedule", t.day.is_some()),
                    action(Stash, "Stash", !done && t.stash.is_none()),
                    action(MoveToProject, "Move to project", true),
                    action(Assign, "Assign to…", shared),
                    action(EditDescription, "Edit description", true),
                    action(AddChecklistItem, "Add checklist item", true),
                    action(
                        ConvertToTemplate,
                        "Convert to template",
                        t.template.is_none(),
                    ),
                    action(Trash, "Move to trash", true),
                ],
                row,
            }
        }
        Row::Template(id) => {
            let t = space.templates.get(&id)?;
            DetailVm {
                kind: RowKind::Template,
                title: t.title.clone(),
                description: t.description.clone(),
                done: false,
                nature: nature_vm(t.nature),
                assignee: assignee_chip(c, t.assignee),
                home: format::home(space, space.home_section(&t.home)),
                day: None,
                stashed: false,
                recurrence: Some(rule_text(&t.rule)),
                checklist: checklist.unwrap_or_else(|| empty_checklist(id)),
                created: created(c, t.created_at, t.created_by),
                actions: vec![
                    nature(NatureRed, t.nature),
                    nature(NatureGreen, t.nature),
                    nature(NatureUnknown, t.nature),
                    action(ConvertToTemplate, "Edit repeat…", true),
                    action(MoveToProject, "Move to project", true),
                    action(Assign, "Assign to…", shared),
                    action(EditDescription, "Edit description", true),
                    action(AddChecklistItem, "Add checklist item", true),
                    action(RemoveFromList, "Delete template", true),
                ],
                row,
            }
        }
        Row::Upcoming { template, date } => {
            let t = space.templates.get(&template)?;
            DetailVm {
                kind: RowKind::Upcoming,
                title: t.title.clone(),
                description: String::new(),
                done: false,
                nature: nature_vm(t.nature),
                assignee: assignee_chip(c, screen::upcoming_assignee(space, template)),
                home: format::home(space, space.home_section(&t.home)),
                day: Some(format::row_day(date, c.today, false)),
                stashed: false,
                recurrence: Some(rule_text(&t.rule)),
                checklist: ListVm {
                    rows: query::checklist(
                        space,
                        iwilldo_domain::ChecklistParent::Template(template),
                    )
                    .into_iter()
                    .map(|i| {
                        let mut vm = row_vm(
                            c,
                            ListKey::Checklist(template),
                            Item::Checklist(i),
                            Pane::Detail,
                        );
                        vm.done = false;
                        vm.draggable = false;
                        vm.focused = false;
                        vm
                    })
                    .collect(),
                    ..empty_checklist(template)
                },
                created: created(c, t.created_at, t.created_by),
                actions: vec![action(Open, "Go to template", true)],
                row,
            }
        }
        _ => return None,
    })
}

// ───────────────────────────── editor and dialogs ─────────────────────────────

fn placeholder(h: &dyn Host, kind: EditKind) -> &'static str {
    match kind {
        EditKind::Title => "Title",
        EditKind::NewTask => "New task",
        EditKind::Description => "Description (Markdown)",
        EditKind::ChecklistItem | EditKind::NewChecklistItem => "Checklist item",
        EditKind::TreeTitle => "Name",
        EditKind::NewSection => "Section name",
        EditKind::NewFolder => "Folder name",
        EditKind::NewProject => "Project name",
        EditKind::Capture if capture::available(h) => "What needs doing?",
        EditKind::Capture => "Task @today #project/section !r +stash",
    }
}

fn editing_vm(h: &dyn Host) -> Option<EditingVm> {
    let e = h.ui().editing.as_ref()?;
    Some(EditingVm {
        kind: e.kind,
        row: e.row.clone(),
        text: e.text.clone(),
        multiline: matches!(
            e.target,
            EditTarget::TaskDescription(_) | EditTarget::TemplateDescription(_)
        ),
        placeholder: placeholder(h, e.kind).to_owned(),
        error: e.error.clone(),
        above: matches!(
            &e.target,
            EditTarget::NewTask(at) if matches!(at.position, iwilldo_domain::ops::Position::Before(_))
        ),
    })
}

fn choice_vms(h: &dyn Host, dialog: &Dialog) -> Vec<ChoiceVm> {
    choices(h, dialog)
        .into_iter()
        .map(|c| ChoiceVm {
            id: match &c.action {
                dialogs::Action::Assign(iwilldo_domain::Assignee::User(user)) => user.to_string(),
                _ => String::new(),
            },
            command: match &c.action {
                dialogs::Action::Command(command) => Some(*command),
                _ => None,
            },
            label: c.label,
            detail: c.detail,
            icon: c.icon,
            color: c.color,
            enabled: c.enabled,
            checked: c.checked,
            hint: c.hint,
        })
        .collect()
}

pub(crate) fn quick_dates(today: LocalDate) -> Vec<DateChoiceVm> {
    let choice = |label: &str, date: LocalDate| DateChoiceVm {
        label: label.to_owned(),
        date: date.to_string(),
        detail: format::day_month(date),
    };
    let mut out = vec![
        choice("Today", today),
        choice("Tomorrow", today.add_days(1)),
    ];
    let next_monday = today.monday().add_days(7);
    let mut date = today.add_days(2);
    while date < next_monday {
        out.push(choice(format::weekday_long(date.weekday()), date));
        date = date.add_days(1);
    }
    if next_monday != today.add_days(1) {
        out.push(choice("Next Monday", next_monday));
    }
    out
}

fn dialog_vm(h: &dyn Host, c: &Ctx, dialog: &Dialog) -> DialogVm {
    let space = c.space;
    let choose = |title: String, filter: Option<String>| DialogVm::Choose {
        title,
        filter,
        choices: choice_vms(h, dialog),
        highlighted: dialogs::highlighted(dialog),
    };
    match dialog {
        Dialog::Date { rows, error, .. } => {
            let ids = super::commands::task_ids(rows);
            let selected = match ids.as_slice() {
                [id] => space
                    .tasks
                    .get(id)
                    .and_then(|t| t.day.as_ref())
                    .map(|d| d.date),
                _ => None,
            };
            DialogVm::Date {
                title: if ids.len() > 1 {
                    format!("Schedule {}", format::tasks(ids.len()))
                } else {
                    "Schedule".to_owned()
                },
                selected: selected.map(|d| d.to_string()),
                selected_label: selected.map(format::day_month).unwrap_or_default(),
                today: c.today.to_string(),
                quick: quick_dates(c.today),
                error: error.clone(),
            }
        }
        Dialog::Projects { filter, .. } => {
            choose("Move to project".to_owned(), Some(filter.clone()))
        }
        Dialog::TreeParent { filter, .. } => choose("Move to…".to_owned(), Some(filter.clone())),
        Dialog::Actions { rows, .. } => {
            let title = match rows.as_slice() {
                [row] => row_title(space, row),
                _ => format::plural(rows.len(), "item", "items"),
            };
            choose(title, None)
        }
        Dialog::Assignee { .. } => choose("Assign to".to_owned(), None),
        Dialog::Sheet { row, .. } => choose(row_title(space, row), None),
        Dialog::Rule {
            target,
            rule,
            error,
        } => DialogVm::Rule {
            title: match target {
                RuleTarget::Task(_) => "Convert to template".to_owned(),
                RuleTarget::Template(_) => "Repeat".to_owned(),
            },
            rule: rule.clone(),
            text: error.clone().unwrap_or_else(|| rule_words(rule)),
            error: error.clone(),
        },
        Dialog::Project { project, form, .. } => DialogVm::Project {
            title: match project.and_then(|id| space.projects.get(&id)) {
                Some(p) => format!("Edit “{}”", p.title),
                None => "New project".to_owned(),
            },
            unassigned: format::ANYONE.to_owned(),
            form: form.clone(),
            colors: COLORS.iter().map(|c| (*c).to_owned()).collect(),
            members: space
                .members
                .iter()
                .map(|m| {
                    let profile = space.profiles.iter().find(|p| p.user == m.user);
                    ChoiceVm {
                        label: h.member_chip(m.user).label,
                        detail: profile.map(|p| p.email.clone()).unwrap_or_default(),
                        icon: String::new(),
                        color: profile.and_then(|p| p.color.clone()),
                        enabled: true,
                        checked: form.default_assignee == m.user.to_string(),
                        id: m.user.to_string(),
                        command: None,
                        hint: String::new(),
                    }
                })
                .collect(),
        },
        Dialog::Confirm(request) => DialogVm::Confirm {
            title: request.title.clone(),
            message: request.message.clone(),
            confirm: request.confirm.clone(),
            destructive: request.destructive,
        },
        Dialog::Capture { text, picks } => capture_vm(h, text, picks),
    }
}

/// Quick add: the sheet, or only the preview where placing comes next.
fn capture_vm(h: &dyn Host, text: &str, picks: &Picks) -> DialogVm {
    if capture::available(h) {
        DialogVm::Capture {
            preview: capture::preview(h, text, picks),
            sheet: capture::sheet(h, text, picks),
        }
    } else {
        DialogVm::Capture {
            preview: dialogs::capture_preview(h, text),
            sheet: None,
        }
    }
}

fn row_title(space: &SpaceData, row: &RowRef) -> String {
    match rows::parse(row) {
        Some(Row::Task { id, .. }) => space.tasks.get(&id).map(|t| t.title.clone()),
        Some(Row::Template(id)) => space.templates.get(&id).map(|t| t.title.clone()),
        Some(Row::Upcoming { template, .. }) => {
            space.templates.get(&template).map(|t| t.title.clone())
        }
        Some(Row::Checklist { id, .. }) => space.checklist.get(&id).map(|c| c.text.clone()),
        Some(Row::Project(id)) => space.projects.get(&id).map(|p| p.title.clone()),
        Some(Row::Folder(id)) => space.folders.get(&id).map(|f| f.title.clone()),
        Some(Row::StashEntry) => Some("Stash".to_owned()),
        Some(Row::Placeholder(_)) | None => None,
    }
    .unwrap_or_default()
}

// ───────────────────────────── overlays ─────────────────────────────

fn overlay_vm(h: &dyn Host, c: Option<&Ctx>) -> Option<OverlayVm> {
    let overlay = h.ui().overlay.as_ref()?;
    Some(match overlay {
        Overlay::Settings => OverlayVm::Settings(h.settings_vm()),
        Overlay::Help => OverlayVm::Help {
            groups: help_groups(),
        },
        Overlay::Search { query, more, .. } => {
            let results: Vec<RowVm> = match c {
                Some(c) => c
                    .screen
                    .overlay_rows
                    .iter()
                    .filter_map(|r| rows::item(&r.item))
                    .map(|i| row_vm(c, ListKey::Search, i, Pane::Overlay))
                    .collect(),
                None => Vec::new(),
            };
            let note = if query.trim().is_empty() {
                String::new()
            } else if results.is_empty() {
                "No matches.".to_owned()
            } else if *more {
                "There may be more matches…".to_owned()
            } else {
                String::new()
            };
            OverlayVm::Search {
                query: query.clone(),
                results,
                note,
            }
        }
        Overlay::Trash => {
            let rows: Vec<TrashRowVm> = match c {
                Some(c) => c
                    .screen
                    .overlay_rows
                    .iter()
                    .filter_map(|r| {
                        let id = rows::parse(r)?.task()?;
                        let t = c.space.tasks.get(&id)?;
                        Some(TrashRowVm {
                            row: r.clone(),
                            title: t.title.clone(),
                            done: t.state == TaskState::Done,
                            subtitle: format::trashed(
                                c.h.local_date(t.trashed_at.unwrap_or(c.now)),
                                c.today,
                            ),
                            home: Some(home_chip(c.space, c.space.home_section(&t.home))),
                            focused: is_focused(c, r, Pane::Overlay),
                            selected: c.ui.selection.contains(r),
                        })
                    })
                    .collect(),
                None => Vec::new(),
            };
            let note = if rows.is_empty() {
                "The trash is empty.".to_owned()
            } else {
                "Tasks in the trash are deleted forever after 30 days.".to_owned()
            };
            OverlayVm::Trash { rows, note }
        }
    })
}

/// `CommandId::ALL`, grouped (help order).
pub(crate) fn help_groups() -> Vec<HelpGroupVm> {
    use CommandId::*;
    let groups: [(&str, CommandId, CommandId); 8] = [
        ("Focus and selection", FocusDown, Open),
        ("Move", MoveDown, MoveRight),
        ("Create and edit", NewBelow, QuickAdd),
        ("Task", ToggleDone, NatureUnknown),
        ("Plan", PickDate, RollOverdue),
        ("Remove", RemoveFromList, RestoreFromTrash),
        ("Clipboard and history", Copy, Redo),
        ("Views", Search, ToggleDoneFold),
    ];
    let all = CommandId::ALL;
    groups
        .iter()
        .map(|&(title, first, last)| {
            let from = all.iter().position(|&c| c == first).expect("in ALL");
            let to = all.iter().position(|&c| c == last).expect("in ALL");
            HelpGroupVm {
                title: title.to_owned(),
                commands: all[from..=to]
                    .iter()
                    .map(|&c| action(c, format::label(c), true))
                    .collect(),
            }
        })
        .collect()
}

// ───────────────────────────── selection ─────────────────────────────

fn selection_vm(h: &dyn Host, c: &Ctx) -> SelectionVm {
    use CommandId::*;
    let ui = c.ui;
    let rows: Vec<RowRef> = ui
        .selection
        .iter()
        .filter(|r| c.screen.contains(r))
        .cloned()
        .collect();
    let count = rows.len();
    let space = c.space;
    let tasks: Vec<&iwilldo_domain::Task> = super::commands::task_ids(&rows)
        .iter()
        .filter_map(|id| space.tasks.get(id))
        .collect();
    let trash = rows.iter().any(|r| {
        matches!(
            rows::parse(r),
            Some(Row::Task {
                at: TaskList::Trash,
                ..
            })
        )
    });
    let actions = if count == 0 {
        Vec::new()
    } else if trash {
        vec![
            action(RestoreFromTrash, "Restore", true),
            action(RemoveFromList, "Delete forever", true),
        ]
    } else {
        let any_task = !tasks.is_empty();
        let shared = space.members.len() > 1;
        vec![
            action(ToggleDone, "Toggle done", any_task),
            action(PickDate, "Schedule date", any_task),
            action(ScheduleToday, "Schedule today", any_task),
            action(
                Unschedule,
                "Reset schedule",
                tasks.iter().any(|t| t.day.is_some()),
            ),
            action(
                Stash,
                "Stash",
                tasks
                    .iter()
                    .any(|t| t.state == TaskState::Todo && t.stash.is_none()),
            ),
            action(MoveToProject, "Move to project", true),
            action(Assign, "Assign to…", shared),
            action(NatureRed, "Must do", true),
            action(NatureGreen, "Nice to do", true),
            action(Copy, "Copy", true),
            action(Cut, "Cut", true),
            action(RemoveFromList, format::remove_label(&rows), true),
            action(Trash, "Move to trash", any_task),
        ]
    };
    let mut actions = actions;
    if ui.clipboard.is_some() {
        // Where it lands: docs/core.md (after the focused row, else the
        // list in view).
        actions.push(action(Paste, "Paste", true));
    }
    let _ = h;
    SelectionVm {
        focus: ui.focus.as_ref().map(|f| f.row.clone()),
        label: if count == 0 {
            String::new()
        } else {
            format!("{count} selected")
        },
        count: count as u32,
        actions,
        clipboard: ui.clipboard.as_ref().map(|clip| {
            let n = clip.rows.len();
            match clip.mode {
                ClipMode::Copy => format!("{n} copied"),
                ClipMode::Cut => format!("{n} cut"),
            }
        }),
    }
}
