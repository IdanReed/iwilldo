//! Bounds on untrusted changes (ADR 0002 §Sync, "Validation"). The server
//! rejects a whole request containing one invalid change (400, nothing
//! applied); devices drop remote changes failing `validate_shape`.

use std::fmt;

use iwilldo_domain::Id;

use crate::Change;

/// Titles, names, checklist text, icons: bytes.
pub const MAX_TITLE_LEN: usize = 1024;
/// Descriptions and RRULEs: bytes.
pub const MAX_TEXT_LEN: usize = 16 * 1024;
/// How far ahead of the validator's clock a stamp may be.
pub const MAX_CLOCK_DRIFT_MS: i64 = 86_400_000;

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

impl Change {
    /// Every check, including the stamp's drift against `now_ms`.
    /// - text lengths ([`MAX_TITLE_LEN`], [`MAX_TEXT_LEN`]); titles one line;
    /// - colours: a preset key or `#rrggbb`;
    /// - RRULEs: `iwilldo_domain::recurrence::validate_rule`;
    /// - order keys: `order_key` validity (fork keys accepted);
    /// - HLC: a node (or an `Hlc::is_generated` stamp), counter below
    ///   `u32::MAX`, at most [`MAX_CLOCK_DRIFT_MS`] ahead of `now_ms`;
    /// - timestamps (`created_at`, `toggled_at`, …) within 1900–2199.
    pub fn validate(&self, now_ms: i64) -> Result<(), InvalidChange> {
        let _ = now_ms;
        todo!("A-sync")
    }

    /// [`Change::validate`] without the drift check (a device's own clock
    /// may be the skewed one; the server already checked drift).
    pub fn validate_shape(&self) -> Result<(), InvalidChange> {
        todo!("A-sync")
    }
}
