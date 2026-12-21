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
