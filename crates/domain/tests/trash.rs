//! Port of the fork's `apps/slices/src/space/trash.test.ts` (task tests;
//! notes and backups are cut), adapted to the `trashed_at` register (PLAN
//! §3: a trashed task keeps its rows and leaves every view, where the fork
//! deletes them and keeps a snapshot). Plus the trash invariants: trashing
//! keeps day, stash and checklist for restore; restore with a deleted
//! section lands in the inbox; deleting a project never loses a task.

mod common;

use common::*;
use iwilldo_domain::model::{ChecklistParent, TaskState, TemplateLink};
use iwilldo_domain::ops::{delete_projects, delete_sections, purge, purge_expired, restore, trash};
use iwilldo_domain::query::{day_list, section_items, stash_list, trash_list};
use iwilldo_domain::{DAY_MS, ErrorKind, SpaceData, TRASH_RETENTION_MS};

const DAY: &str = "2026-10-30";

/// `trash.test.ts:52-130`: `task` (on a day, with a done checklist item,
/// linked to a template that no longer exists) and `stashed`.
fn seed() -> SpaceData {
    let mut linked = on_day(task("task", "section", "a"), DAY, "a");
    linked.title = "Write report".into();
    linked.template = Some(TemplateLink {
        template: id("missing-tpl"),
        date: date("1970-01-01"),
    });
    let mut check = checklist_item("check", ChecklistParent::Task(id("task")), "a");
    check.text = "Outline".into();
    check.done = true;
    check.checked_at = Some(5);
    space()
        .with_inbox()
        .with_project(project("project", "a"))
        .with_section(section("section", "project", "a"))
        .with_task(linked)
        .with_task(stashed(task("stashed", "section", "a"), "b"))
        .with_item(check)
}

/// `trash.test.ts:170` "trashing removes the task and restoring brings back
/// its rows".
#[test]
fn trashing_hides_the_task_and_restoring_brings_it_back() {
    let mut env = Env::default();
    let mut space = seed();
    let before = space.clone();
    let writes = trash(&space, &mut env.ctx(), &ids(&["task", "stashed"])).unwrap();
    space.apply(&writes);

    assert_eq!(trash_list(&space).len(), 2);
    // Gone from every view…
    let items = section_items(&space, id("section"));
    assert!(items.todo.is_empty() && items.done.is_empty());
    assert_eq!(day_list(&space, date(DAY)), Default::default());
    assert_eq!(stash_list(&space), Default::default());
    // …but its day, stash and checklist are kept for restore.
    let t = &space.tasks[&id("task")];
    assert_eq!(t.trashed_at, Some(env.now_ms));
    assert_eq!(t.day, before.tasks[&id("task")].day);
    assert_eq!(space.tasks[&id("stashed")].stash, Some("b".into()));
    assert_eq!(space.checklist, before.checklist);

    let writes = restore(&space, &mut env.ctx(), &trash_list(&space)).unwrap();
    space.apply(&writes);
    assert_eq!(trash_list(&space), vec![]);
    assert_eq!(space.tasks[&id("stashed")], before.tasks[&id("stashed")]);
    // The template is gone, so the restored task detaches.
    let mut expected = before.tasks[&id("task")].clone();
    expected.template = None;
    assert_eq!(space.tasks[&id("task")], expected);
    assert_eq!(space.checklist, before.checklist);
    assert_eq!(day_list(&space, date(DAY)).todo, ids(&["task"]));
    assert_eq!(stash_list(&space).todo, ids(&["stashed"]));
}

