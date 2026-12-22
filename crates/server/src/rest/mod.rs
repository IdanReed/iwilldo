//! The REST subset `ido-api` uses (M2 B3; contract `docs/rest.md`, the
//! fork's in `docs/fork/rest.md`): spaces, task move and schedule, day and
//! section item lists, with the fork's paths, bodies, status codes and
//! `{"code","message"}` errors. `GET /api/health` is B2's.
//!
//! The fork's request pipeline is kept: the body is parsed first (Fastify's
//! JSON errors), then a valid token's space access is checked (404/403),
//! then params, body and query are validated (400, zod messages in
//! Fastify's `<part>/<path> <message>` format), and only then does a
//! missing token answer 401.
//!
//! The router's paths are relative to its mount point: `router()` nests it
//! under `/api/v1`.

mod validate;

#[cfg(test)]
mod tests;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use iwilldo_domain::query::{self, SectionItem};
use iwilldo_domain::{
    Assignee, Creator, Id, LocalDate, Nature, SpaceData, SpaceId, Task, TaskState, Template,
};
use serde::Serialize;

use crate::mcp::args::Placement;
use crate::mcp::backend::Backend;
use crate::mcp::text::iso_datetime;
use crate::{ApiFailure, Caller, SharedState};

/// A REST answer: status and JSON body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        (
            StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            [("content-type", "application/json; charset=utf-8")],
            self.body,
        )
            .into_response()
    }
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    message: &'a str,
}

/// `{"code": …, "message": …}` with its status.
pub fn error(status: u16, code: &str, message: &str) -> Answer {
    Answer {
        status,
        body: serde_json::to_string(&ErrorBody { code, message }).expect("serialises"),
    }
}

fn unauthorized() -> Answer {
    error(401, "UNAUTHORIZED", "A valid bearer token is required")
}

fn not_found(what: &str) -> Answer {
    error(404, "NOT_FOUND", &format!("{what} not found"))
}

fn conflict(message: &str) -> Answer {
    error(409, "CONFLICT", message)
}

fn ok<T: Serialize>(body: &T) -> Answer {
    Answer {
        status: 200,
        body: serde_json::to_string(body).expect("serialises"),
    }
}

fn from_failure(failure: &ApiFailure, fallback: &str) -> Answer {
    match failure.status {
        401 => unauthorized(),
        403 => error(403, "FORBIDDEN", "You do not have access to this space"),
        404 => not_found("Space"),
        400 => error(400, "BAD_REQUEST", &failure.message),
        409 => conflict(&failure.message),
        _ => error(500, "INTERNAL_SERVER_ERROR", fallback),
    }
}

// ───────────────────────────── wire types ─────────────────────────────

/// `PublicTask` without the cut `scheduledTime`, `durationMinutes` and
/// `coverAttachmentId`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicTask {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    state: &'static str,
    project_section_id: String,
    nature: &'static str,
    created_by: Option<String>,
    created_by_agent: Option<String>,
    created_at: i64,
    last_toggled_at: i64,
    scheduled_date: Option<String>,
    assignee: Option<String>,
}

/// `PublicTaskTemplate` without the cut `time` and `durationMinutes`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicTemplate {
    #[serde(rename = "type")]
    kind: &'static str,
    id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    project_section_id: String,
    nature: &'static str,
    repeat_rule: String,
    repeat_rule_dt_start: i64,
    assignee: Option<String>,
    created_by: Option<String>,
    created_by_agent: Option<String>,
    created_at: i64,
    last_generated_at: i64,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum PublicItem {
    Task(PublicTask),
    Template(PublicTemplate),
}

fn nature(n: Nature) -> &'static str {
    match n {
        Nature::Red => "red",
        Nature::Green => "green",
        Nature::Unknown => "unknown",
    }
}

fn assignee(a: Assignee) -> Option<String> {
    match a {
        Assignee::User(user) => Some(user.to_string()),
        // Unset and "anyone" both read as null, as in the fork.
        Assignee::Unset | Assignee::Anyone => None,
    }
}

