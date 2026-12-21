//! Port of the fork's `apps/slices/src/space/dropRules.test.ts` (all ten
//! tests) and the drop tests of `projects.test.ts` (stash entries dropped on
//! a task, a section and a project; section reorders).
//!
//! Adaptations (no deviation needed, the rules are unchanged):
//! - Entries are task appearances here: a day row is `DayEntry(task)` and a
//!   stash row `StashEntry(task)`, not rows with their own ids.
//! - Notes are cut (PLAN §0), so the `note` source and target are gone.
//! - Projects and days are never drag sources (sidebar moves are
//!   `ops::move_tree_node`), so the fork's legacy project-on-project and
//!   day-list sources have no counterpart.
//! - The fork's "UI metadata" (`canDropModel` on DOM data) and "DB selector"
//!   (`appCanDrop`) sides are one function here, `can_drop` on current rows.

mod common;

use common::*;
use iwilldo_domain::drop::{DropSource, DropTarget, Edge, can_drop, drop};
use iwilldo_domain::model::{ChecklistParent, TaskState};
use iwilldo_domain::{LocalDate, SpaceData};

const SOURCE_DAY: &str = "2026-10-01";
const TARGET_DAY: &str = "2026-10-02";

/// The fork's `models(prefix)` for `source-` and `target-`: a todo and a
/// done task (each planned for the side's day and stashed), a template, a
/// project, a section (both sides' sections in project `project`), and a
/// checklist item on the todo task.
///
/// Adapted: project `project` exists. The fork's models name it without a
/// row; here a section whose project is gone is an orphan whose rows show in
/// the inbox (review M1 #1, deviation orphan-1), which isn't what these
/// tests are about.
fn fixture() -> SpaceData {
    let mut space = space().with_project(project("project", "p"));
    for (side, day, stash) in [
        ("source", SOURCE_DAY, ["c", "d"]),
        ("target", TARGET_DAY, ["e", "f"]),
    ] {
        let section = format!("{side}-section");
        let todo = format!("{side}-todo");
        let done = format!("{side}-done");
        space = space
            .with_task(stashed(
                on_day(task(&todo, &section, "a"), day, "a"),
                stash[0],
            ))
            .with_task(stashed(
                on_day(common::done(task(&done, &section, "b"), 1), day, "b"),
                stash[1],
            ))
            .with_template(template(&format!("{side}-template"), &section, "t"))
            .with_project(project(&format!("{side}-project"), side))
            .with_section(common::section(&section, "project", side))
            .with_item(checklist_item(
                &format!("{side}-checklist"),
                ChecklistParent::Task(id(&todo)),
                "a",
            ));
    }
    space
}

/// The fork's model names as drag sources (`None`: not a drag source here).
fn source(name: &str) -> Option<DropSource> {
    let s = |n: &str| id(&format!("source-{n}"));
    Some(match name {
        "todo" => DropSource::Task(s("todo")),
        "done" => DropSource::Task(s("done")),
        "template" => DropSource::Template(s("template")),
        "daily-todo" => DropSource::DayEntry(s("todo")),
        "daily-done" => DropSource::DayEntry(s("done")),
        "stash-todo" => DropSource::StashEntry(s("todo")),
        "stash-done" => DropSource::StashEntry(s("done")),
        "section" => DropSource::Section(s("section")),
        "checklist" => DropSource::Checklist(s("checklist")),
        "project" | "dailyList" => return None,
        other => panic!("unknown model {other}"),
    })
}

const SOURCES: [&str; 11] = [
    "todo",
    "done",
    "template",
    "daily-todo",
    "daily-done",
    "stash-todo",
    "stash-done",
    "project",
    "section",
    "dailyList",
    "checklist",
];

fn target(name: &str) -> DropTarget {
    let t = |n: &str| id(&format!("target-{n}"));
    match name {
        "todo" => DropTarget::Task(t("todo")),
        "done" => DropTarget::Task(t("done")),
        "template" => DropTarget::Template(t("template")),
        "daily-todo" => DropTarget::DayEntry(t("todo")),
        "daily-done" => DropTarget::DayEntry(t("done")),
        "stash-todo" => DropTarget::StashEntry(t("todo")),
        "stash-done" => DropTarget::StashEntry(t("done")),
        "project" => DropTarget::Project(t("project")),
        "section" => DropTarget::Section(t("section")),
        "dailyList" => DropTarget::Day(date(TARGET_DAY)),
        "checklist" => DropTarget::Checklist(t("checklist")),
        other => panic!("unknown model {other}"),
    }
}

