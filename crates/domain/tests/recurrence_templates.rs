//! Port of the fork's `apps/slices/src/space/taskTemplates.test.ts`, plus the
//! recurrence cases of `assignees.test.ts:160` and `taskTime.test.ts:165,
//! :215`. The fork's tests mock a device time zone and pass instants; here
//! the device's local "today", the template's start and its checkpoint are
//! those instants' local dates in that zone (`local_date`), which is what
//! the fork's abstract-UTC-day model reduces daily-or-coarser rules to.
//! Sub-daily rules (HOURLY, MINUTELY) are rejected (deviation `rec-4`), so
//! the fork's tests built on them become rejection tests.

mod recurrence_support;

use iwilldo_domain::fields::{Field, TaskField, TemplateField, Write};
use iwilldo_domain::ids::{IdSource, instance_id};
use iwilldo_domain::ops::{Ctx, convert_to_template};
use iwilldo_domain::recurrence::{
    DEFAULT_RULE, GENERATION_WINDOW_DAYS, Generated, generate_due, generate_template, upcoming,
    validate_rule,
};
use iwilldo_domain::{
    Assignee, Creator, DAY_MS, ErrorKind, Id, LocalDate, Nature, SpaceData, TemplateLink,
};
use recurrence_support::*;

fn dates(instances: &[Generated]) -> Vec<LocalDate> {
    instances.iter().map(|g| g.date).collect()
}

fn ids(instances: &[Generated]) -> Vec<Id> {
    instances.iter().map(|g| g.id).collect()
}

