//! `/api/mcp` over an in-memory space: the transport's wire behaviour and
//! the fork's MCP end-to-end tests (`apps/api/src/e2e/mcp.test.ts`), ported
//! to IWillDo's contract (no times, comments or viewer role;
//! `docs/test-port.md`).

use axum::http::{HeaderMap, HeaderValue};
use iwilldo_domain::ops::{self, Ctx};
use iwilldo_domain::{LocalDate, SpaceData};
use serde_json::{Value, json};

use super::backend::Backend;
use super::memory::Memory;
use super::transport::{self, HttpAnswer};

const ACCEPT: &str = "application/json, text/event-stream";

fn today() -> LocalDate {
    LocalDate::from_ymd(2026, 12, 3).unwrap()
}

fn headers(token: Option<&str>, accept: &str, content_type: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(token) = token {
        h.insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
    }
    h.insert("accept", HeaderValue::from_str(accept).unwrap());
    h.insert("content-type", HeaderValue::from_str(content_type).unwrap());
    h
}

async fn post(m: &Memory, token: Option<&str>, body: &Value) -> HttpAnswer {
    transport::post(
        m,
        &headers(token, ACCEPT, "application/json"),
        body.to_string().as_bytes(),
    )
    .await
}

async fn rpc(m: &Memory, token: &str, method: &str, params: Value) -> Value {
    let answer = post(
        m,
        Some(token),
        &json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    serde_json::from_str(&answer.body).unwrap()
}

/// A tool call as the fork's tests read it: `(isError, text)`.
async fn call(m: &Memory, token: &str, tool: &str, args: Value) -> (bool, String) {
    let response = rpc(
        m,
        token,
        "tools/call",
        json!({"name": tool, "arguments": args}),
    )
    .await;
    let result = &response["result"];
    (
        result["isError"] == json!(true),
        result["content"][0]["text"].as_str().unwrap().to_owned(),
    )
}

async fn ok(m: &Memory, token: &str, tool: &str, args: Value) -> String {
    let (is_error, text) = call(m, token, tool, args).await;
    assert!(!is_error, "{tool}: {text}");
    text
}

/// The id printed after `<title> (`.
fn id_of(text: &str, title: &str) -> String {
    let needle = format!("{title} (");
    let at = text
        .find(&needle)
        .unwrap_or_else(|| panic!("no {title} in:\n{text}"));
    text[at + needle.len()..at + needle.len() + 36].to_owned()
}

/// The fork's `createSectionFixture`: a project with one section.
async fn section_fixture(m: &Memory) -> (String, String) {
    let text = ok(
        m,
        "owner",
        "create_project",
        json!({"title": "Fixture", "sections": [{"title": "Tasks"}]}),
    )
    .await;
    (id_of(&text, "# Fixture"), id_of(&text, "## Tasks"))
}

fn space(m: &Memory) -> SpaceData {
    let id = m.space_id();
    m.spaces.lock().unwrap()[&id].clone()
}

#[tokio::test]
async fn answers_plain_json_rpc_and_takes_a_token() {
    let m = Memory::new(today());
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});

    let refused = post(&m, None, &list).await;
    assert_eq!(refused.status, 401);
    assert!(
        refused
            .headers
            .contains(&("www-authenticate", "Bearer".to_owned()))
    );
    assert_eq!(
        refused.body,
        r#"{"jsonrpc":"2.0","error":{"code":-32001,"message":"A valid bearer token is required"},"id":null}"#
    );
    let refused = post(&m, Some("unknown"), &list).await;
    assert_eq!(refused.status, 401);

    // No initialize needed: every POST stands alone.
    let listed = post(&m, Some("owner"), &list).await;
    assert_eq!(listed.status, 200);
    let body: Value = serde_json::from_str(&listed.body).unwrap();
    let names: Vec<&str> = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "list_projects",
            "get_project",
            "get_agenda",
            "search",
            "get_items",
            "create_tasks",
            "update_tasks",
            "schedule_tasks",
            "move_tasks",
            "delete_tasks",
            "create_project",
            "create_folder",
            "update_projects",
            "update_folders",
            "delete_projects",
            "delete_folders",
        ]
    );
    assert!(listed.body.starts_with(
        r#"{"result":{"tools":[{"name":"list_projects","title":"List projects","description":"#
    ));
    assert!(listed.body.ends_with(r#"]},"jsonrpc":"2.0","id":1}"#));
    for tool in body["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["execution"], json!({"taskSupport": "forbidden"}));
        assert_eq!(tool["annotations"]["openWorldHint"], json!(false));
    }
}

#[tokio::test]
async fn transport_rules_match_the_sdk() {
    let m = Memory::new(today());
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();

    let no_sse = transport::post(
        &m,
        &headers(Some("owner"), "application/json", "application/json"),
        list.as_bytes(),
    )
    .await;
    assert_eq!(no_sse.status, 406);
    assert_eq!(
        no_sse.body,
        r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Not Acceptable: Client must accept both application/json and text/event-stream"},"id":null}"#
    );

    let text = transport::post(
        &m,
        &headers(Some("owner"), ACCEPT, "text/plain"),
        list.as_bytes(),
    )
    .await;
    assert_eq!(text.status, 415);
    assert!(
        text.body
            .contains("Unsupported Media Type: Content-Type must be application/json")
    );

    let notification = post(
        &m,
        Some("owner"),
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    )
    .await;
    assert_eq!((notification.status, notification.body.as_str()), (202, ""));

    let batch = post(
        &m,
        Some("owner"),
        &json!([
            {"jsonrpc": "2.0", "id": 1, "method": "ping"},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": "b", "method": "resources/list"}
        ]),
    )
    .await;
    assert_eq!(batch.status, 200);
    assert_eq!(
        batch.body,
        r#"[{"result":{},"jsonrpc":"2.0","id":1},{"jsonrpc":"2.0","id":"b","error":{"code":-32601,"message":"Method not found"}}]"#
    );

    // One request among notifications answers with a single object.
    let one = post(
        &m,
        Some("owner"),
        &json!([
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 3, "method": "ping"}
        ]),
    )
    .await;
    assert_eq!(one.body, r#"{"result":{},"jsonrpc":"2.0","id":3}"#);

    let too_many: Vec<Value> = (0..101)
        .map(|i| json!({"jsonrpc": "2.0", "id": i, "method": "ping"}))
        .collect();
    let rejected = post(&m, Some("owner"), &Value::Array(too_many)).await;
    assert_eq!(rejected.status, 400);
    assert!(
        rejected
            .body
            .contains("Invalid Request: Batch must not exceed 100 messages")
    );

    let malformed = post(
        &m,
        Some("owner"),
        &json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}),
    )
    .await;
    assert_eq!(malformed.status, 400);
    assert_eq!(
        malformed.body,
        r#"{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error: Invalid JSON-RPC message"},"id":null}"#
    );

    let init = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    let two_inits = post(&m, Some("owner"), &json!([init, init])).await;
    assert_eq!(two_inits.status, 400);
    assert!(
        two_inits
            .body
            .contains("Only one initialization request is allowed")
    );

    let mut h = headers(Some("owner"), ACCEPT, "application/json");
    h.insert(
        "mcp-protocol-version",
        HeaderValue::from_static("1999-01-01"),
    );
    let old = transport::post(&m, &h, list.as_bytes()).await;
    assert_eq!(old.status, 400);
    assert!(old.body.contains(
        "Bad Request: Unsupported protocol version: 1999-01-01 (supported versions: 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05, 2024-10-07)"
    ));

    let get = transport::handle(&m, &axum::http::Method::GET, &HeaderMap::new(), b"").await;
    assert_eq!(get.status, 405);
    assert!(get.headers.contains(&("allow", "POST".to_owned())));

    let bad_json = transport::post(
        &m,
        &headers(Some("owner"), ACCEPT, "application/json"),
        b"{not json",
    )
    .await;
    assert_eq!(bad_json.status, 400);
    assert!(bad_json.body.contains("FST_ERR_CTP_INVALID_JSON_BODY"));
}

