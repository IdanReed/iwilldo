//! insta JSON snapshots of the `ViewModel` for every screen, pane, dialog
//! and overlay, exported to `fixtures/viewmodels/` for the GUI, Android and
//! iOS screenshot tests (PLAN §6 fixture contract).
//!
//! Every file is a whole `ViewModel`. The prefix names what it shows:
//! `app__` the desktop panes, `dialog__` an open dialog, `overlay__` an
//! overlay, `mobile__` the mobile destinations and select mode, `capture__`
//! the quick-add popup. The parts `data` owns (theme, sync, settings,
//! toast, widget) come from this module's fake host until B1a's fake shell
//! drives these cases end to end.
//!
//! After an intended view-model change:
//!
//! ```sh
//! INSTA_UPDATE=always cargo nextest run -p iwilldo-core viewmodel   # snapshots
//! UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core exported
//! ```

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use super::*;
use crate::event::{
    CommandId::*, DialogEvent, EditEvent, MobileTab, NavEvent, PointerEvent, Source,
};
use crate::ui::state::Pane;

/// File-name prefixes this module owns in `fixtures/viewmodels/`.
const PREFIXES: [&str; 5] = ["app__", "dialog__", "overlay__", "mobile__", "capture__"];

struct Cases(Vec<(String, String)>);

impl Cases {
    fn add(&mut self, name: &str, fake: &Fake) {
        let json = serde_json::to_string_pretty(&fake.view()).expect("view models serialize");
        self.0.push((name.to_owned(), json));
    }
}

fn loaded() -> (Fake, Standard) {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    (fake, s)
}

fn shared() -> (Fake, Standard) {
    let (mut w, s) = standard();
    w.shared();
    w.assign(s.plumber, Assignee::User(partner()));
    w.assign(s.slides, Assignee::User(me()));
    w.assign(s.vacuum, Assignee::User(partner()));
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.slides));
    (fake, s)
}

fn home(fake: &mut Fake, s: &Standard) {
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
}

