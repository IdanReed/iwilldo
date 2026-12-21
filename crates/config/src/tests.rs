use iwilldo_spike_core::CommandId;

use crate::{Issue, KeyError, Keymap, canonical_key, command_names, load, parse, parse_command};

#[test]
fn defaults_are_the_forks_shortcuts() {
    let keymap = Keymap::default();
    for (key, command) in [
        ("j", CommandId::FocusNext),
        ("k", CommandId::FocusPrev),
        ("h", CommandId::FocusOtherList),
        ("l", CommandId::FocusOtherList),
        ("ctrl-j", CommandId::MoveDown),
        ("ctrl-k", CommandId::MoveUp),
        ("ctrl-h", CommandId::MoveToOtherList),
        ("ctrl-l", CommandId::MoveToOtherList),
        ("space", CommandId::ToggleDone),
    ] {
        assert_eq!(keymap.command_for(key), Some(command), "{key}");
    }
    assert_eq!(keymap.bindings().count(), 9);
    assert_eq!(keymap.command_for("x"), None);
}

#[test]
fn an_empty_or_missing_file_is_the_defaults() {
    let loaded = parse("");
    assert_eq!(loaded.issues, []);
    assert_eq!(loaded.config.keymap, Keymap::default());

    let dir = tempfile::tempdir().unwrap();
    let loaded = load(&dir.path().join("nope.toml"));
    assert_eq!(loaded.issues, []);
    assert_eq!(loaded.config.keymap, Keymap::default());
}

#[test]
fn bindings_add_override_and_unbind() {
    let loaded = parse(
        r#"
        [keymap]
        x = "toggle_done"
        j = "move_down"
        space = "none"
        "Ctrl-N" = "focus_next"
        "#,
    );
    assert_eq!(loaded.issues, []);
    let keymap = &loaded.config.keymap;
    assert_eq!(keymap.command_for("x"), Some(CommandId::ToggleDone));
    assert_eq!(keymap.command_for("j"), Some(CommandId::MoveDown));
    assert_eq!(keymap.command_for("space"), None);
    assert_eq!(keymap.command_for("ctrl-n"), Some(CommandId::FocusNext));
    // Untouched defaults stay.
    assert_eq!(keymap.command_for("k"), Some(CommandId::FocusPrev));
}

#[test]
fn every_problem_is_reported_and_the_rest_applies() {
    let loaded = parse(
        r#"
        theme = "dark"
        [keymap]
        x = "toggle_everything"
        "hyper-q" = "toggle_done"
        "ctrl-" = "toggle_done"
        y = 3
        z = "toggle_done"
        "#,
    );
    let keymap = &loaded.config.keymap;
    assert_eq!(keymap.command_for("z"), Some(CommandId::ToggleDone));
    assert_eq!(keymap.command_for("x"), None);
    assert_eq!(keymap.command_for("y"), None);
    let mut issues = loaded.issues.clone();
    issues.sort_by_key(|i| format!("{i:?}"));
    assert_eq!(
        issues,
        [
            Issue::BadKey {
                key: "ctrl-".into(),
                reason: KeyError::UnknownKey(String::new())
            },
            Issue::BadKey {
                key: "hyper-q".into(),
                reason: KeyError::UnknownModifier("hyper".into())
            },
            Issue::NotAString { key: "y".into() },
            Issue::UnknownCommand {
                key: "x".into(),
                command: "toggle_everything".into()
            },
            Issue::UnknownSetting("theme".into()),
        ]
    );
    // Messages name what to fix.
    let message = Issue::UnknownCommand {
        key: "x".into(),
        command: "toggle_everything".into(),
    }
    .to_string();
    assert!(
        message.contains("toggle_done") && message.contains("\"none\""),
        "{message}"
    );
}

#[test]
fn two_spellings_of_one_key_are_reported() {
    let loaded = parse(
        r#"
        [keymap]
        "ctrl-x" = "move_up"
        "Ctrl-X" = "move_down"
        "#,
    );
    assert_eq!(loaded.issues.len(), 1, "{:?}", loaded.issues);
    assert!(matches!(&loaded.issues[0], Issue::Duplicate { .. }));
    assert!(loaded.config.keymap.command_for("ctrl-x").is_some());
}

#[test]
fn bad_toml_keeps_the_defaults_and_says_so() {
    let loaded = parse("[keymap\nj = ");
    assert_eq!(loaded.config.keymap, Keymap::default());
    assert!(matches!(loaded.issues.as_slice(), [Issue::Syntax(_)]));
}

#[test]
fn keymap_must_be_a_table() {
    let loaded = parse("keymap = 3");
    assert_eq!(loaded.issues, [Issue::NotATable("keymap".into())]);
}

#[test]
fn key_strings_have_one_canonical_spelling() {
    for (raw, canonical) in [
        ("j", "j"),
        ("J", "shift-j"),
        ("shift-o", "shift-o"),
        ("O", "shift-o"),
        ("Shift-Ctrl-K", "ctrl-shift-k"),
        ("Ctrl-N", "ctrl-n"),
        ("control-alt-x", "ctrl-alt-x"),
        ("cmd-p", "super-p"),
        ("Space", "space"),
        ("esc", "escape"),
        ("ctrl-Return", "ctrl-enter"),
        ("F12", "f12"),
        ("-", "-"),
        ("ctrl--", "ctrl--"),
        ("?", "?"),
        ("1", "1"),
    ] {
        assert_eq!(canonical_key(raw).as_deref(), Ok(canonical), "{raw}");
    }
    assert_eq!(canonical_key(""), Err(KeyError::Empty));
    assert_eq!(
        canonical_key("ctrl-ctrl-j"),
        Err(KeyError::RepeatedModifier("ctrl".into()))
    );
    assert_eq!(
        canonical_key("ctrl-banana"),
        Err(KeyError::UnknownKey("banana".into()))
    );
}

#[test]
fn every_command_round_trips_by_name() {
    let names = command_names();
    assert_eq!(names.len(), 7);
    for name in names {
        let command = parse_command(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(crate::command_name(command), name);
    }
    assert_eq!(parse_command("FocusNext"), None);
}
