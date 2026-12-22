//! A fake shell that drives the core end to end in tests (Idid's
//! `harness.rs`, adapted): it runs every command, answers `Store` with an
//! in-memory stand-in for `iwilldo_store::DeviceStore`, `Time::Now` with a
//! fixed clock and `Auth` from a script, records fire-and-forget effects
//! (`Platform`, `Widgets`, renders), and parks timers and HTTP for the
//! test to resolve — by hand or with [`FakeServer`], an in-memory sync and
//! management server.
//!
//! Enabled by the `testing` feature (this crate's integration tests turn it
//! on through a dev-dependency on itself). It lives in `src/testing.rs` and
//! is reached as `iwilldo_core::data::testing`.
//!
//! ```ignore
//! use iwilldo_core::data::testing::Shell;
//! let mut shell = Shell::new().with_local_space("Personal").start();
//! let task = shell.create_task("Buy milk");
//! assert_eq!(shell.space().tasks[&task].title, "Buy milk");
//! ```

use std::collections::BTreeMap;

use crux_core::{App, Request};
use crux_http::HttpError;
use crux_http::protocol::{HttpRequest, HttpResponse, HttpResult};
use iwilldo_domain::ops::{self, NewTask};
use iwilldo_domain::{
    AgentProfile, DomainResult, Id, LocalDate, Member, MemberProfile, Role, SpaceData, SpaceId,
    SpaceInfo, UserId, Write,
};
use iwilldo_sync::api::{
    Agent, AgentBody, ApiError, Invite, InviteBody, Me, NewAgent, ProfileBody, SpaceNameBody,
};
use iwilldo_sync::{
    Applied, Change, Hlc, SpaceReplica, SpaceSyncRequest, SpaceSyncResponse, SyncRequest,
    SyncResponse,
};
use serde::Serialize;

use crate::effects::{
    AuthOperation, AuthResult, AuthSession, Effect, PlatformOperation, ResponseOutcome, Snapshot,
    StoreOperation, StoreResult, TimeOperation, TimeResult, WidgetsOperation,
};
use crate::event::{AppEvent, Event, PlatformInfo, PlatformKind};
use crate::view_model::ViewModel;
use crate::{Cmd, IWillDo, Model};

pub use crate::data::keys;

pub const DAY_MS: i64 = iwilldo_domain::DAY_MS;
/// The production server and issuer (the core's defaults).
pub const SERVER: &str = "https://iwilldo.svc.idanreed.com";
pub const ISSUER: &str = "https://auth.idanreed.com/application/o/iwilldo/";
pub const TOKEN_ENDPOINT: &str = "https://auth.idanreed.com/application/o/token/";
/// The node of fixture data written "by another device".
pub const OTHER_NODE: u64 = 99;

/// The fixed "today" of tests: Sunday 2026-12-20.
pub fn test_today() -> LocalDate {
    LocalDate::from_ymd(2026, 12, 20).expect("a valid date")
}

/// Noon UTC on `date`.
pub fn noon(date: LocalDate) -> i64 {
    date.utc_midnight_ms() + DAY_MS / 2
}

/// A deterministic id for fixtures (`n` in the last bytes).
pub fn fixture_id(n: u128) -> Id {
    format!("{:032x}", (0x0190_0000_0000_7000_8000_u128 << 48) | n)
        .parse()
        .expect("a valid uuid")
}

/// The signed-in user of fixtures, and another member.
pub fn me_id() -> UserId {
    fixture_id(0xA1)
}

pub fn partner_id() -> UserId {
    fixture_id(0xB2)
}

pub fn me_profile() -> MemberProfile {
    MemberProfile {
        user: me_id(),
        name: "Idan".to_owned(),
        email: "idan@example.com".to_owned(),
        color: Some("blue".to_owned()),
    }
}

pub fn partner_profile() -> MemberProfile {
    MemberProfile {
        user: partner_id(),
        name: "Noa".to_owned(),
        email: "noa@example.com".to_owned(),
        color: Some("pink".to_owned()),
    }
}

/// A session for the fixture user that expires at `expires_at`.
pub fn session(expires_at: i64) -> AuthSession {
    AuthSession {
        issuer: ISSUER.to_owned(),
        client_id: "iwilldo".to_owned(),
        token_endpoint: TOKEN_ENDPOINT.to_owned(),
        access_token: "access-1".to_owned(),
        refresh_token: "refresh-1".to_owned(),
        expires_at,
        subject: "sub-idan".to_owned(),
        username: "idan".to_owned(),
        email: "idan@example.com".to_owned(),
    }
}

/// An HTTP response with a JSON body.
pub fn json_response(status: u16, body: &impl Serialize) -> HttpResult {
    HttpResult::Ok(HttpResponse {
        status,
        headers: Vec::new(),
        body: serde_json::to_vec(body).expect("serialisable"),
    })
}

/// An HTTP response with an empty body.
pub fn status_response(status: u16) -> HttpResult {
    HttpResult::Ok(HttpResponse {
        status,
        headers: Vec::new(),
        body: Vec::new(),
    })
}

