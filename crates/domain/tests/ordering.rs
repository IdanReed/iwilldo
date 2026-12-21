//! List order and positions: how each list reads (`ordering-and-moves.md`
//! §3), where operations put things, and their errors.
//!
//! Ports: `checklistItems.test.ts` (all three), `stashEntries.test.ts:198`,
//! `calendarModel.test.ts:231` (a drop's position in a day; adapted to day
//! rows and columns), `utils.test.ts` (adapted: dates are calendar dates).

mod common;

use common::*;
use iwilldo_domain::drop::{DropSource, DropTarget, Edge, drop};
use iwilldo_domain::model::{ChecklistParent, Nature, TaskState};
use iwilldo_domain::ops::{
    NewTask, Position, TaskPatch, add_checklist_item, create_task, delete_checklist_items,
    edit_checklist_item, move_to_project, move_to_section, schedule, stash, toggle_checklist_item,
    update_tasks,
};
use iwilldo_domain::query::{SectionItem, checklist, day_list, section_items, stash_list};
use iwilldo_domain::{ErrorKind, LocalDate, SpaceData};

// ───────────────────────────── checklists ─────────────────────────────

fn checklist_names(space: &SpaceData, parent: ChecklistParent) -> Vec<String> {
    names(&checklist(space, parent))
}

fn with_items(items: &[(&str, bool)]) -> SpaceData {
    let parent = ChecklistParent::Task(id("task-1"));
    let mut space = space()
        .with_section(section("s", "p", "V"))
        .with_task(task("task-1", "s", "V"));
    for (i, (n, done)) in items.iter().enumerate() {
        let mut item = checklist_item(n, parent, &((b'a' + i as u8) as char).to_string());
        item.done = *done;
        space = space.with_item(item);
    }
    space
}

/// `checklistItems.test.ts:74` "moves a newly done item before the first
/// existing done item".
#[test]
fn a_newly_done_item_goes_before_the_first_done_item() {
    let mut env = Env::default();
    let mut space = with_items(&[
        ("todo-1", false),
        ("todo-2", false),
        ("done-1", true),
        ("done-2", true),
    ]);
    space.apply(&toggle_checklist_item(&space, &mut env.ctx(), id("todo-1")).unwrap());
    let parent = ChecklistParent::Task(id("task-1"));
    assert_eq!(
        checklist_names(&space, parent),
        ["todo-2", "todo-1", "done-1", "done-2"]
    );
    let item = &space.checklist[&id("todo-1")];
    assert!(item.done);
    assert_eq!(item.checked_at, Some(env.now_ms));
}

/// `checklistItems.test.ts:87` "moves a newly done item to the bottom when
/// there are no done siblings".
#[test]
fn a_newly_done_item_goes_to_the_bottom_without_done_siblings() {
    let mut env = Env::default();
    let mut space = with_items(&[("todo-1", false), ("todo-2", false), ("todo-3", false)]);
    space.apply(&toggle_checklist_item(&space, &mut env.ctx(), id("todo-1")).unwrap());
    let parent = ChecklistParent::Task(id("task-1"));
    assert_eq!(
        checklist_names(&space, parent),
        ["todo-2", "todo-3", "todo-1"]
    );
}

