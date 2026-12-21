//! The importer on hand-made HyperDB dumps: the shapes the fork's own server
//! can't be made to write on demand (legacy storage, OIDC subjects, deleted
//! instances in the window, broken references, oversized text) and the
//! dumps it refuses.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use iwilldo_domain::ids::{inbox_project_id, inbox_section_id, instance_id};
use iwilldo_domain::{Field, Id, LocalDate, TaskField, TemplateField};
use iwilldo_migrate::import::DEFAULT_IMPORT_NODE;
use iwilldo_migrate::legacy::identity_v2;
use iwilldo_migrate::{ImportOptions, Migration, WbdDump, migrate};
use iwilldo_sync::Change;
use rusqlite::Connection;
use serde_json::{Value, json};

const SPACE: &str = "0190f5a4-0000-7000-8000-000000000001";
const OWNER: &str = "0190f5a4-0000-7000-8000-0000000000a1";
const OTHER: &str = "0190f5a4-0000-7000-8000-0000000000a2";
const TEMPLATE: &str = "0190f5a4-0000-7000-8000-0000000000c1";
/// 2026-12-20 00:00 UTC.
const DAY0: i64 = 1_797_724_800_000;
const HOUR: i64 = 3_600_000;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "iwilldo-migrate-edge-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("db")).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Tables = Vec<(&'static str, Vec<Value>)>;

fn write_db(path: &Path, tables: &Tables) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE _hyperdb_schema_metadata (table_name TEXT PRIMARY KEY, signature TEXT NOT NULL, verified_schema_version INTEGER NOT NULL);",
    )
    .unwrap();
    for (table, rows) in tables {
        conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS {table} (id TEXT PRIMARY KEY, data TEXT NOT NULL);"
        ))
        .unwrap();
        for row in rows {
            conn.execute(
                &format!("INSERT INTO {table} (id, data) VALUES (?1, ?2)"),
                (row["id"].as_str().unwrap(), row.to_string()),
            )
            .unwrap();
        }
    }
}

fn space_id() -> Id {
    SPACE.parse().unwrap()
}

fn inbox() -> String {
    inbox_project_id(space_id()).to_string()
}

fn inbox_section() -> String {
    inbox_section_id(space_id()).to_string()
}

fn user(id: &str, email: &str, extra: Value) -> Value {
    let mut u = json!({ "id": id, "email": email, "createdAt": "2026-12-01T00:00:00.000Z",
                        "updatedAt": "2026-12-01T00:00:00.000Z" });
    u.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    u
}

fn task(id: &str, title: &str, extra: Value) -> Value {
    let mut t = json!({
        "type": "task", "id": id, "title": title, "state": "todo",
        "projectSectionId": inbox_section(), "orderToken": "a1", "lastToggledAt": DAY0,
        "createdAt": DAY0, "templateId": null, "templateDate": null,
    });
    t.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    t
}

fn markers() -> Vec<Value> {
    [
        "project-section-storage-v1",
        "entry-storage-v1",
        "entry-identity-v2",
    ]
    .iter()
    .map(|m| json!({ "id": m, "appliedAt": 1 }))
    .collect()
}

/// A one-space dump: `main` and `space` tables are added to the minimal
/// valid ones (an owner, the registry, the inbox and its section).
fn dump(main: Tables, space: Tables) -> TempDir {
    let dir = TempDir::new();
    let mut main_tables: Tables = vec![
        ("users", vec![user(OWNER, "owner@example.test", json!({}))]),
        (
            "dbs",
            vec![json!({ "id": SPACE, "type": "space", "userId": OWNER })],
        ),
        (
            "space_members",
            vec![
                json!({ "id": format!("{SPACE}:{OWNER}"), "spaceId": SPACE, "userId": OWNER,
                         "role": "owner", "createdAt": 1 }),
            ],
        ),
    ];
    merge(&mut main_tables, main);
    write_db(&dir.0.join("db/main-main.sqlite"), &main_tables);
    write_db(
        &dir.0.join(format!("db/user-{OWNER}.sqlite")),
        &vec![(
            "spaces",
            vec![json!({ "id": SPACE, "type": "space", "name": "Home",
                         "createdAt": "2026-12-01T00:00:00.000Z", "updatedAt": "2026-12-01T00:00:00.000Z" })],
        )],
    );
    let mut space_tables: Tables = vec![
        (
            "projects",
            vec![
                json!({ "type": "project", "id": inbox(), "title": "Inbox", "icon": "",
                         "isInbox": true, "orderToken": "a0", "createdAt": 1 }),
            ],
        ),
        (
            "project_sections",
            vec![
                json!({ "type": "projectSection", "id": inbox_section(), "title": "Inbox",
                         "projectId": inbox(), "orderToken": "a0", "createdAt": 1 }),
            ],
        ),
    ];
    merge(&mut space_tables, space);
    write_db(
        &dir.0.join(format!("db/space-{SPACE}.sqlite")),
        &space_tables,
    );
    dir
}

