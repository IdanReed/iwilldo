//! Review M1 #3: when no key fitted between two neighbours, a move re-keyed
//! every row of the destination list, rewriting each row's composite
//! `day`/`home`/`stash` register; a concurrent move of any of those rows
//! was then silently reverted. Generated instances made this routine: the
//! day key was `"00"` + the template key, so instances of templates with
//! equal keys tied on every shared day.
//!
//! Now (a) generated keys carry a per-template tag, so they never tie, and
//! (b) a re-key rewrites only the smallest run of rows around the insertion
//! point that makes room; every other row keeps its register.

mod common;

use std::collections::BTreeSet;

use common::*;
use iwilldo_domain::fields::{Field, TaskField, Write};
use iwilldo_domain::ids::instance_id;
use iwilldo_domain::ops::{NewTask, Position, create_task, schedule};
use iwilldo_domain::order_key::keys_between;
use iwilldo_domain::recurrence::generate_due;
use iwilldo_domain::{Id, SpaceData};
use proptest::prelude::*;

fn day_writes(writes: &[Write]) -> Vec<Id> {
    writes
        .iter()
        .filter(|w| matches!(w.field, Field::Task(TaskField::Day(_))))
        .map(|w| w.id)
        .collect()
}

/// Two projects' sections hold daily templates whose keys tie (`V`, as
/// every template first in its section has; `a0` and `a`, which the old
/// day key mapped alike), plus two in one section with equal keys.
fn templates_with_equal_keys() -> SpaceData {
    let t = |name: &str, section: &str, key: &str| {
        let mut t = template(name, section, key);
        t.start = date("2026-12-20");
        t.checkpoint = date("2026-12-20");
        t
    };
    space()
        .with_inbox()
        .with_project(project("p", "V"))
        .with_section(section("s1", "p", "V"))
        .with_section(section("s2", "p", "W"))
        .with_template(t("t1", "s1", "V"))
        .with_template(t("t2", "s2", "V"))
        .with_template(t("t3", "s1", "a0"))
        .with_template(t("t4", "s2", "a"))
        .with_template(t("t5", "s1", "V"))
}

#[test]
fn generated_instances_never_tie_on_their_day_or_home_keys() {
    let space = templates_with_equal_keys();
    let today = date("2026-12-20");
    let run = generate_due(&space, today);
    assert_eq!(run.instances.len(), 5);
    let mut generated = space.clone();
    for g in &run.instances {
        generated.apply(&g.writes);
    }
    let instances: Vec<_> = ["t1", "t2", "t3", "t4", "t5"]
        .iter()
        .map(|t| &generated.tasks[&instance_id(space.id, id(t), today)])
        .collect();
    let day_keys: BTreeSet<&str> = instances
        .iter()
        .map(|t| t.day.as_ref().unwrap().key.as_str())
        .collect();
    assert_eq!(day_keys.len(), 5, "{day_keys:?}");
    // In the same section, equal template keys don't tie their instances.
    let s1_homes: BTreeSet<&str> = instances
        .iter()
        .filter(|t| t.home.section == id("s1"))
        .map(|t| t.home.key.as_str())
        .collect();
    assert_eq!(s1_homes.len(), 3, "{s1_homes:?}");
}

#[test]
fn a_drop_between_two_instances_writes_only_its_own_day() {
    let space = templates_with_equal_keys();
    let today = date("2026-12-20");
    let run = generate_due(&space, today);
    let mut generated = space.clone();
    for g in &run.instances {
        generated.apply(&g.writes);
    }
    let list = iwilldo_domain::query::day_list(&generated, today).todo;
    let mut env = Env::default();
    for anchor in &list {
        let created = create_task(
            &generated,
            &mut env.ctx(),
            NewTask {
                title: "dropped in".into(),
                day: Some((today, Position::After(*anchor))),
                ..NewTask::default()
            },
        )
        .unwrap();
        assert_eq!(day_writes(&created.writes), [created.id], "after {anchor}");
    }
}

#[test]
fn a_tie_rekeys_only_the_tied_run() {
    let today = "2026-12-20";
    let row = |name: &str, key: &str| on_day(task(name, "s", "V"), today, key);
    let space = space()
        .with_inbox()
        .with_project(project("p", "V"))
        .with_section(section("s", "p", "V"))
        .with_task(row("a", "1"))
        .with_task(row("b", "5"))
        .with_task(row("p", "V"))
        .with_task(row("q", "V"))
        .with_task(row("r", "V"))
        .with_task(row("y", "k"))
        .with_task(row("z", "x"))
        .with_task(task("m", "s", "W"));
    let mut env = Env::default();
    // Between `p` and `q`: only one side of the tie needs new keys.
    let writes = schedule(
        &space,
        &mut env.ctx(),
        &[id("m")],
        date(today),
        Position::After(id("p")),
    )
    .unwrap();
    let rewritten: BTreeSet<Id> = day_writes(&writes).into_iter().collect();
    assert!(rewritten.contains(&id("m")));
    assert_eq!(
        rewritten.len(),
        2,
        "{:?}",
        names(&rewritten.iter().copied().collect::<Vec<_>>())
    );
    assert!(rewritten.contains(&id("p")) || rewritten.contains(&id("q")));
    assert_eq!(
        day_order(&space.applied(&writes), today),
        ["a", "b", "p", "m", "q", "r", "y", "z"]
    );
    // Between `q` and `r`: the run is tied on both sides (p, q | r), so the
    // run widens to the nearest distinct keys on one side, never further.
    let writes = schedule(
        &space,
        &mut env.ctx(),
        &[id("m")],
        date(today),
        Position::After(id("q")),
    )
    .unwrap();
    let rewritten: BTreeSet<Id> = day_writes(&writes).into_iter().collect();
    for untouched in ["a", "b", "y", "z"] {
        assert!(!rewritten.contains(&id(untouched)), "{untouched} rewritten");
    }
    assert_eq!(
        day_order(&space.applied(&writes), today),
        ["a", "b", "p", "q", "m", "r", "y", "z"]
    );
}

