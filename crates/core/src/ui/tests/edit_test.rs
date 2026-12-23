//! Editing: titles, descriptions, new rows, checklist chains, the tree,
//! quick capture; validation errors in `EditingVm::error`.

use super::*;
use crate::event::{CommandId::*, DialogEvent, EditEvent, Source};
use crate::ui::state::Pane;
use crate::view_model::{DialogVm, EditKind};

fn submit(fake: &mut Fake, text: &str) {
    fake.send(Event::Edit(EditEvent::Submit {
        text: text.to_owned(),
    }));
}

fn submit_next(fake: &mut Fake, text: &str) {
    fake.send(Event::Edit(EditEvent::SubmitAndNext {
        text: text.to_owned(),
    }));
}

#[test]
fn titles_are_edited_and_validated() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(EditTitle);
    let editing = fake.view().editing.unwrap();
    assert_eq!(editing.kind, EditKind::Title);
    assert_eq!(editing.text, "Call the plumber");
    assert!(!editing.multiline);
    submit(&mut fake, "   ");
    assert_eq!(
        fake.view().editing.unwrap().error.as_deref(),
        Some("Title can't be empty")
    );
    assert_eq!(fake.task(s.plumber).title, "Call the plumber");
    submit(&mut fake, "  Call **Mario**  ");
    assert!(fake.ui.editing.is_none());
    assert_eq!(fake.task(s.plumber).title, "Call **Mario**");
    // undoable, without a toast
    assert_eq!(fake.labels.last().unwrap(), &None);
}

#[test]
fn commands_are_ignored_while_editing_and_escape_cancels() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.plumber));
    fake.command(Open);
    fake.command(RemoveFromList);
    assert!(fake.task(s.plumber).day.is_some());
    fake.command(Escape);
    assert!(fake.ui.editing.is_none());
    assert!(fake.focused().is_some());
}

#[test]
fn descriptions_open_the_detail_pane_multiline() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today, s.slides));
    fake.command(EditDescription);
    let vm = fake.view();
    assert!(vm.layout.detail_visible);
    let editing = vm.editing.unwrap();
    assert_eq!(editing.kind, EditKind::Description);
    assert!(editing.multiline);
    assert!(editing.text.starts_with("For **Friday**"));
    submit(&mut fake, "New notes\n");
    assert_eq!(fake.task(s.slides).description, "New notes");
}

#[test]
fn new_tasks_chain_with_submit_and_next() {
    let (w, s) = standard();
    let inbox = w.inbox_section();
    let mut fake = w.host();
    fake.source(Source::Inbox);
    fake.focus_in(section_row(inbox, s.milk), Pane::Sources);
    fake.command(NewBelow);
    submit_next(&mut fake, "Eggs");
    submit_next(&mut fake, "Bread");
    // an empty submit ends the chain without creating anything
    submit(&mut fake, "");
    assert!(fake.ui.editing.is_none());
    let titles: Vec<String> = iwilldo_domain::query::section_items(fake.space(), inbox)
        .todo
        .iter()
        .map(|i| fake.task(i.id()).title.clone())
        .collect();
    assert_eq!(
        titles,
        [
            "Buy milk",
            "Eggs",
            "Bread",
            "Call the plumber",
            "Read *Dune*"
        ]
    );
}