const TODO_SOURCES: [&str; 3] = ["todo", "daily-todo", "stash-todo"];
const PROJECT_SOURCES: [&str; 6] = [
    "todo",
    "done",
    "template",
    "daily-todo",
    "stash-todo",
    "stash-done",
];

fn with(base: &[&str], extra: &[&str]) -> Vec<String> {
    base.iter().chain(extra).map(|s| s.to_string()).collect()
}

/// `dropRules.test.ts:200-213` without notes and project sources.
fn cases() -> Vec<(&'static str, Vec<String>)> {
    vec![
        ("todo", with(&TODO_SOURCES, &["template", "checklist"])),
        ("done", vec![]),
        ("template", with(&TODO_SOURCES, &["template", "checklist"])),
        ("daily-todo", with(&TODO_SOURCES, &[])),
        ("daily-done", vec![]),
        ("stash-todo", with(&TODO_SOURCES, &[])),
        ("stash-done", vec![]),
        ("project", with(&PROJECT_SOURCES, &[])),
        ("section", with(&PROJECT_SOURCES, &["section"])),
        ("dailyList", with(&TODO_SOURCES, &[])),
        ("checklist", with(&[], &["checklist"])),
    ]
}

/// `dropRules.test.ts:216` "checks section project membership for %s".
#[test]
fn checks_section_project_membership() {
    for project in ["project", "other-project"] {
        let mut space = fixture();
        space
            .sections
            .get_mut(&id("target-section"))
            .unwrap()
            .project = id(project);
        let expected = project == "project";
        assert_eq!(
            can_drop(
                &space,
                DropSource::Section(id("source-section")),
                DropTarget::Section(id("target-section"))
            ),
            expected,
            "{project}"
        );
    }
}

/// `dropRules.test.ts:249` "rejects each appearance in its existing %s
/// container".
#[test]
fn rejects_each_appearance_in_its_existing_container() {
    let space = fixture();
    let containers = [
        (DropTarget::Day(date(SOURCE_DAY)), TODO_SOURCES.to_vec()),
        (
            DropTarget::Section(id("source-section")),
            PROJECT_SOURCES.to_vec(),
        ),
    ];
    for (container, names) in containers {
        for name in names {
            let source = source(name).unwrap();
            assert!(
                !can_drop(&space, source, container),
                "{name} on {container:?}"
            );
        }
    }
}

/// `dropRules.test.ts:281` "revalidates membership in %s before removing a
/// stash entry": the stash row's task moved into the target meanwhile, so
/// the drop changes nothing, stash entry included.
#[test]
fn revalidates_membership_before_removing_a_stash_entry() {
    let mut env = Env::default();
    for container in ["dailyList", "section"] {
        let mut space = fixture();
        let stash_row = DropSource::StashEntry(id("source-todo"));
        let target = target(container);
        assert!(can_drop(&space, stash_row, target), "{container}");
        let task = space.tasks.get_mut(&id("source-todo")).unwrap();
        if container == "section" {
            task.home.section = id("target-section");
        } else {
            task.day.as_mut().unwrap().date = date(TARGET_DAY);
        }
        let before = space.tasks[&id("source-todo")].clone();
        let writes = drop(&space, &mut env.ctx(), &[stash_row], target, Edge::Top);
        assert_eq!(writes, vec![], "{container}");
        space.apply(&writes);
        assert_eq!(space.tasks[&id("source-todo")], before);
        assert!(before.stash.is_some());
    }
}

/// `dropRules.test.ts:345` "accepts the supported sources for %s in both UI
/// metadata and DB selectors".
#[test]
fn accepts_the_supported_sources() {
    let space = fixture();
    for (name, allowed) in cases() {
        let target = target(name);
        for source_name in SOURCES {
            let Some(source) = source(source_name) else {
                continue;
            };
            let expected = allowed.iter().any(|a| a == source_name);
            assert_eq!(
                can_drop(&space, source, target),
                expected,
                "{source_name} on {name}"
            );
        }
    }
}

