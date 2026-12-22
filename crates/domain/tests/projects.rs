//! Projects, sections and the inbox, and the derived counts.
//!
//! Ports: `projects.test.ts` (the count caches, adapted: PLAN §3 recomputes
//! derived counts on every replica, so "cache", "rebuild" and "applied
//! twice" become reads of `query::project_counts` / `day_counts` over the
//! registers), `sectionsTasks.test.ts:626` (inbox sections),
//! `mindmaps.test.ts:841` (a fresh inbox section; mindmap half cut),
//! `notes.test.ts:67` (creators; note half cut), `memberProfiles.test.ts:49`.

mod common;

use common::*;
use iwilldo_domain::model::{Creator, TaskState};
use iwilldo_domain::ops::{
    Created, NewProject, NewTask, Position, ProjectPatch, TaskPatch, TreePlacement, create_project,
    create_section, create_task, delete_projects, delete_sections, duplicate, ensure_inbox,
    move_section, rename_section, schedule, unschedule, update_project, update_tasks,
};
use iwilldo_domain::query::{
    DayCount, ProjectCounts, day_counts, default_member_name, overdue, project_counts,
    project_sections,
};
use iwilldo_domain::{ErrorKind, Field, Id, SpaceData, TaskField, Write};

fn new_project(space: &mut SpaceData, env: &mut Env, title: &str) -> (Id, Id) {
    let created = create_project(
        space,
        &mut env.ctx(),
        NewProject {
            title: title.into(),
            icon: String::new(),
            color: None,
            placement: TreePlacement::Under {
                parent: None,
                last: true,
            },
        },
    )
    .unwrap();
    space.apply(&created.writes);
    let first = project_sections(space, created.id)[0];
    (created.id, first)
}

/// `create_bare_project` (F2): the project as `create_project` writes it,
/// without the default sections, minting no ids for them; sections added
/// after it are the project's only ones.
#[test]
fn a_bare_project_has_no_default_sections() {
    let mut env = Env::default();
    let new = || NewProject {
        title: "Trip".into(),
        icon: "🧳".into(),
        color: Some("blue".into()),
        placement: TreePlacement::Under {
            parent: None,
            last: true,
        },
    };
    let mut full = SpaceData::new(id("space"));
    let with = create_project(&full, &mut env.ctx(), new()).unwrap();
    full.apply(&with.writes);
    assert_eq!(project_sections(&full, with.id).len(), 3);

    let mut env = Env::default();
    let mut space = SpaceData::new(id("space"));
    let bare = iwilldo_domain::ops::create_bare_project(&space, &mut env.ctx(), new()).unwrap();
    assert_eq!(bare.id, with.id, "the same id, minted first");
    assert!(bare.writes.iter().all(|w| w.id == bare.id));
    let project_writes: Vec<&Write> = with.writes.iter().filter(|w| w.id == with.id).collect();
    assert_eq!(bare.writes.iter().collect::<Vec<_>>(), project_writes);
    space.apply(&bare.writes);
    assert_eq!(space.projects[&bare.id].title, "Trip");
    assert!(project_sections(&space, bare.id).is_empty());
    let packing =
        create_section(&space, &mut env.ctx(), bare.id, "Packing", Position::Last).unwrap();
    space.apply(&packing.writes);
    assert_eq!(project_sections(&space, bare.id), [packing.id]);
}

fn new_task(space: &mut SpaceData, env: &mut Env, section: Id, title: &str) -> Id {
    let created = create_task(
        space,
        &mut env.ctx(),
        NewTask {
            title: title.into(),
            section: Some(section),
            ..Default::default()
        },
    )
    .unwrap();
    space.apply(&created.writes);
    created.id
}

fn set_state(space: &mut SpaceData, env: &mut Env, task: Id, state: TaskState) {
    let patch = TaskPatch {
        state: Some(state),
        ..Default::default()
    };
    let writes = update_tasks(space, &mut env.ctx(), &[(task, patch)]).unwrap();
    space.apply(&writes);
}

fn plan(space: &mut SpaceData, env: &mut Env, task: Id, day: &str) {
    let writes = schedule(space, &mut env.ctx(), &[task], date(day), Position::Last).unwrap();
    space.apply(&writes);
}