fn task_field<'a>(g: &'a Generated, pick: impl Fn(&'a TaskField) -> bool) -> &'a TaskField {
    g.writes
        .iter()
        .find_map(|w| match &w.field {
            Field::Task(f) if w.id == g.id && pick(f) => Some(f),
            _ => None,
        })
        .expect("field written")
}

fn created_at(g: &Generated) -> i64 {
    match task_field(g, |f| matches!(f, TaskField::CreatedAt(_))) {
        TaskField::CreatedAt(v) => *v,
        _ => unreachable!(),
    }
}

fn assignee(g: &Generated) -> Assignee {
    match task_field(g, |f| matches!(f, TaskField::Assignee(_))) {
        TaskField::Assignee(v) => *v,
        _ => unreachable!(),
    }
}

/// A space holding one daily template (the fork's tests' `insertTemplate`):
/// started at `created` and checkpointed at `checkpoint` on a device
/// `offset` minutes west of UTC.
fn one_template(
    name: &str,
    rule: &str,
    created: &str,
    checkpoint: &str,
    offset: i64,
) -> (SpaceData, Id) {
    let (mut space, section) = space_with_section(None);
    let mut t = template(name, section, rule, local_date(created, offset));
    t.checkpoint = local_date(checkpoint, offset);
    t.created_at = ms(created);
    let id = insert_template(&mut space, t);
    (space, id)
}

// taskTemplates.test.ts:134 "generates one task when the spring clock change
// maps two occurrences to one instant". Adapted (rec-4): an HOURLY rule is
// invalid, so the template is skipped instead of generating over the DST jump.
#[test]
fn rejects_the_hourly_rule_the_fork_expanded_over_the_spring_clock_change() {
    let err = validate_rule("FREQ=HOURLY").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert_eq!(err.message, "Invalid RFC 5545 recurrence rule");
    // New York, after the jump (UTC-4).
    let (space, t) = one_template(
        "spring-hourly",
        "FREQ=HOURLY",
        "2026-03-08T08:30:00Z",
        "2026-03-08T08:30:00Z",
        240,
    );
    let today = local_date("2026-03-08T12:00:00Z", 240);
    let run = generate_template(&space, t, today);
    assert!(run.instances.is_empty());
    assert!(run.checkpoints.is_empty());
    assert_eq!(run.skipped, [t]);
    assert!(upcoming(&space, today, today.add_days(7)).is_empty());
}

// taskTemplates.test.ts:168 "generates tasks with the SAME IDs regardless of
// timezone".
#[test]
fn generates_the_same_ids_regardless_of_time_zone() {
    let run_in = |offset| {
        let (space, t) = one_template(
            "template-tz-test",
            "RRULE:FREQ=DAILY;INTERVAL=1",
            "2026-03-01T10:00:00Z",
            "2026-03-01T10:00:00Z",
            offset,
        );
        generate_template(&space, t, local_date("2026-03-04T10:00:00Z", offset)).instances
    };
    let utc_plus_3 = run_in(-180);
    let utc_minus_5 = run_in(300);
    assert_eq!(utc_plus_3.len(), utc_minus_5.len());
    assert!(!utc_plus_3.is_empty());
    assert_eq!(ids(&utc_plus_3), ids(&utc_minus_5));
    assert_eq!(
        dates(&utc_plus_3),
        [
            d("2026-03-01"),
            d("2026-03-02"),
            d("2026-03-03"),
            d("2026-03-04")
        ]
    );
}

// taskTemplates.test.ts:211 "generates deterministic IDs despite 10-second
// clock drift between devices".
#[test]
fn generates_the_same_ids_despite_clock_drift_between_devices() {
    let run_at = |now: &str, offset| {
        let (space, t) = one_template(
            "template-drift-test",
            "RRULE:FREQ=DAILY;INTERVAL=1",
            "2026-03-01T10:00:00Z",
            "2026-03-01T10:00:00Z",
            offset,
        );
        generate_template(&space, t, local_date(now, offset)).instances
    };
    let a = run_at("2026-03-04T17:05:00Z", -180);
    let b = run_at("2026-03-04T17:05:10Z", 300);
    assert_eq!(a.len(), b.len());
    assert!(!a.is_empty());
    assert_eq!(ids(&a), ids(&b));
    assert_eq!(dates(&a), dates(&b));
    // And every value, not only the ids (deviation rec-2).
    assert_eq!(a, b);
}

// taskTemplates.test.ts:253 "generates deterministic IDs despite 10-second
// clock drift with MINUTELY rule". Adapted (rec-4): MINUTELY is invalid, so
// neither device generates anything (and nothing can duplicate after sync).
#[test]
fn rejects_the_minutely_rule_on_drifting_devices() {
    assert!(validate_rule("RRULE:FREQ=MINUTELY;INTERVAL=1").is_err());
    for (now, offset) in [
        ("2026-03-04T17:05:00Z", -180),
        ("2026-03-04T17:05:10Z", 300),
    ] {
        let (space, t) = one_template(
            "template-minutely-drift",
            "RRULE:FREQ=MINUTELY;INTERVAL=1",
            "2026-03-04T17:00:00Z",
            "2026-03-04T17:00:00Z",
            offset,
        );
        let run = generate_template(&space, t, local_date(now, offset));
        assert!(run.instances.is_empty());
        assert_eq!(run.skipped, [t]);
    }
}

// taskTemplates.test.ts:302 "caps generation window to 2 weeks for a
// 10-minute rule after 1 year offline". Adapted (rec-4): the 10-minute rule
// is invalid; the cap itself is checked with a daily rule: after a year
// offline only today and the 14 days before it are filled in.
#[test]
fn caps_the_generation_window_to_two_weeks_after_a_year_offline() {
    assert!(validate_rule("RRULE:FREQ=MINUTELY;INTERVAL=10").is_err());

    let (space, t) = one_template(
        "template-cap-test",
        "RRULE:FREQ=DAILY;INTERVAL=1",
        "2025-03-05T10:00:00Z",
        "2025-03-05T10:00:00Z",
        0,
    );
    let today = local_date("2026-03-05T10:00:00Z", 0);
    let run = generate_template(&space, t, today);
    let two_weeks_ago = today.add_days(-GENERATION_WINDOW_DAYS);
    assert!(!run.instances.is_empty());
    assert!(run.instances.len() <= GENERATION_WINDOW_DAYS as usize + 1);
    for g in &run.instances {
        assert!(g.date >= two_weeks_ago, "{:?}", g.date);
    }
    assert_eq!(run.instances.first().unwrap().date, two_weeks_ago);
    assert_eq!(run.instances.last().unwrap().date, today);
}

// taskTemplates.test.ts:338 "generates daily tasks at day start (midnight
// local), not at template creation time".
#[test]
fn generates_daily_tasks_at_day_start_not_at_creation_time() {
    let (space, t) = one_template(
        "template-daystart-test",
        "RRULE:FREQ=DAILY;INTERVAL=1",
        "2026-03-01T14:30:00Z",
        "2026-03-01T14:30:00Z",
        0,
    );
    let run = generate_template(&space, t, local_date("2026-03-03T08:00:00Z", 0));
    assert!(!run.instances.is_empty());
    for g in &run.instances {
        // templateDate / createdAt: midnight UTC of the occurrence's date.
        assert_eq!(created_at(g).rem_euclid(DAY_MS), 0);
        assert_eq!(created_at(g), g.date.utc_midnight_ms());
        assert_eq!(
            task_field(g, |f| matches!(f, TaskField::Template(_))),
            &TaskField::Template(Some(TemplateLink {
                template: t,
                date: g.date
            }))
        );
        assert_eq!(g.id, instance_id(space.id, t, g.date));
    }
}

// taskTemplates.test.ts:376 "daily task at midnight is generated when local
// time passes midnight".
#[test]
fn generates_the_midnight_task_once_local_time_passes_midnight() {
    let (space, t) = one_template(
        "template-midnight-gen",
        "RRULE:FREQ=DAILY;INTERVAL=1",
        "2026-03-01T10:00:00Z",
        "2026-03-01T10:00:00Z",
        -180,
    );
    // 00:05 on Mar 2 in UTC+3.
    let run = generate_template(&space, t, local_date("2026-03-01T21:05:00Z", -180));
    assert_eq!(run.instances.len(), 2);
    assert_eq!(dates(&run.instances), [d("2026-03-01"), d("2026-03-02")]);
    for g in &run.instances {
        assert_eq!(created_at(g).rem_euclid(DAY_MS), 0);
    }
}

// taskTemplates.test.ts:416 "daily task for next day is NOT generated before
// local midnight".
#[test]
fn does_not_generate_the_next_day_before_local_midnight() {
    let (space, t) = one_template(
        "template-before-midnight",
        "RRULE:FREQ=DAILY;INTERVAL=1",
        "2026-03-01T10:00:00Z",
        "2026-03-01T10:00:00Z",
        -180,
    );
    // 23:55 on Mar 1 in UTC+3.
    let run = generate_template(&space, t, local_date("2026-03-01T20:55:00Z", -180));
    assert_eq!(run.instances.len(), 1);
    assert_eq!(dates(&run.instances), [d("2026-03-01")]);
}

// taskTemplates.test.ts:451 "finds daily tasks in a real-time range that
// crosses local midnight". Adapted: IWillDo has no times, so the fork's
// instant range (23:00 Mar 1 to 01:00 Mar 2 in UTC+3) becomes the local
// dates whose midnight it contains, and the projection over them finds the
// Mar 2 occurrence with the fork's id (epoch 2026-03-02T00:00:00.000Z).
#[test]
fn finds_the_occurrence_whose_local_midnight_a_range_crosses() {
    let (space, t) = one_template(
        "template-range-local-midnight",
        "RRULE:FREQ=DAILY;INTERVAL=1",
        "2026-03-01T10:00:00Z",
        "2026-03-01T10:00:00Z",
        -180,
    );
    let (from, to) = ("2026-03-01T20:00:00Z", "2026-03-01T22:00:00Z");
    let local_ms = |iso| ms(iso) + 180 * 60_000;
    let first = LocalDate::from_utc_ms(local_ms(from) + DAY_MS - 1).unwrap();
    let last = LocalDate::from_utc_ms(local_ms(to)).unwrap();
    let found = upcoming(&space, first, last);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].date, d("2026-03-02"));
    assert_eq!(found[0].template, t);
    assert_eq!(found[0].date.utc_midnight_ms(), ms("2026-03-02T00:00:00Z"));
    assert_eq!(
        found[0].id,
        Id::v5(space.id, "task", &format!("{t}_1772409600000"))
    );
}

