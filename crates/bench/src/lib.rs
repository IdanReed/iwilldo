//! The large dataset of `docs/perf.md`: what a household holds after two
//! years. Deterministic from its seed (SplitMix64, no clock, no OS
//! randomness), so every run and every machine measures the same rows.
//!
//! - A personal space with 5,000 tasks: done and trashed ones of two years
//!   of day lists, this fortnight's plan, a backlog, a stash, checklists,
//!   nested folders and projects, recurring templates and their instances,
//!   and tombstones of purged tasks.
//! - A shared space of two members with 1,000 more, assigned to either,
//!   both or nobody.
//!
//! It is written as registers (what a device or the server stores), each
//! stamped when the edit would have happened.

pub mod harness;

use std::collections::{BTreeMap, BTreeSet};

use iwilldo_domain::ids::{inbox_section_id, instance_id};
use iwilldo_domain::order_key::spread_keys;
use iwilldo_domain::recurrence::{instance_day_key, instance_home_key, occurrences};
use iwilldo_domain::{
    Assignee, ChecklistField, ChecklistParent, Creator, DAY_MS, DayPlacement, Field, FolderField,
    Home, Id, LocalDate, Member, MemberProfile, Nature, ProjectField, Role, SectionField,
    SpaceData, SpaceId, SpaceInfo, TaskField, TaskState, Template, TemplateField, TemplateLink,
    UserId, Write, ops,
};
use iwilldo_sync::{Change, Hlc};

/// Tasks of the personal space (trashed ones included, tombstones not).
pub const TASKS: usize = 5_000;
/// Tasks of the shared space.
pub const SHARED_TASKS: usize = 1_000;
/// Days of day lists before today.
pub const DAYS: i32 = 730;
/// The seed the numbers in `docs/perf.md` were measured with.
pub const SEED: u64 = 0x1D0;

/// SplitMix64.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    pub fn percent(&mut self, p: usize) -> bool {
        self.below(100) < p
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

/// One space: its server-owned part and every register.
#[derive(Clone, Debug)]
pub struct Space {
    pub info: SpaceInfo,
    pub changes: Vec<Change>,
}

/// Both spaces, their members, and the day they are "today".
#[derive(Clone, Debug)]
pub struct Dataset {
    pub today: LocalDate,
    pub personal: Space,
    pub shared: Space,
    pub profiles: Vec<MemberProfile>,
}

/// Who and where: the ids the harness in use knows its user and spaces by.
#[derive(Clone, Debug)]
pub struct Names {
    pub personal: SpaceId,
    pub shared: SpaceId,
    pub me: MemberProfile,
    pub partner: MemberProfile,
}

const VERBS: &[&str] = &[
    "Call", "Buy", "Fix", "Plan", "Write", "Review", "Clean", "Order", "Send", "Book", "Check",
    "Return", "Update", "Prepare", "Sort", "Replace", "Measure", "Paint", "Read", "Cancel",
];
const NOUNS: &[&str] = &[
    "plumber",
    "groceries",
    "invoice",
    "kitchen",
    "report",
    "bicycle",
    "garden",
    "passport",
    "dentist",
    "curtains",
    "budget",
    "server",
    "backup",
    "slides",
    "library",
    "insurance",
    "printer",
    "balcony",
    "recipe",
    "present",
    "tickets",
    "contract",
    "battery",
    "shelf",
    "newsletter",
    "tyres",
    "carpet",
    "lamp",
    "photos",
    "sourdough",
    "roof",
    "heating",
    "cable",
    "archive",
    "letter",
    "meeting",
    "tax",
    "vacuum",
    "mattress",
    "window",
];
const TAILS: &[&str] = &[
    "for the weekend",
    "before Friday",
    "with Noa",
    "at the office",
    "in the attic",
    "from last month",
    "for mum",
    "again",
    "next to the station",
    "and the receipt",
    "for the new flat",
    "online",
    "in town",
    "for school",
    "**today**",
    "with the neighbours",
];
const NOTES: &[&str] = &[
    "the",
    "number",
    "is",
    "on",
    "fridge",
    "ask",
    "about",
    "price",
    "first",
    "they",
    "open",
    "at",
    "nine",
    "and",
    "close",
    "early",
    "bring",
    "old",
    "one",
    "see",
    "*notes*",
    "from",
    "spring",
    "colour",
    "size",
    "two",
    "metres",
    "maybe",
    "cheaper",
    "elsewhere",
    "warranty",
    "until",
    "march",
    "delivery",
    "takes",
    "week",
    "code",
    "`A-113`",
    "confirm",
    "by",
    "phone",
];
const PLACES: &[&str] = &[
    "Home", "Work", "Garden", "Car", "Health", "Travel", "Money", "Reading", "Music", "Kitchen",
    "Family", "Studio", "Workshop", "Server", "Language", "Running", "Photos", "Moving",
];
const ICONS: &[&str] = &["🏠", "💼", "🌱", "🚗", "🩺", "✈️", "💶", "📚", "🎵", ""];
const COLORS: &[&str] = &["red", "orange", "yellow", "green", "teal", "blue", "purple"];
const LISTS: &[&str] = &["Next", "Week", "Month", "Later", "Ideas", "Waiting"];
const RULES: &[&str] = &[
    "FREQ=DAILY;INTERVAL=1",
    "FREQ=WEEKLY;BYDAY=MO",
    "FREQ=WEEKLY;BYDAY=TU,TH",
    "FREQ=WEEKLY;INTERVAL=2;BYDAY=SA",
    "FREQ=MONTHLY;BYMONTHDAY=1",
    "FREQ=WEEKLY;BYDAY=SU",
    "FREQ=MONTHLY;BYMONTHDAY=15",
    "FREQ=WEEKLY;BYDAY=FR",
    "FREQ=YEARLY;INTERVAL=1",
];

