//! Every screen of the GUI, driven headlessly through gpui's real event
//! dispatch against the real core: the panes, the plan, the detail, the
//! editors and the chrome. Dialogs, overlays and drags have their own
//! suites (`dialogs.rs`, `overlays.rs`, `drags.rs`).

mod support;

use gpui::{Modifiers, TestAppContext};
use iwilldo_core::{
    CommandId, Event,
    event::{EditEvent, ListRef, PlanMode, PointerEvent, Source},
    view_model::OverlayVm,
};
use iwilldo_desktop::{LineMode, Pane};
use support::*;

#[gpui::test]
fn the_panes_are_sources_plan_detail_left_to_right(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let layout = h.layout();
    // The sources pane: Today, Inbox, Stash, then the tree, then Today's
    // lists (overdue + today).
    for entry in [
        "Today",
        "Inbox",
        "Stash",
        "Areas",
        "Home",
        "Work",
        "Side project",
        "Website",
    ] {
        assert!(h.has_row(Pane::Sources, entry), "{entry}");
    }
    let tree = layout.list(Pane::Sources, &ListRef::Tree).unwrap().bounds;
    let overdue = layout
        .list(Pane::Sources, &ListRef::Overdue)
        .unwrap()
        .bounds;
    assert!(
        above(tree, overdue),
        "the tree above the selected source's lists"
    );
    // The plan: two rows of seven days, Monday first.
    let days: Vec<_> = layout
        .lists
        .iter()
        .filter(|l| l.pane == Pane::Plan)
        .collect();
    assert_eq!(days.len(), 14);
    let monday = days[0].bounds;
    let tuesday = days[1].bounds;
    let next_monday = days[7].bounds;
    assert!(left_of(monday, tuesday));
    assert!(above(monday, next_monday));
    assert!(left_of(tree, monday), "sources left of the plan");
    // Today's plan column shows today's tasks; the overdue sink in the
    // sources pane.
    assert_eq!(
        day(&h.vm(), &support::seed::date(0)),
        ["Call the plumber", "Prepare slides"]
    );
    let (_, sink) = h.row(Pane::Sources, "Fix the sink");
    assert!(overdue.contains(&sink.center()));
    // The detail pane opens right of the plan.
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("v");
    assert!(h.vm().layout.detail_visible);
    let layout = h.layout();
    let checklist = layout
        .list(
            Pane::Detail,
            &ListRef::Checklist {
                parent: h.week.vacuum.to_string(),
            },
        )
        .expect("the detail's checklist")
        .bounds;
    let sunday = layout
        .lists
        .iter()
        .filter(|l| l.pane == Pane::Plan)
        .nth(6)
        .unwrap()
        .bounds;
    assert!(left_of(sunday, checklist), "the detail right of the plan");
    assert!(h.has_row(Pane::Detail, "Bedroom"));
}

#[gpui::test]
fn source_entries_select_their_source(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Inbox");
    assert_eq!(h.vm().sources.selected, Source::Inbox);
    assert_eq!(
        source_titles(&h.vm(), "Inbox"),
        ["Buy milk", "Call the plumber", "Read *Dune*"]
    );
    assert!(h.has_row(Pane::Sources, "Buy milk"));
    h.click_row(Pane::Sources, "Stash");
    assert_eq!(h.vm().sources.selected, Source::Stash);
    assert!(h.has_row(Pane::Sources, "Review PR #42"));
    // A project lists one list per section, with its headers.
    h.click_row(Pane::Sources, "Home");
    let home = h.week.home.to_string();
    assert_eq!(h.vm().sources.selected, Source::Project { id: home });
    let layout = h.layout();
    let week = layout
        .list(
            Pane::Sources,
            &ListRef::Section {
                id: h.week.home_week.to_string(),
            },
        )
        .unwrap()
        .bounds;
    let month = layout
        .list(
            Pane::Sources,
            &ListRef::Section {
                id: h.week.home_month.to_string(),
            },
        )
        .unwrap()
        .bounds;
    assert!(above(week, month));
    assert!(h.has_row(Pane::Sources, "Paint the fence"));
    // The `\` key toggles the stash too (the core's command).
    h.keys("\\");
    assert_eq!(h.vm().sources.selected, Source::Stash);
}

