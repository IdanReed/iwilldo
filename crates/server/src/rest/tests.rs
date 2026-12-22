//! The REST subset over an in-memory space: the fork's tests of the kept
//! routes (`apps/api/src/services/sectionsTasks.test.ts`,
//! `e2e/tasks.test.ts`, `e2e/dailyLists.test.ts`, `e2e/spaces.test.ts`),
//! ported to IWillDo's contract (`docs/test-port.md`).

use axum::http::{HeaderMap, HeaderValue};
use iwilldo_domain::ops::{self, Ctx};
use iwilldo_domain::{LocalDate, SpaceData};
use serde_json::{Value, json};

use super::{Answer, Route, list_spaces, space_route};
use crate::mcp::backend::Backend;
use crate::mcp::memory::Memory;
use crate::mcp::transport;

fn today() -> LocalDate {
    LocalDate::from_ymd(2026, 7, 20).unwrap()
}

fn auth(token: Option<&str>) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(token) = token {
        h.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
    }
    h.insert("content-type", HeaderValue::from_static("application/json"));
    h
}

/// An MCP call (fixtures are made the way Claude Code makes them).
async fn mcp(m: &Memory, tool: &str, args: Value) -> String {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                      "params": {"name": tool, "arguments": args}});
    let mut h = auth(Some("owner"));
    h.insert(
        "accept",
        HeaderValue::from_static("application/json, text/event-stream"),
    );
    let answer = transport::post(m, &h, body.to_string().as_bytes()).await;
    let doc: Value = serde_json::from_str(&answer.body).unwrap();
    assert_ne!(doc["result"]["isError"], json!(true), "{tool}: {doc}");
    doc["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn id_of(text: &str, title: &str) -> String {
    let needle = format!("{title} (");
    let at = text.find(&needle).unwrap_or_else(|| panic!("no {title}"));
    text[at + needle.len()..at + needle.len() + 36].to_owned()
}

async fn route(
    m: &Memory,
    token: Option<&str>,
    r: Route,
    query: Option<&str>,
    body: Value,
) -> Answer {
    let space = m.space_id().to_string();
    let bytes = if body.is_null() {
        Vec::new()
    } else {
        body.to_string().into_bytes()
    };
    space_route(m, &auth(token), &space, r, query, &bytes).await
}

