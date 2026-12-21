//! Ported fork tests (`docs/test-port.md`), adapted to per-field LWW
//! registers: the fork merges whole rows with per-column clocks, a creation
//! clock and a delete clock (`apps/slices/src/common/changes.test.ts`), and
//! keeps day and stash placements as entry rows merged per task
//! (`apps/slices/src/space/entryMerge.test.ts`). In IWillDo a row is a set
//! of registers, a delete is the final `deleted` register, a trash/restore
//! is the `trashed_at` register, and a task's day and stash are its `day`
//! and `stash` composite registers. Each test names the fork test it ports.

mod common;

use common::{deleted, id, shuffle, space};
use iwilldo_domain::{DayPlacement, Field, Home, Id, Kind, LocalDate, TaskField};
use iwilldo_sync::{Applied, Change, Hlc, HlcClock, SpaceReplica};

const CLIENT1: u64 = 1;
const CLIENT2: u64 = 2;

fn at(wall_ms: i64, node: u64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 1,
        node,
    }
}

fn task(t: Id, field: TaskField, hlc: Hlc) -> Change {
    Change {
        id: t,
        field: Field::Task(field),
        hlc,
    }
}

/// A creation as the domain writes it: `created_at`, the title and the home.
fn create(t: Id, title: &str, hlc: Hlc) -> Vec<Change> {
    vec![
        task(t, TaskField::CreatedAt(100), hlc),
        task(t, TaskField::Title(title.into()), hlc),
        task(
            t,
            TaskField::Home(Home {
                section: id(0x5ec),
                key: "a".into(),
            }),
            hlc,
        ),
    ]
}

fn state(batches: &[&[Change]]) -> SpaceReplica {
    let mut s = SpaceReplica::new(space());
    for b in batches {
        s.apply_all(b.iter());
    }
    s
}

fn value(s: &SpaceReplica, t: Id, f: TaskField) -> Option<Field> {
    s.get(t, Field::Task(f).key()).map(|r| r.field.clone())
}

fn title_of(s: &SpaceReplica, t: Id) -> Option<Field> {
    value(s, t, TaskField::Title(String::new()))
}

fn trashed_at(s: &SpaceReplica, t: Id) -> Option<Field> {
    value(s, t, TaskField::TrashedAt(None))
}

fn title(v: &str) -> Option<Field> {
    Some(Field::Task(TaskField::Title(v.into())))
}

fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    (0..items.len())
        .flat_map(|i| {
            let mut rest = items.to_vec();
            let item = rest.remove(i);
            permutations(&rest).into_iter().map(move |mut p| {
                p.insert(0, item.clone());
                p
            })
        })
        .collect()
}

// ─────────────── restoring deleted entities (trash/restore) ───────────────

struct Restore {
    t: Id,
    created: Vec<Change>,
    trashed: Vec<Change>,
    stale_edit: Vec<Change>,
    restored: Vec<Change>,
}

fn restore_fixture() -> Restore {
    let t = id(0x7e57);
    Restore {
        t,
        created: create(t, "created", at(10, CLIENT1)),
        trashed: vec![task(t, TaskField::TrashedAt(Some(20)), at(20, CLIENT1))],
        // An offline client that never saw the trash edits the title later.
        stale_edit: vec![task(t, TaskField::Title("stale".into()), at(40, CLIENT2))],
        restored: vec![task(t, TaskField::TrashedAt(None), at(30, CLIENT1))],
    }
}

/// changes.test.ts:449 "converges on the restored row in every arrival order".
#[test]
fn restore_converges_in_every_arrival_order() {
    let f = restore_fixture();
    let inputs = [&f.created, &f.trashed, &f.stale_edit, &f.restored];
    let states: Vec<SpaceReplica> = permutations(&inputs)
        .into_iter()
        .map(|order| {
            let batches: Vec<&[Change]> = order.iter().map(|b| b.as_slice()).collect();
            state(&batches)
        })
        .collect();
    assert_eq!(states.len(), 24);
    let first = &states[0];
    assert_eq!(
        trashed_at(first, f.t),
        Some(Field::Task(TaskField::TrashedAt(None))),
        "restored"
    );
    // Deviation (trash-1): the concurrent title edit survives the restore.
    assert_eq!(title_of(first, f.t), title("stale"));
    for s in &states {
        assert_eq!(s, first);
    }
}

