//! The search index is derived state: updating it after every change must
//! give exactly what a rebuild gives (the fork's "keeps counts, lengths and
//! totals equal to a rebuild", randomized), and it covers live tasks only.

#[path = "recurrence_support/mod.rs"]
mod support;

use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{Id, TaskState};
use proptest::prelude::*;
use support::*;

const TEXTS: &[&str] = &[
    "Buy milk",
    "**milk** and [bread](https://x.dev)",
    "東京都に行く",
    "Café au lait",
    "report the quarterly review",
    "",
    "서울 맛집",
    "Milk, MILK and milk",
];

#[derive(Clone, Debug)]
enum Edit {
    Add(u8, usize, usize),
    Title(u8, usize),
    Description(u8, usize),
    Done(u8),
    Trash(u8),
    Restore(u8),
    Delete(u8),
}

fn edit() -> impl Strategy<Value = Edit> {
    let n = TEXTS.len();
    prop_oneof![
        (0..8u8, 0..n, 0..n).prop_map(|(t, a, b)| Edit::Add(t, a, b)),
        (0..8u8, 0..n).prop_map(|(t, a)| Edit::Title(t, a)),
        (0..8u8, 0..n).prop_map(|(t, a)| Edit::Description(t, a)),
        (0..8u8).prop_map(Edit::Done),
        (0..8u8).prop_map(Edit::Trash),
        (0..8u8).prop_map(Edit::Restore),
        (0..8u8).prop_map(Edit::Delete),
    ]
}

fn name(t: u8) -> String {
    format!("task {t}")
}

proptest! {
    #[test]
    fn an_updated_index_equals_a_rebuild(edits in prop::collection::vec(edit(), 1..40)) {
        let (mut space, section) = space_with_section(None);
        let mut index = SearchIndex::build(&space);
        for (step, e) in edits.iter().enumerate() {
            let touched: Id = match e {
                Edit::Add(t, title, description) => {
                    let mut new = task(&name(*t), section);
                    new.title = TEXTS[*title].into();
                    new.description = TEXTS[*description].into();
                    new.created_at = step as i64;
                    insert_task(&mut space, new)
                }
                Edit::Title(t, text) | Edit::Description(t, text) => {
                    let id = id(&name(*t));
                    if let Some(task) = space.tasks.get_mut(&id) {
                        if matches!(e, Edit::Title(..)) {
                            task.title = TEXTS[*text].into();
                        } else {
                            task.description = TEXTS[*text].into();
                        }
                    }
                    id
                }
                Edit::Done(t) | Edit::Trash(t) | Edit::Restore(t) => {
                    let id = id(&name(*t));
                    if let Some(task) = space.tasks.get_mut(&id) {
                        match e {
                            Edit::Done(_) => task.state = TaskState::Done,
                            Edit::Trash(_) => task.trashed_at = Some(1),
                            _ => task.trashed_at = None,
                        }
                    }
                    id
                }
                Edit::Delete(t) => {
                    let id = id(&name(*t));
                    space.tasks.remove(&id);
                    space.tombstones.insert(id);
                    id
                }
            };
            index.update(&space, &[touched]);
            prop_assert_eq!(&index, &SearchIndex::build(&space));
        }
        // Every result is a live task.
        for query in ["milk", "東京", "cafe", "re", "맛"] {
            for id in index.search(&space, query, 50) {
                prop_assert!(space.tasks[&id].trashed_at.is_none());
            }
        }
    }
}

#[test]
fn finds_nothing_without_terms_or_room() {
    let (mut space, section) = space_with_section(None);
    let mut t = task("milk", section);
    t.title = "Buy milk".into();
    insert_task(&mut space, t);
    let index = SearchIndex::build(&space);
    assert_eq!(index.search(&space, "milk", 1).len(), 1);
    assert!(index.search(&space, "milk", 0).is_empty());
    assert!(index.search(&space, "", 50).is_empty());
    assert!(index.search(&space, " ,. ", 50).is_empty());
}

#[test]
fn indexes_live_tasks_only_and_ignores_unknown_ids() {
    let (mut space, section) = space_with_section(None);
    let mut live = task("live", section);
    live.title = "Water the plants".into();
    let mut trashed = task("trashed", section);
    trashed.title = "Water the lawn".into();
    trashed.trashed_at = Some(5);
    let live = insert_task(&mut space, live);
    insert_task(&mut space, trashed);
    let mut index = SearchIndex::build(&space);
    assert_eq!(index.search(&space, "water", 50), [live]);
    let before = index.clone();
    index.update(&space, &[id("never existed")]);
    assert_eq!(index, before);

    // A stale index (the caller hasn't updated it yet) never returns a task
    // that is gone or trashed.
    space.tasks.get_mut(&live).unwrap().trashed_at = Some(6);
    assert!(index.search(&space, "water", 50).is_empty());
    space.tasks.remove(&live);
    assert!(index.search(&space, "water", 50).is_empty());
}

#[test]
fn searches_descriptions_as_plain_text() {
    let (mut space, section) = space_with_section(None);
    let mut t = task("t", section);
    t.title = "Groceries".into();
    t.description = "1. **oat** milk\n2. [bread](https://bakery.example/sourdough)".into();
    let t = insert_task(&mut space, t);
    let index = SearchIndex::build(&space);
    assert_eq!(index.search(&space, "oat", 50), [t]);
    assert_eq!(index.search(&space, "bread groc", 50), [t]);
    for hidden in ["bakery", "sourdough", "https", "1"] {
        assert!(index.search(&space, hidden, 50).is_empty(), "{hidden}");
    }
}