fn ids(answer: &Answer, key: &str) -> Vec<String> {
    assert_eq!(answer.status, 200, "{}", answer.body);
    let doc: Value = serde_json::from_str(&answer.body).unwrap();
    doc[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

struct Fixture {
    section_1: String,
    section_2: String,
    a: String,
    c: String,
    template: String,
    done_old: String,
    done_new: String,
}

/// The fork's `setUpDatabases`: section 1 holds todo tasks A and C around a
/// template B, and two done tasks toggled at different times; section 2 is
/// empty.
async fn fixture(m: &Memory) -> Fixture {
    let made = mcp(
        m,
        "create_project",
        json!({"title": "Project", "sections": [{"title": "One"}, {"title": "Two"}]}),
    )
    .await;
    let (section_1, section_2) = (id_of(&made, "## One"), id_of(&made, "## Two"));
    let tasks = mcp(
        m,
        "create_tasks",
        json!({"tasks": [
            {"title": "A", "sectionId": section_1},
            {"title": "B", "sectionId": section_1},
            {"title": "C", "sectionId": section_1},
            {"title": "Done old", "sectionId": section_1},
            {"title": "Done new", "sectionId": section_1}
        ]}),
    )
    .await;
    let (a, b, c) = (id_of(&tasks, "A"), id_of(&tasks, "B"), id_of(&tasks, "C"));
    let (done_old, done_new) = (id_of(&tasks, "Done old"), id_of(&tasks, "Done new"));
    mcp(
        m,
        "update_tasks",
        json!({"updates": [{"id": done_old, "state": "done"}]}),
    )
    .await;
    m.tick(1000);
    mcp(
        m,
        "update_tasks",
        json!({"updates": [{"id": done_new, "state": "done"}]}),
    )
    .await;
    // B becomes a template in its place.
    let caller = m.caller("owner");
    let b_id: iwilldo_domain::Id = b.parse().unwrap();
    let template = m
        .write_space(
            &caller,
            m.space_id(),
            move |data: &SpaceData, ctx: &mut Ctx| {
                let created = ops::convert_to_template(data, ctx, b_id, "FREQ=WEEKLY;INTERVAL=1")?;
                Ok((created.id, created.writes))
            },
        )
        .await
        .unwrap()
        .to_string();
    Fixture {
        section_1,
        section_2,
        a,
        c,
        template,
        done_old,
        done_new,
    }
}

/// `sectionsTasks.test.ts:385`.
#[tokio::test]
async fn lists_todo_tasks_and_templates_as_items_or_done_tasks_only() {
    let m = Memory::new(today());
    let f = fixture(&m).await;
    let section = Route::SectionItems {
        section: f.section_1.clone(),
    };
    let todo = route(&m, Some("owner"), section, None, Value::Null).await;
    assert_eq!(
        ids(&todo, "items"),
        [f.a.clone(), f.template.clone(), f.c.clone()]
    );
    let doc: Value = serde_json::from_str(&todo.body).unwrap();
    let types: Vec<&str> = doc["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["task", "template", "task"]);
    let template = &doc["items"][1];
    assert_eq!(template["repeatRule"], "FREQ=WEEKLY;INTERVAL=1");
    assert!(template.get("time").is_none() && template.get("durationMinutes").is_none());
    // The fork's key order (zod's response schema), on the wire.
    let first = &todo.body[..todo.body.find('}').unwrap()];
    let positions: Vec<usize> = [
        "type",
        "id",
        "title",
        "state",
        "projectSectionId",
        "nature",
        "createdBy",
        "createdByAgent",
        "createdAt",
        "lastToggledAt",
        "scheduledDate",
        "assignee",
    ]
    .iter()
    .map(|key| {
        first
            .find(&format!("\"{key}\":"))
            .unwrap_or_else(|| panic!("{key}"))
    })
    .collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "{first}");
    assert!(!first.contains("scheduledTime") && !first.contains("durationMinutes"));

    let done = route(
        &m,
        Some("owner"),
        Route::SectionItems {
            section: f.section_1.clone(),
        },
        Some("taskState=done"),
        Value::Null,
    )
    .await;
    assert_eq!(ids(&done, "items"), [f.done_new, f.done_old]);

    let missing = route(
        &m,
        Some("owner"),
        Route::SectionItems {
            section: "nope".into(),
        },
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        (missing.status, missing.body.as_str()),
        (
            404,
            r#"{"code":"NOT_FOUND","message":"Project section not found"}"#
        )
    );
}

/// `sectionsTasks.test.ts:417` and `:459`, through `POST …/move`.
#[tokio::test]
async fn moves_tasks_using_id_based_placement_and_rejects_outside_anchors() {
    let m = Memory::new(today());
    let f = fixture(&m).await;
    let moved = route(
        &m,
        Some("owner"),
        Route::Move { task: f.c.clone() },
        None,
        json!({"projectSectionId": f.section_1, "placement": {"kind": "after", "anchorId": f.a}}),
    )
    .await;
    assert_eq!(moved.status, 200, "{}", moved.body);
    let section = route(
        &m,
        Some("owner"),
        Route::SectionItems {
            section: f.section_1.clone(),
        },
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        ids(&section, "items"),
        [f.a.clone(), f.c.clone(), f.template.clone()]
    );

    let first = route(
        &m,
        Some("owner"),
        Route::Move { task: f.c.clone() },
        None,
        json!({"projectSectionId": f.section_2, "placement": {"kind": "first"}}),
    )
    .await;
    let doc: Value = serde_json::from_str(&first.body).unwrap();
    assert_eq!(doc["task"]["projectSectionId"], json!(f.section_2));

    let outside = route(
        &m,
        Some("owner"),
        Route::Move { task: f.a.clone() },
        None,
        json!({"projectSectionId": f.section_2, "placement": {"kind": "after", "anchorId": f.template}}),
    )
    .await;
    assert_eq!(
        (outside.status, outside.body.as_str()),
        (
            409,
            r#"{"code":"CONFLICT","message":"Placement anchor must be an entity in the destination collection"}"#
        )
    );
    let itself = route(
        &m,
        Some("owner"),
        Route::Move { task: f.a.clone() },
        None,
        json!({"projectSectionId": f.section_1, "placement": {"kind": "before", "anchorId": f.a}}),
    )
    .await;
    assert_eq!(itself.status, 409);
    let done = route(
        &m,
        Some("owner"),
        Route::Move {
            task: f.done_old.clone(),
        },
        None,
        json!({"projectSectionId": f.section_2, "placement": {"kind": "last"}}),
    )
    .await;
    assert_eq!(
        (done.status, done.body.as_str()),
        (
            409,
            r#"{"code":"CONFLICT","message":"Completed tasks cannot be moved"}"#
        )
    );
    let no_task = route(
        &m,
        Some("owner"),
        Route::Move {
            task: "nope".into(),
        },
        None,
        json!({"projectSectionId": f.section_2, "placement": {"kind": "last"}}),
    )
    .await;
    assert_eq!(
        no_task.body,
        r#"{"code":"NOT_FOUND","message":"Task not found"}"#
    );
    let no_section = route(
        &m,
        Some("owner"),
        Route::Move { task: f.a.clone() },
        None,
        json!({"projectSectionId": "nope", "placement": {"kind": "last"}}),
    )
    .await;
    assert_eq!(
        no_section.body,
        r#"{"code":"NOT_FOUND","message":"Project section not found"}"#
    );
}

/// `sectionsTasks.test.ts:668`, `e2e/dailyLists.test.ts:15`: schedule,
/// position, list and reschedule (no times).
#[tokio::test]
async fn schedules_positions_and_reschedules_a_task() {
    let m = Memory::new(today());
    let f = fixture(&m).await;
    let schedule = |task: &str, body: Value| {
        let task = task.to_owned();
        let m = &m;
        async move { route(m, Some("owner"), Route::Schedule { task }, None, body).await }
    };
    schedule(&f.c, json!({"date": "2026-07-22"})).await;
    let scheduled = schedule(
        &f.a,
        json!({"date": "2026-07-22", "placement": {"kind": "before", "anchorId": f.c}, "time": "09:00"}),
    )
    .await;
    assert_eq!(scheduled.status, 200, "{}", scheduled.body);
    let doc: Value = serde_json::from_str(&scheduled.body).unwrap();
    assert_eq!(doc["date"], "2026-07-22");
    assert_eq!(doc["task"]["id"], json!(f.a));
    assert_eq!(doc["task"]["scheduledDate"], "2026-07-22");
    assert!(doc.get("previousDate").is_none());

    let day = |date: &str, query: Option<&'static str>| {
        let date = date.to_owned();
        let m = &m;
        async move {
            route(
                m,
                Some("owner"),
                Route::DayItems { date },
                query,
                Value::Null,
            )
            .await
        }
    };
    assert_eq!(
        ids(&day("2026-07-22", None).await, "items"),
        [f.a.clone(), f.c.clone()]
    );
    schedule(&f.done_new, json!({"date": "2026-07-22"})).await;
    assert_eq!(
        ids(&day("2026-07-22", Some("state=done")).await, "items"),
        vec![f.done_new.clone()]
    );
    assert_eq!(day("2026-07-24", None).await.body, r#"{"items":[]}"#);

    schedule(&f.a, json!({"date": "2026-07-23"})).await;
    assert_eq!(
        ids(&day("2026-07-22", None).await, "items"),
        vec![f.c.clone()]
    );
    assert_eq!(
        ids(&day("2026-07-23", None).await, "items"),
        vec![f.a.clone()]
    );

    let anchor_elsewhere = schedule(
        &f.c,
        json!({"date": "2026-07-23", "placement": {"kind": "after", "anchorId": f.done_old}}),
    )
    .await;
    assert_eq!(anchor_elsewhere.status, 409);
    let missing = schedule("nope", json!({"date": "2026-07-23"})).await;
    assert_eq!(
        missing.body,
        r#"{"code":"NOT_FOUND","message":"Task not found"}"#
    );
}

/// Scheduling a task to the day it is already on (the fork's REST; F2,
/// deviation sched-1 removed): `last` and `first` move it there, no
/// placement leaves it where it is.
#[tokio::test]
async fn scheduling_to_its_own_day_moves_it_only_with_a_placement() {
    let m = Memory::new(today());
    let f = fixture(&m).await;
    let schedule = |task: &str, body: Value| {
        let task = task.to_owned();
        let m = &m;
        async move { route(m, Some("owner"), Route::Schedule { task }, None, body).await }
    };
    let day = || async {
        let date = "2026-07-22".to_owned();
        ids(
            &route(
                &m,
                Some("owner"),
                Route::DayItems { date },
                None,
                Value::Null,
            )
            .await,
            "items",
        )
    };
    for t in [&f.a, &f.c] {
        schedule(t, json!({"date": "2026-07-22"})).await;
    }
    assert_eq!(day().await, [f.a.clone(), f.c.clone()]);
    let stays = schedule(&f.a, json!({"date": "2026-07-22"})).await;
    assert_eq!(stays.status, 200, "{}", stays.body);
    assert_eq!(
        day().await,
        [f.a.clone(), f.c.clone()],
        "no placement: stays"
    );
    let last = schedule(
        &f.a,
        json!({"date": "2026-07-22", "placement": {"kind": "last"}}),
    )
    .await;
    assert_eq!(last.status, 200, "{}", last.body);
    assert_eq!(day().await, [f.c.clone(), f.a.clone()], "last: moved");
    schedule(
        &f.a,
        json!({"date": "2026-07-22", "placement": {"kind": "first"}}),
    )
    .await;
    assert_eq!(day().await, [f.a.clone(), f.c.clone()], "first: moved");
}

/// `e2e/tasks.test.ts:307`: the project's default assignee is applied when
/// a task first gets a day, and the schedule response shows it (deviation
/// `rest-2`: the fork's response shows the task as it was before).
#[tokio::test]
async fn scheduling_applies_the_default_assignee_and_answers_with_it() {
    let m = Memory::new(today());
    let f = fixture(&m).await;
    let caller = m.caller("owner");
    let partner = m.caller("partner").user();
    let section: iwilldo_domain::Id = f.section_1.parse().unwrap();
    m.write_space(
        &caller,
        m.space_id(),
        move |data: &SpaceData, ctx: &mut Ctx| {
            let project = data.sections[&section].project;
            let writes = ops::update_project(
                data,
                ctx,
                project,
                ops::ProjectPatch {
                    default_assignee: Some(Some(partner)),
                    ..Default::default()
                },
            )?;
            Ok(((), writes))
        },
    )
    .await
    .unwrap();
    let scheduled = route(
        &m,
        Some("owner"),
        Route::Schedule { task: f.a.clone() },
        None,
        json!({"date": "2026-07-22"}),
    )
    .await;
    let doc: Value = serde_json::from_str(&scheduled.body).unwrap();
    assert_eq!(doc["task"]["assignee"], json!(partner.to_string()));
}

/// `e2e/spaces.test.ts:13` (only `GET /spaces` is kept) with the auth
/// boundaries of every kept route.
#[tokio::test]
async fn lists_spaces_and_guards_every_route() {
    let m = Memory::new(today());
    let listed = list_spaces(&m, &auth(Some("owner"))).await;
    assert_eq!(listed.status, 200);
    let doc: Value = serde_json::from_str(&listed.body).unwrap();
    let space = &doc["spaces"][0];
    assert_eq!(space["id"], json!(m.space_id().to_string()));
    assert_eq!(space["name"], "Home");
    assert_eq!(space["role"], "owner");
    assert!(space["createdAt"].as_str().unwrap().ends_with('Z'));
    let partner = list_spaces(&m, &auth(Some("partner"))).await;
    assert!(partner.body.contains(r#""role":"member""#));

    let refused = list_spaces(&m, &auth(None)).await;
    assert_eq!(
        (refused.status, refused.body.as_str()),
        (
            401,
            r#"{"code":"UNAUTHORIZED","message":"A valid bearer token is required"}"#
        )
    );
    // Validation answers before the missing token (the fork's pipeline).
    let invalid = route(
        &m,
        None,
        Route::Schedule { task: "x".into() },
        None,
        json!({"date": "x"}),
    )
    .await;
    assert_eq!(
        (invalid.status, invalid.body.as_str()),
        (
            400,
            r#"{"code":"BAD_REQUEST","message":"body/date Invalid ISO date"}"#
        )
    );
    let valid = route(
        &m,
        None,
        Route::Schedule { task: "x".into() },
        None,
        json!({"date": "2026-07-01"}),
    )
    .await;
    assert_eq!(valid.status, 401);
    // A valid token's space is checked before validation.
    let elsewhere = space_route(
        &m,
        &auth(Some("owner")),
        "nope",
        Route::Schedule { task: "x".into() },
        None,
        b"{}",
    )
    .await;
    assert_eq!(
        (elsewhere.status, elsewhere.body.as_str()),
        (404, r#"{"code":"NOT_FOUND","message":"Space not found"}"#)
    );
    let other = m.add_space("partner", "Studio", &[]);
    let forbidden = space_route(
        &m,
        &auth(Some("owner")),
        &other.to_string(),
        Route::DayItems {
            date: "2026-07-01".into(),
        },
        None,
        b"",
    )
    .await;
    assert_eq!(
        (forbidden.status, forbidden.body.as_str()),
        (
            403,
            r#"{"code":"FORBIDDEN","message":"You do not have access to this space"}"#
        )
    );
    let bad_json = space_route(
        &m,
        &auth(Some("owner")),
        &m.space_id().to_string(),
        Route::Move { task: "x".into() },
        None,
        b"{",
    )
    .await;
    assert!(bad_json.body.contains("FST_ERR_CTP_INVALID_JSON_BODY"));
}
