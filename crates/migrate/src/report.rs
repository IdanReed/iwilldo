//! The import report: what was imported, archived, converted and skipped,
//! and every warning (`docs/migration.md` §Report). `report.json` in the
//! archive holds it as JSON; [`Report::to_markdown`] is what `wbd-import`
//! prints and the archive's README embeds.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    pub import: ImportInfo,
    pub imported: Imported,
    /// One line per imported space.
    pub spaces: Vec<SpaceReport>,
    pub archived: Archived,
    pub converted: Converted,
    pub skipped: Skipped,
    /// Anything unexpected that the import repaired or left as is.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ImportInfo {
    /// The import time in the import's time zone.
    pub time: String,
    pub now_ms: i64,
    pub time_zone: String,
    /// The import stamp's node, hex.
    pub node: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Imported {
    pub users: usize,
    /// Users with an OIDC subject (`googleSubject`); the rest bind by email
    /// at their first sign-in.
    pub users_with_subject: usize,
    pub spaces: usize,
    pub members: usize,
    pub agents: usize,
    pub agents_revoked: usize,
    pub agent_tokens: usize,
    pub changes: usize,
    #[serde(flatten)]
    pub entities: SpaceCounts,
}

impl Imported {
    pub fn add(&mut self, c: &SpaceCounts) {
        self.entities.add(c);
    }
}

/// Entities per space (and summed over spaces in [`Imported`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SpaceCounts {
    pub folders: usize,
    pub projects: usize,
    pub sections: usize,
    /// Live and trashed.
    pub tasks: usize,
    pub tasks_done: usize,
    pub tasks_trashed: usize,
    pub tasks_scheduled: usize,
    pub tasks_stashed: usize,
    /// Tasks generated from a template (`template` set).
    pub instances: usize,
    /// Live and trashed tasks' items, and templates'.
    pub checklist_items: usize,
    pub checklist_items_trashed: usize,
    pub templates: usize,
    /// `deleted` tombstones for recurring instances the fork deleted for good
    /// inside the generation window.
    pub instance_tombstones: usize,
    /// Day or stash entries of tasks that don't exist (skipped).
    pub orphan_entries: usize,
    /// Checklist items whose task or template doesn't exist (skipped).
    pub orphan_checklist_items: usize,
}

