//! Multi-replica simulation (Idid's convergence harness, generalised to
//! spaces, six entity kinds and memberships): devices of two users (each a
//! `DeviceStore` file, in-memory `SpaceReplica`s as a core would hold them,
//! and an `HlcClock` with its own skew), one `ServerStore`, random local
//! edits, server-side writes, random sync schedules with lost requests and
//! lost responses, restarts, sign-outs, server restores and dataset resets.
//!
//! Alice owns `shared` (bob is a member) and `private`; bob's devices also
//! forge requests for `private` now and then.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use iwilldo_domain::{
    Assignee, ChecklistField, ChecklistParent, DayPlacement, Field, FolderField, Home, Id, Kind,
    LocalDate, Nature, ProjectField, SectionField, SpaceId, TaskField, TaskState, TemplateField,
    TemplateLink, UserId,
};
use iwilldo_store::{DeviceStore, ServerStore};
use iwilldo_sync::{
    API_VERSION, Change, Hlc, HlcClock, SpaceReplica, SpaceSyncRequest, SyncRequest,
};
use proptest::prelude::*;

use super::{id, scratch_dir};

pub const START: i64 = 1_800_000_000_000;
/// The server's node for its own writes (MCP, REST, jobs).
pub const SERVER_NODE: u64 = 1 << 40;

/// Chooses one of `n` things (a device, an entity, a space); shrinks to 0.
#[derive(Clone, Copy, Debug)]
pub struct Pick(pub u32);

impl Pick {
    pub fn index(self, n: usize) -> usize {
        self.0 as usize % n
    }
}

pub fn pick() -> impl Strategy<Value = Pick> {
    any::<u32>().prop_map(Pick)
}

#[derive(Clone, Copy, Debug)]
pub enum Fate {
    Delivered,
    /// The server committed the request but the device never saw the reply.
    LostResponse,
    /// The request never reached the server.
    LostRequest,
}

#[derive(Clone, Debug)]
pub enum LocalOp {
    /// A new entity of a kind in one of the user's spaces.
    Create(Pick, Kind, u64),
    /// A field of a live entity (any field of its kind but the tombstone).
    Edit(Pick, Pick, u64),
    /// A task's `home` or `day` composite.
    Move(Pick, Pick, u64),
    /// Trash (`true`) or restore a task.
    Trash(Pick, Pick, bool),
    /// Tombstone a live entity.
    Delete(Pick, Pick),
    /// Generate recurring instance `n` (deterministic id, values and stamp).
    Generate(Pick, u8),
}

#[derive(Clone, Debug)]
pub enum Op {
    Local(Pick, LocalOp),
    /// Device, fate, outbox batch limit (`None` = everything).
    Sync(Pick, Fate, Option<usize>),
    /// App restart: rebuild the device from its database.
    Reopen(Pick),
    /// Sign out and back in (only when the outbox is empty).
    Reset(Pick),
    Advance(i64),
    /// The device's wall clock jumps (possibly backwards).
    Skew(Pick, i64),
    /// A server-side write (MCP, REST, generation, purge).
    ServerWrite(Pick, u64),
    /// A device of a user forges a request for a space it isn't in.
    Snoop(Pick),
    /// The nightly backup: a copy of the server database, taken while it
    /// serves.
    ServerSnapshot,
    /// The server is stopped and one of the snapshots restored.
    ServerRestore(Pick),
    /// The server is stopped and replaced by its state right after setup
    /// (users and spaces, no data).
    ServerReplace,
    /// `iwilldo-server reset-dataset`.
    DatasetReset,
}

const KINDS: [Kind; 6] = [
    Kind::Folder,
    Kind::Project,
    Kind::Section,
    Kind::Task,
    Kind::Checklist,
    Kind::Template,
];

fn fate() -> impl Strategy<Value = Fate> {
    prop_oneof![
        6 => Just(Fate::Delivered),
        2 => Just(Fate::LostResponse),
        1 => Just(Fate::LostRequest),
    ]
}