/// `checklistItems.test.ts:100` "ignores an editor save after its checklist
/// item was deleted".
#[test]
fn an_edit_after_the_item_was_deleted_is_ignored() {
    let mut env = Env::default();
    let mut space = with_items(&[("removed", false)]);
    space.apply(&delete_checklist_items(&space, &mut env.ctx(), &ids(&["removed"])).unwrap());
    assert_eq!(
        edit_checklist_item(&space, &mut env.ctx(), id("removed"), "stale-draft").unwrap(),
        vec![]
    );
    assert_eq!(
        checklist_names(&space, ChecklistParent::Task(id("task-1"))),
        Vec::<String>::new()
    );
    let err = edit_checklist_item(&space, &mut env.ctx(), id("never"), "x").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn unchecking_keeps_the_key_and_clears_checked_at() {
    let mut env = Env::default();
    let mut space = with_items(&[("a", false), ("b", true)]);
    let before = space.checklist[&id("b")].key.clone();
    space.apply(&toggle_checklist_item(&space, &mut env.ctx(), id("b")).unwrap());
    let b = &space.checklist[&id("b")];
    assert!(!b.done);
    assert_eq!((b.key.clone(), b.checked_at), (before, None));
}

#[test]
fn checklist_items_are_added_where_asked_and_edited_trimmed() {
    let mut env = Env::default();
    let parent = ChecklistParent::Task(id("task-1"));
    let mut space = with_items(&[("x", false), ("y", false)]);
    for (text, position) in [
        ("last", Position::Last),
        ("first", Position::First),
        ("before y", Position::Before(id("y"))),
        ("after x", Position::After(id("x"))),
    ] {
        let created = add_checklist_item(
            &space,
            &mut env.ctx(),
            parent,
            &format!("  {text}  "),
            position,
        )
        .unwrap();
        space.apply(&created.writes);
    }
    let texts: Vec<String> = checklist(&space, parent)
        .iter()
        .map(|i| space.checklist[i].text.clone())
        .collect();
    assert_eq!(texts, ["first", "x", "after x", "before y", "y", "last"]);
    let err = add_checklist_item(
        &space,
        &mut env.ctx(),
        parent,
        "z",
        Position::Before(id("nope")),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    let err = add_checklist_item(
        &space,
        &mut env.ctx(),
        ChecklistParent::Task(id("nope")),
        "z",
        Position::Last,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    space.apply(&edit_checklist_item(&space, &mut env.ctx(), id("x"), "  edited ").unwrap());
    assert_eq!(space.checklist[&id("x")].text, "edited");
}

// ───────────────────────────── list orders ─────────────────────────────

/// `stashEntries.test.ts:198` "batch joins entries with tasks and applies
/// state-specific ordering" (the fork's orphan entry has no counterpart: a
/// stash position is a register of its task).
#[test]
fn the_stash_orders_todo_by_key_and_done_by_toggle_time_then_id() {
    let space = space()
        .with_task(stashed(task("todo-second", "s", "b"), "c"))
        .with_task(stashed(done(task("done-old", "s", "c"), 100), "b"))
        .with_task(stashed(task("todo-first", "s", "a"), "a"))
        .with_task(stashed(done(task("done-new", "s", "d"), 200), "d"))
        .with_task(stashed(done(task("done-zeta", "s", "e"), 200), "e"))
        .with_task(stashed(done(task("done-alpha", "s", "f"), 200), "f"));
    let view = stash_list(&space);
    assert_eq!(names(&view.todo), ["todo-first", "todo-second"]);
    assert_eq!(
        names(&view.done),
        ["done-alpha", "done-new", "done-zeta", "done-old"]
    );
}

/// Deviation `order-1`: tasks and templates of a section by `(key, id)`
/// across kinds; done tasks by toggle time desc, then id desc.
#[test]
fn a_section_lists_tasks_and_templates_by_key_then_id_and_done_by_time() {
    let space = space()
        .with_project(project("p", "V"))
        .with_section(section("s", "p", "V"))
        .with_task(task("b", "s", "k"))
        .with_template(template("a", "s", "k"))
        .with_task(task("c", "s", "V"))
        .with_template(template("d", "s", "z"))
        .with_task(done(task("e", "s", "0"), 5))
        .with_task(done(task("f", "s", "1"), 5))
        .with_task(done(task("g", "s", "2"), 9))
        .with_task(task("other", "s2", "a"));
    let view = section_items(&space, id("s"));
    assert_eq!(
        view.todo,
        [
            SectionItem::Task(id("c")),
            SectionItem::Template(id("a")),
            SectionItem::Task(id("b")),
            SectionItem::Template(id("d")),
        ]
    );
    assert_eq!(names(&view.done), ["g", "f", "e"]);
}

#[test]
fn a_day_lists_todo_by_key_and_done_by_toggle_time_then_list_order() {
    let d = "2026-03-02";
    let space = space()
        .with_task(on_day(task("b", "s", "V"), d, "b"))
        .with_task(on_day(task("a", "s", "V"), d, "a"))
        .with_task(on_day(done(task("x", "s", "V"), 5), d, "c"))
        .with_task(on_day(done(task("w", "s", "V"), 5), d, "d"))
        .with_task(on_day(done(task("y", "s", "V"), 9), d, "e"))
        .with_task(on_day(task("elsewhere", "s", "V"), "2026-03-03", "a"));
    let view = day_list(&space, date(d));
    assert_eq!(names(&view.todo), ["a", "b"]);
    assert_eq!(names(&view.done), ["y", "x", "w"]);
}

// ───────────── calendarModel.test.ts:231: a drop's place in a day ─────────────

fn day_of(keys: &[(&str, &str)]) -> SpaceData {
    let mut space = space();
    for (n, key) in keys {
        space = space.with_task(on_day(task(n, "s", "V"), "2026-10-30", key));
    }
    space.with_task(on_day(task("x", "s", "V"), "2026-10-29", "a2"))
}

fn drop_on(space: &SpaceData, source: DropSource, target: DropTarget, edge: Edge) -> SpaceData {
    let mut env = Env::default();
    let writes = drop(space, &mut env.ctx(), &[source], target, edge);
    space.applied(&writes)
}

/// `calendarModel.test.ts:231` "places a card dropped in a plan day in the
/// day's list order".
#[test]
fn places_a_card_dropped_in_a_day_in_the_days_order() {
    let day = "2026-10-30";
    let base = day_of(&[("a", "a1"), ("b", "a2"), ("c", "a3")]);
    let row = |n: &str| DropTarget::DayEntry(id(n));
    let entry = |n: &str| DropSource::DayEntry(id(n));

    assert_eq!(
        day_order(&drop_on(&base, entry("c"), row("a"), Edge::Top), day),
        ["c", "a", "b"]
    );
    assert_eq!(
        day_order(&drop_on(&base, entry("a"), row("c"), Edge::Top), day),
        ["b", "a", "c"]
    );
    assert_eq!(
        day_order(&drop_on(&base, entry("a"), row("c"), Edge::Bottom), day),
        ["b", "c", "a"]
    );
    // Its own day's column refuses it (reordering in a day goes through a
    // row, `dropRules.ts:217-224`).
    let column = DropTarget::Day(date(day));
    assert_eq!(
        day_order(&drop_on(&base, entry("a"), column, Edge::Bottom), day),
        ["a", "b", "c"]
    );

    // Dropped where it already is: nothing to write.
    let mut env = Env::default();
    assert_eq!(
        drop(&base, &mut env.ctx(), &[entry("b")], row("c"), Edge::Top),
        vec![]
    );
    assert_eq!(
        drop(&base, &mut env.ctx(), &[entry("c")], row("b"), Edge::Bottom),
        vec![]
    );

    // From another day, or into an empty one.
    assert_eq!(
        day_order(&drop_on(&base, entry("x"), row("b"), Edge::Top), day),
        ["a", "x", "b", "c"]
    );
    let empty = "2026-10-31";
    let moved = drop_on(&base, entry("x"), DropTarget::Day(date(empty)), Edge::Top);
    assert_eq!(day_order(&moved, empty), ["x"]);

    // A done card keeps its key; a drop next to a todo card still lands
    // between that card and its neighbour in the list (done included).
    let mut mixed = base.clone();
    mixed = mixed.with_task(on_day(done(task("d", "s", "V"), 1), day, "a0"));
    let after = drop_on(&mixed, entry("c"), row("a"), Edge::Top);
    let key = &after.tasks[&id("c")].day.as_ref().unwrap().key;
    assert!("a0" < key.as_str() && key.as_str() < "a1", "{key}");
}

// ───────────────────────── utils.test.ts: dates ─────────────────────────

/// `utils.test.ts:19`, `:40`, `:50` (adapted): a plan date is a calendar
/// date, so it round-trips through `YYYY-MM-DD` and no time zone can move
/// it to the previous day.
#[test]
fn plan_dates_are_calendar_dates() {
    let d = LocalDate::from_ymd(2026, 9, 10).unwrap();
    assert_eq!(d.to_string(), "2026-09-10");
    assert_eq!("2026-09-10".parse::<LocalDate>().unwrap(), d);
    assert_eq!(d.ymd(), (2026, 9, 10));
    // The fork's regression: `new Date("2026-09-10")` read as UTC midnight
    // lands on the 9th west of UTC; a calendar date has no such shift.
    assert_eq!(date("2026-09-10").ymd().2, 10);
}

// ───────────────────────── operations: positions ─────────────────────────

fn tasks_in(section_name: &str, names: &[&str]) -> SpaceData {
    let mut space = space()
        .with_inbox()
        .with_project(project("p", "a"))
        .with_section(section(section_name, "p", "a"))
        .with_section(section("other", "p", "b"));
    for (i, n) in names.iter().enumerate() {
        space = space.with_task(task(n, section_name, &format!("a{i}")));
    }
    space
}

#[test]
fn create_task_puts_the_task_where_asked() {
    let mut env = Env::default();
    let mut space = tasks_in("s", &["a", "b"]);
    for (title, position) in [
        ("last", Position::Last),
        ("first", Position::First),
        ("between", Position::After(id("a"))),
    ] {
        let created = create_task(
            &space,
            &mut env.ctx(),
            NewTask {
                title: title.into(),
                nature: Nature::Red,
                section: Some(id("s")),
                position,
                ..Default::default()
            },
        )
        .unwrap();
        space.apply(&created.writes);
        let t = &space.tasks[&created.id];
        assert_eq!(
            (t.title.as_str(), t.nature, t.state),
            (title, Nature::Red, TaskState::Todo)
        );
        assert_eq!(t.created_at, env.now_ms);
        assert_eq!(t.toggled_at, env.now_ms);
    }
    let titles: Vec<String> = section_items(&space, id("s"))
        .todo
        .iter()
        .map(|i| space.tasks[&i.id()].title.clone())
        .collect();
    assert_eq!(titles, ["first", "a", "between", "b", "last"]);

    let bad = |n: NewTask| create_task(&space, &mut Env::default().ctx(), n).unwrap_err();
    assert_eq!(
        bad(NewTask {
            title: "  ".into(),
            ..Default::default()
        })
        .kind,
        ErrorKind::Invalid
    );
    let err = bad(NewTask {
        title: "x".into(),
        section: Some(id("nope")),
        ..Default::default()
    });
    assert_eq!(
        (err.kind, err.message),
        (
            ErrorKind::NotFound,
            format!("section {} not found", id("nope"))
        )
    );
    let err = bad(NewTask {
        title: "x".into(),
        section: Some(id("s")),
        position: Position::Before(id("nope")),
        ..Default::default()
    });
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::Conflict,
            "Placement anchor must be an entity in the destination collection"
        )
    );
}

#[test]
fn create_task_with_a_day_and_the_stash_next_to_a_row() {
    let mut env = Env::default();
    let d = "2026-03-02";
    let mut space = tasks_in("s", &["a", "b"]);
    space = space
        .applied(
            &schedule(
                &space,
                &mut env.ctx(),
                &ids(&["a", "b"]),
                date(d),
                Position::Last,
            )
            .unwrap(),
        )
        .applied(&stash(&space, &mut env.ctx(), &ids(&["a", "b"]), Position::Last).unwrap());
    // `o` on a's day row: next to a in its section and in the day.
    let created = create_task(
        &space,
        &mut env.ctx(),
        NewTask {
            title: "sibling".into(),
            section: Some(id("s")),
            position: Position::After(id("a")),
            day: Some((date(d), Position::After(id("a")))),
            stash: Some(Position::Before(id("b"))),
            ..Default::default()
        },
    )
    .unwrap();
    space.apply(&created.writes);
    let n = name(created.id);
    assert_eq!(
        day_order(&space, d),
        ["a".to_owned(), n.clone(), "b".into()]
    );
    assert_eq!(
        section_order(&space, "s"),
        ["a".to_owned(), n.clone(), "b".into()]
    );
    assert_eq!(stash_order(&space), ["a".to_owned(), n, "b".into()]);
}

/// Explicit first/last on a task's own day move it there, as the fork's REST
/// `placement` does (F2: deviation sched-1 removed). Callers without a
/// position in mind (MCP and REST without a placement) don't call
/// `schedule` for a task already on that day.
#[test]
fn scheduling_on_its_own_day_moves_a_task_to_the_position() {
    let mut env = Env::default();
    let d = "2026-03-02";
    let mut space = tasks_in("s", &["a", "b", "c"]);
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["a", "b", "c"]),
            date(d),
            Position::Last,
        )
        .unwrap(),
    );
    assert_eq!(day_order(&space, d), ["a", "b", "c"]);
    // Already on that day: last and first move it (the fork's REST).
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["a"]),
            date(d),
            Position::Last,
        )
        .unwrap(),
    );
    assert_eq!(day_order(&space, d), ["b", "c", "a"]);
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["a"]),
            date(d),
            Position::First,
        )
        .unwrap(),
    );
    assert_eq!(day_order(&space, d), ["a", "b", "c"]);
    // An anchor does too.
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["c"]),
            date(d),
            Position::Before(id("a")),
        )
        .unwrap(),
    );
    assert_eq!(day_order(&space, d), ["c", "a", "b"]);
    // Several, keeping their order, after an anchor.
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["a", "c"]),
            date(d),
            Position::After(id("b")),
        )
        .unwrap(),
    );
    assert_eq!(day_order(&space, d), ["b", "a", "c"]);
    // Done tasks may be scheduled; the stash is kept.
    let mut other = tasks_in("s", &["x"]);
    other.tasks.get_mut(&id("x")).unwrap().state = TaskState::Done;
    other.tasks.get_mut(&id("x")).unwrap().stash = Some("V".into());
    other.apply(
        &schedule(
            &other,
            &mut env.ctx(),
            &ids(&["x"]),
            date(d),
            Position::Last,
        )
        .unwrap(),
    );
    assert_eq!(other.tasks[&id("x")].day.as_ref().unwrap().date, date(d));
    assert_eq!(other.tasks[&id("x")].stash.as_deref(), Some("V"));
    // An anchor on another day is a conflict.
    let err = schedule(
        &space,
        &mut env.ctx(),
        &ids(&["a"]),
        date("2026-03-03"),
        Position::Before(id("b")),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(
        schedule(
            &space,
            &mut env.ctx(),
            &ids(&["nope"]),
            date(d),
            Position::Last
        )
        .unwrap_err()
        .kind,
        ErrorKind::NotFound
    );
}

