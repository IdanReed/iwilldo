//! Normalisation: what legitimately differs between the two servers is
//! replaced, so what's left must be equal (the S4 harness's rules, plus
//! IWillDo's deviations, `docs/deviations.md`).
//!
//! On both sides:
//! - ids become `<name>` (a capture's or a world variable's) or `<id:N>`
//!   in order of first appearance;
//! - dates become `<today±N>` (a weekday after one `<weekday>`), datetimes
//!   `<datetime>`, epoch milliseconds `<ms:today±N>` at midnight or
//!   `<epoch-ms>`;
//! - the world's emails become `<email.owner>`/`<email.partner>`;
//! - REST: a schedule answer's `assignee` (deviation `rest-2`) and a
//!   template's `lastGeneratedAt` (`rest-3`).
//!
//! On the fork's side only, its answers become what IWillDo answers for
//! the same thing ([`fork_to_iwilldo`]): no times or durations (`plan-2`),
//! no notes in the delete text, roles `owner`/`member` (`roles-1`), no
//! empty `content` (`rest-4`), the `schedule_tasks` error without `time`.

use std::collections::BTreeMap;

use iwilldo_domain::{DAY_MS, LocalDate};
use serde_json::{Map, Value};

use crate::script::Outcome;

pub struct Normaliser {
    names: BTreeMap<String, String>,
    emails: Vec<(String, String)>,
    today: LocalDate,
    counter: usize,
}

const EPOCH_MS_MIN: i64 = 946_684_800_000; // 2000-01-01
const EPOCH_MS_MAX: i64 = 7_258_118_400_000; // 2200-01-01

fn is_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

/// A lowercase hyphenated UUID at `at`.
fn uuid_at(b: &[u8], at: usize) -> bool {
    if at + 36 > b.len() {
        return false;
    }
    b[at..at + 36].iter().enumerate().all(|(i, &c)| {
        if [8, 13, 18, 23].contains(&i) {
            c == b'-'
        } else {
            is_hex(c)
        }
    })
}

fn digits(b: &[u8], at: usize, n: usize) -> Option<u32> {
    let part = b.get(at..at + n)?;
    part.iter()
        .all(u8::is_ascii_digit)
        .then(|| part.iter().fold(0, |acc, d| acc * 10 + u32::from(d - b'0')))
}

/// `YYYY-MM-DD` at `at`, as a date.
fn date_at(b: &[u8], at: usize) -> Option<LocalDate> {
    if b.get(at + 4) != Some(&b'-') || b.get(at + 7) != Some(&b'-') {
        return None;
    }
    LocalDate::from_ymd(
        digits(b, at, 4)? as i32,
        digits(b, at + 5, 2)?,
        digits(b, at + 8, 2)?,
    )
}

