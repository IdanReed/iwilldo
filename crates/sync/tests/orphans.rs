//! Review M1 #1: deletes of sections and projects check only the deleting
//! replica's view, so a task or template created, moved or restored into
//! the section (or a section moved into the project) on another device
//! survived the merge homed in a tombstoned section: in no list and not in
//! the trash, and an orphaned template kept generating invisible instances.
//!
//! The repair is on read, the same on every replica and with no writes: a
//! task or template whose home section, or that section's project, is gone
//! shows in the inbox section (keeping its key) in every query, drop,
//! operation and generation, until an operation moves it.

mod common;

use common::id;
use iwilldo_domain::drop::{DropSource, DropTarget, Edge};
use iwilldo_domain::ids::inbox_section_id;
use iwilldo_domain::ops::{self, Ctx, NewProject, NewTask, Position, TreePlacement};
use iwilldo_domain::query::{self, SectionItem};
use iwilldo_domain::{Creator, Id, IdSource, LocalDate, SpaceData, Write};
use iwilldo_sync::{Change, Hlc, SpaceReplica};
use proptest::prelude::*;

const NOW: i64 = 1_800_000_000_000;

struct Counter(u128);

impl IdSource for Counter {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        id(0x3000_0000 + self.0)
    }
}

fn today() -> LocalDate {
    LocalDate::from_ymd(2026, 12, 20).unwrap()
}

/// One device: its replica, its clock and the changes it made.
struct Device {
    replica: SpaceReplica,
    data: SpaceData,
    node: u64,
    wall: i64,
    made: Vec<Change>,
}

impl Device {
    fn new(base: &SpaceReplica, node: u64) -> Device {
        Device {
            replica: base.clone(),
            data: base.materialize(),
            node,
            wall: NOW + 1000,
            made: Vec::new(),
        }
    }

    fn write(&mut self, writes: Vec<Write>) {
        self.wall += 1;
        let hlc = Hlc {
            wall_ms: self.wall,
            counter: 0,
            node: self.node,
        };
        let changes: Vec<Change> = writes.into_iter().map(|w| Change::stamp(w, hlc)).collect();
        self.replica.apply_all(&changes);
        self.made.extend(changes);
        self.data = self.replica.materialize();
    }

    fn generate(&mut self, day: LocalDate) {
        let run = iwilldo_domain::recurrence::generate_due(&self.data, day);
        let mut changes = Vec::new();
        for g in &run.instances {
            changes.extend(
                g.writes
                    .iter()
                    .map(|w| Change::stamp(w.clone(), Hlc::generated(g.date))),
            );
        }
        self.replica.apply_all(&changes);
        self.made.extend(changes);
        self.data = self.replica.materialize();
        self.write(run.checkpoints);
    }
}

fn ctx(ids: &mut Counter) -> Ctx<'_> {
    Ctx {
        now_ms: NOW + 1000,
        today: today(),
        actor: Creator::default(),
        ids,
    }
}

/// The inbox, two projects (each with `Week`, `Month`, `Ideas`), a task in
/// every section, a trashed task in `Week` and a daily template in `Month`
/// of the first project.
fn base(ids: &mut Counter) -> SpaceReplica {
    let mut d = Device::new(&SpaceReplica::new(id(0x5ace)), 1);
    d.wall = NOW;
    let inbox = ops::ensure_inbox(&d.data, NOW);
    d.write(inbox);
    for name in ["Home", "Work"] {
        let p = ops::create_project(
            &d.data,
            &mut ctx(ids),
            NewProject {
                title: name.into(),
                icon: String::new(),
                color: None,
                placement: TreePlacement::Under {
                    parent: None,
                    last: true,
                },
            },
        )
        .unwrap();
        d.write(p.writes);
    }
    let sections: Vec<Id> = d.data.sections.keys().copied().collect();
    for s in sections {
        let t = ops::create_task(
            &d.data,
            &mut ctx(ids),
            NewTask {
                title: "task".into(),
                section: Some(s),
                ..NewTask::default()
            },
        )
        .unwrap();
        d.write(t.writes);
    }
    let (week, month) = first_project_sections(&d.data);
    let trashed = section_tasks(&d.data, week)[0];
    let writes = ops::trash(&d.data, &mut ctx(ids), &[trashed]).unwrap();
    d.write(writes);
    let to_template = section_tasks(&d.data, month)[0];
    let t = ops::convert_to_template(&d.data, &mut ctx(ids), to_template, "FREQ=DAILY").unwrap();
    d.write(t.writes);
    d.replica
}

fn first_project(data: &SpaceData) -> Id {
    let tree = query::tree(data);
    tree[0].id
}

fn first_project_sections(data: &SpaceData) -> (Id, Id) {
    let sections = query::project_sections(data, first_project(data));
    (sections[0], sections[1])
}

