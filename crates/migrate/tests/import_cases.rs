//! What the importer makes of each `fixtures/wbd` case, checked against what
//! the op script did (`tools/old-ido/scripts/<case>.json`), plus invariants
//! every import must hold. The goldens (`goldens.rs`) pin the exact output;
//! these say why it is right.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{Entity, Space, case, cases, id, identity, import, script_today};
use iwilldo_domain::ids::{inbox_project_id, inbox_section_id, instance_id};
use iwilldo_domain::{
    Assignee, ChecklistField, ChecklistParent, Creator, DayPlacement, Field, FolderField, Home, Id,
    Kind, LocalDate, ProjectField, Role, SectionField, TaskField, TaskState, TemplateField,
    TemplateLink,
};
use iwilldo_migrate::import::{is_importable_key, is_valid_color, token_hash};
use iwilldo_migrate::model::TrashSnapshot;

// ─────────────────────────────── field readers ───────────────────────────────

fn home(e: &Entity) -> &Home {
    match e.get("home") {
        Field::Task(TaskField::Home(h)) | Field::Template(TemplateField::Home(h)) => h,
        f => panic!("{f:?}"),
    }
}

fn day(e: &Entity) -> Option<&DayPlacement> {
    match e.get("day") {
        Field::Task(TaskField::Day(d)) => d.as_ref(),
        f => panic!("{f:?}"),
    }
}

fn stash(e: &Entity) -> Option<&String> {
    match e.get("stash") {
        Field::Task(TaskField::Stash(s)) => s.as_ref(),
        f => panic!("{f:?}"),
    }
}

fn trashed_at(e: &Entity) -> Option<i64> {
    match e.get("trashed_at") {
        Field::Task(TaskField::TrashedAt(t)) => *t,
        f => panic!("{f:?}"),
    }
}

fn assignee(e: &Entity) -> Assignee {
    match e.get("assignee") {
        Field::Task(TaskField::Assignee(a)) | Field::Template(TemplateField::Assignee(a)) => *a,
        f => panic!("{f:?}"),
    }
}

fn state(e: &Entity) -> TaskState {
    match e.get("state") {
        Field::Task(TaskField::State(s)) => *s,
        f => panic!("{f:?}"),
    }
}

fn template_link(e: &Entity) -> Option<TemplateLink> {
    match e.get("template") {
        Field::Task(TaskField::Template(t)) => *t,
        f => panic!("{f:?}"),
    }
}

fn created_by(e: &Entity) -> Creator {
    match e.get("created_by") {
        Field::Project(ProjectField::CreatedBy(c))
        | Field::Section(SectionField::CreatedBy(c))
        | Field::Task(TaskField::CreatedBy(c))
        | Field::Checklist(ChecklistField::CreatedBy(c))
        | Field::Template(TemplateField::CreatedBy(c)) => *c,
        f => panic!("{f:?}"),
    }
}

fn parent(e: &Entity) -> Option<Id> {
    match e.get("parent") {
        Field::Folder(FolderField::Parent(p)) | Field::Project(ProjectField::Parent(p)) => *p,
        f => panic!("{f:?}"),
    }
}

fn rule(e: &Entity) -> &str {
    match e.get("rule") {
        Field::Template(TemplateField::Rule(r)) => r,
        f => panic!("{f:?}"),
    }
}

fn template_date(e: &Entity, name: &str) -> LocalDate {
    match e.get(name) {
        Field::Template(TemplateField::Start(d) | TemplateField::Checkpoint(d)) => *d,
        f => panic!("{f:?}"),
    }
}

fn checklist_of(space: &Space, task: Id) -> Vec<(String, bool)> {
    let mut items: Vec<(String, String, bool)> = space
        .all(Kind::Checklist)
        .filter(|c| match c.get("parent") {
            Field::Checklist(ChecklistField::Parent(p)) => p.id() == task,
            _ => false,
        })
        .map(|c| {
            let key = match c.get("key") {
                Field::Checklist(ChecklistField::Key(k)) => k.clone(),
                f => panic!("{f:?}"),
            };
            let done = matches!(c.get("done"), Field::Checklist(ChecklistField::Done(true)));
            (key, c.title().unwrap().to_owned(), done)
        })
        .collect();
    items.sort();
    items.into_iter().map(|(_, t, d)| (t, d)).collect()
}

/// The depth of a tree node: 1 at the top level.
fn depth(space: &Space, node: &Entity) -> usize {
    let mut n = 1;
    let mut at = parent(node);
    while let Some(p) = at {
        n += 1;
        at = parent(space.get(p));
        assert!(n < 50, "a cycle above {}", node.id);
    }
    n
}

