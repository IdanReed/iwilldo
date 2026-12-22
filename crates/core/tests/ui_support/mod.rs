//! Shared setup of the ui half's end-to-end tests: a realistic week built
//! with the domain's operations, seeded into B1a's fake shell as changes
//! synced from another device (and onto its fake server), then driven with
//! the events shells send.

#![allow(dead_code)]

use iwilldo_core::event::{
    CommandId, Event, ItemRef, ListRef, Modifiers, NavEvent, PointerEvent, RowRef, Source,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::ViewModel;
use iwilldo_domain::ops::{self, Created, Ctx, NewProject, NewTask, Position, TreePlacement};
use iwilldo_domain::{
    Assignee, ChecklistParent, Creator, DomainResult, Id, IdSource, LocalDate, Nature, SpaceData,
    SpaceId, Write,
};

pub fn d(s: &str) -> LocalDate {
    s.parse().unwrap()
}

/// Wednesday 16 Dec 2026: the plan shows past days, today and the future.
pub fn today() -> LocalDate {
    d("2026-12-16")
}

pub fn local_space() -> SpaceId {
    fixture_id(0x5_0001)
}

pub fn shared_space() -> SpaceId {
    fixture_id(0x5_0002)
}

/// Fixture ids for the seeded rows.
struct Ids(u128);

impl IdSource for Ids {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        fixture_id(0x7_0000 + self.0)
    }
}

/// Writes made with the domain's operations against a working copy.
pub struct Seed {
    pub space: SpaceData,
    pub writes: Vec<Write>,
    ids: Ids,
    now: i64,
    today: LocalDate,
}

impl Seed {
    /// Built the day before `today()`, at noon.
    pub fn new(space: SpaceId) -> Seed {
        let today = today();
        let now = noon(today) - DAY_MS;
        let mut seed = Seed {
            space: SpaceData::new(space),
            writes: Vec::new(),
            ids: Ids(0),
            now,
            today,
        };
        let inbox = ops::ensure_inbox(&seed.space, now - 30 * DAY_MS);
        seed.push(inbox);
        seed
    }

    fn push(&mut self, writes: Vec<Write>) {
        self.space.apply(&writes);
        self.writes.extend(writes);
    }

    pub fn apply(&mut self, op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Vec<Write>>) {
        let mut ctx = Ctx {
            now_ms: self.now,
            today: self.today,
            actor: Creator {
                user: Some(me_id()),
                agent: None,
            },
            ids: &mut self.ids,
        };
        let writes = op(&self.space, &mut ctx).expect("a seed operation");
        self.now += 1000;
        self.push(writes);
    }

    pub fn create(&mut self, op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Created>) -> Id {
        let mut id = None;
        self.apply(|s, c| {
            let created = op(s, c)?;
            id = Some(created.id);
            Ok(created.writes)
        });
        id.unwrap()
    }

    pub fn inbox_section(&self) -> Id {
        iwilldo_domain::ids::inbox_section_id(self.space.id)
    }

    pub fn project(
        &mut self,
        title: &str,
        icon: &str,
        color: Option<&str>,
        parent: Option<Id>,
    ) -> Id {
        let new = NewProject {
            title: title.to_owned(),
            icon: icon.to_owned(),
            color: color.map(str::to_owned),
            placement: TreePlacement::Under { parent, last: true },
        };
        self.create(|s, c| ops::create_project(s, c, new))
    }

    pub fn folder(&mut self, title: &str, parent: Option<Id>) -> Id {
        self.create(|s, c| {
            ops::create_folder(s, c, title, TreePlacement::Under { parent, last: true })
        })
    }

    pub fn sections(&self, project: Id) -> Vec<Id> {
        iwilldo_domain::query::project_sections(&self.space, project)
    }

    pub fn task(&mut self, title: &str, section: Option<Id>) -> Id {
        let new = NewTask {
            title: title.to_owned(),
            section,
            ..NewTask::default()
        };
        self.create(|s, c| ops::create_task(s, c, new))
    }

    pub fn schedule(&mut self, id: Id, date: LocalDate) {
        self.apply(|s, c| ops::schedule(s, c, &[id], date, Position::Last));
    }

    pub fn stash(&mut self, id: Id) {
        self.apply(|s, c| ops::stash(s, c, &[id], Position::Last));
    }

    pub fn done(&mut self, id: Id) {
        self.apply(|s, c| ops::toggle_done(s, c, &[id]));
    }

