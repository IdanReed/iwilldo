//! Gestures the core can't apply are ignored, never a panic (review M2 #4).
//!
//! Shells echo `RowRef`s from the last frame they drew, so a row can name
//! an entity, a list or a space that is gone by the time it arrives: after
//! a sign-out wiped the replica, a sync dropped the only space as
//! `forbidden`, another device deleted the row, or a cold-start tap landed
//! before the load. Every command and pointer event is sent here with rows
//! of every list and kind, stale and current, with no space at all and
//! with one; the core must neither panic nor build a view it can't.

mod ui_support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use iwilldo_core::event::{
    CapturePart, CaptureWhen, CommandId, DialogEvent, DropAt, Edge, EditEvent, Event, ItemRef,
    ListRef, Modifiers, PlatformKind, PointerEvent, RowRef,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::ViewModel;
use iwilldo_domain::Id;
use ui_support::*;

/// Ids no replica holds.
fn stale(n: u128) -> String {
    fixture_id(0xdead_0000 + n).to_string()
}

/// What the rows name: per kind, a live id (if the space has one) and ids
/// no replica holds.
struct Ids {
    tasks: Vec<String>,
    templates: Vec<String>,
    checklist: Vec<String>,
    folders: Vec<String>,
    projects: Vec<String>,
    sections: Vec<String>,
}

impl Ids {
    fn stale_only() -> Ids {
        Ids::live([None; 6])
    }

    /// `[task, template, checklist item, folder, project, section]`.
    fn live(live: [Option<Id>; 6]) -> Ids {
        let with = |live: Option<Id>, n: u128| {
            let mut v: Vec<String> = live.iter().map(Id::to_string).collect();
            v.push(stale(n));
            v
        };
        let mut sections = with(live[5], 6);
        sections.push("not an id".to_owned());
        Ids {
            tasks: with(live[0], 1),
            templates: with(live[1], 2),
            checklist: with(live[2], 3),
            folders: with(live[3], 4),
            projects: with(live[4], 5),
            sections,
        }
    }