fn section_tasks(data: &SpaceData, section: Id) -> Vec<Id> {
    query::section_items(data, section)
        .todo
        .into_iter()
        .filter_map(|i| match i {
            SectionItem::Task(t) => Some(t),
            SectionItem::Template(_) => None,
        })
        .collect()
}

fn merge(base: &SpaceReplica, devices: &[&Device]) -> SpaceData {
    let mut r = base.clone();
    for d in devices {
        r.apply_all(&d.made);
    }
    r.materialize()
}

/// Every list a shell shows: each project's sections (the inbox included),
/// by project.
fn shown(data: &SpaceData) -> (Vec<Id>, Vec<Id>) {
    let mut tasks = Vec::new();
    let mut templates = Vec::new();
    for project in data.projects.keys() {
        for section in query::project_sections(data, *project) {
            let view = query::section_items(data, section);
            for item in view.todo {
                match item {
                    SectionItem::Task(t) => tasks.push(t),
                    SectionItem::Template(t) => templates.push(t),
                }
            }
            tasks.extend(view.done);
        }
    }
    (tasks, templates)
}

/// No live task outside every list, no trashed one outside the trash, no
/// template outside every list; nothing shown twice.
fn assert_reachable(data: &SpaceData) {
    let (tasks, templates) = shown(data);
    let trash = query::trash_list(data);
    for t in data.tasks.values() {
        let n = if t.trashed_at.is_some() {
            trash.iter().filter(|id| **id == t.id).count()
        } else {
            tasks.iter().filter(|id| **id == t.id).count()
        };
        assert_eq!(n, 1, "task {} ({:?}) shows {n} times", t.id, t.home);
    }
    for t in data.templates.values() {
        let n = templates.iter().filter(|id| **id == t.id).count();
        assert_eq!(n, 1, "template {} ({:?}) shows {n} times", t.id, t.home);
    }
}

fn inbox_items(data: &SpaceData) -> Vec<Id> {
    query::section_items(data, inbox_section_id(data.id))
        .todo
        .iter()
        .map(|i| i.id())
        .collect()
}

#[test]
fn a_task_created_in_a_concurrently_deleted_section_shows_in_the_inbox() {
    let mut ids = Counter(0);
    let base = base(&mut ids);
    let (mut a, mut b) = (Device::new(&base, 2), Device::new(&base, 3));
    let (week, _) = first_project_sections(&a.data);
    let created = ops::create_task(
        &a.data,
        &mut ctx(&mut ids),
        NewTask {
            title: "late".into(),
            section: Some(week),
            ..NewTask::default()
        },
    )
    .unwrap();
    a.write(created.writes);
    let writes = ops::delete_sections(&b.data, &mut ctx(&mut ids), &[week]).unwrap();
    b.write(writes);
    let merged = merge(&base, &[&a, &b]);
    assert!(!merged.sections.contains_key(&week));
    let task = &merged.tasks[&created.id];
    assert_eq!(task.trashed_at, None);
    assert_eq!(task.home.section, week, "the register isn't rewritten");
    assert!(inbox_items(&merged).contains(&created.id));
    assert_reachable(&merged);
    // It behaves as an inbox row: a drop next to it lands in the inbox, and
    // it can be moved out like any other row.
    let mut c = Device::new(&base, 4);
    c.replica.apply_all(&a.made);
    c.replica.apply_all(&b.made);
    c.data = c.replica.materialize();
    let other = c
        .data
        .tasks
        .values()
        .find(|t| t.id != created.id && t.trashed_at.is_none())
        .unwrap()
        .id;
    let writes = iwilldo_domain::drop::drop(
        &c.data,
        &mut ctx(&mut ids),
        &[DropSource::Task(other)],
        DropTarget::Task(created.id),
        Edge::Bottom,
    );
    c.write(writes);
    assert_eq!(
        c.data.tasks[&other].home.section,
        inbox_section_id(c.data.id)
    );
    let ideas = query::project_sections(&c.data, first_project(&c.data))[1];
    let writes = ops::move_to_section(
        &c.data,
        &mut ctx(&mut ids),
        &[created.id],
        ideas,
        Position::Last,
    )
    .unwrap();
    c.write(writes);
    assert_eq!(c.data.tasks[&created.id].home.section, ideas);
    assert_reachable(&c.data);
}

