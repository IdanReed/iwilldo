//! Property tests for `SpaceReplica` (PLAN §3 invariants; the fork's
//! `changes.property.test.ts`, adapted to per-field LWW registers): merge is
//! commutative, associative and idempotent; every arrival order converges;
//! replays write nothing; each register holds its winning write; gossiping
//! replicas settle; tombstones and trash survive concurrent edits; composite
//! moves are never split; generated stamps lose to any real edit.
//!
//! Case count: `PROPTEST_CASES` (default 256; the M1 gate runs 10 000).

mod common;

use std::collections::BTreeMap;

use common::*;
use iwilldo_domain::{
    DayPlacement, Field, FieldKey, Home, Id, Kind, LocalDate, SpaceInfo, TaskField,
};
use iwilldo_sync::{
    API_VERSION, Applied, Change, Hlc, SpaceReplica, SpaceSyncRequest, SpaceSyncResponse,
    SyncRequest, SyncResponse, canonical_value,
};
use proptest::prelude::*;

/// Splits `v` at two cut points (taken modulo its length).
fn split3(v: &[Change], i: usize, j: usize) -> (&[Change], &[Change], &[Change]) {
    let n = v.len();
    let (mut i, mut j) = (i % (n + 1), j % (n + 1));
    if i > j {
        std::mem::swap(&mut i, &mut j);
    }
    (&v[..i], &v[i..j], &v[j..])
}

/// The expected registers, computed without `SpaceReplica`: per id, a winning
/// `Deleted(true)` leaves only itself (the newest one); otherwise each
/// register holds the greatest write by (tombstone rank, stamp, value).
fn oracle(changes: &[Change]) -> BTreeMap<(Id, FieldKey), (Field, Hlc)> {
    let rank = |c: &Change| {
        (
            c.field.deleted_value() == Some(true),
            c.hlc,
            canonical_value(&c.field),
        )
    };
    let mut out: BTreeMap<(Id, FieldKey), (Field, Hlc)> = BTreeMap::new();
    let mut ids: Vec<Id> = changes.iter().map(|c| c.id).collect();
    ids.sort();
    ids.dedup();
    for id in ids {
        let of_id: Vec<&Change> = changes.iter().filter(|c| c.id == id).collect();
        let tombstone = of_id
            .iter()
            .filter(|c| c.field.deleted_value() == Some(true))
            .max_by_key(|c| rank(c));
        if let Some(t) = tombstone {
            out.insert(t.key(), (t.field.clone(), t.hlc));
            continue;
        }
        for c in of_id {
            let better = out
                .get(&c.key())
                .is_none_or(|(f, h)| rank(c) > (false, *h, canonical_value(f)));
            if better {
                out.insert(c.key(), (c.field.clone(), c.hlc));
            }
        }
    }
    out
}

fn registers(s: &SpaceReplica) -> BTreeMap<(Id, FieldKey), (Field, Hlc)> {
    s.registers()
        .map(|(id, r)| ((id, r.field.key()), (r.field.clone(), r.hlc)))
        .collect()
}