/// `trash.test.ts:316` "restores into the inbox when the task's section is
/// gone".
#[test]
fn restores_into_the_inbox_when_the_section_is_gone() {
    let mut env = Env::default();
    let mut space = seed();
    space.apply(&trash(&space, &mut env.ctx(), &ids(&["task"])).unwrap());
    space.apply(&[iwilldo_domain::Write {
        id: id("section"),
        field: iwilldo_domain::Field::Section(iwilldo_domain::SectionField::Deleted(true)),
    }]);
    space.apply(&restore(&space, &mut env.ctx(), &ids(&["task"])).unwrap());
    let t = &space.tasks[&id("task")];
    assert_eq!(t.home.section, inbox_section(&space));
    assert_eq!(t.home.key, "a", "the fork keeps the key");
    // Adapted (deviation orphan-1, review M1 #1): the fork's inbox lists
    // only the restored task; `stashed`, left live in the deleted section
    // (as a concurrent delete leaves it), is in no list there. Here it shows
    // in the inbox too, with its register untouched.
    assert_eq!(
        section_items(&space, inbox_section(&space)).todo,
        [
            iwilldo_domain::query::SectionItem::Task(id("stashed")),
            iwilldo_domain::query::SectionItem::Task(id("task")),
        ]
    );
    assert_eq!(space.tasks[&id("stashed")].home.section, id("section"));
}

/// `trash.test.ts:333` "purges only rows trashed more than 30 days ago"
/// (the server job calls `purge_expired`).
#[test]
fn purges_only_tasks_trashed_more_than_30_days_ago() {
    let mut env = Env::default();
    let mut space = seed();
    space.apply(&trash(&space, &mut env.ctx(), &ids(&["task"])).unwrap());
    let expires_at = env.now_ms + TRASH_RETENTION_MS;
    assert_eq!(purge_expired(&space, expires_at), vec![]);
    let writes = purge_expired(&space, expires_at + 1);
    space.apply(&writes);
    assert_eq!(trash_list(&space), vec![]);
    assert!(!space.tasks.contains_key(&id("task")));
    assert!(space.tombstones.contains(&id("task")));
    assert!(
        space.tombstones.contains(&id("check")),
        "its checklist goes too"
    );
    assert!(space.tasks.contains_key(&id("stashed")));
    assert_eq!(TRASH_RETENTION_MS, 30 * DAY_MS);
}

#[test]
fn purge_deletes_trashed_tasks_forever_and_refuses_live_ones() {
    let mut env = Env::default();
    let mut space = seed();
    let err = purge(&space, &ids(&["task"])).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(
        purge(&space, &ids(&["nope"])).unwrap_err().kind,
        ErrorKind::NotFound
    );
    space.apply(&trash(&space, &mut env.ctx(), &ids(&["task"])).unwrap());
    space.apply(&purge(&space, &ids(&["task"])).unwrap());
    assert!(space.tombstones.contains(&id("task")));
    // Nothing brings it back.
    assert_eq!(
        restore(&space, &mut env.ctx(), &ids(&["task"]))
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
}

#[test]
fn trash_refuses_unknown_and_already_trashed_tasks_all_or_nothing() {
    let mut env = Env::default();
    let mut space = seed();
    let err = trash(&space, &mut env.ctx(), &ids(&["task", "nope"])).unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::NotFound,
            &*format!("task {} not found", id("nope"))
        )
    );
    space.apply(&trash(&space, &mut env.ctx(), &ids(&["task"])).unwrap());
    assert!(trash(&space, &mut env.ctx(), &ids(&["task"])).is_err());
    // Restoring a task that isn't in the trash changes nothing.
    assert_eq!(
        restore(&space, &mut env.ctx(), &ids(&["stashed"])).unwrap(),
        vec![]
    );
}

#[test]
fn the_trash_lists_newest_first_then_by_id_descending() {
    let mut env = Env::default();
    let mut space = seed().with_task(task("other", "section", "b"));
    space.apply(&trash(&space, &mut env.ctx(), &ids(&["task", "stashed"])).unwrap());
    env.now_ms += 1;
    space.apply(&trash(&space, &mut env.ctx(), &ids(&["other"])).unwrap());
    assert_eq!(trash_list(&space), ids(&["other", "task", "stashed"]));
}

#[test]
fn deleting_a_project_trashes_its_tasks_and_restore_lands_them_in_the_inbox() {
    let mut env = Env::default();
    let mut space = seed().with_task(done(task("finished", "section", "c"), 3));
    let writes = delete_projects(&space, &mut env.ctx(), &ids(&["project"])).unwrap();
    space.apply(&writes);
    assert!(!space.projects.contains_key(&id("project")));
    assert!(!space.sections.contains_key(&id("section")));
    assert_eq!(trash_list(&space).len(), 3, "todo and done tasks");
    space.apply(&restore(&space, &mut env.ctx(), &trash_list(&space)).unwrap());
    for t in space.tasks.values() {
        assert_eq!(t.home.section, inbox_section(&space));
    }
    assert_eq!(space.tasks[&id("finished")].state, TaskState::Done);
}

