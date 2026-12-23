//! Drag-and-drop (PLAN §5 "Move: drag + keys"): rows dragged within and
//! between lists, across days, onto the stash, sections and sidebar
//! projects; a selection dragged as one; tree nodes; checklist items. Each
//! gesture is one `Pointer::Drop { rows, at }`, `at` computed from the
//! painted rows; the core decides what it means, and the view shows that.

mod support;

use gpui::{Bounds, Modifiers, Pixels, TestAppContext, point, px};
use iwilldo_core::{
    Event,
    event::{DropAt, Edge, ItemRef, ListRef, PlanMode, PointerEvent, RowRef},
};
use iwilldo_desktop::{CoreLink, Pane};
use support::{seed::date, *};

/// The one `Drop` a gesture sent.
fn the_drop(h: &Harness) -> (Vec<RowRef>, DropAt) {
    let drops: Vec<(Vec<RowRef>, DropAt)> = h
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Pointer(PointerEvent::Drop { rows, at }) => Some((rows, at)),
            _ => None,
        })
        .collect();
    assert_eq!(drops.len(), 1, "one drop per gesture: {drops:?}");
    drops.into_iter().next().unwrap()
}

#[gpui::test]
fn a_task_onto_an_empty_day_schedules_it_there(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Inbox");
    h.take_events();
    let (milk, from) = h.row(Pane::Sources, "Buy milk");
    let saturday = h.day_column(3);
    let slot = saturday.rows[0].clone();
    assert_eq!(slot.row.item, ItemRef::Placeholder);
    let hint = h.drag(from.center(), lower(slot.bounds));
    let at = DropAt::Row {
        row: slot.row.clone(),
        edge: Edge::Bottom,
    };
    assert_eq!(hint, Some(at.clone()), "the indicator while hovering");
    assert_eq!(the_drop(&h), (vec![milk], at));
    assert_eq!(day(&h.vm(), &date(3)), ["Buy milk"]);
    // The view shows the core's answer: milk in Saturday's column.
    let saturday = h.day_column(3);
    let (_, milk) = h.row(Pane::Plan, "Buy milk");
    assert!(saturday.bounds.contains(&milk.center()));
    assert_eq!(h.view.read_with(&h.cx, |v, _| v.drop_hint().cloned()), None);
}

#[gpui::test]
fn a_drop_on_a_day_header_puts_it_first(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Inbox");
    h.take_events();
    let (milk, from) = h.row(Pane::Sources, "Buy milk");
    let thursday = h.day_column(1);
    // The header is above the first row.
    let header = point(thursday.bounds.center().x, thursday.bounds.top() + px(8.));
    assert!(header.y < thursday.rows[0].bounds.top());
    let at = DropAt::List {
        list: ListRef::Day { date: date(1) },
        edge: Edge::Top,
    };
    assert_eq!(h.drag(from.center(), header), Some(at.clone()));
    assert_eq!(the_drop(&h), (vec![milk], at));
    assert_eq!(day(&h.vm(), &date(1)), ["Buy milk", "Vacuum"]);
}

