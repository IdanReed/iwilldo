//! Focus geometry and keyboard moves (docs/layout.md §Focus geometry, §Moving).

use super::*;
use crate::event::{CommandId::*, NavEvent, PlanMode, Source};
use crate::ui::rows::list_ref;
use crate::ui::state::Pane;

fn pane(fake: &Fake) -> Pane {
    fake.ui.focus.as_ref().unwrap().pane
}

#[test]
fn focus_starts_in_todays_plan_column() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    assert_eq!(pane(&fake), Pane::Plan);
}

/// The day a task is planned for.
fn day_of(fake: &Fake, id: Id) -> Option<LocalDate> {
    fake.task(id).day.as_ref().map(|day| day.date)
}

fn todo(fake: &Fake, date: LocalDate) -> Vec<Id> {
    iwilldo_domain::query::day_list(fake.space(), date).todo
}

fn overdue_row(id: Id) -> RowRef {
    row_ref(ListKey::Overdue, Item::Task(id))
}

fn project(id: Id) -> Source {
    Source::Project { id: id.to_string() }
}

#[test]
fn focus_starts_on_the_first_day_when_today_isnt_shown() {
    let (w, _) = standard();
    let next_monday = w.today.monday().add_days(7);
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.commands(&[NextWeek, FocusUp]);
    assert_eq!(fake.focused(), Some(placeholder(ListKey::Day(next_monday))));
}

#[test]
fn today_down_is_one_column_overdue_above_today() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(FocusUp);
    assert_eq!(fake.focused(), Some(overdue_row(s.sink)));
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    fake.command(FocusRight);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
}

#[test]
fn down_runs_over_todo_then_done_then_the_next_day() {
    let (w, s) = standard();
    let today = w.today;
    let sunday = today.monday().add_days(6);
    let mut fake = w.host();
    fake.plan(PlanMode::TwoWeeks);
    fake.command(FocusDown);
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.slides)));
    // done rows, most recently toggled first
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.expenses)));
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.plants)));
    // Wednesday continues in Thursday
    fake.command(FocusDown);
    let thursday = Some(day_row(today.add_days(1), s.vacuum));
    assert_eq!(fake.focused(), thursday);
    fake.command(FocusUp);
    assert_eq!(fake.focused(), Some(day_row(today, s.plants)));
    // and the column stops at Sunday
    fake.focus(placeholder(ListKey::Day(sunday)));
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(placeholder(ListKey::Day(sunday))));
}

#[test]
fn in_a_month_down_runs_to_the_same_weekday_a_week_later() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.focus(day_row(today, s.plants));
    fake.command(FocusDown);
    let next = Some(placeholder(ListKey::Day(today.add_days(7))));
    assert_eq!(fake.focused(), next);
    fake.command(FocusUp);
    assert_eq!(fake.focused(), Some(day_row(today, s.plants)));
}

#[test]
fn left_and_right_in_a_month_keep_the_index_and_the_week() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.focus(day_row(today, s.slides));
    fake.command(FocusRight);
    // Thursday has one todo row and an upcoming occurrence (index 1)
    assert_eq!(
        fake.focused(),
        Some(row_ref(
            ListKey::Day(today.add_days(1)),
            Item::Upcoming(s.trash_template, today.add_days(1))
        ))
    );
    fake.command(FocusRight);
    // Friday: clamped to its only row
    assert_eq!(fake.focused(), Some(day_row(today.add_days(2), s.review)));
    // the next week stays in its week
    fake.focus(placeholder(ListKey::Day(today.add_days(7))));
    fake.command(FocusLeft);
    assert_eq!(
        fake.focused(),
        Some(placeholder(ListKey::Day(today.add_days(6))))
    );
}

#[test]
fn left_and_right_in_two_weeks_keep_the_weekday() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::TwoWeeks);
    fake.focus(day_row(today, s.plumber));
    fake.command(FocusRight);
    let next = Some(placeholder(ListKey::Day(today.add_days(7))));
    assert_eq!(fake.focused(), next);
    fake.command(FocusRight);
    assert_eq!(fake.focused(), next);
    fake.command(FocusLeft);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
}

