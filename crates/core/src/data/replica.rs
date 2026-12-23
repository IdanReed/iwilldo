//! The device's replica in memory (ADR 0003 §Model): per space its
//! registers (`SpaceReplica`), the materialised `SpaceData` and the search
//! index; the HLC; cursors and server identities; server-owned data.
//!
//! Every local edit is one batch: domain writes → one HLC tick → changes,
//! validated (`Change::validate`) → applied to the replica, `SpaceData` and
//! the search index → `Store::ApplyLocal`. Remote changes (sync responses,
//! the shared replica's feed) are filtered with `validate_shape`, observed
//! by the HLC and merged the same way; only the changes that win touch
//! `SpaceData`, so it always equals `SpaceReplica::materialize`.

use std::collections::{BTreeMap, BTreeSet};

use crux_core::Command;
use iwilldo_domain::ops::Ctx;
use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{
    AgentProfile, DomainResult, FieldKey, Id, IdSource, Kind, MemberProfile, SpaceData, SpaceId,
    SpaceInfo, Write, ops, recurrence,
};
use iwilldo_sync::{Applied, Change, Hlc, HlcClock, SpaceReplica};

use super::cmd;
use super::{DataInternal, keys, strings, sync, undo};
use crate::effects::{Snapshot, StoreOperation, StoreResult};
use crate::{Cmd, Model};

/// One space as the device holds it.
#[derive(Debug)]
pub(crate) struct SpaceState {
    pub cursor: u64,
    pub replica: SpaceReplica,
    pub data: SpaceData,
    pub search: SearchIndex,
}

impl SpaceState {
    pub fn new(space: SpaceId) -> SpaceState {
        SpaceState {
            cursor: 0,
            replica: SpaceReplica::new(space),
            data: SpaceData::new(space),
            search: SearchIndex::default(),
        }
    }
}

/// Where new ids come from: uuidv7 from the batch's time, an 18-bit
/// sequence and the process's node (each desktop process sharing the
/// replica mints its own), so ids are unique without a random source.
#[derive(Debug, Default)]
pub(crate) struct IdState {
    last_ms: i64,
    seq: u32,
}

const SEQ_LIMIT: u32 = 1 << 18;

impl IdState {
    pub fn next(&mut self, now_ms: i64, node: u64) -> Id {
        if now_ms > self.last_ms {
            self.last_ms = now_ms;
            self.seq = 0;
        } else {
            self.seq += 1;
            if self.seq >= SEQ_LIMIT {
                self.last_ms += 1;
                self.seq = 0;
            }
        }
        let s = self.seq;
        let n = node.to_be_bytes();
        let unique = [
            ((s >> 14) & 0x0f) as u8,
            ((s >> 6) & 0xff) as u8,
            (s & 0x3f) as u8,
            n[1],
            n[2],
            n[3],
            n[4],
            n[5],
            n[6],
            n[7],
        ];
        Id::v7(self.last_ms.max(0) as u64, unique)
    }
}

pub(crate) struct IdGen<'a> {
    state: &'a mut IdState,
    now_ms: i64,
    node: u64,
}

impl<'a> IdGen<'a> {
    pub fn new(state: &'a mut IdState, now_ms: i64, node: u64) -> IdGen<'a> {
        IdGen {
            state,
            now_ms,
            node,
        }
    }
}

impl IdSource for IdGen<'_> {
    fn next_id(&mut self) -> Id {
        self.state.next(self.now_ms, self.node)
    }
}