#[gpui::test]
fn a_drag_across_days_and_within_a_day(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    // Within today: slides above the plumber.
    let (slides, from) = h.row(Pane::Plan, "Prepare slides");
    let (plumber, to) = h.row(Pane::Plan, "Call the plumber");
    h.drag(from.center(), upper(to));
    assert_eq!(
        the_drop(&h),
        (
            vec![slides],
            DropAt::Row {
                row: plumber,
                edge: Edge::Top
            }
        )
    );
    assert_eq!(
        day(&h.vm(), &date(0)),
        ["Prepare slides", "Call the plumber"]
    );
    // Across days: the plumber to tomorrow, after the vacuum.
    let (plumber, from) = h.row(Pane::Plan, "Call the plumber");
    let (vacuum, to) = h.row(Pane::Plan, "Vacuum");
    h.drag(from.center(), lower(to));
    assert_eq!(
        the_drop(&h),
        (
            vec![plumber],
            DropAt::Row {
                row: vacuum,
                edge: Edge::Bottom
            }
        )
    );
    assert_eq!(day(&h.vm(), &date(1)), ["Vacuum", "Call the plumber"]);
    assert_eq!(day(&h.vm(), &date(0)), ["Prepare slides"]);
    // Below the rows of a day: the end of it.
    let (slides, from) = h.row(Pane::Plan, "Prepare slides");
    let friday = h.day_column(2);
    let end = point(friday.bounds.center().x, friday.bounds.bottom() - px(10.));
    let at = DropAt::List {
        list: ListRef::Day { date: date(2) },
        edge: Edge::Bottom,
    };
    assert_eq!(h.drag(from.center(), end), Some(at.clone()));
    assert_eq!(the_drop(&h), (vec![slides], at));
    assert_eq!(day(&h.vm(), &date(2)), ["Review PR #42", "Prepare slides"]);
}

#[gpui::test]
fn onto_the_stash_and_a_project_in_the_sidebar(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    // A plan row onto the Stash entry: the whole entry is the target.
    let (plumber, from) = h.row(Pane::Plan, "Call the plumber");
    let (stash, entry) = h.row(Pane::Sources, "Stash");
    let at = DropAt::Row {
        row: stash.clone(),
        edge: Edge::Bottom,
    };
    assert_eq!(h.drag(from.center(), lower(entry)), Some(at.clone()));
    assert_eq!(the_drop(&h), (vec![plumber], at));
    h.click_row(Pane::Sources, "Stash");
    assert!(source_titles(&h.vm(), "Stash").contains(&"Call the plumber".to_owned()));
    // An inbox task onto the Work project: its first section.
    h.click_row(Pane::Sources, "Inbox");
    h.take_events();
    let (milk, from) = h.row(Pane::Sources, "Buy milk");
    let (work, entry) = h.row(Pane::Sources, "Work");
    h.drag(from.center(), upper(entry));
    assert_eq!(
        the_drop(&h),
        (
            vec![milk],
            DropAt::Row {
                row: work,
                edge: Edge::Top
            }
        )
    );
    h.click_row(Pane::Sources, "Work");
    assert!(source_titles(&h.vm(), "Week").contains(&"Buy milk".to_owned()));
    assert!(
        !h.vm()
            .sources
            .entries
            .iter()
            .any(|e| e.title == "Inbox" && e.count == "3")
    );
}

#[gpui::test]
fn onto_a_section_header_in_a_project(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    h.take_events();
    let (plumber, from) = h.row(Pane::Plan, "Call the plumber");
    let month = h.list(
        Pane::Sources,
        &ListRef::Section {
            id: h.week.home_month.to_string(),
        },
    );
    let header = point(month.bounds.center().x, month.bounds.top() + px(8.));
    let at = DropAt::List {
        list: month.list.clone(),
        edge: Edge::Top,
    };
    assert_eq!(h.drag(from.center(), header), Some(at.clone()));
    assert_eq!(the_drop(&h), (vec![plumber], at));
    assert_eq!(source_titles(&h.vm(), "Month")[0], "Call the plumber");
    // Still today: a move to a section keeps the day.
    assert!(day(&h.vm(), &date(0)).contains(&"Call the plumber".to_owned()));
}

#[gpui::test]
fn a_dragged_selection_moves_as_one_drop(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Inbox");
    h.click_row(Pane::Sources, "Buy milk");
    let (_, dune) = h.row(Pane::Sources, "Read *Dune*");
    h.click_with(dune.center(), Modifiers::control());
    assert_eq!(selected(&h.vm()), ["Buy milk", "Read *Dune*"]);
    h.take_events();
    let (milk, from) = h.row(Pane::Sources, "Buy milk");
    let (dune, _) = h.row(Pane::Sources, "Read *Dune*");
    let sunday = h.day_column(4);
    let slot = sunday.rows[0].clone();
    h.drag(from.center(), lower(slot.bounds));
    let (rows, at) = the_drop(&h);
    assert_eq!(
        rows,
        vec![milk, dune],
        "the whole selection, in display order"
    );
    assert_eq!(
        at,
        DropAt::Row {
            row: slot.row,
            edge: Edge::Bottom
        }
    );
    assert_eq!(day(&h.vm(), &date(4)), ["Buy milk", "Read *Dune*"]);
    // One undo step.
    h.keys("u");
    assert!(day(&h.vm(), &date(4)).is_empty());
}