/// The length of a datetime's time part after a date: `THH:MM[:SS[.f+]][Z|±HH:MM]`.
fn iso_time_len(b: &[u8], at: usize) -> Option<usize> {
    if b.get(at) != Some(&b'T') || digits(b, at + 1, 2).is_none() || b.get(at + 3) != Some(&b':') {
        return None;
    }
    digits(b, at + 4, 2)?;
    let mut i = at + 6;
    if b.get(i) == Some(&b':') && digits(b, i + 1, 2).is_some() {
        i += 3;
        if b.get(i) == Some(&b'.') {
            i += 1;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
    }
    match b.get(i) {
        Some(b'Z') => i += 1,
        Some(b'+' | b'-') if digits(b, i + 1, 2).is_some() && b.get(i + 3) == Some(&b':') => i += 6,
        _ => {}
    }
    Some(i - at)
}

/// ` HH:MM UTC` after a date (the comment timestamps' format).
fn utc_minute_len(b: &[u8], at: usize) -> Option<usize> {
    (b.get(at) == Some(&b' ')
        && digits(b, at + 1, 2).is_some()
        && b.get(at + 3) == Some(&b':')
        && digits(b, at + 4, 2).is_some()
        && b.get(at + 6..at + 10) == Some(b" UTC"))
    .then_some(10)
}

fn word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl Normaliser {
    /// `names` maps raw ids to their names (`<space>`, `<t3>`, …).
    pub fn new(
        names: BTreeMap<String, String>,
        emails: Vec<(String, String)>,
        today: LocalDate,
    ) -> Normaliser {
        Normaliser {
            names,
            emails,
            today,
            counter: 0,
        }
    }

    fn id(&mut self, raw: &str) -> String {
        if let Some(name) = self.names.get(raw) {
            return name.clone();
        }
        self.counter += 1;
        let name = format!("<id:{}>", self.counter);
        self.names.insert(raw.to_owned(), name.clone());
        name
    }

    fn relative(&self, day: LocalDate) -> String {
        match self.today.days_until(day) {
            0 => "<today>".to_owned(),
            n => format!("<today{n:+}>"),
        }
    }

    pub fn text(&mut self, value: &str) -> String {
        let mut value = value.to_owned();
        for (email, name) in &self.emails {
            value = value.replace(email.as_str(), name);
        }
        let b = value.as_bytes();
        let mut out = String::with_capacity(value.len());
        let mut i = 0;
        while i < b.len() {
            let boundary = i == 0 || !word_char(b[i - 1]);
            if boundary && uuid_at(b, i) && !b.get(i + 36).is_some_and(|&c| word_char(c)) {
                out.push_str(&self.id(&value[i..i + 36]));
                i += 36;
                continue;
            }
            if boundary && let Some(day) = date_at(b, i) {
                let after = i + 10;
                if let Some(len) = iso_time_len(b, after).or_else(|| utc_minute_len(b, after)) {
                    out.push_str("<datetime>");
                    i = after + len;
                    continue;
                }
                if !b.get(after).is_some_and(|&c| word_char(c)) {
                    out.push_str(&self.relative(day));
                    i = after;
                    let weekday = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                        .iter()
                        .any(|w| value[i..].starts_with(&format!(" {w}")))
                        && !b.get(i + 4).is_some_and(|&c| word_char(c));
                    if weekday {
                        out.push_str(" <weekday>");
                        i += 4;
                    }
                    continue;
                }
            }
            let c = value[i..].chars().next().expect("in bounds");
            out.push(c);
            i += c.len_utf8();
        }
        out
    }

    pub fn json(&mut self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.text(s)),
            Value::Number(n) => match n.as_i64() {
                Some(ms) if (EPOCH_MS_MIN..=EPOCH_MS_MAX).contains(&ms) => {
                    if ms.rem_euclid(DAY_MS) == 0 {
                        let day = LocalDate::from_utc_ms(ms).expect("in range");
                        let rel = self.relative(day);
                        Value::String(format!("<ms:{}>", &rel[1..rel.len() - 1]))
                    } else {
                        Value::String("<epoch-ms>".to_owned())
                    }
                }
                _ => value.clone(),
            },
            Value::Array(items) => Value::Array(items.iter().map(|v| self.json(v)).collect()),
            Value::Object(map) => {
                Value::Object(map.iter().map(|(k, v)| (k.clone(), self.json(v))).collect())
            }
            other => other.clone(),
        }
    }

    pub fn outcome(&mut self, outcome: &Outcome) -> Outcome {
        match outcome {
            Outcome::Tool { is_error, text } => Outcome::Tool {
                is_error: *is_error,
                text: self.text(text),
            },
            Outcome::Http {
                status,
                headers,
                body,
            } => Outcome::Http {
                status: *status,
                headers: headers.clone(),
                body: self.json(body),
            },
        }
    }
}

/// Removes `HH:mm` after a date (a scheduled time) and ` · <n>m` parts (a
/// duration) from task lines.
fn strip_times(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let parts: Vec<&str> = line.split(" · ").collect();
        let kept: Vec<String> = parts
            .iter()
            .enumerate()
            .filter(|(i, part)| {
                *i == 0
                    || !(part.len() >= 2
                        && part.ends_with('m')
                        && part[..part.len() - 1].bytes().all(|c| c.is_ascii_digit()))
            })
            .map(|(_, part)| {
                let b = part.as_bytes();
                if part.len() == 16 && date_at(b, 0).is_some() && b[10] == b' ' && b[13] == b':' {
                    part[..10].to_owned()
                } else {
                    (*part).to_owned()
                }
            })
            .collect();
        lines.push(kept.join(" · "));
    }
    lines.join("\n")
}

fn fork_json(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(fork_json),
        Value::Object(map) => {
            let kind = map.get("type").and_then(Value::as_str).map(str::to_owned);
            match kind.as_deref() {
                Some("task") => {
                    for key in ["scheduledTime", "durationMinutes", "coverAttachmentId"] {
                        map.remove(key);
                    }
                }
                Some("template") => {
                    for key in ["time", "durationMinutes"] {
                        map.remove(key);
                    }
                }
                _ => {}
            }
            if map.get("content") == Some(&Value::String(String::new())) {
                map.remove("content");
            }
            if let Some(Value::String(role)) = map.get_mut("role")
                && matches!(role.as_str(), "admin" | "editor" | "viewer")
            {
                *role = "member".to_owned();
            }
            map.values_mut().for_each(fork_json);
        }
        _ => {}
    }
}

