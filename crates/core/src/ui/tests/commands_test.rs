//! Commands by row (ADR 0003 §Commands by row; the fork's
//! `docs/fork/ui-commands.md` §4–5), focus-follow rules, the Esc chain,
//! the clipboard, views.

use super::*;
use crate::event::{CommandId::*, Flow, NavEvent, PaneId, PlanMode, Source, SplitDirection};
use crate::ui::state::{Overlay, Pane};
use crate::view_model::PaneSizesVm;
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
    // today's plan: an overdue row above today's rows
    fake.focus_in(row_ref(ListKey::Overdue, Item::Task(s.sink)), Pane::Plan);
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
    assert_eq!(fake.view().plan.overdue.unwrap().rows.len(), 1);
    fake.command(RollOverdue);
    assert_eq!(fake.task(s.sink).day.as_ref().unwrap().date, today);
    assert_eq!(fake.toasts.last().unwrap(), "Moved 1 task to today");
    assert!(fake.view().plan.overdue.is_none());
    assert_eq!(fake.view().plan.overdue_label, "");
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
    assert!(!fake.view().sources.entries[2].expanded);
    fake.command(Open);
    assert!(fake.view().sources.entries[2].expanded);
    // the inbox entry selects the Inbox source
    let inbox = iwilldo_domain::ids::inbox_project_id(fake.space().id);
    fake.focus_in(tree_row(Item::Project(inbox)), Pane::Sources);
    fake.command(Open);
    assert_eq!(fake.view().sources.selected, Source::Inbox);
}

#[test]
fn toggle_stash_opens_a_column_beside_the_source() {
    let (w, s) = standard();
    let home = Source::Project {
        id: s.home.to_string(),
    };
    let mut fake = w.host();
    fake.source(home.clone());
    assert!(fake.view().sources.stash.is_none());
    fake.command(ToggleStash);
    let vm = fake.view();
    assert_eq!(vm.sources.selected, home);
    let titles: Vec<String> = vm
        .sources
        .stash
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.title)
        .collect();
    assert_eq!(titles, ["Read *Dune*", "Review PR #42"]);
    assert_eq!(fake.prefs["ui.stash_pane"], "1");
    // it stays open while other sources are selected, except the Stash itself
    fake.source(Source::Stash);
    assert!(fake.view().sources.stash.is_none());
    fake.command(ToggleStash);
    assert_eq!(fake.view().sources.selected, Source::Stash);
    fake.source(Source::Inbox);
    assert!(fake.view().sources.stash.is_some());
    fake.command(ToggleStash);
    assert!(fake.view().sources.stash.is_none());
    assert_eq!(fake.prefs["ui.stash_pane"], "0");
}

#[test]
fn closing_the_stash_column_leaves_the_focus_on_its_left() {
    let (w, s) = standard();
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.command(ToggleStash);
    fake.focus(stash_row(s.dune));
    fake.command(ToggleStash);
    assert_eq!(fake.focused(), Some(section_row(inbox, s.milk)));
    // a focus elsewhere stays
    fake.command(ToggleStash);
    assert_eq!(fake.focused(), Some(section_row(inbox, s.milk)));
}

#[test]
fn the_stash_column_brings_back_hidden_sources() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.commands(&[ToggleSources, ToggleStash]);
    let vm = fake.view();
    assert!(vm.layout.sources_visible && vm.sources.stash.is_some());
    fake.command(ToggleStash);
    fake.commands(&[ToggleZen, ToggleStash]);
    let vm = fake.view();
    assert!(!vm.layout.zen && vm.sources.stash.is_some());
}