// taskTemplates.test.ts:483 "generates tasks with the SAME IDs for MINUTELY
// rule across timezones". Adapted (rec-4): rejected in every zone.
#[test]
fn rejects_the_minutely_rule_in_every_time_zone() {
    let rule = "RRULE:FREQ=MINUTELY;INTERVAL=1;COUNT=5";
    assert!(validate_rule(rule).is_err());
    for offset in [-180, 300] {
        let (space, t) = one_template(
            "template-minutely-tz",
            rule,
            "2026-03-04T17:00:00Z",
            "2026-03-04T17:00:00Z",
            offset,
        );
        let run = generate_template(&space, t, local_date("2026-03-04T17:05:00Z", offset));
        assert!(run.instances.is_empty());
        assert_eq!(run.skipped, [t]);
    }
}

/// Ids handed out in order (the conversions' new ids).
struct Ids(Vec<Id>);

impl IdSource for Ids {
    fn next_id(&mut self) -> Id {
        self.0.remove(0)
    }
}

// taskTemplates.test.ts:569 "immediately generates today's task when
// converting a task to a template". IWillDo's caller runs generation after
// the conversion (`ops::convert_to_template` doc), as the fork's action did.
#[test]
fn immediately_generates_todays_task_when_converting_a_task_to_a_template() {
    let (mut space, section) = space_with_section(None);
    let creator = Creator {
        user: Some(user("creator")),
        agent: None,
    };
    let now = "2026-03-04T17:05:00Z";
    let mut source = task("task-to-template", section);
    source.title = "Converted daily task".into();
    source.description = "Task body".into();
    source.nature = Nature::Green;
    source.created_at = ms(now);
    source.toggled_at = ms(now);
    source.created_by = creator;
    let source = insert_task(&mut space, source);

    // Another member converts it; the creator stays the task's.
    let today = local_date(now, 0);
    let mut ids = Ids(vec![id("template")]);
    let mut ctx = Ctx {
        now_ms: ms(now),
        today,
        actor: Creator {
            user: Some(user("converter")),
            agent: None,
        },
        ids: &mut ids,
    };
    let created = convert_to_template(&space, &mut ctx, source, DEFAULT_RULE).unwrap();
    space.apply(&created.writes);
    let t = created.id;
    assert_eq!(space.templates[&t].title, "Converted daily task");
    assert_eq!(space.templates[&t].created_by, creator);
    assert!(!space.tasks.contains_key(&source));

    let run = generate_template(&space, t, today);
    let writes: Vec<Write> = run
        .instances
        .iter()
        .flat_map(|g| g.writes.clone())
        .chain(run.checkpoints.clone())
        .collect();
    space.apply(&writes);
    assert_eq!(space.tasks.len(), 1);
    let task = space.tasks.values().next().unwrap();
    assert_ne!(task.id, source);
    assert_ne!(task.id, t);
    assert_eq!(task.created_by, creator);
    assert_eq!(
        task.template,
        Some(TemplateLink {
            template: t,
            date: today
        })
    );
    assert_eq!(task.title, "Converted daily task");
    assert_eq!(task.home.section, section);
    assert_eq!(task.created_at, ms("2026-03-04T00:00:00Z"));
    assert_eq!(task.day.as_ref().map(|day| day.date), Some(d("2026-03-04")));
}

