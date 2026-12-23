//! Unit tests of the ui half through a fake [`Host`] over a bare
//! `SpaceData`. The end-to-end tests and the view-model fixtures run the
//! real core through B1a's fake shell: `crates/core/tests/ui_*.rs`.

mod capture_test;
mod commands_test;
mod dialogs_test;
mod edit_test;
mod focus_test;
mod placing_test;
mod pointer_test;

use std::collections::BTreeMap;

use iwilldo_domain::ops::{self, Created, Ctx, NewProject, NewTask, Position, TreePlacement};
use iwilldo_domain::{
    Assignee, ChecklistParent, Creator, DomainResult, Id, IdSource, LocalDate, Member,
    MemberProfile, Nature, Role, SpaceData, UserId, Write,
};

use crate::data::DataInternal;
use crate::effects::{Effect, PlatformOperation, StoreResult};
use crate::event::ThemeChoice as ThemeChoiceAlias;
use crate::event::{CommandId, Event, ItemRef, ListRef, RowRef};
use crate::view_model::{
    AccountSummaryVm, AccountVm, Phase, SettingsVm, SpaceVm, SyncState, SyncVm, ThemeVm, ToastVm,
    TodayWidgetVm, ViewModel,
};

use crate::{Cmd, Internal};

use super::Ui;
use super::host::{Host, Op};
use super::rows::{Item, ListKey, row_ref};

/// Deterministic uuidv7 ids.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ids(pub u64);

impl IdSource for Ids {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        let mut unique = [0u8; 10];
        unique[2..].copy_from_slice(&self.0.to_be_bytes());
        Id::v7(1_765_000_000_000 + self.0, unique)
    }
}

pub(crate) fn d(s: &str) -> LocalDate {
    s.parse().unwrap()
}

pub(crate) fn me() -> UserId {
    Id::v5(Id::NIL, "user", "idan")
}

pub(crate) fn partner() -> UserId {
    Id::v5(Id::NIL, "user", "noa")
}

/// A space built with the domain's operations.
pub(crate) struct World {
    pub space: SpaceData,
    pub today: LocalDate,
    pub now: i64,
    pub ids: Ids,
}

impl World {
    /// Today is Wednesday 16 Dec 2026; the world is built the day before
    /// (noon UTC), and [`World::host`] runs at noon today.
    pub fn new() -> World {
        World::on(d("2026-12-16"))
    }

    pub fn on(today: LocalDate) -> World {
        let mut space = SpaceData::new(Id::v5(Id::NIL, "space", "fixture"));
        space.name = "Personal".to_owned();
        let now = today.utc_midnight_ms() - 12 * 3_600_000;
        space.apply(&ops::ensure_inbox(
            &space,
            now - 30 * iwilldo_domain::DAY_MS,
        ));
        World {
            space,
            today,
            now,
            ids: Ids(0),
        }
    }

