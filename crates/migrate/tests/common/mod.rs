//! Shared helpers for the importer tests: loading `fixtures/wbd` cases with
//! fixed options, and an index over `ImportData` to look entities up by kind
//! and title.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use iwilldo_domain::{
    ChecklistField, Field, FolderField, Id, Kind, LocalDate, ProjectField, SectionField, TaskField,
    TemplateField,
};
use iwilldo_migrate::import::DEFAULT_IMPORT_NODE;
use iwilldo_migrate::{ImportOptions, Migration, WbdDump, migrate};
use iwilldo_store::ImportData;
use serde_json::Value;

pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/wbd")
}

pub fn case(name: &str) -> PathBuf {
    fixtures().join(name)
}

/// Every case directory (one holding `db/`).
pub fn cases() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(fixtures())
        .expect("fixtures/wbd")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.join("db").is_dir())
        .collect();
    out.sort();
    out
}

pub fn manifest(case: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(case.join("dump.json")).expect("dump.json"))
        .expect("dump.json parses")
}

/// The day the case was recorded (the script's `${today}`).
pub fn recorded(case: &Path) -> LocalDate {
    manifest(case)["dumped_at_today"]
        .as_str()
        .expect("dumped_at_today")
        .parse()
        .expect("a date")
}

/// The op script's `${today}` (from its transcript).
pub fn script_today(case: &Path) -> LocalDate {
    let transcript: Value =
        serde_json::from_str(&std::fs::read_to_string(case.join("mcp.json")).expect("mcp.json"))
            .expect("mcp.json parses");
    transcript["today"]
        .as_str()
        .expect("today")
        .parse()
        .expect("a date")
}

/// The import time of a case: 09:00 UTC the day after it was recorded, so
/// the recurring window covers the fixture's dates.
pub fn options(case: &Path) -> ImportOptions {
    ImportOptions {
        now_ms: recorded(case).utc_midnight_ms() + 33 * 3_600_000,
        node: DEFAULT_IMPORT_NODE,
        tz: chrono_tz::UTC,
    }
}

pub fn import(case: &Path) -> (WbdDump, Migration, ImportOptions) {
    let dump = WbdDump::open(case).expect("the dump opens");
    let opts = options(case);
    let migration = migrate(&dump, &opts).unwrap_or_else(|e| panic!("{}: {e}", case.display()));
    (dump, migration, opts)
}

/// An identity from `dump.json` (`users.<key>.id`, `spaces.<key>.id`…).
pub fn identity(case: &Path, path: &str) -> String {
    let mut v = &manifest(case)["identities"];
    for part in path.split('.') {
        v = &v[part];
    }
    v.as_str()
        .unwrap_or_else(|| panic!("no identity {path}"))
        .to_owned()
}

pub fn id(s: &str) -> Id {
    s.parse().expect("a UUID")
}

/// One imported entity: its kind and its registers by name.
#[derive(Clone, Debug)]
pub struct Entity {
    pub id: Id,
    pub kind: Kind,
    pub fields: BTreeMap<&'static str, Field>,
}

impl Entity {
    pub fn title(&self) -> Option<&str> {
        self.fields.values().find_map(|f| match f {
            Field::Folder(FolderField::Title(t))
            | Field::Project(ProjectField::Title(t))
            | Field::Section(SectionField::Title(t))
            | Field::Task(TaskField::Title(t))
            | Field::Template(TemplateField::Title(t))
            | Field::Checklist(ChecklistField::Text(t)) => Some(t.as_str()),
            _ => None,
        })
    }

    pub fn get(&self, name: &str) -> &Field {
        self.fields
            .get(name)
            .unwrap_or_else(|| panic!("{:?} {} has no {name}", self.kind, self.id))
    }
}

/// The entities of one imported space.
pub struct Space {
    pub id: Id,
    pub entities: BTreeMap<Id, Entity>,
}

impl Space {
    pub fn of(data: &ImportData, space: Id) -> Space {
        let (_, changes) = data
            .spaces
            .iter()
            .find(|(info, _)| info.id == space)
            .unwrap_or_else(|| panic!("space {space} not imported"));
        let mut entities: BTreeMap<Id, Entity> = BTreeMap::new();
        for c in changes {
            let key = c.field.key();
            let e = entities.entry(c.id).or_insert_with(|| Entity {
                id: c.id,
                kind: key.kind,
                fields: BTreeMap::new(),
            });
            assert_eq!(e.kind, key.kind, "{} has one kind", c.id);
            e.fields.insert(key.name, c.field.clone());
        }
        Space {
            id: space,
            entities,
        }
    }

    pub fn all(&self, kind: Kind) -> impl Iterator<Item = &Entity> {
        self.entities.values().filter(move |e| e.kind == kind)
    }

    /// The one entity of `kind` titled `title` (live or trashed).
    pub fn named(&self, kind: Kind, title: &str) -> &Entity {
        let hits: Vec<&Entity> = self
            .all(kind)
            .filter(|e| e.title() == Some(title))
            .collect();
        assert_eq!(hits.len(), 1, "one {kind:?} titled {title:?}: {hits:?}");
        hits[0]
    }

    pub fn named_all(&self, kind: Kind, title: &str) -> Vec<&Entity> {
        self.all(kind)
            .filter(|e| e.title() == Some(title))
            .collect()
    }

    pub fn get(&self, id: Id) -> &Entity {
        self.entities
            .get(&id)
            .unwrap_or_else(|| panic!("no entity {id}"))
    }
}