/// Adds `extra`'s rows to `base`, table by table (`None` rows replace).
fn merge(base: &mut Tables, extra: Tables) {
    for (table, rows) in extra {
        match base.iter_mut().find(|(t, _)| *t == table) {
            Some((_, existing)) => {
                for row in rows {
                    let id = row["id"].clone();
                    existing.retain(|r| r["id"] != id);
                    existing.push(row);
                }
            }
            None => base.push((table, rows)),
        }
    }
}

fn opts() -> ImportOptions {
    ImportOptions {
        now_ms: DAY0 + 9 * HOUR,
        node: DEFAULT_IMPORT_NODE,
        tz: chrono_tz::UTC,
    }
}

fn run(dir: &TempDir, opts: &ImportOptions) -> (WbdDump, Migration) {
    let dump = WbdDump::open(&dir.0).expect("opens");
    let m = migrate(&dump, opts).unwrap_or_else(|e| panic!("{e}"));
    (dump, m)
}

fn changes(m: &Migration) -> &[Change] {
    &m.data.spaces[0].1
}

fn field(m: &Migration, id: &str, name: &str) -> Option<Field> {
    let id: Id = id.parse().unwrap();
    changes(m)
        .iter()
        .find(|c| c.id == id && c.field.key().name == name)
        .map(|c| c.field.clone())
}

#[test]
fn legacy_space_files_are_migrated_as_the_fork_would() {
    // A space file from before sections were renamed and entries had their
    // own ids: no migration markers at all.
    let category = "0190f5a4-0000-7000-8000-0000000000d1";
    let t = "0190f5a4-0000-7000-8000-0000000000e1";
    let dir = dump(
        vec![],
        vec![
            (
                "project_categories",
                vec![
                    json!({ "type": "projectCategory", "id": category, "title": "Old",
                             "projectId": inbox(), "orderToken": "a5", "createdAt": 2 }),
                ],
            ),
            (
                "tasks",
                vec![{
                    let mut v = task(t, "Legacy", json!({ "projectCategoryId": category }));
                    v.as_object_mut().unwrap().remove("projectSectionId");
                    v
                }],
            ),
            (
                "daily_lists",
                vec![
                    json!({ "type": "dailyList", "id": Id::v5(space_id(), "dailyList", "2026-12-21").to_string(), "date": "2026-12-21" }),
                ],
            ),
            (
                "task_projections",
                vec![json!({ "type": "projection", "id": t, "orderToken": "a3",
                             "dailyListId": Id::v5(space_id(), "dailyList", "2026-12-21").to_string(), "createdAt": 3 })],
            ),
            (
                "stash_projections",
                vec![
                    json!({ "type": "stashProjection", "id": t, "orderToken": "a4", "createdAt": 3 }),
                ],
            ),
        ],
    );
    let (dump, m) = run(&dir, &opts());
    let space = &dump.spaces[0];
    assert_eq!(
        space.legacy.migrations,
        [
            "project-section-storage-v1",
            "entry-storage-v1",
            "entry-identity-v2"
        ]
    );
    assert_eq!(
        space.daily_entries[0].id,
        identity_v2(SPACE, "dailyEntry", t)
    );
    assert_eq!(space.daily_entries[0].task_id, t);
    assert_eq!(
        space.stash_entries[0].id,
        identity_v2(SPACE, "stashEntry", t)
    );
    // The reader still counts rows as stored.
    assert_eq!(
        dump.rows_read()[&format!("space-{SPACE}.sqlite")]["daily_entries"],
        0
    );

    let Some(Field::Task(TaskField::Home(home))) = field(&m, t, "home") else {
        panic!()
    };
    assert_eq!(home.section.to_string(), category);
    let Some(Field::Task(TaskField::Day(Some(day)))) = field(&m, t, "day") else {
        panic!()
    };
    assert_eq!(
        (day.date.to_string(), day.key.as_str()),
        ("2026-12-21".into(), "a3")
    );
    assert_eq!(
        field(&m, t, "stash"),
        Some(Field::Task(TaskField::Stash(Some("a4".into()))))
    );
    assert_eq!(m.report.converted.legacy_migrations.len(), 1);
}