    pub fn apply(&mut self, op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Vec<Write>>) {
        let mut ctx = Ctx {
            now_ms: self.now,
            today: self.today,
            actor: Creator {
                user: Some(me()),
                agent: None,
            },
            ids: &mut self.ids,
        };
        let writes = op(&self.space, &mut ctx).expect("fixture op");
        self.space.apply(&writes);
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

    pub fn shared(&mut self) {
        self.space.members = vec![
            Member {
                user: me(),
                role: Role::Owner,
            },
            Member {
                user: partner(),
                role: Role::Member,
            },
        ];
        self.space.profiles = vec![
            MemberProfile {
                user: me(),
                name: "Idan".to_owned(),
                email: "idan@example.com".to_owned(),
                color: Some("blue".to_owned()),
            },
            MemberProfile {
                user: partner(),
                name: "Noa Levi".to_owned(),
                email: "noa@example.com".to_owned(),
                color: Some("pink".to_owned()),
            },
        ];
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
        self.task_with(NewTask {
            title: title.to_owned(),
            section,
            ..NewTask::default()
        })
    }

    pub fn task_with(&mut self, new: NewTask) -> Id {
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
        self.now += 1000;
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

    pub fn host(self) -> Fake {
        Fake {
            ui: Ui::default(),
            space: Some(self.space),
            today: self.today,
            now: self.now.max(self.today.utc_midnight_ms() + 12 * 3_600_000),
            me: Some(me()),
            prefs: BTreeMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            toasts: Vec::new(),
            labels: Vec::new(),
            forwarded: Vec::new(),
            ids: self.ids,
            capture_only: false,
            mobile: false,
            phase: Phase::Ready,
        }
    }
}

/// The ids of the standard world.
#[allow(dead_code)]
pub(crate) struct Standard {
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

/// A realistic week: the inbox, a folder with two projects, a nested
/// project, overdue, scheduled, stashed, done and recurring tasks, a
/// checklist, a trashed task. Today is Wednesday 16 Dec 2026.
pub(crate) fn standard() -> (World, Standard) {
    let mut w = World::new();
    let today = w.today;
    let inbox = Some(w.inbox_section());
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
    w.task("Launch page", Some(w.sections(website)[0]));
    let old = w.task("Old idea", Some(home_month));
    w.trash(old);
    (
        w,
        Standard {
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
        },
    )
}

/// A `Host` over a bare `SpaceData`: commits apply writes directly; undo
/// restores snapshots.
pub(crate) struct Fake {
    pub ui: Ui,
    pub space: Option<SpaceData>,
    pub today: LocalDate,
    pub now: i64,
    pub me: Option<UserId>,
    pub prefs: BTreeMap<String, String>,
    pub undo: Vec<SpaceData>,
    pub redo: Vec<SpaceData>,
    pub toasts: Vec<String>,
    /// Every applied batch's undo label.
    pub labels: Vec<Option<String>>,
    pub forwarded: Vec<Event>,
    pub ids: Ids,
    pub capture_only: bool,
    pub mobile: bool,
    pub phase: Phase,
}

impl Host for Fake {
    fn ui(&self) -> &Ui {
        &self.ui
    }

    fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    fn space(&self) -> Option<&SpaceData> {
        self.space.as_ref()
    }

    fn today(&self) -> LocalDate {
        self.today
    }

    fn now_ms(&self) -> i64 {
        self.now
    }

    fn me(&self) -> Option<UserId> {
        self.me
    }

    fn local_date(&self, ms: i64) -> LocalDate {
        // The fake's zone is UTC.
        LocalDate::from_utc_ms(ms).expect("a representable date")
    }

    fn yours_only(&self) -> bool {
        self.prefs.get("yours_only").map(String::as_str) == Some("true")
            && self.space.as_ref().is_some_and(|s| s.members.len() > 1)
            && self.me.is_some()
    }

    fn member_chip(&self, user: UserId) -> crate::view_model::ChipVm {
        let profile = self
            .space
            .as_ref()
            .and_then(|s| s.profiles.iter().find(|p| p.user == user));
        let label = profile.map_or("Unknown member".to_owned(), |p| p.name.clone());
        crate::view_model::ChipVm {
            short: crate::ui::format::initials(&label),
            color: profile.and_then(|p| p.color.clone()),
            label,
        }
    }

    fn current_id(&self, id: Id) -> Id {
        id
    }

    fn is_ready(&self) -> bool {
        true
    }

    fn defer(&mut self, event: Event) {
        self.forwarded.push(event);
    }

    fn pref(&self, key: &str) -> Option<String> {
        self.prefs.get(key).cloned()
    }

    fn set_pref(&mut self, key: &str, value: String) {
        self.prefs.insert(key.to_owned(), value);
    }

    fn commit(&mut self, label: Option<String>, op: Op<'_>) -> (bool, Cmd) {
        let Some(space) = self.space.as_ref() else {
            return (false, Cmd::done());
        };
        let mut ctx = Ctx {
            now_ms: self.now,
            today: self.today,
            actor: Creator {
                user: self.me,
                agent: None,
            },
            ids: &mut self.ids,
        };
        match op(space, &mut ctx) {
            Ok(writes) => {
                let before = space.clone();
                let mut after = before.clone();
                after.apply(&writes);
                self.undo.push(before);
                self.redo.clear();
                self.space = Some(after);
                if let Some(label) = &label {
                    self.toasts.push(label.clone());
                }
                self.labels.push(label);
                self.now += 1000;
                // The store's answer, at once.
                let saved = DataInternal::Saved(StoreResult::Applied(0));
                (true, Cmd::event(Event::internal(Internal::Data(saved))))
            }
            Err(e) => {
                self.toasts.push(e.message);
                (false, Cmd::done())
            }
        }
    }

    fn undo(&mut self) -> Cmd {
        if let Some(previous) = self.undo.pop() {
            let current = self.space.replace(previous).expect("a space");
            self.redo.push(current);
        }
        Cmd::done()
    }

    fn redo(&mut self) -> Cmd {
        if let Some(next) = self.redo.pop() {
            let current = self.space.replace(next).expect("a space");
            self.undo.push(current);
        }
        Cmd::done()
    }

    fn toast(&mut self, message: String) {
        self.toasts.push(message);
    }

    fn forward(&mut self, event: Event) -> Cmd {
        self.forwarded.push(event);
        Cmd::done()
    }

    fn search(&self, query: &str, limit: usize) -> Vec<Id> {
        match self.space.as_ref() {
            Some(space) => {
                iwilldo_domain::search::SearchIndex::build(space).search(space, query, limit)
            }
            None => Vec::new(),
        }
    }

    fn capture_only(&self) -> bool {
        self.capture_only
    }

    fn mobile(&self) -> bool {
        self.mobile
    }

    fn refresh_settings(&mut self) -> Cmd {
        Cmd::done()
    }

    fn data_confirm(&self) -> Option<crate::view_model::DialogVm> {
        None
    }

    fn answer_confirm(&mut self, _confirmed: bool) -> Cmd {
        Cmd::done()
    }

    fn phase(&self) -> Phase {
        self.phase
    }

    fn theme_vm(&self) -> ThemeVm {
        ThemeVm {
            choice: ThemeChoiceAlias::System,
            dark: false,
            name: crate::event::PaletteName::ClaudeLight,
            palette: crate::palette::palette(crate::event::PaletteName::ClaudeLight),
        }
    }

    fn space_vm(&self) -> Option<SpaceVm> {
        let space = self.space.as_ref()?;
        Some(SpaceVm {
            id: space.id.to_string(),
            name: space.name.clone(),
            shared: space.members.len() > 1,
            yours_only: self.yours_only(),
            others: Vec::new(),
        })
    }

    fn sync_vm(&self) -> SyncVm {
        SyncVm {
            state: SyncState::Idle,
            label: "Synced just now".to_owned(),
            pending: 0,
        }
    }

    fn account_vm(&self) -> AccountSummaryVm {
        let settings = self.settings_vm();
        AccountSummaryVm {
            account: settings.account,
            server_url: settings.server_url,
        }
    }

    fn settings_vm(&self) -> SettingsVm {
        SettingsVm {
            account: AccountVm::SignedIn {
                name: "Idan".to_owned(),
                email: "idan@example.com".to_owned(),
                color: Some("blue".to_owned()),
            },
            server_url: "https://iwilldo.svc.idanreed.com".to_owned(),
            issuer: None,
            space: None,
            tokens: Vec::new(),
            new_token: None,
            theme: ThemeChoiceAlias::System,
            palettes: Vec::new(),
            arrangements: Vec::new(),
            about: "IWillDo 0.1.0".to_owned(),
            error: None,
        }
    }

    fn toast_vm(&self) -> Option<ToastVm> {
        self.toasts.last().map(|message| ToastVm {
            message: message.clone(),
            undo: true,
            id: self.toasts.len() as u32,
        })
    }

    fn widget_vm(&self) -> TodayWidgetVm {
        TodayWidgetVm {
            title: "Today".to_owned(),
            rows: Vec::new(),
            overdue: String::new(),
            empty: "Nothing planned".to_owned(),
        }
    }
}

impl Fake {
    /// The world as it is now, to build on.
    pub fn into_world(self) -> World {
        World {
            space: self.space.unwrap(),
            today: self.today,
            now: self.now,
            ids: self.ids,
        }
    }

    /// Handles an event; returns the platform operations it requested.
    pub fn send(&mut self, event: Event) -> Vec<PlatformOperation> {
        let mut cmd = super::handle(self, event);
        let mut ops: Vec<PlatformOperation> = cmd
            .effects()
            .filter_map(|effect| match effect {
                Effect::Platform(request) => Some(request.operation),
                _ => None,
            })
            .collect();
        for event in cmd.events().collect::<Vec<_>>() {
            // `data`'s own events have nobody here.
            if matches!(&event, Event::Internal(i) if matches!(**i, Internal::Ui(_))) {
                ops.extend(self.send(event));
            }
        }
        ops
    }

    pub fn command(&mut self, command: CommandId) -> Vec<PlatformOperation> {
        self.send(Event::Command { command })
    }

    pub fn commands(&mut self, commands: &[CommandId]) {
        for &c in commands {
            self.command(c);
        }
    }

    pub fn view(&self) -> ViewModel {
        super::view::view(self)
    }

    pub fn space(&self) -> &SpaceData {
        self.space.as_ref().unwrap()
    }

    pub fn task(&self, id: Id) -> &iwilldo_domain::Task {
        &self.space().tasks[&id]
    }

    /// Focuses a row (as a plain click would).
    pub fn focus(&mut self, row: RowRef) {
        self.send(Event::Pointer(crate::event::PointerEvent::Click {
            row,
            modifiers: Default::default(),
        }));
    }

    /// Focuses a row in a given pane (as the keyboard would).
    pub fn focus_in(&mut self, row: RowRef, pane: super::state::Pane) {
        self.ui.focus = Some(super::state::Focus { row, pane });
    }

    pub fn focused(&self) -> Option<RowRef> {
        self.ui.focus.as_ref().map(|f| f.row.clone())
    }

    pub fn plan(&mut self, mode: crate::event::PlanMode) {
        self.send(Event::Nav(crate::event::NavEvent::SetPlanMode { mode }));
    }

    pub fn source(&mut self, source: crate::event::Source) {
        self.send(Event::Nav(crate::event::NavEvent::SelectSource { source }));
    }
}

pub(crate) fn section_row(section: Id, task: Id) -> RowRef {
    row_ref(ListKey::Section(section), Item::Task(task))
}

pub(crate) fn day_row(date: LocalDate, task: Id) -> RowRef {
    row_ref(ListKey::Day(date), Item::Task(task))
}

pub(crate) fn stash_row(task: Id) -> RowRef {
    row_ref(ListKey::Stash, Item::Task(task))
}

pub(crate) fn placeholder(list: ListKey) -> RowRef {
    row_ref(list, Item::Placeholder)
}

pub(crate) fn tree_row(item: Item) -> RowRef {
    row_ref(ListKey::Tree, item)
}

#[allow(dead_code)]
pub(crate) fn rref(list: ListRef, item: ItemRef) -> RowRef {
    RowRef { list, item }
}

/// The Inbox's section.
fn fake_inbox(fake: &Fake) -> Id {
    iwilldo_domain::ids::inbox_section_id(fake.space().id)
}