#[test]
fn views_toggle_and_persist_as_prefs() {
    let (w, _) = standard();
    let mut fake = w.host();
    let shown = |fake: &Fake| {
        let plan = fake.view().plan;
        (plan.mode, plan.days.len(), plan.title)
    };
    let today = (PlanMode::Today, 1, "Today, Wed 16 Dec".to_owned());
    assert_eq!(shown(&fake), today);
    for (mode, days, title, pref) in [
        (PlanMode::Week, 7, "14 – 20 Dec 2026", "week"),
        (PlanMode::TwoWeeks, 14, "14 – 27 Dec 2026", "two_weeks"),
        (PlanMode::Month, 35, "December 2026", "month"),
        (PlanMode::Today, 1, "Today, Wed 16 Dec", "today"),
    ] {
        fake.command(TogglePlanMode);
        assert_eq!(shown(&fake), (mode, days, title.to_owned()));
        assert_eq!(fake.prefs["ui.plan_mode"], pref);
    }
    for (command, mode) in [
        (PlanWeek, PlanMode::Week),
        (PlanMonth, PlanMode::Month),
        (PlanToday, PlanMode::Today),
        (PlanTwoWeeks, PlanMode::TwoWeeks),
    ] {
        fake.command(command);
        assert_eq!(fake.view().plan.mode, mode);
    }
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
fn the_period_steps_by_the_mode_and_survives_a_mode_change() {
    let (w, _) = standard();
    let mut fake = w.host();
    let title = |fake: &Fake| fake.view().plan.title;
    // today mode has one period
    fake.commands(&[NextWeek, PrevWeek, PrevWeek]);
    assert_eq!(title(&fake), "Today, Wed 16 Dec");
    fake.command(PlanMonth);
    fake.command(NextWeek);
    assert_eq!(title(&fake), "January 2027");
    // out of a month without today: its first week
    fake.command(PlanWeek);
    assert_eq!(title(&fake), "4 – 10 Jan 2027");
    fake.command(PlanMonth);
    assert_eq!(title(&fake), "January 2027");
    fake.command(ThisWeek);
    assert_eq!(title(&fake), "December 2026");
    // out of today's month: this week
    fake.command(PlanTwoWeeks);
    assert_eq!(title(&fake), "14 – 27 Dec 2026");
}

#[test]
fn phones_start_on_two_weeks_and_desktops_on_today() {
    let (w, _) = standard();
    let mut fake = w.host();
    assert_eq!(fake.view().plan.mode, PlanMode::Today);
    fake.mobile = true;
    assert_eq!(fake.view().plan.mode, PlanMode::TwoWeeks);
    // a stored mode wins
    fake.plan(PlanMode::Today);
    assert_eq!(fake.view().plan.mode, PlanMode::Today);
}

#[test]
fn a_missing_source_or_one_that_is_gone_is_the_inbox() {
    let (w, s) = standard();
    let mut fake = w.host();
    assert_eq!(fake.view().sources.selected, Source::Inbox);
    for stored in [
        "today".to_owned(),
        "nonsense".to_owned(),
        format!("project:{}", s.dune),
    ] {
        fake.prefs.insert("ui.source".into(), stored);
        assert_eq!(fake.view().sources.selected, Source::Inbox);
    }
    fake.prefs
        .insert("ui.source".into(), format!("project:{}", s.home));
    let home = Source::Project {
        id: s.home.to_string(),
    };
    assert_eq!(fake.view().sources.selected, home);
}

#[test]
fn overdue_is_a_group_in_today_mode_and_a_label_in_every_mode() {
    let (w, _) = standard();
    let mut fake = w.host();
    let plan = fake.view().plan;
    assert_eq!(plan.overdue.unwrap().rows[0].title, "Fix the sink");
    assert_eq!(plan.overdue_label, "1 overdue");
    for mode in [PlanMode::Week, PlanMode::TwoWeeks, PlanMode::Month] {
        fake.plan(mode);
        let plan = fake.view().plan;
        assert!(plan.overdue.is_none());
        assert_eq!(plan.overdue_label, "1 overdue");
    }
}

#[test]
fn the_split_has_a_direction_and_a_share_per_mode() {
    let (w, _) = standard();
    let mut fake = w.host();
    let layout = |fake: &Fake| {
        let l = fake.view().layout;
        (l.split, l.plan_share)
    };
    for (mode, beside, stacked) in [
        (PlanMode::Today, 30, 40),
        (PlanMode::Week, 40, 55),
        (PlanMode::TwoWeeks, 55, 55),
        (PlanMode::Month, 65, 60),
    ] {
        fake.plan(mode);
        assert_eq!(layout(&fake), (SplitDirection::SideBySide, beside));
        fake.command(ToggleSplit);
        assert_eq!(layout(&fake), (SplitDirection::Stacked, stacked));
        fake.command(ToggleSplit);
    }
    // each mode and direction keeps its own size
    fake.plan(PlanMode::Week);
    fake.command(GrowPlan);
    assert_eq!(layout(&fake).1, 45);
    fake.commands(&[ShrinkPlan, ShrinkPlan]);
    assert_eq!(layout(&fake).1, 35);
    fake.command(ToggleSplit);
    assert_eq!(layout(&fake), (SplitDirection::Stacked, 55));
    fake.send(Event::Nav(NavEvent::SetPlanShare { percent: 99 }));
    assert_eq!(layout(&fake).1, 85);
    fake.command(GrowPlan);
    assert_eq!(layout(&fake).1, 85);
    fake.send(Event::Nav(NavEvent::SetPlanShare { percent: 1 }));
    fake.command(ShrinkPlan);
    assert_eq!(layout(&fake).1, 15);
    fake.command(ResetSplit);
    assert_eq!(layout(&fake).1, 55);
    fake.send(Event::Nav(NavEvent::SetSplit {
        split: SplitDirection::SideBySide,
    }));
    assert_eq!(layout(&fake), (SplitDirection::SideBySide, 35));
    fake.plan(PlanMode::Today);
    assert_eq!(layout(&fake).1, 30);
    assert_eq!(fake.prefs["ui.split"], "side_by_side");
    assert_eq!(fake.prefs["ui.plan_share.side_by_side.week"], "35");
}

fn flows(fake: &Fake) -> (Flow, Flow) {
    let l = fake.view().layout;
    (l.sources_flow, l.plan_flow)
}

#[test]
fn sources_start_across_and_the_plan_down_beside_them_and_across_below() {
    let (w, _) = standard();
    let mut fake = w.host();
    for mode in [PlanMode::Today, PlanMode::Week, PlanMode::TwoWeeks] {
        fake.plan(mode);
        assert_eq!(flows(&fake), (Flow::Across, Flow::Down));
        fake.command(ToggleSplit);
        assert_eq!(flows(&fake), (Flow::Across, Flow::Across));
        fake.command(ToggleSplit);
    }
    fake.plan(PlanMode::Month);
    assert_eq!(flows(&fake).0, Flow::Across);
}

#[test]
fn turning_changes_the_shown_split_and_mode_only() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.commands(&[RotateSources, RotatePlan]);
    assert_eq!(flows(&fake), (Flow::Down, Flow::Across));
    fake.command(ToggleSplit);
    assert_eq!(flows(&fake), (Flow::Across, Flow::Across));
    fake.command(RotatePlan);
    assert_eq!(flows(&fake), (Flow::Across, Flow::Down));
    fake.command(ToggleSplit);
    fake.plan(PlanMode::TwoWeeks);
    assert_eq!(flows(&fake), (Flow::Across, Flow::Down));
    fake.plan(PlanMode::Week);
    assert_eq!(flows(&fake), (Flow::Down, Flow::Across));
    // the share's reset leaves them
    fake.command(ResetSplit);
    assert_eq!(flows(&fake), (Flow::Down, Flow::Across));
    fake.commands(&[RotateSources, RotatePlan]);
    assert_eq!(flows(&fake), (Flow::Across, Flow::Down));
    assert_eq!(fake.prefs["ui.sources_flow.side_by_side.week"], "across");
    assert_eq!(fake.prefs["ui.plan_flow.stacked.week"], "down");
}

