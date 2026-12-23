//! The dataset is the one `docs/perf.md` describes, on every run.

use iwilldo_bench::{Dataset, Names, SEED, SHARED_TASKS, Space, TASKS, dataset, remote_edits};
use iwilldo_core::testing::{fixture_id, me_profile, noon, partner_profile, test_today};
use iwilldo_domain::{SpaceData, TaskState, query};
use iwilldo_sync::SpaceReplica;

fn data(seed: u64) -> Dataset {
    dataset(
        seed,
        test_today(),
        &Names {
            personal: fixture_id(9_001),
            shared: fixture_id(9_002),
            me: me_profile(),
            partner: partner_profile(),
        },
    )
}

fn materialised(space: &Space) -> SpaceData {
    let mut replica = SpaceReplica::new(space.info.id);
    for change in &space.changes {
        change.validate_shape().expect("a valid change");
        replica.apply(change);
    }
    replica.materialize()
}

#[test]
fn the_same_seed_gives_the_same_data() {
    let (a, b) = (data(SEED), data(SEED));
    assert_eq!(a.personal.changes, b.personal.changes);
    assert_eq!(a.shared.changes, b.shared.changes);
    assert_ne!(a.personal.changes, data(SEED + 1).personal.changes);
    let now = noon(test_today());
    assert_eq!(
        remote_edits(1, &a.personal, test_today(), now, 1000),
        remote_edits(1, &b.personal, test_today(), now, 1000),
    );
}

#[test]
fn it_holds_what_the_document_says() {
    let data = data(SEED);
    let space = materialised(&data.personal);
    let today = test_today();
    assert_eq!(space.tasks.len(), TASKS);
    let done = space
        .tasks
        .values()
        .filter(|t| t.state == TaskState::Done)
        .count();
    let trashed = space
        .tasks
        .values()
        .filter(|t| t.trashed_at.is_some())
        .count();
    let days: std::collections::BTreeSet<_> = space
        .tasks
        .values()
        .filter_map(|t| t.day.as_ref().map(|d| d.date))
        .filter(|d| *d < today)
        .collect();
    let linked = space
        .tasks
        .values()
        .filter(|t| t.template.is_some())
        .count();
    let overdue = query::overdue(&space, today).len();
    println!(
        "registers {} + {}, done {done}, trashed {trashed}, linked {linked}, past days {}, \
         overdue {overdue}, checklist items {}, projects {}, sections {}",
        data.personal.changes.len(),
        data.shared.changes.len(),
        days.len(),
        space.checklist.len(),
        space.projects.len(),
        space.sections.len(),
    );
    assert!((3_000..4_200).contains(&done), "done {done}");
    assert!((150..500).contains(&trashed), "trashed {trashed}");
    // A few of the oldest days have nothing on them.
    let first = days.first().expect("a past day");
    assert!(first.days_until(today) > 720, "since {first}");
    assert!(days.len() > 680, "past days {}", days.len());
    assert!(linked > 500, "linked {linked}");
    assert!((20..200).contains(&overdue), "overdue {overdue}");
    assert!(space.checklist.len() > 2_000);

    let shared = materialised(&data.shared);
    assert_eq!(shared.tasks.len(), SHARED_TASKS);
    assert_eq!(data.shared.info.members.len(), 2);
}
