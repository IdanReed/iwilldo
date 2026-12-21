//! A whole fork storage dump: the `db/` directory (or the directory holding
//! `main-main.sqlite` itself) and the optional `attachments/` next to it, as
//! `old-ido dump` writes them and as the fork keeps them under
//! `WBD_STORAGE_PATH`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::hyperdb::{HyperDbFile, RawRow, TableInfo};
use crate::model::{
    Agent, AgentProfile, Attachment, ChecklistItem, Comment, DailyEntry, DailyList, DbRegistration,
    Entity, ItemAttachment, MemberProfile, Mindmap, MindmapNode, Note, Project, ProjectFolder,
    ProjectSection, SpaceInvite, SpaceMember, StashEntry, Task, TaskTemplate, Token, TrashedTask,
    User, UserSpace,
};
use crate::{Error, legacy};

/// `main-main.sqlite`.
#[derive(Debug)]
pub struct MainDb {
    pub file: PathBuf,
    pub tables: Vec<TableInfo>,
    pub users: Vec<User>,
    pub tokens: Vec<Token>,
    pub agents: Vec<Agent>,
    pub dbs: Vec<DbRegistration>,
    pub space_members: Vec<SpaceMember>,
    pub space_invites: Vec<SpaceInvite>,
    /// Every other row table, by name (sessions, backups, calendar sources…).
    pub raw: BTreeMap<String, Vec<RawRow>>,
}

/// `user-<id>.sqlite`.
#[derive(Debug)]
pub struct UserDb {
    pub user_id: String,
    pub file: PathBuf,
    pub tables: Vec<TableInfo>,
    pub spaces: Vec<UserSpace>,
    pub raw: BTreeMap<String, Vec<RawRow>>,
}

/// `space-<id>.sqlite`.
#[derive(Debug)]
pub struct SpaceDb {
    pub space_id: String,
    pub file: PathBuf,
    pub tables: Vec<TableInfo>,
    pub projects: Vec<Project>,
    pub folders: Vec<ProjectFolder>,
    pub sections: Vec<ProjectSection>,
    pub tasks: Vec<Task>,
    pub templates: Vec<TaskTemplate>,
    pub checklist_items: Vec<ChecklistItem>,
    pub daily_lists: Vec<DailyList>,
    pub daily_entries: Vec<DailyEntry>,
    pub stash_entries: Vec<StashEntry>,
    pub trashed: Vec<TrashedTask>,
    pub member_profiles: Vec<MemberProfile>,
    pub agent_profiles: Vec<AgentProfile>,
    /// Every other row table: the cut features (notes, comments, attachments,
    /// item_attachments, mindmaps, mindmap_nodes, external calendars) and the
    /// derived or sync bookkeeping (changes, search_*, stats, sync state).
    pub raw: BTreeMap<String, Vec<RawRow>>,
    /// The cut features the legacy archive keeps, decoded strictly (their
    /// rows are in `raw` too).
    pub cut: CutTables,
    /// The fork's storage migrations the reader replayed because the space
    /// file predates them (empty for a file the 0.17 server has opened).
    pub legacy: legacy::Applied,
    /// Rows per kept table as stored, before any legacy rewrite.
    stored: BTreeMap<String, u64>,
}

/// The cut features of one space (PLAN.md §0), for the legacy archive.
#[derive(Debug, Default)]
pub struct CutTables {
    pub notes: Vec<Note>,
    pub comments: Vec<Comment>,
    pub attachments: Vec<Attachment>,
    pub item_attachments: Vec<ItemAttachment>,
    pub mindmaps: Vec<Mindmap>,
    pub mindmap_nodes: Vec<MindmapNode>,
}

pub const SPACE_CUT: &[&str] = &[
    Note::TABLE,
    Comment::TABLE,
    Attachment::TABLE,
    ItemAttachment::TABLE,
    Mindmap::TABLE,
    MindmapNode::TABLE,
];

