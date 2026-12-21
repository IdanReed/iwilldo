//! Port of the fork's `apps/slices/src/space/assignees.test.ts` (the tests
//! that need no recurrence: the generation and conversion ones wait for the
//! recurrence track), plus the default-assignee stamp on every path that
//! gives a task a day (ADR 0002 §Assignees) and the Yours/All filter.

mod common;

use common::*;
use iwilldo_domain::drop::{DropSource, DropTarget, Edge, drop};
use iwilldo_domain::model::Assignee;
use iwilldo_domain::ops::{
    NewTask, Position, ProjectPatch, TaskPatch, TemplatePatch, create_task, restore, schedule,
    stash, trash, unschedule, update_project, update_tasks, update_template,
};
use iwilldo_domain::query::visible;
use iwilldo_domain::{Project, SpaceData};

fn owned(id_: &str, default: Option<&str>) -> Project {
    Project {
        default_assignee: default.map(id),
        ..project(id_, id_)
    }
}

fn assigned(mut t: iwilldo_domain::Task, assignee: Assignee) -> iwilldo_domain::Task {
    t.assignee = assignee;
    t
}

/// "owned" belongs to bob; "shared" has no owner (`assignees.test.ts:93`).
fn seed() -> SpaceData {
    space()
        .with_project(owned("owned", Some("bob")))
        .with_project(owned("shared", None))
        .with_section(section("owned-s", "owned", "a0"))
        .with_section(section("shared-s", "shared", "a0"))
}

fn assignee(space: &SpaceData, task: &str) -> Assignee {
    space.tasks[&id(task)].assignee
}

/// `assignees.test.ts:134` "gives a task its project's owner when first
/// scheduled, unless one was chosen".
#[test]
fn a_task_gets_its_projects_owner_when_first_scheduled_unless_one_was_chosen() {
    let mut env = Env::default();
    let mut space = seed()
        .with_task(task("unset", "owned-s", "a0"))
        .with_task(assigned(task("anyone", "owned-s", "a1"), Assignee::Anyone))
        .with_task(assigned(
            task("ada", "owned-s", "a2"),
            Assignee::User(id("ada")),
        ))
        .with_task(task("shared", "shared-s", "a0"));
    for t in ["unset", "anyone", "ada", "shared"] {
        let writes = schedule(
            &space,
            &mut env.ctx(),
            &ids(&[t]),
            date("2026-03-02"),
            Position::Last,
        )
        .unwrap();
        space.apply(&writes);
    }
    assert_eq!(assignee(&space, "unset"), Assignee::User(id("bob")));
    assert_eq!(assignee(&space, "anyone"), Assignee::Anyone);
    assert_eq!(assignee(&space, "ada"), Assignee::User(id("ada")));
    assert_eq!(assignee(&space, "shared"), Assignee::Unset);

    let writes = update_project(
        &space,
        &mut env.ctx(),
        id("owned"),
        ProjectPatch {
            default_assignee: Some(Some(id("ada"))),
            ..Default::default()
        },
    )
    .unwrap();
    space.apply(&writes);
    let writes = schedule(
        &space,
        &mut env.ctx(),
        &ids(&["unset"]),
        date("2026-03-03"),
        Position::Last,
    )
    .unwrap();
    space.apply(&writes);
    assert_eq!(assignee(&space, "unset"), Assignee::User(id("bob")));
}

/// `assignees.test.ts:214` "assigns and clears every selected task and
/// template" (the selection's tasks through `update_tasks`, its templates
/// through `update_template`; `null` is Anyone).
#[test]
fn assigns_and_clears_every_selected_task_and_template() {
    let mut env = Env::default();
    let mut space = seed()
        .with_task(task("a", "owned-s", "a0"))
        .with_task(assigned(
            task("b", "shared-s", "a0"),
            Assignee::User(id("bob")),
        ))
        .with_template(template("tpl", "owned-s", "a1"));
    for value in [Assignee::User(id("ada")), Assignee::Anyone] {
        let patch = TaskPatch {
            assignee: Some(value),
            ..Default::default()
        };
        let writes = update_tasks(
            &space,
            &mut env.ctx(),
            &[(id("a"), patch.clone()), (id("b"), patch)],
        )
        .unwrap();
        space.apply(&writes);
        let writes = update_template(
            &space,
            &mut env.ctx(),
            id("tpl"),
            TemplatePatch {
                assignee: Some(value),
                ..Default::default()
            },
        )
        .unwrap();
        space.apply(&writes);
        assert_eq!(
            [assignee(&space, "a"), assignee(&space, "b")],
            [value, value]
        );
        assert_eq!(space.templates[&id("tpl")].assignee, value);
    }
}