/// An RFC 9110 `Date` header value for `ms` ("Sun, 20 Dec 2026 12:00:00
/// GMT").
pub fn http_date(ms: i64) -> String {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let date = LocalDate::from_utc_ms(ms).expect("a date in range");
    let (y, m, d) = date.ymd();
    let secs = (ms - date.utc_midnight_ms()) / 1000;
    format!(
        "{}, {d:02} {} {y} {:02}:{:02}:{:02} GMT",
        DAYS[date.weekday() as usize],
        MONTHS[m as usize - 1],
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// The request never completed (offline).
pub fn transport_error() -> HttpResult {
    HttpResult::Err(HttpError::Io("network unreachable".to_owned()))
}

// ───────────────────────────── the store ─────────────────────────────

/// An in-memory `iwilldo_store::DeviceStore`: the same rules (merge by the
/// register rules, an outbox with never-reused ids, the dataset and server
/// identity checks, forbidden spaces, the local feed and its reload
/// marker), without SQLite.
#[derive(Clone, Debug)]
pub struct FakeStore {
    pub node: u64,
    pub last_hlc: Hlc,
    pub server_id: String,
    pub dataset_id: String,
    pub spaces: BTreeMap<SpaceId, (u64, SpaceReplica)>,
    pub memberships: Vec<SpaceInfo>,
    pub profiles: Vec<MemberProfile>,
    pub agents: Vec<AgentProfile>,
    /// `(id, space, change)`.
    pub outbox: Vec<(i64, SpaceId, Change)>,
    pub next_outbox_id: i64,
    pub local_seq: u64,
    pub reload_seq: u64,
    /// Every winning register write: `(local_seq, space, change)`.
    pub feed: Vec<(u64, SpaceId, Change)>,
    pub prefs: BTreeMap<String, String>,
    /// Every operation fails (an unusable database).
    pub broken: bool,
    /// Where `ApplyResponse` exports a discarded outbox.
    pub export_dir: String,
    /// The exports written: path and contents.
    pub exports: Vec<(String, Vec<(SpaceId, Change)>)>,
}

impl Default for FakeStore {
    fn default() -> Self {
        FakeStore {
            node: 0x0123_4567_89ab_cdef,
            last_hlc: Hlc::ZERO,
            server_id: String::new(),
            dataset_id: String::new(),
            spaces: BTreeMap::new(),
            memberships: Vec::new(),
            profiles: Vec::new(),
            agents: Vec::new(),
            outbox: Vec::new(),
            next_outbox_id: 1,
            local_seq: 0,
            reload_seq: 0,
            feed: Vec::new(),
            prefs: BTreeMap::new(),
            broken: false,
            export_dir: "/data/files".to_owned(),
            exports: Vec::new(),
        }
    }
}

impl FakeStore {
    pub fn handle(&mut self, op: &StoreOperation) -> StoreResult {
        if self.broken {
            return StoreResult::Error("broken".to_owned());
        }
        match op {
            StoreOperation::Load => StoreResult::Loaded(Box::new(self.snapshot())),
            StoreOperation::ApplyLocal {
                space,
                changes,
                last_hlc,
            } => {
                for change in changes {
                    if let Err(e) = change.validate_shape() {
                        return StoreResult::Error(e.to_string());
                    }
                }
                for change in changes {
                    if self.merge(*space, change) != Applied::Rejected {
                        self.queue(*space, change.clone());
                    }
                }
                self.last_hlc = later(self.last_hlc, *last_hlc);
                StoreResult::Applied(self.local_seq)
            }
            StoreOperation::Outbox { limit } => {
                StoreResult::Outbox(self.outbox.iter().take(*limit).cloned().collect())
            }
            StoreOperation::SyncRequest { limit } => {
                // `DeviceStore::sync_request`: every held space with its
                // stored cursor, plus the oldest `limit` outbox entries.
                let mut spaces: BTreeMap<SpaceId, SpaceSyncRequest> = self
                    .spaces
                    .iter()
                    .map(|(id, (cursor, _))| {
                        (
                            *id,
                            SpaceSyncRequest {
                                space: *id,
                                cursor: *cursor,
                                changes: Vec::new(),
                            },
                        )
                    })
                    .collect();
                let batch: Vec<(i64, SpaceId, Change)> =
                    self.outbox.iter().take(*limit).cloned().collect();
                for (_, space, change) in &batch {
                    spaces
                        .entry(*space)
                        .or_insert_with(|| SpaceSyncRequest {
                            space: *space,
                            cursor: 0,
                            changes: Vec::new(),
                        })
                        .changes
                        .push(change.clone());
                }
                StoreResult::Request(
                    Box::new(SyncRequest {
                        api_version: iwilldo_sync::API_VERSION,
                        node: self.node,
                        server_id: self.server_id.clone(),
                        dataset_id: self.dataset_id.clone(),
                        spaces: spaces.into_values().collect(),
                    }),
                    batch.last().map(|(id, _, _)| *id),
                )
            }
            StoreOperation::Ack { up_to } => {
                self.outbox.retain(|(id, _, _)| id > up_to);
                StoreResult::Done
            }
            StoreOperation::ApplyResponse { response, last_hlc } => {
                StoreResult::Responded(self.apply_response(response, *last_hlc))
            }
            StoreOperation::ChangesSince { local_seq } => {
                let reload = self.reload_seq > *local_seq;
                let changes = if reload {
                    Vec::new()
                } else {
                    // The newest write of each register written since.
                    let mut latest: BTreeMap<(SpaceId, Id, String), (u64, Change)> =
                        BTreeMap::new();
                    for (seq, space, change) in &self.feed {
                        if seq > local_seq {
                            latest.insert(
                                (*space, change.id, change.field.key().as_string()),
                                (*seq, change.clone()),
                            );
                        }
                    }
                    let mut v: Vec<(u64, SpaceId, Change)> = latest
                        .into_iter()
                        .map(|((space, _, _), (seq, c))| (seq, space, c))
                        .collect();
                    v.sort_by_key(|(seq, _, _)| *seq);
                    v.into_iter().map(|(_, s, c)| (s, c)).collect()
                };
                StoreResult::Feed(self.local_seq, changes, reload, self.outbox_items())
            }
            StoreOperation::SetPref { key, value } => {
                self.prefs.insert(key.clone(), value.clone());
                StoreResult::Done
            }
            StoreOperation::Restamp { server_now_ms } => {
                self.restamp(*server_now_ms);
                StoreResult::Loaded(Box::new(self.snapshot()))
            }
            StoreOperation::Reset => {
                self.spaces.clear();
                self.outbox.clear();
                self.server_id.clear();
                self.dataset_id.clear();
                self.memberships.clear();
                self.profiles.clear();
                self.agents.clear();
                self.mark_reload();
                StoreResult::Loaded(Box::new(self.snapshot()))
            }
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let newest = self
            .spaces
            .values()
            .map(|(_, r)| r.max_hlc())
            .max()
            .unwrap_or(Hlc::ZERO);
        let last = later(self.last_hlc, newest);
        Snapshot {
            node: self.node,
            last_hlc: Hlc {
                node: self.node,
                ..last
            },
            server_id: self.server_id.clone(),
            dataset_id: self.dataset_id.clone(),
            spaces: self.spaces.clone(),
            memberships: self.memberships.clone(),
            profiles: self.profiles.clone(),
            agents: self.agents.clone(),
            outbox_len: self.outbox.len(),
            outbox_items: self.outbox_items(),
            local_seq: self.local_seq,
            prefs: self.prefs.clone(),
        }
    }

    /// `DeviceStore::restamp`'s rules: every stamp more than a day ahead of
    /// `server_now_ms` (outbox and registers) gets a fresh one from a clock
    /// reset to it, in order; the clock goes back; a reload point.
    fn restamp(&mut self, server_now_ms: i64) {
        let limit = server_now_ms + iwilldo_sync::MAX_CLOCK_DRIFT_MS;
        let ahead = |h: Hlc| !h.is_generated() && h.wall_ms > limit;
        let registers: Vec<Change> = self
            .spaces
            .values()
            .flat_map(|(_, r)| r.to_changes())
            .collect();
        let mut old: Vec<Hlc> = self
            .outbox
            .iter()
            .map(|(_, _, c)| c.hlc)
            .chain(registers.iter().map(|c| c.hlc))
            .filter(|h| ahead(*h))
            .collect();
        old.sort();
        old.dedup();
        if old.is_empty() {
            return;
        }
        let kept = registers
            .iter()
            .map(|c| c.hlc.wall_ms)
            .filter(|w| *w <= limit)
            .max()
            .unwrap_or(0);
        let base = server_now_ms.max(kept);
        let mut clock = iwilldo_sync::HlcClock::restore(Hlc {
            wall_ms: base,
            counter: 0,
            node: self.node,
        });
        let fresh: BTreeMap<Hlc, Hlc> = old.into_iter().map(|h| (h, clock.tick(base))).collect();
        let restamp = |c: &mut Change| {
            if let Some(new) = fresh.get(&c.hlc) {
                c.hlc = *new;
            }
        };
        for (_, _, change) in &mut self.outbox {
            restamp(change);
        }
        for (space, (_, replica)) in &mut self.spaces {
            let mut changes = replica.to_changes();
            changes.iter_mut().for_each(restamp);
            let mut rebuilt = SpaceReplica::new(*space);
            rebuilt.apply_all(&changes);
            *replica = rebuilt;
        }
        self.last_hlc = clock.last();
        self.mark_reload();
    }

    /// `DeviceStore`'s count of entities with changes in the outbox.
    pub fn outbox_items(&self) -> usize {
        self.outbox
            .iter()
            .map(|(_, space, change)| (*space, change.id))
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    fn mark_reload(&mut self) {
        self.local_seq += 1;
        self.reload_seq = self.local_seq;
    }

    fn merge(&mut self, space: SpaceId, change: &Change) -> Applied {
        let (_, replica) = self
            .spaces
            .entry(space)
            .or_insert_with(|| (0, SpaceReplica::new(space)));
        let applied = replica.apply(change);
        if applied == Applied::Won {
            self.local_seq += 1;
            self.feed.push((self.local_seq, space, change.clone()));
        }
        applied
    }

    fn queue(&mut self, space: SpaceId, change: Change) {
        self.outbox.push((self.next_outbox_id, space, change));
        self.next_outbox_id += 1;
    }

    /// `DeviceStore::apply_response`'s rules.
    fn apply_response(&mut self, response: &SyncResponse, last_hlc: Hlc) -> ResponseOutcome {
        let mut out = ResponseOutcome::default();
        if iwilldo_sync::dataset_changed(&self.dataset_id, &response.dataset_id) {
            if !self.outbox.is_empty() {
                let first = self.outbox.first().map_or(0, |e| e.0);
                let last = self.outbox.last().map_or(0, |e| e.0);
                let path = format!(
                    "{}/iwilldo-unsynced-{}-{first}-{last}.jsonl",
                    self.export_dir, self.dataset_id
                );
                let entries: Vec<(SpaceId, Change)> = self
                    .outbox
                    .iter()
                    .map(|(_, s, c)| (*s, c.clone()))
                    .collect();
                out.exported = Some((path.clone(), entries.len()));
                self.exports.push((path, entries));
            }
            self.spaces.clear();
            self.outbox.clear();
            self.mark_reload();
            out.dataset_changed = true;
        }
        let server_changed = !out.dataset_changed
            && iwilldo_sync::server_changed(&self.server_id, &response.server_id);
        for s in &response.spaces {
            if s.forbidden {
                self.spaces.remove(&s.space);
                self.outbox.retain(|(_, space, _)| *space != s.space);
                out.dropped.push(s.space);
                continue;
            }
            self.spaces
                .entry(s.space)
                .or_insert_with(|| (0, SpaceReplica::new(s.space)));
            for change in &s.changes {
                if change.validate_shape().is_ok() {
                    self.merge(s.space, change);
                }
            }
            if let Some((cursor, _)) = self.spaces.get_mut(&s.space) {
                *cursor = if server_changed { 0 } else { s.cursor };
            }
        }
        if !out.dropped.is_empty() {
            self.mark_reload();
        }
        if server_changed {
            let mut requeue = Vec::new();
            for (space, (cursor, replica)) in &mut self.spaces {
                *cursor = 0;
                for change in replica.to_changes() {
                    requeue.push((*space, change));
                }
            }
            out.requeued = requeue.len();
            for (space, change) in requeue {
                self.queue(space, change);
            }
            out.server_changed = true;
        }
        if !response.server_id.is_empty() {
            self.server_id = response.server_id.clone();
        }
        if !response.dataset_id.is_empty() {
            self.dataset_id = response.dataset_id.clone();
        }
        if (&self.memberships, &self.profiles, &self.agents)
            != (&response.memberships, &response.profiles, &response.agents)
        {
            self.memberships = response.memberships.clone();
            self.profiles = response.profiles.clone();
            self.agents = response.agents.clone();
            self.mark_reload();
        }
        self.last_hlc = later(self.last_hlc, last_hlc);
        out
    }

    /// A space holding `changes`, as if synced from another device (not
    /// queued), with its membership.
    pub fn seed_space(&mut self, info: SpaceInfo, changes: &[Change]) {
        let space = info.id;
        self.memberships.retain(|m| m.id != space);
        self.memberships.push(info);
        let (_, replica) = self
            .spaces
            .entry(space)
            .or_insert_with(|| (0, SpaceReplica::new(space)));
        replica.apply_all(changes);
    }

    pub fn data(&self, space: SpaceId) -> SpaceData {
        self.spaces
            .get(&space)
            .map(|(_, r)| r.materialize())
            .unwrap_or_else(|| SpaceData::new(space))
    }
}

fn later(a: Hlc, b: Hlc) -> Hlc {
    if (b.wall_ms, b.counter) > (a.wall_ms, a.counter) {
        Hlc { node: a.node, ..b }
    } else {
        a
    }
}

/// Stamps writes as another device would have (node [`OTHER_NODE`]).
pub fn stamp(writes: Vec<Write>, wall_ms: i64) -> Vec<Change> {
    writes
        .into_iter()
        .enumerate()
        .map(|(i, w)| {
            Change::stamp(
                w,
                Hlc {
                    wall_ms,
                    counter: i as u32,
                    node: OTHER_NODE,
                },
            )
        })
        .collect()
}

// ───────────────────────────── the shell ─────────────────────────────

pub struct Shell {
    pub app: IWillDo,
    pub model: Model,
    pub now_ms: i64,
    pub utc_offset_ms: i64,
    pub platform: PlatformInfo,
    pub store: FakeStore,
    /// Every Store operation, in the order the core issued them.
    pub store_log: Vec<StoreOperation>,
    /// Park Store operations instead of answering them.
    pub park_store: bool,
    pub parked_store: Vec<Request<StoreOperation>>,
    commands: Vec<Cmd>,
    /// Armed timers: `(millis, request)`.
    pub timers: Vec<(u64, Request<TimeOperation>)>,
    /// HTTP requests waiting for an answer.
    pub http: Vec<Request<HttpRequest>>,
    /// Every HTTP request, answered ones included.
    pub http_log: Vec<HttpRequest>,
    /// What `Auth::Load` answers.
    pub stored_session: Option<AuthSession>,
    /// What `Auth::SignIn` answers.
    pub sign_in_result: AuthResult,
    pub auth_log: Vec<AuthOperation>,
    /// Park `Auth` operations instead of answering them.
    pub park_auth: bool,
    pub parked_auth: Vec<Request<AuthOperation>>,
    pub platform_log: Vec<PlatformOperation>,
    pub widgets_log: Vec<WidgetsOperation>,
    pub renders: usize,
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    /// A desktop shell on a fresh store at noon UTC, 2026-12-20; signed out.
    pub fn new() -> Self {
        Shell {
            app: IWillDo,
            model: Model::default(),
            now_ms: noon(test_today()),
            utc_offset_ms: 0,
            platform: PlatformInfo {
                kind: PlatformKind::Desktop,
                process_node: 0x00ab_cdef_0123_4567,
                files_dir: "/data/files".to_owned(),
                system_dark: false,
                app_version: "0.1.0".to_owned(),
                debug: false,
                capture_only: false,
            },
            store: FakeStore::default(),
            store_log: Vec::new(),
            park_store: false,
            parked_store: Vec::new(),
            commands: Vec::new(),
            timers: Vec::new(),
            http: Vec::new(),
            http_log: Vec::new(),
            stored_session: None,
            sign_in_result: AuthResult::Cancelled,
            auth_log: Vec::new(),
            park_auth: false,
            parked_auth: Vec::new(),
            platform_log: Vec::new(),
            widgets_log: Vec::new(),
            renders: 0,
        }
    }

    pub fn with_kind(mut self, kind: PlatformKind) -> Self {
        self.platform.kind = kind;
        self
    }

    pub fn with_pref(mut self, key: &str, value: &str) -> Self {
        self.store.prefs.insert(key.to_owned(), value.to_owned());
        self
    }

    /// A space this device already holds (as after a sync), owned by the
    /// fixture user, who is known (`keys::ME`); the core creates its inbox
    /// at start. Returns the shell; [`Shell::space_id`] gives the id.
    pub fn with_local_space(self, name: &str) -> Self {
        self.with_space(fixture_id(0x5_0001), name, &[me_profile()])
    }

    /// A space shared by the fixture user (owner) and a partner (member).
    pub fn with_shared_space(self, name: &str) -> Self {
        self.with_space(
            fixture_id(0x5_0002),
            name,
            &[me_profile(), partner_profile()],
        )
    }

    /// A held space with these members (the first is the owner), the
    /// fixture user known.
    pub fn with_space(mut self, id: SpaceId, name: &str, members: &[MemberProfile]) -> Self {
        let info = SpaceInfo {
            id,
            name: name.to_owned(),
            members: members
                .iter()
                .enumerate()
                .map(|(i, p)| Member {
                    user: p.user,
                    role: if i == 0 { Role::Owner } else { Role::Member },
                })
                .collect(),
        };
        self.store.seed_space(info, &[]);
        for p in members {
            if !self.store.profiles.iter().any(|q| q.user == p.user) {
                self.store.profiles.push(p.clone());
            }
        }
        self.store.server_id = "server-1".to_owned();
        self.store.dataset_id = "dataset-1".to_owned();
        self.with_pref(keys::ME, &me_id().to_string())
    }

    /// Seeds changes into a held space, as synced from another device.
    pub fn with_changes(mut self, space: SpaceId, changes: &[Change]) -> Self {
        if let Some((_, replica)) = self.store.spaces.get_mut(&space) {
            replica.apply_all(changes);
        }
        self
    }

    /// A stored session valid for an hour.
    pub fn signed_in(mut self) -> Self {
        self.stored_session = Some(session(self.now_ms + 3_600_000));
        self
    }

    /// `App(Start)`, with everything that follows settled.
    pub fn start(mut self) -> Self {
        let platform = self.platform.clone();
        self.send(Event::App(AppEvent::Start { platform }));
        self
    }

    /// `Start` and the `Foreground` a mobile shell sends right after.
    pub fn launch(mut self) -> Self {
        let platform = self.platform.clone();
        self.send_together(vec![
            Event::App(AppEvent::Start { platform }),
            Event::App(AppEvent::Foreground),
        ]);
        self
    }

    pub fn send(&mut self, event: Event) {
        let command = self.app.update(event, &mut self.model);
        self.commands.push(command);
        self.settle();
    }

    /// Sends every event before running any command: they all arrive
    /// before the first effect is answered.
    pub fn send_together(&mut self, events: Vec<Event>) {
        for event in events {
            let command = self.app.update(event, &mut self.model);
            self.commands.push(command);
        }
        self.settle();
    }

    /// Runs a command the test built (e.g. from `data::commit`), settled.
    pub fn run(&mut self, command: Cmd) {
        self.commands.push(command);
        self.settle();
    }

    pub fn view(&self) -> ViewModel {
        self.app.view(&self.model)
    }

    /// Runs every command until nothing but parked requests remain.
    pub fn settle(&mut self) {
        for _ in 0..100_000 {
            let mut effects = Vec::new();
            let mut events = Vec::new();
            for command in &mut self.commands {
                effects.extend(command.effects());
                events.extend(command.events());
            }
            self.commands.retain_mut(|c| !c.is_done());
            if effects.is_empty() && events.is_empty() {
                return;
            }
            for effect in effects {
                self.handle(effect);
            }
            for event in events {
                let command = self.app.update(event, &mut self.model);
                self.commands.push(command);
            }
        }
        panic!("the core did not settle");
    }

    fn handle(&mut self, effect: Effect) {
        match effect {
            Effect::Render(_) => self.renders += 1,
            Effect::Store(mut request) => {
                self.store_log.push(request.operation.clone());
                if self.park_store {
                    self.parked_store.push(request);
                    return;
                }
                let output = self.store.handle(&request.operation);
                request.resolve(output).expect("store request resolves");
            }
            Effect::Time(mut request) => match request.operation {
                TimeOperation::Now => request
                    .resolve(TimeResult::Now {
                        epoch_ms: self.now_ms,
                        utc_offset_ms: self.utc_offset_ms,
                    })
                    .expect("time request resolves"),
                TimeOperation::After { millis } => self.timers.push((millis, request)),
            },
            Effect::Http(request) => {
                self.http_log.push(request.operation.clone());
                self.http.push(request);
            }
            Effect::Auth(mut request) => {
                self.auth_log.push(request.operation.clone());
                if self.park_auth {
                    self.parked_auth.push(request);
                    return;
                }
                let output = self.auth_answer(&request.operation);
                request.resolve(output).expect("auth request resolves");
            }
            Effect::Platform(request) => self.platform_log.push(request.operation),
            Effect::Widgets(request) => self.widgets_log.push(request.operation),
        }
    }

    fn auth_answer(&mut self, op: &AuthOperation) -> AuthResult {
        match op {
            AuthOperation::Load => match &self.stored_session {
                Some(session) => AuthResult::Session {
                    session: session.clone(),
                },
                None => AuthResult::None,
            },
            AuthOperation::SignIn { .. } => {
                if let AuthResult::Session { session } = &self.sign_in_result {
                    self.stored_session = Some(session.clone());
                }
                self.sign_in_result.clone()
            }
            AuthOperation::Store { session } => {
                self.stored_session = Some(session.clone());
                AuthResult::Done
            }
            AuthOperation::SignOut => {
                self.stored_session = None;
                AuthResult::Done
            }
        }
    }

    /// Answers every parked Store request (in order), then settles.
    pub fn resolve_store(&mut self) {
        self.park_store = false;
        for mut request in std::mem::take(&mut self.parked_store) {
            let output = self.store.handle(&request.operation);
            request.resolve(output).expect("store request resolves");
        }
        self.settle();
    }

    /// Answers every parked Auth request, then settles.
    pub fn resolve_auth(&mut self) {
        self.park_auth = false;
        for mut request in std::mem::take(&mut self.parked_auth) {
            let output = self.auth_answer(&request.operation);
            request.resolve(output).expect("auth request resolves");
        }
        self.settle();
    }

    /// Fires every pending timer (all elapse), then settles.
    pub fn fire_timers(&mut self) {
        for (_, mut request) in std::mem::take(&mut self.timers) {
            request
                .resolve(TimeResult::Elapsed)
                .expect("timer resolves");
        }
        self.settle();
    }

    /// Fires the pending timers of exactly this duration, then settles.
    pub fn fire_timers_of(&mut self, millis: u64) {
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.timers)
            .into_iter()
            .partition(|(m, _)| *m == millis);
        self.timers = rest;
        for (_, mut request) in due {
            request
                .resolve(TimeResult::Elapsed)
                .expect("timer resolves");
        }
        self.settle();
    }

    /// The durations of the armed timers.
    pub fn timer_millis(&self) -> Vec<u64> {
        self.timers.iter().map(|(m, _)| *m).collect()
    }

    /// Answers every parked HTTP request with `respond`, then settles.
    pub fn resolve_http(&mut self, mut respond: impl FnMut(&HttpRequest) -> HttpResult) {
        for mut request in std::mem::take(&mut self.http) {
            let output = respond(&request.operation);
            request.resolve(output).expect("http request resolves");
        }
        self.settle();
    }

    /// Answers parked requests with `server` until none are left.
    pub fn serve(&mut self, server: &mut FakeServer) {
        for _ in 0..1_000 {
            if self.http.is_empty() {
                return;
            }
            server.now_ms = self.now_ms + server.clock_offset_ms;
            self.resolve_http(|r| server.handle(r));
        }
        panic!("the core kept requesting");
    }

    /// Drops the parked HTTP requests (the responses are lost).
    pub fn lose_http(&mut self) -> Vec<HttpRequest> {
        std::mem::take(&mut self.http)
            .into_iter()
            .map(|r| r.operation)
            .collect()
    }

    // ── queries ──

    pub fn space_id(&self) -> SpaceId {
        crate::data::space_id(&self.model).expect("a current space")
    }

    pub fn space(&self) -> &SpaceData {
        crate::data::space(&self.model).expect("a current space")
    }

    pub fn toast(&self) -> Option<String> {
        crate::data::toast_vm(&self.model).map(|t| t.message)
    }

    pub fn undo_depth(&self) -> (usize, usize) {
        (
            self.model.data.history.undo_len(),
            self.model.data.history.redo_len(),
        )
    }

    // ── edits through the seam ──

    /// `data::commit` with this operation, settled.
    pub fn commit<T>(
        &mut self,
        label: Option<&str>,
        op: impl FnOnce(&SpaceData, &mut iwilldo_domain::ops::Ctx) -> DomainResult<(T, Vec<Write>)>,
    ) -> Option<T> {
        let (value, command) = crate::data::commit(&mut self.model, label.map(str::to_owned), op);
        let after = crate::data::after_update(&mut self.model);
        self.run(command.and(after));
        value
    }

    /// A todo task in the inbox.
    pub fn create_task(&mut self, title: &str) -> Id {
        let new = NewTask {
            title: title.to_owned(),
            ..NewTask::default()
        };
        self.commit(None, |data, ctx| {
            ops::create_task(data, ctx, new).map(|c| (c.id, c.writes))
        })
        .expect("the task is created")
    }

    /// `data::undo`, settled.
    pub fn undo(&mut self) {
        let command = crate::data::undo(&mut self.model);
        let after = crate::data::after_update(&mut self.model);
        self.run(command.and(after));
    }

    /// `data::redo`, settled.
    pub fn redo(&mut self) {
        let command = crate::data::redo(&mut self.model);
        let after = crate::data::after_update(&mut self.model);
        self.run(command.and(after));
    }
}

// ───────────────────────────── the server ─────────────────────────────

/// One space on the fake server.
#[derive(Clone, Debug)]
pub struct ServerSpace {
    pub info: SpaceInfo,
    pub replica: SpaceReplica,
    /// Winning changes in order; a cursor is a position in it.
    pub log: Vec<Change>,
}

/// An in-memory server: `/api/v1/sync` (LWW merge, per-space logs,
/// memberships, forbidden spaces, server and dataset ids), the management
/// API and the token endpoint. Tokens map to users.
#[derive(Clone, Debug)]
pub struct FakeServer {
    pub server_id: String,
    pub dataset_id: String,
    pub spaces: BTreeMap<SpaceId, ServerSpace>,
    pub profiles: Vec<MemberProfile>,
    pub usernames: BTreeMap<UserId, String>,
    /// Access token → user.
    pub tokens: BTreeMap<String, UserId>,
    /// What the token endpoint answers a refresh with.
    pub refresh: Option<HttpResult>,
    pub agents: Vec<(UserId, Agent)>,
    pub invites: Vec<Invite>,
    pub now_ms: i64,
    /// Every sync request.
    pub syncs: Vec<SyncRequest>,
    /// Answers for the next requests, before the normal handling.
    pub script: Vec<HttpResult>,
    /// How far the server's clock is ahead of the shell's ([`Shell::serve`]
    /// sets `now_ms` from the shell's clock plus this).
    pub clock_offset_ms: i64,
    next_id: u128,
}

impl FakeServer {
    /// A server knowing the fixture user (token `access-1`) and the
    /// partner (token `partner-1`), with no spaces.
    pub fn new(now_ms: i64) -> FakeServer {
        FakeServer {
            server_id: "server-1".to_owned(),
            dataset_id: "dataset-1".to_owned(),
            spaces: BTreeMap::new(),
            profiles: vec![me_profile(), partner_profile()],
            usernames: BTreeMap::from([
                (me_id(), "idan".to_owned()),
                (partner_id(), "noa".to_owned()),
            ]),
            tokens: BTreeMap::from([
                ("access-1".to_owned(), me_id()),
                ("partner-1".to_owned(), partner_id()),
            ]),
            refresh: Some(json_response(
                200,
                &serde_json::json!({
                    "access_token": "access-1",
                    "refresh_token": "refresh-2",
                    "expires_in": 300
                }),
            )),
            agents: Vec::new(),
            invites: Vec::new(),
            now_ms,
            syncs: Vec::new(),
            script: Vec::new(),
            clock_offset_ms: 0,
            next_id: 0x9000,
        }
    }

    /// A space with these members (the first owns it).
    pub fn add_space(&mut self, id: SpaceId, name: &str, members: &[UserId]) {
        self.spaces.insert(
            id,
            ServerSpace {
                info: SpaceInfo {
                    id,
                    name: name.to_owned(),
                    members: members
                        .iter()
                        .enumerate()
                        .map(|(i, u)| Member {
                            user: *u,
                            role: if i == 0 { Role::Owner } else { Role::Member },
                        })
                        .collect(),
                },
                replica: SpaceReplica::new(id),
                log: Vec::new(),
            },
        );
    }

    /// Writes changes as another device or a server job would.
    pub fn write(&mut self, space: SpaceId, changes: &[Change]) {
        let s = self.spaces.get_mut(&space).expect("a server space");
        for change in changes {
            if s.replica.apply(change) == Applied::Won {
                s.log.push(change.clone());
            }
        }
    }

    pub fn data(&self, space: SpaceId) -> SpaceData {
        self.spaces[&space].replica.materialize()
    }

    fn fresh_id(&mut self) -> Id {
        self.next_id += 1;
        fixture_id(self.next_id)
    }

    fn user_of(&self, req: &HttpRequest) -> Option<UserId> {
        let auth = req
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("authorization"))?;
        let token = auth.value.strip_prefix("Bearer ")?;
        self.tokens.get(token).copied()
    }

    fn me(&self, user: UserId) -> Me {
        Me {
            profile: self
                .profiles
                .iter()
                .find(|p| p.user == user)
                .cloned()
                .unwrap_or(MemberProfile {
                    user,
                    name: String::new(),
                    email: String::new(),
                    color: None,
                }),
            username: self.usernames.get(&user).cloned().unwrap_or_default(),
        }
    }

    fn error(status: u16, message: &str) -> HttpResult {
        json_response(
            status,
            &ApiError {
                code: "error".to_owned(),
                message: message.to_owned(),
            },
        )
    }

    pub fn handle(&mut self, req: &HttpRequest) -> HttpResult {
        if !self.script.is_empty() {
            return self.script.remove(0);
        }
        if req.url == TOKEN_ENDPOINT {
            return self.refresh.clone().expect("a refresh answer");
        }
        let Some(path) = req.url.strip_prefix(SERVER) else {
            return transport_error();
        };
        let Some(user) = self.user_of(req) else {
            return status_response(401);
        };
        let path = path.to_owned();
        let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (req.method.as_str(), segments.as_slice()) {
            ("POST", ["api", "v1", "sync"]) => self.sync(user, &req.body),
            ("GET", ["api", "v1", "me"]) => json_response(200, &self.me(user)),
            ("PUT", ["api", "v1", "me", "profile"]) => {
                let body: ProfileBody = serde_json::from_slice(&req.body).expect("a ProfileBody");
                if let Some(p) = self.profiles.iter_mut().find(|p| p.user == user) {
                    p.name = body.name;
                    p.color = body.color;
                }
                json_response(200, &self.me(user))
            }
            ("POST", ["api", "v1", "spaces"]) => {
                let body: SpaceNameBody =
                    serde_json::from_slice(&req.body).expect("a SpaceNameBody");
                let id = self.fresh_id();
                self.add_space(id, &body.name, &[user]);
                json_response(201, &self.spaces[&id].info)
            }
            ("PATCH", ["api", "v1", "spaces", space]) => {
                let body: SpaceNameBody =
                    serde_json::from_slice(&req.body).expect("a SpaceNameBody");
                match self.owned(space, user) {
                    Some(id) => {
                        let s = self.spaces.get_mut(&id).expect("owned");
                        s.info.name = body.name;
                        json_response(200, &s.info)
                    }
                    None => Self::error(403, "Only the owner can rename the space"),
                }
            }
            ("DELETE", ["api", "v1", "spaces", space]) => match self.owned(space, user) {
                Some(id) => {
                    self.spaces.remove(&id);
                    status_response(204)
                }
                None => Self::error(403, "Only the owner can delete the space"),
            },
            ("GET", ["api", "v1", "spaces", space, "invites"]) => {
                let Ok(id) = space.parse::<SpaceId>() else {
                    return Self::error(404, "Space not found");
                };
                let list: Vec<&Invite> = self.invites.iter().filter(|i| i.space == id).collect();
                json_response(200, &list)
            }
            ("POST", ["api", "v1", "spaces", space, "invites"]) => match self.owned(space, user) {
                Some(id) => {
                    let body: InviteBody =
                        serde_json::from_slice(&req.body).expect("an InviteBody");
                    let invite = Invite {
                        space: id,
                        username: body.username,
                        created_at: self.now_ms,
                    };
                    self.invites.push(invite.clone());
                    json_response(201, &invite)
                }
                None => Self::error(403, "Only the owner can invite"),
            },
            ("DELETE", ["api", "v1", "spaces", space, "invites", username]) => {
                match self.owned(space, user) {
                    Some(id) => {
                        self.invites
                            .retain(|i| !(i.space == id && i.username == *username));
                        status_response(204)
                    }
                    None => Self::error(403, "Only the owner can cancel invites"),
                }
            }
            ("DELETE", ["api", "v1", "spaces", space, "members", member]) => {
                match (self.owned(space, user), member.parse::<UserId>()) {
                    (Some(id), Ok(member)) if member != user => {
                        let s = self.spaces.get_mut(&id).expect("owned");
                        s.info.members.retain(|m| m.user != member);
                        status_response(204)
                    }
                    _ => Self::error(403, "Only the owner can remove members"),
                }
            }
            ("GET", ["api", "v1", "agents"]) => {
                let list: Vec<&Agent> = self
                    .agents
                    .iter()
                    .filter(|(u, _)| *u == user)
                    .map(|(_, a)| a)
                    .collect();
                json_response(200, &list)
            }
            ("POST", ["api", "v1", "agents"]) => {
                let body: AgentBody = serde_json::from_slice(&req.body).expect("an AgentBody");
                let agent = Agent {
                    id: self.fresh_id(),
                    name: body.name,
                    created_at: self.now_ms,
                };
                self.agents.push((user, agent.clone()));
                json_response(
                    201,
                    &NewAgent {
                        token: format!("iwd_secret_{}", self.agents.len()),
                        agent,
                    },
                )
            }
            ("DELETE", ["api", "v1", "agents", agent]) => {
                let before = self.agents.len();
                self.agents
                    .retain(|(u, a)| !(*u == user && a.id.to_string() == *agent));
                if self.agents.len() == before {
                    Self::error(404, "Agent not found")
                } else {
                    status_response(204)
                }
            }
            _ => Self::error(404, "Not found"),
        }
    }

    fn owned(&self, space: &str, user: UserId) -> Option<SpaceId> {
        let id = space.parse::<SpaceId>().ok()?;
        let s = self.spaces.get(&id)?;
        s.info
            .members
            .iter()
            .any(|m| m.user == user && m.role == Role::Owner)
            .then_some(id)
    }

    fn sync(&mut self, user: UserId, body: &[u8]) -> HttpResult {
        let request: SyncRequest = serde_json::from_slice(body).expect("a SyncRequest body");
        assert_eq!(request.api_version, iwilldo_sync::API_VERSION);
        let changes = || request.spaces.iter().flat_map(|s| &s.changes);
        if changes().any(|c| c.drifted(self.now_ms)) {
            return json_response(
                400,
                &iwilldo_sync::api::ClockDrift {
                    code: iwilldo_sync::api::CLOCK_DRIFT.to_owned(),
                    message: "stamped more than a day ahead".to_owned(),
                    server_time: self.now_ms,
                },
            );
        }
        if changes().any(|c| c.validate(self.now_ms).is_err()) {
            return Self::error(400, "invalid change");
        }
        self.syncs.push(request.clone());
        // The server's identity rules (docs/sync.md): a request for another
        // database is served from 0; one for a replaced dataset isn't
        // merged at all (its changes belong to the replaced data).
        let foreign_server = !request.server_id.is_empty() && request.server_id != self.server_id;
        let foreign_dataset =
            !request.dataset_id.is_empty() && request.dataset_id != self.dataset_id;
        let member_of = |s: &ServerSpace| s.info.members.iter().any(|m| m.user == user);
        let mut cursors: BTreeMap<SpaceId, u64> = BTreeMap::new();
        let mut forbidden = Vec::new();
        for space in &request.spaces {
            match self.spaces.get_mut(&space.space) {
                Some(s) if s.info.members.iter().any(|m| m.user == user) => {
                    if !foreign_dataset {
                        for change in &space.changes {
                            if s.replica.apply(change) == Applied::Won {
                                s.log.push(change.clone());
                            }
                        }
                    }
                    if !foreign_server && !foreign_dataset {
                        cursors.insert(space.space, space.cursor);
                    }
                }
                _ => forbidden.push(space.space),
            }
        }
        let mut spaces: Vec<SpaceSyncResponse> = Vec::new();
        for (id, s) in &self.spaces {
            if !member_of(s) {
                continue;
            }
            let cursor = cursors.get(id).copied().unwrap_or(0) as usize;
            spaces.push(SpaceSyncResponse {
                space: *id,
                cursor: s.log.len() as u64,
                changes: s.log[cursor.min(s.log.len())..].to_vec(),
                forbidden: false,
            });
        }
        for id in forbidden {
            spaces.push(SpaceSyncResponse {
                space: id,
                cursor: 0,
                changes: Vec::new(),
                forbidden: true,
            });
        }
        let memberships: Vec<SpaceInfo> = self
            .spaces
            .values()
            .filter(|s| member_of(s))
            .map(|s| s.info.clone())
            .collect();
        let users: Vec<UserId> = memberships
            .iter()
            .flat_map(|m| m.members.iter().map(|x| x.user))
            .chain([user])
            .collect();
        let profiles = self
            .profiles
            .iter()
            .filter(|p| users.contains(&p.user))
            .cloned()
            .collect();
        let mut answer = json_response(
            200,
            &SyncResponse {
                server_id: self.server_id.clone(),
                dataset_id: self.dataset_id.clone(),
                spaces,
                memberships,
                profiles,
                agents: Vec::new(),
            },
        );
        if let HttpResult::Ok(response) = &mut answer {
            response.headers.push(crux_http::protocol::HttpHeader {
                name: "date".to_owned(),
                value: http_date(self.now_ms),
            });
        }
        answer
    }
}
