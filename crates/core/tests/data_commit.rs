//! Edit batches and undo/redo (ADR 0003 §Behaviour "A local edit",
//! "Undo/redo"; deviation `undo-1`), through `data::commit` as `ui` uses it.

use std::collections::BTreeSet;

use iwilldo_core::data::{self, testing::*};
use iwilldo_core::effects::StoreOperation;
use iwilldo_domain::ops::{self, NewProject, NewTask, Position, TaskPatch, TreePlacement};
use iwilldo_domain::{
    ChecklistParent, Field, Id, Nature, SpaceData, TaskField, TaskState, Write, query,
};

fn shell() -> Shell {
    Shell::new().with_local_space("Personal").start()
}

/// Everything a user can see of a space, without ids (re-created entities
/// get new ones): one line per fact.
fn facts(space: &SpaceData) -> BTreeSet<String> {
    let section = |id: Id| {
        space.sections.get(&id).map_or("?".to_owned(), |s| {
            let p = space
                .projects
                .get(&s.project)
                .map_or("?", |p| p.title.as_str());
            format!("{p}/{}", s.title)
        })
    };
    let tree_name = |id: Option<Id>| match id {
        None => "-".to_owned(),
        Some(id) => space
            .folders
            .get(&id)
            .map(|f| f.title.clone())
            .or_else(|| space.projects.get(&id).map(|p| p.title.clone()))
            .unwrap_or_else(|| "?".to_owned()),
    };
    let mut out = BTreeSet::new();
    for f in space.folders.values() {
        out.insert(format!(
            "folder {} in {} @{}",
            f.title,
            tree_name(f.parent),
            f.key
        ));
    }
    for p in space.projects.values() {
        out.insert(format!(
            "project {} {} {:?} in {} @{} default {:?}",
            p.title,
            p.icon,
            p.color,
            tree_name(p.parent),
            p.key,
            p.default_assignee
        ));
    }
    for s in space.sections.values() {
        out.insert(format!("section {} @{}", section(s.id), s.key));
    }
    for t in space.tasks.values() {
        let checklist: Vec<String> = query::checklist(space, ChecklistParent::Task(t.id))
            .iter()
            .map(|c| {
                let c = &space.checklist[c];
                format!("{}{}", if c.done { "x " } else { "" }, c.text)
            })
            .collect();
        out.insert(format!(
            "task {:?} {:?} {:?} {:?} in {} @{} day {:?} stash {:?} {:?} toggled {} trashed {:?} template {:?} checklist {checklist:?}",
            t.title,
            t.description,
            t.state,
            t.nature,
            section(t.home.section),
            t.home.key,
            t.day,
            t.stash,
            t.assignee,
            t.toggled_at,
            t.trashed_at,
            t.template.map(|l| (space.templates.get(&l.template).map(|x| x.title.clone()), l.date)),
        ));
    }
    // Not the checkpoint: a re-created template's moves past the instances
    // re-linked to it (see `undo_and_redo_templates`).
    for t in space.templates.values() {
        out.insert(format!(
            "template {:?} {} {} in {} @{}",
            t.title,
            t.rule,
            t.start,
            section(t.home.section),
            t.home.key,
        ));
    }
    out
}

/// The core's `SpaceData` equals what the store persisted (registers
/// materialised): only winners reach `SpaceData`.
fn assert_consistent(shell: &Shell) {
    let id = shell.space_id();
    let stored = shell.store.data(id);
    let core = shell.space();
    assert_eq!(core.tasks, stored.tasks);
    assert_eq!(core.projects, stored.projects);
    assert_eq!(core.sections, stored.sections);
    assert_eq!(core.folders, stored.folders);
    assert_eq!(core.checklist, stored.checklist);
    assert_eq!(core.templates, stored.templates);
    assert_eq!(core.tombstones, stored.tombstones);
}

