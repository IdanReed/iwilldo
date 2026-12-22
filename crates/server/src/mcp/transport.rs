//! Stateless Streamable HTTP with JSON responses, hand-rolled to answer
//! like the fork's `@modelcontextprotocol/sdk@1.32.2` transport behind
//! Fastify (`docs/fork/mcp.md` §2, `docs/mcp.md` §Transport): the same
//! status codes, JSON-RPC error bodies, check order, batches, 202 for
//! notifications, and key order in every body. rmcp 3.16.0 answers 406/415
//! as plain text and takes no batches, so it can't (`docs/mcp.md`).

use axum::http::{HeaderMap, Method};
use serde::Serialize;
use serde_json::Value;

use super::backend::Backend;
use super::zod;
use super::{args, tools};
use crate::Caller;

/// The tools, one minified definition per line (`tools.json`).
const TOOLS_JSON: &str = include_str!("tools.json");

/// `initialize`'s instructions (the fork's, without notes, comments and
/// times).
pub const INSTRUCTIONS: &str = "IWillDo is a task manager.
- Folder: groups projects in the sidebar. Folders and projects nest in one tree.
- Project: contains ordered sections; one project is the inbox.
- Section: contains tasks and recurring templates.
- Daily list: the tasks scheduled for a date (YYYY-MM-DD).
- Stash: unscheduled tasks the user keeps at hand.
Read with list_projects, get_project, get_agenda, search and get_items; every line carries IDs you can pass to write tools.
Write tools take arrays: put every change of one request into a single call. A batch is all or nothing.
Dates are the user's local dates; resolve \"today\" and \"next week\" yourself before calling.";

pub const SERVER_NAME: &str = "iwilldo";

/// Protocol versions the server answers with (the SDK's list).
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 5] = [
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
    "2024-10-07",
];

/// The SDK's `MAX_BATCH_SIZE`.
const MAX_BATCH: usize = 100;
/// `maxToolInputElements`.
const MAX_TOOL_INPUT_ELEMENTS: usize = 10_000;

/// An HTTP answer, ready for axum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpAnswer {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

impl HttpAnswer {
    fn json(status: u16, body: String) -> HttpAnswer {
        HttpAnswer {
            status,
            headers: vec![("content-type", "application/json; charset=utf-8".to_owned())],
            body,
        }
    }
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).expect("strings serialise")
}

/// `{"jsonrpc":"2.0","error":{"code":..,"message":..},"id":null}`: the
/// transport's own errors.
fn transport_error(status: u16, code: i64, message: &str) -> HttpAnswer {
    HttpAnswer::json(
        status,
        format!(
            "{{\"jsonrpc\":\"2.0\",\"error\":{{\"code\":{code},\"message\":{}}},\"id\":null}}",
            json_string(message)
        ),
    )
}

/// GET and DELETE: there are no sessions or server-sent streams.
pub fn method_not_allowed() -> HttpAnswer {
    let mut answer = transport_error(405, -32000, "Method not allowed");
    answer.headers.push(("allow", "POST".to_owned()));
    answer
}

/// Fastify's own error body (before the route runs).
fn fastify_error(status: u16, code: &str, error: &str, message: &str) -> HttpAnswer {
    HttpAnswer::json(
        status,
        format!(
            "{{\"statusCode\":{status},\"code\":{},\"error\":{},\"message\":{}}}",
            json_string(code),
            json_string(error),
            json_string(message)
        ),
    )
}

/// The media type of a `Content-Type` header, lowercased, without
/// parameters.
fn essence(content_type: Option<&str>) -> Option<String> {
    content_type.map(|ct| {
        ct.split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    })
}

/// Fastify's 413 for a body over the limit (before the route runs).
pub fn body_too_large() -> HttpAnswer {
    fastify_error(
        413,
        "FST_ERR_CTP_BODY_TOO_LARGE",
        "Payload Too Large",
        "Request body is too large",
    )
}

fn invalid_json() -> HttpAnswer {
    fastify_error(
        400,
        "FST_ERR_CTP_INVALID_JSON_BODY",
        "Bad Request",
        "Body is not valid JSON but content-type is set to 'application/json'",
    )
}

/// What Fastify's body parsers make of the body.
enum Body {
    Json,
    Text,
}