#[test]
fn new_projects_get_week_month_and_ideas_and_the_inbox_one_section() {
    let mut env = Env::default();
    let mut space = space();
    space.apply(&ensure_inbox(&space, 1));
    assert_eq!(ensure_inbox(&space, 2), vec![], "idempotent");
    let inbox = space.inbox().unwrap();
    assert!(inbox.inbox);
    assert_eq!(inbox.title, "Inbox");
    assert_eq!(project_sections(&space, inbox.id), [inbox_section(&space)]);
    let (project, _) = new_project(&mut space, &mut env, "  Home  ");
    assert_eq!(space.projects[&project].title, "Home");
    let titles: Vec<&str> = project_sections(&space, project)
        .iter()
        .map(|s| space.sections[s].title.as_str())
        .collect();
    assert_eq!(titles, ["Week", "Month", "Ideas"]);
}

#[test]
fn project_titles_are_required_and_colours_are_presets_or_hex() {
    let mut env = Env::default();
    let space = space();
    let make = |env: &mut Env, title: &str, color: Option<&str>| {
        create_project(
            &space,
            &mut env.ctx(),
            NewProject {
                title: title.into(),
                icon: "🏠".into(),
                color: color.map(str::to_owned),
                placement: TreePlacement::Under {
                    parent: None,
                    last: true,
                },
            },
        )
    };
    assert_eq!(
        make(&mut env, "  ", None).unwrap_err().kind,
        ErrorKind::Invalid
    );
    for ok in ["teal", "#a0B1c2"] {
        let created: Created = make(&mut env, "P", Some(ok)).unwrap();
        let p = &space.applied(&created.writes).projects[&created.id];
        assert_eq!((p.color.as_deref(), p.icon.as_str()), (Some(ok), "🏠"));
    }
    for bad in ["mauve", "#12345", "#12345g", "123456"] {
        assert_eq!(
            make(&mut env, "P", Some(bad)).unwrap_err().kind,
            ErrorKind::Invalid,
            "{bad}"
        );
    }
}

#[test]
fn updating_a_project() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (project, _) = new_project(&mut space, &mut env, "P");
    let writes = update_project(
        &space,
        &mut env.ctx(),
        project,
        ProjectPatch {
            title: Some("Q".into()),
            icon: Some("📦".into()),
            color: Some(Some("blue".into())),
            default_assignee: Some(Some(id("ada"))),
        },
    )
    .unwrap();
    space.apply(&writes);
    let p = &space.projects[&project];
    assert_eq!(
        (p.title.as_str(), p.icon.as_str(), p.color.as_deref()),
        ("Q", "📦", Some("blue"))
    );
    assert_eq!(p.default_assignee, Some(id("ada")));
    // The inbox may be renamed; unknown projects are not found.
    let inbox = inbox_project(&space);
    assert!(
        update_project(
            &space,
            &mut env.ctx(),
            inbox,
            ProjectPatch {
                title: Some("In".into()),
                ..Default::default()
            }
        )
        .is_ok()
    );
    let err =
        update_project(&space, &mut env.ctx(), id("nope"), ProjectPatch::default()).unwrap_err();
    assert_eq!(
        (err.kind, err.message),
        (
            ErrorKind::NotFound,
            format!("project {} not found", id("nope"))
        )
    );
}

#[test]
fn deleting_projects_refuses_the_inbox_templates_and_unknown_ids() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (project, first) = new_project(&mut space, &mut env, "Chores");
    let inbox = inbox_project(&space);
    let err = delete_projects(&space, &mut env.ctx(), &[inbox]).unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Conflict, "the inbox cannot be deleted")
    );
    let err = delete_projects(&space, &mut env.ctx(), &[id("nope")]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    let with_template = space
        .clone()
        .with_template(template("tpl", &name(first), "V"));
    let mut with_template = with_template;
    with_template
        .templates
        .get_mut(&id("tpl"))
        .unwrap()
        .home
        .section = first;
    let err = delete_projects(&with_template, &mut env.ctx(), &[project]).unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::Conflict,
            "project \"Chores\" has recurring templates; delete or move them in the app first"
        )
    );
    // All or nothing: a refused entry anywhere writes nothing.
    assert!(delete_projects(&space, &mut env.ctx(), &[project, inbox]).is_err());
    let writes = delete_projects(&space, &mut env.ctx(), &[project]).unwrap();
    space.apply(&writes);
    assert!(!space.projects.contains_key(&project));
    assert!(project_sections(&space, project).is_empty());
}

