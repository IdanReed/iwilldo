//! `Change::validate` / `validate_shape`: one test per bound (ADR 0002
//! §Sync "Validation").

mod common;

use common::id;
use iwilldo_domain::{
    ChecklistField, DayPlacement, Field, FolderField, Home, Id, LocalDate, ProjectField,
    SectionField, TaskField, TemplateField, order_key::MAX_KEY_LEN,
};
use iwilldo_sync::{
    Change, Hlc, MAX_CLOCK_DRIFT_MS, MAX_TEXT_LEN, MAX_TITLE_LEN, max_timestamp_ms,
    min_timestamp_ms,
};

const NOW: i64 = 1_800_000_000_000;

fn stamp() -> Hlc {
    Hlc {
        wall_ms: NOW,
        counter: 0,
        node: 7,
    }
}

fn change(field: Field) -> Change {
    Change {
        id: id(42),
        field,
        hlc: stamp(),
    }
}

fn ok(field: Field) {
    let c = change(field);
    assert_eq!(c.validate(NOW), Ok(()), "{c:?}");
    assert_eq!(c.validate_shape(), Ok(()), "{c:?}");
}

fn bad(field: Field) {
    let c = change(field);
    assert!(c.validate(NOW).is_err(), "accepted {c:?}");
    assert!(c.validate_shape().is_err(), "accepted {c:?}");
}

fn date(y: i32, m: u32, d: u32) -> LocalDate {
    LocalDate::from_ymd(y, m, d).unwrap()
}

fn home(key: &str) -> Home {
    Home {
        section: id(9),
        key: key.into(),
    }
}

/// Every one-line text field (titles, checklist text, icons).
fn title_fields(v: &str) -> Vec<Field> {
    vec![
        Field::Folder(FolderField::Title(v.into())),
        Field::Project(ProjectField::Title(v.into())),
        Field::Project(ProjectField::Icon(v.into())),
        Field::Section(SectionField::Title(v.into())),
        Field::Task(TaskField::Title(v.into())),
        Field::Checklist(ChecklistField::Text(v.into())),
        Field::Template(TemplateField::Title(v.into())),
    ]
}

fn description_fields(v: &str) -> Vec<Field> {
    vec![
        Field::Task(TaskField::Description(v.into())),
        Field::Template(TemplateField::Description(v.into())),
    ]
}

/// Every order-key-carrying field.
fn key_fields(k: &str) -> Vec<Field> {
    vec![
        Field::Folder(FolderField::Key(k.into())),
        Field::Project(ProjectField::Key(k.into())),
        Field::Section(SectionField::Key(k.into())),
        Field::Checklist(ChecklistField::Key(k.into())),
        Field::Task(TaskField::Home(home(k))),
        Field::Task(TaskField::Day(Some(DayPlacement {
            date: date(2026, 12, 21),
            key: k.into(),
        }))),
        Field::Task(TaskField::Stash(Some(k.into()))),
        Field::Template(TemplateField::Home(home(k))),
    ]
}

/// Every Unix-millisecond timestamp field.
fn timestamp_fields(t: i64) -> Vec<Field> {
    vec![
        Field::Folder(FolderField::CreatedAt(t)),
        Field::Project(ProjectField::CreatedAt(t)),
        Field::Section(SectionField::CreatedAt(t)),
        Field::Task(TaskField::CreatedAt(t)),
        Field::Task(TaskField::ToggledAt(t)),
        Field::Task(TaskField::TrashedAt(Some(t))),
        Field::Checklist(ChecklistField::CreatedAt(t)),
        Field::Checklist(ChecklistField::CheckedAt(Some(t))),
        Field::Template(TemplateField::CreatedAt(t)),
    ]
}

#[test]
fn accepts_ordinary_changes() {
    for f in title_fields("Buy milk ✓")
        .into_iter()
        .chain(description_fields("line one\n\n- [ ] line two"))
        .chain(key_fields("V"))
        .chain(key_fields("a1Xk9"))
        .chain(timestamp_fields(NOW))
        .chain([
            Field::Task(TaskField::Day(None)),
            Field::Task(TaskField::Stash(None)),
            Field::Task(TaskField::TrashedAt(None)),
            Field::Task(TaskField::Deleted(true)),
            Field::Project(ProjectField::Color(None)),
            Field::Template(TemplateField::Start(date(2026, 1, 1))),
            Field::Template(TemplateField::Checkpoint(date(2199, 12, 31))),
        ])
    {
        ok(f);
    }
}

