//! Quick add (docs/layout.md §Quick add): the name, then a target moved
//! over the lists, then the new task focused where it went.

use super::*;
use crate::event::{
    CommandId::*, DialogEvent, EditEvent, Flow, NavEvent, PlanMode, PointerEvent, Source,
};
use crate::ui::rows::{list_ref, stash_entry_id};
use crate::view_model::{DialogVm, EditKind};

fn name(fake: &mut Fake, text: &str) {
    fake.command(QuickAdd);
    fake.send(Event::Edit(EditEvent::Submit {
        text: text.to_owned(),
    }));
}

fn home(s: &Standard) -> Source {
    Source::Project {
        id: s.home.to_string(),
    }
}

/// Home selected, "Buy paint" named.
fn placing() -> (Fake, Standard) {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    name(&mut fake, "Buy paint");
    (fake, s)
}

fn found(fake: &Fake, title: &str) -> Option<iwilldo_domain::Task> {
    let tasks = &fake.space().tasks;
    tasks.values().find(|t| t.title == title).cloned()
}

fn added(fake: &Fake) -> iwilldo_domain::Task {
    found(fake, "Buy paint").expect("added")
}

/// The titles of the target list and entry, and the destination.
fn target(fake: &Fake) -> (Option<String>, Option<String>, String) {
    let vm = fake.view();
    let lists = vm.sources.lists.iter().chain(&vm.sources.stash);
    let mut lists = lists.filter(|l| l.target).map(|l| l.title.clone());
    let list = lists.next();
    assert_eq!(lists.next(), None, "one target list");
    let mut entries = vm.sources.entries.iter().filter(|e| e.target);
    let entry = entries.next().map(|e| e.title.clone());
    assert!(entries.next().is_none(), "one target entry");
    let placing = vm.placing.expect("placing");
    assert_eq!(placing.title, "Buy paint");
    (list, entry, placing.destination)
}

fn on(list: &str, destination: &str) -> (Option<String>, Option<String>, String) {
    (Some(list.to_owned()), None, destination.to_owned())
}

fn in_tree(
    list: Option<&str>,
    entry: &str,
    destination: &str,
) -> (Option<String>, Option<String>, String) {
    (
        list.map(str::to_owned),
        Some(entry.to_owned()),
        destination.to_owned(),
    )
}

#[test]
fn a_name_goes_on_to_placing_and_enter_puts_it_in_the_first_list() {
    let (mut fake, s) = placing();
    let vm = fake.view();
    assert!(vm.editing.is_none() && vm.dialog.is_none());
    assert_eq!(target(&fake), on("Week", "Home › Week"));
    assert!(found(&fake, "Buy paint").is_none(), "not added yet");
    fake.command(Open);
    let task = added(&fake);
    assert_eq!(task.home.section, s.home_week);
    assert!(task.day.is_none() && task.stash.is_none());
    // the end of the list, focused, one undo
    let view = iwilldo_domain::query::section_items(fake.space(), s.home_week);
    assert_eq!(
        view.todo.last(),
        Some(&iwilldo_domain::query::SectionItem::Task(task.id))
    );
    assert_eq!(fake.focused(), Some(section_row(s.home_week, task.id)));
    assert!(fake.view().placing.is_none());
    assert_eq!(fake.toasts.last().unwrap(), "Added “Buy paint”");
    fake.command(Undo);
    assert!(found(&fake, "Buy paint").is_none());
}

#[test]
fn an_empty_name_stays() {
    let (w, _) = standard();
    let mut fake = w.host();
    name(&mut fake, "@today");
    let vm = fake.view();
    assert!(vm.placing.is_none());
    assert_eq!(
        vm.editing.unwrap().error.as_deref(),
        Some("Title can't be empty")
    );
}

#[test]
fn the_target_follows_the_layout_of_the_lists() {
    // Across: the lists side by side, then the stash column
    let (mut fake, _) = placing();
    fake.commands(&[FocusDown, FocusUp]);
    assert_eq!(target(&fake), on("Week", "Home › Week"));
    fake.command(FocusRight);
    assert_eq!(target(&fake), on("Month", "Home › Month"));
    fake.commands(&[FocusRight, FocusRight, FocusRight, FocusRight]);
    let last = target(&fake);
    fake.command(FocusRight);
    assert_eq!(target(&fake), last, "the plan has no targets");
    fake.command(Escape);
    fake.command(Escape);

    // Down: one column
    fake.command(RotateSources);
    name(&mut fake, "Buy paint");
    fake.command(FocusRight);
    assert_eq!(target(&fake), on("Week", "Home › Week"));
    fake.command(FocusDown);
    assert_eq!(target(&fake), on("Month", "Home › Month"));
    fake.command(FocusUp);
    assert_eq!(target(&fake), on("Week", "Home › Week"));
    assert_eq!(
        fake.view().layout.sources_flow,
        Flow::Down,
        "the layout stays"
    );
}