/// Runs `op`, then checks undo restores what was there, redo restores what
/// it did, and undo again restores the start, each persisted.
fn round_trip<T>(
    shell: &mut Shell,
    label: &str,
    op: impl FnOnce(&SpaceData, &mut ops::Ctx) -> iwilldo_domain::DomainResult<(T, Vec<Write>)>,
) -> T {
    let before = facts(shell.space());
    let value = shell
        .commit(Some(label), op)
        .expect("the operation applies");
    let after = facts(shell.space());
    assert_ne!(before, after, "{label}: the operation changed something");
    assert_eq!(shell.toast().as_deref(), Some(label));
    assert!(data::toast_vm(&shell.model).unwrap().undo);
    shell.undo();
    assert_eq!(facts(shell.space()), before, "{label}: undo restores");
    assert_eq!(shell.toast(), Some(format!("Undone: {label}")));
    assert_consistent(shell);
    shell.redo();
    assert_eq!(facts(shell.space()), after, "{label}: redo re-applies");
    assert_eq!(shell.toast(), Some(format!("Redone: {label}")));
    assert_consistent(shell);
    shell.undo();
    assert_eq!(facts(shell.space()), before, "{label}: undo again");
    shell.redo();
    assert_eq!(facts(shell.space()), after, "{label}: redo again");
    assert_consistent(shell);
    value
}

fn new_task(title: &str) -> NewTask {
    NewTask {
        title: title.to_owned(),
        ..NewTask::default()
    }
}

fn project(shell: &mut Shell, title: &str) -> Id {
    let new = NewProject {
        title: title.to_owned(),
        icon: String::new(),
        color: None,
        placement: TreePlacement::Under {
            parent: None,
            last: true,
        },
    };
    shell
        .commit(None, |d, c| {
            ops::create_project(d, c, new).map(|c| (c.id, c.writes))
        })
        .unwrap()
}

#[test]
fn a_batch_is_one_tick_persisted_and_queued() {
    let mut shell = shell();
    shell.store_log.clear();
    let outbox = shell.store.outbox.len();
    let task = shell.create_task("Buy milk");
    let applied: Vec<&StoreOperation> = shell
        .store_log
        .iter()
        .filter(|op| matches!(op, StoreOperation::ApplyLocal { .. }))
        .collect();
    assert_eq!(applied.len(), 1);
    let StoreOperation::ApplyLocal {
        changes, last_hlc, ..
    } = applied[0]
    else {
        unreachable!()
    };
    assert!(changes.iter().all(|c| c.hlc == *last_hlc), "one tick");
    assert!(changes.iter().all(|c| c.id == task));
    assert_eq!(shell.store.outbox.len(), outbox + changes.len());
    assert_eq!(shell.space().tasks[&task].title, "Buy milk");
    assert_eq!(
        data::sync_vm(&shell.model).pending as usize,
        // The entities waiting, not their registers (one task).
        shell.store.outbox_items()
    );
    assert_consistent(&shell);
}

#[test]
fn a_domain_error_changes_nothing_and_says_why() {
    let mut shell = shell();
    let before = shell.space().clone();
    let outbox = shell.store.outbox.len();
    let missing = fixture_id(0xdead);
    let result = shell.commit(Some("Trashed"), |d, c| {
        ops::trash(d, c, &[missing]).map(|w| ((), w))
    });
    assert!(result.is_none());
    assert_eq!(shell.space(), &before);
    assert_eq!(shell.store.outbox.len(), outbox);
    assert_eq!(shell.toast(), Some(format!("task {missing} not found")));
    assert_eq!(shell.undo_depth(), (0, 0));
}

#[test]
fn an_invalid_change_is_never_queued() {
    let mut shell = shell();
    let outbox = shell.store.outbox.len();
    // Operations refuse texts over the sync bounds themselves, with a
    // readable message (review M1 #5) ...
    let long = "x".repeat(2_000);
    let result = shell.commit(None, |d, c| {
        ops::create_task(d, c, new_task(&long)).map(|c| (c.id, c.writes))
    });
    assert!(result.is_none());
    assert_eq!(shell.store.outbox.len(), outbox);
    assert!(shell.space().tasks.values().all(|t| t.title != long));
    assert_eq!(
        shell.toast().as_deref(),
        Some("Title is too long (max 1024 bytes)")
    );
    // ... and the commit path still refuses a write that bypasses them.
    let result = shell.commit(None, |_, c| {
        let id = c.ids.next_id();
        let field = |f| Write {
            id,
            field: Field::Task(f),
        };
        Ok((
            id,
            vec![
                field(TaskField::CreatedAt(c.now_ms)),
                field(TaskField::Title("two\nlines".into())),
            ],
        ))
    });
    assert!(result.is_none());
    assert_eq!(shell.store.outbox.len(), outbox);
    assert!(
        shell
            .space()
            .tasks
            .values()
            .all(|t| t.title != "two\nlines")
    );
    assert!(shell.toast().unwrap().contains("invalid change"));
}

