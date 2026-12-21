//! Dialogs: the date picker, the project picker and its filter, the action
//! menu, assignees, the schedule sheet, the rule editor, the project form
//! and confirmations.

use super::*;
use crate::event::{
    CommandId::*, DialogEvent, PointerEvent, ProjectForm, RuleEnd, RuleFreq, RuleSpec, Source,
};
use crate::ui::dialogs::{rrule, rule_error, rule_spec};
use crate::ui::state::Pane;
use crate::view_model::DialogVm;

fn choices(fake: &Fake) -> Vec<crate::view_model::ChoiceVm> {
    match fake.view().dialog {
        Some(DialogVm::Choose { choices, .. }) => choices,
        other => panic!("not a list dialog: {other:?}"),
    }
}

fn choose(fake: &mut Fake, label: &str) {
    let at = choices(fake)
        .iter()
        .position(|c| c.label == label)
        .unwrap_or_else(|| panic!("no choice {label}"));
    fake.send(Event::Dialog(DialogEvent::Choose { index: at as u32 }));
}

#[test]
fn the_date_picker_offers_quick_dates() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(PickDate);
    let Some(DialogVm::Date {
        selected,
        today: t,
        quick,
        ..
    }) = fake.view().dialog
    else {
        panic!("date picker");
    };
    assert_eq!(selected.as_deref(), Some("2026-12-16"));
    assert_eq!(t, "2026-12-16");
    let labels: Vec<&str> = quick.iter().map(|q| q.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Today",
            "Tomorrow",
            "Friday",
            "Saturday",
            "Sunday",
            "Next Monday"
        ]
    );
    fake.send(Event::Dialog(DialogEvent::Date {
        date: Some(quick[5].date.clone()),
    }));
    assert_eq!(
        fake.task(s.plumber).day.as_ref().unwrap().date,
        d("2026-12-21")
    );
    assert_eq!(
        fake.toasts.last().unwrap(),
        "Scheduled 1 task for Mon 21 Dec"
    );
}

#[test]
fn the_project_picker_filters_on_path_and_title_and_moves() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(MoveToProject);
    let labels: Vec<String> = choices(&fake).into_iter().map(|c| c.label).collect();
    // the inbox (the task's own project) is left out
    assert_eq!(labels, ["Home", "Work", "Side project", "Website"]);
    assert_eq!(choices(&fake)[0].detail, "Areas");
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "areas / w".to_owned(),
    }));
    let labels: Vec<String> = choices(&fake).into_iter().map(|c| c.label).collect();
    assert_eq!(labels, ["Work"]);
    // j/k move the highlight; Enter picks
    fake.command(FocusDown);
    fake.command(Open);
    assert_eq!(fake.task(s.plumber).home.section, s.work_week);
    // the day stays
    assert_eq!(fake.task(s.plumber).day.as_ref().unwrap().date, today);
    assert_eq!(fake.toasts.last().unwrap(), "Moved 1 task to Work");
}

#[test]
fn the_action_menu_lists_the_forks_commands_with_enabled_flags() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.expenses));
    fake.command(ActionMenu);
    let menu = choices(&fake);
    let find = |label: &str| menu.iter().find(|c| c.label == label).unwrap().clone();
    assert!(find("Mark as todo").enabled);
    assert_eq!(find("Mark as todo").detail, "Space");
    assert!(!find("Stash task").enabled);
    assert!(!find("Assign to…").enabled);
    assert!(find("Reset schedule").enabled);
    assert!(!find("Add task after").enabled);
    // choosing a disabled entry does nothing
    let stash = menu.iter().position(|c| c.label == "Stash task").unwrap();
    fake.send(Event::Dialog(DialogEvent::Choose {
        index: stash as u32,
    }));
    assert!(fake.ui.dialog.is_some());
    // another command closes the menu and runs on the row
    fake.command(Unschedule);
    assert!(fake.ui.dialog.is_none());
    assert!(fake.task(s.expenses).day.is_none());
    // bulk
    fake.focus(day_row(today, s.plumber));
    fake.command(ExtendDown);
    fake.command(ActionMenu);
    let labels: Vec<String> = choices(&fake).into_iter().map(|c| c.label).collect();
    assert!(labels.contains(&"Toggle done".to_owned()));
    assert!(labels.contains(&"Delete 2 items".to_owned()));
    assert!(!labels.contains(&"Add checklist item".to_owned()));
    choose(&mut fake, "Schedule today");
    assert!(fake.ui.dialog.is_none());
}

