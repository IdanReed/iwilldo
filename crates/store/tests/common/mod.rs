//! Helpers shared by the store tests.
#![allow(dead_code)]

pub mod sim;

use iwilldo_domain::{
    Field, FolderField, Home, Id, ProjectField, SectionField, SpaceId, TaskField, UserId,
};
use iwilldo_store::{DeviceStore, ServerStore};
use iwilldo_sync::{API_VERSION, Change, Hlc, SpaceSyncRequest, SyncRequest, SyncResponse};

pub const NOW: i64 = 1_800_000_000_000;

pub fn id(n: u128) -> Id {
    format!("{n:032x}").parse().unwrap()
}

pub fn at(wall_ms: i64, node: u64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 0,
        node,
    }
}

pub fn task(t: Id, field: TaskField, hlc: Hlc) -> Change {
    Change {
        id: t,
        field: Field::Task(field),
        hlc,
    }
}

pub fn title(t: Id, s: &str, hlc: Hlc) -> Change {
    task(t, TaskField::Title(s.into()), hlc)
}

/// A task creation: `created_at`, title and home.
pub fn create_task(t: Id, s: &str, hlc: Hlc) -> Vec<Change> {
    vec![
        task(t, TaskField::CreatedAt(NOW), hlc),
        task(t, TaskField::Title(s.into()), hlc),
        task(
            t,
            TaskField::Home(Home {
                section: id(0x5ec),
                key: "V".into(),
            }),
            hlc,
        ),
    ]
}

pub fn folder_title(f: Id, s: &str, hlc: Hlc) -> Change {
    Change {
        id: f,
        field: Field::Folder(FolderField::Title(s.into())),
        hlc,
    }
}

pub fn project_title(p: Id, s: &str, hlc: Hlc) -> Change {
    Change {
        id: p,
        field: Field::Project(ProjectField::Title(s.into())),
        hlc,
    }
}

pub fn section_title(s_: Id, s: &str, hlc: Hlc) -> Change {
    Change {
        id: s_,
        field: Field::Section(SectionField::Title(s.into())),
        hlc,
    }
}

pub fn request(spaces: Vec<(SpaceId, u64, Vec<Change>)>) -> SyncRequest {
    SyncRequest {
        api_version: API_VERSION,
        node: 1,
        server_id: String::new(),
        dataset_id: String::new(),
        spaces: spaces
            .into_iter()
            .map(|(space, cursor, changes)| SpaceSyncRequest {
                space,
                cursor,
                changes,
            })
            .collect(),
    }
}

/// The response's entry for `space`.
pub fn space_of(resp: &SyncResponse, space: SpaceId) -> &iwilldo_sync::SpaceSyncResponse {
    resp.spaces
        .iter()
        .find(|s| s.space == space)
        .unwrap_or_else(|| panic!("no entry for {space} in {resp:?}"))
}

/// A server with two users (alice owns `shared` and `private`; bob is a
/// member of `shared`).
pub struct Setup {
    pub server: ServerStore,
    pub alice: UserId,
    pub bob: UserId,
    pub shared: SpaceId,
    pub private: SpaceId,
}

pub fn setup() -> Setup {
    let mut server = ServerStore::open_in_memory().unwrap();
    let alice = server
        .upsert_user("sub-alice", "alice", "alice@example.com", true)
        .unwrap()
        .id;
    let shared = server.create_space(alice, "Shared").unwrap().id;
    let private = server.create_space(alice, "Alice").unwrap().id;
    server.invite(shared, "bob", alice, NOW).unwrap();
    let bob = server
        .upsert_user("sub-bob", "bob", "bob@example.com", true)
        .unwrap()
        .id;
    Setup {
        server,
        alice,
        bob,
        shared,
        private,
    }
}

/// One device round trip: request from the store, server sync, apply, ack.
pub fn round(
    server: &mut ServerStore,
    user: UserId,
    device: &mut DeviceStore,
    export_dir: &std::path::Path,
) -> (SyncResponse, iwilldo_store::ResponseOutcome) {
    let (req, up_to) = device.sync_request(usize::MAX).unwrap();
    let resp = server.sync(user, &req, NOW).unwrap();
    let last = device.load().unwrap().last_hlc;
    let outcome = device.apply_response(&resp, last, export_dir).unwrap();
    if let Some(up_to) = up_to {
        device.ack(up_to).unwrap();
    }
    (resp, outcome)
}

/// A temporary directory for real database files, on tmpfs when there is
/// one (`/dev/shm`, also present in the Nix build sandbox): the simulation
/// creates thousands of files, and fsync on a real disk would dominate it.
pub fn scratch_dir() -> tempfile::TempDir {
    let shm = std::path::Path::new("/dev/shm");
    if shm.is_dir()
        && let Ok(dir) = tempfile::tempdir_in(shm)
    {
        return dir;
    }
    tempfile::tempdir().unwrap()
}
