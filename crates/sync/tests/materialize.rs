//! `SpaceReplica::materialize` (registers through `SpaceData::apply`) and
//! the fork's order keys in validation.

mod common;

use common::*;
use iwilldo_domain::{Field, Home, Kind, TaskField};
use iwilldo_sync::{Change, Hlc, SpaceReplica};
use proptest::prelude::*;

const NOW: i64 = 1_800_000_000_000;

fn at(wall_ms: i64, node: u64) -> Hlc {
    Hlc {
        wall_ms,
        counter: 0,
        node,
    }
}

fn task(t: iwilldo_domain::Id, f: TaskField, hlc: Hlc) -> Change {
    Change {
        id: t,
        field: Field::Task(f),
        hlc,
    }
}

fn home() -> TaskField {
    TaskField::Home(Home {
        section: id(0x5ec),
        key: "V".into(),
    })
}

#[test]
fn a_created_task_materialises_with_defaults() {
    let t = pool_id(Kind::Task, 0);
    let mut r = SpaceReplica::new(space());
    r.apply_all(&[
        task(t, TaskField::CreatedAt(NOW), at(NOW, 1)),
        task(t, TaskField::Title("milk".into()), at(NOW, 1)),
        task(t, home(), at(NOW, 1)),
    ]);
    let data = r.materialize();
    assert_eq!(data.id, space());
    let task = &data.tasks[&t];
    assert_eq!(task.title, "milk");
    assert_eq!(task.home.section, id(0x5ec));
    assert_eq!(task.day, None);
    assert_eq!(task.trashed_at, None);
}

/// changes.test.ts:2134 "ignores a live change that arrives without its
/// row": a register of an id whose creation hasn't arrived is kept (the
/// creation may come later) but materialises nothing.
#[test]
fn a_change_without_its_creation_materialises_nothing() {
    let t = pool_id(Kind::Task, 0);
    let mut r = SpaceReplica::new(space());
    r.apply(&task(t, TaskField::Title("orphan".into()), at(NOW, 2)));
    let data = r.materialize();
    assert!(data.tasks.is_empty());
    assert!(data.incomplete.contains_key(&t));
    // Once the creation arrives, it materialises with the earlier edit.
    r.apply_all(&[
        task(t, TaskField::CreatedAt(NOW), at(NOW - 5, 1)),
        task(t, home(), at(NOW - 5, 1)),
    ]);
    assert_eq!(r.materialize().tasks[&t].title, "orphan");
}

#[test]
fn a_tombstoned_entity_is_gone_for_good() {
    let t = pool_id(Kind::Task, 0);
    let mut r = SpaceReplica::new(space());
    r.apply_all(&[
        task(t, TaskField::CreatedAt(NOW), at(NOW, 1)),
        task(t, home(), at(NOW, 1)),
        task(t, TaskField::Deleted(true), at(NOW + 1, 1)),
    ]);
    let data = r.materialize();
    assert!(!data.tasks.contains_key(&t));
    assert!(data.tombstones.contains(&t));
}

proptest! {
    #[test]
    fn materialize_is_independent_of_arrival_order(
        (cs, shuffled) in changes(60).prop_flat_map(|cs| (Just(cs.clone()), Just(cs).prop_shuffle()))
    ) {
        prop_assert_eq!(state_of(&cs).materialize(), state_of(&shuffled).materialize());
    }
}

#[test]
fn rules_must_parse_and_be_daily_or_coarser() {
    let rule = |r: &str| Change {
        id: id(42),
        field: Field::Template(iwilldo_domain::TemplateField::Rule(r.into())),
        hlc: at(NOW, 7),
    };
    for ok in [
        "FREQ=DAILY;INTERVAL=1",
        "RRULE:FREQ=WEEKLY;BYDAY=MO,WE",
        "FREQ=MONTHLY;BYMONTHDAY=1",
        "FREQ=YEARLY",
    ] {
        assert_eq!(rule(ok).validate(NOW), Ok(()), "{ok}");
        assert_eq!(rule(ok).validate_shape(), Ok(()), "{ok}");
    }
    let long = format!("FREQ=DAILY;{}", "X".repeat(iwilldo_sync::MAX_TEXT_LEN));
    for bad in [
        "",
        "garbage",
        "FREQ=HOURLY",
        "FREQ=MINUTELY;INTERVAL=5",
        "FREQ=DAILY;BYHOUR=9",
        long.as_str(),
    ] {
        let e = rule(bad).validate(NOW).unwrap_err();
        assert_eq!(e.field, "template.rule", "{bad}");
        assert!(rule(bad).validate_shape().is_err(), "{bad}");
    }
}

#[test]
fn fork_order_keys_are_accepted() {
    for k in ["a0", "a0Xk9", "Zz0", "0"] {
        let c = task(id(42), TaskField::Stash(Some(k.into())), at(NOW, 7));
        assert_eq!(c.validate(NOW), Ok(()), "{k}");
    }
}
