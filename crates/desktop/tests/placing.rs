//! Quick add (docs/layout.md): the name in a popup, then a place picked
//! with the arrows or the mouse, then the new task focused and in view.

mod support;

use gpui::{Bounds, Pixels, Point, TestAppContext, point, px};
use iwilldo_core::{
    CommandId, Event,
    event::{ListRef, NavEvent, PlanMode},
};
use iwilldo_desktop::{LineMode, Pane, layout::ListBox};
use support::{seed::date, *};

/// The local space with Home open and its three lists side by side.
fn home(cx: &mut TestAppContext) -> Harness {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Sources, "Home");
    h
}

fn name(h: &mut Harness, text: &str) {
    h.keys("ctrl-a");
    h.type_text(text);
    h.keys("enter");
}

/// The painted list the ghost is in, by title, and the ghost.
fn ghost(h: &mut Harness) -> Option<(String, Bounds<Pixels>)> {
    let layout = h.layout();
    let mut lists = layout.lists.iter().filter(|l| l.ghost.is_some());
    let list = lists.next()?;
    assert!(lists.next().is_none(), "one ghost: {}", layout.describe());
    let vm = h.vm();
    let sections = vm.sources.lists.iter().chain(&vm.sources.stash);
    let title = sections
        .filter(|l| l.list == list.list)
        .map(|l| l.title.clone())
        .next();
    Some((title.expect("a source list"), list.ghost.unwrap()))
}

fn ghost_list(h: &mut Harness) -> Option<String> {
    ghost(h).map(|(title, _)| title)
}

fn section(h: &mut Harness, title: &str) -> ListBox {
    let list = source_list(&h.vm(), title).expect(title).list.clone();
    h.list(Pane::Sources, &list)
}

/// The empty part of a list, under its last row.
fn empty_part(list: &ListBox) -> Point<Pixels> {
    point(list.bounds.center().x, list.bounds.bottom() - px(12.))
}

fn assert_added_and_focused(h: &mut Harness, title: &str) {
    assert!(h.vm().placing.is_none());
    assert_eq!(focused(&h.vm()).as_deref(), Some(title));
    let focus = h
        .layout()
        .lists
        .iter()
        .flat_map(|l| l.rows.clone())
        .find(|r| r.focused)
        .expect("the focused row is painted");
    assert_eq!(focus.title, title);
}

#[gpui::test]
fn a_name_then_arrows_then_enter(cx: &mut TestAppContext) {
    let mut h = home(cx);
    assert!(h.layout().input("line").is_none(), "no line in the bar");
    h.keys("ctrl-a");
    assert!(h.layout().input("line").is_some(), "the popup asks a name");
    h.type_text("Buy paint");
    assert!(!h.has_button("capture-preview"), "a plain name says it all");
    h.keys("enter");
    assert!(h.layout().input("line").is_none());
    assert_eq!(h.vm().placing.expect("placing").title, "Buy paint");
    // The leftmost list first; the arrows move over the lists.
    assert_eq!(ghost_list(&mut h).as_deref(), Some("Week"));
    h.keys("right");
    assert_eq!(ghost_list(&mut h).as_deref(), Some("Month"));
    h.keys("right");
    assert_eq!(ghost_list(&mut h).as_deref(), Some("Ideas"));
    h.keys("left enter");
    assert_eq!(ghost_list(&mut h), None);
    assert!(source_titles(&h.vm(), "Month").contains(&"Buy paint".to_owned()));
    assert_added_and_focused(&mut h, "Buy paint");
}

/// Left of the lists is the tree: another project's first list takes the
/// highlight, and Right goes into its lists.
#[gpui::test]
fn the_tree_is_part_of_the_way(cx: &mut TestAppContext) {
    let mut h = home(cx);
    name(&mut h, "Buy paint");
    h.keys("left");
    let marked = |h: &mut Harness| {
        let layout = h.layout();
        let rows = layout.lists.iter().flat_map(|l| l.rows.clone());
        rows.filter(|r| r.target)
            .map(|r| r.title)
            .collect::<Vec<_>>()
    };
    assert_eq!(marked(&mut h), ["Home"]);
    h.keys("down");
    assert_eq!(marked(&mut h), ["Work"]);
    assert_eq!(ghost_list(&mut h).as_deref(), Some("Week"));
    assert_eq!(h.vm().placing.unwrap().destination, "Work › Week");
    h.keys("enter");
    assert!(source_titles(&h.vm(), "Week").contains(&"Buy paint".to_owned()));
    assert!(h.has_row(Pane::Sources, "Prepare slides"), "Work is open");
    assert_added_and_focused(&mut h, "Buy paint");
}