proptest! {
    // Fork changes.property.test.ts:550 "converges to the same state in every
    // arrival order".
    #[test]
    fn apply_order_does_not_matter(
        (cs, shuffled) in changes(60).prop_flat_map(|cs| (Just(cs.clone()), Just(cs).prop_shuffle()))
    ) {
        prop_assert_eq!(state_of(&cs), state_of(&shuffled));
    }

    // Fork :554 "merges a whole batch like the same uploads one by one":
    // one `apply_all` and per-change `apply`s, and batches of any size,
    // reach the same state.
    #[test]
    fn batch_matches_one_by_one(cs in changes(60), cut in any::<usize>()) {
        let batched = state_of(&cs);
        let mut one = SpaceReplica::new(space());
        for c in &cs {
            one.apply(c);
        }
        prop_assert_eq!(&batched, &one);
        let cut = cut % (cs.len() + 1);
        let mut two = state_of(&cs[..cut]);
        two.apply_all(&cs[cut..]);
        prop_assert_eq!(&batched, &two);
    }

    // Fork :558 "performs no writes when any received upload is replayed",
    // with duplicated and reordered deliveries.
    #[test]
    fn duplicated_and_redelivered_changes_are_idempotent(
        cs in changes(60),
        dup_idx in proptest::collection::vec(any::<prop::sample::Index>(), 0..40),
        seed in any::<u64>(),
    ) {
        let once = state_of(&cs);
        let mut noisy = cs.clone();
        if !cs.is_empty() {
            noisy.extend(dup_idx.iter().map(|i| i.get(&cs).clone()));
        }
        shuffle(&mut noisy, seed);
        let mut twice = state_of(&noisy);
        prop_assert_eq!(&once, &twice);
        let mut replay = cs.clone();
        shuffle(&mut replay, seed ^ 0x9e37);
        for c in &replay {
            prop_assert_ne!(twice.apply(c), Applied::Won, "a replay won: {:?}", c);
        }
        prop_assert_eq!(&once, &twice);
    }

    // Fork :562 "keeps lifecycle clocks at their maximum and picks each
    // field's winning write": every register holds its winning write, a
    // tombstone the newest `Deleted(true)`.
    #[test]
    fn each_register_holds_its_winning_write(cs in changes(60), seed in any::<u64>()) {
        let mut order = cs.clone();
        shuffle(&mut order, seed);
        let s = state_of(&order);
        prop_assert_eq!(registers(&s), oracle(&cs));
        for c in &cs {
            prop_assert_eq!(s.kind_of(c.id), Some(c.field.kind()));
            let tombstoned = cs.iter().any(|d| d.id == c.id && d.field.deleted_value() == Some(true));
            prop_assert_eq!(s.is_tombstoned(c.id), tombstoned);
        }
    }

    // Fork :566 "settles replicas exchanging states in any order": replicas
    // gossip full states in a random order, then in full rounds; they settle
    // within as many rounds as there are replicas, on the union of all writes.
    #[test]
    fn gossiping_replicas_settle(
        cs in changes(60),
        owners in proptest::collection::vec(0usize..3, 60),
        exchanges in proptest::collection::vec((0usize..3, 0usize..3), 0..12),
    ) {
        let mut replicas: Vec<SpaceReplica> = (0..3).map(|_| SpaceReplica::new(space())).collect();
        for (c, owner) in cs.iter().zip(&owners) {
            replicas[*owner].apply(c);
        }
        let exchange = |replicas: &mut Vec<SpaceReplica>, from: usize, to: usize| {
            if from != to {
                let sent = replicas[from].to_changes();
                replicas[to].apply_all(&sent);
            }
        };
        for (from, to) in exchanges {
            exchange(&mut replicas, from, to);
        }
        let mut rounds = 0;
        loop {
            prop_assert!(rounds <= 3, "gossip never settled");
            let before = replicas.clone();
            for from in 0..3 {
                for to in 0..3 {
                    exchange(&mut replicas, from, to);
                }
            }
            if replicas == before {
                break;
            }
            rounds += 1;
        }
        let all = state_of(&cs);
        for r in &replicas {
            prop_assert_eq!(r, &all);
        }
    }

    #[test]
    fn state_merge_is_commutative_associative_and_idempotent(
        cs in changes(60), i in any::<usize>(), j in any::<usize>()
    ) {
        let (a, b, c) = split3(&cs, i, j);
        let (a, b, c) = (state_of(a), state_of(b), state_of(c));
        let all = state_of(&cs);
        prop_assert_eq!(merge(&a, &b), merge(&b, &a));
        prop_assert_eq!(merge(&merge(&a, &b), &c), merge(&a, &merge(&b, &c)));
        prop_assert_eq!(&merge(&merge(&a, &b), &c), &all);
        prop_assert_eq!(merge(&a, &a), a.clone());
        prop_assert_eq!(merge(&all, &a), all.clone());
    }

    #[test]
    fn apply_reports_exactly_the_winning_changes(cs in changes(60)) {
        let mut s = SpaceReplica::new(space());
        for c in &cs {
            let before = s.clone();
            let applied = s.apply(c);
            prop_assert_eq!(applied == Applied::Won, s != before, "{:?}", c);
        }
        let mut t = SpaceReplica::new(space());
        let winners = t.apply_all(&cs);
        // Re-applying only the winners rebuilds the same state.
        prop_assert_eq!(state_of(&winners), t);
    }

    #[test]
    fn snapshot_round_trips_and_max_hlc_is_the_newest_register(cs in changes(60)) {
        let s = state_of(&cs);
        prop_assert_eq!(state_of(&s.to_changes()), s.clone());
        let newest = oracle(&cs).values().map(|(_, h)| *h).max().unwrap_or(Hlc::ZERO);
        prop_assert_eq!(s.max_hlc(), newest);
    }

    // PLAN §3: "trash and delete survive concurrent edits" (delete part).
    #[test]
    fn tombstone_survives_concurrent_edits(
        delete_at in hlc(),
        create_at in hlc(),
        edits in proptest::collection::vec((hlc(), live_field(Kind::Task)), 0..20),
        seed in any::<u64>(),
    ) {
        let t = pool_id(Kind::Task, 0);
        let mut cs = vec![
            Change { id: t, field: Field::Task(TaskField::CreatedAt(1_700_000_000_000)), hlc: create_at },
            Change { id: t, field: deleted(Kind::Task, true), hlc: delete_at },
        ];
        for (hlc, field) in edits {
            cs.push(Change { id: t, field, hlc });
            // A concurrent "undelete" never resurrects either.
            cs.push(Change { id: t, field: deleted(Kind::Task, false), hlc: Hlc { wall_ms: hlc.wall_ms + 100, ..hlc } });
        }
        shuffle(&mut cs, seed);
        let s = state_of(&cs);
        prop_assert!(s.is_tombstoned(t), "deleted entity resurrected");
        prop_assert_eq!(s.registers_of(t).count(), 1);
    }

    // PLAN §3: "trash and delete survive concurrent edits" (trash part): a
    // trash is one `trashed_at` write, so concurrent edits of other fields
    // never restore the task; only a newer restore does.
    #[test]
    fn trash_survives_concurrent_edits_of_other_fields(
        trash_at in hlc(),
        edits in proptest::collection::vec((hlc(), live_field(Kind::Task)), 0..20),
        seed in any::<u64>(),
    ) {
        let t = pool_id(Kind::Task, 1);
        let trash = Change { id: t, field: Field::Task(TaskField::TrashedAt(Some(1_700_000_000_050))), hlc: trash_at };
        let mut cs: Vec<Change> = edits
            .into_iter()
            .filter(|(_, f)| f.key() != trash.field.key())
            .map(|(hlc, field)| Change { id: t, field, hlc })
            .collect();
        cs.push(trash.clone());
        shuffle(&mut cs, seed);
        let s = state_of(&cs);
        prop_assert_eq!(&s.get(t, trash.field.key()).unwrap().field, &trash.field);
    }

    // PLAN §3: "a composite move is never split": `home` and `day` hold one
    // whole written value, the winning one.
    #[test]
    fn composite_moves_are_never_split(
        homes in proptest::collection::vec((home(), hlc()), 1..12),
        days in proptest::collection::vec((day(), hlc()), 1..12),
        seed in any::<u64>(),
    ) {
        let t = pool_id(Kind::Task, 0);
        let mut cs: Vec<Change> = homes
            .iter()
            .map(|(h, hlc)| Change { id: t, field: Field::Task(TaskField::Home(h.clone())), hlc: *hlc })
            .chain(days.iter().map(|(d, hlc)| Change { id: t, field: Field::Task(TaskField::Day(d.clone())), hlc: *hlc }))
            .collect();
        let expected = oracle(&cs);
        shuffle(&mut cs, seed);
        let s = state_of(&cs);
        let home_key = Field::Task(TaskField::Home(homes[0].0.clone())).key();
        let day_key = Field::Task(TaskField::Day(None)).key();
        let got_home = &s.get(t, home_key).unwrap().field;
        let got_day = &s.get(t, day_key).unwrap().field;
        prop_assert!(homes.iter().any(|(h, _)| Field::Task(TaskField::Home(h.clone())) == *got_home));
        prop_assert!(days.iter().any(|(d, _)| Field::Task(TaskField::Day(d.clone())) == *got_day));
        prop_assert_eq!(got_home, &expected[&(t, home_key)].0);
        prop_assert_eq!(got_day, &expected[&(t, day_key)].0);
    }

    // PLAN §3 / ADR 0002: generated values are stamped `Hlc::generated(date)`
    // and lose to any real edit, in any arrival order, while replicas that
    // generate the same instance converge (equal stamps break by value).
    #[test]
    fn generated_stamps_lose_to_any_real_edit(
        date_offset in 0i32..400,
        generated in proptest::collection::vec(live_field(Kind::Task), 1..8),
        rival in proptest::collection::vec(live_field(Kind::Task), 0..8),
        edits in proptest::collection::vec((live_field(Kind::Task), -86_400_000i64..86_400_000, 1u64..5), 0..8),
        seed in any::<u64>(),
    ) {
        let date = LocalDate::from_ymd(2026, 1, 1).unwrap().add_days(date_offset);
        let g = Hlc::generated(date);
        prop_assert!(g.is_generated());
        let t = pool_id(Kind::Task, 0);
        let mut cs: Vec<Change> = generated
            .iter()
            .chain(&rival)
            .map(|field| Change { id: t, field: field.clone(), hlc: g })
            .collect();
        // A real edit of the instance happens once its day has started
        // somewhere: no earlier than the date's UTC midnight minus 14 h.
        let real: Vec<Change> = edits
            .iter()
            .map(|(field, offset, node)| Change {
                id: t,
                field: field.clone(),
                hlc: Hlc { wall_ms: date.utc_midnight_ms() + offset.max(&-50_400_000), counter: 0, node: *node },
            })
            .collect();
        cs.extend(real.iter().cloned());
        shuffle(&mut cs, seed);
        let s = state_of(&cs);
        for c in &real {
            let r = s.get(t, c.field.key()).unwrap();
            prop_assert!(!r.hlc.is_generated(), "a generated value beat a real edit of {:?}", c.key());
        }
        prop_assert_eq!(registers(&s), oracle(&cs));
    }

    #[test]
    fn wire_format_round_trips(
        cs in changes(20),
        cursor in any::<u64>(),
        node in any::<u64>(),
        server_id in "[0-9a-f]{0,32}",
        dataset_id in "[0-9a-f]{0,32}",
        forbidden in any::<bool>(),
    ) {
        let req = SyncRequest {
            api_version: API_VERSION,
            node,
            server_id: server_id.clone(),
            dataset_id: dataset_id.clone(),
            spaces: vec![SpaceSyncRequest { space: space(), cursor, changes: cs.clone() }],
        };
        let json = serde_json::to_string(&req).unwrap();
        prop_assert_eq!(serde_json::from_str::<SyncRequest>(&json).unwrap(), req);
        let resp = SyncResponse {
            server_id,
            dataset_id,
            spaces: vec![SpaceSyncResponse { space: space(), cursor, changes: cs, forbidden }],
            memberships: vec![SpaceInfo { id: space(), name: "S".into(), members: vec![] }],
            profiles: vec![],
            agents: vec![],
        };
        let json = serde_json::to_vec(&resp).unwrap();
        prop_assert_eq!(serde_json::from_slice::<SyncResponse>(&json).unwrap(), resp);
    }
}

#[test]
fn day_and_home_are_whole_registers_on_the_wire() {
    let c = Change {
        id: id(1),
        field: Field::Task(TaskField::Day(Some(DayPlacement {
            date: LocalDate::from_ymd(2026, 12, 24).unwrap(),
            key: "V".into(),
        }))),
        hlc: Hlc {
            wall_ms: 5,
            counter: 1,
            node: 2,
        },
    };
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"id":"00000000-0000-0000-0000-000000000001","field":{"task":{"day":{"date":"2026-12-24","key":"V"}}},"hlc":{"wall_ms":5,"counter":1,"node":2}}"#
    );
    let h = Field::Task(TaskField::Home(Home {
        section: id(2),
        key: "a".into(),
    }));
    assert_eq!(h.key().as_string(), "task.home");
}
