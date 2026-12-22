//! Bounds on untrusted changes (ADR 0002 §Sync, "Validation"). The server
//! rejects a whole request containing one invalid change (400, nothing
//! applied); devices drop remote changes failing `validate_shape`.

use std::fmt;

use iwilldo_domain::{
    ChecklistField, Field, FolderField, Id, LocalDate, ProjectField, SectionField, TaskField,
    TemplateField, order_key, recurrence,
};

use crate::{Change, Hlc};

/// Titles, names, checklist text, icons (bytes); descriptions and RRULEs
/// (bytes). The domain owns them, so operations write within the bounds.
pub use iwilldo_domain::text::{MAX_TEXT_LEN, MAX_TITLE_LEN};
/// How far ahead of the validator's clock a stamp may be.
pub const MAX_CLOCK_DRIFT_MS: i64 = 86_400_000;

/// The project colour presets (`docs/fork/data-model.md`, the fork's
/// `projectColors`).
pub const COLOR_PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidChange {
    pub id: Id,
    pub field: String,
    pub reason: String,
}

impl fmt::Display for InvalidChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid change to {} {}: {}",
            self.field, self.id, self.reason
        )
    }
}

impl std::error::Error for InvalidChange {}

/// Unix milliseconds of 1900-01-01T00:00Z, the earliest accepted timestamp.
pub fn min_timestamp_ms() -> i64 {
    LocalDate::MIN.utc_midnight_ms()
}

/// Unix milliseconds of the last instant of 2199-12-31 (UTC).
pub fn max_timestamp_ms() -> i64 {
    LocalDate::MAX.utc_midnight_ms() + iwilldo_domain::DAY_MS - 1
}

