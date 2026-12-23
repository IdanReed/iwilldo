//! The TUI column of PLAN §5's matrix, row by row, through keys: each test
//! presses the default keymap's keys on the real core and store and checks
//! what the core did and what the screen shows. `docs/tui.md` maps each
//! matrix row to its test here.

mod support;

use std::time::{Duration, Instant};

use crossterm::event::{MouseButton, MouseEventKind};
use iwilldo_config::Config;
use iwilldo_core::{
    event::{Flow, PaletteName, PaneId, PlanMode, Source, SplitDirection, ThemeChoice},
    view_model::{ArrangementVm, DialogVm, EditKind, NatureVm, OverlayVm, RowKind, SettingsVm},
};
use iwilldo_runtime::InlineRuntime;
use iwilldo_tui::{app::App, ui};
use ratatui::layout::Rect;
use support::Tui;

/// The left side: Inbox, Stash and the project tree; an entry picked with
/// the keys selects it, and `\\` opens the stash beside it.
#[test]
fn sources_are_picked_from_the_tree_by_keys() {
    let mut t = Tui::open(&["Buy milk", "Water the plants @today", "Read +stash"], "");
    assert_eq!(t.vm().sources.selected, Source::Inbox);
    let entries: Vec<&str> = t
        .vm()
        .sources
        .entries
        .iter()
        .map(|e| e.title.as_str())
        .collect();
    assert_eq!(entries, ["Inbox", "Stash"], "Today is not a source");
    // The first move focuses today in the plan; h enters the lists, and h
    // again the tree, on the selected entry.
    t.keys("j");
    assert_eq!(t.focused().as_deref(), Some("Water the plants"));
    t.keys("h");
    assert!(t.in_sources(), "{:?}", t.focused());
    t.keys("h");
    assert!(t.in_tree());
    assert_eq!(t.focused().as_deref(), Some("Inbox"));
    t.keys("j enter");
    assert_eq!(t.vm().sources.selected, Source::Stash);
    assert_eq!(t.list_titles("Stash"), ["Read"]);
    t.keys("k enter");
    assert_eq!(t.vm().sources.selected, Source::Inbox);
    assert!(t.list_titles("Inbox").contains(&"Buy milk".to_owned()));
    // `\\` opens the stash column beside the Inbox, and closes it.
    t.keys("\\");
    assert_eq!(t.vm().sources.selected, Source::Inbox);
    let stash = t.vm().sources.stash.as_ref().expect("the stash column");
    assert_eq!(stash.rows[0].title, "Read");
    let screen = t.screen(160, 40);
    let head = screen.lines().next().unwrap();
    let at = |needle: &str| {
        head.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {head}"))
    };
    assert!(at("Inbox") < at("Stash") && at("Stash") < at("[Today]"));
    assert!(screen.contains("Water the plants"), "{screen}");
    t.keys("\\");
    assert!(t.vm().sources.stash.is_none());
}

/// Plan: Today → Week → 2 weeks → Month (`w`, or `g d`, `g w`, `g 2`,
/// `g m`), next/previous/this period (`]` `[` `.`).
#[test]
fn the_plan_cycles_its_modes_and_pages() {
    let mut t = Tui::open(&["Call mum @today"], "");
    assert_eq!(t.vm().plan.mode, PlanMode::Today);
    for (key, mode, days) in [
        ("w", PlanMode::Week, 7),
        ("w", PlanMode::TwoWeeks, 14),
        ("w", PlanMode::Month, 35),
        ("w", PlanMode::Today, 1),
        ("g 2", PlanMode::TwoWeeks, 14),
        ("g m", PlanMode::Month, 35),
        ("g d", PlanMode::Today, 1),
        ("g w", PlanMode::Week, 7),
    ] {
        t.keys(key);
        assert_eq!(t.vm().plan.mode, mode, "{key}");
        assert_eq!(t.vm().plan.days.len(), days, "{key}");
        assert!(t.screen(160, 45).contains("Call mum"), "{key}");
    }
    let monday = |t: &Tui| t.vm().plan.days[0].date.clone();
    assert_eq!(monday(&t), "2026-12-14");
    t.keys("]");
    assert_eq!(monday(&t), "2026-12-21");
    assert_eq!(day_of(&t, "Call mum"), None, "not in the shown week");
    t.keys("[ [");
    assert_eq!(monday(&t), "2026-12-07");
    t.keys(".");
    assert_eq!(monday(&t), "2026-12-14");
}

/// The split: `|` stacks the plan under the sources, `<`/`>` grow and
/// shrink it, `=` puts its default size back.
#[test]
fn the_split_turns_and_resizes_by_keys() {
    let mut t = Tui::open(&["Task @today"], "");
    let share = |t: &Tui| t.vm().layout.plan_share;
    assert_eq!(t.vm().layout.split, SplitDirection::SideBySide);
    assert_eq!(share(&t), 30);
    let column = |t: &Tui| {
        let screen = t.screen(120, 40);
        let head = screen.lines().next().unwrap();
        head.chars().position(|c| c == '┃').expect("the divider")
    };
    let default = column(&t);
    t.keys("<");
    assert_eq!(share(&t), 35);
    assert!(column(&t) < default, "the divider moves left");
    t.keys("> >");
    assert_eq!(share(&t), 25);
    assert!(column(&t) > default);
    t.keys("=");
    assert_eq!((share(&t), column(&t)), (30, default));
    t.keys("|");
    assert_eq!(t.vm().layout.split, SplitDirection::Stacked);
    assert_eq!(share(&t), 40);
    let screen = t.screen(120, 40);
    let rule = screen.lines().position(|l| l.starts_with("━━"));
    let plan = screen.lines().position(|l| l.contains("[Today]"));
    assert!(rule.is_some() && plan > rule, "{screen}");
}

/// Dragging the divider moves it at once and stores the size on release;
/// a double-click puts the default back.
#[test]
fn the_divider_is_dragged_with_the_mouse() {
    let mut t = Tui::open(&["Task @today"], "");
    let area = Rect::new(0, 0, 120, 40);
    let divider = |t: &Tui| {
        let screen = t.screen(120, 40);
        let head = screen.lines().next().unwrap();
        u16::try_from(head.chars().position(|c| c == '┃').expect("the divider")).unwrap()
    };
    let start = divider(&t);
    let now = Instant::now();
    t.mouse(MouseEventKind::Down(MouseButton::Left), start, 5, area, now);
    t.mouse(MouseEventKind::Drag(MouseButton::Left), 60, 6, area, now);
    assert_eq!(divider(&t), 60, "it follows the pointer");
    assert_eq!(t.vm().layout.plan_share, 30, "not stored yet");
    t.mouse(MouseEventKind::Up(MouseButton::Left), 60, 6, area, now);
    assert_eq!(divider(&t), 60);
    let share = t.vm().layout.plan_share;
    assert!((49..=50).contains(&share), "{share}");
    // Kept for this mode only.
    t.keys("w");
    assert_eq!(t.vm().layout.plan_share, 40);
    t.keys("g d");
    assert_eq!(t.vm().layout.plan_share, share);

    let later = now + Duration::from_secs(5);
    for ms in [0, 200] {
        let at = later + Duration::from_millis(ms);
        t.mouse(MouseEventKind::Down(MouseButton::Left), 60, 5, area, at);
        t.mouse(MouseEventKind::Up(MouseButton::Left), 60, 5, area, at);
    }
    assert_eq!(t.vm().layout.plan_share, 30);
    assert_eq!(divider(&t), start);
}