#[gpui::test]
fn chevrons_and_double_clicks_fold_the_tree(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let chevron = h.chevron("Areas");
    h.click(chevron.center());
    assert!(!h.has_row(Pane::Sources, "Home"), "Areas folded");
    assert_eq!(
        h.events(),
        [debug(Event::Pointer(PointerEvent::ToggleExpanded {
            id: h.week.areas.to_string()
        }))]
    );
    // A double click on a folder toggles it back (Activate).
    let (_, areas) = h.row(Pane::Sources, "Areas");
    h.double_click(areas.center());
    assert!(h.has_row(Pane::Sources, "Home"), "Areas unfolded");
    // A project with children folds too.
    let chevron = h.chevron("Side project");
    h.click(chevron.center());
    assert!(!h.has_row(Pane::Sources, "Website"));
}

#[gpui::test]
fn done_tasks_fold_under_their_section(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    assert!(h.has_row(Pane::Sources, "Water the plants"));
    let fold = format!("fold:{}", h.week.home_week);
    h.click_button(&fold);
    assert!(!h.has_row(Pane::Sources, "Water the plants"), "folded");
    assert!(
        h.vm()
            .sources
            .lists
            .iter()
            .any(|l| l.done_folded && !l.done.is_empty())
    );
    h.click_button(&fold);
    assert!(h.has_row(Pane::Sources, "Water the plants"), "unfolded");
}

/// docs/desktop.md's contract request 4, now `CommandId::ToggleDoneFold`:
/// the keyboard folds a section's done tasks too (`D`, from the keymap).
#[gpui::test]
fn a_key_folds_the_focused_section_s_done_tasks(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Home");
    h.click_row(Pane::Sources, "Vacuum");
    h.keys("D");
    assert!(!h.has_row(Pane::Sources, "Water the plants"), "folded");
    h.keys("D");
    assert!(h.has_row(Pane::Sources, "Water the plants"), "unfolded");
}

#[gpui::test]
fn the_plan_moves_by_week_and_switches_to_today(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    assert_eq!(h.vm().plan.title, "14 – 27 Dec 2026");
    h.click_button("next-week");
    assert_eq!(h.vm().plan.title, "21 Dec 2026 – 3 Jan 2027");
    h.keys("]");
    assert_eq!(h.vm().plan.title, "28 Dec 2026 – 10 Jan 2027");
    h.click_button("this-week");
    assert_eq!(h.vm().plan.title, "14 – 27 Dec 2026");
    h.click_button("prev-week");
    h.keys(".");
    assert_eq!(h.vm().plan.title, "14 – 27 Dec 2026");
    // Today mode: one column, wider rows with whole chips.
    h.click_button("plan-mode:today");
    assert_eq!(h.vm().plan.mode, PlanMode::Today);
    let days = h
        .layout()
        .lists
        .iter()
        .filter(|l| l.pane == Pane::Plan)
        .count();
    assert_eq!(days, 1);
    h.keys("w");
    assert_eq!(h.vm().plan.mode, PlanMode::TwoWeeks);
    assert_eq!(
        h.events()
            .into_iter()
            .filter(|e| e.starts_with("Command"))
            .count(),
        7
    );
}

#[gpui::test]
fn panes_toggle_from_the_toolbar_and_keys(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_button("toggle-sources");
    assert!(!h.vm().layout.sources_visible);
    assert!(!h.has_row(Pane::Sources, "Inbox"));
    h.keys("P");
    assert!(h.vm().layout.sources_visible);
    h.click_button("zen");
    assert!(h.vm().layout.zen);
    assert!(!h.has_row(Pane::Sources, "Inbox"), "zen hides the sources");
    h.keys("z");
    assert!(!h.vm().layout.zen);
    h.click_row(Pane::Plan, "Vacuum");
    h.click_button("toggle-detail");
    assert!(h.vm().layout.detail_visible);
    assert!(h.has_row(Pane::Detail, "Hallway"));
}

