//! The legacy archive (PLAN.md §3): everything IWillDo cuts from the fork,
//! written once at import so nothing is silently lost. Layout
//! (`docs/migration.md` §Legacy archive):
//!
//! ```text
//! README.md                      what this is, the spaces, the report
//! report.json                    the import report
//! spaces/<space>/notes/<project>.md         notes per project (trashed ones too)
//! spaces/<space>/comments/<item>.md         comments per task, template, note, topic
//! spaces/<space>/attachments/index.csv      every file and where it was used
//! spaces/<space>/attachments/files/<id>/<name>
//! spaces/<space>/mindmaps/<mindmap>.opml
//! spaces/<space>/times.csv                  the dropped times and durations
//! truncated/<space>/<id>.<field>.md         texts cut to fit IWillDo
//! ```
//!
//! The archive is built in memory ([`Archive::files`]) and written by
//! [`Archive::write_to`]; attachment bytes are copied from the dump only
//! then.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::dump::{SpaceDb, WbdDump};
use crate::import::ImportOptions;
use crate::model::{
    Attachment, Comment, ItemType, MindmapNode, MindmapSide, Note, Task, TaskTemplate,
    TrashSnapshot,
};
use crate::report::Report;

/// One file of the archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveFile {
    Text(String),
    /// Bytes copied from the dump at write time.
    Copy(PathBuf),
}

/// The archive's files by relative path (`/`-separated).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Archive {
    pub files: BTreeMap<String, ArchiveFile>,
}

impl Archive {
    fn text(&mut self, path: String, text: String) {
        self.files.insert(path, ArchiveFile::Text(text));
    }

    /// The bytes of one file.
    pub fn bytes(&self, path: &str) -> io::Result<Vec<u8>> {
        match self.files.get(path) {
            Some(ArchiveFile::Text(t)) => Ok(t.clone().into_bytes()),
            Some(ArchiveFile::Copy(from)) => std::fs::read(from),
            None => Err(io::Error::new(io::ErrorKind::NotFound, path.to_owned())),
        }
    }

    /// Adds `report.json`, the README and the full texts of truncated fields.
    pub fn with_report(mut self, report: &Report) -> Archive {
        for t in &report.converted.truncated {
            // Kept entities' ids: the importer refuses a dump where one isn't
            // a UUID, so these are always used as is.
            self.text(
                format!(
                    "truncated/{}/{}.{}.md",
                    id_component(&t.space).unwrap_or_else(|safe| safe),
                    id_component(&t.id).unwrap_or_else(|safe| safe),
                    safe_file_name(&t.field)
                ),
                t.text.clone(),
            );
        }
        self.text("report.json".into(), report.to_json());
        self.text("README.md".into(), readme(report));
        self
    }

    /// Writes every file under `dir`, which must not exist or be empty.
    /// Every path must stay inside `dir` (relative, plain components only:
    /// no `..`, root or prefix); otherwise nothing is written.
    pub fn write_to(&self, dir: &Path) -> io::Result<()> {
        if let Some(bad) = self.files.keys().find(|p| !is_contained(p)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("archive path {bad:?} would leave the archive"),
            ));
        }
        if dir.exists() && std::fs::read_dir(dir)?.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is not empty", dir.display()),
            ));
        }
        create_private_dir(dir)?;
        for (path, file) in &self.files {
            let target = dir.join(path);
            if let Some(parent) = target.parent() {
                create_private_dir(parent)?;
            }
            let mut out = create_private_file(&target)?;
            match file {
                ArchiveFile::Text(t) => io::Write::write_all(&mut out, t.as_bytes())?,
                ArchiveFile::Copy(from) => {
                    // Not `fs::copy`, which gives the copy the source's mode.
                    io::copy(&mut std::fs::File::open(from)?, &mut out)?;
                }
            }
        }
        Ok(())
    }
}

