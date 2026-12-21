//! Focus geometry and `Move*` as drops (ADR 0003 §Focus geometry).

use super::*;
use crate::event::{CommandId::*, Source};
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

#[test]
fn down_runs_over_todo_then_done_then_the_next_week() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(FocusDown);
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.slides)));
    // done rows, most recently toggled first
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.expenses)));
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.plants)));
    // week 1's Wednesday continues in week 2's Wednesday
    fake.command(FocusDown);
    assert_eq!(
        fake.focused(),
        Some(placeholder(ListKey::Day(today.add_days(7))))
    );
    // and stops at the column's end
    fake.command(FocusDown);
    assert_eq!(
        fake.focused(),
        Some(placeholder(ListKey::Day(today.add_days(7))))
    );
    fake.command(FocusUp);
    assert_eq!(fake.focused(), Some(day_row(today, s.plants)));
}

#[test]
fn left_and_right_keep_the_index_and_the_week() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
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
    // week 2 stays in week 2
    fake.focus(placeholder(ListKey::Day(today.add_days(7))));
    fake.command(FocusLeft);
    assert_eq!(
        fake.focused(),
        Some(placeholder(ListKey::Day(today.add_days(6))))
    );
}

#[test]
fn left_of_monday_enters_the_sources_lists() {
    let (w, s) = standard();
    let monday = w.today.monday();
    let mut fake = w.host();
    fake.focus(day_row(monday, s.sink));
    fake.command(FocusLeft);
    // The Today source: the overdue group first
    assert_eq!(
        fake.focused(),
        Some(row_ref(ListKey::Overdue, Item::Task(s.sink)))
    );
    assert_eq!(pane(&fake), Pane::Sources);
    fake.command(FocusRight);
    assert_eq!(fake.focused(), Some(day_row(monday, s.sink)));
    assert_eq!(pane(&fake), Pane::Plan);
}

#[test]
fn the_sources_pane_stacks_entries_then_lists() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus_in(tree_row(Item::Project(s.website)), Pane::Sources);
    fake.command(FocusDown);
    assert_eq!(
        fake.focused(),
        Some(row_ref(ListKey::Overdue, Item::Task(s.sink)))
    );
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    assert_eq!(pane(&fake), Pane::Sources);
    // the same row shows in the plan; only the focused pane's copy is marked
    let vm = fake.view();
    assert!(vm.sources.lists[1].rows[0].focused);
    let today_column = vm.plan.days.iter().find(|d| d.is_today).unwrap();
    assert!(!today_column.list.rows[0].focused);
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
        [
            "Today",
            "Inbox",
            "Stash",
            "Areas",
            "Side project",
            "Website"
        ]
    );
    fake.focus_in(tree_row(Item::Folder(s.areas)), Pane::Sources);
    fake.command(FocusDown);
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.side))));
}

#[test]
fn move_down_reorders_then_enters_the_next_stacked_day() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveDown);
    let day = iwilldo_domain::query::day_list(fake.space(), today);
    assert_eq!(day.todo, vec![s.slides, s.plumber]);
    assert_eq!(fake.focused(), Some(day_row(today, s.plumber)));
    // past the last todo row: the top of week 2's Wednesday
    fake.command(MoveDown);
    assert_eq!(
        fake.task(s.plumber).day.as_ref().unwrap().date,
        today.add_days(7)
    );
    assert_eq!(fake.focused(), Some(day_row(today.add_days(7), s.plumber)));
    assert_eq!(pane(&fake), Pane::Plan);
    // one undo entry per move, with a toast
    assert_eq!(fake.undo.len(), 2);
    assert!(fake.toasts.last().unwrap().starts_with("Moved"));
}

#[test]
fn move_right_drops_on_the_same_index_of_the_next_day() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveRight);
    let thursday = iwilldo_domain::query::day_list(fake.space(), today.add_days(1));
    assert_eq!(thursday.todo, vec![s.plumber, s.vacuum]);
    assert_eq!(fake.focused(), Some(day_row(today.add_days(1), s.plumber)));
    // past the next day's end (index 1, Friday has one row): appended
    fake.focus(day_row(today.add_days(1), s.vacuum));
    fake.command(MoveRight);
    let friday = iwilldo_domain::query::day_list(fake.space(), today.add_days(2));
    assert_eq!(friday.todo, vec![s.review, s.vacuum]);
}

#[test]
fn move_right_from_sunday_wraps_to_next_monday() {
    let (mut w, s) = standard();
    let sunday = w.today.monday().add_days(6);
    w.schedule(s.milk, sunday);
    let mut fake = w.host();
    fake.focus(day_row(sunday, s.milk));
    fake.command(MoveRight);
    assert_eq!(
        fake.task(s.milk).day.as_ref().unwrap().date,
        sunday.add_days(1)
    );
    fake.command(MoveLeft);
    assert_eq!(fake.task(s.milk).day.as_ref().unwrap().date, sunday);
}

#[test]
fn move_left_of_monday_drops_into_the_source() {
    let (w, s) = standard();
    let monday = w.today.monday();
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.source(Source::Inbox);
    fake.focus(day_row(monday, s.sink));
    fake.command(MoveLeft);
    // a day row dropped on a section row moves its task there, keeping the day
    let sink = fake.task(s.sink);
    assert_eq!(sink.home.section, inbox);
    assert_eq!(sink.day.as_ref().unwrap().date, monday);
    let items = iwilldo_domain::query::section_items(fake.space(), inbox);
    assert_eq!(
        items.todo[0],
        iwilldo_domain::query::SectionItem::Task(s.sink)
    );
    assert_eq!(fake.focused(), Some(section_row(inbox, s.sink)));
    assert_eq!(pane(&fake), Pane::Sources);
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
