//! Read models: the Today source and roll-overdue (new in IWillDo, PLAN
//! §5), plan days, the MCP agenda (the fork's `renderAgenda`), and the
//! template operations that need no recurrence (delete, template → task,
//! copies).

mod common;

use common::*;
use iwilldo_domain::model::{Assignee, ChecklistParent, Creator, Nature, TaskState, TemplateLink};
use iwilldo_domain::ops::{convert_to_task, delete_templates, duplicate, roll_overdue};
use iwilldo_domain::query::{MAX_AGENDA_DAYS, agenda, overdue, plan, today_view};
use iwilldo_domain::{ErrorKind, SpaceData};

fn week() -> SpaceData {
    space()
        .with_task(on_day(task("old-b", "s", "V"), "2026-12-14", "b"))
        .with_task(on_day(task("old-a", "s", "V"), "2026-12-14", "a"))
        .with_task(on_day(task("older", "s", "V"), "2026-12-10", "z"))
        // Its key sorts first, its id last: Today goes by key, the agenda by id.
        .with_task(on_day(task("old-c", "s", "V"), "2026-12-14", "0"))
        .with_task(on_day(
            done(task("old-done", "s", "V"), 1),
            "2026-12-12",
            "a",
        ))
        .with_task({
            let mut t = on_day(task("old-trashed", "s", "V"), "2026-12-12", "b");
            t.trashed_at = Some(1);
            t
        })
        .with_task(on_day(task("today-1", "s", "V"), "2026-12-20", "a"))
        .with_task(on_day(
            done(task("today-done", "s", "V"), 2),
            "2026-12-20",
            "b",
        ))
        .with_task(on_day(task("tomorrow", "s", "V"), "2026-12-21", "a"))
}

#[test]
fn overdue_is_live_todo_tasks_before_today_by_date_then_order() {
    let space = week();
    assert_eq!(
        names(&overdue(&space, date("2026-12-20"))),
        ["older", "old-c", "old-a", "old-b"]
    );
    let view = today_view(&space, date("2026-12-20"));
    assert_eq!(names(&view.overdue), ["older", "old-c", "old-a", "old-b"]);
    assert_eq!(names(&view.today.todo), ["today-1"]);
    assert_eq!(names(&view.today.done), ["today-done"]);
}

#[test]
fn rolling_overdue_appends_them_to_today_in_overdue_order() {
    let mut env = Env::default();
    let mut space = week();
    let writes = roll_overdue(&space, &mut env.ctx());
    assert_eq!(writes.len(), 4, "one day write per overdue task");
    space.apply(&writes);
    assert_eq!(overdue(&space, env.today), vec![]);
    assert_eq!(
        day_order(&space, "2026-12-20"),
        ["today-1", "older", "old-c", "old-a", "old-b"]
    );
    assert_eq!(
        space.tasks[&id("old-done")].day.as_ref().unwrap().date,
        date("2026-12-12")
    );
    assert_eq!(roll_overdue(&space, &mut env.ctx()), vec![]);
}

#[test]
fn a_plan_is_consecutive_days_with_their_lists() {
    let space = week();
    let days = plan(&space, date("2026-12-14"), 14);
    assert_eq!(days.len(), 14);
    assert_eq!(days[0].date, date("2026-12-14"));
    assert_eq!(days[13].date, date("2026-12-27"));
    assert_eq!(names(&days[0].list.todo), ["old-c", "old-a", "old-b"]);
    assert_eq!(names(&days[6].list.todo), ["today-1"]);
    assert_eq!(names(&days[7].list.todo), ["tomorrow"]);
    assert!(
        days.iter().all(|d| d.upcoming.is_empty()),
        "no templates, no projections"
    );
    let today = plan(&space, date("2026-12-20"), 1);
    assert_eq!(today.len(), 1);
    assert_eq!(names(&today[0].list.done), ["today-done"]);
    // It stops at the last representable day.
    let end = plan(&space, iwilldo_domain::LocalDate::MAX, 14);
    assert_eq!(end.len(), 1);
}

#[test]
fn the_agenda_spans_1_to_62_days() {
    let space = week();
    let from = date("2026-12-14");
    for bad in [from.add_days(-1), from.add_days(MAX_AGENDA_DAYS)] {
        let err = agenda(&space, from, bad, date("2026-12-20")).unwrap_err();
        assert_eq!(
            (err.kind, err.message.as_str()),
            (ErrorKind::Invalid, "from..to must span 1 to 62 days")
        );
    }
    assert_eq!(agenda(&space, from, from, from).unwrap().days.len(), 1);
    let longest = agenda(&space, from, from.add_days(MAX_AGENDA_DAYS - 1), from).unwrap();
    assert_eq!(longest.days.len(), MAX_AGENDA_DAYS as usize);
    assert!(longest.days.iter().all(|d| d.upcoming.is_empty()));
}