    fn all(&self) -> Vec<String> {
        [
            &self.tasks,
            &self.templates,
            &self.checklist,
            &self.folders,
            &self.projects,
            &self.sections,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}

fn lists(ids: &Ids) -> Vec<ListRef> {
    let mut out = vec![
        ListRef::Stash,
        ListRef::Overdue,
        ListRef::Search,
        ListRef::Trash,
        ListRef::Tree,
        ListRef::Day {
            date: today().to_string(),
        },
        ListRef::Day {
            date: "not a date".to_owned(),
        },
    ];
    for id in &ids.sections {
        out.push(ListRef::Section { id: id.clone() });
    }
    for id in ids.tasks.iter().chain(&ids.templates) {
        out.push(ListRef::Checklist { parent: id.clone() });
    }
    out
}

fn items(ids: &Ids) -> Vec<ItemRef> {
    let mut out = vec![ItemRef::Placeholder];
    // Every kind with ids of its own kind and of another kind.
    for id in ids.tasks.iter().chain(&ids.templates) {
        out.push(ItemRef::Task { id: id.clone() });
        out.push(ItemRef::Template { id: id.clone() });
        out.push(ItemRef::Upcoming {
            template: id.clone(),
            date: today().to_string(),
        });
    }
    for id in &ids.checklist {
        out.push(ItemRef::ChecklistItem { id: id.clone() });
    }
    for id in ids.folders.iter().chain(&ids.projects) {
        out.push(ItemRef::Folder { id: id.clone() });
        out.push(ItemRef::Project { id: id.clone() });
    }
    out
}

/// Every item in every list.
fn rows(ids: &Ids) -> Vec<RowRef> {
    let items = items(ids);
    lists(ids)
        .into_iter()
        .flat_map(|list| {
            items.iter().map(move |item| RowRef {
                list: list.clone(),
                item: item.clone(),
            })
        })
        .collect()
}

/// Every list's placeholder, and every item in a list that suits it, in a
/// stale section and in today's list: the rows commands run on.
fn command_rows(ids: &Ids) -> Vec<RowRef> {
    let mut out: Vec<RowRef> = lists(ids)
        .into_iter()
        .map(|list| RowRef {
            list,
            item: ItemRef::Placeholder,
        })
        .collect();
    for item in items(ids) {
        let suits = match &item {
            ItemRef::Folder { .. } | ItemRef::Project { .. } => ListRef::Tree,
            ItemRef::ChecklistItem { .. } => ListRef::Checklist {
                parent: ids.tasks[0].clone(),
            },
            _ => ListRef::Section {
                id: ids.sections[0].clone(),
            },
        };
        for list in [
            suits,
            ListRef::Section { id: stale(7) },
            ListRef::Day {
                date: today().to_string(),
            },
        ] {
            out.push(RowRef {
                list,
                item: item.clone(),
            });
        }
    }
    out
}

fn pointer_events(row: &RowRef, ids: &Ids) -> Vec<PointerEvent> {
    let mut out = Vec::new();
    for (range, toggle) in [(false, false), (true, false), (false, true)] {
        out.push(PointerEvent::Click {
            row: row.clone(),
            modifiers: Modifiers { range, toggle },
        });
    }
    out.push(PointerEvent::Activate { row: row.clone() });
    out.push(PointerEvent::ToggleDone { row: row.clone() });
    out.push(PointerEvent::Swipe { row: row.clone() });
    for edge in [Edge::Top, Edge::Bottom] {
        out.push(PointerEvent::Drop {
            rows: vec![row.clone()],
            at: DropAt::Row {
                row: row.clone(),
                edge,
            },
        });
        out.push(PointerEvent::Drop {
            rows: vec![row.clone()],
            at: DropAt::List {
                list: row.list.clone(),
                edge,
            },
        });
    }
    for id in ids.projects.iter().chain(&ids.folders) {
        out.push(PointerEvent::Drop {
            rows: vec![row.clone()],
            at: DropAt::Project {
                id: id.clone(),
                edge: Edge::Bottom,
            },
        });
    }
    out
}

/// Sends `event` (and builds the view if asked); a panic fails with what
/// was sent.
fn send(shell: &mut Shell, event: Event, what: &str, view: bool) -> Option<ViewModel> {
    let label = format!("{what}: {event:?}");
    let sent = catch_unwind(AssertUnwindSafe(|| {
        shell.send(event);
        view.then(|| shell.view())
    }));
    match sent {
        Ok(vm) => vm,
        Err(_) => panic!("the core panicked on {label}"),
    }
}

/// Every pointer event on every row; every command on a row of every kind
/// (focused with a click; then Escape closes what it opened).
fn fuzz(shell: &mut Shell, ids: &Ids, what: &str) {
    for row in rows(ids) {
        for event in pointer_events(&row, ids) {
            send(shell, Event::Pointer(event), what, true);
        }
    }
    for id in ids.all() {
        let event = Event::Pointer(PointerEvent::ToggleExpanded { id });
        send(shell, event, what, true);
    }
    for row in command_rows(ids) {
        for &command in CommandId::ALL {
            let click = PointerEvent::Click {
                row: row.clone(),
                modifiers: Modifiers::default(),
            };
            send(shell, Event::Pointer(click), what, false);
            let vm = send(shell, Event::Command { command }, what, true).expect("a view");
            if vm.editing.is_some() || vm.dialog.is_some() || vm.overlay.is_some() {
                for _ in 0..3 {
                    let escape = Event::Command {
                        command: CommandId::Escape,
                    };
                    send(shell, escape, what, false);
                }
            }
        }
    }
}

fn week_ids(week: &Week) -> Ids {
    Ids::live([
        Some(week.milk),
        Some(week.trash_template),
        Some(week.vacuum_items[0]),
        Some(week.areas),
        Some(week.home),
        Some(week.home_week),
    ])
}

#[test]
fn signed_out_with_no_space_ignores_every_gesture() {
    let mut shell = Shell::new().start();
    assert!(iwilldo_core::data::space_id(&shell.model).is_none());
    fuzz(&mut shell, &Ids::stale_only(), "signed out, no space");
}

#[test]
fn signed_in_before_the_first_sync_ignores_every_gesture() {
    let mut shell = Shell::new().signed_in().start();
    // The first sync never answers: signed in, no space yet.
    assert!(iwilldo_core::data::space_id(&shell.model).is_none());
    fuzz(&mut shell, &Ids::stale_only(), "signed in, no space");
}

#[test]
fn stale_rows_in_a_space_are_ignored() {
    let (mut shell, week) = local();
    fuzz(&mut shell, &week_ids(&week), "a space with stale rows");
}

#[test]
fn rows_of_a_space_that_was_dropped_are_ignored() {
    let (mut shell, week) = local();
    // A click on a project of the tree, then the space goes (sign-out
    // wipes the replica): the shell still shows the old frame.
    shell.click(tree_project(week.home));
    shell.model.data = Default::default();
    fuzz(&mut shell, &week_ids(&week), "after the space was dropped");
}

/// Every choice of the capture sheet, with sections and dates that are gone
/// or never were, and with the sheet closed.
fn fuzz_capture(shell: &mut Shell, sections: &[String], what: &str) {
    let mut events = vec![
        DialogEvent::CaptureFilter {
            text: "no such place".to_owned(),
        },
        DialogEvent::CaptureFilter {
            text: String::new(),
        },
    ];
    let mut whens = vec![CaptureWhen::NoDay, CaptureWhen::PickDay, CaptureWhen::Stash];
    for date in ["", "not a date", "2026-02-30", "2026-12-20"] {
        whens.push(CaptureWhen::Day {
            date: date.to_owned(),
        });
    }
    events.extend(
        whens
            .into_iter()
            .map(|when| DialogEvent::CaptureWhen { when }),
    );
    events.extend(sections.iter().map(|id| DialogEvent::CaptureWhere {
        section: id.clone(),
    }));
    for part in [CapturePart::When, CapturePart::Place] {
        for forward in [true, false] {
            events.push(DialogEvent::CaptureStep { part, forward });
        }
    }
    for open in [false, true] {
        for event in &events {
            if open {
                let command = CommandId::QuickAdd;
                send(shell, Event::Command { command }, what, true);
            }
            send(shell, Event::Dialog(event.clone()), what, true);
            if open {
                let text = "Milk".to_owned();
                send(shell, Event::Edit(EditEvent::Submit { text }), what, true);
                send(shell, Event::Edit(EditEvent::Cancel), what, true);
            }
        }
    }
}

#[test]
fn the_capture_sheet_takes_any_choice() {
    let sections = [stale(1), "not an id".to_owned(), String::new()];
    let phone = |s: &mut Shell| s.platform.kind = PlatformKind::Android;
    let mut shell = Shell::new();
    phone(&mut shell);
    let mut shell = shell.start();
    fuzz_capture(&mut shell, &sections, "a phone, signed out");

    let (mut shell, week) = launched(false, phone);
    let mut sections = sections.to_vec();
    sections.push(week.home_week.to_string());
    fuzz_capture(&mut shell, &sections, "a phone");
    shell.model.data = Default::default();
    fuzz_capture(
        &mut shell,
        &sections,
        "a phone, after the space was dropped",
    );
}