#[tokio::test]
async fn initialize_names_iwilldo_and_negotiates_the_version() {
    let m = Memory::new(today());
    let init = |version: &str| json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}});
    let answer = rpc(&m, "owner", "initialize", init("2025-06-18")).await;
    let result = &answer["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(
        result["capabilities"],
        json!({"tools": {"listChanged": true}})
    );
    assert_eq!(result["serverInfo"]["name"], "iwilldo");
    let instructions = result["instructions"].as_str().unwrap();
    assert!(instructions.starts_with("IWillDo is a task manager.\n"));
    assert!(!instructions.contains("Comment") && !instructions.contains("HH:mm"));
    let newest = rpc(&m, "owner", "initialize", init("2099-01-01")).await;
    assert_eq!(newest["result"]["protocolVersion"], "2025-11-25");
}

#[tokio::test]
async fn sdk_level_failures_are_error_results() {
    let m = Memory::new(today());
    let unknown = rpc(
        &m,
        "owner",
        "tools/call",
        json!({"name": "add_comments", "arguments": {}}),
    )
    .await;
    assert_eq!(
        unknown["result"],
        json!({"content": [{"type": "text", "text": "MCP error -32602: Tool add_comments not found"}], "isError": true})
    );
    let (is_error, text) = call(&m, "owner", "create_tasks", json!({"tasks": []})).await;
    assert!(is_error);
    assert_eq!(
        text,
        "MCP error -32602: Input validation error: Invalid arguments for tool create_tasks: Too small: expected array to have >=1 items at tasks"
    );
    let (_, text) = call(&m, "owner", "get_agenda", json!({"from": "2026-12-01"})).await;
    assert!(text.ends_with("Invalid input: expected string, received undefined at to"));
    let huge: Vec<String> = (0..10_001).map(|i| i.to_string()).collect();
    let (_, text) = call(&m, "owner", "get_items", json!({ "ids": huge })).await;
    assert_eq!(
        text,
        "MCP error -32602: Invalid arguments for tool get_items: arguments contain more than the maximum of 10000 elements"
    );
}

