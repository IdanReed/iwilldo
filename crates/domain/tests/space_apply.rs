//! `SpaceData::apply` / `value`: materialisation, the fork's new-row
//! defaults, tombstones, kind conflicts, and the batch properties (one batch
//! = one by one; applying twice is idempotent).

mod common;

use common::*;
use iwilldo_domain::fields::{
    ChecklistField, Field, FolderField, Kind, ProjectField, SectionField, TaskField, TemplateField,
};
use iwilldo_domain::model::{
    Assignee, ChecklistParent, Creator, DayPlacement, Home, Nature, TaskState,
};
use iwilldo_domain::{Id, SpaceData, Write};

fn w(name: &str, field: Field) -> Write {
    Write {
        id: id(name),
        field,
    }
}

fn t(name: &str, f: TaskField) -> Write {
    w(name, Field::Task(f))
}

fn home(section: &str, key: &str) -> Home {
    Home {
        section: id(section),
        key: key.to_owned(),
    }
}

#[test]
fn an_entity_materialises_once_created_at_and_required_registers_exist() {
    let mut space = space();
    space.apply(&[t("a", TaskField::Title("Write".into()))]);
    assert!(space.tasks.is_empty());
    assert!(space.knows(id("a")));
    assert_eq!(space.kind_of(id("a")), Some(Kind::Task));

    space.apply(&[t("a", TaskField::CreatedAt(5))]);
    assert!(space.tasks.is_empty(), "home is required");

    space.apply(&[t("a", TaskField::Home(home("s", "V")))]);
    let task = &space.tasks[&id("a")];
    assert!(space.incomplete.is_empty());
    assert_eq!(task.title, "Write");
    assert_eq!(task.home, home("s", "V"));
    // The fork's `createTask` defaults.
    assert_eq!(task.state, TaskState::Todo);
    assert_eq!(task.nature, Nature::Unknown);
    assert_eq!(task.assignee, Assignee::Unset);
    assert_eq!(task.toggled_at, 5, "lastToggledAt = createdAt");
    assert_eq!(task.description, "");
    assert_eq!(task.day, None);
    assert_eq!(task.stash, None);
    assert_eq!(task.template, None);
    assert_eq!(task.trashed_at, None);
    assert_eq!(task.created_by, Creator::default());
}

#[test]
fn new_row_defaults_of_every_kind() {
    let mut space = space();
    space.apply(&[
        w("f", Field::Folder(FolderField::CreatedAt(1))),
        w("p", Field::Project(ProjectField::CreatedAt(2))),
        w("s", Field::Section(SectionField::CreatedAt(3))),
        w("s", Field::Section(SectionField::Project(id("p")))),
        w("c", Field::Checklist(ChecklistField::CreatedAt(4))),
        w(
            "c",
            Field::Checklist(ChecklistField::Parent(ChecklistParent::Task(id("a")))),
        ),
        w("tpl", Field::Template(TemplateField::CreatedAt(5))),
        w("tpl", Field::Template(TemplateField::Home(home("s", "V")))),
        w(
            "tpl",
            Field::Template(TemplateField::Rule("FREQ=DAILY".into())),
        ),
        w(
            "tpl",
            Field::Template(TemplateField::Start(date("2026-03-01"))),
        ),
    ]);
    assert_eq!(space.folders[&id("f")].title, "New folder");
    assert_eq!(space.folders[&id("f")].parent, None);
    let p = &space.projects[&id("p")];
    assert_eq!(
        (p.title.as_str(), p.icon.as_str(), p.inbox, p.color.clone()),
        ("New project", "", false, None)
    );
    assert_eq!(space.sections[&id("s")].project, id("p"));
    let c = &space.checklist[&id("c")];
    assert_eq!((c.text.as_str(), c.done, c.checked_at), ("", false, None));
    let tpl = &space.templates[&id("tpl")];
    assert_eq!(tpl.title, "New template");
    assert_eq!(
        tpl.checkpoint,
        date("2026-03-01"),
        "lastGeneratedAt = start"
    );
    assert_eq!(tpl.nature, Nature::Unknown);
}