// ─────────────────────────────── invariants ───────────────────────────────

/// Every case: one stamp, one value per register, one kind per id, the
/// registers each kind needs, references that resolve, valid keys, one
/// owner per space, known users and agents.
#[test]
fn every_import_is_consistent() {
    for case in cases() {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (_, migration, opts) = import(&case);
        let data = &migration.data;
        let users: BTreeSet<Id> = data.users.iter().map(|u| u.id).collect();
        let agents: BTreeSet<Id> = data.agents.iter().map(|(a, _)| a.id).collect();
        assert_eq!(users.len(), data.users.len(), "{name}: user ids unique");
        let subs: Vec<&String> = data.users.iter().filter_map(|u| u.sub.as_ref()).collect();
        assert_eq!(
            subs.len(),
            subs.iter().collect::<BTreeSet<_>>().len(),
            "{name}: subjects unique"
        );
        for (a, tokens) in &data.agents {
            assert!(users.contains(&a.user), "{name}: agent {} has a user", a.id);
            assert!(
                !a.revoked || tokens.is_empty(),
                "{name}: revoked agents hold no token"
            );
        }
        let all_tokens: Vec<_> = data.agents.iter().flat_map(|(_, t)| t).collect();
        assert_eq!(
            all_tokens.len(),
            all_tokens.iter().collect::<BTreeSet<_>>().len(),
            "{name}: token hashes unique"
        );

        let mut changes = 0;
        for (info, space_changes) in &data.spaces {
            let space = info.id;
            changes += space_changes.len();
            let owners = info
                .members
                .iter()
                .filter(|m| m.role == Role::Owner)
                .count();
            assert_eq!(owners, 1, "{name}: space {space} has one owner");
            for m in &info.members {
                assert!(
                    users.contains(&m.user),
                    "{name}: member {} is a user",
                    m.user
                );
            }
            let mut registers = BTreeSet::new();
            for c in space_changes {
                assert_eq!(c.hlc, opts.stamp(), "{name}: the import stamp");
                assert!(
                    registers.insert((c.id, c.field.key())),
                    "{name}: {} {:?} written once",
                    c.id,
                    c.field.key()
                );
            }
            let s = Space::of(data, space);
            let ids_of = |k: Kind| s.all(k).map(|e| e.id).collect::<BTreeSet<_>>();
            let (folders, projects, sections, tasks, templates) = (
                ids_of(Kind::Folder),
                ids_of(Kind::Project),
                ids_of(Kind::Section),
                ids_of(Kind::Task),
                ids_of(Kind::Template),
            );
            let inbox = s.get(inbox_project_id(space));
            assert!(matches!(
                inbox.get("inbox"),
                Field::Project(ProjectField::Inbox(true))
            ));
            assert!(sections.contains(&inbox_section_id(space)));

            for e in s.entities.values() {
                let tombstone = e.fields.len() == 1 && e.fields.contains_key("deleted");
                if tombstone {
                    assert_eq!(e.kind, Kind::Task, "{name}: only instances are tombstoned");
                    continue;
                }
                assert!(
                    e.fields.contains_key("created_at"),
                    "{name}: {} created_at",
                    e.id
                );
                for required in e.kind.required() {
                    assert!(
                        e.fields.contains_key(required),
                        "{name}: {} {required}",
                        e.id
                    );
                }
                for f in e.fields.values() {
                    let key = match f {
                        Field::Folder(FolderField::Key(k))
                        | Field::Project(ProjectField::Key(k))
                        | Field::Section(SectionField::Key(k))
                        | Field::Checklist(ChecklistField::Key(k))
                        | Field::Task(TaskField::Stash(Some(k))) => Some(k),
                        Field::Task(TaskField::Home(h))
                        | Field::Template(TemplateField::Home(h)) => Some(&h.key),
                        Field::Task(TaskField::Day(Some(d))) => Some(&d.key),
                        _ => None,
                    };
                    if let Some(k) = key {
                        assert!(is_importable_key(k), "{name}: key {k:?} of {}", e.id);
                    }
                    // The sync bounds (ADR 0002 §Validation) on text.
                    match f {
                        Field::Folder(FolderField::Title(t))
                        | Field::Project(ProjectField::Title(t) | ProjectField::Icon(t))
                        | Field::Section(SectionField::Title(t))
                        | Field::Task(TaskField::Title(t))
                        | Field::Template(TemplateField::Title(t))
                        | Field::Checklist(ChecklistField::Text(t)) => {
                            assert!(t.len() <= iwilldo_sync::MAX_TITLE_LEN, "{name}: {t:?}");
                            assert!(!t.contains(['\n', '\r']), "{name}: one line {t:?}");
                        }
                        Field::Task(TaskField::Description(t))
                        | Field::Template(TemplateField::Description(t) | TemplateField::Rule(t)) =>
                        {
                            assert!(t.len() <= iwilldo_sync::MAX_TEXT_LEN, "{name}: {}", e.id);
                        }
                        Field::Project(ProjectField::Color(Some(c))) => {
                            assert!(is_valid_color(c), "{name}: colour {c:?}");
                        }
                        _ => {}
                    }
                    let (creator, assigned) = match f {
                        Field::Project(ProjectField::CreatedBy(c))
                        | Field::Section(SectionField::CreatedBy(c))
                        | Field::Task(TaskField::CreatedBy(c))
                        | Field::Checklist(ChecklistField::CreatedBy(c))
                        | Field::Template(TemplateField::CreatedBy(c)) => (Some(*c), None),
                        Field::Task(TaskField::Assignee(Assignee::User(u)))
                        | Field::Template(TemplateField::Assignee(Assignee::User(u)))
                        | Field::Project(ProjectField::DefaultAssignee(Some(u))) => {
                            (None, Some(*u))
                        }
                        _ => (None, None),
                    };
                    if let Some(c) = creator {
                        assert!(c.user.is_none_or(|u| users.contains(&u)), "{name}: {c:?}");
                        assert!(c.agent.is_none_or(|a| agents.contains(&a)), "{name}: {c:?}");
                    }
                    if let Some(u) = assigned {
                        assert!(users.contains(&u), "{name}: assignee {u} of {}", e.id);
                    }
                }
                match e.kind {
                    Kind::Folder | Kind::Project => {
                        if let Some(p) = parent(e) {
                            assert!(
                                folders.contains(&p)
                                    || (projects.contains(&p) && p != inbox_project_id(space)),
                                "{name}: tree parent of {}",
                                e.id
                            );
                        }
                    }
                    Kind::Section => {
                        let Field::Section(SectionField::Project(p)) = e.get("project") else {
                            unreachable!()
                        };
                        assert!(projects.contains(p), "{name}: section {}", e.id);
                    }
                    Kind::Task | Kind::Template => {
                        assert!(
                            sections.contains(&home(e).section),
                            "{name}: home of {}",
                            e.id
                        );
                    }
                    Kind::Checklist => {
                        let Field::Checklist(ChecklistField::Parent(p)) = e.get("parent") else {
                            unreachable!()
                        };
                        match p {
                            ChecklistParent::Task(t) => assert!(tasks.contains(t)),
                            ChecklistParent::Template(t) => assert!(templates.contains(t)),
                        }
                    }
                }
            }
        }
        assert_eq!(migration.report.imported.changes, changes, "{name}");
        // Every table the fixtures hold is either imported, archived,
        // dropped for a stated reason, or one of the known cut tables: no
        // table goes unaccounted for.
        for table in migration.report.skipped.tables.keys() {
            assert!(
                [
                    "main.space_public_links",
                    "space.external_calendars",
                    "space.external_events"
                ]
                .contains(&table.as_str()),
                "{name}: unaccounted table {table}"
            );
        }
        // What the fork itself wrote imports without repairs.
        assert!(
            migration.report.warnings.is_empty(),
            "{name}: {:?}",
            migration.report.warnings
        );
        assert_eq!(
            migration.report.imported.spaces,
            data.spaces.len(),
            "{name}"
        );
    }
}