#[test]
fn migrated_space_files_ignore_their_stale_legacy_rows() {
    // The fork leaves legacy tables behind after migrating; a category
    // deleted since must not come back.
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            (
                "project_categories",
                vec![
                    json!({ "type": "projectCategory", "id": "0190f5a4-0000-7000-8000-0000000000d1",
                             "title": "Deleted since", "projectId": inbox(), "orderToken": "a5", "createdAt": 2 }),
                ],
            ),
        ],
    );
    let (dump, m) = run(&dir, &opts());
    assert!(dump.spaces[0].legacy.is_empty());
    assert_eq!(m.report.imported.entities.sections, 1);
    assert!(m.report.converted.legacy_migrations.is_empty());
}

#[test]
fn users_map_by_oidc_subject_then_email() {
    let third = "0190f5a4-0000-7000-8000-0000000000a3";
    let dir = dump(
        vec![(
            "users",
            vec![
                user(
                    OWNER,
                    "Owner@Example.test",
                    json!({ "googleSubject": "sub-1", "displayName": "Olive" }),
                ),
                user(
                    OTHER,
                    "other@example.test",
                    json!({ "googleSubject": "sub-1" }),
                ),
                user(third, "third@example.test", json!({ "color": "navy" })),
            ],
        )],
        vec![("space_migrations", markers())],
    );
    let (_, m) = run(&dir, &opts());
    let by_email = |e: &str| m.data.users.iter().find(|u| u.email == e).unwrap();
    let owner = by_email("Owner@Example.test");
    assert_eq!(
        (owner.sub.as_deref(), owner.name.as_str()),
        (Some("sub-1"), "Olive")
    );
    assert_eq!(owner.username, "Owner");
    // A second account with the same subject can't hold it too: it binds by
    // email at first sign-in instead, and the report says so.
    let other = by_email("other@example.test");
    assert_eq!((other.sub.as_deref(), other.name.as_str()), (None, "other"));
    assert!(
        m.report
            .warnings
            .iter()
            .any(|w| w.contains("same OIDC subject"))
    );
    // A colour the fork never accepted is dropped, with a warning.
    assert_eq!(by_email("third@example.test").color, None);
    assert_eq!(m.report.imported.users_with_subject, 1);
}

/// Review M1 #7: every imported user got their email's local part as a
/// placeholder username, so `alice@a` and `alice@b` were both `alice` and
/// the admin CLI could resolve `alice` to either. Placeholders are unique:
/// the first user (by id) keeps the local part, the others get the first
/// free `-2`, `-3`, … that no other user's local part already is.
#[test]
fn placeholder_usernames_are_unique() {
    let (a, b, c, d) = (
        "0190f5a4-0000-7000-8000-0000000000b1",
        "0190f5a4-0000-7000-8000-0000000000b2",
        "0190f5a4-0000-7000-8000-0000000000b3",
        "0190f5a4-0000-7000-8000-0000000000b4",
    );
    let dir = dump(
        vec![(
            "users",
            vec![
                user(c, "alice-2@c.test", json!({})),
                user(b, "alice@b.test", json!({})),
                user(a, "alice@a.test", json!({})),
                user(d, "Alice@d.test", json!({})),
            ],
        )],
        vec![("space_migrations", markers())],
    );
    let (_, m) = run(&dir, &opts());
    let by_email = |e: &str| {
        m.data
            .users
            .iter()
            .find(|u| u.email == e)
            .unwrap()
            .username
            .clone()
    };
    assert_eq!(by_email("alice@a.test"), "alice");
    assert_eq!(by_email("alice@b.test"), "alice-3");
    assert_eq!(by_email("alice-2@c.test"), "alice-2");
    // Usernames are exact (Authentik's are case-sensitive), so `Alice` is
    // already distinct.
    assert_eq!(by_email("Alice@d.test"), "Alice");
    let mut names: Vec<&str> = m.data.users.iter().map(|u| u.username.as_str()).collect();
    names.sort_unstable();
    let len = names.len();
    names.dedup();
    assert_eq!(names.len(), len, "{names:?}");
    assert!(m.report.warnings.is_empty(), "{:?}", m.report.warnings);
}