/// `dropRules.test.ts:372` "keeps stash unwrapping in the app action rather
/// than advertising it in raw item handlers". There are no raw item
/// handlers here: `can_drop` is the app-level check, and it judges a stash
/// row leaving the stash as its task.
#[test]
fn judges_a_stash_row_leaving_the_stash_as_its_task() {
    let space = fixture();
    let stash_row = DropSource::StashEntry(id("source-todo"));
    for name in [
        "todo",
        "template",
        "project",
        "section",
        "dailyList",
        "daily-todo",
    ] {
        assert!(can_drop(&space, stash_row, target(name)), "{name}");
    }
}

/// `dropRules.test.ts:412` "accepts only todo tasks and entries in the
/// virtual stash".
#[test]
fn accepts_only_todo_tasks_and_entries_in_the_stash() {
    let space = fixture();
    for name in SOURCES {
        let Some(source) = source(name) else {
            continue;
        };
        let expected = TODO_SOURCES.contains(&name);
        assert_eq!(
            can_drop(&space, source, DropTarget::Stash),
            expected,
            "{name}"
        );
    }
}

/// `dropRules.test.ts:433` "rejects self drops, including another
/// appearance of the same task".
#[test]
fn rejects_self_drops_and_other_appearances_of_the_same_task() {
    let space = fixture();
    let todo = id("source-todo");
    for source in [
        DropSource::Task(todo),
        DropSource::DayEntry(todo),
        DropSource::StashEntry(todo),
    ] {
        for target in [
            DropTarget::Task(todo),
            DropTarget::DayEntry(todo),
            DropTarget::StashEntry(todo),
        ] {
            assert!(
                !can_drop(&space, source, target),
                "{source:?} on {target:?}"
            );
        }
    }
    let checklist = id("source-checklist");
    assert!(!can_drop(
        &space,
        DropSource::Checklist(checklist),
        DropTarget::Checklist(checklist)
    ));
    let tpl = id("source-template");
    assert!(!can_drop(
        &space,
        DropSource::Template(tpl),
        DropTarget::Template(tpl)
    ));
    let section = id("source-section");
    assert!(!can_drop(
        &space,
        DropSource::Section(section),
        DropTarget::Section(section)
    ));
}

/// `dropRules.test.ts:442` "restricts a checklist container to checklist
/// items".
#[test]
fn restricts_a_checklist_container_to_checklist_items() {
    let space = fixture();
    let container = DropTarget::TaskChecklist(id("target-todo"));
    assert!(!can_drop(
        &space,
        DropSource::Task(id("source-todo")),
        container
    ));
    assert!(can_drop(
        &space,
        DropSource::Checklist(id("source-checklist")),
        container
    ));
    assert!(!can_drop(
        &space,
        DropSource::Checklist(id("source-checklist")),
        DropTarget::TaskChecklist(id("target-done"))
    ));
    // A template's checklist container too.
    let tpl = DropTarget::TemplateChecklist(id("target-template"));
    assert!(can_drop(
        &space,
        DropSource::Checklist(id("source-checklist")),
        tpl
    ));
    assert!(!can_drop(
        &space,
        DropSource::Template(id("source-template")),
        tpl
    ));
}

/// `dropRules.test.ts:457` "rejects missing rows and entries whose
/// underlying task is missing" (+ rows that don't exist here: a day row of
/// an unscheduled task, a stash row of an unstashed one, trashed tasks).
#[test]
fn rejects_missing_rows() {
    let mut space = fixture();
    let todo = DropSource::Task(id("source-todo"));
    let target_todo = DropTarget::Task(id("target-todo"));
    assert!(!can_drop(
        &space,
        DropSource::DayEntry(id("missing")),
        target_todo
    ));
    assert!(!can_drop(&space, todo, DropTarget::DayEntry(id("missing"))));
    assert!(!can_drop(&space, todo, DropTarget::Task(id("missing"))));
    assert!(!can_drop(
        &space,
        DropSource::Task(id("missing")),
        target_todo
    ));
    assert!(!can_drop(&space, todo, DropTarget::Project(id("missing"))));
    assert!(!can_drop(&space, todo, DropTarget::Section(id("missing"))));
    assert!(!can_drop(
        &space,
        DropSource::Checklist(id("missing")),
        DropTarget::Checklist(id("target-checklist"))
    ));

    let t = space.tasks.get_mut(&id("source-todo")).unwrap();
    t.day = None;
    t.stash = None;
    assert!(!can_drop(
        &space,
        DropSource::DayEntry(id("source-todo")),
        target_todo
    ));
    assert!(!can_drop(
        &space,
        DropSource::StashEntry(id("source-todo")),
        target_todo
    ));
    assert!(can_drop(&space, todo, target_todo));
    space.tasks.get_mut(&id("source-todo")).unwrap().trashed_at = Some(1);
    assert!(!can_drop(&space, todo, target_todo));
    assert!(!can_drop(
        &space,
        DropSource::Task(id("target-todo")),
        DropTarget::Task(id("source-todo"))
    ));
}

