//! Random sequences of every operation and drop, checking the invariants
//! after each step:
//! - a failed operation writes nothing; a successful one writes each
//!   register once, never a no-op, and only valid order keys;
//! - a task has at most one day and shows in at most one day list;
//! - a live task's home section exists, and it shows in exactly that
//!   section (todo or done part); trashed tasks show nowhere but the trash;
//! - every section's project exists; the tree is well-formed.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::*;
use iwilldo_domain::drop::{DropSource, DropTarget, Edge, drop};
use iwilldo_domain::model::{ChecklistParent, TaskState};
use iwilldo_domain::ops::{self, NewProject, NewTask, Position, TaskPatch, TreePlacement};
use iwilldo_domain::order_key::{is_canonical_key, is_valid_key};
use iwilldo_domain::query;
use iwilldo_domain::{
    ChecklistField, DomainResult, Field, FolderField, Id, LocalDate, ProjectField, SectionField,
    SpaceData, TaskField, TemplateField, Write,
};

const DAYS: [&str; 3] = ["2026-12-19", "2026-12-20", "2026-12-21"];

fn seed() -> SpaceData {
    let mut space = space().with_inbox();
    for p in ["p1", "p2"] {
        space = space.with_project(project(p, p));
        for s in ["a", "b"] {
            space = space.with_section(section(&format!("{p}{s}"), p, s));
        }
    }
    space = space
        .with_folder(folder("f", None, "f"))
        .with_template(template("tpl", "p1a", "t"));
    for i in 0..6 {
        let mut t = task(
            &format!("t{i}"),
            ["p1a", "p1b", "p2a"][i % 3],
            &format!("a{i}"),
        );
        if i % 2 == 0 {
            t = on_day(t, DAYS[i % 3], &format!("a{i}"));
        }
        if i % 3 == 0 {
            t = stashed(t, &format!("a{i}"));
        }
        space = space.with_task(t);
    }
    space
}

fn pick_task(rng: &mut Rng, space: &SpaceData) -> Id {
    let ids: Vec<Id> = space.tasks.keys().copied().collect();
    rng.pick(&ids).copied().unwrap_or(id("none"))
}

fn pick_tasks(rng: &mut Rng, space: &SpaceData) -> Vec<Id> {
    (0..1 + rng.below(3))
        .map(|_| pick_task(rng, space))
        .collect()
}

fn pick_section(rng: &mut Rng, space: &SpaceData) -> Id {
    let ids: Vec<Id> = space.sections.keys().copied().collect();
    rng.pick(&ids).copied().unwrap_or(id("none"))
}

fn pick_project(rng: &mut Rng, space: &SpaceData) -> Id {
    let ids: Vec<Id> = space.projects.keys().copied().collect();
    rng.pick(&ids).copied().unwrap_or(id("none"))
}

fn position(rng: &mut Rng, space: &SpaceData) -> Position {
    match rng.below(4) {
        0 => Position::First,
        1 => Position::Last,
        2 => Position::Before(pick_task(rng, space)),
        _ => Position::After(pick_task(rng, space)),
    }
}

fn day(rng: &mut Rng) -> LocalDate {
    date(DAYS[rng.below(DAYS.len())])
}

fn source(rng: &mut Rng, space: &SpaceData) -> DropSource {
    let t = pick_task(rng, space);
    match rng.below(6) {
        0 | 1 => DropSource::Task(t),
        2 => DropSource::DayEntry(t),
        3 => DropSource::StashEntry(t),
        4 => DropSource::Template(id("tpl")),
        _ => DropSource::Section(pick_section(rng, space)),
    }
}

fn target(rng: &mut Rng, space: &SpaceData) -> DropTarget {
    let t = pick_task(rng, space);
    match rng.below(9) {
        0 => DropTarget::Task(t),
        1 => DropTarget::DayEntry(t),
        2 => DropTarget::StashEntry(t),
        3 => DropTarget::Template(id("tpl")),
        4 => DropTarget::Section(pick_section(rng, space)),
        5 => DropTarget::Project(pick_project(rng, space)),
        6 => DropTarget::Day(day(rng)),
        7 => DropTarget::Stash,
        _ => DropTarget::TaskChecklist(t),
    }
}