#[test]
fn a_batch_that_changes_nothing_is_not_a_step() {
    let mut shell = shell();
    let task = shell.create_task("Read");
    let depth = shell.undo_depth();
    // Unstashing a task that isn't stashed writes nothing.
    shell.commit(Some("Unstashed"), |d, c| {
        ops::unstash(d, c, &[task]).map(|w| ((), w))
    });
    assert_eq!(shell.undo_depth(), depth);
}

#[test]
fn undo_and_redo_a_creation() {
    let mut shell = shell();
    let task = round_trip(&mut shell, "Added a task", |d, c| {
        ops::create_task(d, c, new_task("Call mom")).map(|c| (c.id, c.writes))
    });
    // The original id was tombstoned by the first undo; redo re-created the
    // task under a new id, and the core says where it went.
    assert!(!shell.space().tasks.contains_key(&task));
    assert!(shell.space().tombstones.contains(&task));
    let now = data::current_id(&shell.model, task);
    assert_ne!(now, task);
    assert_eq!(shell.space().tasks[&now].title, "Call mom");
}

#[test]
fn undo_and_redo_text_edits() {
    // Deviation undo-1: titles and descriptions are undoable.
    let mut shell = shell();
    let task = shell.create_task("Draft");
    round_trip(&mut shell, "Renamed", |d, c| {
        let patch = TaskPatch {
            title: Some("Final".into()),
            description: Some("# Notes\nsome *markdown*".into()),
            ..TaskPatch::default()
        };
        ops::update_tasks(d, c, &[(task, patch)]).map(|w| ((), w))
    });
}

#[test]
fn undo_and_redo_done_and_nature() {
    let mut shell = shell();
    let a = shell.create_task("A");
    let b = shell.create_task("B");
    round_trip(&mut shell, "Done", |d, c| {
        ops::toggle_done(d, c, &[a, b]).map(|w| ((), w))
    });
    round_trip(&mut shell, "Must do", |d, c| {
        let patch = TaskPatch {
            nature: Some(Nature::Red),
            ..TaskPatch::default()
        };
        ops::update_tasks(d, c, &[(a, patch)]).map(|w| ((), w))
    });
}

#[test]
fn undo_and_redo_scheduling_and_the_stash() {
    let mut shell = shell();
    let a = shell.create_task("A");
    let b = shell.create_task("B");
    let today = data::today(&shell.model);
    round_trip(&mut shell, "Scheduled 2 tasks", |d, c| {
        ops::schedule(d, c, &[a, b], today, Position::Last).map(|w| ((), w))
    });
    round_trip(&mut shell, "Stashed", |d, c| {
        ops::stash(d, c, &[a], Position::First).map(|w| ((), w))
    });
    round_trip(&mut shell, "Unscheduled", |d, c| {
        ops::unschedule(d, c, &[a, b]).map(|w| ((), w))
    });
    round_trip(&mut shell, "Removed from the stash", |d, c| {
        ops::unstash(d, c, &[a]).map(|w| ((), w))
    });
}

#[test]
fn undo_and_redo_rolling_overdue_tasks() {
    let mut shell = shell();
    let a = shell.create_task("Late");
    let yesterday = data::today(&shell.model).add_days(-1);
    shell.commit(None, |d, c| {
        ops::schedule(d, c, &[a], yesterday, Position::Last).map(|w| ((), w))
    });
    round_trip(&mut shell, "Moved 1 task to today", |d, c| {
        Ok(((), ops::roll_overdue(d, c)))
    });
}

#[test]
fn undo_and_redo_moves_between_projects_and_sections() {
    let mut shell = shell();
    let task = shell.create_task("Paint");
    let home = project(&mut shell, "Home");
    round_trip(&mut shell, "Moved to Home", |d, c| {
        ops::move_to_project(d, c, &[task], home).map(|w| ((), w))
    });
    let sections = query::project_sections(shell.space(), home);
    let target = sections[1];
    round_trip(&mut shell, "Moved", |d, c| {
        ops::move_to_section(d, c, &[task], target, Position::First).map(|w| ((), w))
    });
}

