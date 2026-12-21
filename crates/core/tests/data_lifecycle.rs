//! Lifecycle through the fake shell (ADR 0003 §Behaviour "Start"): load,
//! the Welcome/Ready phases, the inbox, an unusable database, events that
//! arrive before the replica, preferences, the clock and its timers.

use iwilldo_core::data::{self, keys, testing::*};
use iwilldo_core::effects::{AuthOperation, StoreOperation, WidgetsOperation};
use iwilldo_core::event::{AppEvent, Event, PlatformKind, SettingsEvent, ThemeChoice, WidgetEvent};
use iwilldo_core::view_model::{Phase, SyncState};
use iwilldo_domain::ids::{inbox_project_id, inbox_section_id};
use iwilldo_domain::{LocalDate, TaskState};

#[test]
fn a_fresh_install_welcomes_after_the_store_and_the_account_are_read() {
    let mut shell = Shell::new();
    assert_eq!(data::phase(&shell.model), Phase::Loading);
    shell.park_auth = true;
    let mut shell = shell.start();
    // Loaded, but the stored session isn't read yet: still loading.
    assert_eq!(data::phase(&shell.model), Phase::Loading);
    assert_eq!(shell.store_log[0], StoreOperation::Load);
    shell.resolve_auth();
    assert_eq!(data::phase(&shell.model), Phase::Welcome);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::SignedOut);
    assert_eq!(data::sync_vm(&shell.model).label, "Sign in to sync");
    assert!(data::space(&shell.model).is_none());
}

#[test]
fn a_device_with_data_is_ready_and_gets_its_inbox() {
    let shell = Shell::new().with_local_space("Personal").start();
    assert_eq!(data::phase(&shell.model), Phase::Ready);
    let space = shell.space();
    assert_eq!(space.name, "Personal");
    let inbox = inbox_project_id(space.id);
    assert!(space.projects[&inbox].inbox);
    assert!(space.sections.contains_key(&inbox_section_id(space.id)));
    // The inbox writes were persisted and queued.
    assert!(shell.store.outbox.len() >= 8);
    assert_eq!(
        data::sync_vm(&shell.model).pending as usize,
        // The entities waiting, not their registers (the inbox: two entities).
        shell.store.outbox_items()
    );
    // A second start changes nothing.
    let before = shell.store.outbox.len();
    let mut shell = shell;
    let platform = shell.platform.clone();
    shell.send(Event::App(AppEvent::Start { platform }));
    assert_eq!(shell.store.outbox.len(), before);
}

#[test]
fn the_inbox_is_created_once_per_space() {
    let shell = Shell::new().with_local_space("Personal").start();
    let store = shell.store.clone();
    // Restart on the same store: the inbox exists, nothing is written.
    let mut again = Shell::new();
    again.store = store;
    let again = again.start();
    assert_eq!(again.store.outbox.len(), shell.store.outbox.len());
}

#[test]
fn an_unusable_database_runs_in_memory_with_a_message() {
    let mut shell = Shell::new();
    shell.store.broken = true;
    let mut shell = shell.start();
    assert_ne!(data::phase(&shell.model), Phase::Loading);
    assert!(shell.toast().unwrap().contains("database"));
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::SignedOut);
    // Preferences still work in memory.
    shell.send(Event::Settings(SettingsEvent::SetTheme {
        theme: ThemeChoice::Dark,
    }));
    assert!(data::theme_vm(&shell.model).dark);
}

#[test]
fn a_widget_toggle_before_the_load_waits_for_it() {
    let mut shell = Shell::new().with_local_space("Personal").start();
    let task = shell.create_task("Water plants");
    let store = shell.store.clone();

    // A cold process: the widget tap comes before `Start`'s load answers.
    let mut cold = Shell::new();
    cold.store = store;
    cold.park_store = true;
    let platform = cold.platform.clone();
    cold.send(Event::App(AppEvent::Start { platform }));
    cold.send(Event::Widget(WidgetEvent::ToggleDone {
        task: task.to_string(),
    }));
    assert!(!data::is_ready(&cold.model));
    cold.resolve_store();
    assert_eq!(cold.space().tasks[&task].state, TaskState::Done);
    // The widget was pushed with the new state.
    let WidgetsOperation::Update { today } = cold.widgets_log.last().unwrap();
    assert_eq!(today.title, "Today · Sun 20 Dec");
}

