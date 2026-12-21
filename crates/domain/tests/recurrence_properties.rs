//! Generation invariants (PLAN §3, ADR 0002 §Recurrence), as properties of
//! `generate_due` and `SpaceData::knows`:
//! - idempotent: a second run on the applied result generates nothing;
//! - replicas agree: two replicas generating an instance write identical
//!   values, whatever their "today" or what else they have generated;
//! - edits survive: generation never writes to an id the space knows (live
//!   and edited, trashed, tombstoned or half-synced), so an edit made after
//!   generation is never overwritten by a later run.

mod recurrence_support;

use std::collections::BTreeMap;

use iwilldo_domain::fields::{Field, TaskField};
use iwilldo_domain::ids::instance_id;
use iwilldo_domain::recurrence::{GenerationRun, generate_due, occurrences};
use iwilldo_domain::{Assignee, ChecklistParent, LocalDate, SpaceData, TaskState};
use proptest::prelude::*;
use recurrence_support::*;

const RULES: &[&str] = &[
    "FREQ=DAILY;INTERVAL=1",
    "RRULE:FREQ=DAILY;INTERVAL=2",
    "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE,FR",
    "FREQ=WEEKLY;INTERVAL=2;BYDAY=SA",
    "FREQ=MONTHLY;BYMONTHDAY=1,15,-1",
    "FREQ=MONTHLY;BYDAY=-1FR",
    "FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=5",
    "FREQ=DAILY;COUNT=10",
    "FREQ=DAILY;UNTIL=20260320T220000Z",
    "FREQ=SOMETIMES",
];

#[derive(Clone, Debug)]
enum Known {
    Edited,
    Trashed,
    Tombstoned,
    Incomplete,
}

#[derive(Clone, Debug)]
struct TemplateSpec {
    rule: usize,
    start: i32,
    checkpoint_after_start: i32,
    owned_section: bool,
    assignee: u8,
    checklist: usize,
    key: String,
    /// Occurrences (by index) the space already knows, and how.
    known: Vec<(usize, Known)>,
}

fn known() -> impl Strategy<Value = Known> {
    prop_oneof![
        Just(Known::Edited),
        Just(Known::Trashed),
        Just(Known::Tombstoned),
        Just(Known::Incomplete),
    ]
}

fn template_spec() -> impl Strategy<Value = TemplateSpec> {
    (
        0..RULES.len(),
        0..120i32,
        0..40i32,
        any::<bool>(),
        0..3u8,
        0..3usize,
        "[1-9A-Za-z]{1,3}",
        prop::collection::vec((0..20usize, known()), 0..4),
    )
        .prop_map(
            |(
                rule,
                start,
                checkpoint_after_start,
                owned_section,
                assignee,
                checklist,
                key,
                known,
            )| {
                TemplateSpec {
                    rule,
                    start,
                    checkpoint_after_start,
                    owned_section,
                    assignee,
                    checklist,
                    key,
                    known,
                }
            },
        )
}

fn base() -> LocalDate {
    d("2026-01-01")
}

/// A space with two sections (one in a project with a default assignee) and
/// the specified templates, some of whose occurrences it already knows.
fn build(specs: &[TemplateSpec]) -> SpaceData {
    let owner = user("owner");
    let (mut space, owned) = space_with_section(Some(owner));
    let shared_project = project("shared");
    let shared = section("shared section", shared_project.id);
    let shared_id = shared.id;
    space.projects.insert(shared_project.id, shared_project);
    space.sections.insert(shared.id, shared);

    for (i, spec) in specs.iter().enumerate() {
        let section = if spec.owned_section { owned } else { shared_id };
        let start = base().add_days(spec.start);
        let mut t = template(&format!("template {i}"), section, RULES[spec.rule], start);
        t.checkpoint = start.add_days(spec.checkpoint_after_start);
        t.home.key = spec.key.clone();
        t.assignee = match spec.assignee {
            0 => Assignee::Unset,
            1 => Assignee::Anyone,
            _ => Assignee::User(user("ada")),
        };
        for c in 0..spec.checklist {
            let item = checklist_item(
                &format!("item {i}/{c}"),
                ChecklistParent::Template(t.id),
                &format!("a{}", c + 1),
            );
            space.checklist.insert(item.id, item);
        }
        let dates = occurrences(&t, start, start.add_days(200)).unwrap_or_default();
        for (index, how) in &spec.known {
            let Some(&date) = dates.get(*index) else {
                continue;
            };
            let id = instance_id(space.id, t.id, date);
            match how {
                Known::Edited | Known::Trashed => {
                    let mut task = task("edited by a member", section);
                    task.id = id;
                    task.state = TaskState::Done;
                    task.day = None;
                    if matches!(how, Known::Trashed) {
                        task.trashed_at = Some(1);
                    }
                    space.tasks.insert(id, task);
                }
                Known::Tombstoned => {
                    space.tombstones.insert(id);
                }
                Known::Incomplete => {
                    space
                        .incomplete
                        .insert(id, vec![Field::Task(TaskField::Title("half".into()))]);
                }
            }
        }
        space.templates.insert(t.id, t);
    }
    space
}

