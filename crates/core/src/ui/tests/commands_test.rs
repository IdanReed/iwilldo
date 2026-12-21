//! Commands by row (ADR 0003 §Commands by row; the fork's
//! `docs/fork/ui-commands.md` §4–5), focus-follow rules, the Esc chain,
//! the clipboard, views.

use super::*;
use crate::event::{CommandId::*, PlanMode, Source};
use crate::ui::state::{Overlay, Pane};
use iwilldo_domain::TaskState;

#[test]
fn remove_from_list_depends_on_the_row() {
    let (w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    let mut fake = w.host();
    // a day row: unschedule
    fake.focus(day_row(today, s.plumber));
    fake.command(RemoveFromList);
    let plumber = fake.task(s.plumber);
    assert!(plumber.day.is_none() && plumber.trashed_at.is_none());
    assert_eq!(fake.toasts.last().unwrap(), "Unscheduled 1 task");
    // a stash row: unstash
    fake.source(Source::Stash);
    fake.focus_in(stash_row(s.dune), Pane::Sources);
    fake.command(RemoveFromList);
    assert!(fake.task(s.dune).stash.is_none());
    // a section row: trash
    fake.source(Source::Inbox);
    fake.focus_in(section_row(inbox, s.milk), Pane::Sources);
    fake.command(RemoveFromList);
    assert!(fake.task(s.milk).trashed_at.is_some());
    assert_eq!(fake.toasts.last().unwrap(), "Moved 1 task to the trash");
    // a template row: delete
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    fake.focus_in(
        row_ref(
            ListKey::Section(s.home_week),
            Item::Template(s.trash_template),
        ),
        Pane::Sources,
    );
    fake.command(RemoveFromList);
    assert!(!fake.space().templates.contains_key(&s.trash_template));
}

#[test]
fn deletes_move_focus_down_then_up() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(RemoveFromList);
    assert_eq!(fake.focused(), Some(day_row(today, s.slides)));
    // the last todo row: down is the done part
    fake.command(Trash);
    assert_eq!(fake.focused(), Some(day_row(today, s.expenses)));
}

#[test]
fn trash_works_from_any_row() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.slides));
    fake.command(Trash);
    assert!(fake.task(s.slides).trashed_at.is_some());
    // the trash overlay lists it, newest first; restore takes it back
    fake.command(OpenTrash);
    let vm = fake.view();
    let crate::view_model::OverlayVm::Trash { rows, .. } = vm.overlay.unwrap() else {
        panic!("trash overlay");
    };
    assert_eq!(rows[0].title, "Prepare slides");
    assert_eq!(rows[1].title, "Old idea");
    assert_eq!(rows[1].subtitle, "Deleted yesterday · 29 days left");
    fake.command(FocusDown);
    fake.command(RestoreFromTrash);
    assert!(fake.task(s.slides).trashed_at.is_none());
    // purge asks first
    fake.command(FocusDown);
    fake.command(RemoveFromList);
    assert!(matches!(
        fake.ui.dialog,
        Some(crate::ui::state::Dialog::Confirm(_))
    ));
    fake.send(Event::Dialog(crate::event::DialogEvent::Confirm));
    assert!(!fake.space().tasks.contains_key(&s.old));
    // Esc closes the overlay and restores the main focus
    fake.command(Escape);
    assert!(fake.ui.overlay.is_none());
    assert_eq!(fake.ui.focus.as_ref().unwrap().pane, Pane::Plan);
}

#[test]
fn stash_from_a_day_row_unschedules_from_a_section_row_keeps_the_day() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(Stash);
    let plumber = fake.task(s.plumber);
    assert!(plumber.stash.is_some() && plumber.day.is_none());
    // prepended
    assert_eq!(
        iwilldo_domain::query::stash_list(fake.space()).todo[0],
        s.plumber
    );
    fake.source(Source::Project {
        id: s.work.to_string(),
    });
    fake.focus_in(section_row(s.work_week, s.slides), Pane::Sources);
    fake.command(Stash);
    let slides = fake.task(s.slides);
    assert!(slides.stash.is_some() && slides.day.is_some());
    // done tasks: refused (nothing happens)
    let undo = fake.undo.len();
    fake.focus_in(section_row(s.work_week, s.expenses), Pane::Sources);
    fake.command(Stash);
    assert_eq!(fake.undo.len(), undo);
}

