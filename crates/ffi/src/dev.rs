//! A development and test helper: give a replica a space without a server.
//!
//! Spaces come from the server (the first sync creates "Personal"), so a
//! fresh signed-out replica has none and can't hold tasks. For the shells'
//! on-device tests and local demos, [`seed_local_space`] writes what a first
//! sync would: a membership in one space, through
//! `DeviceStore::apply_response`, with no server or dataset id (a later real
//! sign-in isn't mistaken for a server change; the server then calls the
//! space forbidden and the device drops it). The shells never call it on
//! their own. `iwilldo-runtime` has the desktop's twin.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use iwilldo_domain::{Id, Member, MemberProfile, Role, SpaceId, SpaceInfo};
use iwilldo_store::DeviceStore;
use iwilldo_sync::{SpaceSyncResponse, SyncResponse};

use crate::log;

/// Writes a membership in a new space named `name`, owned by a local user,
/// into the replica at `db_path` (created if missing, parent directories
/// included), and returns the space's id. Returns "" if the replica can't
/// be opened or written (the reason is logged). Call it before a core opens
/// the file.
#[boltffi::export]
#[allow(clippy::needless_pass_by_value)] // FFI signatures take owned values
#[must_use]
pub fn seed_local_space(db_path: String, name: String) -> String {
    match seed(Path::new(&db_path), &name) {
        Ok(space) => space.to_string(),
        Err(e) => {
            log::error(&format!("seed_local_space {db_path}: {e}"));
            String::new()
        }
    }
}

fn seed(replica: &Path, name: &str) -> Result<SpaceId, String> {
    if let Some(dir) = replica.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut store = DeviceStore::open(replica).map_err(|e| e.to_string())?;
    let space = random_id()?;
    let me = random_id()?;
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
            name: "me".to_owned(),
            email: String::new(),
            color: None,
        }],
        agents: Vec::new(),
    };
    let last_hlc = store.load().map_err(|e| e.to_string())?.last_hlc;
    // Nothing is exported: a replica without a dataset id never "changes"
    // dataset.
    let dir = replica.parent().unwrap_or(Path::new("."));
    store
        .apply_response(&response, last_hlc, dir)
        .map_err(|e| e.to_string())?;
    Ok(space)
}

fn random_id() -> Result<Id, String> {
    let mut unique = [0u8; 10];
    getrandom::fill(&mut unique).map_err(|e| format!("randomness: {e}"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    Ok(Id::v7(now, unique))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seeded_replica_holds_one_space_and_its_membership() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/iwilldo.db");
        let id = seed_local_space(path.to_string_lossy().into_owned(), "Personal".to_owned());
        let space: SpaceId = id.parse().expect("a space id");
        let snapshot = DeviceStore::open(&path).unwrap().load().unwrap();
        assert_eq!(snapshot.spaces.keys().copied().collect::<Vec<_>>(), [space]);
        assert_eq!(snapshot.memberships.len(), 1);
        assert_eq!(snapshot.memberships[0].name, "Personal");
        assert_eq!(
            (snapshot.server_id.as_str(), snapshot.dataset_id.as_str()),
            ("", "")
        );
        assert_eq!(snapshot.outbox_len, 0);
    }

    #[test]
    fn an_unusable_path_returns_nothing() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the database file should be.
        let id = seed_local_space(dir.path().to_string_lossy().into_owned(), "x".to_owned());
        assert_eq!(id, "");
    }
}
