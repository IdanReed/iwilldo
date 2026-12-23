//! The ViewModel of every screen, pane, dialog and overlay, through the
//! real core and B1a's fake shell: insta snapshots, exported to
//! `fixtures/viewmodels/` for the GUI, Android and iOS screenshot tests
//! (PLAN §6 fixture contract).
//!
//! Every file is a whole `ViewModel`. Its prefix names what it shows:
//! - `app__`: the desktop panes;
//! - `dialog__`: an open dialog;
//! - `overlay__`: an overlay;
//! - `mobile__`: the mobile destinations and select mode;
//! - `capture__`: the quick-add popup.
//!
//! The data half's own parts are B1a's `data_*` snapshots.
//!
//! After an intended view-model change:
//!
//! ```sh
//! INSTA_UPDATE=always cargo nextest run -p iwilldo-core --test ui_fixtures viewmodel
//! UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core --test ui_fixtures exported
//! ```

mod ui_support;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use iwilldo_core::event::{
    CapturePart, CaptureWhen, CommandId::*, DialogEvent, EditEvent, Event, Flow, ItemRef, ListRef,
    MobileTab, NavEvent, PaletteName, PlanMode, PlatformKind, PointerEvent, RowRef, RuleEnd,
    RuleFreq, RuleSpec, SettingsEvent, Source, SplitDirection,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::DialogVm;
use iwilldo_domain::ops::{self, Position};
use ui_support::*;

/// File-name prefixes this module owns in `fixtures/viewmodels/`.
const PREFIXES: [&str; 5] = ["app__", "dialog__", "overlay__", "mobile__", "capture__"];

struct Cases(Vec<(String, String)>);

impl Cases {
    fn add(&mut self, name: &str, shell: &Shell) {
        let json = serde_json::to_string_pretty(&shell.view()).expect("view models serialize");
        self.0.push((name.to_owned(), json));
    }
}

/// The local week with the focus on today's first row of the plan.
fn loaded() -> (Shell, Week) {
    let (mut shell, w) = local();
    shell.click(day_row(today(), w.plumber));
    (shell, w)
}

/// The local week on a phone.
fn mobile() -> (Shell, Week) {
    launched(false, |s| s.platform.kind = PlatformKind::Android)
}

/// The shared week with the focus on the user's task today.
fn shared_loaded() -> (Shell, Week) {
    let (mut shell, w) = shared();
    shell.click(day_row(today(), w.slides));
    (shell, w)
}

/// [`loaded`] with the plan in `mode`.
fn planning(mode: PlanMode) -> (Shell, Week) {
    let (mut shell, w) = loaded();
    shell.nav(NavEvent::SetPlanMode { mode });
    (shell, w)
}

/// The Home project selected beside a plan in `mode`.
fn home_beside(mode: PlanMode) -> (Shell, Week) {
    let (mut shell, w) = planning(mode);
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    (shell, w)
}

/// A renovation with more sections and tasks than fit, a week planned out
/// of it, and the focus on its first task.
fn renovation() -> Shell {
    let mut project = None;
    let mut first = None;
    let (mut shell, _) = launched_with(
        false,
        |seed, w| {
            let id = seed.project("Renovation", "🔨", Some("orange"), Some(w.areas));
            let made_with_it = seed.sections(id);
            for (i, (title, tasks)) in ROOMS.iter().enumerate() {
                let section = match made_with_it.get(i) {
                    Some(&section) => {
                        seed.apply(|s, c| ops::rename_section(s, c, section, title));
                        section
                    }
                    None => {
                        seed.create(|s, c| ops::create_section(s, c, id, title, Position::Last))
                    }
                };
                for (j, title) in tasks.iter().enumerate() {
                    let task = seed.task(title, Some(section));
                    first.get_or_insert((section, task));
                    if j < 2 {
                        seed.schedule(task, today().monday().add_days((i * 2 + j) as i32));
                    }
                }
            }
            project = Some(id);
        },
        |_| {},
    );
    shell.source(Source::Project {
        id: project.unwrap().to_string(),
    });
    let (section, task) = first.unwrap();
    shell.click(section_row(section, task));
    shell
}

const ROOMS: [(&str, &[&str]); 7] = [
    (
        "Kitchen",
        &[
            "Order the cabinets",
            "Pick a countertop",
            "Move the gas line",
            "Tile the backsplash",
            "Replace the extractor fan, and vent it outside instead of into the attic",
            "Hang the shelves",
            "Paint the ceiling",
            "Seal the sink",
        ],
    ),
    (
        "Bathroom",
        &["Fix the leak", "Regrout the shower", "Swap the mirror"],
    ),
    (
        "Bedroom",
        &[
            "Sand the floor",
            "Paint the walls",
            "Fit blackout blinds",
            "Rehang the door",
        ],
    ),
    ("Hallway", &["Rewire the lights", "Add a coat rack"]),
    (
        "Garden",
        &[
            "Level the patio",
            "Plant the hedge",
            "Fix the gate",
            "Build a raised bed",
            "Clear the gutters",
        ],
    ),
    ("Garage", &["Insulate the door", "Mount the bikes"]),
    ("Someday", &[]),
];

fn choose(shell: &mut Shell, label: &str) {
    let Some(DialogVm::Choose { choices, .. }) = shell.view().dialog else {
        panic!("not a list dialog");
    };
    let index = choices
        .iter()
        .position(|c| c.label == label)
        .unwrap_or_else(|| panic!("no choice {label}"));
    shell.send(Event::Dialog(DialogEvent::Choose {
        index: index as u32,
    }));
}

fn cases() -> Vec<(String, String)> {
    let mut c = Cases(Vec::new());
    let today = today();

    // ── app: lifecycle and empty states ──
    let mut shell = Shell::new().with_local_space("Personal");
    shell.now_ms = noon(today);
    shell.park_store = true;
    let shell = shell.start();
    c.add("app__loading", &shell);
    let mut shell = Shell::new();
    shell.now_ms = noon(today);
    let shell = shell.start();
    c.add("app__welcome", &shell);
    let mut shell = Shell::new().with_local_space("Personal").signed_in();
    shell.now_ms = noon(today);
    if let Some(s) = shell.stored_session.as_mut() {
        s.expires_at = noon(today) + 3_600_000;
    }
    let mut server = FakeServer::new(noon(today));
    server.add_space(local_space(), "Personal", &[me_id()]);
    let mut shell = shell.start();
    shell.serve(&mut server);
    c.add("app__empty_space", &shell);

    // ── app: loaded ──
    let (shell, w) = loaded();
    c.add("app__loaded", &shell);

    let (mut shell, _) = loaded();
    shell.source(Source::Inbox);
    c.add("app__inbox", &shell);

    let (mut shell, _) = loaded();
    shell.source(Source::Stash);
    c.add("app__stash", &shell);

    let (mut shell, _) = loaded();
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    shell.click(template_row(w.home_week, w.trash_template));
    c.add("app__project", &shell);

    let (mut shell, _) = loaded();
    shell.send(Event::Pointer(PointerEvent::ToggleExpanded {
        id: w.areas.to_string(),
    }));
    c.add("app__tree_collapsed", &shell);

    let (mut shell, _) = loaded();
    shell.command(ToggleStash);
    c.add("app__stash_column", &shell);

    // ── app: the plan's modes, a project beside them ──
    let (shell, _) = home_beside(PlanMode::Today);
    c.add("app__plan_today", &shell);

    let (shell, _) = home_beside(PlanMode::Week);
    c.add("app__plan_week", &shell);

    let (shell, _) = home_beside(PlanMode::TwoWeeks);
    c.add("app__plan_two_weeks", &shell);

    let (mut shell, _) = planning(PlanMode::TwoWeeks);
    shell.command(NextWeek);
    c.add("app__plan_next_week", &shell);

    let (shell, _) = home_beside(PlanMode::Month);
    c.add("app__plan_month", &shell);

    let (mut shell, _) = home_beside(PlanMode::Month);
    shell.command(NextWeek);
    c.add("app__plan_next_month", &shell);

    for (mode, name) in [
        (PlanMode::Today, "app__plan_today_stacked"),
        (PlanMode::Week, "app__plan_week_stacked"),
        (PlanMode::TwoWeeks, "app__plan_two_weeks_stacked"),
        (PlanMode::Month, "app__plan_month_stacked"),
    ] {
        let (mut shell, _) = home_beside(mode);
        shell.command(ToggleSplit);
        c.add(name, &shell);
    }

    let (mut shell, _) = home_beside(PlanMode::Week);
    shell.command(RotatePlan);
    c.add("app__plan_week_across", &shell);

    // ── app: the left side of the split ──
    let (mut shell, _) = home_beside(PlanMode::Week);
    shell.command(RotateSources);
    c.add("app__project_down", &shell);

    let (mut shell, _) = home_beside(PlanMode::Week);
    shell.command(ToggleStash);
    c.add("app__project_stash", &shell);
    shell.command(ToggleSplit);
    c.add("app__project_stash_stacked", &shell);

    let mut shell = renovation();
    c.add("app__project_many_sections", &shell);
    shell.nav(NavEvent::SetPlanMode {
        mode: PlanMode::Week,
    });
    shell.commands(&[ToggleStash, ToggleSplit]);
    c.add("app__project_many_sections_stacked", &shell);

    let (mut shell, _) = loaded();
    shell.command(ToggleZen);
    c.add("app__zen", &shell);

    let (mut shell, _) = loaded();
    shell.command(ExtendDown);
    c.add("app__selection", &shell);

    let (mut shell, _) = loaded();
    shell.commands(&[ExtendDown, Cut]);
    c.add("app__clipboard_cut", &shell);

    let (mut shell, _) = loaded();
    shell.command(RemoveFromList);
    c.add("app__toast", &shell);

    let (shell, _) = shared_loaded();
    c.add("app__shared", &shell);

    let (mut shell, _) = shared_loaded();
    shell.command(ToggleYours);
    c.add("app__shared_yours", &shell);

    // ── app: the detail pane ──
    let (mut shell, _) = planning(PlanMode::TwoWeeks);
    shell.command(ToggleDetail);
    shell.click(day_row(today.add_days(1), w.vacuum));
    c.add("app__detail_task", &shell);

    let (mut shell, _) = shared_loaded();
    shell.command(ToggleDetail);
    c.add("app__detail_shared", &shell);

    let (mut shell, _) = loaded();
    shell.command(ToggleDetail);
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    shell.click(template_row(w.home_week, w.trash_template));
    c.add("app__detail_template", &shell);

    let (mut shell, _) = planning(PlanMode::TwoWeeks);
    shell.command(ToggleDetail);
    shell.click(RowRef {
        list: day_list(today.add_days(1)),
        item: ItemRef::Upcoming {
            template: w.trash_template.to_string(),
            date: today.add_days(1).to_string(),
        },
    });
    c.add("app__detail_upcoming", &shell);

    // ── app: editors ──
    let (mut shell, _) = loaded();
    shell.command(EditTitle);
    c.add("app__editing_title", &shell);
    shell.send(Event::Edit(EditEvent::Submit {
        text: " ".to_owned(),
    }));
    c.add("app__editing_error", &shell);

    let (mut shell, _) = loaded();
    shell.command(NewBelow);
    c.add("app__editing_new_task", &shell);

    let (mut shell, _) = loaded();
    shell.click(day_row(today, w.slides));
    shell.command(EditDescription);
    c.add("app__editing_description", &shell);

    let (mut shell, _) = planning(PlanMode::TwoWeeks);
    shell.click(day_row(today.add_days(1), w.vacuum));
    shell.command(AddChecklistItem);
    c.add("app__editing_checklist", &shell);

    let (mut shell, _) = loaded();
    shell.click(tree_project(w.side));
    shell.command(NewBelow);
    c.add("app__editing_new_project", &shell);

    // ── dialogs ──
    let (mut shell, _) = loaded();
    shell.command(PickDate);
    c.add("dialog__date", &shell);

    let (mut shell, _) = loaded();
    shell.command(MoveToProject);
    c.add("dialog__projects", &shell);
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "web".to_owned(),
    }));
    c.add("dialog__projects_filtered", &shell);

    let (mut shell, _) = loaded();
    shell.click(tree_project(w.website));
    shell.command(MoveToProject);
    c.add("dialog__tree_parent", &shell);

    let (mut shell, _) = loaded();
    shell.command(ActionMenu);
    c.add("dialog__actions", &shell);

    let (mut shell, _) = loaded();
    shell.commands(&[ExtendDown, ActionMenu]);
    c.add("dialog__actions_bulk", &shell);

    let (mut shell, _) = loaded();
    shell.click(tree_project(w.home));
    shell.command(ActionMenu);
    c.add("dialog__actions_project", &shell);

    let (mut shell, _) = shared_loaded();
    shell.command(Assign);
    c.add("dialog__assignee", &shell);

    let (mut shell, _) = loaded();
    shell.send(Event::Pointer(PointerEvent::Swipe {
        row: day_row(today, w.plumber),
    }));
    c.add("dialog__schedule_sheet", &shell);

    let (mut shell, _) = loaded();
    shell.command(ConvertToTemplate);
    c.add("dialog__rule", &shell);
    shell.send(Event::Dialog(DialogEvent::Rule {
        rule: RuleSpec {
            freq: RuleFreq::Monthly,
            interval: 1,
            weekdays: Vec::new(),
            month_day: Some(40),
            month: None,
            end: RuleEnd::Never,
        },
    }));
    c.add("dialog__rule_error", &shell);

    let (mut shell, _) = shared_loaded();
    shell.click(tree_project(w.home));
    shell.command(ActionMenu);
    choose(&mut shell, "Edit project…");
    c.add("dialog__project_form", &shell);

    let (mut shell, _) = loaded();
    shell.click(tree_project(w.work));
    shell.command(RemoveFromList);
    c.add("dialog__confirm_delete", &shell);

    let (mut shell, _) = loaded();
    shell.command(QuickAdd);
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "Buy paint @fri #home/month !r +stash #nowhere".to_owned(),
    }));
    c.add("dialog__capture", &shell);

    // ── placing a new task ──
    let named = |shell: &mut Shell| {
        shell.command(QuickAdd);
        shell.send(Event::Edit(EditEvent::Submit {
            text: "Buy paint".to_owned(),
        }));
    };
    let (mut shell, _) = home_beside(PlanMode::Week);
    named(&mut shell);
    shell.command(FocusRight);
    c.add("app__placing_section", &shell);
    shell.commands(&[FocusLeft, FocusLeft, FocusDown]);
    c.add("app__placing_tree", &shell);
    shell.commands(&[FocusUp, FocusUp]);
    c.add("app__placing_folder", &shell);
    let (mut shell, _) = home_beside(PlanMode::Week);
    shell.command(ToggleStash);
    named(&mut shell);
    shell.commands(&[FocusRight, FocusRight, FocusRight]);
    c.add("app__placing_stash", &shell);

    // data's settings confirmation, shown by ui over its own dialogs
    let (mut shell, _) = loaded();
    shell.command(OpenSettings);
    shell.send(Event::Settings(SettingsEvent::SignOut));
    c.add("dialog__confirm_sign_out", &shell);

    // ── overlays ──
    let (mut shell, _) = loaded();
    shell.command(Search);
    c.add("overlay__search_empty", &shell);
    shell.nav(NavEvent::SearchQuery {
        query: "p".to_owned(),
    });
    c.add("overlay__search", &shell);
    shell.nav(NavEvent::SearchQuery {
        query: "xylophone".to_owned(),
    });
    c.add("overlay__search_no_matches", &shell);

    let (mut shell, _) = loaded();
    shell.command(OpenTrash);
    c.add("overlay__trash", &shell);
    shell.commands(&[FocusDown, RemoveFromList]);
    c.add("overlay__trash_confirm_purge", &shell);
    let (mut shell, _) = loaded();
    shell.commands(&[OpenTrash, FocusDown, RestoreFromTrash]);
    c.add("overlay__trash_empty", &shell);

    let (mut shell, _) = loaded();
    shell.command(Help);
    c.add("overlay__help", &shell);

    let (mut shell, _) = shared_loaded();
    shell.command(OpenSettings);
    let mut server = FakeServer::new(shell.now_ms);
    server.add_space(shared_space(), "Home", &[me_id(), partner_id()]);
    shell.serve(&mut server);
    c.add("overlay__settings", &shell);

    // every arrangement and theme, some of them changed
    let (mut shell, _) = planning(PlanMode::Week);
    shell.commands(&[ToggleSplit, OpenSettings]);
    for event in [
        SettingsEvent::SetArrangement {
            split: SplitDirection::SideBySide,
            mode: PlanMode::TwoWeeks,
            sources: Some(Flow::Down),
            plan: Some(Flow::Across),
            plan_share: Some(70),
        },
        SettingsEvent::SetPalette {
            name: PaletteName::GruvboxDark,
        },
    ] {
        shell.send(Event::Settings(event));
    }
    c.add("overlay__settings_layout", &shell);

    // ── mobile ──
    let (mut shell, _) = mobile();
    c.add("mobile__plan", &shell);
    shell.nav(NavEvent::SetMobileTab {
        tab: MobileTab::Sources,
    });
    c.add("mobile__sources", &shell);

    let (mut shell, _) = mobile();
    shell.nav(NavEvent::SelectMode { on: true });
    shell.click(day_row(today, w.plumber));
    shell.click(day_row(today, w.slides));
    c.add("mobile__select_mode", &shell);

    let (mut shell, _) = mobile();
    shell.nav(NavEvent::OpenDetail {
        row: day_row(today.add_days(1), w.vacuum),
    });
    c.add("mobile__detail", &shell);

    let (mut shell, _) = mobile();
    shell.send(Event::Pointer(PointerEvent::Swipe {
        row: RowRef {
            list: ListRef::Stash,
            item: ItemRef::Task {
                id: w.dune.to_string(),
            },
        },
    }));
    c.add("mobile__schedule_sheet", &shell);

    // quick add on a phone showing a project: its first list is the default
    let (mut shell, w) = mobile();
    shell.nav(NavEvent::SetMobileTab {
        tab: MobileTab::Sources,
    });
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    shell.command(QuickAdd);
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "Buy paint @thu !r".to_owned(),
    }));
    c.add("mobile__capture", &shell);

    // ── the quick-add popup ──
    let (mut shell, w) = launched(false, |s| s.platform.capture_only = true);
    c.add("capture__empty", &shell);
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "Call mum @tomorrow".to_owned(),
    }));
    c.add("capture__preview", &shell);
    // chosen by hand: another day, with the picker open again
    let (mut shell, _) = launched(false, |s| s.platform.capture_only = true);
    shell.send(Event::Dialog(DialogEvent::Filter {
        text: "Call mum #nowhere".to_owned(),
    }));
    for when in [
        CaptureWhen::Day {
            date: today.add_days(8).to_string(),
        },
        CaptureWhen::PickDay,
    ] {
        shell.send(Event::Dialog(DialogEvent::CaptureWhen { when }));
    }
    c.add("capture__another_day", &shell);
    // the last places used, filtered, and the second one chosen
    let (mut shell, _) = launched(false, |s| {
        s.platform.capture_only = true;
        let used = [w.work_week, w.home_month].map(|id| id.to_string());
        let key = "ui.capture_places".to_owned();
        s.store.prefs.insert(key, used.join(","));
    });
    for event in [
        DialogEvent::Filter {
            text: "Fix the shelf".to_owned(),
        },
        DialogEvent::CaptureFilter {
            text: "areas".to_owned(),
        },
        DialogEvent::CaptureStep {
            part: CapturePart::Where,
            forward: true,
        },
    ] {
        shell.send(Event::Dialog(event));
    }
    c.add("capture__where", &shell);

    c.0
}