/// How a space is filled.
struct Shape {
    tasks: usize,
    folders: usize,
    projects: usize,
    templates: usize,
    purged: usize,
}

struct Builder {
    rng: Rng,
    today: LocalDate,
    space: SpaceId,
    members: Vec<UserId>,
    writes: Vec<(i64, Write)>,
    serial: u64,
}

/// A task before its lists give it keys.
struct Draft {
    id: Id,
    created: i64,
    section: Id,
    day: Option<LocalDate>,
    done_at: Option<i64>,
    stashed: bool,
    trashed_at: Option<i64>,
    link: Option<TemplateLink>,
    keys: Option<(String, String)>,
}

impl Builder {
    fn id(&mut self, at: i64) -> Id {
        self.serial += 1;
        let mut unique = [0u8; 10];
        unique[..2].copy_from_slice(&(self.rng.next_u64() as u16).to_be_bytes());
        unique[2..].copy_from_slice(&self.serial.to_be_bytes());
        Id::v7(at.max(0) as u64, unique)
    }

    fn put(&mut self, at: i64, id: Id, field: Field) {
        self.writes.push((at, Write { id, field }));
    }

    fn creator(&mut self) -> Creator {
        Creator {
            user: Some(*self.rng.pick(&self.members.clone())),
            agent: None,
        }
    }

    fn title(&mut self) -> String {
        let mut title = format!("{} the {}", self.rng.pick(VERBS), self.rng.pick(NOUNS));
        if self.rng.percent(60) {
            title.push(' ');
            title.push_str(self.rng.pick(TAILS));
        }
        title
    }

    fn note(&mut self) -> String {
        let words = 8 + self.rng.below(50);
        let mut note = String::new();
        for i in 0..words {
            if i > 0 {
                note.push_str(if i % 14 == 0 { "\n- " } else { " " });
            }
            note.push_str(self.rng.pick(NOTES));
        }
        note
    }

    fn noon(&self, date: LocalDate) -> i64 {
        date.utc_midnight_ms() + DAY_MS / 2
    }