/// Review M1 #9: archive paths took a comment's `parentId` and a mindmap's
/// id from the dump as written (free strings in the fork's schema), so a
/// crafted id wrote outside the archive directory. A dump id becomes a path
/// component only when it is a UUID; anything else is sanitised and listed
/// in the report, and `write_to` refuses any path that could leave its
/// directory.
#[test]
fn archive_paths_never_leave_the_archive() {
    let escape = "../../../../escaped";
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            (
                "comments",
                vec![
                    json!({ "type": "comment", "id": "0190f5a4-0000-7000-8000-0000000000d1",
                             "parentType": "task", "parentId": escape, "content": "hi",
                             "createdAt": DAY0 }),
                ],
            ),
            (
                "mindmaps",
                vec![
                    json!({ "type": "mindmap", "id": "../../../../map", "title": "Map",
                             "orderToken": "a0", "createdAt": DAY0 }),
                ],
            ),
        ],
    );
    let (_, m) = run(&dir, &opts());
    for path in m.archive.files.keys() {
        assert!(
            std::path::Path::new(path)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
            "{path}"
        );
        assert!(!path.contains(".."), "{path}");
    }
    let comments: Vec<&String> = m
        .archive
        .files
        .keys()
        .filter(|p| p.contains("/comments/"))
        .collect();
    let mindmaps: Vec<&String> = m
        .archive
        .files
        .keys()
        .filter(|p| p.contains("/mindmaps/"))
        .collect();
    assert_eq!(
        (comments.len(), mindmaps.len()),
        (1, 1),
        "{:?}",
        m.archive.files.keys()
    );
    for raw in [escape, "../../../../map"] {
        assert!(
            m.report
                .warnings
                .iter()
                .any(|w| w.contains(raw) && w.contains("not a UUID")),
            "{raw}: {:?}",
            m.report.warnings
        );
    }
    let target = dir.0.join("archive");
    m.archive.write_to(&target).unwrap();
    assert!(!dir.0.join("escaped.md").exists());
    assert!(!dir.0.join("map.opml").exists());
    assert!(target.join(comments[0]).exists());

    // `write_to` itself refuses a path that leaves its directory, before
    // writing anything.
    let mut crafted = iwilldo_migrate::archive::Archive::default();
    crafted.files.insert(
        "a/ok.md".into(),
        iwilldo_migrate::archive::ArchiveFile::Text("fine".into()),
    );
    crafted.files.insert(
        "b/../../../escaped-too.md".into(),
        iwilldo_migrate::archive::ArchiveFile::Text("no".into()),
    );
    let target = dir.0.join("archive-2");
    assert!(crafted.write_to(&target).is_err());
    assert!(!dir.0.join("escaped-too.md").exists());
    assert!(!target.join("a/ok.md").exists());
    let mut rooted = iwilldo_migrate::archive::Archive::default();
    rooted.files.insert(
        "/tmp/rooted.md".into(),
        iwilldo_migrate::archive::ArchiveFile::Text("no".into()),
    );
    assert!(rooted.write_to(&dir.0.join("archive-3")).is_err());
}

#[test]
fn instances_deleted_for_good_inside_the_window_get_tombstones() {
    let today = LocalDate::from_utc_ms(DAY0).unwrap();
    let template = json!({
        "type": "template", "id": TEMPLATE, "title": "Daily", "orderToken": "a2",
        "repeatRule": "FREQ=DAILY;INTERVAL=1", "repeatRuleDtStart": DAY0 - 30 * 24 * HOUR,
        "createdAt": DAY0 - 30 * 24 * HOUR, "lastGeneratedAt": DAY0 - 2 * 24 * HOUR,
        "projectSectionId": inbox_section(),
    });
    let gone = instance_id(space_id(), TEMPLATE.parse().unwrap(), today.add_days(-1));
    let long_gone = instance_id(space_id(), TEMPLATE.parse().unwrap(), today.add_days(-20));
    let deleted = |id: Id| {
        json!({ "id": format!("tasks:{id}"), "entityId": id.to_string(), "tableName": "tasks",
                "createdAt": "x", "updatedAt": "x", "deletedAt": "0001797724800000-00000000-c",
                "clientId": "c", "changes": {} })
    };
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            ("task_templates", vec![template]),
            ("changes", vec![deleted(gone), deleted(long_gone)]),
        ],
    );
    let (_, m) = run(&dir, &opts());
    let tombstones: Vec<Id> = changes(&m)
        .iter()
        .filter(|c| c.field == Field::Task(TaskField::Deleted(true)))
        .map(|c| c.id)
        .collect();
    // Yesterday's instance is inside the window the first run scans (from
    // the checkpoint two days ago); the one 20 days back is not.
    assert_eq!(tombstones, [gone]);
    assert_eq!(m.report.imported.entities.instance_tombstones, 1);
}

