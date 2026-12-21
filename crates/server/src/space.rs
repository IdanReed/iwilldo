//! One space on the server: membership, upkeep, materialised reads and
//! stamped writes (`read_space`/`write_space`, the purge job, space
//! creation). Everything here runs on a blocking thread with the store
//! locked, so a read-modify-write is atomic with respect to every other
//! request.

use std::collections::BTreeSet;

use iwilldo_domain::ops::Ctx;
use iwilldo_domain::{
    Assignee, Creator, DomainResult, Id, IdSource, LocalDate, Role, SpaceData, SpaceId, SpaceInfo,
    UserId, Write, ops, recurrence,
};
use iwilldo_store::ServerStore;
use iwilldo_sync::{Change, Hlc, SpaceReplica};

use crate::{ApiFailure, Caller, Inner};

/// New row ids: uuidv7 from the server clock and the OS's randomness, rising
/// within one operation (RFC 9562 §6.2 method 2: the first id's random bits
/// are random, each next one is the previous plus one). One operation runs
/// in one millisecond, and lists order equal dates and keys by id, so ids
/// rise in creation order as the fork's do.
pub struct ServerIds {
    now_ms: i64,
    last: Option<Id>,
}

impl ServerIds {
    pub fn new(now_ms: i64) -> ServerIds {
        ServerIds { now_ms, last: None }
    }
}

impl IdSource for ServerIds {
    fn next_id(&mut self) -> Id {
        let id = match self.last {
            None => {
                let mut unique = [0u8; 10];
                getrandom::fill(&mut unique).expect("OS randomness");
                // Room to count up: the top random bit starts clear.
                unique[0] &= 0x07;
                Id::v7(self.now_ms.max(0) as u64, unique)
            }
            Some(last) => {
                let next = (last.0.as_u128() + 1).to_be_bytes();
                let ms = u64::from_be_bytes([
                    0, 0, next[0], next[1], next[2], next[3], next[4], next[5],
                ]);
                let unique: [u8; 10] = next[6..].try_into().expect("10 bytes");
                // The v7 builder rewrites the version and variant bits,
                // which `last + 1` already has.
                Id::v7(ms, unique)
            }
        };
        self.last = Some(id);
        id
    }
}

/// The caller's role in `space`; not a member (or no such space): 403.
pub(crate) fn require_member(
    store: &ServerStore,
    space: SpaceId,
    user: UserId,
) -> Result<Role, ApiFailure> {
    store
        .role(space, user)?
        .ok_or_else(ApiFailure::not_a_member)
}

/// The space's info as its member `user` sees it.
pub(crate) fn info(
    store: &ServerStore,
    space: SpaceId,
    user: UserId,
) -> Result<SpaceInfo, ApiFailure> {
    store
        .spaces_of(user)?
        .into_iter()
        .find(|s| s.id == space)
        .ok_or_else(ApiFailure::not_a_member)
}

/// One stamp for a server-side batch: newer than every register the space
/// holds and than anything this server stamped before.
pub(crate) fn tick(inner: &Inner, replica: &SpaceReplica, now_ms: i64) -> Hlc {
    let mut clock = inner.hlc();
    clock.observe(replica.max_hlc(), now_ms);
    clock.tick(now_ms)
}

/// Stamps `writes` with one tick, validates them against `now_ms`, applies
/// them to the store and to `replica`. Returns the space's new `seq` (`None`
/// when there was nothing to write).
pub(crate) fn apply(
    inner: &Inner,
    store: &mut ServerStore,
    replica: &mut SpaceReplica,
    mut stamped: Vec<Change>,
    writes: Vec<Write>,
    now_ms: i64,
) -> Result<Option<u64>, ApiFailure> {
    if !writes.is_empty() {
        let hlc = tick(inner, replica, now_ms);
        stamped.extend(writes.into_iter().map(|w| Change::stamp(w, hlc)));
    }
    if stamped.is_empty() {
        return Ok(None);
    }
    for change in &stamped {
        change
            .validate(now_ms)
            .map_err(|e| ApiFailure::bad_request("invalid_change", e.to_string()))?;
    }
    let seq = store.apply_server_changes(replica.space, &stamped)?;
    replica.apply_all(&stamped);
    Ok(Some(seq))
}