#[test]
fn the_open_stash_is_a_target() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    fake.commands(&[ToggleStash, RotateSources]);
    name(&mut fake, "Buy paint");
    fake.command(FocusRight);
    assert_eq!(target(&fake), on("Stash", "Stash"));
    fake.command(FocusLeft);
    assert_eq!(target(&fake), on("Week", "Home › Week"));
    fake.commands(&[FocusRight, Open]);
    let task = added(&fake);
    assert_eq!(task.home.section, fake_inbox(&fake));
    assert!(task.stash.is_some());
    assert_eq!(fake.focused(), Some(stash_row(task.id)));
    // beside the project still
    assert_eq!(fake.view().sources.selected, home(&s));
}

fn fake_inbox(fake: &Fake) -> Id {
    iwilldo_domain::ids::inbox_section_id(fake.space().id)
}

#[test]
fn the_tree_shows_each_entry_as_the_target_passes() {
    let (mut fake, s) = placing();
    fake.command(FocusLeft);
    assert_eq!(target(&fake), in_tree(Some("Week"), "Home", "Home › Week"));
    fake.command(FocusLeft);
    assert_eq!(target(&fake).1.as_deref(), Some("Home"));
    fake.command(FocusDown);
    assert_eq!(target(&fake), in_tree(Some("Week"), "Work", "Work › Week"));
    let vm = fake.view();
    assert_eq!(
        vm.sources.selected,
        Source::Project {
            id: s.work.to_string()
        }
    );
    // back into its lists
    fake.commands(&[FocusRight, FocusRight]);
    assert_eq!(target(&fake), on("Month", "Work › Month"));
    fake.commands(&[FocusLeft, FocusLeft, FocusUp, FocusUp, FocusUp]);
    assert_eq!(target(&fake), in_tree(Some("Stash"), "Stash", "Stash"));
    fake.command(FocusUp);
    assert_eq!(target(&fake), in_tree(Some("Inbox"), "Inbox", "Inbox"));
    fake.command(FocusUp);
    assert_eq!(target(&fake).1.as_deref(), Some("Inbox"));
    // Enter on an entry: its first list, now the selected source
    fake.commands(&[FocusDown, FocusDown, FocusDown, FocusDown, Open]);
    let task = added(&fake);
    assert_eq!(task.home.section, s.work_week);
    assert_eq!(fake.focused(), Some(section_row(s.work_week, task.id)));
}

#[test]
fn a_folder_folds_and_has_no_list() {
    let (mut fake, s) = placing();
    fake.commands(&[FocusLeft, FocusUp]);
    assert_eq!(target(&fake), in_tree(None, "Areas", ""));
    let expanded = |fake: &Fake| {
        let entries = fake.view().sources.entries;
        entries
            .iter()
            .find(|e| e.title == "Areas")
            .unwrap()
            .expanded
    };
    fake.command(FocusRight);
    assert!(expanded(&fake));
    fake.command(FocusLeft);
    assert!(!expanded(&fake));
    fake.command(FocusLeft);
    assert!(!expanded(&fake));
    fake.command(FocusRight);
    assert!(expanded(&fake));
    fake.command(Open);
    assert!(!expanded(&fake));
    assert!(found(&fake, "Buy paint").is_none());
    // the project inside is folded away: its folder stands for it
    fake.command(FocusDown);
    fake.command(FocusUp);
    assert_eq!(target(&fake).1.as_deref(), Some("Areas"));
    // t from a folder: the Inbox, today
    fake.command(ScheduleToday);
    let task = added(&fake);
    assert_eq!(task.home.section, fake_inbox(&fake));
    assert_eq!(task.day.unwrap().date, fake.today);
    let _ = s;
}

#[test]
fn left_of_a_folded_away_project_is_its_folder() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    fake.send(Event::Pointer(PointerEvent::ToggleExpanded {
        id: s.areas.to_string(),
    }));
    name(&mut fake, "Buy paint");
    fake.command(FocusLeft);
    assert_eq!(target(&fake), in_tree(None, "Areas", ""));
}