    /// The inbox, the folders and projects; every section a task can be in.
    fn tree(&mut self, shape: &Shape, start: i64) -> Vec<Id> {
        for write in ops::ensure_inbox(&SpaceData::new(self.space), start) {
            self.writes.push((start, write));
        }
        let keys = spread_keys(shape.folders + shape.projects);
        let mut folders: Vec<Id> = Vec::new();
        for key in keys.iter().take(shape.folders) {
            let id = self.id(start);
            // Two in three are inside another folder.
            let parent = (!folders.is_empty() && self.rng.percent(66))
                .then(|| *self.rng.pick(&folders.clone()));
            let title = format!("{} {}", self.rng.pick(PLACES), folders.len() + 1);
            for field in [
                FolderField::CreatedAt(start),
                FolderField::Title(title),
                FolderField::Parent(parent),
                FolderField::Key(key.clone()),
            ] {
                self.put(start, id, Field::Folder(field));
            }
            folders.push(id);
        }
        let mut sections = Vec::new();
        for (n, key) in keys.iter().skip(shape.folders).enumerate() {
            let id = self.id(start);
            let parent = (!folders.is_empty() && self.rng.percent(80))
                .then(|| *self.rng.pick(&folders.clone()));
            let by = self.creator();
            let shared = self.members.len() > 1 && self.rng.percent(30);
            let mut fields = vec![
                ProjectField::CreatedAt(start),
                ProjectField::CreatedBy(by),
                ProjectField::Title(format!("{} {}", self.rng.pick(PLACES), n + 1)),
                ProjectField::Icon((*self.rng.pick(ICONS)).to_owned()),
                ProjectField::Color(Some((*self.rng.pick(COLORS)).to_owned())),
                ProjectField::Parent(parent),
                ProjectField::Key(key.clone()),
            ];
            if shared {
                fields.push(ProjectField::DefaultAssignee(by.user));
            }
            for field in fields {
                self.put(start, id, Field::Project(field));
            }
            let lists = 1 + self.rng.below(5);
            for (list, key) in LISTS.iter().zip(spread_keys(lists)) {
                let section = self.id(start);
                for field in [
                    SectionField::CreatedAt(start),
                    SectionField::CreatedBy(by),
                    SectionField::Project(id),
                    SectionField::Title((*list).to_owned()),
                    SectionField::Key(key),
                ] {
                    self.put(start, section, Field::Section(field));
                }
                sections.push(section);
            }
        }
        sections
    }

    /// Templates that ran until yesterday, and every instance they made.
    fn templates(&mut self, n: usize, sections: &[Id]) -> Vec<Draft> {
        let mut instances = Vec::new();
        let yesterday = self.today.add_days(-1);
        for (i, key) in spread_keys(n).into_iter().enumerate() {
            // Daily ones are recent, so they don't make up the whole dataset.
            let rule = RULES[i % RULES.len()];
            let age = if rule.contains("DAILY") { 90 } else { DAYS };
            let start = self.today.add_days(-age);
            let at = self.noon(start);
            let id = self.id(at);
            let home = Home {
                section: *self.rng.pick(sections),
                key,
            };
            let template = Template {
                id,
                title: self.title(),
                description: String::new(),
                rule: rule.to_owned(),
                start,
                home: home.clone(),
                nature: Nature::Unknown,
                assignee: Assignee::Unset,
                checkpoint: yesterday,
                created_at: at,
                created_by: Creator::default(),
            };
            let by = self.creator();
            for field in [
                TemplateField::CreatedAt(at),
                TemplateField::CreatedBy(by),
                TemplateField::Title(template.title.clone()),
                TemplateField::Rule(template.rule.clone()),
                TemplateField::Start(start),
                TemplateField::Home(home.clone()),
            ] {
                self.put(at, id, Field::Template(field));
            }
            let checked = self.noon(yesterday);
            self.put(
                checked,
                id,
                Field::Template(TemplateField::Checkpoint(yesterday)),
            );
            for date in occurrences(&template, start, yesterday).expect("a valid rule") {
                let created = date.utc_midnight_ms();
                instances.push(Draft {
                    id: instance_id(self.space, id, date),
                    created,
                    section: home.section,
                    day: Some(date),
                    done_at: self.rng.percent(97).then(|| self.noon(date)),
                    stashed: false,
                    trashed_at: None,
                    link: Some(TemplateLink { template: id, date }),
                    keys: Some((
                        instance_home_key(&home.key, id, date),
                        instance_day_key(&home.key, id),
                    )),
                });
            }
        }
        instances
    }

    fn draft(&mut self, sections: &[Id]) -> Draft {
        let inbox = inbox_section_id(self.space);
        // One in eight in the Inbox, the rest unevenly over the sections.
        let section = if self.rng.percent(12) {
            inbox
        } else {
            let most = 1 + self.rng.below(sections.len());
            sections[self.rng.below(most)]
        };
        let age = self.rng.below(DAYS as usize) as i32;
        let created = self.noon(self.today.add_days(-age)) - self.rng.below(DAY_MS as usize) as i64;
        let mut draft = Draft {
            id: self.id(created),
            created,
            section,
            day: None,
            done_at: None,
            stashed: false,
            trashed_at: None,
            link: None,
            keys: None,
        };
        let past = self
            .today
            .add_days(-(self.rng.below(age as usize + 1) as i32));
        match self.rng.below(100) {
            // Done, nearly always on a day.
            0..=71 => {
                draft.day = self.rng.percent(92).then_some(past);
                draft.done_at = Some(self.noon(past).max(created) + 60_000);
            }
            // Trashed within the month the trash keeps.
            72..=77 => {
                let days = self.rng.below(29) as i64;
                draft.trashed_at = Some(self.noon(self.today) - days * DAY_MS);
                draft.created = draft.created.min(draft.trashed_at.unwrap_or(created));
            }
            // This fortnight and the next weeks.
            78..=83 => draft.day = Some(self.today.add_days(self.rng.below(21) as i32)),
            // Overdue.
            84 => draft.day = Some(self.today.add_days(-1 - self.rng.below(20) as i32)),
            85 => draft.stashed = true,
            // The backlog.
            _ => {}
        }
        draft
    }