#[test]
fn sections_create_rename_move_and_delete() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (p, week) = new_project(&mut space, &mut env, "P");
    let (q, q_week) = new_project(&mut space, &mut env, "Q");
    let created =
        create_section(&space, &mut env.ctx(), p, "Later", Position::Before(week)).unwrap();
    space.apply(&created.writes);
    let sections = project_sections(&space, p);
    assert_eq!(sections[0], created.id);
    assert_eq!(sections.len(), 4);

    space.apply(&rename_section(&space, &mut env.ctx(), created.id, " Soon ").unwrap());
    assert_eq!(space.sections[&created.id].title, "Soon");

    // Reorder within the project, then move to another project.
    space.apply(&move_section(&space, &mut env.ctx(), created.id, p, Position::Last).unwrap());
    assert_eq!(*project_sections(&space, p).last().unwrap(), created.id);
    space.apply(
        &move_section(
            &space,
            &mut env.ctx(),
            created.id,
            q,
            Position::After(q_week),
        )
        .unwrap(),
    );
    assert_eq!(project_sections(&space, q)[1], created.id);
    assert_eq!(space.sections[&created.id].project, q);

    // An anchor must be a section of the destination project.
    let err = move_section(
        &space,
        &mut env.ctx(),
        created.id,
        p,
        Position::Before(q_week),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);

    // A section holding templates can't be deleted.
    let mut with_template = space.clone().with_template(template("tpl", "x", "V"));
    with_template
        .templates
        .get_mut(&id("tpl"))
        .unwrap()
        .home
        .section = created.id;
    let err = delete_sections(&with_template, &mut env.ctx(), &[created.id]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(
        err.message,
        "section \"Soon\" has recurring templates; delete or move them in the app first"
    );
    space.apply(&delete_sections(&space, &mut env.ctx(), &[created.id]).unwrap());
    assert!(!space.sections.contains_key(&created.id));
}

/// `sectionsTasks.test.ts:626` "rejects creating, moving, or deleting inbox
/// sections".
#[test]
fn rejects_creating_moving_or_deleting_inbox_sections() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (project, section) = new_project(&mut space, &mut env, "P");
    let inbox = inbox_project(&space);
    let inbox_s = inbox_section(&space);
    let conflict = |r: iwilldo_domain::DomainResult<Vec<Write>>| r.unwrap_err();

    let err = create_section(&space, &mut env.ctx(), inbox, "Invalid", Position::Last).unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::Conflict,
            "Inbox project cannot contain project sections"
        )
    );
    let err = conflict(move_section(
        &space,
        &mut env.ctx(),
        section,
        inbox,
        Position::Last,
    ));
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::Conflict,
            "Inbox project cannot contain project sections"
        )
    );
    let err = conflict(move_section(
        &space,
        &mut env.ctx(),
        inbox_s,
        project,
        Position::Last,
    ));
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Conflict, "Inbox section cannot be moved")
    );
    let err = conflict(delete_sections(&space, &mut env.ctx(), &[inbox_s]));
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::Conflict, "Inbox section cannot be deleted")
    );
}