#[test]
fn undo_and_redo_trash_restore_and_purge() {
    let mut shell = shell();
    let task = shell.create_task("Old");
    shell.commit(None, |d, c| {
        let item =
            ops::add_checklist_item(d, c, ChecklistParent::Task(task), "step", Position::Last)?;
        Ok(((), item.writes))
    });
    round_trip(&mut shell, "Task \"Old\" was trashed", |d, c| {
        ops::trash(d, c, &[task]).map(|w| ((), w))
    });
    round_trip(&mut shell, "Restored", |d, c| {
        ops::restore(d, c, &[task]).map(|w| ((), w))
    });
    shell.commit(None, |d, c| ops::trash(d, c, &[task]).map(|w| ((), w)));
    // Purging tombstones the task and its checklist; undo re-creates both
    // under new ids, the checklist pointing at the new task.
    round_trip(&mut shell, "Deleted forever", |d, _| {
        ops::purge(d, &[task]).map(|w| ((), w))
    });
}

#[test]
fn undo_and_redo_checklists() {
    let mut shell = shell();
    let task = shell.create_task("Pack");
    let item = round_trip(&mut shell, "Added an item", |d, c| {
        ops::add_checklist_item(d, c, ChecklistParent::Task(task), "socks", Position::Last)
            .map(|c| (c.id, c.writes))
    });
    let item = data::current_id(&shell.model, item);
    round_trip(&mut shell, "Checked", |d, c| {
        ops::toggle_checklist_item(d, c, item).map(|w| ((), w))
    });
    round_trip(&mut shell, "Edited", |d, c| {
        ops::edit_checklist_item(d, c, item, "warm socks").map(|w| ((), w))
    });
    round_trip(&mut shell, "Checklist item was deleted", |d, c| {
        ops::delete_checklist_items(d, c, &[item]).map(|w| ((), w))
    });
}

#[test]
fn undo_and_redo_projects_sections_and_folders() {
    let mut shell = shell();
    let home = round_trip(&mut shell, "Added a project", |d, c| {
        let new = NewProject {
            title: "Home".into(),
            icon: "🏠".into(),
            color: Some("blue".into()),
            placement: TreePlacement::Under {
                parent: None,
                last: true,
            },
        };
        ops::create_project(d, c, new).map(|c| (c.id, c.writes))
    });
    let home = data::current_id(&shell.model, home);
    let section = round_trip(&mut shell, "Added a section", |d, c| {
        ops::create_section(d, c, home, "Garden", Position::Last).map(|c| (c.id, c.writes))
    });
    let section = data::current_id(&shell.model, section);
    let task = shell
        .commit(None, |d, c| {
            let new = NewTask {
                title: "Weed".into(),
                section: Some(section),
                ..NewTask::default()
            };
            ops::create_task(d, c, new).map(|c| (c.id, c.writes))
        })
        .unwrap();
    // Deleting a section trashes its tasks; undo brings the section back
    // (under a new id) with its tasks in it.
    round_trip(&mut shell, "Column \"Garden\" was deleted", |d, c| {
        ops::delete_sections(d, c, &[section]).map(|w| ((), w))
    });
    let section = data::current_id(&shell.model, section);
    assert!(!shell.space().sections.contains_key(&section));
    shell.undo();
    let section = data::current_id(&shell.model, section);
    assert_eq!(shell.space().tasks[&task].home.section, section);

    let folder = round_trip(&mut shell, "Added a folder", |d, c| {
        let placement = TreePlacement::Under {
            parent: None,
            last: true,
        };
        ops::create_folder(d, c, "Life", placement).map(|c| (c.id, c.writes))
    });
    let folder = data::current_id(&shell.model, folder);
    round_trip(&mut shell, "Moved into Life", |d, c| {
        let placement = TreePlacement::Under {
            parent: Some(folder),
            last: true,
        };
        ops::move_tree_node(d, c, home, placement).map(|w| ((), w))
    });
    // Deleting the folder lifts the project out; undo puts it back inside
    // the re-created folder.
    round_trip(&mut shell, "Folder \"Life\" was deleted", |d, c| {
        ops::delete_folders(d, c, &[folder]).map(|w| ((), w))
    });
    round_trip(&mut shell, "Project \"Home\" was deleted", |d, c| {
        ops::delete_projects(d, c, &[home]).map(|w| ((), w))
    });
}