pub fn local_op() -> impl Strategy<Value = LocalOp> {
    prop_oneof![
        3 => (pick(), proptest::sample::select(KINDS.to_vec()), any::<u64>())
            .prop_map(|(s, k, seed)| LocalOp::Create(s, k, seed)),
        4 => (pick(), pick(), any::<u64>()).prop_map(|(s, e, seed)| LocalOp::Edit(s, e, seed)),
        2 => (pick(), pick(), any::<u64>()).prop_map(|(s, e, seed)| LocalOp::Move(s, e, seed)),
        1 => (pick(), pick(), any::<bool>()).prop_map(|(s, e, t)| LocalOp::Trash(s, e, t)),
        1 => (pick(), pick()).prop_map(|(s, e)| LocalOp::Delete(s, e)),
        1 => (pick(), 0u8..3).prop_map(|(s, n)| LocalOp::Generate(s, n)),
    ]
}

/// Local edits, syncs, restarts, sign-outs, clock skew, server writes and
/// forged requests.
pub fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        10 => (pick(), local_op()).prop_map(|(d, o)| Op::Local(d, o)),
        5 => (pick(), fate(), proptest::option::of(1usize..6)).prop_map(|(d, f, l)| Op::Sync(d, f, l)),
        1 => pick().prop_map(Op::Reopen),
        1 => pick().prop_map(Op::Reset),
        2 => (0i64..5_000).prop_map(Op::Advance),
        1 => (pick(), -120_000i64..120_000).prop_map(|(d, s)| Op::Skew(d, s)),
        1 => (pick(), any::<u64>()).prop_map(|(s, seed)| Op::ServerWrite(s, seed)),
        1 => pick().prop_map(Op::Snoop),
    ]
}

/// [`op`] without sign-outs and server writes, plus server snapshots,
/// restores and replacements. Every write then stays on the device that
/// made it until the server has it, so after a final round every write is
/// back on the server, however much it lost.
pub fn op_with_restores() -> impl Strategy<Value = Op> {
    prop_oneof![
        10 => (pick(), local_op()).prop_map(|(d, o)| Op::Local(d, o)),
        5 => (pick(), fate(), proptest::option::of(1usize..6)).prop_map(|(d, f, l)| Op::Sync(d, f, l)),
        1 => pick().prop_map(Op::Reopen),
        2 => (0i64..5_000).prop_map(Op::Advance),
        1 => (pick(), -120_000i64..120_000).prop_map(|(d, s)| Op::Skew(d, s)),
        1 => Just(Op::ServerSnapshot),
        1 => pick().prop_map(Op::ServerRestore),
        1 => Just(Op::ServerReplace),
    ]
}

/// [`op`] without sign-outs, plus dataset resets.
pub fn op_with_dataset_resets() -> impl Strategy<Value = Op> {
    prop_oneof![
        10 => (pick(), local_op()).prop_map(|(d, o)| Op::Local(d, o)),
        5 => (pick(), fate(), proptest::option::of(1usize..6)).prop_map(|(d, f, l)| Op::Sync(d, f, l)),
        1 => pick().prop_map(Op::Reopen),
        2 => (0i64..5_000).prop_map(Op::Advance),
        1 => (pick(), -120_000i64..120_000).prop_map(|(d, s)| Op::Skew(d, s)),
        1 => (pick(), any::<u64>()).prop_map(|(s, seed)| Op::ServerWrite(s, seed)),
        1 => Just(Op::DatasetReset),
    ]
}

pub fn skew() -> impl Strategy<Value = i64> {
    -60_000i64..60_000
}

// ───────────────────────────── values ─────────────────────────────

struct Seed(u64);

impl Seed {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
    fn text(&mut self) -> String {
        ["", "a", "bb", "ünï ✓", "c d"][self.next(5) as usize].to_owned()
    }
    fn key(&mut self) -> String {
        ["V", "a1", "Zz", "3", "0V"][self.next(5) as usize].to_owned()
    }
    fn date(&mut self) -> LocalDate {
        LocalDate::from_ymd(2026, 12, 20)
            .unwrap()
            .add_days(self.next(6) as i32)
    }
    fn ts(&mut self) -> i64 {
        1_700_000_000_000 + self.next(1_000) as i64
    }
    fn reference(&mut self) -> Id {
        id(0x900 + self.next(4) as u128)
    }
    fn bool(&mut self) -> bool {
        self.next(2) == 1
    }
    fn home(&mut self) -> Home {
        Home {
            section: self.reference(),
            key: self.key(),
        }
    }
    fn assignee(&mut self) -> Assignee {
        match self.next(3) {
            0 => Assignee::Unset,
            1 => Assignee::Anyone,
            _ => Assignee::User(self.reference()),
        }
    }
    fn rule(&mut self) -> String {
        [
            "FREQ=DAILY;INTERVAL=1",
            "RRULE:FREQ=WEEKLY;BYDAY=MO,TH",
            "FREQ=MONTHLY;BYMONTHDAY=15",
        ][self.next(3) as usize]
            .to_owned()
    }
    fn nature(&mut self) -> Nature {
        [Nature::Red, Nature::Green, Nature::Unknown][self.next(3) as usize]
    }
}

