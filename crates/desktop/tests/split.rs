//! The split (docs/layout.md): the divider in both directions, the left
//! side's columns, the stash beside a project, the plan's modes as they are
//! painted, and planning: a task dragged from the left side onto a day,
//! wherever in the day it is let go.

mod support;

use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px, size};
use iwilldo_core::{
    CommandId, Event,
    event::{
        DropAt, Edge, ItemRef, ListRef, NavEvent, PlanMode, PointerEvent, Source, SplitDirection,
    },
};
use iwilldo_desktop::{Pane, layout::ListBox};
use support::{seed::date, *};

fn day_ref(offset: i32) -> ListRef {
    ListRef::Day { date: date(offset) }
}

fn plan_lists(h: &mut Harness) -> Vec<ListBox> {
    let layout = h.layout();
    let lists = layout.lists.into_iter();
    lists.filter(|l| l.pane == Pane::Plan).collect()
}

/// The empty part of a list: near its bottom, under its last row.
fn empty_part(list: &ListBox) -> Point<Pixels> {
    let at = point(list.bounds.center().x, list.bounds.bottom() - px(6.));
    assert!(
        list.rows.iter().all(|r| !r.bounds.contains(&at)),
        "{list:?} is full"
    );
    at
}

/// The plan's share of the split as painted, in percent.
fn painted_share(h: &mut Harness) -> f32 {
    let viewport = h.cx.update(|window, _| window.viewport_size());
    let divider = h.button("divider").center();
    if h.vm().layout.split == SplitDirection::SideBySide {
        100. * f32::from(viewport.width - divider.x) / f32::from(viewport.width)
    } else {
        // Between the top bar (40 px) and the status bar.
        let divider = h.button("divider");
        let left = h.list(Pane::Sources, &ListRef::Tree).bounds;
        let plan = plan_lists(h);
        let bottom = plan.iter().map(|l| l.bounds.bottom()).max().unwrap();
        let top = left.top();
        100. * f32::from(bottom - divider.center().y) / f32::from(bottom - top)
    }
}

fn drops(h: &Harness) -> Vec<DropAt> {
    h.take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Pointer(PointerEvent::Drop { at, .. }) => Some(at),
            _ => None,
        })
        .collect()
}

fn errands(h: &mut Harness, count: usize, day: &str) {
    for n in 0..count {
        h.core.core.borrow_mut().send(Event::Capture {
            text: format!("Errand {n:02} @{day}"),
        });
    }
    h.settle();
}

fn inside(row: Bounds<Pixels>, view: Bounds<Pixels>) -> bool {
    view.top() <= row.top() && row.bottom() <= view.bottom()
}

// ───────────────────────────── the divider ─────────────────────────────

#[gpui::test]
fn the_divider_moves_live_and_reports_its_share_once(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    assert_eq!(h.vm().layout.plan_share, 40);
    assert!((painted_share(&mut h) - 40.).abs() < 0.5);
    let grab = h.button("divider");
    assert!(grab.size.width >= px(8.), "{grab:?}");
    let width = h.cx.update(|window, _| window.viewport_size().width);
    let from = grab.center();
    let to = point(width * 0.4, from.y);
    let none = Modifiers::none();
    h.cx.simulate_mouse_down(from, MouseButton::Left, none);
    h.cx.simulate_mouse_move(point(width * 0.5, from.y), MouseButton::Left, none);
    h.settle();
    assert!((painted_share(&mut h) - 50.).abs() < 0.5, "it follows");
    // Even far off the strip, over the panes.
    h.cx.simulate_mouse_move(to + point(px(0.), px(300.)), MouseButton::Left, none);
    h.settle();
    assert!((painted_share(&mut h) - 60.).abs() < 0.5, "it follows");
    assert!(h.events().is_empty(), "the core hears of it on release");
    h.cx.simulate_mouse_up(to, MouseButton::Left, none);
    h.settle();
    assert_eq!(
        h.events(),
        [debug(Event::Nav(NavEvent::SetPlanShare { percent: 60 }))]
    );
    assert_eq!(h.vm().layout.plan_share, 60);
    assert!((painted_share(&mut h) - 60.).abs() < 0.5);
    // Released: the pointer moves nothing any more.
    h.cx.simulate_mouse_move(from, None, none);
    h.settle();
    assert!((painted_share(&mut h) - 60.).abs() < 0.5);
    // Each mode has a share of its own.
    h.click_button("plan-mode:today");
    assert_eq!(h.vm().layout.plan_share, 30);
    h.click_button("plan-mode:week");
    assert!((painted_share(&mut h) - 60.).abs() < 0.5);
    // A double click goes back to the default.
    h.take_events();
    let at = h.button("divider").center();
    h.double_click(at);
    assert_eq!(
        h.events(),
        [debug(Event::Command {
            command: CommandId::ResetSplit
        })]
    );
    assert!((painted_share(&mut h) - 40.).abs() < 0.5);
}

