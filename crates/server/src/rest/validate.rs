//! Request parsing and validation for the REST subset, as Fastify with
//! `fastify-type-provider-zod` does it in the fork: the body parser's own
//! errors first, then params, body and query validated in that order (the
//! first failing part answers), each zod issue printed as
//! `<part>/<path> <message>` and joined with `, `.

use axum::http::HeaderMap;
use serde_json::{Map, Value};

use super::{Answer, Route};
use crate::mcp::args::{Placement, date, placement, typed};
use crate::mcp::zod::{self, Issue, Schema, Seg, StrCheck};
use iwilldo_domain::LocalDate;

/// A validated request.
pub enum Request {
    Move {
        task: String,
        section: String,
        placement: Placement,
    },
    Schedule {
        task: String,
        date: LocalDate,
        placement: Option<Placement>,
    },
    DayItems {
        date: LocalDate,
        done: bool,
    },
    SectionItems {
        section: String,
        done: bool,
    },
}

fn fastify_error(status: u16, code: &str, error: &str, message: &str) -> Answer {
    Answer {
        status,
        body: serde_json::json!({
            "statusCode": status, "code": code, "error": error, "message": message
        })
        .to_string(),
    }
}

/// Fastify's body parsers: JSON for `application/json`, a string for
/// `text/plain`, `null` without a body; anything else is a 415.
pub fn parse_body(headers: &HeaderMap, body: &[u8]) -> Result<Value, Answer> {
    let essence = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            ct.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        });
    match essence.as_deref() {
        Some("application/json") => {
            if body.is_empty() {
                return Err(fastify_error(
                    400,
                    "FST_ERR_CTP_EMPTY_JSON_BODY",
                    "Bad Request",
                    "Body cannot be empty when content-type is set to 'application/json'",
                ));
            }
            serde_json::from_slice(body).map_err(|_| {
                fastify_error(
                    400,
                    "FST_ERR_CTP_INVALID_JSON_BODY",
                    "Bad Request",
                    "Body is not valid JSON but content-type is set to 'application/json'",
                )
            })
        }
        Some("text/plain") => Ok(Value::String(String::from_utf8_lossy(body).into_owned())),
        None if body.is_empty() => Ok(Value::Null),
        _ => Err(fastify_error(
            415,
            "FST_ERR_CTP_INVALID_MEDIA_TYPE",
            "Unsupported Media Type",
            "Unsupported Media Type",
        )),
    }
}