/// Fastify's body parsers, which run before the bearer check: their 400s
/// and 415 come first. Only the syntax is checked here
/// (`serde::de::IgnoredAny`: the same errors and depth limit, nothing
/// allocated per element); the body becomes a tree only once the caller is
/// authenticated (review S1 #1).
fn check_body(headers: &HeaderMap, body: &[u8]) -> Result<Body, HttpAnswer> {
    let content_type = headers.get("content-type").and_then(|v| v.to_str().ok());
    match essence(content_type).as_deref() {
        Some("application/json") => {
            if body.is_empty() {
                return Err(fastify_error(
                    400,
                    "FST_ERR_CTP_EMPTY_JSON_BODY",
                    "Bad Request",
                    "Body cannot be empty when content-type is set to 'application/json'",
                ));
            }
            serde_json::from_slice::<serde::de::IgnoredAny>(body)
                .map(|_| Body::Json)
                .map_err(|_| invalid_json())
        }
        Some("text/plain") => Ok(Body::Text),
        None if body.is_empty() => Ok(Body::Text),
        _ => Err(fastify_error(
            415,
            "FST_ERR_CTP_INVALID_MEDIA_TYPE",
            "Unsupported Media Type",
            "Unsupported Media Type",
        )),
    }
}

/// A JSON-RPC message the SDK's `JSONRPCMessageSchema` accepts.
enum Message {
    Request {
        id: Value,
        method: String,
        params: Option<Value>,
    },
    /// Notifications and client responses: nothing to answer.
    Other,
}

fn is_request_id(v: &Value) -> bool {
    match v {
        Value::String(_) => true,
        Value::Number(n) => n
            .as_f64()
            .is_some_and(|f| f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0),
        _ => false,
    }
}

/// `params` is optional and, when present, an object whose `_meta` (if
/// any) is an object.
fn params_ok(params: Option<&Value>) -> bool {
    match params {
        None => true,
        Some(Value::Object(map)) => map.get("_meta").is_none_or(Value::is_object),
        Some(_) => false,
    }
}

fn classify(value: &Value) -> Option<Message> {
    let map = value.as_object()?;
    if map.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return None;
    }
    let only = |allowed: &[&str]| map.keys().all(|k| allowed.contains(&k.as_str()));
    let method = map.get("method").and_then(Value::as_str);
    // Request: {jsonrpc, id, method, params?}, strict.
    if let (Some(id), Some(method)) = (map.get("id"), method)
        && is_request_id(id)
        && params_ok(map.get("params"))
        && only(&["jsonrpc", "id", "method", "params"])
    {
        return Some(Message::Request {
            id: id.clone(),
            method: method.to_owned(),
            params: map.get("params").cloned(),
        });
    }
    // Notification: {jsonrpc, method, params?}.
    if method.is_some() && params_ok(map.get("params")) && only(&["jsonrpc", "method", "params"]) {
        return Some(Message::Other);
    }
    // Result response: {jsonrpc, id, result: object}.
    if map.get("id").is_some_and(is_request_id)
        && map.get("result").is_some_and(Value::is_object)
        && only(&["jsonrpc", "id", "result"])
    {
        return Some(Message::Other);
    }
    // Error response: {jsonrpc, id?, error: {code: int, message, data?}}.
    let error_ok = map
        .get("error")
        .and_then(Value::as_object)
        .is_some_and(|e| {
            e.get("code")
                .and_then(Value::as_f64)
                .is_some_and(|c| c.fract() == 0.0)
                && e.get("message").is_some_and(Value::is_string)
                && e.keys()
                    .all(|k| ["code", "message", "data"].contains(&k.as_str()))
        });
    if error_ok && map.get("id").is_none_or(is_request_id) && only(&["jsonrpc", "id", "error"]) {
        return Some(Message::Other);
    }
    None
}

/// A type issue of the SDK's request schemas, as zod reports it.
#[derive(Serialize)]
struct TypeIssue {
    expected: &'static str,
    code: &'static str,
    path: Vec<&'static str>,
    message: String,
}

fn type_issue(expected: &'static str, path: &[&'static str], got: Option<&Value>) -> TypeIssue {
    let received = match got {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    };
    TypeIssue {
        expected,
        code: "invalid_type",
        path: path.to_vec(),
        message: format!("Invalid input: expected {expected}, received {received}"),
    }
}

/// A `ZodError`'s message (`JSON.stringify(issues, null, 2)`), which the
/// SDK sends as a -32603 error when a request's params don't parse.
fn zod_error(issues: &[TypeIssue]) -> String {
    serde_json::to_string_pretty(issues).expect("serialises")
}