#[test]
fn sub_daily_instances_take_their_local_date() {
    let hourly = json!({
        "type": "template", "id": TEMPLATE, "title": "Hourly", "orderToken": "a2",
        "repeatRule": "FREQ=HOURLY;INTERVAL=1", "repeatRuleDtStart": DAY0, "createdAt": DAY0,
        "lastGeneratedAt": DAY0 + 23 * HOUR + 1_800_000, "projectSectionId": inbox_section(),
    });
    // 23:30 UTC on the 20th is 01:30 on the 21st in Jerusalem.
    let instance = "0190f5a4-0000-7000-8000-0000000000e2";
    let at = DAY0 + 23 * HOUR + 1_800_000;
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            ("task_templates", vec![hourly]),
            (
                "tasks",
                vec![task(
                    instance,
                    "Hourly",
                    json!({ "templateId": TEMPLATE, "templateDate": at, "createdAt": at, "lastToggledAt": at }),
                )],
            ),
        ],
    );
    let link = |tz: chrono_tz::Tz| {
        let (_, m) = run(&dir, &ImportOptions { tz, ..opts() });
        let Some(Field::Task(TaskField::Template(Some(link)))) = field(&m, instance, "template")
        else {
            panic!()
        };
        let Some(Field::Template(TemplateField::Checkpoint(checkpoint))) =
            field(&m, TEMPLATE, "checkpoint")
        else {
            panic!()
        };
        (link.date.to_string(), checkpoint.to_string())
    };
    assert_eq!(
        link(chrono_tz::UTC),
        ("2026-12-20".into(), "2026-12-21".into())
    );
    assert_eq!(
        link(chrono_tz::Asia::Jerusalem),
        ("2026-12-21".into(), "2026-12-22".into())
    );
}

