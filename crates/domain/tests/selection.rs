//! Port of the fork's `apps/slices/src/space/selection.test.ts`
//! (`appHandleDropMany`, the move dialog over a selection, copy + paste),
//! plus the selection toggle.
//!
//! Adaptation: a selection's day row `entry-c` is `DayEntry(c)` for drops;
//! the paste and move actions take the items behind the rows (the core
//! resolves rows to tasks, as the fork's `itemsOfListItems`).

mod common;

use common::*;
use iwilldo_domain::drop::{DropSource, DropTarget, Edge, drop, paste_copies};
use iwilldo_domain::model::{ChecklistParent, Creator, TaskState};
use iwilldo_domain::ops::{move_to_project, toggle_done};
use iwilldo_domain::{Id, SpaceData};

const DAY: &str = "2026-10-01";

/// `selection.test.ts:46-110`.
fn seed() -> SpaceData {
    let ada = Creator {
        user: Some(id("ada")),
        agent: Some(id("assistant")),
    };
    let mut a = task("a", "s1", "a0");
    a.created_by = ada;
    let mut check = checklist_item("check-a", ChecklistParent::Task(id("a")), "a0");
    check.text = "step".into();
    check.created_by = ada;
    space()
        .with_project(project("p1", "a0"))
        .with_project(project("p2", "a1"))
        .with_section(section("s1", "p1", ""))
        .with_section(section("s2", "p2", ""))
        .with_task(a)
        .with_task(task("b", "s1", "a1"))
        .with_task(on_day(task("c", "s1", "a2"), DAY, "a0"))
        .with_task(done(task("d", "s1", "a3"), 1))
        .with_task(task("x", "s2", "a0"))
        .with_task(task("y", "s2", "a1"))
        .with_item(check)
}

fn xy() -> [DropSource; 2] {
    [DropSource::Task(id("x")), DropSource::Task(id("y"))]
}

fn dropped(target: DropTarget, sources: &[DropSource], edge: Edge) -> SpaceData {
    let mut env = Env::default();
    let mut space = seed();
    let writes = drop(&space, &mut env.ctx(), sources, target, edge);
    space.apply(&writes);
    space
}

/// `selection.test.ts:134` "keeps drops in order on %s %s %s" (section
/// targets).
#[test]
fn keeps_drops_in_order_in_sections() {
    let cases: [(DropTarget, Edge, [&str; 5]); 5] = [
        (
            DropTarget::Task(id("b")),
            Edge::Top,
            ["a", "x", "y", "b", "c"],
        ),
        (
            DropTarget::Task(id("b")),
            Edge::Bottom,
            ["a", "b", "x", "y", "c"],
        ),
        (
            DropTarget::Section(id("s1")),
            Edge::Top,
            ["x", "y", "a", "b", "c"],
        ),
        (
            DropTarget::Section(id("s1")),
            Edge::Bottom,
            ["a", "b", "c", "x", "y"],
        ),
        (
            DropTarget::Project(id("p1")),
            Edge::Bottom,
            ["a", "b", "c", "x", "y"],
        ),
    ];
    for (target, edge, expected) in cases {
        let space = dropped(target, &xy(), edge);
        assert_eq!(section_order(&space, "s1"), expected, "{target:?} {edge:?}");
    }
}

/// `selection.test.ts:149` "keeps drops in order on %s %s %s" (day
/// targets).
#[test]
fn keeps_drops_in_order_in_days() {
    let cases: [(DropTarget, Edge, [&str; 3]); 4] = [
        (DropTarget::Day(date(DAY)), Edge::Top, ["x", "y", "c"]),
        (DropTarget::Day(date(DAY)), Edge::Bottom, ["c", "x", "y"]),
        (DropTarget::DayEntry(id("c")), Edge::Top, ["x", "y", "c"]),
        (DropTarget::DayEntry(id("c")), Edge::Bottom, ["c", "x", "y"]),
    ];
    for (target, edge, expected) in cases {
        let space = dropped(target, &xy(), edge);
        assert_eq!(day_order(&space, DAY), expected, "{target:?} {edge:?}");
    }
}

