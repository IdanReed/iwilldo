//! IWillDo's generation rules beyond the fork's tests: every generated value
//! is a pure function of the template, its project and the date (deviation
//! `rec-2`), known ids are never regenerated (`rec-1`), `UNTIL` is an
//! inclusive local date (`rec-3`), sub-daily rules are rejected (`rec-4`),
//! and the generated keys put instances where the fork does.

mod recurrence_support;

use iwilldo_domain::fields::{ChecklistField, Field, TaskField, Write};
use iwilldo_domain::ids::{instance_checklist_id, instance_id};
use iwilldo_domain::order_key::key_between;
use iwilldo_domain::recurrence::{
    DEFAULT_RULE, generate_due, instance_day_key, instance_home_key, occurrences, upcoming,
    validate_rule,
};
use iwilldo_domain::{
    Assignee, ChecklistParent, Creator, DayPlacement, Home, Nature, TaskState, TemplateLink,
};
use recurrence_support::*;

#[test]
fn writes_every_instance_value_from_the_template_and_date() {
    let owner = user("owner");
    let (mut space, section) = space_with_section(Some(owner));
    let creator = Creator {
        user: Some(user("creator")),
        agent: Some(id("agent")),
    };
    let mut t = template(
        "Water plants",
        section,
        "FREQ=WEEKLY;BYDAY=MO",
        d("2026-03-02"),
    );
    t.description = "Template notes stay on the template".into();
    t.nature = Nature::Red;
    t.created_by = creator;
    t.home.key = "a0".into();
    let t = insert_template(&mut space, t);
    let item_creator = Creator {
        user: Some(user("someone")),
        agent: None,
    };
    for (name, key) in [("second", "a2"), ("first", "a1")] {
        let mut item = checklist_item(name, ChecklistParent::Template(t), key);
        item.done = true;
        item.checked_at = Some(5);
        item.created_by = item_creator;
        space.checklist.insert(item.id, item);
    }

    let date = d("2026-03-09");
    let run = generate_due(&space, date);
    let instance = instance_id(space.id, t, date);
    assert_eq!(
        run.instances.iter().map(|g| g.date).collect::<Vec<_>>(),
        [d("2026-03-02"), date]
    );
    let g = &run.instances[1];
    assert_eq!((g.template, g.id), (t, instance));
    let midnight = date.utc_midnight_ms();
    let task = |field| Write {
        id: instance,
        field: Field::Task(field),
    };
    let copy = |name: &str, field| Write {
        id: instance_checklist_id(space.id, instance, id(name)),
        field: Field::Checklist(field),
    };
    let mut expected = vec![
        task(TaskField::CreatedAt(midnight)),
        task(TaskField::Home(Home {
            section,
            key: instance_home_key("a0", t, date),
        })),
        task(TaskField::Title("Water plants".into())),
        task(TaskField::Description(String::new())),
        task(TaskField::State(TaskState::Todo)),
        task(TaskField::Nature(Nature::Red)),
        task(TaskField::Day(Some(DayPlacement {
            date,
            key: instance_day_key("a0", t),
        }))),
        task(TaskField::Assignee(Assignee::User(owner))),
        task(TaskField::ToggledAt(midnight)),
        task(TaskField::Template(Some(TemplateLink {
            template: t,
            date,
        }))),
        task(TaskField::CreatedBy(creator)),
    ];
    // The checklist in order, reset to todo, with deterministic ids.
    for (name, key) in [("first", "a1"), ("second", "a2")] {
        expected.extend([
            copy(name, ChecklistField::CreatedAt(midnight)),
            copy(
                name,
                ChecklistField::Parent(ChecklistParent::Task(instance)),
            ),
            copy(name, ChecklistField::Text(name.into())),
            copy(name, ChecklistField::Done(false)),
            copy(name, ChecklistField::CheckedAt(None)),
            copy(name, ChecklistField::Key(key.into())),
            copy(name, ChecklistField::CreatedBy(item_creator)),
        ]);
    }
    assert_eq!(g.writes, expected);

    apply_run(&mut space, &run);
    let generated = &space.tasks[&instance];
    assert_eq!(generated.stash, None);
    assert_eq!(generated.trashed_at, None);
}