#[gpui::test]
fn keys_move_focus_and_the_task(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let today = support::seed::date(0);
    let tomorrow = support::seed::date(1);
    h.keys("j");
    assert_eq!(focused(&h.vm()).as_deref(), Some("Call the plumber"));
    h.keys("j");
    assert_eq!(focused(&h.vm()).as_deref(), Some("Prepare slides"));
    // Ctrl-k reorders within the day, Ctrl-l moves to tomorrow.
    h.keys("ctrl-k");
    assert_eq!(day(&h.vm(), &today), ["Prepare slides", "Call the plumber"]);
    h.keys("ctrl-l");
    assert_eq!(day(&h.vm(), &tomorrow), ["Prepare slides", "Vacuum"]);
    // The view follows: the row is painted in tomorrow's column, focused.
    let layout = h.layout();
    let column = layout
        .list(Pane::Plan, &ListRef::Day { date: tomorrow })
        .unwrap()
        .bounds;
    let (_, slides) = h.row(Pane::Plan, "Prepare slides");
    assert!(column.contains(&slides.center()));
    assert_eq!(focused(&h.view_vm()).as_deref(), Some("Prepare slides"));
    // Nature, done, undo, redo.
    h.keys("1");
    assert!(
        h.vm()
            .plan
            .days
            .iter()
            .flat_map(|d| &d.list.rows)
            .any(|r| r.title == "Prepare slides"
                && r.nature == iwilldo_core::view_model::NatureVm::Red)
    );
    h.keys("space");
    assert!(is_done(&h.vm(), "Prepare slides"));
    h.keys("ctrl-z");
    assert!(!is_done(&h.vm(), "Prepare slides"));
    h.keys("ctrl-shift-z");
    assert!(is_done(&h.vm(), "Prepare slides"));
    h.keys("u");
    assert!(!is_done(&h.vm(), "Prepare slides"));
    h.keys("ctrl-r");
    assert!(is_done(&h.vm(), "Prepare slides"));
}

#[gpui::test]
fn clicks_select_ranges_and_toggles_and_bulk_actions_apply(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Sources, "Inbox");
    h.click_row(Pane::Sources, "Buy milk");
    let (_, dune) = h.row(Pane::Sources, "Read *Dune*");
    h.click_with(dune.center(), Modifiers::shift());
    assert_eq!(
        selected(&h.vm()),
        ["Buy milk", "Call the plumber", "Read *Dune*"]
    );
    let (_, plumber) = h.row(Pane::Sources, "Call the plumber");
    h.click_with(plumber.center(), Modifiers::control());
    assert_eq!(selected(&h.vm()), ["Buy milk", "Read *Dune*"]);
    assert_eq!(h.vm().selection.label, "2 selected");
    // The bulk bar offers the selection's actions.
    h.click_button("bulk:schedule_today");
    let today = day(&h.vm(), &support::seed::date(0));
    assert!(
        today.contains(&"Buy milk".to_owned()) && today.contains(&"Read *Dune*".to_owned()),
        "{today:?}"
    );
    // J / K extend the selection from the focus (the core's commands).
    h.keys("escape");
    h.click_row(Pane::Sources, "Buy milk");
    h.keys("J J");
    assert_eq!(selected(&h.vm()).len(), 3);
    h.keys("K");
    assert_eq!(selected(&h.vm()).len(), 2);
    // Clearing from the bar.
    h.click_button("clear-selection");
    assert!(selected(&h.vm()).is_empty());
}

/// The review's D5: the detail sets the nature with a click (Must do, Nice
/// to do, none), as `1`/`2`/`3` would.
#[gpui::test]
fn the_detail_sets_the_nature(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("v");
    let nature = |h: &Harness| h.vm().detail.map(|d| d.nature);
    use iwilldo_core::view_model::NatureVm;
    assert_eq!(nature(&h), Some(NatureVm::Unknown));
    h.click_button("detail:nature:red");
    assert_eq!(nature(&h), Some(NatureVm::Red));
    h.click_button("detail:nature:green");
    assert_eq!(nature(&h), Some(NatureVm::Green));
    h.click_button("detail:nature:none");
    assert_eq!(nature(&h), Some(NatureVm::Unknown));
    assert_eq!(focused(&h.vm()).as_deref(), Some("Vacuum"));
}

/// The review's D6: "roll overdue to today" is one click, on the Overdue
/// group's header.
#[gpui::test]
fn the_overdue_header_rolls_overdue_to_today(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    assert_eq!(source_titles(&h.vm(), "Overdue"), ["Fix the sink"]);
    h.take_events();
    h.click_button("roll-overdue");
    assert_eq!(
        h.events(),
        [debug(Event::Command {
            command: CommandId::RollOverdue
        })]
    );
    assert!(source_titles(&h.vm(), "Overdue").is_empty());
    assert!(day(&h.vm(), &support::seed::date(0)).contains(&"Fix the sink".to_owned()));
    assert!(!h.has_button("roll-overdue"), "no overdue group, no button");
}

