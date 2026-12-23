//! The capture sheet (docs/layout.md §Quick add): quick add where there are
//! no panes, on a phone and in the quick-add window.

use super::*;
use crate::event::{
    CapturePart, CaptureWhen, CommandId::*, DialogEvent, EditEvent, MobileTab, NavEvent, Source,
};
use crate::view_model::{CaptureSheetVm, DialogVm};

fn phone() -> (Fake, Standard) {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.mobile = true;
    fake.command(QuickAdd);
    (fake, s)
}

fn window() -> (Fake, Standard) {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.capture_only = true;
    (fake, s)
}

fn dialog(fake: &mut Fake, event: DialogEvent) {
    fake.send(Event::Dialog(event));
}

fn typed(fake: &mut Fake, text: &str) {
    dialog(fake, DialogEvent::Filter { text: text.into() });
}

fn filter(fake: &mut Fake, text: &str) {
    dialog(fake, DialogEvent::CaptureFilter { text: text.into() });
}

fn when(fake: &mut Fake, when: CaptureWhen) {
    dialog(fake, DialogEvent::CaptureWhen { when });
}

fn day(fake: &mut Fake, date: impl ToString) {
    let date = date.to_string();
    when(fake, CaptureWhen::Day { date });
}

fn place(fake: &mut Fake, section: Id) {
    let section = section.to_string();
    dialog(fake, DialogEvent::CaptureWhere { section });
}

fn step(fake: &mut Fake, part: CapturePart, forward: bool) {
    dialog(fake, DialogEvent::CaptureStep { part, forward });
}

fn add(fake: &mut Fake, text: &str) -> Vec<PlatformOperation> {
    fake.send(Event::Edit(EditEvent::Submit { text: text.into() }))
}

fn sheet(fake: &Fake) -> CaptureSheetVm {
    match fake.view().dialog {
        Some(DialogVm::Capture { sheet: Some(s), .. }) => s,
        other => panic!("the sheet, not {other:?}"),
    }
}

/// The checked "when" entries, and the place.
fn chosen(fake: &Fake) -> (Vec<String>, String) {
    let s = sheet(fake);
    for p in &s.places {
        assert_eq!(p.checked, p.label == s.place, "{}", p.label);
    }
    let when = s.when.into_iter().filter(|w| w.checked);
    (when.map(|w| w.label).collect(), s.place)
}

fn to(when: &str, place: &str) -> (Vec<String>, String) {
    (vec![when.to_owned()], place.to_owned())
}

fn labels(fake: &Fake) -> Vec<String> {
    sheet(fake).places.into_iter().map(|p| p.label).collect()
}

fn task(fake: &Fake, title: &str) -> iwilldo_domain::Task {
    let tasks = &fake.space().tasks;
    let found = tasks.values().find(|t| t.title == title);
    found.cloned().expect("added")
}

#[test]
fn a_name_and_enter_is_enough() {
    let (mut fake, _) = window();
    assert_eq!(chosen(&fake), to("No day", "Inbox"));
    assert!(!sheet(&fake).can_add);
    typed(&mut fake, "Buy paint");
    assert!(sheet(&fake).can_add);
    let ops = add(&mut fake, "Buy paint");
    assert_eq!(ops, [PlatformOperation::CloseWindow]);
    let paint = task(&fake, "Buy paint");
    assert_eq!(paint.home.section, fake_inbox(&fake));
    assert!(paint.day.is_none() && paint.stash.is_none());
}

#[test]
fn typed_syntax_shows_as_choices_and_a_choice_by_hand_wins() {
    let (mut fake, s) = phone();
    // also before there is a title
    typed(&mut fake, "@tomorrow #home/month");
    assert_eq!(chosen(&fake), to("Tomorrow", "Home › Month"));
    assert!(!sheet(&fake).can_add);
    typed(&mut fake, "Buy paint @tomorrow #home/month !r");
    assert_eq!(sheet(&fake).notes, ["Must do"]);
    when(&mut fake, CaptureWhen::Stash);
    place(&mut fake, s.work_week);
    assert_eq!(chosen(&fake), to("Stash", "Work › Week"));
    // and stays, whatever is typed next
    typed(&mut fake, "Buy paint @today #home !r");
    assert_eq!(chosen(&fake), to("Stash", "Work › Week"));
    add(&mut fake, "Buy paint @today #home !r");
    let paint = task(&fake, "Buy paint");
    assert_eq!(paint.home.section, s.work_week);
    assert!(paint.day.is_none() && paint.stash.is_some());
    assert_eq!(paint.nature, Nature::Red);
    // the next sheet starts over
    fake.command(QuickAdd);
    assert_eq!(chosen(&fake), to("No day", "Inbox"));
}