/// changes.test.ts:462 "lets a later delete win over an earlier restore in
/// either order" (a later trash, and a later tombstone).
#[test]
fn a_later_trash_or_delete_beats_an_earlier_restore() {
    let f = restore_fixture();
    let later_trash = vec![task(f.t, TaskField::TrashedAt(Some(50)), at(50, CLIENT2))];
    for order in [
        [&f.created, &f.restored, &later_trash],
        [&later_trash, &f.restored, &f.created],
    ] {
        let s = state(&[order[0], order[1], order[2]]);
        assert_eq!(
            trashed_at(&s, f.t),
            Some(Field::Task(TaskField::TrashedAt(Some(50))))
        );
    }
    let delete = vec![Change {
        id: f.t,
        field: deleted(Kind::Task, true),
        hlc: at(50, CLIENT2),
    }];
    for order in [
        [&f.created, &f.restored, &delete],
        [&delete, &f.restored, &f.created],
    ] {
        let s = state(&[order[0], order[1], order[2]]);
        assert!(s.is_tombstoned(f.t));
        assert_eq!(s.registers_of(f.t).count(), 1);
    }
}

/// changes.test.ts:483 "performs no writes when a restore is replayed".
#[test]
fn replaying_a_restore_writes_nothing() {
    let f = restore_fixture();
    let mut s = state(&[&f.created, &f.trashed, &f.restored]);
    let before = s.clone();
    let replay: Vec<Change> = [&f.restored, &f.trashed]
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    assert!(s.apply_all(&replay).is_empty());
    assert_eq!(s, before);
}

// ───────────── rival creations (deterministic ids: generation) ─────────────

/// changes.test.ts:728 "basic: earlier creator's title preserved when later
/// creator merges in" and :769 "symmetry". In IWillDo two replicas create
/// the same id only by deterministic generation, stamped
/// `Hlc::generated(date)` with deterministic values; if the values ever
/// differ (the template changed between the two runs), the equal stamps are
/// broken by value, the same way in either arrival order (deviation sync-2:
/// not "the earliest creation wins").
#[test]
fn rival_generations_converge_in_either_order() {
    let t = id(0x1e57);
    let g = Hlc::generated(LocalDate::from_ymd(2026, 12, 20).unwrap());
    let one = vec![
        task(t, TaskField::CreatedAt(100), g),
        task(t, TaskField::Title("client1-title".into()), g),
    ];
    let two = vec![
        task(t, TaskField::CreatedAt(100), g),
        task(t, TaskField::Title("client2-title".into()), g),
    ];
    let a = state(&[&one, &two]);
    let b = state(&[&two, &one]);
    assert_eq!(a, b);
    assert_eq!(title_of(&a, t), title("client2-title"), "the larger value");
    // Identical generations (the normal case) are one write.
    let mut s = state(&[&one]);
    assert!(s.apply_all(&one).is_empty());
}

/// changes.test.ts:809 "the later creator's edit beats the earlier
/// creator's default".
#[test]
fn an_edit_beats_a_rival_creation_default() {
    let t = id(0x1e58);
    let date = LocalDate::from_ymd(2026, 12, 20).unwrap();
    let g = Hlc::generated(date);
    let generated = vec![
        task(t, TaskField::CreatedAt(100), g),
        task(t, TaskField::Title("generated".into()), g),
    ];
    let edit = vec![task(
        t,
        TaskField::Title("client2-updated-title".into()),
        // Edited early that day in UTC+12, before the day started in UTC.
        at(date.utc_midnight_ms() - 10 * 3_600_000, CLIENT2),
    )];
    for order in [[&generated, &edit], [&edit, &generated]] {
        let s = state(&[order[0], order[1]]);
        assert_eq!(title_of(&s, t), title("client2-updated-title"));
        assert_eq!(
            value(&s, t, TaskField::CreatedAt(0)),
            Some(Field::Task(TaskField::CreatedAt(100)))
        );
    }
}