/// Checks params against the SDK's request schema for `method` (fields in
/// schema order); `Err` holds the type issues.
fn check_params(method: &str, params: Option<&Value>) -> Result<(), Vec<TypeIssue>> {
    // (field, expected type, required)
    let fields: &[(&'static str, &'static str, bool)] = match method {
        "initialize" => &[
            ("protocolVersion", "string", true),
            ("capabilities", "object", true),
            ("clientInfo", "object", true),
        ],
        "tools/call" => &[("name", "string", true), ("arguments", "record", false)],
        "tools/list" => &[("cursor", "string", false)],
        _ => return Ok(()),
    };
    let required_params = matches!(method, "initialize" | "tools/call");
    let Some(map) = params.and_then(Value::as_object) else {
        return if params.is_none() && !required_params {
            Ok(())
        } else {
            Err(vec![type_issue("object", &["params"], params)])
        };
    };
    let mut issues = Vec::new();
    for &(field, expected, required) in fields {
        let value = map.get(field);
        let ok = match (value, expected) {
            (None, _) => !required,
            (Some(v), "string") => v.is_string(),
            (Some(v), _) => v.is_object(),
        };
        if !ok {
            issues.push(type_issue(expected, &["params", field], value));
        }
        if field == "clientInfo"
            && let Some(Value::Object(info)) = value
        {
            for name in ["name", "version"] {
                if !info.get(name).is_some_and(Value::is_string) {
                    issues.push(type_issue(
                        "string",
                        &["params", "clientInfo", name],
                        info.get(name),
                    ));
                }
            }
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues)
    }
}

fn is_initialize(message: &Message) -> bool {
    matches!(message, Message::Request { method, params, .. }
        if method == "initialize" && check_params(method, params.as_ref()).is_ok())
}

/// `{"result":…,"jsonrpc":"2.0","id":…}` (the SDK's key order).
fn result_response(id: &Value, result: &str) -> String {
    format!("{{\"result\":{result},\"jsonrpc\":\"2.0\",\"id\":{id}}}")
}

fn error_response(id: &Value, code: i64, message: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":{}}}}}",
        json_string(message)
    )
}

#[derive(Serialize)]
struct TextContent<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct ToolOk<'a> {
    content: [TextContent<'a>; 1],
}

/// A tool's own failure (`toolError`: `isError` first).
#[derive(Serialize)]
struct ToolFailed<'a> {
    #[serde(rename = "isError")]
    is_error: bool,
    content: [TextContent<'a>; 1],
}

/// The SDK's `createToolError` (`content` first).
#[derive(Serialize)]
struct SdkFailed<'a> {
    content: [TextContent<'a>; 1],
    #[serde(rename = "isError")]
    is_error: bool,
}

fn text(text: &str) -> [TextContent<'_>; 1] {
    [TextContent { kind: "text", text }]
}

fn tool_ok(body: &str) -> String {
    serde_json::to_string(&ToolOk {
        content: text(body),
    })
    .expect("serialises")
}

fn tool_failed(body: &str) -> String {
    serde_json::to_string(&ToolFailed {
        is_error: true,
        content: text(body),
    })
    .expect("serialises")
}

fn sdk_failed(body: &str) -> String {
    serde_json::to_string(&SdkFailed {
        content: text(body),
        is_error: true,
    })
    .expect("serialises")
}

/// The `tools/list` result.
pub fn tools_list() -> String {
    format!("{{\"tools\":{}}}", TOOLS_JSON.replace('\n', ""))
}

fn initialize_result(requested: &str) -> String {
    let version = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
        requested
    } else {
        SUPPORTED_PROTOCOL_VERSIONS[0]
    };
    format!(
        "{{\"protocolVersion\":{},\"capabilities\":{{\"tools\":{{\"listChanged\":true}}}},\"serverInfo\":{{\"name\":{},\"version\":{}}},\"instructions\":{}}}",
        json_string(version),
        json_string(SERVER_NAME),
        json_string(env!("CARGO_PKG_VERSION")),
        json_string(INSTRUCTIONS)
    )
}

/// One `tools/call`, as the SDK's `McpServer` answers it.
async fn call_tool<B: Backend>(
    backend: &B,
    caller: &Caller,
    name: &str,
    arguments: Value,
) -> String {
    let Some(schema) = args::schema(name) else {
        return sdk_failed(&format!("MCP error -32602: Tool {name} not found"));
    };
    if zod::element_count(&arguments) > MAX_TOOL_INPUT_ELEMENTS {
        return sdk_failed(&format!(
            "MCP error -32602: Invalid arguments for tool {name}: arguments contain more than the maximum of {MAX_TOOL_INPUT_ELEMENTS} elements"
        ));
    }
    let parsed = match zod::parse(&schema, Some(&arguments)) {
        Ok(value) => value.unwrap_or_default(),
        Err(issues) => {
            return sdk_failed(&format!(
                "MCP error -32602: Input validation error: Invalid arguments for tool {name}: {}",
                zod::render_issues(&issues)
            ));
        }
    };
    match tools::call(backend, caller, name, parsed).await {
        Ok(body) => tool_ok(&body),
        Err(body) => tool_failed(&body),
    }
}