#[gpui::test]
fn the_divider_stops_where_a_pane_gets_too_small(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    let from = h.button("divider").center();
    h.drag(from, point(px(2.), from.y));
    let share = h.vm().layout.plan_share;
    assert!(share <= 85, "{share}");
    assert!((painted_share(&mut h) - share as f32).abs() < 1.);
    assert!(h.has_row(Pane::Sources, "Buy milk"), "the left side stays");
    let from = h.button("divider").center();
    let right = h.cx.update(|window, _| window.viewport_size().width);
    h.drag(from, point(right - px(2.), from.y));
    assert_eq!(h.vm().layout.plan_share, 15);
    assert!(h.has_row(Pane::Plan, "Vacuum"));
}

#[gpui::test]
fn stacked_the_divider_moves_up_and_down(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Home");
    h.keys("|");
    assert_eq!(h.vm().layout.split, SplitDirection::Stacked);
    let share = painted_share(&mut h);
    assert!((share - 55.).abs() < 1.5, "{share}");
    // Every section is a column, the plan under them all.
    let section = |id: iwilldo_domain::Id| ListRef::Section { id: id.to_string() };
    let (week, month) = (section(h.week.home_week), section(h.week.home_month));
    let week = h.list(Pane::Sources, &week).bounds;
    let month = h.list(Pane::Sources, &month).bounds;
    assert!(left_of(week, month));
    assert_eq!(week.top(), month.top());
    let grab = h.button("divider");
    assert!(grab.size.height >= px(8.), "{grab:?}");
    assert!(month.bottom() <= grab.center().y);
    h.take_events();
    let from = grab.center();
    h.drag(from, from - point(px(0.), px(100.)));
    let events = h.events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert!(events[0].contains("SetPlanShare"), "{events:?}");
    let share = h.vm().layout.plan_share;
    assert!((62..=68).contains(&share), "{share}");
    // The keys move it too, five percent at a time.
    h.keys("<");
    assert_eq!(h.vm().layout.plan_share, share + 5);
    h.keys("=");
    assert_eq!(h.vm().layout.plan_share, 55);
}

#[gpui::test]
fn without_the_left_side_there_is_no_divider(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_button("zen");
    assert!(!h.has_button("divider"));
    let width = h.cx.update(|window, _| window.viewport_size().width);
    assert!(h.day_column(0).bounds.size.width > width - px(20.));
}

#[gpui::test]
fn the_config_sets_the_layout_at_start(cx: &mut TestAppContext) {
    let loaded =
        iwilldo_config::parse("[layout]\nplan = \"month\"\nsplit = \"stacked\"\ndetail = true\n");
    assert_eq!(loaded.issues, []);
    let mut h = Harness::open(
        cx,
        Open {
            config: loaded.config,
            ..Open::default()
        },
    );
    let layout = h.vm().layout;
    assert_eq!(h.vm().plan.mode, PlanMode::Month);
    assert_eq!(layout.split, SplitDirection::Stacked);
    assert!(layout.detail_visible);
    // At start only: later changes stay.
    h.click_button("plan-mode:week");
    h.settle();
    assert_eq!(h.vm().plan.mode, PlanMode::Week);
}