    pub fn patch(&mut self, id: Id, patch: ops::TaskPatch) {
        self.apply(|s, c| ops::update_tasks(s, c, &[(id, patch)]));
    }

    pub fn nature(&mut self, id: Id, nature: Nature) {
        self.patch(
            id,
            ops::TaskPatch {
                nature: Some(nature),
                ..Default::default()
            },
        );
    }

    pub fn assign(&mut self, id: Id, assignee: Assignee) {
        self.patch(
            id,
            ops::TaskPatch {
                assignee: Some(assignee),
                ..Default::default()
            },
        );
    }

    pub fn checklist(&mut self, parent: ChecklistParent, text: &str) -> Id {
        self.create(|s, c| ops::add_checklist_item(s, c, parent, text, Position::Last))
    }

    pub fn template(&mut self, task: Id, rule: &str) -> Id {
        self.create(|s, c| ops::convert_to_template(s, c, task, rule))
    }

    pub fn trash(&mut self, id: Id) {
        self.apply(|s, c| ops::trash(s, c, &[id]));
    }
}

/// The ids of the standard week.
pub struct Week {
    pub space: SpaceId,
    pub inbox: Id,
    pub areas: Id,
    pub home: Id,
    pub work: Id,
    pub side: Id,
    pub website: Id,
    pub home_week: Id,
    pub home_month: Id,
    pub work_week: Id,
    pub milk: Id,
    pub plumber: Id,
    pub dune: Id,
    pub sink: Id,
    pub plants: Id,
    pub vacuum: Id,
    pub trash_template: Id,
    pub slides: Id,
    pub review: Id,
    pub expenses: Id,
    pub old: Id,
    pub vacuum_items: Vec<Id>,
}

/// The inbox, a folder with two projects, a nested project; overdue,
/// scheduled, stashed, done and recurring tasks, a checklist, a trashed
/// task. In the shared space, the partner has a task and so does the user.
pub fn week(space: SpaceId, shared: bool) -> (Seed, Week) {
    let mut w = Seed::new(space);
    let today = today();
    let inbox_section = w.inbox_section();
    let inbox = Some(inbox_section);
    let areas = w.folder("Areas", None);
    let home = w.project("Home", "🏠", Some("green"), Some(areas));
    let work = w.project("Work", "💼", Some("blue"), Some(areas));
    let side = w.project("Side project", "", Some("purple"), None);
    let website = w.project("Website", "🌐", None, Some(side));
    let home_sections = w.sections(home);
    let (home_week, home_month) = (home_sections[0], home_sections[1]);
    let work_week = w.sections(work)[0];

    let milk = w.task("Buy milk", inbox);
    w.nature(milk, Nature::Red);
    let plumber = w.task("Call the plumber", inbox);
    w.schedule(plumber, today);
    let dune = w.task("Read *Dune*", inbox);
    w.stash(dune);

    let sink = w.task("Fix the sink", Some(home_week));
    w.nature(sink, Nature::Red);
    w.schedule(sink, today.add_days(-2));
    let plants = w.task("Water the plants", Some(home_week));
    w.schedule(plants, today);
    w.done(plants);
    let vacuum = w.task("Vacuum", Some(home_week));
    w.schedule(vacuum, today.add_days(1));
    let vacuum_items = vec![
        w.checklist(ChecklistParent::Task(vacuum), "Living room"),
        w.checklist(ChecklistParent::Task(vacuum), "Bedroom"),
        w.checklist(ChecklistParent::Task(vacuum), "Hallway"),
    ];
    w.apply(|s, c| ops::toggle_checklist_item(s, c, vacuum_items[0]));
    let trash_task = w.task("Take out the trash", Some(home_week));
    let trash_template = w.template(trash_task, "FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,TH");
    w.task("Paint the fence", Some(home_month));

    let slides = w.task("Prepare slides", Some(work_week));
    w.nature(slides, Nature::Green);
    w.patch(
        slides,
        ops::TaskPatch {
            description: Some("For **Friday**'s review.\n\n- intro\n- numbers".to_owned()),
            ..Default::default()
        },
    );
    w.schedule(slides, today);
    let review = w.task("Review PR #42", Some(work_week));
    w.schedule(review, today.add_days(2));
    w.stash(review);
    let expenses = w.task("Expense report", Some(work_week));
    w.schedule(expenses, today);
    w.done(expenses);
    let website_section = w.sections(website)[0];
    w.task("Launch page", Some(website_section));
    let old = w.task("Old idea", Some(home_month));
    w.trash(old);
    if shared {
        w.assign(plumber, Assignee::User(partner_id()));
        w.assign(slides, Assignee::User(me_id()));
        w.assign(vacuum, Assignee::User(partner_id()));
    }
    let ids = Week {
        space,
        inbox: inbox_section,
        areas,
        home,
        work,
        side,
        website,
        home_week,
        home_month,
        work_week,
        milk,
        plumber,
        dune,
        sink,
        plants,
        vacuum,
        trash_template,
        slides,
        review,
        expenses,
        old,
        vacuum_items,
    };
    (w, ids)
}

