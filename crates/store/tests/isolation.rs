//! Per-space isolation: a member of space A can never read or write space B.

mod common;

use common::*;
use iwilldo_domain::{Field, FolderField, SpaceId, TaskField};
use iwilldo_store::DeviceStore;
use iwilldo_sync::Change;
use proptest::prelude::*;

#[test]
fn a_non_member_never_receives_a_space() {
    let mut st = setup();
    st.server
        .sync(
            st.alice,
            &request(vec![(
                st.private,
                0,
                create_task(id(7), "secret", at(NOW, 1)),
            )]),
            NOW,
        )
        .unwrap();
    for cursor in [0, 1, 99] {
        let resp = st
            .server
            .sync(st.bob, &request(vec![(st.private, cursor, vec![])]), NOW)
            .unwrap();
        let entry = space_of(&resp, st.private);
        assert!(entry.forbidden && entry.changes.is_empty());
        assert!(
            resp.spaces
                .iter()
                .all(|s| s.space == st.shared || s.forbidden)
        );
        assert!(resp.memberships.iter().all(|m| m.id != st.private));
    }
}

#[test]
fn the_same_id_in_two_spaces_is_two_entities() {
    // Bob can't reach alice's private entity by reusing its id in his space.
    let mut st = setup();
    let x = id(7);
    st.server
        .sync(
            st.alice,
            &request(vec![(st.private, 0, create_task(x, "alice's", at(NOW, 1)))]),
            NOW,
        )
        .unwrap();
    let as_folder = Change {
        id: x,
        field: Field::Folder(FolderField::Title("bob's".into())),
        hlc: at(NOW + 1, 2),
    };
    let tombstone = Change {
        id: x,
        field: Field::Task(TaskField::Deleted(true)),
        hlc: at(NOW + 1, 2),
    };
    st.server
        .sync(
            st.bob,
            &request(vec![(st.shared, 0, vec![as_folder.clone()])]),
            NOW,
        )
        .unwrap();
    st.server
        .sync(st.bob, &request(vec![(st.shared, 0, vec![tombstone])]), NOW)
        .unwrap_err();
    let private = st.server.space_replica(st.private).unwrap();
    assert_eq!(private.len(), 3);
    assert!(!private.is_tombstoned(x));
    assert_eq!(
        st.server.space_replica(st.shared).unwrap().to_changes(),
        vec![as_folder]
    );
}

#[test]
fn a_removed_member_loses_the_space_on_the_next_sync() {
    let dir = scratch_dir();
    let mut st = setup();
    let mut bob_phone = DeviceStore::open(&dir.path().join("bob.db")).unwrap();
    st.server
        .sync(
            st.alice,
            &request(vec![(
                st.shared,
                0,
                create_task(id(7), "shared task", at(NOW, 1)),
            )]),
            NOW,
        )
        .unwrap();
    round(&mut st.server, st.bob, &mut bob_phone, dir.path());
    assert_eq!(
        bob_phone.load().unwrap().spaces[&st.shared].replica.len(),
        3
    );

    // Bob edits offline; meanwhile alice removes him.
    bob_phone
        .apply_local(
            st.shared,
            &[title(id(7), "bob's edit", at(NOW + 1, 2))],
            at(NOW + 1, 2),
        )
        .unwrap();
    st.server.remove_member(st.shared, st.bob).unwrap();
    st.server
        .sync(
            st.alice,
            &request(vec![(
                st.shared,
                0,
                vec![title(id(8), "after removal", at(NOW + 2, 1))],
            )]),
            NOW,
        )
        .unwrap();
    let (resp, outcome) = round(&mut st.server, st.bob, &mut bob_phone, dir.path());
    assert!(space_of(&resp, st.shared).forbidden);
    assert_eq!(outcome.dropped, vec![st.shared]);
    let snap = bob_phone.load().unwrap();
    assert!(snap.spaces.is_empty() && snap.outbox_len == 0);
    assert!(snap.memberships.is_empty());
    // His offline edit never reached the space.
    let shared = st.server.space_replica(st.shared).unwrap();
    assert!(shared.to_changes().iter().all(|c| c.hlc.node != 2));
}

/// Writes by a user to some space (possibly one they aren't in).
#[derive(Clone, Debug)]
struct Write {
    by_alice: bool,
    to_private: bool,
    entity: u8,
    title: String,
}

fn write() -> impl Strategy<Value = Write> {
    (any::<bool>(), any::<bool>(), 0u8..4, "[a-c]{1,3}").prop_map(
        |(by_alice, to_private, entity, title)| Write {
            by_alice,
            to_private,
            entity,
            title,
        },
    )
}

proptest! {
    #[test]
    fn spaces_never_leak(writes in proptest::collection::vec(write(), 1..30)) {
        let mut st = setup();
        let mut cursors = std::collections::BTreeMap::<(bool, SpaceId), u64>::new();
        for (i, w) in writes.iter().enumerate() {
            let (user, node) = if w.by_alice { (st.alice, 1) } else { (st.bob, 2) };
            let space = if w.to_private { st.private } else { st.shared };
            let change = title(id(0x100 + w.entity as u128), &w.title, at(NOW + i as i64, node));
            let cursor = cursors.get(&(w.by_alice, space)).copied().unwrap_or(0);
            let resp = st.server.sync(user, &request(vec![(space, cursor, vec![change])]), NOW).unwrap();
            for s in &resp.spaces {
                if !w.by_alice {
                    prop_assert!(s.space != st.private || (s.forbidden && s.changes.is_empty()));
                }
                if !s.forbidden {
                    cursors.insert((w.by_alice, s.space), s.cursor);
                }
            }
        }
        // Alice's private space holds only alice's writes.
        let private = st.server.space_replica(st.private).unwrap();
        prop_assert!(private.to_changes().iter().all(|c| c.hlc.node == 1));
        let alice_writes_private = writes.iter().any(|w| w.by_alice && w.to_private);
        prop_assert_eq!(private.is_empty(), !alice_writes_private);
    }
}
