//! Every dialog kind as the GUI draws it (a modal over the window) and
//! answers it: the date picker (quick dates, the month grid, a typed date,
//! no date), list dialogs (the project picker with its filter, the action
//! menu, assignees, "Move to…"), the repeat-rule editor, the project form
//! and confirmations, by mouse and by keys.

mod support;

use gpui::TestAppContext;
use iwilldo_core::{
    CommandId, Event,
    event::{DialogEvent, PlanMode, PointerEvent, Source},
    view_model::{DialogVm, RowKind},
};
use iwilldo_desktop::Pane;
use support::{seed::date, *};

fn dialog(h: &Harness) -> Option<DialogVm> {
    h.vm().dialog
}

fn set_field(h: &mut Harness, name: &str, text: &str) {
    let input = h
        .view
        .read_with(&h.cx, |v, _| v.form_input(name))
        .unwrap_or_else(|| panic!("no field {name}"));
    let text = text.to_owned();
    input.update_in(&mut h.cx, |state, window, cx| {
        state.set_value(text, window, cx);
    });
    h.settle();
}

#[gpui::test]
fn the_date_picker_schedules_by_click_grid_and_typing(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::TwoWeeks);
    h.click_row(Pane::Plan, "Call the plumber");
    // A quick date.
    h.keys("s");
    assert!(matches!(dialog(&h), Some(DialogVm::Date { .. })));
    h.click_button("date:Tomorrow");
    assert!(dialog(&h).is_none());
    assert_eq!(day(&h.vm(), &date(1)), ["Vacuum", "Call the plumber"]);
    // A day of the month grid (Monday first; the core's today is marked).
    // (Focus stays in the list a scheduled task leaves: click it again.)
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("s");
    let monday = h.button("day:2026-12-14");
    let tuesday = h.button("day:2026-12-15");
    assert!(left_of(monday, tuesday));
    h.click_button("day:2026-12-24");
    assert_eq!(day(&h.vm(), "2026-12-24"), ["Call the plumber"]);
    // Another month, then a typed date and Enter.
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("s");
    h.click_button("date:next-month");
    assert!(h.has_button("day:2027-01-15"));
    h.type_text("2026-12-26");
    h.keys("enter");
    assert_eq!(day(&h.vm(), "2026-12-26"), ["Call the plumber"]);
    // No date, then Escape leaves it alone.
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("s");
    h.click_button("date:clear");
    assert!(
        all_rows(&h.vm())
            .iter()
            .all(|r| r.title != "Call the plumber" || r.day.is_none())
    );
    h.click_row(Pane::Sources, "Inbox");
    h.click_row(Pane::Sources, "Buy milk");
    h.keys("s");
    h.keys("escape");
    assert!(dialog(&h).is_none());
    assert_eq!(
        h.events()
            .iter()
            .filter(|e| e.starts_with("Dialog(Date"))
            .count(),
        4
    );
}

#[gpui::test]
fn the_project_picker_filters_and_picks_by_keys(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Inbox");
    h.click_row(Pane::Sources, "Buy milk");
    h.keys("m");
    let Some(DialogVm::Choose { choices, .. }) = dialog(&h) else {
        panic!("the project picker");
    };
    assert!(choices.len() > 1);
    // Typing filters (one Filter per change); Down/Up move the highlight.
    h.type_text("web");
    let Some(DialogVm::Choose {
        filter, choices, ..
    }) = dialog(&h)
    else {
        panic!("still open");
    };
    assert_eq!(filter.as_deref(), Some("web"));
    assert_eq!(
        choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["Website"]
    );
    assert!(
        h.events()
            .contains(&debug(Event::Dialog(DialogEvent::Filter {
                text: "web".into()
            })))
    );
    h.keys("enter");
    assert!(dialog(&h).is_none());
    h.click_row(Pane::Sources, "Website");
    assert!(source_titles(&h.vm(), "Week").contains(&"Buy milk".to_owned()));
    // Down moves the highlight while the filter has the keys; a click
    // picks too.
    h.click_row(Pane::Sources, "Launch page");
    h.keys("m");
    h.keys("down");
    let Some(DialogVm::Choose { highlighted, .. }) = dialog(&h) else {
        panic!("open");
    };
    assert_eq!(highlighted, 1);
    h.keys("up");
    let Some(DialogVm::Choose { highlighted, .. }) = dialog(&h) else {
        panic!("open");
    };
    assert_eq!(highlighted, 0);
    h.click_button("choice:Inbox");
    assert!(dialog(&h).is_none());
    h.click_row(Pane::Sources, "Inbox");
    assert!(source_titles(&h.vm(), "Inbox").contains(&"Launch page".to_owned()));
}