/// changes.test.ts:881 "keeps a field only the later creator set".
#[test]
fn a_field_only_one_creator_set_is_kept() {
    let t = id(0x1e59);
    let first = create(t, "first", at(10, CLIENT1));
    let mut later = create(t, "later", at(20, CLIENT2));
    later.push(task(
        t,
        TaskField::Description("notes".into()),
        at(30, CLIENT2),
    ));
    let s = state(&[&first, &later]);
    assert_eq!(
        value(&s, t, TaskField::Description(String::new())),
        Some(Field::Task(TaskField::Description("notes".into())))
    );
}

/// changes.test.ts:919 "keeps both creators' edits in either arrival order".
#[test]
fn both_creators_edits_are_kept_in_either_order() {
    let t = id(0x1e5a);
    let home = |k: &str| {
        TaskField::Home(Home {
            section: id(0x5ec),
            key: k.into(),
        })
    };
    let mut phone = create(t, "phone", at(10, 3));
    phone.push(task(t, home("b"), at(15, 3)));
    let mut laptop = create(t, "laptop", at(20, 4));
    laptop.push(task(
        t,
        TaskField::Description("laptop notes".into()),
        at(90, 4),
    ));
    let a = state(&[&phone, &laptop]);
    let b = state(&[&laptop, &phone]);
    assert_eq!(a, b);
    assert_eq!(
        value(&a, t, TaskField::Description(String::new())),
        Some(Field::Task(TaskField::Description("laptop notes".into())))
    );
    // Per-field LWW: the later creation's home (20) beats the phone's move (15).
    assert_eq!(value(&a, t, home("")), Some(Field::Task(home("a"))));
}

/// changes.test.ts:953 "delete still wins regardless of creation order".
#[test]
fn delete_wins_regardless_of_creation_order() {
    let t = id(0xde1);
    let created = create(t, "client1-title", at(10, CLIENT1));
    let mut deleted_by_2 = create(t, "client2-title", at(20, CLIENT2));
    deleted_by_2.push(Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(25, CLIENT2),
    });
    for order in [[&created, &deleted_by_2], [&deleted_by_2, &created]] {
        let s = state(&[order[0], order[1]]);
        assert!(s.is_tombstoned(t));
        assert_eq!(s.registers_of(t).count(), 1);
    }
}

/// changes.test.ts:1017 "local delete tombstone wins over incoming stale
/// update" (the update is even newer than the delete).
#[test]
fn a_tombstone_wins_over_a_newer_update() {
    let t = id(0xde2);
    let mut local = create(t, "deleted-title", at(10, CLIENT1));
    let tombstone = Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(25, CLIENT1),
    };
    local.push(tombstone.clone());
    let mut s = state(&[&local]);
    let stale = task(
        t,
        TaskField::Title("stale-remote-update".into()),
        at(30, CLIENT2),
    );
    assert_eq!(s.apply(&stale), Applied::Rejected);
    assert!(s.is_tombstoned(t));
    let r = s.get(t, tombstone.field.key()).unwrap();
    assert_eq!(r.hlc, tombstone.hlc, "the tombstone keeps its writer");
}

/// changes.test.ts:1083 "rejects an incoming recreation after a local
/// tombstone" (and again on redelivery).
#[test]
fn a_recreation_after_a_tombstone_is_rejected() {
    let t = id(0xde3);
    let mut local = create(t, "scheduled", at(10, CLIENT1));
    local.push(Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(20, CLIENT1),
    });
    let mut s = state(&[&local]);
    let before = s.clone();
    let recreate = create(t, "rescheduled", at(30, CLIENT2));
    for _ in 0..2 {
        for c in &recreate {
            assert_eq!(s.apply(c), Applied::Rejected);
        }
        assert_eq!(s, before);
    }
}

