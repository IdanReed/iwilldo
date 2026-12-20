//! Entities, materialised from registers (ADR 0002 §Entities). Field
//! meanings and defaults follow the fork (`docs/fork/data-model.md` §4);
//! the "New row" defaults there are what [`crate::SpaceData::apply`] uses for
//! registers a creation did not write.

use serde::{Deserialize, Serialize};

use crate::date::LocalDate;
use crate::ids::{AgentId, Id, SpaceId, UserId};
use crate::order_key::OrderKey;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    #[default]
    Todo,
    Done,
}

/// `red` = must do, `green` = nice to do (`docs/fork/mcp.md`). Absent in
/// fork data reads as `Unknown`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nature {
    Red,
    Green,
    #[default]
    Unknown,
}

/// The fork's three assignee states (`docs/fork/assignees-and-members.md` §1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignee {
    /// Never set: the project's default assignee fills it when the task gets
    /// a day while it has none (`assign_project_default`).
    #[default]
    Unset,
    /// Explicitly anyone; the default never overwrites it.
    Anyone,
    User(UserId),
}

/// Who created a row: a member, optionally through one of their agents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Creator {
    pub user: Option<UserId>,
    pub agent: Option<AgentId>,
}

/// Where a task or template lives: its section and its position there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Home {
    pub section: Id,
    pub key: OrderKey,
}

/// The day a task is planned for, and its position in that day's list.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DayPlacement {
    pub date: LocalDate,
    pub key: OrderKey,
}

/// The template a recurring instance was generated from, and its occurrence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemplateLink {
    pub template: Id,
    pub date: LocalDate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecklistParent {
    Task(Id),
    Template(Id),
}

impl ChecklistParent {
    pub fn id(self) -> Id {
        match self {
            ChecklistParent::Task(id) | ChecklistParent::Template(id) => id,
        }
    }
}

/// A sidebar group. Folders and projects share one order space per parent;
/// a parent is a folder or a non-inbox project (repaired on read, `tree`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: Id,
    pub title: String,
    pub parent: Option<Id>,
    pub key: OrderKey,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: Id,
    pub title: String,
    /// An emoji, `""` for none.
    pub icon: String,
    /// A preset key (`red, orange, yellow, green, teal, blue, purple, pink`)
    /// or `#rrggbb`; `None` for none.
    pub color: Option<String>,
    pub inbox: bool,
    pub parent: Option<Id>,
    /// The member a task with an unset assignee gets when it is scheduled;
    /// `None` for a shared project.
    pub default_assignee: Option<UserId>,
    pub key: OrderKey,
    pub created_at: i64,
    pub created_by: Creator,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub id: Id,
    pub project: Id,
    pub title: String,
    pub key: OrderKey,
    pub created_at: i64,
    pub created_by: Creator,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    /// One line of inline Markdown.
    pub title: String,
    /// Markdown (PLAN §1 "Rich text").
    pub description: String,
    pub state: TaskState,
    pub nature: Nature,
    pub home: Home,
    pub day: Option<DayPlacement>,
    /// Position in the space's stash; independent of `day`.
    pub stash: Option<OrderKey>,
    pub assignee: Assignee,
    /// The fork's `lastToggledAt`: set at creation and on every state change;
    /// done tasks sort by it, newest first. `done_at` = this when done.
    pub toggled_at: i64,
    pub template: Option<TemplateLink>,
    pub created_at: i64,
    pub created_by: Creator,
    /// In the trash since (Unix ms). Trashed tasks leave every view but the
    /// trash; the server tombstones them 30 days later.
    pub trashed_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub id: Id,
    pub parent: ChecklistParent,
    /// One line of inline Markdown.
    pub text: String,
    pub done: bool,
    pub checked_at: Option<i64>,
    pub key: OrderKey,
    pub created_at: i64,
    pub created_by: Creator,
}

/// A recurring template (`docs/fork/recurrence.md`). It lives in a section
/// next to tasks and shares their order space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub id: Id,
    pub title: String,
    pub description: String,
    /// An RFC 5545 RRULE, daily or coarser (`FREQ=DAILY;INTERVAL=1` by
    /// default; an `RRULE:` prefix is accepted).
    pub rule: String,
    /// DTSTART as a local date.
    pub start: LocalDate,
    pub home: Home,
    pub nature: Nature,
    pub assignee: Assignee,
    /// The fork's `lastGeneratedAt` as a local date: the next scan starts on
    /// this day (inclusive). It moves only when a run generated something.
    pub checkpoint: LocalDate,
    pub created_at: i64,
    pub created_by: Creator,
}

// ───────────────────────── server-owned, synced ─────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Manages members and deletes the space.
    Owner,
    /// Edits everything (PLAN §0: no read-only role).
    Member,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Member {
    pub user: UserId,
    pub role: Role,
}

/// A user as other members see them. `name` falls back to the email's local
/// part. Kept for former members too, so their assignee chips still resolve.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MemberProfile {
    pub user: UserId,
    pub name: String,
    pub email: String,
    /// A project colour preset key, or `None`.
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentProfile {
    pub agent: AgentId,
    /// The member it acts for.
    pub user: UserId,
    pub name: String,
}

/// A space as its members see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceInfo {
    pub id: SpaceId,
    pub name: String,
    pub members: Vec<Member>,
}
