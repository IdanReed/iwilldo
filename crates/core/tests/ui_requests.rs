//! The shells' additive requests batched into F2 (C1, C2, C3, C4): member
//! ids and commands on choices, the date picker's error, copying a new
//! token, running a command on a row, draggable entries, the editor's side,
//! folding done tasks by key, and pasting with nothing focused.

mod ui_support;

use iwilldo_core::effects::PlatformOperation;
use iwilldo_core::event::{
    CommandId::*, DialogEvent, EditEvent, Event, ItemRef, ListRef, NavEvent, PlanMode,
    PointerEvent, RowRef, SettingsEvent, Source,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::DialogVm;
use iwilldo_domain::TaskState;
use ui_support::*;

#[test]
fn assignee_choices_carry_member_ids_and_menu_entries_their_command() {
    let (mut shell, w) = shared();
    shell.click(section_row(w.inbox, w.milk));
    shell.command(Assign);
    let Some(DialogVm::Choose { choices, .. }) = shell.vm().dialog else {
        panic!("the assignee list")
    };
    let ids: Vec<&str> = choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids[0], "", "Anyone");
    assert!(ids.contains(&me_id().to_string().as_str()));
    assert!(ids.contains(&partner_id().to_string().as_str()));
    shell.command(Escape);

    shell.command(ActionMenu);
    let Some(DialogVm::Choose { choices, .. }) = shell.vm().dialog else {
        panic!("the action menu")
    };
    let pick = choices
        .iter()
        .find(|c| c.command == Some(PickDate))
        .expect("Schedule date… names its command");
    assert_eq!(pick.hint, "s");
}

#[test]
fn a_typed_date_that_does_not_read_keeps_the_picker_with_an_error() {
    let (mut shell, w) = local();
    shell.click(section_row(w.inbox, w.milk));
    shell.command(PickDate);
    shell.send(Event::Dialog(DialogEvent::Date {
        date: Some("2026-13-40".into()),
    }));
    let Some(DialogVm::Date { error, .. }) = shell.vm().dialog else {
        panic!("still open")
    };
    assert_eq!(error.as_deref(), Some("Not a date: 2026-13-40"));
    shell.send(Event::Dialog(DialogEvent::Date {
        date: Some(" 2026-12-18 ".into()),
    }));
    assert!(shell.vm().dialog.is_none());
    let day = shell.space().tasks[&w.milk].day.clone().expect("scheduled");
    assert_eq!(day.date.to_string(), "2026-12-18");
}

#[test]
fn a_new_token_can_be_copied() {
    let (mut shell, _) = local();
    shell.send(Event::Settings(SettingsEvent::CopyToken));
    assert!(
        !shell
            .platform_log
            .iter()
            .any(|p| matches!(p, PlatformOperation::CopyText { .. }))
    );
    let mut server = FakeServer::new(shell.now_ms);
    shell.send(Event::Settings(SettingsEvent::CreateToken {
        name: "Claude".into(),
    }));
    shell.serve(&mut server);
    let token = iwilldo_core::data::settings_vm(&shell.model)
        .new_token
        .expect("shown once");
    shell.send(Event::Settings(SettingsEvent::CopyToken));
    assert!(
        shell
            .platform_log
            .contains(&PlatformOperation::CopyText { text: token })
    );
}

#[test]
fn run_acts_on_a_row_and_keeps_the_focus_and_the_selection() {
    let (mut shell, w) = local();
    shell.source(Source::Inbox);
    shell.click(section_row(w.inbox, w.plumber));
    shell.send(Event::Pointer(PointerEvent::Click {
        row: section_row(w.inbox, w.dune),
        modifiers: iwilldo_core::event::Modifiers {
            range: false,
            toggle: true,
        },
    }));
    let before = shell.vm().selection;
    assert_eq!(before.count, 2);
    shell.send(Event::Pointer(PointerEvent::Run {
        row: section_row(w.inbox, w.milk),
        command: ToggleDone,
    }));
    assert_eq!(shell.space().tasks[&w.milk].state, TaskState::Done);
    assert_eq!(shell.space().tasks[&w.plumber].state, TaskState::Todo);
    assert_eq!(shell.space().tasks[&w.dune].state, TaskState::Todo);
    let after = shell.vm().selection;
    assert_eq!(after.focus, before.focus);
    assert_eq!(after.count, 2);
}

#[test]
fn only_projects_and_folders_are_draggable_entries() {
    let (shell, w) = local();
    let vm = shell.vm();
    let entry = |title: &str| {
        vm.sources
            .entries
            .iter()
            .find(|e| e.title == title)
            .unwrap_or_else(|| panic!("{title}"))
            .draggable
    };
    assert!(!entry("Stash"));
    assert!(!entry("Inbox"));
    assert!(entry("Home"));
    assert!(entry("Areas"));
    let _ = w;
}

#[test]
fn a_new_task_editor_says_which_side_it_opens_on() {
    let (mut shell, w) = local();
    shell.source(Source::Inbox);
    shell.click(section_row(w.inbox, w.milk));
    shell.command(NewAbove);
    assert!(shell.vm().editing.expect("an editor").above);
    shell.send(Event::Edit(EditEvent::Cancel));
    shell.click(section_row(w.inbox, w.milk));
    shell.command(NewBelow);
    assert!(!shell.vm().editing.expect("an editor").above);
}

