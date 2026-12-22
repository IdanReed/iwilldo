use iwilldo_core::CommandId;
use iwilldo_core::event::{PlanMode, SplitDirection};

use crate::{
    Color, Issue, KeyError, Keymap, Layout, NamedColor, Origin, Resolved, Sequencer, canonical_key,
    canonical_sequence, command_name, command_names, display, load, parse, parse_command,
};

#[test]
fn defaults_are_the_cores_default_keys() {
    let keymap = Keymap::default();
    // The fork's shortcuts (PLAN §5) and the new ones.
    for (key, command) in [
        ("j", CommandId::FocusDown),
        ("k", CommandId::FocusUp),
        ("h", CommandId::FocusLeft),
        ("l", CommandId::FocusRight),
        ("ctrl-j", CommandId::MoveDown),
        ("ctrl-k", CommandId::MoveUp),
        ("ctrl-h", CommandId::MoveLeft),
        ("ctrl-l", CommandId::MoveRight),
        ("space", CommandId::ToggleDone),
        ("o", CommandId::NewBelow),
        ("O", CommandId::NewAbove),
        ("shift-o", CommandId::NewAbove),
        ("s", CommandId::PickDate),
        ("S", CommandId::Stash),
        ("T", CommandId::ConvertToTemplate),
        ("d", CommandId::RemoveFromList),
        ("x", CommandId::RemoveFromList),
        ("/", CommandId::Search),
        ("\\", CommandId::ToggleStash),
        ("u", CommandId::Undo),
        ("ctrl-r", CommandId::Redo),
        ("ctrl-shift-z", CommandId::Redo),
        ("?", CommandId::Help),
        ("@", CommandId::Assign),
        ("g t", CommandId::OpenTrash),
        ("g s", CommandId::OpenSettings),
    ] {
        assert_eq!(keymap.command_for(key), Some(command), "{key}");
    }
    // Every default key of every command is bound to it: no two commands
    // share a default key, and none was dropped as shadowed.
    let mut count = 0;
    for &command in CommandId::ALL {
        for key in command.default_keys() {
            assert_eq!(
                keymap.command_for(key),
                Some(command),
                "{key} → {command:?}"
            );
            count += 1;
        }
    }
    assert_eq!(keymap.bindings().count(), count);
    assert!(keymap.bindings().all(|(_, b)| b.origin == Origin::Default));
    assert_eq!(keymap.command_for("q"), None);
}

#[test]
fn an_empty_or_missing_file_is_the_defaults() {
    let loaded = parse("");
    assert_eq!(loaded.issues, []);
    assert_eq!(loaded.config.keymap, Keymap::default());
    assert_eq!(loaded.config.layout, Layout::default());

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
        q = "toggle_done"
        j = "move_down"
        space = "none"
        "Ctrl-N" = "focus_down"
        "g i" = "open_trash"
        "#,
    );
    assert_eq!(loaded.issues, []);
    let keymap = &loaded.config.keymap;
    assert_eq!(keymap.command_for("q"), Some(CommandId::ToggleDone));
    assert_eq!(keymap.command_for("j"), Some(CommandId::MoveDown));
    assert_eq!(keymap.command_for("space"), None);
    assert_eq!(keymap.command_for("ctrl-n"), Some(CommandId::FocusDown));
    assert_eq!(keymap.command_for("g i"), Some(CommandId::OpenTrash));
    // Untouched defaults stay, and remember where they came from.
    assert_eq!(keymap.command_for("k"), Some(CommandId::FocusUp));
    assert_eq!(keymap.command_for("g t"), Some(CommandId::OpenTrash));
    let origin = |k: &str| {
        keymap
            .bindings()
            .find(|(key, _)| *key == canonical_sequence(k).unwrap())
            .map(|(_, b)| b.origin)
    };
    assert_eq!(origin("q"), Some(Origin::Config));
    assert_eq!(origin("k"), Some(Origin::Default));
}