#[test]
fn a_typed_day_and_stash_are_both_kept() {
    let (mut fake, _) = phone();
    typed(&mut fake, "Buy paint @today +stash");
    assert_eq!(chosen(&fake).0, ["Today", "Stash"]);
    add(&mut fake, "Buy paint @today +stash");
    let paint = task(&fake, "Buy paint");
    assert!(paint.day.is_some() && paint.stash.is_some());
    // "No day" by hand clears both
    fake.command(QuickAdd);
    typed(&mut fake, "Buy glue @today +stash");
    when(&mut fake, CaptureWhen::NoDay);
    add(&mut fake, "Buy glue @today +stash");
    let glue = task(&fake, "Buy glue");
    assert!(glue.day.is_none() && glue.stash.is_none());
}

#[test]
fn another_day_opens_the_picker() {
    let (mut fake, _) = phone();
    let today = fake.today;
    when(&mut fake, CaptureWhen::PickDay);
    let picker = sheet(&fake).picker.expect("open");
    assert_eq!(picker.today, today.to_string());
    assert_eq!(picker.selected, None);
    assert_eq!(picker.quick[0].label, "Today");
    // nothing is chosen yet
    assert_eq!(chosen(&fake).0, ["No day"]);
    // a date that doesn't read keeps it open
    day(&mut fake, "2026-13-01");
    let error = sheet(&fake).picker.expect("open").error;
    assert_eq!(error.as_deref(), Some("Not a date: 2026-13-01"));
    day(&mut fake, today.add_days(8));
    assert!(sheet(&fake).picker.is_none());
    assert_eq!(chosen(&fake).0, ["Thu 24 Dec"]);
    // the entry opens it again, and closes it
    when(&mut fake, CaptureWhen::PickDay);
    let selected = sheet(&fake).picker.expect("open").selected;
    assert_eq!(selected, Some("2026-12-24".to_owned()));
    when(&mut fake, CaptureWhen::PickDay);
    assert!(sheet(&fake).picker.is_none());
    add(&mut fake, "Buy paint");
    let date = task(&fake, "Buy paint").day.unwrap().date;
    assert_eq!(date, today.add_days(8));
}

#[test]
fn escape_and_back_close_the_picker_before_the_sheet() {
    type Close = fn(&mut Fake);
    let ways: [Close; 3] = [
        |f| dialog(f, DialogEvent::Cancel),
        |f| {
            f.command(Escape);
        },
        |f| {
            f.send(Event::Nav(NavEvent::Back));
        },
    ];
    for close in ways {
        let (mut fake, _) = phone();
        when(&mut fake, CaptureWhen::PickDay);
        close(&mut fake);
        assert!(sheet(&fake).picker.is_none());
        close(&mut fake);
        assert!(fake.ui.dialog.is_none() && fake.ui.editing.is_none());
    }
    // a Cancel button closes both
    let (mut fake, _) = phone();
    when(&mut fake, CaptureWhen::PickDay);
    fake.send(Event::Edit(EditEvent::Cancel));
    assert!(fake.ui.dialog.is_none() && fake.ui.editing.is_none());
}

#[test]
fn arrows_walk_when() {
    let (mut fake, _) = window();
    let mut seen = vec![];
    for _ in 0..5 {
        step(&mut fake, CapturePart::When, true);
        seen.extend(chosen(&fake).0);
    }
    let days = ["Today", "Tomorrow", "Fri 18 Dec", "Stash", "Stash"];
    assert_eq!(seen, days);
    assert!(sheet(&fake).picker.is_none());
    // back on the day last picked, with the picker for another
    day(&mut fake, "2026-12-24");
    when(&mut fake, CaptureWhen::Stash);
    step(&mut fake, CapturePart::When, false);
    assert_eq!(chosen(&fake).0, ["Thu 24 Dec"]);
    assert!(sheet(&fake).picker.is_some());
    for _ in 0..4 {
        step(&mut fake, CapturePart::When, false);
    }
    assert_eq!(chosen(&fake).0, ["No day"]);
}