/// changes.test.ts:1139 "an incoming tombstone deletes an invalid local
/// recreation" (local edits made after the remote delete).
#[test]
fn an_incoming_tombstone_deletes_newer_local_edits() {
    let t = id(0xde4);
    let mut s = state(&[&create(t, "scheduled", at(10, CLIENT1))]);
    s.apply_all(&create(t, "rescheduled", at(30, CLIENT1)));
    let tombstone = Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(20, CLIENT2),
    };
    assert_eq!(s.apply(&tombstone), Applied::Won);
    assert!(s.is_tombstoned(t));
    assert_eq!(s.registers_of(t).count(), 1);
    assert_eq!(title_of(&s, t), None);
}

/// changes.test.ts:1208 "new entity from remote inserts normally when no
/// local record exists".
#[test]
fn a_new_remote_entity_is_inserted_as_is() {
    let t = id(0xde5);
    let incoming = create(t, "remote-title", at(15, 7));
    let mut s = SpaceReplica::new(space());
    assert_eq!(s.apply_all(&incoming).len(), incoming.len());
    assert_eq!(title_of(&s, t), title("remote-title"));
    assert_eq!(s.get(t, incoming[1].field.key()).unwrap().hlc.node, 7);
}

/// changes.test.ts:1290 "merges repeated records for one entity against the
/// planned state" (a creation and its tombstone in one batch).
#[test]
fn a_create_and_its_tombstone_in_one_batch() {
    let t = id(0xde6);
    let mut batch = create(t, "short-lived", at(10, 7));
    batch.push(Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(20, 7),
    });
    let s = state(&[&batch]);
    assert!(s.is_tombstoned(t));
    assert_eq!(s.registers_of(t).count(), 1);
    assert_eq!(s.kind_of(t), Some(Kind::Task));
}

/// changes.test.ts:1332 "merges updates of one creation by field (same
/// createdAt)".
#[test]
fn an_update_of_a_shared_creation_is_not_dropped() {
    let t = id(0xde7);
    let created = create(t, "original", at(10, CLIENT1));
    let mut s = state(&[&created]);
    let update = task(
        t,
        TaskField::Title("updated-by-remote".into()),
        at(20, CLIENT1),
    );
    assert_eq!(s.apply(&update), Applied::Won);
    assert_eq!(title_of(&s, t), title("updated-by-remote"));
}

// ───────────────────────── idempotent merge retries ─────────────────────────

/// changes.test.ts:1566 "performs no writes when create, update, or delete
/// inputs are replayed".
#[test]
fn replayed_create_update_and_delete_write_nothing() {
    let t = id(0x1d0);
    let created = create(t, "created", at(10, 7));
    let updated = vec![task(t, TaskField::Title("updated".into()), at(20, 7))];
    let deleted_ = vec![Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(30, 7),
    }];
    for (setup, input) in [
        (vec![], &created),
        (created.clone(), &updated),
        (created.clone(), &deleted_),
    ] {
        let mut s = state(&[&setup, input]);
        let before = s.clone();
        assert!(s.apply_all(input.iter()).is_empty(), "a replay won");
        assert_eq!(s, before);
    }
}

/// changes.test.ts:1696 "converges monotonically when changes arrive in
/// different orders" (and replaying either order changes nothing).
#[test]
fn causal_and_reverse_orders_converge() {
    let t = id(0x1d1);
    let created = create(t, "created", at(10, 7));
    let updated = vec![task(t, TaskField::Title("updated".into()), at(20, 7))];
    let deleted_ = vec![Change {
        id: t,
        field: deleted(Kind::Task, true),
        hlc: at(30, 7),
    }];
    let mut causal = state(&[&created, &updated, &deleted_]);
    let mut reverse = state(&[&deleted_, &updated, &created]);
    assert_eq!(causal, reverse);
    assert!(causal.is_tombstoned(t));
    let (c0, r0) = (causal.clone(), reverse.clone());
    for b in [&deleted_, &updated, &created] {
        causal.apply_all(b.iter());
    }
    for b in [&created, &updated, &deleted_] {
        reverse.apply_all(b.iter());
    }
    assert_eq!(causal, c0);
    assert_eq!(reverse, r0);
}