/// The smallest run test: `rewritten` (the other rows that got a new key)
/// is a run `rest[lo..hi]` around `to`, and no shorter run around `to`
/// leaves room between its outer neighbours.
fn assert_minimal_run(rest: &[(Id, String)], to: usize, rewritten: &BTreeSet<Id>) {
    let positions: Vec<usize> = rest
        .iter()
        .enumerate()
        .filter(|(_, (id, _))| rewritten.contains(id))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        positions.len(),
        rewritten.len(),
        "rewrote a row outside the list"
    );
    let (lo, hi) = match (positions.first(), positions.last()) {
        (Some(&lo), Some(&hi)) => (lo, hi + 1),
        _ => (to, to),
    };
    assert_eq!(positions, (lo..hi).collect::<Vec<_>>(), "not one run");
    assert!(
        lo <= to && to <= hi,
        "the run {lo}..{hi} doesn't reach {to}"
    );
    let key = |i: usize| rest[i].1.as_str();
    for size in 0..hi - lo {
        for l in to.saturating_sub(size)..=to.min(rest.len() - size) {
            let h = l + size;
            let before = l.checked_sub(1).map(key);
            let after = (h < rest.len()).then(|| key(h));
            assert!(
                keys_between(before, after, size + 1).is_none(),
                "rewrote {lo}..{hi} although {l}..{h} had room ({before:?}, {after:?})"
            );
        }
    }
}

fn key_strategy() -> impl Strategy<Value = String> {
    // A small alphabet: ties, prefixes and fork keys ending in '0' are common.
    proptest::collection::vec(
        proptest::sample::select(vec!['0', '1', 'V', 'W', 'a', 'z']),
        1..4,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    /// A move never rewrites the position register of a row that didn't
    /// need a new key (review M1 #3): days, sections and the stash alike.
    #[test]
    fn a_move_rewrites_only_the_smallest_run_that_makes_room(
        keys in proptest::collection::vec(key_strategy(), 0..12),
        moved_existing in any::<bool>(),
        pick in any::<prop::sample::Index>(),
        anchor in any::<prop::sample::Index>(),
        after in any::<bool>(),
        list in 0u8..3,
    ) {
        let today = "2026-12-20";
        let mut space = space()
            .with_inbox()
            .with_project(project("p", "V"))
            .with_section(section("s", "p", "V"))
            .with_section(section("t", "p", "W"));
        let names: Vec<String> = (0..keys.len()).map(|i| format!("r{i:02}")).collect();
        for (name, key) in names.iter().zip(&keys) {
            let row = match list {
                0 => on_day(task(name, "t", "V"), today, key),
                1 => task(name, "s", key),
                _ => stashed(task(name, "t", "V"), key),
            };
            space = space.with_task(row);
        }
        let moved = if moved_existing && !names.is_empty() {
            id(&names[pick.index(names.len())])
        } else {
            space = space.with_task(task("mover", "t", "V"));
            id("mover")
        };
        // The list without the moved row, in display order.
        let mut rest: Vec<(Id, String)> = space
            .tasks
            .values()
            .filter(|t| t.id != moved)
            .filter_map(|t| match list {
                0 => t.day.as_ref().map(|d| (t.id, d.key.clone())),
                1 => (t.home.section == id("s")).then(|| (t.id, t.home.key.clone())),
                _ => t.stash.clone().map(|k| (t.id, k)),
            })
            .collect();
        rest.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
        let (position, to) = if rest.is_empty() {
            (Position::Last, 0)
        } else {
            let i = anchor.index(rest.len());
            if after {
                (Position::After(rest[i].0), i + 1)
            } else {
                (Position::Before(rest[i].0), i)
            }
        };
        let mut env = Env::default();
        let writes = match list {
            0 => schedule(&space, &mut env.ctx(), &[moved], date(today), position).unwrap(),
            1 => iwilldo_domain::ops::move_to_section(&space, &mut env.ctx(), &[moved], id("s"), position).unwrap(),
            _ => iwilldo_domain::ops::stash(&space, &mut env.ctx(), &[moved], position).unwrap(),
        };
        let rewritten: BTreeSet<Id> = writes
            .iter()
            .filter(|w| w.id != moved)
            .map(|w| w.id)
            .collect();
        assert_minimal_run(&rest, to, &rewritten);
        // And the moved row lands at `to`.
        let after_space = space.applied(&writes);
        let order: Vec<Id> = match list {
            0 => iwilldo_domain::query::day_list(&after_space, date(today)).todo,
            1 => iwilldo_domain::query::section_items(&after_space, id("s")).todo.iter().map(|i| i.id()).collect(),
            _ => iwilldo_domain::query::stash_list(&after_space).todo,
        };
        let mut expected: Vec<Id> = rest.iter().map(|(id, _)| *id).collect();
        expected.insert(to, moved);
        prop_assert_eq!(order, expected);
    }
}