#[test]
fn the_stamp_applies_on_every_path_that_gives_a_task_a_day() {
    let mut env = Env::default();
    let bob = Assignee::User(id("bob"));
    let base = seed().with_task(task("t", "owned-s", "a0"));

    // Created with a day.
    let created = create_task(
        &base,
        &mut env.ctx(),
        NewTask {
            title: "new".into(),
            section: Some(id("owned-s")),
            day: Some((date("2026-03-02"), Position::Last)),
            ..Default::default()
        },
    )
    .unwrap();
    let space = base.applied(&created.writes);
    assert_eq!(space.tasks[&created.id].assignee, bob);

    // Dropped on a day column, or on a day row.
    for target in [
        DropTarget::Day(date("2026-03-02")),
        DropTarget::DayEntry(created.id),
    ] {
        let writes = drop(
            &space,
            &mut env.ctx(),
            &[DropSource::Task(id("t"))],
            target,
            Edge::Top,
        );
        assert_eq!(
            space.applied(&writes).tasks[&id("t")].assignee,
            bob,
            "{target:?}"
        );
    }

    // Not when stashed, and not when it moves from one day to another.
    let stashed =
        space.applied(&stash(&space, &mut env.ctx(), &ids(&["t"]), Position::Last).unwrap());
    assert_eq!(assignee(&stashed, "t"), Assignee::Unset);

    let mut on_a_day = seed().with_task(on_day(task("t", "owned-s", "a0"), "2026-03-01", "V"));
    let writes = schedule(
        &on_a_day,
        &mut env.ctx(),
        &ids(&["t"]),
        date("2026-03-05"),
        Position::Last,
    )
    .unwrap();
    on_a_day.apply(&writes);
    assert_eq!(
        assignee(&on_a_day, "t"),
        Assignee::Unset,
        "it already had a day"
    );

    // Unscheduled, then scheduled again: a new day, so the stamp applies.
    on_a_day.apply(&unschedule(&on_a_day, &mut env.ctx(), &ids(&["t"])).unwrap());
    on_a_day.apply(
        &schedule(
            &on_a_day,
            &mut env.ctx(),
            &ids(&["t"]),
            date("2026-03-06"),
            Position::Last,
        )
        .unwrap(),
    );
    assert_eq!(assignee(&on_a_day, "t"), bob);

    // Restoring a trashed scheduled task: it keeps its day, no stamp.
    let mut trashed = seed().with_task(on_day(task("t", "owned-s", "a0"), "2026-03-01", "V"));
    trashed.apply(&trash(&trashed, &mut env.ctx(), &ids(&["t"])).unwrap());
    trashed.apply(&restore(&trashed, &mut env.ctx(), &ids(&["t"])).unwrap());
    assert_eq!(assignee(&trashed, "t"), Assignee::Unset);
}

#[test]
fn moving_a_task_to_another_project_never_stamps() {
    let mut env = Env::default();
    let mut space = seed().with_task(on_day(task("t", "shared-s", "a0"), "2026-03-01", "V"));
    let writes = iwilldo_domain::ops::move_to_section(
        &space,
        &mut env.ctx(),
        &ids(&["t"]),
        id("owned-s"),
        Position::Last,
    )
    .unwrap();
    space.apply(&writes);
    assert_eq!(assignee(&space, "t"), Assignee::Unset);
}

/// "Yours" hides only tasks assigned to another member
/// (`assignees-and-members.md` §5).
#[test]
fn yours_hides_only_tasks_assigned_to_someone_else() {
    let me = id("me");
    for (a, yours) in [
        (Assignee::Unset, true),
        (Assignee::Anyone, true),
        (Assignee::User(me), true),
        (Assignee::User(id("other")), false),
    ] {
        assert_eq!(visible(a, me, true), yours, "{a:?}");
        assert!(visible(a, me, false), "All shows {a:?}");
    }
}