/// `mindmaps.test.ts:841` "creates a fresh inbox section when the last one
/// was deleted" (adapted: the inbox section can't be deleted here, but a
/// space may lack it — an import, a partial sync — and then the first task
/// without a section re-creates it; if its id was ever tombstoned, a fresh
/// section takes its place).
#[test]
fn a_task_without_a_section_recreates_the_inbox_section() {
    let mut env = Env::default();
    let space = space();
    let created = create_task(
        &space,
        &mut env.ctx(),
        NewTask {
            title: "t".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let space = space.applied(&created.writes);
    assert_eq!(space.tasks[&created.id].home.section, inbox_section(&space));
    assert!(space.inbox().is_some());

    let mut gone = space.clone();
    gone.apply(&[Write {
        id: inbox_section(&gone),
        field: Field::Section(iwilldo_domain::SectionField::Deleted(true)),
    }]);
    let first = create_task(
        &gone,
        &mut env.ctx(),
        NewTask {
            title: "a".into(),
            ..Default::default()
        },
    )
    .unwrap();
    gone.apply(&first.writes);
    let fresh = gone.tasks[&first.id].home.section;
    assert_ne!(fresh, inbox_section(&gone));
    assert_eq!(gone.sections[&fresh].project, inbox_project(&gone));
    let second = create_task(
        &gone,
        &mut env.ctx(),
        NewTask {
            title: "b".into(),
            ..Default::default()
        },
    )
    .unwrap();
    gone.apply(&second.writes);
    assert_eq!(
        gone.tasks[&second.id].home.section, fresh,
        "and later tasks go there too"
    );
}

/// `notes.test.ts:67` "records who created a task and keeps it across
/// conversions" (notes cut: the task half; conversions keep the creator,
/// copies take the copier's).
#[test]
fn records_who_created_a_task() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    env.actor = Creator {
        user: Some(id("creator")),
        agent: Some(id("assistant")),
    };
    let t = create_task(
        &space,
        &mut env.ctx(),
        NewTask {
            title: "1".into(),
            ..Default::default()
        },
    )
    .unwrap();
    space.apply(&t.writes);
    assert_eq!(space.tasks[&t.id].created_by, env.actor);
    env.actor = Creator::default();
    let t2 = create_task(
        &space,
        &mut env.ctx(),
        NewTask {
            title: "2".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !t2.writes
            .iter()
            .any(|w| matches!(w.field, Field::Task(TaskField::CreatedBy(_)))),
        "no actor: no creator register"
    );
    env.actor = Creator {
        user: Some(id("converter")),
        agent: None,
    };
    let copies = duplicate(&space, &mut env.ctx(), &[t.id]).unwrap();
    let copied = space.applied(&copies[0].writes);
    assert_eq!(copied.tasks[&copies[0].id].created_by, env.actor);
}

/// `memberProfiles.test.ts:49` "names a member by their email's local part
/// until they pick a name".
#[test]
fn names_a_member_by_the_local_part_of_their_email() {
    assert_eq!(default_member_name("ada@example.com"), "ada");
    assert_eq!(default_member_name("@example.com"), "@example.com");
    assert_eq!(default_member_name("plain"), "plain");
}

// ───────────────────── projects.test.ts: the count caches ─────────────────────

/// `projects.test.ts:165` "updates cached project counts from task
/// changes" and `:192` "rebuilds cached project counts from existing tasks".
#[test]
fn project_counts_follow_task_changes() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (project, section) = new_project(&mut space, &mut env, "P");
    let today = date("2026-04-19");
    let task = new_task(&mut space, &mut env, section, "cached");
    assert_eq!(project_counts(&space, project, today).todo, 1);
    set_state(&mut space, &mut env, task, TaskState::Done);
    assert_eq!(project_counts(&space, project, today).todo, 0);

    // From existing rows (a replica that just loaded them).
    let existing = new_task(&mut space, &mut env, section, "existing");
    let rebuilt = SpaceData {
        incomplete: Default::default(),
        ..space.clone()
    };
    assert_eq!(project_counts(&rebuilt, project, today).todo, 1);
    let _ = existing;
}

/// `projects.test.ts:254` "returns all projects with cached task counts in
/// one selector", `:281` "returns overdue project counts in the bulk stats
/// selector" and `:359` "rebuilds scheduled todo cache from existing
/// entries".
#[test]
fn project_counts_count_todo_and_overdue_tasks() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (project, section) = new_project(&mut space, &mut env, "P");
    let today = date("2026-04-19");
    let overdue_task = new_task(&mut space, &mut env, section, "overdue");
    let today_task = new_task(&mut space, &mut env, section, "today");
    let done_overdue = new_task(&mut space, &mut env, section, "done overdue");
    set_state(&mut space, &mut env, done_overdue, TaskState::Done);
    plan(&mut space, &mut env, overdue_task, "2026-04-18");
    plan(&mut space, &mut env, done_overdue, "2026-04-18");
    plan(&mut space, &mut env, today_task, "2026-04-19");
    assert_eq!(
        project_counts(&space, project, today),
        ProjectCounts {
            todo: 2,
            overdue: 1
        }
    );
    set_state(&mut space, &mut env, overdue_task, TaskState::Done);
    assert_eq!(
        project_counts(&space, project, today),
        ProjectCounts {
            todo: 1,
            overdue: 0
        }
    );
    // Other projects are not counted.
    let (other, _) = new_project(&mut space, &mut env, "Other");
    assert_eq!(
        project_counts(&space, other, today),
        ProjectCounts::default()
    );
}