/// The review's D16: the plan's mode is a two-way switch, and the week
/// navigation shows only in the two-week grid.
#[gpui::test]
fn the_plan_mode_is_a_switch_and_today_has_no_weeks(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    for name in [
        "plan-mode:two-weeks",
        "plan-mode:today",
        "prev-week",
        "this-week",
        "next-week",
    ] {
        assert!(h.has_button(name), "{name}");
    }
    // The pressed half does nothing.
    h.take_events();
    h.click_button("plan-mode:two-weeks");
    assert!(h.events().is_empty());
    h.click_button("plan-mode:today");
    assert_eq!(h.vm().plan.mode, PlanMode::Today);
    for name in ["prev-week", "this-week", "next-week"] {
        assert!(!h.has_button(name), "{name} in Today mode");
    }
    h.click_button("plan-mode:two-weeks");
    assert_eq!(h.vm().plan.mode, PlanMode::TwoWeeks);
}

#[gpui::test]
fn the_toast_offers_undo(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("r");
    assert!(!day(&h.vm(), &support::seed::date(0)).contains(&"Call the plumber".to_owned()));
    let toast = h.vm().toast.expect("a toast");
    assert!(toast.undo, "{toast:?}");
    h.click_button("toast:undo");
    assert!(day(&h.vm(), &support::seed::date(0)).contains(&"Call the plumber".to_owned()));
}

#[gpui::test]
fn copy_puts_titles_on_the_clipboard(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Plan, "Call the plumber");
    let (_, slides) = h.row(Pane::Plan, "Prepare slides");
    h.click_with(slides.center(), Modifiers::shift());
    h.keys("ctrl-c");
    assert_eq!(
        h.clipboard().as_deref(),
        Some("Call the plumber\nPrepare slides")
    );
    assert_eq!(h.vm().selection.clipboard.as_deref(), Some("2 copied"));
    // Cut and paste move them to the stash.
    h.keys("ctrl-x");
    h.click_row(Pane::Sources, "Stash");
    h.click_row(Pane::Sources, "Read *Dune*");
    h.keys("ctrl-v");
    let stash = source_titles(&h.vm(), "Stash");
    assert!(stash.contains(&"Call the plumber".to_owned()), "{stash:?}");
}

#[gpui::test]
fn the_line_edits_titles_and_creates_tasks(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("i");
    assert!(matches!(
        h.view.read_with(&h.cx, |v, _| v.line().clone()),
        LineMode::Editor(..)
    ));
    assert_eq!(h.line_text(), "Call the plumber");
    h.type_text(" back");
    h.keys("enter");
    assert!(day(&h.vm(), &support::seed::date(0)).contains(&"Call the plumber back".to_owned()));
    // An empty title is refused, and the error shows by the line.
    h.keys("i");
    h.view.update_in(&mut h.cx, |v, window, cx| {
        v.input()
            .update(cx, |input, cx| input.set_value("", window, cx));
    });
    h.keys("enter");
    assert_eq!(
        h.vm().editing.and_then(|e| e.error).as_deref(),
        Some("Title can't be empty")
    );
    h.keys("escape");
    assert_eq!(
        h.view.read_with(&h.cx, |v, _| v.line().clone()),
        LineMode::Capture
    );
    // `o` opens a new task next to the focus, in its day.
    h.keys("o");
    h.type_text("Buy bread");
    h.keys("enter");
    assert!(day(&h.vm(), &support::seed::date(0)).contains(&"Buy bread".to_owned()));
    let events = h.events();
    assert!(events.contains(&debug(Event::Edit(EditEvent::Submit {
        text: "Buy bread".into()
    }))));
}