#[derive(Debug)]
pub(crate) struct Replica {
    /// A load answered (or failed: then `persisted` is false).
    pub loaded: bool,
    /// The store works; without it the core runs in memory only.
    pub persisted: bool,
    /// Bumped by every install: replies addressed to an older replica are
    /// dropped.
    pub epoch: u64,
    /// This process's node (new ids; HLC stamps use the install's node,
    /// which the clock holds).
    pub process_node: u64,
    pub hlc: HlcClock,
    pub server_id: String,
    pub dataset_id: String,
    pub spaces: BTreeMap<SpaceId, SpaceState>,
    pub memberships: Vec<SpaceInfo>,
    pub profiles: Vec<MemberProfile>,
    pub agents: Vec<AgentProfile>,
    pub outbox_len: usize,
    /// Entities with changes in the outbox, as the store last counted them
    /// (the pending count users see: one capture is one).
    pub outbox_items: usize,
    pub local_seq: u64,
    pub ids: IdState,
    /// Bumped by every change to the data (view caches compare it).
    pub version: u64,
    /// Added to the wall clock for HLC stamps: the server's time minus this
    /// device's, learned when the server refused stamps as more than a day
    /// ahead (`clock_drift`), so a fast clock stops stamping the future
    /// (review M1 #2). 0 until then; kept across reloads.
    pub hlc_offset_ms: i64,
}

impl Default for Replica {
    fn default() -> Self {
        Replica {
            loaded: false,
            persisted: false,
            epoch: 0,
            process_node: 0,
            hlc: HlcClock::new(0),
            server_id: String::new(),
            dataset_id: String::new(),
            spaces: BTreeMap::new(),
            memberships: Vec::new(),
            profiles: Vec::new(),
            agents: Vec::new(),
            outbox_len: 0,
            outbox_items: 0,
            local_seq: 0,
            ids: IdState::default(),
            version: 0,
            hlc_offset_ms: 0,
        }
    }
}

/// What applying a batch did.
#[derive(Debug, Default)]
pub(crate) struct Touched {
    /// Changes the store queues (all but rejected ones).
    pub queued: usize,
    pub won: usize,
    pub templates: bool,
}

impl Replica {
    pub fn install(&mut self, snapshot: Snapshot, process_node: u64) {
        let node = if snapshot.node != 0 {
            snapshot.node
        } else {
            process_node.max(1)
        };
        let mut hlc = HlcClock::restore(Hlc {
            node,
            ..snapshot.last_hlc
        });
        let mut spaces = BTreeMap::new();
        for (id, (cursor, replica)) in snapshot.spaces {
            let newest = replica.max_hlc();
            if newest > hlc.last() {
                hlc.observe(newest, 0);
            }
            let data = replica.materialize();
            spaces.insert(
                id,
                SpaceState {
                    cursor,
                    replica,
                    data,
                    // Built below.
                    search: SearchIndex::default(),
                },
            );
        }
        *self = Replica {
            loaded: true,
            persisted: true,
            epoch: self.epoch + 1,
            process_node: if process_node != 0 {
                process_node
            } else {
                node
            },
            hlc,
            server_id: snapshot.server_id,
            dataset_id: snapshot.dataset_id,
            spaces,
            memberships: snapshot.memberships,
            profiles: snapshot.profiles,
            agents: snapshot.agents,
            outbox_len: snapshot.outbox_len,
            outbox_items: snapshot.outbox_items,
            local_seq: snapshot.local_seq,
            ids: std::mem::take(&mut self.ids),
            version: self.version + 1,
            hlc_offset_ms: self.hlc_offset_ms,
        };
        self.refresh_server_owned();
        for space in self.spaces.values_mut() {
            space.search = SearchIndex::build(&space.data);
        }
    }

    /// An unusable database: an empty replica in memory only.
    pub fn install_unpersisted(&mut self, process_node: u64) {
        let node = process_node.max(1);
        *self = Replica {
            loaded: true,
            persisted: false,
            epoch: self.epoch + 1,
            process_node: node,
            hlc: HlcClock::new(node),
            ids: std::mem::take(&mut self.ids),
            version: self.version + 1,
            hlc_offset_ms: self.hlc_offset_ms,
            ..Replica::default()
        };
    }

    /// The wall clock HLC stamps follow: `now_ms` corrected by what the
    /// server said about this device's clock.
    pub fn hlc_now(&self, now_ms: i64) -> i64 {
        now_ms.saturating_add(self.hlc_offset_ms)
    }

    /// The clock a local batch is checked against: the corrected wall clock,
    /// or the newest stamp observed if that is later. Only the server's
    /// clock can say a stamp is too far ahead; against this device's own
    /// clock the check could only fail after observing a peer ahead of it
    /// (a device clock days slow could then commit nothing; review M2 #5).
    fn check_ms(&self, now_ms: i64) -> i64 {
        self.hlc_now(now_ms).max(self.hlc.last().wall_ms)
    }

