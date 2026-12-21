//! A server and two devices in one process: both converge with the server
//! through `sync_request` → `ServerStore::sync` → `apply_response` → `ack`,
//! across a dataset reset (devices export their unsynced changes, discard
//! their replica and re-pull, and never re-send old data) and a server
//! restore (devices re-send everything).

mod common;

use std::collections::BTreeSet;

use common::*;
use iwilldo_domain::{Id, SpaceId, TaskField};
use iwilldo_store::{DeviceStore, ExportedChange, ServerStore};
use iwilldo_sync::{Change, HlcClock};

struct Device {
    store: DeviceStore,
    clock: HlcClock,
    user: iwilldo_domain::UserId,
}

impl Device {
    fn open(path: &std::path::Path, user: iwilldo_domain::UserId) -> Device {
        let store = DeviceStore::open(path).unwrap();
        let snap = store.load().unwrap();
        Device {
            store,
            clock: HlcClock::restore(snap.last_hlc),
            user,
        }
    }

    fn edit(&mut self, space: SpaceId, now: i64, f: impl FnOnce(iwilldo_sync::Hlc) -> Vec<Change>) {
        let hlc = self.clock.tick(now);
        let changes = f(hlc);
        self.store
            .apply_local(space, &changes, self.clock.last())
            .unwrap();
    }

    fn sync(
        &mut self,
        server: &mut ServerStore,
        now: i64,
        export_dir: &std::path::Path,
    ) -> iwilldo_store::ResponseOutcome {
        let (req, up_to) = self.store.sync_request(usize::MAX).unwrap();
        let resp = server.sync(self.user, &req, now).unwrap();
        for s in &resp.spaces {
            for c in &s.changes {
                self.clock.observe(c.hlc, now);
            }
        }
        let out = self
            .store
            .apply_response(&resp, self.clock.last(), export_dir)
            .unwrap();
        if let Some(up_to) = up_to {
            self.store.ack(up_to).unwrap();
        }
        out
    }

    fn ids(&self, space: SpaceId) -> BTreeSet<Id> {
        self.store
            .load()
            .unwrap()
            .spaces
            .get(&space)
            .map(|s| s.replica.registers().map(|(id, _)| id).collect())
            .unwrap_or_default()
    }
}

fn assert_converged(server: &ServerStore, space: SpaceId, devices: &[&Device]) {
    let expected = server.space_replica(space).unwrap();
    let (seq, _) = server.log_since(space, 0).unwrap();
    for d in devices {
        let snap = d.store.load().unwrap();
        assert_eq!(snap.spaces[&space].replica, expected);
        assert_eq!(snap.spaces[&space].cursor, seq);
        assert_eq!(snap.outbox_len, 0);
        assert_eq!(snap.server_id, server.server_id().unwrap());
        assert_eq!(snap.dataset_id, server.dataset_id().unwrap());
    }
}