#[test]
fn titles_are_bounded_and_one_line() {
    let max = "x".repeat(MAX_TITLE_LEN);
    let over = "x".repeat(MAX_TITLE_LEN + 1);
    // A multi-byte character counts by bytes.
    let over_utf8 = "é".repeat(MAX_TITLE_LEN / 2) + "x";
    for f in title_fields(&max) {
        ok(f);
    }
    for v in [over.as_str(), over_utf8.as_str(), "a\nb", "a\rb", "\n"] {
        for f in title_fields(v) {
            bad(f);
        }
    }
    ok(Field::Task(TaskField::Title(String::new())));
}

#[test]
fn descriptions_are_bounded() {
    for f in description_fields(&"x".repeat(MAX_TEXT_LEN)) {
        ok(f);
    }
    for f in description_fields(&"x".repeat(MAX_TEXT_LEN + 1)) {
        bad(f);
    }
}

#[test]
fn colours_are_presets_or_hex() {
    for c in [
        "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink", "#a1b2c3", "#A1B2C3",
    ] {
        ok(Field::Project(ProjectField::Color(Some(c.into()))));
    }
    for c in [
        "", "magenta", "Red", "#12345", "#1234567", "#gg0000", "a1b2c3", "#a1b2c",
    ] {
        bad(Field::Project(ProjectField::Color(Some(c.into()))));
    }
}

#[test]
fn order_keys_must_be_valid() {
    let long = "z".repeat(MAX_KEY_LEN + 1);
    for k in ["", "a b", "é", "a-b", long.as_str()] {
        for f in key_fields(k) {
            bad(f);
        }
    }
}

#[test]
fn timestamps_stay_within_1900_to_2199() {
    for t in [min_timestamp_ms(), max_timestamp_ms(), 0, NOW] {
        for f in timestamp_fields(t) {
            ok(f);
        }
    }
    for t in [
        min_timestamp_ms() - 1,
        max_timestamp_ms() + 1,
        i64::MIN,
        i64::MAX,
    ] {
        for f in timestamp_fields(t) {
            bad(f);
        }
    }
    assert_eq!(min_timestamp_ms(), -2_208_988_800_000);
    assert_eq!(max_timestamp_ms(), 7_258_118_399_999);
}

#[test]
fn dates_outside_the_range_never_decode() {
    let wire = |date: &str| {
        format!(
            r#"{{"id":"00000000-0000-0000-0000-00000000002a","field":{{"template":{{"start":"{date}"}}}},"hlc":{{"wall_ms":1,"counter":0,"node":1}}}}"#
        )
    };
    assert!(serde_json::from_str::<Change>(&wire("2026-12-20")).is_ok());
    for d in ["1899-12-31", "2200-01-01", "2026-02-30", "26-12-20"] {
        assert!(serde_json::from_str::<Change>(&wire(d)).is_err(), "{d}");
    }
}

#[test]
fn ids_are_uuids() {
    let wire = |id: &str| {
        format!(
            r#"{{"id":"{id}","field":{{"task":{{"title":"t"}}}},"hlc":{{"wall_ms":1,"counter":0,"node":1}}}}"#
        )
    };
    assert!(serde_json::from_str::<Change>(&wire("0190f5a4-1b2c-7d3e-8f40-123456789abc")).is_ok());
    for bad_id in ["", "x", "../etc", "0190f5a4-1b2c-7d3e-8f40-123456789abcd"] {
        assert!(
            serde_json::from_str::<Change>(&wire(bad_id)).is_err(),
            "{bad_id}"
        );
    }
    let mut c = change(Field::Task(TaskField::Title("t".into())));
    c.id = Id::NIL;
    assert!(c.validate_shape().is_err(), "the nil id is never an entity");
}