/// A decoded dump.
#[derive(Debug)]
pub struct WbdDump {
    /// The directory given to [`WbdDump::open`].
    pub root: PathBuf,
    /// Where the `.sqlite` files are.
    pub db_dir: PathBuf,
    pub main: MainDb,
    /// Sorted by user id.
    pub users: Vec<UserDb>,
    /// Sorted by space id.
    pub spaces: Vec<SpaceDb>,
    /// `.sqlite` files that are none of the above, with their tables.
    pub other_files: Vec<(PathBuf, Vec<TableInfo>)>,
    /// Attachment files, relative to `attachments/` (`<spaceId>/<attachmentId>`).
    pub attachment_files: Vec<PathBuf>,
}

/// Tables decoded into structs; every other row table is kept raw.
pub const MAIN_TYPED: &[&str] = &[
    User::TABLE,
    Token::TABLE,
    Agent::TABLE,
    DbRegistration::TABLE,
    SpaceMember::TABLE,
    SpaceInvite::TABLE,
];
pub const USER_TYPED: &[&str] = &[UserSpace::TABLE];
pub const SPACE_TYPED: &[&str] = &[
    Project::TABLE,
    ProjectFolder::TABLE,
    ProjectSection::TABLE,
    Task::TABLE,
    TaskTemplate::TABLE,
    ChecklistItem::TABLE,
    DailyList::TABLE,
    DailyEntry::TABLE,
    StashEntry::TABLE,
    TrashedTask::TABLE,
    MemberProfile::TABLE,
    AgentProfile::TABLE,
];

impl WbdDump {
    /// Opens a dump directory: either the fork's storage directory (with
    /// `db/` and `attachments/`) or the database directory itself.
    pub fn open(dir: &Path) -> Result<Self, Error> {
        let db_dir = if dir.join("db").join("main-main.sqlite").is_file() {
            dir.join("db")
        } else if dir.join("main-main.sqlite").is_file() {
            dir.to_path_buf()
        } else {
            return Err(Error::NotADump(dir.to_path_buf()));
        };

        let mut files: Vec<PathBuf> = read_dir(&db_dir)?
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "sqlite"))
            .collect();
        files.sort();

        let mut main = None;
        let mut users = Vec::new();
        let mut spaces = Vec::new();
        let mut other_files = Vec::new();
        for path in files {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_owned();
            let file = HyperDbFile::open(&path)?;
            if name == "main-main" {
                main = Some(read_main(&file)?);
            } else if let Some(user_id) = name.strip_prefix("user-") {
                users.push(read_user(&file, user_id)?);
            } else if let Some(space_id) = name.strip_prefix("space-") {
                spaces.push(read_space(&file, space_id)?);
            } else {
                other_files.push((path.clone(), file.tables()?));
            }
        }

        let attachments = dir.join("attachments");
        let mut attachment_files = Vec::new();
        if attachments.is_dir() {
            collect_files(&attachments, &attachments, &mut attachment_files)?;
            attachment_files.sort();
        }

        Ok(Self {
            root: dir.to_path_buf(),
            main: main.ok_or_else(|| Error::NotADump(dir.to_path_buf()))?,
            db_dir,
            users,
            spaces,
            other_files,
            attachment_files,
        })
    }

    /// Rows per table per file name, as SQLite counts them.
    pub fn table_counts(&self) -> BTreeMap<String, BTreeMap<String, u64>> {
        let mut out = BTreeMap::new();
        let mut add = |file: &Path, tables: &[TableInfo]| {
            out.insert(
                file_name(file),
                tables.iter().map(|t| (t.name.clone(), t.rows)).collect(),
            );
        };
        add(&self.main.file, &self.main.tables);
        for user in &self.users {
            add(&user.file, &user.tables);
        }
        for space in &self.spaces {
            add(&space.file, &space.tables);
        }
        for (file, tables) in &self.other_files {
            add(file, tables);
        }
        out
    }

    /// Rows the reader decoded per table per file name (typed or raw). For
    /// every row table this equals [`WbdDump::table_counts`].
    pub fn rows_read(&self) -> BTreeMap<String, BTreeMap<String, u64>> {
        let mut out = BTreeMap::new();
        let m = &self.main;
        let mut main = typed_counts(&[
            (User::TABLE, m.users.len()),
            (Token::TABLE, m.tokens.len()),
            (Agent::TABLE, m.agents.len()),
            (DbRegistration::TABLE, m.dbs.len()),
            (SpaceMember::TABLE, m.space_members.len()),
            (SpaceInvite::TABLE, m.space_invites.len()),
        ]);
        add_raw(&mut main, &m.raw);
        out.insert(file_name(&m.file), main);
        for u in &self.users {
            let mut counts = typed_counts(&[(UserSpace::TABLE, u.spaces.len())]);
            add_raw(&mut counts, &u.raw);
            out.insert(file_name(&u.file), counts);
        }
        for s in &self.spaces {
            // Kept tables count as stored: a replayed legacy migration
            // (`legacy`) can move rows into them from the raw legacy tables.
            let mut counts = s.stored.clone();
            add_raw(&mut counts, &s.raw);
            out.insert(file_name(&s.file), counts);
        }
        out
    }

    /// The space files the fork still keeps for deleted spaces are read like
    /// any other; this looks a space up by id.
    pub fn space(&self, id: &str) -> Option<&SpaceDb> {
        self.spaces.iter().find(|s| s.space_id == id)
    }
}