#[test]
fn schedule_commands_keep_the_stash() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.source(Source::Stash);
    fake.focus_in(stash_row(s.dune), Pane::Sources);
    fake.command(ScheduleToday);
    let dune = fake.task(s.dune);
    assert_eq!(dune.day.as_ref().unwrap().date, today);
    assert!(dune.stash.is_some());
    fake.command(Unschedule);
    assert!(fake.task(s.dune).day.is_none());
    fake.command(PickDate);
    fake.send(Event::Dialog(crate::event::DialogEvent::Date {
        date: Some("2026-12-24".to_owned()),
    }));
    assert_eq!(
        fake.task(s.dune).day.as_ref().unwrap().date,
        d("2026-12-24")
    );
    assert!(fake.task(s.dune).stash.is_some());
    // the date picker's "no date" unschedules
    fake.command(PickDate);
    fake.send(Event::Dialog(crate::event::DialogEvent::Date {
        date: None,
    }));
    assert!(fake.task(s.dune).day.is_none());
}

#[test]
fn toggle_done_follows_focus_to_a_neighbour_of_the_old_state() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(ToggleDone);
    assert_eq!(fake.task(s.plumber).state, TaskState::Done);
    assert_eq!(fake.focused(), Some(day_row(today, s.slides)));
    // the last todo: no todo neighbour, focus stays on the row
    fake.command(ToggleDone);
    assert_eq!(fake.focused(), Some(day_row(today, s.slides)));
    // un-done: the neighbour that is done
    fake.command(ToggleDone);
    assert_eq!(fake.task(s.slides).state, TaskState::Todo);
}

#[test]
fn a_selection_acts_per_row_as_the_fork() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(ExtendDown);
    // Space: all done if any is todo
    fake.command(ToggleDone);
    assert_eq!(fake.task(s.plumber).state, TaskState::Done);
    assert_eq!(fake.task(s.slides).state, TaskState::Done);
    assert_eq!(fake.undo.len(), 1);
    fake.command(Undo);
    assert_eq!(fake.task(s.plumber).state, TaskState::Todo);
    // nature on all
    fake.command(NatureRed);
    assert_eq!(fake.task(s.slides).nature, Nature::Red);
    assert_eq!(fake.task(s.plumber).nature, Nature::Red);
    // d on day rows: unschedule each
    fake.command(RemoveFromList);
    assert!(fake.task(s.plumber).day.is_none());
    assert!(fake.task(s.slides).day.is_none());
    assert!(fake.ui.selection.is_empty());
}

#[test]
fn mixed_bulk_removal_is_one_batch() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    // the Today source: an overdue row and today's rows; plus a stash row
    fake.focus_in(row_ref(ListKey::Overdue, Item::Task(s.sink)), Pane::Sources);
    fake.command(ExtendDown);
    assert_eq!(
        fake.ui.selection,
        vec![
            row_ref(ListKey::Overdue, Item::Task(s.sink)),
            day_row(today, s.plumber)
        ]
    );
    fake.command(RemoveFromList);
    assert!(fake.task(s.sink).day.is_none());
    assert!(fake.task(s.plumber).day.is_none());
    assert_eq!(fake.undo.len(), 1);
}

#[test]
fn roll_overdue_schedules_today() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(RollOverdue);
    assert_eq!(fake.task(s.sink).day.as_ref().unwrap().date, today);
    assert_eq!(fake.toasts.last().unwrap(), "Moved 1 task to today");
    assert!(
        fake.view()
            .sources
            .lists
            .iter()
            .all(|l| l.title != "Overdue")
    );
}