/// Presses the left button at (`x`, `y`) and lets go there.
fn click(t: &mut Tui, x: u16, y: u16, area: Rect, now: Instant) {
    t.mouse(MouseEventKind::Down(MouseButton::Left), x, y, area, now);
    t.mouse(MouseEventKind::Up(MouseButton::Left), x, y, area, now);
}

/// Where `text` starts on the screen.
fn find(t: &Tui, text: &str, area: Rect) -> (u16, u16) {
    let screen = t.screen(area.width, area.height);
    for (y, line) in screen.lines().enumerate() {
        if let Some(at) = line.find(text) {
            let x = line[..at].chars().count();
            return (x as u16, y as u16);
        }
    }
    panic!("no {text:?} in\n{screen}");
}

/// Every divider beside the plan's drags with the mouse: the tree's, the
/// section columns' (sizing them all), the stash's and the detail pane's.
/// The size is stored on release and drawn from then on; a pane stops at its
/// minimum; a double click forgets the size.
#[test]
fn every_pane_divider_is_dragged_with_the_mouse() {
    let mut t = Tui::open(&["Task", "Later +stash"], "");
    let area = Rect::new(0, 0, 200, 40);
    t.add_project("Errands");
    t.enter_tree();
    t.focus_by("j", "Errands");
    t.keys("enter");
    t.keys("\\");
    let sections = t.vm().sources.lists.len();
    assert!(sections >= 2, "{sections}");
    let panes = |t: &Tui| ui::live_panes(&t.app, area).expect("panes");
    let mut now = Instant::now();
    for (pane, by) in [
        (PaneId::Tree, 12_i32),
        (PaneId::Section, 4),
        (PaneId::Stash, -9),
        (PaneId::Detail, -9),
    ] {
        if pane == PaneId::Detail {
            t.select(Source::Inbox);
            t.keys("l");
            assert_eq!(t.focused().as_deref(), Some("Task"));
            t.keys("v");
        }
        let edge = |t: &Tui| {
            let panes = panes(t);
            let edge = panes.edges.iter().find(|e| e.pane == pane);
            *edge.unwrap_or_else(|| panic!("no {pane:?} divider"))
        };
        let stored = |t: &Tui| {
            let sizes = &t.vm().layout.sizes;
            match pane {
                PaneId::Tree => sizes.tree,
                PaneId::Section => sizes.section,
                PaneId::Stash => sizes.stash,
                PaneId::Detail => sizes.detail,
            }
        };
        let start = edge(&t);
        let from = start.line.x;
        let to = u16::try_from(i32::from(from) + by).unwrap();
        now += Duration::from_secs(5);
        t.mouse(MouseEventKind::Down(MouseButton::Left), from, 5, area, now);
        t.mouse(MouseEventKind::Drag(MouseButton::Left), to, 5, area, now);
        assert_eq!(edge(&t).line.x, to, "{pane:?} follows the pointer");
        assert_eq!(stored(&t), None, "{pane:?} isn't stored yet");
        t.mouse(MouseEventKind::Up(MouseButton::Left), to, 5, area, now);
        assert_eq!(edge(&t).line.x, to, "{pane:?} stays");
        assert_eq!(stored(&t), Some(edge(&t).size()), "{pane:?}");

        // Far past the pane: it stops at a minimum, which is what's stored.
        let past = if by > 0 { 0 } else { area.width - 1 };
        t.mouse(
            MouseEventKind::Down(MouseButton::Left),
            to,
            5,
            area,
            now + Duration::from_secs(2),
        );
        t.mouse(MouseEventKind::Drag(MouseButton::Left), past, 5, area, now);
        t.mouse(MouseEventKind::Up(MouseButton::Left), past, 5, area, now);
        let least = edge(&t);
        assert_ne!(least.line.x, to, "{pane:?} got smaller");
        assert!(least.line.x.abs_diff(past) >= 16, "{pane:?}: {least:?}");
        assert_eq!(stored(&t), Some(least.size()), "{pane:?}");

        now += Duration::from_secs(5);
        for ms in [0, 200] {
            let at = now + Duration::from_millis(ms);
            click(&mut t, least.line.x, 5, area, at);
        }
        assert_eq!(stored(&t), None, "{pane:?} is forgotten");
        assert_eq!(edge(&t).line.x, from, "{pane:?} is back");
    }
}

/// Quick add by keys: the name, then the place. The arrows walk the
/// source's lists and reach the tree, Escape goes back to the name with its
/// text, and the added task has the focus.
#[test]
fn a_named_task_is_placed_with_the_arrows() {
    let mut t = Tui::open(&["First"], "");
    t.add_project("Errands");
    t.enter_tree();
    t.focus_by("j", "Errands");
    t.keys("enter ctrl-a");
    // An empty name stays.
    t.keys("enter");
    assert!(t.vm().editing.is_some() && t.vm().placing.is_none());
    t.type_text("Buy milk");
    t.keys("enter");
    let place = |t: &Tui| t.vm().placing.clone().expect("placing").destination;
    let first = place(&t);
    assert!(first.starts_with("Errands"), "{first}");
    let screen = t.screen(160, 30);
    assert!(
        screen.contains(&format!("Add to {first}")) && screen.contains("┏━"),
        "{screen}"
    );
    t.keys("right");
    let second = place(&t);
    assert!(second.starts_with("Errands") && second != first, "{second}");
    t.keys("left left");
    // In the tree, on the project, whose first list takes the task.
    let entry = t.vm().sources.entries.iter().find(|e| e.target);
    assert_eq!(entry.map(|e| e.title.as_str()), Some("Errands"));
    assert_eq!(place(&t), first);
    t.keys("up");
    let entry = t.vm().sources.entries.iter().find(|e| e.target);
    assert_eq!(entry.map(|e| e.title.as_str()), Some("Stash"));
    assert_eq!(place(&t), "Stash");
    t.keys("down");

    t.keys("esc");
    assert!(t.vm().placing.is_none());
    let typed = t.app.input.as_ref().map(|i| i.editor.text().to_owned());
    assert_eq!(typed.as_deref(), Some("Buy milk"));
    t.keys("enter");
    for _ in 0..4 {
        if place(&t) != second {
            t.keys("right");
        }
    }
    t.keys("enter");
    assert!(t.vm().placing.is_none());
    assert_eq!(t.focused().as_deref(), Some("Buy milk"));
    let list = second.split(" › ").last().unwrap().to_owned();
    assert_eq!(t.list_titles(&list), ["Buy milk"]);

    // A second Escape gives the task up.
    t.keys("ctrl-a");
    t.type_text("Never");
    t.keys("enter esc esc");
    assert!(t.vm().placing.is_none() && t.vm().editing.is_none());
    assert!(t.row("Never").is_none());
}