#[test]
fn two_devices_converge_across_a_dataset_reset() {
    let dir = scratch_dir();
    let exports = dir.path().join("exports");
    let mut st = setup();
    let space = st.shared;
    let mut alice = Device::open(&dir.path().join("alice.db"), st.alice);
    let mut bob = Device::open(&dir.path().join("bob.db"), st.bob);
    let mut now = NOW;

    // Both edit offline, then sync twice each: converged.
    alice.edit(space, now, |h| create_task(id(0xa1), "alice's", h));
    bob.edit(space, now, |h| create_task(id(0xb1), "bob's", h));
    bob.edit(space, now, |h| {
        vec![title(id(0xa1), "bob renames alice's", h)]
    });
    for _ in 0..2 {
        alice.sync(&mut st.server, now, &exports);
        bob.sync(&mut st.server, now, &exports);
    }
    assert_converged(&st.server, space, &[&alice, &bob]);
    assert_eq!(alice.ids(space), [id(0xa1), id(0xb1)].into());

    // Bob edits offline; the data is replaced (`reset-dataset`) and the
    // server writes the new dataset's first data.
    now += 60_000;
    bob.edit(space, now, |h| vec![title(id(0xb1), "unsynced 1", h)]);
    bob.edit(space, now, |h| create_task(id(0xb2), "unsynced 2", h));
    let old_dataset = st.server.dataset_id().unwrap();
    let new_dataset = st.server.reset_dataset().unwrap();
    st.server
        .apply_server_changes(space, &create_task(id(0x1), "new data", at(now, 1 << 40)))
        .unwrap();

    // Alice had nothing unsynced: no export, the replica is replaced.
    let out = alice.sync(&mut st.server, now, &exports);
    assert!(out.dataset_changed && out.exported.is_none() && out.requeued == 0);
    assert_eq!(alice.ids(space), [id(0x1)].into());

    // Bob's unsynced edits are exported, not merged into the new data.
    let unsynced: Vec<Change> = bob
        .store
        .outbox(100)
        .unwrap()
        .into_iter()
        .map(|e| e.change)
        .collect();
    assert_eq!(unsynced.len(), 4);
    let out = bob.sync(&mut st.server, now, &exports);
    assert!(out.dataset_changed);
    let (path, n) = out.exported.expect("bob's unsynced edits were exported");
    assert_eq!(n, 4);
    let exported: Vec<ExportedChange> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        exported
            .iter()
            .map(|e| e.change.clone())
            .collect::<Vec<_>>(),
        unsynced
    );
    assert!(
        path.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .contains(&old_dataset)
    );
    assert_eq!(bob.ids(space), [id(0x1)].into());

    // Life goes on in the new dataset; old data never comes back.
    now += 1_000;
    bob.edit(space, now, |h| {
        vec![title(id(0x1), "bob edits new data", h)]
    });
    alice.edit(space, now, |h| create_task(id(0xa2), "alice's new", h));
    for _ in 0..2 {
        bob.sync(&mut st.server, now, &exports);
        alice.sync(&mut st.server, now, &exports);
    }
    assert_converged(&st.server, space, &[&alice, &bob]);
    assert_eq!(st.server.dataset_id().unwrap(), new_dataset);
    let ids: BTreeSet<Id> = st
        .server
        .space_replica(space)
        .unwrap()
        .registers()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        ids,
        [id(0x1), id(0xa2)].into(),
        "nothing of the review data was re-sent"
    );
}

#[test]
fn two_devices_restore_what_a_restored_server_lost() {
    let dir = scratch_dir();
    let exports = dir.path().join("exports");
    let server_path = dir.path().join("server.db");
    let mut server = ServerStore::open(&server_path).unwrap();
    server.begin_serving().unwrap();
    let a = server
        .upsert_user("sub-a", "a", "a@example.com", true)
        .unwrap()
        .id;
    let b = server
        .upsert_user("sub-b", "b", "b@example.com", true)
        .unwrap()
        .id;
    let space = server.create_space(a, "Home").unwrap().id;
    server.invite(space, "b", a, NOW).unwrap();
    server
        .upsert_user("sub-b", "b", "b@example.com", true)
        .unwrap();
    let mut da = Device::open(&dir.path().join("a.db"), a);
    let mut db = Device::open(&dir.path().join("b.db"), b);

    da.edit(space, NOW, |h| {
        create_task(id(0xa1), "before the backup", h)
    });
    da.sync(&mut server, NOW, &exports);
    // The nightly (online) backup.
    let backup = dir.path().join("backup.db");
    server.backup_to(&backup).unwrap();
    // Acknowledged after the backup: only on the devices once it's restored.
    db.edit(space, NOW + 1, |h| {
        create_task(id(0xb1), "after the backup", h)
    });
    db.edit(space, NOW + 1, |h| {
        vec![task(id(0xa1), TaskField::Description("notes".into()), h)]
    });
    db.sync(&mut server, NOW + 1, &exports);
    da.sync(&mut server, NOW + 1, &exports);
    let before = server.space_replica(space).unwrap();
    server.end_serving().unwrap();
    drop(server);

    // Restore the backup: it was taken while serving, so its id rotates.
    std::fs::copy(&backup, &server_path).unwrap();
    let mut server = ServerStore::open(&server_path).unwrap();
    assert!(server.begin_serving().unwrap());
    assert_ne!(
        server.space_replica(space).unwrap(),
        before,
        "the backup lacks the later writes"
    );
    for _ in 0..3 {
        da.sync(&mut server, NOW + 2, &exports);
        db.sync(&mut server, NOW + 2, &exports);
    }
    assert_eq!(
        server.space_replica(space).unwrap(),
        before,
        "every write came back"
    );
    assert_converged(&server, space, &[&da, &db]);
}