/// Every kept row of every imported space is in the import: projects,
/// folders, sections and templates one for one; tasks live and trashed
/// (a trash row of a live task counts once); checklist items of live and
/// trashed tasks and of templates.
#[test]
fn entity_counts_follow_the_dump() {
    for case in cases() {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let (dump, migration, _) = import(&case);
        for (info, _) in &migration.data.spaces {
            let db = dump.space(&info.id.to_string()).expect("space file");
            let s = Space::of(&migration.data, info.id);
            let count = |k: Kind| {
                s.all(k)
                    .filter(|e| !e.fields.contains_key("deleted"))
                    .count()
            };
            assert_eq!(count(Kind::Folder), db.folders.len(), "{name} folders");
            assert_eq!(count(Kind::Project), db.projects.len(), "{name} projects");
            assert_eq!(count(Kind::Section), db.sections.len(), "{name} sections");
            assert_eq!(
                count(Kind::Template),
                db.templates.len(),
                "{name} templates"
            );
            let live: BTreeSet<&str> = db.tasks.iter().map(|t| t.id.as_str()).collect();
            let mut trashed = 0;
            let mut trashed_items = 0;
            for row in &db.trashed {
                if let TrashSnapshot::Task(snap) = row.snapshot().unwrap()
                    && !live.contains(snap.task.id.as_str())
                {
                    trashed += 1;
                    trashed_items += snap.checklist_items.len();
                }
            }
            assert_eq!(count(Kind::Task), db.tasks.len() + trashed, "{name} tasks");
            let trashed_tasks = s
                .all(Kind::Task)
                .filter(|e| !e.fields.contains_key("deleted") && trashed_at(e).is_some())
                .count();
            assert_eq!(trashed_tasks, trashed, "{name} trashed tasks");
            assert_eq!(
                count(Kind::Checklist),
                db.checklist_items.len() + trashed_items,
                "{name} checklist items"
            );
        }
    }
}

