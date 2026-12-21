//! IWillDo's pure domain logic (`iwilldo-domain`, PLAN §1 "Domain logic").
//!
//! No Crux, no I/O, no clock, no randomness: every function takes the state
//! it reads ([`SpaceData`]) and the moment it acts in ([`ops::Ctx`]) and
//! returns the register writes it makes. The core, the server (MCP, REST,
//! jobs) and the importer all use it, so the server's MCP answers match what
//! the apps show by construction.
//!
//! Contract: `docs/adr/0002-domain-sync-contract.md`. Behavioural reference:
//! `docs/fork/*.md`; intentional differences: `docs/deviations.md`.

pub mod capture;
pub mod date;
pub mod drop;
pub mod error;
pub mod fields;
pub mod ids;
pub mod model;
pub mod ops;
pub mod order_key;
pub mod query;
pub mod recurrence;
pub mod search;
pub mod space;
pub mod text;

pub use date::{DAY_MS, LocalDate, Weekday};
pub use error::{DomainError, DomainResult, ErrorKind};
pub use fields::{
    ChecklistField, Field, FieldKey, FolderField, Kind, ProjectField, SectionField, TaskField,
    TemplateField, Write,
};
pub use ids::{AgentId, Id, IdSource, SpaceId, UserId};
pub use model::{
    AgentProfile, Assignee, ChecklistItem, ChecklistParent, Creator, DayPlacement, Folder, Home,
    Member, MemberProfile, Nature, Project, Role, Section, SpaceInfo, Task, TaskState, Template,
    TemplateLink,
};
pub use order_key::OrderKey;
pub use space::SpaceData;

/// The trash keeps tasks this long before the server tombstones them.
pub const TRASH_RETENTION_MS: i64 = 30 * DAY_MS;

/// Write tools take at most this many entries (all or nothing).
pub const MAX_BATCH: usize = 100;
