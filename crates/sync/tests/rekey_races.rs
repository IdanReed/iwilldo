//! Review M1 #3, end to end through LWW registers: a re-key rewrote the
//! composite `day` register of every row in the list, stamped later than a
//! concurrent move of one of those rows on another device, so the move was
//! silently reverted. Generated instances of templates with equal keys tied
//! on every day, so an ordinary drop between them re-keyed the day.

mod common;

use common::id;
use iwilldo_domain::ops::{self, Ctx, NewProject, NewTask, Position, TreePlacement};
use iwilldo_domain::{
    Creator, Home, Id, IdSource, LocalDate, SpaceData, Task, TaskField, Template, Write,
};
use iwilldo_sync::{Change, Hlc, SpaceReplica};

const NOW: i64 = 1_800_000_000_000;

struct Counter(u128);

impl IdSource for Counter {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        id(0x2000_0000 + self.0)
    }
}

fn today() -> LocalDate {
    LocalDate::from_ymd(2026, 12, 20).unwrap()
}

fn at(wall_ms: i64, node: u64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 0,
        node,
    }
}

fn stamp(writes: Vec<Write>, hlc: Hlc) -> Vec<Change> {
    writes.into_iter().map(|w| Change::stamp(w, hlc)).collect()
}

/// A replica holding `changes`, and its materialised space.
fn replica(space: Id, changes: &[Change]) -> (SpaceReplica, SpaceData) {
    let mut r = SpaceReplica::new(space);
    r.apply_all(changes);
    let data = r.materialize();
    (r, data)
}

/// A project with two sections, each holding a daily template first in its
/// section (key `V` for both, as `key_between(None, None)` gives every
/// first row), and today's generated instances.
fn base(ids: &mut Counter) -> (Id, Vec<Change>, [Id; 2]) {
    let space_id = id(0x5ace);
    let mut ctx = Ctx {
        now_ms: NOW,
        today: today(),
        actor: Creator::default(),
        ids,
    };
    let space = SpaceData::new(space_id);
    let mut changes = stamp(ops::ensure_inbox(&space, NOW), at(NOW, 1));
    let space = space.applied(&ops::ensure_inbox(&space, NOW));
    let project = ops::create_project(
        &space,
        &mut ctx,
        NewProject {
            title: "Chores".into(),
            icon: String::new(),
            color: None,
            placement: TreePlacement::Under {
                parent: None,
                last: true,
            },
        },
    )
    .unwrap();
    changes.extend(stamp(project.writes.clone(), at(NOW + 1, 1)));
    let mut space = space.applied(&project.writes);
    let sections = iwilldo_domain::query::project_sections(&space, project.id);
    let mut templates = Vec::new();
    for (i, section) in sections.iter().take(2).enumerate() {
        let task = ops::create_task(
            &space,
            &mut ctx,
            NewTask {
                title: format!("daily {i}"),
                section: Some(*section),
                ..NewTask::default()
            },
        )
        .unwrap();
        space.apply(&task.writes);
        changes.extend(stamp(task.writes, at(NOW + 2, 1)));
        let t = ops::convert_to_template(&space, &mut ctx, task.id, "FREQ=DAILY").unwrap();
        space.apply(&t.writes);
        changes.extend(stamp(t.writes, at(NOW + 3, 1)));
        templates.push(t.id);
    }
    let a: &Template = &space.templates[&templates[0]];
    let b: &Template = &space.templates[&templates[1]];
    assert_eq!(
        a.home.key, b.home.key,
        "the setup needs equal template keys"
    );
    let run = iwilldo_domain::recurrence::generate_due(&space, today());
    for g in &run.instances {
        changes.extend(stamp(g.writes.clone(), Hlc::generated(g.date)));
    }
    changes.extend(stamp(run.checkpoints, at(NOW + 4, 1)));
    let instances = [
        iwilldo_domain::ids::instance_id(space_id, templates[0], today()),
        iwilldo_domain::ids::instance_id(space_id, templates[1], today()),
    ];
    (space_id, changes, instances)
}