// taskTemplates.test.ts:640 "keeps the checkpoint while nothing is due".
#[test]
fn keeps_the_checkpoint_while_nothing_is_due() {
    let (space, t) = one_template(
        "template-idle",
        "FREQ=YEARLY;INTERVAL=1",
        "2026-01-01T00:00:00Z",
        "2026-01-02T00:00:00Z",
        0,
    );
    let run = generate_due(&space, d("2026-01-02").add_days(7));
    // The checkpoint syncs to every device; moving it with nothing generated
    // would make every open client upload every template.
    assert!(run.instances.is_empty());
    assert!(run.checkpoints.is_empty());
    assert_eq!(space.templates[&t].checkpoint, d("2026-01-02"));
}

// taskTemplates.test.ts:675 "advances the checkpoint whenever it generates a
// task".
#[test]
fn advances_the_checkpoint_whenever_it_generates_a_task() {
    let (mut space, t) = one_template(
        "template-generated",
        "FREQ=DAILY;INTERVAL=1",
        "2026-01-01T00:00:00Z",
        "2026-01-02T23:50:00Z",
        0,
    );
    let today = local_date("2026-01-03T00:10:00Z", 0);
    let run = generate_template(&space, t, today);
    assert!(!run.instances.is_empty());
    assert_eq!(
        run.checkpoints,
        [Write {
            id: t,
            field: Field::Template(TemplateField::Checkpoint(today)),
        }]
    );
    apply_run(&mut space, &run);
    assert_eq!(space.templates[&t].checkpoint, d("2026-01-03"));
}

