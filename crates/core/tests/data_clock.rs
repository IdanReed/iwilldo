//! What a user does carries the time it was done: each event waits for a
//! clock reading of its own (`data::hold`), however long ago the last one
//! was, and the stamps never go backwards.

use crux_core::App;
use iwilldo_core::Cmd;
use iwilldo_core::data::{self, testing::*};
use iwilldo_core::effects::{Effect, TimeOperation, TimeResult};
use iwilldo_core::event::{CommandId, Event, SettingsEvent, ThemeChoice, WidgetEvent};
use iwilldo_domain::Id;
use iwilldo_sync::Hlc;

const SECOND: i64 = 1_000;

/// A signed-in device whose last clock reading is the sync round it just
/// finished.
fn synced() -> Shell {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(fixture_id(0x5_0001), "Personal", &[me_id()]);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .signed_in()
        .start();
    shell.serve(&mut server);
    assert!(shell.http.is_empty());
    assert!(shell.store.outbox.is_empty());
    shell
}

fn capture(text: &str) -> Event {
    Event::Capture {
        text: text.to_owned(),
    }
}

fn task(shell: &Shell, title: &str) -> Id {
    let mut found = shell.space().tasks.values().filter(|t| t.title == title);
    let id = found.next().unwrap_or_else(|| panic!("no {title}")).id;
    assert!(found.next().is_none(), "one {title}");
    id
}

/// The stamps waiting to sync, oldest first.
fn stamps(shell: &Shell) -> Vec<Hlc> {
    shell.store.outbox.iter().map(|(_, _, c)| c.hlc).collect()
}

#[test]
fn an_edit_after_a_pause_carries_the_time_it_was_made() {
    let mut shell = synced();
    let synced_at = shell.now_ms;

    // No timer fires and nothing else reads the clock meanwhile.
    shell.now_ms += 20 * SECOND;
    let made = shell.now_ms;
    shell.send(capture("Buy milk"));
    let milk = task(&shell, "Buy milk");
    assert_eq!(shell.space().tasks[&milk].created_at, made);
    assert!(!stamps(&shell).is_empty());
    assert!(stamps(&shell).iter().all(|h| h.wall_ms == made));
    assert_eq!(data::now_ms(&shell.model), synced_at + 20 * SECOND);

    // So do a widget's tap and an undo.
    for event in [
        Event::Widget(WidgetEvent::ToggleDone {
            task: milk.to_string(),
        }),
        Event::Command {
            command: CommandId::Undo,
        },
    ] {
        let before = stamps(&shell).len();
        shell.now_ms += 7 * SECOND;
        shell.send(event);
        let new = &stamps(&shell)[before..];
        assert!(!new.is_empty());
        assert!(new.iter().all(|h| h.wall_ms == shell.now_ms), "{new:?}");
    }
}

#[test]
fn stamps_rise_when_the_clock_steps_back_or_stands_still() {
    let mut shell = synced();
    shell.now_ms += 20 * SECOND;
    let first = shell.now_ms;
    shell.send(capture("One"));
    shell.now_ms -= 10 * SECOND;
    shell.send(capture("Two"));
    // Both before the clock moves again.
    shell.send_together(vec![capture("Three"), capture("Four")]);

    let created = ["One", "Two", "Three", "Four"]
        .map(|title| shell.space().tasks[&task(&shell, title)].created_at);
    assert_eq!(created, [first, first + 1, first + 2, first + 3]);
    let stamps = stamps(&shell);
    assert!(stamps.is_sorted(), "{stamps:?}");
    assert_eq!(stamps.first().unwrap().wall_ms, first);
}

/// The `Time::Now` an event asked for, and nothing else: no render of a view
/// that hasn't changed.
fn reading(command: &mut Cmd) -> crux_core::Request<TimeOperation> {
    let mut effects: Vec<Effect> = command.effects().collect();
    assert_eq!(effects.len(), 1);
    match effects.remove(0) {
        Effect::Time(request) if request.operation == TimeOperation::Now => request,
        other => panic!("{other:?}"),
    }
}

#[test]
fn events_run_in_the_order_they_came_whatever_the_order_of_the_readings() {
    let mut shell = synced();
    let base = shell.now_ms;
    let mut commands: Vec<Cmd> = [
        capture("One"),
        Event::Settings(SettingsEvent::SetTheme {
            theme: ThemeChoice::Dark,
        }),
        capture("Two"),
    ]
    .into_iter()
    .map(|event| shell.app.update(event, &mut shell.model))
    .collect();
    let mut readings: Vec<_> = commands.iter_mut().map(reading).collect();
    assert!(shell.space().tasks.is_empty(), "nothing ran yet");

    // A shell may answer in any order.
    for i in [2, 0, 1] {
        readings[i]
            .resolve(TimeResult::Now {
                epoch_ms: base + (i as i64 + 1) * SECOND,
                utc_offset_ms: 0,
            })
            .unwrap();
        let events: Vec<Event> = commands[i].events().collect();
        for event in events {
            shell.send(event);
        }
    }
    let created = |title| shell.space().tasks[&task(&shell, title)].created_at;
    assert_eq!(created("One"), base + 3 * SECOND);
    assert!(created("Two") > created("One"));
    assert_eq!(shell.view().theme.choice, ThemeChoice::Dark);
    assert!(stamps(&shell).is_sorted());
}