/// `dropRules.test.ts:484` "revalidates when %s becomes done during a drag
/// and preserves the stash entry".
#[test]
fn revalidates_when_a_task_becomes_done_during_a_drag() {
    let mut env = Env::default();
    for changed in ["source-todo", "target-todo"] {
        let mut space = fixture();
        let stash_row = DropSource::StashEntry(id("source-todo"));
        let target = DropTarget::Task(id("target-todo"));
        assert!(can_drop(&space, stash_row, target));
        space.tasks.get_mut(&id(changed)).unwrap().state = TaskState::Done;
        let before = space.clone();
        let writes = drop(&space, &mut env.ctx(), &[stash_row], target, Edge::Top);
        assert_eq!(writes, vec![], "{changed}");
        space.apply(&writes);
        assert_eq!(space, before);
    }
}

// ─────────────── projects.test.ts: moving stashed tasks through drops ───────────────

/// One project with a section `s1` holding `target-task` then the stashed
/// task (both appended, as `createTaskInSection(append)`).
fn stashed_in_project() -> SpaceData {
    space()
        .with_project(project("project-1", "a"))
        .with_section(common::section("s1", "project-1", "V"))
        .with_task(task("target-task", "s1", "V"))
        .with_task(stashed(task("stashed", "s1", "k"), "V"))
}

/// `projects.test.ts:601` "treats a stash entry dropped on a project task as
/// its task and removes it from stash".
#[test]
fn a_stash_entry_dropped_on_a_project_task_moves_and_unstashes_it() {
    let mut env = Env::default();
    let mut space = stashed_in_project();
    let source = DropSource::StashEntry(id("stashed"));
    let target = DropTarget::Task(id("target-task"));
    assert!(can_drop(&space, source, target));
    let writes = drop(&space, &mut env.ctx(), &[source], target, Edge::Top);
    space.apply(&writes);
    assert_eq!(section_order(&space, "s1"), ["stashed", "target-task"]);
    assert_eq!(space.tasks[&id("stashed")].stash, None);
}

/// `projects.test.ts:672` "treats a stash entry dropped on a project section
/// as its task and removes it from stash".
#[test]
fn a_stash_entry_dropped_on_a_section_moves_and_unstashes_it() {
    let mut env = Env::default();
    let mut space = stashed_in_project().with_section(common::section("target", "project-1", "k"));
    let source = DropSource::StashEntry(id("stashed"));
    let target = DropTarget::Section(id("target"));
    assert!(can_drop(&space, source, target));
    let writes = drop(&space, &mut env.ctx(), &[source], target, Edge::Bottom);
    space.apply(&writes);
    assert_eq!(space.tasks[&id("stashed")].home.section, id("target"));
    assert_eq!(space.tasks[&id("stashed")].stash, None);
}

/// `projects.test.ts:746` "treats a stash entry dropped on a project as its
/// task and removes it from stash" (the dropped task's own key is the fork
/// key `0`, which sorts before everything).
#[test]
fn a_stash_entry_dropped_on_a_project_moves_and_unstashes_it() {
    let mut env = Env::default();
    let mut space = space()
        .with_project(project("project-1", "a"))
        .with_section(common::section("s1", "project-1", "V"))
        .with_project(project("project-2", "b"))
        .with_section(common::section("s2", "project-2", "V"))
        .with_task(task("existing", "s2", "V"))
        .with_task(stashed(task("stashed", "s1", "0"), "V"));
    let source = DropSource::StashEntry(id("stashed"));
    let target = DropTarget::Project(id("project-2"));
    assert!(can_drop(&space, source, target));
    let writes = drop(&space, &mut env.ctx(), &[source], target, Edge::Bottom);
    space.apply(&writes);
    assert_eq!(space.tasks[&id("stashed")].home.section, id("s2"));
    assert_eq!(section_order(&space, "s2"), ["existing", "stashed"]);
    assert_eq!(space.tasks[&id("stashed")].stash, None);
}

fn section_ids(space: &SpaceData, project: &str) -> Vec<String> {
    names(&iwilldo_domain::query::project_sections(space, id(project)))
}