// taskTemplates.test.ts:707 "generates only the requested template".
#[test]
fn generates_only_the_requested_template() {
    let (mut space, section) = space_with_section(None);
    let checkpoint = local_date("2026-01-02T23:50:00Z", 0);
    let today = local_date("2026-01-03T00:10:00Z", 0);
    let mut target = template(
        "template-target",
        section,
        "FREQ=DAILY;INTERVAL=1",
        d("2026-01-01"),
    );
    target.checkpoint = checkpoint;
    let mut untouched = target.clone();
    untouched.id = id("template-untouched");
    untouched.title = "template-untouched".into();
    untouched.home.key = "a1".into();
    let target = insert_template(&mut space, target);
    let untouched = insert_template(&mut space, untouched);

    let run = generate_template(&space, target, today);
    assert!(run.instances.iter().all(|g| g.template == target));
    apply_run(&mut space, &run);
    assert_eq!(space.templates[&target].checkpoint, today);
    assert_eq!(space.templates[&untouched].checkpoint, checkpoint);
}

// assignees.test.ts:160 "gives generated tasks the template's assignee, or
// else the project's owner".
#[test]
fn gives_generated_tasks_the_templates_assignee_or_else_the_projects_owner() {
    let (bob, ada) = (user("bob"), user("ada"));
    let (mut space, owned) = space_with_section(Some(bob));
    let start = d("2026-03-01");
    let mut ada_dishes = template("ada-dishes", owned, "FREQ=DAILY;INTERVAL=1", start);
    ada_dishes.assignee = Assignee::User(ada);
    let mut dishes = template("dishes", owned, "FREQ=DAILY;INTERVAL=1", start);
    dishes.home.key = "a1".into();
    let ada_dishes = insert_template(&mut space, ada_dishes);
    let dishes = insert_template(&mut space, dishes);

    let today = local_date("2026-03-02T12:00:00Z", 0);
    let mut generated = Vec::new();
    for t in [ada_dishes, dishes] {
        let run = generate_template(&space, t, today);
        generated.extend(run.instances.iter().map(|g| (g.template, assignee(g))));
        apply_run(&mut space, &run);
    }
    let by_template = |pairs: &mut Vec<(Id, Assignee)>| pairs.sort_by_key(|(t, _)| *t);
    by_template(&mut generated);
    let mut expected = vec![
        (ada_dishes, Assignee::User(ada)),
        (ada_dishes, Assignee::User(ada)),
        (dishes, Assignee::User(bob)),
        (dishes, Assignee::User(bob)),
    ];
    by_template(&mut expected);
    assert_eq!(generated, expected);
}