/// The review's D4: the editor is the top line, so a new row's place is
/// marked where it goes: a ghost row right below its anchor (`o`) or above
/// it (`O`, `EditingVm.above`), once, in the pane the anchor is focused in.
#[gpui::test]
fn a_new_row_s_place_is_marked_where_it_goes(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    let ghosts = |h: &mut Harness| {
        h.layout()
            .buttons
            .iter()
            .filter(|b| b.name == "edit:ghost")
            .map(|b| b.bounds)
            .collect::<Vec<_>>()
    };
    assert!(ghosts(&mut h).is_empty());
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("o");
    let ghost = ghosts(&mut h);
    assert_eq!(ghost.len(), 1, "one mark, though the row shows twice");
    let (_, anchor) = h.row(Pane::Plan, "Call the plumber");
    let (_, next) = h.row(Pane::Plan, "Prepare slides");
    assert!(
        above(anchor, ghost[0]) && above(ghost[0], next),
        "{ghost:?}"
    );
    assert!(ghost[0].top() - anchor.bottom() < gpui::px(4.));
    h.keys("escape");
    assert!(ghosts(&mut h).is_empty());
    // `O`: above its anchor, and the task lands there.
    h.click_row(Pane::Plan, "Prepare slides");
    h.keys("O");
    let ghost = ghosts(&mut h);
    let (_, anchor) = h.row(Pane::Plan, "Prepare slides");
    let (_, before) = h.row(Pane::Plan, "Call the plumber");
    assert!(
        above(before, ghost[0]) && above(ghost[0], anchor),
        "{ghost:?}"
    );
    h.type_text("Water the ferns");
    h.keys("enter");
    assert_eq!(
        day(&h.vm(), &support::seed::date(0)),
        ["Call the plumber", "Water the ferns", "Prepare slides"]
    );
}

#[gpui::test]
fn quick_add_in_the_window_previews_the_capture(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.keys("ctrl-a");
    assert!(matches!(
        h.view.read_with(&h.cx, |v, _| v.line().clone()),
        LineMode::Editor(iwilldo_core::view_model::EditKind::Capture, _)
    ));
    h.type_text("Call mum @tomorrow");
    let Some(iwilldo_core::view_model::DialogVm::Capture { preview }) = h.vm().dialog else {
        panic!("a preview");
    };
    assert!(preview.iter().any(|l| l == "On: Tomorrow"), "{preview:?}");
    // The review's D2: the preview hung under the panes, which covered
    // it. It is on top: it lies over the sources pane, and a click on it
    // doesn't reach the source entry under it.
    let preview = h.button("capture-preview");
    let (_, inbox) = h.row(Pane::Sources, "Inbox");
    let over = gpui::point(inbox.center().x, inbox.center().y);
    assert!(preview.contains(&over), "{preview:?} covers {inbox:?}");
    h.take_events();
    h.click(over);
    assert_eq!(
        h.events(),
        Vec::<String>::new(),
        "the click stays on the preview"
    );
    assert_ne!(h.vm().sources.selected, Source::Inbox);
    h.keys("enter");
    assert!(day(&h.vm(), &support::seed::date(1)).contains(&"Call mum".to_owned()));
}

#[gpui::test]
fn the_detail_edits_its_task(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_row(Pane::Plan, "Vacuum");
    h.keys("v");
    // Its checklist: a checkbox toggles an item, `c` adds one.
    let bedroom = h.toggle(Pane::Detail, "Bedroom");
    h.click(bedroom.center());
    assert!(is_done(&h.vm(), "Bedroom"));
    h.click_button("detail:add_checklist_item");
    h.type_text("Kitchen");
    h.keys("enter");
    assert!(h.has_row(Pane::Detail, "Kitchen"));
    // Enter chains to the next item; Escape ends the chain.
    assert_eq!(
        h.vm().editing.map(|e| e.kind),
        Some(iwilldo_core::view_model::EditKind::NewChecklistItem)
    );
    h.type_text("Garage");
    h.keys("enter");
    assert!(h.has_row(Pane::Detail, "Garage"));
    h.keys("escape");
    assert!(h.vm().editing.is_none());
    assert!(h.vm().layout.detail_visible);
    // The description editor: a modal text area; Ctrl-Enter saves.
    h.click_button("description");
    let editor = h
        .view
        .read_with(&h.cx, |v, _| v.description_editor())
        .expect("the description editor");
    editor.update_in(&mut h.cx, |state, window, cx| {
        state.set_value("Under the **sofa** too", window, cx);
    });
    h.keys("ctrl-enter");
    assert_eq!(
        h.vm().detail.map(|d| d.description).as_deref(),
        Some("Under the **sofa** too")
    );
    assert!(
        h.view
            .read_with(&h.cx, |v, _| v.description_editor())
            .is_none()
    );
    // The done checkbox and the actions.
    h.click_button("detail:toggle");
    assert!(h.vm().detail.unwrap().done);
    h.click_button("detail:schedule_today");
    assert!(
        day(&h.vm(), &support::seed::date(0)).contains(&"Vacuum".to_owned())
            || is_done(&h.vm(), "Vacuum")
    );
}