// ─────────────────────────────── m0-first ───────────────────────────────

#[test]
fn m0_profiles_come_from_the_accounts() {
    let case = case("m0-first");
    let (_, migration, _) = import(&case);
    let pat = migration
        .data
        .users
        .iter()
        .find(|u| u.id == id(&identity(&case, "users.partner.id")))
        .unwrap();
    // The fork's member profile says "partner" with no colour (every MCP call
    // resets it, deviation profile-1); the account says Pat, orange.
    assert_eq!(
        (pat.name.as_str(), pat.color.as_deref()),
        ("Pat", Some("orange"))
    );
    assert_eq!(pat.username, "partner");
    assert_eq!(pat.sub, None);
    let hal = migration
        .data
        .users
        .iter()
        .find(|u| u.email == "helper@example.test")
        .unwrap();
    assert_eq!(hal.color, None);
}

#[test]
fn m0_roles_collapse_to_owner_and_member() {
    let case = case("m0-first");
    let (_, migration, _) = import(&case);
    let home = id(&identity(&case, "spaces.home.id"));
    let (info, _) = migration
        .data
        .spaces
        .iter()
        .find(|(i, _)| i.id == home)
        .unwrap();
    assert_eq!(info.name, "Home");
    let roles: BTreeMap<Id, Role> = info.members.iter().map(|m| (m.user, m.role)).collect();
    assert_eq!(roles[&id(&identity(&case, "users.owner.id"))], Role::Owner);
    for who in ["partner", "helper", "guest"] {
        assert_eq!(
            roles[&id(&identity(&case, &format!("users.{who}.id")))],
            Role::Member
        );
    }
    let converted = &migration.report.converted.roles;
    assert_eq!(converted["admin → member"], 1);
    assert_eq!(converted["viewer → member"], 1);
}

// ─────────────────────────────── m1-nesting ───────────────────────────────

#[test]
fn nesting_keeps_a_seven_level_tree() {
    let case = case("m1-nesting");
    let (_, migration, _) = import(&case);
    let s = Space::of(&migration.data, id(&identity(&case, "spaces.home.id")));
    let spikes = s.named(Kind::Project, "Spikes");
    assert_eq!(depth(&s, spikes), 7);
    let chain: Vec<(Kind, String)> =
        std::iter::successors(Some(spikes), |e| parent(e).map(|p| s.get(p)))
            .map(|e| (e.kind, e.title().unwrap().to_owned()))
            .collect();
    assert_eq!(
        chain,
        [
            (Kind::Project, "Spikes"),
            (Kind::Folder, "Gear"),
            (Kind::Project, "Running"),
            (Kind::Project, "Fitness"),
            (Kind::Folder, "Health"),
            (Kind::Folder, "Areas"),
            (Kind::Folder, "Life"),
        ]
        .map(|(k, t)| (k, t.to_owned()))
    );
    // The deleted folder's project was lifted to the folder's parent.
    assert_eq!(
        parent(s.named(Kind::Project, "Attic")),
        Some(s.named(Kind::Folder, "Life").id)
    );
    assert!(s.named_all(Kind::Folder, "Old stuff").is_empty());
    // Colours and the default assignee.
    let running = s.named(Kind::Project, "Running");
    assert!(
        matches!(running.get("color"), Field::Project(ProjectField::Color(Some(c))) if c == "#1a2b3c")
    );
    let fitness = s.named(Kind::Project, "Fitness");
    let owner = id(&identity(&case, "users.owner.id"));
    assert!(matches!(fitness.get("default_assignee"),
        Field::Project(ProjectField::DefaultAssignee(Some(u))) if *u == owner));
}