/// Upkeep before every read or write of a space: the inbox if it's missing
/// (a new or reset dataset); then, at most once a minute per space, due
/// recurring instances (stamped `Hlc::generated(date)`, their checkpoints
/// with a tick) and the 30-day trash purge. Returns the new `seq` if it
/// wrote.
pub(crate) fn upkeep(
    inner: &Inner,
    store: &mut ServerStore,
    replica: &mut SpaceReplica,
    data: &SpaceData,
    now_ms: i64,
    today: LocalDate,
) -> Result<Option<u64>, ApiFailure> {
    let mut stamped = Vec::new();
    let mut writes = ops::ensure_inbox(data, now_ms);
    if inner.upkeep_due(replica.space, now_ms) {
        let run = recurrence::generate_due(data, today);
        for generated in run.instances {
            let hlc = Hlc::generated(generated.date);
            stamped.extend(generated.writes.into_iter().map(|w| Change::stamp(w, hlc)));
        }
        writes.extend(run.checkpoints);
        writes.extend(ops::purge_expired(data, now_ms));
    }
    apply(inner, store, replica, stamped, writes, now_ms)
}

/// The space's data with its server-owned parts: name and members, and the
/// profiles (and their agents) of everyone the space shows: its members and
/// anyone its rows name (assignees, default assignees, creators), former
/// members included.
pub(crate) fn materialize(
    store: &ServerStore,
    replica: &SpaceReplica,
    info: &SpaceInfo,
    user: UserId,
) -> Result<SpaceData, ApiFailure> {
    let mut data = replica.materialize();
    data.name = info.name.clone();
    data.members = info.members.clone();
    let mut shown: BTreeSet<UserId> = info.members.iter().map(|m| m.user).collect();
    let creators = data
        .projects
        .values()
        .map(|p| p.created_by)
        .chain(data.sections.values().map(|s| s.created_by))
        .chain(data.tasks.values().map(|t| t.created_by))
        .chain(data.checklist.values().map(|c| c.created_by))
        .chain(data.templates.values().map(|t| t.created_by));
    shown.extend(creators.filter_map(|c: Creator| c.user));
    let assignees = data
        .tasks
        .values()
        .map(|t| t.assignee)
        .chain(data.templates.values().map(|t| t.assignee));
    shown.extend(assignees.filter_map(|a| match a {
        Assignee::User(u) => Some(u),
        Assignee::Unset | Assignee::Anyone => None,
    }));
    shown.extend(data.projects.values().filter_map(|p| p.default_assignee));
    data.profiles = store
        .profiles_for(user)?
        .into_iter()
        .filter(|p| shown.contains(&p.user))
        .collect();
    data.agents = store
        .agent_profiles_for(user)?
        .into_iter()
        .filter(|a| shown.contains(&a.user))
        .collect();
    Ok(data)
}

/// What a read or write committed, whether or not it then failed: the
/// upkeep commits on its own before the operation runs, so its `seq` must
/// reach listeners even when the operation fails afterwards (review M2 #7).
pub(crate) struct Outcome<T> {
    pub result: Result<T, ApiFailure>,
    /// The space's newest `seq` if anything was written.
    pub seq: Option<u64>,
}

impl<T> Outcome<T> {
    fn failed(e: ApiFailure, seq: Option<u64>) -> Outcome<T> {
        Outcome {
            result: Err(e),
            seq,
        }
    }
}

/// The member check and the upkeep: (store, replica, info, the data after
/// the upkeep, the upkeep's `seq`).
type Upkept<'a> = (
    std::sync::MutexGuard<'a, ServerStore>,
    SpaceReplica,
    SpaceInfo,
    SpaceData,
    Option<u64>,
);

fn prepare(
    inner: &Inner,
    user: UserId,
    space: SpaceId,
    now_ms: i64,
    today: LocalDate,
) -> Result<Upkept<'_>, ApiFailure> {
    let mut store = inner.store();
    require_member(&store, space, user)?;
    inner.remember([space]);
    let info = info(&store, space, user)?;
    let mut replica = store.space_replica(space)?;
    let data = materialize(&store, &replica, &info, user)?;
    let upkept = upkeep(inner, &mut store, &mut replica, &data, now_ms, today)?;
    Ok((store, replica, info, data, upkept))
}