#[test]
fn left_of_the_plan_is_the_last_left_column_and_right_goes_back_to_today() {
    let (w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    for mode in [PlanMode::Today, PlanMode::Week, PlanMode::TwoWeeks] {
        let mut fake = standard().0.host();
        fake.plan(mode);
        fake.focus(day_row(today, s.plumber));
        fake.command(FocusLeft);
        assert_eq!(fake.focused(), Some(section_row(inbox, s.milk)));
        assert_eq!(pane(&fake), Pane::Sources);
        fake.command(FocusRight);
        assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
        assert_eq!(pane(&fake), Pane::Plan);
        // through the stash column when it is open
        fake.command(ToggleStash);
        fake.command(FocusLeft);
        assert_eq!(fake.focused(), Some(stash_row(s.dune)));
        fake.command(FocusLeft);
        assert_eq!(fake.focused(), Some(section_row(inbox, s.milk)));
    }
    // a period without today: its first day
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.command(NextWeek);
    fake.focus(section_row(inbox, s.milk));
    fake.command(FocusRight);
    let monday = today.monday().add_days(7);
    assert_eq!(fake.focused(), Some(placeholder(ListKey::Day(monday))));
}

#[test]
fn the_tree_is_a_column_entered_at_the_selected_entry() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(project(s.website));
    // down stops at the tree's end
    fake.focus_in(tree_row(Item::Project(s.website)), Pane::Sources);
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.website))));
    // right of the sixth entry: the lists' first row
    fake.command(FocusRight);
    let sections = iwilldo_domain::query::project_sections(fake.space(), s.website);
    let list = |fake: &Fake| fake.focused().unwrap().list;
    let first = iwilldo_domain::query::section_items(fake.space(), sections[0]).todo[0].id();
    assert_eq!(fake.focused(), Some(section_row(sections[0], first)));
    // and up stops there
    fake.command(FocusUp);
    assert_eq!(list(&fake), list_ref(ListKey::Section(sections[0])));
    fake.command(FocusLeft);
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.website))));
    fake.command(FocusLeft);
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.website))));
}

#[test]
fn sections_are_a_column_each_across_and_one_column_down() {
    for stacked in [false, true] {
        let (w, s) = standard();
        let paint = iwilldo_domain::query::section_items(&w.space, s.home_month).todo[0].id();
        let first = iwilldo_domain::query::section_items(&w.space, s.home_week).todo[0].id();
        let mut fake = w.host();
        fake.source(project(s.home));
        if stacked {
            fake.command(ToggleSplit);
        }
        fake.focus(section_row(s.home_month, paint));
        fake.command(FocusUp);
        assert_eq!(fake.focused(), Some(section_row(s.home_month, paint)));
        fake.command(FocusLeft);
        assert_eq!(fake.focused(), Some(section_row(s.home_week, first)));
        fake.command(FocusRight);
        assert_eq!(fake.focused(), Some(section_row(s.home_month, paint)));
        // the last section's column is beside the plan's first
        while pane(&fake) == Pane::Sources {
            fake.command(FocusRight);
        }
        // (overdue, in a plan across)
        while pane(&fake) == Pane::Plan {
            fake.command(FocusLeft);
        }
        let last = *iwilldo_domain::query::project_sections(fake.space(), s.home)
            .last()
            .unwrap();
        assert_eq!(
            fake.focused().unwrap().list,
            list_ref(ListKey::Section(last))
        );

        fake.command(RotateSources);
        fake.focus(section_row(s.home_month, paint));
        fake.command(FocusLeft);
        assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.home))));
        fake.focus(section_row(s.home_month, paint));
        fake.command(FocusUp);
        assert_eq!(
            fake.focused().unwrap().list,
            list_ref(ListKey::Section(s.home_week))
        );
        fake.command(FocusDown);
        assert_eq!(fake.focused(), Some(section_row(s.home_month, paint)));
    }
}

