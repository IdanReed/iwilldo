//! Typed rows for the entities IWillDo keeps (PLAN.md §3), as the fork stores
//! them at `251ba447`. Field names follow the JSON (`camelCase`); every struct
//! denies unknown fields, so a schema the reader doesn't know fails loudly
//! instead of losing data. Sources: `apps/slices/src/space/tables.ts`,
//! `apps/slices/src/user/tables.ts`, `apps/api/src/slices/tables.ts`,
//! `apps/api/src/sharing/tables.ts`.
//!
//! Timestamps are what the fork writes: epoch milliseconds (`i64`) in the
//! space tables, ISO-8601 strings in the main and user tables.

use serde::de::{DeserializeOwned, Deserializer};
use serde::{Deserialize, Serialize};

/// A table the reader decodes into a struct.
pub trait Entity: DeserializeOwned {
    /// The HyperDB table name.
    const TABLE: &'static str;
    /// The row's `type` discriminator, for tables that have one.
    const TYPE: Option<&'static str>;
}

macro_rules! entity {
    ($ty:ty, $table:literal, $tag:expr) => {
        impl Entity for $ty {
            const TABLE: &'static str = $table;
            const TYPE: Option<&'static str> = $tag;
        }
    };
}

// ---------------------------------------------------------------- enums

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Todo,
    Done,
}

/// `red` = must, `green` = nice, `unknown` = not set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nature {
    Red,
    Green,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpaceRole {
    Owner,
    Admin,
    Editor,
    Viewer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DbType {
    User,
    Space,
}

/// What a checklist item belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChecklistParent {
    Task,
    Template,
}

/// A task's or template's assignee. The fork tells three states apart: the
/// field absent (never set, so the project's default assignee applies the
/// first time the task is scheduled), `null` (explicitly anyone), or a user id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub enum Assignee {
    #[default]
    Unset,
    Anyone,
    Member(String),
}

impl<'de> Deserialize<'de> for Assignee {
    /// Only called when the field is present; `#[serde(default)]` maps an
    /// absent field to [`Assignee::Unset`].
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<String>::deserialize(deserializer)? {
            None => Assignee::Anyone,
            Some(id) => Assignee::Member(id),
        })
    }
}

// ---------------------------------------------------------------- main-main.sqlite

/// `users`: an account. `googleSubject` holds the OIDC subject on the
/// fork (its generic OIDC login reuses the Google fields).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct User {
    pub id: String,
    pub email: String,
    /// An argon2id hash; IWillDo has no passwords.
    pub password: Option<String>,
    pub normalized_email: Option<String>,
    pub google_subject: Option<String>,
    pub google_email: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub email_verified_at: Option<String>,
    /// Absent until set; members see the email's local part instead.
    pub display_name: Option<String>,
    /// A project colour key; absent for none.
    pub color: Option<String>,
}
entity!(User, "users", None);

/// `tokens`: a bearer token, stored in plain text as its own id. An AI
/// assistant's token carries `agentId`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Token {
    pub id: String,
    pub user_id: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub last_used_ip: Option<String>,
    pub last_used_user_agent: Option<String>,
    pub agent_id: Option<String>,
}
entity!(Token, "tokens", None);

/// `agents`: an AI assistant connected over MCP. Deleting one revokes its
/// tokens and sets `deletedAt`; the row stays so its items stay named.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Agent {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub created_at: String,
    pub deleted_at: Option<String>,
}
entity!(Agent, "agents", None);

/// `dbs`: registers each user and space database with its owner.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DbRegistration {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: DbType,
    pub user_id: String,
    /// Epoch ms; set when a space is deleted (the row stays).
    pub deleted_at: Option<i64>,
}
entity!(DbRegistration, "dbs", None);

/// `space_members`: id is `<spaceId>:<userId>`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpaceMember {
    pub id: String,
    pub space_id: String,
    pub user_id: String,
    pub role: SpaceRole,
    pub created_at: i64,
}
entity!(SpaceMember, "space_members", None);

/// `space_invites`: pending (or claimed) invitations.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpaceInvite {
    pub id: String,
    pub space_id: String,
    /// Normalised.
    pub email: String,
    pub role: SpaceRole,
    pub token_hash: String,
    pub token: Option<String>,
    pub invited_by: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub accepted_by: Option<String>,
}
entity!(SpaceInvite, "space_invites", None);

// ---------------------------------------------------------------- user-<id>.sqlite

/// `spaces` in a user's database: the spaces they belong to.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserSpace {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    /// Absent on spaces created before sharing, which their creator owns.
    pub role: Option<SpaceRole>,
    pub created_at: String,
    pub updated_at: String,
}
entity!(UserSpace, "spaces", Some("space"));

// ---------------------------------------------------------------- space-<id>.sqlite

/// `projects`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub title: String,
    /// An emoji, or empty.
    pub icon: String,
    /// A project colour key or `#rrggbb`; absent or null for none.
    pub color: Option<String>,
    pub is_inbox: bool,
    /// The parent folder or project; absent or null at the root.
    pub parent_id: Option<String>,
    /// The member a task gets when first scheduled; absent or null: shared.
    pub default_assignee: Option<String>,
    pub order_token: String,
    pub created_at: i64,
    pub created_by: Option<String>,
    pub created_by_agent: Option<String>,
}
entity!(Project, "projects", Some("project"));

/// `project_folders`: shares one order space with projects of the same parent.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectFolder {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub title: String,
    pub parent_id: Option<String>,
    pub order_token: String,
    pub created_at: i64,
}
entity!(ProjectFolder, "project_folders", Some("projectFolder"));