// ───────────────────────────── planning by drag ─────────────────────────────

/// The layout's main gesture, in every mode: a project's task let go
/// anywhere in a day plans it there.
#[gpui::test]
fn a_task_from_the_left_lands_on_a_day_in_every_mode(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    for (mode, offset) in [
        ("today", 0),
        ("week", 4),
        ("two-weeks", 9),
        ("month", 12),
        ("month", -9),
    ] {
        h.click_button(&format!("plan-mode:{mode}"));
        h.take_events();
        let (_, from) = h.row(Pane::Sources, "Paint the fence");
        let to = empty_part(&h.day_column(offset));
        let at = DropAt::List {
            list: day_ref(offset),
            edge: Edge::Bottom,
        };
        assert_eq!(h.drag(from.center(), to), Some(at.clone()), "{mode}");
        assert_eq!(drops(&h), [at], "{mode}");
        let planned = day(&h.vm(), &date(offset));
        assert_eq!(
            planned.last().map(String::as_str),
            Some("Paint the fence"),
            "{mode}"
        );
        // It stays in its project.
        assert!(h.has_row(Pane::Sources, "Paint the fence"));
    }
}

#[gpui::test]
fn the_empty_part_of_a_day_takes_a_drop_stacked_too(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::TwoWeeks);
    h.click_row(Pane::Sources, "Home");
    h.keys("|");
    let (_, from) = h.row(Pane::Sources, "Paint the fence");
    let tuesday = h.day_column(6);
    assert_eq!(tuesday.rows[0].row.item, ItemRef::Placeholder);
    h.drag(from.center(), empty_part(&tuesday));
    assert_eq!(day(&h.vm(), &date(6)), ["Paint the fence"]);
}

/// A full day's rows run on under the days below it: what is painted under
/// the pointer takes the drop, not what is scrolled out of sight there.
#[gpui::test]
fn rows_scrolled_out_of_sight_take_no_drops(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    errands(&mut h, 60, "today");
    h.click_row(Pane::Sources, "Home");
    let (_, from) = h.row(Pane::Sources, "Paint the fence");
    // Today's sixty rows run far under the days below it.
    let sunday = h.day_column(4);
    let today = h.day_column(0);
    let last = today.rows.last().unwrap().bounds;
    assert!(last.bottom() > sunday.bounds.top(), "{last:?}");
    // The headless tools are told what of a day shows.
    let clip = today.clip.expect("today scrolls");
    let shows = format!(
        "shows plan day:{} {} {} {} {}\n",
        date(0),
        f32::from(clip.left()),
        f32::from(clip.top()),
        f32::from(clip.size.width),
        f32::from(clip.size.height)
    );
    assert!(h.layout().describe().contains(&shows), "{shows}");
    let to = sunday.bounds.center();
    let hint = h.drag(from.center(), to);
    assert!(
        match &hint {
            Some(DropAt::Row { row, .. }) => row.list == day_ref(4),
            Some(DropAt::List { list, .. }) => *list == day_ref(4),
            _ => false,
        },
        "{hint:?}"
    );
    assert_eq!(day(&h.vm(), &date(4)), ["Paint the fence"]);
}

#[gpui::test]
fn the_stash_beside_a_project_plans_and_takes_tasks(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Home");
    h.keys("\\");
    // Stash → a day.
    let (_, from) = h.row(Pane::Sources, "Review PR #42");
    let sunday = h.day_column(4);
    h.drag(from.center(), empty_part(&sunday));
    assert_eq!(day(&h.vm(), &date(4)), ["Review PR #42"]);
    // A project's task → the stash's empty part.
    let (_, from) = h.row(Pane::Sources, "Paint the fence");
    let stash = h.list(Pane::Sources, &ListRef::Stash);
    h.drag(from.center(), empty_part(&stash));
    assert!(source_titles(&h.vm(), "Stash").contains(&"Paint the fence".to_owned()));
    assert!(matches!(h.vm().sources.selected, Source::Project { .. }));
}

