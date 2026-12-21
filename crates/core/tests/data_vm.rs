//! The view-model parts the data half owns (phase, theme, space, sync,
//! settings, toast, the Today widget, settings confirmations): insta
//! snapshots, and when the widget is pushed.

use iwilldo_core::data::{self, keys, testing::*};
use iwilldo_core::effects::WidgetsOperation;
use iwilldo_core::event::{AppEvent, Event, SettingsEvent, WidgetEvent};
use iwilldo_core::view_model::TodayWidgetVm;
use iwilldo_domain::ops::{self, NewTask, Position, TaskPatch};
use iwilldo_domain::{Assignee, Id, Nature, SpaceId};

macro_rules! snapshot {
    ($name:expr, $value:expr) => {
        insta::with_settings!({
            snapshot_path => "data_snapshots",
            prepend_module_to_snapshot => false,
            omit_expression => true,
        }, {
            insta::assert_json_snapshot!($name, $value);
        });
    };
}

fn shared() -> SpaceId {
    fixture_id(0x5_0002)
}

fn task(shell: &mut Shell, title: &str, nature: Nature, assignee: Assignee) -> Id {
    let new = NewTask {
        title: title.to_owned(),
        nature,
        assignee,
        ..NewTask::default()
    };
    shell
        .commit(None, |d, c| {
            ops::create_task(d, c, new).map(|c| (c.id, c.writes))
        })
        .unwrap()
}

fn schedule(shell: &mut Shell, ids: &[Id], days_from_today: i32) {
    let date = data::today(&shell.model).add_days(days_from_today);
    shell.commit(None, |d, c| {
        ops::schedule(d, c, ids, date, Position::Last).map(|w| ((), w))
    });
}

fn last_widget(shell: &Shell) -> TodayWidgetVm {
    let WidgetsOperation::Update { today } = shell.widgets_log.last().expect("a widget push");
    today.clone()
}

/// A shared space with today's tasks, one overdue, one done, one the
/// partner's.
fn planned() -> Shell {
    let mut shell = Shell::new().with_shared_space("Home").start();
    let a = task(&mut shell, "Pay rent", Nature::Red, Assignee::Unset);
    let b = task(
        &mut shell,
        "Call the plumber",
        Nature::Unknown,
        Assignee::User(me_id()),
    );
    let c = task(&mut shell, "Water plants", Nature::Green, Assignee::Unset);
    let d = task(
        &mut shell,
        "Noa's dentist",
        Nature::Unknown,
        Assignee::User(partner_id()),
    );
    let late = task(
        &mut shell,
        "Return the books",
        Nature::Unknown,
        Assignee::Unset,
    );
    schedule(&mut shell, &[a, b, c, d], 0);
    schedule(&mut shell, &[late], -2);
    shell.commit(None, |dd, ctx| {
        ops::toggle_done(dd, ctx, &[c]).map(|w| ((), w))
    });
    shell
}

#[test]
fn widget_today() {
    let shell = planned();
    snapshot!("widget__today", data::widget_vm(&shell.model));
    assert_eq!(last_widget(&shell), data::widget_vm(&shell.model));
}

#[test]
fn widget_yours_only() {
    let mut shell = planned();
    data::set_pref(&mut shell.model, keys::YOURS_ONLY, "true".to_owned());
    let command = data::after_update(&mut shell.model);
    shell.run(command);
    let widget = data::widget_vm(&shell.model);
    assert!(widget.rows.iter().all(|r| r.title != "Noa's dentist"));
    assert_eq!(last_widget(&shell), widget);
    snapshot!("widget__yours", widget);
}

#[test]
fn widget_empty_and_signed_out() {
    let shell = Shell::new().with_local_space("Personal").start();
    snapshot!("widget__empty", data::widget_vm(&shell.model));
    let shell = Shell::new().start();
    snapshot!("widget__welcome", data::widget_vm(&shell.model));
}

#[test]
fn the_widget_is_pushed_only_when_it_changes_or_is_asked_for() {
    let mut shell = planned();
    let pushes = shell.widgets_log.len();
    // A change elsewhere in the space doesn't change today's widget.
    task(&mut shell, "Someday", Nature::Unknown, Assignee::Unset);
    assert_eq!(shell.widgets_log.len(), pushes);
    // A ui preference changes nothing it shows.
    data::set_pref(&mut shell.model, "ui.zen", "true".to_owned());
    let command = data::after_update(&mut shell.model);
    shell.run(command);
    assert_eq!(shell.widgets_log.len(), pushes);
    // The widget host asks.
    shell.send(Event::Widget(WidgetEvent::Refresh));
    assert_eq!(shell.widgets_log.len(), pushes + 1);
    // Toggling from the widget updates it.
    let row = last_widget(&shell).rows[0].clone();
    assert!(!row.done);
    shell.send(Event::Widget(WidgetEvent::ToggleDone {
        task: row.task.clone(),
    }));
    let widget = last_widget(&shell);
    assert!(widget.rows.iter().any(|r| r.task == row.task && r.done));
    assert_eq!(shell.widgets_log.len(), pushes + 2);
}

