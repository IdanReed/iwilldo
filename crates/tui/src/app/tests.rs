use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use iwilldo_config::Config;
use iwilldo_core::{
    CommandId, Event,
    event::{DialogEvent, EditEvent, ItemRef, ListRef, NavEvent, RowRef},
    view_model::{ChoiceVm, DateChoiceVm, DialogVm, EditKind, EditingVm, OverlayVm},
};

use super::*;
use crate::sample;

fn app() -> App {
    let mut app = App::new(Config::default(), Vec::new());
    app.set_view(sample::ready());
    app
}

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Vec<Action> {
    app.on_key(KeyEvent::new(code, modifiers))
}

fn char(app: &mut App, c: char) -> Vec<Action> {
    press(app, KeyCode::Char(c), KeyModifiers::NONE)
}

fn sent(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .map(|a| match a {
            Action::Send(e) => format!("{e:?}"),
            Action::Quit => "Quit".into(),
            Action::ExternalEdit { text } => format!("ExternalEdit({text:?})"),
        })
        .collect()
}

fn commands(actions: &[Action]) -> Vec<CommandId> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Send(Event::Command { command }) => Some(*command),
            _ => None,
        })
        .collect()
}

#[test]
fn default_keymap_sends_core_commands() {
    let mut app = app();
    let none = KeyModifiers::NONE;
    let ctrl = KeyModifiers::CONTROL;
    for (code, modifiers, expected) in [
        (KeyCode::Char('j'), none, CommandId::FocusDown),
        (KeyCode::Char('k'), none, CommandId::FocusUp),
        (KeyCode::Char('h'), none, CommandId::FocusLeft),
        (KeyCode::Char('l'), none, CommandId::FocusRight),
        (KeyCode::Down, none, CommandId::FocusDown),
        (KeyCode::Char('j'), ctrl, CommandId::MoveDown),
        (KeyCode::Char('k'), ctrl, CommandId::MoveUp),
        (KeyCode::Char('h'), ctrl, CommandId::MoveLeft),
        (KeyCode::Char('l'), ctrl, CommandId::MoveRight),
        (KeyCode::Char(' '), none, CommandId::ToggleDone),
        (KeyCode::Char('O'), KeyModifiers::SHIFT, CommandId::NewAbove),
        (KeyCode::Char('S'), none, CommandId::Stash),
        (KeyCode::Char('?'), KeyModifiers::SHIFT, CommandId::Help),
        (KeyCode::Char('\\'), none, CommandId::ToggleStash),
        (KeyCode::Char('c'), ctrl, CommandId::Copy),
        (KeyCode::Enter, none, CommandId::Open),
        (KeyCode::Esc, none, CommandId::Escape),
        (KeyCode::Backspace, ctrl, CommandId::Trash),
    ] {
        let actions = press(&mut app, code, modifiers);
        assert_eq!(commands(&actions), [expected], "{code:?} {modifiers:?}");
    }
}

#[test]
fn key_sequences_wait_for_their_second_key() {
    let mut app = app();
    assert!(char(&mut app, 'g').is_empty());
    assert_eq!(app.keys.pending().as_deref(), Some("g"));
    assert_eq!(commands(&char(&mut app, 't')), [CommandId::OpenTrash]);
    assert!(char(&mut app, 'g').is_empty());
    assert_eq!(commands(&char(&mut app, 's')), [CommandId::OpenSettings]);
    // A key that doesn't continue the sequence acts on its own.
    assert!(char(&mut app, 'g').is_empty());
    assert_eq!(commands(&char(&mut app, 'j')), [CommandId::FocusDown]);
}

#[test]
fn q_quits_unless_the_keymap_binds_it() {
    let mut app = app();
    assert!(matches!(char(&mut app, 'q').as_slice(), [Action::Quit]));
    let loaded = iwilldo_config::parse("[keymap]\nq = \"toggle_done\"\n");
    let mut app = App::new(loaded.config, Vec::new());
    app.set_view(sample::ready());
    assert_eq!(commands(&char(&mut app, 'q')), [CommandId::ToggleDone]);
}

#[test]
fn remapped_keys_follow_the_config() {
    let loaded = iwilldo_config::parse("[keymap]\nz = \"toggle_done\"\nspace = \"none\"\n");
    let mut app = App::new(loaded.config, Vec::new());
    app.set_view(sample::ready());
    assert!(char(&mut app, ' ').is_empty());
    assert_eq!(commands(&char(&mut app, 'z')), [CommandId::ToggleDone]);
}

/// Types a key sequence ("g t", "ctrl-j") as terminal key events.
fn sequence(app: &mut App, keys: &str) -> Vec<Action> {
    let mut out = Vec::new();
    for chord in keys.split(' ') {
        out = app.on_key(crate::keys::event(chord));
    }
    out
}