#[test]
fn new_below_on_a_day_row_schedules_next_to_it_in_its_section() {
    let (w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(NewBelow);
    assert_eq!(
        fake.view().editing.unwrap().kind,
        crate::view_model::EditKind::NewTask
    );
    fake.send(Event::Edit(crate::event::EditEvent::Submit {
        text: "Pay the bill".to_owned(),
    }));
    let day = iwilldo_domain::query::day_list(fake.space(), today);
    let new = day.todo[1];
    assert_eq!(fake.task(new).title, "Pay the bill");
    assert_eq!(fake.task(new).home.section, inbox);
    let section: Vec<Id> = iwilldo_domain::query::section_items(fake.space(), inbox)
        .todo
        .iter()
        .map(|i| i.id())
        .collect();
    let at = section.iter().position(|&i| i == s.plumber).unwrap();
    assert_eq!(section[at + 1], new);
    assert_eq!(fake.focused(), Some(day_row(today, new)));
    // never on done rows
    fake.focus(day_row(today, s.expenses));
    fake.command(NewAbove);
    assert!(fake.ui.editing.is_none());
}

#[test]
fn a_placeholder_adds_to_its_list() {
    let (w, _) = standard();
    let tuesday = w.today.add_days(-1);
    let mut fake = w.host();
    fake.focus(placeholder(ListKey::Day(tuesday)));
    fake.command(Open);
    fake.send(Event::Edit(crate::event::EditEvent::Submit {
        text: "Errand".to_owned(),
    }));
    let day = iwilldo_domain::query::day_list(fake.space(), tuesday);
    assert_eq!(day.todo.len(), 1);
    let task = fake.task(day.todo[0]);
    assert_eq!(task.title, "Errand");
    assert_eq!(
        task.home.section,
        iwilldo_domain::ids::inbox_section_id(fake.space().id)
    );
}

#[test]
fn open_selects_projects_and_toggles_folders() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.focus_in(tree_row(Item::Project(s.work)), Pane::Sources);
    fake.command(Open);
    assert_eq!(
        fake.view().sources.selected,
        Source::Project {
            id: s.work.to_string()
        }
    );
    fake.focus_in(tree_row(Item::Folder(s.areas)), Pane::Sources);
    fake.command(Open);
    assert!(!fake.view().sources.entries[3].expanded);
    fake.command(Open);
    assert!(fake.view().sources.entries[3].expanded);
    // the inbox entry selects the Inbox source
    let inbox = iwilldo_domain::ids::inbox_project_id(fake.space().id);
    fake.focus_in(tree_row(Item::Project(inbox)), Pane::Sources);
    fake.command(Open);
    assert_eq!(fake.view().sources.selected, Source::Inbox);
}

#[test]
fn toggle_stash_returns_to_the_previous_source() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    fake.command(ToggleStash);
    assert_eq!(fake.view().sources.selected, Source::Stash);
    fake.command(ToggleStash);
    assert_eq!(
        fake.view().sources.selected,
        Source::Project {
            id: s.home.to_string()
        }
    );
}

#[test]
fn views_toggle_and_persist_as_prefs() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.command(TogglePlanMode);
    let vm = fake.view();
    assert_eq!(vm.plan.mode, PlanMode::Today);
    assert_eq!(vm.plan.days.len(), 1);
    assert_eq!(vm.plan.title, "Today, Wed 16 Dec");
    assert_eq!(fake.prefs["ui.plan_mode"], "today");
    fake.command(TogglePlanMode);
    assert_eq!(fake.view().plan.title, "14 – 27 Dec 2026");
    fake.command(NextWeek);
    assert_eq!(fake.view().plan.title, "21 Dec 2026 – 3 Jan 2027");
    fake.command(PrevWeek);
    fake.command(PrevWeek);
    assert_eq!(fake.view().plan.title, "7 – 20 Dec 2026");
    fake.command(ThisWeek);
    assert_eq!(fake.view().plan.title, "14 – 27 Dec 2026");
    fake.command(ToggleZen);
    let vm = fake.view();
    assert!(vm.layout.zen && !vm.layout.sources_visible && !vm.layout.detail_visible);
    fake.command(ToggleZen);
    assert!(fake.view().layout.sources_visible);
    fake.command(ToggleDetail);
    assert!(fake.view().layout.detail_visible);
    fake.command(ToggleSources);
    assert!(!fake.view().layout.sources_visible);
}