/// `project_sections`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectSection {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub order_token: String,
    pub title: String,
    pub project_id: String,
    pub created_at: i64,
    pub created_by: Option<String>,
    pub created_by_agent: Option<String>,
}
entity!(ProjectSection, "project_sections", Some("projectSection"));

/// `tasks`. `title`/`content` are Markdown, re-derived from the Yjs docs
/// (`titleDoc`/`contentDoc`, base64) on every write, so the text is current.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub title: String,
    pub content: Option<String>,
    pub title_doc: Option<String>,
    pub content_doc: Option<String>,
    pub state: TaskState,
    pub project_section_id: String,
    pub order_token: String,
    /// When `state` last changed; done tasks sort by it.
    pub last_toggled_at: i64,
    pub nature: Option<Nature>,
    pub created_at: i64,
    /// Set on a recurring instance (null otherwise).
    pub template_id: Option<String>,
    /// The instance's occurrence (epoch ms of its abstract UTC day).
    pub template_date: Option<i64>,
    /// Cut in IWillDo (archived as CSV).
    pub duration_minutes: Option<i64>,
    /// Cut (covers).
    pub cover_attachment_id: Option<String>,
    #[serde(default)]
    pub assignee: Assignee,
    pub created_by: Option<String>,
    pub created_by_agent: Option<String>,
}
entity!(Task, "tasks", Some("task"));

/// `task_templates`: a recurring task (RRULE + start).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskTemplate {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub title: String,
    pub content: Option<String>,
    pub title_doc: Option<String>,
    pub content_doc: Option<String>,
    pub order_token: String,
    pub repeat_rule: String,
    /// Epoch ms; for daily-or-coarser rules an abstract UTC day.
    pub repeat_rule_dt_start: i64,
    pub created_at: i64,
    /// Generation checkpoint (epoch ms), not the last occurrence.
    pub last_generated_at: i64,
    pub project_section_id: String,
    pub nature: Option<Nature>,
    /// Cut: floating `HH:mm` given to each instance's daily entry.
    pub time: Option<String>,
    /// Cut.
    pub duration_minutes: Option<i64>,
    pub cover_attachment_id: Option<String>,
    #[serde(default)]
    pub assignee: Assignee,
    pub created_by: Option<String>,
    pub created_by_agent: Option<String>,
}
entity!(TaskTemplate, "task_templates", Some("template"));

/// `checklist_items` of a task or template.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChecklistItem {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub parent_id: String,
    pub parent_type: ChecklistParent,
    pub order_token: String,
    pub state: TaskState,
    pub content: String,
    pub content_doc: Option<String>,
    pub created_at: i64,
    pub checked_at: Option<i64>,
    pub created_by: Option<String>,
    pub created_by_agent: Option<String>,
}
entity!(ChecklistItem, "checklist_items", Some("checklistItem"));

/// `daily_lists`: one per date (`YYYY-MM-DD`), with a deterministic uuidv5 id.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DailyList {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub date: String,
}
entity!(DailyList, "daily_lists", Some("dailyList"));

/// `daily_entries`: a task scheduled on a daily list (at most one per task).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DailyEntry {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub task_id: String,
    pub order_token: String,
    pub daily_list_id: String,
    pub created_at: i64,
    /// Cut: floating `HH:mm`.
    pub time: Option<String>,
}
entity!(DailyEntry, "daily_entries", Some("dailyEntry"));

/// `stash_entries`: a task in the stash (independent of its day).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StashEntry {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub task_id: String,
    pub order_token: String,
    pub created_at: i64,
}
entity!(StashEntry, "stash_entries", Some("stashEntry"));

/// `trashed_tasks`: a deleted task's (or note's) snapshot, keyed by its id.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashedTask {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub trashed_at: i64,
    /// JSON-encoded [`TrashSnapshot`].
    pub snapshot: String,
}
entity!(TrashedTask, "trashed_tasks", Some("trashedTask"));

impl TrashedTask {
    /// Decodes the snapshot (a trashed task with its rows, or a trashed note).
    pub fn snapshot(&self) -> Result<TrashSnapshot, serde_json::Error> {
        let value: serde_json::Value = serde_json::from_str(&self.snapshot)?;
        if value.get("task").is_some() {
            TaskSnapshot::deserialize(&value).map(|s| TrashSnapshot::Task(Box::new(s)))
        } else {
            NoteSnapshot::deserialize(&value).map(TrashSnapshot::Note)
        }
    }
}

/// What a trash row holds.
#[derive(Debug, Clone, PartialEq)]
pub enum TrashSnapshot {
    Task(Box<TaskSnapshot>),
    /// Notes are cut; kept raw for the legacy archive.
    Note(NoteSnapshot),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskSnapshot {
    pub task: Task,
    pub checklist_items: Vec<ChecklistItem>,
    pub daily_entry: Option<DailyEntry>,
    pub stash_entry: Option<StashEntry>,
    /// Absent in snapshots older than mindmaps; cut.
    pub mindmap_nodes: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoteSnapshot {
    pub note: serde_json::Value,
    pub mindmap_nodes: Option<Vec<serde_json::Value>>,
}

/// `member_profiles`: written by the server, keyed by user id. Note: at
/// `251ba447` every MCP call rewrites the caller's row without its name and
/// colour, so prefer `users.displayName`/`color` from the main database.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemberProfile {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub email: String,
    pub name: Option<String>,
    pub color: Option<String>,
}
entity!(MemberProfile, "member_profiles", Some("memberProfile"));

/// `agent_profiles`: an agent's name in a space, keyed by agent id.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentProfile {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub user_id: String,
    pub name: String,
}
entity!(AgentProfile, "agent_profiles", Some("agentProfile"));