/// `t` while placing puts the task on today as well.
#[test]
fn a_task_is_placed_on_today() {
    let mut t = Tui::open(&["First"], "");
    t.keys("ctrl-a");
    t.type_text("Call mum");
    t.keys("enter t");
    assert!(t.vm().placing.is_none());
    assert_eq!(day_of(&t, "Call mum"), Some(today(&t)));
    assert!(t.list_titles("Inbox").contains(&"Call mum".to_owned()));
}

/// While placing, a click drops the task on a list (its rows and its empty
/// space), a day or a tree entry.
#[test]
fn a_task_is_placed_with_the_mouse() {
    let mut t = Tui::open(&["First"], "");
    t.add_project("Errands");
    let area = Rect::new(0, 0, 160, 30);
    let now = Instant::now();
    let name = |t: &mut Tui, title: &str| {
        t.keys("ctrl-a");
        t.type_text(title);
        t.keys("enter");
        assert!(t.vm().placing.is_some(), "{title}");
    };

    name(&mut t, "On a row");
    let (x, y) = find(&t, "○ First", area);
    click(&mut t, x + 2, y, area, now);
    name(&mut t, "Below them");
    let (x, y) = find(&t, "+ Below them", area);
    click(&mut t, x + 2, y + 8, area, now);
    assert!(t.vm().placing.is_none());
    assert_eq!(t.list_titles("Inbox"), ["First", "On a row", "Below them"]);

    name(&mut t, "On a day");
    let day = ui::live_panes(&t.app, area).unwrap().plan.unwrap();
    click(&mut t, day.x + 5, day.y + 6, area, now);
    assert!(t.vm().placing.is_none());
    assert_eq!(day_of(&t, "On a day"), Some(today(&t)));

    name(&mut t, "On an entry");
    let (x, y) = find(&t, "Errands", area);
    click(&mut t, x, y, area, now);
    assert!(t.vm().placing.is_none());
    assert_eq!(t.focused().as_deref(), Some("On an entry"));
    let title = t.vm().sources.lists[0].title.clone();
    assert_eq!(t.list_titles(&title), ["On an entry"]);
}

fn settings(t: &Tui) -> &SettingsVm {
    match &t.vm().overlay {
        Some(OverlayVm::Settings(s)) => s,
        other => panic!("{other:?}"),
    }
}

/// Settings, Layout: each arrangement's directions and share are set in its
/// row (left and right between them), and one button forgets them all.
#[test]
fn settings_arrange_every_layout() {
    let mut t = Tui::open(&["Task"], "");
    let week = |t: &Tui| -> ArrangementVm {
        let all = &settings(t).arrangements;
        assert_eq!(all.len(), 8);
        let at =
            |a: &&ArrangementVm| (a.split, a.mode) == (SplitDirection::SideBySide, PlanMode::Week);
        all.iter().find(at).unwrap().clone()
    };
    t.keys("g w g s");
    let start = week(&t);
    assert_eq!(
        (start.sources, start.plan),
        (Flow::Across, Some(Flow::Down))
    );
    t.settings_cursor("Side by side · Week");
    let screen = t.screen(120, 60);
    assert!(screen.contains("● Side by side · Week"), "{screen}");

    t.keys("enter");
    assert_eq!(week(&t).sources, Flow::Down);
    t.keys("l enter");
    assert_eq!(week(&t).plan, Some(Flow::Across));
    t.keys("l + +");
    assert_eq!(week(&t).plan_share, start.plan_share + 10);
    t.keys("-");
    assert_eq!(week(&t).plan_share, start.plan_share + 5);
    // Typed; what isn't a number asks again.
    t.keys("l enter ctrl-u");
    t.type_text("wide");
    t.keys("enter");
    assert!(t.app.input.is_some());
    t.keys("ctrl-u");
    t.type_text("62 %");
    t.keys("enter");
    assert!(t.app.input.is_none());
    assert_eq!(week(&t).plan_share, 62);
    // Back to the first cell.
    t.keys("h h h enter");
    assert_eq!(week(&t).sources, Flow::Across);
    // The one on screen follows at once.
    assert_eq!(t.vm().layout.plan_share, 62);
    assert_eq!(t.vm().layout.plan_flow, Flow::Across);
    // A month has no direction for its days.
    t.settings_cursor("Side by side · Month");
    assert!(settings(&t).arrangements[3].plan.is_none());
    t.keys("l -");
    assert_eq!(settings(&t).arrangements[3].plan_share, 60);

    t.settings_cursor("Reset the layout");
    t.keys("enter");
    assert_eq!(week(&t), start);
}

