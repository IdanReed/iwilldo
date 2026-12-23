use iwilldo_config::Config;
use iwilldo_core::{
    ViewModel,
    event::{PaletteName, PlanMode, ThemeChoice},
    palette,
    view_model::{ChoiceVm, DialogVm, OverlayVm, Phase},
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::{Buffer, Cell},
    style::{Color, Modifier},
};

use super::*;
use crate::{render::Scheme, sample};

fn render(app: &App, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| draw(f, app)).unwrap();
    terminal
}

fn app_with(vm: ViewModel) -> App {
    let mut app = App::new(Config::default(), Vec::new());
    app.set_view(vm);
    app
}

fn screen(terminal: &Terminal<TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The sample in every plan mode and both splits, with and without the
/// stash, at three terminal sizes.
#[test]
fn the_layout_at_three_sizes() {
    use iwilldo_core::event::SplitDirection;
    let mut cases = Vec::new();
    for (direction, d) in [
        (SplitDirection::SideBySide, "side"),
        (SplitDirection::Stacked, "stacked"),
    ] {
        for (mode, m) in [
            (PlanMode::Today, "today"),
            (PlanMode::Week, "week"),
            (PlanMode::TwoWeeks, "two_weeks"),
            (PlanMode::Month, "month"),
        ] {
            let mut vm = sample::ready();
            sample::set_mode(&mut vm, mode);
            sample::set_split(&mut vm, direction);
            // The stash opens beside the project in half of them.
            if matches!(mode, PlanMode::Today | PlanMode::TwoWeeks) {
                sample::open_stash(&mut vm);
            }
            for (w, h) in [(80, 24), (120, 40), (200, 50)] {
                cases.push((
                    format!("layout__{d}_{m}_{w}x{h}"),
                    app_with(vm.clone()),
                    w,
                    h,
                ));
            }
        }
    }
    snapshot_all(cases);
}

#[test]
fn sources_and_week_with_focus() {
    let app = app_with(sample::ready());
    let terminal = render(&app, 160, 24);
    insta::assert_snapshot!(terminal.backend());
    // The focused row is reversed, in the plan where it is focused.
    let buffer = terminal.backend().buffer();
    let (x, y) = (0..24)
        .flat_map(|y| (0..160).map(move |x| (x, y)))
        .find(|&(x, y)| {
            x > 50
                && (x..(x + 4).min(160))
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    == "Call"
        })
        .expect("the plan shows the focused task");
    assert!(buffer[(x, y)].modifier.contains(Modifier::REVERSED));
}

#[test]
fn today_mode_and_zen() {
    let mut vm = sample::ready();
    vm.plan.mode = PlanMode::Today;
    vm.plan.title = "Today, Wed 16 Dec".into();
    let today = vm.plan.days[2].clone();
    vm.plan.days = vec![today];
    vm.layout.zen = true;
    vm.layout.sources_visible = false;
    insta::assert_snapshot!(render(&app_with(vm), 80, 10).backend());
}

#[test]
fn a_list_dialog_over_the_panes() {
    let mut vm = sample::ready();
    let choice = |label: &str, detail: &str, enabled: bool| ChoiceVm {
        label: label.into(),
        detail: detail.into(),
        icon: String::new(),
        color: None,
        enabled,
        checked: false,
        id: String::new(),
        command: None,
        hint: String::new(),
    };
    vm.dialog = Some(DialogVm::Choose {
        title: "Actions".into(),
        filter: None,
        choices: vec![
            choice("Toggle done", "Space", true),
            choice("Schedule date", "s", true),
            choice("Restore", "U", false),
        ],
        highlighted: 1,
    });
    insta::assert_snapshot!(render(&app_with(vm), 100, 14).backend());
}

#[test]
fn loading_welcome_and_problems() {
    let app = App::new(
        Config::default(),
        vec!["config.toml: keymap: bad key \"hyper-q\"".into()],
    );
    insta::assert_snapshot!("loading", render(&app, 60, 6).backend());
    let mut vm = sample::ready();
    vm.phase = Phase::Welcome;
    vm.welcome = fixture("app__welcome").welcome;
    insta::assert_snapshot!("welcome", render(&app_with(vm), 60, 8).backend());
}

#[test]
fn the_help_overlay_shows_this_keymaps_keys() {
    let loaded = iwilldo_config::parse("[keymap]\nz = \"toggle_done\"\nspace = \"none\"\n");
    let mut app = App::new(loaded.config, Vec::new());
    let mut vm = sample::ready();
    vm.overlay = Some(OverlayVm::Help {
        groups: vec![iwilldo_core::view_model::HelpGroupVm {
            title: "Task".into(),
            commands: vec![iwilldo_core::view_model::ActionVm {
                command: iwilldo_core::CommandId::ToggleDone,
                label: "Toggle done".into(),
                hint: "Space".into(),
                enabled: true,
            }],
        }],
    });
    app.set_view(vm);
    let text = screen(&render(&app, 100, 8));
    assert!(
        text.contains("z Toggle done  Mark the task done, or not done."),
        "{text}"
    );
    assert!(!text.contains("Space"), "{text}");
}

#[test]
fn the_editor_line_shows_the_typed_text_and_the_error() {
    let mut vm = sample::ready();
    vm.editing = Some(iwilldo_core::view_model::EditingVm {
        kind: iwilldo_core::view_model::EditKind::Title,
        row: vm.selection.focus.clone().unwrap(),
        text: String::new(),
        multiline: false,
        placeholder: "Title…".into(),
        error: Some("Title can't be empty".into()),
        above: false,
    });
    let mut app = app_with(vm);
    app.input.as_mut().unwrap().editor.set("Call the plumber");
    let text = screen(&render(&app, 100, 10));
    let last = text.lines().last().unwrap();
    assert!(
        last.starts_with("Title: Call the plumber  Title can't be empty"),
        "{last}"
    );
}

/// The fixture contract (PLAN §6): every view model the core exports
/// renders, and a ready screen shows every plan day and source entry.
#[test]
fn every_core_fixture_renders() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/viewmodels");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let vm: ViewModel = serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let app = app_with(vm.clone());
        let text = screen(&render(&app, 200, 60));
        if vm.phase == Phase::Ready && vm.overlay.is_none() && vm.dialog.is_none() {
            for day in &vm.plan.days {
                assert!(
                    text.contains(&day.label),
                    "{}: {}",
                    path.display(),
                    day.label
                );
            }
            if vm.layout.sources_visible {
                for e in &vm.sources.entries {
                    assert!(text.contains(&e.title), "{}: {}", path.display(), e.title);
                }
            }
        }
        count += 1;
    }
    assert!(count >= 50, "only {count} fixtures in {}", dir.display());
}

