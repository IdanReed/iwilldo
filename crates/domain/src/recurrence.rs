//! Recurring templates (ADR 0002 §Recurrence; `docs/fork/recurrence.md`).
//!
//! Like the fork, an occurrence is generated once its local day has started,
//! never ahead; a run scans from the template's checkpoint day (inclusive),
//! at most [`GENERATION_WINDOW_DAYS`] back from today, up to today; the
//! checkpoint moves to today only when the run generated something.
//! Instance ids are the fork's (`ids::instance_id`), and an id the space
//! already knows in any form (live, trashed or tombstoned) is never
//! generated again (deviation `rec-1`: the fork regenerates deleted ones).
//!
//! Unlike the fork, every value of a generated instance is a pure function
//! of the template, its section's project and the date, so two replicas
//! that generate the same instance write identical values (PLAN §3); the
//! caller stamps them with `iwilldo_sync::Hlc::generated(date)`, which is
//! older than any real edit:
//! - title, nature and checklist (ids `ids::instance_checklist_id`, todo)
//!   from the template; description empty (as the fork);
//! - assignee = the template's if set, else the project's default, else unset
//!   (the project the template shows in: an orphaned template, whose section
//!   or project was deleted concurrently, shows and generates in the inbox,
//!   review M1 #1);
//! - home = the template's section, key = [`instance_home_key`] (right after
//!   the template; later occurrences closer to it, as in the fork);
//! - day = the date, key = [`instance_day_key`] (top of the day);
//! - both keys end in a tag of the template's id, so instances of templates
//!   with equal keys never tie (a tie forces a re-key, review M1 #3);
//! - `created_at = toggled_at = date.utc_midnight_ms()`, created_by = the
//!   template's creator, template link = `(template, date)`.
//!
//! Rules are read as the fork's `rrule@2.8.1` reads them and expanded with
//! the `rrule` crate over the fork's "abstract UTC days" (DTSTART = the
//! template's start date at 00:00 UTC), so an occurrence's date doesn't
//! depend on any time zone. Only "today" does, and the caller passes it.

mod rule;
mod text;

use crate::date::LocalDate;
use crate::error::{DomainError, DomainResult};
use crate::fields::{ChecklistField, Field, TaskField, TemplateField, Write};
use crate::ids::{Id, instance_checklist_id, instance_id};
use crate::model::{
    Assignee, ChecklistItem, ChecklistParent, DayPlacement, Home, TaskState, Template, TemplateLink,
};
use crate::order_key::{MAX_KEY_LEN, OrderKey};
use crate::space::SpaceData;

use rule::Rule;

/// The fork's `MAX_GENERATION_WINDOW_MS` (look-back cap for catch-up).
pub const GENERATION_WINDOW_DAYS: i32 = 14;

/// The fork's `defaultRule`.
pub const DEFAULT_RULE: &str = "FREQ=DAILY;INTERVAL=1";

const INVALID_RULE: &str = "Invalid RFC 5545 recurrence rule";

fn parse(rule: &str) -> DomainResult<Rule> {
    Rule::new(rule).ok_or_else(|| DomainError::invalid(INVALID_RULE))
}

/// Parses `rule` (with or without an `RRULE:` prefix; any DTSTART in it is
/// ignored) and requires FREQ to be DAILY, WEEKLY, MONTHLY or YEARLY
/// (times are cut, PLAN §0). `Invalid("Invalid RFC 5545 recurrence rule")`
/// otherwise. `UNTIL` is an inclusive local date (deviation `rec-3`).
///
/// Also rejected, as times of day: `BYHOUR`, `BYMINUTE`, `BYSECOND`; and the
/// combinations RFC 5545 forbids that the `rrule` crate refuses (e.g.
/// `BYMONTHDAY` with `WEEKLY`, `BYYEARDAY` below `YEARLY`, zero or
/// out-of-range `BY…` values), which rrule.js expanded loosely.
pub fn validate_rule(rule: &str) -> DomainResult<()> {
    parse(rule).map(|_| ())
}

/// The template's occurrence dates in `from..=to`, from its `start` on.
pub fn occurrences(
    template: &Template,
    from: LocalDate,
    to: LocalDate,
) -> DomainResult<Vec<LocalDate>> {
    Ok(parse(&template.rule)?.dates(template.start, from, to))
}