/// A live (non-tombstone) field of `kind`, from a seed.
pub fn field_for(kind: Kind, seed: u64) -> Field {
    let mut s = Seed(seed);
    match kind {
        Kind::Folder => Field::Folder(match s.next(3) {
            0 => FolderField::Title(s.text()),
            1 => FolderField::Parent(s.bool().then(|| s.reference())),
            _ => FolderField::Key(s.key()),
        }),
        Kind::Project => Field::Project(match s.next(6) {
            0 => ProjectField::Title(s.text()),
            1 => ProjectField::Icon(["", "📦", "✓"][s.next(3) as usize].into()),
            2 => ProjectField::Color(
                [None, Some("teal".into()), Some("#00ff7f".into())][s.next(3) as usize].clone(),
            ),
            3 => ProjectField::Inbox(s.bool()),
            4 => ProjectField::DefaultAssignee(s.bool().then(|| s.reference())),
            _ => ProjectField::Key(s.key()),
        }),
        Kind::Section => Field::Section(match s.next(3) {
            0 => SectionField::Title(s.text()),
            1 => SectionField::Key(s.key()),
            _ => SectionField::Project(s.reference()),
        }),
        Kind::Task => Field::Task(match s.next(8) {
            0 => TaskField::Title(s.text()),
            1 => TaskField::Description(s.text() + "\n" + &s.text()),
            2 => TaskField::State(if s.bool() {
                TaskState::Done
            } else {
                TaskState::Todo
            }),
            3 => TaskField::Nature(s.nature()),
            4 => TaskField::Assignee(s.assignee()),
            5 => TaskField::ToggledAt(s.ts()),
            6 => TaskField::Stash(s.bool().then(|| s.key())),
            _ => TaskField::Template(s.bool().then(|| TemplateLink {
                template: s.reference(),
                date: s.date(),
            })),
        }),
        Kind::Checklist => Field::Checklist(match s.next(4) {
            0 => ChecklistField::Text(s.text()),
            1 => ChecklistField::Done(s.bool()),
            2 => ChecklistField::CheckedAt(s.bool().then(|| s.ts())),
            _ => ChecklistField::Key(s.key()),
        }),
        Kind::Template => Field::Template(match s.next(8) {
            0 => TemplateField::Title(s.text()),
            1 => TemplateField::Description(s.text()),
            2 => TemplateField::Start(s.date()),
            3 => TemplateField::Nature(s.nature()),
            4 => TemplateField::Assignee(s.assignee()),
            5 => TemplateField::Checkpoint(s.date()),
            6 => TemplateField::Rule(s.rule()),
            _ => TemplateField::Home(s.home()),
        }),
    }
}

fn tombstone(kind: Kind) -> Field {
    match kind {
        Kind::Folder => Field::Folder(FolderField::Deleted(true)),
        Kind::Project => Field::Project(ProjectField::Deleted(true)),
        Kind::Section => Field::Section(SectionField::Deleted(true)),
        Kind::Task => Field::Task(TaskField::Deleted(true)),
        Kind::Checklist => Field::Checklist(ChecklistField::Deleted(true)),
        Kind::Template => Field::Template(TemplateField::Deleted(true)),
    }
}

/// A creation's registers: `created_at`, a title-like field, the kind's
/// required registers.
fn creation(kind: Kind, seed: u64) -> Vec<Field> {
    let mut s = Seed(seed);
    let ts = s.ts();
    match kind {
        Kind::Folder => vec![
            Field::Folder(FolderField::CreatedAt(ts)),
            Field::Folder(FolderField::Title(s.text())),
        ],
        Kind::Project => vec![
            Field::Project(ProjectField::CreatedAt(ts)),
            Field::Project(ProjectField::Title(s.text())),
        ],
        Kind::Section => vec![
            Field::Section(SectionField::CreatedAt(ts)),
            Field::Section(SectionField::Project(s.reference())),
        ],
        Kind::Task => vec![
            Field::Task(TaskField::CreatedAt(ts)),
            Field::Task(TaskField::Title(s.text())),
            Field::Task(TaskField::Home(s.home())),
        ],
        Kind::Checklist => vec![
            Field::Checklist(ChecklistField::CreatedAt(ts)),
            Field::Checklist(ChecklistField::Parent(ChecklistParent::Task(s.reference()))),
        ],
        Kind::Template => vec![
            Field::Template(TemplateField::CreatedAt(ts)),
            Field::Template(TemplateField::Home(s.home())),
            Field::Template(TemplateField::Start(s.date())),
            Field::Template(TemplateField::Rule(s.rule())),
        ],
    }
}

