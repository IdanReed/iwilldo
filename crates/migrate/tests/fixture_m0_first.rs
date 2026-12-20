//! The reader over `fixtures/wbd/m0-first`: a dump the pinned fork itself
//! wrote while `tools/old-ido/scripts/m0-first.json` ran (see
//! `fixtures/wbd/README.md`). IDs come from the fixture's `dump.json`, so the
//! assertions survive regenerating it; counts change only with the script.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use iwilldo_migrate::model::{
    Assignee, ChecklistParent, Nature, SpaceRole, TaskState, TrashSnapshot,
};
use iwilldo_migrate::{SpaceDb, WbdDump};
use serde_json::Value;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/wbd/m0-first")
}

struct Fixture {
    dump: WbdDump,
    manifest: Value,
}

impl Fixture {
    fn load() -> Self {
        let dump = WbdDump::open(&fixture()).expect("the fixture opens");
        let manifest: Value = serde_json::from_str(
            &std::fs::read_to_string(fixture().join("dump.json")).expect("dump.json"),
        )
        .expect("dump.json parses");
        Self { dump, manifest }
    }

    fn user(&self, key: &str) -> &str {
        self.manifest["identities"]["users"][key]["id"]
            .as_str()
            .unwrap()
    }

    fn agent(&self, key: &str) -> &str {
        self.manifest["identities"]["users"][key]["agent"]["id"]
            .as_str()
            .unwrap()
    }

    fn space(&self, key: &str) -> &SpaceDb {
        let id = self.manifest["identities"]["spaces"][key]["id"]
            .as_str()
            .unwrap();
        self.dump
            .spaces
            .iter()
            .find(|s| s.space_id == id)
            .expect("space file")
    }
}

#[test]
fn every_table_is_read_in_full() {
    let fx = Fixture::load();
    let stored = fx.dump.table_counts();
    let read = fx.dump.rows_read();

    // The reader sees exactly what the dump manifest recorded.
    let manifest: BTreeMap<String, BTreeMap<String, u64>> =
        serde_json::from_value(fx.manifest["files"].clone()).unwrap();
    assert_eq!(stored, manifest);

    // Every row table, typed or raw, is decoded completely; only HyperDB's
    // schema metadata is not a row table.
    let mut rows = 0;
    for (file, tables) in &stored {
        for (table, n) in tables {
            if table == "_hyperdb_schema_metadata" {
                assert!(!read[file].contains_key(table));
                continue;
            }
            assert_eq!(read[file].get(table), Some(n), "{file} {table}");
            rows += n;
        }
    }
    assert_eq!(rows, 440);
    assert_eq!(fx.dump.users.len(), 4);
    assert_eq!(fx.dump.spaces.len(), 2);
    assert!(fx.dump.other_files.is_empty());
}

#[test]
fn main_database() {
    let fx = Fixture::load();
    let main = &fx.dump.main;

    let mut emails: Vec<_> = main.users.iter().map(|u| u.email.as_str()).collect();
    emails.sort();
    assert_eq!(
        emails,
        [
            "guest@example.test",
            "helper@example.test",
            "owner@example.test",
            "partner@example.test"
        ]
    );
    let partner = main
        .users
        .iter()
        .find(|u| u.id == fx.user("partner"))
        .unwrap();
    assert_eq!(partner.display_name.as_deref(), Some("Pat"));
    assert_eq!(partner.color.as_deref(), Some("orange"));
    assert!(
        partner
            .password
            .as_deref()
            .unwrap()
            .starts_with("$argon2id$")
    );
    assert_eq!(partner.google_subject, None);
    let helper = main
        .users
        .iter()
        .find(|u| u.id == fx.user("helper"))
        .unwrap();
    assert_eq!(helper.color, None);

    // Agents: two live ones with a token each; the retired one keeps its row
    // (for naming) but lost its token.
    assert_eq!(main.agents.len(), 3);
    let retired = main
        .agents
        .iter()
        .find(|a| a.name == "Retired bot")
        .unwrap();
    assert!(retired.deleted_at.is_some());
    let agent_tokens: HashSet<_> = main
        .tokens
        .iter()
        .filter_map(|t| t.agent_id.as_deref())
        .collect();
    assert_eq!(
        agent_tokens,
        HashSet::from([fx.agent("owner"), fx.agent("partner")])
    );
    assert_eq!(main.tokens.len(), 6, "4 sessions + 2 agent tokens");

    // Memberships: every role once in Home; Studio is the partner's alone.
    let home = fx.space("home").space_id.clone();
    let roles: HashMap<_, _> = main
        .space_members
        .iter()
        .filter(|m| m.space_id == home)
        .map(|m| (m.user_id.as_str(), m.role))
        .collect();
    assert_eq!(roles[fx.user("owner")], SpaceRole::Owner);
    assert_eq!(roles[fx.user("partner")], SpaceRole::Editor);
    assert_eq!(roles[fx.user("helper")], SpaceRole::Admin);
    assert_eq!(roles[fx.user("guest")], SpaceRole::Viewer);
    assert_eq!(main.space_members.len(), 5);
    assert!(
        main.space_members
            .iter()
            .all(|m| m.id == format!("{}:{}", m.space_id, m.user_id))
    );

    let [invite] = main.space_invites.as_slice() else {
        panic!("one pending invite")
    };
    assert_eq!(invite.email, "pending@example.test");
    assert_eq!(invite.role, SpaceRole::Editor);
    assert_eq!(invite.accepted_by, None);

    assert_eq!(main.dbs.len(), 2);
    assert!(
        main.dbs
            .iter()
            .any(|d| d.id == home && d.user_id == fx.user("owner"))
    );
}