fn drop_section(space: &mut SpaceData, target: &str, dropped: &str, edge: Edge) {
    let mut env = Env::default();
    let writes = drop(
        space,
        &mut env.ctx(),
        &[DropSource::Section(id(dropped))],
        DropTarget::Section(id(target)),
        edge,
    );
    space.apply(&writes);
}

/// `projects.test.ts:868` "places the dropped section before or after the
/// target".
#[test]
fn places_a_dropped_section_before_or_after_the_target() {
    let mut space = space()
        .with_project(project("p", "a"))
        .with_section(common::section("week", "p", "1"))
        .with_section(common::section("month", "p", "2"))
        .with_section(common::section("a", "p", "3"))
        .with_section(common::section("b", "p", "4"))
        .with_section(common::section("c", "p", "5"));
    drop_section(&mut space, "a", "c", Edge::Top);
    assert_eq!(section_ids(&space, "p"), ["week", "month", "c", "a", "b"]);
    drop_section(&mut space, "b", "c", Edge::Bottom);
    assert_eq!(section_ids(&space, "p"), ["week", "month", "a", "b", "c"]);
    drop_section(&mut space, "a", "b", Edge::Bottom);
    assert_eq!(section_ids(&space, "p"), ["week", "month", "a", "b", "c"]);
}

/// `projects.test.ts:893` "ignores a section dropped onto another project's
/// section".
#[test]
fn ignores_a_section_dropped_onto_another_projects_section() {
    let mut space = space()
        .with_project(project("p1", "a"))
        .with_section(common::section("s1", "p1", "V"))
        .with_project(project("p2", "b"))
        .with_section(common::section("s2", "p2", "V"));
    let before = space.clone();
    drop_section(&mut space, "s1", "s2", Edge::Top);
    assert_eq!(space, before);
}

// ───────────────────────── §5.3 effects, per target ─────────────────────────

#[test]
fn day_rows_and_stash_rows_transfer_between_the_two_lists() {
    let mut env = Env::default();
    let base = fixture();

    // A day row dropped in the stash leaves its day.
    let mut space = base.clone();
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::DayEntry(id("source-todo"))],
        DropTarget::Stash,
        Edge::Top,
    );
    space.apply(&writes);
    let t = &space.tasks[&id("source-todo")];
    assert_eq!(t.day, None);
    assert_eq!(stash_order(&space)[0], "source-todo");

    // A section row dropped in the stash keeps its day.
    let mut space = base.clone();
    space.tasks.get_mut(&id("source-todo")).unwrap().stash = None;
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::Task(id("source-todo"))],
        DropTarget::Stash,
        Edge::Bottom,
    );
    space.apply(&writes);
    let t = &space.tasks[&id("source-todo")];
    assert_eq!(t.day.as_ref().unwrap().date, date(SOURCE_DAY));
    assert_eq!(stash_order(&space).last().unwrap(), "source-todo");

    // A stash row dropped on a day leaves the stash.
    let mut space = base.clone();
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::StashEntry(id("source-todo"))],
        DropTarget::Day(date(TARGET_DAY)),
        Edge::Top,
    );
    space.apply(&writes);
    let t = &space.tasks[&id("source-todo")];
    assert_eq!(t.stash, None);
    assert_eq!(
        day_order(&space, TARGET_DAY),
        ["source-todo", "target-todo"]
    );

    // A stash row dropped on a day row too, next to it.
    let mut space = base.clone();
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::StashEntry(id("source-todo"))],
        DropTarget::DayEntry(id("target-todo")),
        Edge::Bottom,
    );
    space.apply(&writes);
    assert_eq!(space.tasks[&id("source-todo")].stash, None);
    assert_eq!(
        day_order(&space, TARGET_DAY),
        ["target-todo", "source-todo"]
    );

    // A day row dropped on a stash row: next to it, and off its day.
    let mut space = base.clone();
    space.tasks.get_mut(&id("source-todo")).unwrap().stash = None;
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::DayEntry(id("source-todo"))],
        DropTarget::StashEntry(id("target-todo")),
        Edge::Top,
    );
    space.apply(&writes);
    assert_eq!(space.tasks[&id("source-todo")].day, None);
    let order = stash_order(&space);
    let at = |n: &str| order.iter().position(|o| o == n).unwrap();
    assert_eq!(at("source-todo") + 1, at("target-todo"));
}