/// Settings by mouse: each word of a switch sets its side, − and + step the
/// share and its number asks for one, a theme is picked; any other line only
/// gets the highlight, and the screen stays where it is.
#[test]
fn settings_work_with_the_mouse() {
    let mut t = Tui::open(&["Task"], "");
    let area = Rect::new(0, 0, 100, 30);
    let now = Instant::now();
    // Presses `dx` columns after the start of `label`.
    let press = |t: &mut Tui, label: &str, dx: u16| {
        let (x, y) = find(t, label, area);
        click(t, x + dx, y, area, now);
        assert_eq!(find(t, label, area), (x, y), "the screen moved");
    };
    // The table's columns after a row's label.
    let (lists, days, share) = (24, 40, 56);
    let (across, down) = (2, 10);
    let today = |t: &Tui| settings(t).arrangements[0].clone();
    let label = "Side by side · Today";
    for look in [false, true] {
        t.app.truecolor = look;
        t.keys("g s");
        t.settings_cursor("Reset the layout");
        t.keys("enter");
        let start = today(&t);
        assert_eq!(
            (start.sources, start.plan),
            (Flow::Across, Some(Flow::Down))
        );

        press(&mut t, label, lists + down);
        assert_eq!(today(&t).sources, Flow::Down);
        // The side it is on already: no turn.
        press(&mut t, label, lists + down);
        assert_eq!(today(&t).sources, Flow::Down);
        press(&mut t, label, lists + across);
        assert_eq!(today(&t).sources, Flow::Across);
        press(&mut t, label, days + across);
        assert_eq!(today(&t).plan, Some(Flow::Across));
        press(&mut t, label, share + 6);
        press(&mut t, label, share + 6);
        assert_eq!(today(&t).plan_share, start.plan_share + 10);
        press(&mut t, label, share);
        assert_eq!(today(&t).plan_share, start.plan_share + 5);
        press(&mut t, label, share + 2);
        assert!(t.app.input.is_some());
        // A click elsewhere leaves the text being typed alone.
        press(&mut t, label, share + 6);
        assert!(t.app.input.is_some());
        t.keys("ctrl-u");
        t.type_text("50");
        t.keys("enter");
        assert_eq!(today(&t).plan_share, 50);

        // The highlight alone, then Enter.
        press(&mut t, "Reset the layout", 3);
        assert_eq!(today(&t).plan_share, 50);
        t.keys("enter");
        assert_eq!(today(&t), start);

        // Down to the themes with the wheel.
        while !t.screen(area.width, area.height).contains("GitHub Light") {
            t.mouse(MouseEventKind::ScrollDown, 5, 5, area, now);
        }
        press(&mut t, "Tokyo Night  ", 6);
        assert_eq!(t.vm().theme.name, PaletteName::TokyoNight);
        press(&mut t, "Gruvbox Light  ", 30);
        assert_eq!(t.vm().theme.name, PaletteName::GruvboxLight);
        // Its own label changes with it.
        let (x, y) = find(&t, "Theme: Light", area);
        click(&mut t, x, y, area, now);
        assert_eq!(settings(&t).theme, ThemeChoice::Dark);
        t.keys("esc");
    }
}

/// Settings, Appearance: a theme picked from the eight is its side's, and
/// the choice.
#[test]
fn settings_pick_a_theme() {
    let mut t = Tui::open(&["Task"], "");
    t.keys("g s");
    assert_eq!(settings(&t).palettes.len(), 8);
    t.settings_cursor("Gruvbox Light");
    t.keys("enter");
    assert_eq!(settings(&t).theme, ThemeChoice::Light);
    assert_eq!(t.vm().theme.name, PaletteName::GruvboxLight);
    t.settings_cursor("Tokyo Night");
    t.keys("enter");
    assert_eq!(settings(&t).theme, ThemeChoice::Dark);
    assert_eq!(t.vm().theme.name, PaletteName::TokyoNight);
    assert!(t.screen(120, 60).contains("● Tokyo Night"));
    // System switches between the two themes picked.
    t.settings_cursor("Theme: Dark");
    t.keys("enter");
    assert_eq!(settings(&t).theme, ThemeChoice::System);
}

/// The way tasks move: `Ctrl-l` on the left schedules, `Ctrl-h` in the
/// plan's first column takes the task off its day again.
#[test]
fn tasks_move_from_the_left_to_the_plan() {
    let mut t = Tui::open(&["Alpha", "Bravo", "Charlie"], "");
    t.enter_sources();
    t.focus("Alpha");
    t.keys("ctrl-l");
    let today = today(&t);
    assert_eq!(day_of(&t, "Alpha"), Some(today.clone()));
    assert!(t.list_titles("Inbox").contains(&"Alpha".to_owned()));
    assert!(t.in_sources(), "focus stays on the left");
    assert_eq!(t.focused().as_deref(), Some("Alpha"));
    // Several in a row.
    t.keys("j ctrl-l");
    let planned: Vec<&str> = t.vm().plan.days[0]
        .list
        .rows
        .iter()
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(planned, ["Alpha", "Bravo"]);
    // Out of the plan again.
    t.keys("l");
    t.focus("Bravo");
    t.keys("ctrl-h");
    assert_eq!(day_of(&t, "Bravo"), None);
    assert_eq!(day_of(&t, "Alpha"), Some(today));
    assert!(t.list_titles("Inbox").contains(&"Bravo".to_owned()));
}

/// Create (`o`), edit the title (`i`), complete (Space), nature (`1`/`2`/
/// `3`).
#[test]
fn create_edit_complete_and_nature() {
    let mut t = Tui::open(&["First"], "");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "First");
    t.keys("o");
    assert!(matches!(&t.vm().editing, Some(e) if e.kind == EditKind::NewTask));
    // Keys that are commands elsewhere are text in the editor.
    t.type_text("Second jk");
    t.keys("backspace backspace backspace enter");
    assert_eq!(t.list_titles("Inbox"), ["First", "Second"]);
    // The editor showed on the bottom line while open; it's closed now.
    assert!(t.vm().editing.is_none());

    t.focus_by("j", "Second");
    t.keys("i");
    assert_eq!(t.app.input.as_ref().unwrap().text(), "Second");
    t.keys("ctrl-u");
    t.type_text("Renamed");
    t.keys("enter");
    assert_eq!(t.list_titles("Inbox"), ["First", "Renamed"]);
    // An empty title is refused and the editor stays, with the error shown.
    t.keys("i ctrl-u enter");
    let error = t.vm().editing.as_ref().and_then(|e| e.error.clone());
    assert!(error.is_some(), "{:?}", t.vm().editing);
    assert!(t.screen(120, 20).contains(&error.unwrap()));
    t.keys("esc");
    assert!(t.vm().editing.is_none());

    t.focus_by("j", "Renamed");
    t.keys("1");
    assert_eq!(t.row("Renamed").unwrap().nature, NatureVm::Red);
    t.keys("2");
    assert_eq!(t.row("Renamed").unwrap().nature, NatureVm::Green);
    t.keys("3");
    assert_eq!(t.row("Renamed").unwrap().nature, NatureVm::Unknown);
    t.focus_by("k", "First");
    t.keys("space");
    assert!(t.row("First").unwrap().done);
    t.focus_by("j", "First");
    t.keys("space");
    assert!(!t.row("First").unwrap().done);
}