/// One request's response object.
async fn respond<B: Backend>(
    backend: &B,
    caller: &Caller,
    id: &Value,
    method: &str,
    params: Option<&Value>,
) -> String {
    if let Err(issues) = check_params(method, params) {
        return error_response(id, -32603, &zod_error(&issues));
    }
    let field = |name: &str| params.and_then(|p| p.get(name));
    match method {
        "initialize" => {
            let version = field("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or_default();
            result_response(id, &initialize_result(version))
        }
        "ping" => result_response(id, "{}"),
        "tools/list" => result_response(id, &tools_list()),
        "tools/call" => {
            let name = field("name").and_then(Value::as_str).unwrap_or_default();
            let arguments = field("arguments")
                .cloned()
                .unwrap_or_else(|| Value::Object(Default::default()));
            result_response(id, &call_tool(backend, caller, name, arguments).await)
        }
        _ => error_response(id, -32601, "Method not found"),
    }
}

/// `POST /api/mcp`.
pub async fn post<B: Backend>(backend: &B, headers: &HeaderMap, body: &[u8]) -> HttpAnswer {
    let kind = match check_body(headers, body) {
        Ok(kind) => kind,
        Err(answer) => return answer,
    };
    let caller = match backend.authenticate(headers).await {
        Ok(caller) => caller,
        Err(failure) if failure.status == 401 => {
            let mut answer = transport_error(401, -32001, "A valid bearer token is required");
            answer
                .headers
                .push(("www-authenticate", "Bearer".to_owned()));
            return answer;
        }
        Err(failure) => {
            return transport_error(failure.status, -32603, &failure.message);
        }
    };
    // Authenticated: now the body becomes a tree. Where serde_json's syntax
    // check and its parse disagree (invalid UTF-8 or a lone surrogate in a
    // string, a number out of range), the answer is the body parser's 400,
    // still before any other check, as it was.
    let raw = match kind {
        Body::Json => match serde_json::from_slice::<Value>(body) {
            Ok(raw) => Some(raw),
            Err(_) => return invalid_json(),
        },
        Body::Text => None,
    };
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let accept = header("accept").unwrap_or_default();
    if !accept.contains("application/json") || !accept.contains("text/event-stream") {
        return transport_error(
            406,
            -32000,
            "Not Acceptable: Client must accept both application/json and text/event-stream",
        );
    }
    if essence(header("content-type")).as_deref() != Some("application/json") {
        return transport_error(
            415,
            -32000,
            "Unsupported Media Type: Content-Type must be application/json",
        );
    }
    let Some(raw) = raw else {
        unreachable!("a JSON content type parsed as JSON");
    };
    if let Value::Array(items) = &raw
        && items.len() > MAX_BATCH
    {
        return transport_error(
            400,
            -32600,
            &format!("Invalid Request: Batch must not exceed {MAX_BATCH} messages"),
        );
    }
    let values: Vec<&Value> = match &raw {
        Value::Array(items) => items.iter().collect(),
        single => vec![single],
    };
    let Some(messages) = values.into_iter().map(classify).collect::<Option<Vec<_>>>() else {
        return transport_error(400, -32700, "Parse error: Invalid JSON-RPC message");
    };
    let initializing = messages.iter().any(is_initialize);
    if initializing && messages.len() > 1 {
        return transport_error(
            400,
            -32600,
            "Invalid Request: Only one initialization request is allowed",
        );
    }
    if !initializing
        && let Some(version) = header("mcp-protocol-version")
        && !SUPPORTED_PROTOCOL_VERSIONS.contains(&version)
    {
        return transport_error(
            400,
            -32000,
            &format!(
                "Bad Request: Unsupported protocol version: {version} (supported versions: {})",
                SUPPORTED_PROTOCOL_VERSIONS.join(", ")
            ),
        );
    }
    // Answers by request id, in the order ids first appear; a repeated id
    // keeps its first answer (the SDK sends the batch once the first answer
    // for each id is in, and drops the later one).
    let mut answers: Vec<(Value, String)> = Vec::new();
    for message in &messages {
        if let Message::Request { id, method, params } = message {
            let response = respond(backend, &caller, id, method, params.as_ref()).await;
            if !answers.iter().any(|(seen, _)| seen == id) {
                answers.push((id.clone(), response));
            }
        }
    }
    match answers.as_slice() {
        [] => HttpAnswer {
            status: 202,
            headers: vec![("content-type", "text/plain; charset=utf-8".to_owned())],
            body: String::new(),
        },
        [(_, one)] => HttpAnswer::json(200, one.clone()),
        many => HttpAnswer::json(
            200,
            format!(
                "[{}]",
                many.iter()
                    .map(|(_, r)| r.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        ),
    }
}

/// Dispatches by HTTP method (the router only sends POST, GET and DELETE).
pub async fn handle<B: Backend>(
    backend: &B,
    method: &Method,
    headers: &HeaderMap,
    body: &[u8],
) -> HttpAnswer {
    if method == Method::POST {
        post(backend, headers, body).await
    } else {
        method_not_allowed()
    }
}