/// A human-readable rule ("every day", "every week on Monday, Wednesday"):
/// rrule.js's `toText`, as the fork showed it. A rule that doesn't parse is
/// returned as written.
pub fn rule_text(rule: &str) -> String {
    match rule::parse(rule) {
        Some(parts) => text::to_text(&parts),
        None => rule.trim().to_owned(),
    }
}

/// Base-62 digits without `'0'`, so suffixes never end a key in `'0'`.
const SUFFIX_DIGITS: &[u8; 61] = b"123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const SUFFIX_LEN: usize = 3;
/// Digits of [`template_tag`].
const TAG_LEN: usize = 4;

/// A short, deterministic tag of a template id: [`TAG_LEN`] digits of
/// [`SUFFIX_DIGITS`] from a 64-bit FNV-1a hash of its bytes. Appended to
/// generated keys so instances of templates with equal keys don't tie
/// (61⁴ ≈ 14 million values; a collision only costs a small re-key).
fn template_tag(template: Id) -> [u8; TAG_LEN] {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in template.0.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut tag = [0u8; TAG_LEN];
    for digit in &mut tag {
        *digit = SUFFIX_DIGITS[(hash % 61) as usize];
        hash /= 61;
    }
    tag
}

/// The section key of `template`'s instance for `date`: strictly after
/// `template_key`, and before any key that doesn't extend `template_key`;
/// later dates sort closer to the template.
///
/// It is `template_key`, a fixed-width suffix counting down from the last
/// representable date, then the template's tag (so two templates with equal
/// keys never give their instances equal keys). A template key too long to
/// extend within `MAX_KEY_LEN` is returned as is (the instance ties with its
/// template and sorts next to it by id).
pub fn instance_home_key(template_key: &str, template: Id, date: LocalDate) -> OrderKey {
    if template_key.len() + SUFFIX_LEN + TAG_LEN > MAX_KEY_LEN {
        return template_key.to_owned();
    }
    let mut n = LocalDate::MAX.days_since_epoch() - date.days_since_epoch();
    let mut suffix = [0u8; SUFFIX_LEN];
    for digit in suffix.iter_mut().rev() {
        *digit = SUFFIX_DIGITS[n.rem_euclid(61) as usize];
        n = n.div_euclid(61);
    }
    let mut key = template_key.to_owned();
    key.push_str(std::str::from_utf8(&suffix).expect("ascii"));
    key.push_str(std::str::from_utf8(&template_tag(template)).expect("ascii"));
    key
}

const DAY_PREFIX: &str = "00";
/// Ends the escaped template key; sorts below every escaped digit.
const DAY_TERMINATOR: &str = "00";

/// The day-list key of `template`'s instances: before every key the plain
/// key functions generate for that day ("top of the day"), ordered among
/// generated instances by their template's key, and never equal for two
/// templates (review M1 #3: ties force re-keys, which rewrite other rows'
/// `day` registers).
///
/// It is `"00"`, the template key with each `'0'` written `"01"`, the
/// terminator `"00"`, then the template's tag. The escape keeps the
/// template keys' order strict even for keys that extend each other with
/// `'0'`s (`a` < `a0` < `a00V`, as fork keys do), the terminator sorts below
/// any escaped digit, and the tag (never `'0'`) breaks ties between equal
/// template keys and keeps the key from ending in `'0'`. A template key
/// whose escape doesn't fit within `MAX_KEY_LEN` is cut (only the tag then
/// orders such instances). Plain keys start at `V` and only reach `00` after
/// about ten insertions in front of each other.
pub fn instance_day_key(template_key: &str, template: Id) -> OrderKey {
    let room = MAX_KEY_LEN - DAY_PREFIX.len() - DAY_TERMINATOR.len() - TAG_LEN;
    let mut key = String::with_capacity(MAX_KEY_LEN);
    key.push_str(DAY_PREFIX);
    for c in template_key.chars() {
        let escaped = if c == '0' { "01" } else { "" };
        let width = if c == '0' { 2 } else { c.len_utf8() };
        if key.len() - DAY_PREFIX.len() + width > room {
            break;
        }
        if escaped.is_empty() {
            key.push(c);
        } else {
            key.push_str(escaped);
        }
    }
    key.push_str(DAY_TERMINATOR);
    key.push_str(std::str::from_utf8(&template_tag(template)).expect("ascii"));
    key
}