#[test]
fn every_problem_is_reported_and_the_rest_applies() {
    let loaded = parse(
        r##"
        colour = "dark"
        [keymap]
        q = "toggle_everything"
        "hyper-q" = "toggle_done"
        "ctrl-" = "toggle_done"
        "a b c d e" = "sync"
        y = 3
        z = "toggle_done"
        [layout]
        sources_width = 5
        detail_width = "wide"
        pane = 3
        [theme]
        accent = "chartreuse"
        must = "#d14d41"
        sparkle = "red"
        "##,
    );
    let config = &loaded.config;
    assert_eq!(config.keymap.command_for("z"), Some(CommandId::ToggleDone));
    assert_eq!(config.keymap.command_for("q"), None);
    // `y` keeps its default (copy): the bad value didn't apply.
    assert_eq!(config.keymap.command_for("y"), Some(CommandId::Copy));
    assert_eq!(config.layout, Layout::default());
    assert_eq!(config.theme.accent, Color::Default);
    assert_eq!(config.theme.must, Color::Rgb(0xd1, 0x4d, 0x41));
    let mut issues = loaded.issues.clone();
    issues.sort_by_key(|i| format!("{i:?}"));
    let kinds: Vec<String> = issues
        .iter()
        .map(|i| {
            format!("{i:?}")
                .split([' ', '('])
                .next()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "BadKey",
            "BadKey",
            "BadKey",
            "BadValue",
            "BadValue",
            "BadValue",
            "NotAString",
            "UnknownCommand",
            "UnknownSetting",
            "UnknownSetting",
            "UnknownSetting",
        ],
        "{issues:#?}"
    );
    assert!(issues.contains(&Issue::BadKey {
        key: "a b c d e".into(),
        reason: KeyError::TooLong(5)
    }));
    assert!(issues.contains(&Issue::BadKey {
        key: "hyper-q".into(),
        reason: KeyError::UnknownModifier("hyper".into())
    }));
    assert!(issues.contains(&Issue::UnknownSetting("colour".into())));
    assert!(issues.contains(&Issue::UnknownSetting("layout.pane".into())));
    assert!(issues.contains(&Issue::UnknownSetting("theme.sparkle".into())));
    // Messages name what to fix.
    let message = Issue::UnknownCommand {
        key: "q".into(),
        command: "toggle_everything".into(),
    }
    .to_string();
    assert!(
        message.contains("iwilldo keys") && message.contains("\"none\""),
        "{message}"
    );
    let message = issues
        .iter()
        .find(|i| matches!(i, Issue::BadValue { setting, .. } if setting == "layout.sources_width"))
        .unwrap()
        .to_string();
    assert!(message.contains("from 10 to 60"), "{message}");
}

#[test]
fn two_spellings_of_one_key_are_reported() {
    let loaded = parse(
        r#"
        [keymap]
        "ctrl-q" = "move_up"
        "Ctrl-Q" = "move_down"
        "#,
    );
    assert_eq!(loaded.issues.len(), 1, "{:?}", loaded.issues);
    assert!(matches!(&loaded.issues[0], Issue::Duplicate { .. }));
    assert!(loaded.config.keymap.command_for("ctrl-q").is_some());
}

#[test]
fn a_key_that_starts_sequences_shadows_them() {
    // Binding `g` alone would make `g t`, `g s` and the plan's modes
    // untypable: they go, and the user is told.
    let loaded = parse("[keymap]\ng = \"help\"\n");
    let keymap = &loaded.config.keymap;
    assert_eq!(keymap.command_for("g"), Some(CommandId::Help));
    assert_eq!(keymap.command_for("g t"), None);
    assert_eq!(keymap.command_for("g s"), None);
    assert_eq!(
        loaded.issues,
        [Issue::Shadowed {
            key: "g".into(),
            dropped: ["g 2", "g d", "g l", "g m", "g p", "g s", "g t", "g w"]
                .map(String::from)
                .to_vec(),
        }]
    );
    assert!(loaded.issues[0].to_string().contains("unbind \"g\""));

    // Sequences under a common prefix live together.
    let loaded = parse("[keymap]\n\"g g\" = \"this_week\"\n");
    assert_eq!(loaded.issues, []);
    assert_eq!(
        loaded.config.keymap.command_for("g g"),
        Some(CommandId::ThisWeek)
    );
    assert_eq!(
        loaded.config.keymap.command_for("g t"),
        Some(CommandId::OpenTrash)
    );
}

#[test]
fn bad_toml_keeps_the_defaults_and_says_so() {
    let loaded = parse("[keymap\nj = ");
    assert_eq!(loaded.config.keymap, Keymap::default());
    assert!(matches!(loaded.issues.as_slice(), [Issue::Syntax(_)]));
}

#[test]
fn sections_must_be_tables() {
    let loaded = parse("keymap = 3\nlayout = \"wide\"\ntheme = []");
    assert_eq!(
        loaded.issues,
        [
            Issue::NotATable("keymap".into()),
            Issue::NotATable("layout".into()),
            Issue::NotATable("theme".into()),
        ]
    );
}