/// The fork's `renderAgenda` overdue part: every todo task scheduled before
/// `from`, ordered by date then task id (not list order), whatever today is.
#[test]
fn the_agenda_lists_todo_tasks_scheduled_before_from_by_date_then_id() {
    let space = week();
    let agenda = agenda(
        &space,
        date("2026-12-20"),
        date("2026-12-21"),
        date("2026-12-20"),
    )
    .unwrap();
    assert_eq!(names(&agenda.overdue), ["older", "old-a", "old-b", "old-c"]);
    assert_eq!(names(&agenda.days[0].list.todo), ["today-1"]);
    assert_eq!(names(&agenda.days[0].list.done), ["today-done"]);
    assert_eq!(names(&agenda.days[1].list.todo), ["tomorrow"]);
    // From a later day, today's tasks count too (the fork's query has no
    // notion of today).
    let later = iwilldo_domain::query::agenda(
        &space,
        date("2026-12-21"),
        date("2026-12-21"),
        date("2026-12-20"),
    )
    .unwrap();
    assert_eq!(
        names(&later.overdue),
        ["older", "old-a", "old-b", "old-c", "today-1"]
    );
}

// ───────────────────────────── templates ─────────────────────────────

fn with_template() -> SpaceData {
    let mut tpl = template("tpl", "s", "m");
    tpl.title = "Dishes".into();
    tpl.description = "every day".into();
    tpl.nature = Nature::Red;
    tpl.assignee = Assignee::User(id("ada"));
    tpl.created_at = 7;
    tpl.created_by = Creator {
        user: Some(id("ada")),
        agent: None,
    };
    let link = |d: &str| {
        Some(TemplateLink {
            template: id("tpl"),
            date: date(d),
        })
    };
    let mut instance = on_day(task("instance", "s", "n"), "2026-03-01", "a");
    instance.template = link("2026-03-01");
    let mut trashed = task("trashed-inst", "s", "o");
    trashed.template = link("2026-02-28");
    trashed.trashed_at = Some(1);
    space()
        .with_project(project("p", "V"))
        .with_section(section("s", "p", "a"))
        .with_template(tpl)
        .with_task(instance)
        .with_task(trashed)
        .with_item(checklist_item(
            "step",
            ChecklistParent::Template(id("tpl")),
            "a",
        ))
}

#[test]
fn deleting_a_template_detaches_its_instances_and_drops_its_checklist() {
    let mut env = Env::default();
    let mut space = with_template();
    space.apply(&delete_templates(&space, &mut env.ctx(), &ids(&["tpl"])).unwrap());
    assert!(space.tombstones.contains(&id("tpl")));
    assert!(space.tombstones.contains(&id("step")));
    assert_eq!(space.tasks[&id("instance")].template, None);
    assert_eq!(space.tasks[&id("trashed-inst")].template, None);
    assert_eq!(
        space.tasks[&id("instance")].day.as_ref().unwrap().date,
        date("2026-03-01")
    );
    let err = delete_templates(&space, &mut env.ctx(), &ids(&["tpl"])).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

/// `recurrence.md` §7.2: template → task.
#[test]
fn a_template_becomes_a_todo_task_with_its_fields_and_checklist() {
    let mut env = Env::default();
    let mut space = with_template();
    let created = convert_to_task(&space, &mut env.ctx(), id("tpl")).unwrap();
    space.apply(&created.writes);
    let t = &space.tasks[&created.id];
    assert_eq!(
        (t.title.as_str(), t.description.as_str()),
        ("Dishes", "every day")
    );
    assert_eq!(
        (t.nature, t.assignee, t.state),
        (Nature::Red, Assignee::User(id("ada")), TaskState::Todo)
    );
    assert_eq!(t.home, space.tasks[&created.id].home);
    assert_eq!(t.home.key, "m", "it takes the template's place");
    assert_eq!(
        (t.created_at, t.created_by.user),
        (7, Some(id("ada"))),
        "keepCreatedBy"
    );
    assert_eq!(t.toggled_at, env.now_ms);
    assert_eq!(
        (t.day.clone(), t.stash.clone(), t.template),
        (None, None, None)
    );
    let items = iwilldo_domain::query::checklist(&space, ChecklistParent::Task(created.id));
    assert_eq!(items.len(), 1);
    let item = &space.checklist[&items[0]];
    assert_eq!((item.text.as_str(), item.done), ("step", false));
    assert!(!space.templates.contains_key(&id("tpl")));
    assert_eq!(
        space.tasks[&id("instance")].template,
        None,
        "instances detach"
    );
}

#[test]
fn a_template_copy_keeps_its_rule_and_lands_right_after_it() {
    let mut env = Env::default();
    let mut space = with_template();
    let copies = duplicate(&space, &mut env.ctx(), &ids(&["tpl", "tpl"])).unwrap();
    assert_eq!(copies.len(), 1, "one copy per distinct item");
    space.apply(&copies[0].writes);
    let copy = &space.templates[&copies[0].id];
    let original = &space.templates[&id("tpl")];
    assert_eq!(
        (copy.rule.as_str(), copy.start),
        (original.rule.as_str(), original.start)
    );
    assert_eq!(copy.checkpoint, env.today, "lastGeneratedAt = now");
    assert_eq!(
        copy.created_by,
        Creator::default(),
        "a copy belongs to whoever makes it"
    );
    assert_eq!(
        section_order(&space, "s"),
        ["tpl".to_owned(), name(copies[0].id), "instance".into()]
    );
    assert_eq!(
        iwilldo_domain::query::checklist(&space, ChecklistParent::Template(copies[0].id)).len(),
        1
    );
}
