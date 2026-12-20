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
//! - assignee = the template's if set, else the project's default, else unset;
//! - home = the template's section, key = [`instance_home_key`] (right after
//!   the template; later occurrences closer to it, as in the fork);
//! - day = the date, key = [`instance_day_key`] (top of the day);
//! - `created_at = toggled_at = date.utc_midnight_ms()`, created_by = the
//!   template's creator, template link = `(template, date)`.

use crate::date::LocalDate;
use crate::error::DomainResult;
use crate::fields::Write;
use crate::ids::Id;
use crate::model::Template;
use crate::order_key::OrderKey;
use crate::space::SpaceData;

/// The fork's `MAX_GENERATION_WINDOW_MS` (look-back cap for catch-up).
pub const GENERATION_WINDOW_DAYS: i32 = 14;

/// The fork's `defaultRule`.
pub const DEFAULT_RULE: &str = "FREQ=DAILY;INTERVAL=1";

/// Parses `rule` (with or without an `RRULE:` prefix; any DTSTART in it is
/// ignored) and requires FREQ to be DAILY, WEEKLY, MONTHLY or YEARLY
/// (times are cut, PLAN §0). `Invalid("Invalid RFC 5545 recurrence rule")`
/// otherwise. `UNTIL` is an inclusive local date (deviation `rec-3`).
pub fn validate_rule(rule: &str) -> DomainResult<()> {
    let _ = rule;
    todo!("A-domain")
}

/// The template's occurrence dates in `from..=to`, from its `start` on.
pub fn occurrences(
    template: &Template,
    from: LocalDate,
    to: LocalDate,
) -> DomainResult<Vec<LocalDate>> {
    let _ = (template, from, to);
    todo!("A-domain")
}

/// A human-readable rule ("every day", "every week on Monday, Wednesday").
pub fn rule_text(rule: &str) -> String {
    let _ = rule;
    todo!("A-domain")
}

/// The section key of the instance for `date`: strictly after
/// `template_key`, and before any key that doesn't extend `template_key`;
/// later dates sort closer to the template.
pub fn instance_home_key(template_key: &str, date: LocalDate) -> OrderKey {
    let _ = (template_key, date);
    todo!("A-domain")
}

/// The day-list key of a generated instance: before every key the plain
/// key functions generate for that day ("top of the day"), ordered among
/// generated instances by their template's key.
pub fn instance_day_key(template_key: &str) -> OrderKey {
    let _ = template_key;
    todo!("A-domain")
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
    let _ = (space, from, to);
    todo!("A-domain")
}

/// Every due instance of every template.
pub fn generate_due(space: &SpaceData, today: LocalDate) -> GenerationRun {
    let _ = (space, today);
    todo!("A-domain")
}