#[test]
fn yours_hides_tasks_assigned_to_others() {
    let (mut w, s) = standard();
    w.shared();
    w.assign(s.plumber, iwilldo_domain::Assignee::User(partner()));
    w.assign(s.slides, iwilldo_domain::Assignee::User(me()));
    let today = w.today;
    let mut fake = w.host();
    let titles = |fake: &Fake| -> Vec<String> {
        let vm = fake.view();
        let day = vm
            .plan
            .days
            .iter()
            .find(|d| d.date == today.to_string())
            .unwrap();
        day.list.rows.iter().map(|r| r.title.clone()).collect()
    };
    assert_eq!(titles(&fake), ["Call the plumber", "Prepare slides"]);
    let vm = fake.view();
    let day = vm
        .plan
        .days
        .iter()
        .find(|d| d.date == today.to_string())
        .unwrap();
    assert_eq!(day.list.rows[0].assignee.as_ref().unwrap().short, "NL");
    fake.command(ToggleYours);
    assert_eq!(titles(&fake), ["Prepare slides"]);
    assert!(fake.view().space.unwrap().yours_only);
}

#[test]
fn copy_writes_the_titles_and_paste_duplicates_after_the_row() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(ExtendDown);
    let ops = fake.command(Copy);
    assert_eq!(
        ops,
        vec![PlatformOperation::CopyText {
            text: "Call the plumber\nPrepare slides".to_owned()
        }]
    );
    assert_eq!(fake.view().selection.clipboard.as_deref(), Some("2 copied"));
    fake.command(Escape);
    fake.focus(day_row(today.add_days(1), s.vacuum));
    fake.command(Paste);
    let thursday = iwilldo_domain::query::day_list(fake.space(), today.add_days(1));
    assert_eq!(thursday.todo.len(), 3);
    let copies: Vec<String> = thursday.todo[1..]
        .iter()
        .map(|id| fake.task(*id).title.clone())
        .collect();
    assert_eq!(copies, ["Call the plumber", "Prepare slides"]);
    // the originals stay
    assert_eq!(fake.task(s.plumber).day.as_ref().unwrap().date, today);
    // the pasted rows are selected, the last focused
    assert_eq!(fake.ui.selection.len(), 2);
    assert_eq!(
        fake.focused(),
        Some(day_row(today.add_days(1), thursday.todo[2]))
    );
}

#[test]
fn cut_and_paste_moves_and_escape_cancels_a_cut() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(Cut);
    assert!(fake.view().plan.days[2].list.rows[0].cut);
    fake.command(Escape);
    assert!(fake.ui.clipboard.is_none());
    fake.command(Cut);
    fake.focus(day_row(today.add_days(1), s.vacuum));
    fake.command(Paste);
    assert_eq!(
        iwilldo_domain::query::day_list(fake.space(), today.add_days(1)).todo,
        vec![s.vacuum, s.plumber]
    );
    assert!(fake.ui.clipboard.is_none());
    assert_eq!(fake.undo.len(), 1);
}

#[test]
fn escape_chain_runs_selection_cut_overlay_detail_focus() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(ToggleDetail);
    fake.focus(day_row(today, s.plumber));
    fake.command(Cut);
    fake.command(ExtendDown);
    fake.command(Escape);
    assert!(fake.ui.selection.is_empty() && fake.ui.clipboard.is_some());
    fake.command(Escape);
    assert!(fake.ui.clipboard.is_none());
    fake.command(Help);
    fake.command(Escape);
    assert!(fake.ui.overlay.is_none());
    assert!(fake.view().layout.detail_visible);
    fake.command(Escape);
    assert!(!fake.view().layout.detail_visible);
    assert!(fake.focused().is_some());
    fake.command(Escape);
    assert!(fake.focused().is_none());
}