/// `mcp.test.ts:104`, without times and comments.
#[tokio::test]
async fn plans_a_day_through_bulk_tools_and_reads_it_back() {
    let m = Memory::new(today());
    let (project, section) = section_fixture(&m).await;

    let projects = ok(&m, "owner", "list_projects", json!({})).await;
    assert!(projects.contains(&format!("({project})")));
    assert!(projects.contains(&format!("({section})")));

    let created = ok(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [
            {"title": "Write spec", "sectionId": section, "date": "2026-12-03", "time": "09:30",
             "nature": "red", "checklist": ["Outline", "Draft"]},
            {"title": "Buy milk", "stash": true},
            {"title": "Inbox thought"}
        ]}),
    )
    .await;
    let spec = id_of(&created, "Write spec");
    let milk = id_of(&created, "Buy milk");
    let thought = id_of(&created, "Inbox thought");
    // The time is accepted and ignored (times are cut).
    assert!(created.contains("2026-12-03 · red · checklist 0/2 · in Fixture / Tasks"));
    assert!(!created.contains(" by "));
    let data = space(&m);
    let task = &data.tasks[&spec.parse().unwrap()];
    let caller = m.caller("owner");
    assert_eq!(task.created_by.user, Some(caller.user()));
    assert!(task.created_by.agent.is_some());

    let agenda = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-03", "to": "2026-12-04"}),
    )
    .await;
    assert!(agenda.contains("## 2026-12-03 Thu\n- [ ] Write spec"));
    assert!(agenda.contains("## 2026-12-04 Fri · free"));
    assert!(agenda.contains("## Stash\n- [ ] Buy milk"));

    ok(
        &m,
        "owner",
        "schedule_tasks",
        json!({"changes": [
            {"id": spec, "date": null},
            {"id": milk, "date": "2026-12-04", "stash": false},
            {"id": thought, "stash": true}
        ]}),
    )
    .await;
    let data = space(&m);
    assert!(data.tasks[&spec.parse().unwrap()].day.is_none());
    let stashed: Vec<String> = iwilldo_domain::query::stash_list(&data)
        .todo
        .iter()
        .map(|id| id.to_string())
        .collect();
    assert_eq!(stashed, vec![thought.clone()]);

    let updated = ok(
        &m,
        "owner",
        "update_tasks",
        json!({"updates": [{"id": spec, "title": "Write the spec", "state": "done", "nature": null}]}),
    )
    .await;
    assert!(updated.contains("- [x] Write the spec"));

    ok(
        &m,
        "owner",
        "move_tasks",
        json!({"moves": [{"id": thought, "sectionId": section}]}),
    )
    .await;
    let view = ok(&m, "owner", "get_project", json!({"projectId": project})).await;
    assert!(view.contains(&format!(
        "## Tasks ({section}) · 1 items\n- [ ] Inbox thought ({thought}) · stash"
    )));
    let rest = ok(
        &m,
        "owner",
        "get_project",
        json!({"projectId": project, "sectionId": section, "offset": 1}),
    )
    .await;
    assert!(rest.contains(&format!("({section}) · 1 items")));
    assert!(!rest.contains(&thought));

    let items = ok(&m, "owner", "get_items", json!({"ids": [spec, "missing"]})).await;
    assert!(items.contains("checklist:\n- [ ] Outline"));
    assert!(items.contains("### Not found: missing"));

    let search = ok(&m, "owner", "search", json!({"query": "milk"})).await;
    assert!(search.contains(&format!("Buy milk ({milk})")));

    assert_eq!(
        ok(&m, "owner", "delete_tasks", json!({"ids": [milk]})).await,
        "Moved 1 tasks to the trash."
    );
    let data = space(&m);
    assert!(data.tasks[&milk.parse().unwrap()].trashed_at.is_some());
    let items = ok(&m, "owner", "get_items", json!({"ids": [milk]})).await;
    assert_eq!(items, format!("### Not found: {milk}"));
}