impl SpaceCounts {
    pub fn add(&mut self, c: &SpaceCounts) {
        self.folders += c.folders;
        self.projects += c.projects;
        self.sections += c.sections;
        self.tasks += c.tasks;
        self.tasks_done += c.tasks_done;
        self.tasks_trashed += c.tasks_trashed;
        self.tasks_scheduled += c.tasks_scheduled;
        self.tasks_stashed += c.tasks_stashed;
        self.instances += c.instances;
        self.checklist_items += c.checklist_items;
        self.checklist_items_trashed += c.checklist_items_trashed;
        self.templates += c.templates;
        self.instance_tombstones += c.instance_tombstones;
        self.orphan_entries += c.orphan_entries;
        self.orphan_checklist_items += c.orphan_checklist_items;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SpaceReport {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub members: usize,
    pub changes: usize,
    #[serde(flatten)]
    pub counts: SpaceCounts,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Archived {
    pub notes: usize,
    pub trashed_notes: usize,
    pub comments: usize,
    /// Files in the space libraries (not the built-in backgrounds).
    pub attachments: usize,
    /// Rows of the attachment index: one per file and place it is used.
    pub attachment_links: usize,
    pub attachment_bytes: u64,
    /// Attachments whose bytes are missing or don't match their SHA-256.
    pub attachment_problems: Vec<String>,
    pub mindmaps: usize,
    pub mindmap_nodes: usize,
    /// Rows of `times.csv`: tasks and templates with a time or a duration.
    pub times: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Converted {
    /// Fork roles that became `member` (`roles-1`), counted.
    pub roles: BTreeMap<String, usize>,
    /// Rules changed to fit IWillDo (rec-4).
    pub rules: Vec<RuleChange>,
    /// Tasks and templates whose section is gone, put into the inbox.
    pub rehomed: Vec<Rehomed>,
    /// Texts cut to fit IWillDo's limits (full text in the archive).
    pub truncated: Vec<Overflow>,
    /// Space files that predate the fork's storage migrations.
    pub legacy_migrations: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Skipped {
    pub deleted_spaces: Vec<SkippedSpace>,
    /// User API tokens (not an agent's): IWillDo accepts only agent tokens.
    pub plain_tokens: Vec<UserTokens>,
    /// Tokens left on revoked agents (the fork deletes them on revoke).
    pub revoked_agent_tokens: usize,
    /// Fork invites are by email and token; IWillDo's are by username.
    pub invites: Vec<SkippedInvite>,
    /// Trash rows of tasks that are live again (the fork regenerates a
    /// trashed recurring instance): the live task is imported.
    pub stale_trash: Vec<StaleTrash>,
    /// Non-empty tables of cut features nothing archives (public links,
    /// calendars, backups, email…), by `<database>.<table>`.
    pub tables: BTreeMap<String, usize>,
    /// Built-in background photos (`preset:` links), not files.
    pub preset_backgrounds: usize,
    /// Data of kept rows that IWillDo doesn't hold and the archive doesn't
    /// need, counted by what it is (passwords, Yjs documents, the fork's
    /// server-written profile copies, its sync logs and derived indexes).
    pub dropped: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SkippedSpace {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub deleted_at: i64,
    pub tasks: usize,
    pub trashed: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UserTokens {
    pub user: String,
    pub email: String,
    pub tokens: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SkippedInvite {
    pub space: String,
    pub email: String,
    pub role: String,
    pub accepted: bool,
    pub expired: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StaleTrash {
    pub space: String,
    pub id: String,
    pub title: String,
    pub trashed_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RuleChange {
    pub space: String,
    pub template: String,
    pub title: String,
    pub from: String,
    pub to: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Rehomed {
    pub space: String,
    pub id: String,
    pub title: String,
    pub from_section: String,
    pub trashed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Overflow {
    pub space: String,
    pub id: String,
    pub field: String,
    #[serde(skip)]
    pub text: String,
}

impl Report {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("the report serialises") + "\n"
    }

    /// The human summary.
    pub fn to_markdown(&self) -> String {
        let mut o = String::new();
        let i = &self.imported;
        let e = &i.entities;
        let _ = writeln!(o, "# Import report\n");
        let _ = writeln!(
            o,
            "Imported at {} (time zone {}, stamp node {}).\n",
            self.import.time, self.import.time_zone, self.import.node
        );
        let _ = writeln!(o, "## Imported\n");
        let _ = writeln!(
            o,
            "- {} users ({} with an OIDC subject), {} spaces, {} memberships",
            i.users, i.users_with_subject, i.spaces, i.members
        );
        let _ = writeln!(
            o,
            "- {} agents ({} revoked) with {} token hashes",
            i.agents, i.agents_revoked, i.agent_tokens
        );
        let _ = writeln!(
            o,
            "- {} folders, {} projects, {} sections, {} templates",
            e.folders, e.projects, e.sections, e.templates
        );
        let _ = writeln!(
            o,
            "- {} tasks: {} done, {} in the trash, {} scheduled, {} stashed, {} recurring instances",
            e.tasks, e.tasks_done, e.tasks_trashed, e.tasks_scheduled, e.tasks_stashed, e.instances
        );
        let _ = writeln!(
            o,
            "- {} checklist items ({} of trashed tasks)",
            e.checklist_items, e.checklist_items_trashed
        );
        if e.instance_tombstones > 0 {
            let _ = writeln!(
                o,
                "- {} tombstones for recurring instances deleted for good",
                e.instance_tombstones
            );
        }
        let _ = writeln!(o, "- {} registers in all\n", i.changes);
        if !self.spaces.is_empty() {
            let _ = writeln!(
                o,
                "| Space | Members | Projects | Sections | Tasks | Trashed | Templates | Registers |"
            );
            let _ = writeln!(o, "|---|---|---|---|---|---|---|---|");
            for s in &self.spaces {
                let c = &s.counts;
                let _ = writeln!(
                    o,
                    "| {} (`{}`) | {} | {} | {} | {} | {} | {} | {} |",
                    s.name,
                    s.id,
                    s.members,
                    c.projects,
                    c.sections,
                    c.tasks,
                    c.tasks_trashed,
                    c.templates,
                    s.changes
                );
            }
            let _ = writeln!(o);
        }

        let a = &self.archived;
        let _ = writeln!(o, "## Archived (legacy archive)\n");
        let _ = writeln!(
            o,
            "- {} notes ({} trashed), {} comments",
            a.notes + a.trashed_notes,
            a.trashed_notes,
            a.comments
        );
        let _ = writeln!(
            o,
            "- {} attachments ({} bytes, {} index rows)",
            a.attachments, a.attachment_bytes, a.attachment_links
        );
        let _ = writeln!(
            o,
            "- {} mindmaps with {} nodes",
            a.mindmaps, a.mindmap_nodes
        );
        let _ = writeln!(o, "- {} rows of times and durations", a.times);
        for p in &a.attachment_problems {
            let _ = writeln!(o, "- attachment problem: {p}");
        }
        let _ = writeln!(o);

        let c = &self.converted;
        let _ = writeln!(o, "## Converted\n");
        if c.roles.is_empty() {
            let _ = writeln!(o, "- no roles to convert");
        }
        for (role, n) in &c.roles {
            let _ = writeln!(o, "- roles: {role} × {n}");
        }
        for r in &c.rules {
            let _ = writeln!(
                o,
                "- rule of template {:?} (`{}`): `{}` → `{}` ({})",
                r.title, r.template, r.from, r.to, r.reason
            );
        }
        for r in &c.rehomed {
            let _ = writeln!(
                o,
                "- {}{:?} (`{}`): section `{}` is gone, put into the inbox",
                if r.trashed { "trashed task " } else { "" },
                r.title,
                r.id,
                r.from_section
            );
        }
        for t in &c.truncated {
            let _ = writeln!(
                o,
                "- `{}` {} cut to fit (full text in `truncated/`)",
                t.id, t.field
            );
        }
        for l in &c.legacy_migrations {
            let _ = writeln!(o, "- {l}");
        }
        let _ = writeln!(o);

        let s = &self.skipped;
        let _ = writeln!(o, "## Skipped\n");
        for d in &s.deleted_spaces {
            let _ = writeln!(
                o,
                "- deleted space {:?} (`{}`): {} tasks, {} in the trash",
                d.name, d.id, d.tasks, d.trashed
            );
        }
        for t in &s.plain_tokens {
            let _ = writeln!(
                o,
                "- {} plain API token(s) of {} (only agent tokens carry over)",
                t.tokens, t.email
            );
        }
        if s.revoked_agent_tokens > 0 {
            let _ = writeln!(o, "- {} tokens of revoked agents", s.revoked_agent_tokens);
        }
        for i in &s.invites {
            let state = if i.accepted {
                "accepted"
            } else if i.expired {
                "expired"
            } else {
                "pending"
            };
            let _ = writeln!(
                o,
                "- {state} invite of {} as {} to space `{}` (invite again by username)",
                i.email, i.role, i.space
            );
        }
        for t in &s.stale_trash {
            let _ = writeln!(
                o,
                "- trash row of {:?} (`{}`): the task is live again, so the live one is imported",
                t.title, t.id
            );
        }
        if s.preset_backgrounds > 0 {
            let _ = writeln!(
                o,
                "- {} built-in background photo links",
                s.preset_backgrounds
            );
        }
        for (what, n) in &s.dropped {
            let _ = writeln!(o, "- dropped: {what} × {n}");
        }
        for (table, n) in &s.tables {
            let _ = writeln!(o, "- {n} rows of `{table}`");
        }
        let _ = writeln!(o);

        let _ = writeln!(o, "## Warnings\n");
        if self.warnings.is_empty() {
            let _ = writeln!(o, "None.");
        }
        for w in &self.warnings {
            let _ = writeln!(o, "- {w}");
        }
        o
    }
}
