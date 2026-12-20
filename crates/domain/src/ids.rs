//! Identifiers (ADR 0002 §Ids).
//!
//! Every entity, space, user and agent id is a UUID, written as its hyphenated
//! lowercase string on the wire. New rows are uuidv7 from an [`IdSource`]
//! (the core derives them from its HLC; the server from its clock and a
//! random source), so the domain itself has no clock and no randomness.
//! Deterministic ids reproduce the fork's uuidv5 scheme exactly
//! (`docs/fork/data-model.md` §3): namespace = the space id, name =
//! `"<objectType>/<identifier>"`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::date::LocalDate;

/// An entity, space, user or agent id.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub Uuid);

pub type SpaceId = Id;
pub type UserId = Id;
pub type AgentId = Id;

impl Id {
    /// The nil id (never a real entity; useful as a sentinel in tests).
    pub const NIL: Id = Id(Uuid::nil());

    /// A uuidv7 for `unix_ms` with the given 10 random/unique bytes
    /// (`rand_a`/`rand_b`). The core fills them from its node id and HLC
    /// counter, so ids are unique per replica without a random source.
    pub fn v7(unix_ms: u64, unique: [u8; 10]) -> Id {
        Id(uuid::Builder::from_unix_timestamp_millis(unix_ms, &unique).into_uuid())
    }

    /// The fork's `uuidv5("<object_type>/<identifier>", space)`.
    pub fn v5(space: SpaceId, object_type: &str, identifier: &str) -> Id {
        Id(Uuid::new_v5(
            &space.0,
            format!("{object_type}/{identifier}").as_bytes(),
        ))
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.hyphenated())
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.hyphenated())
    }
}

impl FromStr for Id {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Id)
    }
}

/// Where new ids come from.
pub trait IdSource {
    fn next_id(&mut self) -> Id;
}

/// The space's inbox project: `uuidv5("project/inbox", space)`.
pub fn inbox_project_id(space: SpaceId) -> Id {
    Id::v5(space, "project", "inbox")
}

/// The inbox's only section: `uuidv5("projectCategory/inbox", space)` (the
/// fork kept the historical object type after renaming categories).
pub fn inbox_section_id(space: SpaceId) -> Id {
    Id::v5(space, "projectCategory", "inbox")
}

/// A recurring instance: `uuidv5("task/<template>_<epoch>", space)`, where
/// `epoch` is `Date.UTC(y, m-1, d)` of the occurrence's local date in decimal
/// milliseconds (`docs/fork/recurrence.md` §4.1). Imported instances keep
/// their ids, so generation after the migration never duplicates them.
pub fn instance_id(space: SpaceId, template: Id, date: LocalDate) -> Id {
    Id::v5(
        space,
        "task",
        &format!("{template}_{}", date.utc_midnight_ms()),
    )
}

/// The copy of template checklist item `item` on instance `instance`:
/// `uuidv5("checklistItem/<instance>_<item>", space)`. Deterministic, so two
/// replicas generating the same instance write the same checklist (the fork
/// uses random ids and can double it; deviation `rec-2`).
pub fn instance_checklist_id(space: SpaceId, instance: Id, item: Id) -> Id {
    Id::v5(space, "checklistItem", &format!("{instance}_{item}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_ids_follow_the_fork() {
        let space: Id = "0190f5a4-1b2c-7d3e-8f40-123456789abc".parse().unwrap();
        assert_eq!(
            inbox_project_id(space).0,
            Uuid::new_v5(&space.0, b"project/inbox")
        );
        assert_eq!(
            inbox_section_id(space).0,
            Uuid::new_v5(&space.0, b"projectCategory/inbox")
        );
        let template: Id = "0190f5a4-1b2c-7d3e-8f40-0000000000aa".parse().unwrap();
        let date = LocalDate::from_ymd(2026, 3, 4).unwrap();
        assert_eq!(
            instance_id(space, template, date).0,
            Uuid::new_v5(
                &space.0,
                format!("task/{template}_1772582400000").as_bytes()
            )
        );
    }

    #[test]
    fn ids_are_hyphenated_lowercase_strings() {
        let id: Id = "0190F5A4-1B2C-7D3E-8F40-123456789ABC".parse().unwrap();
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            "\"0190f5a4-1b2c-7d3e-8f40-123456789abc\""
        );
        let v7 = Id::v7(1_700_000_000_000, [1; 10]);
        assert_eq!(v7.0.get_version_num(), 7);
    }
}