/// The same order rule into the stash (prepend or append several rows).
#[test]
fn keeps_drops_in_order_in_the_stash() {
    let space = dropped(DropTarget::Stash, &xy(), Edge::Top);
    assert_eq!(stash_order(&space), ["x", "y"]);
    let mut env = Env::default();
    let mut space = space;
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::Task(id("a")), DropSource::Task(id("b"))],
        DropTarget::Stash,
        Edge::Top,
    );
    space.apply(&writes);
    assert_eq!(stash_order(&space), ["a", "b", "x", "y"]);
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::Task(id("c"))],
        DropTarget::StashEntry(id("b")),
        Edge::Bottom,
    );
    space.apply(&writes);
    assert_eq!(stash_order(&space), ["a", "b", "c", "x", "y"]);
}

/// `selection.test.ts:163` "skips drops onto themselves and keeps the
/// rest".
#[test]
fn skips_drops_onto_themselves_and_keeps_the_rest() {
    let sources = [
        DropSource::Task(id("b")),
        DropSource::Task(id("x")),
        DropSource::Task(id("y")),
    ];
    let space = dropped(DropTarget::Task(id("b")), &sources, Edge::Bottom);
    assert_eq!(section_order(&space, "s1"), ["a", "b", "x", "y", "c"]);
}

/// `selection.test.ts:202` "moves entries' tasks to a project in order and
/// keeps them scheduled".
#[test]
fn moves_entries_tasks_to_a_project_in_order_and_keeps_them_scheduled() {
    let mut env = Env::default();
    let mut space = seed();
    let writes = move_to_project(&space, &mut env.ctx(), &ids(&["c", "a"]), id("p2")).unwrap();
    space.apply(&writes);
    assert_eq!(section_order(&space, "s2"), ["x", "y", "c", "a"]);
    assert_eq!(space.tasks[&id("c")].day.as_ref().unwrap().date, date(DAY));
}

fn paste(space: &mut SpaceData, env: &mut Env, items: &[&str], target: DropTarget) -> Vec<Id> {
    let (copies, writes) =
        paste_copies(space, &mut env.ctx(), &ids(items), target, Edge::Bottom).unwrap();
    space.apply(&writes);
    copies
}

/// `selection.test.ts:228` "pastes copies in order after the target and
/// keeps the originals".
#[test]
fn pastes_copies_in_order_after_the_target_and_keeps_the_originals() {
    let mut env = Env::default();
    let mut space = seed();
    let copies = paste(&mut space, &mut env, &["a", "c"], DropTarget::Task(id("x")));
    let [copy_a, copy_c] = copies[..] else {
        panic!("{copies:?}")
    };
    assert_eq!(
        section_order(&space, "s2"),
        ["x".to_owned(), name(copy_a), name(copy_c), "y".to_owned()]
    );
    assert_eq!(section_order(&space, "s1"), ["a", "b", "c"]);
    assert_eq!(day_order(&space, DAY), ["c"]);
    let checklist = iwilldo_domain::query::checklist(&space, ChecklistParent::Task(copy_a));
    let texts: Vec<&str> = checklist
        .iter()
        .map(|i| space.checklist[i].text.as_str())
        .collect();
    assert_eq!(texts, ["step"]);
}

/// `selection.test.ts:252` "records whoever pastes as the creator of the
/// copies".
#[test]
fn records_whoever_pastes_as_the_creator_of_the_copies() {
    let mut env = Env {
        actor: Creator {
            user: Some(id("bob")),
            agent: None,
        },
        ..Env::default()
    };
    let mut space = seed();
    let copies = paste(&mut space, &mut env, &["a"], DropTarget::Task(id("x")));
    let bob = Creator {
        user: Some(id("bob")),
        agent: None,
    };
    assert_eq!(space.tasks[&copies[0]].created_by, bob);
    let item = iwilldo_domain::query::checklist(&space, ChecklistParent::Task(copies[0]))[0];
    assert_eq!(space.checklist[&item].created_by, bob);
}