#[test]
fn nesting_trash_keeps_day_stash_and_checklist() {
    let case = case("m1-nesting");
    let today = script_today(&case);
    let (_, migration, _) = import(&case);
    let space = id(&identity(&case, "spaces.home.id"));
    let s = Space::of(&migration.data, space);

    let all = s.named(Kind::Task, "Trash me with everything");
    assert!(trashed_at(all).is_some());
    assert_eq!(day(all).map(|d| d.date), Some(today.add_days(1)));
    assert!(stash(all).is_some());
    assert_eq!(home(all).section, s.named(Kind::Section, "Later").id);
    assert_eq!(
        checklist_of(&s, all.id),
        [("One".to_owned(), false), ("Two".to_owned(), false)]
    );

    // A deleted project's tasks: trashed with a section that is gone, so
    // they go to the inbox (where the fork would restore them).
    for (title, scheduled, stashed) in [
        ("Try trail shoes", true, false),
        ("Return old pair", false, true),
    ] {
        let t = s.named(Kind::Task, title);
        assert!(trashed_at(t).is_some(), "{title}");
        assert_eq!(home(t).section, inbox_section_id(space), "{title}");
        assert_eq!(day(t).is_some(), scheduled, "{title}");
        assert_eq!(stash(t).is_some(), stashed, "{title}");
        assert!(
            migration
                .report
                .converted
                .rehomed
                .iter()
                .any(|r| r.title == title && r.trashed)
        );
    }
    assert_eq!(
        checklist_of(&s, s.named(Kind::Task, "Try trail shoes").id).len(),
        1
    );
    // Rehoming trashed tasks is expected, not a warning.
    assert!(
        migration.report.warnings.is_empty(),
        "{:?}",
        migration.report.warnings
    );
}

#[test]
fn nesting_recurring_templates_and_instances() {
    let case = case("m1-nesting");
    let today = script_today(&case);
    let (_, migration, _) = import(&case);
    let space = id(&identity(&case, "spaces.home.id"));
    let s = Space::of(&migration.data, space);

    let stretch = s.named(Kind::Template, "Stretch");
    assert_eq!(rule(stretch), "RRULE:FREQ=DAILY;INTERVAL=1");
    assert_eq!(template_date(stretch, "start"), today.add_days(-3));
    assert_eq!(template_date(stretch, "checkpoint"), today);
    // Its instance: the fork's deterministic id, the occurrence day, done.
    let instance = s.get(instance_id(space, stretch.id, today));
    assert_eq!(instance.title(), Some("Stretch"));
    assert_eq!(state(instance), TaskState::Done);
    assert_eq!(
        template_link(instance),
        Some(TemplateLink {
            template: stretch.id,
            date: today
        })
    );

    // The fork regenerated the trashed Meditate instance on restart: the
    // live task wins, the stale trash row is reported.
    let meditate = s.named(Kind::Template, "Meditate");
    let live = s.get(instance_id(space, meditate.id, today));
    assert_eq!(trashed_at(live), None);
    assert!(
        migration
            .report
            .skipped
            .stale_trash
            .iter()
            .any(|t| t.id == live.id.to_string())
    );

    // Sub-daily rules become daily. Neither generated an instance on its
    // checkpoint's day (no occurrence had passed yet), so the checkpoint
    // stays: IWillDo generates that day's occurrence, as the fork would have
    // later that day (`hand-made dumps` cover the day after). A time of day
    // is dropped.
    for title in ["Hydrate", "Freeform"] {
        let t = s.named(Kind::Template, title);
        assert_eq!(rule(t), "FREQ=DAILY;INTERVAL=1", "{title}");
        assert_eq!(template_date(t, "checkpoint"), today, "{title}");
    }
    let vitamins = s.named(Kind::Template, "Vitamins");
    assert_eq!(rule(vitamins), "FREQ=DAILY;INTERVAL=1");
    assert_eq!(template_date(vitamins, "checkpoint"), today);
    let changed: BTreeSet<&str> = migration
        .report
        .converted
        .rules
        .iter()
        .map(|r| r.title.as_str())
        .collect();
    assert_eq!(changed, BTreeSet::from(["Hydrate", "Freeform", "Vitamins"]));
    // Other rules are kept as written.
    assert_eq!(
        rule(s.named(Kind::Template, "Strength days")),
        "FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE,FR;UNTIL=20281231T000000Z"
    );
    assert_eq!(
        template_date(s.named(Kind::Template, "Pay rent"), "start"),
        today.add_days(-40)
    );
    assert_eq!(
        assignee(s.named(Kind::Template, "Birthday card")),
        Assignee::Anyone
    );
    // A template next to tasks, converted from one, keeps its section.
    assert_eq!(
        home(s.named(Kind::Template, "Buy gels")).section,
        s.named(Kind::Section, "Races").id
    );
}