/// Another device's edit, made with the domain's operations on what this
/// device shows and stamped a minute later, arriving through the shared
/// replica's feed (as a sync would merge it).
fn remote<T>(
    shell: &mut Shell,
    op: impl FnOnce(&SpaceData, &mut ops::Ctx) -> iwilldo_domain::DomainResult<(T, Vec<Write>)>,
) -> T {
    struct Ids(u128);
    impl iwilldo_domain::IdSource for Ids {
        fn next_id(&mut self) -> Id {
            self.0 += 1;
            fixture_id(self.0)
        }
    }
    let at = shell.now_ms + 60_000;
    let mut ids = Ids(0x8_0000 + u128::from(shell.store.local_seq) * 100);
    let mut ctx = ops::Ctx {
        now_ms: at,
        today: data::today(&shell.model),
        actor: iwilldo_domain::Creator {
            user: Some(partner_id()),
            agent: None,
        },
        ids: &mut ids,
    };
    let (value, writes) = op(shell.space(), &mut ctx).expect("the remote edit applies");
    let space = shell.space_id();
    for change in stamp(writes, at) {
        shell.store.local_seq += 1;
        let seq = shell.store.local_seq;
        shell.store.feed.push((seq, space, change.clone()));
        shell.store.spaces.get_mut(&space).unwrap().1.apply(&change);
    }
    shell.send(iwilldo_core::event::Event::App(
        iwilldo_core::event::AppEvent::ReplicaChanged,
    ));
    value
}

fn add_task_in(shell: &mut Shell, section: Id, title: &str) -> Id {
    let new = NewTask {
        section: Some(section),
        ..new_task(title)
    };
    remote(shell, |d, c| {
        ops::create_task(d, c, new).map(|c| (c.id, c.writes))
    })
}

fn add_template_in(shell: &mut Shell, section: Id) -> Id {
    let task = add_task_in(shell, section, "Water");
    remote(shell, |d, c| {
        ops::convert_to_template(d, c, task, "FREQ=DAILY").map(|c| (c.id, c.writes))
    })
}

/// Undoing a project's creation after a partner put a task in it deletes it
/// by the domain's rules: the task goes to the trash instead of being left
/// in no list (review M2 #3, the reviewer's scenario through the server).
#[test]
fn undoing_a_project_creation_trashes_a_partners_task_in_it() {
    let now = noon(test_today());
    let shared = fixture_id(0x5_0002);
    let mut server = FakeServer::new(now);
    server.add_space(shared, "Home", &[me_id(), partner_id()]);
    let mut shell = Shell::new().with_shared_space("Home").signed_in().start();
    shell.serve(&mut server);
    let trip = shell
        .commit(Some("Created"), |d, c| {
            let new = NewProject {
                title: "Trip".into(),
                icon: String::new(),
                color: None,
                placement: TreePlacement::Under {
                    parent: None,
                    last: true,
                },
            };
            ops::create_project(d, c, new).map(|c| (c.id, c.writes))
        })
        .unwrap();
    shell.send(iwilldo_core::event::Event::Settings(
        iwilldo_core::event::SettingsEvent::SyncNow,
    ));
    shell.serve(&mut server);
    let section = query::project_sections(shell.space(), trip)[0];
    // The partner adds a task to it; this device pulls it.
    struct Ids(u128);
    impl iwilldo_domain::IdSource for Ids {
        fn next_id(&mut self) -> Id {
            self.0 += 1;
            fixture_id(self.0)
        }
    }
    let partners = {
        let data = server.data(shared);
        let mut ids = Ids(0x8100);
        let mut ctx = ops::Ctx {
            now_ms: now + 1000,
            today: test_today(),
            actor: iwilldo_domain::Creator {
                user: Some(partner_id()),
                agent: None,
            },
            ids: &mut ids,
        };
        let new = NewTask {
            section: Some(section),
            ..new_task("Book flights")
        };
        let created = ops::create_task(&data, &mut ctx, new).unwrap();
        server.write(shared, &stamp(created.writes, now + 1000));
        created.id
    };
    shell.send(iwilldo_core::event::Event::App(
        iwilldo_core::event::AppEvent::ServerHint {
            space: shared.to_string(),
            seq: 1_000,
        },
    ));
    shell.serve(&mut server);
    assert!(shell.space().tasks.contains_key(&partners));

    shell.undo();
    assert_eq!(shell.toast().as_deref(), Some("Undone: Created"));
    let space = shell.space();
    assert!(!space.projects.contains_key(&trip));
    assert!(!space.sections.contains_key(&section));
    assert!(
        space.tasks[&partners].trashed_at.is_some(),
        "the partner's task is in the trash, not lost in no list"
    );
    assert!(query::trash_list(space).contains(&partners));
    assert_consistent(&shell);
    // Redo brings the project back, empty (the task stays in the trash).
    shell.redo();
    let trip = data::current_id(&shell.model, trip);
    assert!(shell.space().projects.contains_key(&trip));
    assert!(shell.space().tasks[&partners].trashed_at.is_some());
}