/// `mcp.test.ts:253`.
#[tokio::test]
async fn a_failing_batch_entry_applies_nothing() {
    let m = Memory::new(today());
    let (_, section) = section_fixture(&m).await;
    let before = space(&m);
    let result = call(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [
            {"title": "First", "sectionId": section},
            {"title": "Second", "sectionId": "missing-section"}
        ]}),
    )
    .await;
    assert_eq!(
        result,
        (
            true,
            "Nothing was applied. Entry #2: section missing-section not found".to_owned()
        )
    );
    assert_eq!(space(&m), before);
}

/// `mcp.test.ts:278`.
#[tokio::test]
async fn creates_a_project_with_its_sections_and_tasks() {
    let m = Memory::new(today());
    section_fixture(&m).await;
    let text = ok(
        &m,
        "owner",
        "create_project",
        json!({"title": "Launch", "sections": [
            {"title": "Now", "tasks": [{"title": "Ship", "date": "2026-12-05"}]},
            {"title": "Later"}
        ]}),
    )
    .await;
    let launch = id_of(&text, "# Launch");
    let now = id_of(&text, "## Now");
    let ship = id_of(&text, "Ship");
    let later = id_of(&text, "## Later");
    assert_eq!(
        text,
        format!(
            "Created project:\n# Launch ({launch})\n## Now ({now}) · 1 items\n- [ ] Ship ({ship}) · 2026-12-05\n## Later ({later}) · 0 items"
        )
    );
    // The default sections were never created.
    let data = space(&m);
    assert_eq!(
        iwilldo_domain::query::project_sections(&data, launch.parse().unwrap()).len(),
        2
    );
    assert!(data.tombstones.is_empty());

    let plain = ok(&m, "owner", "create_project", json!({"title": "Plain"})).await;
    assert!(plain.contains("## Week ("));
    assert!(plain.contains("## Month ("));
    assert!(plain.contains("## Ideas ("));
}

/// `mcp.test.ts:297`.
#[tokio::test]
async fn asks_for_space_id_when_the_account_has_several_spaces() {
    let m = Memory::new(today());
    let home = m.space_id();
    assert!(!call(&m, "owner", "list_projects", json!({})).await.0);
    let second = m.add_space("owner", "Second", &[]);
    let (is_error, text) = call(&m, "owner", "list_projects", json!({})).await;
    assert!(is_error);
    assert!(text.starts_with("Pass spaceId. This account has several spaces: "));
    assert!(text.contains(&format!("Home ({home})")));
    assert!(text.contains(&format!("Second ({second})")));
    assert!(
        !call(
            &m,
            "owner",
            "list_projects",
            json!({"spaceId": home.to_string()})
        )
        .await
        .0
    );
    assert_eq!(
        call(
            &m,
            "partner",
            "list_projects",
            json!({"spaceId": second.to_string()})
        )
        .await,
        (true, "Space not found".to_owned())
    );
}

/// `mcp.test.ts:313`, adapted: there is no viewer role (every member
/// writes), and the creator markers stay.
#[tokio::test]
async fn members_see_who_made_what() {
    let m = Memory::new(today());
    let (project, section) = section_fixture(&m).await;
    let made = ok(
        &m,
        "partner",
        "create_tasks",
        json!({"tasks": [{"title": "Book venue", "sectionId": section}]}),
    )
    .await;
    assert!(!made.contains(" by ") && !made.contains(" via "));
    let view = ok(&m, "owner", "get_project", json!({"projectId": project})).await;
    assert!(view.contains("Book venue ("));
    assert!(view.ends_with(" · by partner@example.test · via Codex"));
    let found = ok(&m, "owner", "search", json!({"query": "venue"})).await;
    assert!(found.starts_with("- [ ] Book venue ("), "{found}");
    assert!(found.ends_with(" · in Fixture / Tasks · by partner@example.test · via Codex"));
    // Partners write too.
    assert!(
        !call(
            &m,
            "partner",
            "create_tasks",
            json!({"tasks": [{"title": "Allowed"}]})
        )
        .await
        .0
    );
}

/// `mcp.test.ts:346`.
#[tokio::test]
async fn assigns_tasks_to_members_by_email_and_names_the_assignee() {
    let m = Memory::new(today());
    let (project, section) = section_fixture(&m).await;
    let made = ok(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [{"title": "Water plants", "sectionId": section}]}),
    )
    .await;
    let task = id_of(&made, "Water plants");
    let assigned = ok(
        &m,
        "owner",
        "update_tasks",
        json!({"updates": [{"id": task, "assignee": "PARTNER@EXAMPLE.TEST"}]}),
    )
    .await;
    assert!(assigned.contains(&format!("Water plants ({task}) · for partner@example.test")));
    let theirs = ok(&m, "partner", "get_project", json!({"projectId": project})).await;
    assert!(theirs.contains(&format!("Water plants ({task}) · for you")));
    let found = ok(&m, "partner", "search", json!({"query": "plants"})).await;
    assert!(found.contains(&format!("Water plants ({task}) · for you")));
    assert_eq!(
        call(
            &m,
            "owner",
            "update_tasks",
            json!({"updates": [{"id": task, "assignee": "nobody@example.com"}]})
        )
        .await,
        (
            true,
            "Nothing was applied. Entry #1: no member has email nobody@example.com".to_owned()
        )
    );
    let cleared = ok(
        &m,
        "owner",
        "update_tasks",
        json!({"updates": [{"id": task, "assignee": null}]}),
    )
    .await;
    assert!(!cleared.contains(" · for "));
}