/// Recurring instance `n`: the same id, values and stamp on every replica.
pub fn generated_instance(n: u8) -> Vec<Change> {
    let date = LocalDate::from_ymd(2026, 12, 1).unwrap().add_days(n as i32);
    let hlc = Hlc::generated(date);
    let t = id(0xfeed_0000 + n as u128);
    [
        TaskField::CreatedAt(date.utc_midnight_ms()),
        TaskField::Title(format!("every day #{n}")),
        TaskField::Home(Home {
            section: id(0x5ec),
            key: "V1".into(),
        }),
        TaskField::Day(Some(DayPlacement {
            date,
            key: "1".into(),
        })),
        TaskField::Template(Some(TemplateLink {
            template: id(0x7e),
            date,
        })),
    ]
    .into_iter()
    .map(|f| Change {
        id: t,
        field: Field::Task(f),
        hlc,
    })
    .collect()
}

/// Live entities (written, not tombstoned) of a replica, by id.
pub fn live(replica: &SpaceReplica) -> Vec<(Id, Kind)> {
    let ids: BTreeSet<Id> = replica.registers().map(|(id, _)| id).collect();
    ids.into_iter()
        .filter(|id| !replica.is_tombstoned(*id))
        .map(|id| (id, replica.kind_of(id).unwrap()))
        .collect()
}

// ───────────────────────────── the world ─────────────────────────────

pub struct Device {
    /// 0 = alice, 1 = bob.
    pub user: usize,
    pub path: PathBuf,
    pub store: DeviceStore,
    /// What a core would hold in memory.
    pub memory: BTreeMap<SpaceId, SpaceReplica>,
    pub clock: HlcClock,
    pub server_id: String,
    pub dataset_id: String,
    pub skew: i64,
    pub created: u32,
    pub tag: usize,
}

impl Device {
    fn open(user: usize, tag: usize, path: PathBuf, skew: i64) -> Device {
        let store = DeviceStore::open(&path).unwrap();
        let snap = store.load().unwrap();
        Device {
            user,
            path,
            memory: snap
                .spaces
                .into_iter()
                .map(|(s, d)| (s, d.replica))
                .collect(),
            clock: HlcClock::restore(snap.last_hlc),
            server_id: snap.server_id,
            dataset_id: snap.dataset_id,
            store,
            skew,
            created: 0,
            tag,
        }
    }
}

/// A write, the dataset it was made against, and its space.
#[derive(Clone, Debug)]
pub struct Logged {
    pub dataset: String,
    pub space: SpaceId,
    pub change: Change,
}

pub struct World {
    pub dir: tempfile::TempDir,
    pub server_path: PathBuf,
    pub server: ServerStore,
    pub server_clock: HlcClock,
    pub users: [UserId; 2],
    pub shared: SpaceId,
    pub private: SpaceId,
    pub devices: Vec<Device>,
    pub now: i64,
    /// Every write any device or the server made.
    pub log: Vec<Logged>,
    /// `log` as (space, change JSON), to check responses against.
    pub written: HashSet<(SpaceId, String)>,
    /// The database right after setup (users and spaces, no data).
    pub pristine: PathBuf,
    /// Server backups taken so far.
    pub snapshots: Vec<PathBuf>,
    pub swaps: usize,
    pub resends: usize,
    pub dataset_resets: usize,
    pub exports: usize,
}