    fn assignee(&mut self) -> Assignee {
        if self.members.len() < 2 {
            return Assignee::Unset;
        }
        match self.rng.below(4) {
            0 => Assignee::Unset,
            1 => Assignee::Anyone,
            _ => Assignee::User(*self.rng.pick(&self.members.clone())),
        }
    }

    fn write(&mut self, drafts: Vec<Draft>) {
        // Keys per list, in creation order.
        let mut lists: BTreeMap<(u8, Id, i32), Vec<usize>> = BTreeMap::new();
        for (i, d) in drafts.iter().enumerate() {
            if d.keys.is_none() {
                lists.entry((0, d.section, 0)).or_default().push(i);
                if let Some(day) = d.day {
                    let day = day.days_since_epoch();
                    lists.entry((1, Id::NIL, day)).or_default().push(i);
                }
            }
            if d.stashed {
                lists.entry((2, Id::NIL, 0)).or_default().push(i);
            }
        }
        let mut keys: Vec<[String; 3]> = vec![Default::default(); drafts.len()];
        for ((list, _, _), rows) in lists {
            for (key, row) in spread_keys(rows.len()).into_iter().zip(rows) {
                keys[row][list as usize] = key;
            }
        }
        for (d, [home, day, stash]) in drafts.into_iter().zip(keys) {
            let (home, day) = d.keys.clone().unwrap_or((home, day));
            let by = self.creator();
            let mut fields = vec![
                TaskField::CreatedAt(d.created),
                TaskField::CreatedBy(by),
                TaskField::Title(self.title()),
                TaskField::Home(Home {
                    section: d.section,
                    key: home,
                }),
            ];
            if self.rng.percent(30) {
                fields.push(TaskField::Description(self.note()));
            }
            match self.rng.below(10) {
                0 => fields.push(TaskField::Nature(Nature::Red)),
                1 => fields.push(TaskField::Nature(Nature::Green)),
                _ => {}
            }
            let assignee = self.assignee();
            if assignee != Assignee::Unset {
                fields.push(TaskField::Assignee(assignee));
            }
            if let Some(date) = d.day {
                fields.push(TaskField::Day(Some(DayPlacement { date, key: day })));
            }
            if d.stashed {
                fields.push(TaskField::Stash(Some(stash)));
            }
            if let Some(link) = d.link {
                fields.push(TaskField::Template(Some(link)));
            }
            for field in fields {
                self.put(d.created, d.id, Field::Task(field));
            }
            if let Some(at) = d.done_at {
                self.put(at, d.id, Field::Task(TaskField::State(TaskState::Done)));
                self.put(at, d.id, Field::Task(TaskField::ToggledAt(at)));
            }
            if let Some(at) = d.trashed_at {
                self.put(at, d.id, Field::Task(TaskField::TrashedAt(Some(at))));
            }
            if self.rng.percent(15) {
                self.checklist(ChecklistParent::Task(d.id), d.created, d.done_at, by);
            }
        }
    }

    fn checklist(&mut self, parent: ChecklistParent, at: i64, done: Option<i64>, by: Creator) {
        let items = 2 + self.rng.below(6);
        for key in spread_keys(items) {
            let id = self.id(at);
            let text = self.title();
            for field in [
                ChecklistField::CreatedAt(at),
                ChecklistField::CreatedBy(by),
                ChecklistField::Parent(parent),
                ChecklistField::Text(text),
                ChecklistField::Key(key),
            ] {
                self.put(at, id, Field::Checklist(field));
            }
            if done.is_some() || self.rng.percent(30) {
                let at = done.unwrap_or(at + 60_000);
                self.put(at, id, Field::Checklist(ChecklistField::Done(true)));
                self.put(
                    at,
                    id,
                    Field::Checklist(ChecklistField::CheckedAt(Some(at))),
                );
            }
        }
    }