fn by_id(run: &GenerationRun) -> BTreeMap<iwilldo_domain::Id, &Vec<iwilldo_domain::fields::Write>> {
    run.instances.iter().map(|g| (g.id, &g.writes)).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn generation_is_idempotent(
        specs in prop::collection::vec(template_spec(), 1..4),
        today in 0..200i32,
        later in 0..30i32,
    ) {
        let mut space = build(&specs);
        let today = base().add_days(today);
        let first = generate_due(&space, today);
        apply_run(&mut space, &first);
        let second = generate_due(&space, today);
        prop_assert!(second.instances.is_empty(), "{:?}", second.instances);
        prop_assert!(second.checkpoints.is_empty());
        prop_assert_eq!(&second.skipped, &first.skipped);

        // A later run only adds days after the first run's day: everything
        // due by then was generated (or was already known) by the first.
        let third = generate_due(&space, today.add_days(later));
        for g in &third.instances {
            prop_assert!(g.date > today, "{:?} after {:?}", g.date, today);
            prop_assert!(!space.knows(g.id));
        }
    }

    #[test]
    fn replicas_generating_the_same_instance_write_the_same_values(
        specs in prop::collection::vec(template_spec(), 1..4),
        today in 0..200i32,
        skew in 0..3i32,
        synced_before in any::<bool>(),
    ) {
        let space = build(&specs);
        let today = base().add_days(today);
        // Same state, same day: the same run.
        prop_assert_eq!(generate_due(&space, today), generate_due(&space.clone(), today));

        // A replica up to two days ahead (another time zone, or offline for
        // a while), optionally after syncing an earlier run of the first one.
        let mut other = space.clone();
        if synced_before {
            let earlier = generate_due(&space, today.add_days(-1));
            apply_run(&mut other, &earlier);
        }
        let a = generate_due(&space, today);
        let b = generate_due(&other, today.add_days(skew));
        let b = by_id(&b);
        for (id, writes) in by_id(&a) {
            if let Some(theirs) = b.get(&id) {
                prop_assert_eq!(writes, *theirs);
            }
        }
    }

    #[test]
    fn generation_never_writes_to_an_id_the_space_knows(
        specs in prop::collection::vec(template_spec(), 1..4),
        today in 0..200i32,
    ) {
        let space = build(&specs);
        let run = generate_due(&space, base().add_days(today));
        for g in &run.instances {
            prop_assert!(!space.knows(g.id));
            for write in &g.writes {
                prop_assert!(!space.knows(write.id), "{:?}", write);
            }
        }
        for write in &run.checkpoints {
            prop_assert!(space.templates.contains_key(&write.id));
        }
    }

    #[test]
    fn generates_due_occurrences_only_within_the_window(
        specs in prop::collection::vec(template_spec(), 1..4),
        today in 0..200i32,
    ) {
        let space = build(&specs);
        let today = base().add_days(today);
        let run = generate_due(&space, today);
        for g in &run.instances {
            let t = &space.templates[&g.template];
            prop_assert!(g.date <= today);
            prop_assert!(g.date >= t.checkpoint && g.date >= t.start);
            prop_assert!(g.date >= today.add_days(-14));
            prop_assert_eq!(g.id, instance_id(space.id, t.id, g.date));
        }
    }
}