#[test]
fn d_folds_the_focused_sections_done_tasks() {
    let (mut shell, w) = local();
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    let folded = |shell: &Shell| {
        shell
            .vm()
            .sources
            .lists
            .iter()
            .find(|l| l.list == section_list(w.home_week))
            .expect("the Week section")
            .done_folded
    };
    let before = folded(&shell);
    shell.click(section_row(w.home_week, w.sink));
    shell.command(ToggleDoneFold);
    assert_eq!(folded(&shell), !before);
    assert!(CommandId_default_has_d());
}

#[allow(non_snake_case)]
fn CommandId_default_has_d() -> bool {
    iwilldo_core::CommandId::ToggleDoneFold.default_keys() == ["D"]
}

#[test]
fn paste_with_nothing_focused_lands_in_the_list_in_view() {
    let (mut shell, w) = local();
    shell.source(Source::Inbox);
    // A phone: nothing focused; a row's menu cuts it.
    assert!(shell.vm().selection.focus.is_none());
    shell.send(Event::Pointer(PointerEvent::Run {
        row: section_row(w.inbox, w.milk),
        command: Cut,
    }));
    let vm = shell.vm();
    assert!(vm.selection.focus.is_none());
    assert!(
        vm.selection.actions.iter().any(|a| a.command == Paste),
        "{:?}",
        vm.selection.actions
    );
    // The Plan tab in view: today's list.
    shell.command(Paste);
    let day = shell.space().tasks[&w.milk]
        .day
        .clone()
        .expect("pasted into today");
    assert_eq!(day.date, today());
    // The Sources tab in view: the selected source's first list.
    shell.send(Event::Pointer(PointerEvent::Run {
        row: day_row(today(), w.milk),
        command: Copy,
    }));
    shell.nav(NavEvent::SetMobileTab {
        tab: iwilldo_core::event::MobileTab::Sources,
    });
    shell.source(Source::Stash);
    let stashed = shell
        .space()
        .tasks
        .values()
        .filter(|t| t.stash.is_some())
        .count();
    shell.command(Paste);
    let now = shell
        .space()
        .tasks
        .values()
        .filter(|t| t.stash.is_some())
        .count();
    assert_eq!(now, stashed + 1, "a copy in the stash");
    let _ = RowRef {
        list: ListRef::Stash,
        item: ItemRef::Placeholder,
    };
}

#[test]
fn the_detail_offers_the_natures_a_row_does_not_have() {
    let (mut shell, w) = local();
    shell.source(Source::Project {
        id: w.home.to_string(),
    });
    for (row, list) in [
        (section_row(w.home_week, w.vacuum), "a task"),
        (
            RowRef {
                list: ListRef::Section {
                    id: w.home_week.to_string(),
                },
                item: ItemRef::Template {
                    id: w.trash_template.to_string(),
                },
            },
            "a template",
        ),
    ] {
        shell.nav(NavEvent::OpenDetail { row: row.clone() });
        let offered = |shell: &Shell| -> Vec<(String, bool)> {
            let detail = shell.vm().detail.expect("open");
            let natures = [NatureRed, NatureGreen, NatureUnknown];
            let actions = detail.actions.into_iter();
            actions
                .filter(|a| natures.contains(&a.command))
                .map(|a| (a.label, a.enabled))
                .collect()
        };
        for (command, now) in [(NatureGreen, 1), (NatureRed, 0), (NatureUnknown, 2)] {
            let row = row.clone();
            shell.send(Event::Pointer(PointerEvent::Run { row, command }));
            let want = ["Must do", "Nice to do", "Clear nature"];
            let want: Vec<_> = (0..3).map(|i| (want[i].to_owned(), i != now)).collect();
            assert_eq!(offered(&shell), want, "{list}");
        }
    }
}

#[test]
fn an_upcoming_occurrence_leads_to_its_template() {
    let monday = today().add_days(5);
    let occurrence = |w: &Week| RowRef {
        list: ListRef::Day {
            date: monday.to_string(),
        },
        item: ItemRef::Upcoming {
            template: w.trash_template.to_string(),
            date: monday.to_string(),
        },
    };
    let template = |w: &Week| ItemRef::Template {
        id: w.trash_template.to_string(),
    };
    let open = || {
        let (mut shell, w) = local();
        shell.nav(NavEvent::SetPlanMode {
            mode: PlanMode::TwoWeeks,
        });
        shell.click(occurrence(&w));
        (shell, w)
    };
    // Enter: the detail, then the template
    let (mut shell, w) = open();
    shell.command(Open);
    let detail = shell.vm().detail.expect("open");
    assert_eq!(detail.row, occurrence(&w));
    let action = &detail.actions[0];
    assert_eq!(
        (action.command, action.label.as_str()),
        (Open, "Go to template")
    );
    shell.command(Open);
    let vm = shell.vm();
    assert_eq!(vm.selection.focus.expect("focused").item, template(&w));
    assert_eq!(vm.detail.expect("open").row.item, template(&w));

    // the detail's button, which keeps the focus
    let (mut shell, w) = open();
    shell.command(Open);
    shell.send(Event::Pointer(PointerEvent::Run {
        row: occurrence(&w),
        command: Open,
    }));
    let by_button = shell.vm();
    assert_eq!(by_button.detail.expect("open").row.item, template(&w));
    assert_eq!(by_button.selection.focus, Some(occurrence(&w)));

    // and the menu
    let (mut shell, w) = open();
    shell.command(ActionMenu);
    shell.send(Event::Dialog(DialogEvent::Choose { index: 1 }));
    let focus = shell.vm().selection.focus.expect("focused");
    assert_eq!(focus.item, template(&w));
}