/// `projects.test.ts:1065` "does not count a task scheduled for today as
/// overdue in a timezone behind UTC" (dates are local calendar days here,
/// so no zone can shift one).
#[test]
fn a_task_planned_for_today_is_not_overdue() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (project, section) = new_project(&mut space, &mut env, "P");
    let task = new_task(&mut space, &mut env, section, "today");
    plan(&mut space, &mut env, task, "2026-09-10");
    let today = date("2026-09-10");
    assert_eq!(project_counts(&space, project, today).overdue, 0);
    assert_eq!(overdue(&space, today), vec![]);
    assert_eq!(overdue(&space, date("2026-09-11")), vec![task]);
}

fn counts(space: &SpaceData) -> Vec<(String, usize, usize)> {
    day_counts(space, date("2026-04-01"), date("2026-04-30"))
        .into_iter()
        .map(|DayCount { date, todo, done }| (date.to_string(), todo, done))
        .collect()
}

fn c(day: &str, todo: usize, done: usize) -> (String, usize, usize) {
    (day.to_owned(), todo, done)
}

/// `projects.test.ts:487` "counts scheduled tasks on their day as they
/// change".
#[test]
fn day_counts_follow_scheduled_tasks() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (_, section) = new_project(&mut space, &mut env, "P");
    let [a, b, t] = ["a", "b", "c"].map(|n| new_task(&mut space, &mut env, section, n));
    plan(&mut space, &mut env, a, "2026-04-18");
    plan(&mut space, &mut env, b, "2026-04-18");
    plan(&mut space, &mut env, t, "2026-04-19");
    assert_eq!(
        counts(&space),
        [c("2026-04-18", 2, 0), c("2026-04-19", 1, 0)]
    );

    set_state(&mut space, &mut env, b, TaskState::Done);
    assert_eq!(
        counts(&space),
        [c("2026-04-18", 1, 1), c("2026-04-19", 1, 0)]
    );

    // Moved: the emptied day loses its row.
    plan(&mut space, &mut env, t, "2026-04-18");
    assert_eq!(counts(&space), [c("2026-04-18", 2, 1)]);

    space.apply(&unschedule(&space, &mut env.ctx(), &[a]).unwrap());
    space.apply(&[Write {
        id: b,
        field: Field::Task(TaskField::Deleted(true)),
    }]);
    assert_eq!(counts(&space), [c("2026-04-18", 1, 0)]);

    set_state(&mut space, &mut env, t, TaskState::Done);
    set_state(&mut space, &mut env, t, TaskState::Todo);
    assert_eq!(counts(&space), [c("2026-04-18", 1, 0)]);
}

/// `projects.test.ts:531` "leaves counts alone when a task's title
/// changes".
#[test]
fn day_counts_ignore_title_changes() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (_, section) = new_project(&mut space, &mut env, "P");
    let task = new_task(&mut space, &mut env, section, "count-title");
    plan(&mut space, &mut env, task, "2026-04-18");
    let before = counts(&space);
    let patch = TaskPatch {
        title: Some("Renamed".into()),
        ..Default::default()
    };
    space.apply(&update_tasks(&space, &mut env.ctx(), &[(task, patch)]).unwrap());
    assert_eq!(counts(&space), before);
    assert_eq!(before, [c("2026-04-18", 1, 0)]);
}

/// `projects.test.ts:547` "stays exact when the same change is applied
/// twice" (a day move delivered twice, as a sync retry would).
#[test]
fn day_counts_stay_exact_when_a_change_arrives_twice() {
    let mut env = Env::default();
    let mut space = space().with_inbox();
    let (_, section) = new_project(&mut space, &mut env, "P");
    let task = new_task(&mut space, &mut env, section, "count-twice");
    plan(&mut space, &mut env, task, "2026-04-18");
    let mut moved = space.tasks[&task].day.clone().unwrap();
    moved.date = date("2026-04-19");
    let write = Write {
        id: task,
        field: Field::Task(TaskField::Day(Some(moved))),
    };
    space.apply(std::slice::from_ref(&write));
    space.apply(std::slice::from_ref(&write));
    assert_eq!(counts(&space), [c("2026-04-19", 1, 0)]);
}
