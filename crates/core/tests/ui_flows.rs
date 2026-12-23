//! The ui half end to end, through the real core and B1a's fake shell:
//! commands reach `Store::ApplyLocal` as one batch with an undo toast,
//! undo/redo of ui actions (ids re-created by undo followed), drops,
//! capture (also before the replica is loaded, and the quick-add popup),
//! search over the replica's index, the trash, Settings, data's
//! confirmations and Yours/All.

mod ui_support;

use iwilldo_core::data::{self, keys};
use iwilldo_core::effects::{PlatformOperation, StoreOperation, StoreResult};
use iwilldo_core::event::{
    CapturePart, CommandId::*, DialogEvent, DropAt, Edge, EditEvent, Event, ItemRef, ListRef,
    NavEvent, PlanMode, PointerEvent, RowRef, SettingsEvent, Source,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::{CaptureSheetVm, DialogVm, OverlayVm};
use iwilldo_domain::{Id, Nature, TaskState};
use ui_support::*;

fn applied(shell: &Shell) -> usize {
    shell
        .store_log
        .iter()
        .filter(|op| matches!(op, StoreOperation::ApplyLocal { .. }))
        .count()
}

fn last_applied_changes(shell: &Shell) -> usize {
    shell
        .store_log
        .iter()
        .rev()
        .find_map(|op| match op {
            StoreOperation::ApplyLocal { changes, .. } => Some(changes.len()),
            _ => None,
        })
        .expect("an ApplyLocal")
}

#[test]
fn a_command_is_one_stored_batch_with_an_undo_toast() {
    let (mut shell, w) = local();
    let before = applied(&shell);
    shell.click(day_row(today(), w.plumber));
    shell.command(ExtendDown);
    shell.command(RemoveFromList);
    // two day rows unscheduled in one batch, one undo step
    assert_eq!(applied(&shell), before + 1);
    assert_eq!(last_applied_changes(&shell), 2);
    assert!(shell.space().tasks[&w.plumber].day.is_none());
    assert!(shell.space().tasks[&w.slides].day.is_none());
    let toast = shell.view().toast.expect("a toast");
    assert_eq!(toast.message, "Unscheduled 2 tasks");
    assert!(toast.undo);
    // the store holds it too
    assert!(shell.store.data(w.space).tasks[&w.plumber].day.is_none());
    // the sync debounce is armed
    assert!(shell.timer_millis().contains(&2_000));
}

#[test]
fn undo_and_redo_of_ui_actions() {
    let (mut shell, w) = local();
    shell.click(day_row(today(), w.plumber));
    shell.command(Trash);
    assert!(shell.space().tasks[&w.plumber].trashed_at.is_some());
    // the focus moved to the next row
    assert_eq!(
        shell.view().selection.focus,
        Some(day_row(today(), w.slides))
    );
    shell.command(Undo);
    assert!(shell.space().tasks[&w.plumber].trashed_at.is_none());
    shell.command(Redo);
    assert!(shell.space().tasks[&w.plumber].trashed_at.is_some());
    // a text edit is one step too (deviation undo-1)
    shell.click(day_row(today(), w.slides));
    shell.command(EditTitle);
    shell.send(Event::Edit(EditEvent::Submit {
        text: "Prepare the slides".to_owned(),
    }));
    assert_eq!(shell.space().tasks[&w.slides].title, "Prepare the slides");
    shell.command(Undo);
    assert_eq!(shell.space().tasks[&w.slides].title, "Prepare slides");
}

#[test]
fn redo_of_a_creation_follows_the_new_id() {
    let (mut shell, w) = local();
    shell.click(day_row(today(), w.plumber));
    shell.command(NewBelow);
    shell.send(Event::Edit(EditEvent::Submit {
        text: "Pay the bill".to_owned(),
    }));
    let created = *shell
        .space()
        .tasks
        .iter()
        .find(|(_, t)| t.title == "Pay the bill")
        .unwrap()
        .0;
    assert_eq!(
        shell.view().selection.focus,
        Some(day_row(today(), created))
    );
    shell.command(Undo);
    assert!(!shell.space().tasks.contains_key(&created));
    // redo re-creates it under a new id (tombstones are final); the focus
    // follows it
    shell.command(Redo);
    let now = data::current_id(&shell.model, created);
    assert_ne!(now, created);
    assert_eq!(shell.space().tasks[&now].title, "Pay the bill");
    assert_eq!(shell.view().selection.focus, Some(day_row(today(), now)));
    let row = &shell.view().plan.days[0].list.rows[1];
    assert_eq!(row.title, "Pay the bill");
    assert!(row.focused);
}

#[test]
fn drops_are_one_step_and_follow_the_forks_rules() {
    let (mut shell, w) = local();
    shell.source(Source::Stash);
    let before = applied(&shell);
    shell.send(Event::Pointer(PointerEvent::Drop {
        rows: vec![RowRef {
            list: ListRef::Stash,
            item: ItemRef::Task {
                id: w.dune.to_string(),
            },
        }],
        at: DropAt::List {
            list: day_list(today().add_days(1)),
            edge: Edge::Top,
        },
    }));
    assert_eq!(applied(&shell), before + 1);
    let dune = &shell.space().tasks[&w.dune];
    assert_eq!(dune.day.as_ref().unwrap().date, today().add_days(1));
    assert!(dune.stash.is_none(), "a stash row leaves the stash");
    shell.command(Undo);
    let dune = &shell.space().tasks[&w.dune];
    assert!(dune.day.is_none() && dune.stash.is_some());
    // a refused drop (a done task onto a day) stores nothing
    let before = applied(&shell);
    shell.send(Event::Pointer(PointerEvent::Drop {
        rows: vec![day_row(today(), w.expenses)],
        at: DropAt::List {
            list: day_list(today().add_days(1)),
            edge: Edge::Top,
        },
    }));
    assert_eq!(applied(&shell), before);
    // Ctrl-l in a month: the next day, same index
    shell.nav(NavEvent::SetPlanMode {
        mode: PlanMode::Month,
    });
    shell.click(day_row(today(), w.plumber));
    shell.command(MoveRight);
    assert_eq!(
        shell.space().tasks[&w.plumber].day.as_ref().unwrap().date,
        today().add_days(1)
    );
    assert_eq!(
        shell.view().selection.focus,
        Some(day_row(today().add_days(1), w.plumber))
    );
}

#[test]
fn capture_creates_and_a_capture_before_the_load_waits() {
    let (mut shell, w) = local();
    shell.send(Event::Capture {
        text: "Buy paint @tomorrow #home/month !r".to_owned(),
    });
    let paint = shell
        .space()
        .tasks
        .values()
        .find(|t| t.title == "Buy paint")
        .expect("captured");
    assert_eq!(paint.home.section, w.home_month);
    assert_eq!(paint.day.as_ref().unwrap().date, today().add_days(1));
    assert_eq!(shell.toast().as_deref(), Some("Added “Buy paint”"));

    // `iwilldo add`: Capture right after Start, before the replica loaded
    let (seed, _) = week(local_space(), false);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .with_changes(local_space(), &stamp(seed.writes, noon(today()) - DAY_MS));
    shell.now_ms = noon(today());
    shell.park_store = true;
    let mut shell = shell.start();
    assert!(!data::is_ready(&shell.model));
    shell.send(Event::Capture {
        text: "Call mum".to_owned(),
    });
    shell.resolve_store();
    assert!(shell.space().tasks.values().any(|t| t.title == "Call mum"));
}

#[test]
fn the_quick_add_popup_captures_and_closes() {
    let (mut shell, _) = launched(false, |s| s.platform.capture_only = true);
    let vm = shell.view();
    assert!(vm.editing.is_some() && vm.plan.days.is_empty());
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "Call mum @tomorrow".to_owned(),
    }));
    let Some(DialogVm::Capture { preview, .. }) = shell.view().dialog else {
        panic!("the preview");
    };
    assert_eq!(preview, ["Task: Call mum", "In: Inbox", "On: Tomorrow"]);
    shell.send(Event::Edit(EditEvent::Submit {
        text: "Call mum @tomorrow".to_owned(),
    }));
    assert!(shell.space().tasks.values().any(|t| t.title == "Call mum"));
    assert_eq!(
        shell.platform_log.last(),
        Some(&PlatformOperation::CloseWindow)
    );
}