/// A project holding a template can't be deleted (del-1), so undoing its
/// creation is refused while one is in it: the step stays, and runs once
/// the template is gone.
#[test]
fn undoing_a_project_creation_is_refused_while_it_holds_a_template() {
    let mut shell = shell();
    let trip = project(&mut shell, "Trip");
    let section = query::project_sections(shell.space(), trip)[0];
    let template = add_template_in(&mut shell, section);
    let depth = shell.undo_depth();
    shell.undo();
    let toast = shell.toast().unwrap();
    assert!(
        toast.starts_with("Couldn't undo: project \"Trip\" has recurring templates"),
        "{toast}"
    );
    assert!(shell.space().projects.contains_key(&trip));
    assert!(shell.space().templates.contains_key(&template));
    assert_eq!(shell.undo_depth(), depth, "the step is kept");
    assert_consistent(&shell);

    remote(&mut shell, |d, c| {
        ops::delete_templates(d, c, &[template]).map(|w| ((), w))
    });
    shell.undo();
    assert!(!shell.space().projects.contains_key(&trip));
    assert_consistent(&shell);
}

/// Undoing a section's creation trashes what others put in it.
#[test]
fn undoing_a_section_creation_trashes_what_others_put_in_it() {
    let mut shell = shell();
    let trip = project(&mut shell, "Trip");
    let section = shell
        .commit(Some("Added a section"), |d, c| {
            ops::create_section(d, c, trip, "Packing", Position::Last).map(|c| (c.id, c.writes))
        })
        .unwrap();
    let task = add_task_in(&mut shell, section, "Socks");
    shell.undo();
    assert!(!shell.space().sections.contains_key(&section));
    assert!(shell.space().tasks[&task].trashed_at.is_some());
    assert!(shell.space().projects.contains_key(&trip));
    assert_consistent(&shell);
}

/// Undoing a folder's creation lifts what others moved into it.
#[test]
fn undoing_a_folder_creation_lifts_what_others_moved_into_it() {
    let mut shell = shell();
    let work = project(&mut shell, "Work");
    let folder = shell
        .commit(Some("Added a folder"), |d, c| {
            let placement = TreePlacement::Under {
                parent: None,
                last: true,
            };
            ops::create_folder(d, c, "Life", placement).map(|c| (c.id, c.writes))
        })
        .unwrap();
    remote(&mut shell, |d, c| {
        let placement = TreePlacement::Under {
            parent: Some(folder),
            last: true,
        };
        ops::move_tree_node(d, c, work, placement).map(|w| ((), w))
    });
    assert_eq!(shell.space().projects[&work].parent, Some(folder));
    shell.undo();
    assert!(!shell.space().folders.contains_key(&folder));
    assert_eq!(shell.space().projects[&work].parent, None, "lifted");
    assert!(
        query::tree(shell.space()).iter().any(|n| n.id == work),
        "still in the tree"
    );
    assert_consistent(&shell);
}