fn content(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn creators(c: &Creator) -> (Option<String>, Option<String>) {
    (
        c.user.map(|u| u.to_string()),
        c.agent.map(|a| a.to_string()),
    )
}

pub fn public_task(task: &Task) -> PublicTask {
    let (created_by, created_by_agent) = creators(&task.created_by);
    PublicTask {
        kind: "task",
        id: task.id.to_string(),
        title: task.title.clone(),
        content: content(&task.description),
        state: match task.state {
            TaskState::Todo => "todo",
            TaskState::Done => "done",
        },
        project_section_id: task.home.section.to_string(),
        nature: nature(task.nature),
        created_by,
        created_by_agent,
        created_at: task.created_at,
        last_toggled_at: task.toggled_at,
        scheduled_date: task.day.as_ref().map(|d| d.date.to_string()),
        assignee: assignee(task.assignee),
    }
}

pub fn public_template(template: &Template) -> PublicTemplate {
    let (created_by, created_by_agent) = creators(&template.created_by);
    PublicTemplate {
        kind: "template",
        id: template.id.to_string(),
        title: template.title.clone(),
        content: content(&template.description),
        project_section_id: template.home.section.to_string(),
        nature: nature(template.nature),
        repeat_rule: template.rule.clone(),
        repeat_rule_dt_start: template.start.utc_midnight_ms(),
        assignee: assignee(template.assignee),
        created_by,
        created_by_agent,
        created_at: template.created_at,
        last_generated_at: template.checkpoint.utc_midnight_ms(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicSpace {
    id: String,
    name: String,
    role: &'static str,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
struct Spaces {
    spaces: Vec<PublicSpace>,
}

#[derive(Serialize)]
struct TaskBody {
    task: PublicTask,
}

#[derive(Serialize)]
struct Scheduled {
    task: PublicTask,
    date: String,
}

#[derive(Serialize)]
struct Items<T> {
    items: Vec<T>,
}

/// A space's creation time: its uuidv7 timestamp (spaces carry no
/// timestamps of their own; deviation `rest-1`).
fn space_created(space: SpaceId) -> String {
    let ms = space
        .0
        .get_timestamp()
        .map(|t| {
            let (secs, nanos) = t.to_unix();
            secs as i64 * 1000 + i64::from(nanos / 1_000_000)
        })
        .unwrap_or(0);
    iso_datetime(ms)
}

// ───────────────────────────── handlers ─────────────────────────────

/// `GET /api/v1/spaces`.
pub async fn list_spaces<B: Backend>(backend: &B, headers: &HeaderMap) -> Answer {
    let caller = match backend.authenticate(headers).await {
        Ok(caller) => caller,
        Err(f) => return from_failure(&f, "Failed to list spaces"),
    };
    let mut infos = match backend.spaces_of(&caller).await {
        Ok(infos) => infos,
        Err(f) => return from_failure(&f, "Failed to list spaces"),
    };
    infos.sort_by_key(|s| s.id.to_string());
    let mut spaces = Vec::new();
    for info in infos {
        let id = info.id;
        let owner = info
            .members
            .iter()
            .any(|m| m.user == caller.user() && m.role == iwilldo_domain::Role::Owner);
        let created = space_created(id);
        spaces.push(PublicSpace {
            id: id.to_string(),
            name: info.name,
            role: if owner { "owner" } else { "member" },
            created_at: created.clone(),
            updated_at: created,
        });
    }
    ok(&Spaces { spaces })
}

/// The space-scoped pipeline up to the handler: body parsed, a valid
/// token's space checked, then validation, then 401 without a token.
pub enum Route {
    Move { task: String },
    Schedule { task: String },
    DayItems { date: String },
    SectionItems { section: String },
}

async fn space_access<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: &str,
) -> Result<SpaceId, Answer> {
    let Some(id) = space.parse::<Id>().ok() else {
        return Err(not_found("Space"));
    };
    let spaces = backend
        .spaces_of(caller)
        .await
        .map_err(|f| from_failure(&f, "Failed to prepare space data"))?;
    if spaces.iter().any(|s| s.id == id) {
        return Ok(id);
    }
    Err(match backend.read_space(caller, id).await {
        Err(f) => from_failure(&f, "Failed to prepare space data"),
        Ok(_) => error(403, "FORBIDDEN", "You do not have access to this space"),
    })
}

/// Runs one space-scoped route.
pub async fn space_route<B: Backend>(
    backend: &B,
    headers: &HeaderMap,
    space: &str,
    route: Route,
    query: Option<&str>,
    body: &[u8],
) -> Answer {
    let has_body = !matches!(route, Route::DayItems { .. } | Route::SectionItems { .. });
    // The body parser's errors come first, but before the caller is known
    // the body is only checked, never built into a tree (review S1 #1).
    let kind = if has_body {
        match validate::check_body(headers, body) {
            Ok(kind) => kind,
            Err(answer) => return answer,
        }
    } else {
        validate::BodyKind::Empty
    };
    let caller = backend.authenticate(headers).await;
    let (json, space) = match &caller {
        Ok(caller) => {
            // As the fork parsed it, before the space access.
            let json = match validate::parse_body(kind, body) {
                Ok(json) => json,
                Err(answer) => return answer,
            };
            match space_access(backend, caller, space).await {
                Ok(space) => (json, Some(space)),
                Err(answer) => return answer,
            }
        }
        // Validation still answers before the 401 (the fork's order); it
        // needs no more of the body than `parse_shallow` keeps.
        Err(f) if f.status == 401 => match validate::parse_shallow(kind, body) {
            Ok(json) => (json, None),
            Err(answer) => return answer,
        },
        Err(f) => return from_failure(f, "Failed to prepare space data"),
    };
    let request = match validate::request(&route, &json, query) {
        Ok(request) => request,
        Err(message) => return error(400, "BAD_REQUEST", &message),
    };
    let (Ok(caller), Some(space)) = (caller, space) else {
        return unauthorized();
    };
    match request {
        validate::Request::Move {
            task,
            section,
            placement,
        } => move_task(backend, &caller, space, &task, &section, &placement).await,
        validate::Request::Schedule {
            task,
            date,
            placement,
        } => schedule_task(backend, &caller, space, &task, date, placement.as_ref()).await,
        validate::Request::DayItems { date, done } => {
            day_items(backend, &caller, space, date, done).await
        }
        validate::Request::SectionItems { section, done } => {
            section_items(backend, &caller, space, &section, done).await
        }
    }
}

fn live_task<'a>(space: &'a SpaceData, raw: &str) -> Option<&'a Task> {
    raw.parse::<Id>()
        .ok()
        .and_then(|id| space.tasks.get(&id))
        .filter(|t| t.trashed_at.is_none())
}

const ANCHOR: &str = "Placement anchor must be an entity in the destination collection";

/// An answer computed inside `write_space` (nothing is written on an error).
type Outcome = Result<Id, Answer>;

async fn write_and_read<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    fallback: &'static str,
    op: impl FnOnce(&SpaceData, &mut iwilldo_domain::ops::Ctx) -> (Outcome, Vec<iwilldo_domain::Write>)
    + Send
    + 'static,
) -> Result<Task, Answer> {
    let outcome = backend
        .write_space(
            caller,
            space,
            move |data: &SpaceData, ctx: &mut iwilldo_domain::ops::Ctx| Ok(op(data, ctx)),
        )
        .await
        .map_err(|f| from_failure(&f, fallback))?;
    let id = outcome?;
    let data = backend
        .read_space(caller, space)
        .await
        .map_err(|f| from_failure(&f, fallback))?;
    data.tasks
        .get(&id)
        .cloned()
        .ok_or_else(|| error(500, "INTERNAL_SERVER_ERROR", fallback))
}

fn domain_answer(e: iwilldo_domain::DomainError) -> Answer {
    match e.kind {
        iwilldo_domain::ErrorKind::NotFound => error(404, "NOT_FOUND", &e.message),
        iwilldo_domain::ErrorKind::Conflict => conflict(&e.message),
        iwilldo_domain::ErrorKind::Invalid => error(400, "BAD_REQUEST", &e.message),
    }
}

/// `POST /spaces/{s}/tasks/{id}/move`.
async fn move_task<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    task: &str,
    section: &str,
    placement: &Placement,
) -> Answer {
    let (task, section, placement) = (task.to_owned(), section.to_owned(), placement.clone());
    let result = write_and_read(
        backend,
        caller,
        space,
        "Failed to move task",
        move |data, ctx| {
            let fail = |a: Answer| (Err(a), Vec::new());
            let Some(t) = live_task(data, &task) else {
                return fail(not_found("Task"));
            };
            if t.state == TaskState::Done {
                return fail(conflict("Completed tasks cannot be moved"));
            }
            let Some(section) = section
                .parse::<Id>()
                .ok()
                .filter(|s| data.sections.contains_key(s))
            else {
                return fail(not_found("Project section"));
            };
            let at = match crate::mcp::tools::position(Some(&placement)) {
                Ok(at) => at,
                Err(_) => return fail(conflict(ANCHOR)),
            };
            if let iwilldo_domain::ops::Position::Before(a)
            | iwilldo_domain::ops::Position::After(a) = at
                && a == t.id
            {
                return fail(conflict(ANCHOR));
            }
            match iwilldo_domain::ops::move_to_section(data, ctx, &[t.id], section, at) {
                Ok(writes) => (Ok(t.id), writes),
                Err(e) => fail(domain_answer(e)),
            }
        },
    )
    .await;
    match result {
        Ok(task) => ok(&TaskBody {
            task: public_task(&task),
        }),
        Err(answer) => answer,
    }
}

