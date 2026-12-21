//! Op scripts: what both servers are asked, step by step. A script is
//! generated from a seed ([`crate::generate`]); a minimised failing one is
//! stored in `fixtures/wbd-diff/` with the fork's normalised answers.
//!
//! Strings in a step may hold placeholders: `${space}`, `${space2}`,
//! `${today}`, `${today+3}`, `${today-2}`, `${email.owner}`,
//! `${email.partner}`, and every name an earlier step captured. A capture
//! that failed resolves to a fixed id no entity has, on both servers alike.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FORMAT: &str = "iwilldo-wbd-diff/1";

/// Who calls: an agent token (MCP and REST), or nobody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    #[default]
    Owner,
    Partner,
    Nobody,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    /// A `tools/call`. `capture` maps a name to the title whose ` (<id>)`
    /// follows in the answer.
    Mcp {
        tool: String,
        #[serde(default)]
        who: Who,
        args: Value,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        capture: BTreeMap<String, String>,
    },
    /// A REST call under `/api/v1`. `capture` maps a name to a dotted JSON
    /// path of the answer.
    Rest {
        method: String,
        path: String,
        #[serde(default)]
        who: Who,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<Value>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        capture: BTreeMap<String, String>,
    },
    /// A raw POST to `/api/mcp` (transport probes): the body as sent and
    /// the headers besides authorization.
    Raw {
        #[serde(default)]
        who: Who,
        body: String,
        headers: BTreeMap<String, String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Script {
    pub format: String,
    pub seed: u64,
    pub case: u64,
    /// The owner also owns a second space (`${space2}`), so calls without
    /// `spaceId` are ambiguous.
    #[serde(default)]
    pub second_space: bool,
    pub steps: Vec<Step>,
    /// Where the closing reads (the whole space) start: what the
    /// migration round trip compares.
    #[serde(default)]
    pub sweep_from: usize,
}

/// What one step answered, normalised or not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// A tool result: its text and `isError`.
    Tool { is_error: bool, text: String },
    /// Anything else: the HTTP status, the headers clients act on
    /// (`content-type`, `allow`, `www-authenticate`) and the body (JSON
    /// when it parses).
    Http {
        status: u16,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        headers: BTreeMap<String, String>,
        body: Value,
    },
}

/// A stored case: the script and the fork's normalised answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub format: String,
    /// Why it is here (the first differing step when it was recorded, or
    /// "regression corpus").
    pub note: String,
    pub script: Script,
    pub expected: Vec<Outcome>,
}

/// The world a case runs in: ids and emails the placeholders refer to.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct World {
    pub vars: BTreeMap<String, String>,
    /// Bearer tokens by caller.
    pub tokens: BTreeMap<Who, String>,
}

impl Ord for Who {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (*self as u8).cmp(&(*other as u8))
    }
}

impl PartialOrd for Who {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A date expression `today`, `today+N`, `today-N` against `today`.
pub fn date_expr(name: &str, today: iwilldo_domain::LocalDate) -> Option<String> {
    let rest = name.strip_prefix("today")?;
    let offset: i32 = match rest {
        "" => 0,
        _ if rest.starts_with('+') => rest[1..].parse().ok()?,
        _ if rest.starts_with('-') => -rest[1..].parse::<i32>().ok()?,
        _ => return None,
    };
    Some(today.add_days(offset).to_string())
}

/// The id an unresolved name stands for (the same on both servers).
pub fn missing_id(name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("00000000-0000-4000-8000-{:012x}", h & 0xffff_ffff_ffff)
}

/// Replaces `${name}` in every string of `value`.
pub fn substitute(value: &Value, lookup: &dyn Fn(&str) -> String) -> Value {
    match value {
        Value::String(s) => Value::String(substitute_str(s, lookup)),
        Value::Array(items) => Value::Array(items.iter().map(|v| substitute(v, lookup)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute(v, lookup)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn substitute_str(s: &str, lookup: &dyn Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        let Some(len) = rest[start + 2..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str(&lookup(&rest[start + 2..start + 2 + len]));
        rest = &rest[start + 3 + len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn substitutes_placeholders() {
        let lookup = |name: &str| format!("<{name}>");
        assert_eq!(
            substitute(&json!({"a": ["x ${b} ${c}"], "n": 1}), &lookup),
            json!({"a": ["x <b> <c>"], "n": 1})
        );
        let today = iwilldo_domain::LocalDate::from_ymd(2026, 12, 20).unwrap();
        assert_eq!(date_expr("today+2", today).unwrap(), "2026-12-22");
        assert_eq!(date_expr("today-20", today).unwrap(), "2026-11-30");
        assert_eq!(date_expr("todays", today), None);
        assert_eq!(missing_id("t1").len(), 36);
    }

    #[test]
    fn steps_round_trip() {
        let step = Step::Mcp {
            tool: "list_projects".into(),
            who: Who::Partner,
            args: json!({}),
            capture: BTreeMap::new(),
        };
        let text = serde_json::to_string(&step).unwrap();
        assert_eq!(
            text,
            r#"{"kind":"mcp","tool":"list_projects","who":"partner","args":{}}"#
        );
        assert_eq!(serde_json::from_str::<Step>(&text).unwrap(), step);
    }
}