/// Reads one file's row tables: `typed` ones through `decode`, the rest raw.
struct Tables<'a> {
    file: &'a HyperDbFile,
    infos: Vec<TableInfo>,
}

impl<'a> Tables<'a> {
    fn new(file: &'a HyperDbFile) -> Result<Self, Error> {
        Ok(Self {
            file,
            infos: file.tables()?,
        })
    }

    /// A kept table's rows; a table the file doesn't have reads as empty
    /// (older databases predate some tables).
    fn typed<T: Entity>(&self) -> Result<Vec<T>, Error> {
        if !self.infos.iter().any(|t| t.name == T::TABLE && t.has_rows) {
            return Ok(Vec::new());
        }
        decode(self.file.path(), &self.file.rows(T::TABLE)?)
    }

    /// Every row table's rows.
    fn all(&self) -> Result<BTreeMap<String, Vec<RawRow>>, Error> {
        self.raw(&[])
    }

    fn raw(&self, typed: &[&str]) -> Result<BTreeMap<String, Vec<RawRow>>, Error> {
        let mut out = BTreeMap::new();
        for info in &self.infos {
            if info.has_rows && !typed.contains(&info.name.as_str()) {
                out.insert(info.name.clone(), self.file.rows(&info.name)?);
            }
        }
        Ok(out)
    }
}

/// Decodes rows into `T`, checking each row's `type` discriminator. `path`
/// names the file in errors.
pub fn decode<T: Entity>(path: &Path, rows: &[RawRow]) -> Result<Vec<T>, Error> {
    rows.iter()
        .map(|row| {
            if let Some(expected) = T::TYPE {
                let found = row.data.get("type").and_then(Value::as_str);
                if found != Some(expected) {
                    return Err(Error::WrongType {
                        path: path.to_path_buf(),
                        table: T::TABLE.to_owned(),
                        id: row.id.clone(),
                        expected,
                        found: found.map(str::to_owned),
                    });
                }
            }
            T::deserialize(&row.data).map_err(|source| Error::Decode {
                path: path.to_path_buf(),
                table: T::TABLE.to_owned(),
                id: row.id.clone(),
                source,
            })
        })
        .collect()
}

fn read_main(file: &HyperDbFile) -> Result<MainDb, Error> {
    let t = Tables::new(file)?;
    Ok(MainDb {
        file: file.path().to_path_buf(),
        users: t.typed()?,
        tokens: t.typed()?,
        agents: t.typed()?,
        dbs: t.typed()?,
        space_members: t.typed()?,
        space_invites: t.typed()?,
        raw: t.raw(MAIN_TYPED)?,
        tables: t.infos,
    })
}