/// `POST /spaces/{s}/tasks/{id}/schedule`: the post-write task (deviation
/// `rest-2`: the fork answers with the task as it was before the write).
async fn schedule_task<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    task: &str,
    date: LocalDate,
    placement: Option<&Placement>,
) -> Answer {
    let (task, placement) = (task.to_owned(), placement.cloned());
    let result = write_and_read(
        backend,
        caller,
        space,
        "Failed to schedule task",
        move |data, ctx| {
            let fail = |a: Answer| (Err(a), Vec::new());
            let Some(t) = live_task(data, &task) else {
                return fail(not_found("Task"));
            };
            let at = match crate::mcp::tools::position(placement.as_ref()) {
                Ok(at) => at,
                Err(_) => return fail(conflict(ANCHOR)),
            };
            // No placement and already on that day: it stays where it is;
            // an explicit placement moves it (the fork's REST).
            if placement.is_none() && t.day.as_ref().is_some_and(|d| d.date == date) {
                return (Ok(t.id), Vec::new());
            }
            match iwilldo_domain::ops::schedule(data, ctx, &[t.id], date, at) {
                Ok(writes) => (Ok(t.id), writes),
                Err(e) => fail(domain_answer(e)),
            }
        },
    )
    .await;
    match result {
        Ok(task) => ok(&Scheduled {
            task: public_task(&task),
            date: date.to_string(),
        }),
        Err(answer) => answer,
    }
}