#[test]
fn takes_the_templates_assignee_then_the_project_default() {
    let (owner, ada) = (user("owner"), user("ada"));
    let today = d("2026-03-01");
    let assignee_of = |template_assignee: Assignee, default: Option<_>| {
        let (mut space, section) = space_with_section(default);
        let mut t = template("t", section, DEFAULT_RULE, today);
        t.assignee = template_assignee;
        insert_template(&mut space, t);
        let run = generate_due(&space, today);
        apply_run(&mut space, &run);
        space.tasks.values().next().unwrap().assignee
    };
    assert_eq!(
        assignee_of(Assignee::User(ada), Some(owner)),
        Assignee::User(ada)
    );
    // "Anyone" was chosen: the default never overwrites it.
    assert_eq!(assignee_of(Assignee::Anyone, Some(owner)), Assignee::Anyone);
    assert_eq!(
        assignee_of(Assignee::Unset, Some(owner)),
        Assignee::User(owner)
    );
    assert_eq!(assignee_of(Assignee::Unset, None), Assignee::Unset);

    // A template whose section is gone (concurrent delete) still generates.
    let (mut space, _) = space_with_section(Some(owner));
    insert_template(&mut space, template("t", id("gone"), DEFAULT_RULE, today));
    let mut run = generate_due(&space, today);
    assert_eq!(run.instances.len(), 1);
    apply_run(&mut space, &run);
    run = generate_due(&space, today);
    assert!(run.instances.is_empty());
}

/// Deviation rec-1: the fork regenerates a deleted instance whose day is
/// still in the scan; IWillDo skips any id the space knows.
#[test]
fn never_regenerates_an_instance_the_space_knows() {
    let (mut space, section) = space_with_section(None);
    let today = d("2026-03-04");
    let t = insert_template(
        &mut space,
        template("daily", section, DEFAULT_RULE, d("2026-03-01")),
    );
    let space_id = space.id;
    let id_on = |date: &str| instance_id(space_id, t, d(date));

    // Mar 1: edited and done; Mar 2: trashed; Mar 3: deleted for good;
    // Mar 4: arrived half-synced (incomplete).
    let mut edited = task("edited", section);
    edited.id = id_on("2026-03-01");
    edited.title = "Renamed".into();
    edited.state = TaskState::Done;
    edited.day = None;
    insert_task(&mut space, edited);
    let mut trashed = task("trashed", section);
    trashed.id = id_on("2026-03-02");
    trashed.trashed_at = Some(1);
    insert_task(&mut space, trashed);
    space.tombstones.insert(id_on("2026-03-03"));
    space.incomplete.insert(
        id_on("2026-03-04"),
        vec![Field::Task(TaskField::Title("partial".into()))],
    );

    let run = generate_due(&space, today);
    assert!(run.instances.is_empty(), "{:?}", run.instances);
    // Nothing generated, so the checkpoint stays.
    assert!(run.checkpoints.is_empty());
    assert!(upcoming(&space, d("2026-03-01"), today).is_empty());
    assert_eq!(space.tasks[&id_on("2026-03-01")].title, "Renamed");
}

#[test]
fn skips_templates_whose_rule_does_not_parse_and_generates_the_rest() {
    let (mut space, section) = space_with_section(None);
    let today = d("2026-03-01");
    let broken = insert_template(
        &mut space,
        template("broken", section, "FREQ=SOMETIMES", today),
    );
    let fine = insert_template(&mut space, template("fine", section, DEFAULT_RULE, today));
    let run = generate_due(&space, today);
    assert_eq!(run.skipped, [broken]);
    assert_eq!(
        run.instances.iter().map(|g| g.template).collect::<Vec<_>>(),
        [fine]
    );
}

#[test]
fn generates_nothing_before_the_start_or_the_checkpoint() {
    let (mut space, section) = space_with_section(None);
    let mut t = template("t", section, DEFAULT_RULE, d("2026-03-10"));
    t.checkpoint = d("2026-03-10");
    insert_template(&mut space, t);
    assert!(generate_due(&space, d("2026-03-09")).instances.is_empty());

    let (mut space, section) = space_with_section(None);
    let mut t = template("t", section, DEFAULT_RULE, d("2026-03-01"));
    t.checkpoint = d("2026-03-10");
    insert_template(&mut space, t);
    let run = generate_due(&space, d("2026-03-10"));
    assert_eq!(
        run.instances.iter().map(|g| g.date).collect::<Vec<_>>(),
        [d("2026-03-10")]
    );
}