#[test]
fn assignees_are_anyone_and_the_members() {
    let (mut w, s) = standard();
    w.shared();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(Assign);
    let list = choices(&fake);
    let labels: Vec<&str> = list.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Anyone", "Idan", "Noa Levi"]);
    // unset shows as Anyone
    assert!(list[0].checked);
    assert_eq!(list[2].color.as_deref(), Some("pink"));
    choose(&mut fake, "Noa Levi");
    assert_eq!(fake.task(s.plumber).assignee, Assignee::User(partner()));
    // not shared: no dialog
    let (w, s) = standard();
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(Assign);
    assert!(fake.ui.dialog.is_none());
}

#[test]
fn the_schedule_sheet_drops_where_a_drag_would() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.source(Source::Stash);
    fake.send(Event::Pointer(PointerEvent::Swipe {
        row: stash_row(s.dune),
    }));
    let list = choices(&fake);
    let labels: Vec<&str> = list.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Today",
            "Tomorrow",
            "Friday",
            "Saturday",
            "Sunday",
            "Next Monday",
            "Stash",
            "Inbox",
            "Pick date…",
            "Move to project…"
        ]
    );
    assert_eq!(list[0].detail, "Wed 16 Dec");
    // already in the stash and the inbox
    assert!(!list[6].enabled && !list[7].enabled);
    choose(&mut fake, "Tomorrow");
    // a stash row dropped on a day leaves the stash
    let dune = fake.task(s.dune);
    assert_eq!(dune.day.as_ref().unwrap().date, today.add_days(1));
    assert!(dune.stash.is_none());
    // Pick date… drops too
    fake.send(Event::Pointer(PointerEvent::Swipe {
        row: day_row(today.add_days(1), s.dune),
    }));
    choose(&mut fake, "Pick date…");
    fake.send(Event::Dialog(DialogEvent::Date {
        date: Some("2027-01-04".to_owned()),
    }));
    assert_eq!(
        fake.task(s.dune).day.as_ref().unwrap().date,
        d("2027-01-04")
    );
}

#[test]
fn rules_round_trip_and_are_validated() {
    let spec = RuleSpec {
        freq: RuleFreq::Weekly,
        interval: 2,
        weekdays: vec![3, 0],
        month_day: None,
        month: None,
        end: RuleEnd::Until {
            date: "2027-06-30".to_owned(),
        },
    };
    let text = rrule(&spec);
    assert_eq!(text, "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH;UNTIL=20270630");
    let back = rule_spec(&text);
    assert_eq!(back.weekdays, vec![0, 3]);
    assert_eq!(back.end, spec.end);
    assert_eq!(
        rule_spec("RRULE:FREQ=MONTHLY;BYMONTHDAY=5;COUNT=3").month_day,
        Some(5)
    );
    assert_eq!(
        rule_spec("DTSTART:20260301T100000Z\nRRULE:FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=1").month,
        Some(3)
    );
    assert_eq!(rule_error(&spec), None);
    let zero = RuleSpec {
        interval: 0,
        ..spec.clone()
    };
    assert_eq!(
        rule_error(&zero).as_deref(),
        Some("Repeat at least every 1")
    );
    let bad_day = RuleSpec {
        freq: RuleFreq::Monthly,
        month_day: Some(32),
        ..spec
    };
    assert!(rule_error(&bad_day).is_some());
}

#[test]
fn the_rule_editor_shows_errors_and_the_rule_in_words() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    fake.focus_in(
        row_ref(
            ListKey::Section(s.home_week),
            Item::Template(s.trash_template),
        ),
        Pane::Sources,
    );
    fake.command(ConvertToTemplate);
    let Some(DialogVm::Rule { rule, text, .. }) = fake.view().dialog else {
        panic!("rule editor");
    };
    assert_eq!(rule.weekdays, vec![0, 3]);
    assert_eq!(text, "every week on Monday, Thursday");
    fake.send(Event::Dialog(DialogEvent::Rule {
        rule: RuleSpec {
            interval: 0,
            ..rule.clone()
        },
    }));
    let Some(DialogVm::Rule { error, text, .. }) = fake.view().dialog else {
        panic!("rule editor");
    };
    assert_eq!(error.as_deref(), Some("Repeat at least every 1"));
    assert_eq!(text, "Repeat at least every 1");
    fake.send(Event::Dialog(DialogEvent::Rule {
        rule: RuleSpec {
            weekdays: vec![4],
            ..rule
        },
    }));
    assert!(fake.ui.dialog.is_none());
    assert_eq!(
        fake.space().templates[&s.trash_template].rule,
        "FREQ=WEEKLY;INTERVAL=1;BYDAY=FR"
    );
}