/// What is typed before the replica is loaded is kept; a place used in one
/// process is a recent one in the next.
#[test]
fn the_capture_sheet_waits_for_the_load_and_remembers_the_place() {
    let sheet = |shell: &Shell| match shell.view().dialog {
        Some(DialogVm::Capture { sheet, .. }) => sheet,
        other => panic!("quick add, not {other:?}"),
    };
    let (seed, w) = week(local_space(), false);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .with_changes(local_space(), &stamp(seed.writes, noon(today()) - DAY_MS));
    shell.now_ms = noon(today());
    shell.platform.capture_only = true;
    shell.park_store = true;
    let mut shell = shell.start();
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "Call mum".to_owned(),
    }));
    assert_eq!(sheet(&shell), None);
    // nothing to choose from yet
    shell.send(Event::Dialog(DialogEvent::CaptureStep {
        part: CapturePart::When,
        forward: true,
    }));
    shell.resolve_store();
    let shown = sheet(&shell).expect("loaded");
    assert!(shown.can_add && shown.when[0].checked);
    shell.send(Event::Dialog(DialogEvent::CaptureWhere {
        section: w.home_month.to_string(),
    }));
    shell.send(Event::Edit(EditEvent::Submit {
        text: "Call mum".to_owned(),
    }));
    let mum = shell.space().tasks.values().find(|t| t.title == "Call mum");
    assert_eq!(mum.expect("added").home.section, w.home_month);

    let mut next = Shell::new();
    next.store = shell.store;
    next.now_ms = shell.now_ms;
    next.platform.capture_only = true;
    let next = next.start();
    let places = sheet(&next).expect("loaded").places;
    assert_eq!(places[1].label, "Home › Month");
    assert_eq!(places[1].heading, "Recent");
}