#[test]
fn typing_in_where_filters_and_chooses_the_first_match() {
    let (mut fake, s) = window();
    typed(&mut fake, "Buy paint #work");
    filter(&mut fake, "home mo");
    assert_eq!(labels(&fake), ["Home › Month"]);
    assert_eq!(chosen(&fake).1, "Home › Month");
    // folders count too, and arrows walk the matches
    filter(&mut fake, "areas/week");
    assert_eq!(labels(&fake), ["Home › Week", "Work › Week"]);
    step(&mut fake, CapturePart::Place, true);
    step(&mut fake, CapturePart::Place, true);
    assert_eq!(chosen(&fake).1, "Work › Week");
    // no match changes nothing
    filter(&mut fake, "xylophone");
    let vm = sheet(&fake);
    assert_eq!((vm.places.len(), vm.empty.as_str()), (0, "No matches."));
    assert_eq!(vm.place, "Work › Week");
    // without a choice in the list, clearing goes back to what was chosen
    filter(&mut fake, "home");
    assert_eq!(chosen(&fake).1, "Home › Week");
    filter(&mut fake, "");
    assert_eq!(chosen(&fake).1, "Work › Week");
    filter(&mut fake, "home");
    add(&mut fake, "Buy paint #work");
    assert_eq!(task(&fake, "Buy paint").home.section, s.home_week);
}

#[test]
fn the_last_places_come_first() {
    let (mut fake, s) = phone();
    let all = labels(&fake);
    assert_eq!(all[..2], ["Inbox", "Home › Week"]);
    for (title, section) in [("a", s.home_month), ("b", s.work_week), ("c", s.home_month)] {
        place(&mut fake, section);
        add(&mut fake, title);
        fake.command(QuickAdd);
    }
    // each place once, still all of them
    let vm = sheet(&fake);
    let heads = vm.places.iter().map(|p| (&*p.heading, &*p.label));
    assert_eq!(
        heads.take(5).collect::<Vec<_>>(),
        [
            ("", "Inbox"),
            ("Recent", "Home › Month"),
            ("", "Work › Week"),
            ("Projects", "Home › Week"),
            ("", "Home › Ideas"),
        ]
    );
    assert_eq!(vm.places.len(), all.len());
    // the default is still the Inbox, which isn't remembered
    assert_eq!(vm.place, "Inbox");
    add(&mut fake, "d");
    // a place chosen in the panes counts too
    fake.mobile = false;
    fake.source(Source::Project {
        id: s.home.to_string(),
    });
    fake.command(QuickAdd);
    add(&mut fake, "e");
    fake.command(Open);
    fake.mobile = true;
    fake.command(QuickAdd);
    assert_eq!(
        labels(&fake)[..4],
        ["Inbox", "Home › Week", "Home › Month", "Work › Week"]
    );
}

/// Two projects of one name read apart by their folders, in the list and in
/// what was chosen; the others stay short.
#[test]
fn projects_with_the_same_name_show_their_folders() {
    let (mut w, _) = standard();
    let family = w.folder("Family", None);
    let cabin = w.folder("Cabin", Some(family));
    let other = w.project("home", "", None, Some(cabin));
    let section = w.sections(other)[0];
    let mut fake = w.host();
    fake.mobile = true;
    fake.command(QuickAdd);
    let all = labels(&fake);
    for label in ["Areas › Home › Week", "Work › Week"] {
        assert!(all.iter().any(|l| l == label), "{label} in {all:?}");
    }
    let mut each = all.clone();
    each.sort();
    each.dedup();
    assert_eq!(each.len(), all.len(), "{all:?}");
    place(&mut fake, section);
    assert!(chosen(&fake).1.starts_with("Family › Cabin › home › "));
}

#[test]
fn a_phone_showing_a_source_starts_there() {
    let (w, s) = standard();
    let mut fake = w.host();
    fake.mobile = true;
    fake.source(Source::Project {
        id: s.work.to_string(),
    });
    // on the plan
    fake.command(QuickAdd);
    assert_eq!(chosen(&fake), to("No day", "Inbox"));
    fake.command(Escape);
    let tab = MobileTab::Sources;
    fake.send(Event::Nav(NavEvent::SetMobileTab { tab }));
    fake.command(QuickAdd);
    assert_eq!(chosen(&fake), to("No day", "Work › Week"));
    assert_eq!(labels(&fake)[..3], ["Work › Week", "Inbox", "Home › Week"]);
    // typed syntax still wins over the default
    typed(&mut fake, "Buy paint #home");
    assert_eq!(chosen(&fake).1, "Home › Week");
    fake.command(Escape);
    fake.source(Source::Stash);
    fake.command(QuickAdd);
    assert_eq!(chosen(&fake), to("Stash", "Inbox"));
    typed(&mut fake, "Buy paint @today");
    assert_eq!(chosen(&fake).0, ["Today"]);
}