/// Checklists: `c` adds items (Enter saves and opens the next), shown in
/// the detail pane (`v`), toggled there with Space.
#[test]
fn checklist_items_from_the_keys() {
    let mut t = Tui::open(&["Pack"], "");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "Pack");
    t.keys("c");
    assert!(matches!(&t.vm().editing, Some(e) if e.kind == EditKind::NewChecklistItem));
    t.type_text("Passport");
    t.keys("enter");
    // Enter chains: the next item's editor is open.
    assert!(matches!(&t.vm().editing, Some(e) if e.kind == EditKind::NewChecklistItem));
    t.type_text("Charger");
    t.keys("enter esc");
    assert_eq!(t.row("Pack").unwrap().checklist.as_deref(), Some("0/2"));
    // `c` opened the detail pane, where the checklist is.
    assert!(t.vm().layout.detail_visible);
    let detail = t.vm().detail.as_ref().expect("the detail pane");
    let items: Vec<&str> = detail
        .checklist
        .rows
        .iter()
        .filter(|r| r.kind == RowKind::ChecklistItem)
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(items, ["Passport", "Charger"]);
    let screen = t.screen(160, 40);
    assert!(
        screen.contains("Details") && screen.contains("Passport"),
        "{screen}"
    );
    // In the checklist column, toggle the first item.
    t.focus_by("k", "Passport");
    t.keys("space");
    assert_eq!(t.row("Pack").unwrap().checklist.as_deref(), Some("1/2"));
    // `v` closes the detail pane, and opens it again.
    t.keys("v");
    assert!(!t.vm().layout.detail_visible);
    assert!(!t.screen(160, 40).contains("Details"));
    t.keys("v");
    assert!(t.vm().layout.detail_visible);
}

/// Descriptions go to `$EDITOR` (`e`), and what it saved comes back.
#[test]
fn descriptions_are_edited_externally() {
    let mut t = Tui::open(&["Plan trip"], "");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "Plan trip");
    t.editor_answer = Some("# Plan\n- book **flights**".into());
    t.keys("e");
    assert_eq!(t.edited, [""]);
    assert!(t.vm().editing.is_none(), "submitted");
    let detail = t.vm().detail.as_ref().expect("e opens the detail");
    assert_eq!(detail.description, "# Plan\n- book **flights**");
    let screen = t.screen(160, 40);
    assert!(screen.contains("• book flights"), "{screen}");
    // An unchanged file cancels.
    t.editor_answer = None;
    t.keys("e");
    assert_eq!(t.edited.len(), 2);
    assert!(t.vm().editing.is_none());
    assert_eq!(
        t.vm().detail.as_ref().unwrap().description,
        "# Plan\n- book **flights**"
    );
}

/// The day each task is on, by title (`None`: no day).
fn day_of(t: &Tui, title: &str) -> Option<String> {
    t.vm()
        .plan
        .days
        .iter()
        .find(|d| {
            d.list
                .rows
                .iter()
                .chain(&d.list.done)
                .any(|r| r.title == title)
        })
        .map(|d| d.date.clone())
}

fn today(t: &Tui) -> String {
    t.vm()
        .plan
        .days
        .iter()
        .find(|d| d.is_today)
        .map(|d| d.date.clone())
        .expect("today is in the plan")
}

/// Moves by keys: reorder (`Ctrl-j`/`Ctrl-k`), schedule today (`t`), pick a
/// date (`s`: a shortcut, or a typed date), move between days and weeks
/// (`Ctrl-j`/`Ctrl-k`, `Ctrl-l`/`Ctrl-h`), unschedule (`r`), stash (`S`), move to a project
/// (`m`, the picker's filter).
#[test]
fn moves_by_keys() {
    let mut t = Tui::open(&["Alpha", "Bravo", "Charlie"], "");
    t.add_project("Errands");
    t.keys("g 2");
    t.enter_sources();
    t.focus("Alpha");
    t.keys("ctrl-j");
    assert_eq!(t.list_titles("Inbox"), ["Bravo", "Alpha", "Charlie"]);
    t.keys("ctrl-k");
    assert_eq!(t.list_titles("Inbox"), ["Alpha", "Bravo", "Charlie"]);

    t.keys("t");
    let today = today(&t);
    assert_eq!(day_of(&t, "Alpha"), Some(today.clone()));
    // The date picker: a shortcut by number…
    t.focus_by("j", "Bravo");
    t.keys("s");
    let Some(DialogVm::Date { quick, .. }) = t.vm().dialog.clone() else {
        panic!("{:?}", t.vm().dialog);
    };
    assert!(t.screen(120, 30).contains(&quick[1].label));
    t.keys("2");
    assert_eq!(day_of(&t, "Bravo"), Some(quick[1].date.clone()));
    // …or a date typed in (Tab, YYYY-MM-DD, Enter). One the core can't
    // read keeps the picker open with its message, and the typed text.
    t.focus_by("j", "Charlie");
    t.keys("s tab");
    t.type_text("2026-13-01");
    t.keys("enter");
    let Some(DialogVm::Date {
        error: Some(error), ..
    }) = t.vm().dialog.clone()
    else {
        panic!("{:?}", t.vm().dialog);
    };
    assert!(t.screen(120, 30).contains(&error), "{error}");
    assert_eq!(t.app.input.as_ref().unwrap().text(), "2026-13-01");
    t.keys("ctrl-u");
    let target = t.vm().plan.days[13].date.clone();
    t.type_text(&target);
    assert!(t.screen(120, 30).contains(&target));
    t.keys("enter");
    assert!(t.vm().dialog.is_none());
    assert_eq!(day_of(&t, "Charlie"), Some(target));

    // Across days in the plan: focus Alpha in today's column, move right.
    let at = t.vm().plan.days.iter().position(|d| d.is_today).unwrap();
    t.keys("esc esc esc j");
    assert_eq!(t.focused().as_deref(), Some("Alpha"), "today's first row");
    // Right is the same weekday a week later, down past the end the next
    // day.
    t.keys("ctrl-l");
    let next_week = t.vm().plan.days[at + 7].date.clone();
    assert_eq!(day_of(&t, "Alpha"), Some(next_week));
    t.keys("ctrl-h");
    assert_eq!(day_of(&t, "Alpha"), Some(today.clone()));
    t.keys("ctrl-j");
    let tomorrow = t.vm().plan.days[at + 1].date.clone();
    assert_eq!(day_of(&t, "Alpha"), Some(tomorrow));
    t.keys("ctrl-k");
    assert_eq!(day_of(&t, "Alpha"), Some(today));
    // `r` takes it off its day; `S` stashes.
    t.keys("r");
    assert_eq!(day_of(&t, "Alpha"), None);
    assert!(t.row("Alpha").is_some(), "still in the Inbox");
    t.enter_sources();
    t.focus("Alpha");
    t.keys("shift-s");
    assert!(t.row("Alpha").unwrap().stashed || t.vm().toast.is_some());
    t.keys("\\");
    let stash = t.vm().sources.stash.as_ref().expect("the stash column");
    assert_eq!(stash.rows[0].title, "Alpha");
    t.keys("\\");

    // `m`: the project picker, filtered by typing.
    t.focus_by("j", "Bravo");
    t.keys("m");
    assert!(matches!(
        &t.vm().dialog,
        Some(DialogVm::Choose {
            filter: Some(_),
            ..
        })
    ));
    t.type_text("err");
    let Some(DialogVm::Choose { choices, .. }) = &t.vm().dialog else {
        panic!()
    };
    assert_eq!(
        choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["Errands"]
    );
    t.keys("enter");
    assert!(!t.list_titles("Inbox").contains(&"Bravo".to_owned()));
}