#[gpui::test]
fn t_puts_it_on_today(cx: &mut TestAppContext) {
    let mut h = home(cx);
    name(&mut h, "Buy paint");
    h.keys("t");
    assert!(day(&h.vm(), &date(0)).contains(&"Buy paint".to_owned()));
    assert_added_and_focused(&mut h, "Buy paint");
}

#[gpui::test]
fn escape_goes_back_to_the_name_then_out(cx: &mut TestAppContext) {
    let mut h = home(cx);
    name(&mut h, "Buy paint");
    h.keys("escape");
    assert!(h.vm().placing.is_none());
    assert_eq!(h.line_text(), "Buy paint", "the name is still there");
    h.type_text("s");
    h.keys("enter");
    assert_eq!(h.vm().placing.expect("placing").title, "Buy paints");
    h.keys("escape escape");
    assert!(h.vm().placing.is_none() && h.vm().editing.is_none());
    assert_eq!(
        h.view.read_with(&h.cx, |v, _| v.line().clone()),
        LineMode::Idle
    );
    assert!(!all_rows(&h.vm()).iter().any(|r| r.title == "Buy paints"));
    // The keys are the panes' again.
    h.take_events();
    h.keys("j");
    assert_eq!(
        h.events(),
        [debug(Event::Command {
            command: CommandId::FocusDown
        })]
    );
}

#[gpui::test]
fn the_bar_s_button_and_the_placing_bar_do_what_the_keys_do(cx: &mut TestAppContext) {
    let mut h = home(cx);
    assert!(!h.has_button("placing"));
    h.click_button("quick-add");
    assert!(h.layout().input("line").is_some());
    h.type_text("Buy paint");
    h.keys("enter");
    h.click_button("placing:rename");
    assert_eq!(h.line_text(), "Buy paint");
    h.keys("enter");
    h.click_button("placing:drop");
    assert!(source_titles(&h.vm(), "Week").contains(&"Buy paint".to_owned()));
    name(&mut h, "Buy brushes");
    h.click_button("placing:today");
    assert!(day(&h.vm(), &date(0)).contains(&"Buy brushes".to_owned()));
    assert!(!h.has_button("placing"));
}

/// The mouse places too: a list's empty part, its rows, or a day.
#[gpui::test]
fn a_click_puts_it_where_it_is(cx: &mut TestAppContext) {
    let mut h = home(cx);
    name(&mut h, "In ideas");
    let ideas = section(&mut h, "Ideas");
    h.take_events();
    h.click(empty_part(&ideas));
    assert_eq!(
        h.events(),
        [debug(Event::Nav(NavEvent::PlaceIn {
            list: ideas.list.clone()
        }))]
    );
    assert!(source_titles(&h.vm(), "Ideas").contains(&"In ideas".to_owned()));
    assert_added_and_focused(&mut h, "In ideas");

    // On a row: its list, once.
    name(&mut h, "In month");
    h.take_events();
    h.click_row(Pane::Sources, "Paint the fence");
    assert_eq!(h.events().len(), 1);
    assert!(source_titles(&h.vm(), "Month").contains(&"In month".to_owned()));

    name(&mut h, "On Friday");
    let friday = h.day_column(2);
    assert!(matches!(friday.list, ListRef::Day { .. }));
    h.click(empty_part(&friday));
    assert!(day(&h.vm(), &date(2)).contains(&"On Friday".to_owned()));
    assert_added_and_focused(&mut h, "On Friday");

    // Without a task to place, the same click does nothing.
    let ideas = section(&mut h, "Ideas");
    h.take_events();
    h.click(empty_part(&ideas));
    assert_eq!(h.events(), Vec::<String>::new());
}

/// A long list shows its end, where the task goes, and then the task.
#[gpui::test]
fn the_ghost_and_the_new_task_come_into_view(cx: &mut TestAppContext) {
    let mut h = home(cx);
    for n in 0..60 {
        h.core.core.borrow_mut().send(Event::Capture {
            text: format!("Errand {n:02} #home/week"),
        });
    }
    h.settle();
    let view = section(&mut h, "Week").clip.expect("the list scrolls");
    name(&mut h, "Buy paint");
    h.settle();
    let (_, ghost) = ghost(&mut h).expect("a ghost");
    assert!(
        view.top() <= ghost.top() && ghost.bottom() <= view.bottom(),
        "{ghost:?} in {view:?}"
    );
    h.keys("enter");
    h.settle();
    assert_added_and_focused(&mut h, "Buy paint");
    let (_, row) = h.row(Pane::Sources, "Buy paint");
    assert!(
        view.top() <= row.top() && row.bottom() <= view.bottom(),
        "{row:?} in {view:?}"
    );
}