#[test]
fn today_across_is_overdue_beside_today() {
    let (w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.command(RotatePlan);
    fake.focus(day_row(today, s.plumber));
    fake.command(FocusUp);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    fake.command(FocusLeft);
    assert_eq!(fake.focused(), Some(overdue_row(s.sink)));
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(overdue_row(s.sink)));
    fake.command(FocusLeft);
    assert_eq!(fake.focused(), Some(section_row(inbox, s.milk)));
    // into the plan is today, past the overdue column
    fake.command(FocusRight);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    // an overdue row moves over into today
    fake.focus(overdue_row(s.sink));
    fake.command(MoveRight);
    assert_eq!(todo(&fake, today), [s.sink, s.plumber, s.slides]);
    assert_eq!(fake.focused(), Some(day_row(today, s.sink)));
    // alone, today is the plan's only column
    fake.command(MoveRight);
    assert_eq!(todo(&fake, today), [s.sink, s.plumber, s.slides]);
    fake.command(FocusLeft);
    assert_eq!(pane(&fake), Pane::Sources);
}

#[test]
fn a_week_across_is_a_column_a_day() {
    let (mut w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    let monday = today.monday();
    w.schedule(s.milk, monday);
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.command(RotatePlan);
    fake.focus(day_row(today, s.slides));
    fake.command(FocusRight);
    // the same index on Thursday: its upcoming occurrence
    let thursday = today.add_days(1);
    assert_eq!(
        fake.focused(),
        Some(row_ref(
            ListKey::Day(thursday),
            Item::Upcoming(s.trash_template, thursday)
        ))
    );
    fake.commands(&[FocusDown, FocusDown]);
    assert_eq!(
        fake.focused().unwrap().list,
        list_ref(ListKey::Day(thursday)),
        "a day's column ends with it"
    );
    fake.focus(day_row(monday, s.milk));
    fake.command(FocusLeft);
    assert_eq!(
        fake.focused().unwrap().list,
        list_ref(ListKey::Section(inbox))
    );
    fake.command(FocusRight);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
}

#[test]
fn two_weeks_across_keep_the_week_and_run_down_to_the_next() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::TwoWeeks);
    fake.command(RotatePlan);
    let next = placeholder(ListKey::Day(today.add_days(7)));
    fake.focus(next.clone());
    fake.command(FocusRight);
    assert_eq!(
        fake.focused().unwrap().list,
        list_ref(ListKey::Day(today.add_days(8)))
    );
    fake.command(FocusLeft);
    assert_eq!(fake.focused(), Some(next));
    fake.command(FocusUp);
    assert_eq!(
        fake.focused().unwrap().list,
        list_ref(ListKey::Day(today)),
        "the same weekday a week earlier"
    );
    fake.focus(day_row(today, s.plumber));
    fake.command(FocusLeft);
    assert_eq!(
        fake.focused().unwrap().list,
        list_ref(ListKey::Day(today.add_days(-1)))
    );
}

#[test]
fn days_across_move_by_a_day_sideways_and_a_week_down() {
    let (mut w, s) = standard();
    let sunday = w.today.monday().add_days(6);
    w.schedule(s.milk, sunday);
    let mut fake = w.host();
    fake.plan(PlanMode::TwoWeeks);
    fake.command(RotatePlan);
    fake.focus(day_row(sunday, s.milk));
    // on from Sunday to the next row's Monday, and back
    fake.command(MoveRight);
    assert_eq!(day_of(&fake, s.milk), Some(sunday.add_days(1)));
    assert_eq!(fake.focused(), Some(day_row(sunday.add_days(1), s.milk)));
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.milk), Some(sunday));
    // down a week, and no further
    fake.command(MoveDown);
    assert_eq!(day_of(&fake, s.milk), Some(sunday.add_days(7)));
    let undo = fake.undo.len();
    fake.commands(&[MoveDown, MoveRight]);
    assert_eq!(day_of(&fake, s.milk), Some(sunday.add_days(7)));
    assert_eq!(fake.undo.len(), undo);
    fake.command(MoveUp);
    assert_eq!(day_of(&fake, s.milk), Some(sunday));
    // one week has no week below, and its first day unschedules
    fake.plan(PlanMode::Week);
    fake.command(RotatePlan);
    let undo = fake.undo.len();
    fake.commands(&[MoveDown, MoveUp, MoveRight]);
    assert_eq!(fake.undo.len(), undo);
    for days in (0..6).rev() {
        fake.command(MoveLeft);
        let day = sunday.monday().add_days(days);
        assert_eq!(day_of(&fake, s.milk), Some(day));
    }
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.milk), None);
}

