//! Pointer gestures, navigation events and mobile select mode.

use super::*;
use crate::event::{DropAt, Edge, Modifiers, NavEvent, PointerEvent, Source};
use crate::ui::state::Pane;

fn click(fake: &mut Fake, row: RowRef, range: bool, toggle: bool) {
    fake.send(Event::Pointer(PointerEvent::Click {
        row,
        modifiers: Modifiers { range, toggle },
    }));
}

fn drop_on(fake: &mut Fake, rows: Vec<RowRef>, at: DropAt) {
    fake.send(Event::Pointer(PointerEvent::Drop { rows, at }));
}

#[test]
fn clicks_focus_range_and_toggle() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    click(&mut fake, day_row(today, s.plumber), false, false);
    assert_eq!(fake.ui.focus.as_ref().unwrap().pane, Pane::Plan);
    click(&mut fake, day_row(today, s.expenses), true, false);
    assert_eq!(fake.ui.selection.len(), 3);
    click(&mut fake, day_row(today, s.slides), false, true);
    assert_eq!(
        fake.ui.selection,
        vec![day_row(today, s.plumber), day_row(today, s.expenses)]
    );
    // a plain click clears it
    click(&mut fake, day_row(today, s.slides), false, false);
    assert!(fake.ui.selection.is_empty());
    // a first Ctrl-click keeps the focused row
    click(&mut fake, day_row(today, s.plumber), false, true);
    assert_eq!(fake.ui.selection.len(), 2);
    // clicking a source entry selects it
    click(&mut fake, tree_row(Item::Project(s.work)), false, false);
    assert_eq!(
        fake.view().sources.selected,
        Source::Project {
            id: s.work.to_string()
        }
    );
}

#[test]
fn drops_follow_the_forks_rules_with_one_undo_entry() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.source(Source::Stash);
    // a stash row dropped on a day row leaves the stash
    drop_on(
        &mut fake,
        vec![stash_row(s.dune)],
        DropAt::Row {
            row: day_row(today, s.slides),
            edge: Edge::Bottom,
        },
    );
    let dune = fake.task(s.dune);
    assert!(dune.stash.is_none());
    assert_eq!(
        iwilldo_domain::query::day_list(fake.space(), today).todo,
        vec![s.plumber, s.slides, s.dune]
    );
    assert_eq!(fake.undo.len(), 1);
    // a selection moves together, in display order
    drop_on(
        &mut fake,
        vec![day_row(today, s.dune), day_row(today, s.plumber)],
        DropAt::List {
            list: crate::event::ListRef::Day {
                date: today.add_days(1).to_string(),
            },
            edge: Edge::Top,
        },
    );
    assert_eq!(
        iwilldo_domain::query::day_list(fake.space(), today.add_days(1)).todo,
        vec![s.plumber, s.dune, s.vacuum]
    );
    assert_eq!(fake.undo.len(), 2);
    // rejected drops change nothing: a done task onto a day
    drop_on(
        &mut fake,
        vec![day_row(today, s.expenses)],
        DropAt::List {
            list: crate::event::ListRef::Day {
                date: today.add_days(2).to_string(),
            },
            edge: Edge::Top,
        },
    );
    assert_eq!(fake.undo.len(), 2);
    // a source entry is a target: the Stash entry stashes a day row
    drop_on(
        &mut fake,
        vec![day_row(today, s.slides)],
        DropAt::Row {
            row: tree_row(Item::Project(crate::ui::rows::stash_entry_id())),
            edge: Edge::Top,
        },
    );
    let slides = fake.task(s.slides);
    assert!(slides.stash.is_some() && slides.day.is_none());
    // and a project: its first section
    drop_on(
        &mut fake,
        vec![stash_row(s.slides)],
        DropAt::Project {
            id: s.home.to_string(),
            edge: Edge::Bottom,
        },
    );
    let slides = fake.task(s.slides);
    assert_eq!(slides.home.section, s.home_week);
    assert!(slides.stash.is_none());
}

#[test]
fn tree_nodes_drop_beside_or_into_folders() {
    let (w, s) = standard();
    let mut fake = w.host();
    drop_on(
        &mut fake,
        vec![tree_row(Item::Project(s.side))],
        DropAt::Row {
            row: tree_row(Item::Folder(s.areas)),
            edge: Edge::Bottom,
        },
    );
    let order: Vec<(Id, Option<Id>)> = iwilldo_domain::query::tree(fake.space())
        .iter()
        .map(|n| (n.id, n.parent))
        .collect();
    assert_eq!(order[1], (s.side, Some(s.areas)));
    drop_on(
        &mut fake,
        vec![tree_row(Item::Project(s.side))],
        DropAt::Row {
            row: tree_row(Item::Folder(s.areas)),
            edge: Edge::Top,
        },
    );
    let roots: Vec<Id> = iwilldo_domain::query::tree(fake.space())
        .iter()
        .filter(|n| n.parent.is_none())
        .map(|n| n.id)
        .collect();
    assert_eq!(roots, vec![s.side, s.areas]);
    // Move to… from the menu
    fake.focus_in(tree_row(Item::Project(s.website)), Pane::Sources);
    fake.command(crate::event::CommandId::MoveToProject);
    fake.send(Event::Dialog(crate::event::DialogEvent::Choose {
        index: 0,
    }));
    let website = iwilldo_domain::query::tree(fake.space())
        .into_iter()
        .find(|n| n.id == s.website)
        .unwrap();
    assert_eq!(website.parent, None);
}

