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

fn invalid_json() -> Answer {
    fastify_error(
        400,
        "FST_ERR_CTP_INVALID_JSON_BODY",
        "Bad Request",
        "Body is not valid JSON but content-type is set to 'application/json'",
    )
}

/// What Fastify's body parsers make of a body: JSON for `application/json`,
/// a string for `text/plain`, `null` without a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Json,
    Text,
    Empty,
}

/// Fastify's body parsers, which run before the bearer check (their 400s
/// and 415 come first). Only the syntax is checked (`IgnoredAny`: the same
/// errors and depth limit, nothing allocated per element): the body is
/// parsed after authentication, [`parse_body`] or [`parse_shallow`] (review
/// S1 #1).
pub fn check_body(headers: &HeaderMap, body: &[u8]) -> Result<BodyKind, Answer> {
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
            serde_json::from_slice::<serde::de::IgnoredAny>(body)
                .map(|_| BodyKind::Json)
                .map_err(|_| invalid_json())
        }
        Some("text/plain") => Ok(BodyKind::Text),
        None if body.is_empty() => Ok(BodyKind::Empty),
        _ => Err(fastify_error(
            415,
            "FST_ERR_CTP_INVALID_MEDIA_TYPE",
            "Unsupported Media Type",
            "Unsupported Media Type",
        )),
    }
}

/// A checked body as a tree (an authenticated caller's).
pub fn parse_body(kind: BodyKind, body: &[u8]) -> Result<Value, Answer> {
    match kind {
        BodyKind::Json => serde_json::from_slice(body).map_err(|_| invalid_json()),
        BodyKind::Text => Ok(Value::String(String::from_utf8_lossy(body).into_owned())),
        BodyKind::Empty => Ok(Value::Null),
    }
}

/// A checked body as far as validation looks, for a caller without a valid
/// token: the fork validates the body before it answers 401, so this must
/// give the same answer as [`parse_body`], without the tree. No REST body
/// schema has an array, and none looks below the second level (`placement`
/// → `kind`, `anchorId`), so every array and every object below that is
/// kept empty, of its type: validation sees the same types and keys.
pub fn parse_shallow(kind: BodyKind, body: &[u8]) -> Result<Value, Answer> {
    match kind {
        BodyKind::Json => {
            let mut de = serde_json::Deserializer::from_slice(body);
            let value = serde::de::DeserializeSeed::deserialize(Shallow { depth: 0 }, &mut de)
                .and_then(|v| de.end().map(|()| v));
            value.map_err(|_| invalid_json())
        }
        other => parse_body(other, body),
    }
}

/// Objects below this depth are kept empty by [`parse_shallow`].
const SHALLOW_DEPTH: usize = 2;

/// One value of [`parse_shallow`] at `depth` (0: the body).
#[derive(Clone, Copy)]
struct Shallow {
    depth: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for Shallow {
    type Value = Value;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Shallow {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::from(v))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::from(v))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
        Ok(Value::Array(Vec::new()))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut out = Map::new();
        if self.depth >= SHALLOW_DEPTH {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            return Ok(Value::Object(out));
        }
        let inner = Shallow {
            depth: self.depth + 1,
        };
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(inner)?;
            out.insert(key, value);
        }
        Ok(Value::Object(out))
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

    /// Validation of the shallow tree (an unauthenticated request's) gives
    /// the answer the full tree does, for any body: random JSON with the
    /// schemas' keys and values, nested and in arrays.
    #[test]
    fn the_shallow_body_validates_like_the_full_one() {
        struct Rng(u64);
        impl Rng {
            fn below(&mut self, n: u64) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0 % n
            }
        }
        const KEYS: [&str; 7] = [
            "projectSectionId",
            "placement",
            "kind",
            "anchorId",
            "date",
            "time",
            "extra",
        ];
        const STRINGS: [&str; 10] = [
            "",
            "first",
            "last",
            "before",
            "after",
            "middle",
            "2026-02-03",
            "2026-02-30",
            "09:00",
            "9:00",
        ];
        fn value(rng: &mut Rng, depth: u32) -> Value {
            match rng.below(if depth >= 4 { 6 } else { 9 }) {
                0 => Value::Null,
                1 => Value::Bool(rng.below(2) == 0),
                2 => json!(rng.below(100)),
                3 => json!(-1.5),
                4 | 5 => json!(STRINGS[rng.below(STRINGS.len() as u64) as usize]),
                6 => Value::Array((0..rng.below(3)).map(|_| value(rng, depth + 1)).collect()),
                _ => {
                    let mut map = Map::new();
                    for _ in 0..rng.below(4) {
                        let key = KEYS[rng.below(KEYS.len() as u64) as usize];
                        map.insert(key.into(), value(rng, depth + 1));
                    }
                    Value::Object(map)
                }
            }
        }
        fn summary(r: Result<Request, String>) -> String {
            match r {
                Ok(Request::Move {
                    section, placement, ..
                }) => format!("move {section} {placement:?}"),
                Ok(Request::Schedule {
                    date, placement, ..
                }) => format!("schedule {date:?} {placement:?}"),
                Ok(_) => "other".into(),
                Err(e) => e,
            }
        }
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut failing = 0;
        for _ in 0..20_000 {
            let body = value(&mut rng, 0).to_string();
            let full = parse_body(BodyKind::Json, body.as_bytes()).unwrap();
            let shallow = parse_shallow(BodyKind::Json, body.as_bytes()).unwrap();
            for route in [
                Route::Move { task: "t".into() },
                Route::Schedule { task: "t".into() },
            ] {
                let want = summary(request(&route, &full, None));
                failing += usize::from(!want.starts_with("move") && !want.starts_with("schedule"));
                assert_eq!(summary(request(&route, &shallow, None)), want, "{body}");
            }
        }
        assert!(failing > 1000 && failing < 40_000, "{failing}");
        // Arrays and deep objects are kept empty, of their type.
        let shallow = parse_shallow(
            BodyKind::Json,
            br#"{"a":[0,0,{"b":1}],"placement":{"kind":"x","anchorId":{"deep":[1]}}}"#,
        )
        .unwrap();
        assert_eq!(
            shallow,
            json!({"a": [], "placement": {"kind": "x", "anchorId": {}}})
        );
        // Bad JSON is refused alike.
        for bad in [&b"{"[..], b"[1,]", b"{\"a\":1} x"] {
            assert!(parse_shallow(BodyKind::Json, bad).is_err());
            assert!(parse_body(BodyKind::Json, bad).is_err());
        }
    }

    #[test]
    fn decodes_queries() {
        assert_eq!(
            query_object(Some("a=1%202&b=x+y&a=3")),
            json!({"a": ["1 2", "3"], "b": "x y"})
        );
    }
}