#[gpui::test]
fn tree_nodes_reorder_and_nest(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    // Website (inside Side project) before Areas, at the top level.
    let (website, from) = h.row(Pane::Sources, "Website");
    let (areas, to) = h.row(Pane::Sources, "Areas");
    let at = DropAt::Row {
        row: areas,
        edge: Edge::Top,
    };
    assert_eq!(h.drag(from.center(), upper(to)), Some(at.clone()));
    assert_eq!(the_drop(&h), (vec![website], at));
    let entries: Vec<(String, u32)> = h
        .vm()
        .sources
        .entries
        .iter()
        .map(|e| (e.title.clone(), e.depth))
        .collect();
    let at = entries.iter().position(|e| e.0 == "Website").unwrap();
    assert_eq!(entries[at], ("Website".to_owned(), 0));
    assert_eq!(entries[at + 1].0, "Areas");
    // Inbox and Stash aren't draggable.
    let (_, inbox) = h.row(Pane::Sources, "Inbox");
    let (_, work) = h.row(Pane::Sources, "Work");
    h.drag(inbox.center(), lower(work));
    assert!(
        h.take_events()
            .iter()
            .all(|e| !matches!(e, Event::Pointer(PointerEvent::Drop { .. })))
    );
}

#[gpui::test]
fn checklist_items_reorder_in_the_detail(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("v");
    let before: Vec<String> = h
        .vm()
        .detail
        .unwrap()
        .checklist
        .rows
        .iter()
        .map(|r| r.title.clone())
        .collect();
    assert_eq!(before, ["Bedroom", "Hallway", "Living room"]);
    let (hallway, from) = h.row(Pane::Detail, "Hallway");
    let (bedroom, to) = h.row(Pane::Detail, "Bedroom");
    h.take_events();
    h.drag(from.center(), upper(to));
    assert_eq!(
        the_drop(&h),
        (
            vec![hallway],
            DropAt::Row {
                row: bedroom,
                edge: Edge::Top
            }
        )
    );
    let after: Vec<String> = h
        .vm()
        .detail
        .unwrap()
        .checklist
        .rows
        .iter()
        .map(|r| r.title.clone())
        .collect();
    assert_eq!(after, ["Hallway", "Bedroom", "Living room"]);
}

#[gpui::test]
fn lists_without_drops_show_no_indicator_but_the_core_still_decides(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let overdue = h.list(Pane::Plan, &ListRef::Overdue);
    assert!(!overdue.accepts_drops);
    let (plumber, from) = h.row(Pane::Plan, "Call the plumber");
    let header = point(overdue.bounds.center().x, overdue.bounds.top() + px(8.));
    let hint = h.drag(from.center(), header);
    assert_eq!(hint, None, "no indicator on the overdue group's header");
    // The gesture is still reported; the core refuses it.
    assert_eq!(
        the_drop(&h),
        (
            vec![plumber],
            DropAt::List {
                list: ListRef::Overdue,
                edge: Edge::Top
            }
        )
    );
    assert!(day(&h.vm(), &date(0)).contains(&"Call the plumber".to_owned()));
}