/// One random operation; `Ok(writes)` or the error it returned.
fn random_op(rng: &mut Rng, env: &mut Env, space: &SpaceData) -> DomainResult<Vec<Write>> {
    let mut ctx = env.ctx();
    let ctx = &mut ctx;
    Ok(match rng.below(22) {
        0 => {
            ops::create_task(
                space,
                ctx,
                NewTask {
                    title: "new".into(),
                    section: rng.chance(80).then(|| pick_section(rng, space)),
                    position: position(rng, space),
                    day: rng.chance(40).then(|| (day(rng), position(rng, space))),
                    stash: rng.chance(30).then(|| position(rng, space)),
                    ..Default::default()
                },
            )?
            .writes
        }
        1 => {
            let t = pick_task(rng, space);
            let state = if rng.chance(50) {
                TaskState::Done
            } else {
                TaskState::Todo
            };
            ops::update_tasks(
                space,
                ctx,
                &[(
                    t,
                    TaskPatch {
                        state: Some(state),
                        ..Default::default()
                    },
                )],
            )?
        }
        2 => ops::toggle_done(space, ctx, &pick_tasks(rng, space))?,
        3 => {
            let ids = pick_tasks(rng, space);
            let d = day(rng);
            ops::schedule(space, ctx, &ids, d, position(rng, space))?
        }
        4 => ops::unschedule(space, ctx, &pick_tasks(rng, space))?,
        5 => {
            let ids = pick_tasks(rng, space);
            ops::stash(space, ctx, &ids, position(rng, space))?
        }
        6 => ops::unstash(space, ctx, &pick_tasks(rng, space))?,
        7 => {
            let ids = pick_tasks(rng, space);
            let section = pick_section(rng, space);
            ops::move_to_section(space, ctx, &ids, section, position(rng, space))?
        }
        8 => ops::move_to_project(
            space,
            ctx,
            &pick_tasks(rng, space),
            pick_project(rng, space),
        )?,
        9 => ops::trash(space, ctx, &pick_tasks(rng, space))?,
        10 => ops::restore(space, ctx, &pick_tasks(rng, space))?,
        11 => ops::purge(space, &pick_tasks(rng, space))?,
        12 => ops::roll_overdue(space, ctx),
        13 => ops::duplicate(space, ctx, &pick_tasks(rng, space))?
            .into_iter()
            .flat_map(|c| c.writes)
            .collect(),
        14..=16 => {
            let sources: Vec<DropSource> =
                (0..1 + rng.below(3)).map(|_| source(rng, space)).collect();
            let target = target(rng, space);
            let edge = if rng.chance(50) {
                Edge::Top
            } else {
                Edge::Bottom
            };
            drop(space, ctx, &sources, target, edge)
        }
        17 => ops::delete_projects(space, ctx, &[pick_project(rng, space)])?,
        18 => ops::delete_sections(space, ctx, &[pick_section(rng, space)])?,
        19 => {
            let to = pick_project(rng, space);
            let section = pick_section(rng, space);
            let position = if rng.chance(50) {
                Position::First
            } else {
                Position::Last
            };
            ops::move_section(space, ctx, section, to, position)?
        }
        20 => {
            ops::create_project(
                space,
                ctx,
                NewProject {
                    title: "P".into(),
                    icon: String::new(),
                    color: None,
                    placement: TreePlacement::Under {
                        parent: rng.chance(30).then_some(id("f")),
                        last: rng.chance(50),
                    },
                },
            )?
            .writes
        }
        _ => {
            let t = pick_task(rng, space);
            ops::add_checklist_item(space, ctx, ChecklistParent::Task(t), "step", Position::Last)?
                .writes
        }
    })
}