async fn seed_template(m: &Memory, section: &str) {
    let space_id = m.space_id();
    let caller = m.caller("owner");
    let section: iwilldo_domain::Id = section.parse().unwrap();
    m.write_space(&caller, space_id, move |data: &SpaceData, ctx: &mut Ctx| {
        let task = ops::create_task(
            data,
            ctx,
            ops::NewTask {
                title: "Weekly".into(),
                section: Some(section),
                ..Default::default()
            },
        )?;
        let after = data.applied(&task.writes);
        let template = ops::convert_to_template(&after, ctx, task.id, "FREQ=WEEKLY;INTERVAL=1")?;
        let mut writes = task.writes;
        writes.extend(template.writes);
        Ok(((), super::tools::compact(writes)))
    })
    .await
    .unwrap();
}

/// `mcp.test.ts:396`, without the time-needs-a-date error (times are cut).
#[tokio::test]
async fn organizes_projects_into_folders_and_deletes_into_the_trash() {
    let m = Memory::new(today());
    let (project, section) = section_fixture(&m).await;

    let broken = call(
        &m,
        "owner",
        "create_folder",
        json!({"title": "Broken", "parentId": "nope", "projects": [{"title": "Fine"}]}),
    )
    .await;
    assert_eq!(
        broken,
        (
            true,
            "Nothing was applied. Entry #1: folder or project nope not found".to_owned()
        )
    );

    let folder = ok(
        &m,
        "owner",
        "create_folder",
        json!({"title": "Work", "projects": [
            {"title": "Hiring", "sections": [{"title": "Now", "tasks": [{"title": "Post job"}]}]},
            {"title": "Launch"}
        ]}),
    )
    .await;
    let work = id_of(&folder, "folder: Work");
    let hiring = id_of(&folder, "Hiring");
    let now = id_of(&folder, "section: Now");
    let launch = id_of(&folder, "Launch");
    assert!(folder.contains(&format!(
        "- folder: Work ({work})\n  - Hiring ({hiring}) · 1 todo\n    - section: Now ({now}) · 1\n  - Launch ({launch}) · 0 todo"
    )));

    let moved = ok(
        &m,
        "owner",
        "update_projects",
        json!({"updates": [{"id": project, "title": "Renamed", "parentId": work}]}),
    )
    .await;
    assert!(moved.contains(&format!("- folder: Work ({work})\n  - Renamed ({project})")));
    assert_eq!(
        call(
            &m,
            "owner",
            "update_folders",
            json!({"updates": [{"id": work, "parentId": hiring}]})
        )
        .await,
        (
            true,
            "Nothing was applied. Entry #1: Cannot move a folder or project into itself".to_owned()
        )
    );

    seed_template(&m, &section).await;
    let inbox = iwilldo_domain::ids::inbox_project_id(m.space_id()).to_string();
    let (is_error, text) = call(
        &m,
        "owner",
        "delete_projects",
        json!({"ids": [hiring, project]}),
    )
    .await;
    assert!(is_error);
    assert_eq!(
        text,
        "Nothing was applied. Entry #2: project \"Renamed\" has recurring templates; delete or move them in the app first"
    );
    let (_, text) = call(&m, "owner", "delete_projects", json!({"ids": [inbox]})).await;
    assert_eq!(
        text,
        "Nothing was applied. Entry #1: the inbox cannot be deleted"
    );

    let found = ok(&m, "owner", "search", json!({"query": "post job"})).await;
    let post_job = id_of(&found, "Post job");
    assert_eq!(
        ok(&m, "owner", "delete_projects", json!({"ids": [hiring]})).await,
        "Deleted 1 projects; their tasks are in the trash."
    );
    let data = space(&m);
    assert!(data.tasks[&post_job.parse().unwrap()].trashed_at.is_some());

    assert_eq!(
        ok(&m, "owner", "delete_folders", json!({"ids": [work]})).await,
        "Deleted 1 folders."
    );
    let listed = ok(&m, "owner", "list_projects", json!({})).await;
    assert!(!listed.contains("folder:"));
    assert!(listed.contains(&format!("\n- Renamed ({project})")));
    assert!(listed.contains(&format!("\n- Launch ({launch})")));
}