/// Multi-select (`J`/`K`, `Ctrl-Space`) with bulk actions; copy (`y`),
/// cut (`Ctrl-x`) and paste (`p`); undo (`u`) and redo (`Ctrl-r`).
#[test]
fn selection_clipboard_and_undo() {
    let mut t = Tui::open(&["One", "Two", "Three", "Four"], "");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus("One");
    t.keys("shift-j");
    assert_eq!(t.vm().selection.label, "2 selected");
    assert!(t.screen(160, 30).contains("2 selected"));
    // A bulk action: both done.
    t.keys("space");
    assert!(t.row("One").unwrap().done && t.row("Two").unwrap().done);
    t.keys("u");
    assert!(!t.row("One").unwrap().done && !t.row("Two").unwrap().done);
    t.keys("ctrl-r");
    assert!(t.row("One").unwrap().done && t.row("Two").unwrap().done);
    t.keys("u esc");
    assert_eq!(t.vm().selection.count, 0);

    // Toggle-select two apart, copy, paste after Four: duplicates.
    t.focus("One");
    t.keys("ctrl-space");
    t.focus("Three");
    t.keys("ctrl-space");
    assert_eq!(t.vm().selection.count, 2);
    t.keys("y");
    assert!(t.vm().selection.clipboard.is_some());
    t.keys("esc");
    t.focus("Four");
    t.keys("p");
    assert_eq!(
        t.list_titles("Inbox"),
        ["One", "Two", "Three", "Four", "One", "Three"]
    );
    t.keys("u");
    assert_eq!(t.list_titles("Inbox"), ["One", "Two", "Three", "Four"]);

    // Cut Two, paste after Four: it moves.
    t.keys("esc esc esc");
    t.enter_sources();
    t.focus("Two");
    t.keys("ctrl-x");
    assert!(t.row("Two").unwrap().cut);
    t.focus("Four");
    t.keys("p");
    assert_eq!(t.list_titles("Inbox"), ["One", "Three", "Four", "Two"]);
}

/// Templates: `T` converts a task (the rule editor: frequency, interval,
/// weekdays, end), `T` on the template edits its rule, and the action
/// menu converts it back.
#[test]
fn templates_convert_edit_and_convert_back() {
    let mut t = Tui::open(&["Water plants"], "");
    t.keys("g 2");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "Water plants");
    t.keys("shift-t");
    assert!(matches!(&t.vm().dialog, Some(DialogVm::Rule { .. })));
    // Weekly, every 2 weeks, on Monday and Thursday, 10 times.
    t.keys("right down + down 1 4 down right down");
    t.type_text("0");
    let screen = t.screen(120, 40);
    assert!(
        screen.contains("Weekly") && screen.contains("[Thu]"),
        "{screen}"
    );
    t.keys("enter");
    assert!(t.vm().dialog.is_none(), "{:?}", t.vm().dialog);
    let row = t.row("Water plants").expect("the template in the inbox");
    assert_eq!(row.kind, RowKind::Template);
    // Its occurrences show in the plan (14–27 Dec, today Wed 16): every
    // other week's Monday and Thursday from today is Thu 17 alone.
    let dates: Vec<&str> = t
        .vm()
        .plan
        .days
        .iter()
        .filter(|d| {
            d.upcoming
                .iter()
                .chain(&d.list.rows)
                .any(|r| r.title == "Water plants")
        })
        .map(|d| d.date.as_str())
        .collect();
    assert_eq!(dates, ["2026-12-17"]);

    // `T` on the template: its rule, as the core has it.
    t.focus_by("j", "Water plants");
    t.keys("shift-t");
    let Some(DialogVm::Rule { rule, .. }) = &t.vm().dialog else {
        panic!("{:?}", t.vm().dialog);
    };
    assert_eq!(rule.interval, 2);
    assert_eq!(rule.weekdays, [0, 3]);
    assert_eq!(rule.end, iwilldo_core::event::RuleEnd::Count { count: 10 });
    t.keys("esc");
    assert!(t.vm().dialog.is_none());

    // The action menu: Convert to task.
    t.keys("a");
    let Some(DialogVm::Choose { choices, .. }) = &t.vm().dialog else {
        panic!("{:?}", t.vm().dialog);
    };
    let at = choices
        .iter()
        .position(|c| c.label.contains("Convert to task"))
        .expect("the menu offers Convert to task");
    for _ in 0..at {
        t.keys("j");
    }
    t.keys("enter");
    assert_eq!(t.row("Water plants").unwrap().kind, RowKind::Task);
}

/// A bad rule keeps the editor open with the core's error.
#[test]
fn the_rule_editor_shows_the_cores_error() {
    let mut t = Tui::open(&["Pay rent"], "");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "Pay rent");
    t.keys("shift-t right right down down");
    // Monthly, on day 40.
    t.keys("4 0 enter");
    let Some(DialogVm::Rule { error, .. }) = &t.vm().dialog else {
        panic!("{:?}", t.vm().dialog);
    };
    let error = error.clone().expect("refused");
    assert!(t.screen(120, 40).contains(&error[..error.len().min(30)]));
    // The form kept what was typed.
    assert_eq!(t.app.rule.as_ref().unwrap().month_day.text(), "40");
}