/// Redoing a deletion after others put things in the container undo brought
/// back: their tasks go to the trash too; a template refuses the redo.
#[test]
fn redoing_a_project_deletion_follows_the_delete_rules() {
    let mut shell = shell();
    let trip = project(&mut shell, "Trip");
    shell.commit(Some("Deleted"), |d, c| {
        ops::delete_projects(d, c, &[trip]).map(|w| ((), w))
    });
    shell.undo();
    let trip = data::current_id(&shell.model, trip);
    let section = query::project_sections(shell.space(), trip)[0];
    let task = add_task_in(&mut shell, section, "Passport");
    shell.redo();
    assert_eq!(shell.toast().as_deref(), Some("Redone: Deleted"));
    assert!(!shell.space().projects.contains_key(&trip));
    assert!(shell.space().tasks[&task].trashed_at.is_some());
    assert_consistent(&shell);

    // Again, with a template this time: refused, and the step stays.
    shell.undo();
    let trip = data::current_id(&shell.model, trip);
    let section = query::project_sections(shell.space(), trip)[0];
    let template = add_template_in(&mut shell, section);
    let depth = shell.undo_depth();
    shell.redo();
    let toast = shell.toast().unwrap();
    assert!(toast.starts_with("Couldn't redo: project"), "{toast}");
    assert!(shell.space().projects.contains_key(&trip));
    assert!(shell.space().templates.contains_key(&template));
    assert_eq!(shell.undo_depth(), depth, "the step is kept");
    assert_consistent(&shell);
}

#[test]
fn undo_and_redo_templates() {
    let mut shell = shell();
    let task = shell.create_task("Water plants");
    let template = round_trip(&mut shell, "Now repeats", |d, c| {
        ops::convert_to_template(d, c, task, "FREQ=WEEKLY;BYDAY=SU").map(|c| (c.id, c.writes))
    });
    let template = data::current_id(&shell.model, template);
    // Today (a Sunday) was generated after the conversion.
    let generated: Vec<&iwilldo_domain::Task> = shell
        .space()
        .tasks
        .values()
        .filter(|t| t.template.is_some_and(|l| l.template == template))
        .collect();
    assert_eq!(generated.len(), 1);
    // Deleting the template detaches its instances; undo re-creates it and
    // links them again, and generation doesn't make today's twice.
    round_trip(&mut shell, "Repeating task was deleted", |d, c| {
        ops::delete_templates(d, c, &[template]).map(|w| ((), w))
    });
    let template = data::current_id(&shell.model, template);
    shell.undo();
    let template = data::current_id(&shell.model, template);
    let linked = shell
        .space()
        .tasks
        .values()
        .filter(|t| t.template.is_some_and(|l| l.template == template))
        .count();
    assert_eq!(linked, 1);
    let today = data::today(&shell.model);
    let on_today = query::day_list(shell.space(), today);
    assert_eq!(on_today.todo.len() + on_today.done.len(), 1);
    // Generation on the next foreground doesn't add today's occurrence
    // again under the re-created template's id.
    shell.redo();
    shell.undo();
    shell.send(iwilldo_core::event::Event::App(
        iwilldo_core::event::AppEvent::Foreground,
    ));
    let on_today = query::day_list(shell.space(), today);
    assert_eq!(on_today.todo.len() + on_today.done.len(), 1);
    let template = data::current_id(&shell.model, template);
    assert_eq!(
        shell.space().templates[&template].checkpoint,
        today.add_days(1)
    );
    assert_consistent(&shell);
}

#[test]
fn a_chain_of_steps_undoes_and_redoes_in_order() {
    let mut shell = shell();
    let start = facts(shell.space());
    let task = shell.create_task("A");
    let mut states = vec![start, facts(shell.space())];
    let today = data::today(&shell.model);
    shell.commit(Some("Scheduled"), |d, c| {
        ops::schedule(d, c, &[task], today, Position::Last).map(|w| ((), w))
    });
    states.push(facts(shell.space()));
    shell.commit(Some("Checklist"), |d, c| {
        ops::add_checklist_item(d, c, ChecklistParent::Task(task), "one", Position::Last)
            .map(|c| ((), c.writes))
    });
    states.push(facts(shell.space()));
    shell.commit(None, |d, c| {
        ops::toggle_done(d, c, &[task]).map(|w| ((), w))
    });
    states.push(facts(shell.space()));
    for expected in states.iter().rev().skip(1) {
        shell.undo();
        assert_eq!(&facts(shell.space()), expected);
    }
    shell.undo();
    assert_eq!(shell.toast().as_deref(), Some("Nothing to undo"));
    for expected in states.iter().skip(1) {
        shell.redo();
        assert_eq!(&facts(shell.space()), expected);
    }
    shell.redo();
    assert_eq!(shell.toast().as_deref(), Some("Nothing to redo"));
    assert_consistent(&shell);
}