/// A preset key or `#rrggbb` (either case, as the fork's `/^#[0-9a-fA-F]{6}$/`).
pub fn is_valid_color(color: &str) -> bool {
    COLOR_PRESETS.contains(&color)
        || (color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

type Check = Result<(), String>;

fn title(value: &str) -> Check {
    if value.len() > MAX_TITLE_LEN {
        return Err(format!("longer than {MAX_TITLE_LEN} bytes"));
    }
    if value.contains(['\n', '\r']) {
        return Err("must be one line".into());
    }
    Ok(())
}

fn text(value: &str) -> Check {
    if value.len() > MAX_TEXT_LEN {
        return Err(format!("longer than {MAX_TEXT_LEN} bytes"));
    }
    Ok(())
}

fn key(value: &str) -> Check {
    if order_key::is_valid_key(value) {
        Ok(())
    } else {
        Err(format!("invalid order key {value:?}"))
    }
}

fn date(value: LocalDate) -> Check {
    if (LocalDate::MIN..=LocalDate::MAX).contains(&value) {
        Ok(())
    } else {
        Err(format!("date {value} outside 1900-01-01..=2199-12-31"))
    }
}

fn timestamp(value: i64) -> Check {
    if (min_timestamp_ms()..=max_timestamp_ms()).contains(&value) {
        Ok(())
    } else {
        Err(format!("timestamp {value} outside 1900..=2199"))
    }
}

fn color(value: &Option<String>) -> Check {
    match value {
        Some(c) if !is_valid_color(c) => {
            Err(format!("colour {c:?} is neither a preset nor #rrggbb"))
        }
        _ => Ok(()),
    }
}

fn rule(value: &str) -> Check {
    text(value)?;
    recurrence::validate_rule(value).map_err(|e| e.message)
}

fn stamp(hlc: Hlc) -> Check {
    if hlc.counter == u32::MAX {
        return Err("hlc counter exhausted".into());
    }
    if hlc.is_generated() {
        return Ok(());
    }
    if hlc.node == 0 {
        return Err("hlc needs a node id (or a generated stamp)".into());
    }
    if hlc.wall_ms <= 0 {
        return Err("hlc wall clock must be positive".into());
    }
    Ok(())
}

fn field(field: &Field) -> Check {
    match field {
        Field::Folder(f) => match f {
            FolderField::Title(v) => title(v),
            FolderField::Key(k) => key(k),
            FolderField::CreatedAt(t) => timestamp(*t),
            FolderField::Parent(_) | FolderField::Deleted(_) => Ok(()),
        },
        Field::Project(f) => match f {
            ProjectField::Title(v) | ProjectField::Icon(v) => title(v),
            ProjectField::Color(c) => color(c),
            ProjectField::Key(k) => key(k),
            ProjectField::CreatedAt(t) => timestamp(*t),
            ProjectField::Inbox(_)
            | ProjectField::Parent(_)
            | ProjectField::DefaultAssignee(_)
            | ProjectField::CreatedBy(_)
            | ProjectField::Deleted(_) => Ok(()),
        },
        Field::Section(f) => match f {
            SectionField::Title(v) => title(v),
            SectionField::Key(k) => key(k),
            SectionField::CreatedAt(t) => timestamp(*t),
            SectionField::Project(_) | SectionField::CreatedBy(_) | SectionField::Deleted(_) => {
                Ok(())
            }
        },
        Field::Task(f) => match f {
            TaskField::Title(v) => title(v),
            TaskField::Description(v) => text(v),
            TaskField::Home(h) => key(&h.key),
            TaskField::Day(Some(d)) => {
                date(d.date)?;
                key(&d.key)
            }
            TaskField::Stash(Some(k)) => key(k),
            TaskField::ToggledAt(t) | TaskField::CreatedAt(t) | TaskField::TrashedAt(Some(t)) => {
                timestamp(*t)
            }
            TaskField::Template(Some(link)) => date(link.date),
            TaskField::State(_)
            | TaskField::Nature(_)
            | TaskField::Day(None)
            | TaskField::Stash(None)
            | TaskField::Assignee(_)
            | TaskField::Template(None)
            | TaskField::CreatedBy(_)
            | TaskField::TrashedAt(None)
            | TaskField::Deleted(_) => Ok(()),
        },
        Field::Checklist(f) => match f {
            ChecklistField::Text(v) => title(v),
            ChecklistField::Key(k) => key(k),
            ChecklistField::CreatedAt(t) | ChecklistField::CheckedAt(Some(t)) => timestamp(*t),
            ChecklistField::Parent(_)
            | ChecklistField::Done(_)
            | ChecklistField::CheckedAt(None)
            | ChecklistField::CreatedBy(_)
            | ChecklistField::Deleted(_) => Ok(()),
        },
        Field::Template(f) => match f {
            TemplateField::Title(v) => title(v),
            TemplateField::Description(v) => text(v),
            TemplateField::Rule(r) => rule(r),
            TemplateField::Start(d) | TemplateField::Checkpoint(d) => date(*d),
            TemplateField::Home(h) => key(&h.key),
            TemplateField::CreatedAt(t) => timestamp(*t),
            TemplateField::Nature(_)
            | TemplateField::Assignee(_)
            | TemplateField::CreatedBy(_)
            | TemplateField::Deleted(_) => Ok(()),
        },
    }
}

impl Change {
    fn invalid(&self, reason: String) -> InvalidChange {
        InvalidChange {
            id: self.id,
            field: self.field.key().as_string(),
            reason,
        }
    }

    /// Every check, including the stamp's drift against `now_ms`.
    /// - text lengths ([`MAX_TITLE_LEN`], [`MAX_TEXT_LEN`]); titles one line;
    /// - colours: a preset key or `#rrggbb`;
    /// - RRULEs: `iwilldo_domain::recurrence::validate_rule`;
    /// - order keys: `order_key` validity (fork keys accepted);
    /// - HLC: a node (or an `Hlc::is_generated` stamp), counter below
    ///   `u32::MAX`, at most [`MAX_CLOCK_DRIFT_MS`] ahead of `now_ms`;
    /// - timestamps (`created_at`, `toggled_at`, …) within 1900–2199.
    pub fn validate(&self, now_ms: i64) -> Result<(), InvalidChange> {
        if self.hlc.wall_ms > now_ms.saturating_add(MAX_CLOCK_DRIFT_MS) {
            return Err(self.invalid(format!(
                "hlc {} ms is more than a day ahead of the server clock ({now_ms} ms)",
                self.hlc.wall_ms
            )));
        }
        self.validate_shape()
    }

    /// Whether the stamp is more than [`MAX_CLOCK_DRIFT_MS`] ahead of
    /// `now_ms` (what [`Change::validate`] refuses first): the writer's clock
    /// runs fast. Generated stamps never are.
    pub fn drifted(&self, now_ms: i64) -> bool {
        !self.hlc.is_generated() && self.hlc.wall_ms > now_ms.saturating_add(MAX_CLOCK_DRIFT_MS)
    }

    /// [`Change::validate`] without the drift check (a device's own clock
    /// may be the skewed one; the server already checked drift).
    pub fn validate_shape(&self) -> Result<(), InvalidChange> {
        if self.id == Id::NIL {
            return Err(self.invalid("the nil id is never an entity".into()));
        }
        stamp(self.hlc).map_err(|r| self.invalid(r))?;
        field(&self.field).map_err(|r| self.invalid(r))
    }
}