#[test]
fn checkboxes_toggle_one_row_and_activate_opens_the_detail() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.send(Event::Pointer(PointerEvent::ToggleDone {
        row: day_row(today, s.slides),
    }));
    assert_eq!(fake.task(s.slides).state, iwilldo_domain::TaskState::Done);
    fake.send(Event::Pointer(PointerEvent::Activate {
        row: day_row(today.add_days(1), s.vacuum),
    }));
    let vm = fake.view();
    assert!(vm.layout.detail_visible);
    let detail = vm.detail.unwrap();
    assert_eq!(detail.title, "Vacuum");
    assert_eq!(detail.home, "Home › Week");
    assert_eq!(detail.day.as_deref(), Some("Tomorrow"));
    assert_eq!(detail.created, "Created 15 Dec");
    // the checklist's checkbox
    fake.send(Event::Pointer(PointerEvent::ToggleDone {
        row: row_ref(
            ListKey::Checklist(s.vacuum),
            Item::Checklist(s.vacuum_items[2]),
        ),
    }));
    assert!(fake.space().checklist[&s.vacuum_items[2]].done);
    // activating a checklist item edits it
    fake.send(Event::Pointer(PointerEvent::Activate {
        row: row_ref(
            ListKey::Checklist(s.vacuum),
            Item::Checklist(s.vacuum_items[1]),
        ),
    }));
    assert_eq!(fake.view().editing.unwrap().text, "Bedroom");
}

#[test]
fn mobile_select_mode_toggles_on_tap_and_back_unwinds() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.send(Event::Nav(NavEvent::SelectMode { on: true }));
    click(&mut fake, day_row(today, s.plumber), false, false);
    click(&mut fake, day_row(today, s.slides), false, false);
    let vm = fake.view();
    assert!(vm.layout.select_mode);
    assert_eq!(vm.selection.count, 2);
    assert!(
        vm.selection
            .actions
            .iter()
            .any(|a| a.label == "Schedule date")
    );
    click(&mut fake, day_row(today, s.plumber), false, false);
    assert_eq!(fake.view().selection.count, 1);
    // Back: leaves select mode
    fake.send(Event::Nav(NavEvent::Back));
    assert!(!fake.view().layout.select_mode && fake.ui.selection.is_empty());
    // OpenDetail pushes the detail; Back closes it
    fake.send(Event::Nav(NavEvent::OpenDetail {
        row: day_row(today, s.slides),
    }));
    assert_eq!(fake.view().detail.unwrap().title, "Prepare slides");
    fake.send(Event::Nav(NavEvent::Back));
    assert!(fake.view().detail.is_none());
    fake.send(Event::Nav(NavEvent::SetMobileTab {
        tab: crate::event::MobileTab::Sources,
    }));
    assert_eq!(
        fake.view().layout.mobile_tab,
        crate::event::MobileTab::Sources
    );
}

#[test]
fn nav_selects_sources_weeks_and_plan_modes() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Project {
            id: s.home.to_string(),
        },
    }));
    let vm = fake.view();
    let lists: Vec<(&str, &str)> = vm
        .sources
        .lists
        .iter()
        .map(|l| (l.title.as_str(), l.subtitle.as_str()))
        .collect();
    assert_eq!(
        lists,
        [("Week", "2 left"), ("Month", "1 left"), ("Ideas", "")]
    );
    fake.plan(crate::event::PlanMode::TwoWeeks);
    fake.send(Event::Nav(NavEvent::ShowWeek {
        date: "2027-01-07".to_owned(),
    }));
    assert_eq!(fake.view().plan.days[0].date, "2027-01-04");
    fake.send(Event::Nav(NavEvent::SetPlanMode {
        mode: crate::event::PlanMode::Today,
    }));
    assert_eq!(fake.view().plan.days.len(), 1);
    // an unknown project source falls back to the Inbox
    fake.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Project {
            id: Id::NIL.to_string(),
        },
    }));
    assert_eq!(fake.view().sources.selected, Source::Inbox);
}

#[test]
fn sections_fold_their_done_tasks() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    fake.send(Event::Pointer(PointerEvent::ToggleExpanded {
        id: s.home_week.to_string(),
    }));
    let vm = fake.view();
    let week = &vm.sources.lists[0];
    assert!(week.done_folded);
    assert_eq!(week.done.len(), 1);
    // folded done rows are out of the focus order of the one column
    fake.command(crate::event::CommandId::RotateSources);
    fake.focus_in(section_row(s.home_week, s.vacuum), Pane::Sources);
    fake.command(crate::event::CommandId::FocusDown);
    fake.command(crate::event::CommandId::FocusDown);
    assert_eq!(
        fake.focused(),
        Some(row_ref(
            ListKey::Section(s.home_month),
            Item::Task(
                iwilldo_domain::query::section_items(fake.space(), s.home_month).todo[0].id()
            )
        ))
    );
    assert_eq!(fake.prefs["ui.folded"], s.home_week.to_string());
}