/// `GET /spaces/{s}/daily-lists/{date}/items`: todo tasks in list order, or
/// done tasks newest first.
async fn day_items<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    date: LocalDate,
    done: bool,
) -> Answer {
    let data = match backend.read_space(caller, space).await {
        Ok(data) => data,
        Err(f) => return from_failure(&f, "Failed to list daily-list items"),
    };
    let list = query::day_list(&data, date);
    let ids = if done { list.done } else { list.todo };
    ok(&Items {
        items: ids
            .iter()
            .filter_map(|id| data.tasks.get(id))
            .map(public_task)
            .collect(),
    })
}

/// `GET /spaces/{s}/sections/{id}/items`: todo tasks and templates in
/// display order, or done tasks newest first.
async fn section_items<B: Backend>(
    backend: &B,
    caller: &Caller,
    space: SpaceId,
    section: &str,
    done: bool,
) -> Answer {
    let data = match backend.read_space(caller, space).await {
        Ok(data) => data,
        Err(f) => return from_failure(&f, "Failed to list items"),
    };
    let Some(section) = section
        .parse::<Id>()
        .ok()
        .filter(|s| data.sections.contains_key(s))
    else {
        return not_found("Project section");
    };
    let list = query::section_items(&data, section);
    let items: Vec<PublicItem> = if done {
        list.done
            .iter()
            .filter_map(|id| data.tasks.get(id))
            .map(|t| PublicItem::Task(public_task(t)))
            .collect()
    } else {
        list.todo
            .iter()
            .filter_map(|item| match item {
                SectionItem::Task(id) => {
                    data.tasks.get(id).map(|t| PublicItem::Task(public_task(t)))
                }
                SectionItem::Template(id) => data
                    .templates
                    .get(id)
                    .map(|t| PublicItem::Template(public_template(t))),
            })
            .collect()
    };
    ok(&Items { items })
}

