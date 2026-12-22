use iwilldo_config::Config;
use iwilldo_core::{
    ViewModel,
    event::PlanMode,
    view_model::{ChoiceVm, DialogVm, OverlayVm, Phase},
};
use ratatui::{Terminal, backend::TestBackend, style::Modifier};

use super::*;
use crate::sample;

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

#[test]
fn sources_and_two_weeks_with_focus() {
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
        text.contains("z                  Toggle done  Mark the task done, or not done."),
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
    app.input.as_mut().unwrap().text = "Call the plumber".into();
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