#[tokio::test]
async fn placement_positions_tasks_in_days_and_sections() {
    let m = Memory::new(today());
    let (project, section) = section_fixture(&m).await;
    let created = ok(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [
            {"title": "A", "sectionId": section, "date": "2026-12-04"},
            {"title": "B", "sectionId": section, "date": "2026-12-04"},
            {"title": "C", "date": "2026-12-05"}
        ]}),
    )
    .await;
    let (a, c) = (id_of(&created, "A"), id_of(&created, "C"));
    ok(
        &m,
        "owner",
        "schedule_tasks",
        json!({"changes": [{"id": c, "date": "2026-12-04", "placement": {"kind": "before", "anchorId": a}}]}),
    )
    .await;
    let day = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-04", "to": "2026-12-04", "includeOverdue": false, "includeStash": false}),
    )
    .await;
    let order: Vec<&str> = day.lines().skip(1).map(|l| &l[6..7]).collect();
    assert_eq!(order, ["C", "A", "B"]);

    ok(
        &m,
        "owner",
        "move_tasks",
        json!({"moves": [{"id": c, "sectionId": section, "placement": {"kind": "first"}}]}),
    )
    .await;
    let view = ok(&m, "owner", "get_project", json!({"projectId": project})).await;
    let order: Vec<&str> = view.lines().skip(2).map(|l| &l[6..7]).collect();
    assert_eq!(order, ["C", "A", "B"]);

    let (is_error, text) = call(
        &m,
        "owner",
        "move_tasks",
        json!({"moves": [{"id": a, "sectionId": section, "placement": {"kind": "after", "anchorId": "elsewhere"}}]}),
    )
    .await;
    assert!(is_error);
    assert_eq!(
        text,
        "Nothing was applied. Entry #1: Placement anchor must be an entity in the destination collection"
    );
    assert_eq!(
        call(
            &m,
            "owner",
            "schedule_tasks",
            json!({"changes": [{"id": a, "placement": {"kind": "first"}}]})
        )
        .await,
        (
            true,
            "Nothing was applied. Entry #1: pass date or stash".to_owned()
        )
    );
    assert_eq!(
        call(
            &m,
            "owner",
            "schedule_tasks",
            json!({"changes": [{"id": a, "stash": true, "placement": {"kind": "first"}}]})
        )
        .await,
        (
            true,
            "Nothing was applied. Entry #1: placement needs a date".to_owned()
        )
    );
}

/// Scheduling to a task's own day (F2, deviation sched-1 removed): without
/// a placement it stays where it is (the fork's MCP); the additive
/// `placement` moves it there, as the fork's REST does.
#[tokio::test]
async fn scheduling_to_its_own_day_moves_it_only_with_a_placement() {
    let m = Memory::new(today());
    let created = ok(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [{"title": "One"}, {"title": "Two"}]}),
    )
    .await;
    let (one, two) = (id_of(&created, "One"), id_of(&created, "Two"));
    ok(
        &m,
        "owner",
        "schedule_tasks",
        json!({"changes": [{"id": one, "date": "2026-12-07"}, {"id": two, "date": "2026-12-07"}]}),
    )
    .await;
    let order = || {
        let data = space(&m);
        let list = iwilldo_domain::query::day_list(&data, "2026-12-07".parse().unwrap());
        list.todo
            .iter()
            .map(|id| data.tasks[id].title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(), ["One", "Two"]);
    ok(
        &m,
        "owner",
        "schedule_tasks",
        json!({"changes": [{"id": one, "date": "2026-12-07"}]}),
    )
    .await;
    assert_eq!(order(), ["One", "Two"], "no placement: stays");
    ok(
        &m,
        "owner",
        "schedule_tasks",
        json!({"changes": [{"id": one, "date": "2026-12-07", "placement": {"kind": "last"}}]}),
    )
    .await;
    assert_eq!(order(), ["Two", "One"], "last: moved");
}

#[tokio::test]
async fn done_tasks_can_be_scheduled_but_not_moved_or_stashed() {
    let m = Memory::new(today());
    let (_, section) = section_fixture(&m).await;
    let created = ok(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [{"title": "Done one"}]}),
    )
    .await;
    let id = id_of(&created, "Done one");
    ok(
        &m,
        "owner",
        "update_tasks",
        json!({"updates": [{"id": id, "state": "done"}]}),
    )
    .await;
    let scheduled = ok(
        &m,
        "owner",
        "schedule_tasks",
        json!({"changes": [{"id": id, "date": "2026-12-07"}]}),
    )
    .await;
    assert!(scheduled.contains("- [x] Done one"));
    assert_eq!(
        call(
            &m,
            "owner",
            "schedule_tasks",
            json!({"changes": [{"id": id, "stash": true}]})
        )
        .await
        .1,
        "Nothing was applied. Entry #1: completed tasks cannot be stashed"
    );
    assert_eq!(
        call(
            &m,
            "owner",
            "move_tasks",
            json!({"moves": [{"id": id, "sectionId": section}]})
        )
        .await
        .1,
        "Nothing was applied. Entry #1: completed tasks cannot be moved"
    );
}