#[test]
fn puts_later_occurrences_closer_to_the_template_and_before_its_next_sibling() {
    let (mut space, section) = space_with_section(None);
    let mut daily = template("daily", section, DEFAULT_RULE, d("2026-03-01"));
    daily.home.key = key_between(None, None).unwrap();
    let mut next = task("next sibling", section);
    next.home.key = key_between(Some(&daily.home.key), None).unwrap();
    let t = insert_template(&mut space, daily);
    insert_task(&mut space, next.clone());
    let run = generate_due(&space, d("2026-03-03"));
    apply_run(&mut space, &run);

    let mut section_items: Vec<(String, String)> = space
        .tasks
        .values()
        .map(|task| (task.home.key.clone(), task.title.clone()))
        .chain([(space.templates[&t].home.key.clone(), "template".into())])
        .collect();
    section_items.sort();
    let order: Vec<_> = section_items.into_iter().map(|(_, title)| title).collect();
    assert_eq!(
        order,
        ["template", "daily", "daily", "daily", "next sibling"]
    );
    let keys: Vec<_> = ["2026-03-03", "2026-03-02", "2026-03-01"]
        .iter()
        .map(|date| {
            space.tasks[&instance_id(space.id, t, d(date))]
                .home
                .key
                .clone()
        })
        .collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]), "{keys:?}");
}

#[test]
fn puts_instances_on_top_of_the_day_in_template_order() {
    // A day planned with the plain key functions: appended, and one task
    // moved to the top.
    let first = key_between(None, None).unwrap();
    let second = key_between(Some(&first), None).unwrap();
    let top = key_between(None, Some(&first)).unwrap();
    for template_key in ["a0", "a1", "V", "0V", "a0V", "zzz"] {
        let key = instance_day_key(template_key, id(template_key));
        assert!(
            key < top && key < first && key < second,
            "{template_key}: {key}"
        );
    }
    // In template-key order, whichever templates (tags) they belong to.
    for (a, b) in [("x", "y"), ("y", "x")] {
        assert!(instance_day_key("a0", id(a)) < instance_day_key("a0V", id(b)));
        assert!(instance_day_key("a0V", id(a)) < instance_day_key("a1", id(b)));
        assert!(instance_day_key("V", id(a)) < instance_day_key("a0", id(b)));
        assert!(instance_day_key("a", id(a)) < instance_day_key("a0", id(b)));
    }
    // Equal template keys never tie (review M1 #3).
    assert_ne!(
        instance_day_key("V", id("x")),
        instance_day_key("V", id("y"))
    );
}

#[test]
fn lists_upcoming_occurrences_by_date_then_template_order() {
    let (mut space, section) = space_with_section(None);
    let start = d("2026-03-01");
    let mut late = template("late", section, DEFAULT_RULE, start);
    late.home.key = "b".into();
    let mut early = template("early", section, "FREQ=DAILY;INTERVAL=2", start);
    early.home.key = "a".into();
    let late = insert_template(&mut space, late);
    let early = insert_template(&mut space, early);
    let found: Vec<_> = upcoming(&space, d("2026-03-01"), d("2026-03-03"))
        .into_iter()
        .map(|o| (o.date, o.template, o.id))
        .collect();
    let at = |date: &str, t| (d(date), t, instance_id(space.id, t, d(date)));
    assert_eq!(
        found,
        [
            at("2026-03-01", early),
            at("2026-03-01", late),
            at("2026-03-02", late),
            at("2026-03-03", early),
            at("2026-03-03", late),
        ]
    );
    // Projections are read-only: nothing changed.
    assert!(space.tasks.is_empty());
}

#[test]
fn reads_until_as_an_inclusive_local_date() {
    // Deviation rec-3. The fork's web modal stored local midnight in UTC:
    // east of UTC that is the evening before, west of UTC the morning of.
    let (_, section) = space_with_section(None);
    let start = d("2026-03-01");
    let last = |rule: &str| {
        let t = template("t", section, rule, start);
        occurrences(&t, start, d("2026-03-31"))
            .unwrap()
            .last()
            .copied()
    };
    assert_eq!(last("FREQ=DAILY;UNTIL=20260310"), Some(d("2026-03-10")));
    assert_eq!(
        last("FREQ=DAILY;UNTIL=20260310T000000Z"),
        Some(d("2026-03-10"))
    );
    assert_eq!(
        last("FREQ=DAILY;UNTIL=20260310T235959Z"),
        Some(d("2026-03-10"))
    );
    assert_eq!(
        last("FREQ=DAILY;UNTIL=20260309T220000Z"),
        Some(d("2026-03-09"))
    );
    assert_eq!(
        last("FREQ=DAILY;UNTIL=20260310T050000Z"),
        Some(d("2026-03-10"))
    );
    assert_eq!(last("FREQ=DAILY;UNTIL=20260228"), None);
}