#[test]
fn a_widget_toggle_finds_the_task_in_any_space() {
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .with_shared_space("Home")
        .start();
    let home = shell.space_id();
    let t = shell.create_task("In the current space");
    // Switch away; the widget still holds the old space's task.
    let other = data::space_vm(&shell.model).unwrap().others[0].id.clone();
    shell.send(Event::Settings(SettingsEvent::SwitchSpace { space: other }));
    assert_ne!(shell.space_id(), home);
    shell.send(Event::Widget(WidgetEvent::ToggleDone {
        task: t.to_string(),
    }));
    shell.send(Event::Settings(SettingsEvent::SwitchSpace {
        space: home.to_string(),
    }));
    assert_eq!(
        shell.space().tasks[&t].state,
        iwilldo_domain::TaskState::Done
    );
}

#[test]
fn chrome_parts() {
    let mut shell = Shell::new().with_shared_space("Home").start();
    snapshot!("phase__ready", data::phase(&shell.model));
    snapshot!("theme__system_light", data::theme_vm(&shell.model));
    shell.send(Event::App(AppEvent::SystemTheme { dark: true }));
    snapshot!("theme__system_dark", data::theme_vm(&shell.model));
    snapshot!("space__shared", data::space_vm(&shell.model));
    data::set_pref(&mut shell.model, keys::YOURS_ONLY, "true".to_owned());
    snapshot!("space__shared_yours", data::space_vm(&shell.model));
    snapshot!("sync__signed_out", data::sync_vm(&shell.model));
    let t = shell.create_task("Old");
    shell.commit(Some("Task \"Old\" was trashed"), |d, c| {
        ops::trash(d, c, &[t]).map(|w| ((), w))
    });
    snapshot!("toast__undo", data::toast_vm(&shell.model));
}

#[test]
fn sync_states() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(shared(), "Home", &[me_id(), partner_id()]);
    let mut shell = Shell::new().with_shared_space("Home").signed_in().start();
    snapshot!("sync__syncing", data::sync_vm(&shell.model));
    shell.serve(&mut server);
    snapshot!("sync__synced", data::sync_vm(&shell.model));
    shell.now_ms += 5 * 60_000;
    shell.fire_timers_of(60_000);
    shell.create_task("Waiting");
    snapshot!("sync__synced_pending", data::sync_vm(&shell.model));
    shell.fire_timers_of(2_000);
    shell.resolve_http(|_| transport_error());
    snapshot!("sync__offline", data::sync_vm(&shell.model));
    shell.fire_timers_of(30_000);
    shell.resolve_http(|_| status_response(500));
    snapshot!("sync__error", data::sync_vm(&shell.model));
}

#[test]
fn settings_screens() {
    let shell = Shell::new().start();
    snapshot!("settings__signed_out", data::settings_vm(&shell.model));

    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(shared(), "Home", &[me_id(), partner_id()]);
    let mut shell = Shell::new().with_shared_space("Home").signed_in().start();
    shell.serve(&mut server);
    let command = data::refresh_settings(&mut shell.model);
    shell.run(command);
    shell.serve(&mut server);
    shell.send(Event::Settings(SettingsEvent::Invite {
        username: "dana".into(),
    }));
    shell.send(Event::Settings(SettingsEvent::CreateToken {
        name: "Claude Code".into(),
    }));
    shell.serve(&mut server);
    snapshot!("settings__owner_new_token", data::settings_vm(&shell.model));

    shell.send(Event::Settings(SettingsEvent::RenameSpace {
        name: String::new(),
    }));
    snapshot!("settings__error", data::settings_vm(&shell.model).error);

    shell.create_task("Unsynced");
    shell.send(Event::Settings(SettingsEvent::SignOut));
    snapshot!("confirm__sign_out", data::confirm_dialog(&shell.model));
    let command = data::answer_confirm(&mut shell.model, false);
    shell.run(command);
    shell.send(Event::Settings(SettingsEvent::DeleteSpace));
    snapshot!("confirm__delete_space", data::confirm_dialog(&shell.model));
    let command = data::answer_confirm(&mut shell.model, false);
    shell.run(command);
    shell.send(Event::Settings(SettingsEvent::RemoveMember {
        user: partner_id().to_string(),
    }));
    snapshot!("confirm__remove_member", data::confirm_dialog(&shell.model));

    let mut debug = Shell::new();
    debug.platform.debug = true;
    let debug = debug.start();
    snapshot!(
        "settings__debug_signed_out",
        data::settings_vm(&debug.model)
    );
}

#[test]
fn text_edits_reach_the_widget() {
    let mut shell = planned();
    let first = last_widget(&shell).rows[0].task.parse::<Id>().unwrap();
    let patch = TaskPatch {
        title: Some("Pay the rent".into()),
        ..TaskPatch::default()
    };
    shell.commit(None, |d, c| {
        ops::update_tasks(d, c, &[(first, patch)]).map(|w| ((), w))
    });
    assert_eq!(last_widget(&shell).rows[0].title, "Pay the rent");
}