/// [`crate::read_space`]'s body: the data, and the upkeep's `seq`.
pub(crate) fn read(inner: &Inner, user: UserId, space: SpaceId) -> Outcome<SpaceData> {
    let (now_ms, today) = inner.now();
    let (store, replica, info, data, upkept) = match prepare(inner, user, space, now_ms, today) {
        Ok(prepared) => prepared,
        Err(e) => return Outcome::failed(e, None),
    };
    let result = match upkept {
        Some(_) => materialize(&store, &replica, &info, user),
        None => Ok(data),
    };
    Outcome {
        result,
        seq: upkept,
    }
}

/// [`crate::write_space`]'s body: the operation's value, and the newest
/// `seq` (the write's, else the upkeep's) even when the operation failed.
pub(crate) fn write<T>(
    inner: &Inner,
    caller: &Caller,
    space: SpaceId,
    op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<(T, Vec<Write>)>,
) -> Outcome<T> {
    let user = caller.user();
    let (now_ms, today) = inner.now();
    let (mut store, mut replica, info, data, upkept) =
        match prepare(inner, user, space, now_ms, today) {
            Ok(prepared) => prepared,
            Err(e) => return Outcome::failed(e, None),
        };
    let result = (|| {
        let data = match upkept {
            Some(_) => materialize(&store, &replica, &info, user)?,
            None => data,
        };
        let mut ids = ServerIds::new(now_ms);
        let mut ctx = Ctx {
            now_ms,
            today,
            actor: Creator {
                user: Some(user),
                agent: caller.agent(),
            },
            ids: &mut ids,
        };
        let (value, writes) = op(&data, &mut ctx)?;
        let seq = apply(inner, &mut store, &mut replica, Vec::new(), writes, now_ms)?;
        Ok((value, seq))
    })();
    match result {
        Ok((value, seq)) => Outcome {
            result: Ok(value),
            seq: seq.or(upkept),
        },
        Err(e) => Outcome::failed(e, upkept),
    }
}

/// A new space owned by `owner`, with its inbox written by the server.
pub(crate) fn create(
    inner: &Inner,
    owner: UserId,
    name: &str,
) -> Result<(SpaceInfo, Option<u64>), ApiFailure> {
    let (now_ms, _) = inner.now();
    let mut store = inner.store();
    let info = store.create_space(owner, name)?;
    inner.remember([info.id]);
    let mut replica = SpaceReplica::new(info.id);
    let writes = ops::ensure_inbox(&SpaceData::new(info.id), now_ms);
    let seq = apply(inner, &mut store, &mut replica, Vec::new(), writes, now_ms)?;
    Ok((info, seq))
}

/// The purge job for one space: tombstones tasks trashed more than 30 days
/// ago. Returns (tasks purged, new `seq`); a space that no longer exists is
/// forgotten.
pub(crate) fn purge(inner: &Inner, space: SpaceId) -> Result<(usize, Option<u64>), ApiFailure> {
    let (now_ms, _) = inner.now();
    let mut store = inner.store();
    let mut replica = match store.space_replica(space) {
        Ok(r) => r,
        Err(iwilldo_store::StoreError::NotFound(_)) => {
            inner.forget(space);
            return Ok((0, None));
        }
        Err(e) => return Err(e.into()),
    };
    let data = replica.materialize();
    let writes = ops::purge_expired(&data, now_ms);
    let purged = writes
        .iter()
        .filter(|w| {
            matches!(
                w.field,
                iwilldo_domain::Field::Task(iwilldo_domain::TaskField::Deleted(true))
            )
        })
        .count();
    let seq = apply(inner, &mut store, &mut replica, Vec::new(), writes, now_ms)?;
    Ok((purged, seq))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_rise_within_an_operation_and_stay_v7() {
        for _ in 0..50 {
            let mut ids = ServerIds::new(1_797_724_800_123);
            let made: Vec<Id> = (0..200).map(|_| ids.next_id()).collect();
            assert!(made.windows(2).all(|w| w[0] < w[1]), "{made:?}");
            let prefix = Id::v7(1_797_724_800_123, [0; 10]).to_string()[..13].to_owned();
            for id in made {
                assert_eq!(id.0.get_version_num(), 7);
                assert_eq!(id.to_string()[..13], prefix, "the operation's millisecond");
            }
        }
    }
}