fn cases() -> Vec<(String, String)> {
    let mut c = Cases(Vec::new());

    // ── app: lifecycle and empty states ──
    let mut fake = Fake::empty();
    fake.phase = crate::view_model::Phase::Loading;
    c.add("app__loading", &fake);
    fake.phase = crate::view_model::Phase::Welcome;
    c.add("app__welcome", &fake);
    let fake = World::new().host();
    c.add("app__empty_space", &fake);

    // ── app: loaded ──
    let (fake, s) = loaded();
    c.add("app__loaded", &fake);
    let today = fake.today;

    let (mut fake, _) = loaded();
    fake.source(Source::Inbox);
    c.add("app__inbox", &fake);

    let (mut fake, _) = loaded();
    fake.source(Source::Stash);
    c.add("app__stash", &fake);

    let (mut fake, _) = loaded();
    home(&mut fake, &s);
    fake.focus_in(
        row_ref(
            ListKey::Section(s.home_week),
            Item::Template(s.trash_template),
        ),
        Pane::Sources,
    );
    c.add("app__project", &fake);

    let (mut fake, _) = loaded();
    fake.send(Event::Pointer(PointerEvent::ToggleExpanded {
        id: s.areas.to_string(),
    }));
    c.add("app__tree_collapsed", &fake);

    let (mut fake, _) = loaded();
    fake.command(TogglePlanMode);
    c.add("app__plan_today", &fake);

    let (mut fake, _) = loaded();
    fake.command(NextWeek);
    c.add("app__plan_next_week", &fake);

    let (mut fake, _) = loaded();
    fake.command(ToggleZen);
    c.add("app__zen", &fake);

    let (mut fake, _) = loaded();
    fake.command(ExtendDown);
    c.add("app__selection", &fake);

    let (mut fake, _) = loaded();
    fake.command(ExtendDown);
    fake.command(Cut);
    c.add("app__clipboard_cut", &fake);

    let (mut fake, _) = loaded();
    fake.command(RemoveFromList);
    c.add("app__toast", &fake);

    let (fake, _) = shared();
    c.add("app__shared", &fake);

    let (mut fake, _) = shared();
    fake.command(ToggleYours);
    c.add("app__shared_yours", &fake);

    // ── app: the detail pane ──
    let (mut fake, _) = loaded();
    fake.command(ToggleDetail);
    fake.focus(day_row(today.add_days(1), s.vacuum));
    c.add("app__detail_task", &fake);

    let (mut fake, _) = shared();
    fake.command(ToggleDetail);
    fake.focus(day_row(today, s.slides));
    c.add("app__detail_shared", &fake);

    let (mut fake, _) = loaded();
    fake.command(ToggleDetail);
    home(&mut fake, &s);
    fake.focus_in(
        row_ref(
            ListKey::Section(s.home_week),
            Item::Template(s.trash_template),
        ),
        Pane::Sources,
    );
    c.add("app__detail_template", &fake);

    let (mut fake, _) = loaded();
    fake.command(ToggleDetail);
    fake.focus(row_ref(
        ListKey::Day(today.add_days(1)),
        Item::Upcoming(s.trash_template, today.add_days(1)),
    ));
    c.add("app__detail_upcoming", &fake);

    // ── app: editors ──
    let (mut fake, _) = loaded();
    fake.command(EditTitle);
    c.add("app__editing_title", &fake);
    fake.send(Event::Edit(EditEvent::Submit {
        text: " ".to_owned(),
    }));
    c.add("app__editing_error", &fake);

    let (mut fake, _) = loaded();
    fake.command(NewBelow);
    c.add("app__editing_new_task", &fake);

    let (mut fake, _) = loaded();
    fake.focus(day_row(today, s.slides));
    fake.command(EditDescription);
    c.add("app__editing_description", &fake);

    let (mut fake, _) = loaded();
    fake.focus(day_row(today.add_days(1), s.vacuum));
    fake.command(AddChecklistItem);
    c.add("app__editing_checklist", &fake);

    let (mut fake, _) = loaded();
    fake.focus_in(tree_row(Item::Project(s.side)), Pane::Sources);
    fake.command(NewBelow);
    c.add("app__editing_new_project", &fake);

    // ── dialogs ──
    let (mut fake, _) = loaded();
    fake.command(PickDate);
    c.add("dialog__date", &fake);

    let (mut fake, _) = loaded();
    fake.command(MoveToProject);
    c.add("dialog__projects", &fake);
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "web".to_owned(),
    }));
    c.add("dialog__projects_filtered", &fake);

    let (mut fake, _) = loaded();
    fake.focus_in(tree_row(Item::Project(s.website)), Pane::Sources);
    fake.command(MoveToProject);
    c.add("dialog__tree_parent", &fake);

    let (mut fake, _) = loaded();
    fake.command(ActionMenu);
    c.add("dialog__actions", &fake);

    let (mut fake, _) = loaded();
    fake.command(ExtendDown);
    fake.command(ActionMenu);
    c.add("dialog__actions_bulk", &fake);

    let (mut fake, _) = loaded();
    fake.focus_in(tree_row(Item::Project(s.home)), Pane::Sources);
    fake.command(ActionMenu);
    c.add("dialog__actions_project", &fake);

    let (mut fake, _) = shared();
    fake.command(Assign);
    c.add("dialog__assignee", &fake);

    let (mut fake, _) = loaded();
    fake.send(Event::Pointer(PointerEvent::Swipe {
        row: day_row(today, s.plumber),
    }));
    c.add("dialog__schedule_sheet", &fake);

    let (mut fake, _) = loaded();
    fake.command(ConvertToTemplate);
    c.add("dialog__rule", &fake);
    fake.send(Event::Dialog(DialogEvent::Rule {
        rule: crate::event::RuleSpec {
            freq: crate::event::RuleFreq::Monthly,
            interval: 1,
            weekdays: Vec::new(),
            month_day: Some(40),
            month: None,
            end: crate::event::RuleEnd::Never,
        },
    }));
    c.add("dialog__rule_error", &fake);

    let (mut fake, _) = shared();
    fake.focus_in(tree_row(Item::Project(s.home)), Pane::Sources);
    fake.command(ActionMenu);
    let at = match fake.view().dialog {
        Some(crate::view_model::DialogVm::Choose { choices, .. }) => choices
            .iter()
            .position(|c| c.label == "Edit project…")
            .unwrap(),
        _ => unreachable!(),
    };
    fake.send(Event::Dialog(DialogEvent::Choose { index: at as u32 }));
    c.add("dialog__project_form", &fake);

    let (mut fake, _) = loaded();
    fake.focus_in(tree_row(Item::Project(s.work)), Pane::Sources);
    fake.command(RemoveFromList);
    c.add("dialog__confirm_delete", &fake);

    let (mut fake, _) = loaded();
    fake.command(QuickAdd);
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "Buy paint @fri #home/month !r +stash #nowhere".to_owned(),
    }));
    c.add("dialog__capture", &fake);

    // ── overlays ──
    let (mut fake, _) = loaded();
    fake.command(Search);
    c.add("overlay__search_empty", &fake);
    fake.send(Event::Nav(NavEvent::SearchQuery {
        query: "p".to_owned(),
    }));
    c.add("overlay__search", &fake);
    fake.send(Event::Nav(NavEvent::SearchQuery {
        query: "xylophone".to_owned(),
    }));
    c.add("overlay__search_no_matches", &fake);

    let (mut fake, _) = loaded();
    fake.command(OpenTrash);
    c.add("overlay__trash", &fake);
    fake.command(FocusDown);
    fake.command(RemoveFromList);
    c.add("overlay__trash_confirm_purge", &fake);
    let mut fake = World::new().host();
    fake.command(OpenTrash);
    c.add("overlay__trash_empty", &fake);

    let (mut fake, _) = loaded();
    fake.command(Help);
    c.add("overlay__help", &fake);

    let (mut fake, _) = loaded();
    fake.command(OpenSettings);
    c.add("overlay__settings", &fake);

    // ── mobile ──
    let (w, _) = standard();
    let mut fake = w.host();
    c.add("mobile__plan", &fake);
    fake.send(Event::Nav(NavEvent::SetMobileTab {
        tab: MobileTab::Sources,
    }));
    c.add("mobile__sources", &fake);

    let (w, _) = standard();
    let mut fake = w.host();
    fake.send(Event::Nav(NavEvent::SelectMode { on: true }));
    fake.send(Event::Pointer(PointerEvent::Click {
        row: day_row(today, s.plumber),
        modifiers: Default::default(),
    }));
    fake.send(Event::Pointer(PointerEvent::Click {
        row: day_row(today, s.slides),
        modifiers: Default::default(),
    }));
    c.add("mobile__select_mode", &fake);

    let (w, _) = standard();
    let mut fake = w.host();
    fake.send(Event::Nav(NavEvent::OpenDetail {
        row: day_row(today.add_days(1), s.vacuum),
    }));
    c.add("mobile__detail", &fake);

    // ── the quick-add popup ──
    let (w, _) = standard();
    let mut fake = w.host();
    fake.capture_only = true;
    c.add("capture__empty", &fake);
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "Call mum @tomorrow".to_owned(),
    }));
    // the popup's capture line has no editor state of its own until typed
    fake.ui.dialog = Some(crate::ui::state::Dialog::Capture {
        text: "Call mum @tomorrow".to_owned(),
    });
    c.add("capture__preview", &fake);

    c.0
}

#[test]
fn viewmodel_snapshots() {
    for (name, json) in cases() {
        insta::assert_snapshot!(name.as_str(), json);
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
         regenerate with: UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core exported"
    );
}

/// Every fixture parses back into a `ViewModel` (what the shells do).
#[test]
fn fixtures_round_trip() {
    for (name, json) in cases() {
        let vm: crate::ViewModel =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(serde_json::to_string_pretty(&vm).unwrap(), json, "{name}");
    }
}