#[test]
fn collapsed_nodes_hide_their_children_from_focus() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.send(Event::Pointer(crate::event::PointerEvent::ToggleExpanded {
        id: s.areas.to_string(),
    }));
    let entries: Vec<_> = fake
        .view()
        .sources
        .entries
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(
        entries,
        ["Inbox", "Stash", "Areas", "Side project", "Website"]
    );
    fake.focus_in(tree_row(Item::Folder(s.areas)), Pane::Sources);
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.side))));
}

#[test]
fn move_down_reorders_then_enters_the_next_day() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveDown);
    assert_eq!(todo(&fake, today), [s.slides, s.plumber]);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    // past the last todo row: the top of Thursday
    fake.command(MoveDown);
    let thursday = today.add_days(1);
    assert_eq!(todo(&fake, thursday), [s.plumber, s.vacuum]);
    assert_eq!(fake.focused(), Some(day_row(thursday, s.plumber)));
    assert_eq!(pane(&fake), Pane::Plan);
    // one undo entry per move, with a toast
    assert_eq!(fake.undo.len(), 2);
    assert!(fake.toasts.last().unwrap().starts_with("Moved"));
    // and up again: the end of Wednesday
    fake.command(MoveUp);
    assert_eq!(todo(&fake, today), [s.slides, s.plumber]);
}

#[test]
fn two_weeks_run_on_from_sunday_to_the_next_columns_monday() {
    let (mut w, s) = standard();
    let sunday = w.today.monday().add_days(6);
    w.schedule(s.milk, sunday);
    let mut fake = w.host();
    fake.plan(PlanMode::TwoWeeks);
    fake.focus(day_row(sunday, s.milk));
    fake.command(MoveDown);
    assert_eq!(day_of(&fake, s.milk), Some(sunday.add_days(1)));
    assert_eq!(fake.focused(), Some(day_row(sunday.add_days(1), s.milk)));
    fake.command(MoveUp);
    assert_eq!(day_of(&fake, s.milk), Some(sunday));
    // one week has nothing after Sunday
    fake.plan(PlanMode::Week);
    let undo = fake.undo.len();
    fake.command(MoveDown);
    assert_eq!(day_of(&fake, s.milk), Some(sunday));
    assert_eq!(fake.undo.len(), undo);
}

#[test]
fn two_weeks_move_sideways_by_a_week_and_off_the_left_unschedule() {
    let (w, s) = standard();
    let today = w.today;
    let home = w.space.tasks[&s.plumber].home.clone();
    let mut fake = w.host();
    fake.plan(PlanMode::TwoWeeks);
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveRight);
    let later = today.add_days(7);
    assert_eq!(day_of(&fake, s.plumber), Some(later));
    assert_eq!(fake.focused(), Some(day_row(later, s.plumber)));
    // no later week is shown
    fake.command(MoveRight);
    assert_eq!(day_of(&fake, s.plumber), Some(later));
    fake.command(MoveLeft);
    assert_eq!(todo(&fake, today), [s.plumber, s.slides]);
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.plumber), None);
    assert_eq!(fake.task(s.plumber).home, home);
    // the focus goes on with the day's next task
    assert_eq!(fake.focused(), Some(day_row(today, s.slides)));
}

#[test]
fn a_week_has_no_later_column() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveRight);
    assert_eq!(day_of(&fake, s.plumber), Some(today));
    assert!(fake.undo.is_empty());
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.plumber), None);
}

#[test]
fn a_month_moves_right_to_the_same_index_of_the_next_day() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveRight);
    let thursday = today.add_days(1);
    assert_eq!(todo(&fake, thursday), [s.plumber, s.vacuum]);
    assert_eq!(fake.focused(), Some(day_row(thursday, s.plumber)));
    // past the next day's end (index 1, Friday has one row): appended
    fake.focus(day_row(thursday, s.vacuum));
    fake.command(MoveRight);
    assert_eq!(todo(&fake, today.add_days(2)), [s.review, s.vacuum]);
}