/// Projects and folders: create (`o` on a tree row), rename (`i`), icon and
/// colour (the project form), nest and reorder (`Ctrl-l`, `Ctrl-j`),
/// delete with a confirmation (`d`).
#[test]
fn projects_and_folders() {
    let mut t = Tui::open(&[], "");
    t.add_project("Home");
    t.add_project("Work");
    t.enter_tree();
    t.focus("Home");
    t.keys("o");
    assert!(matches!(&t.vm().editing, Some(e) if e.kind == EditKind::NewProject));
    t.type_text("Garden");
    t.keys("enter");
    let titles = |t: &Tui| -> Vec<(u32, String)> {
        t.vm()
            .sources
            .entries
            .iter()
            .map(|e| (e.depth, e.title.clone()))
            .collect()
    };
    assert!(
        titles(&t).iter().any(|(_, n)| n == "Garden"),
        "{:?}",
        titles(&t)
    );
    // Rename.
    t.focus_by("k", "Garden");
    t.keys("i ctrl-u");
    t.type_text("Yard");
    t.keys("enter");
    assert!(titles(&t).iter().any(|(_, n)| n == "Yard"));
    // Nest under Home (its previous sibling) and back out.
    let depth = |t: &Tui, name: &str| {
        t.vm()
            .sources
            .entries
            .iter()
            .find(|e| e.title == name)
            .map(|e| e.depth)
    };
    t.focus_by("k", "Yard");
    let before = depth(&t, "Yard").unwrap();
    t.keys("ctrl-l");
    assert_eq!(depth(&t, "Yard"), Some(before + 1), "{:?}", titles(&t));
    t.keys("ctrl-h");
    assert_eq!(depth(&t, "Yard"), Some(before));
    // Reorder: Yard up a place.
    let order = |t: &Tui| -> Vec<String> { titles(t).into_iter().map(|(_, n)| n).collect() };
    let at = |t: &Tui, n: &str| order(t).iter().position(|x| x == n).unwrap();
    let was = at(&t, "Yard");
    t.keys("ctrl-k");
    assert_eq!(at(&t, "Yard"), was - 1, "{:?}", order(&t));

    // The project form from the action menu: icon and colour.
    t.keys("a");
    let Some(DialogVm::Choose { choices, .. }) = &t.vm().dialog else {
        panic!("{:?}", t.vm().dialog);
    };
    let edit = choices
        .iter()
        .position(|c| c.label.starts_with("Edit project"))
        .expect("Edit project…");
    for _ in 0..edit {
        t.keys("j");
    }
    t.keys("enter");
    assert!(
        matches!(&t.vm().dialog, Some(DialogVm::Project { .. })),
        "{:?}",
        t.vm().dialog
    );
    t.keys("down");
    t.type_text("🌻");
    t.keys("down right right");
    t.keys("enter");
    assert!(
        t.vm().dialog.is_none(),
        "{:?} {:?}",
        t.vm().dialog,
        t.vm().toast
    );
    let yard = t
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Yard")
        .unwrap();
    assert_eq!(yard.icon, "🌻");
    assert_eq!(yard.color.as_deref(), Some("orange"));

    // A folder from the action menu, then delete it with a confirmation.
    t.keys("a");
    let Some(DialogVm::Choose { choices, .. }) = &t.vm().dialog else {
        panic!()
    };
    let folder = choices
        .iter()
        .position(|c| c.label.contains("folder"))
        .expect("New folder…");
    for _ in 0..folder {
        t.keys("j");
    }
    t.keys("enter");
    assert!(matches!(&t.vm().editing, Some(e) if e.kind == EditKind::NewFolder));
    t.type_text("Areas");
    t.keys("enter");
    let entry = t
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Areas")
        .unwrap();
    assert!(entry.is_folder);
    t.focus_by("j", "Areas");
    t.keys("d");
    assert!(matches!(&t.vm().dialog, Some(DialogVm::Confirm { .. })));
    assert!(t.screen(120, 30).contains("Enter/y"));
    t.keys("n");
    assert!(t.vm().sources.entries.iter().any(|e| e.title == "Areas"));
    t.keys("d enter");
    assert!(!t.vm().sources.entries.iter().any(|e| e.title == "Areas"));
}

/// Search (`/`): every keystroke searches; Enter hands the keys to the
/// results; Enter on a hit goes to it.
#[test]
fn search_from_the_keys() {
    let mut t = Tui::open(&["Paint the fence", "Pay bills", "Call mum"], "");
    t.keys("/");
    assert!(matches!(&t.vm().overlay, Some(OverlayVm::Search { .. })));
    t.type_text("pa");
    let Some(OverlayVm::Search { results, .. }) = &t.vm().overlay else {
        panic!()
    };
    let mut hits: Vec<&str> = results.iter().map(|r| r.title.as_str()).collect();
    hits.sort_unstable();
    assert_eq!(hits, ["Paint the fence", "Pay bills"]);
    assert!(t.screen(120, 30).contains("/ pa"));
    t.keys("enter");
    assert!(t.app.input.is_none(), "the box is left");
    t.focus_by("j", "Pay bills");
    t.keys("enter");
    assert!(t.vm().overlay.is_none());
    assert_eq!(t.focused().as_deref(), Some("Pay bills"));
}

/// Trash: trash (`Ctrl-Backspace` or `d` on a section row), list (`g t`),
/// restore (`U`), purge (`d` + confirm).
#[test]
fn trash_list_restore_and_purge() {
    let mut t = Tui::open(&["Keep", "Toss"], "");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "Toss");
    t.keys("ctrl-backspace");
    assert!(t.row("Toss").is_none());
    t.focus_by("k", "Keep");
    t.keys("d");
    assert!(t.row("Keep").is_none());
    t.keys("g t");
    let Some(OverlayVm::Trash { rows, .. }) = &t.vm().overlay else {
        panic!("{:?}", t.vm().overlay);
    };
    assert_eq!(rows.len(), 2);
    let screen = t.screen(120, 30);
    assert!(
        screen.contains("Trash") && screen.contains("Toss"),
        "{screen}"
    );
    // Restore the focused one.
    t.keys("j");
    let first = t.focused_trash();
    t.keys("shift-u");
    let Some(OverlayVm::Trash { rows, .. }) = &t.vm().overlay else {
        panic!()
    };
    assert_eq!(rows.len(), 1);
    t.keys("j d");
    assert!(matches!(
        &t.vm().dialog,
        Some(DialogVm::Confirm {
            destructive: true,
            ..
        })
    ));
    t.keys("enter");
    let Some(OverlayVm::Trash { rows, .. }) = &t.vm().overlay else {
        panic!()
    };
    assert!(rows.is_empty());
    t.keys("esc");
    assert!(t.vm().overlay.is_none());
    assert!(t.row(&first).is_some(), "{first} is back");
}

trait TrashFocus {
    fn focused_trash(&self) -> String;
}

impl TrashFocus for Tui {
    fn focused_trash(&self) -> String {
        match &self.vm().overlay {
            Some(OverlayVm::Trash { rows, .. }) => rows
                .iter()
                .find(|r| r.focused)
                .map(|r| r.title.clone())
                .expect("a focused trash row"),
            other => panic!("{other:?}"),
        }
    }
}

