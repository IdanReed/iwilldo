//! Texts every shell takes from the core (docs/reviews/m3-ux.md X1–X13), and
//! the account summary.

mod ui_support;

use iwilldo_core::event::{
    CommandId::*, Event, ItemRef, ListRef, NavEvent, PlanMode, PlatformKind, PointerEvent, RowRef,
};
use iwilldo_core::testing::*;
use iwilldo_core::view_model::{AccountVm, ChoiceVm, DialogVm, OverlayVm, Phase};
use iwilldo_domain::Id;
use ui_support::*;

fn choices(shell: &Shell) -> (Vec<ChoiceVm>, u32) {
    match shell.vm().dialog {
        Some(DialogVm::Choose {
            choices,
            highlighted,
            ..
        }) => (choices, highlighted),
        other => panic!("a list dialog, not {other:?}"),
    }
}

fn stash_row(id: Id) -> RowRef {
    RowRef {
        list: ListRef::Stash,
        item: ItemRef::Task { id: id.to_string() },
    }
}

/// The menu's label for `d` on `rows`.
fn remove_label(shell: &mut Shell, rows: &[RowRef]) -> String {
    shell.nav(NavEvent::SelectMode { on: true });
    for row in rows {
        shell.click(row.clone());
    }
    shell.command(ActionMenu);
    let (menu, _) = choices(shell);
    let entry = menu.into_iter().find(|c| c.command == Some(RemoveFromList));
    shell.command(Escape);
    shell.nav(NavEvent::SelectMode { on: false });
    entry.expect("d is offered").label
}

#[test]
fn removing_says_what_it_does_in_each_list() {
    let (mut shell, w) = local();
    shell.command(ToggleStash);
    let day = |id| day_row(today(), id);
    let milk = section_row(w.inbox, w.milk);
    let cases = [
        (vec![day(w.plumber)], "Remove from the day"),
        (
            vec![day(w.plumber), day(w.slides)],
            "Remove 2 items from the day",
        ),
        (vec![stash_row(w.dune)], "Unstash"),
        (
            vec![stash_row(w.dune), stash_row(w.review)],
            "Unstash 2 items",
        ),
        (vec![milk.clone()], "Delete"),
        (vec![milk, day(w.slides)], "Remove 2 items"),
    ];
    for (rows, want) in cases {
        assert_eq!(remove_label(&mut shell, &rows), want);
    }
}

#[test]
fn a_day_that_shows_something_is_not_nothing_planned() {
    let (mut shell, _) = local();
    shell.nav(NavEvent::SetPlanMode {
        mode: PlanMode::TwoWeeks,
    });
    let days = shell.vm().plan.days;
    let mut titles = [0, 0];
    for day in &days {
        let Some(slot) = day.list.rows.iter().find(|r| !r.draggable) else {
            continue;
        };
        let empty = day.upcoming.is_empty() && day.list.done.is_empty();
        let want = if empty { "Nothing planned" } else { "" };
        assert_eq!(slot.title, want, "{}", day.label);
        titles[usize::from(empty)] += 1;
    }
    assert!(titles[0] > 0 && titles[1] > 0, "both kinds are shown");
}

#[test]
fn lists_open_on_the_first_entry_that_can_be_chosen() {
    let (mut shell, w) = launched(false, |s| s.platform.kind = PlatformKind::Android);
    // today is where the task is already
    shell.send(Event::Pointer(PointerEvent::Swipe {
        row: day_row(today(), w.plumber),
    }));
    let (list, highlighted) = choices(&shell);
    assert!(!list[0].enabled);
    assert_eq!(list[highlighted as usize].label, "Tomorrow");
}

#[test]
fn menus_keep_key_hints_out_of_the_detail() {
    let (mut shell, w) = local();
    shell.click(day_row(today(), w.plumber));
    shell.command(ActionMenu);
    let (menu, _) = choices(&shell);
    let with_command = menu.iter().filter(|c| c.command.is_some());
    assert!(with_command.clone().count() > 5);
    assert!(with_command.clone().all(|c| c.detail.is_empty()));
    assert!(with_command.clone().any(|c| c.hint == "s"));
}

#[test]
fn folders_are_marked_in_move_to() {
    let (mut shell, w) = local();
    shell.click(tree_project(w.side));
    shell.command(MoveToProject);
    let (list, _) = choices(&shell);
    let areas = list.iter().find(|c| c.label == "Areas").unwrap();
    assert_eq!(areas.icon, "📁");
}

#[test]
fn dates_come_with_their_short_label() {
    let (mut shell, w) = local();
    shell.click(day_row(today(), w.plumber));
    shell.command(PickDate);
    let Some(DialogVm::Date {
        quick,
        selected_label,
        ..
    }) = shell.vm().dialog
    else {
        panic!("the date picker")
    };
    assert_eq!(selected_label, "Wed 16 Dec");
    assert_eq!(
        (quick[1].label.as_str(), quick[1].detail.as_str()),
        ("Tomorrow", "Thu 17 Dec")
    );
}

#[test]
fn trashed_tasks_say_where_they_were() {
    let (mut shell, _) = local();
    shell.command(OpenTrash);
    let Some(OverlayVm::Trash { rows, .. }) = shell.vm().overlay else {
        panic!("the trash")
    };
    assert_eq!(rows[0].home.as_ref().unwrap().label, "Home › Month");
}

#[test]
fn the_account_is_known_without_settings() {
    let mut shell = Shell::new();
    shell.now_ms = noon(today());
    let shell = shell.start();
    let vm = shell.vm();
    assert_eq!(vm.phase, Phase::Welcome);
    assert_eq!(vm.account.account, AccountVm::SignedOut);
    assert_eq!(vm.welcome.unwrap().title, "Welcome to IWillDo");

    let (mut shell, _) = local();
    let vm = shell.vm();
    assert_eq!(vm.welcome, None);
    shell.command(OpenSettings);
    let Some(OverlayVm::Settings(settings)) = shell.vm().overlay else {
        panic!("settings")
    };
    assert!(matches!(vm.account.account, AccountVm::SignedIn { .. }));
    assert_eq!(vm.account.account, settings.account);
    assert_eq!(vm.account.server_url, settings.server_url);
}