impl World {
    /// `alice[i]` / `bob[i]` are the clock skews of each user's devices.
    pub fn new(alice: &[i64], bob: &[i64]) -> World {
        let dir = scratch_dir();
        let server_path = dir.path().join("server.db");
        let mut server = ServerStore::open(&server_path).unwrap();
        assert!(!server.begin_serving().unwrap());
        let a = server
            .upsert_user("sub-alice", "alice", "alice@example.com", true)
            .unwrap()
            .id;
        let shared = server.create_space(a, "Shared").unwrap().id;
        let private = server.create_space(a, "Alice").unwrap().id;
        server.invite(shared, "bob", a, START).unwrap();
        let b = server
            .upsert_user("sub-bob", "bob", "bob@example.com", true)
            .unwrap()
            .id;
        let pristine = dir.path().join("pristine.db");
        server.backup_to(&pristine).unwrap();
        let mut devices = Vec::new();
        for (user, skews) in [alice, bob].into_iter().enumerate() {
            for &skew in skews {
                let tag = devices.len();
                let path = dir.path().join(format!("device-{tag}.db"));
                devices.push(Device::open(user, tag, path, skew));
            }
        }
        World {
            dir,
            server_path,
            server,
            server_clock: HlcClock::new(SERVER_NODE),
            users: [a, b],
            shared,
            private,
            devices,
            now: START,
            log: Vec::new(),
            written: HashSet::new(),
            pristine,
            snapshots: Vec::new(),
            swaps: 0,
            resends: 0,
            dataset_resets: 0,
            exports: 0,
        }
    }

    /// The spaces user `u` is a member of.
    pub fn spaces_of(&self, u: usize) -> Vec<SpaceId> {
        let mut v = if u == 0 {
            vec![self.shared, self.private]
        } else {
            vec![self.shared]
        };
        v.sort();
        v
    }

    fn export_dir(&self) -> PathBuf {
        self.dir.path().join("exports")
    }

    pub fn run(&mut self, op: &Op) {
        let n = self.devices.len();
        match op {
            Op::Local(d, o) => self.local(d.index(n), o),
            Op::Sync(d, fate, limit) => self.sync(d.index(n), *fate, limit.unwrap_or(usize::MAX)),
            Op::Reopen(d) => self.reopen(d.index(n)),
            Op::Reset(d) => self.reset(d.index(n)),
            Op::Advance(ms) => self.now += ms,
            Op::Skew(d, s) => self.devices[d.index(n)].skew = *s,
            Op::ServerWrite(s, seed) => self.server_write(*s, *seed),
            Op::Snoop(d) => self.snoop(d.index(n)),
            Op::ServerSnapshot => {
                let path = self
                    .dir
                    .path()
                    .join(format!("snapshot-{}.db", self.snapshots.len()));
                self.server.backup_to(&path).unwrap();
                self.snapshots.push(path);
            }
            Op::ServerRestore(i) => {
                let from = if self.snapshots.is_empty() {
                    self.pristine.clone()
                } else {
                    self.snapshots[i.index(self.snapshots.len())].clone()
                };
                self.swap_server(&from);
            }
            Op::ServerReplace => {
                let from = self.pristine.clone();
                self.swap_server(&from);
            }
            Op::DatasetReset => {
                self.server.reset_dataset().unwrap();
                self.dataset_resets += 1;
            }
        }
    }

    /// Stops the server cleanly and starts one on a copy of `from`. The
    /// copy was taken while serving, so its server id rotates at start.
    fn swap_server(&mut self, from: &std::path::Path) {
        self.server.end_serving().unwrap();
        self.swaps += 1;
        let path = self.dir.path().join(format!("server-{}.db", self.swaps));
        std::fs::copy(from, &path).unwrap();
        let old_id = self.server.server_id().unwrap();
        self.server = ServerStore::open(&path).unwrap();
        self.server_path = path;
        assert!(
            self.server.begin_serving().unwrap(),
            "a copy of a served database"
        );
        assert_ne!(
            self.server.server_id().unwrap(),
            old_id,
            "devices must be able to tell"
        );
        for (u, (sub, name)) in [("sub-alice", "alice"), ("sub-bob", "bob")]
            .into_iter()
            .enumerate()
        {
            let user = self
                .server
                .upsert_user(sub, name, &format!("{name}@example.com"), true)
                .unwrap();
            assert_eq!(user.id, self.users[u]);
        }
    }