#[test]
fn user_databases_list_spaces() {
    let fx = Fixture::load();
    let partner = fx
        .dump
        .users
        .iter()
        .find(|u| u.user_id == fx.user("partner"))
        .unwrap();
    let mut spaces: Vec<_> = partner
        .spaces
        .iter()
        .map(|s| (s.name.as_str(), s.role))
        .collect();
    spaces.sort_by_key(|(name, _)| *name);
    // A space its user created carries no role (absent means owner, see
    // spaceRoleOf); a joined one carries the member's role. The main
    // database's space_members is the authority either way.
    assert_eq!(
        spaces,
        [("Home", Some(SpaceRole::Editor)), ("Studio", None)]
    );
    let owner = fx
        .dump
        .users
        .iter()
        .find(|u| u.user_id == fx.user("owner"))
        .unwrap();
    assert_eq!(owner.spaces.len(), 1);
    assert_eq!(owner.spaces[0].role, None);
    for user in &fx.dump.users {
        assert!(user.spaces.iter().all(|s| s.kind == "space"));
    }
}

#[test]
fn home_space_entities() {
    let fx = Fixture::load();
    let home = fx.space("home");
    let task = |title: &str| {
        home.tasks
            .iter()
            .find(|t| t.title == title)
            .unwrap_or_else(|| panic!("task {title}"))
    };
    let section_title = |id: &str| {
        home.sections
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .title
            .as_str()
    };

    // Projects, folders and sections.
    assert_eq!(home.projects.len(), 4);
    let inbox = home.projects.iter().find(|p| p.is_inbox).unwrap();
    assert_eq!(inbox.title, "Inbox");
    let chores = home
        .projects
        .iter()
        .find(|p| p.title == "Home chores")
        .unwrap();
    assert_eq!(chores.color.as_deref(), Some("blue"));
    assert_eq!(chores.default_assignee.as_deref(), Some(fx.user("partner")));
    assert_eq!(chores.icon, "🏠");
    let [folder] = home.folders.as_slice() else {
        panic!("one folder (Archive was deleted)")
    };
    assert_eq!(folder.title, "Work stuff");
    let website = home
        .projects
        .iter()
        .find(|p| p.title == "Website v2")
        .unwrap();
    assert_eq!(website.parent_id.as_deref(), Some(folder.id.as_str()));
    assert_eq!(website.icon, "🚀");
    let garden = home.projects.iter().find(|p| p.title == "Garden").unwrap();
    assert_eq!(garden.parent_id, None);
    assert_eq!(home.sections.len(), 7);

    // Tasks: 14 rows, two of them recurring instances.
    assert_eq!(home.tasks.len(), 14);
    let milk = task("Buy milk");
    assert_eq!(milk.state, TaskState::Done);
    assert_eq!(milk.nature, Some(Nature::Green));
    assert_eq!(milk.assignee, Assignee::Unset);
    assert_eq!(milk.created_by.as_deref(), Some(fx.user("owner")));
    assert_eq!(milk.created_by_agent.as_deref(), Some(fx.agent("owner")));
    let checklist: Vec<_> = home
        .checklist_items
        .iter()
        .filter(|c| c.parent_id == milk.id)
        .collect();
    assert_eq!(checklist.len(), 3);
    assert_eq!(
        checklist
            .iter()
            .filter(|c| c.state == TaskState::Done)
            .count(),
        1
    );

    assert_eq!(
        task("Fix sink").assignee,
        Assignee::Member(fx.user("partner").to_owned())
    );
    assert_eq!(task("Water plants").assignee, Assignee::Anyone);
    assert_eq!(
        section_title(&task("Water plants").project_section_id),
        "Beds"
    );
    // First scheduled without an assignee: the project's default.
    assert_eq!(
        task("Clean gutters").assignee,
        Assignee::Member(fx.user("partner").to_owned())
    );
    assert_eq!(task("Read book").content.as_deref(), Some("Chapter 3 next"));
    let errand = task("Partner errand");
    assert_eq!(errand.created_by.as_deref(), Some(fx.user("partner")));
    assert_eq!(
        errand.created_by_agent.as_deref(),
        Some(fx.agent("partner"))
    );
    assert_eq!(
        errand.assignee,
        Assignee::Member(fx.user("owner").to_owned())
    );
    let helper_task = task("Helper task");
    assert_eq!(helper_task.created_by.as_deref(), Some(fx.user("helper")));
    assert_eq!(helper_task.created_by_agent, None);

    let instances: Vec<_> = home
        .tasks
        .iter()
        .filter(|t| t.template_id.is_some())
        .collect();
    assert_eq!(instances.len(), 2);
    for instance in &instances {
        assert!(instance.template_date.is_some());
        assert_eq!(
            &instance.id[14..15],
            "5",
            "deterministic uuidv5 id: {}",
            instance.id
        );
    }

    // Days and stash: one entry per scheduled task; the stash is separate.
    let stashed = task("Stashed and scheduled");
    let entry = home
        .daily_entries
        .iter()
        .find(|e| e.task_id == stashed.id)
        .unwrap();
    assert_eq!(entry.time.as_deref(), Some("18:00"));
    assert!(home.stash_entries.iter().any(|s| s.task_id == stashed.id));
    assert_eq!(home.stash_entries.len(), 2);
    let dates: HashSet<_> = home.daily_lists.iter().map(|l| l.date.as_str()).collect();
    assert_eq!(dates.len(), home.daily_lists.len(), "one list per date");

    // Templates.
    assert_eq!(home.templates.len(), 3);
    let review = home
        .templates
        .iter()
        .find(|t| t.title == "Weekly review")
        .unwrap();
    assert_eq!(review.repeat_rule, "FREQ=WEEKLY;INTERVAL=1");
    assert_eq!(review.time.as_deref(), Some("17:00"));
    assert_eq!(review.duration_minutes, Some(45));
    assert_eq!(
        review.assignee,
        Assignee::Member(fx.user("owner").to_owned())
    );
    let review_items: Vec<_> = home
        .checklist_items
        .iter()
        .filter(|c| c.parent_id == review.id)
        .collect();
    assert_eq!(review_items.len(), 1);
    assert_eq!(review_items[0].parent_type, ChecklistParent::Template);
    let plumber = home
        .templates
        .iter()
        .find(|t| t.title == "Call plumber")
        .unwrap();
    assert_eq!(
        plumber.project_section_id,
        home.sections
            .iter()
            .find(|s| s.project_id == inbox.id)
            .unwrap()
            .id
    );

    // Trash: the deleted task and the task of the deleted project.
    let mut trashed: Vec<_> = home
        .trashed
        .iter()
        .map(|t| match t.snapshot().unwrap() {
            TrashSnapshot::Task(s) => (s.task.title.clone(), s.daily_entry.is_some()),
            TrashSnapshot::Note(_) => panic!("no trashed notes"),
        })
        .collect();
    trashed.sort();
    assert_eq!(
        trashed,
        [
            ("Plan the trip".to_owned(), true),
            ("Post job ad".to_owned(), false)
        ]
    );

    // Profiles. At 251ba447 every MCP call rewrites the caller's member
    // profile without its name and colour (apps/api/src/mcp/routes.ts passes
    // only id and email), so Pat's agent reset Pat's profile to "partner".
    // The importer must take names from users.displayName.
    assert_eq!(home.member_profiles.len(), 4);
    let pat = home
        .member_profiles
        .iter()
        .find(|p| p.id == fx.user("partner"))
        .unwrap();
    assert_eq!(pat.name.as_deref(), Some("partner"));
    assert_eq!(pat.color, None);
    let mut agents: Vec<_> = home
        .agent_profiles
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    agents.sort();
    assert_eq!(agents, ["Claude", "Codex"]);
}