#[test]
fn a_month_doesnt_turn_but_its_sources_do() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    let before = fake.view().layout.plan_flow;
    fake.commands(&[RotatePlan, RotateSources]);
    assert_eq!(flows(&fake), (Flow::Down, before));
}

#[test]
fn pane_sizes_are_clamped_and_kept_in_every_split_and_mode() {
    let (w, _) = standard();
    let mut fake = w.host();
    let size = |fake: &mut Fake, pane, permille| {
        fake.send(Event::Nav(NavEvent::SetPaneSize { pane, permille }));
        fake.view().layout.sizes
    };
    assert_eq!(fake.view().layout.sizes, PaneSizesVm::default());
    size(&mut fake, PaneId::Tree, Some(10));
    size(&mut fake, PaneId::Section, Some(999));
    size(&mut fake, PaneId::Stash, Some(180));
    let all = size(&mut fake, PaneId::Detail, Some(300));
    assert_eq!(
        all,
        PaneSizesVm {
            tree: Some(50),
            section: Some(600),
            stash: Some(180),
            detail: Some(300),
        }
    );
    fake.plan(PlanMode::Month);
    fake.command(ToggleSplit);
    assert_eq!(fake.view().layout.sizes, all);
    assert_eq!(fake.prefs["ui.size.tree"], "50");
    assert_eq!(size(&mut fake, PaneId::Tree, None).tree, None);
    // forgetting what was never set writes nothing
    fake.prefs.remove("ui.size.tree");
    size(&mut fake, PaneId::Tree, None);
    assert!(!fake.prefs.contains_key("ui.size.tree"));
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
    fake.plan(PlanMode::Week);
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
    fake.plan(PlanMode::Week);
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
    fake.plan(PlanMode::Week);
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