// ───────────────────────────── the plan's modes ─────────────────────────────

/// Days share the height equally until one needs more; no day loses its
/// header and one row.
#[gpui::test]
fn a_full_day_takes_room_from_the_others(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    let heights = |h: &mut Harness| -> Vec<f32> {
        plan_lists(h)
            .iter()
            .map(|l| f32::from(l.bounds.size.height))
            .collect()
    };
    let before = heights(&mut h);
    assert!(
        before.iter().all(|x| (x - before[0]).abs() < 8.),
        "about equal: {before:?}"
    );
    errands(&mut h, 16, "today");
    let after = heights(&mut h);
    assert!(after[2] > 3. * after[0], "{after:?}");
    assert!((after[0] - after[6]).abs() < 2., "{after:?}");
    let (sum, total): (f32, f32) = (after.iter().sum(), before.iter().sum());
    assert!((sum - total).abs() < 4., "the week still fits: {after:?}");
    // Far too many: today scrolls, the others keep a header and a row.
    errands(&mut h, 60, "today");
    let full = heights(&mut h);
    assert!(full.iter().all(|x| *x >= 46.), "{full:?}");
    let view = h
        .view
        .read_with(&h.cx, |v, _| v.scroll_bounds("week:0"))
        .expect("the week's column");
    let sunday = h.day_column(4);
    assert!(inside(sunday.bounds, view), "Sunday is on screen");
}

/// Keys walk into a day that scrolls, and through a week that doesn't fit.
#[gpui::test]
fn the_focus_scrolls_a_day_and_a_short_week_into_view(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    errands(&mut h, 60, "today");
    h.cx.simulate_resize(size(px(1024.), px(420.)));
    h.settle();
    for title in ["Call the plumber", "Errand 30", "Errand 59", "Vacuum"] {
        while focused(&h.vm()).as_deref() != Some(title) {
            h.cx.simulate_keystrokes("j");
        }
        h.settle();
        h.settle();
        let week = h
            .view
            .read_with(&h.cx, |v, _| v.scroll_bounds("week:0"))
            .expect("the week's column");
        let (_, row) = h.row(Pane::Plan, title);
        assert!(inside(row, week), "{title}: {row:?} not inside {week:?}");
        let list = plan_lists(&mut h)
            .into_iter()
            .find(|l| l.rows.iter().any(|r| r.focused))
            .unwrap();
        let clip = list.clip.expect("a day scrolls");
        assert!(inside(row, clip), "{title}: {row:?} not inside {clip:?}");
    }
}

#[gpui::test]
fn a_month_s_cell_counts_what_it_has_no_room_for(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Month);
    errands(&mut h, 20, "today");
    let today = h.day_column(0);
    assert!(today.hidden > 0, "{today:?}");
    let vm = h.vm();
    let all = vm.plan.days.iter().find(|d| d.is_today).unwrap();
    let all = all.list.rows.len() + all.list.done.len() + all.upcoming.len();
    assert!(all >= 22);
    assert_eq!(today.rows.len() + today.hidden, all);
    let more = format!("more:day:{}", date(0));
    assert!(h.has_button(&more));
    // The rows and the count stay inside the cell.
    let count = h.button(&more);
    assert!(inside(count, today.bounds), "{count:?} in {today:?}");
    // A drop on the count is the day's too.
    let (_, from) = h.row(Pane::Sources, "Buy milk");
    h.drag(from.center(), count.center());
    assert!(day(&h.vm(), &date(0)).contains(&"Buy milk".to_owned()));
    // A click focuses the first row it stands for, and the cell then has
    // them all, scrolling.
    let first = day(&h.vm(), &date(0))[today.rows.len()].clone();
    h.click_button(&more);
    assert_eq!(focused(&h.vm()), Some(first.clone()));
    let today = h.day_column(0);
    assert_eq!(today.hidden, 0);
    h.settle();
    let (_, row) = h.row(Pane::Plan, &first);
    let clip = today.clip.expect("the focused cell scrolls");
    assert!(inside(row, clip), "{row:?} not inside {clip:?}");
}
