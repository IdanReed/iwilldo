//! Development and test helpers: give a replica a space without a server.
//!
//! Spaces come from the server (the first sync creates "Personal"), so a
//! fresh signed-out replica has none and can't hold tasks. For the
//! shared-replica tests, the headless GUI checks and local demos, this
//! writes what a first sync would: a membership in one space, through
//! `DeviceStore::apply_response`, with no server or dataset id (so a later
//! real sign-in isn't mistaken for a server change; the server then calls
//! the space forbidden and the device drops it). Never used by the shells
//! on their own.

use std::path::Path;

use iwilldo_domain::{Id, Member, MemberProfile, Role, SpaceId, SpaceInfo};
use iwilldo_store::DeviceStore;
use iwilldo_sync::{SpaceSyncResponse, SyncResponse};

/// Writes a membership in a new space named `name` (owned by a local user
/// `me`) into the replica at `replica`, creating it if needed. Returns the
/// space's id.
///
/// # Errors
/// If the replica can't be opened or written.
pub fn seed_local_space(replica: &Path, name: &str) -> Result<SpaceId, String> {
    if let Some(dir) = replica.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut store = DeviceStore::open(replica).map_err(|e| e.to_string())?;
    let space = random_id();
    let me = random_id();
    let response = SyncResponse {
        server_id: String::new(),
        dataset_id: String::new(),
        spaces: vec![SpaceSyncResponse {
            space,
            cursor: 0,
            changes: Vec::new(),
            forbidden: false,
        }],
        memberships: vec![SpaceInfo {
            id: space,
            name: name.to_owned(),
            members: vec![Member {
                user: me,
                role: Role::Owner,
            }],
        }],
        profiles: vec![MemberProfile {
            user: me,
            name: "me".into(),
            email: String::new(),
            color: None,
        }],
        agents: Vec::new(),
    };
    let last_hlc = store.load().map_err(|e| e.to_string())?.last_hlc;
    let dir = replica.parent().unwrap_or(Path::new("."));
    store
        .apply_response(&response, last_hlc, dir)
        .map_err(|e| e.to_string())?;
    Ok(space)
}

fn random_id() -> Id {
    let mut unique = [0u8; 10];
    getrandom::fill(&mut unique).expect("OS randomness");
    Id::v7(crate::time::system_ms().max(0).unsigned_abs(), unique)
}

/// One task as [`tasks`] reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskLine {
    pub title: String,
    /// `YYYY-MM-DD`, or "" when unscheduled.
    pub day: String,
    /// The position in that day's list (order keys sort as strings).
    pub day_key: String,
    pub done: bool,
    pub stashed: bool,
    pub trashed: bool,
}

/// Every task in the replica at `replica`, by day, then day position, then
/// title. For scripts and tests that check a replica from outside.
///
/// # Errors
/// If the replica can't be opened or read.
pub fn tasks(replica: &Path) -> Result<Vec<TaskLine>, String> {
    let store = DeviceStore::open(replica).map_err(|e| e.to_string())?;
    let snapshot = store.load().map_err(|e| e.to_string())?;
    let mut out: Vec<TaskLine> = snapshot
        .spaces
        .values()
        .flat_map(|space| space.replica.materialize().tasks.into_values())
        .map(|t| TaskLine {
            title: t.title,
            day: t
                .day
                .as_ref()
                .map(|d| d.date.to_string())
                .unwrap_or_default(),
            day_key: t.day.map(|d| d.key).unwrap_or_default(),
            done: t.state == iwilldo_domain::TaskState::Done,
            stashed: t.stash.is_some(),
            trashed: t.trashed_at.is_some(),
        })
        .collect();
    out.sort_by(|a, b| (&a.day, &a.day_key, &a.title).cmp(&(&b.day, &b.day_key, &b.title)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seeded_replica_has_one_space_and_no_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let replica = dir.path().join("x/replica.db");
        let space = seed_local_space(&replica, "Personal").unwrap();
        let snapshot = DeviceStore::open(&replica).unwrap().load().unwrap();
        assert_eq!(snapshot.memberships.len(), 1);
        assert_eq!(snapshot.memberships[0].id, space);
        assert_eq!(snapshot.memberships[0].name, "Personal");
        assert!(snapshot.server_id.is_empty() && snapshot.dataset_id.is_empty());
        assert_eq!(tasks(&replica).unwrap(), []);
    }
}