    fn local(&mut self, d: usize, op: &LocalOp) {
        let spaces = self.spaces_of(self.devices[d].user);
        let now = self.now;
        let dev = &mut self.devices[d];
        let device_now = now + dev.skew;
        let (space, changes): (SpaceId, Vec<Change>) = match op {
            LocalOp::Create(s, kind, seed) => {
                let space = spaces[s.index(spaces.len())];
                dev.created += 1;
                let new = id(((dev.tag as u128 + 1) << 64) | dev.created as u128);
                let hlc = dev.clock.tick(device_now);
                let changes = creation(*kind, *seed)
                    .into_iter()
                    .map(|field| Change {
                        id: new,
                        field,
                        hlc,
                    })
                    .collect();
                (space, changes)
            }
            LocalOp::Generate(s, n) => (spaces[s.index(spaces.len())], generated_instance(*n)),
            LocalOp::Edit(s, e, seed) | LocalOp::Move(s, e, seed) => {
                let space = spaces[s.index(spaces.len())];
                let empty = SpaceReplica::new(space);
                let replica = dev.memory.get(&space).unwrap_or(&empty);
                let entities = live(replica);
                let is_move = matches!(op, LocalOp::Move(..));
                let candidates: Vec<(Id, Kind)> = entities
                    .into_iter()
                    .filter(|(_, k)| !is_move || *k == Kind::Task)
                    .collect();
                if candidates.is_empty() {
                    return;
                }
                let (target, kind) = candidates[e.index(candidates.len())];
                let field = if is_move {
                    let mut s = Seed(*seed);
                    if s.bool() {
                        Field::Task(TaskField::Home(s.home()))
                    } else {
                        Field::Task(TaskField::Day(s.bool().then(|| DayPlacement {
                            date: s.date(),
                            key: s.key(),
                        })))
                    }
                } else {
                    field_for(kind, *seed)
                };
                let hlc = dev.clock.tick(device_now);
                (
                    space,
                    vec![Change {
                        id: target,
                        field,
                        hlc,
                    }],
                )
            }
            LocalOp::Trash(s, e, trash) => {
                let space = spaces[s.index(spaces.len())];
                let empty = SpaceReplica::new(space);
                let replica = dev.memory.get(&space).unwrap_or(&empty);
                let tasks: Vec<Id> = live(replica)
                    .into_iter()
                    .filter(|(_, k)| *k == Kind::Task)
                    .map(|(id, _)| id)
                    .collect();
                if tasks.is_empty() {
                    return;
                }
                let target = tasks[e.index(tasks.len())];
                let hlc = dev.clock.tick(device_now);
                let at = trash.then_some(device_now);
                (
                    space,
                    vec![Change {
                        id: target,
                        field: Field::Task(TaskField::TrashedAt(at)),
                        hlc,
                    }],
                )
            }
            LocalOp::Delete(s, e) => {
                let space = spaces[s.index(spaces.len())];
                let empty = SpaceReplica::new(space);
                let replica = dev.memory.get(&space).unwrap_or(&empty);
                let entities = live(replica);
                if entities.is_empty() {
                    return;
                }
                let (target, kind) = entities[e.index(entities.len())];
                let hlc = dev.clock.tick(device_now);
                (
                    space,
                    vec![Change {
                        id: target,
                        field: tombstone(kind),
                        hlc,
                    }],
                )
            }
        };
        for c in &changes {
            // What a device writes must pass the server's validation.
            assert_eq!(c.validate(now), Ok(()), "{c:?}");
        }
        dev.memory
            .entry(space)
            .or_insert_with(|| SpaceReplica::new(space))
            .apply_all(&changes);
        dev.store
            .apply_local(space, &changes, dev.clock.last())
            .unwrap();
        // A device that has never synced writes against whatever dataset
        // its first sync finds (tests with dataset resets sync first).
        let dataset = if dev.dataset_id.is_empty() {
            self.server.dataset_id().unwrap()
        } else {
            dev.dataset_id.clone()
        };
        self.record(&dataset, space, changes);
    }

    fn record(&mut self, dataset: &str, space: SpaceId, changes: Vec<Change>) {
        for change in changes {
            self.written
                .insert((space, serde_json::to_string(&change).unwrap()));
            self.log.push(Logged {
                dataset: dataset.to_owned(),
                space,
                change,
            });
        }
    }

    fn server_write(&mut self, s: Pick, seed: u64) {
        let spaces = [self.shared, self.private];
        let space = spaces[s.index(2)];
        let replica = self.server.space_replica(space).unwrap();
        self.server_clock.observe(replica.max_hlc(), self.now);
        let hlc = self.server_clock.tick(self.now);
        let entities = live(&replica);
        let changes: Vec<Change> = if entities.is_empty() || seed.is_multiple_of(3) {
            // A new project, as MCP's create_project would write it.
            let new = id((0x5e << 64) | (self.log.len() as u128 + 1));
            creation(Kind::Project, seed)
                .into_iter()
                .map(|field| Change {
                    id: new,
                    field,
                    hlc,
                })
                .collect()
        } else {
            let (target, kind) = entities[(seed as usize / 3) % entities.len()];
            vec![Change {
                id: target,
                field: field_for(kind, seed),
                hlc,
            }]
        };
        self.server.apply_server_changes(space, &changes).unwrap();
        let dataset = self.server.dataset_id().unwrap();
        self.record(&dataset, space, changes);
    }