#[test]
fn a_new_step_clears_redo() {
    let mut shell = shell();
    let task = shell.create_task("A");
    shell.commit(None, |d, c| {
        ops::toggle_done(d, c, &[task]).map(|w| ((), w))
    });
    shell.undo();
    assert_eq!(shell.undo_depth(), (1, 1));
    shell.create_task("B");
    assert_eq!(shell.undo_depth(), (2, 0));
}

#[test]
fn history_keeps_a_hundred_steps() {
    let mut shell = shell();
    let task = shell.create_task("A");
    for _ in 0..120 {
        shell.commit(None, |d, c| {
            ops::toggle_done(d, c, &[task]).map(|w| ((), w))
        });
    }
    assert_eq!(shell.undo_depth(), (100, 0));
}

#[test]
fn undo_refuses_a_step_changed_on_another_device_and_goes_on_to_the_one_before() {
    let mut shell = shell();
    let a = shell.create_task("A");
    let b = shell.create_task("B");
    shell.commit(Some("Renamed"), |d, c| {
        let patch = TaskPatch {
            title: Some("A2".into()),
            ..TaskPatch::default()
        };
        ops::update_tasks(d, c, &[(a, patch)]).map(|w| ((), w))
    });
    // Another device renames it again; the change arrives through the
    // shared replica's feed.
    let remote = stamp(
        vec![Write {
            id: a,
            field: Field::Task(TaskField::Title("A from the phone".into())),
        }],
        shell.now_ms + 60_000,
    );
    let space = shell.space_id();
    for change in &remote {
        shell.store.local_seq += 1;
        let seq = shell.store.local_seq;
        shell.store.feed.push((seq, space, change.clone()));
        shell.store.spaces.get_mut(&space).unwrap().1.apply(change);
    }
    shell.send(iwilldo_core::event::Event::App(
        iwilldo_core::event::AppEvent::ReplicaChanged,
    ));
    assert_eq!(shell.space().tasks[&a].title, "A from the phone");
    shell.undo();
    assert_eq!(
        shell.toast().as_deref(),
        Some("Couldn't undo: it was changed on another device")
    );
    assert_eq!(shell.space().tasks[&a].title, "A from the phone");
    // The step was dropped: the next undo removes B.
    shell.undo();
    assert!(!shell.space().tasks.contains_key(&b));
    assert_consistent(&shell);
}

#[test]
fn an_older_toast_loses_its_undo_when_history_moves_on() {
    let mut shell = shell();
    let task = shell.create_task("A");
    shell.commit(Some("Trashed"), |d, c| {
        ops::trash(d, c, &[task]).map(|w| ((), w))
    });
    assert!(data::toast_vm(&shell.model).unwrap().undo);
    let other = shell.create_task("B");
    let toast = data::toast_vm(&shell.model).unwrap();
    assert_eq!(toast.message, "Trashed");
    assert!(!toast.undo, "Undo would now remove B, not restore A");
    assert!(shell.space().tasks.contains_key(&other));
}

#[test]
fn toasts_expire() {
    let mut shell = shell();
    let task = shell.create_task("A");
    shell.commit(Some("Trashed"), |d, c| {
        ops::trash(d, c, &[task]).map(|w| ((), w))
    });
    let id = data::toast_vm(&shell.model).unwrap().id;
    shell.fire_timers_of(5_000);
    assert!(data::toast_vm(&shell.model).is_none());
    data::toast(&mut shell.model, "Hello".into());
    let command = data::after_update(&mut shell.model);
    shell.run(command);
    assert!(data::toast_vm(&shell.model).unwrap().id > id);
}

#[test]
fn toggling_twice_between_clock_readings_keeps_the_order() {
    let mut shell = shell();
    let a = shell.create_task("A");
    let b = shell.create_task("B");
    // No new clock reading between the two toggles: the later one still
    // sorts first among done tasks.
    shell.commit(None, |d, c| ops::toggle_done(d, c, &[a]).map(|w| ((), w)));
    shell.commit(None, |d, c| ops::toggle_done(d, c, &[b]).map(|w| ((), w)));
    let space = shell.space();
    assert!(space.tasks[&b].toggled_at > space.tasks[&a].toggled_at);
    assert_eq!(space.tasks[&a].state, TaskState::Done);
}