#[test]
fn the_project_form_edits_icon_colour_and_default_assignee() {
    let (mut w, s) = standard();
    w.shared();
    let mut fake = w.host();
    fake.focus_in(tree_row(Item::Project(s.home)), Pane::Sources);
    fake.command(ActionMenu);
    choose(&mut fake, "Edit project…");
    let Some(DialogVm::Project {
        form,
        colors,
        members,
    }) = fake.view().dialog
    else {
        panic!("project form");
    };
    assert_eq!(form.title, "Home");
    assert_eq!(form.color, "green");
    assert_eq!(colors.len(), 8);
    assert_eq!(members.len(), 2);
    // an invalid colour keeps the form open, with a toast
    fake.send(Event::Dialog(DialogEvent::Project {
        form: ProjectForm {
            color: "mauve".to_owned(),
            ..form.clone()
        },
    }));
    assert!(fake.ui.dialog.is_some());
    assert_eq!(fake.toasts.last().unwrap(), "Invalid colour \"mauve\"");
    fake.send(Event::Dialog(DialogEvent::Project {
        form: ProjectForm {
            title: "House".to_owned(),
            icon: "🏡".to_owned(),
            color: "#336699".to_owned(),
            default_assignee: partner().to_string(),
        },
    }));
    assert!(fake.ui.dialog.is_none());
    let home = &fake.space().projects[&s.home];
    assert_eq!(
        (
            home.title.as_str(),
            home.icon.as_str(),
            home.color.as_deref()
        ),
        ("House", "🏡", Some("#336699"))
    );
    assert_eq!(home.default_assignee, Some(partner()));
}

#[test]
fn deleting_a_project_asks_and_refusals_toast() {
    let (w, s) = standard();
    let mut fake = w.host();
    // Home holds a template: refused
    fake.focus_in(tree_row(Item::Project(s.home)), Pane::Sources);
    fake.command(RemoveFromList);
    assert!(fake.ui.dialog.is_none());
    assert!(fake.toasts.last().unwrap().contains("recurring templates"));
    // the inbox can't be deleted
    let inbox = iwilldo_domain::ids::inbox_project_id(fake.space().id);
    fake.focus_in(tree_row(Item::Project(inbox)), Pane::Sources);
    fake.command(RemoveFromList);
    assert_eq!(fake.toasts.last().unwrap(), "The inbox can't be deleted");
    // Work: confirm, then its tasks go to the trash
    fake.source(Source::Project {
        id: s.work.to_string(),
    });
    fake.focus_in(tree_row(Item::Project(s.work)), Pane::Sources);
    fake.command(RemoveFromList);
    let Some(DialogVm::Confirm {
        message,
        destructive,
        ..
    }) = fake.view().dialog
    else {
        panic!("confirm");
    };
    assert!(destructive);
    assert_eq!(
        message,
        "“Work” and its sections will be deleted; its 2 open tasks go to the trash."
    );
    fake.send(Event::Dialog(DialogEvent::Confirm));
    assert!(!fake.space().projects.contains_key(&s.work));
    assert!(fake.task(s.slides).trashed_at.is_some());
    assert_eq!(fake.view().sources.selected, Source::Today);
    // the focus moved to a neighbour in the tree
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(s.side))));
}

#[test]
fn ui_confirmations_forward_settings_events() {
    let (w, _) = standard();
    let mut fake = w.host();
    crate::ui::dialogs::ask(
        &mut fake,
        crate::ui::ConfirmRequest {
            title: "Delete space?".to_owned(),
            message: "Everything in “Personal” will be deleted.".to_owned(),
            confirm: "Delete".to_owned(),
            destructive: true,
            action: crate::ui::ConfirmAction::Forward(Box::new(Event::Settings(
                crate::event::SettingsEvent::DeleteSpace,
            ))),
        },
    );
    fake.send(Event::Dialog(DialogEvent::Confirm));
    assert!(matches!(
        fake.forwarded.as_slice(),
        [Event::Settings(crate::event::SettingsEvent::DeleteSpace)]
    ));
    assert!(fake.ui.dialog.is_none());
}

#[test]
fn sections_are_renamed_moved_and_deleted_from_the_menu() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.source(Source::Project {
        id: s.work.to_string(),
    });
    fake.focus_in(section_row(s.work_week, s.slides), Pane::Sources);
    fake.command(ActionMenu);
    choose(&mut fake, "Move section down");
    let sections = iwilldo_domain::query::project_sections(fake.space(), s.work);
    assert_eq!(sections[1], s.work_week);
    fake.command(ActionMenu);
    choose(&mut fake, "Rename section");
    fake.send(Event::Edit(crate::event::EditEvent::Submit {
        text: "This week".to_owned(),
    }));
    assert_eq!(fake.space().sections[&s.work_week].title, "This week");
    fake.command(ActionMenu);
    choose(&mut fake, "Delete section");
    fake.send(Event::Dialog(DialogEvent::Confirm));
    assert!(!fake.space().sections.contains_key(&s.work_week));
    assert!(fake.task(s.slides).trashed_at.is_some());
}