#[test]
fn checklist_items_chain_and_empty_text_deletes() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.focus(day_row(today.add_days(1), s.vacuum));
    fake.command(AddChecklistItem);
    assert!(fake.view().layout.detail_visible);
    assert_eq!(
        fake.view().editing.unwrap().kind,
        EditKind::NewChecklistItem
    );
    submit_next(&mut fake, "Stairs");
    submit(&mut fake, "Garage");
    let items: Vec<String> =
        iwilldo_domain::query::checklist(fake.space(), ChecklistParent::Task(s.vacuum))
            .iter()
            .map(|i| fake.space().checklist[i].text.clone())
            .collect();
    assert_eq!(
        items,
        ["Bedroom", "Hallway", "Living room", "Stairs", "Garage"]
    );
    // the new item is focused in the detail pane; editing it empty deletes it
    let garage = row_ref(
        ListKey::Checklist(s.vacuum),
        Item::Checklist(
            *fake
                .space()
                .checklist
                .iter()
                .find(|(_, c)| c.text == "Garage")
                .unwrap()
                .0,
        ),
    );
    assert_eq!(fake.focused(), Some(garage));
    assert_eq!(fake.ui.focus.as_ref().unwrap().pane, Pane::Detail);
    fake.command(EditTitle);
    submit(&mut fake, "");
    assert!(!fake.space().checklist.values().any(|c| c.text == "Garage"));
    // the focus moves to a neighbour
    assert!(fake.focused().is_some());
}

#[test]
fn checklist_rows_toggle_and_move_in_the_detail() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(ToggleDetail);
    fake.focus(day_row(today.add_days(1), s.vacuum));
    // the detail's checklist is the column right of Sunday
    let vm = fake.view();
    let detail = vm.detail.unwrap();
    assert_eq!(detail.checklist.subtitle, "1/3");
    assert_eq!(detail.checklist.rows.len(), 3);
    fake.focus_in(
        row_ref(
            ListKey::Checklist(s.vacuum),
            Item::Checklist(s.vacuum_items[1]),
        ),
        Pane::Detail,
    );
    fake.command(ToggleDone);
    assert!(fake.space().checklist[&s.vacuum_items[1]].done);
    fake.command(MoveUp);
    let order = iwilldo_domain::query::checklist(fake.space(), ChecklistParent::Task(s.vacuum));
    assert_eq!(order[0], s.vacuum_items[1]);
}

#[test]
fn projects_folders_and_sections_are_created_and_renamed() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.focus_in(tree_row(Item::Project(s.side)), Pane::Sources);
    fake.command(NewBelow);
    assert_eq!(fake.view().editing.unwrap().kind, EditKind::NewProject);
    submit(&mut fake, "Garden");
    let garden = *fake
        .space()
        .projects
        .iter()
        .find(|(_, p)| p.title == "Garden")
        .unwrap()
        .0;
    // selected and focused in the tree, after Side project
    assert_eq!(
        fake.view().sources.selected,
        Source::Project {
            id: garden.to_string()
        }
    );
    assert_eq!(fake.focused(), Some(tree_row(Item::Project(garden))));
    let roots: Vec<Id> = iwilldo_domain::query::tree(fake.space())
        .iter()
        .filter(|n| n.parent.is_none())
        .map(|n| n.id)
        .collect();
    assert_eq!(roots, vec![s.areas, s.side, garden]);
    // rename
    fake.command(EditTitle);
    assert_eq!(fake.view().editing.unwrap().kind, EditKind::TreeTitle);
    submit(&mut fake, "Garden 2027");
    assert_eq!(fake.space().projects[&garden].title, "Garden 2027");
    // the folder menu: a new folder inside
    fake.focus_in(tree_row(Item::Folder(s.areas)), Pane::Sources);
    fake.command(ActionMenu);
    let DialogVm::Choose { choices, .. } = fake.view().dialog.unwrap() else {
        panic!("menu");
    };
    let at = choices
        .iter()
        .position(|c| c.label == "New folder inside")
        .unwrap();
    fake.send(Event::Dialog(DialogEvent::Choose { index: at as u32 }));
    assert_eq!(fake.view().editing.unwrap().kind, EditKind::NewFolder);
    submit(&mut fake, "Errands");
    let errands = fake
        .space()
        .folders
        .values()
        .find(|f| f.title == "Errands")
        .unwrap();
    assert_eq!(errands.parent, Some(s.areas));
    // a section from a section row's menu
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    fake.focus_in(section_row(s.home_week, s.vacuum), Pane::Sources);
    fake.command(ActionMenu);
    let DialogVm::Choose { choices, .. } = fake.view().dialog.unwrap() else {
        panic!("menu");
    };
    let at = choices
        .iter()
        .position(|c| c.label == "New section below")
        .unwrap();
    fake.send(Event::Dialog(DialogEvent::Choose { index: at as u32 }));
    assert_eq!(fake.view().editing.unwrap().kind, EditKind::NewSection);
    submit(&mut fake, "Weekend");
    let titles: Vec<String> = iwilldo_domain::query::project_sections(fake.space(), s.home)
        .iter()
        .map(|id| fake.space().sections[id].title.clone())
        .collect();
    assert_eq!(titles, ["Week", "Weekend", "Month", "Ideas"]);
}