/// One generated instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Generated {
    pub template: Id,
    pub date: LocalDate,
    pub id: Id,
    /// The instance's and its checklist's registers (stamp with
    /// `Hlc::generated(date)`).
    pub writes: Vec<Write>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GenerationRun {
    pub instances: Vec<Generated>,
    /// `Checkpoint(today)` for each template that generated ≥ 1 instance
    /// (stamp with the replica's own HLC tick).
    pub checkpoints: Vec<Write>,
    /// Templates whose rule didn't parse (skipped; the fork aborted the run).
    pub skipped: Vec<Id>,
}

/// [`crate::query::upcoming`]: occurrences in `from..=to`, from each
/// template's checkpoint day on, whose instance id the space doesn't know,
/// by (date, template key, template id).
pub fn upcoming(space: &SpaceData, from: LocalDate, to: LocalDate) -> Vec<crate::query::Upcoming> {
    let mut found: Vec<(LocalDate, &OrderKey, Id, Id)> = Vec::new();
    for template in space.templates.values() {
        let Ok(rule) = parse(&template.rule) else {
            continue;
        };
        for date in rule.dates(template.start, from.max(template.checkpoint), to) {
            let id = instance_id(space.id, template.id, date);
            if !space.knows(id) {
                found.push((date, &template.home.key, template.id, id));
            }
        }
    }
    found.sort();
    found
        .into_iter()
        .map(|(date, _, template, id)| crate::query::Upcoming { template, date, id })
        .collect()
}

/// Every due instance of every template.
pub fn generate_due(space: &SpaceData, today: LocalDate) -> GenerationRun {
    let mut run = GenerationRun::default();
    for template in space.templates.values() {
        generate_into(space, template, today, &mut run);
    }
    run
}

/// [`generate_due`] for one template (the fork's `generateTasksForTemplate`,
/// run after a template is created, edited or converted from a task). An
/// unknown template generates nothing.
pub fn generate_template(space: &SpaceData, template: Id, today: LocalDate) -> GenerationRun {
    let mut run = GenerationRun::default();
    if let Some(template) = space.templates.get(&template) {
        generate_into(space, template, today, &mut run);
    }
    run
}

fn generate_into(
    space: &SpaceData,
    template: &Template,
    today: LocalDate,
    run: &mut GenerationRun,
) {
    let Ok(rule) = parse(&template.rule) else {
        run.skipped.push(template.id);
        return;
    };
    let from = template
        .checkpoint
        .max(today.add_days(-GENERATION_WINDOW_DAYS));
    let before = run.instances.len();
    for date in rule.dates(template.start, from, today) {
        let id = instance_id(space.id, template.id, date);
        if space.knows(id) {
            continue;
        }
        run.instances.push(Generated {
            template: template.id,
            date,
            id,
            writes: instance_writes(space, template, date, id),
        });
    }
    if run.instances.len() > before {
        run.checkpoints.push(Write {
            id: template.id,
            field: Field::Template(TemplateField::Checkpoint(today)),
        });
    }
}

/// The template's own assignee, else the default of the project it shows in
/// (`SpaceData::home_section`), else unset
/// (the fork copies the template's, then `assignProjectDefaultOwner` fills
/// an absent one when the entry is created).
fn instance_assignee(space: &SpaceData, template: &Template) -> Assignee {
    match template.assignee {
        Assignee::Unset => space
            .project_of_section(space.home_section(&template.home))
            .and_then(|p| p.default_assignee)
            .map_or(Assignee::Unset, Assignee::User),
        set => set,
    }
}