    pub fn space_ids(&self) -> Vec<SpaceId> {
        self.spaces.keys().copied().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.spaces.values().all(|s| s.replica.is_empty())
    }

    pub fn fresh_id(&mut self, now_ms: i64) -> Id {
        self.ids.next(now_ms, self.process_node)
    }

    /// Copies the server-owned data (name, members, profiles, agents) into
    /// every space's `SpaceData`.
    pub fn refresh_server_owned(&mut self) {
        for (id, space) in &mut self.spaces {
            let info = self.memberships.iter().find(|m| m.id == *id);
            space.data.name = info.map(|i| i.name.clone()).unwrap_or_default();
            space.data.members = info.map(|i| i.members.clone()).unwrap_or_default();
            space.data.profiles = self.profiles.clone();
            space.data.agents = self.agents.clone();
        }
        self.version += 1;
    }

    /// The space holding `task`: `prefer` if it does, else any.
    pub fn space_of_task(&self, task: Id, prefer: Option<SpaceId>) -> Option<SpaceId> {
        if let Some(p) = prefer
            && self
                .spaces
                .get(&p)
                .is_some_and(|s| s.data.tasks.contains_key(&task))
        {
            return Some(p);
        }
        self.spaces
            .iter()
            .find(|(_, s)| s.data.tasks.contains_key(&task))
            .map(|(id, _)| *id)
    }

    /// Merges stamped changes into a space (created if missing): the
    /// replica decides what wins, and only winners reach `SpaceData`.
    pub fn apply_changes(&mut self, space: SpaceId, changes: &[Change]) -> Touched {
        let state = self
            .spaces
            .entry(space)
            .or_insert_with(|| SpaceState::new(space));
        let mut touched = Touched::default();
        let mut won = Vec::new();
        for change in changes {
            match state.replica.apply(change) {
                Applied::Won => {
                    touched.queued += 1;
                    won.push(change.write());
                }
                Applied::Lost => touched.queued += 1,
                Applied::Rejected => {}
            }
        }
        if won.is_empty() {
            return touched;
        }
        touched.won = won.len();
        touched.templates = won.iter().any(|w| w.field.kind() == Kind::Template);
        state.data.apply(&won);
        let tasks: BTreeSet<Id> = won
            .iter()
            .filter(|w| w.field.kind() == Kind::Task)
            .map(|w| w.id)
            .collect();
        if !tasks.is_empty() {
            let tasks: Vec<Id> = tasks.into_iter().collect();
            state.search.update(&state.data, &tasks);
        }
        if state.data.name.is_empty() && !self.memberships.is_empty() {
            // A space first seen in this batch gets its server-owned data.
            let info = self.memberships.iter().find(|m| m.id == space);
            state.data.name = info.map(|i| i.name.clone()).unwrap_or_default();
            state.data.members = info.map(|i| i.members.clone()).unwrap_or_default();
            state.data.profiles = self.profiles.clone();
            state.data.agents = self.agents.clone();
        }
        self.version += 1;
        touched
    }

    /// Remote changes: those failing `validate_shape` are dropped (this
    /// device's clock may be the skewed one, so no drift check); every
    /// stamp moves the HLC past it.
    pub fn merge_remote(&mut self, space: SpaceId, changes: &[Change], now_ms: i64) -> Touched {
        let valid: Vec<Change> = changes
            .iter()
            .filter(|c| c.validate_shape().is_ok())
            .cloned()
            .collect();
        let now = self.hlc_now(now_ms);
        for change in &valid {
            if !change.hlc.is_generated() {
                self.hlc.observe(change.hlc, now);
            }
        }
        self.apply_changes(space, &valid)
    }