#[test]
fn t_puts_it_on_today_too_and_focuses_it_there() {
    let (mut fake, s) = placing();
    fake.commands(&[FocusRight, ScheduleToday]);
    let task = added(&fake);
    assert_ne!(task.home.section, s.home_week);
    assert_eq!(task.day.as_ref().unwrap().date, fake.today);
    // after today's last task
    let plan = iwilldo_domain::query::plan(fake.space(), fake.today, 1);
    assert_eq!(plan[0].list.todo.last(), Some(&task.id));
    assert_eq!(fake.focused(), Some(day_row(fake.today, task.id)));
}

#[test]
fn t_from_the_stash_goes_to_the_inbox() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.source(Source::Stash);
    name(&mut fake, "Buy paint");
    assert_eq!(target(&fake), on("Stash", "Stash"));
    fake.command(ScheduleToday);
    let task = added(&fake);
    assert_eq!(task.home.section, fake_inbox(&fake));
    assert!(task.stash.is_none() && task.day.is_some());
}

#[test]
fn t_focuses_the_list_when_the_plan_does_not_show_today() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    fake.plan(PlanMode::Week);
    fake.command(NextWeek);
    name(&mut fake, "Buy paint");
    fake.command(ScheduleToday);
    let task = added(&fake);
    assert!(task.day.is_some());
    assert_eq!(fake.focused(), Some(section_row(s.home_week, task.id)));
}

#[test]
fn a_typed_section_is_the_first_target_and_a_typed_day_is_kept() {
    let (w, s) = standard();
    let mut fake = w.host();
    name(&mut fake, "Buy paint @tomorrow #home/month !r");
    assert_eq!(target(&fake), on("Month", "Home › Month"));
    fake.commands(&[FocusLeft, FocusLeft, Open]);
    let task = added(&fake);
    assert_eq!(task.home.section, s.home_week);
    assert_eq!(task.day.unwrap().date, fake.today.add_days(1));
    assert_eq!(task.nature, Nature::Red);
    // it went to the list, so the focus did too
    assert_eq!(fake.focused(), Some(section_row(s.home_week, task.id)));
    assert_eq!(fake.view().sources.selected, home(&s));
}

#[test]
fn escape_goes_back_to_the_name_then_cancels() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    name(&mut fake, "Buy paint @tomorrow");
    fake.commands(&[FocusLeft, FocusDown]);
    fake.command(Escape);
    let vm = fake.view();
    assert!(vm.placing.is_none());
    let editing = vm.editing.unwrap();
    assert_eq!(editing.kind, EditKind::Capture);
    assert_eq!(editing.text, "Buy paint @tomorrow");
    assert!(matches!(vm.dialog, Some(DialogVm::Capture { .. })));
    assert_eq!(vm.sources.selected, home(&s), "as before");
    fake.command(Escape);
    let vm = fake.view();
    assert!(vm.editing.is_none() && vm.dialog.is_none() && vm.placing.is_none());
    assert_eq!(vm.sources.selected, home(&s));
    assert!(found(&fake, "Buy paint").is_none());
    // system back does the same
    name(&mut fake, "Buy paint");
    fake.send(Event::Nav(NavEvent::Back));
    assert!(fake.view().editing.is_some());
}

#[test]
fn a_hidden_left_side_opens_for_the_duration() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    fake.commands(&[ToggleSources, ToggleZen]);
    name(&mut fake, "Buy paint");
    let layout = fake.view().layout;
    assert!(layout.sources_visible && !layout.zen);
    fake.commands(&[Escape, Escape]);
    let layout = fake.view().layout;
    assert!(!layout.sources_visible && layout.zen);
    // focused on the plan, it stays hidden
    name(&mut fake, "Buy paint");
    fake.command(ScheduleToday);
    assert!(!fake.view().layout.sources_visible);
    // focused in its list, the list has to show
    name(&mut fake, "Buy paint");
    fake.command(Open);
    let vm = fake.view();
    assert!(vm.layout.sources_visible && !vm.layout.zen);
    assert!(vm.sources.lists[0].rows.iter().any(|r| r.focused));
}