    /// A device's user asks for a space they aren't a member of, with a
    /// change: it is refused and nothing leaks.
    fn snoop(&mut self, d: usize) {
        let user = self.devices[d].user;
        let foreign: Vec<SpaceId> = [self.shared, self.private]
            .into_iter()
            .filter(|s| !self.spaces_of(user).contains(s))
            .collect();
        let Some(&space) = foreign.first() else {
            return;
        };
        let before = self.server.log_since(space, 0).unwrap();
        let req = SyncRequest {
            api_version: API_VERSION,
            node: 1,
            server_id: String::new(),
            dataset_id: String::new(),
            spaces: vec![SpaceSyncRequest {
                space,
                cursor: 0,
                changes: vec![Change {
                    id: id(0xbad),
                    field: Field::Task(TaskField::Title("planted".into())),
                    hlc: Hlc {
                        wall_ms: self.now,
                        counter: 0,
                        node: 0xbad,
                    },
                }],
            }],
        };
        let resp = self.server.sync(self.users[user], &req, self.now).unwrap();
        for s in &resp.spaces {
            if s.space == space {
                assert!(s.forbidden && s.changes.is_empty(), "space {space} leaked");
            } else {
                assert!(self.spaces_of(user).contains(&s.space));
            }
        }
        assert_eq!(
            self.server.log_since(space, 0).unwrap(),
            before,
            "a forged write landed"
        );
    }

    /// One sync round trip for device `d`.
    pub fn sync(&mut self, d: usize, fate: Fate, limit: usize) {
        let now = self.now;
        let member = self.spaces_of(self.devices[d].user);
        let user = self.users[self.devices[d].user];
        let export_dir = self.export_dir();
        let dev = &mut self.devices[d];
        let (req, up_to) = dev.store.sync_request(limit).unwrap();
        if let Fate::LostRequest = fate {
            return;
        }
        let resp = self.server.sync(user, &req, now).unwrap();
        for s in &resp.spaces {
            assert!(
                s.forbidden || member.contains(&s.space),
                "device {d} was sent space {} it isn't a member of",
                s.space
            );
            for c in &s.changes {
                let key = (s.space, serde_json::to_string(c).unwrap());
                assert!(
                    self.written.contains(&key),
                    "device {d} received a change nobody wrote to {}: {c:?}",
                    s.space
                );
            }
        }
        assert!(
            resp.spaces.iter().all(|s| !s.forbidden),
            "devices only ask for their spaces"
        );
        if let Fate::LostResponse = fate {
            return;
        }
        let device_now = now + dev.skew;
        for s in &resp.spaces {
            for c in &s.changes {
                dev.clock.observe(c.hlc, device_now);
            }
        }
        let expect_dataset_change =
            iwilldo_sync::dataset_changed(&dev.dataset_id, &resp.dataset_id);
        let expect_server_change =
            !expect_dataset_change && iwilldo_sync::server_changed(&dev.server_id, &resp.server_id);
        let outbox_before = dev.store.outbox(usize::MAX).unwrap().len();
        let out = dev
            .store
            .apply_response(&resp, dev.clock.last(), &export_dir)
            .unwrap();
        assert_eq!(out.dataset_changed, expect_dataset_change);
        assert_eq!(out.server_changed, expect_server_change);
        if out.dataset_changed {
            assert_eq!(
                out.exported.as_ref().map(|e| e.1).unwrap_or(0),
                outbox_before
            );
            if out.exported.is_some() {
                self.exports += 1;
            }
            // The core discards its replica too.
            dev.memory.clear();
        } else {
            assert!(out.exported.is_none());
        }
        for s in &resp.spaces {
            let replica = dev
                .memory
                .entry(s.space)
                .or_insert_with(|| SpaceReplica::new(s.space));
            for c in &s.changes {
                if c.validate_shape().is_ok() {
                    replica.apply(c);
                }
            }
        }
        if let Some(up_to) = up_to {
            dev.store.ack(up_to).unwrap();
        }
        if out.server_changed {
            self.resends += 1;
            let state: usize = dev.memory.values().map(SpaceReplica::len).sum();
            assert_eq!(out.requeued, state, "the whole state is re-queued");
        }
        dev.server_id = resp.server_id.clone();
        dev.dataset_id = resp.dataset_id.clone();
    }