#[test]
fn preferences_persist_and_survive_a_restart() {
    let mut shell = Shell::new().with_local_space("Personal").start();
    data::set_pref(&mut shell.model, "ui.plan_mode", "today".to_owned());
    let command = data::after_update(&mut shell.model);
    shell.run(command);
    assert_eq!(shell.store.prefs["ui.plan_mode"], "today");
    shell.send(Event::Settings(SettingsEvent::SetTheme {
        theme: ThemeChoice::Light,
    }));
    assert_eq!(shell.store.prefs[keys::THEME], "light");

    let mut again = Shell::new();
    again.store = shell.store.clone();
    let again = again.start();
    assert_eq!(
        data::pref(&again.model, "ui.plan_mode").as_deref(),
        Some("today")
    );
    assert_eq!(data::theme_vm(&again.model).choice, ThemeChoice::Light);
}

#[test]
fn the_system_theme_follows_the_platform() {
    let mut shell = Shell::new().with_local_space("Personal").start();
    assert!(!data::theme_vm(&shell.model).dark);
    shell.send(Event::App(AppEvent::SystemTheme { dark: true }));
    assert!(data::theme_vm(&shell.model).dark);
    shell.send(Event::Settings(SettingsEvent::SetTheme {
        theme: ThemeChoice::Light,
    }));
    assert!(!data::theme_vm(&shell.model).dark);
}

#[test]
fn today_comes_from_the_shells_clock_and_zone() {
    let mut shell = Shell::new().with_local_space("Personal");
    // 23:30 UTC on the 20th is already the 21st at UTC+2.
    shell.now_ms = noon(test_today()) + 11 * 3_600_000 + 30 * 60_000;
    shell.utc_offset_ms = 2 * 3_600_000;
    let shell = shell.start();
    assert_eq!(
        data::today(&shell.model),
        LocalDate::from_ymd(2026, 12, 21).unwrap()
    );
    assert_eq!(data::now_ms(&shell.model), shell.now_ms);
}

#[test]
fn the_midnight_timer_moves_today_and_rearms() {
    let mut shell = Shell::new().with_local_space("Personal").start();
    // Noon UTC: 12 h and a second to midnight.
    let midnight = 12 * 3_600_000 + 1_000;
    assert!(shell.timer_millis().contains(&midnight));
    shell.now_ms += midnight as i64;
    shell.fire_timers_of(midnight);
    assert_eq!(data::today(&shell.model), test_today().add_days(1));
    // A second past midnight: the next one is a day (less that second, plus
    // the margin) away.
    assert!(shell.timer_millis().contains(&(DAY_MS as u64)));
    let WidgetsOperation::Update { today } = shell.widgets_log.last().unwrap();
    assert_eq!(today.title, "Today · Mon 21 Dec");
}

#[test]
fn the_account_is_read_after_the_load() {
    let shell = Shell::new().with_local_space("Personal").start();
    assert_eq!(shell.auth_log, vec![AuthOperation::Load]);
}

#[test]
fn mobile_background_stops_live_updates_and_foreground_restarts_them() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(fixture_id(0x5_0001), "Personal", &[me_id()]);
    let mut shell = Shell::new()
        .with_kind(PlatformKind::Android)
        .with_local_space("Personal")
        .signed_in()
        .launch();
    shell.serve(&mut server);
    let listens = |s: &Shell| {
        s.platform_log
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    iwilldo_core::effects::PlatformOperation::ListenEvents { .. }
                )
            })
            .count()
    };
    let before = listens(&shell);
    assert!(before >= 1);
    shell.send(Event::App(AppEvent::Background));
    assert_eq!(
        shell.platform_log.last(),
        Some(&iwilldo_core::effects::PlatformOperation::StopEvents)
    );
    shell.send(Event::App(AppEvent::Foreground));
    shell.serve(&mut server);
    assert_eq!(listens(&shell), before + 1);
}