#[test]
fn search_uses_the_replicas_index_as_it_changes() {
    let (mut shell, w) = local();
    shell.command(Search);
    shell.nav(NavEvent::SearchQuery {
        query: "plumb".to_owned(),
    });
    let titles = |shell: &Shell| -> Vec<String> {
        match shell.view().overlay {
            Some(OverlayVm::Search { results, .. }) => {
                results.into_iter().map(|r| r.title).collect()
            }
            _ => panic!("the search overlay"),
        }
    };
    assert_eq!(titles(&shell), ["Call the plumber"]);
    // commands act on the focused hit: rename it, search again
    shell.command(EditTitle);
    shell.send(Event::Edit(EditEvent::Submit {
        text: "Call Mario the plumber".to_owned(),
    }));
    shell.nav(NavEvent::SearchQuery {
        query: "mario".to_owned(),
    });
    assert_eq!(titles(&shell), ["Call Mario the plumber"]);
    // Enter goes to the task in its project's list
    shell.command(Open);
    assert!(shell.view().overlay.is_none());
    assert_eq!(shell.view().sources.selected, Source::Inbox);
    assert_eq!(
        shell.view().selection.focus,
        Some(section_row(w.inbox, w.plumber))
    );
}

#[test]
fn the_trash_restores_and_purges() {
    let (mut shell, w) = local();
    shell.command(OpenTrash);
    let rows = match shell.view().overlay {
        Some(OverlayVm::Trash { rows, .. }) => rows,
        _ => panic!("the trash"),
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].subtitle, "Deleted yesterday · 29 days left");
    shell.commands(&[FocusDown, RestoreFromTrash]);
    assert!(shell.space().tasks[&w.old].trashed_at.is_none());
    assert_eq!(shell.toast().as_deref(), Some("Restored 1 task"));
    // trash it again and purge it, after the confirmation
    shell.command(Escape);
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    shell.click(section_row(w.home_month, w.old));
    shell.command(RemoveFromList);
    shell.commands(&[OpenTrash, FocusDown, RemoveFromList]);
    assert!(matches!(
        shell.view().dialog,
        Some(DialogVm::Confirm {
            destructive: true,
            ..
        })
    ));
    shell.send(Event::Dialog(DialogEvent::Confirm));
    assert!(!shell.space().tasks.contains_key(&w.old));
    assert!(!shell.store.data(w.space).tasks.contains_key(&w.old));
}