/// Every default binding of every command, typed as a terminal sends it,
/// dispatches that command (PLAN §5 "Keyboard": the fork's keys).
#[test]
fn every_default_binding_dispatches_its_command() {
    let mut count = 0;
    for &command in CommandId::ALL {
        for keys in command.default_keys() {
            let mut app = app();
            let canonical = iwilldo_config::canonical_sequence(keys).unwrap();
            assert_eq!(
                commands(&sequence(&mut app, &canonical)),
                [command],
                "{keys} → {command:?}"
            );
            count += 1;
        }
    }
    assert!(count > CommandId::ALL.len(), "{count}");
}

/// Remapped keys, new sequences (up to four chords), unbinding, and a
/// sequence that fails part-way falling back to its last key.
#[test]
fn remaps_and_sequences_from_the_config() {
    let loaded = iwilldo_config::parse(
        "[keymap]\n\"g i\" = \"open_trash\"\n\", a b c\" = \"sync\"\n\"ctrl-n\" = \"focus_down\"\nj = \"none\"\n\"g t\" = \"none\"\n",
    );
    assert_eq!(loaded.issues, []);
    let mut app = App::new(loaded.config, Vec::new());
    app.set_view(sample::ready());
    assert_eq!(commands(&sequence(&mut app, "g i")), [CommandId::OpenTrash]);
    assert_eq!(commands(&sequence(&mut app, ", a b c")), [CommandId::Sync]);
    assert_eq!(
        commands(&sequence(&mut app, "ctrl-n")),
        [CommandId::FocusDown]
    );
    assert!(sequence(&mut app, "j").is_empty(), "unbound");
    // `g t` unbound: `t` after `g` is taken on its own.
    assert_eq!(
        commands(&sequence(&mut app, "g t")),
        [CommandId::ScheduleToday]
    );
    assert_eq!(
        commands(&sequence(&mut app, "g s")),
        [CommandId::OpenSettings]
    );
    // `, a` then `k`: the sequence is dropped, `k` acts on its own.
    assert_eq!(commands(&sequence(&mut app, ", a k")), [CommandId::FocusUp]);
    // The pending keys show on the status line.
    sequence(&mut app, ", a");
    assert_eq!(app.keys.pending().as_deref(), Some(", a"));
}

fn editing(kind: EditKind, text: &str) -> EditingVm {
    EditingVm {
        kind,
        row: RowRef {
            list: ListRef::Stash,
            item: ItemRef::Placeholder,
        },
        text: text.into(),
        multiline: false,
        placeholder: "New task…".into(),
        error: None,
        above: false,
    }
}