/// Every fixture in `fixtures/viewmodels/`, by name.
fn fixtures() -> Vec<(String, ViewModel)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/viewmodels");
    let mut out: Vec<(String, ViewModel)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|path| {
            let vm = serde_json::from_str(&std::fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, vm)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn fixture(name: &str) -> ViewModel {
    fixtures()
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
        .1
}

/// Snapshots `cases` (name, app, size), reporting every mismatch at once.
fn snapshot_all(cases: Vec<(String, App, u16, u16)>) {
    let mut failed = Vec::new();
    for (name, app, width, height) in cases {
        let terminal = render(&app, width, height);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            insta::assert_snapshot!(name.clone(), terminal.backend());
        }));
        if result.is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "snapshots differ: {failed:?}");
}

/// The fixture contract (PLAN §6 T1): a buffer snapshot of every view model
/// the core exports, at the standard size (160 × 45).
#[test]
fn every_fixture_at_the_standard_size() {
    let cases = fixtures()
        .into_iter()
        .map(|(name, vm)| (format!("std__{name}"), app_with(vm), 160, 45))
        .collect::<Vec<_>>();
    assert!(cases.len() >= 56, "{} fixtures", cases.len());
    snapshot_all(cases);
}

/// A narrow terminal (80 columns) shows one pane at a time: the focused
/// one, with the detail below when there's room; 60 columns lists the two
/// weeks as days.
#[test]
fn narrow_terminals_show_one_pane() {
    let mut cases = Vec::new();
    for name in [
        "app__loaded",
        "app__project",
        "app__detail_task",
        "app__plan_today",
        "app__selection",
        "dialog__rule",
        "dialog__project_form",
        "overlay__settings",
        "overlay__help",
        "overlay__search",
    ] {
        cases.push((format!("narrow__{name}"), app_with(fixture(name)), 80, 30));
    }
    cases.push((
        "narrow60__app__loaded".to_owned(),
        app_with(fixture("app__loaded")),
        60,
        30,
    ));
    snapshot_all(cases);

    // Which pane shows follows the focus.
    let mut vm = fixture("app__project");
    let in_sources = vm
        .sources
        .lists
        .iter()
        .flat_map(|l| &l.rows)
        .any(|r| r.focused);
    let app = app_with(vm.clone());
    let text = screen(&render(&app, 80, 30));
    if in_sources {
        assert_eq!(focused_pane(&app), Pane::Sources);
        assert!(!text.contains(&vm.plan.title), "{text}");
    }
    for list in &mut vm.sources.lists {
        for row in list.rows.iter_mut().chain(list.done.iter_mut()) {
            row.focused = false;
        }
    }
    for e in &mut vm.sources.entries {
        e.focused = false;
    }
    let app = app_with(vm.clone());
    assert_eq!(focused_pane(&app), Pane::Plan);
    assert!(screen(&render(&app, 80, 30)).contains(&vm.plan.title));
}

/// The plan pane's text, as the text of each of its columns (split at the
/// rules between them), whitespace collapsed, so a title wrapped over lines
/// reads as one.
#[test]
fn the_tree_keeps_project_names_readable_until_it_is_sized() {
    let tree = |fixture_name: &str, window: u16, share: Option<u16>, stored: Option<u32>| {
        let mut config = Config::default();
        config.layout.sources_width = share.unwrap_or(config.layout.sources_width);
        let mut app = App::new(config, Vec::new());
        let mut vm = fixture(fixture_name);
        vm.layout.sizes.tree = stored;
        app.set_view(vm);
        let panes = super::geometry::panes(&app, Rect::new(0, 0, window, 40));
        panes.tree.map_or(0, |t| t.width)
    };
    assert_eq!(tree("app__plan_week", 120, None, None), 24);
    // The default share, once it is wider.
    assert_eq!(tree("app__plan_week", 200, None, None), 32);
    // The user's sizes win.
    assert_eq!(tree("app__plan_week", 120, Some(15), None), 18);
    assert_eq!(tree("app__plan_week", 120, None, Some(150)), 18);
    // The lists and the stash get their room first.
    assert_eq!(tree("app__stash_column", 120, None, None), 16);
}