#[test]
fn home_space_references_resolve() {
    let fx = Fixture::load();
    let home = fx.space("home");
    let tasks: HashSet<_> = home.tasks.iter().map(|t| t.id.as_str()).collect();
    let templates: HashSet<_> = home.templates.iter().map(|t| t.id.as_str()).collect();
    let sections: HashSet<_> = home.sections.iter().map(|s| s.id.as_str()).collect();
    let projects: HashSet<_> = home.projects.iter().map(|p| p.id.as_str()).collect();
    let folders: HashSet<_> = home.folders.iter().map(|f| f.id.as_str()).collect();
    let lists: HashSet<_> = home.daily_lists.iter().map(|l| l.id.as_str()).collect();

    assert!(
        home.sections
            .iter()
            .all(|s| projects.contains(s.project_id.as_str()))
    );
    assert!(
        home.tasks
            .iter()
            .all(|t| sections.contains(t.project_section_id.as_str()))
    );
    assert!(
        home.templates
            .iter()
            .all(|t| sections.contains(t.project_section_id.as_str()))
    );
    assert!(home.projects.iter().all(|p| {
        p.parent_id
            .as_deref()
            .is_none_or(|parent| folders.contains(parent) || projects.contains(parent))
    }));
    assert!(home.daily_entries.iter().all(|e| tasks.contains(e.task_id.as_str())
        && lists.contains(e.daily_list_id.as_str())));
    assert!(
        home.stash_entries
            .iter()
            .all(|s| tasks.contains(s.task_id.as_str()))
    );
    assert!(home.checklist_items.iter().all(|c| match c.parent_type {
        ChecklistParent::Task => tasks.contains(c.parent_id.as_str()),
        ChecklistParent::Template => templates.contains(c.parent_id.as_str()),
    }));
    let scheduled: Vec<_> = home
        .daily_entries
        .iter()
        .map(|e| e.task_id.as_str())
        .collect();
    assert_eq!(
        scheduled.len(),
        scheduled.iter().collect::<HashSet<_>>().len(),
        "a task has at most one day"
    );
}

