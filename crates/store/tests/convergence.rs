//! PLAN §3: any interleaving of local edits, server-side writes and syncs
//! across N replicas of two users sharing spaces (skewed clocks, lost
//! requests, lost responses, duplicated and reordered deliveries, restarts,
//! sign-outs) converges, after a final full sync round, to one state per
//! space on the server, on every device in memory and on every device's
//! disk, equal to every write merged; nothing leaks across spaces. The same
//! holds when the server database is restored from a backup or replaced in
//! between (Idid ADR 0004 Amendment 1: no write is lost), and across
//! dataset resets (only writes made against the current dataset survive;
//! old data is never re-sent).
//!
//! Case count: `PROPTEST_CASES` (default 256; the M1 gate runs 10 000).

mod common;

use common::sim::{
    Fate, LocalOp, Op, Pick, World, op, op_with_dataset_resets, op_with_restores, skew,
};
use iwilldo_domain::Kind;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig {
        // Shrinking a multi-device history is slow and rarely needed.
        max_shrink_iters: 2_000,
        ..ProptestConfig::default()
    })]

    #[test]
    fn replicas_converge_after_a_full_sync_round(
        alice in proptest::collection::vec(skew(), 1..=3),
        bob in proptest::collection::vec(skew(), 1..=2),
        ops in proptest::collection::vec(op(), 1..80),
    ) {
        let mut world = World::new(&alice, &bob);
        for op in &ops {
            world.run(op);
        }
        world.final_round();
        world.assert_converged();
    }

    #[test]
    fn replicas_converge_across_server_restores(
        alice in proptest::collection::vec(skew(), 1..=2),
        bob in proptest::collection::vec(skew(), 1..=2),
        ops in proptest::collection::vec(op_with_restores(), 1..80),
    ) {
        let mut world = World::new(&alice, &bob);
        for op in &ops {
            world.run(op);
        }
        world.final_round();
        world.assert_converged();
    }

    #[test]
    fn replicas_converge_across_dataset_resets(
        alice in proptest::collection::vec(skew(), 1..=2),
        bob in proptest::collection::vec(skew(), 1..=2),
        ops in proptest::collection::vec(op_with_dataset_resets(), 1..80),
    ) {
        let mut world = World::new(&alice, &bob);
        world.sync_all();
        for op in &ops {
            world.run(op);
        }
        world.final_round();
        world.assert_converged();
    }
}

/// The harness exercises what it claims to: a fixed history with every kind
/// of op reaches resends, exports and forbidden requests.
#[test]
fn the_harness_reaches_the_interesting_paths() {
    let mut world = World::new(&[0, 5_000], &[-3_000]);
    world.sync_all();
    let kinds = [
        Kind::Folder,
        Kind::Project,
        Kind::Section,
        Kind::Task,
        Kind::Checklist,
        Kind::Template,
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        world.run(&Op::Local(
            Pick(i as u32),
            LocalOp::Create(Pick(i as u32), kind, i as u64),
        ));
    }
    world.run(&Op::Local(Pick(0), LocalOp::Generate(Pick(0), 0)));
    world.run(&Op::Local(Pick(2), LocalOp::Generate(Pick(0), 0)));
    world.run(&Op::Sync(Pick(0), Fate::Delivered, None));
    world.run(&Op::ServerSnapshot);
    world.run(&Op::Sync(Pick(1), Fate::LostResponse, Some(2)));
    world.run(&Op::Sync(Pick(2), Fate::Delivered, None));
    world.run(&Op::Local(Pick(2), LocalOp::Edit(Pick(0), Pick(0), 7)));
    world.run(&Op::Local(Pick(0), LocalOp::Move(Pick(0), Pick(0), 3)));
    world.run(&Op::Local(Pick(0), LocalOp::Trash(Pick(0), Pick(0), true)));
    world.run(&Op::Local(Pick(1), LocalOp::Delete(Pick(0), Pick(1))));
    world.run(&Op::Snoop(Pick(2)));
    world.run(&Op::ServerWrite(Pick(0), 4));
    // A server-side write survives a restore only once a device has it.
    world.run(&Op::Sync(Pick(1), Fate::Delivered, None));
    world.run(&Op::ServerRestore(Pick(0)));
    world.final_round();
    world.assert_converged();
    assert!(world.resends > 0, "a restore made devices re-send");

    world.run(&Op::Local(Pick(2), LocalOp::Edit(Pick(0), Pick(1), 9)));
    world.run(&Op::DatasetReset);
    world.run(&Op::ServerWrite(Pick(0), 3));
    world.final_round();
    world.assert_converged();
    assert_eq!(world.dataset_resets, 1);
    assert!(world.exports > 0, "an unsynced edit was exported");
}