#[test]
fn an_open_editor_takes_the_keys_and_submits_text() {
    let mut app = app();
    let mut vm = sample::ready();
    vm.editing = Some(editing(EditKind::Title, "Buy mil"));
    app.set_view(vm.clone());
    // Keys that are commands elsewhere are text here.
    assert!(char(&mut app, 'k').is_empty());
    assert!(char(&mut app, 'j').is_empty());
    press(&mut app, KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(app.input.as_ref().unwrap().text(), "Buy milk");
    // A re-render of the same editor keeps what's typed.
    app.set_view(vm.clone());
    assert_eq!(app.input.as_ref().unwrap().text(), "Buy milk");
    assert_eq!(
        sent(&press(&mut app, KeyCode::Enter, KeyModifiers::NONE)),
        [format!(
            "{:?}",
            Event::Edit(EditEvent::Submit {
                text: "Buy milk".into()
            })
        )]
    );
    assert_eq!(
        sent(&press(&mut app, KeyCode::Esc, KeyModifiers::NONE)),
        [format!("{:?}", Event::Edit(EditEvent::Cancel))]
    );
    // Another editor reseeds; closing it closes the input.
    vm.editing = Some(editing(EditKind::NewTask, ""));
    app.set_view(vm.clone());
    assert_eq!(app.input.as_ref().unwrap().text(), "");
    vm.editing = None;
    app.set_view(vm);
    assert!(app.input.is_none());
    assert_eq!(commands(&char(&mut app, 'j')), [CommandId::FocusDown]);
}

#[test]
fn the_capture_editor_updates_its_preview_on_every_key() {
    let mut app = app();
    let mut vm = sample::ready();
    vm.editing = Some(editing(EditKind::Capture, ""));
    app.set_view(vm);
    let mut last = Vec::new();
    for c in "milk @today".chars() {
        last = sent(&char(&mut app, c));
    }
    assert_eq!(
        last,
        [format!(
            "{:?}",
            Event::Dialog(DialogEvent::Filter {
                text: "milk @today".into()
            })
        )]
    );
}

#[test]
fn search_types_the_query_then_enter_hands_keys_back() {
    let mut app = app();
    let mut vm = sample::ready();
    vm.overlay = Some(OverlayVm::Search {
        query: String::new(),
        results: Vec::new(),
        note: String::new(),
    });
    app.set_view(vm.clone());
    char(&mut app, 'm');
    let last = sent(&char(&mut app, 'i'));
    assert_eq!(
        last,
        [format!(
            "{:?}",
            Event::Nav(NavEvent::SearchQuery { query: "mi".into() })
        )]
    );
    // Results re-render the overlay; the box stays open with its text.
    vm.overlay = Some(OverlayVm::Search {
        query: "mi".into(),
        results: Vec::new(),
        note: "No matches.".into(),
    });
    app.set_view(vm.clone());
    assert_eq!(app.input.as_ref().unwrap().text(), "mi");
    assert!(press(&mut app, KeyCode::Enter, KeyModifiers::NONE).is_empty());
    assert!(app.input.is_none());
    app.set_view(vm.clone());
    assert!(app.input.is_none(), "Enter left the box for good");
    assert_eq!(commands(&char(&mut app, 'j')), [CommandId::FocusDown]);
    // `/` goes back into the box, with the query.
    assert!(char(&mut app, '/').is_empty());
    assert_eq!(app.input.as_ref().unwrap().text(), "mi");
    // A closed overlay forgets; the next search opens in the box.
    let mut closed = vm.clone();
    closed.overlay = None;
    app.set_view(closed);
    assert!(app.input.is_none());
    app.set_view(vm);
    assert_eq!(app.input.as_ref().unwrap().target, Target::Search);
}

#[test]
fn dialogs_answer_with_their_own_events() {
    let mut app = app();
    let mut vm = sample::ready();
    vm.dialog = Some(DialogVm::Confirm {
        title: "Delete project?".into(),
        message: "Its 3 tasks go to the trash.".into(),
        confirm: "Delete".into(),
        destructive: true,
    });
    app.set_view(vm.clone());
    assert_eq!(
        sent(&press(&mut app, KeyCode::Enter, KeyModifiers::NONE)),
        [format!("{:?}", Event::Dialog(DialogEvent::Confirm))]
    );
    assert_eq!(
        sent(&char(&mut app, 'n')),
        [format!("{:?}", Event::Dialog(DialogEvent::Cancel))]
    );
    assert!(char(&mut app, 'j').is_empty(), "modal");

    vm.dialog = Some(DialogVm::Date {
        title: "Schedule".into(),
        selected: None,
        selected_label: String::new(),
        today: "2026-12-16".into(),
        error: None,
        quick: vec![
            DateChoiceVm {
                label: "Today".into(),
                date: "2026-12-16".into(),
                detail: "Wed 16 Dec".into(),
            },
            DateChoiceVm {
                label: "Tomorrow".into(),
                date: "2026-12-17".into(),
                detail: "Thu 17 Dec".into(),
            },
        ],
    });
    app.set_view(vm.clone());
    assert_eq!(
        sent(&char(&mut app, '2')),
        [format!(
            "{:?}",
            Event::Dialog(DialogEvent::Date {
                date: Some("2026-12-17".into())
            })
        )]
    );
    assert!(char(&mut app, '9').is_empty());
    assert_eq!(
        sent(&char(&mut app, 'x')),
        [format!(
            "{:?}",
            Event::Dialog(DialogEvent::Date { date: None })
        )]
    );

    // List dialogs take commands; a filtered one takes letters as filter.
    let choice = |label: &str| ChoiceVm {
        label: label.into(),
        detail: String::new(),
        icon: String::new(),
        color: None,
        enabled: true,
        checked: false,
        id: String::new(),
        command: None,
        hint: String::new(),
    };
    vm.dialog = Some(DialogVm::Choose {
        title: "Actions".into(),
        filter: None,
        choices: vec![choice("Edit"), choice("Delete")],
        highlighted: 0,
    });
    app.set_view(vm.clone());
    assert_eq!(commands(&char(&mut app, 'j')), [CommandId::FocusDown]);
    assert_eq!(
        commands(&press(&mut app, KeyCode::Enter, KeyModifiers::NONE)),
        [CommandId::Open]
    );
    vm.dialog = Some(DialogVm::Choose {
        title: "Move to project".into(),
        filter: Some(String::new()),
        choices: vec![choice("Inbox"), choice("Home")],
        highlighted: 0,
    });
    app.set_view(vm);
    assert_eq!(
        sent(&char(&mut app, 'j')),
        [format!(
            "{:?}",
            Event::Dialog(DialogEvent::Filter { text: "j".into() })
        )]
    );
    assert_eq!(
        commands(&press(&mut app, KeyCode::Down, KeyModifiers::NONE)),
        [CommandId::FocusDown]
    );
    assert_eq!(
        commands(&press(&mut app, KeyCode::Enter, KeyModifiers::NONE)),
        [CommandId::Open]
    );
    assert_eq!(
        commands(&press(&mut app, KeyCode::Esc, KeyModifiers::NONE)),
        [CommandId::Escape]
    );
}