#[test]
fn a_template_needs_home_rule_and_start() {
    let mut space = space();
    space.apply(&[
        w("tpl", Field::Template(TemplateField::CreatedAt(5))),
        w("tpl", Field::Template(TemplateField::Home(home("s", "V")))),
        w(
            "tpl",
            Field::Template(TemplateField::Rule("FREQ=DAILY".into())),
        ),
    ]);
    assert!(space.templates.is_empty());
    space.apply(&[w(
        "tpl",
        Field::Template(TemplateField::Start(date("2026-03-01"))),
    )]);
    assert!(space.templates.contains_key(&id("tpl")));
}

#[test]
fn later_writes_to_a_register_win() {
    let mut space = space();
    space.apply(&[
        t("a", TaskField::CreatedAt(1)),
        t("a", TaskField::Home(home("s", "V"))),
        t("a", TaskField::Title("one".into())),
        t("a", TaskField::Title("two".into())),
    ]);
    assert_eq!(space.tasks[&id("a")].title, "two");
    space.apply(&[t("a", TaskField::Home(home("s2", "k")))]);
    assert_eq!(space.tasks[&id("a")].home, home("s2", "k"));
}

#[test]
fn tombstones_are_final() {
    let mut space = space();
    space.apply(&[
        t("a", TaskField::CreatedAt(1)),
        t("a", TaskField::Home(home("s", "V"))),
        t("a", TaskField::Deleted(true)),
        t("a", TaskField::Title("resurrected?".into())),
        t("a", TaskField::CreatedAt(2)),
        t("a", TaskField::Home(home("s", "V"))),
    ]);
    assert!(space.tasks.is_empty());
    assert!(space.incomplete.is_empty());
    assert!(space.tombstones.contains(&id("a")));
    assert!(space.knows(id("a")));
    assert_eq!(space.kind_of(id("a")), None);
    // A tombstone also lands for an id never seen (a delete that synced
    // before the creation), and the creation is then ignored.
    space.apply(&[t("b", TaskField::Deleted(true))]);
    space.apply(&[
        t("b", TaskField::CreatedAt(1)),
        t("b", TaskField::Home(home("s", "V"))),
    ]);
    assert!(!space.tasks.contains_key(&id("b")));
    assert_eq!(
        space.value(id("a"), Field::Task(TaskField::Deleted(true)).key()),
        Some(Field::Task(TaskField::Deleted(true)))
    );
    assert_eq!(
        space.value(id("a"), Field::Task(TaskField::Title(String::new())).key()),
        None
    );
}

#[test]
fn deleted_false_is_not_a_tombstone() {
    let mut space = space();
    space.apply(&[
        t("a", TaskField::CreatedAt(1)),
        t("a", TaskField::Home(home("s", "V"))),
        t("a", TaskField::Deleted(false)),
    ]);
    assert!(space.tasks.contains_key(&id("a")));
    assert_eq!(
        space.value(id("a"), Field::Task(TaskField::Deleted(true)).key()),
        Some(Field::Task(TaskField::Deleted(false)))
    );
}

#[test]
fn writes_of_another_kind_are_ignored() {
    let mut space = space();
    space.apply(&[
        t("a", TaskField::CreatedAt(1)),
        w(
            "a",
            Field::Project(ProjectField::Title("not a project".into())),
        ),
        t("a", TaskField::Home(home("s", "V"))),
        w("a", Field::Project(ProjectField::CreatedAt(1))),
        w("a", Field::Folder(FolderField::Deleted(true))),
    ]);
    assert!(space.tasks.contains_key(&id("a")));
    assert!(space.projects.is_empty());
    assert!(!space.tombstones.contains(&id("a")));
    // Incomplete entities have a kind too.
    space.apply(&[
        w("p", Field::Project(ProjectField::Title("P".into()))),
        t("p", TaskField::CreatedAt(1)),
        t("p", TaskField::Home(home("s", "V"))),
    ]);
    assert!(!space.tasks.contains_key(&id("p")));
    assert_eq!(space.kind_of(id("p")), Some(Kind::Project));
}