#[test]
fn stamps_need_a_node_or_a_generated_stamp() {
    let title = Field::Task(TaskField::Title("t".into()));
    let with = |hlc: Hlc| Change {
        id: id(42),
        field: title.clone(),
        hlc,
    };
    assert!(with(Hlc { node: 0, ..stamp() }).validate(NOW).is_err());
    assert!(with(Hlc::ZERO).validate(NOW).is_err());
    assert!(
        with(Hlc {
            wall_ms: 0,
            ..stamp()
        })
        .validate(NOW)
        .is_err()
    );
    assert!(
        with(Hlc {
            wall_ms: -5,
            ..stamp()
        })
        .validate(NOW)
        .is_err()
    );
    assert!(
        with(Hlc {
            counter: u32::MAX,
            ..stamp()
        })
        .validate(NOW)
        .is_err()
    );
    assert_eq!(
        with(Hlc {
            counter: u32::MAX - 1,
            ..stamp()
        })
        .validate(NOW),
        Ok(())
    );
    // Generated stamps (node 0) are accepted, even for 1900.
    for d in [date(2026, 12, 20), date(1900, 1, 1)] {
        assert_eq!(with(Hlc::generated(d)).validate(NOW), Ok(()), "{d}");
    }
    // Generation never runs ahead, so a far-future generated stamp is drift.
    let future = with(Hlc::generated(date(2199, 12, 31)));
    assert_eq!(future.validate_shape(), Ok(()));
    assert!(future.validate(NOW).is_err());
    // Node 0 off a day boundary is not a generated stamp.
    let g = Hlc::generated(date(2026, 12, 20));
    assert!(
        with(Hlc {
            wall_ms: g.wall_ms + 1,
            ..g
        })
        .validate(NOW)
        .is_err()
    );
    assert!(with(Hlc { counter: 1, ..g }).validate(NOW).is_err());
}

/// Review M1 #10: `Hlc::generated` of 1970-01-03 was `Hlc::ZERO` (and
/// earlier dates negative), so validation refused a generation batch made
/// near the epoch. Stamps for dates up to 1970-01-03 clamp to `wall_ms = 1`.
#[test]
fn generated_stamps_near_the_epoch_are_valid_and_never_zero() {
    let title = Field::Task(TaskField::Title("t".into()));
    let mut d = date(1969, 12, 20);
    while d <= date(1970, 1, 10) {
        let g = Hlc::generated(d);
        assert_ne!(g, Hlc::ZERO, "{d}");
        assert!(g.wall_ms >= 1, "{d}: {g:?}");
        assert!(g.is_generated(), "{d}: {g:?}");
        let c = Change {
            id: id(42),
            field: title.clone(),
            hlc: g,
        };
        assert_eq!(c.validate(NOW), Ok(()), "{d}");
        // Still older than any real edit of the instance: one made once its
        // day has started somewhere (UTC midnight - 14 h), at least 1 ms.
        let real = Hlc {
            wall_ms: (d.utc_midnight_ms() - 14 * 3_600_000).max(1),
            counter: 0,
            node: 1,
        };
        assert!(g < real, "{d}");
        d = d.add_days(1);
    }
    for d in [date(1900, 1, 1), date(1969, 12, 31), date(1970, 1, 3)] {
        assert_eq!(Hlc::generated(d).wall_ms, 1, "{d}");
    }
    assert_eq!(
        Hlc::generated(date(1970, 1, 4)).wall_ms,
        iwilldo_domain::DAY_MS
    );
    // Only the clamp and day boundaries are generated stamps.
    for wall_ms in [2, -iwilldo_domain::DAY_MS, 0] {
        let off = Hlc {
            wall_ms,
            counter: 0,
            node: 0,
        };
        assert!(!off.is_generated(), "{off:?}");
    }
}

#[test]
fn stamps_may_run_at_most_a_day_ahead_of_the_server() {
    let title = Field::Task(TaskField::Title("t".into()));
    let at = |wall_ms: i64| Change {
        id: id(42),
        field: title.clone(),
        hlc: Hlc {
            wall_ms,
            counter: 0,
            node: 7,
        },
    };
    assert_eq!(at(NOW + MAX_CLOCK_DRIFT_MS).validate(NOW), Ok(()));
    let ahead = at(NOW + MAX_CLOCK_DRIFT_MS + 1);
    assert!(ahead.validate(NOW).is_err());
    assert_eq!(
        ahead.validate_shape(),
        Ok(()),
        "devices skip the drift check"
    );
    // Old stamps are fine (imports, re-sends after a server restore).
    assert_eq!(at(1).validate(NOW), Ok(()));
}

#[test]
fn errors_name_the_change() {
    let c = change(Field::Project(ProjectField::Color(Some("magenta".into()))));
    let e = c.validate(NOW).unwrap_err();
    assert_eq!(e.id, id(42));
    assert_eq!(e.field, "project.color");
    assert!(e.reason.contains("magenta"), "{}", e.reason);
    assert!(
        e.to_string()
            .starts_with("invalid change to project.color 00000000-0000-0000-0000-00000000002a:"),
        "{e}"
    );
}