#[tokio::test]
async fn agenda_overdue_and_limits() {
    let m = Memory::new(today());
    let created = ok(
        &m,
        "owner",
        "create_tasks",
        json!({"tasks": [
            {"title": "Late", "date": "2026-11-30"},
            {"title": "Later still", "date": "2026-12-01"}
        ]}),
    )
    .await;
    let late = id_of(&created, "Late");
    let agenda = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-02", "to": "2026-12-02"}),
    )
    .await;
    assert!(agenda.starts_with(&format!(
        "## Overdue (scheduled before 2026-12-02)\n- [ ] Late ({late}) · 2026-11-30 · in Inbox\n- [ ] Later still"
    )));
    assert!(agenda.ends_with("## 2026-12-02 Wed · free\n## Stash\n- none"));
    assert_eq!(
        call(
            &m,
            "owner",
            "get_agenda",
            json!({"from": "2026-12-03", "to": "2026-12-02"})
        )
        .await,
        (true, "from..to must span 1 to 62 days".to_owned())
    );
    assert_eq!(
        call(
            &m,
            "owner",
            "get_agenda",
            json!({"from": "2026-12-01", "to": "2027-02-01"})
        )
        .await,
        (true, "from..to must span 1 to 62 days".to_owned())
    );
    assert!(
        !call(
            &m,
            "owner",
            "get_agenda",
            json!({"from": "2026-12-01", "to": "2027-01-31"})
        )
        .await
        .0
    );
}

async fn rpc_raw(m: &Memory, message: Value) -> String {
    post(m, Some("owner"), &message).await.body
}

/// Captured from the fork's container (`docs/mcp.md` §Transport).
#[tokio::test]
async fn malformed_requests_answer_like_the_fork() {
    let m = Memory::new(today());
    let no_params = rpc_raw(
        &m,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call"}),
    )
    .await;
    assert_eq!(
        no_params,
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32603,\"message\":\"[\\n  {\\n    \\\"expected\\\": \\\"object\\\",\\n    \\\"code\\\": \\\"invalid_type\\\",\\n    \\\"path\\\": [\\n      \\\"params\\\"\\n    ],\\n    \\\"message\\\": \\\"Invalid input: expected object, received undefined\\\"\\n  }\\n]\"}}"
    );
    let partial = rpc_raw(
        &m,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
    )
    .await;
    let message: Value = serde_json::from_str(
        serde_json::from_str::<Value>(&partial).unwrap()["error"]["message"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        message,
        json!([
            {"expected": "object", "code": "invalid_type", "path": ["params", "capabilities"],
             "message": "Invalid input: expected object, received undefined"},
            {"expected": "object", "code": "invalid_type", "path": ["params", "clientInfo"],
             "message": "Invalid input: expected object, received undefined"}
        ])
    );
    let array_args = rpc_raw(
        &m,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "list_projects", "arguments": [1]}}),
    )
    .await;
    assert!(array_args.contains("Invalid input: expected record, received array"));

    // A repeated id answers once, with the first request's answer.
    let dup = post(
        &m,
        Some("owner"),
        &json!([
            {"jsonrpc": "2.0", "id": 1, "method": "ping"},
            {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
        ]),
    )
    .await;
    assert_eq!(dup.body, r#"{"result":{},"jsonrpc":"2.0","id":1}"#);

    let empty = post(&m, Some("owner"), &json!([])).await;
    assert_eq!(empty.status, 202);
    for content_type in ["application/xml", "application/vnd.api+json"] {
        let refused =
            transport::post(&m, &headers(Some("owner"), ACCEPT, content_type), b"{}").await;
        assert_eq!(
            (refused.status, refused.body.as_str()),
            (
                415,
                r#"{"statusCode":415,"code":"FST_ERR_CTP_INVALID_MEDIA_TYPE","error":"Unsupported Media Type","message":"Unsupported Media Type"}"#
            )
        );
    }
    // Fastify parses the body before the route checks the token.
    let no_token = transport::post(&m, &headers(None, ACCEPT, "application/json"), b"").await;
    assert!(no_token.body.contains("FST_ERR_CTP_EMPTY_JSON_BODY"));
}

/// `n` inbox tasks titled `<prefix>NNN`, created through MCP; their ids.
async fn many_tasks(m: &Memory, prefix: &str, n: usize, extra: Value) -> Vec<String> {
    let mut ids = Vec::new();
    for chunk in (0..n).collect::<Vec<_>>().chunks(100) {
        let tasks: Vec<Value> = chunk
            .iter()
            .map(|i| {
                let mut t = extra.clone();
                t["title"] = json!(format!("{prefix}{i:03}"));
                t
            })
            .collect();
        let text = ok(m, "owner", "create_tasks", json!({ "tasks": tasks })).await;
        for i in chunk {
            ids.push(id_of(&text, &format!("{prefix}{i:03}")));
        }
    }
    ids
}

/// Writes registers straight into the space (shapes MCP can't make).
fn poke(m: &Memory, writes: Vec<iwilldo_domain::Write>) {
    let id = m.space_id();
    m.spaces
        .lock()
        .unwrap()
        .get_mut(&id)
        .unwrap()
        .apply(&writes);
}

fn task_write(id: &str, field: iwilldo_domain::TaskField) -> iwilldo_domain::Write {
    iwilldo_domain::Write {
        id: id.parse().unwrap(),
        field: iwilldo_domain::Field::Task(field),
    }
}

/// `mcp/views.test.ts:43`: the stash shows its todo tasks, done entries
/// before them don't count against the 100, and entries sharing a key all
/// show.
#[tokio::test]
async fn stash_paging_keeps_entries_that_share_a_key() {
    let m = Memory::new(today());
    let done = many_tasks(&m, "d", 199, json!({"stash": true})).await;
    let todo = many_tasks(&m, "t", 2, json!({"stash": true})).await;
    let mut writes = Vec::new();
    for (i, id) in done.iter().enumerate() {
        writes.push(task_write(
            id,
            iwilldo_domain::TaskField::State(iwilldo_domain::TaskState::Done),
        ));
        writes.push(task_write(
            id,
            iwilldo_domain::TaskField::Stash(Some(format!("a{i:03}"))),
        ));
    }
    for id in &todo {
        writes.push(task_write(
            id,
            iwilldo_domain::TaskField::Stash(Some("x".into())),
        ));
    }
    poke(&m, writes);
    let agenda = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-03", "to": "2026-12-03", "includeOverdue": false}),
    )
    .await;
    let stash: Vec<&str> = agenda
        .lines()
        .skip_while(|l| *l != "## Stash")
        .skip(1)
        .collect();
    assert_eq!(stash.len(), 2, "{agenda}");
    assert!(stash.iter().all(|l| l.starts_with("- [ ] t00")));

    // A 101st todo task: the first 100 and a more-line.
    many_tasks(&m, "s", 101, json!({"stash": true})).await;
    let agenda = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-03", "to": "2026-12-03", "includeOverdue": false}),
    )
    .await;
    let stash: Vec<&str> = agenda
        .lines()
        .skip_while(|l| *l != "## Stash")
        .skip(1)
        .collect();
    assert_eq!(stash.len(), 101);
    assert_eq!(
        stash[100],
        "- …more stash tasks after the first 100 (use search to find one)"
    );
}