/// A signed-in desktop on Wednesday 16 Dec 2026 (noon UTC), holding the
/// week (synced: the server has it too), the first sync done.
pub fn launched(shared: bool, configure: impl FnOnce(&mut Shell)) -> (Shell, Week) {
    launched_with(shared, |_, _| {}, configure)
}

/// [`launched`], with more in the space than the standard week.
pub fn launched_with(
    shared: bool,
    extend: impl FnOnce(&mut Seed, &Week),
    configure: impl FnOnce(&mut Shell),
) -> (Shell, Week) {
    let (space, name) = if shared {
        (shared_space(), "Home")
    } else {
        (local_space(), "Personal")
    };
    let (mut seed, week) = week(space, shared);
    extend(&mut seed, &week);
    let changes = stamp(seed.writes, noon(today()) - DAY_MS);
    let shell = if shared {
        Shell::new().with_shared_space(name)
    } else {
        Shell::new().with_local_space(name)
    };
    let mut shell = shell.with_changes(space, &changes).signed_in();
    shell.now_ms = noon(today());
    if let Some(s) = shell.stored_session.as_mut() {
        s.expires_at = shell.now_ms + 3_600_000;
    }
    configure(&mut shell);
    let mut server = FakeServer::new(shell.now_ms);
    let members = if shared {
        vec![me_id(), partner_id()]
    } else {
        vec![me_id()]
    };
    server.add_space(space, name, &members);
    server.write(space, &changes);
    let mut shell = shell.start();
    shell.serve(&mut server);
    (shell, week)
}

pub fn local() -> (Shell, Week) {
    launched(false, |_| {})
}

pub fn shared() -> (Shell, Week) {
    launched(true, |_| {})
}

// ── rows and events ──

pub fn task_in(list: ListRef, id: Id) -> RowRef {
    RowRef {
        list,
        item: ItemRef::Task { id: id.to_string() },
    }
}

pub fn day_list(date: LocalDate) -> ListRef {
    ListRef::Day {
        date: date.to_string(),
    }
}

pub fn section_list(id: Id) -> ListRef {
    ListRef::Section { id: id.to_string() }
}

pub fn day_row(date: LocalDate, id: Id) -> RowRef {
    task_in(day_list(date), id)
}

pub fn section_row(section: Id, id: Id) -> RowRef {
    task_in(section_list(section), id)
}

pub fn template_row(section: Id, id: Id) -> RowRef {
    RowRef {
        list: section_list(section),
        item: ItemRef::Template { id: id.to_string() },
    }
}

pub fn tree_project(id: Id) -> RowRef {
    RowRef {
        list: ListRef::Tree,
        item: ItemRef::Project { id: id.to_string() },
    }
}

pub fn tree_folder(id: Id) -> RowRef {
    RowRef {
        list: ListRef::Tree,
        item: ItemRef::Folder { id: id.to_string() },
    }
}

pub fn placeholder(list: ListRef) -> RowRef {
    RowRef {
        list,
        item: ItemRef::Placeholder,
    }
}

pub trait Drive {
    fn command(&mut self, command: CommandId);
    fn commands(&mut self, commands: &[CommandId]);
    fn click(&mut self, row: RowRef);
    fn source(&mut self, source: Source);
    fn nav(&mut self, event: NavEvent);
    fn vm(&self) -> ViewModel;
}

impl Drive for Shell {
    fn command(&mut self, command: CommandId) {
        self.send(Event::Command { command });
    }

    fn commands(&mut self, commands: &[CommandId]) {
        for &c in commands {
            self.command(c);
        }
    }

    fn click(&mut self, row: RowRef) {
        self.send(Event::Pointer(PointerEvent::Click {
            row,
            modifiers: Modifiers::default(),
        }));
    }

    fn source(&mut self, source: Source) {
        self.send(Event::Nav(NavEvent::SelectSource { source }));
    }

    fn nav(&mut self, event: NavEvent) {
        self.send(Event::Nav(event));
    }

    fn vm(&self) -> ViewModel {
        self.view()
    }
}