// ───────────────────────────── router ─────────────────────────────

type Shared<B> = State<std::sync::Arc<B>>;

async fn spaces_endpoint<B: Backend>(State(b): Shared<B>, headers: HeaderMap) -> Answer {
    list_spaces(b.as_ref(), &headers).await
}

/// The body, or the fork's 413 inside v1 (`{"code":"BAD_REQUEST",…}`).
fn body_or_413(body: Result<Bytes, BytesRejection>) -> Result<Bytes, Response> {
    body.map_err(|r| {
        if r.status() == StatusCode::PAYLOAD_TOO_LARGE {
            error(413, "BAD_REQUEST", "Request body is too large").into_response()
        } else {
            r.into_response()
        }
    })
}

async fn move_endpoint<B: Backend>(
    State(b): Shared<B>,
    Path((space, task)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let body = match body_or_413(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    space_route(
        b.as_ref(),
        &headers,
        &space,
        Route::Move { task },
        None,
        &body,
    )
    .await
    .into_response()
}

async fn schedule_endpoint<B: Backend>(
    State(b): Shared<B>,
    Path((space, task)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let body = match body_or_413(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    space_route(
        b.as_ref(),
        &headers,
        &space,
        Route::Schedule { task },
        None,
        &body,
    )
    .await
    .into_response()
}

async fn day_items_endpoint<B: Backend>(
    State(b): Shared<B>,
    Path((space, date)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let route = Route::DayItems { date };
    space_route(b.as_ref(), &headers, &space, route, query.as_deref(), b"").await
}

async fn section_items_endpoint<B: Backend>(
    State(b): Shared<B>,
    Path((space, section)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Answer {
    let route = Route::SectionItems { section };
    space_route(b.as_ref(), &headers, &space, route, query.as_deref(), b"").await
}

/// The REST subset over any backend (tests use an in-memory one).
pub fn router_with<B: Backend>(backend: std::sync::Arc<B>) -> Router {
    Router::new()
        .route("/spaces", get(spaces_endpoint::<B>))
        .route(
            "/spaces/{space}/tasks/{task}/move",
            post(move_endpoint::<B>),
        )
        .route(
            "/spaces/{space}/tasks/{task}/schedule",
            post(schedule_endpoint::<B>),
        )
        .route(
            "/spaces/{space}/daily-lists/{date}/items",
            get(day_items_endpoint::<B>),
        )
        .route(
            "/spaces/{space}/sections/{section}/items",
            get(section_items_endpoint::<B>),
        )
        .with_state(backend)
}

/// The REST subset with its own body limit, as `/api/mcp`
/// (`config::MAX_MCP_REST_BODY_BYTES`, review S1 #1).
pub fn router(state: SharedState) -> Router {
    let limit = state.config.mcp_rest_body_limit();
    router_with(state).layer(axum::extract::DefaultBodyLimit::max(limit))
}