#[test]
fn search_ranks_with_the_domain_and_opens_hits() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.command(Search);
    fake.send(Event::Nav(crate::event::NavEvent::SearchQuery {
        query: "pl".to_owned(),
    }));
    let vm = fake.view();
    let crate::view_model::OverlayVm::Search { results, note, .. } = vm.overlay.unwrap() else {
        panic!("search overlay");
    };
    let titles: Vec<&str> = results.iter().map(|r| r.title.as_str()).collect();
    // todo before done
    assert_eq!(titles, ["Call the plumber", "Water the plants"]);
    assert!(results[0].focused);
    assert_eq!(results[0].home.as_ref().unwrap().label, "Inbox");
    assert_eq!(note, "");
    fake.command(FocusDown);
    fake.command(Open);
    assert!(fake.ui.overlay.is_none());
    assert_eq!(
        fake.view().sources.selected,
        Source::Project {
            id: s.home.to_string()
        }
    );
    assert_eq!(fake.focused(), Some(section_row(s.home_week, s.plants)));
    fake.command(Search);
    fake.send(Event::Nav(crate::event::NavEvent::SearchQuery {
        query: "zzz".to_owned(),
    }));
    let crate::view_model::OverlayVm::Search { note, .. } = fake.view().overlay.unwrap() else {
        panic!("search overlay");
    };
    assert_eq!(note, "No matches.");
}

#[test]
fn sync_and_help_and_settings() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.command(Sync);
    assert!(matches!(
        fake.forwarded.as_slice(),
        [Event::Settings(crate::event::SettingsEvent::SyncNow)]
    ));
    fake.command(Help);
    let crate::view_model::OverlayVm::Help { groups } = fake.view().overlay.unwrap() else {
        panic!("help");
    };
    let n: usize = groups.iter().map(|g| g.commands.len()).sum();
    assert_eq!(n, CommandId::ALL.len());
    fake.command(OpenSettings);
    assert!(matches!(fake.ui.overlay, Some(Overlay::Settings)));
}

#[test]
fn undo_and_redo_go_through_data() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(Unschedule);
    fake.command(Undo);
    assert!(fake.task(s.plumber).day.is_some());
    fake.command(Redo);
    assert!(fake.task(s.plumber).day.is_none());
}

#[test]
fn convert_to_template_and_back() {
    let (w, s) = standard();
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.source(Source::Inbox);
    fake.focus_in(section_row(inbox, s.milk), Pane::Sources);
    fake.command(ConvertToTemplate);
    fake.send(Event::Dialog(crate::event::DialogEvent::Rule {
        rule: crate::event::RuleSpec {
            freq: crate::event::RuleFreq::Weekly,
            interval: 1,
            weekdays: vec![5],
            month_day: None,
            month: None,
            end: crate::event::RuleEnd::Never,
        },
    }));
    assert!(!fake.space().tasks.contains_key(&s.milk));
    let (&template, t) = fake
        .space()
        .templates
        .iter()
        .find(|(_, t)| t.title == "Buy milk")
        .unwrap();
    assert_eq!(t.rule, "FREQ=WEEKLY;INTERVAL=1;BYDAY=SA");
    assert_eq!(
        fake.focused(),
        Some(row_ref(ListKey::Section(inbox), Item::Template(template)))
    );
    // the plan shows the occurrence as upcoming on Saturday
    let saturday = fake.view().plan.days[5].clone();
    assert_eq!(saturday.upcoming[0].title, "Buy milk");
    // T on a template edits its rule; the menu converts it back
    fake.command(ConvertToTemplate);
    assert!(matches!(
        fake.ui.dialog,
        Some(crate::ui::state::Dialog::Rule { .. })
    ));
    fake.command(Escape);
    fake.command(ActionMenu);
    let crate::view_model::DialogVm::Choose { choices, .. } = fake.view().dialog.unwrap() else {
        panic!("menu");
    };
    let at = choices
        .iter()
        .position(|c| c.label == "Convert to task")
        .unwrap();
    fake.send(Event::Dialog(crate::event::DialogEvent::Choose {
        index: at as u32,
    }));
    assert!(fake.space().templates.is_empty() || !fake.space().templates.contains_key(&template));
    assert!(fake.space().tasks.values().any(|t| t.title == "Buy milk"));
}