#[test]
fn a_drop_between_generated_instances_never_reverts_a_concurrent_unschedule() {
    let mut ids = Counter(0);
    let (space_id, base, [first, second]) = base(&mut ids);
    let (_, data) = replica(space_id, &base);
    assert_ne!(
        data.tasks[&first].day.as_ref().unwrap().key,
        data.tasks[&second].day.as_ref().unwrap().key,
        "instances of templates with equal keys tie"
    );
    // Device B, offline: takes the second instance off today.
    let mut ctx_b = Ctx {
        now_ms: NOW + 10,
        today: today(),
        actor: Creator::default(),
        ids: &mut ids,
    };
    let b = stamp(
        ops::unschedule(&data, &mut ctx_b, &[second]).unwrap(),
        at(NOW + 10, 2),
    );
    // Device A, later: drops a new task right after each instance.
    let mut a = Vec::new();
    let mut a_data = data.clone();
    for (i, anchor) in [first, second].into_iter().enumerate() {
        let mut ctx_a = Ctx {
            now_ms: NOW + 20,
            today: today(),
            actor: Creator::default(),
            ids: &mut ids,
        };
        let created = ops::create_task(
            &a_data,
            &mut ctx_a,
            NewTask {
                title: format!("after {i}"),
                day: Some((today(), Position::After(anchor))),
                ..NewTask::default()
            },
        )
        .unwrap();
        a_data.apply(&created.writes);
        a.extend(stamp(created.writes, at(NOW + 20 + i as i64, 3)));
    }
    // Both orders of arrival end with B's unschedule in place.
    for merged in [
        [base.clone(), b.clone(), a.clone()].concat(),
        [base.clone(), a.clone(), b.clone()].concat(),
    ] {
        let (_, data) = replica(space_id, &merged);
        let t: &Task = &data.tasks[&second];
        assert_eq!(t.day, None, "B's move was reverted");
        assert!(data.tasks[&first].day.is_some());
    }
}

#[test]
fn a_tie_re_key_never_reverts_a_concurrent_move_of_another_row() {
    let space_id = id(0x5ace);
    let day = |key: &str| {
        Some(iwilldo_domain::DayPlacement {
            date: today(),
            key: key.into(),
        })
    };
    let mut base: Vec<Change> = Vec::new();
    let mut ids = Counter(0);
    let space = SpaceData::new(space_id);
    base.extend(stamp(ops::ensure_inbox(&space, NOW), at(NOW, 1)));
    // `p` and `q` were placed at the same spot on two offline devices.
    let rows: Vec<(Id, &str)> = vec![
        (id(0x10), "1"),
        (id(0x11), "V"),
        (id(0x12), "V"),
        (id(0x13), "k"),
        (id(0x14), "x"),
    ];
    for (row, key) in &rows {
        let w = |field| Write {
            id: *row,
            field: iwilldo_domain::Field::Task(field),
        };
        base.extend(stamp(
            vec![
                w(TaskField::CreatedAt(NOW)),
                w(TaskField::Title("row".into())),
                w(TaskField::Home(Home {
                    section: iwilldo_domain::ids::inbox_section_id(space_id),
                    key: "V".into(),
                })),
                w(TaskField::Day(day(key))),
            ],
            at(NOW + 1, 1),
        ));
    }
    let (_, data) = replica(space_id, &base);
    // Device B moves every row but the tied pair to tomorrow, one at a time.
    for (moved, _) in rows.iter().filter(|(_, k)| *k != "V") {
        let mut ctx_b = Ctx {
            now_ms: NOW + 10,
            today: today(),
            actor: Creator::default(),
            ids: &mut ids,
        };
        let b = stamp(
            ops::schedule(
                &data,
                &mut ctx_b,
                &[*moved],
                today().add_days(1),
                Position::Last,
            )
            .unwrap(),
            at(NOW + 10, 2),
        );
        // Device A, later, drops a new task between the tied rows.
        let mut ctx_a = Ctx {
            now_ms: NOW + 20,
            today: today(),
            actor: Creator::default(),
            ids: &mut ids,
        };
        let created = ops::create_task(
            &data,
            &mut ctx_a,
            NewTask {
                title: "between".into(),
                day: Some((today(), Position::After(id(0x11)))),
                ..NewTask::default()
            },
        )
        .unwrap();
        let a = stamp(created.writes, at(NOW + 20, 3));
        let (_, merged) = replica(space_id, &[base.clone(), b, a].concat());
        assert_eq!(
            merged.tasks[moved].day.as_ref().unwrap().date,
            today().add_days(1),
            "the re-key reverted the move of {moved}"
        );
    }
}