#[test]
fn value_reports_written_and_default_registers() {
    let mut space = space();
    space.apply(&[
        t("a", TaskField::CreatedAt(7)),
        t("a", TaskField::Home(home("s", "V"))),
        t(
            "a",
            TaskField::Day(Some(DayPlacement {
                date: date("2026-03-02"),
                key: "V".into(),
            })),
        ),
    ]);
    let key = |f: TaskField| Field::Task(f).key();
    assert_eq!(
        space.value(id("a"), key(TaskField::Title(String::new()))),
        Some(Field::Task(TaskField::Title(String::new())))
    );
    assert_eq!(
        space.value(id("a"), key(TaskField::ToggledAt(0))),
        Some(Field::Task(TaskField::ToggledAt(7)))
    );
    assert_eq!(
        space.value(id("a"), key(TaskField::Stash(None))),
        Some(Field::Task(TaskField::Stash(None)))
    );
    // Wrong kind or unknown id: nothing.
    assert_eq!(
        space.value(
            id("a"),
            Field::Project(ProjectField::Title(String::new())).key()
        ),
        None
    );
    assert_eq!(
        space.value(id("zz"), key(TaskField::Title(String::new()))),
        None
    );
    // Incomplete: only what was written.
    space.apply(&[t("b", TaskField::Title("half".into()))]);
    assert_eq!(
        space.value(id("b"), key(TaskField::Title(String::new()))),
        Some(Field::Task(TaskField::Title("half".into())))
    );
    assert_eq!(
        space.value(id("b"), key(TaskField::Nature(Nature::Red))),
        None
    );
}

/// Every register of every materialised entity, read back through `value`
/// and re-applied to an empty space, rebuilds the same entities.
#[test]
fn value_round_trips_every_register() {
    let space = random_space(&mut Rng(7), 200);
    let mut writes = Vec::new();
    for (&id, task) in &space.tasks {
        for name in TASK_FIELDS {
            let key = iwilldo_domain::FieldKey {
                kind: Kind::Task,
                name,
            };
            writes.push(Write {
                id,
                field: space.value(id, key).expect("every register has a value"),
            });
        }
        let _ = task;
    }
    let mut rebuilt = SpaceData::new(space.id);
    rebuilt.apply(&writes);
    assert_eq!(rebuilt.tasks, space.tasks);
}

const TASK_FIELDS: [&str; 14] = [
    "title",
    "description",
    "state",
    "nature",
    "home",
    "day",
    "stash",
    "assignee",
    "toggled_at",
    "template",
    "created_at",
    "created_by",
    "trashed_at",
    "deleted",
];

// ───────────────────────────── properties ─────────────────────────────

/// A random write over a few ids of mixed kinds (kind conflicts, partial
/// creations, tombstones and repeated registers all happen).
fn random_write(rng: &mut Rng) -> Write {
    let ids = ["a", "b", "c", "d", "e", "f"];
    let target = *rng.pick(&ids).unwrap();
    let field = match rng.below(14) {
        0 => Field::Task(TaskField::CreatedAt(rng.below(5) as i64)),
        1 => Field::Task(TaskField::Home(home("s", &rng.key()))),
        2 => Field::Task(TaskField::Title(format!("t{}", rng.below(3)))),
        3 => Field::Task(TaskField::State(if rng.chance(50) {
            TaskState::Done
        } else {
            TaskState::Todo
        })),
        4 => Field::Task(TaskField::Day(rng.chance(70).then(|| DayPlacement {
            date: date("2026-03-01").add_days(rng.below(3) as i32),
            key: rng.key(),
        }))),
        5 => Field::Task(TaskField::Stash(rng.chance(50).then(|| rng.key()))),
        6 => Field::Task(TaskField::TrashedAt(rng.chance(50).then_some(9))),
        7 => Field::Task(TaskField::Deleted(rng.chance(30))),
        8 => Field::Project(ProjectField::CreatedAt(1)),
        9 => Field::Project(ProjectField::Title(format!("p{}", rng.below(3)))),
        10 => Field::Section(SectionField::CreatedAt(1)),
        11 => Field::Section(SectionField::Project(id("a"))),
        12 => Field::Checklist(ChecklistField::Parent(ChecklistParent::Task(id("a")))),
        _ => Field::Checklist(ChecklistField::CreatedAt(2)),
    };
    Write {
        id: id(target),
        field,
    }
}