fn plan_columns(app: &App, width: u16, height: u16) -> Vec<String> {
    let terminal = render(app, width, height);
    let buffer = terminal.backend().buffer();
    let [panes_area, ..] = super::screen_areas(buffer.area, 0);
    let area = super::geometry::panes(app, panes_area)
        .plan
        .expect("the plan is on the screen");
    let mut columns: Vec<Vec<String>> = Vec::new();
    for y in area.y..area.bottom() {
        let row: String = (area.x..area.right())
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        for (i, part) in row.split('│').enumerate() {
            if columns.len() <= i {
                columns.push(Vec::new());
            }
            columns[i].push(part.to_owned());
        }
    }
    columns
        .into_iter()
        .map(|c| c.join(" ").split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

/// The titles the plan shows (todo, upcoming and unfolded done rows).
fn plan_titles(vm: &ViewModel) -> Vec<String> {
    vm.plan
        .days
        .iter()
        .flat_map(|d| {
            let done = if d.list.done_folded {
                &[][..]
            } else {
                &d.list.done[..]
            };
            d.list.rows.iter().chain(&d.upcoming).chain(done)
        })
        .filter(|r| r.kind != iwilldo_core::view_model::RowKind::Placeholder)
        .map(|r| r.title.clone())
        .collect()
}

/// T5 review D1: the plan's titles are whole beside either side pane, both
/// or neither at 160 × 45 (wrapped in their day columns), and on an 80 × 30
/// terminal (where the plan lists the days).
#[test]
fn plan_titles_stay_whole_beside_the_side_panes() {
    let base = fixture("app__detail_task");
    assert!(base.detail.is_some());
    for (sources, detail) in [(true, false), (false, true), (true, true), (false, false)] {
        let mut vm = base.clone();
        vm.layout.sources_visible = sources;
        vm.layout.detail_visible = detail;
        let columns = plan_columns(&app_with(vm.clone()), 160, 45);
        let all = columns.join("\n");
        let case = format!("sources {sources}, detail {detail}");
        assert!(!all.contains('…'), "{case}: a cut title\n{all}");
        for title in plan_titles(&vm) {
            assert!(
                columns.iter().any(|c| c.contains(&title)),
                "{case}: {title}\n{all}"
            );
        }
        // A column per week.
        assert_eq!(columns.len(), 2, "{case}\n{all}");
    }
    // 80 × 30: one pane at a time; a week is one column of days, whole.
    let vm = fixture("app__plan_week");
    let columns = plan_columns(&app_with(vm.clone()), 80, 30);
    assert_eq!(columns.len(), 1, "{columns:?}");
    assert!(!columns[0].contains('…'), "{}", columns[0]);
    let focused = vm
        .plan
        .days
        .iter()
        .flat_map(|d| d.list.rows.iter())
        .find(|r| r.focused)
        .expect("app__plan_week focuses a plan row");
    assert!(columns[0].contains(&focused.title), "{}", columns[0]);
}

/// A week across on an 80-column terminal: as many days as read, whole
/// titles, and the rest a sideways scroll away.
#[test]
fn a_week_across_in_80_columns_scrolls_sideways() {
    use iwilldo_core::event::SplitDirection;
    let mut vm = sample::ready();
    sample::set_mode(&mut vm, PlanMode::Week);
    sample::set_split(&mut vm, SplitDirection::Stacked);
    let mut app = app_with(vm.clone());
    let first = screen(&render(&app, 80, 24));
    assert!(!first.contains('…'), "a cut title\n{first}");
    assert!(first.contains("Mon 21") && first.contains(" 2›"), "{first}");
    assert!(!first.contains("Sun 27"), "{first}");
    // The focus on Sunday brings it in, and Monday goes.
    for day in &mut vm.plan.days {
        for row in &mut day.list.rows {
            row.focused = day.label.starts_with("Sun");
        }
    }
    assert!(vm.plan.days[6].list.rows[0].focused);
    app.set_view(vm);
    let last = screen(&render(&app, 80, 24));
    assert!(
        last.contains("‹2 Wed 23") && last.contains("Sun 27"),
        "{last}"
    );
    assert!(!last.contains("Mon 21"), "{last}");
}

/// A title wraps in a day column under its first letter, up to three lines
/// (the last one cut), with the chips that fit after it.
#[test]
fn day_columns_wrap_titles() {
    use iwilldo_core::event::ListRef;
    let p = theme::Palette::of(&Config::default());
    let text = |lines: &[Line]| -> Vec<String> {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    };
    let mut row = sample::task_row(ListRef::Stash, "t", "Call the plumber");
    row.checklist = Some("1/3".into());
    let lines = rows::row_lines(&p, &row, 12, rows::Fit::Compact, false);
    assert_eq!(text(&lines), [" ○ Call the ", "   plumber  "]);
    let lines = rows::row_lines(&p, &row, 14, rows::Fit::Compact, false);
    assert_eq!(text(&lines), [" ○ Call the   ", "   plumber 1/3"]);
    row.title = "Write the long quarterly report for the board".into();
    let lines = rows::row_lines(&p, &row, 12, rows::Fit::Compact, false);
    assert_eq!(
        text(&lines),
        [" ○ Write the", "   long     ", "   quarterl…"]
    );
    // Wide lists keep one line.
    let lines = rows::row_lines(&p, &row, 20, rows::Fit::Wide, false);
    assert_eq!(lines.len(), 1);
}

/// The first line (index) of `text` that contains `needle` at or after
/// column `x`.
fn line_of(text: &str, needle: &str, x: usize) -> usize {
    text.lines()
        .position(|l| l.chars().skip(x).collect::<String>().contains(needle))
        .unwrap_or_else(|| panic!("no {needle:?} past column {x}\n{text}"))
}

/// T5 review D2: a new row's editor draws a ghost line ("✎ New task") on
/// the side the new row goes, next to the focused copy of its row only; ✎
/// on a row itself means it is being renamed.
#[test]
fn the_editor_shows_where_its_text_goes() {
    // `o` on "Call the plumber" (focused in the plan, also in the Inbox):
    // the ghost line under the plan's copy only.
    let vm = fixture("app__editing_new_task");
    let text = screen(&render(&app_with(vm.clone()), 160, 45));
    assert_eq!(text.matches('✎').count(), 1, "{text}");
    let plan_x = 110;
    let ghost = line_of(&text, "✎ New task", plan_x);
    assert_eq!(ghost, line_of(&text, "plumber", plan_x) + 1, "{text}");
    assert!(text.lines().nth(ghost).unwrap().contains(" ✎ New task"));
    // `O`: above it.
    let mut above = vm.clone();
    above.editing.as_mut().unwrap().above = true;
    let text = screen(&render(&app_with(above), 160, 45));
    assert_eq!(
        line_of(&text, "✎ New task", plan_x) + 1,
        line_of(&text, "Call the plumber", plan_x),
        "{text}"
    );
    // Renaming marks the row itself, once.
    let text = screen(&render(&app_with(fixture("app__editing_title")), 160, 45));
    assert_eq!(text.matches('✎').count(), 1, "{text}");
    assert!(text.contains("○ ✎ Call the"), "{text}");
    // `c`: a new checklist item after the last one (not a rename of it).
    let text = screen(&render(
        &app_with(fixture("app__editing_checklist")),
        160,
        45,
    ));
    let detail_x = 112;
    let ghost = line_of(&text, "✎ Checklist item", detail_x);
    assert_eq!(ghost, line_of(&text, "Living room", detail_x) + 1, "{text}");
    assert_eq!(text.matches('✎').count(), 1, "{text}");
    // On an empty list, the ghost takes the placeholder's place.
    let mut vm = fixture("app__editing_checklist");
    let detail = vm.detail.as_mut().unwrap();
    let placeholder = iwilldo_core::view_model::RowVm {
        row: iwilldo_core::event::RowRef {
            list: detail.checklist.list.clone(),
            item: iwilldo_core::event::ItemRef::Placeholder,
        },
        kind: iwilldo_core::view_model::RowKind::Placeholder,
        title: "No items".into(),
        ..detail.checklist.rows[0].clone()
    };
    detail.checklist.rows = vec![placeholder.clone()];
    vm.editing.as_mut().unwrap().row = placeholder.row;
    let text = screen(&render(&app_with(vm), 160, 45));
    let ghost = line_of(&text, "✎ Checklist item", detail_x);
    assert_eq!(ghost, line_of(&text, "Checklist", detail_x) + 1, "{text}");
    assert!(!text.contains("No items"), "{text}");
    // `o` on a folder in the tree: the new project's ghost after it and its
    // subtree, at its depth.
    let vm = fixture("app__editing_new_project");
    let text = screen(&render(&app_with(vm), 160, 45));
    let entry = line_of(&text, "▾ ● Side project", 0);
    let ghost = line_of(&text, "✎ Project name", 0);
    assert_eq!(line_of(&text, "Website", 0), entry + 1, "{text}");
    assert_eq!(ghost, entry + 2, "{text}");
    assert!(
        text.lines()
            .nth(ghost)
            .unwrap()
            .starts_with("  ✎ Project name")
    );
    // Renaming a tree entry marks it.
    let mut vm = fixture("app__editing_new_project");
    vm.editing.as_mut().unwrap().kind = iwilldo_core::view_model::EditKind::TreeTitle;
    let text = screen(&render(&app_with(vm), 160, 45));
    assert!(text.contains("▾ ● ✎ Side project"), "{text}");
    assert_eq!(text.matches('✎').count(), 1, "{text}");
}

/// Cells whose text starts with `needle`, as (x, y).
fn find(terminal: &Terminal<TestBackend>, needle: &str) -> Vec<(u16, u16)> {
    let buffer = terminal.backend().buffer();
    let (w, h) = (buffer.area.width, buffer.area.height);
    let chars: Vec<char> = needle.chars().collect();
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let matches = chars.iter().enumerate().all(|(i, c)| {
                let xi = x + i as u16;
                xi < w && buffer[(xi, y)].symbol() == c.to_string()
            });
            if matches {
                out.push((x, y));
            }
        }
    }
    out
}