/// Quick capture (`Ctrl-a`): the line with the core's live preview.
#[test]
fn quick_capture_with_its_live_preview() {
    let mut t = Tui::open(&[], "");
    t.add_project("Errands");
    t.keys("g w ctrl-a");
    assert!(matches!(&t.vm().editing, Some(e) if e.kind == EditKind::Capture));
    t.type_text("Buy milk @tomorrow #err !r");
    let Some(DialogVm::Capture { preview, .. }) = &t.vm().dialog else {
        panic!("{:?}", t.vm().dialog);
    };
    let preview = preview.join("\n");
    assert!(
        preview.contains("Buy milk") && preview.contains("Errands"),
        "{preview}"
    );
    let screen = t.screen(120, 30);
    assert!(
        screen.contains("Quick add") && screen.contains("Buy milk @tomorrow"),
        "{screen}"
    );
    // Named; then its place: the section typed is the target.
    t.keys("enter");
    assert!(t.vm().editing.is_none() && t.vm().dialog.is_none());
    let placing = t.vm().placing.clone().expect("placing");
    assert_eq!(placing.title, "Buy milk");
    assert!(placing.destination.contains("Errands"), "{placing:?}");
    let screen = t.screen(120, 30);
    assert!(
        screen.contains("+ Buy milk") && screen.contains(&placing.destination),
        "{screen}"
    );
    t.keys("enter");
    assert!(t.vm().placing.is_none());
    let row = t.row("Buy milk");
    assert!(row.is_some_and(|r| r.nature == NatureVm::Red));
}

/// `iwilldo add` without a text: one line with its preview, and Enter saves
/// the task as typed (the sheet the core also offers is for phones).
#[test]
fn the_quick_add_popup_is_one_line() {
    let mut t = Tui::open(&[], "");
    let replica = t.dir.path().join("replica.db");
    let mut options = support::options(&replica);
    options.capture_only = true;
    t.rt = InlineRuntime::open(&options, |_| {});
    t.rt.start_core();
    t.app = App::new(Config::default(), Vec::new());
    t.refresh();
    t.type_text("Buy milk @tomorrow !r");
    let screen = t.screen(80, 20);
    for part in [
        "› Buy milk @tomorrow !r",
        "On: Tomorrow",
        "Must do",
        "Enter add",
    ] {
        assert!(screen.contains(part), "{part}: {screen}");
    }
    t.keys("enter");
    // What a full TUI on the same replica then shows.
    t.rt = InlineRuntime::open(&support::options(&replica), |_| {});
    t.rt.start_core();
    t.app = App::new(Config::default(), Vec::new());
    t.refresh();
    t.keys("g w");
    let row = t.row("Buy milk");
    assert!(row.is_some_and(|r| r.nature == NatureVm::Red));
}

/// Panes: zen (`z`), sources (`P`), detail (`v`); help (`?`) lists the
/// keymap's keys.
#[test]
fn panes_zen_and_help() {
    let mut t = Tui::open(&["Task @today"], "");
    assert!(t.vm().layout.sources_visible);
    t.keys("z");
    assert!(t.vm().layout.zen && !t.vm().layout.sources_visible);
    assert!(!t.screen(160, 30).contains("Personal"));
    t.keys("z");
    assert!(!t.vm().layout.zen && t.vm().layout.sources_visible);
    t.keys("shift-p");
    assert!(!t.vm().layout.sources_visible);
    t.keys("shift-p");
    t.keys("?");
    assert!(matches!(&t.vm().overlay, Some(OverlayVm::Help { .. })));
    let screen = t.screen(160, 50);
    assert!(
        screen.contains("Ctrl-j / Ctrl-Down") && screen.contains("Move down"),
        "{screen}"
    );
    t.keys("esc");
    assert!(t.vm().overlay.is_none());
}

/// `[layout]` opens the panes and picks the plan mode at start, as the
/// commands a user would type.
#[test]
fn the_config_sets_the_start_layout() {
    let t = Tui::open(
        &["Task @today"],
        "[layout]\nsources = false\nplan = \"month\"\nsplit = \"stacked\"\n",
    );
    assert!(!t.vm().layout.sources_visible);
    assert_eq!(t.vm().plan.mode, PlanMode::Month);
    assert_eq!(t.vm().layout.split, SplitDirection::Stacked);
}

/// The status line's keys for a space without a project do what it says.
#[test]
fn the_first_project_comes_from_the_status_lines_keys() {
    let mut t = Tui::open(&[], "");
    let last = |t: &Tui| t.screen(160, 30).lines().last().unwrap().to_owned();
    assert!(last(&t).contains("o in the tree: new project"));
    t.enter_tree();
    assert!(last(&t).starts_with("o new project · a actions"));
    t.keys("a");
    assert!(t.vm().dialog.is_some());
    t.keys("esc o");
    t.type_text("Garden");
    t.keys("enter");
    assert!(t.vm().sources.entries.iter().any(|e| e.title == "Garden"));
}

/// Settings (`g s`), signed out: sign in starts the browser flow; the
/// highlighted line moves with j/k; Esc closes.
#[test]
fn settings_signed_out_offers_sign_in() {
    let mut t = Tui::open(&["Task"], "");
    t.keys("g s");
    let Some(OverlayVm::Settings(s)) = &t.vm().overlay else {
        panic!("{:?}", t.vm().overlay);
    };
    assert!(matches!(
        s.account,
        iwilldo_core::view_model::AccountVm::SignedOut
    ));
    let screen = t.screen(120, 40);
    assert!(
        screen.contains("Sign in") && screen.contains("Server:"),
        "{screen}"
    );
    // The first line that does something is Sign in.
    t.keys("enter");
    let Some(OverlayVm::Settings(s)) = &t.vm().overlay else {
        panic!()
    };
    assert!(matches!(
        s.account,
        iwilldo_core::view_model::AccountVm::SigningIn
    ));
    t.rt.answer_sign_in(iwilldo_core::effects::AuthResult::Cancelled);
    t.refresh();
    // Theme: the next line, Enter cycles it.
    t.settings_cursor("Theme");
    t.keys("enter");
    let Some(OverlayVm::Settings(s)) = &t.vm().overlay else {
        panic!()
    };
    assert_eq!(s.theme, iwilldo_core::event::ThemeChoice::Light);
    t.keys("esc");
    assert!(t.vm().overlay.is_none());
}

/// An upcoming occurrence's detail offers one action, and its key reaches
/// the template.
#[test]
fn an_upcoming_occurrence_goes_to_its_template() {
    let mut t = Tui::open(&["Water plants"], "");
    t.keys("g 2");
    t.select(Source::Inbox);
    t.enter_sources();
    t.focus_by("j", "Water plants");
    t.keys("shift-t enter v l");
    let kind = |t: &Tui| t.vm().detail.as_ref().map(|d| d.kind);
    for _ in 0..20 {
        if kind(&t) == Some(RowKind::Upcoming) {
            break;
        }
        t.keys("j");
    }
    let screen = t.screen(160, 45);
    assert_eq!(kind(&t), Some(RowKind::Upcoming), "{screen}");
    assert!(screen.contains("Enter Go to template"), "{screen}");
    t.keys("enter");
    assert_eq!(kind(&t), Some(RowKind::Template), "{}", t.screen(160, 45));
}