    /// Stamps a batch of local writes with one tick and validates it. An
    /// invalid change rejects the whole batch (it would be rejected by the
    /// server with the rest of its request).
    fn stamp(&mut self, writes: Vec<Write>, now_ms: i64) -> Result<(Vec<Change>, Hlc), String> {
        let hlc = self.hlc.tick(self.hlc_now(now_ms));
        let changes: Vec<Change> = writes.into_iter().map(|w| Change::stamp(w, hlc)).collect();
        let check = self.check_ms(now_ms);
        for change in &changes {
            change.validate(check).map_err(|e| e.to_string())?;
        }
        Ok((changes, hlc))
    }
}

/// One write per register, the last one, in the order of last writes (an
/// HLC tick stamps a batch once, so a register can't take two values).
pub(crate) fn compact(writes: Vec<Write>) -> Vec<Write> {
    let mut last: BTreeMap<(Id, FieldKey), usize> = BTreeMap::new();
    for (i, w) in writes.iter().enumerate() {
        last.insert((w.id, w.field.key()), i);
    }
    writes
        .into_iter()
        .enumerate()
        .filter(|(i, w)| last.get(&(w.id, w.field.key())) == Some(i))
        .map(|(_, w)| w)
        .collect()
}

/// The current space: the preference if the device holds it, else the
/// first membership it holds, else the first space it holds.
pub(crate) fn current_space(data: &super::Data) -> Option<SpaceId> {
    let replica = &data.replica;
    if let Some(id) = data
        .prefs
        .get(keys::SPACE)
        .and_then(|s| s.parse::<Id>().ok())
        && replica.spaces.contains_key(&id)
    {
        return Some(id);
    }
    replica
        .memberships
        .iter()
        .map(|m| m.id)
        .find(|id| replica.spaces.contains_key(id))
        .or_else(|| replica.spaces.keys().next().copied())
}

/// Applies local writes to `space` as one batch and persists it; `Err`
/// with the reason when a change is invalid (nothing changes then).
pub(crate) fn local_batch(
    model: &mut Model,
    space: SpaceId,
    writes: Vec<Write>,
    now_ms: i64,
) -> Result<(Cmd, Touched), String> {
    let writes = compact(writes);
    let replica = &mut model.data.replica;
    let (changes, last_hlc) = replica.stamp(writes, now_ms)?;
    let touched = replica.apply_changes(space, &changes);
    replica.outbox_len += touched.queued;
    // At most this many more items wait; the store's count (the feed after
    // the save) corrects it.
    let ids: BTreeSet<Id> = changes.iter().map(|c| c.id).collect();
    replica.outbox_items += ids.len();
    let cmd = save(model, space, changes, last_hlc);
    Ok((cmd, touched))
}

/// `Store::ApplyLocal` (unless the store is unusable).
fn save(model: &Model, space: SpaceId, changes: Vec<Change>, last_hlc: Hlc) -> Cmd {
    if !model.data.replica.persisted || changes.is_empty() {
        return Command::done();
    }
    cmd::store(
        StoreOperation::ApplyLocal {
            space,
            changes,
            last_hlc,
        },
        DataInternal::Saved,
    )
}

pub(crate) fn on_saved(result: StoreResult, model: &mut Model) -> Cmd {
    if let StoreResult::Error(_) = result {
        model
            .data
            .toasts
            .show(strings::SAVE_FAILED.to_owned(), false);
        return Command::done();
    }
    // The outbox grew: count it again (the feed carries the count).
    super::lifecycle::replica_changed(model)
}