#[gpui::test]
fn the_action_menu_by_click_and_by_keys(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("a");
    let Some(DialogVm::Choose { title, .. }) = dialog(&h) else {
        panic!("the action menu");
    };
    assert_eq!(title, "Call the plumber");
    // The menu is a modal: rows under it can't be clicked.
    h.click_button("choice:Stash task");
    assert!(dialog(&h).is_none());
    h.click_row(Pane::Sources, "Stash");
    assert!(source_titles(&h.vm(), "Stash").contains(&"Call the plumber".to_owned()));
    // Keys: j moves the highlight, Enter picks ("Mark as done" is second).
    h.click_row(Pane::Plan, "Prepare slides");
    h.keys("a");
    h.keys("j");
    h.keys("enter");
    assert!(is_done(&h.vm(), "Prepare slides"));
    // Another command key closes the menu and runs on its rows.
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("a");
    h.keys("t");
    assert!(dialog(&h).is_none());
    assert!(day(&h.vm(), &date(0)).contains(&"Vacuum".to_owned()));
}

/// The review's D3: a mouse path to the action menu. A right-click on a
/// row focuses it and opens the core's menu for it; on a row of the
/// selection, the selection's menu.
#[gpui::test]
fn a_right_click_opens_the_action_menu(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Plan, "Prepare slides");
    h.take_events();
    h.right_click_row(Pane::Plan, "Vacuum");
    let (vacuum, _) = h.row(Pane::Plan, "Vacuum");
    assert_eq!(
        h.events(),
        [
            debug(Event::Pointer(PointerEvent::Click {
                row: vacuum,
                modifiers: Default::default(),
            })),
            debug(Event::Command {
                command: CommandId::ActionMenu
            }),
        ]
    );
    let Some(DialogVm::Choose { title, .. }) = dialog(&h) else {
        panic!("the action menu");
    };
    assert_eq!(title, "Vacuum");
    // Its entries run on the row it was opened for.
    h.click_button("choice:Schedule today");
    assert!(dialog(&h).is_none());
    assert!(day(&h.vm(), &date(0)).contains(&"Vacuum".to_owned()));
    // A row of the selection: the selection's menu, the selection kept.
    h.click_row(Pane::Plan, "Call the plumber");
    let (_, slides) = h.row(Pane::Plan, "Prepare slides");
    h.click_with(slides.center(), gpui::Modifiers::control());
    assert_eq!(h.vm().selection.count, 2);
    h.take_events();
    h.right_click_row(Pane::Plan, "Prepare slides");
    assert_eq!(
        h.events(),
        [debug(Event::Command {
            command: CommandId::ActionMenu
        })]
    );
    let Some(DialogVm::Choose { title, .. }) = dialog(&h) else {
        panic!("the selection's menu");
    };
    assert_ne!(title, "Prepare slides");
    assert_eq!(h.vm().selection.count, 2);
    h.keys("escape");
    // The trash's rows report the same gesture (the core decides: today it
    // keeps the trash to its own commands, so the rows' Restore and Delete
    // forever buttons are the mouse path there).
    h.keys("escape");
    h.keys("g t");
    h.take_events();
    h.right_click_row(Pane::Overlay, "Old idea");
    let (old, _) = h.row(Pane::Overlay, "Old idea");
    assert_eq!(
        h.events(),
        [
            debug(Event::Pointer(PointerEvent::Click {
                row: old,
                modifiers: Default::default(),
            })),
            debug(Event::Command {
                command: CommandId::ActionMenu
            }),
        ]
    );
}

#[gpui::test]
fn assigning_in_a_shared_space(cx: &mut TestAppContext) {
    let mut h = Harness::shared(cx);
    h.click_row(Pane::Plan, "Prepare slides");
    h.keys("@");
    let Some(DialogVm::Choose { choices, .. }) = dialog(&h) else {
        panic!("the assignee list");
    };
    assert_eq!(
        choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
        ["Anyone", "Idan", "Noa"]
    );
    h.click_button("choice:Noa");
    let slides = all_rows(&h.vm())
        .into_iter()
        .find(|r| r.title == "Prepare slides")
        .unwrap()
        .clone();
    assert_eq!(slides.assignee.map(|c| c.label).as_deref(), Some("Noa"));
}

#[gpui::test]
fn the_rule_editor_converts_a_task_to_a_template(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    h.click_row(Pane::Sources, "Paint the fence");
    h.keys("T");
    let Some(DialogVm::Rule { title, .. }) = dialog(&h) else {
        panic!("the rule editor");
    };
    assert_eq!(title, "Convert to template");
    h.click_button("rule:freq:weekly");
    h.click_button("rule:day:mon");
    h.click_button("rule:day:thu");
    h.click_button("rule:interval:+");
    // Enter answers the dialog (no field has the focus).
    h.keys("enter");
    assert!(dialog(&h).is_none(), "{:?}", dialog(&h));
    let fence = all_rows(&h.vm())
        .into_iter()
        .find(|r| r.title == "Paint the fence")
        .unwrap()
        .clone();
    assert_eq!(fence.kind, RowKind::Template);
    let rule = h
        .events()
        .into_iter()
        .find(|e| e.starts_with("Dialog(Rule"))
        .expect("the rule was sent");
    assert!(
        rule.contains("Weekly") && rule.contains("interval: 2"),
        "{rule}"
    );
    assert!(rule.contains("weekdays: [0, 3]"), "{rule}");
}