/// Review M1 #8: a rule of several lines whose first line holds `FREQ` last
/// (or alone) was read as one line, so `FREQ` took the rest of the text as
/// its value and the rule was classed sub-daily. rrule.js (the fork's
/// `RRule.parseString`) splits the lines, merges the first two (the second
/// overriding the first key by key) and takes `FREQ` from the merge.
#[test]
fn multi_line_rules_are_read_as_rrule_js_reads_them() {
    use iwilldo_migrate::import::normalise_rule;
    let daily_or_coarser = [
        // The second line overrides FREQ and adds its keys.
        (
            "RRULE:BYDAY=MO;FREQ=WEEKLY\nEXRULE:FREQ=MONTHLY;BYMONTHDAY=1",
            "FREQ=MONTHLY;BYDAY=MO;BYMONTHDAY=1",
        ),
        (
            "RRULE:FREQ=WEEKLY\nEXRULE:FREQ=WEEKLY;BYDAY=TU",
            "FREQ=WEEKLY;BYDAY=TU",
        ),
        (
            "FREQ=DAILY\nRRULE:FREQ=WEEKLY;INTERVAL=2",
            "FREQ=WEEKLY;INTERVAL=2",
        ),
        // Only the first two lines count (the third is parsed, not used).
        (
            "RRULE:FREQ=WEEKLY\nRRULE:FREQ=MONTHLY\nRRULE:FREQ=HOURLY",
            "FREQ=MONTHLY",
        ),
        // A DTSTART line takes one of the two places.
        (
            "DTSTART:20260101T000000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO\nEXRULE:FREQ=HOURLY",
            "RRULE:FREQ=WEEKLY;BYDAY=MO",
        ),
    ];
    for (rule, expected) in daily_or_coarser {
        let n = normalise_rule(rule);
        assert!(!n.sub_daily, "{rule:?} → {n:?}");
        assert_eq!(n.rule, expected, "{rule:?}");
        let reason = n.reason.unwrap_or_default();
        assert!(!reason.contains("sub-daily"), "{rule:?}: {reason}");
        assert!(
            iwilldo_domain::recurrence::validate_rule(&n.rule).is_ok(),
            "{n:?}"
        );
    }
    // The merge decides sub-daily, as in the fork.
    let n = normalise_rule("RRULE:FREQ=WEEKLY;BYDAY=MO\nEXRULE:FREQ=HOURLY");
    assert!(n.sub_daily, "{n:?}");
    // A line rrule.js refuses (EXDATE, RDATE, an unknown property) made the
    // fork throw: not sub-daily (no date shift), every day instead (rec-4b).
    for rule in [
        "RRULE:FREQ=WEEKLY;BYDAY=MO\nEXDATE:20260105T000000Z",
        "RRULE:FREQ=WEEKLY;BYDAY=MO\nRDATE:20260105T000000Z",
    ] {
        let n = normalise_rule(rule);
        assert_eq!(n.rule, "FREQ=DAILY;INTERVAL=1", "{rule:?}");
        assert!(!n.sub_daily, "{rule:?}");
        assert!(n.reason.unwrap().contains("rec-4b"), "{rule:?}");
    }

    // An instance's occurrence date doesn't move a day west of UTC.
    let weekly = json!({
        "type": "template", "id": TEMPLATE, "title": "Weekly", "orderToken": "a2",
        "repeatRule": "RRULE:BYDAY=SU;FREQ=WEEKLY\nEXRULE:FREQ=WEEKLY;BYDAY=SU",
        "repeatRuleDtStart": DAY0, "createdAt": DAY0, "lastGeneratedAt": DAY0,
        "projectSectionId": inbox_section(),
    });
    // The fork's id and date of the 2026-12-20 occurrence: its abstract UTC
    // midnight.
    let instance = instance_id(
        space_id(),
        TEMPLATE.parse().unwrap(),
        LocalDate::from_utc_ms(DAY0).unwrap(),
    );
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            ("task_templates", vec![weekly]),
            (
                "tasks",
                vec![task(
                    &instance.to_string(),
                    "Weekly",
                    json!({ "templateId": TEMPLATE, "templateDate": DAY0 }),
                )],
            ),
        ],
    );
    for tz in [
        chrono_tz::UTC,
        chrono_tz::America::New_York,
        chrono_tz::Pacific::Honolulu,
    ] {
        let (_, m) = run(&dir, &ImportOptions { tz, ..opts() });
        let Some(Field::Task(TaskField::Template(Some(link)))) =
            field(&m, &instance.to_string(), "template")
        else {
            panic!("{tz}: no template link")
        };
        assert_eq!(link.date.to_string(), "2026-12-20", "{tz}");
        assert!(
            m.report
                .converted
                .rules
                .iter()
                .all(|r| !r.reason.contains("sub-daily")),
            "{tz}: {:?}",
            m.report.converted.rules
        );
    }
}