#[test]
fn a_day_row_dropped_on_a_section_row_moves_its_task_and_keeps_the_day() {
    let mut env = Env::default();
    let mut space = fixture();
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::DayEntry(id("source-todo"))],
        DropTarget::Task(id("target-todo")),
        Edge::Bottom,
    );
    space.apply(&writes);
    let t = &space.tasks[&id("source-todo")];
    assert_eq!(t.home.section, id("target-section"));
    assert_eq!(t.day.as_ref().unwrap().date, date(SOURCE_DAY));
    assert!(t.stash.is_some(), "a day row is not a stash row");
    assert_eq!(
        section_order(&space, "target-section"),
        ["target-todo", "source-todo", "target-template"]
    );
}

#[test]
fn done_tasks_can_be_dragged_to_a_section_or_project_and_stay_done() {
    let mut env = Env::default();
    let mut space = fixture();
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::StashEntry(id("source-done"))],
        DropTarget::Section(id("target-section")),
        Edge::Top,
    );
    space.apply(&writes);
    let t = &space.tasks[&id("source-done")];
    assert_eq!(t.home.section, id("target-section"));
    assert_eq!(t.state, TaskState::Done);
    assert_eq!(t.stash, None, "a stash row leaving the stash");
}

#[test]
fn checklist_items_move_between_parents() {
    let mut env = Env::default();
    let mut space = fixture().with_item(checklist_item(
        "t2",
        ChecklistParent::Task(id("target-todo")),
        "b",
    ));
    // Next to an item of another checklist.
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::Checklist(id("source-checklist"))],
        DropTarget::Checklist(id("target-checklist")),
        Edge::Bottom,
    );
    space.apply(&writes);
    let parent = ChecklistParent::Task(id("target-todo"));
    assert_eq!(
        names(&iwilldo_domain::query::checklist(&space, parent)),
        ["target-checklist", "source-checklist", "t2"]
    );
    // Into a template's checklist container, appended.
    let tpl = ChecklistParent::Template(id("target-template"));
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[
            DropSource::Checklist(id("source-checklist")),
            DropSource::Checklist(id("t2")),
        ],
        DropTarget::TemplateChecklist(id("target-template")),
        Edge::Top,
    );
    space.apply(&writes);
    assert_eq!(
        names(&iwilldo_domain::query::checklist(&space, tpl)),
        ["source-checklist", "t2"]
    );
    // Onto a task row: prepended to its checklist, in order.
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[
            DropSource::Checklist(id("source-checklist")),
            DropSource::Checklist(id("t2")),
        ],
        DropTarget::Task(id("target-todo")),
        Edge::Top,
    );
    space.apply(&writes);
    assert_eq!(
        names(&iwilldo_domain::query::checklist(&space, parent)),
        ["source-checklist", "t2", "target-checklist"]
    );
}

#[test]
fn dropping_on_a_day_stamps_the_project_default_assignee() {
    let mut env = Env::default();
    let mut space = space()
        .with_project(iwilldo_domain::Project {
            default_assignee: Some(id("bob")),
            ..project("owned", "a")
        })
        .with_section(common::section("s", "owned", "V"))
        .with_task(task("unset", "s", "V"));
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::Task(id("unset"))],
        DropTarget::Day(date("2026-03-02")),
        Edge::Top,
    );
    space.apply(&writes);
    assert_eq!(
        space.tasks[&id("unset")].assignee,
        iwilldo_domain::Assignee::User(id("bob"))
    );
}

#[test]
fn the_same_drop_twice_changes_nothing_the_second_time() {
    let mut env = Env::default();
    let mut space = fixture();
    let source = DropSource::Task(id("source-todo"));
    let target = DropTarget::Task(id("target-todo"));
    let first = drop(&space, &mut env.ctx(), &[source], target, Edge::Top);
    assert_eq!(first.len(), 1, "one home write");
    space.apply(&first);
    assert_eq!(
        drop(&space, &mut env.ctx(), &[source], target, Edge::Top),
        vec![]
    );
}

#[test]
fn a_drop_on_a_project_without_sections_does_nothing() {
    let mut env = Env::default();
    let space = fixture();
    let writes = drop(
        &space,
        &mut env.ctx(),
        &[DropSource::Task(id("source-todo"))],
        DropTarget::Project(id("target-project")),
        Edge::Top,
    );
    assert_eq!(writes, vec![]);
    let _: LocalDate = date(SOURCE_DAY);
}