#[test]
fn opening_settings_loads_tokens_and_data_confirmations_show_over_ui() {
    let (mut shell, _) = shared();
    let before = shell.http_log.len();
    shell.command(OpenSettings);
    let urls: Vec<&str> = shell.http_log[before..]
        .iter()
        .map(|r| r.url.as_str())
        .collect();
    assert!(
        urls.iter().any(|u| u.ends_with("/api/v1/agents")),
        "{urls:?}"
    );
    assert!(matches!(shell.view().overlay, Some(OverlayVm::Settings(_))));
    // data's sign-out confirmation: shown by ui, answered to data
    shell.send(Event::Settings(SettingsEvent::SignOut));
    assert!(matches!(
        shell.view().dialog,
        Some(DialogVm::Confirm { ref title, .. }) if title == "Sign out?"
    ));
    // other commands wait; Esc cancels it
    shell.command(FocusDown);
    shell.command(Escape);
    assert!(shell.view().dialog.is_none());
    assert!(
        !shell
            .auth_log
            .contains(&iwilldo_core::effects::AuthOperation::SignOut)
    );
    shell.send(Event::Settings(SettingsEvent::SignOut));
    shell.send(Event::Dialog(DialogEvent::Confirm));
    assert!(
        shell
            .auth_log
            .contains(&iwilldo_core::effects::AuthOperation::SignOut)
    );
}

#[test]
fn yours_hides_the_partners_tasks_and_persists() {
    let (mut shell, _) = shared();
    let titles = |shell: &Shell| -> Vec<String> {
        let vm = shell.view();
        let day = vm.plan.days.iter().find(|d| d.is_today).unwrap();
        day.list.rows.iter().map(|r| r.title.clone()).collect()
    };
    assert_eq!(titles(&shell), ["Call the plumber", "Prepare slides"]);
    shell.command(ToggleYours);
    assert_eq!(titles(&shell), ["Prepare slides"]);
    assert!(shell.view().space.unwrap().yours_only);
    assert!(shell.store_log.contains(&StoreOperation::SetPref {
        key: keys::YOURS_ONLY.to_owned(),
        value: "true".to_owned(),
    }));
    // the widget filters the same way
    assert!(
        shell
            .view()
            .widget
            .rows
            .iter()
            .all(|r| r.title != "Call the plumber")
    );
    shell.command(ToggleYours);
    assert_eq!(titles(&shell), ["Call the plumber", "Prepare slides"]);
}

#[test]
fn ui_prefs_persist_through_the_store() {
    let (mut shell, w) = local();
    shell.source(Source::Project {
        id: w.work.to_string(),
    });
    shell.commands(&[TogglePlanMode, ToggleDetail]);
    let set = |key: &str, value: &str| StoreOperation::SetPref {
        key: key.to_owned(),
        value: value.to_owned(),
    };
    assert!(
        shell
            .store_log
            .contains(&set("ui.source", &format!("project:{}", w.work)))
    );
    assert!(shell.store_log.contains(&set("ui.plan_mode", "week")));
    assert!(shell.store_log.contains(&set("ui.detail_pane", "1")));
}

#[test]
fn converting_a_task_generates_todays_occurrence() {
    let (mut shell, w) = local();
    shell.source(Source::Inbox);
    shell.click(section_row(w.inbox, w.milk));
    shell.command(ConvertToTemplate);
    // every Wednesday: today is one
    shell.send(Event::Dialog(DialogEvent::Rule {
        rule: iwilldo_core::event::RuleSpec {
            freq: iwilldo_core::event::RuleFreq::Weekly,
            interval: 1,
            weekdays: vec![2],
            month_day: None,
            month: None,
            end: iwilldo_core::event::RuleEnd::Never,
        },
    }));
    assert!(!shell.space().tasks.contains_key(&w.milk));
    let today_titles: Vec<String> = iwilldo_domain::query::day_list(shell.space(), today())
        .todo
        .iter()
        .map(|id| shell.space().tasks[id].title.clone())
        .collect();
    assert!(
        today_titles.contains(&"Buy milk".to_owned()),
        "{today_titles:?}"
    );
    // one undo step takes back the conversion and its instance
    shell.command(Undo);
    assert!(
        shell
            .space()
            .tasks
            .values()
            .filter(|t| t.title == "Buy milk" && t.state == TaskState::Todo)
            .count()
            == 1
    );
    assert!(
        shell
            .space()
            .templates
            .values()
            .all(|t| t.title != "Buy milk")
    );
}