// taskTime.test.ts:165 "projects upcoming template occurrences exactly as
// generation creates them". Adapted (plan-2): no template time.
#[test]
fn projects_upcoming_occurrences_exactly_as_generation_creates_them() {
    let (mut space, t) = one_template(
        "template-1",
        "FREQ=DAILY;INTERVAL=1",
        "2026-03-01T00:00:00Z",
        "2026-03-02T12:00:00Z",
        0,
    );
    let (from, to) = (d("2026-03-01"), d("2026-03-05"));
    let projected = upcoming(&space, from, to);
    // Mar 1 is behind the checkpoint; Mar 2 is still generated by the
    // checkpoint's day.
    assert_eq!(
        projected.iter().map(|o| o.date).collect::<Vec<_>>(),
        [
            d("2026-03-02"),
            d("2026-03-03"),
            d("2026-03-04"),
            d("2026-03-05")
        ]
    );

    let run = generate_template(&space, t, local_date("2026-03-05T12:00:00Z", 0));
    let mut generated = ids(&run.instances);
    let mut expected: Vec<Id> = projected.iter().map(|o| o.id).collect();
    generated.sort();
    expected.sort();
    assert_eq!(generated, expected);
    apply_run(&mut space, &run);
    assert!(upcoming(&space, from, to).is_empty());
}

// taskTime.test.ts:215 "puts late-evening sub-daily occurrences on their
// local day". Adapted (rec-4): an HOURLY rule is invalid, so it projects and
// generates nothing.
#[test]
fn rejects_late_evening_hourly_occurrences() {
    // 20:00 on Mar 2 in New York (UTC-5).
    let start = "2026-03-03T01:00:00Z";
    let (space, t) = one_template("template-1", "FREQ=HOURLY;INTERVAL=1", start, start, 300);
    let today = local_date("2026-03-03T04:30:00Z", 300);
    assert_eq!(today, d("2026-03-02"));
    assert!(upcoming(&space, local_date(start, 300), today).is_empty());
    let run = generate_template(&space, t, today);
    assert!(run.instances.is_empty());
    assert_eq!(run.skipped, [t]);
}

/// Fork `taskTemplates.test.ts:522` ("Conversion needs a new ID"): a
/// conversion that would reuse the source's id is refused, both ways
/// (otherwise a template creation and a task tombstone share one id).
#[test]
fn rejects_reusing_the_source_id_when_converting() {
    struct Fixed(Vec<Id>);
    impl IdSource for Fixed {
        fn next_id(&mut self) -> Id {
            self.0.remove(0)
        }
    }
    let (mut space, section) = space_with_section(None);
    let task_id = insert_task(&mut space, task("task-same-id", section));
    let mut ids = Fixed(vec![task_id]);
    let mut ctx = Ctx {
        now_ms: 0,
        today: d("2026-03-04"),
        actor: Creator::default(),
        ids: &mut ids,
    };
    assert_eq!(
        convert_to_template(&space, &mut ctx, task_id, DEFAULT_RULE)
            .unwrap_err()
            .message,
        "Conversion needs a new ID"
    );
    let tid = insert_template(
        &mut space,
        template("tpl", section, DEFAULT_RULE, d("2026-03-04")),
    );
    let mut ids = Fixed(vec![tid]);
    let mut ctx = Ctx {
        now_ms: 0,
        today: d("2026-03-04"),
        actor: Creator::default(),
        ids: &mut ids,
    };
    assert_eq!(
        iwilldo_domain::ops::convert_to_task(&space, &mut ctx, tid)
            .unwrap_err()
            .message,
        "Conversion needs a new ID"
    );
}