/// The fork's answer, rewritten to what IWillDo answers for the same thing
/// under the deviations.
pub fn fork_to_iwilldo(outcome: &Outcome) -> Outcome {
    match outcome {
        Outcome::Tool { is_error, text } => {
            let text = strip_times(text)
                .replace(
                    "; their tasks and notes are in the trash.",
                    "; their tasks are in the trash.",
                )
                .replace(": pass date, time or stash", ": pass date or stash");
            Outcome::Tool {
                is_error: *is_error,
                text,
            }
        }
        Outcome::Http {
            status,
            headers,
            body,
        } => {
            let mut body = body.clone();
            fork_json(&mut body);
            Outcome::Http {
                status: *status,
                headers: headers.clone(),
                body,
            }
        }
    }
}

/// Fields that differ by design on both sides (after id normalisation).
pub fn both_sides(path: &str, outcome: &mut Outcome) {
    let Outcome::Http { body, .. } = outcome else {
        return;
    };
    fn walk(value: &mut Value) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(walk),
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("template")
                    && map.contains_key("lastGeneratedAt")
                {
                    map.insert(
                        "lastGeneratedAt".into(),
                        Value::String("<checkpoint>".into()),
                    );
                }
                map.values_mut().for_each(walk);
            }
            _ => {}
        }
    }
    walk(body);
    if path.ends_with("/schedule")
        && let Some(Value::Object(task)) = body.get_mut("task")
        && task.contains_key("assignee")
    {
        task.insert("assignee".into(), Value::String("<assignee>".into()));
    }
}

/// A JSON object from pairs, for tests.
pub fn object(pairs: &[(&str, Value)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect::<Map<_, _>>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn today() -> LocalDate {
        LocalDate::from_ymd(2026, 12, 20).unwrap()
    }

    #[test]
    fn normalises_like_the_s4_harness() {
        let a = "01a29489-99ee-79e2-b9d4-b18b205aeef4";
        let b = "06cc68ce-b48d-5415-a3d3-e14fa34e91ec";
        let mut n = Normaliser::new(
            BTreeMap::from([(a.to_owned(), "<milk>".to_owned())]),
            vec![("o-1@example.test".into(), "<email.owner>".into())],
            today(),
        );
        assert_eq!(
            n.text(&format!(
                "- [ ] Buy milk ({a}) · 2026-12-21 · in {b} · for o-1@example.test\n## 2026-12-19 Sat · free\n2026-12-20 17:32 UTC 2026-12-20T17:50:29.372Z"
            )),
            "- [ ] Buy milk (<milk>) · <today+1> · in <id:1> · for <email.owner>\n## <today-1> <weekday> · free\n<datetime> <datetime>"
        );
        assert_eq!(
            n.json(&json!({"createdAt": 1797724800000_i64, "x": 1797788562326_i64, "n": 5})),
            json!({"createdAt": "<ms:today>", "x": "<epoch-ms>", "n": 5})
        );
        // Not an id or a date inside a longer word.
        assert_eq!(
            n.text("x2026-12-20 a1a29489-99ee-79e2-b9d4-b18b205aeef4z"),
            "x2026-12-20 a1a29489-99ee-79e2-b9d4-b18b205aeef4z"
        );
    }

    #[test]
    fn rewrites_the_forks_times_and_texts() {
        let fork = Outcome::Tool {
            is_error: false,
            text: "Created 2 tasks:\n- [ ] A (x) · 2026-12-21 09:30 · red · 30m · in Inbox\n- [ ] B (y) · 15m".into(),
        };
        assert_eq!(
            fork_to_iwilldo(&fork),
            Outcome::Tool {
                is_error: false,
                text: "Created 2 tasks:\n- [ ] A (x) · 2026-12-21 · red · in Inbox\n- [ ] B (y)"
                    .into()
            }
        );
        let rest = Outcome::Http {
            status: 200,
            headers: BTreeMap::new(),
            body: json!({"items": [{"type": "task", "content": "", "scheduledTime": null, "durationMinutes": null, "coverAttachmentId": null, "id": "t"}],
                         "spaces": [{"role": "editor"}]}),
        };
        assert_eq!(
            fork_to_iwilldo(&rest),
            Outcome::Http {
                status: 200,
                headers: BTreeMap::new(),
                body: json!({"items": [{"type": "task", "id": "t"}], "spaces": [{"role": "member"}]})
            }
        );
    }
}
