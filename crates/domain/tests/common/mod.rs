//! Shared helpers for the domain tests: readable ids, a deterministic id
//! source and clock, row builders, and a small deterministic RNG for the
//! property tests (the crate has no proptest dependency).
#![allow(dead_code)]

use iwilldo_domain::ids::{IdSource, inbox_project_id, inbox_section_id};
use iwilldo_domain::model::{
    Assignee, ChecklistItem, ChecklistParent, Creator, DayPlacement, Folder, Home, Nature, Project,
    Section, Task, TaskState, Template,
};
use iwilldo_domain::ops::Ctx;
use iwilldo_domain::{Id, LocalDate, SpaceData, Write};
use uuid::Uuid;

/// An id spelling `name` (≤ 16 bytes): byte order = the name's string
/// order, so the fork tests' string ids keep their order (ties, cycle
/// breaks at the smallest id).
pub fn id(name: &str) -> Id {
    assert!(name.len() <= 16, "{name:?} is too long for an id");
    let mut bytes = [0u8; 16];
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    Id(Uuid::from_bytes(bytes))
}

/// The name an [`id`] spells (or the uuid for other ids).
pub fn name(id: Id) -> String {
    let bytes = id.0.as_bytes();
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(16);
    match std::str::from_utf8(&bytes[..len]) {
        Ok(s) if !s.is_empty() && bytes[len..].iter().all(|&b| b == 0) => s.to_owned(),
        _ => id.to_string(),
    }
}

pub fn names(ids: &[Id]) -> Vec<String> {
    ids.iter().map(|&i| name(i)).collect()
}

pub fn ids(names: &[&str]) -> Vec<Id> {
    names.iter().map(|n| id(n)).collect()
}

pub fn date(s: &str) -> LocalDate {
    s.parse().expect("YYYY-MM-DD")
}

pub const SPACE: &str = "space";

/// New ids `~0001`, `~0002`, … (they sort after every named id).
#[derive(Default)]
pub struct Seq(pub u32);

impl IdSource for Seq {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        id(&format!("~{:04}", self.0))
    }
}

/// The caller and moment of an operation, plus its id source.
pub struct Env {
    pub seq: Seq,
    pub now_ms: i64,
    pub today: LocalDate,
    pub actor: Creator,
}

impl Default for Env {
    fn default() -> Env {
        Env {
            seq: Seq::default(),
            now_ms: 1_800_000_000_000,
            today: date("2026-12-20"),
            actor: Creator::default(),
        }
    }
}

impl Env {
    pub fn ctx(&mut self) -> Ctx<'_> {
        Ctx {
            now_ms: self.now_ms,
            today: self.today,
            actor: self.actor,
            ids: &mut self.seq,
        }
    }
}

pub fn space() -> SpaceData {
    SpaceData::new(id(SPACE))
}

pub fn apply(space: &mut SpaceData, writes: &[Write]) {
    space.apply(writes);
}

// ───────────────────────────── row builders ─────────────────────────────

pub fn project(name: &str, key: &str) -> Project {
    Project {
        id: id(name),
        title: name.to_owned(),
        icon: String::new(),
        color: None,
        inbox: false,
        parent: None,
        default_assignee: None,
        key: key.to_owned(),
        created_at: 0,
        created_by: Creator::default(),
    }
}

pub fn folder(name: &str, parent: Option<&str>, key: &str) -> Folder {
    Folder {
        id: id(name),
        title: name.to_owned(),
        parent: parent.map(id),
        key: key.to_owned(),
        created_at: 0,
    }
}

pub fn section(name: &str, project: &str, key: &str) -> Section {
    Section {
        id: id(name),
        project: id(project),
        title: name.to_owned(),
        key: key.to_owned(),
        created_at: 0,
        created_by: Creator::default(),
    }
}