#[test]
fn clicks_place_on_lists_days_rows_and_tree_entries() {
    let place = |list: ListKey| {
        let (mut fake, s) = placing();
        fake.send(Event::Nav(NavEvent::PlaceIn {
            list: list_ref(list),
        }));
        (added(&fake), fake, s)
    };
    let (_, s) = standard();
    let (task, fake, _) = place(ListKey::Section(s.home_month));
    assert_eq!(task.home.section, s.home_month);
    assert_eq!(fake.focused(), Some(section_row(s.home_month, task.id)));

    // a day: in the target list's section
    let today = fake.today;
    let (task, fake, _) = place(ListKey::Day(today));
    assert_eq!(task.home.section, s.home_week);
    assert_eq!(task.day.unwrap().date, today);
    assert_eq!(fake.focused(), Some(day_row(today, task.id)));

    // the stash, not shown: it becomes the source
    let (task, fake, _) = place(ListKey::Stash);
    assert!(task.stash.is_some());
    assert_eq!(fake.view().sources.selected, Source::Stash);
    assert_eq!(fake.focused(), Some(stash_row(task.id)));

    // a row: its list; a tree entry: its first one
    let click = |fake: &mut Fake, row: RowRef| {
        fake.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Default::default(),
        }))
    };
    let (mut fake, s) = placing();
    click(&mut fake, section_row(s.home_month, s.old));
    assert_eq!(added(&fake).home.section, s.home_month);
    let (mut fake, s) = placing();
    click(&mut fake, row_ref(ListKey::Tree, Item::Project(s.work)));
    assert_eq!(added(&fake).home.section, s.work_week);
    let (mut fake, _) = placing();
    let stash = row_ref(ListKey::Tree, Item::Project(stash_entry_id()));
    click(&mut fake, stash);
    assert!(added(&fake).stash.is_some());
    // a folder only folds
    let (mut fake, s) = placing();
    click(&mut fake, row_ref(ListKey::Tree, Item::Folder(s.areas)));
    assert!(found(&fake, "Buy paint").is_none());
    assert!(fake.view().placing.is_some());
    // nothing is placed without a task to place
    fake.commands(&[Escape, Escape]);
    fake.send(Event::Nav(NavEvent::PlaceIn {
        list: ListRef::Stash,
    }));
    assert!(found(&fake, "Buy paint").is_none());
}

#[test]
fn nothing_else_runs_while_placing() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(home(&s));
    fake.focus_in(
        section_row(s.home_week, s.vacuum),
        super::super::state::Pane::Sources,
    );
    name(&mut fake, "Buy paint");
    let before = fake.view();
    for &command in CommandId::ALL {
        if matches!(
            command,
            FocusUp | FocusDown | FocusLeft | FocusRight | Open | ScheduleToday | Escape
        ) {
            continue;
        }
        fake.command(command);
        assert_eq!(fake.view(), before, "{command:?}");
    }
    let row = section_row(s.home_week, s.vacuum);
    for event in [
        Event::Pointer(PointerEvent::ToggleDone { row: row.clone() }),
        Event::Pointer(PointerEvent::Run {
            row: row.clone(),
            command: Trash,
        }),
        Event::Pointer(PointerEvent::Activate { row }),
        Event::Nav(NavEvent::OpenSearch),
        Event::Nav(NavEvent::SelectSource {
            source: Source::Inbox,
        }),
    ] {
        fake.send(event);
        assert_eq!(fake.view(), before);
    }
}

#[test]
fn an_overlay_closes_for_placing() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.command(Help);
    name(&mut fake, "Buy paint");
    assert!(fake.view().overlay.is_none());
    assert_eq!(target(&fake), on("Inbox", "Inbox"));
}

#[test]
fn a_target_that_is_gone_gives_way_to_the_first_list() {
    let (mut fake, s) = placing();
    fake.command(FocusRight);
    let weekend = fake.view().sources.lists[1].list.clone();
    let Some(ListKey::Section(section)) = super::super::rows::list_key(&weekend) else {
        panic!("a section");
    };
    // another device deletes the section
    let mut ids = Ids(9_000);
    let mut ctx = Ctx {
        now_ms: fake.now,
        today: fake.today,
        actor: Creator {
            user: Some(partner()),
            agent: None,
        },
        ids: &mut ids,
    };
    let writes = ops::delete_sections(fake.space(), &mut ctx, &[section]).unwrap();
    fake.space.as_mut().unwrap().apply(&writes);
    assert_eq!(target(&fake), on("Week", "Home › Week"));
    fake.command(Open);
    assert_eq!(added(&fake).home.section, s.home_week);
}

#[test]
fn phones_and_the_popup_add_at_once() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.mobile = true;
    fake.command(QuickAdd);
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "Buy paint".to_owned(),
    }));
    let Some(DialogVm::Capture { preview, .. }) = fake.view().dialog else {
        panic!("capture preview");
    };
    assert_eq!(preview, ["Task: Buy paint", "In: Inbox"]);
    fake.send(Event::Edit(EditEvent::Submit {
        text: "Buy paint".to_owned(),
    }));
    assert_eq!(added(&fake).home.section, fake_inbox(&fake));
    assert!(fake.view().placing.is_none());
}
