//! The domain side of the fork's `entryMerge.test.ts`, adapted to the
//! composite `day`/`stash` registers (deviation `order-2`: one register per
//! task, the later write wins; HLC ordering and tie-breaks are the sync
//! layer's, tested in `iwilldo-sync`, which owns those rows).

mod common;

use common::*;
use iwilldo_domain::model::DayPlacement;
use iwilldo_domain::query::{day_list, stash_list};
use iwilldo_domain::{Field, TaskField, Write};

fn day(task: &str, d: &str, key: &str) -> Write {
    Write {
        id: id(task),
        field: Field::Task(TaskField::Day(Some(DayPlacement {
            date: date(d),
            key: key.into(),
        }))),
    }
}

/// `entryMerge.test.ts:270`/`:448` (order-2): a second schedule replaces
/// the first, in one batch or across two; the task is on one day only.
#[test]
fn a_later_schedule_replaces_the_earlier_one() {
    let base = space().with_task(task("t", "s", "V"));
    for batches in [
        vec![vec![
            day("t", "2026-03-01", "a"),
            day("t", "2026-03-02", "b"),
        ]],
        vec![
            vec![day("t", "2026-03-01", "a")],
            vec![day("t", "2026-03-02", "b")],
        ],
    ] {
        let mut space = base.clone();
        for batch in &batches {
            space.apply(batch);
        }
        assert_eq!(day_list(&space, date("2026-03-01")).todo, vec![]);
        assert_eq!(day_list(&space, date("2026-03-02")).todo, ids(&["t"]));
    }
}

/// `entryMerge.test.ts:608` "allows one daily and one stash entry for the
/// same task".
#[test]
fn a_task_has_one_day_and_independently_one_stash_position() {
    let mut space = space().with_task(task("t", "s", "V"));
    space.apply(&[
        day("t", "2026-03-01", "a"),
        Write {
            id: id("t"),
            field: Field::Task(TaskField::Stash(Some("V".into()))),
        },
    ]);
    assert_eq!(day_list(&space, date("2026-03-01")).todo, ids(&["t"]));
    assert_eq!(stash_list(&space).todo, ids(&["t"]));
}

/// `entryMerge.test.ts:657` "does not write when a winning replacement is
/// delivered again": a redelivered move changes nothing.
#[test]
fn a_redelivered_move_changes_nothing() {
    let mut space = space().with_task(task("t", "s", "V"));
    let write = day("t", "2026-03-02", "b");
    space.apply(std::slice::from_ref(&write));
    let once = space.clone();
    space.apply(std::slice::from_ref(&write));
    assert_eq!(space, once);
}