#[test]
fn a_template_moved_into_a_concurrently_deleted_section_keeps_generating_into_the_inbox() {
    let mut ids = Counter(0);
    let base = base(&mut ids);
    let (mut a, mut b) = (Device::new(&base, 2), Device::new(&base, 3));
    let (week, _) = first_project_sections(&a.data);
    let template = *a.data.templates.keys().next().unwrap();
    let writes = iwilldo_domain::drop::drop(
        &a.data,
        &mut ctx(&mut ids),
        &[DropSource::Template(template)],
        DropTarget::Section(week),
        Edge::Bottom,
    );
    assert!(!writes.is_empty());
    a.write(writes);
    // B sees no template in Week, so the delete is allowed there.
    let writes = ops::delete_sections(&b.data, &mut ctx(&mut ids), &[week]).unwrap();
    b.write(writes);
    let merged = merge(&base, &[&a, &b]);
    assert_eq!(merged.templates[&template].home.section, week);
    assert!(inbox_items(&merged).contains(&template));
    assert_reachable(&merged);
    // It can be edited and deleted from the inbox, and it keeps generating:
    // the instances show in the inbox too.
    let mut c = Device::new(&base, 4);
    c.replica.apply_all(&a.made);
    c.replica.apply_all(&b.made);
    c.data = c.replica.materialize();
    c.generate(today().add_days(1));
    let instance = iwilldo_domain::ids::instance_id(c.data.id, template, today().add_days(1));
    assert!(c.data.tasks.contains_key(&instance));
    assert!(inbox_items(&c.data).contains(&instance));
    assert_reachable(&c.data);
    // The inbox section holds a template now, and still can't be deleted.
    assert!(
        ops::delete_sections(&c.data, &mut ctx(&mut ids), &[inbox_section_id(c.data.id)]).is_err()
    );
}

#[test]
fn a_section_moved_into_a_concurrently_deleted_project_shows_its_rows_in_the_inbox() {
    let mut ids = Counter(0);
    let base = base(&mut ids);
    let (mut a, mut b) = (Device::new(&base, 2), Device::new(&base, 3));
    let tree = query::tree(&a.data);
    let (home, work) = (tree[0].id, tree[1].id);
    let ideas = query::project_sections(&a.data, home)[2];
    let moved_task = section_tasks(&a.data, ideas)[0];
    let writes =
        ops::move_section(&a.data, &mut ctx(&mut ids), ideas, work, Position::Last).unwrap();
    a.write(writes);
    let writes = ops::delete_projects(&b.data, &mut ctx(&mut ids), &[work]).unwrap();
    b.write(writes);
    let merged = merge(&base, &[&a, &b]);
    assert!(
        merged.sections.contains_key(&ideas),
        "the section itself survived"
    );
    assert!(!merged.projects.contains_key(&work));
    assert!(inbox_items(&merged).contains(&moved_task));
    // The orphaned section is no operation's target any more.
    assert!(ops::rename_section(&merged, &mut ctx(&mut ids), ideas, "x").is_err());
    assert_reachable(&merged);
}

#[test]
fn a_task_restored_while_its_section_is_deleted_shows_in_the_inbox() {
    let mut ids = Counter(0);
    let base = base(&mut ids);
    let (mut a, mut b) = (Device::new(&base, 2), Device::new(&base, 3));
    let trashed = query::trash_list(&a.data)[0];
    let week = a.data.tasks[&trashed].home.section;
    let writes = ops::restore(&a.data, &mut ctx(&mut ids), &[trashed]).unwrap();
    a.write(writes);
    let writes = ops::delete_sections(&b.data, &mut ctx(&mut ids), &[week]).unwrap();
    b.write(writes);
    let merged = merge(&base, &[&a, &b]);
    assert_eq!(merged.tasks[&trashed].trashed_at, None);
    assert!(inbox_items(&merged).contains(&trashed));
    assert_reachable(&merged);
}

#[derive(Clone, Debug)]
enum Op {
    DeleteSection(prop::sample::Index),
    DeleteProject(prop::sample::Index),
    CreateTask(prop::sample::Index),
    MoveTask(prop::sample::Index, prop::sample::Index),
    DropTemplate(prop::sample::Index, prop::sample::Index),
    MoveSection(prop::sample::Index, prop::sample::Index),
    Trash(prop::sample::Index),
    Restore(prop::sample::Index),
    ToTemplate(prop::sample::Index),
    Generate,
}

fn op() -> impl Strategy<Value = Op> {
    use prop::sample::Index;
    prop_oneof![
        any::<Index>().prop_map(Op::DeleteSection),
        any::<Index>().prop_map(Op::DeleteProject),
        any::<Index>().prop_map(Op::CreateTask),
        (any::<Index>(), any::<Index>()).prop_map(|(a, b)| Op::MoveTask(a, b)),
        (any::<Index>(), any::<Index>()).prop_map(|(a, b)| Op::DropTemplate(a, b)),
        (any::<Index>(), any::<Index>()).prop_map(|(a, b)| Op::MoveSection(a, b)),
        any::<Index>().prop_map(Op::Trash),
        any::<Index>().prop_map(Op::Restore),
        any::<Index>().prop_map(Op::ToTemplate),
        Just(Op::Generate),
    ]
}