#[test]
fn stashing_keeps_the_day_and_refuses_done_tasks() {
    let mut env = Env::default();
    let d = "2026-03-02";
    let mut space = tasks_in("s", &["a", "b"]);
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["a"]),
            date(d),
            Position::Last,
        )
        .unwrap(),
    );
    space.apply(&stash(&space, &mut env.ctx(), &ids(&["a", "b"]), Position::First).unwrap());
    assert_eq!(stash_order(&space), ["a", "b"]);
    assert_eq!(
        space.tasks[&id("a")].day.as_ref().unwrap().date,
        date(d),
        "stashing never unschedules"
    );
    // Already stashed: stays put unless an anchor names a place.
    assert_eq!(
        stash(&space, &mut env.ctx(), &ids(&["a"]), Position::Last).unwrap(),
        vec![]
    );
    space.apply(
        &stash(
            &space,
            &mut env.ctx(),
            &ids(&["a"]),
            Position::After(id("b")),
        )
        .unwrap(),
    );
    assert_eq!(stash_order(&space), ["b", "a"]);
    let err = stash(
        &space,
        &mut env.ctx(),
        &ids(&["a"]),
        Position::Before(id("nope")),
    )
    .unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::Conflict,
            "Placement anchor must be a task in the destination stash"
        )
    );
    space.tasks.get_mut(&id("b")).unwrap().state = TaskState::Done;
    let err = stash(&space, &mut env.ctx(), &ids(&["b"]), Position::Last).unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Conflict, "completed tasks cannot be stashed")
    );
}

