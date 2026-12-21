//! The import read back through the domain: every space's changes are
//! applied to a `SpaceData` (the materialisation every replica uses), and the
//! entities must be the fork's, with the placements the fork's dump holds.
//! Recurring generation then runs on the result at the import day and must
//! not add a second instance of any occurrence the fork already generated.
//!
//! The same import then goes through the server's store: every change
//! passes sync validation, `ServerStore::import_dataset` takes the whole
//! dataset, and each space's `space_replica().materialize()` equals the
//! domain's materialisation above, with the users, memberships and agents
//! (token hashes included) the import carried.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{cases, import};
use iwilldo_domain::ids::inbox_section_id;
use iwilldo_domain::{
    Assignee, ChecklistParent, Id, LocalDate, Nature, SpaceData, TaskState, Write, recurrence,
};
use iwilldo_migrate::model::{self, TrashSnapshot};
use iwilldo_store::ServerStore;

fn id(s: &str) -> Id {
    s.parse().expect("a UUID")
}

fn materialise(space: Id, changes: &[iwilldo_sync::Change]) -> SpaceData {
    let writes: Vec<Write> = changes.iter().map(|c| c.write()).collect();
    let mut data = SpaceData::new(space);
    data.apply(&writes);
    data
}

#[test]
fn every_import_materialises_as_the_fork_had_it() {
    let mut generated: Vec<(String, String, LocalDate)> = Vec::new();
    for case in cases() {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (dump, migration, opts) = import(&case);
        let today = opts.local_date(opts.now_ms).unwrap();
        for (info, changes) in &migration.data.spaces {
            let space = info.id;
            let db = dump.space(&space.to_string()).expect("space file");
            let data = materialise(space, changes);
            let at = |what: &str| format!("{name} {space}: {what}");

            assert!(
                data.incomplete.is_empty(),
                "{}",
                at("every entity materialises")
            );
            assert_eq!(data.folders.len(), db.folders.len(), "{}", at("folders"));
            assert_eq!(data.projects.len(), db.projects.len(), "{}", at("projects"));
            assert_eq!(data.sections.len(), db.sections.len(), "{}", at("sections"));
            assert_eq!(
                data.templates.len(),
                db.templates.len(),
                "{}",
                at("templates")
            );
            assert!(data.inbox().is_some_and(|p| p.inbox), "{}", at("the inbox"));

            // Live tasks: everything the fork showed, where it showed it.
            let days: BTreeMap<&str, &model::DailyEntry> = db
                .daily_entries
                .iter()
                .map(|e| (e.task_id.as_str(), e))
                .collect();
            let stash: BTreeMap<&str, &str> = db
                .stash_entries
                .iter()
                .map(|e| (e.task_id.as_str(), e.order_token.as_str()))
                .collect();
            let list_date = |list: &str| -> LocalDate {
                db.daily_lists
                    .iter()
                    .find(|l| l.id == list)
                    .map(|l| l.date.parse().unwrap())
                    .unwrap()
            };
            for t in &db.tasks {
                let got = data
                    .tasks
                    .get(&id(&t.id))
                    .unwrap_or_else(|| panic!("{}", at(&t.title)));
                let what = at(&t.title);
                assert_eq!(got.title, t.title, "{what}");
                assert_eq!(
                    got.description,
                    t.content.clone().unwrap_or_default(),
                    "{what}"
                );
                assert_eq!(
                    got.state == TaskState::Done,
                    t.state == model::TaskState::Done,
                    "{what}"
                );
                assert_eq!(got.home.section, id(&t.project_section_id), "{what}");
                assert_eq!(got.home.key, t.order_token, "{what}");
                assert_eq!(
                    got.day.as_ref().map(|d| (d.date, d.key.as_str())),
                    days.get(t.id.as_str())
                        .map(|e| (list_date(&e.daily_list_id), e.order_token.as_str())),
                    "{what}"
                );
                assert_eq!(
                    got.stash.as_deref(),
                    stash.get(t.id.as_str()).copied(),
                    "{what}"
                );
                assert_eq!(got.toggled_at, t.last_toggled_at, "{what}");
                assert_eq!(got.created_at, t.created_at, "{what}");
                assert_eq!(got.trashed_at, None, "{what}");
                let nature = match t.nature {
                    Some(model::Nature::Red) => Nature::Red,
                    Some(model::Nature::Green) => Nature::Green,
                    _ => Nature::Unknown,
                };
                assert_eq!(got.nature, nature, "{what}");
                let assignee = match &t.assignee {
                    model::Assignee::Unset => Assignee::Unset,
                    model::Assignee::Anyone => Assignee::Anyone,
                    model::Assignee::Member(u) => Assignee::User(id(u)),
                };
                assert_eq!(got.assignee, assignee, "{what}");
                assert_eq!(
                    got.template.map(|l| l.template),
                    t.template_id.as_deref().map(id),
                    "{what}"
                );
            }

            // Trashed tasks: in the trash since the fork trashed them, home
            // in their section or (section gone) the inbox's.
            let live: BTreeSet<&str> = db.tasks.iter().map(|t| t.id.as_str()).collect();
            let sections: BTreeSet<Id> = data.sections.keys().copied().collect();
            let mut trashed = 0;
            for row in &db.trashed {
                let TrashSnapshot::Task(snap) = row.snapshot().unwrap() else {
                    continue;
                };
                if live.contains(snap.task.id.as_str()) {
                    continue;
                }
                trashed += 1;
                let got = &data.tasks[&id(&snap.task.id)];
                assert_eq!(got.trashed_at, Some(row.trashed_at), "{}", at(&got.title));
                let section = id(&snap.task.project_section_id);
                let expected = if sections.contains(&section) {
                    section
                } else {
                    inbox_section_id(space)
                };
                assert_eq!(got.home.section, expected, "{}", at(&got.title));
                assert_eq!(
                    got.day.is_some(),
                    snap.daily_entry.is_some(),
                    "{}",
                    at(&got.title)
                );
                assert_eq!(
                    got.stash.is_some(),
                    snap.stash_entry.is_some(),
                    "{}",
                    at(&got.title)
                );
                for item in &snap.checklist_items {
                    let c = &data.checklist[&id(&item.id)];
                    assert_eq!(c.parent, ChecklistParent::Task(got.id));
                }
            }
            assert_eq!(
                data.tasks.len(),
                db.tasks.len() + trashed,
                "{}",
                at("tasks")
            );
            assert_eq!(
                data.tasks
                    .values()
                    .filter(|t| t.trashed_at.is_some())
                    .count(),
                trashed,
                "{}",
                at("trashed tasks")
            );

            // Checklists of live tasks and templates, as the fork had them.
            for c in &db.checklist_items {
                let got = &data.checklist[&id(&c.id)];
                assert_eq!(got.text, c.content);
                assert_eq!(got.done, c.state == model::TaskState::Done);
                assert_eq!(got.key, c.order_token);
                assert_eq!(got.checked_at, c.checked_at);
            }

            // Tombstones are final.
            assert_eq!(
                data.tombstones.len(),
                migration
                    .report
                    .spaces
                    .iter()
                    .find(|s| s.id == space.to_string())
                    .unwrap()
                    .counts
                    .instance_tombstones,
                "{}",
                at("tombstones")
            );

            // Every template's rule expands, and the first generation run
            // after the import never generates an occurrence the fork had.
            for t in data.templates.values() {
                assert!(
                    recurrence::validate_rule(&t.rule).is_ok(),
                    "{}",
                    at(&t.title)
                );
                recurrence::occurrences(t, t.start, t.start.add_days(400))
                    .unwrap_or_else(|e| panic!("{}: {e}", at(&t.title)));
            }
            let imported: BTreeSet<(Id, LocalDate)> = data
                .tasks
                .values()
                .filter_map(|t| t.template.map(|l| (l.template, l.date)))
                .collect();
            let run = recurrence::generate_due(&data, today);
            assert!(run.skipped.is_empty(), "{}", at("every rule parses"));
            for g in &run.instances {
                assert!(
                    !imported.contains(&(g.template, g.date)),
                    "{}",
                    at(&format!(
                        "a second instance of {} on {}",
                        g.template, g.date
                    ))
                );
                assert!(!data.knows(g.id), "{}", at("generation reuses no id"));
            }
            generated.extend(run.instances.iter().map(|g| {
                let title = data.templates[&g.template].title.clone();
                (name.clone(), title, g.date)
            }));
        }
    }
    // The import day's daily occurrences are new; the day before, which the
    // fork generated, is not generated again (m1-nesting was recorded the
    // day before its import).
    let nesting = common::case("m1-nesting");
    let recorded = common::script_today(&nesting);
    let has = |title: &str, date: LocalDate| {
        generated
            .iter()
            .any(|(c, t, d)| c == "m1-nesting" && t == title && *d == date)
    };
    for title in ["Stretch", "Meditate", "Journal", "Hydrate", "Vitamins"] {
        assert!(
            has(title, recorded.add_days(1)),
            "{title} on the import day"
        );
    }
    // Generated by the fork on its day: not again.
    for title in ["Stretch", "Meditate", "Journal"] {
        assert!(!has(title, recorded), "{title} again on the fork's day");
    }
    // Not generated by the fork on its day (an hourly rule and a 09:30 one,
    // recorded before their first occurrence): IWillDo catches that day up,
    // as the fork would have later that day.
    for title in ["Hydrate", "Vitamins"] {
        assert!(has(title, recorded), "{title} caught up on the fork's day");
    }
}