#[test]
fn dangling_references_are_repaired_and_reported() {
    let missing = "0190f5a4-0000-7000-8000-0000000000ff";
    let orphan_task = "0190f5a4-0000-7000-8000-0000000000e3";
    let scheduled = "0190f5a4-0000-7000-8000-0000000000e4";
    let lost_list = Id::v5(space_id(), "dailyList", "2027-01-05").to_string();
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            (
                "projects",
                vec![
                    json!({ "type": "project", "id": "0190f5a4-0000-7000-8000-0000000000b1",
                             "title": "Lost child", "icon": "", "isInbox": false, "parentId": missing,
                             "color": "navy", "orderToken": "a1", "createdAt": 1 }),
                ],
            ),
            (
                "tasks",
                vec![
                    task(
                        orphan_task,
                        "Nowhere",
                        json!({ "projectSectionId": missing, "assignee": missing }),
                    ),
                    task(scheduled, "Scheduled", json!({})),
                ],
            ),
            (
                "daily_entries",
                vec![
                    json!({ "type": "dailyEntry", "id": "0190f5a4-0000-7000-8000-0000000000f1",
                            "taskId": scheduled, "orderToken": "a1", "dailyListId": lost_list, "createdAt": 1 }),
                    json!({ "type": "dailyEntry", "id": "0190f5a4-0000-7000-8000-0000000000f2",
                            "taskId": missing, "orderToken": "a2", "dailyListId": lost_list, "createdAt": 1 }),
                ],
            ),
            (
                "checklist_items",
                vec![
                    json!({ "type": "checklistItem", "id": "0190f5a4-0000-7000-8000-0000000000f3",
                             "parentId": missing, "parentType": "task", "orderToken": "a1",
                             "state": "todo", "content": "Orphan", "createdAt": 1, "checkedAt": null }),
                ],
            ),
        ],
    );
    let (_, m) = run(&dir, &opts());
    let w = &m.report.warnings;
    let has = |needle: &str| w.iter().any(|x| x.contains(needle));
    assert!(
        has("Lost child") && has("imported at the top level"),
        "{w:#?}"
    );
    assert!(has("neither a preset nor #rrggbb"), "{w:#?}");
    assert!(has("Nowhere") && has("imported into the inbox"), "{w:#?}");
    assert!(has("is not a user; imported as anyone"), "{w:#?}");
    assert!(
        has("daily list") && has("its id is the list of 2027-01-05"),
        "{w:#?}"
    );
    assert!(has(&format!("names task {missing}")), "{w:#?}");
    assert!(has("Orphan"), "{w:#?}");

    assert_eq!(
        field(&m, "0190f5a4-0000-7000-8000-0000000000b1", "parent"),
        Some(Field::Project(iwilldo_domain::ProjectField::Parent(None)))
    );
    let Some(Field::Task(TaskField::Home(home))) = field(&m, orphan_task, "home") else {
        panic!()
    };
    assert_eq!(home.section, inbox_section_id(space_id()));
    let Some(Field::Task(TaskField::Day(Some(day)))) = field(&m, scheduled, "day") else {
        panic!()
    };
    assert_eq!(day.date.to_string(), "2027-01-05");
    assert_eq!(m.report.imported.entities.orphan_entries, 1);
    assert_eq!(m.report.imported.entities.orphan_checklist_items, 1);
    assert_eq!(m.report.converted.rehomed.len(), 1);
}

#[test]
fn oversized_and_multiline_text_is_fitted_and_archived() {
    let t = "0190f5a4-0000-7000-8000-0000000000e5";
    let long = "x".repeat(20_000);
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            (
                "tasks",
                vec![task(t, "Two\nlines", json!({ "content": long }))],
            ),
        ],
    );
    let (_, m) = run(&dir, &opts());
    assert_eq!(
        field(&m, t, "title"),
        Some(Field::Task(TaskField::Title("Two lines".into())))
    );
    let Some(Field::Task(TaskField::Description(d))) = field(&m, t, "description") else {
        panic!()
    };
    assert_eq!(d.len(), iwilldo_sync::MAX_TEXT_LEN);
    let full = m
        .archive
        .bytes(&format!("truncated/{SPACE}/{t}.description.md"))
        .unwrap();
    assert_eq!(full.len(), 20_000);
}

#[test]
fn unimportable_dumps_are_refused_with_every_problem() {
    let dir = dump(
        vec![],
        vec![
            ("space_migrations", markers()),
            (
                "project_folders",
                vec![
                    json!({ "type": "projectFolder", "id": "not-a-uuid", "title": "F",
                             "parentId": null, "orderToken": "a1", "createdAt": 1 }),
                ],
            ),
            (
                "tasks",
                vec![task(
                    "0190f5a4-0000-7000-8000-0000000000e6",
                    "No key",
                    json!({ "orderToken": "" }),
                )],
            ),
        ],
    );
    let dump = WbdDump::open(&dir.0).unwrap();
    let err = migrate(&dump, &opts()).unwrap_err();
    assert_eq!(err.problems.len(), 2, "{err}");
    assert!(
        err.problems
            .iter()
            .any(|p| p.contains("\"not-a-uuid\" is not a UUID"))
    );
    assert!(err.problems.iter().any(|p| p.contains("order key \"\"")));
}

#[test]
fn the_registry_names_the_owner_when_members_are_missing() {
    // A space no one has opened on the server since sharing: no members row.
    let dir = dump(
        vec![("space_members", vec![])],
        vec![("space_migrations", markers())],
    );
    // `merge` keeps the base row when given no rows; rewrite main without it.
    let conn = Connection::open(dir.0.join("db/main-main.sqlite")).unwrap();
    conn.execute("DELETE FROM space_members", []).unwrap();
    drop(conn);
    let (_, m) = run(&dir, &opts());
    let (info, _) = &m.data.spaces[0];
    assert_eq!(info.name, "Home");
    assert_eq!(info.members.len(), 1);
    assert_eq!(info.members[0].user.to_string(), OWNER);
    assert_eq!(info.members[0].role, iwilldo_domain::Role::Owner);
}
