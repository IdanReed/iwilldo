//! The argument validation the fork's MCP tools get from zod 4.4.3, re-done
//! for the schemas IWillDo keeps, with zod's English messages, issue order
//! and abort rules, so a bad call reads the same on both servers
//! (`docs/fork/mcp.md` §5.1):
//!
//! - an object checks its shape's keys in declaration order and strips keys
//!   it doesn't know (`time`/`durationMinutes` are "accepted and ignored"
//!   this way);
//! - a value's type is checked first; a wrong type aborts its checks;
//! - checks run in order; a failed length/format check lets later checks run,
//!   a failed `int` or enum check doesn't;
//! - an array runs its length checks only when no element issue aborted;
//! - `.default()` fills `undefined` without checking, `.optional()` lets
//!   `undefined` through, `.nullable()` lets `null` through;
//! - issues print as `<message> at <path>` (`a.b[0].c`), joined by `\n`.

use serde_json::{Map, Value};

use super::text::js_trim;

/// One step of an issue's path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seg {
    Key(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub path: Vec<Seg>,
    pub message: String,
    /// zod's `continue`: later checks of the same value still run.
    pub cont: bool,
}

impl Issue {
    fn new(message: impl Into<String>, cont: bool) -> Issue {
        Issue {
            path: Vec::new(),
            message: message.into(),
            cont,
        }
    }

    /// `<message>` or `<message> at <dot path>` (the MCP SDK's
    /// `getParseErrorMessage`).
    pub fn render(&self) -> String {
        if self.path.is_empty() {
            return self.message.clone();
        }
        let mut path = String::new();
        for (i, seg) in self.path.iter().enumerate() {
            match seg {
                Seg::Key(k) if i == 0 => path.push_str(k),
                Seg::Key(k) => {
                    path.push('.');
                    path.push_str(k);
                }
                Seg::Index(n) if i == 0 => path.push_str(&n.to_string()),
                Seg::Index(n) => path.push_str(&format!("[{n}]")),
            }
        }
        format!("{} at {path}", self.message)
    }
}

/// All issues, as the MCP SDK joins them.
pub fn render_issues(issues: &[Issue]) -> String {
    issues
        .iter()
        .map(Issue::render)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Debug)]