/// `sectionsTasks.test.ts:862` and `:913`: overdue tasks come by date then
/// id, page past 100 with a more-line, and a missing (trashed) task on the
/// same date doesn't hide the others.
#[tokio::test]
async fn overdue_tasks_by_date_then_id_with_a_more_line() {
    let m = Memory::new(today());
    let late = many_tasks(&m, "o", 101, json!({"date": "2026-11-30"})).await;
    let later = many_tasks(&m, "p", 1, json!({"date": "2026-12-01"})).await;
    let upcoming = many_tasks(&m, "u", 1, json!({"date": "2026-12-05"})).await;
    let agenda = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-02", "to": "2026-12-02", "includeStash": false}),
    )
    .await;
    let overdue: Vec<&str> = agenda
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .collect();
    assert_eq!(overdue.len(), 101);
    assert_eq!(
        overdue[100],
        "- …more overdue tasks (call again with a later `from` or reschedule these to see the rest)"
    );
    let mut by_id = late.clone();
    by_id.sort();
    let shown: Vec<String> = overdue[..100].iter().map(|l| id_of(l, &l[6..10])).collect();
    assert_eq!(shown, by_id[..100]);
    assert!(!agenda.contains(&upcoming[0]));

    // Trash two of a date's tasks: the rest of that date and the next show.
    ok(
        &m,
        "owner",
        "delete_tasks",
        json!({"ids": [by_id[0], by_id[1]]}),
    )
    .await;
    let agenda = ok(
        &m,
        "owner",
        "get_agenda",
        json!({"from": "2026-12-02", "to": "2026-12-02", "includeStash": false}),
    )
    .await;
    assert!(!agenda.contains(&by_id[0]) && !agenda.contains(&by_id[1]));
    assert!(agenda.contains(&by_id[2]) && agenda.contains(&by_id[100]));
    assert!(agenda.contains(&later[0]));
    assert!(!agenda.contains("more overdue"));
}