/// changes.test.ts:1783 "chooses the same tombstone for concurrent deletes".
#[test]
fn concurrent_deletes_keep_the_newest_tombstone() {
    let t = id(0x1d2);
    let created = create(t, "delete me", at(10, 7));
    let del = |hlc| {
        vec![Change {
            id: t,
            field: deleted(Kind::Task, true),
            hlc,
        }]
    };
    let earlier = del(at(20, 0xa));
    let later = del(at(30, 0xb));
    let a = state(&[&created, &earlier, &later]);
    let b = state(&[&created, &later, &earlier]);
    assert_eq!(a, b);
    let key = deleted(Kind::Task, true).key();
    assert_eq!(a.get(t, key).unwrap().hlc, at(30, 0xb));
}

/// changes.test.ts:1840 "uses clientId to break ties between deletes with
/// equal timestamps": the node id breaks equal wall clocks.
#[test]
fn equal_clock_deletes_break_by_node() {
    let t = id(0x1d3);
    let created = create(t, "delete me", at(10, 7));
    let del = |node| {
        vec![Change {
            id: t,
            field: deleted(Kind::Task, true),
            hlc: at(20, node),
        }]
    };
    let (a_del, b_del) = (del(0xa), del(0xb));
    let a_first = state(&[&created, &a_del, &b_del]);
    let b_first = state(&[&created, &b_del, &a_del]);
    assert_eq!(a_first, b_first);
    let key = deleted(Kind::Task, true).key();
    assert_eq!(a_first.get(t, key).unwrap().hlc.node, 0xb);
}

/// changes.test.ts:2064 "ignores an incoming update already superseded by
/// local state".
#[test]
fn a_superseded_update_is_ignored() {
    let t = id(0x1d4);
    let mut s = state(&[&create(t, "created", at(10, CLIENT1))]);
    s.apply(&task(
        t,
        TaskField::Title("newer local title".into()),
        at(30, CLIENT1),
    ));
    s.apply(&task(
        t,
        TaskField::Description(String::new()),
        at(30, CLIENT1),
    ));
    let before = s.clone();
    let stale = task(
        t,
        TaskField::Title("stale remote title".into()),
        at(20, CLIENT2),
    );
    assert_eq!(s.apply(&stale), Applied::Lost);
    assert_eq!(s, before);
}

// ─────────────── entry merge: the `day` and `stash` registers ───────────────

fn day(date: (i32, u32, u32), key: &str) -> TaskField {
    TaskField::Day(Some(DayPlacement {
        date: LocalDate::from_ymd(date.0, date.1, date.2).unwrap(),
        key: key.into(),
    }))
}

fn day_of(s: &SpaceReplica, t: Id) -> Option<Field> {
    value(s, t, TaskField::Day(None))
}

/// entryMerge.test.ts:270 "replaces an older task entry before the uniqhash
/// insert": a newer schedule replaces the task's day.
#[test]
fn a_newer_schedule_replaces_the_day() {
    let t = id(0xe1);
    let mut s = state(&[&[task(t, day((2026, 12, 21), "V"), at(10, 0xa))]]);
    assert_eq!(
        s.apply(&task(t, day((2026, 12, 24), "V"), at(20, 0xb))),
        Applied::Won
    );
    assert_eq!(day_of(&s, t), Some(Field::Task(day((2026, 12, 24), "V"))));
}

/// entryMerge.test.ts:306 "tombstones an older incoming duplicate and keeps
/// the current entry".
#[test]
fn an_older_schedule_loses() {
    let t = id(0xe2);
    let mut s = state(&[&[task(t, day((2026, 12, 21), "V"), at(40, 0xa))]]);
    assert_eq!(
        s.apply(&task(t, day((2026, 12, 24), "V"), at(20, 0xb))),
        Applied::Lost
    );
    assert_eq!(day_of(&s, t), Some(Field::Task(day((2026, 12, 21), "V"))));
}