pub enum StrCheck {
    /// `.trim()` (JS whitespace).
    Trim,
    /// `.min(n)` in UTF-16 code units.
    Min(usize),
    /// `z.iso.date()`.
    IsoDate,
    /// `z.email()`.
    Email,
    /// `.regex(re, message)`, as a predicate.
    Matches(fn(&str) -> bool, &'static str),
}

#[derive(Clone, Debug)]
pub enum NumCheck {
    /// `.int()`: a safe integer.
    Int,
    Min(i64),
    Max(i64),
}

#[derive(Clone, Debug)]
pub enum Schema {
    /// `z.object(shape)`: strips unknown keys.
    Object(Vec<(&'static str, Schema)>),
    /// `z.object(shape).strict()`: unknown keys are an issue.
    StrictObject(Vec<(&'static str, Schema)>),
    String(Vec<StrCheck>),
    Number(Vec<NumCheck>),
    Boolean,
    /// `z.enum([...])`.
    Enum(&'static [&'static str]),
    /// `z.literal(value)`.
    Literal(&'static str),
    /// `z.array(item)` with `.min(n)` / `.max(n)`.
    Array {
        item: Box<Schema>,
        min: Option<usize>,
        max: Option<usize>,
    },
    Optional(Box<Schema>),
    Nullable(Box<Schema>),
    Default(Box<Schema>, Value),
    /// `z.discriminatedUnion(key, options)`; each option is a (strict)
    /// object whose `key` is a literal.
    Discriminated {
        key: &'static str,
        options: Vec<(&'static str, Schema)>,
    },
}

impl Schema {
    pub fn optional(self) -> Schema {
        Schema::Optional(Box::new(self))
    }

    pub fn nullable(self) -> Schema {
        Schema::Nullable(Box::new(self))
    }

    pub fn default(self, value: Value) -> Schema {
        Schema::Default(Box::new(self), value)
    }

    pub fn array(self, min: Option<usize>, max: Option<usize>) -> Schema {
        Schema::Array {
            item: Box::new(self),
            min,
            max,
        }
    }
}

/// zod's `util.parsedType` for a JSON value (`None` is `undefined`).
fn parsed_type(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn invalid_type(expected: &str, input: Option<&Value>) -> Issue {
    Issue::new(
        format!(
            "Invalid input: expected {expected}, received {}",
            parsed_type(input)
        ),
        false,
    )
}

fn prefixed(mut issues: Vec<Issue>, seg: Seg) -> Vec<Issue> {
    for issue in &mut issues {
        issue.path.insert(0, seg.clone());
    }
    issues
}

fn aborted(issues: &[Issue], from: usize) -> bool {
    issues[from..].iter().any(|i| !i.cont)
}

/// Whether `s` is a valid `YYYY-MM-DD` calendar date (zod's ISO date regex:
/// four ASCII digits for any year 0000–9999, Gregorian leap years).
pub fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = &b[r];
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    let (Some(y), Some(m), Some(d)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// zod 4's email regex:
/// `^(?!\.)(?!.*\.\.)([A-Za-z0-9_'+\-\.]*)[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\-]*\.)+[A-Za-z]{2,}$`.
pub fn is_email(s: &str) -> bool {
    if s.starts_with('.') || s.contains("..") {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    let local_ok = |c: char| c.is_ascii_alphanumeric() || "_'+-.".contains(c);
    let Some(last) = local.chars().last() else {
        return false;
    };
    if !local.chars().all(local_ok) || !(last.is_ascii_alphanumeric() || "_+-".contains(last)) {
        return false;
    }
    // `(label\.)+tld`: at least one label, each starting alphanumeric.
    let Some((labels, tld)) = domain.rsplit_once('.') else {
        return false;
    };
    tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && labels.split('.').all(|label| {
            let mut chars = label.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS `Number.isInteger` for a JSON number.
fn integer_value(n: &serde_json::Number) -> Option<f64> {
    if let Some(i) = n.as_i64() {
        return Some(i as f64);
    }
    if let Some(u) = n.as_u64() {
        return Some(u as f64);
    }
    n.as_f64().filter(|f| f.is_finite() && f.fract() == 0.0)
}

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Validates `input` (`None` = `undefined`) and returns the parsed value
/// (`None` = `undefined`) or the issues.
pub fn parse(schema: &Schema, input: Option<&Value>) -> Result<Option<Value>, Vec<Issue>> {
    let mut issues = Vec::new();
    let out = run(schema, input, &mut issues);
    if issues.is_empty() {
        Ok(out)
    } else {
        Err(issues)
    }
}

fn run(schema: &Schema, input: Option<&Value>, issues: &mut Vec<Issue>) -> Option<Value> {
    match schema {
        Schema::Optional(inner) => match input {
            None => None,
            Some(_) => run(inner, input, issues),
        },
        Schema::Nullable(inner) => match input {
            Some(Value::Null) => Some(Value::Null),
            _ => run(inner, input, issues),
        },
        Schema::Default(inner, value) => match input {
            None => Some(value.clone()),
            Some(_) => run(inner, input, issues),
        },
        Schema::Boolean => match input {
            Some(v @ Value::Bool(_)) => Some(v.clone()),
            _ => {
                issues.push(invalid_type("boolean", input));
                None
            }
        },
        Schema::Enum(values) => match input {
            Some(Value::String(s)) if values.contains(&s.as_str()) => {
                Some(Value::String(s.clone()))
            }
            _ => {
                let message = if values.len() == 1 {
                    format!("Invalid input: expected \"{}\"", values[0])
                } else {
                    let joined: Vec<String> = values.iter().map(|v| format!("\"{v}\"")).collect();
                    format!("Invalid option: expected one of {}", joined.join("|"))
                };
                issues.push(Issue::new(message, false));
                None
            }
        },
        Schema::Literal(value) => match input {
            Some(Value::String(s)) if s == value => Some(Value::String(s.clone())),
            _ => {
                issues.push(Issue::new(
                    format!("Invalid input: expected \"{value}\""),
                    false,
                ));
                None
            }
        },
        Schema::String(checks) => {
            let Some(Value::String(s)) = input else {
                issues.push(invalid_type("string", input));
                return None;
            };
            let mut s = s.clone();
            let start = issues.len();
            for check in checks {
                if aborted(issues, start) {
                    break;
                }
                match check {
                    StrCheck::Trim => s = js_trim(&s).to_owned(),
                    StrCheck::Min(n) => {
                        if utf16_len(&s) < *n {
                            issues.push(Issue::new(
                                format!("Too small: expected string to have >={n} characters"),
                                true,
                            ));
                        }
                    }
                    StrCheck::IsoDate => {
                        if !is_iso_date(&s) {
                            issues.push(Issue::new("Invalid ISO date", true));
                        }
                    }
                    StrCheck::Email => {
                        if !is_email(&s) {
                            issues.push(Issue::new("Invalid email address", true));
                        }
                    }
                    StrCheck::Matches(ok, message) => {
                        if !ok(&s) {
                            issues.push(Issue::new(*message, true));
                        }
                    }
                }
            }
            Some(Value::String(s))
        }
        Schema::Number(checks) => {
            let Some(Value::Number(n)) = input else {
                issues.push(invalid_type("number", input));
                return None;
            };
            let value = n.as_f64().unwrap_or(f64::NAN);
            let start = issues.len();
            for check in checks {
                if aborted(issues, start) {
                    break;
                }
                match check {
                    NumCheck::Int => match integer_value(n) {
                        None => issues.push(Issue::new(
                            "Invalid input: expected int, received number",
                            false,
                        )),
                        Some(i) if i > MAX_SAFE_INTEGER => issues.push(Issue::new(
                            "Too big: expected int to be <=9007199254740991",
                            true,
                        )),
                        Some(i) if i < -MAX_SAFE_INTEGER => issues.push(Issue::new(
                            "Too small: expected int to be >=-9007199254740991",
                            true,
                        )),
                        Some(_) => {}
                    },
                    NumCheck::Min(min) => {
                        if value < *min as f64 {
                            issues.push(Issue::new(
                                format!("Too small: expected number to be >={min}"),
                                true,
                            ));
                        }
                    }
                    NumCheck::Max(max) => {
                        if value > *max as f64 {
                            issues.push(Issue::new(
                                format!("Too big: expected number to be <={max}"),
                                true,
                            ));
                        }
                    }
                }
            }
            Some(match integer_value(n) {
                Some(i) if i.abs() <= MAX_SAFE_INTEGER => Value::from(i as i64),
                _ => Value::Number(n.clone()),
            })
        }
        Schema::Array { item, min, max } => {
            let Some(Value::Array(items)) = input else {
                issues.push(invalid_type("array", input));
                return None;
            };
            let start = issues.len();
            let mut out = Vec::with_capacity(items.len());
            for (i, element) in items.iter().enumerate() {
                let mut sub = Vec::new();
                let parsed = run(item, Some(element), &mut sub);
                issues.extend(prefixed(sub, Seg::Index(i)));
                out.push(parsed.unwrap_or(Value::Null));
            }
            if !aborted(issues, start) {
                if let Some(min) = min
                    && items.len() < *min
                {
                    issues.push(Issue::new(
                        format!("Too small: expected array to have >={min} items"),
                        true,
                    ));
                }
                if let Some(max) = max
                    && items.len() > *max
                {
                    issues.push(Issue::new(
                        format!("Too big: expected array to have <={max} items"),
                        true,
                    ));
                }
            }
            Some(Value::Array(out))
        }
        Schema::Object(shape) => object(shape, false, input, issues),
        Schema::StrictObject(shape) => object(shape, true, input, issues),
        Schema::Discriminated { key, options } => {
            let Some(Value::Object(map)) = input else {
                issues.push(invalid_type("object", input));
                return None;
            };
            let chosen = map
                .get(*key)
                .and_then(Value::as_str)
                .and_then(|kind| options.iter().find(|(name, _)| *name == kind));
            match chosen {
                Some((_, schema)) => run(schema, input, issues),
                None => {
                    let expected: Vec<String> = options
                        .iter()
                        .map(|(name, _)| format!("'{name}'"))
                        .collect();
                    let mut issue = Issue::new(
                        format!(
                            "Invalid discriminator value. Expected {}",
                            expected.join(" | ")
                        ),
                        false,
                    );
                    issue.path.push(Seg::Key((*key).to_owned()));
                    issues.push(issue);
                    None
                }
            }
        }
    }
}

fn object(
    shape: &[(&'static str, Schema)],
    strict: bool,
    input: Option<&Value>,
    issues: &mut Vec<Issue>,
) -> Option<Value> {
    let Some(Value::Object(map)) = input else {
        issues.push(invalid_type("object", input));
        return None;
    };
    let mut out = Map::new();
    for (key, schema) in shape {
        let mut sub = Vec::new();
        let parsed = run(schema, map.get(*key), &mut sub);
        issues.extend(prefixed(sub, Seg::Key((*key).to_owned())));
        if let Some(value) = parsed {
            out.insert((*key).to_owned(), value);
        }
    }
    if strict {
        let unknown: Vec<String> = map
            .keys()
            .filter(|k| !shape.iter().any(|(name, _)| name == k))
            .map(|k| format!("\"{k}\""))
            .collect();
        if !unknown.is_empty() {
            let plural = if unknown.len() > 1 { "s" } else { "" };
            issues.push(Issue::new(
                format!("Unrecognized key{plural}: {}", unknown.join(", ")),
                false,
            ));
        }
    }
    Some(Value::Object(out))
}

/// The MCP SDK's `toolInputElementCount`: array elements plus object members,
/// anywhere in the arguments.
pub fn element_count(value: &Value) -> usize {
    let mut count = 0;
    let mut stack = vec![value];
    while let Some(node) = stack.pop() {
        match node {
            Value::Array(items) => {
                count += items.len();
                stack.extend(items.iter().filter(|v| v.is_object() || v.is_array()));
            }
            Value::Object(map) => {
                count += map.len();
                stack.extend(map.values().filter(|v| v.is_object() || v.is_array()));
            }
            _ => {}
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task_schema() -> Schema {
        Schema::Object(vec![(
            "tasks",
            Schema::Object(vec![
                (
                    "title",
                    Schema::String(vec![StrCheck::Trim, StrCheck::Min(1)]),
                ),
                (
                    "nature",
                    Schema::Enum(&["red", "green", "unknown"]).optional(),
                ),
                ("date", Schema::String(vec![StrCheck::IsoDate]).optional()),
            ])
            .array(Some(1), Some(100)),
        )])
    }

    fn message(schema: &Schema, input: Value) -> String {
        render_issues(&parse(schema, Some(&input)).unwrap_err())
    }

    #[test]
    fn messages_match_the_forks_captures() {
        let s = task_schema();
        assert_eq!(
            message(&s, json!({"tasks": []})),
            "Too small: expected array to have >=1 items at tasks"
        );
        assert_eq!(
            message(&s, json!({"tasks": [{"title": "  "}]})),
            "Too small: expected string to have >=1 characters at tasks[0].title"
        );
        assert_eq!(
            message(&s, json!({"tasks": [{"title": "x", "date": "2026-02-30"}]})),
            "Invalid ISO date at tasks[0].date"
        );
        assert_eq!(
            message(&s, json!({"tasks": [{"title": "x", "nature": "blue"}]})),
            "Invalid option: expected one of \"red\"|\"green\"|\"unknown\" at tasks[0].nature"
        );
        assert_eq!(
            message(&s, json!({})),
            "Invalid input: expected array, received undefined at tasks"
        );
        let n = Schema::Object(vec![(
            "limit",
            Schema::Number(vec![NumCheck::Int, NumCheck::Min(1), NumCheck::Max(50)])
                .default(json!(20)),
        )]);
        assert_eq!(
            message(&n, json!({"limit": 51})),
            "Too big: expected number to be <=50 at limit"
        );
        assert_eq!(
            message(&n, json!({"limit": 1.5})),
            "Invalid input: expected int, received number at limit"
        );
        assert_eq!(
            parse(&n, Some(&json!({}))).unwrap(),
            Some(json!({"limit": 20}))
        );
    }

    #[test]
    fn element_issues_abort_the_length_checks() {
        let s = task_schema();
        let many: Vec<Value> = (0..101).map(|_| json!({"title": 5})).collect();
        let issues = parse(&s, Some(&json!({ "tasks": many }))).unwrap_err();
        assert_eq!(issues.len(), 101);
        assert!(issues.iter().all(|i| i.message.contains("expected string")));
        let many: Vec<Value> = (0..101).map(|_| json!({"title": " "})).collect();
        let issues = parse(&s, Some(&json!({ "tasks": many }))).unwrap_err();
        assert_eq!(issues.len(), 102, "continuable element issues keep max");
        assert_eq!(
            issues.last().unwrap().render(),
            "Too big: expected array to have <=100 items at tasks"
        );
    }

    #[test]
    fn strips_unknown_keys_and_trims() {
        let s = task_schema();
        let out = parse(
            &s,
            Some(&json!({"tasks": [{"title": "  x ", "time": "9:30", "extra": 1}], "spaceless": true})),
        )
        .unwrap();
        assert_eq!(out, Some(json!({"tasks": [{"title": "x"}]})));
    }

    #[test]
    fn dates_and_emails() {
        for ok in ["2024-02-29", "2000-02-29", "0000-02-29", "2026-12-31"] {
            assert!(is_iso_date(ok), "{ok}");
        }
        for bad in [
            "1900-02-29",
            "2026-02-29",
            "2026-13-01",
            "2026-1-01",
            "２０２６-01-01",
        ] {
            assert!(!is_iso_date(bad), "{bad}");
        }
        for ok in ["a@b.cd", "first.last+tag@sub.example.test", "x_y@a-b.co"] {
            assert!(is_email(ok), "{ok}");
        }
        for bad in [
            ".a@b.cd",
            "a..b@c.de",
            "a.@b.cd",
            "a@b",
            "a@b.c",
            "a@-b.cd",
            "a@b..cd",
            "a@@b.cd",
            "not-an-email",
        ] {
            assert!(!is_email(bad), "{bad}");
        }
    }

    #[test]
    fn counts_elements_like_the_sdk() {
        assert_eq!(element_count(&json!({"a": [1, 2, {"b": 3}]})), 5);
    }
}