    fn reopen(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        // Close the database before reopening the file.
        dev.store = DeviceStore::open_in_memory().unwrap();
        let mut reopened = Device::open(dev.user, dev.tag, dev.path.clone(), dev.skew);
        reopened.created = dev.created;
        assert_eq!(
            reopened.memory, dev.memory,
            "device {d}: state lost across restart"
        );
        assert_eq!(reopened.server_id, dev.server_id);
        assert_eq!(reopened.dataset_id, dev.dataset_id);
        assert_eq!(reopened.clock.node(), dev.clock.node());
        // The restored clock may lag the in-memory one (ticks that wrote
        // nothing are not persisted) but never re-issues a stamp in use.
        let newest = dev
            .memory
            .values()
            .map(SpaceReplica::max_hlc)
            .max()
            .unwrap_or(Hlc::ZERO);
        let next = reopened.clock.clone().tick(i64::MIN);
        assert!(next > newest, "restored clock is behind the state");
        *dev = reopened;
    }

    fn reset(&mut self, d: usize) {
        let dev = &mut self.devices[d];
        if !dev.store.outbox(1).unwrap().is_empty() {
            return;
        }
        let node = dev.store.load().unwrap().node;
        dev.store.reset().unwrap();
        let snap = dev.store.load().unwrap();
        assert_eq!(snap.node, node);
        assert!(snap.spaces.is_empty());
        assert_eq!(
            (snap.server_id.as_str(), snap.dataset_id.as_str()),
            ("", "")
        );
        dev.memory.clear();
        dev.server_id.clear();
        dev.dataset_id.clear();
    }

    /// Every device syncs once, delivered.
    pub fn sync_all(&mut self) {
        for d in 0..self.devices.len() {
            self.sync(d, Fate::Delivered, usize::MAX);
        }
    }

    /// Every device syncs everything, three times over (a device that sees
    /// a new server id only re-sends in its next round).
    pub fn final_round(&mut self) {
        for _ in 0..3 {
            for d in 0..self.devices.len() {
                self.sync(d, Fate::Delivered, usize::MAX);
            }
        }
    }

    /// Server, every device in memory, every device on disk, a fresh full
    /// pull and the oracle (every write made against the current dataset,
    /// merged) all agree, per space.
    pub fn assert_converged(&self) {
        let dataset = self.server.dataset_id().unwrap();
        for space in [self.shared, self.private] {
            let server = self.server.space_replica(space).unwrap();
            let mut oracle = SpaceReplica::new(space);
            for l in self
                .log
                .iter()
                .filter(|l| l.space == space && l.dataset == dataset)
            {
                oracle.apply(&l.change);
            }
            assert_eq!(
                server, oracle,
                "space {space}: the server lost or invented writes"
            );
            let (seq, log) = self.server.log_since(space, 0).unwrap();
            let mut pulled = SpaceReplica::new(space);
            pulled.apply_all(&log);
            assert_eq!(
                pulled, server,
                "space {space}: a full pull differs from the state"
            );
            for (d, dev) in self.devices.iter().enumerate() {
                let snap = dev.store.load().unwrap();
                if !self.spaces_of(dev.user).contains(&space) {
                    assert!(!dev.memory.contains_key(&space) && !snap.spaces.contains_key(&space));
                    continue;
                }
                assert_eq!(
                    dev.memory.get(&space),
                    Some(&server),
                    "device {d} (memory) diverged in {space}"
                );
                assert_eq!(
                    snap.spaces[&space].replica, server,
                    "device {d} (disk) diverged in {space}"
                );
                assert_eq!(snap.spaces[&space].cursor, seq);
                assert_eq!(snap.outbox_len, 0, "device {d}: outbox not drained");
                assert_eq!(snap.server_id, self.server.server_id().unwrap());
                assert_eq!(snap.dataset_id, dataset);
            }
        }
        let reopened = ServerStore::open(&self.server_path).unwrap();
        for space in [self.shared, self.private] {
            assert_eq!(
                reopened.space_replica(space).unwrap(),
                self.server.space_replica(space).unwrap(),
                "server state lost across restart"
            );
        }
    }
}