#[test]
fn ignores_dtstart_and_starts_on_the_templates_start_date() {
    let (_, section) = space_with_section(None);
    let t = template(
        "t",
        section,
        "DTSTART;TZID=Europe/Berlin:20200101T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2",
        d("2026-03-04"),
    );
    assert_eq!(
        occurrences(&t, d("2026-01-01"), d("2026-03-31")).unwrap(),
        [d("2026-03-04"), d("2026-03-18")]
    );
}

#[test]
fn validates_daily_or_coarser_rules_only() {
    for ok in [
        DEFAULT_RULE,
        "RRULE:FREQ=DAILY;INTERVAL=1",
        "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE",
        "RRULE:FREQ=YEARLY;INTERVAL=1;BYMONTH=3;BYMONTHDAY=5;COUNT=5",
        "FREQ=MONTHLY;UNTIL=20261224T220000Z",
        "DTSTART:20260301T100000Z\nRRULE:FREQ=DAILY",
    ] {
        assert!(validate_rule(ok).is_ok(), "{ok}");
    }
    // Deviation rec-4: sub-daily rules and times of day.
    for bad in [
        "FREQ=HOURLY",
        "FREQ=MINUTELY;INTERVAL=10",
        "FREQ=SECONDLY",
        "FREQ=DAILY;BYHOUR=9",
        "FREQ=DAILY;BYMINUTE=30",
        "FREQ=DAILY;BYSECOND=1",
        "",
        "INTERVAL=1",
        "RRULE:",
        "FREQ=DAILY;NOPE=1",
        "EXDATE:20260301\nRRULE:FREQ=DAILY",
    ] {
        let err = validate_rule(bad).unwrap_err();
        assert_eq!(err.message, "Invalid RFC 5545 recurrence rule", "{bad:?}");
    }
}

#[test]
fn rules_that_never_occur_stay_cheap() {
    // February 30th: the iteration stops at the crate's loop limit.
    let (_, section) = space_with_section(None);
    for rule in [
        "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30",
        "FREQ=MONTHLY;BYMONTH=2;BYMONTHDAY=31",
    ] {
        let t = template("t", section, rule, d("2026-01-01"));
        let started = std::time::Instant::now();
        assert_eq!(
            occurrences(&t, d("2026-01-01"), d("2026-12-31")).unwrap(),
            []
        );
        assert!(
            started.elapsed().as_secs() < 5,
            "{rule}: {:?}",
            started.elapsed()
        );
    }
}

/// The writes materialise through `SpaceData::apply` (registers, as they
/// sync) into exactly the rows the generation tests check field by field.
#[test]
fn applied_writes_materialise_the_generated_rows() {
    let (mut space, section) = space_with_section(Some(user("owner")));
    let mut t = template("t", section, "FREQ=WEEKLY;BYDAY=MO,TH", d("2026-03-02"));
    t.nature = Nature::Green;
    t.created_by = Creator {
        user: Some(user("creator")),
        agent: None,
    };
    let t = insert_template(&mut space, t);
    for (name, key) in [("one", "a1"), ("two", "a2")] {
        let item = checklist_item(name, ChecklistParent::Template(t), key);
        space.checklist.insert(item.id, item);
    }
    let run = generate_due(&space, d("2026-03-12"));
    assert_eq!(run.instances.len(), 4);

    let mut by_fields = space.clone();
    apply_run(&mut by_fields, &run);
    let writes: Vec<Write> = run
        .instances
        .iter()
        .flat_map(|g| g.writes.clone())
        .chain(run.checkpoints.clone())
        .collect();
    space.apply(&writes);
    assert_eq!(space.tasks, by_fields.tasks);
    assert_eq!(space.checklist, by_fields.checklist);
    assert_eq!(space.templates, by_fields.templates);
    assert!(space.incomplete.is_empty());
    assert!(generate_due(&space, d("2026-03-12")).instances.is_empty());
}
