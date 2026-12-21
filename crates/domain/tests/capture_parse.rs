//! Quick capture (PLAN §5): every token form, quoting, prefix matching,
//! unknown or ambiguous projects and sections, `@weekday` edges, and the
//! task it creates.

#[path = "recurrence_support/mod.rs"]
mod support;

use iwilldo_domain::capture::{Capture, parse_capture};
use iwilldo_domain::ops::{NewTask, Position};
use iwilldo_domain::{ErrorKind, Id, LocalDate, Nature, SpaceData, Weekday};
use proptest::prelude::*;
use support::*;

/// Wednesday.
fn today() -> LocalDate {
    d("2026-12-16")
}

/// Projects "Home" (sections "Week", "Week 2", "Month"; "Week" first),
/// "Home stuff" (section "Later"), "Hobbies" (no sections) and "Work"
/// ("Inbox zero").
fn space() -> SpaceData {
    let mut space = support::space();
    for (name, sections) in [
        (
            "Home",
            &[("Week", "a1"), ("Week 2", "a2"), ("Month", "a3")][..],
        ),
        ("Home stuff", &[("Later", "a1")][..]),
        ("Hobbies", &[][..]),
        ("Work", &[("Inbox zero", "a1")][..]),
    ] {
        let p = project(name);
        for (title, key) in sections {
            let mut s = section(&format!("{name}/{title}"), p.id);
            s.title = (*title).into();
            s.key = (*key).into();
            space.sections.insert(s.id, s);
        }
        space.projects.insert(p.id, p);
    }
    space
}

fn sec(project: &str, title: &str) -> Option<Id> {
    Some(id(&format!("{project}/{title}")))
}

fn parse(input: &str) -> Capture {
    parse_capture(input, today(), &space()).unwrap()
}

fn plain(title: &str) -> Capture {
    Capture {
        title: title.into(),
        ..Capture::default()
    }
}

#[test]
fn plain_text_is_an_inbox_task() {
    assert_eq!(parse("Buy milk"), plain("Buy milk"));
    assert_eq!(parse("  Buy \t milk\n now  "), plain("Buy milk now"));
    // Not tokens: bare sigils, `!`/`+` without a letter, mid-word sigils.
    assert_eq!(
        parse("Email me@x.dev about #, @, ! and + Wow!! +1 C#"),
        plain("Email me@x.dev about #, @, ! and + Wow!! +1 C#")
    );
}

#[test]
fn reads_every_date_form() {
    let date = |input: &str| parse(input).date;
    assert_eq!(date("x @today"), Some(today()));
    assert_eq!(date("x @Today"), Some(today()));
    assert_eq!(date("x @TOMORROW"), Some(d("2026-12-17")));
    assert_eq!(date("x @2026-12-24"), Some(d("2026-12-24")));
    assert_eq!(date("x @2025-01-01"), Some(d("2025-01-01")));
    assert_eq!(date("@thu x"), Some(d("2026-12-17")));
    assert_eq!(date("x @friday"), Some(d("2026-12-18")));
    assert_eq!(date("x @sun"), Some(d("2026-12-20")));
    assert_eq!(date("x @mon"), Some(d("2026-12-21")));
    assert_eq!(date("x @Tue"), Some(d("2026-12-22")));
    // Today is Wednesday: @wed is next week's.
    assert_eq!(date("x @wed"), Some(d("2026-12-23")));
    assert_eq!(date("x @wednesday"), Some(d("2026-12-23")));
    assert_eq!(parse("Call mom @tomorrow").title, "Call mom");
}

#[test]
fn keeps_unparsed_dates_in_the_title_with_a_warning() {
    for bad in [
        "@someday",
        "@2026-02-30",
        "@1899-12-31",
        "@2026-12-1",
        "@mo",
        "@wedn",
    ] {
        let c = parse(&format!("Pay rent {bad}"));
        assert_eq!(c.title, format!("Pay rent {bad}"));
        assert_eq!(c.date, None);
        assert_eq!(c.warnings.len(), 1, "{bad}");
        assert!(c.warnings[0].contains(bad), "{:?}", c.warnings);
    }
}

proptest! {
    /// `@weekday` is the next such day strictly after today, so on that
    /// weekday it is a week away.
    #[test]
    fn weekdays_are_the_next_such_day_after_today(offset in 0..3000i32, day in 0..7usize) {
        let today = d("2024-01-01").add_days(offset);
        let name = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"][day];
        let c = parse_capture(&format!("x @{name}"), today, &SpaceData::default()).unwrap();
        let date = c.date.unwrap();
        prop_assert_eq!(date.weekday(), Weekday::ALL[day]);
        let ahead = today.days_until(date);
        prop_assert!((1..=7).contains(&ahead));
        prop_assert_eq!(ahead == 7, today.weekday() == Weekday::ALL[day]);
    }
}

#[test]
fn reads_natures_and_the_stash() {
    assert_eq!(parse("x !r").nature, Some(Nature::Red));
    assert_eq!(parse("!G x").nature, Some(Nature::Green));
    assert!(parse("x +stash").stash);
    assert!(parse("+Stash x").stash);
    assert!(!parse("x").stash);

    let c = parse("x !red +later");
    assert_eq!(c.title, "x !red +later");
    assert_eq!((c.nature, c.stash), (None, false));
    assert_eq!(c.warnings.len(), 2, "{:?}", c.warnings);
}

#[test]
fn takes_tokens_anywhere() {
    let c = parse("!r Call @tomorrow the #home/month plumber +stash");
    assert_eq!(
        c,
        Capture {
            title: "Call the plumber".into(),
            date: Some(d("2026-12-17")),
            section: sec("Home", "Month"),
            nature: Some(Nature::Red),
            stash: true,
            warnings: vec![],
        }
    );
}