fn pick<T: Copy>(items: &[T], i: &prop::sample::Index) -> Option<T> {
    (!items.is_empty()).then(|| items[i.index(items.len())])
}

/// One op on a device's own view; refused ops write nothing.
fn run(d: &mut Device, ids: &mut Counter, op: &Op) {
    let data = &d.data;
    let sections: Vec<Id> = data
        .projects
        .keys()
        .flat_map(|p| query::project_sections(data, *p))
        .collect();
    let deletable: Vec<Id> = sections
        .iter()
        .copied()
        .filter(|s| *s != inbox_section_id(data.id))
        .collect();
    let projects: Vec<Id> = query::tree(data)
        .into_iter()
        .map(|n| n.id)
        .filter(|p| data.projects.contains_key(p))
        .collect();
    let live: Vec<Id> = data
        .tasks
        .values()
        .filter(|t| t.trashed_at.is_none())
        .map(|t| t.id)
        .collect();
    let trashed: Vec<Id> = query::trash_list(data);
    let templates: Vec<Id> = data.templates.keys().copied().collect();
    let writes: Option<Vec<Write>> =
        match op {
            Op::DeleteSection(s) => pick(&deletable, s)
                .and_then(|s| ops::delete_sections(data, &mut ctx(ids), &[s]).ok()),
            Op::DeleteProject(p) => pick(&projects, p)
                .and_then(|p| ops::delete_projects(data, &mut ctx(ids), &[p]).ok()),
            Op::CreateTask(s) => pick(&sections, s).and_then(|s| {
                ops::create_task(
                    data,
                    &mut ctx(ids),
                    NewTask {
                        title: "new".into(),
                        section: Some(s),
                        ..NewTask::default()
                    },
                )
                .ok()
                .map(|c| c.writes)
            }),
            Op::MoveTask(t, s) => match (pick(&live, t), pick(&sections, s)) {
                (Some(t), Some(s)) => {
                    ops::move_to_section(data, &mut ctx(ids), &[t], s, Position::Last).ok()
                }
                _ => None,
            },
            Op::DropTemplate(t, s) => match (pick(&templates, t), pick(&sections, s)) {
                (Some(t), Some(s)) => Some(iwilldo_domain::drop::drop(
                    data,
                    &mut ctx(ids),
                    &[DropSource::Template(t)],
                    DropTarget::Section(s),
                    Edge::Top,
                )),
                _ => None,
            },
            Op::MoveSection(s, p) => match (pick(&deletable, s), pick(&projects, p)) {
                (Some(s), Some(p)) => {
                    ops::move_section(data, &mut ctx(ids), s, p, Position::First).ok()
                }
                _ => None,
            },
            Op::Trash(t) => pick(&live, t).and_then(|t| ops::trash(data, &mut ctx(ids), &[t]).ok()),
            Op::Restore(t) => {
                pick(&trashed, t).and_then(|t| ops::restore(data, &mut ctx(ids), &[t]).ok())
            }
            Op::ToTemplate(t) => pick(&live, t).and_then(|t| {
                ops::convert_to_template(data, &mut ctx(ids), t, "FREQ=DAILY")
                    .ok()
                    .map(|c| c.writes)
            }),
            Op::Generate => {
                d.generate(today());
                None
            }
        };
    if let Some(writes) = writes {
        d.write(writes);
    }
}

proptest! {
    /// Random concurrent deletes and edits on two replicas never leave a
    /// live task outside every list or the trash, and never leave an
    /// unreachable template, in any order of arrival; generation on the
    /// merge keeps it so.
    #[test]
    fn concurrent_deletes_never_hide_a_live_row(
        a_ops in proptest::collection::vec(op(), 1..8),
        b_ops in proptest::collection::vec(op(), 1..8),
    ) {
        let mut ids = Counter(0);
        let base = base(&mut ids);
        let (mut a, mut b) = (Device::new(&base, 2), Device::new(&base, 3));
        for op in &a_ops {
            run(&mut a, &mut ids, op);
        }
        for op in &b_ops {
            run(&mut b, &mut ids, op);
        }
        assert_reachable(&a.data);
        assert_reachable(&b.data);
        let ab = merge(&base, &[&a, &b]);
        let ba = merge(&base, &[&b, &a]);
        prop_assert_eq!(&ab, &ba);
        assert_reachable(&ab);
        let mut c = Device::new(&base, 4);
        c.replica.apply_all(&a.made);
        c.replica.apply_all(&b.made);
        c.data = c.replica.materialize();
        c.generate(today().add_days(1));
        assert_reachable(&c.data);
    }
}