/// The archive holds the fork's notes, comments and attachments: its
/// directories are owner-only (0700, review S1 #6). An existing directory
/// keeps its mode.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// A new owner-only (0600) file.
fn create_private_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn readme(report: &Report) -> String {
    let mut o = String::new();
    o.push_str("# Ido legacy archive\n\n");
    o.push_str(
        "What IWillDo doesn't keep from Ido (PLAN.md §0 \"Cut\"), written once when the data was imported. \
         Ido's own databases stay the authoritative copy; this is the readable one.\n\n",
    );
    o.push_str("| Path | Holds |\n|---|---|\n");
    for (path, what) in [
        ("`report.json`", "The import report (also below)."),
        (
            "`spaces/<space>/notes/<project>.md`",
            "Each project's notes by section, trashed notes included (`_unfiled.md`: notes whose project is gone).",
        ),
        (
            "`spaces/<space>/comments/<item>.md`",
            "The comments on each task, template, note or mindmap topic, with replies.",
        ),
        (
            "`spaces/<space>/attachments/index.csv`",
            "Every file of the space and each place it was used (item, cover, background, a Markdown `wbd-attachment:` reference, or none). Texts kept in IWillDo still say `wbd-attachment:<id>`; look the id up here.",
        ),
        (
            "`spaces/<space>/attachments/files/<id>/<name>`",
            "The files themselves.",
        ),
        (
            "`spaces/<space>/mindmaps/<mindmap>.opml`",
            "Each mindmap as an OPML outline (task and note nodes carry their ids).",
        ),
        (
            "`spaces/<space>/times.csv`",
            "The times of day and durations IWillDo drops, per task and template.",
        ),
        (
            "`truncated/<space>/<id>.<field>.md`",
            "Full texts of fields cut to fit IWillDo's limits.",
        ),
    ] {
        o.push_str(&format!("| {path} | {what} |\n"));
    }
    o.push_str("\nSpaces:\n\n");
    for s in &report.spaces {
        o.push_str(&format!("- `spaces/{}/`: {}\n", s.id, s.name));
    }
    o.push('\n');
    // The report one heading level down.
    let summary = report.to_markdown().replace("\n## ", "\n### ");
    o.push_str(&summary.replacen("# Import report", "## Import report", 1));
    o
}

// ─────────────────────────────── building ───────────────────────────────

/// Builds the archive of the imported spaces (`(id, name)`), and fills the
/// report's `archived` counts and preset backgrounds.
pub fn build(
    dump: &WbdDump,
    spaces: &[(String, String)],
    opts: &ImportOptions,
    report: &mut Report,
) -> Archive {
    let people = People::new(dump);
    let mut archive = Archive::default();
    for (id, name) in spaces {
        if let Some(space) = dump.space(id) {
            let mut ctx = SpaceCtx::new(dump, space, name, opts, &people);
            ctx.dir = format!("spaces/{}", id_part(&space.space_id, "space", report));
            ctx.write(&mut archive, report);
        }
    }
    archive
}

/// Display names of users and agents.
struct People {
    users: HashMap<String, String>,
    agents: HashMap<String, String>,
}

impl People {
    fn new(dump: &WbdDump) -> Self {
        Self {
            users: dump
                .main
                .users
                .iter()
                .map(|u| {
                    let name = u
                        .display_name
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| crate::import::default_name(&u.email));
                    (u.id.clone(), format!("{name} <{}>", u.email))
                })
                .collect(),
            agents: dump
                .main
                .agents
                .iter()
                .map(|a| (a.id.clone(), a.name.clone()))
                .collect(),
        }
    }

    fn by(&self, user: Option<&str>, agent: Option<&str>) -> String {
        let mut out = match user {
            Some(u) => self.users.get(u).cloned().unwrap_or_else(|| u.to_owned()),
            None => "unknown".to_owned(),
        };
        if let Some(a) = agent {
            out.push_str(" via ");
            out.push_str(self.agents.get(a).map_or(a, String::as_str));
        }
        out
    }
}

/// A note, live or from the trash.
struct NoteRef<'a> {
    note: &'a Note,
    trashed_at: Option<i64>,
}

/// One space's lookups.
struct SpaceCtx<'a> {
    dump: &'a WbdDump,
    space: &'a SpaceDb,
    name: &'a str,
    opts: &'a ImportOptions,
    people: &'a People,
    trashed_tasks: Vec<(Task, i64, Option<String>)>,
    trashed_notes: Vec<(Note, i64)>,
    removed_nodes: Vec<MindmapNode>,
    /// `spaces/<space>`, the space id made a safe component ([`id_part`]).
    dir: String,
}

impl<'a> SpaceCtx<'a> {
    fn new(
        dump: &'a WbdDump,
        space: &'a SpaceDb,
        name: &'a str,
        opts: &'a ImportOptions,
        people: &'a People,
    ) -> Self {
        let mut trashed_tasks = Vec::new();
        let mut trashed_notes = Vec::new();
        let mut removed_nodes = Vec::new();
        for row in &space.trashed {
            // Snapshots were checked when the dump was read.
            match row.snapshot() {
                Ok(TrashSnapshot::Task(s)) => {
                    let time = s.daily_entry.as_ref().and_then(|e| e.time.clone());
                    removed_nodes.extend(s.mindmap_nodes.clone().unwrap_or_default());
                    trashed_tasks.push((s.task.clone(), row.trashed_at, time));
                }
                Ok(TrashSnapshot::Note(s)) => {
                    removed_nodes.extend(s.mindmap_nodes.clone().unwrap_or_default());
                    trashed_notes.push((s.note.clone(), row.trashed_at));
                }
                Err(_) => {}
            }
        }
        Self {
            dump,
            space,
            name,
            opts,
            people,
            trashed_tasks,
            trashed_notes,
            removed_nodes,
            dir: format!(
                "spaces/{}",
                id_component(&space.space_id).unwrap_or_else(|s| s)
            ),
        }
    }

    fn dir(&self) -> String {
        self.dir.clone()
    }