#[test]
fn every_import_round_trips_through_the_server_store() {
    for case in cases() {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (_, migration, opts) = import(&case);
        let data = &migration.data;

        // Sync validation, drift included: the stamp is the import time.
        for (info, changes) in &data.spaces {
            for c in changes {
                c.validate_shape()
                    .unwrap_or_else(|e| panic!("{name} {}: {e}", info.id));
                c.validate(opts.now_ms)
                    .unwrap_or_else(|e| panic!("{name} {}: {e}", info.id));
            }
        }

        let mut store = ServerStore::open_in_memory().expect("store");
        let report = store
            .import_dataset(data)
            .unwrap_or_else(|e| panic!("{name}: import_dataset: {e}"));
        assert!(!report.dataset_id.is_empty(), "{name}: a dataset id");
        assert_eq!(report.dataset_id, store.dataset_id().unwrap(), "{name}");
        assert_eq!(report.users, data.users.len(), "{name} users");
        assert_eq!(report.spaces, data.spaces.len(), "{name} spaces");
        assert_eq!(report.agents, data.agents.len(), "{name} agents");
        assert_eq!(
            report.changes,
            data.spaces.iter().map(|(_, c)| c.len()).sum::<usize>(),
            "{name} changes"
        );

        for (info, changes) in &data.spaces {
            let space = info.id;
            let at = |what: &str| format!("{name} {space}: {what}");
            let stored = store.space_replica(space).expect("replica").materialize();
            let applied = materialise(space, changes);
            assert_eq!(stored.folders, applied.folders, "{}", at("folders"));
            assert_eq!(stored.projects, applied.projects, "{}", at("projects"));
            assert_eq!(stored.sections, applied.sections, "{}", at("sections"));
            assert_eq!(stored.tasks, applied.tasks, "{}", at("tasks"));
            assert_eq!(stored.checklist, applied.checklist, "{}", at("checklist"));
            assert_eq!(stored.templates, applied.templates, "{}", at("templates"));
            assert_eq!(
                stored.tombstones,
                applied.tombstones,
                "{}",
                at("tombstones")
            );
            assert!(
                stored.incomplete.is_empty(),
                "{}",
                at("every entity materialises")
            );
            // The counts the domain round trip checks against the dump.
            let counts = |d: &SpaceData| {
                (
                    d.folders.len(),
                    d.projects.len(),
                    d.sections.len(),
                    d.templates.len(),
                    d.tasks.len(),
                    d.tasks.values().filter(|t| t.trashed_at.is_some()).count(),
                    d.checklist.len(),
                )
            };
            assert_eq!(counts(&stored), counts(&applied), "{}", at("counts"));

            // Memberships as imported, under the space's name.
            for m in &info.members {
                assert_eq!(
                    store.role(space, m.user).unwrap(),
                    Some(m.role),
                    "{}",
                    at("role")
                );
                let theirs = store.spaces_of(m.user).unwrap();
                let s = theirs
                    .iter()
                    .find(|s| s.id == space)
                    .unwrap_or_else(|| panic!("{}", at("listed for its members")));
                assert_eq!(s.name, info.name, "{}", at("name"));
            }
        }

        for u in &data.users {
            assert_eq!(store.user(u.id).unwrap().as_ref(), Some(u), "{name} user");
        }
        // Live agents answer to their carried token hashes; revoked ones
        // hold none.
        for (agent, hashes) in &data.agents {
            for h in hashes {
                let found = store.agent_by_token(h).unwrap();
                assert_eq!(found.map(|a| a.id), Some(agent.id), "{name} {}", agent.name);
            }
            let listed = store.agents_of(agent.user).unwrap();
            let a = listed
                .iter()
                .find(|a| a.id == agent.id)
                .unwrap_or_else(|| panic!("{name}: agent {} listed", agent.name));
            assert_eq!(a.revoked, agent.revoked, "{name} {}", agent.name);
        }
    }
}