#[test]
fn a_month_moves_right_from_sunday_to_the_next_monday() {
    let (mut w, s) = standard();
    let sunday = w.today.monday().add_days(6);
    w.schedule(s.milk, sunday);
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.focus(day_row(sunday, s.milk));
    fake.command(MoveRight);
    assert_eq!(day_of(&fake, s.milk), Some(sunday.add_days(1)));
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.milk), Some(sunday));
}

#[test]
fn a_month_moves_down_a_week_and_off_its_ends_left_only() {
    let (mut w, s) = standard();
    // December 2026's grid: Mon 30 Nov to Sun 3 Jan
    let (first, last) = (d("2026-11-30"), d("2027-01-03"));
    w.schedule(s.milk, w.today.add_days(2));
    w.schedule(s.dune, last);
    let friday = w.today.add_days(2);
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.focus(day_row(friday, s.milk));
    fake.command(MoveDown);
    assert_eq!(day_of(&fake, s.milk), Some(friday.add_days(7)));
    fake.command(MoveUp);
    assert_eq!(todo(&fake, friday), [s.review, s.milk]);
    fake.focus(day_row(last, s.dune));
    fake.commands(&[MoveRight, MoveDown]);
    assert_eq!(day_of(&fake, s.dune), Some(last));
    // the grid's first day is the plan's left edge
    let mut w = fake.into_world();
    w.schedule(s.dune, first);
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.focus(day_row(first, s.dune));
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.dune), None);
}

#[test]
fn moving_left_off_the_plan_unschedules_and_keeps_the_project() {
    let (w, s) = standard();
    let today = w.today;
    let home = w.space.tasks[&s.slides].home.clone();
    let mut fake = w.host();
    fake.source(Source::Inbox);
    fake.focus(day_row(today, s.slides));
    fake.command(MoveLeft);
    let slides = fake.task(s.slides);
    assert!(slides.day.is_none() && slides.trashed_at.is_none());
    assert_eq!(slides.home, home);
    assert_eq!(pane(&fake), Pane::Plan);
    assert_eq!(fake.toasts.last().unwrap(), "Unscheduled 1 task");
}

#[test]
fn today_moves_right_nowhere_and_overdue_rows_move_down_into_it() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveRight);
    assert_eq!(todo(&fake, today), [s.plumber, s.slides]);
    // today's first row doesn't move up into the past
    fake.command(MoveUp);
    assert!(fake.undo.is_empty());
    fake.focus(overdue_row(s.sink));
    fake.commands(&[MoveUp, MoveRight]);
    assert!(fake.undo.is_empty());
    fake.command(MoveDown);
    assert_eq!(todo(&fake, today), [s.sink, s.plumber, s.slides]);
    assert_eq!(fake.focused(), Some(day_row(today, s.sink)));
    assert!(fake.view().plan.overdue.is_none());
}

#[test]
fn an_overdue_row_moved_left_is_unscheduled() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.focus(overdue_row(s.sink));
    fake.command(MoveLeft);
    assert_eq!(day_of(&fake, s.sink), None);
}