#[test]
fn viewmodel_snapshots() {
    for (name, json) in cases() {
        insta::with_settings!({
            snapshot_path => "ui_snapshots",
            prepend_module_to_snapshot => false,
            omit_expression => true,
        }, {
            insta::assert_snapshot!(name.as_str(), json);
        });
    }
}

#[test]
fn case_names_are_unique_and_prefixed() {
    let cases = cases();
    let names: BTreeSet<&str> = cases.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), cases.len());
    assert!(
        names
            .iter()
            .all(|n| PREFIXES.iter().any(|p| n.starts_with(p)))
    );
}

/// `fixtures/viewmodels/{app,dialog,overlay,mobile,capture}__*.json` must
/// equal the current view models. `UPDATE_VIEWMODEL_FIXTURES=1` rewrites
/// them.
#[test]
fn exported_ui_fixtures_are_current() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/viewmodels");
    let update = std::env::var_os("UPDATE_VIEWMODEL_FIXTURES").is_some();
    if update {
        fs::create_dir_all(&dir).unwrap();
    }
    let cases = cases();
    let mut stale = Vec::new();
    for (name, json) in &cases {
        let path = dir.join(format!("{name}.json"));
        let expected = format!("{json}\n");
        if fs::read_to_string(&path).ok().as_deref() == Some(expected.as_str()) {
            continue;
        }
        if update {
            fs::write(&path, expected).unwrap();
        } else {
            stale.push(format!("{name}.json"));
        }
    }
    let names: BTreeSet<String> = cases.iter().map(|(n, _)| format!("{n}.json")).collect();
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let ours = PREFIXES.iter().any(|p| file.starts_with(p)) && file.ends_with(".json");
        if ours && !names.contains(&file) {
            if update {
                fs::remove_file(entry.path()).unwrap();
            } else {
                stale.push(format!("{file} (no longer produced)"));
            }
        }
    }
    assert!(
        stale.is_empty(),
        "stale ViewModel fixtures in fixtures/viewmodels/: {stale:?}\n\
         regenerate with: UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core --test ui_fixtures exported"
    );
}

/// Every fixture parses back into a `ViewModel` (what the shells do).
#[test]
fn fixtures_round_trip() {
    for (name, json) in cases() {
        let vm: iwilldo_core::ViewModel =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(serde_json::to_string_pretty(&vm).unwrap(), json, "{name}");
    }
}