#[gpui::test]
fn yours_and_all_and_member_chips_in_a_shared_space(cx: &mut TestAppContext) {
    let mut h = Harness::shared(cx);
    let vm = h.vm();
    assert!(vm.space.as_ref().unwrap().shared);
    let plumber = all_rows(&vm)
        .into_iter()
        .find(|r| r.title == "Call the plumber")
        .unwrap()
        .clone();
    assert_eq!(
        plumber.assignee.as_ref().map(|c| c.short.as_str()),
        Some("N")
    );
    assert!(h.has_button("yours"));
    h.click_button("yours");
    assert!(h.vm().space.unwrap().yours_only);
    // The partner's plumber task is gone from the plan; the user's slides
    // stay.
    let today = day(&h.vm(), &support::seed::date(0));
    assert!(!today.contains(&"Call the plumber".to_owned()), "{today:?}");
    assert!(today.contains(&"Prepare slides".to_owned()));
    h.keys("Y");
    assert!(!h.vm().space.unwrap().yours_only);
}

/// The review's D1: plan titles were cut to a few characters (chips on the
/// same line, a fixed row height). In the two-week grid a title wraps over
/// its column and the chips go on a line under it; elsewhere a row stays
/// one line.
#[gpui::test]
fn plan_titles_wrap_and_their_chips_go_under_them(cx: &mut TestAppContext) {
    let mut h = Harness::shared(cx);
    let one_line = h.row(Pane::Sources, "Call the plumber").1.size.height;
    assert_eq!(one_line, gpui::px(24.), "a sources row is one line");
    let (_, plan) = h.row(Pane::Plan, "Call the plumber");
    let column = h.day_column(0).bounds;
    // The title over the column's width, the assignee chip under it.
    assert!(plan.size.height > one_line, "{plan:?}");
    assert!(
        plan.size.width > column.size.width - gpui::px(16.),
        "{plan:?} in {column:?}"
    );
    // The detail narrows the columns: the markers and chips then take a
    // line of their own and the title the whole width under them.
    h.click_row(Pane::Plan, "Prepare slides");
    h.keys("v");
    assert!(h.vm().layout.detail_visible);
    let column = h.day_column(0).bounds;
    assert!(column.size.width < gpui::px(130.), "{column:?}");
    for title in ["Prepare slides", "Call the plumber"] {
        let (_, row) = h.row(Pane::Plan, title);
        assert!(row.size.height >= gpui::px(2. * 18.), "{title}: {row:?}");
        assert!(
            row.size.width > column.size.width - gpui::px(8.),
            "{title}: {row:?} in {column:?}"
        );
    }
}

#[gpui::test]
fn the_system_theme_and_settings_switch_dark_and_light(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    assert!(!h.vm().theme.dark);
    h.keys("g s");
    h.click_button("settings:theme:dark");
    assert!(h.vm().theme.dark);
    let mode = h.cx.update(|_, cx| gpui_component::Theme::global(cx).mode);
    assert!(mode.is_dark(), "the view follows ThemeVm.dark");
    h.click_button("settings:theme:system");
    assert!(!h.vm().theme.dark);
    // The window's appearance is the system's: the view reports it.
    h.core
        .core
        .borrow_mut()
        .send(Event::App(iwilldo_core::event::AppEvent::SystemTheme {
            dark: true,
        }));
    h.settle();
    assert!(h.vm().theme.dark);
}

#[gpui::test]
fn keys_still_reach_the_panes_after_a_toolbar_click(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_button("next-week");
    h.click_button("this-week");
    h.keys("j");
    assert_eq!(focused(&h.vm()).as_deref(), Some("Call the plumber"));
    // Search and back: the panes have the keys again.
    h.keys("/");
    assert!(matches!(h.vm().overlay, Some(OverlayVm::Search { .. })));
    h.keys("escape");
    assert!(h.vm().overlay.is_none());
    h.keys("j");
    assert_eq!(
        h.events().last().map(String::as_str),
        Some(
            debug(Event::Command {
                command: CommandId::FocusDown
            })
            .as_str()
        )
    );
}