pub fn task(name: &str, section: &str, key: &str) -> Task {
    Task {
        id: id(name),
        title: name.to_owned(),
        description: String::new(),
        state: TaskState::Todo,
        nature: Nature::Unknown,
        home: Home {
            section: id(section),
            key: key.to_owned(),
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

pub fn done(mut task: Task, toggled_at: i64) -> Task {
    task.state = TaskState::Done;
    task.toggled_at = toggled_at;
    task
}

pub fn on_day(mut task: Task, day: &str, key: &str) -> Task {
    task.day = Some(DayPlacement {
        date: date(day),
        key: key.to_owned(),
    });
    task
}

pub fn stashed(mut task: Task, key: &str) -> Task {
    task.stash = Some(key.to_owned());
    task
}

pub fn template(name: &str, section: &str, key: &str) -> Template {
    Template {
        id: id(name),
        title: name.to_owned(),
        description: String::new(),
        rule: "FREQ=DAILY;INTERVAL=1".to_owned(),
        start: date("2026-03-01"),
        home: Home {
            section: id(section),
            key: key.to_owned(),
        },
        nature: Nature::Unknown,
        assignee: Assignee::Unset,
        checkpoint: date("2026-03-01"),
        created_at: 0,
        created_by: Creator::default(),
    }
}

pub fn checklist_item(name: &str, parent: ChecklistParent, key: &str) -> ChecklistItem {
    ChecklistItem {
        id: id(name),
        parent,
        text: name.to_owned(),
        done: false,
        checked_at: None,
        key: key.to_owned(),
        created_at: 0,
        created_by: Creator::default(),
    }
}

/// Inserts rows into a space directly (no registers involved).
pub trait Rows {
    fn with_project(self, p: Project) -> Self;
    fn with_folder(self, f: Folder) -> Self;
    fn with_section(self, s: Section) -> Self;
    fn with_task(self, t: Task) -> Self;
    fn with_template(self, t: Template) -> Self;
    fn with_item(self, c: ChecklistItem) -> Self;
    fn with_inbox(self) -> Self;
}

impl Rows for SpaceData {
    fn with_project(mut self, p: Project) -> Self {
        self.projects.insert(p.id, p);
        self
    }
    fn with_folder(mut self, f: Folder) -> Self {
        self.folders.insert(f.id, f);
        self
    }
    fn with_section(mut self, s: Section) -> Self {
        self.sections.insert(s.id, s);
        self
    }
    fn with_task(mut self, t: Task) -> Self {
        self.tasks.insert(t.id, t);
        self
    }
    fn with_template(mut self, t: Template) -> Self {
        self.templates.insert(t.id, t);
        self
    }
    fn with_item(mut self, c: ChecklistItem) -> Self {
        self.checklist.insert(c.id, c);
        self
    }
    /// The deterministic inbox project and section, as `ensure_inbox` makes.
    fn with_inbox(self) -> Self {
        let writes = iwilldo_domain::ops::ensure_inbox(&self, 0);
        self.applied(&writes)
    }
}

pub fn inbox_project(space: &SpaceData) -> Id {
    inbox_project_id(space.id)
}

pub fn inbox_section(space: &SpaceData) -> Id {
    inbox_section_id(space.id)
}

// ───────────────────────────── list readers ─────────────────────────────

/// A section's todo part (tasks and templates) by name.
pub fn section_order(space: &SpaceData, section: &str) -> Vec<String> {
    let view = iwilldo_domain::query::section_items(space, id(section));
    view.todo.iter().map(|item| name(item.id())).collect()
}

pub fn day_order(space: &SpaceData, day: &str) -> Vec<String> {
    names(&iwilldo_domain::query::day_list(space, date(day)).todo)
}

pub fn stash_order(space: &SpaceData) -> Vec<String> {
    names(&iwilldo_domain::query::stash_list(space).todo)
}

// ───────────────────────────── random data ─────────────────────────────

/// SplitMix64.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len())])
    }

    /// A short order key over a small alphabet (ties and fork keys happen).
    pub fn key(&mut self) -> String {
        let alphabet = b"01Vaz";
        let len = 1 + self.below(3);
        (0..len)
            .map(|_| alphabet[self.below(alphabet.len())] as char)
            .collect()
    }
}