/// entryMerge.test.ts:448 "resolves duplicates split across changesets
/// before inserting": two schedules in one batch keep the newer one, in
/// either batch order.
#[test]
fn two_schedules_in_one_batch_keep_the_newer() {
    let t = id(0xe3);
    let first = task(t, day((2026, 12, 21), "V"), at(10, 0xa));
    let second = task(t, day((2026, 12, 22), "V"), at(20, 0xb));
    for batch in [
        [first.clone(), second.clone()],
        [second.clone(), first.clone()],
    ] {
        let s = state(&[&batch]);
        assert_eq!(day_of(&s, t), Some(second.field.clone()));
    }
}

/// entryMerge.test.ts:490 "merges repeated records for the same entry across
/// changesets": a schedule and its unschedule in one batch.
#[test]
fn a_schedule_and_its_unschedule_in_one_batch() {
    let t = id(0xe4);
    let batch = [
        task(t, day((2026, 12, 21), "V"), at(10, 0xa)),
        task(t, TaskField::Day(None), at(20, 0xa)),
    ];
    let s = state(&[&batch]);
    assert_eq!(day_of(&s, t), Some(Field::Task(TaskField::Day(None))));
}

/// entryMerge.test.ts:538 "uses entry id as a deterministic creation-time
/// tie-breaker": equal clocks break by node, and equal stamps by value.
#[test]
fn equal_clock_schedules_break_deterministically() {
    let t = id(0xe5);
    let a = task(t, day((2026, 12, 21), "V"), at(10, 0xa));
    let b = task(t, day((2026, 12, 22), "V"), at(10, 0xb));
    let merged = state(&[&[a.clone(), b.clone()]]);
    assert_eq!(merged, state(&[&[b.clone(), a]]));
    assert_eq!(day_of(&merged, t), Some(b.field.clone()), "node 0xb > 0xa");
    // Same stamp (deterministic generation), different values: by value.
    let g = Hlc::generated(LocalDate::from_ymd(2026, 12, 21).unwrap());
    let x = task(t, day((2026, 12, 21), "V"), g);
    let y = task(t, day((2026, 12, 21), "W"), g);
    let one = state(&[&[x.clone(), y.clone()]]);
    assert_eq!(one, state(&[&[y.clone(), x]]));
    assert_eq!(day_of(&one, t), Some(y.field));
}

/// entryMerge.test.ts:608 "allows one daily and one stash entry for the same
/// task": the day and the stash are independent registers.
#[test]
fn a_task_has_one_day_and_independently_one_stash() {
    let t = id(0xe6);
    let batch = [
        task(t, day((2026, 12, 21), "V"), at(10, 0xa)),
        task(t, TaskField::Stash(Some("a".into())), at(20, 0xa)),
    ];
    let s = state(&[&batch]);
    assert_eq!(day_of(&s, t), Some(batch[0].field.clone()));
    assert_eq!(
        value(&s, t, TaskField::Stash(None)),
        Some(batch[1].field.clone())
    );
}

/// entryMerge.test.ts:657 "does not write when a winning replacement is
/// delivered again".
#[test]
fn a_winning_schedule_redelivered_writes_nothing() {
    let t = id(0xe7);
    let mut s = state(&[&[task(t, day((2026, 12, 21), "V"), at(10, 0xa))]]);
    let newer = task(t, day((2026, 12, 24), "V"), at(20, 0xb));
    assert_eq!(s.apply(&newer), Applied::Won);
    let before = s.clone();
    assert_eq!(s.apply(&newer), Applied::Lost);
    assert_eq!(s, before);
}

