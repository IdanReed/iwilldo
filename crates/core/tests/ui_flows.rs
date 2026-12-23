//! The ui half end to end, through the real core and B1a's fake shell:
//! commands reach `Store::ApplyLocal` as one batch with an undo toast,
//! undo/redo of ui actions (ids re-created by undo followed), drops,
//! capture (also before the replica is loaded, and the quick-add popup),
//! search over the replica's index, the trash, Settings, data's
//! confirmations and Yours/All.

mod ui_support;

use iwilldo_core::data::{self, keys};
use iwilldo_core::effects::{PlatformOperation, StoreOperation};
use iwilldo_core::event::{
    CapturePart, CommandId::*, DialogEvent, DropAt, Edge, EditEvent, Event, ItemRef, ListRef,
    NavEvent, PlanMode, PointerEvent, RowRef, SettingsEvent, Source,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::{DialogVm, OverlayVm};
use iwilldo_domain::{Id, TaskState};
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