/// Nature markers, done rows, overdue days, member colours, selection and
/// focus are styled, from the terminal palette by default and from
/// `[theme]` when set.
#[test]
fn styles_follow_the_view_model_and_the_theme() {
    use ratatui::style::Color;
    let vm = fixture("app__shared");
    let app = app_with(vm.clone());
    let t = render(&app, 160, 45);
    let buffer = t.backend().buffer();
    // "Fix the sink" is a must: its marker is red; overdue is red too.
    let (x, y) = find(&t, "Fix the sink")[0];
    assert_eq!(buffer[(x - 3, y)].symbol(), "▍");
    assert_eq!(buffer[(x - 3, y)].fg, Color::Red);
    let (ox, oy) = find(&t, "overdue 2d")[0];
    assert_eq!(buffer[(ox, oy)].fg, Color::Red);
    // Done rows are crossed out; Noa's chip is pink (bright magenta).
    let (dx, dy) = find(&t, "Expense report")[0];
    assert!(buffer[(dx, dy)].modifier.contains(Modifier::CROSSED_OUT));
    let call = find(&t, "Call the plumber")[0];
    let chip = (call.0..buffer.area.width)
        .find(|&x| buffer[(x, call.1)].symbol() == "N")
        .expect("Noa's chip on the row");
    assert_eq!(buffer[(chip, call.1)].fg, Color::LightMagenta);
    // The focused row (Prepare slides, in the plan) is reversed, and no
    // other task: not the plan's "Call the plumber" nor the Inbox's copy.
    let reversed = |needle: &str| -> Vec<bool> {
        find(&t, needle)
            .iter()
            .map(|&c| buffer[c].modifier.contains(Modifier::REVERSED))
            .collect()
    };
    assert_eq!(reversed("Prepare"), [true]);
    assert_eq!(reversed("Call the plumber"), [false, false]);
    let plan_copy = find(&t, "Prepare")[0];

    // A theme: focus as a background, must in hex, pink remapped.
    let loaded = iwilldo_config::parse(
        "[theme]\nfocus = \"blue\"\nmust = \"#d14d41\"\n[theme.colors]\npink = \"#ff00aa\"\n",
    );
    assert_eq!(loaded.issues, []);
    let mut app = App::new(loaded.config, Vec::new());
    app.set_view(vm);
    let t = render(&app, 160, 45);
    let buffer = t.backend().buffer();
    let (x, y) = find(&t, "Fix the sink")[0];
    assert_eq!(buffer[(x - 3, y)].fg, Color::Rgb(0xd1, 0x4d, 0x41));
    assert_eq!(buffer[plan_copy].bg, Color::Blue);
    assert!(!buffer[plan_copy].modifier.contains(Modifier::REVERSED));
    let call = find(&t, "Call the plumber")[0];
    let chip = (call.0..buffer.area.width)
        .find(|&x| buffer[(x, call.1)].symbol() == "N")
        .unwrap();
    assert_eq!(buffer[(chip, call.1)].fg, Color::Rgb(0xff, 0x00, 0xaa));

    // Selected rows are bold and underlined.
    let vm = fixture("app__selection");
    let selected: Vec<String> = vm
        .plan
        .days
        .iter()
        .flat_map(|d| d.list.rows.iter())
        .chain(vm.sources.lists.iter().flat_map(|l| l.rows.iter()))
        .filter(|r| r.selected && !r.focused)
        .map(|r| r.title.clone())
        .collect();
    assert!(!selected.is_empty());
    let t = render(&app_with(vm), 160, 45);
    let marked = find(&t, &selected[0])
        .iter()
        .filter(|&&c| {
            let m = t.backend().buffer()[c].modifier;
            m.contains(Modifier::BOLD | Modifier::UNDERLINED)
        })
        .count();
    assert_eq!(marked, 1, "the selected row, not the task's other copy");
}