/// A daily template created on the device: today's instance at once, then
/// tomorrow's when midnight passes, with the deterministic stamp.
#[test]
fn recurring_instances_are_generated_at_midnight() {
    use iwilldo_domain::ops;
    use iwilldo_sync::Hlc;
    let mut shell = Shell::new().with_local_space("Personal").start();
    let task = shell.create_task("Stretch");
    let template = shell
        .commit(None, |d, c| {
            ops::convert_to_template(d, c, task, "FREQ=DAILY").map(|c| (c.id, c.writes))
        })
        .unwrap();
    let dates = |shell: &Shell| -> Vec<LocalDate> {
        let mut v: Vec<LocalDate> = shell
            .space()
            .tasks
            .values()
            .filter_map(|t| {
                t.template
                    .filter(|l| l.template == template)
                    .map(|l| l.date)
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(dates(&shell), vec![test_today()]);
    let midnight = 12 * 3_600_000 + 1_000;
    shell.now_ms += midnight as i64;
    shell.fire_timers_of(midnight);
    let tomorrow = test_today().add_days(1);
    assert_eq!(dates(&shell), vec![test_today(), tomorrow]);
    let id = iwilldo_domain::ids::instance_id(shell.space_id(), template, tomorrow);
    let stamps: Vec<Hlc> = shell
        .store
        .outbox
        .iter()
        .filter(|(_, _, c)| c.id == id)
        .map(|(_, _, c)| c.hlc)
        .collect();
    assert!(!stamps.is_empty());
    assert!(stamps.iter().all(|h| *h == Hlc::generated(tomorrow)));
    // Generation is upkeep, not an undo step of its own.
    assert_eq!(shell.undo_depth().0, 2);
}

#[test]
fn a_device_asleep_over_midnight_catches_up_on_the_next_reading() {
    use iwilldo_domain::ops;
    let mut shell = Shell::new().with_local_space("Personal").start();
    let task = shell.create_task("Stretch");
    let template = shell
        .commit(None, |d, c| {
            ops::convert_to_template(d, c, task, "FREQ=DAILY").map(|c| (c.id, c.writes))
        })
        .unwrap();
    // Two days later the app comes back; the midnight timer never fired.
    shell.now_ms += 2 * DAY_MS;
    shell.send(Event::App(AppEvent::Foreground));
    let count = shell
        .space()
        .tasks
        .values()
        .filter(|t| t.template.is_some_and(|l| l.template == template))
        .count();
    assert_eq!(count, 3);
    assert_eq!(data::today(&shell.model), test_today().add_days(2));
}

/// A capture-only process (`iwilldo add`, the quick-add popup) writes the
/// shared replica and exits: it never syncs, listens, polls or refreshes
/// the shared session, even with a stale token (review M2 #1: it could
/// rotate the refresh token and exit before storing the new one). The
/// running app, or the next start, syncs the capture.
#[test]
fn a_capture_only_process_never_syncs_listens_or_refreshes() {
    let mut shell = Shell::new().with_local_space("Personal");
    // An access token expired long ago: any request would refresh first.
    shell.stored_session = Some(session(shell.now_ms - 3_600_000));
    shell.platform.capture_only = true;
    let mut shell = shell.start();
    assert!(shell.http_log.is_empty(), "{:?}", shell.http_log);
    assert!(!shell.platform_log.iter().any(|p| matches!(
        p,
        iwilldo_core::effects::PlatformOperation::ListenEvents { .. }
    )));
    assert!(!shell.timer_millis().contains(&(15 * 60_000)));
    assert!(!shell.timer_millis().contains(&60_000));
    shell.create_task("From the popup");
    shell.fire_timers();
    shell.send(Event::App(AppEvent::Foreground));
    shell.send(Event::App(AppEvent::BackgroundSync));
    shell.send(Event::Settings(iwilldo_core::event::SettingsEvent::SyncNow));
    shell.fire_timers();
    assert!(shell.http_log.is_empty(), "{:?}", shell.http_log);
    assert!(
        !shell
            .auth_log
            .iter()
            .any(|a| matches!(a, AuthOperation::Store { .. } | AuthOperation::SignOut)),
        "{:?}",
        shell.auth_log
    );
    // The capture waits in the replica's outbox for the running app.
    assert!(!shell.store.outbox.is_empty());
}

#[test]
fn a_running_app_syncs_every_fifteen_minutes() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(fixture_id(0x5_0001), "Personal", &[me_id()]);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .signed_in()
        .start();
    shell.serve(&mut server);
    let syncs = server.syncs.len();
    assert!(shell.timer_millis().contains(&(15 * 60_000)));
    shell.fire_timers_of(15 * 60_000);
    shell.serve(&mut server);
    assert_eq!(server.syncs.len(), syncs + 1);
    assert!(shell.timer_millis().contains(&(15 * 60_000)), "re-armed");
}