#[test]
fn nesting_deleted_space_is_skipped() {
    let case = case("m1-nesting");
    let (_, migration, _) = import(&case);
    let studio = identity(&case, "spaces.studio.id");
    assert!(
        migration
            .data
            .spaces
            .iter()
            .all(|(i, _)| i.id != id(&studio))
    );
    let skipped = &migration.report.skipped.deleted_spaces;
    assert_eq!(skipped.len(), 1);
    assert_eq!(
        (skipped[0].id.as_str(), skipped[0].tasks),
        (studio.as_str(), 1)
    );
}

#[test]
fn nesting_archive_holds_notes_comments_and_times() {
    let case = case("m1-nesting");
    let (dump, migration, _) = import(&case);
    let space = identity(&case, "spaces.home.id");
    let db = dump.space(&space).unwrap();
    let a = &migration.archive;
    let text = |p: &str| String::from_utf8(a.bytes(p).unwrap()).unwrap();
    let fitness = db.projects.iter().find(|p| p.title == "Fitness").unwrap();
    let notes = text(&format!("spaces/{space}/notes/{}.md", fitness.id));
    assert!(notes.contains("### Gym notes") && notes.contains("Squat 3x5, then **deadlift**"));
    assert!(notes.contains("### Old idea") && notes.contains("· trashed "));
    let routines = db.projects.iter().find(|p| p.title == "Routines").unwrap();
    assert!(text(&format!("spaces/{space}/notes/{}.md", routines.id)).contains("### Journal"));
    assert_eq!(
        (
            migration.report.archived.notes,
            migration.report.archived.trashed_notes
        ),
        (2, 1)
    );

    // The trashed note keeps its comment; the template's comment too.
    let old_note = db
        .trashed
        .iter()
        .find_map(|t| match t.snapshot().unwrap() {
            TrashSnapshot::Note(n) => Some(n.note.id.clone()),
            TrashSnapshot::Task(_) => None,
        })
        .unwrap();
    assert!(
        text(&format!("spaces/{space}/comments/{old_note}.md")).contains("Still worth keeping?")
    );

    let times = text(&format!("spaces/{space}/times.csv"));
    for needle in [
        "Inbox overdue,Inbox,Inbox,",
        ",21:00,",
        "Label boxes,Attic,Boxes,",
        ",11:45,",
        "trashed task,",
        ",08:15,20,",
        "template,",
        ",07:00,15,RRULE:FREQ=DAILY;INTERVAL=1",
        "Pay rent,Routines,Seasonal,,,5,",
        "Book a physio,Fitness,Plan,",
    ] {
        assert!(
            times.contains(needle),
            "times.csv lacks {needle:?}:\n{times}"
        );
    }
}

// ─────────────────────────────── m1-shared ───────────────────────────────

#[test]
fn shared_members_leavers_and_transferred_ownership() {
    let case = case("m1-shared");
    let (_, migration, _) = import(&case);
    let user = |k: &str| id(&identity(&case, &format!("users.{k}.id")));
    let space = |k: &str| {
        migration
            .data
            .spaces
            .iter()
            .find(|(i, _)| i.id == id(&identity(&case, &format!("spaces.{k}.id"))))
            .map(|(i, _)| i)
            .unwrap()
    };
    let home = space("home");
    let roles: BTreeMap<Id, Role> = home.members.iter().map(|m| (m.user, m.role)).collect();
    assert_eq!(
        roles,
        BTreeMap::from([
            (user("owner"), Role::Owner),
            (user("partner"), Role::Member),
            (user("helper"), Role::Member),
        ])
    );
    // The guest left but stays a user: their name still resolves.
    assert!(migration.data.users.iter().any(|u| u.id == user("guest")));

    let studio = space("studio");
    assert_eq!(studio.name, "Shared studio");
    let roles: BTreeMap<Id, Role> = studio.members.iter().map(|m| (m.user, m.role)).collect();
    assert_eq!(
        roles,
        BTreeMap::from([
            (user("owner"), Role::Owner),
            (user("partner"), Role::Member)
        ])
    );
    let converted = &migration.report.converted.roles;
    assert_eq!(converted["admin → member"], 2);
    assert_eq!(converted["editor → member"], 1);

    let names: BTreeMap<&str, (&str, Option<&str>)> = migration
        .data
        .users
        .iter()
        .map(|u| (u.email.as_str(), (u.name.as_str(), u.color.as_deref())))
        .collect();
    assert_eq!(names["owner@example.test"], ("Olive O.", Some("pink")));
    assert_eq!(names["helper@example.test"], ("Hal", Some("yellow")));
    assert_eq!(names["guest@example.test"], ("Gus", Some("purple")));
}