/// A pane's cut-off rows are counted; the focused row stays in view with a
/// line of context, moving the pane as little as that takes.
#[test]
fn clipping_counts_what_is_cut_and_keeps_the_focus_in_view() {
    let drawn = |focus: Option<usize>| {
        let mut d = super::rows::Drawn::new();
        for i in 0..10 {
            d.push_lines(vec![Line::from(format!("row {i}"))], focus == Some(i));
        }
        d
    };
    let mut offset = 0;
    let mut clip = |focus, height| -> Vec<String> {
        super::panes::clip(drawn(focus), height, &mut offset, "more", Style::new())
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(clip(None, 10).len(), 10, "all fit");
    assert_eq!(clip(None, 4), ["row 0", "row 1", "row 2", " +7 more"]);
    // Down: the row after the focused one shows too.
    assert_eq!(clip(Some(4), 4), ["row 3", "row 4", "row 5", " ↑ 3 ↓ 4"]);
    // Up within the window: it stays where it is.
    assert_eq!(clip(Some(3), 4)[0], "row 3");
    assert_eq!(clip(Some(2), 4)[0], "row 2");
    assert_eq!(clip(Some(9), 4), ["row 7", "row 8", "row 9", " ↑ 7"]);
    // Back at the top.
    assert_eq!(clip(Some(0), 4)[3], " +7 more");
    // One line has no room to count: the focused row itself.
    assert_eq!(clip(Some(6), 1), ["row 6"]);
    assert_eq!(clip(Some(6), 0), [""; 0]);
}

/// The mouse outside a plain drag: a view that arrives meanwhile leaves the
/// divider under the pointer, a press without a move stores nothing, the
/// wheel moves the focus, and a dialog over the panes keeps the divider
/// where it is.
#[test]
fn the_mouse_grabs_only_the_divider() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use iwilldo_core::{CommandId, Event, event::NavEvent};

    use crate::app::Action;
    use std::time::Instant;
    let area = Rect::new(0, 0, 120, 40);
    let now = Instant::now();
    let mouse = |app: &mut App, kind, x| -> Vec<Event> {
        let event = MouseEvent {
            kind,
            column: x,
            row: 10,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.on_mouse(event, area, now)
            .into_iter()
            .map(|action| match action {
                Action::Send(event) => event,
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let down = MouseEventKind::Down(MouseButton::Left);
    let drag = MouseEventKind::Drag(MouseButton::Left);
    let up = MouseEventKind::Up(MouseButton::Left);
    let vm = fixture("app__plan_week");
    let mut app = app_with(vm.clone());
    let at = |app: &App| {
        super::live_panes(app, area)
            .and_then(|p| p.split)
            .expect("a divider")
            .divider
            .x
    };
    let start = at(&app);

    // Off the divider: nothing to drag.
    mouse(&mut app, down, start - 10);
    mouse(&mut app, drag, start - 20);
    assert!(mouse(&mut app, up, start - 20).is_empty());
    assert_eq!(at(&app), start);
    // Pressed and let go.
    mouse(&mut app, down, start);
    assert!(mouse(&mut app, up, start).is_empty());

    let mut app = app_with(vm.clone());
    mouse(&mut app, down, start);
    assert!(mouse(&mut app, drag, start - 12).is_empty());
    app.set_view(vm.clone());
    assert_eq!(at(&app), start - 12);
    assert!(matches!(
        mouse(&mut app, up, start - 12)[..],
        [Event::Nav(NavEvent::SetPlanShare { .. })]
    ));

    assert!(matches!(
        mouse(&mut app, MouseEventKind::ScrollDown, 5)[..],
        [Event::Command {
            command: CommandId::FocusDown
        }]
    ));
    assert!(matches!(
        mouse(&mut app, MouseEventKind::ScrollUp, 5)[..],
        [Event::Command {
            command: CommandId::FocusUp
        }]
    ));

    let mut over = vm;
    over.dialog = fixture("dialog__confirm_delete").dialog;
    let mut app = app_with(over);
    mouse(&mut app, down, start);
    mouse(&mut app, drag, start - 12);
    assert!(mouse(&mut app, up, start - 12).is_empty());
}

/// Menus, the status line, the toast and the detail's hints show the keys
/// of this keymap, not the core's defaults.
#[test]
fn key_hints_follow_a_remapped_keymap() {
    let loaded = iwilldo_config::parse(
        "[keymap]\ns = \"none\"\n\"ctrl-d\" = \"pick_date\"\nu = \"none\"\nU = \"none\"\nz = \"undo\"\n\"?\" = \"none\"\nF1 = \"help\"\n",
    );
    assert_eq!(loaded.issues, []);
    let mut app = App::new(loaded.config.clone(), Vec::new());
    app.set_view(fixture("dialog__actions"));
    let text = screen(&render(&app, 160, 45));
    let line = text
        .lines()
        .find(|l| l.contains("Schedule"))
        .expect("the action menu offers scheduling");
    assert!(line.contains("Ctrl-d"), "{line}");
    let default = screen(&render(&app_with(fixture("dialog__actions")), 160, 45));
    let line = default.lines().find(|l| l.contains("Schedule")).unwrap();
    assert!(!line.contains("Ctrl-d") && line.contains(" s│"), "{line}");
    // An entry without a command of its own follows its key's command.
    let menu = |config: &str| {
        let mut app = App::new(iwilldo_config::parse(config).config, Vec::new());
        app.set_view(fixture("dialog__actions_project"));
        let text = screen(&render(&app, 160, 45));
        let line = text.lines().find(|l| l.contains("New project below"));
        line.expect("the entry").to_owned()
    };
    assert!(menu("").contains(" o│"), "{}", menu(""));
    let moved = menu("[keymap]\no = \"none\"\nF5 = \"new_below\"\n");
    assert!(moved.contains(" F5│"), "{moved}");
    // The project picker's paths are not hints.
    let mut app2 = App::new(loaded.config.clone(), Vec::new());
    app2.set_view(fixture("dialog__projects"));
    let vm = fixture("dialog__projects");
    let Some(DialogVm::Choose { choices, .. }) = &vm.dialog else {
        panic!()
    };
    assert_eq!(
        crate::ui::dialogs::choice_details(&app2, choices),
        choices.iter().map(|c| c.detail.clone()).collect::<Vec<_>>()
    );
    // The toast's undo and the status line's help.
    let mut app = App::new(loaded.config, Vec::new());
    app.set_view(fixture("app__toast"));
    let text = screen(&render(&app, 160, 45));
    assert!(
        text.contains("Unscheduled 1 task  Ctrl-z / z: undo"),
        "{text}"
    );
    assert!(text.contains("F1 help"), "{text}");
}

#[test]
fn the_rule_editor_and_project_form_draw_their_working_copies() {
    let mut app = app_with(fixture("dialog__rule"));
    for code in [
        crossterm::event::KeyCode::Right,
        crossterm::event::KeyCode::Down,
        crossterm::event::KeyCode::Char('+'),
        crossterm::event::KeyCode::Down,
        crossterm::event::KeyCode::Char('1'),
        crossterm::event::KeyCode::Char('5'),
    ] {
        app.on_key(crossterm::event::KeyEvent::new(
            code,
            crossterm::event::KeyModifiers::NONE,
        ));
    }
    let text = screen(&render(&app, 100, 30));
    assert!(text.contains("Weekly"), "{text}");
    assert!(text.contains("2 weeks"), "{text}");
    assert!(text.contains("[Mon]") && text.contains("[Fri]"), "{text}");
    // The core's words for the rule (from the view model) stay shown.
    assert!(text.contains("every day"), "{text}");

    let app = app_with(fixture("dialog__project_form"));
    let text = screen(&render(&app, 100, 30));
    for part in ["Home", "🏠", "green", "Anyone", "Edit “Home”"] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

/// `vm` as a truecolor terminal shows it.
fn themed(vm: ViewModel, width: u16, height: u16) -> Buffer {
    crate::render::themed_buffer(vm, Config::default(), Scheme::Dark, width, height)
}

fn themed_vm(name: PaletteName) -> ViewModel {
    let mut vm = sample::ready();
    vm.theme.choice = ThemeChoice::Dark;
    vm.theme.dark = palette::is_dark(name);
    vm.theme.name = name;
    vm.theme.palette = palette::palette(name);
    vm
}

/// The first cell of `needle`, from column `from` on.
fn cell_of<'a>(buffer: &'a Buffer, needle: &str, from: u16) -> (&'a Cell, u16, u16) {
    let area = buffer.area;
    for y in 0..area.height {
        for x in from..area.width {
            let text: String = (x..area.width).map(|x| buffer[(x, y)].symbol()).collect();
            if text.starts_with(needle) {
                return (&buffer[(x, y)], x, y);
            }
        }
    }
    panic!("no {needle}");
}

#[test]
fn a_truecolor_terminal_shows_each_theme() {
    for name in palette::NAMES {
        let vm = themed_vm(name);
        let colors = vm.theme.palette.clone();
        let app = {
            let mut app = app_with(vm.clone());
            app.truecolor = true;
            app
        };
        let buffer = themed(vm, 160, 24);
        let panes = live_panes(&app, buffer.area).expect("panes");
        // Each pane has its shade.
        for (pane, shade) in [
            (panes.tree, &colors.tree),
            (panes.lists, &colors.lists),
            (panes.plan, &colors.plan),
        ] {
            let pane = pane.expect("shown");
            let last = &buffer[(pane.right() - 1, pane.bottom() - 1)];
            assert_eq!(last.bg, theme::hex(shade), "{name:?} {pane:?}");
        }
        // Body text is the theme's, and nothing is left to the terminal.
        for cell in &buffer.content {
            assert!(matches!(cell.fg, Color::Rgb(..)), "{name:?} {cell:?}");
            assert!(matches!(cell.bg, Color::Rgb(..)), "{name:?} {cell:?}");
            assert!(!cell.modifier.contains(Modifier::DIM), "{name:?} {cell:?}");
        }
        // A task is a block from edge to edge, the focused one with the
        // accent at both ends.
        let plan = panes.plan.expect("shown");
        let (cell, _, y) = cell_of(&buffer, "Call the plumber", plan.x);
        assert_eq!(cell.bg, theme::hex(&colors.card_selected), "{name:?}");
        let (left, right) = (&buffer[(plan.x, y)], &buffer[(plan.right() - 1, y)]);
        assert_eq!((left.symbol(), right.symbol()), ("▌", "▐"), "{name:?}");
        assert_eq!(left.fg, theme::hex(&colors.accent), "{name:?}");
        // Its nature shows beside the accent.
        assert_eq!(left.bg, theme::hex(&colors.nice), "{name:?}");
        let (cell, _, y) = cell_of(&buffer, "Collect", plan.x);
        assert_eq!(cell.bg, theme::hex(&colors.card), "{name:?}");
        assert_eq!(buffer[(plan.right() - 1, y)].bg, theme::hex(&colors.card));
    }
}

#[test]
fn the_terminals_colours_stay_when_asked_or_without_truecolor() {
    let vm = themed_vm(PaletteName::GruvboxDark);
    let plain = crate::render::buffer(vm.clone(), Config::default(), 120, 24);
    let mut config = Config::default();
    config.theme.terminal_colors = true;
    let kept = crate::render::themed_buffer(vm, config, Scheme::Dark, 120, 24);
    assert_eq!(plain, kept);
    assert!(
        plain
            .content
            .iter()
            .all(|c| !matches!(c.fg, Color::Rgb(..)) && !matches!(c.bg, Color::Rgb(..)))
    );
}

#[test]
fn the_configs_roles_win_over_the_theme() {
    let config = iwilldo_config::parse(
        "[theme]\nfocus = \"#010203\"\nnice = \"#040506\"\n[theme.colors]\ngreen = \"#070809\"\n",
    )
    .config;
    let vm = themed_vm(PaletteName::ClaudeDark);
    let buffer = crate::render::themed_buffer(vm, config.clone(), Scheme::Dark, 160, 24);
    let (cell, x, y) = cell_of(&buffer, "Call the plumber", 60);
    assert_eq!(cell.bg, Color::Rgb(1, 2, 3));
    assert_eq!(buffer[(x - 3, y)].bg, Color::Rgb(4, 5, 6));
    // A preset the config changed is the config's; the others follow the
    // theme.
    let mut app = app_with(themed_vm(PaletteName::ClaudeDark));
    app.config = config;
    app.truecolor = true;
    let p = theme::Palette::new(&app);
    assert_eq!(p.preset(Some("green")), Some(Color::Rgb(7, 8, 9)));
    assert_eq!(p.preset(Some("blue")), Some(Color::Rgb(0x93, 0xc5, 0xfd)));
    assert_eq!(
        p.preset(Some("#123456")),
        Some(Color::Rgb(0x12, 0x34, 0x56))
    );
}

/// The preset colours are text (a task's project, an avatar): readable on
/// every block of every theme.
#[test]
fn preset_colours_read_on_every_theme() {
    fn luminance(c: Color) -> f64 {
        let Color::Rgb(r, g, b) = c else {
            panic!("{c:?}")
        };
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }
    for name in palette::NAMES {
        let mut app = app_with(themed_vm(name));
        app.truecolor = true;
        let p = theme::Palette::new(&app);
        let colors = &app.vm.theme.palette;
        for preset in [
            "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
        ] {
            let text = luminance(p.preset(Some(preset)).expect("a colour"));
            for shade in [
                &colors.card,
                &colors.card_selected,
                &colors.tree,
                &colors.popup,
            ] {
                let under = luminance(theme::hex(shade));
                let ratio = (text.max(under) + 0.05) / (text.min(under) + 0.05);
                assert!(ratio >= 4.5, "{name:?}: {preset} on {shade}: {ratio:.2}");
            }
        }
    }
}

#[test]
fn blocks_have_a_blank_line_between_them_where_all_fit() {
    let gaps = |height: u16| {
        let buffer = themed(themed_vm(PaletteName::ClaudeDark), 160, height);
        let (_, _, first) = cell_of(&buffer, "Call the plumber", 60);
        let (_, _, second) = cell_of(&buffer, "Collect", 60);
        second - first
    };
    // Seven days of blocks: tight in 32 lines, airy in 60.
    assert_eq!(gaps(32), 1);
    assert_eq!(gaps(60), 2);
}

/// Placing: the target list stands in the accent's outline with the task as
/// its last row, everything else is dimmed, and no mark is left in the
/// cells, in the theme's colours and in the terminal's.
#[test]
fn the_place_of_a_new_task_stands_out() {
    for down in [false, true] {
        let mut vm = fixture("app__placing_section");
        vm.theme = themed_vm(PaletteName::ClaudeDark).theme;
        if down {
            vm.layout.sources_flow = iwilldo_core::event::Flow::Down;
        }
        let accent = theme::hex(&vm.theme.palette.accent);
        let text = theme::hex(&vm.theme.palette.text);
        for themed_look in [true, false] {
            let buffer = if themed_look {
                themed(vm.clone(), 160, 45)
            } else {
                crate::render::buffer(vm.clone(), Config::default(), 160, 45)
            };
            let screen = crate::render::text(&buffer);
            assert!(
                buffer
                    .content
                    .iter()
                    .all(|c| !c.modifier.contains(Modifier::SLOW_BLINK)),
                "{screen}"
            );
            let (corner, x, top) = cell_of(&buffer, "┏━ Month", 0);
            let corner = corner.clone();
            let (_, _, ghost) = cell_of(&buffer, "+ Buy paint", 0);
            let (_, _, last) = cell_of(&buffer, "Paint the fence", 0);
            assert!(ghost > last, "after the list's tasks\n{screen}");
            let bottom = (top..45).find(|&y| buffer[(x, y)].symbol() == "┗");
            assert!(bottom.is_some_and(|b| b > ghost), "{screen}");
            let (near, ..) = cell_of(&buffer, "Paint the fence", 0);
            let (far, ..) = cell_of(&buffer, "Vacuum", 0);
            if themed_look {
                assert_eq!(corner.fg, accent);
                assert_eq!(near.fg, text);
                assert_ne!(far.fg, text, "dimmed");
            } else {
                assert!(!near.modifier.contains(Modifier::DIM));
                assert!(far.modifier.contains(Modifier::DIM));
            }
        }
    }
}

/// The bottom line while placing has the keymap's keys, whatever they are.
#[test]
fn placing_names_the_keymaps_keys() {
    let vm = fixture("app__placing_section");
    let line = |config: &str, width: u16| {
        let loaded = iwilldo_config::parse(config);
        assert_eq!(loaded.issues, []);
        let buffer = crate::render::buffer(vm.clone(), loaded.config, width, 24);
        crate::render::text(&buffer)
            .lines()
            .last()
            .unwrap()
            .trim_end()
            .to_owned()
    };
    assert_eq!(
        line("", 80),
        " Add to Home › Month · Enter add · t today · ←↓↑→ move · Escape rename"
    );
    let remapped = line(
        "[keymap]\nenter = \"none\"\nx = \"open\"\nt = \"none\"\ny = \"schedule_today\"\n",
        80,
    );
    assert!(
        remapped.contains("x add") && remapped.contains("y today"),
        "{remapped}"
    );
}

/// T5 review D3, D5, D9: an upcoming occurrence points to its template and
/// offers no edit of its own, dialog titles render their Markdown, and being
/// signed out isn't drawn as a failure.
#[test]
fn hints_titles_and_the_signed_out_label_read_right() {
    let text = screen(&render(&app_with(fixture("app__detail_upcoming")), 160, 45));
    assert!(text.contains("Enter Go to template"), "{text}");
    assert!(!text.contains("No description"), "{text}");

    let t = render(&app_with(fixture("mobile__schedule_sheet")), 160, 45);
    let (x, y) = find(&t, "┌ Read Dune ─")[0];
    let title = &t.backend().buffer()[(x + 7, y)];
    assert!(title.modifier.contains(Modifier::ITALIC), "{title:?}");

    let t = render(&app_with(fixture("app__welcome")), 160, 45);
    let at = find(&t, "Sign in to sync ·")[0];
    let label = &t.backend().buffer()[at];
    assert!(label.modifier.contains(Modifier::DIM), "{label:?}");
    assert_eq!(label.fg, Color::Reset);
}

/// T5 review D4: the status line says what to do with a selection, in the
/// tree and in a space without a project, with this keymap's keys.
#[test]
fn the_status_line_says_what_comes_next() {
    let last = |config: &str, vm: ViewModel, width: u16| {
        let mut app = App::new(iwilldo_config::parse(config).config, Vec::new());
        app.set_view(vm);
        let text = screen(&render(&app, width, 30));
        text.lines().last().unwrap().trim_end().to_owned()
    };
    let selection = fixture("app__selection");
    let line = last("", selection.clone(), 160);
    let start = "2 selected · a actions · Escape clear  ";
    assert!(line.starts_with(start), "{line}");
    assert!(line.ends_with("? help · q quit"), "{line}");
    // On a narrow line the hints win over the quit key.
    let line = last("", selection.clone(), 80);
    let start = "2 selected · Plan pane · a actions · Escape clear";
    assert!(
        line.starts_with(start) && line.ends_with("? help"),
        "{line}"
    );
    let line = last(
        "[keymap]\na = \"none\"\nF2 = \"action_menu\"\n",
        selection,
        160,
    );
    assert!(line.starts_with("2 selected · F2 actions"), "{line}");
    let line = last("", fixture("app__clipboard_cut"), 160);
    assert!(
        line.contains("2 cut · a actions · Ctrl-v / p paste"),
        "{line}"
    );

    let empty = fixture("app__empty_space");
    let line = last("", empty.clone(), 160);
    let start = "Ctrl-a new task · o in the tree: new project";
    assert!(line.starts_with(start), "{line}");
    let in_tree = |mut vm: ViewModel, entry: usize| {
        vm.sources.entries[entry].focused = true;
        vm
    };
    let line = last("", in_tree(empty.clone(), 0), 160);
    assert!(line.starts_with("o new project · a actions"), "{line}");
    let line = last("", in_tree(empty, 1), 160);
    assert!(line.starts_with("o new task  "), "{line}");
    // A task has the focus: the line is quiet.
    let line = last("", fixture("app__loaded"), 160);
    assert!(line.starts_with("    "), "{line}");
}

/// No screen panics in a window too small to show anything.
#[test]
fn every_fixture_draws_in_the_smallest_windows() {
    for (_, vm) in fixtures() {
        let app = app_with(vm);
        for width in [1, 2, 3, 5, 8, 13, 21] {
            for height in [1, 2, 3, 5, 8] {
                render(&app, width, height);
            }
        }
    }
}

/// With the detail open, projects keep names that read: the pane and the
/// plan give way first, then the counts.
#[test]
fn project_names_read_beside_the_detail() {
    // Narrower, the tree makes way for the lists.
    for width in [120, 130, 140, 160, 200] {
        let text = screen(&render(&app_with(fixture("app__detail_task")), width, 40));
        for name in ["Home", "Work", "Website"] {
            assert!(
                text.lines().any(|l| {
                    let tree: String = l.split('│').next().unwrap_or_default().into();
                    tree.contains(name)
                }),
                "{name} at {width}\n{text}"
            );
        }
    }
}

/// T5 review D7: help says every command whole, on as many lines as it
/// takes, and scrolling stops at its end.
#[test]
fn help_shows_every_description_whole() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let vm = fixture("overlay__help");
    let Some(OverlayVm::Help { groups }) = &vm.overlay else {
        panic!("help");
    };
    let mut app = app_with(vm.clone());
    // One column: a description's lines follow each other.
    let text = screen(&render(&app, 100, 200));
    assert!(!text.contains('…'), "{text}");
    let words = |s: &str| -> String {
        let s = s.replace('│', " ");
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let all = words(&text);
    for action in groups.iter().flat_map(|g| &g.commands) {
        let doc = words(iwilldo_config::doc(action.command));
        assert!(all.contains(&doc), "{doc}\n{text}");
    }
    let press = |app: &mut App, code| {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
        screen(&render(app, 100, 30))
    };
    let mut before = String::new();
    let mut end = press(&mut app, KeyCode::PageDown);
    while before != end {
        before = std::mem::replace(&mut end, press(&mut app, KeyCode::PageDown));
    }
    assert_ne!(press(&mut app, KeyCode::Up), end, "one step back shows");
}

/// T5 review D8: the query shows once, in the box, whose results keep their
/// chips near their titles.
#[test]
fn search_has_one_input() {
    let mut app = app_with(fixture("overlay__search"));
    app.input.as_mut().unwrap().editor.set("pai");
    let t = render(&app, 160, 45);
    let text = screen(&t);
    assert_eq!(text.matches("/ pai").count(), 1, "{text}");
    assert!(!text.lines().last().unwrap().contains("pai"), "{text}");
    let row = text.lines().find(|l| l.contains("Launch page")).unwrap();
    assert!(row.trim().chars().count() <= 104, "{row}");
}

/// T5 review D11: a section's done rows have a line that says they fold, a
/// day's (which never fold) don't.
#[test]
fn a_section_marks_its_done_rows() {
    let mut vm = fixture("app__project");
    let text = screen(&render(&app_with(vm.clone()), 160, 45));
    assert_eq!(text.matches("▾ 1 done").count(), 1, "{text}");
    let list = &mut vm.sources.lists[0];
    assert!(!list.done.is_empty());
    list.done_folded = true;
    let text = screen(&render(&app_with(vm), 160, 45));
    assert!(
        text.contains("▸ 1 done") && !text.contains("▾ 1 done"),
        "{text}"
    );
}

/// Settings: the cell under the cursor stands out in its row, and the
/// swatches keep their themes' colours under the cursor.
#[test]
fn settings_mark_the_cell_and_keep_the_swatches() {
    let vm = fixture("overlay__settings_layout");
    let Some(OverlayVm::Settings(settings)) = &vm.overlay else {
        panic!("settings");
    };
    let items = crate::settings::items(&vm, settings);
    let acts = crate::settings::actionable(&items);
    let line_of = |label: &str| {
        let has = |i: &usize| items[*i].segs.iter().any(|s| s.text.contains(label));
        acts.iter().position(has).unwrap()
    };
    let screen = |cursor: usize, cell: usize, themed: bool| {
        let mut app = App::new(Config::default(), Vec::new());
        app.truecolor = themed;
        app.set_view(vm.clone());
        app.cursor = cursor;
        app.cell = cell;
        let mut terminal = Terminal::new(TestBackend::new(160, 60)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        terminal.backend().buffer().clone()
    };
    let accent = theme::hex(&vm.theme.palette.accent);
    let row = line_of("Side by side · Week");
    for themed in [true, false] {
        let buffer = screen(row, 1, themed);
        let (_, x, y) = cell_of(&buffer, "Side by side · Week", 0);
        let lit: String = (x..160)
            .filter(|&x| {
                let c = &buffer[(x, y)];
                if themed {
                    c.bg == accent
                } else {
                    c.modifier.contains(Modifier::REVERSED)
                }
            })
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        assert_eq!(lit, " Across [Down]", "themed: {themed}");
    }
    let buffer = screen(line_of("Tokyo Night"), 0, true);
    let night = palette::palette(PaletteName::TokyoNight);
    let (_, _, y) = cell_of(&buffer, "Tokyo Night", 0);
    let (task, ..) = cell_of(&buffer, "Task 2d", 0);
    assert!(task.bg != theme::hex(&night.card), "Claude's comes first");
    let row: Vec<_> = (0..160).map(|x| buffer[(x, y)].bg).collect();
    for shade in [&night.tree, &night.card, &night.plan, &night.accent] {
        assert!(row.contains(&theme::hex(shade)), "{shade}");
    }
    // Without the themes there is nothing to show of them but their names.
    let plain = crate::render::text(&screen(0, 0, false));
    assert!(plain.contains("Tokyo Night") && !plain.contains("Task 2d"));
}

/// A day with only an upcoming occurrence shows it even in a cell of one
/// line: the untitled slot of its empty list takes no room until the focus
/// is on it.
#[test]
fn an_untitled_slot_gives_way_to_what_the_day_shows() {
    let mut vm = fixture("app__detail_task");
    let text = screen(&render(&app_with(vm.clone()), 80, 30));
    assert_eq!(text.matches("↻ Take out the trash").count(), 2, "{text}");
    let day = vm.plan.days.iter_mut().find(|d| d.date == "2026-12-24");
    let slot = &mut day.expect("Thu 24").list.rows[0];
    assert!(slot.kind == iwilldo_core::view_model::RowKind::Placeholder && slot.title.is_empty());
    let before = screen(&render(&app_with(vm.clone()), 160, 45));
    let day = vm.plan.days.iter_mut().find(|d| d.date == "2026-12-24");
    day.unwrap().list.rows[0].focused = true;
    assert_ne!(screen(&render(&app_with(vm), 160, 45)), before);
}