    fn project_title(&self, id: &str) -> Option<&str> {
        self.space
            .projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.title.as_str())
    }

    /// `(project id, project title, section title)` of a section.
    fn place(&self, section: &str) -> Option<(&str, &str, &str)> {
        let s = self.space.sections.iter().find(|s| s.id == section)?;
        let project = self
            .project_title(&s.project_id)
            .unwrap_or("(deleted project)");
        Some((s.project_id.as_str(), project, s.title.as_str()))
    }

    fn place_text(&self, section: &str) -> String {
        match self.place(section) {
            Some((_, p, s)) => format!("{p} / {s}"),
            None => "a deleted section".to_owned(),
        }
    }

    fn task(&self, id: &str) -> Option<(&Task, Option<i64>)> {
        self.space
            .tasks
            .iter()
            .find(|t| t.id == id)
            .map(|t| (t, None))
            .or_else(|| {
                self.trashed_tasks
                    .iter()
                    .find(|(t, _, _)| t.id == id)
                    .map(|(t, at, _)| (t, Some(*at)))
            })
    }

    fn template(&self, id: &str) -> Option<&TaskTemplate> {
        self.space.templates.iter().find(|t| t.id == id)
    }

    fn notes(&self) -> Vec<NoteRef<'_>> {
        let mut out: Vec<NoteRef<'_>> = self
            .space
            .cut
            .notes
            .iter()
            .map(|note| NoteRef {
                note,
                trashed_at: None,
            })
            .collect();
        out.extend(self.trashed_notes.iter().map(|(note, at)| NoteRef {
            note,
            trashed_at: Some(*at),
        }));
        out
    }

    fn note(&self, id: &str) -> Option<NoteRef<'_>> {
        self.notes().into_iter().find(|n| n.note.id == id)
    }

    fn node(&self, id: &str) -> Option<&MindmapNode> {
        self.space
            .cut
            .mindmap_nodes
            .iter()
            .chain(&self.removed_nodes)
            .find(|n| n.id == id)
    }

    /// The text a mindmap node shows.
    fn node_text(&self, n: &MindmapNode) -> String {
        if let Some(task) = n.task_id.as_deref() {
            return match self.task(task) {
                Some((t, _)) => t.title.clone(),
                None if !n.title.is_empty() => n.title.clone(),
                None => format!("(task {task})"),
            };
        }
        if let Some(note) = n.note_id.as_deref() {
            return match self.note(note) {
                Some(r) => r.note.title.clone(),
                None if !n.title.is_empty() => n.title.clone(),
                None => format!("(note {note})"),
            };
        }
        n.title.clone()
    }

    /// `(kind, title, where)` of a comment's or file's parent item.
    fn item(&self, kind: ItemType, id: &str) -> (String, String, String) {
        let (title, place) = match kind {
            ItemType::Task => match self.task(id) {
                Some((t, trashed)) => (
                    t.title.clone(),
                    format!(
                        "in {}{}",
                        self.place_text(&t.project_section_id),
                        if trashed.is_some() {
                            ", in the trash"
                        } else {
                            ""
                        }
                    ),
                ),
                None => (format!("(deleted task {id})"), String::new()),
            },
            ItemType::Template => match self.template(id) {
                Some(t) => (
                    t.title.clone(),
                    format!(
                        "in {}, repeats `{}`",
                        self.place_text(&t.project_section_id),
                        t.repeat_rule
                    ),
                ),
                None => (format!("(deleted template {id})"), String::new()),
            },
            ItemType::Note => match self.note(id) {
                Some(r) => (
                    r.note.title.clone(),
                    format!(
                        "in {}{}",
                        self.place_text(&r.note.project_section_id),
                        if r.trashed_at.is_some() {
                            ", in the trash"
                        } else {
                            ""
                        }
                    ),
                ),
                None => (format!("(deleted note {id})"), String::new()),
            },
            ItemType::MindmapNode => match self.node(id) {
                Some(n) => {
                    let map = self
                        .space
                        .cut
                        .mindmaps
                        .iter()
                        .find(|m| m.id == n.mindmap_id)
                        .map_or("a deleted mindmap", |m| m.title.as_str());
                    (self.node_text(n), format!("in mindmap {map}"))
                }
                None => (format!("(deleted topic {id})"), String::new()),
            },
            ItemType::Background => (id.to_owned(), "background".to_owned()),
            ItemType::Comment => (format!("comment {id}"), String::new()),
        };
        let kind = match kind {
            ItemType::MindmapNode => "mindmap topic".to_owned(),
            k => k.as_str().to_owned(),
        };
        (kind, title, place)
    }

    fn write(&self, archive: &mut Archive, report: &mut Report) {
        self.write_notes(archive, report);
        self.write_comments(archive, report);
        self.write_attachments(archive, report);
        self.write_mindmaps(archive, report);
        self.write_times(archive, report);
    }

    // ── notes ──

    fn write_notes(&self, archive: &mut Archive, report: &mut Report) {
        // project id (or "_unfiled") → notes
        let mut by_project: BTreeMap<String, Vec<NoteRef<'_>>> = BTreeMap::new();
        for r in self.notes() {
            let project = self
                .place(&r.note.project_section_id)
                .map(|(p, _, _)| p.to_owned())
                .filter(|p| self.project_title(p).is_some())
                .unwrap_or_else(|| "_unfiled".to_owned());
            if r.trashed_at.is_some() {
                report.archived.trashed_notes += 1;
            } else {
                report.archived.notes += 1;
            }
            by_project.entry(project).or_default().push(r);
        }
        for (project, mut notes) in by_project {
            let section_key = |section: &str| {
                self.space
                    .sections
                    .iter()
                    .find(|s| s.id == section)
                    .map(|s| (0, s.order_token.clone(), s.id.clone()))
                    .unwrap_or((1, String::new(), section.to_owned()))
            };
            notes.sort_by(|a, b| {
                (
                    section_key(&a.note.project_section_id),
                    &a.note.order_token,
                    &a.note.id,
                )
                    .cmp(&(
                        section_key(&b.note.project_section_id),
                        &b.note.order_token,
                        &b.note.id,
                    ))
            });
            let mut o = String::new();
            match self.project_title(&project) {
                Some(title) => {
                    o.push_str(&format!("# Notes of {title}\n\n"));
                    o.push_str(&format!(
                        "Project `{project}` in space {}. Notes are not kept in IWillDo; these are as they were in Ido.\n",
                        self.name
                    ));
                }
                None => {
                    o.push_str("# Notes without a project\n\n");
                    o.push_str(&format!(
                        "Notes of space {} whose section or project no longer exists (most were trashed with it).\n",
                        self.name
                    ));
                }
            }
            let mut current_section: Option<&str> = None;
            for r in &notes {
                let n = r.note;
                if current_section != Some(n.project_section_id.as_str()) {
                    current_section = Some(n.project_section_id.as_str());
                    let title = self
                        .place(&n.project_section_id)
                        .map_or("(deleted section)", |(_, _, s)| s);
                    o.push_str(&format!("\n## {title}\n"));
                }
                o.push_str(&format!("\n### {}\n\n", n.title));
                let mut meta = format!(
                    "_Note `{}` · created {} by {}",
                    n.id,
                    self.opts.local_time(n.created_at),
                    self.people
                        .by(n.created_by.as_deref(), n.created_by_agent.as_deref())
                );
                if let Some(at) = r.trashed_at {
                    meta.push_str(&format!(" · trashed {}", self.opts.local_time(at)));
                }
                if let Some(cover) = &n.cover_attachment_id {
                    meta.push_str(&format!(" · cover `{cover}`"));
                }
                meta.push_str("_\n");
                o.push_str(&meta);
                let content = n.content.as_deref().unwrap_or("").trim_end();
                if !content.is_empty() {
                    o.push('\n');
                    o.push_str(content);
                    o.push('\n');
                }
            }
            let file = if self.project_title(&project).is_some() {
                id_part(&project, "project", report)
            } else {
                project.clone()
            };
            archive.text(format!("{}/notes/{file}.md", self.dir()), o);
        }
    }

    // ── comments ──

    fn write_comments(&self, archive: &mut Archive, report: &mut Report) {
        let mut by_item: BTreeMap<(ItemType, &str), Vec<&Comment>> = BTreeMap::new();
        for c in &self.space.cut.comments {
            by_item
                .entry((c.parent_type, c.parent_id.as_str()))
                .or_default()
                .push(c);
            report.archived.comments += 1;
        }
        for ((kind, id), mut comments) in by_item {
            comments.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
            let ids: BTreeSet<&str> = comments.iter().map(|c| c.id.as_str()).collect();
            let (kind_name, title, place) = self.item(kind, id);
            let mut o = format!("# Comments on {kind_name} {title}\n\n");
            o.push_str(&format!("{} `{id}`", capitalise(&kind_name)));
            if !place.is_empty() {
                o.push_str(&format!(" {place}"));
            }
            o.push_str(&format!(", space {}.\n", self.name));
            let top: Vec<&&Comment> = comments
                .iter()
                .filter(|c| c.reply_to_id.as_deref().is_none_or(|r| !ids.contains(r)))
                .collect();
            for c in top {
                o.push_str(&self.comment(c, "##"));
                for reply in comments
                    .iter()
                    .filter(|r| r.reply_to_id.as_deref() == Some(c.id.as_str()))
                {
                    o.push_str(&self.comment(reply, "### ↳"));
                }
            }
            let file = id_part(id, &format!("comment parent ({kind_name})"), report);
            archive.text(format!("{}/comments/{file}.md", self.dir()), o);
        }
    }

    fn comment(&self, c: &Comment, heading: &str) -> String {
        let mut o = format!(
            "\n{heading} {} · {}",
            self.people
                .by(c.created_by.as_deref(), c.created_by_agent.as_deref()),
            self.opts.local_time(c.created_at)
        );
        if let Some(at) = c.edited_at {
            o.push_str(&format!(" · edited {}", self.opts.local_time(at)));
        }
        if let Some(r) = &c.reply_to_id
            && !heading.contains('↳')
        {
            o.push_str(&format!(" · reply to `{r}`, which is gone"));
        }
        o.push_str(&format!("\n\n_Comment `{}`_\n\n", c.id));
        o.push_str(c.content.trim_end());
        o.push('\n');
        o
    }

    // ── attachments ──

    fn write_attachments(&self, archive: &mut Archive, report: &mut Report) {
        let cut = &self.space.cut;
        // (attachment id, link, parent type, parent id)
        let mut links: BTreeSet<(String, &'static str, String, String)> = BTreeSet::new();
        for l in &cut.item_attachments {
            if l.attachment_id.starts_with("preset:") {
                report.skipped.preset_backgrounds += 1;
                continue;
            }
            let link = match l.parent_type {
                ItemType::Background => "background",
                ItemType::Comment => "comment",
                _ => "item",
            };
            links.insert((
                l.attachment_id.clone(),
                link,
                l.parent_type.as_str().to_owned(),
                l.parent_id.clone(),
            ));
        }
        let mut covers: Vec<(&str, &str, &str)> = Vec::new();
        let mut texts: Vec<(&str, &str, &str)> = Vec::new();
        for t in self
            .space
            .tasks
            .iter()
            .chain(self.trashed_tasks.iter().map(|(t, _, _)| t))
        {
            if let Some(c) = &t.cover_attachment_id {
                covers.push((c, "task", &t.id));
            }
            texts.push(("task", &t.id, &t.title));
            texts.push(("task", &t.id, t.content.as_deref().unwrap_or("")));
        }
        for t in &self.space.templates {
            if let Some(c) = &t.cover_attachment_id {
                covers.push((c, "template", &t.id));
            }
            texts.push(("template", &t.id, &t.title));
            texts.push(("template", &t.id, t.content.as_deref().unwrap_or("")));
        }
        for c in &self.space.checklist_items {
            texts.push(("checklistItem", &c.id, &c.content));
        }
        for r in self.notes() {
            if let Some(c) = &r.note.cover_attachment_id {
                covers.push((c, "note", &r.note.id));
            }
            texts.push(("note", &r.note.id, &r.note.title));
            texts.push(("note", &r.note.id, r.note.content.as_deref().unwrap_or("")));
        }
        for n in &cut.mindmap_nodes {
            if let Some(c) = &n.cover_attachment_id {
                covers.push((c, "mindmapNode", &n.id));
            }
            texts.push(("mindmapNode", &n.id, n.content.as_deref().unwrap_or("")));
        }
        for c in &cut.comments {
            texts.push(("comment", &c.id, &c.content));
        }
        for (att, kind, id) in covers {
            links.insert((att.to_owned(), "cover", kind.to_owned(), id.to_owned()));
        }
        for (kind, id, text) in texts {
            for att in attachment_refs(text) {
                links.insert((att, "markdown", kind.to_owned(), id.to_owned()));
            }
        }

        let attachments: BTreeMap<&str, &Attachment> =
            cut.attachments.iter().map(|a| (a.id.as_str(), a)).collect();
        if attachments.is_empty() && links.is_empty() {
            return;
        }
        let mut rows = vec![
            "attachment_id,name,mime_type,size,sha256,created_at,created_by,link,parent_type,parent_id,parent_title,file,file_status"
                .to_owned(),
        ];
        let mut files: BTreeMap<&str, (String, &'static str)> = BTreeMap::new();
        for (id, a) in &attachments {
            report.archived.attachments += 1;
            let source = self
                .dump
                .root
                .join("attachments")
                .join(&self.space.space_id)
                .join(id);
            let rel = PathBuf::from(&self.space.space_id).join(id);
            let present = self.dump.attachment_files.contains(&rel) && source.is_file();
            let status = if !present {
                report
                    .archived
                    .attachment_problems
                    .push(format!("{} ({}): file missing", a.name, a.id));
                "missing"
            } else {
                match std::fs::read(&source) {
                    Ok(bytes) => {
                        let sha = hex(&Sha256::digest(&bytes));
                        report.archived.attachment_bytes += bytes.len() as u64;
                        if sha != a.sha256.to_ascii_lowercase() || bytes.len() as i64 != a.size {
                            report.archived.attachment_problems.push(format!(
                                "{} ({}): bytes don't match the recorded size or SHA-256",
                                a.name, a.id
                            ));
                            "sha256 mismatch"
                        } else {
                            "ok"
                        }
                    }
                    Err(e) => {
                        report
                            .archived
                            .attachment_problems
                            .push(format!("{} ({}): {e}", a.name, a.id));
                        "unreadable"
                    }
                }
            };
            let path = if present {
                let path = format!(
                    "{}/attachments/files/{}/{}",
                    self.dir(),
                    id_part(id, "attachment", report),
                    safe_file_name(&a.name)
                );
                archive
                    .files
                    .insert(path.clone(), ArchiveFile::Copy(source.clone()));
                path.trim_start_matches(&format!("{}/attachments/", self.dir()))
                    .to_owned()
            } else {
                String::new()
            };
            files.insert(id, (path, status));
        }
        let mut linked: BTreeSet<&str> = BTreeSet::new();
        for (att, link, kind, parent) in &links {
            linked.insert(att.as_str());
            let a = attachments.get(att.as_str()).copied();
            let parent_type = item_type(kind);
            let title = match parent_type {
                Some(t) => self.item(t, parent).1,
                None if kind == "checklistItem" => self
                    .space
                    .checklist_items
                    .iter()
                    .find(|c| c.id == *parent)
                    .map(|c| c.content.clone())
                    .unwrap_or_default(),
                None => String::new(),
            };
            rows.push(self.index_row(att, a, link, kind, parent, &title, files.get(att.as_str())));
        }
        for (id, a) in &attachments {
            if !linked.contains(id) {
                rows.push(self.index_row(id, Some(a), "none", "", "", "", files.get(id)));
            }
        }
        report.archived.attachment_links += rows.len() - 1;
        archive.text(
            format!("{}/attachments/index.csv", self.dir()),
            rows.join("\n") + "\n",
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn index_row(
        &self,
        id: &str,
        a: Option<&Attachment>,
        link: &str,
        kind: &str,
        parent: &str,
        title: &str,
        file: Option<&(String, &'static str)>,
    ) -> String {
        let (name, mime, size, sha, created, by) = match a {
            Some(a) => (
                a.name.clone(),
                a.mime_type.clone(),
                a.size.to_string(),
                a.sha256.clone(),
                self.opts.local_time(a.created_at),
                self.people
                    .by(a.created_by.as_deref(), a.created_by_agent.as_deref()),
            ),
            None => Default::default(),
        };
        let (path, status) = match (a, file) {
            (Some(_), Some((p, s))) => (p.clone(), (*s).to_owned()),
            (None, _) => (String::new(), "no such attachment".to_owned()),
            (Some(_), None) => (String::new(), "missing".to_owned()),
        };
        [
            id, &name, &mime, &size, &sha, &created, &by, link, kind, parent, title, &path, &status,
        ]
        .iter()
        .map(|f| csv(f))
        .collect::<Vec<_>>()
        .join(",")
    }

    // ── mindmaps ──

    fn write_mindmaps(&self, archive: &mut Archive, report: &mut Report) {
        let cut = &self.space.cut;
        for map in &cut.mindmaps {
            report.archived.mindmaps += 1;
            let nodes: Vec<&MindmapNode> = cut
                .mindmap_nodes
                .iter()
                .filter(|n| n.mindmap_id == map.id)
                .collect();
            report.archived.mindmap_nodes += nodes.len();
            let ids: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
            let mut children: BTreeMap<&str, Vec<&MindmapNode>> = BTreeMap::new();
            let mut roots: Vec<&MindmapNode> = Vec::new();
            let mut orphans: Vec<&MindmapNode> = Vec::new();
            for n in &nodes {
                match n.parent_id.as_deref() {
                    None => roots.push(n),
                    Some(p) if ids.contains(p) && p != n.id => {
                        children.entry(p).or_default().push(n)
                    }
                    Some(_) => orphans.push(n),
                }
            }
            let order = |v: &mut Vec<&MindmapNode>| {
                v.sort_by(|a, b| (&a.order_token, &a.id).cmp(&(&b.order_token, &b.id)))
            };
            order(&mut roots);
            order(&mut orphans);
            for v in children.values_mut() {
                order(v);
            }
            // The centre topic first, then floating topics.
            roots.sort_by_key(|n| n.id != map.id);

            let mut o = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
            o.push_str("<opml version=\"2.0\">\n  <head>\n");
            o.push_str(&format!("    <title>{}</title>\n", xml(&map.title)));
            o.push_str(&format!(
                "    <dateCreated>{}</dateCreated>\n",
                xml(&self.opts.local_time(map.created_at))
            ));
            o.push_str(&format!(
                "    <ownerName>{}</ownerName>\n",
                xml(&self
                    .people
                    .by(map.created_by.as_deref(), map.created_by_agent.as_deref()))
            ));
            o.push_str("  </head>\n  <body>\n");
            let mut seen = BTreeSet::new();
            for r in &roots {
                self.outline(&mut o, r, &children, 2, &mut seen, map.id == r.id);
            }
            if !orphans.is_empty() {
                o.push_str(
                    "    <outline text=\"Topics whose parent is gone\" _group=\"orphans\">\n",
                );
                for n in &orphans {
                    self.outline(&mut o, n, &children, 3, &mut seen, false);
                }
                o.push_str("    </outline>\n");
            }
            // Nodes left out by a cycle (the fork repairs those on read).
            let missed: Vec<&&MindmapNode> = nodes
                .iter()
                .filter(|n| !seen.contains(n.id.as_str()))
                .collect();
            if !missed.is_empty() {
                o.push_str("    <outline text=\"Topics in a parent cycle\" _group=\"cycle\">\n");
                let no_children = BTreeMap::new();
                for n in missed {
                    self.outline(&mut o, n, &no_children, 3, &mut seen, false);
                }
                o.push_str("    </outline>\n");
            }
            let removed: Vec<&MindmapNode> = self
                .removed_nodes
                .iter()
                .filter(|n| n.mindmap_id == map.id)
                .collect();
            if !removed.is_empty() {
                o.push_str(
                    "    <outline text=\"Nodes removed with trashed items\" _group=\"trashed\">\n",
                );
                for n in removed {
                    let no_children = BTreeMap::new();
                    self.outline(&mut o, n, &no_children, 3, &mut seen, false);
                }
                o.push_str("    </outline>\n");
            }
            o.push_str("  </body>\n</opml>\n");
            let file = id_part(&map.id, "mindmap", report);
            archive.text(format!("{}/mindmaps/{file}.opml", self.dir()), o);
        }
    }

    fn outline(
        &self,
        o: &mut String,
        n: &MindmapNode,
        children: &BTreeMap<&str, Vec<&MindmapNode>>,
        depth: usize,
        seen: &mut BTreeSet<String>,
        centre: bool,
    ) {
        if !seen.insert(n.id.clone()) {
            return;
        }
        let indent = "  ".repeat(depth);
        let mut attrs = vec![("text", self.node_text(n)), ("_id", n.id.clone())];
        let kind = if n.task_id.is_some() {
            "task"
        } else if n.note_id.is_some() {
            "note"
        } else if centre {
            "centre"
        } else {
            "topic"
        };
        attrs.push(("_kind", kind.to_owned()));
        if let Some(t) = &n.task_id {
            attrs.push(("_taskId", t.clone()));
        }
        if let Some(t) = &n.note_id {
            attrs.push(("_noteId", t.clone()));
        }
        if let Some(c) = n.content.as_deref().filter(|c| !c.is_empty()) {
            attrs.push(("_note", c.to_owned()));
        }
        if !centre && n.parent_id.is_none() {
            attrs.push(("_floating", "true".into()));
            if let Some(x) = n.x {
                attrs.push(("_x", x.to_string()));
            }
            if let Some(y) = n.y {
                attrs.push(("_y", y.to_string()));
            }
        } else if !centre {
            attrs.push((
                "_side",
                match n.side {
                    MindmapSide::Left => "left",
                    MindmapSide::Right => "right",
                }
                .into(),
            ));
        }
        if n.collapsed {
            attrs.push(("_collapsed", "true".into()));
        }
        if let Some(c) = &n.cover_attachment_id {
            attrs.push(("_cover", c.clone()));
        }
        let attrs: String = attrs
            .iter()
            .map(|(k, v)| format!(" {k}=\"{}\"", xml(v)))
            .collect();
        let kids = children.get(n.id.as_str()).cloned().unwrap_or_default();
        if kids.is_empty() {
            o.push_str(&format!("{indent}<outline{attrs}/>\n"));
        } else {
            o.push_str(&format!("{indent}<outline{attrs}>\n"));
            for k in kids {
                self.outline(o, k, children, depth + 1, seen, false);
            }
            o.push_str(&format!("{indent}</outline>\n"));
        }
    }

    // ── times and durations ──

    fn write_times(&self, archive: &mut Archive, report: &mut Report) {
        let mut rows: Vec<[String; 9]> = Vec::new();
        let list_date = |id: &str| {
            self.space
                .daily_lists
                .iter()
                .find(|l| l.id == id)
                .map(|l| l.date.clone())
                .unwrap_or_default()
        };
        let place = |section: &str| match self.place(section) {
            Some((_, p, s)) => (p.to_owned(), s.to_owned()),
            None => (String::new(), String::new()),
        };
        for t in &self.space.tasks {
            let entry = self.space.daily_entries.iter().find(|e| e.task_id == t.id);
            let time = entry.and_then(|e| e.time.clone());
            if time.is_none() && t.duration_minutes.is_none() {
                continue;
            }
            let (p, s) = place(&t.project_section_id);
            rows.push([
                "task".into(),
                t.id.clone(),
                t.title.clone(),
                p,
                s,
                entry
                    .map(|e| list_date(&e.daily_list_id))
                    .unwrap_or_default(),
                time.unwrap_or_default(),
                t.duration_minutes
                    .map(|d| d.to_string())
                    .unwrap_or_default(),
                String::new(),
            ]);
        }
        for row in &self.space.trashed {
            let Ok(TrashSnapshot::Task(s)) = row.snapshot() else {
                continue;
            };
            if self.space.tasks.iter().any(|t| t.id == s.task.id) {
                continue;
            }
            let t = &s.task;
            let time = s.daily_entry.as_ref().and_then(|e| e.time.clone());
            if time.is_none() && t.duration_minutes.is_none() {
                continue;
            }
            let (p, sec) = place(&t.project_section_id);
            rows.push([
                "trashed task".into(),
                t.id.clone(),
                t.title.clone(),
                p,
                sec,
                s.daily_entry
                    .as_ref()
                    .map(|e| list_date(&e.daily_list_id))
                    .unwrap_or_default(),
                time.unwrap_or_default(),
                t.duration_minutes
                    .map(|d| d.to_string())
                    .unwrap_or_default(),
                String::new(),
            ]);
        }
        for t in &self.space.templates {
            if t.time.is_none() && t.duration_minutes.is_none() {
                continue;
            }
            let (p, s) = place(&t.project_section_id);
            rows.push([
                "template".into(),
                t.id.clone(),
                t.title.clone(),
                p,
                s,
                String::new(),
                t.time.clone().unwrap_or_default(),
                t.duration_minutes
                    .map(|d| d.to_string())
                    .unwrap_or_default(),
                t.repeat_rule.clone(),
            ]);
        }
        if rows.is_empty() {
            return;
        }
        rows.sort_by(|a, b| (&a[0], &a[1]).cmp(&(&b[0], &b[1])));
        report.archived.times += rows.len();
        let mut o = String::from("kind,id,title,project,section,date,time,duration_minutes,rule\n");
        for r in rows {
            o.push_str(&r.iter().map(|f| csv(f)).collect::<Vec<_>>().join(","));
            o.push('\n');
        }
        archive.text(format!("{}/times.csv", self.dir()), o);
    }
}

fn item_type(kind: &str) -> Option<ItemType> {
    Some(match kind {
        "task" => ItemType::Task,
        "template" => ItemType::Template,
        "note" => ItemType::Note,
        "mindmapNode" => ItemType::MindmapNode,
        "background" => ItemType::Background,
        "comment" => ItemType::Comment,
        _ => return None,
    })
}

/// Attachment ids referenced as `wbd-attachment:<id>` in Markdown.
pub fn attachment_refs(text: &str) -> Vec<String> {
    const SCHEME: &str = "wbd-attachment:";
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(SCHEME) {
        rest = &rest[at + SCHEME.len()..];
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
            .collect();
        if !id.is_empty() {
            out.push(id.to_ascii_lowercase());
        }
    }
    out
}

/// Whether an archive path stays inside the archive: relative, made of
/// plain components only (no `..`, `.`, root or prefix).
fn is_contained(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// A dump id as one path component (review M1 #9). The fork's schema keeps
/// ids as free strings, so only a UUID spelled with hex digits and hyphens
/// (as the fork writes them) is used as is: `Ok(id)`. Anything else is
/// `Err(name)`: `_id-<12 hex of its SHA-256>-<the id's first 64 characters,
/// each one not in [A-Za-z0-9_-] replaced by '_'>`, a name no UUID and no
/// other id can take.
pub fn id_component(raw: &str) -> Result<String, String> {
    if raw.parse::<iwilldo_domain::Id>().is_ok()
        && raw.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Ok(raw.to_owned());
    }
    let hash = hex(&Sha256::digest(raw.as_bytes()));
    let readable: String = raw
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    Err(format!("_id-{}-{readable}", &hash[..12]))
}

/// [`id_component`], with a report warning when the id had to be renamed.
fn id_part(raw: &str, what: &str, report: &mut Report) -> String {
    id_component(raw).unwrap_or_else(|safe| {
        report.warnings.push(format!(
            "archive: {what} id {raw:?} is not a UUID; its file is named {safe:?}"
        ));
        safe
    })
}

/// A file name safe on every file system: no separators or control
/// characters, not empty or a dot name, at most 200 bytes.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches('.');
    let mut out = if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "file".to_owned()
    } else {
        cleaned.to_owned()
    };
    if out.len() > 200 {
        let mut end = 200;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

fn csv(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

fn xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            '\r' => o.push_str("&#13;"),
            '\t' => o.push_str("&#9;"),
            c if (c as u32) < 0x20 => {}
            c => o.push(c),
        }
    }
    o
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_names_and_escaping() {
        assert_eq!(
            attachment_refs("See ![a](wbd-attachment:EEC7cf31-88b5) and wbd-attachment:12ab."),
            ["eec7cf31-88b5", "12ab"]
        );
        assert_eq!(safe_file_name("floor plan.svg"), "floor plan.svg");
        assert_eq!(safe_file_name("../../etc/passwd"), ".._.._etc_passwd");
        assert_eq!(safe_file_name(".."), "file");
        assert_eq!(safe_file_name("a\u{0}b"), "a_b");
        assert_eq!(csv("a,b"), "\"a,b\"");
        assert_eq!(csv("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(
            xml("a & <b> \"c\"\nd"),
            "a &amp; &lt;b&gt; &quot;c&quot;&#10;d"
        );
    }
}