/// The undoable edit batch behind [`super::commit`].
pub(crate) fn commit<T>(
    model: &mut Model,
    space: SpaceId,
    label: Option<String>,
    op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<(T, Vec<Write>)>,
) -> (Option<T>, Cmd) {
    if !model.data.replica.spaces.contains_key(&space) {
        model.data.toasts.show(strings::NO_SPACE.to_owned(), false);
        return (None, Command::done());
    }
    let actor = super::actor(model);
    let today = model.data.clock.today();
    let now = model.data.clock.stamp_now();
    let replica = &mut model.data.replica;
    let state = replica.spaces.get(&space).expect("checked above");
    let mut ids = IdGen {
        state: &mut replica.ids,
        now_ms: now,
        node: replica.process_node,
    };
    let mut ctx = Ctx {
        now_ms: now,
        today,
        actor,
        ids: &mut ids,
    };
    let (value, writes) = match op(&state.data, &mut ctx) {
        Ok(ok) => ok,
        Err(e) => {
            model.data.toasts.show(e.message, false);
            return (None, Command::done());
        }
    };
    let writes = compact(writes);
    if writes.is_empty() {
        return (Some(value), Command::done());
    }
    let step = undo::Step::record(space, label.clone(), &state.data, &writes);
    match local_batch(model, space, writes, now) {
        Err(reason) => {
            model.data.toasts.show(reason, false);
            (None, Command::done())
        }
        Ok((save, touched)) => {
            // A template edit generates its due instances right away, as
            // part of the same step: undoing a conversion removes today's
            // instance too.
            let mut step = step;
            let generate = if touched.templates {
                let (cmd, generated) = generate(model, space, true);
                if let Some(generated) = generated {
                    step.absorb(generated);
                }
                cmd
            } else {
                Command::done()
            };
            model.data.history.push(step);
            // An older toast's Undo would now undo this batch instead.
            model.data.toasts.clear_undo();
            if let Some(label) = label {
                model.data.toasts.show(label, true);
            }
            let debounce = sync::debounce(model);
            (Some(value), save.and(generate).and(debounce))
        }
    }
}

/// Background upkeep of spaces, never undoable: the inbox (deterministic
/// ids, idempotent) and due recurring instances (stamped
/// `Hlc::generated(date)`, so every replica writes identical registers; the
/// checkpoints with a real tick).
pub(crate) fn maintain(model: &mut Model, spaces: &[SpaceId]) -> Cmd {
    if !model.data.life.ready {
        return Command::done();
    }
    let mut commands = Vec::new();
    for &space in spaces {
        let now = model.data.clock.stamp_now();
        let Some(state) = model.data.replica.spaces.get(&space) else {
            continue;
        };
        let inbox = ops::ensure_inbox(&state.data, now);
        if !inbox.is_empty()
            && let Ok((cmd, _)) = local_batch(model, space, inbox, now)
        {
            commands.push(cmd);
            commands.push(sync::debounce(model));
        }
        commands.push(generate(model, space, false).0);
    }
    Command::all(commands)
}

/// Due recurring instances of one space (ADR 0002 §Recurrence); with
/// `record`, also the undo record of what it wrote.
fn generate(model: &mut Model, space: SpaceId, record: bool) -> (Cmd, Option<undo::Step>) {
    let today = model.data.clock.today();
    let Some(state) = model.data.replica.spaces.get(&space) else {
        return (Command::done(), None);
    };
    if state.data.templates.is_empty() {
        return (Command::done(), None);
    }
    let run = recurrence::generate_due(&state.data, today);
    if run.instances.is_empty() && run.checkpoints.is_empty() {
        return (Command::done(), None);
    }
    let recorded = record.then(|| {
        let writes: Vec<Write> = run
            .instances
            .iter()
            .flat_map(|i| i.writes.iter().cloned())
            .chain(run.checkpoints.iter().cloned())
            .collect();
        undo::Step::record(space, None, &state.data, &compact(writes))
    });
    let now = model.data.clock.stamp_now();
    let replica = &mut model.data.replica;
    let mut changes: Vec<Change> = Vec::new();
    for instance in run.instances {
        let stamp = Hlc::generated(instance.date);
        changes.extend(
            compact(instance.writes)
                .into_iter()
                .map(|w| Change::stamp(w, stamp)),
        );
    }
    let mut last_hlc = replica.hlc.last();
    if !run.checkpoints.is_empty() {
        last_hlc = replica.hlc.tick(replica.hlc_now(now));
        changes.extend(
            compact(run.checkpoints)
                .into_iter()
                .map(|w| Change::stamp(w, last_hlc)),
        );
    }
    let check = replica.check_ms(now);
    changes.retain(|c| c.validate(check).is_ok());
    let touched = replica.apply_changes(space, &changes);
    replica.outbox_len += touched.queued;
    let save = save(model, space, changes, last_hlc);
    let debounce = sync::debounce(model);
    (save.and(debounce), recorded)
}