/// entryMerge.test.ts:701 "reuses a losing tombstone without writing on
/// redelivery": a losing schedule redelivered stays lost.
#[test]
fn a_losing_schedule_redelivered_writes_nothing() {
    let t = id(0xe8);
    let mut s = state(&[&[task(t, day((2026, 12, 21), "V"), at(40, 0xa))]]);
    let stale = task(t, day((2026, 12, 24), "V"), at(20, 0xb));
    assert_eq!(s.apply(&stale), Applied::Lost);
    let before = s.clone();
    assert_eq!(s.apply(&stale), Applied::Lost);
    assert_eq!(s, before);
}

/// entryMerge.test.ts:770 "satisfies the replay fixed-point property across
/// generated conflicts": for day and stash, both input orders and all
/// earlier/later/equal stamp pairs, one merge settles and a replay writes
/// nothing.
#[test]
fn day_and_stash_replays_are_fixed_points() {
    let t = id(0xe9);
    let earlier = at(10, 0xa);
    let later = at(20, 0xb);
    for register in ["day", "stash"] {
        for (left_at, right_at) in [(earlier, later), (later, earlier), (earlier, earlier)] {
            for forward in [true, false] {
                let make = |k: &str, hlc| match register {
                    "day" => task(t, day((2026, 12, 21), k), hlc),
                    _ => task(t, TaskField::Stash(Some(k.into())), hlc),
                };
                let (left, right) = (make("a", left_at), make("b", right_at));
                let input = if forward {
                    vec![left, right]
                } else {
                    vec![right, left]
                };
                let mut s = state(&[&input]);
                let settled = s.clone();
                assert!(s.apply_all(&input).is_empty(), "{register} {forward}");
                assert_eq!(s, settled);
                // Both orders agree.
                let mut rev = input.clone();
                rev.reverse();
                assert_eq!(state(&[&rev]), settled);
            }
        }
    }
}

// ─────────────────────────── hybrid logical clock ───────────────────────────

/// hlc.test.ts:20 "orders physical, logical, and actor components".
#[test]
fn hlc_orders_wall_counter_then_node() {
    let a = Hlc {
        wall_ms: 100,
        counter: 1,
        node: 1,
    };
    let b = Hlc { counter: 2, ..a };
    let c = Hlc { node: 2, ..b };
    let d = Hlc {
        wall_ms: 101,
        counter: 0,
        node: 0,
    };
    assert!(a < b && b < c && c < d);
}

/// hlc.test.ts:28 "ticks after remote time even when the wall clock is
/// behind".
#[test]
fn hlc_ticks_after_remote_time() {
    let mut c = HlcClock::new(1);
    c.observe(
        Hlc {
            wall_ms: 200,
            counter: 5,
            node: 9,
        },
        100,
    );
    assert_eq!(
        c.tick(100),
        Hlc {
            wall_ms: 200,
            counter: 7,
            node: 1
        }
    );
}

/// hlc.test.ts:42 "remains monotonic when wall time moves backwards".
#[test]
fn hlc_is_monotonic_when_wall_time_goes_back() {
    let mut c = HlcClock::restore(Hlc {
        wall_ms: 200,
        counter: 5,
        node: 1,
    });
    assert_eq!(
        c.tick(100),
        Hlc {
            wall_ms: 200,
            counter: 6,
            node: 1
        }
    );
}

/// hlc.test.ts:105 "continues after a persisted high-water mark on restart"
/// (the store side: `DeviceStore::load` returns a `last_hlc` at or after
/// every stored stamp, tested in iwilldo-store).
#[test]
fn hlc_continues_after_a_persisted_high_water_mark() {
    let mut first = HlcClock::new(1);
    let persisted = first.tick(1_700_000_000_000);
    let mut restarted = HlcClock::restore(persisted);
    assert!(restarted.tick(1_700_000_000_000 - 7_200_000) > persisted);
}

/// Sanity for the property tests' fixtures: shuffles are permutations.
#[test]
fn shuffle_is_a_permutation() {
    let mut v: Vec<u32> = (0..50).collect();
    shuffle(&mut v, 7);
    let mut sorted = v.clone();
    sorted.sort();
    assert_eq!(sorted, (0..50).collect::<Vec<_>>());
}