#[test]
fn shared_agents_carry_their_token_hashes() {
    let case = case("m1-shared");
    let (dump, migration, _) = import(&case);
    let agents: BTreeMap<&str, _> = migration
        .data
        .agents
        .iter()
        .map(|(a, t)| (a.name.as_str(), (a, t)))
        .collect();
    assert_eq!(agents.len(), 6);
    for name in ["Claude", "Codex", "Claude Desktop", "Helper bot"] {
        let (a, hashes) = agents[name];
        assert!(!a.revoked, "{name}");
        let expected: Vec<_> = dump
            .main
            .tokens
            .iter()
            .filter(|t| t.agent_id.as_deref() == Some(a.id.to_string().as_str()))
            .map(|t| token_hash(&t.id))
            .collect();
        assert_eq!(expected.len(), 1, "{name}");
        assert_eq!(hashes, &expected, "{name}");
    }
    for name in ["Retired bot", "Old script"] {
        let (a, hashes) = agents[name];
        assert!(a.revoked && hashes.is_empty(), "{name}");
    }
    assert_eq!(migration.report.imported.agent_tokens, 4);

    // Plain API tokens (sessions and createToken) don't carry over.
    let plain: BTreeMap<&str, usize> = migration
        .report
        .skipped
        .plain_tokens
        .iter()
        .map(|t| (t.email.as_str(), t.tokens))
        .collect();
    assert_eq!(
        plain,
        BTreeMap::from([
            ("owner@example.test", 2),
            ("partner@example.test", 1),
            ("helper@example.test", 2),
            ("guest@example.test", 1),
        ])
    );
    let invites: BTreeSet<&str> = migration
        .report
        .skipped
        .invites
        .iter()
        .map(|i| i.email.as_str())
        .collect();
    assert_eq!(
        invites,
        BTreeSet::from(["pending@example.test", "later@example.test"])
    );
    assert_eq!(
        migration
            .report
            .skipped
            .tables
            .get("main.space_public_links"),
        Some(&1)
    );
    assert_eq!(migration.report.skipped.preset_backgrounds, 2);
}

#[test]
fn shared_assignees_and_creators() {
    let case = case("m1-shared");
    let (_, migration, _) = import(&case);
    let s = Space::of(&migration.data, id(&identity(&case, "spaces.home.id")));
    let user = |k: &str| id(&identity(&case, &format!("users.{k}.id")));
    let agent = |k: &str| id(&identity(&case, &format!("users.{k}.agent.id")));
    let assigned = |t: &str| assignee(s.named(Kind::Task, t));
    assert_eq!(assigned("Eggs"), Assignee::User(user("partner")));
    assert_eq!(assigned("Bread"), Assignee::Anyone);
    // Unset when first scheduled: the project's default (partner, owner).
    assert_eq!(assigned("Coffee beans"), Assignee::User(user("partner")));
    assert_eq!(assigned("Apples"), Assignee::User(user("partner")));
    assert_eq!(assigned("Oil the hinges"), Assignee::User(user("owner")));
    assert_eq!(assigned("Fix the fence"), Assignee::User(user("helper")));
    // Assigned to the guest, who left afterwards.
    assert_eq!(assigned("Hang shelves"), Assignee::User(user("guest")));
    assert_eq!(assigned("Pick up parcel"), Assignee::User(user("owner")));
    assert_eq!(
        assignee(s.named(Kind::Template, "Check smoke alarms")),
        Assignee::User(user("helper"))
    );

    let by = |t: &str| created_by(s.named(Kind::Task, t));
    assert_eq!(
        by("Eggs"),
        Creator {
            user: Some(user("owner")),
            agent: Some(agent("owner"))
        }
    );
    assert_eq!(
        by("Milk"),
        Creator {
            user: Some(user("partner")),
            agent: Some(agent("partner"))
        }
    );
    assert_eq!(
        by("Apples"),
        Creator {
            user: Some(user("helper")),
            agent: None
        }
    );
    // The description keeps its attachment reference as written.
    let Field::Task(TaskField::Description(d)) =
        s.named(Kind::Task, "Fix the fence").get("description")
    else {
        unreachable!()
    };
    assert!(d.contains("](wbd-attachment:"));
}