#[test]
fn an_empty_name_stays_with_the_error_until_typing() {
    let (mut fake, _) = window();
    assert_eq!(add(&mut fake, "  "), []);
    let error = |f: &Fake| f.view().editing.unwrap().error;
    assert_eq!(error(&fake).as_deref(), Some("Title can't be empty"));
    typed(&mut fake, "B");
    assert_eq!(error(&fake), None);
}

#[test]
fn a_capture_event_adds_at_once_beside_an_open_sheet() {
    let (mut fake, s) = phone();
    place(&mut fake, s.work_week);
    fake.send(Event::Capture {
        text: "Shared link @today".to_owned(),
    });
    let shared = task(&fake, "Shared link");
    assert_eq!(shared.home.section, fake_inbox(&fake));
    assert!(shared.day.is_some());
    // the sheet is as it was
    assert_eq!(chosen(&fake).1, "Work › Week");
}

#[test]
fn a_chosen_section_that_is_gone_gives_way() {
    let (mut fake, s) = phone();
    place(&mut fake, s.home_month);
    let mut ids = Ids(9_000);
    let mut ctx = Ctx {
        now_ms: fake.now,
        today: fake.today,
        actor: Creator {
            user: None,
            agent: None,
        },
        ids: &mut ids,
    };
    let writes = ops::delete_sections(fake.space(), &mut ctx, &[s.home_month]).unwrap();
    fake.space.as_mut().unwrap().apply(&writes);
    assert_eq!(chosen(&fake).1, "Inbox");
    // and a stale entry is ignored
    place(&mut fake, s.home_month);
    assert_eq!(chosen(&fake).1, "Inbox");
}

#[test]
fn the_desktop_has_no_sheet() {
    let (w, _) = standard();
    let mut fake = w.host();
    fake.command(QuickAdd);
    when(&mut fake, CaptureWhen::Stash);
    let Some(DialogVm::Capture { sheet, .. }) = fake.view().dialog else {
        panic!("quick add");
    };
    assert_eq!(sheet, None);
}

#[test]
fn a_date_that_does_not_read_adds_nothing() {
    for (mut fake, _) in [window(), phone()] {
        when(&mut fake, CaptureWhen::PickDay);
        for date in ["2206-12-24", "20226-12-24", "0-1-1", "soon"] {
            day(&mut fake, date);
            assert_eq!(add(&mut fake, "Buy paint"), []);
            let picker = sheet(&fake).picker.expect("still open");
            assert_eq!(picker.error, Some(format!("Not a date: {date}")));
        }
        assert!(!fake.space().tasks.values().any(|t| t.title == "Buy paint"));
        // a date that does lets it through
        day(&mut fake, "2026-12-24");
        add(&mut fake, "Buy paint");
        assert!(task(&fake, "Buy paint").day.is_some());
    }
}

/// The open editor's error.
fn error(fake: &Fake) -> Option<String> {
    fake.view().editing.expect("open").error
}

#[test]
fn a_filter_without_a_match_adds_nothing() {
    for (mut fake, s) in [window(), phone()] {
        typed(&mut fake, "Buy paint");
        place(&mut fake, s.work_week);
        filter(&mut fake, " xylophone ");
        assert_eq!(add(&mut fake, "Buy paint"), []);
        assert_eq!(error(&fake).unwrap(), "Nothing matches “xylophone”");
        assert_eq!(sheet(&fake).filter, " xylophone ");
        assert!(!fake.space().tasks.values().any(|t| t.title == "Buy paint"));
        // clearing the filter goes back to the choice, and Enter works
        filter(&mut fake, "");
        assert_eq!(error(&fake), None);
        assert_eq!(chosen(&fake).1, "Work › Week");
        add(&mut fake, "Buy paint");
        assert_eq!(task(&fake, "Buy paint").home.section, s.work_week);
    }
}

/// A section whose project is gone (deleted elsewhere meanwhile) is an
/// orphan: no place, chosen or recent.
#[test]
fn a_place_whose_project_is_gone_is_gone() {
    let (mut fake, s) = phone();
    place(&mut fake, s.home_month);
    add(&mut fake, "Buy paint");
    fake.command(QuickAdd);
    assert_eq!(sheet(&fake).places[1].heading, "Recent");
    place(&mut fake, s.home_month);
    fake.space.as_mut().unwrap().projects.remove(&s.home);
    assert!(fake.space().sections.contains_key(&s.home_month));
    assert_eq!(chosen(&fake).1, "Inbox");
    assert!(sheet(&fake).places.iter().all(|p| p.heading != "Recent"));
    // choosing it again does nothing
    place(&mut fake, s.home_month);
    add(&mut fake, "Buy glue");
    assert_eq!(task(&fake, "Buy glue").home.section, fake_inbox(&fake));
}