#[test]
fn layout_and_theme_apply() {
    let loaded = parse(
        r##"
        [layout]
        sources_width = 30
        detail_width = 40
        [theme]
        accent = "Bright-Blue"
        muted = "grey"
        danger = "default"
        nice = "#00AA00"
        "##,
    );
    assert_eq!(loaded.issues, []);
    let config = &loaded.config;
    assert_eq!(
        config.layout,
        Layout {
            sources_width: 30,
            detail_width: 40,
            ..Layout::default()
        }
    );
    assert_eq!(config.theme.accent, Color::Named(NamedColor::BrightBlue));
    assert_eq!(config.theme.muted, Color::Named(NamedColor::BrightBlack));
    assert_eq!(config.theme.danger, Color::Default);
    assert_eq!(config.theme.nice, Color::Rgb(0, 0xaa, 0));
    assert_eq!(config.theme.must, Color::Default);
    assert_eq!(Color::parse("#12345"), None);
    assert_eq!(Color::parse("#gg0000"), None);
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
        ("@", "@"),
        ("\\", "\\"),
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
fn sequences_are_canonical_chords() {
    assert_eq!(canonical_sequence("g  T").as_deref(), Ok("g shift-t"));
    assert_eq!(
        canonical_sequence(" ctrl-x  Ctrl-S ").as_deref(),
        Ok("ctrl-x ctrl-s")
    );
    assert_eq!(canonical_sequence("   "), Err(KeyError::Empty));
    assert_eq!(canonical_sequence("a b c d").map(|s| s.len()), Ok(7));
    assert_eq!(canonical_sequence("a b c d e"), Err(KeyError::TooLong(5)));
    assert_eq!(
        canonical_sequence("g banana"),
        Err(KeyError::UnknownKey("banana".into()))
    );
}

#[test]
fn keys_display_like_the_cores_hints() {
    for (canonical, shown) in [
        ("ctrl-j", "Ctrl-j"),
        ("space", "Space"),
        ("shift-o", "O"),
        ("ctrl-shift-z", "Ctrl-Z"),
        ("g t", "g t"),
        ("g shift-t", "g T"),
        ("ctrl--", "Ctrl--"),
        ("?", "?"),
        ("shift-down", "Shift-Down"),
    ] {
        assert_eq!(display(canonical), shown, "{canonical}");
    }
}

#[test]
fn a_sequencer_waits_for_the_rest_of_a_sequence() {
    let keymap = Keymap::default();
    let mut seq = Sequencer::default();
    assert_eq!(seq.feed(&keymap, "g"), Resolved::Pending);
    assert_eq!(seq.pending().as_deref(), Some("g"));
    assert_eq!(
        seq.feed(&keymap, "t"),
        Resolved::Command(CommandId::OpenTrash)
    );
    assert_eq!(seq.pending(), None);
    assert_eq!(
        seq.feed(&keymap, "j"),
        Resolved::Command(CommandId::FocusDown)
    );
    // A key that doesn't continue the sequence is taken on its own.
    assert_eq!(seq.feed(&keymap, "g"), Resolved::Pending);
    assert_eq!(
        seq.feed(&keymap, "j"),
        Resolved::Command(CommandId::FocusDown)
    );
    assert_eq!(seq.feed(&keymap, "g"), Resolved::Pending);
    assert_eq!(seq.feed(&keymap, "q"), Resolved::Unbound);
    assert_eq!(seq.pending(), None);
    assert_eq!(seq.feed(&keymap, "hyper-x"), Resolved::Unbound);
    // Uppercase is shift, whichever way the shell spells it.
    assert_eq!(
        seq.feed(&keymap, "shift-s"),
        Resolved::Command(CommandId::Stash)
    );
    assert_eq!(seq.feed(&keymap, "S"), Resolved::Command(CommandId::Stash));
}

#[test]
fn help_lists_every_command_with_its_keys_and_doc() {
    let loaded = parse("[keymap]\nq = \"toggle_done\"\n\"g i\" = \"open_trash\"\n");
    let help = loaded.config.keymap.help();
    assert_eq!(help.len(), CommandId::ALL.len());
    let done = help
        .iter()
        .find(|e| e.command == CommandId::ToggleDone)
        .unwrap();
    assert_eq!(done.name, "toggle_done");
    assert_eq!(done.keys, ["Space", "q"]);
    assert!(done.doc.contains("done"));
    let trash = help
        .iter()
        .find(|e| e.command == CommandId::OpenTrash)
        .unwrap();
    assert_eq!(trash.keys, ["g t", "g i"]);
    assert!(
        help.iter()
            .all(|e| !e.doc.is_empty() && e.doc.ends_with('.'))
    );
    assert_eq!(loaded.config.keymap.hint(CommandId::FocusDown), "j / Down");
    assert_eq!(Keymap::empty().hint(CommandId::FocusDown), "");
}

#[test]
fn hints_in_view_models_follow_the_keymap() {
    let loaded = parse("[keymap]\nspace = \"none\"\nq = \"toggle_done\"\n");
    let mut actions = vec![iwilldo_core::view_model::ActionVm {
        command: CommandId::ToggleDone,
        label: "Toggle done".into(),
        hint: "Space".into(),
        enabled: true,
    }];
    loaded.config.keymap.fill_hints(&mut actions);
    assert_eq!(actions[0].hint, "q");
}

#[test]
fn every_command_round_trips_by_name() {
    let names = command_names();
    assert_eq!(names.len(), CommandId::ALL.len());
    for name in names {
        let command = parse_command(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(command_name(command), name);
    }
    assert_eq!(command_name(CommandId::FocusDown), "focus_down");
    assert_eq!(command_name(CommandId::RollOverdue), "roll_overdue");
    assert_eq!(parse_command("FocusDown"), None);
}

#[test]
fn layout_sets_the_start_panes_plan_split_and_narrow_width() {
    let loaded = parse(
        r#"
        [layout]
        sources = false
        detail = true
        plan = "today"
        split = "stacked"
        narrow_below = 80
        "#,
    );
    assert_eq!(loaded.issues, []);
    let layout = &loaded.config.layout;
    assert_eq!(layout.sources, Some(false));
    assert_eq!(layout.detail, Some(true));
    assert_eq!(layout.plan, Some(PlanMode::Today));
    assert_eq!(layout.split, Some(SplitDirection::Stacked));
    assert_eq!(layout.narrow_below, 80);
    // Unset: as the app was left; the defaults decide nothing.
    let default = Layout::default();
    assert_eq!(
        (default.sources, default.detail, default.plan),
        (None, None, None)
    );
    assert_eq!(default.split, None);
    assert_eq!(default.narrow_below, 100);

    let loaded = parse(
        r#"
        [layout]
        sources = "yes"
        plan = "year"
        split = "diagonal"
        narrow_below = -1
        "#,
    );
    assert_eq!(loaded.config.layout, Layout::default());
    let settings: Vec<String> = loaded
        .issues
        .iter()
        .map(|i| match i {
            Issue::BadValue { setting, .. } => setting.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        settings,
        [
            "layout.narrow_below",
            "layout.plan",
            "layout.sources",
            "layout.split"
        ]
    );
}

#[test]
fn layout_takes_every_plan_mode_and_split_direction() {
    for (name, mode) in [
        ("today", PlanMode::Today),
        ("week", PlanMode::Week),
        ("two_weeks", PlanMode::TwoWeeks),
        ("month", PlanMode::Month),
    ] {
        let loaded = parse(&format!("[layout]\nplan = \"{name}\"\n"));
        assert_eq!(loaded.issues, []);
        assert_eq!(loaded.config.layout.plan, Some(mode));
    }
    for (name, split) in [
        ("side_by_side", SplitDirection::SideBySide),
        ("stacked", SplitDirection::Stacked),
    ] {
        let loaded = parse(&format!("[layout]\nsplit = \"{name}\"\n"));
        assert_eq!(loaded.issues, []);
        assert_eq!(loaded.config.layout.split, Some(split));
    }
}

#[test]
fn terminal_colors_is_a_switch() {
    assert!(!parse("").config.theme.terminal_colors);
    let loaded = parse("[theme]\nterminal_colors = true\n");
    assert_eq!(loaded.issues, []);
    assert!(loaded.config.theme.terminal_colors);
    let loaded = parse("[theme]\nterminal_colors = \"yes\"\naccent = \"blue\"\n");
    assert!(!loaded.config.theme.terminal_colors);
    assert_eq!(loaded.config.theme.accent, Color::Named(NamedColor::Blue));
    assert!(matches!(
        &loaded.issues[..],
        [Issue::BadValue { setting, expected, .. }]
            if setting == "theme.terminal_colors" && expected == "true or false"
    ));
}

#[test]
fn theme_roles_and_preset_colours_apply() {
    let loaded = parse(
        r##"
        [theme]
        focus = "#334455"
        selection = "blue"
        chip = "cyan"
        [theme.colors]
        orange = "#e08030"
        pink = "bright_red"
        "##,
    );
    assert_eq!(loaded.issues, []);
    let theme = &loaded.config.theme;
    assert_eq!(theme.focus, Color::Rgb(0x33, 0x44, 0x55));
    assert_eq!(theme.selection, Color::Named(NamedColor::Blue));
    assert_eq!(theme.chip, Color::Named(NamedColor::Cyan));
    assert_eq!(theme.resolve("orange"), Some(Color::Rgb(0xe0, 0x80, 0x30)));
    assert_eq!(
        theme.resolve("pink"),
        Some(Color::Named(NamedColor::BrightRed))
    );
    // The rest keep the terminal palette; hex colours pass through.
    assert_eq!(theme.resolve("teal"), Some(Color::Named(NamedColor::Cyan)));
    assert_eq!(theme.resolve("#d14d41"), Some(Color::Rgb(0xd1, 0x4d, 0x41)));
    assert_eq!(theme.resolve("chartreuse"), None);

    let loaded = parse("[theme]\ncolors = \"loud\"\n[defaults]\n");
    assert_eq!(loaded.issues, [Issue::NotATable("theme.colors".into())]);
    let loaded = parse("[theme.colors]\nmauve = \"red\"\nred = \"nope\"\n");
    assert_eq!(loaded.issues.len(), 2, "{:?}", loaded.issues);
    assert!(
        loaded
            .issues
            .contains(&Issue::UnknownSetting("theme.colors.mauve".into()))
    );
}

/// The presets are the core's (`dialog__project_form`'s colours), in its
/// order.
#[test]
fn presets_are_the_cores() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/viewmodels/dialog__project_form.json");
    let vm: iwilldo_core::ViewModel =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let Some(iwilldo_core::view_model::DialogVm::Project { colors, .. }) = vm.dialog else {
        panic!("the fixture shows the project form");
    };
    assert_eq!(colors, crate::PRESETS);
}

#[test]
fn defaults_apply_and_are_checked() {
    let loaded = parse(
        r#"
        [defaults]
        profile = "work"
        editor = "nvim -u NONE"
        server_url = "http://127.0.0.1:10312"
        issuer = "http://127.0.0.1:9000"
        "#,
    );
    assert_eq!(loaded.issues, []);
    let defaults = &loaded.config.defaults;
    assert_eq!(defaults.profile.as_deref(), Some("work"));
    assert_eq!(defaults.editor.as_deref(), Some("nvim -u NONE"));
    assert_eq!(
        defaults.server,
        Some(crate::ServerOverride {
            url: "http://127.0.0.1:10312".into(),
            issuer: "http://127.0.0.1:9000".into(),
        })
    );

    let loaded = parse(
        r#"
        [defaults]
        profile = "../escape"
        editor = 3
        server_url = "ftp://x"
        colour = "red"
        "#,
    );
    assert_eq!(loaded.config.defaults, crate::Defaults::default());
    let mut settings: Vec<String> = loaded
        .issues
        .iter()
        .map(|i| match i {
            Issue::BadValue { setting, .. } => setting.clone(),
            Issue::UnknownSetting(s) => s.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    settings.sort();
    assert_eq!(
        settings,
        [
            "defaults.colour",
            "defaults.editor",
            "defaults.profile",
            "defaults.server_url"
        ]
    );
    // A server needs its issuer.
    let loaded = parse("[defaults]\nserver_url = \"https://example.com\"\n");
    assert_eq!(loaded.config.defaults.server, None);
    assert!(
        matches!(&loaded.issues[..], [Issue::BadValue { expected, .. }] if expected.contains("both")),
        "{:?}",
        loaded.issues
    );
}

#[test]
#[cfg(windows)]
fn the_default_path_is_in_roaming_app_data() {
    use std::path::Path;

    use crate::default_path;

    let set = |name: &str, value: Option<&str>| {
        // SAFETY: nextest runs each test in its own process, and no other
        // test here reads these.
        match value {
            Some(value) => unsafe { std::env::set_var(name, value) },
            None => unsafe { std::env::remove_var(name) },
        }
    };
    set("XDG_CONFIG_HOME", None);
    set("APPDATA", Some(r"C:\Users\u\AppData\Roaming"));
    set("USERPROFILE", Some(r"D:\u"));
    assert_eq!(
        default_path().unwrap(),
        Path::new(r"C:\Users\u\AppData\Roaming\iwilldo\config.toml")
    );
    set("APPDATA", None);
    assert_eq!(
        default_path().unwrap(),
        Path::new(r"D:\u\AppData\Roaming\iwilldo\config.toml")
    );
    // An absolute XDG path wins; another is ignored.
    set("XDG_CONFIG_HOME", Some(r"E:\config"));
    assert_eq!(
        default_path().unwrap(),
        Path::new(r"E:\config\iwilldo\config.toml")
    );
    set("XDG_CONFIG_HOME", Some("config"));
    assert_eq!(
        default_path().unwrap(),
        Path::new(r"D:\u\AppData\Roaming\iwilldo\config.toml")
    );
    set("USERPROFILE", None);
    assert_eq!(default_path(), None);
}