#[test]
fn prop_one_batch_equals_one_by_one() {
    let mut rng = Rng(11);
    for _ in 0..3_000 {
        let writes: Vec<Write> = (0..rng.below(30)).map(|_| random_write(&mut rng)).collect();
        let mut batch = space();
        batch.apply(&writes);
        let mut one_by_one = space();
        for write in &writes {
            one_by_one.apply(std::slice::from_ref(write));
        }
        assert_eq!(batch, one_by_one, "{writes:?}");
        // Split anywhere: the same.
        let cut = rng.below(writes.len() + 1);
        let mut split = space();
        split.apply(&writes[..cut]);
        split.apply(&writes[cut..]);
        assert_eq!(batch, split, "{writes:?} cut at {cut}");
    }
}

#[test]
fn prop_applying_twice_is_idempotent() {
    let mut rng = Rng(12);
    for _ in 0..3_000 {
        let writes: Vec<Write> = (0..rng.below(30)).map(|_| random_write(&mut rng)).collect();
        let mut once = space();
        once.apply(&writes);
        let mut twice = once.clone();
        twice.apply(&writes);
        assert_eq!(once, twice, "{writes:?}");
        // And each single write twice in a row.
        let mut doubled = space();
        for write in &writes {
            doubled.apply(&[write.clone(), write.clone()]);
        }
        assert_eq!(once, doubled, "{writes:?}");
    }
}

/// A space with `n` random tasks built through registers.
pub fn random_space(rng: &mut Rng, n: usize) -> SpaceData {
    let mut space = space();
    let mut writes = Vec::new();
    for i in 0..n {
        let task = id(&format!("t{i}"));
        let mut push = |f: TaskField| {
            writes.push(Write {
                id: task,
                field: Field::Task(f),
            })
        };
        push(TaskField::CreatedAt(rng.below(100) as i64));
        push(TaskField::Home(home(
            ["s1", "s2"][rng.below(2)],
            &rng.key(),
        )));
        if rng.chance(50) {
            push(TaskField::Title(format!("task {i}")));
        }
        if rng.chance(30) {
            push(TaskField::State(TaskState::Done));
            push(TaskField::ToggledAt(rng.below(100) as i64));
        }
        if rng.chance(40) {
            push(TaskField::Day(Some(DayPlacement {
                date: date("2026-03-01").add_days(rng.below(5) as i32),
                key: rng.key(),
            })));
        }
        if rng.chance(30) {
            push(TaskField::Stash(Some(rng.key())));
        }
        if rng.chance(20) {
            push(TaskField::Assignee(Assignee::User(id("ada"))));
        }
        if rng.chance(10) {
            push(TaskField::TrashedAt(Some(42)));
        }
    }
    space.apply(&writes);
    space
}

#[test]
fn applied_leaves_the_original_alone() {
    let base = space();
    let next = base.applied(&[
        t("a", TaskField::CreatedAt(1)),
        t("a", TaskField::Home(home("s", "V"))),
    ]);
    assert!(base.tasks.is_empty());
    assert_eq!(next.tasks.len(), 1);
    let _: Id = next.tasks[&id("a")].id;
}