#[test]
fn deleting_a_section_trashes_its_tasks() {
    let mut env = Env::default();
    let mut space = seed();
    let writes = delete_sections(&space, &mut env.ctx(), &ids(&["section"])).unwrap();
    space.apply(&writes);
    assert_eq!(trash_list(&space).len(), 2);
    assert!(space.projects.contains_key(&id("project")));
}

// ───────────────────────────── properties ─────────────────────────────

/// Random projects/sections/tasks with days, stashes, checklists and some
/// tasks already in the trash.
fn random_space(rng: &mut Rng) -> SpaceData {
    let mut space = space().with_inbox();
    for p in 0..3 {
        space = space.with_project(project(&format!("p{p}"), &rng.key()));
        for s in 0..2 {
            space = space.with_section(section(&format!("s{p}{s}"), &format!("p{p}"), &rng.key()));
        }
    }
    for i in 0..rng.below(20) {
        let name = format!("t{i}");
        let section = format!("s{}{}", rng.below(3), rng.below(2));
        let mut t = task(&name, &section, &rng.key());
        if rng.chance(50) {
            t = on_day(t, "2026-03-01", &rng.key());
        }
        if rng.chance(40) {
            t = stashed(t, &rng.key());
        }
        if rng.chance(30) {
            t = done(t, 1);
        }
        if rng.chance(15) {
            t.trashed_at = Some(1);
        }
        space = space.with_task(t);
        if rng.chance(40) {
            space = space.with_item(checklist_item(
                &format!("c{i}"),
                ChecklistParent::Task(id(&name)),
                "V",
            ));
        }
    }
    space
}

#[test]
fn prop_trash_then_restore_gives_back_the_same_task() {
    let mut rng = Rng(31);
    let mut env = Env::default();
    for _ in 0..500 {
        let mut space = random_space(&mut rng);
        let live: Vec<_> = space
            .tasks
            .values()
            .filter(|t| t.trashed_at.is_none())
            .map(|t| t.id)
            .collect();
        let picked: Vec<_> = live.into_iter().filter(|_| rng.chance(50)).collect();
        let before = space.clone();
        space.apply(&trash(&space, &mut env.ctx(), &picked).unwrap());
        for id in &picked {
            let t = &space.tasks[id];
            let b = &before.tasks[id];
            assert_eq!((&t.day, &t.stash, &t.home), (&b.day, &b.stash, &b.home));
        }
        assert_eq!(space.checklist, before.checklist);
        space.apply(&restore(&space, &mut env.ctx(), &picked).unwrap());
        assert_eq!(space, before);
    }
}

#[test]
fn prop_deleting_a_project_never_loses_a_task() {
    let mut rng = Rng(32);
    let mut env = Env::default();
    for _ in 0..500 {
        let mut space = random_space(&mut rng);
        let doomed = id(&format!("p{}", rng.below(3)));
        let in_doomed: Vec<_> = space
            .tasks
            .values()
            .filter(|t| {
                space
                    .sections
                    .get(&t.home.section)
                    .is_some_and(|s| s.project == doomed)
            })
            .map(|t| t.id)
            .collect();
        let task_count = space.tasks.len();
        let checklist = space.checklist.clone();
        space.apply(&delete_projects(&space, &mut env.ctx(), &[doomed]).unwrap());
        assert_eq!(space.tasks.len(), task_count, "no task is deleted");
        assert_eq!(space.checklist, checklist);
        for id in &in_doomed {
            assert!(
                space.tasks[id].trashed_at.is_some(),
                "every task of the project is in the trash"
            );
        }
        // And all of them come back, into the inbox.
        space.apply(&restore(&space, &mut env.ctx(), &in_doomed).unwrap());
        for id in &in_doomed {
            assert_eq!(space.tasks[id].home.section, inbox_section(&space));
            assert_eq!(space.tasks[id].trashed_at, None);
        }
    }
}
