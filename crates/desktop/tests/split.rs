//! The split (docs/layout.md): the divider in both directions, the left
//! side's columns, the stash beside a project, the plan's modes as they are
//! painted, and planning: a task dragged from the left side onto a day,
//! wherever in the day it is let go.

mod support;

use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px, size};
use iwilldo_core::{
    CommandId, Event,
    event::{
        DropAt, Edge, Flow, ItemRef, ListRef, NavEvent, PaneId, PlanMode, PointerEvent, Source,
        SplitDirection,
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

// ───────────────────────────── the other edges ─────────────────────────────

fn window_width(h: &mut Harness) -> Pixels {
    h.cx.update(|window, _| window.viewport_size().width)
}

/// A pane's width as painted: from its own bounds or its edge.
fn pane_width(h: &mut Harness, pane: PaneId) -> f32 {
    let width = match pane {
        PaneId::Tree => h.button("divider:tree").center().x,
        PaneId::Section => {
            let id = h.week.home_week.to_string();
            let list = h.list(Pane::Sources, &ListRef::Section { id });
            list.bounds.size.width
        }
        PaneId::Stash => {
            let left = h.button("divider:stash").center().x;
            h.button("divider").center().x - left
        }
        PaneId::Detail => {
            let left = h.button("divider:detail").center().x;
            window_width(h) - left
        }
    };
    f32::from(width)
}

fn permille(h: &Harness, pane: PaneId) -> Option<u32> {
    let sizes = h.vm().layout.sizes;
    match pane {
        PaneId::Tree => sizes.tree,
        PaneId::Section => sizes.section,
        PaneId::Stash => sizes.stash,
        PaneId::Detail => sizes.detail,
    }
}

/// Home beside its stash, with the detail pane open.
fn all_panes(cx: &mut TestAppContext) -> Harness {
    let mut h = Harness::plan(cx, PlanMode::Today);
    h.cx.simulate_resize(size(px(2400.), px(1000.)));
    h.click_row(Pane::Sources, "Home");
    h.keys("\\");
    h.click_row(Pane::Sources, "Vacuum");
    h.keys("v");
    assert!(h.has_button("divider:detail"));
    h.take_events();
    h
}

/// Every edge follows the pointer, tells the core once, when it is let go,
/// and a double click forgets the width.
#[gpui::test]
fn every_edge_drags_and_a_double_click_forgets_it(cx: &mut TestAppContext) {
    let mut h = all_panes(cx);
    let none = Modifiers::none();
    for (pane, name, by, wider) in [
        (PaneId::Tree, "divider:tree", -40., -40.),
        (PaneId::Section, "divider:section:0", 30., 30.),
        // The third column's edge: all three grow, it stays under the
        // pointer.
        (PaneId::Section, "divider:section:1", 40., 20.),
        (PaneId::Stash, "divider:stash", -24., 24.),
        (PaneId::Detail, "divider:detail", -60., 60.),
    ] {
        if !h.has_button(name) {
            panic!("no {name}:\n{}", h.layout().describe());
        }
        let before = pane_width(&mut h, pane);
        let grab = h.button(name);
        assert!(grab.size.width >= px(8.), "{name}: {grab:?}");
        assert_eq!(permille(&h, pane).is_some(), name.ends_with(":1"));
        let from = grab.center();
        h.cx.simulate_mouse_down(from, MouseButton::Left, none);
        h.cx.simulate_mouse_move(from + point(px(by / 2.), px(40.)), MouseButton::Left, none);
        h.settle();
        let half = pane_width(&mut h, pane);
        assert!(
            (half - before - wider / 2.).abs() < 1.,
            "{name} follows: {before} → {half}"
        );
        assert!(
            h.events().is_empty(),
            "{name}: the core hears of it on release"
        );
        let to = from + point(px(by), px(40.));
        h.cx.simulate_mouse_move(to, MouseButton::Left, none);
        h.cx.simulate_mouse_up(to, MouseButton::Left, none);
        h.settle();
        let after = pane_width(&mut h, pane);
        assert!(
            (after - before - wider).abs() < 2.,
            "{name}: {before} → {after}"
        );
        assert!(
            (f32::from(h.button(name).center().x - to.x)).abs() < 3.,
            "{name} is under the pointer"
        );
        let share = f32::from(window_width(&mut h)) / 1000.;
        let sized = permille(&h, pane).expect("the core has it");
        assert!((sized as f32 * share - after).abs() < 2., "{name}: {sized}");
        assert_eq!(
            h.events(),
            [debug(Event::Nav(NavEvent::SetPaneSize {
                pane,
                permille: Some(sized)
            }))]
        );
        // Let go, it follows no more.
        h.cx.simulate_mouse_move(from, None, none);
        h.settle();
        assert!((pane_width(&mut h, pane) - after).abs() < 0.5);
        h.take_events();
    }
    for (pane, name) in [
        (PaneId::Detail, "divider:detail"),
        (PaneId::Stash, "divider:stash"),
        (PaneId::Section, "divider:section:0"),
        (PaneId::Tree, "divider:tree"),
    ] {
        let at = h.button(name).center();
        h.double_click(at);
        assert_eq!(
            h.events(),
            [debug(Event::Nav(NavEvent::SetPaneSize {
                pane,
                permille: None
            }))]
        );
        assert_eq!(permille(&h, pane), None);
    }
}

/// An edge stops where a pane would get too small to use, whatever the
/// pointer does, and a window that shrinks hides no pane.
#[gpui::test]
fn no_edge_hides_a_pane(cx: &mut TestAppContext) {
    let mut h = all_panes(cx);
    for (name, dx) in [
        ("divider:tree", -2000.),
        ("divider:tree", 2000.),
        ("divider:stash", -2000.),
        ("divider:stash", 2000.),
        ("divider:detail", -2000.),
        ("divider:detail", 2000.),
        ("divider:section:0", -2000.),
        ("divider:section:0", 2000.),
    ] {
        let from = h.button(name).center();
        h.drag(from, from + point(px(dx), px(0.)));
        let tree = pane_width(&mut h, PaneId::Tree);
        let stash = pane_width(&mut h, PaneId::Stash);
        let detail = pane_width(&mut h, PaneId::Detail);
        let lists =
            f32::from(h.button("divider:stash").center().x - h.button("divider:tree").center().x);
        let plan =
            f32::from(h.button("divider:detail").center().x - h.button("divider").center().x);
        let widths = [tree, lists, stash, plan, detail];
        assert!(
            widths.iter().all(|w| *w >= 120.),
            "{name} by {dx}: tree, lists, stash, plan, detail = {widths:?}"
        );
    }
    h.cx.simulate_resize(size(px(1024.), px(700.)));
    h.settle();
    for name in ["Home", "Vacuum"] {
        assert!(h.has_row(Pane::Sources, name));
    }
    let edges = ["divider:tree", "divider:stash", "divider", "divider:detail"]
        .map(|name| f32::from(h.button(name).center().x));
    assert!(edges.windows(2).all(|e| e[1] - e[0] >= 120.), "{edges:?}");
    assert!(1024. - edges[3] >= 120., "{edges:?}");
}

/// A week as a row: seven columns as wide as each other, which scroll
/// sideways before they get too narrow, with the focused day in sight.
#[gpui::test]
fn a_week_across_scrolls_sideways_rather_than_squeeze(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.keys("g p");
    assert_eq!(h.vm().layout.plan_flow, Flow::Across);
    h.keys("|");
    // Stacked has a flow of its own, across from the start.
    assert_eq!(h.vm().layout.plan_flow, Flow::Across);
    let days = plan_lists(&mut h);
    assert_eq!(days.len(), 7);
    let width = window_width(&mut h);
    for pair in days.windows(2) {
        assert!(left_of(pair[0].bounds, pair[1].bounds));
        assert_eq!(pair[0].bounds.top(), pair[1].bounds.top());
        // But for the line between them and rounding.
        let differ = pair[0].bounds.size.width - pair[1].bounds.size.width;
        assert!(differ.abs() <= px(2.), "{differ}");
    }
    assert!(
        days[6].bounds.right() <= width + px(0.5),
        "{width} {days:#?}"
    );
    h.cx.simulate_resize(size(px(700.), px(700.)));
    h.settle();
    let days = plan_lists(&mut h);
    assert!(days[0].bounds.size.width >= px(140.));
    assert!(days[6].bounds.right() > px(700.), "the row scrolls");
    // A task on Sunday, focused: its column comes into view.
    errands(&mut h, 1, "sunday");
    let (row, _) = h.row(Pane::Plan, "Errand 00");
    h.core
        .core
        .borrow_mut()
        .send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: iwilldo_core::event::Modifiers::default(),
        }));
    h.settle();
    assert_eq!(focused(&h.vm()).as_deref(), Some("Errand 00"));
    let (_, row) = h.row(Pane::Plan, "Errand 00");
    assert!(row.right() <= px(700.), "{row:?}");
}

/// Two weeks across are two rows; today has what is overdue on its left.
#[gpui::test]
fn two_weeks_and_today_across(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::TwoWeeks);
    h.keys("g p");
    let days = plan_lists(&mut h);
    assert_eq!(days.len(), 14);
    assert_eq!(days[0].bounds.left(), days[7].bounds.left());
    assert!(above(days[0].bounds, days[7].bounds));
    assert!(left_of(days[7].bounds, days[8].bounds));
    h.click_button("plan-mode:today");
    let across = |h: &mut Harness| {
        let overdue = h.list(Pane::Plan, &ListRef::Overdue).bounds;
        let today = h.day_column(0).bounds;
        left_of(overdue, today)
    };
    assert!(!across(&mut h), "side by side it runs down");
    h.keys("g p");
    assert!(across(&mut h));
}

// ───────────────────────────── the plan's modes ─────────────────────────────

/// Days share the height equally until one needs more; no day loses its
/// header and one row.
#[gpui::test]
fn a_full_day_takes_room_from_the_others(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    // Room enough that no day needs more than its share.
    h.cx.simulate_resize(size(px(1536.), px(1400.)));
    h.settle();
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