/// The quick-add window on a replica with the week in it, not started.
fn popup() -> (Shell, Week) {
    let (seed, w) = week(local_space(), false);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .with_changes(local_space(), &stamp(seed.writes, noon(today()) - DAY_MS));
    shell.now_ms = noon(today());
    shell.platform.capture_only = true;
    (shell, w)
}

fn submit(text: &str) -> Event {
    Event::Edit(EditEvent::Submit {
        text: text.to_owned(),
    })
}

/// The tasks in the store that weren't in the week.
fn added(shell: &Shell) -> Vec<iwilldo_domain::Task> {
    let (seed, _) = week(local_space(), false);
    let known: Vec<Id> = seed.writes.iter().map(|w| w.id).collect();
    let (_, replica) = &shell.store.spaces[&local_space()];
    let tasks = replica.materialize().tasks.into_values();
    tasks
        .filter(|t| t.template.is_none() && !known.contains(&t.id))
        .collect()
}

fn closes(shell: &Shell) -> usize {
    let log = shell.platform_log.iter();
    log.filter(|op| **op == PlatformOperation::CloseWindow)
        .count()
}

/// Enter pressed twice, before or after the replica is loaded.
#[test]
fn one_quick_add_window_adds_one_task() {
    let (shell, w) = popup();
    let mut shell = shell.start();
    shell.send(Event::Dialog(DialogEvent::CaptureWhere {
        section: w.home_month.to_string(),
    }));
    shell.send_together(vec![submit("Call mum @today"), submit("Call mum @today")]);
    shell.send(submit("Call mum @today"));
    let tasks = added(&shell);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].home.section, w.home_month);
    assert_eq!(closes(&shell), 1);

    let (mut shell, _) = popup();
    shell.park_store = true;
    let mut shell = shell.start();
    shell.send(submit("Call mum @today"));
    shell.send(submit("Call mum @today"));
    shell.resolve_store();
    assert_eq!(added(&shell).len(), 1);
    assert_eq!(closes(&shell), 1);
}

fn sheet_of(shell: &Shell) -> CaptureSheetVm {
    match shell.view().dialog {
        Some(DialogVm::Capture { sheet: Some(s), .. }) => s,
        other => panic!("the sheet, not {other:?}"),
    }
}

const SAVE_FAILED: &str = "Couldn't save your changes on this device";

fn error_of(shell: &Shell) -> Option<String> {
    shell.view().editing.expect("open").error
}

/// Answers the parked store: every save of a task fails, after it landed
/// (`landed`) or without.
fn fail_saves(shell: &mut Shell, landed: bool) {
    shell.park_store = false;
    for mut request in std::mem::take(&mut shell.parked_store) {
        let save = matches!(request.operation, StoreOperation::ApplyLocal { .. });
        let answer = if save && !landed {
            None
        } else {
            Some(shell.store.handle(&request.operation))
        };
        let answer = answer.filter(|_| !save);
        let failed = StoreResult::Error("disk full".to_owned());
        request.resolve(answer.unwrap_or(failed)).expect("resolves");
    }
    shell.settle();
}

/// The window closes on the store's answer. Until then it says it is
/// saving, and neither Enter nor Escape does anything.
#[test]
fn quick_add_closes_once_the_task_is_saved() {
    let (shell, _) = popup();
    let mut shell = shell.start();
    shell.park_store = true;
    shell.send(submit("Call mum @today"));
    let sheet = sheet_of(&shell);
    assert_eq!((sheet.add.as_str(), sheet.can_add), ("Saving…", false));
    shell.send(submit("Call mum @today"));
    shell.send(Event::Edit(EditEvent::Cancel));
    shell.send(Event::Dialog(DialogEvent::Cancel));
    shell.command(Escape);
    shell.nav(NavEvent::Back);
    assert_eq!(sheet_of(&shell).add, "Saving…");
    assert_eq!((closes(&shell), added(&shell).len()), (0, 0));
    shell.resolve_store();
    assert_eq!((closes(&shell), added(&shell).len()), (1, 1));
}