fn key_of(field: &Field) -> Option<&str> {
    match field {
        Field::Task(TaskField::Home(h)) | Field::Template(TemplateField::Home(h)) => Some(&h.key),
        Field::Task(TaskField::Day(Some(d))) => Some(&d.key),
        Field::Task(TaskField::Stash(Some(k)))
        | Field::Checklist(ChecklistField::Key(k))
        | Field::Section(SectionField::Key(k))
        | Field::Project(ProjectField::Key(k))
        | Field::Folder(FolderField::Key(k)) => Some(k),
        _ => None,
    }
}

fn check_writes(before: &SpaceData, writes: &[Write]) {
    let mut seen = BTreeSet::new();
    for w in writes {
        assert!(
            seen.insert((w.id, w.field.key())),
            "two writes to one register: {w:?}"
        );
        assert_ne!(
            before.value(w.id, w.field.key()).as_ref(),
            Some(&w.field),
            "no-op write {w:?}"
        );
        if let Some(key) = key_of(&w.field) {
            assert!(is_valid_key(key), "{w:?}");
            // New keys are canonical; a re-homed row may keep its fork key.
            let kept = matches!(&w.field, Field::Task(TaskField::Home(h)) if before.tasks.get(&w.id).is_some_and(|t| t.home.key == h.key));
            assert!(kept || is_canonical_key(key), "{w:?}");
        }
    }
}

fn check_space(space: &SpaceData) {
    let mut in_days: BTreeMap<Id, usize> = BTreeMap::new();
    for d in DAYS {
        let view = query::day_list(space, date(d));
        for t in view.todo.iter().chain(&view.done) {
            *in_days.entry(*t).or_default() += 1;
        }
    }
    let mut in_sections: BTreeMap<Id, usize> = BTreeMap::new();
    for &s in space.sections.keys() {
        let v = query::section_items(space, s);
        for t in v.todo.iter().map(|i| i.id()).chain(v.done.iter().copied()) {
            *in_sections.entry(t).or_default() += 1;
        }
    }
    let stash = query::stash_list(space);
    let stash: BTreeSet<Id> = stash.todo.iter().chain(&stash.done).copied().collect();
    let trash: BTreeSet<Id> = query::trash_list(space).into_iter().collect();
    for t in space.tasks.values() {
        let shown_days = in_days.get(&t.id).copied().unwrap_or(0);
        let shown_sections = in_sections.get(&t.id).copied().unwrap_or(0);
        let in_stash = stash.contains(&t.id);
        if t.trashed_at.is_some() {
            assert_eq!(
                (shown_days, shown_sections, in_stash),
                (0, 0, false),
                "trashed {t:?}"
            );
            assert!(trash.contains(&t.id));
        } else {
            assert!(
                space.sections.contains_key(&t.home.section),
                "live task without a section {t:?}"
            );
            assert_eq!(shown_sections, 1, "{t:?}");
            assert!(shown_days <= 1, "{t:?}");
            assert_eq!(
                shown_days == 1,
                t.day
                    .as_ref()
                    .is_some_and(|d| DAYS.contains(&d.date.to_string().as_str()))
            );
            assert_eq!(in_stash, t.stash.is_some());
        }
    }
    for s in space.sections.values() {
        assert!(
            space.projects.contains_key(&s.project),
            "orphan section {s:?}"
        );
    }
    let tree = query::tree(space);
    let nodes = space.folders.len() + space.projects.values().filter(|p| !p.inbox).count();
    assert_eq!(tree.len(), nodes);
}

#[test]
fn prop_random_operations_keep_the_invariants() {
    let mut rng = Rng(41);
    let mut env = Env::default();
    let mut failures = 0;
    let mut steps = 0;
    for _ in 0..250 {
        let mut space = seed();
        check_space(&space);
        for _ in 0..25 {
            steps += 1;
            let before = space.clone();
            match random_op(&mut rng, &mut env, &space) {
                Ok(writes) => {
                    check_writes(&before, &writes);
                    space.apply(&writes);
                }
                Err(_) => {
                    failures += 1;
                    assert_eq!(space, before);
                }
            }
            check_space(&space);
            env.now_ms += 1;
        }
    }
    // Both paths were exercised.
    assert!(failures > 0 && failures < steps, "{failures}/{steps}");
}