#[gpui::test]
fn a_refused_rule_keeps_the_editor_open_with_the_error(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    h.click_row(Pane::Sources, "Paint the fence");
    h.keys("T");
    // Until no date: the core refuses it.
    h.click_button("rule:end:until");
    h.click_button("dialog:ok");
    let Some(DialogVm::Rule { error, .. }) = dialog(&h) else {
        panic!("still open");
    };
    assert!(error.is_some());
    // A date in the field, then Save.
    set_field(&mut h, "until", "2027-03-01");
    h.click_button("dialog:ok");
    assert!(dialog(&h).is_none(), "{:?}", dialog(&h));
    // Cancel closes another one unchanged.
    h.click_row(Pane::Sources, "Fix the sink");
    h.keys("T");
    h.click_button("dialog:cancel");
    assert!(dialog(&h).is_none());
}

#[gpui::test]
fn the_project_form_edits_a_project(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    h.keys("a");
    h.click_button("choice:Edit project…");
    let Some(DialogVm::Project { form, .. }) = dialog(&h) else {
        panic!("the project form: {:?}", dialog(&h));
    };
    assert_eq!(form.title, "Home");
    set_field(&mut h, "title", "House");
    h.click_button("project:color:blue");
    // Enter in a field saves.
    h.keys("enter");
    assert!(dialog(&h).is_none(), "{:?}", dialog(&h));
    let house = h
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "House")
        .cloned()
        .expect("renamed");
    assert_eq!(house.color.as_deref(), Some("blue"));
    assert_eq!(house.icon, "🏠");
}

/// docs/desktop.md's contract request 2, now `ChoiceVm.id`: a project's
/// default assignee is any member, and unset is "Anyone" (review X3).
#[gpui::test]
fn the_project_form_picks_any_member(cx: &mut TestAppContext) {
    let mut h = Harness::shared(cx);
    let form = |h: &mut Harness| {
        h.right_click_row(Pane::Sources, "Home");
        h.click_button("choice:Edit project…");
        match dialog(h) {
            Some(DialogVm::Project { form, .. }) => form,
            other => panic!("the project form: {other:?}"),
        }
    };
    assert_eq!(form(&mut h).default_assignee, "");
    assert!(h.has_button("project:assignee:Anyone"));
    h.click_button("project:assignee:Noa");
    h.click_button("dialog:ok");
    assert!(dialog(&h).is_none(), "{:?}", dialog(&h));
    let partner = iwilldo_core::testing::partner_id().to_string();
    assert_eq!(form(&mut h).default_assignee, partner);
    // Back to Anyone.
    h.click_button("project:assignee:Anyone");
    h.click_button("dialog:ok");
    assert_eq!(form(&mut h).default_assignee, "");
}

/// The date picker shows the core's error for a typed date it couldn't
/// read, and stays open.
#[gpui::test]
fn a_typed_date_that_does_not_read_shows_the_error(cx: &mut TestAppContext) {
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("s");
    assert!(!h.has_button("date:error"));
    set_field(&mut h, "date", "2026-13-01");
    let at = h.input("date").center();
    h.click(at);
    h.keys("enter");
    let Some(DialogVm::Date { error, .. }) = dialog(&h) else {
        panic!("the date picker stays open: {:?}", dialog(&h));
    };
    assert!(error.is_some());
    assert!(h.has_button("date:error"));
}

#[gpui::test]
fn confirmations_answer_by_enter_click_and_escape(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Website");
    h.keys("d");
    let Some(DialogVm::Confirm { destructive, .. }) = dialog(&h) else {
        panic!("a confirmation: {:?}", dialog(&h));
    };
    assert!(destructive);
    h.keys("escape");
    assert!(dialog(&h).is_none());
    assert!(h.has_row(Pane::Sources, "Website"));
    h.keys("d");
    h.keys("enter");
    assert!(dialog(&h).is_none());
    assert!(!h.has_row(Pane::Sources, "Website"));
    // A click on the confirm button.
    h.click_row(Pane::Sources, "Side project");
    h.keys("d");
    h.click_button("dialog:ok");
    assert!(!h.has_row(Pane::Sources, "Side project"));
    assert_eq!(h.vm().sources.selected, Source::Inbox);
}

#[gpui::test]
fn tree_nodes_move_through_move_to(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Website");
    h.keys("m");
    let Some(DialogVm::Choose { title, choices, .. }) = dialog(&h) else {
        panic!("Move to…");
    };
    assert!(title.starts_with("Move"), "{title}");
    let top = choices[0].label.clone();
    h.click_button(&format!("choice:{top}"));
    let website = h
        .vm()
        .sources
        .entries
        .iter()
        .find(|e| e.title == "Website")
        .cloned()
        .unwrap();
    assert_eq!(website.depth, 0);
}