#[test]
fn shared_archive_indexes_files_maps_and_threads() {
    let case = case("m1-shared");
    let (dump, migration, _) = import(&case);
    let space = identity(&case, "spaces.home.id");
    let db = dump.space(&space).unwrap();
    let a = &migration.archive;
    let text = |p: &str| String::from_utf8(a.bytes(p).unwrap()).unwrap();
    let r = &migration.report.archived;
    assert_eq!(r.attachments, 6);
    assert!(
        r.attachment_problems.is_empty(),
        "{:?}",
        r.attachment_problems
    );
    assert_eq!(
        r.attachment_bytes,
        db.cut
            .attachments
            .iter()
            .map(|a| a.size as u64)
            .sum::<u64>()
    );

    let index = text(&format!("spaces/{space}/attachments/index.csv"));
    let rows: Vec<Vec<&str>> = index
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect())
        .collect();
    let links = |name: &str| -> BTreeSet<(String, String)> {
        rows.iter()
            .filter(|r| r[1] == name)
            .map(|r| (r[7].to_owned(), r[10].to_owned()))
            .collect()
    };
    let set = |v: &[(&str, &str)]| -> BTreeSet<(String, String)> {
        v.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    assert_eq!(
        links("receipt.txt"),
        set(&[("item", "Eggs"), ("item", "Apples")])
    );
    assert_eq!(
        links("fence.svg"),
        set(&[("cover", "Fix the fence"), ("item", "Fix the fence")])
    );
    assert_eq!(
        links("floor plan.svg"),
        set(&[
            ("item", "Paint the shed"),
            ("item", "Fix the fence"),
            ("markdown", "Fix the fence")
        ])
    );
    assert_eq!(links("library.txt"), set(&[("none", "")]));
    assert_eq!(links("tram.txt"), set(&[("item", "Lisbon")]));
    for row in &rows {
        assert_eq!(row.last(), Some(&"ok"), "{row:?}");
        let file = format!("spaces/{space}/attachments/{}", row[11]);
        let original = std::fs::read(case.join("attachments").join(&space).join(row[0])).unwrap();
        assert_eq!(a.bytes(&file).unwrap(), original);
    }

    let map = &db.cut.mindmaps[0];
    let opml = text(&format!("spaces/{space}/mindmaps/{}.opml", map.id));
    for needle in [
        "<outline text=\"Trip map\"",
        "_kind=\"centre\"",
        "<outline text=\"Places\"",
        "<outline text=\"Lisbon\"",
        "_note=\"Tram **28**\"",
        "_collapsed=\"true\"",
        "<outline text=\"Pick up parcel\"",
        "_kind=\"task\"",
        "<outline text=\"Paint the shed\"",
        "_kind=\"note\"",
        "<outline text=\"Loose thought\"",
        "_floating=\"true\" _x=\"300\" _y=\"-120\"",
    ] {
        assert!(opml.contains(needle), "OPML lacks {needle:?}:\n{opml}");
    }
    // Lisbon sits under Places.
    let places = opml.find("text=\"Places\"").unwrap();
    let lisbon = opml.find("text=\"Lisbon\"").unwrap();
    let close = opml[places..].find("</outline>").unwrap() + places;
    assert!(places < lisbon && lisbon < close);

    let eggs = db.tasks.iter().find(|t| t.title == "Eggs").unwrap();
    let thread = text(&format!("spaces/{space}/comments/{}.md", eggs.id));
    let top = thread.find("Free range please").unwrap();
    let reply = thread
        .find("### ↳ Pat <partner@example.test> via Codex")
        .unwrap();
    assert!(top < reply && thread.contains("Got a **dozen**"));
    let tpl = db
        .templates
        .iter()
        .find(|t| t.title == "Check smoke alarms")
        .unwrap();
    assert!(text(&format!("spaces/{space}/comments/{}.md", tpl.id)).contains(" · edited "));
    assert_eq!(migration.report.archived.comments, 5);
}