/// `part/a/b message, part/c message`.
fn render(part: &str, issues: &[Issue]) -> String {
    issues
        .iter()
        .map(|issue| {
            let path: Vec<String> = issue
                .path
                .iter()
                .map(|seg| match seg {
                    Seg::Key(k) => k.clone(),
                    Seg::Index(i) => i.to_string(),
                })
                .collect();
            format!("{part}/{} {}", path.join("/"), issue.message)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn check(part: &str, schema: &Schema, value: &Value) -> Result<Value, String> {
    zod::parse(schema, Some(value))
        .map(|v| v.unwrap_or(Value::Null))
        .map_err(|issues| render(part, &issues))
}

fn id_param() -> Schema {
    Schema::String(vec![StrCheck::Min(1)])
}

fn is_task_time(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && matches!(
            (b[0], b[1]),
            (b'0' | b'1', b'0'..=b'9') | (b'2', b'0'..=b'3')
        )
        && matches!((b[3], b[4]), (b'0'..=b'5', b'0'..=b'9'))
}

/// `a=b&c=d`, percent-decoded (a repeated key becomes an array, as
/// Fastify's query parser makes it).
fn query_object(query: Option<&str>) -> Value {
    let mut map = Map::new();
    for pair in query
        .unwrap_or_default()
        .split('&')
        .filter(|p| !p.is_empty())
    {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let (k, v) = (decode(k), decode(v));
        match map.get_mut(&k) {
            Some(Value::Array(items)) => items.push(Value::String(v)),
            Some(existing) => {
                let first = existing.take();
                *existing = Value::Array(vec![first, Value::String(v)]);
            }
            None => {
                map.insert(k, Value::String(v));
            }
        }
    }
    Value::Object(map)
}

fn decode(s: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let escaped = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| Some(hex(bytes[i + 1])? * 16 + hex(bytes[i + 2])?))
            .flatten();
        match (bytes[i], escaped) {
            (_, Some(b)) => {
                out.push(b);
                i += 2;
            }
            (b'+', _) => out.push(b' '),
            (b, _) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn local_date(part: &str, raw: &str) -> Result<LocalDate, String> {
    raw.parse()
        .map_err(|_| format!("{part}/date date {raw} is outside 1900-01-01..2199-12-31"))
}

fn state_query(key: &'static str, query: Option<&str>) -> Result<bool, String> {
    let schema = Schema::Object(vec![(
        key,
        Schema::Enum(&["todo", "done"]).default(Value::String("todo".into())),
    )]);
    let parsed = check("querystring", &schema, &query_object(query))?;
    Ok(parsed[key] == "done")
}

/// Validates a space-scoped request (`params`, then `body`, then
/// `querystring`).
pub fn request(route: &Route, body: &Value, query: Option<&str>) -> Result<Request, String> {
    match route {
        Route::Move { task } => {
            let params = Schema::Object(vec![("taskId", id_param())]);
            check("params", &params, &serde_json::json!({ "taskId": task }))?;
            let schema = Schema::StrictObject(vec![
                ("projectSectionId", id_param()),
                ("placement", placement()),
            ]);
            let parsed = check("body", &schema, body)?;
            Ok(Request::Move {
                task: task.clone(),
                section: parsed["projectSectionId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                placement: typed(&parsed["placement"]),
            })
        }
        Route::Schedule { task } => {
            let params = Schema::Object(vec![("taskId", id_param())]);
            check("params", &params, &serde_json::json!({ "taskId": task }))?;
            // `time` is accepted and ignored (times are cut), so old
            // helper calls still work.
            let schema = Schema::StrictObject(vec![
                ("date", date()),
                (
                    "time",
                    Schema::String(vec![StrCheck::Matches(
                        is_task_time,
                        "Expected a 24-hour time in HH:mm format",
                    )])
                    .nullable()
                    .optional(),
                ),
                ("placement", placement().optional()),
            ]);
            let parsed = check("body", &schema, body)?;
            let raw = parsed["date"].as_str().unwrap_or_default();
            Ok(Request::Schedule {
                task: task.clone(),
                date: local_date("body", raw)?,
                placement: parsed.get("placement").map(typed::<Placement>),
            })
        }
        Route::DayItems { date: raw } => {
            let params = Schema::Object(vec![("date", date())]);
            check("params", &params, &serde_json::json!({ "date": raw }))?;
            let day = local_date("params", raw)?;
            Ok(Request::DayItems {
                date: day,
                done: state_query("state", query)?,
            })
        }
        Route::SectionItems { section } => {
            let params = Schema::Object(vec![("sectionId", id_param())]);
            check(
                "params",
                &params,
                &serde_json::json!({ "sectionId": section }),
            )?;
            Ok(Request::SectionItems {
                section: section.clone(),
                done: state_query("taskState", query)?,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_follow_fastify_and_zod() {
        let route = Route::Move { task: "x".into() };
        let err = request(
            &route,
            &json!({"projectSectionId": "", "placement": {"kind": "nope"}, "extra": 1}),
            None,
        )
        .err()
        .unwrap();
        assert_eq!(
            err,
            "body/projectSectionId Too small: expected string to have >=1 characters, body/placement/kind Invalid discriminator value. Expected 'first' | 'last' | 'before' | 'after', body/ Unrecognized key: \"extra\""
        );
        assert_eq!(
            request(&route, &Value::Null, None).err().unwrap(),
            "body/ Invalid input: expected object, received null"
        );
        let schedule = Route::Schedule { task: "x".into() };
        assert_eq!(
            request(&schedule, &json!({"date": "2026-02-30"}), None)
                .err()
                .unwrap(),
            "body/date Invalid ISO date"
        );
        assert_eq!(
            request(
                &schedule,
                &json!({"date": "2026-02-03", "time": "9:00"}),
                None
            )
            .err()
            .unwrap(),
            "body/time Expected a 24-hour time in HH:mm format"
        );
        assert!(
            request(
                &schedule,
                &json!({"date": "2026-02-03", "time": null}),
                None
            )
            .is_ok()
        );
        let day = Route::DayItems {
            date: "2026-13-01".into(),
        };
        assert_eq!(
            request(&day, &Value::Null, None).err().unwrap(),
            "params/date Invalid ISO date"
        );
        let day = Route::DayItems {
            date: "2026-12-01".into(),
        };
        assert_eq!(
            request(&day, &Value::Null, Some("state=x")).err().unwrap(),
            "querystring/state Invalid option: expected one of \"todo\"|\"done\""
        );
        assert!(matches!(
            request(&day, &Value::Null, Some("state=done&other=1")),
            Ok(Request::DayItems { done: true, .. })
        ));
    }

    #[test]
    fn decodes_queries() {
        assert_eq!(
            query_object(Some("a=1%202&b=x+y&a=3")),
            json!({"a": ["1 2", "3"], "b": "x y"})
        );
    }
}