/// Escape after an Enter from before the load waits for that task too;
/// without one, or after a refusal, it closes.
#[test]
fn cancel_closes_the_window_unless_a_task_is_being_saved() {
    let (mut shell, _) = popup();
    shell.park_store = true;
    let mut shell = shell.start();
    shell.send(submit("Call mum"));
    shell.send(Event::Edit(EditEvent::Cancel));
    assert_eq!(closes(&shell), 0);
    shell.resolve_store();
    assert_eq!((closes(&shell), added(&shell).len()), (1, 1));

    let (shell, _) = popup();
    let mut shell = shell.start();
    shell.send(submit("  "));
    assert_eq!(closes(&shell), 0);
    shell.send(Event::Edit(EditEvent::Cancel));
    assert_eq!((closes(&shell), added(&shell).len()), (1, 0));
}

/// A failed save keeps the window with the error, the name and the choices,
/// also after an Escape. The retry saves what they are by then, as the same
/// task, whether or not the first save landed after all.
#[test]
fn a_failed_quick_add_is_retried_as_the_same_task() {
    for landed in [false, true] {
        let (shell, w) = popup();
        let mut shell = shell.start();
        let place = |shell: &mut Shell, section: Id| {
            shell.send(Event::Dialog(DialogEvent::CaptureWhere {
                section: section.to_string(),
            }));
        };
        place(&mut shell, w.home_month);
        shell.park_store = true;
        shell.send(submit("Call mum @today +stash !r"));
        shell.send(Event::Edit(EditEvent::Cancel));
        fail_saves(&mut shell, landed);
        assert_eq!(closes(&shell), 0);
        assert_eq!(error_of(&shell).as_deref(), Some(SAVE_FAILED));
        assert_eq!(shell.toast().as_deref(), Some(SAVE_FAILED));
        let sheet = sheet_of(&shell);
        assert_eq!((sheet.add.as_str(), sheet.can_add), ("Add", true));
        assert_eq!(sheet.place, "Home › Month");
        assert_eq!(added(&shell).len(), usize::from(landed));
        // nothing retries by itself
        let saves = applied(&shell);
        shell.fire_timers();
        assert_eq!(applied(&shell), saves);

        // another name, no day, no stash, no nature, another place
        shell.send(Event::Dialog(DialogEvent::Filter {
            text: "Call dad".to_owned(),
        }));
        assert_eq!(error_of(&shell), None);
        place(&mut shell, w.work_week);
        shell.send(submit("Call dad"));
        assert_eq!(closes(&shell), 1);
        for tasks in [added(&shell), {
            let space = shell.space().tasks.values();
            space
                .filter(|t| t.title.starts_with("Call ") && t.id != w.plumber)
                .cloned()
                .collect()
        }] {
            assert_eq!(tasks.len(), 1, "landed: {landed}");
            assert_eq!(tasks[0].title, "Call dad");
            assert_eq!(tasks[0].home.section, w.work_week);
            assert_eq!(tasks[0].nature, Nature::Unknown);
            assert!(tasks[0].day.is_none() && tasks[0].stash.is_none());
        }
        // what is synced later is that task and nothing of the first try
        let queued = shell.store.outbox.iter().map(|e| e.2.id);
        let queued: std::collections::BTreeSet<Id> = queued.collect();
        assert_eq!(
            queued.into_iter().collect::<Vec<_>>(),
            [added(&shell)[0].id]
        );
    }
}

/// `iwilldo add`: no `CloseWindow` without a save, and the reason.
#[test]
fn a_capture_event_that_is_not_saved_does_not_close() {
    let (shell, _) = popup();
    let mut shell = shell.start();
    shell.store.broken = true;
    shell.send(Event::Capture {
        text: "Call mum".to_owned(),
    });
    assert_eq!(closes(&shell), 0);
    assert_eq!(shell.toast().as_deref(), Some(SAVE_FAILED));
}

/// The main window: a failed save is a toast, once, and the save isn't
/// repeated.
#[test]
fn a_failed_save_in_the_main_window_is_a_toast() {
    let (mut shell, _) = local();
    shell.store.broken = true;
    let before = applied(&shell);
    shell.send(Event::Capture {
        text: "Call mum".to_owned(),
    });
    assert_eq!(shell.toast().as_deref(), Some(SAVE_FAILED));
    assert_eq!(applied(&shell), before + 1);
    assert_eq!(closes(&shell), 0);
}