#[test]
fn matches_projects_exactly_first_then_by_unique_prefix() {
    // Exact (case-insensitive) beats the prefix "Home stuff" shares.
    assert_eq!(parse("x #home").section, sec("Home", "Week"));
    assert_eq!(parse("x #HOME").section, sec("Home", "Week"));
    assert_eq!(parse("x #wo").section, sec("Work", "Inbox zero"));
    assert_eq!(
        parse("x #\"home stuff\"").section,
        sec("Home stuff", "Later")
    );
    assert_eq!(
        parse("x #home\" stuff\"").section,
        sec("Home stuff", "Later")
    );
    assert_eq!(parse("x #home\\ ").section, None);
}

#[test]
fn leaves_an_unknown_or_ambiguous_project_in_the_title() {
    let c = parse("Fix sink #Hoem");
    assert_eq!((c.title.as_str(), c.section), ("Fix sink #Hoem", None));
    assert_eq!(c.warnings.len(), 1);
    assert!(c.warnings[0].contains("Hoem"));

    // "ho" prefixes Home, Home stuff and Hobbies.
    let c = parse("Fix sink #ho");
    assert_eq!((c.title.as_str(), c.section), ("Fix sink #ho", None));
    assert_eq!(c.warnings.len(), 1);
    assert!(
        c.warnings[0].contains("Hobbies, Home, Home stuff"),
        "{:?}",
        c.warnings
    );
}

#[test]
fn matches_sections_within_the_project() {
    assert_eq!(parse("x #Home/Month").section, sec("Home", "Month"));
    assert_eq!(parse("x #home/mo").section, sec("Home", "Month"));
    // Exact "Week" beats the prefix "Week 2".
    assert_eq!(parse("x #Home/week").section, sec("Home", "Week"));
    assert_eq!(parse("x #Home/\"Week 2\"").section, sec("Home", "Week 2"));
    assert_eq!(parse("x #Home/week\" 2\"").section, sec("Home", "Week 2"));
    assert_eq!(
        parse("x #\"Home stuff\"/la").section,
        sec("Home stuff", "Later")
    );
    // No section, or an empty one: the project's first.
    assert_eq!(parse("x #Home/").section, sec("Home", "Week"));
    // The first unquoted slash separates; a later one is the section's.
    let c = parse("x #Home/Week/2");
    assert_eq!(c.section, sec("Home", "Week"));
    assert_eq!(c.warnings.len(), 1, "{:?}", c.warnings);
}

#[test]
fn sends_an_unknown_or_ambiguous_section_to_the_first_one() {
    let c = parse("Fix sink #Home/Yesteryear");
    assert_eq!(
        (c.title.as_str(), c.section),
        ("Fix sink", sec("Home", "Week"))
    );
    assert_eq!(c.warnings.len(), 1);
    assert!(c.warnings[0].contains("Yesteryear"));

    // "w" prefixes Week and Week 2 (neither is exactly "w").
    let c = parse("Fix sink #Home/w");
    assert_eq!(
        (c.title.as_str(), c.section),
        ("Fix sink", sec("Home", "Week"))
    );
    assert!(c.warnings[0].contains("Week, Week 2"), "{:?}", c.warnings);
}

#[test]
fn sends_a_project_without_sections_to_the_inbox() {
    let c = parse("Paint #Hobbies");
    assert_eq!((c.title.as_str(), c.section), ("Paint", None));
    assert_eq!(c.warnings.len(), 1);
    assert!(c.warnings[0].contains("Hobbies"));
}

#[test]
fn keeps_malformed_project_tokens_in_the_title() {
    let c = parse("Plan #\"Home stuff trip");
    assert_eq!(c.title, "Plan #\"Home stuff trip");
    assert_eq!(c.section, None);
    assert_eq!(c.warnings.len(), 1);

    for empty in ["#\"\"", "#\" \"/Week", "#\" \""] {
        let c = parse(&format!("Plan {empty}"));
        assert_eq!(c.title, format!("Plan {empty}"));
        assert_eq!(c.warnings.len(), 1, "{empty}");
    }
    // Not a project token at all.
    assert_eq!(parse("Plan #/Week"), plain("Plan #/Week"));
}

#[test]
fn uses_the_last_of_repeated_tokens_with_a_warning() {
    let c = parse("x @mon @2026-12-31 !r !g #Work #Home");
    assert_eq!(c.title, "x");
    assert_eq!(c.date, Some(d("2026-12-31")));
    assert_eq!(c.nature, Some(Nature::Green));
    assert_eq!(c.section, sec("Home", "Week"));
    assert_eq!(c.warnings.len(), 3, "{:?}", c.warnings);
    // Repeating +stash is harmless.
    assert!(parse("x +stash +stash").warnings.is_empty());
}

#[test]
fn rejects_an_empty_title() {
    for input in ["", "   ", "@today #Home !r +stash"] {
        let err = parse_capture(input, today(), &space()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{input:?}");
    }
}

#[test]
fn creates_the_task_appended_to_its_section_day_and_stash() {
    assert_eq!(
        parse("Call the plumber @tomorrow #home/month !r +stash").into_new_task(),
        NewTask {
            title: "Call the plumber".into(),
            nature: Nature::Red,
            section: sec("Home", "Month"),
            position: Position::Last,
            day: Some((d("2026-12-17"), Position::Last)),
            stash: Some(Position::Last),
            ..NewTask::default()
        }
    );
    assert_eq!(
        parse("Buy milk").into_new_task(),
        NewTask {
            title: "Buy milk".into(),
            nature: Nature::Unknown,
            section: None,
            position: Position::Last,
            day: None,
            stash: None,
            ..NewTask::default()
        }
    );
}