/// `selection.test.ts:273` "schedules copies pasted into a daily list next
/// to their originals".
#[test]
fn schedules_copies_pasted_into_a_day_next_to_their_originals() {
    let mut env = Env::default();
    let mut space = seed();
    let copies = paste(&mut space, &mut env, &["a"], DropTarget::DayEntry(id("c")));
    let copy_a = name(copies[0]);
    assert_eq!(day_order(&space, DAY), ["c".to_owned(), copy_a.clone()]);
    assert_eq!(
        section_order(&space, "s1"),
        ["a".to_owned(), copy_a, "b".into(), "c".into()]
    );
}

/// `selection.test.ts:289` "leaves nothing behind when the target rejects
/// the copies".
#[test]
fn leaves_nothing_behind_when_the_target_rejects_the_copies() {
    let mut env = Env::default();
    let space = seed();
    let (copies, writes) = paste_copies(
        &space,
        &mut env.ctx(),
        &ids(&["a"]),
        DropTarget::Task(id("d")),
        Edge::Bottom,
    )
    .unwrap();
    assert_eq!(copies, vec![]);
    assert_eq!(writes, vec![]);
}

/// `selection.test.ts:308` "pastes copies of done tasks as todo".
#[test]
fn pastes_copies_of_done_tasks_as_todo() {
    let mut env = Env::default();
    let mut space = seed();
    let copies = paste(&mut space, &mut env, &["d"], DropTarget::Task(id("x")));
    let copy = &space.tasks[&copies[0]];
    assert_eq!(copy.state, TaskState::Todo);
    assert_eq!(
        section_order(&space, "s2"),
        ["x".to_owned(), name(copies[0]), "y".to_owned()]
    );
}

/// Cut + paste is a drop after the focused row (`moveSelection(keys,
/// target, "bottom")`), with every drop rule: day rows pasted into the stash
/// leave their day.
#[test]
fn cut_and_paste_is_a_drop_after_the_focused_row() {
    let mut env = Env::default();
    let mut space = seed();
    space.tasks.get_mut(&id("x")).unwrap().stash = Some("V".into());
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::DayEntry(id("c"))],
        DropTarget::StashEntry(id("x")),
        Edge::Bottom,
    );
    space.apply(&writes);
    assert_eq!(stash_order(&space), ["x", "c"]);
    assert_eq!(space.tasks[&id("c")].day, None);
}

/// The selection toggle (`setListItemsTaskState`): done if any is todo,
/// else todo; one shared `toggled_at`; a task selected twice counts once.
#[test]
fn the_selection_toggle_sets_one_state_and_one_time() {
    let mut env = Env::default();
    let mut space = seed();
    let writes = toggle_done(&space, &mut env.ctx(), &ids(&["c", "c", "a", "d"])).unwrap();
    space.apply(&writes);
    for n in ["a", "c", "d"] {
        assert_eq!(space.tasks[&id(n)].state, TaskState::Done, "{n}");
    }
    assert_eq!(space.tasks[&id("b")].state, TaskState::Todo);
    assert_eq!(space.tasks[&id("a")].toggled_at, env.now_ms);
    assert_eq!(
        space.tasks[&id("d")].toggled_at,
        1,
        "already done: untouched"
    );
    env.now_ms += 1;
    let writes = toggle_done(&space, &mut env.ctx(), &ids(&["a", "d"])).unwrap();
    space.apply(&writes);
    assert_eq!(space.tasks[&id("a")].state, TaskState::Todo);
    assert_eq!(space.tasks[&id("d")].state, TaskState::Todo);
    assert_eq!(space.tasks[&id("d")].toggled_at, env.now_ms);
    assert!(toggle_done(&space, &mut env.ctx(), &ids(&["missing"])).is_err());
}