#[test]
fn moving_to_a_section_keeps_day_and_stash_and_refuses_done_tasks() {
    let mut env = Env::default();
    let mut space = tasks_in("s", &["a", "b", "c"])
        .with_template(template("tpl", "other", "z"))
        .with_task(task("o1", "other", "a"));
    space.tasks.get_mut(&id("a")).unwrap().stash = Some("V".into());
    space.apply(
        &schedule(
            &space,
            &mut env.ctx(),
            &ids(&["a"]),
            date("2026-03-02"),
            Position::Last,
        )
        .unwrap(),
    );
    let before = space.tasks[&id("a")].clone();
    space.apply(
        &move_to_section(
            &space,
            &mut env.ctx(),
            &ids(&["a", "b"]),
            id("other"),
            Position::Before(id("tpl")),
        )
        .unwrap(),
    );
    assert_eq!(section_order(&space, "other"), ["o1", "a", "b", "tpl"]);
    let a = &space.tasks[&id("a")];
    assert_eq!((&a.day, &a.stash), (&before.day, &before.stash));
    // MCP move_tasks: the end of the section.
    space.apply(
        &move_to_section(
            &space,
            &mut env.ctx(),
            &ids(&["c"]),
            id("other"),
            Position::Last,
        )
        .unwrap(),
    );
    assert_eq!(section_order(&space, "other"), ["o1", "a", "b", "tpl", "c"]);

    space.tasks.get_mut(&id("c")).unwrap().state = TaskState::Done;
    let err = move_to_section(
        &space,
        &mut env.ctx(),
        &ids(&["c"]),
        id("s"),
        Position::Last,
    )
    .unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Conflict, "Completed tasks cannot be moved")
    );
    let err = move_to_section(
        &space,
        &mut env.ctx(),
        &ids(&["a"]),
        id("nope"),
        Position::Last,
    )
    .unwrap_err();
    assert_eq!(
        (err.kind, err.message),
        (
            ErrorKind::NotFound,
            format!("section {} not found", id("nope"))
        )
    );
    // A done task is no anchor (REST: the destination's todo items only).
    let err = move_to_section(
        &space,
        &mut env.ctx(),
        &ids(&["a"]),
        id("other"),
        Position::Before(id("c")),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
}