fn instance_writes(space: &SpaceData, template: &Template, date: LocalDate, id: Id) -> Vec<Write> {
    let ms = date.utc_midnight_ms();
    let task = |field| Write {
        id,
        field: Field::Task(field),
    };
    let mut writes = vec![
        task(TaskField::CreatedAt(ms)),
        // The template's own home section, even when it is gone: the
        // instance then shows in the inbox with its template
        // (`SpaceData::home_section`), and a section that is only missing
        // for now (not synced yet) gets its instances back once it arrives.
        task(TaskField::Home(Home {
            section: template.home.section,
            key: instance_home_key(&template.home.key, template.id, date),
        })),
        task(TaskField::Title(template.title.clone())),
        task(TaskField::Description(String::new())),
        task(TaskField::State(TaskState::Todo)),
        task(TaskField::Nature(template.nature)),
        task(TaskField::Day(Some(DayPlacement {
            date,
            key: instance_day_key(&template.home.key, template.id),
        }))),
        task(TaskField::Assignee(instance_assignee(space, template))),
        task(TaskField::ToggledAt(ms)),
        task(TaskField::Template(Some(TemplateLink {
            template: template.id,
            date,
        }))),
        task(TaskField::CreatedBy(template.created_by)),
    ];
    let mut items: Vec<&ChecklistItem> = space
        .checklist
        .values()
        .filter(|item| item.parent == ChecklistParent::Template(template.id))
        .collect();
    items.sort_by(|a, b| (&a.key, a.id).cmp(&(&b.key, b.id)));
    for item in items {
        let copy = instance_checklist_id(space.id, id, item.id);
        let field = |field| Write {
            id: copy,
            field: Field::Checklist(field),
        };
        writes.extend([
            field(ChecklistField::CreatedAt(ms)),
            field(ChecklistField::Parent(ChecklistParent::Task(id))),
            field(ChecklistField::Text(item.text.clone())),
            field(ChecklistField::Done(false)),
            field(ChecklistField::CheckedAt(None)),
            field(ChecklistField::Key(item.key.clone())),
            field(ChecklistField::CreatedBy(item.created_by)),
        ]);
    }
    writes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> LocalDate {
        s.parse().unwrap()
    }

    fn tid(n: u128) -> Id {
        Id(uuid::Uuid::from_u128(n))
    }

    fn tag(n: u128) -> String {
        String::from_utf8(template_tag(tid(n)).to_vec()).unwrap()
    }

    #[test]
    fn home_keys_extend_the_template_key_counting_down() {
        let t = "a0";
        let k1 = instance_home_key(t, tid(1), d("2026-03-01"));
        let k2 = instance_home_key(t, tid(1), d("2026-03-02"));
        assert!(t < k2.as_str() && k2 < k1, "{k1} {k2}");
        assert!(k1.starts_with(t) && !k1.ends_with('0'));
        assert!(k1.as_str() < "a1");
        let first = instance_home_key("V", tid(1), LocalDate::MAX);
        let last = instance_home_key("V", tid(1), LocalDate::MIN);
        assert_eq!(first, format!("V111{}", tag(1)));
        assert!(first < last && last.len() == 4 + TAG_LEN);
        let long = "z".repeat(MAX_KEY_LEN - 2);
        assert_eq!(instance_home_key(&long, tid(1), d("2026-03-01")), long);
        // Equal template keys: the tag tells the instances apart.
        assert_ne!(
            instance_home_key("V", tid(1), d("2026-03-01")),
            instance_home_key("V", tid(2), d("2026-03-01"))
        );
    }

    #[test]
    fn day_keys_sit_on_top_and_follow_template_order() {
        let keys = ["0V", "1", "V", "a", "a0", "a00V", "a01", "a0V", "a1", "Zz"];
        let mut sorted = keys;
        sorted.sort_unstable();
        // Whatever the templates' tags, the order follows their keys.
        let mapped: Vec<String> = sorted
            .iter()
            .enumerate()
            .map(|(i, k)| instance_day_key(k, tid(1000 - i as u128)))
            .collect();
        assert!(mapped.windows(2).all(|w| w[0] < w[1]), "{mapped:?}");
        for k in &mapped {
            // Below what four plain insertions on top of "V" produce.
            assert!(k.as_str() < "0V", "{k}");
            assert!(!k.ends_with('0'));
            assert!(crate::order_key::is_valid_key(k), "{k}");
        }
        assert_eq!(instance_day_key("a0", tid(7)), format!("00a0100{}", tag(7)));
        for long in ["z".repeat(MAX_KEY_LEN), "0".repeat(MAX_KEY_LEN)] {
            let k = instance_day_key(&long, tid(1));
            assert!(
                k.len() <= MAX_KEY_LEN && crate::order_key::is_valid_key(&k),
                "{k}"
            );
        }
        // Equal template keys never tie.
        let tags: std::collections::BTreeSet<String> =
            (0..200).map(|n| instance_day_key("V", tid(n))).collect();
        assert_eq!(tags.len(), 200);
    }
}