#[test]
fn quick_capture_previews_and_goes_on_to_placing() {
    let (w, s) = standard();
    let today = w.today;
    let mut fake = w.host();
    fake.command(QuickAdd);
    let vm = fake.view();
    assert_eq!(vm.editing.unwrap().kind, EditKind::Capture);
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "Buy paint @tomorrow #home/month !r".to_owned(),
    }));
    let Some(DialogVm::Capture { preview, .. }) = fake.view().dialog else {
        panic!("capture preview");
    };
    assert_eq!(
        preview,
        [
            "Task: Buy paint",
            "In: Home › Month",
            "On: Tomorrow",
            "Must do"
        ]
    );
    submit(&mut fake, "Buy paint @tomorrow #home/month !r");
    assert!(fake.ui.editing.is_none() && fake.ui.dialog.is_none());
    assert_eq!(fake.view().placing.unwrap().destination, "Home › Month");
    fake.command(Open);
    let task = fake
        .space()
        .tasks
        .values()
        .find(|t| t.title == "Buy paint")
        .unwrap();
    assert_eq!(task.home.section, s.home_month);
    assert_eq!(task.day.as_ref().unwrap().date, today.add_days(1));
    assert_eq!(task.nature, Nature::Red);
    assert_eq!(fake.toasts.last().unwrap(), "Added “Buy paint”");
    // without a section the list is asked for next, so none is previewed
    fake.command(QuickAdd);
    fake.send(Event::Dialog(DialogEvent::Filter {
        text: "Buy paint".to_owned(),
    }));
    let Some(DialogVm::Capture { preview, .. }) = fake.view().dialog else {
        panic!("capture preview");
    };
    assert_eq!(preview, ["Task: Buy paint"]);
    fake.command(Escape);
    // an empty title stays in the editor with the error
    fake.command(QuickAdd);
    submit(&mut fake, "@today");
    assert_eq!(
        fake.view().editing.unwrap().error.as_deref(),
        Some("Title can't be empty")
    );
}

#[test]
fn capture_events_create_directly_and_toast_errors() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.send(Event::Capture {
        text: "Call mum +stash".to_owned(),
    });
    let task = fake
        .space()
        .tasks
        .values()
        .find(|t| t.title == "Call mum")
        .unwrap();
    assert!(task.stash.is_some());
    fake.send(Event::Capture {
        text: "  ".to_owned(),
    });
    assert_eq!(fake.toasts.last().unwrap(), "Title can't be empty");
}

#[test]
fn capture_only_shows_the_capture_line_and_closes_after() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.capture_only = true;
    let vm = fake.view();
    assert_eq!(vm.editing.unwrap().kind, EditKind::Capture);
    assert!(vm.sources.entries.is_empty() && vm.plan.days.is_empty());
    assert!(matches!(vm.dialog, Some(DialogVm::Capture { .. })));
    let ops = fake.send(Event::Edit(EditEvent::Submit {
        text: "From the popup".to_owned(),
    }));
    assert_eq!(ops, vec![PlatformOperation::CloseWindow]);
    assert!(
        fake.space()
            .tasks
            .values()
            .any(|t| t.title == "From the popup")
    );
}