fn read_user(file: &HyperDbFile, user_id: &str) -> Result<UserDb, Error> {
    let t = Tables::new(file)?;
    Ok(UserDb {
        user_id: user_id.to_owned(),
        file: file.path().to_path_buf(),
        spaces: t.typed()?,
        raw: t.raw(USER_TYPED)?,
        tables: t.infos,
    })
}

fn read_space(file: &HyperDbFile, space_id: &str) -> Result<SpaceDb, Error> {
    let t = Tables::new(file)?;
    let mut rows = t.all()?;
    let stored = SPACE_TYPED
        .iter()
        .map(|table| {
            let n = rows.get(*table).map_or(0, Vec::len) as u64;
            ((*table).to_owned(), n)
        })
        .collect();
    let legacy = legacy::migrate_space(space_id, &mut rows);
    let path = file.path();
    let mut take = |table: &str| rows.remove(table).unwrap_or_default();
    let projects = decode(path, &take(Project::TABLE))?;
    let folders = decode(path, &take(ProjectFolder::TABLE))?;
    let sections = decode(path, &take(ProjectSection::TABLE))?;
    let tasks = decode(path, &take(Task::TABLE))?;
    let templates = decode(path, &take(TaskTemplate::TABLE))?;
    let checklist_items = decode(path, &take(ChecklistItem::TABLE))?;
    let daily_lists = decode(path, &take(DailyList::TABLE))?;
    let daily_entries = decode(path, &take(DailyEntry::TABLE))?;
    let stash_entries = decode(path, &take(StashEntry::TABLE))?;
    let trashed = decode(path, &take(TrashedTask::TABLE))?;
    let member_profiles = decode(path, &take(MemberProfile::TABLE))?;
    let agent_profiles = decode(path, &take(AgentProfile::TABLE))?;
    let cut_rows = |table: &str| rows.get(table).map(Vec::as_slice).unwrap_or_default();
    let cut = CutTables {
        notes: decode(path, cut_rows(Note::TABLE))?,
        comments: decode(path, cut_rows(Comment::TABLE))?,
        attachments: decode(path, cut_rows(Attachment::TABLE))?,
        item_attachments: decode(path, cut_rows(ItemAttachment::TABLE))?,
        mindmaps: decode(path, cut_rows(Mindmap::TABLE))?,
        mindmap_nodes: decode(path, cut_rows(MindmapNode::TABLE))?,
    };
    let space = SpaceDb {
        space_id: space_id.to_owned(),
        file: path.to_path_buf(),
        projects,
        folders,
        sections,
        tasks,
        templates,
        checklist_items,
        daily_lists,
        daily_entries,
        stash_entries,
        trashed,
        member_profiles,
        agent_profiles,
        raw: rows,
        cut,
        legacy,
        stored,
        tables: t.infos,
    };
    // A snapshot that doesn't decode would be lost on restore: fail now.
    for trashed in &space.trashed {
        trashed.snapshot().map_err(|source| Error::Decode {
            path: space.file.clone(),
            table: TrashedTask::TABLE.to_owned(),
            id: trashed.id.clone(),
            source,
        })?;
    }
    Ok(space)
}

fn typed_counts(pairs: &[(&str, usize)]) -> BTreeMap<String, u64> {
    pairs
        .iter()
        .map(|(table, n)| ((*table).to_owned(), *n as u64))
        .collect()
}

fn add_raw(counts: &mut BTreeMap<String, u64>, raw: &BTreeMap<String, Vec<RawRow>>) {
    for (table, rows) in raw {
        counts.insert(table.clone(), rows.len() as u64);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>, Error> {
    let io = |source| Error::Io {
        path: dir.to_path_buf(),
        source,
    };
    std::fs::read_dir(dir)
        .map_err(io)?
        .map(|entry| entry.map(|e| e.path()).map_err(io))
        .collect()
}

fn collect_files(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), Error> {
    for path in read_dir(dir)? {
        if path.is_dir() {
            collect_files(base, &path, out)?;
        } else if let Ok(relative) = path.strip_prefix(base) {
            out.push(relative.to_path_buf());
        }
    }
    Ok(())
}