#[test]
fn cut_features_are_kept_raw() {
    let fx = Fixture::load();
    let home = fx.space("home");
    let raw = |table: &str| home.raw.get(table).map(Vec::as_slice).unwrap_or_default();

    let [note] = raw("notes") else {
        panic!("one note")
    };
    assert_eq!(note.data["title"], "Packing list");
    let comments = raw("comments");
    assert_eq!(comments.len(), 3);
    assert_eq!(
        comments
            .iter()
            .filter(|c| c.data.get("replyToId").is_some())
            .count(),
        1
    );
    assert!(comments.iter().any(|c| c.data["parentType"] == "note"));
    let [attachment] = raw("attachments") else {
        panic!("one attachment")
    };
    assert_eq!(attachment.data["name"], "receipt.txt");
    assert_eq!(
        raw("item_attachments").len(),
        2,
        "the receipt link and the default background"
    );
    assert_eq!(raw("mindmaps").len(), 1);
    assert_eq!(raw("mindmap_nodes").len(), 2);

    // The attachment's bytes sit at attachments/<spaceId>/<attachmentId>.
    let path = PathBuf::from(&home.space_id).join(&attachment.id);
    assert_eq!(fx.dump.attachment_files, std::slice::from_ref(&path));
    let bytes = std::fs::read(fixture().join("attachments").join(&path)).unwrap();
    assert_eq!(bytes, b"synthetic receipt: 2 l milk\n");
    assert_eq!(attachment.data["size"], bytes.len());

    // Sync bookkeeping is there too, raw: one change row per entity.
    assert_eq!(raw("changes").len(), raw("server_change_feed_v4").len());
}

#[test]
fn studio_space() {
    let fx = Fixture::load();
    let studio = fx.space("studio");
    let mut titles: Vec<_> = studio.projects.iter().map(|p| p.title.as_str()).collect();
    titles.sort();
    assert_eq!(titles, ["Inbox", "Studio work"]);
    let [sketch] = studio.tasks.as_slice() else {
        panic!("one task")
    };
    assert_eq!(sketch.title, "Sketch logo");
    assert_eq!(sketch.created_by.as_deref(), Some(fx.user("partner")));
    assert_eq!(studio.daily_entries.len(), 1);
}