    /// Every write as a change, oldest first, one stamp per edit.
    fn stamped(self) -> Vec<Change> {
        let mut writes = self.writes;
        writes.sort_by_key(|(at, w)| (*at, w.id));
        let mut out = Vec::with_capacity(writes.len());
        let mut hlc = Hlc::ZERO;
        let mut edit = None;
        for (at, write) in writes {
            if edit != Some((at, write.id)) {
                edit = Some((at, write.id));
                hlc = if hlc.wall_ms == at {
                    Hlc {
                        counter: hlc.counter + 1,
                        ..hlc
                    }
                } else {
                    Hlc {
                        wall_ms: at,
                        counter: 0,
                        // Three devices took turns.
                        node: 0x70 + (at.unsigned_abs() / 1000) % 3,
                    }
                };
            }
            out.push(Change::stamp(write, hlc));
        }
        out
    }
}

fn space(
    seed: u64,
    today: LocalDate,
    id: SpaceId,
    name: &str,
    members: &[UserId],
    shape: &Shape,
) -> Space {
    let mut b = Builder {
        rng: Rng::new(seed),
        today,
        space: id,
        members: members.to_vec(),
        writes: Vec::new(),
        serial: seed << 32,
    };
    let start = b.noon(today.add_days(-DAYS - 30));
    let sections = b.tree(shape, start);
    let mut drafts = b.templates(shape.templates, &sections);
    drafts.truncate(shape.tasks);
    while drafts.len() < shape.tasks {
        let draft = b.draft(&sections);
        drafts.push(draft);
    }
    b.write(drafts);
    for _ in 0..shape.purged {
        let days = 31 + b.rng.below(DAYS as usize) as i32;
        let at = b.noon(today.add_days(-days));
        let id = b.id(at);
        b.put(at, id, Field::Task(TaskField::Deleted(true)));
    }
    Space {
        info: SpaceInfo {
            id,
            name: name.to_owned(),
            members: members
                .iter()
                .enumerate()
                .map(|(i, &user)| Member {
                    user,
                    role: if i == 0 { Role::Owner } else { Role::Member },
                })
                .collect(),
        },
        changes: b.stamped(),
    }
}

/// The dataset for `seed`, as of `today`.
pub fn dataset(seed: u64, today: LocalDate, names: &Names) -> Dataset {
    let (me, partner) = (names.me.user, names.partner.user);
    Dataset {
        today,
        personal: space(
            seed,
            today,
            names.personal,
            "Personal",
            &[me],
            &Shape {
                tasks: TASKS,
                folders: 10,
                projects: 40,
                templates: 18,
                purged: 400,
            },
        ),
        shared: space(
            seed + 1,
            today,
            names.shared,
            "Household",
            &[me, partner],
            &Shape {
                tasks: SHARED_TASKS,
                folders: 2,
                projects: 10,
                templates: 6,
                purged: 60,
            },
        ),
        profiles: vec![names.me.clone(), names.partner.clone()],
    }
}

/// `n` register writes another device would send after an hour offline: new
/// titles, states, days and natures of tasks of `space`, one per register.
pub fn remote_edits(seed: u64, space: &Space, today: LocalDate, now: i64, n: usize) -> Vec<Change> {
    let mut rng = Rng::new(seed);
    let tasks: Vec<Id> = space
        .changes
        .iter()
        .filter(|c| matches!(c.field, Field::Task(TaskField::Title(_))))
        .map(|c| c.id)
        .collect();
    let mut taken = BTreeSet::new();
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let id = *rng.pick(&tasks);
        let field = match rng.below(4) {
            0 => TaskField::Title(format!("{} the {}", rng.pick(VERBS), rng.pick(NOUNS))),
            1 => TaskField::State(TaskState::Done),
            2 => TaskField::Nature(Nature::Red),
            _ => TaskField::Day(Some(DayPlacement {
                date: today.add_days(rng.below(14) as i32),
                key: "V".to_owned(),
            })),
        };
        let field = Field::Task(field);
        if !taken.insert((id, field.key())) {
            continue;
        }
        out.push(Change {
            id,
            field,
            hlc: Hlc {
                wall_ms: now - 1000,
                counter: out.len() as u32,
                node: 0x99,
            },
        });
    }
    out
}