#[test]
fn moving_right_from_the_left_schedules_at_the_end_of_today() {
    let (w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    for mode in [
        PlanMode::Today,
        PlanMode::Week,
        PlanMode::TwoWeeks,
        PlanMode::Month,
    ] {
        for stacked in [false, true] {
            let mut fake = standard().0.host();
            fake.plan(mode);
            if stacked {
                fake.command(ToggleSplit);
            }
            fake.focus(section_row(inbox, s.milk));
            fake.command(MoveRight);
            assert_eq!(todo(&fake, today), [s.plumber, s.slides, s.milk]);
            // the task keeps its section, and the focus its row
            assert_eq!(fake.task(s.milk).home.section, inbox);
            assert_eq!(fake.focused(), Some(section_row(inbox, s.milk)));
            assert_eq!(pane(&fake), Pane::Sources);
            // left from the left side: nothing
            let undo = fake.undo.len();
            fake.command(MoveLeft);
            assert_eq!(fake.undo.len(), undo);
        }
    }
}

#[test]
fn several_rows_are_planned_in_a_row() {
    let (mut w, s) = standard();
    let today = w.today;
    let inbox = w.inbox_section();
    let bread = w.task("Bake bread", Some(inbox));
    let mut fake = w.host();
    fake.focus(section_row(inbox, s.milk));
    fake.command(MoveRight);
    while fake.focused() != Some(section_row(inbox, bread)) {
        fake.command(FocusDown);
    }
    fake.command(MoveRight);
    assert_eq!(todo(&fake, today), [s.plumber, s.slides, s.milk, bread]);
}

#[test]
fn moving_right_without_today_shown_schedules_on_the_first_day() {
    let (w, s) = standard();
    let inbox = w.inbox_section();
    let monday = w.today.monday().add_days(7);
    let mut fake = w.host();
    fake.plan(PlanMode::Week);
    fake.command(NextWeek);
    fake.focus(section_row(inbox, s.milk));
    fake.command(MoveRight);
    assert_eq!(day_of(&fake, s.milk), Some(monday));
}

#[test]
fn a_month_without_today_is_entered_at_the_1st() {
    // January 2027's grid starts on Monday 28 December
    let (w, s) = standard();
    let inbox = w.inbox_section();
    let first = d("2027-01-01");
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.command(NextWeek);
    assert_eq!(fake.view().plan.days[0].date, "2026-12-28");
    // with nothing focused, and from the left
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(placeholder(ListKey::Day(first))));
    fake.focus(section_row(inbox, s.milk));
    fake.command(FocusRight);
    assert_eq!(fake.focused(), Some(placeholder(ListKey::Day(first))));
    fake.focus(section_row(inbox, s.milk));
    fake.command(MoveRight);
    assert_eq!(day_of(&fake, s.milk), Some(first));
}

#[test]
fn right_of_the_tree_is_an_empty_lists_placeholder() {
    let mut w = World::new();
    let project_id = w.project("Garden", "", None, None);
    let section = w.sections(project_id)[0];
    for stacked in [false, true] {
        let mut fake = World {
            space: w.space.clone(),
            today: w.today,
            now: w.now,
            ids: w.ids.clone(),
        }
        .host();
        fake.source(project(project_id));
        if stacked {
            fake.command(ToggleSplit);
        }
        fake.focus_in(tree_row(Item::Project(project_id)), Pane::Sources);
        fake.command(FocusRight);
        assert_eq!(fake.focused(), Some(placeholder(ListKey::Section(section))));
    }
}

#[test]
fn a_scheduled_stash_row_leaves_the_stash() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(ToggleStash);
    fake.focus(stash_row(s.dune));
    fake.command(MoveRight);
    let dune = fake.task(s.dune);
    assert!(dune.stash.is_none());
    assert_eq!(dune.day.as_ref().unwrap().date, today);
    // the focus goes to the stash's next row
    assert_eq!(fake.focused(), Some(stash_row(s.review)));
    assert_eq!(pane(&fake), Pane::Sources);
}

#[test]
fn moving_past_a_section_enters_the_next_one_in_both_flows() {
    for down in [false, true] {
        let (w, s) = standard();
        let mut fake = w.host();
        fake.source(project(s.home));
        if down {
            fake.command(RotateSources);
        }
        let last = *iwilldo_domain::query::section_items(fake.space(), s.home_week)
            .todo
            .iter()
            .rfind(|i| matches!(i, iwilldo_domain::query::SectionItem::Task(_)))
            .unwrap();
        let id = last.id();
        fake.focus(section_row(s.home_week, id));
        while fake.task(id).home.section == s.home_week {
            let undo = fake.undo.len();
            fake.command(MoveDown);
            assert!(fake.undo.len() > undo, "the move did nothing");
        }
        assert_eq!(fake.task(id).home.section, s.home_month);
        let month = iwilldo_domain::query::section_items(fake.space(), s.home_month);
        assert_eq!(month.todo[0].id(), id);
        assert_eq!(fake.focused(), Some(section_row(s.home_month, id)));
        fake.command(MoveUp);
        assert_eq!(fake.task(id).home.section, s.home_week);
    }
}