#[gpui::test]
fn a_press_without_a_move_is_a_click_not_a_drag(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let (plumber, at) = h.row(Pane::Plan, "Call the plumber");
    let none = Modifiers::none();
    let at = at.center();
    h.cx.simulate_mouse_down(at, gpui::MouseButton::Left, none);
    h.cx.simulate_mouse_move(at + point(px(1.), px(0.)), gpui::MouseButton::Left, none);
    h.cx.simulate_mouse_up(at + point(px(1.), px(0.)), gpui::MouseButton::Left, none);
    h.settle();
    assert_eq!(
        h.events(),
        [debug(Event::Pointer(PointerEvent::Click {
            row: plumber,
            modifiers: Default::default()
        }))]
    );
}

/// Presses on `title`, lets the lists change under the pointer (`change`,
/// as an edit from another device does), then drags it where `to` says.
fn drag_while(
    h: &mut Harness,
    (pane, title): (Pane, &str),
    change: impl FnOnce(&mut Harness),
    to: impl FnOnce(&mut Harness) -> Bounds<Pixels>,
) -> Vec<RowRef> {
    let none = Modifiers::none();
    let (_, from) = h.row(pane, title);
    h.cx.simulate_mouse_down(from.center(), gpui::MouseButton::Left, none);
    change(h);
    h.settle();
    h.take_events();
    let to = to(h).center();
    for p in [from.center() + point(px(5.), px(0.)), to] {
        h.cx.simulate_mouse_move(p, gpui::MouseButton::Left, none);
    }
    h.settle();
    h.cx.simulate_mouse_up(to, gpui::MouseButton::Left, none);
    h.settle();
    the_drop(h).0
}

fn finish(h: &mut Harness, row: RowRef) {
    h.core
        .send(Event::Pointer(PointerEvent::ToggleDone { row }));
}

#[gpui::test]
fn the_pressed_task_is_dragged_when_a_row_above_it_leaves(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Inbox");
    let titles = source_titles(&h.vm(), "Inbox");
    let last = titles.last().unwrap();
    let (first, _) = h.row(Pane::Sources, &titles[0]);
    let (pressed, _) = h.row(Pane::Sources, last);
    let dragged = drag_while(
        &mut h,
        (Pane::Sources, last),
        |h| finish(h, first),
        |h| h.day_column(3).bounds,
    );
    assert_eq!(dragged, [pressed]);
}

#[gpui::test]
fn the_pressed_task_is_dragged_when_the_next_row_takes_its_place(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Inbox");
    let titles = source_titles(&h.vm(), "Inbox");
    let (first, _) = h.row(Pane::Sources, &titles[0]);
    let (pressed, _) = h.row(Pane::Sources, &titles[1]);
    let dragged = drag_while(
        &mut h,
        (Pane::Sources, &titles[1]),
        |h| finish(h, first),
        |h| h.day_column(3).bounds,
    );
    assert_eq!(dragged, [pressed]);
}

#[gpui::test]
fn the_pressed_task_is_dragged_when_a_list_above_it_leaves(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let overdue = h.vm().plan.overdue.expect("the overdue group").rows;
    let pressed = h.vm().plan.days[0].list.rows[0].clone();
    let dragged = drag_while(
        &mut h,
        (Pane::Plan, &pressed.title),
        |h| {
            for row in overdue {
                finish(h, row.row);
            }
            assert_eq!(h.vm().plan.overdue, None);
        },
        |h| h.row(Pane::Sources, "Stash").1,
    );
    assert_eq!(dragged, [pressed.row]);
}

/// A day with only an upcoming occurrence has no "Nothing planned" and no
/// blank line in its place; it still takes a task, and the keyboard.
#[gpui::test]
fn a_day_with_only_an_upcoming_occurrence_takes_a_task(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::TwoWeeks);
    let list = ListRef::Day { date: date(5) };
    let day = h.list(Pane::Plan, &list);
    let titles: Vec<&str> = day.rows.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, ["Take out the trash"]);
    let empty = point(day.bounds.center().x, day.bounds.bottom() - px(4.));
    let (_, from) = h.row(Pane::Sources, "Buy milk");
    h.drag(from.center(), empty);
    assert!(support::day(&h.vm(), &date(5)).contains(&"Buy milk".to_owned()));
}