#[test]
fn the_move_dialog_appends_tasks_and_templates_in_order() {
    let mut env = Env::default();
    let mut space = tasks_in("s", &["a", "b"])
        .with_project(project("q", "b"))
        .with_section(section("q1", "q", "a"))
        .with_section(section("q2", "q", "b"))
        .with_task(task("x", "q1", "a0"))
        .with_template(template("tpl", "s", "z"));
    space.tasks.get_mut(&id("b")).unwrap().state = TaskState::Done;
    space.apply(
        &move_to_project(&space, &mut env.ctx(), &ids(&["tpl", "b", "a"]), id("q")).unwrap(),
    );
    assert_eq!(section_order(&space, "q1"), ["x", "tpl", "a"]);
    assert_eq!(space.tasks[&id("b")].home.section, id("q1"));
    let empty = space.clone().with_project(project("empty", "c"));
    let err = move_to_project(&empty, &mut env.ctx(), &ids(&["a"]), id("empty")).unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Conflict, "No sections found")
    );
}

#[test]
fn updates_are_all_or_nothing_and_a_state_change_stamps_the_toggle_time() {
    let mut env = Env::default();
    let space = tasks_in("s", &["a", "b"]);
    let ok = TaskPatch {
        title: Some(" renamed ".into()),
        state: Some(TaskState::Done),
        description: Some("**md**".into()),
        ..Default::default()
    };
    let err = update_tasks(
        &space,
        &mut env.ctx(),
        &[(id("a"), ok.clone()), (id("nope"), ok.clone())],
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    let bad = TaskPatch {
        title: Some("".into()),
        ..Default::default()
    };
    assert!(
        update_tasks(
            &space,
            &mut env.ctx(),
            &[(id("a"), ok.clone()), (id("b"), bad)]
        )
        .is_err()
    );
    let next = space.applied(&update_tasks(&space, &mut env.ctx(), &[(id("a"), ok)]).unwrap());
    let a = &next.tasks[&id("a")];
    assert_eq!(
        (a.title.as_str(), a.state, a.toggled_at),
        ("renamed", TaskState::Done, env.now_ms)
    );
    assert_eq!(a.description, "**md**");
    // The same state again: no new toggle time.
    let same = TaskPatch {
        state: Some(TaskState::Done),
        ..Default::default()
    };
    assert_eq!(
        update_tasks(&next, &mut env.ctx(), &[(id("a"), same)]).unwrap(),
        vec![]
    );
}

#[test]
fn moves_between_fork_keys_write_one_key_and_ties_rekey_the_tied_run() {
    let mut env = Env::default();
    // Imported fork keys: `a0`, `a0Xk9`, `a1`.
    let fork = space()
        .with_project(project("p", "V"))
        .with_section(section("s", "p", "a"))
        .with_task(task("x", "s", "a0"))
        .with_task(task("y", "s", "a0Xk9"))
        .with_task(task("z", "s", "a1"))
        .with_task(task("m", "other", "V"));
    let writes = move_to_section(
        &fork,
        &mut env.ctx(),
        &ids(&["m"]),
        id("s"),
        Position::After(id("x")),
    )
    .unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        section_order(&fork.applied(&writes), "s"),
        ["x", "m", "y", "z"]
    );

    // Two rows that tie (concurrent offline inserts): placing between them
    // re-keys the smallest run that makes room (review M1 #3): one side of
    // the tie, here `p` (the run reaching furthest towards the start), and
    // the moved row. `q` keeps its key, and so does `r` further down.
    let tied = space()
        .with_project(project("p", "V"))
        .with_section(section("s", "p", "a"))
        .with_task(task("p", "s", "V"))
        .with_task(task("q", "s", "V"))
        .with_task(task("r", "s", "k"))
        .with_task(task("m", "other", "V"));
    let writes = move_to_section(
        &tied,
        &mut env.ctx(),
        &ids(&["m"]),
        id("s"),
        Position::After(id("p")),
    )
    .unwrap();
    let mut touched: Vec<String> = writes.iter().map(|w| name(w.id)).collect();
    touched.sort();
    assert_eq!(touched, ["m", "p"]);
    assert_eq!(
        section_order(&tied.applied(&writes), "s"),
        ["p", "m", "q", "r"]
    );
}