#[test]
fn a_selection_is_scheduled_as_a_block() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.source(Source::Stash);
    fake.focus(stash_row(s.dune));
    fake.commands(&[ExtendDown, MoveRight]);
    // Review PR #42 was planned for Friday; both are today's now
    assert_eq!(todo(&fake, today), [s.plumber, s.slides, s.dune, s.review]);
    assert_eq!(fake.undo.len(), 1);
}

#[test]
fn a_shown_period_follows_the_date_asked_for() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.plan(PlanMode::Month);
    fake.send(Event::Nav(NavEvent::ShowWeek {
        date: "2027-02-10".into(),
    }));
    let plan = fake.view().plan;
    assert_eq!(plan.title, "February 2027");
    assert_eq!(
        (plan.days[0].date.as_str(), plan.days.len()),
        ("2027-02-01", 28)
    );
}

#[test]
fn move_up_at_a_sections_top_enters_the_previous_section() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    let paint = iwilldo_domain::query::section_items(fake.space(), s.home_month).todo[0].id();
    fake.focus(section_row(s.home_month, paint));
    fake.command(MoveUp);
    assert_eq!(fake.task(paint).home.section, s.home_week);
    let week = iwilldo_domain::query::section_items(fake.space(), s.home_week);
    assert_eq!(week.todo.last().unwrap().id(), paint);
    assert_eq!(fake.focused(), Some(section_row(s.home_week, paint)));
}

#[test]
fn a_selection_moves_as_a_block() {
    let (w, s) = standard();
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.source(Source::Inbox);
    fake.focus(section_row(inbox, s.milk));
    fake.command(ExtendDown);
    assert_eq!(fake.ui.selection.len(), 2);
    fake.command(MoveDown);
    let items: Vec<Id> = iwilldo_domain::query::section_items(fake.space(), inbox)
        .todo
        .iter()
        .map(|i| i.id())
        .collect();
    assert_eq!(items, vec![s.dune, s.milk, s.plumber]);
    assert_eq!(fake.ui.selection.len(), 2);
    assert_eq!(fake.undo.len(), 1);
}

#[test]
fn tree_nodes_reorder_nest_and_outdent() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.focus_in(tree_row(Item::Project(s.work)), Pane::Sources);
    fake.command(MoveUp);
    let order: Vec<Id> = iwilldo_domain::query::tree(fake.space())
        .iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(order, vec![s.areas, s.work, s.home, s.side, s.website]);
    // left: out of the folder, after it
    fake.command(MoveLeft);
    let work = iwilldo_domain::query::tree(fake.space())
        .into_iter()
        .find(|n| n.id == s.work)
        .unwrap();
    assert_eq!(work.parent, None);
    // right: into the previous sibling (the folder)
    fake.command(MoveRight);
    let work = iwilldo_domain::query::tree(fake.space())
        .into_iter()
        .find(|n| n.id == s.work)
        .unwrap();
    assert_eq!(work.parent, Some(s.areas));
}

#[test]
fn extend_selects_a_range_and_escape_clears_it_first() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.commands(&[ExtendDown, ExtendDown]);
    assert_eq!(
        fake.ui.selection,
        vec![
            day_row(today, s.plumber),
            day_row(today, s.slides),
            day_row(today, s.expenses)
        ]
    );
    fake.command(ExtendUp);
    assert_eq!(fake.ui.selection.len(), 2);
    assert_eq!(fake.view().selection.label, "2 selected");
    fake.command(Escape);
    assert!(fake.ui.selection.is_empty());
    assert!(fake.focused().is_some());
    fake.command(Escape);
    assert!(fake.focused().is_none());
}

#[test]
fn plain_focus_moves_clear_the_selection() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(ExtendDown);
    fake.command(FocusDown);
    assert!(fake.ui.selection.is_empty());
}
