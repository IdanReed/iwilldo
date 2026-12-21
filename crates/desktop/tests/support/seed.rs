//! The core's standard week (`crates/core/tests/ui_support`), built with
//! the domain's operations and written into a real replica as if synced
//! from another device, so the GUI's suites see the world the view-model
//! fixtures show.

use std::path::Path;

use iwilldo_core::testing::{
    DAY_MS, fixture_id, me_id, me_profile, noon, partner_id, partner_profile, stamp,
};
use iwilldo_domain::{
    Assignee, ChecklistParent, Creator, DomainResult, Id, IdSource, LocalDate, Member, Nature,
    Role, SpaceData, SpaceId, SpaceInfo, Write,
    ops::{self, Created, Ctx, NewProject, NewTask, Position, TreePlacement},
};
use iwilldo_store::DeviceStore;
use iwilldo_sync::{SpaceSyncResponse, SyncResponse};

/// Wednesday 16 Dec 2026: the plan shows past days, today and the future.
pub fn today() -> LocalDate {
    "2026-12-16".parse().unwrap()
}

pub fn noon_today() -> i64 {
    noon(today())
}

pub fn date(offset: i32) -> String {
    today().add_days(offset).to_string()
}

struct Ids(u128);

impl IdSource for Ids {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        fixture_id(0x7_0000 + self.0)
    }
}

struct Seed {
    space: SpaceData,
    writes: Vec<Write>,
    ids: Ids,
    now: i64,
}

impl Seed {
    fn new(space: SpaceId) -> Seed {
        let now = noon(today()) - DAY_MS;
        let mut seed = Seed {
            space: SpaceData::new(space),
            writes: Vec::new(),
            ids: Ids(0),
            now,
        };
        let inbox = ops::ensure_inbox(&seed.space, now - 30 * DAY_MS);
        seed.push(inbox);
        seed
    }

    fn push(&mut self, writes: Vec<Write>) {
        self.space.apply(&writes);
        self.writes.extend(writes);
    }

    fn apply(&mut self, op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Vec<Write>>) {
        let mut ctx = Ctx {
            now_ms: self.now,
            today: today(),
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

    fn create(&mut self, op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Created>) -> Id {
        let mut id = None;
        self.apply(|s, c| {
            let created = op(s, c)?;
            id = Some(created.id);
            Ok(created.writes)
        });
        id.unwrap()
    }

    fn project(&mut self, title: &str, icon: &str, color: Option<&str>, parent: Option<Id>) -> Id {
        let new = NewProject {
            title: title.to_owned(),
            icon: icon.to_owned(),
            color: color.map(str::to_owned),
            placement: TreePlacement::Under { parent, last: true },
        };
        self.create(|s, c| ops::create_project(s, c, new))
    }

    fn folder(&mut self, title: &str, parent: Option<Id>) -> Id {
        self.create(|s, c| {
            ops::create_folder(s, c, title, TreePlacement::Under { parent, last: true })
        })
    }

    fn sections(&self, project: Id) -> Vec<Id> {
        iwilldo_domain::query::project_sections(&self.space, project)
    }

    fn task(&mut self, title: &str, section: Option<Id>) -> Id {
        let new = NewTask {
            title: title.to_owned(),
            section,
            ..NewTask::default()
        };
        self.create(|s, c| ops::create_task(s, c, new))
    }

    fn schedule(&mut self, id: Id, date: LocalDate) {
        self.apply(|s, c| ops::schedule(s, c, &[id], date, Position::Last));
    }

    fn stash(&mut self, id: Id) {
        self.apply(|s, c| ops::stash(s, c, &[id], Position::Last));
    }

    fn done(&mut self, id: Id) {
        self.apply(|s, c| ops::toggle_done(s, c, &[id]));
    }

    fn patch(&mut self, id: Id, patch: ops::TaskPatch) {
        self.apply(|s, c| ops::update_tasks(s, c, &[(id, patch)]));
    }

    fn nature(&mut self, id: Id, nature: Nature) {
        self.patch(
            id,
            ops::TaskPatch {
                nature: Some(nature),
                ..Default::default()
            },
        );
    }

    fn assign(&mut self, id: Id, assignee: Assignee) {
        self.patch(
            id,
            ops::TaskPatch {
                assignee: Some(assignee),
                ..Default::default()
            },
        );
    }

    fn checklist(&mut self, parent: ChecklistParent, text: &str) -> Id {
        self.create(|s, c| ops::add_checklist_item(s, c, parent, text, Position::Last))
    }

    fn template(&mut self, task: Id, rule: &str) -> Id {
        self.create(|s, c| ops::convert_to_template(s, c, task, rule))
    }

    fn trash(&mut self, id: Id) {
        self.apply(|s, c| ops::trash(s, c, &[id]));
    }
}

/// The ids of the standard week.
#[derive(Clone, Debug)]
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
    pub website_section: Id,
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

fn week(space: SpaceId, shared: bool) -> (Seed, Week) {
    let mut w = Seed::new(space);
    let today = today();
    let inbox_section = iwilldo_domain::ids::inbox_section_id(space);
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
        website_section,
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

/// Writes the week into a new replica at `path` (the local space, or the
/// shared one with a partner), with the user known.
pub fn write_replica(path: &Path, shared: bool) -> Week {
    let (space, name) = if shared {
        (fixture_id(0x5_0002), "Home")
    } else {
        (fixture_id(0x5_0001), "Personal")
    };
    let (seed, week) = week(space, shared);
    let changes = stamp(seed.writes, noon(today()) - DAY_MS);
    let mut members = vec![Member {
        user: me_id(),
        role: Role::Owner,
    }];
    let mut profiles = vec![me_profile()];
    if shared {
        members.push(Member {
            user: partner_id(),
            role: Role::Member,
        });
        profiles.push(partner_profile());
    }
    let response = SyncResponse {
        server_id: String::new(),
        dataset_id: String::new(),
        spaces: vec![SpaceSyncResponse {
            space,
            cursor: changes.len() as u64,
            changes,
            forbidden: false,
        }],
        memberships: vec![SpaceInfo {
            id: space,
            name: name.to_owned(),
            members,
        }],
        profiles,
        agents: Vec::new(),
    };
    let mut store = DeviceStore::open(path).expect("a replica");
    let last_hlc = store.load().expect("loads").last_hlc;
    store
        .apply_response(&response, last_hlc, path.parent().unwrap())
        .expect("seeded");
    store
        .set_pref("me", &me_id().to_string())
        .expect("the user is known");
    week
}
