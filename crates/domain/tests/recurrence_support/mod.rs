//! Test fixtures shared by the recurrence, search and capture tests: spaces
//! built directly from the public entity structs (not through
//! `SpaceData::apply`), and the fork's time-zone arithmetic for porting its
//! instant-based tests.
#![allow(dead_code)]

use iwilldo_domain::fields::{ChecklistField, Field, TaskField, TemplateField};
use iwilldo_domain::recurrence::GenerationRun;
use iwilldo_domain::{
    Assignee, ChecklistItem, ChecklistParent, Creator, DAY_MS, Home, Id, LocalDate, Nature,
    Project, Section, SpaceData, Task, TaskState, Template, UserId,
};

/// The fork tests' space id.
pub const SPACE: &str = "a0000000-0000-4000-8000-000000000001";

/// A stable id for a test name (the fork's tests use readable ids).
pub fn id(name: &str) -> Id {
    Id::v5(Id::NIL, "test", name)
}

pub fn d(s: &str) -> LocalDate {
    s.parse().unwrap()
}

pub fn ms(iso: &str) -> i64 {
    // `YYYY-MM-DDTHH:MM:SSZ`
    let date = d(&iso[..10]);
    let h: i64 = iso[11..13].parse().unwrap();
    let m: i64 = iso[14..16].parse().unwrap();
    let s: i64 = iso[17..19].parse().unwrap();
    date.utc_midnight_ms() + ((h * 60 + m) * 60 + s) * 1000
}

/// The local date of a UTC instant on a device whose
/// `Date.prototype.getTimezoneOffset()` is `offset_minutes` (positive west of
/// UTC), as the fork's tests mock it.
pub fn local_date(iso: &str, offset_minutes: i64) -> LocalDate {
    LocalDate::from_utc_ms(ms(iso) - offset_minutes * 60_000).unwrap()
}

pub fn space() -> SpaceData {
    SpaceData::new(SPACE.parse().unwrap())
}

pub fn project(name: &str) -> Project {
    Project {
        id: id(name),
        title: name.into(),
        icon: String::new(),
        color: None,
        inbox: false,
        parent: None,
        default_assignee: None,
        key: "a0".into(),
        created_at: 0,
        created_by: Creator::default(),
    }
}

pub fn section(name: &str, project: Id) -> Section {
    Section {
        id: id(name),
        project,
        title: name.into(),
        key: "a0".into(),
        created_at: 0,
        created_by: Creator::default(),
    }
}

pub fn task(name: &str, section: Id) -> Task {
    Task {
        id: id(name),
        title: name.into(),
        description: String::new(),
        state: TaskState::Todo,
        nature: Nature::Unknown,
        home: Home {
            section,
            key: "a0".into(),
        },
        day: None,
        stash: None,
        assignee: Assignee::Unset,
        toggled_at: 0,
        template: None,
        created_at: 0,
        created_by: Creator::default(),
        trashed_at: None,
    }
}

/// A template started and checkpointed on `start`.
pub fn template(name: &str, section: Id, rule: &str, start: LocalDate) -> Template {
    Template {
        id: id(name),
        title: name.into(),
        description: String::new(),
        rule: rule.into(),
        start,
        home: Home {
            section,
            key: "a0".into(),
        },
        nature: Nature::Unknown,
        assignee: Assignee::Unset,
        checkpoint: start,
        created_at: start.utc_midnight_ms(),
        created_by: Creator::default(),
    }
}

pub fn checklist_item(name: &str, parent: ChecklistParent, key: &str) -> ChecklistItem {
    ChecklistItem {
        id: id(name),
        parent,
        text: name.into(),
        done: false,
        checked_at: None,
        key: key.into(),
        created_at: 0,
        created_by: Creator::default(),
    }
}

pub fn user(name: &str) -> UserId {
    id(&format!("user/{name}"))
}

/// A space with one project ("project", default assignee `owner`) and its
/// section ("section").
pub fn space_with_section(owner: Option<UserId>) -> (SpaceData, Id) {
    let mut space = space();
    let mut p = project("project");
    p.default_assignee = owner;
    let s = section("section", p.id);
    let section = s.id;
    space.projects.insert(p.id, p);
    space.sections.insert(s.id, s);
    (space, section)
}

pub fn insert_template(space: &mut SpaceData, template: Template) -> Id {
    let id = template.id;
    space.templates.insert(id, template);
    id
}

pub fn insert_task(space: &mut SpaceData, task: Task) -> Id {
    let id = task.id;
    space.tasks.insert(id, task);
    id
}

/// Materialises a generation run's writes field by field, independently of
/// `SpaceData::apply` (`recurrence_generation.rs` checks the two agree), and
/// asserts generation only creates tasks and checklist items. Checkpoints
/// update their templates.
pub fn apply_run(space: &mut SpaceData, run: &GenerationRun) {
    for generated in &run.instances {
        let mut task = task("", Id::NIL);
        task.id = generated.id;
        let mut items: Vec<ChecklistItem> = Vec::new();
        for write in &generated.writes {
            match &write.field {
                Field::Task(field) => {
                    assert_eq!(write.id, generated.id);
                    match field.clone() {
                        TaskField::Title(v) => task.title = v,
                        TaskField::Description(v) => task.description = v,
                        TaskField::State(v) => task.state = v,
                        TaskField::Nature(v) => task.nature = v,
                        TaskField::Home(v) => task.home = v,
                        TaskField::Day(v) => task.day = v,
                        TaskField::Stash(v) => task.stash = v,
                        TaskField::Assignee(v) => task.assignee = v,
                        TaskField::ToggledAt(v) => task.toggled_at = v,
                        TaskField::Template(v) => task.template = v,
                        TaskField::CreatedAt(v) => task.created_at = v,
                        TaskField::CreatedBy(v) => task.created_by = v,
                        TaskField::TrashedAt(v) => task.trashed_at = v,
                        TaskField::Deleted(_) => panic!("generation never deletes"),
                    }
                }
                Field::Checklist(field) => {
                    let index = match items.iter().position(|i| i.id == write.id) {
                        Some(index) => index,
                        None => {
                            let mut item = checklist_item("", ChecklistParent::Task(Id::NIL), "");
                            item.id = write.id;
                            items.push(item);
                            items.len() - 1
                        }
                    };
                    let item = &mut items[index];
                    match field.clone() {
                        ChecklistField::Parent(v) => item.parent = v,
                        ChecklistField::Text(v) => item.text = v,
                        ChecklistField::Done(v) => item.done = v,
                        ChecklistField::CheckedAt(v) => item.checked_at = v,
                        ChecklistField::Key(v) => item.key = v,
                        ChecklistField::CreatedAt(v) => item.created_at = v,
                        ChecklistField::CreatedBy(v) => item.created_by = v,
                        ChecklistField::Deleted(_) => panic!("generation never deletes"),
                    }
                }
                other => panic!("unexpected generated write {other:?}"),
            }
        }
        assert_eq!(task.created_at.rem_euclid(DAY_MS), 0);
        space.tasks.insert(task.id, task);
        for item in items {
            space.checklist.insert(item.id, item);
        }
    }
    for write in &run.checkpoints {
        let Field::Template(TemplateField::Checkpoint(date)) = write.field else {
            panic!("unexpected checkpoint write {write:?}");
        };
        space.templates.get_mut(&write.id).unwrap().checkpoint = date;
    }
}
