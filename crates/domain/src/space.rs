//! One space's data, materialised from its registers (ADR 0002 §SpaceData).
//! Every operation reads a `SpaceData` and returns [`Write`]s; a batch
//! (an MCP call with 100 entries, a multi-select action) applies each
//! operation's writes to a working copy before the next one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::date::LocalDate;
use crate::fields::{
    ChecklistField, Field, FieldKey, FolderField, Kind, ProjectField, SectionField, TaskField,
    TemplateField, Write,
};
use crate::ids::{Id, SpaceId};
use crate::model::{
    AgentProfile, Assignee, ChecklistItem, ChecklistParent, Creator, Folder, Home, Member,
    MemberProfile, Nature, Project, Section, Task, TaskState, Template,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpaceData {
    pub id: SpaceId,
    pub name: String,
    pub folders: BTreeMap<Id, Folder>,
    pub projects: BTreeMap<Id, Project>,
    pub sections: BTreeMap<Id, Section>,
    /// Trashed tasks included (`trashed_at` set); tombstoned ones are gone.
    pub tasks: BTreeMap<Id, Task>,
    pub checklist: BTreeMap<Id, ChecklistItem>,
    pub templates: BTreeMap<Id, Template>,
    // Server-owned (sync response), never written by operations.
    pub members: Vec<Member>,
    pub profiles: Vec<MemberProfile>,
    pub agents: Vec<AgentProfile>,
    /// Registers of entities that haven't materialised yet (creation split
    /// across sync batches), by id. Not part of any view.
    pub incomplete: BTreeMap<Id, Vec<Field>>,
    /// Ids whose `Deleted(true)` was applied: they never materialise again,
    /// and generation never re-creates them.
    pub tombstones: std::collections::BTreeSet<Id>,
}

impl SpaceData {
    pub fn new(id: SpaceId) -> SpaceData {
        SpaceData {
            id,
            ..SpaceData::default()
        }
    }

    /// Applies unstamped writes in order (later writes to the same register
    /// win). Unknown ids accumulate in `incomplete` until `CreatedAt` and the
    /// kind's required fields are present, then materialise with the fork's
    /// new-row defaults for the rest. `Deleted(true)` removes the entity and
    /// records a tombstone; a write to a tombstoned id is ignored. A write
    /// whose kind differs from the id's existing kind is ignored.
    pub fn apply(&mut self, writes: &[Write]) {
        for write in writes {
            self.apply_one(write);
        }
    }

    /// A copy with `writes` applied (the working copy of a batch).
    pub fn applied(&self, writes: &[Write]) -> SpaceData {
        let mut copy = self.clone();
        copy.apply(writes);
        copy
    }

    /// The current value of one register, if the entity exists (materialised
    /// or incomplete). For a materialised entity every field has a value
    /// (written or default). Undo builds inverses from this.
    ///
    /// A tombstoned id reports `Deleted(true)` for its `deleted` register and
    /// nothing else.
    pub fn value(&self, id: Id, key: FieldKey) -> Option<Field> {
        if self.tombstones.contains(&id) {
            return key.is_deleted().then(|| deleted_field(key.kind, true));
        }
        let name = key.name;
        let field = match key.kind {
            Kind::Folder => self.folders.get(&id).and_then(|e| folder_field(e, name)),
            Kind::Project => self.projects.get(&id).and_then(|e| project_field(e, name)),
            Kind::Section => self.sections.get(&id).and_then(|e| section_field(e, name)),
            Kind::Task => self.tasks.get(&id).and_then(|e| task_field(e, name)),
            Kind::Checklist => self
                .checklist
                .get(&id)
                .and_then(|e| checklist_field(e, name)),
            Kind::Template => self
                .templates
                .get(&id)
                .and_then(|e| template_field(e, name)),
        };
        field.or_else(|| {
            self.incomplete
                .get(&id)?
                .iter()
                .find(|field| field.key() == key)
                .cloned()
        })
    }

    /// The kind of a materialised or incomplete entity (`None` for unknown
    /// and tombstoned ids).
    pub fn kind_of(&self, id: Id) -> Option<Kind> {
        if self.tasks.contains_key(&id) {
            Some(Kind::Task)
        } else if self.checklist.contains_key(&id) {
            Some(Kind::Checklist)
        } else if self.sections.contains_key(&id) {
            Some(Kind::Section)
        } else if self.projects.contains_key(&id) {
            Some(Kind::Project)
        } else if self.folders.contains_key(&id) {
            Some(Kind::Folder)
        } else if self.templates.contains_key(&id) {
            Some(Kind::Template)
        } else {
            self.incomplete
                .get(&id)
                .and_then(|fields| fields.first())
                .map(Field::kind)
        }
    }

    /// Whether `id` exists in any form (materialised, incomplete, trashed or
    /// tombstoned). Recurring generation skips existing instance ids.
    pub fn knows(&self, id: Id) -> bool {
        self.folders.contains_key(&id)
            || self.projects.contains_key(&id)
            || self.sections.contains_key(&id)
            || self.tasks.contains_key(&id)
            || self.checklist.contains_key(&id)
            || self.templates.contains_key(&id)
            || self.incomplete.contains_key(&id)
            || self.tombstones.contains(&id)
    }

    /// The inbox project (`ids::inbox_project_id`), if it exists.
    pub fn inbox(&self) -> Option<&Project> {
        self.projects.get(&crate::ids::inbox_project_id(self.id))
    }

    /// The project a task or template home section belongs to.
    pub fn project_of_section(&self, section: Id) -> Option<&Project> {
        self.sections
            .get(&section)
            .and_then(|s| self.projects.get(&s.project))
    }

    /// Whether `section` exists and so does its project: the sections the
    /// lists show and operations accept. A section whose project is gone (a
    /// concurrent delete of the project, or not synced yet) is an orphan:
    /// no list shows it, and its rows show in the inbox
    /// ([`SpaceData::home_section`]).
    pub fn section_is_live(&self, section: Id) -> bool {
        self.project_of_section(section).is_some()
    }

    /// The section rows without a live home show in: the deterministic
    /// inbox section while it is live, else the inbox project's first live
    /// section (by key, then id), else the deterministic id (nothing shows
    /// until the inbox exists). The same on every replica holding the same
    /// registers.
    pub fn inbox_home_section(&self) -> Id {
        let deterministic = crate::ids::inbox_section_id(self.id);
        if self.section_is_live(deterministic) {
            return deterministic;
        }
        let inbox = crate::ids::inbox_project_id(self.id);
        self.sections
            .values()
            .filter(|s| s.project == inbox && self.projects.contains_key(&inbox))
            .min_by(|a, b| (&a.key, a.id).cmp(&(&b.key, b.id)))
            .map_or(deterministic, |s| s.id)
    }

    /// The section a task or template with this `home` shows in (review
    /// M1 #1): its home section while that section and its project exist,
    /// else the inbox section ([`SpaceData::inbox_home_section`]). Deletes
    /// check only the deleting replica's view, so a row created, moved or
    /// restored into a section (or a section moved into a project) on
    /// another device can outlive it; repairing on read puts it where the
    /// fork's `restore` and the importer (mig-4) put such rows, the same on
    /// every replica and with no writes. The `home` register keeps its
    /// value until an operation moves the row; every query, drop, operation
    /// and generation goes through here.
    pub fn home_section(&self, home: &Home) -> Id {
        if self.section_is_live(home.section) {
            home.section
        } else {
            self.inbox_home_section()
        }
    }

    /// `home` as the lists show it: [`SpaceData::home_section`] and its own
    /// key.
    pub fn shown_home(&self, home: &Home) -> Home {
        Home {
            section: self.home_section(home),
            key: home.key.clone(),
        }
    }

    fn apply_one(&mut self, write: &Write) {
        let id = write.id;
        if self.tombstones.contains(&id) {
            return;
        }
        if self
            .kind_of(id)
            .is_some_and(|kind| kind != write.field.kind())
        {
            return;
        }
        if write.field.deleted_value() == Some(true) {
            self.folders.remove(&id);
            self.projects.remove(&id);
            self.sections.remove(&id);
            self.tasks.remove(&id);
            self.checklist.remove(&id);
            self.templates.remove(&id);
            self.incomplete.remove(&id);
            self.tombstones.insert(id);
            return;
        }
        if self.set_materialised(id, &write.field) {
            return;
        }
        let fields = self.incomplete.entry(id).or_default();
        let key = write.field.key();
        match fields.iter_mut().find(|field| field.key() == key) {
            Some(slot) => *slot = write.field.clone(),
            None => fields.push(write.field.clone()),
        }
        self.try_materialise(id);
    }

    /// Sets a field of a materialised entity; `false` if there is none.
    fn set_materialised(&mut self, id: Id, field: &Field) -> bool {
        match field {
            Field::Folder(f) => self.folders.get_mut(&id).map(|e| set_folder(e, f)),
            Field::Project(f) => self.projects.get_mut(&id).map(|e| set_project(e, f)),
            Field::Section(f) => self.sections.get_mut(&id).map(|e| set_section(e, f)),
            Field::Task(f) => self.tasks.get_mut(&id).map(|e| set_task(e, f)),
            Field::Checklist(f) => self.checklist.get_mut(&id).map(|e| set_checklist(e, f)),
            Field::Template(f) => self.templates.get_mut(&id).map(|e| set_template(e, f)),
        }
        .is_some()
    }

    /// Materialises an incomplete entity once `CreatedAt` and its kind's
    /// required registers are present.
    fn try_materialise(&mut self, id: Id) {
        let Some(fields) = self.incomplete.get(&id) else {
            return;
        };
        let Some(kind) = fields.first().map(Field::kind) else {
            return;
        };
        let has = |name: &str| fields.iter().any(|field| field.key().name == name);
        if !has("created_at") || !kind.required().iter().all(|name| has(name)) {
            return;
        }
        let fields = self.incomplete.remove(&id).expect("checked above");
        match kind {
            Kind::Folder => {
                self.folders.insert(id, build_folder(id, &fields));
            }
            Kind::Project => {
                self.projects.insert(id, build_project(id, &fields));
            }
            Kind::Section => {
                self.sections.insert(id, build_section(id, &fields));
            }
            Kind::Task => {
                self.tasks.insert(id, build_task(id, &fields));
            }
            Kind::Checklist => {
                self.checklist.insert(id, build_checklist(id, &fields));
            }
            Kind::Template => {
                self.templates.insert(id, build_template(id, &fields));
            }
        }
    }
}

// ───────────── register ⇄ entity (defaults: the fork's new rows) ─────────────

fn deleted_field(kind: Kind, value: bool) -> Field {
    match kind {
        Kind::Folder => Field::Folder(FolderField::Deleted(value)),
        Kind::Project => Field::Project(ProjectField::Deleted(value)),
        Kind::Section => Field::Section(SectionField::Deleted(value)),
        Kind::Task => Field::Task(TaskField::Deleted(value)),
        Kind::Checklist => Field::Checklist(ChecklistField::Deleted(value)),
        Kind::Template => Field::Template(TemplateField::Deleted(value)),
    }
}

/// The `CreatedAt` among incomplete registers (materialisation requires it).
fn created_at(fields: &[Field]) -> i64 {
    fields
        .iter()
        .find_map(|field| match field {
            Field::Folder(FolderField::CreatedAt(t))
            | Field::Project(ProjectField::CreatedAt(t))
            | Field::Section(SectionField::CreatedAt(t))
            | Field::Task(TaskField::CreatedAt(t))
            | Field::Checklist(ChecklistField::CreatedAt(t))
            | Field::Template(TemplateField::CreatedAt(t)) => Some(*t),
            _ => None,
        })
        .unwrap_or_default()
}

/// A placeholder for a required register; always overwritten, since an
/// entity materialises only once its required registers are present.
fn placeholder_home() -> Home {
    Home {
        section: Id::NIL,
        key: String::new(),
    }
}

fn build_folder(id: Id, fields: &[Field]) -> Folder {
    // `createProjectFolder`.
    let mut folder = Folder {
        id,
        title: "New folder".to_owned(),
        parent: None,
        key: String::new(),
        created_at: created_at(fields),
    };
    for field in fields {
        if let Field::Folder(f) = field {
            set_folder(&mut folder, f);
        }
    }
    folder
}

fn set_folder(folder: &mut Folder, field: &FolderField) {
    match field {
        FolderField::Title(v) => folder.title = v.clone(),
        FolderField::Parent(v) => folder.parent = *v,
        FolderField::Key(v) => folder.key = v.clone(),
        FolderField::CreatedAt(v) => folder.created_at = *v,
        FolderField::Deleted(_) => {}
    }
}

fn folder_field(folder: &Folder, name: &str) -> Option<Field> {
    let f = match name {
        "title" => FolderField::Title(folder.title.clone()),
        "parent" => FolderField::Parent(folder.parent),
        "key" => FolderField::Key(folder.key.clone()),
        "created_at" => FolderField::CreatedAt(folder.created_at),
        "deleted" => FolderField::Deleted(false),
        _ => return None,
    };
    Some(Field::Folder(f))
}

fn build_project(id: Id, fields: &[Field]) -> Project {
    // `createProject`.
    let mut project = Project {
        id,
        title: "New project".to_owned(),
        icon: String::new(),
        color: None,
        inbox: false,
        parent: None,
        default_assignee: None,
        key: String::new(),
        created_at: created_at(fields),
        created_by: Creator::default(),
    };
    for field in fields {
        if let Field::Project(f) = field {
            set_project(&mut project, f);
        }
    }
    project
}

fn set_project(project: &mut Project, field: &ProjectField) {
    match field {
        ProjectField::Title(v) => project.title = v.clone(),
        ProjectField::Icon(v) => project.icon = v.clone(),
        ProjectField::Color(v) => project.color = v.clone(),
        ProjectField::Inbox(v) => project.inbox = *v,
        ProjectField::Parent(v) => project.parent = *v,
        ProjectField::DefaultAssignee(v) => project.default_assignee = *v,
        ProjectField::Key(v) => project.key = v.clone(),
        ProjectField::CreatedAt(v) => project.created_at = *v,
        ProjectField::CreatedBy(v) => project.created_by = *v,
        ProjectField::Deleted(_) => {}
    }
}

fn project_field(project: &Project, name: &str) -> Option<Field> {
    let f = match name {
        "title" => ProjectField::Title(project.title.clone()),
        "icon" => ProjectField::Icon(project.icon.clone()),
        "color" => ProjectField::Color(project.color.clone()),
        "inbox" => ProjectField::Inbox(project.inbox),
        "parent" => ProjectField::Parent(project.parent),
        "default_assignee" => ProjectField::DefaultAssignee(project.default_assignee),
        "key" => ProjectField::Key(project.key.clone()),
        "created_at" => ProjectField::CreatedAt(project.created_at),
        "created_by" => ProjectField::CreatedBy(project.created_by),
        "deleted" => ProjectField::Deleted(false),
        _ => return None,
    };
    Some(Field::Project(f))
}

fn build_section(id: Id, fields: &[Field]) -> Section {
    // `createProjectSection` (the title is always given there).
    let mut section = Section {
        id,
        project: Id::NIL,
        title: String::new(),
        key: String::new(),
        created_at: created_at(fields),
        created_by: Creator::default(),
    };
    for field in fields {
        if let Field::Section(f) = field {
            set_section(&mut section, f);
        }
    }
    section
}

fn set_section(section: &mut Section, field: &SectionField) {
    match field {
        SectionField::Project(v) => section.project = *v,
        SectionField::Title(v) => section.title = v.clone(),
        SectionField::Key(v) => section.key = v.clone(),
        SectionField::CreatedAt(v) => section.created_at = *v,
        SectionField::CreatedBy(v) => section.created_by = *v,
        SectionField::Deleted(_) => {}
    }
}

fn section_field(section: &Section, name: &str) -> Option<Field> {
    let f = match name {
        "project" => SectionField::Project(section.project),
        "title" => SectionField::Title(section.title.clone()),
        "key" => SectionField::Key(section.key.clone()),
        "created_at" => SectionField::CreatedAt(section.created_at),
        "created_by" => SectionField::CreatedBy(section.created_by),
        "deleted" => SectionField::Deleted(false),
        _ => return None,
    };
    Some(Field::Section(f))
}

fn build_task(id: Id, fields: &[Field]) -> Task {
    // `createTask`: `lastToggledAt` = `createdAt` = now.
    let created_at = created_at(fields);
    let mut task = Task {
        id,
        title: String::new(),
        description: String::new(),
        state: TaskState::Todo,
        nature: Nature::Unknown,
        home: placeholder_home(),
        day: None,
        stash: None,
        assignee: Assignee::Unset,
        toggled_at: created_at,
        template: None,
        created_at,
        created_by: Creator::default(),
        trashed_at: None,
    };
    for field in fields {
        if let Field::Task(f) = field {
            set_task(&mut task, f);
        }
    }
    task
}

fn set_task(task: &mut Task, field: &TaskField) {
    match field {
        TaskField::Title(v) => task.title = v.clone(),
        TaskField::Description(v) => task.description = v.clone(),
        TaskField::State(v) => task.state = *v,
        TaskField::Nature(v) => task.nature = *v,
        TaskField::Home(v) => task.home = v.clone(),
        TaskField::Day(v) => task.day = v.clone(),
        TaskField::Stash(v) => task.stash = v.clone(),
        TaskField::Assignee(v) => task.assignee = *v,
        TaskField::ToggledAt(v) => task.toggled_at = *v,
        TaskField::Template(v) => task.template = *v,
        TaskField::CreatedAt(v) => task.created_at = *v,
        TaskField::CreatedBy(v) => task.created_by = *v,
        TaskField::TrashedAt(v) => task.trashed_at = *v,
        TaskField::Deleted(_) => {}
    }
}

fn task_field(task: &Task, name: &str) -> Option<Field> {
    let f = match name {
        "title" => TaskField::Title(task.title.clone()),
        "description" => TaskField::Description(task.description.clone()),
        "state" => TaskField::State(task.state),
        "nature" => TaskField::Nature(task.nature),
        "home" => TaskField::Home(task.home.clone()),
        "day" => TaskField::Day(task.day.clone()),
        "stash" => TaskField::Stash(task.stash.clone()),
        "assignee" => TaskField::Assignee(task.assignee),
        "toggled_at" => TaskField::ToggledAt(task.toggled_at),
        "template" => TaskField::Template(task.template),
        "created_at" => TaskField::CreatedAt(task.created_at),
        "created_by" => TaskField::CreatedBy(task.created_by),
        "trashed_at" => TaskField::TrashedAt(task.trashed_at),
        "deleted" => TaskField::Deleted(false),
        _ => return None,
    };
    Some(Field::Task(f))
}

fn build_checklist(id: Id, fields: &[Field]) -> ChecklistItem {
    // `createItem`.
    let mut item = ChecklistItem {
        id,
        parent: ChecklistParent::Task(Id::NIL),
        text: String::new(),
        done: false,
        checked_at: None,
        key: String::new(),
        created_at: created_at(fields),
        created_by: Creator::default(),
    };
    for field in fields {
        if let Field::Checklist(f) = field {
            set_checklist(&mut item, f);
        }
    }
    item
}

fn set_checklist(item: &mut ChecklistItem, field: &ChecklistField) {
    match field {
        ChecklistField::Parent(v) => item.parent = *v,
        ChecklistField::Text(v) => item.text = v.clone(),
        ChecklistField::Done(v) => item.done = *v,
        ChecklistField::CheckedAt(v) => item.checked_at = *v,
        ChecklistField::Key(v) => item.key = v.clone(),
        ChecklistField::CreatedAt(v) => item.created_at = *v,
        ChecklistField::CreatedBy(v) => item.created_by = *v,
        ChecklistField::Deleted(_) => {}
    }
}

fn checklist_field(item: &ChecklistItem, name: &str) -> Option<Field> {
    let f = match name {
        "parent" => ChecklistField::Parent(item.parent),
        "text" => ChecklistField::Text(item.text.clone()),
        "done" => ChecklistField::Done(item.done),
        "checked_at" => ChecklistField::CheckedAt(item.checked_at),
        "key" => ChecklistField::Key(item.key.clone()),
        "created_at" => ChecklistField::CreatedAt(item.created_at),
        "created_by" => ChecklistField::CreatedBy(item.created_by),
        "deleted" => ChecklistField::Deleted(false),
        _ => return None,
    };
    Some(Field::Checklist(f))
}

fn build_template(id: Id, fields: &[Field]) -> Template {
    // `createTaskTemplate`: `lastGeneratedAt` = `repeatRuleDtStart` = now.
    let start = fields
        .iter()
        .find_map(|field| match field {
            Field::Template(TemplateField::Start(d)) => Some(*d),
            _ => None,
        })
        .unwrap_or(LocalDate::MIN);
    let mut template = Template {
        id,
        title: "New template".to_owned(),
        description: String::new(),
        rule: String::new(),
        start,
        home: placeholder_home(),
        nature: Nature::Unknown,
        assignee: Assignee::Unset,
        checkpoint: start,
        created_at: created_at(fields),
        created_by: Creator::default(),
    };
    for field in fields {
        if let Field::Template(f) = field {
            set_template(&mut template, f);
        }
    }
    template
}

fn set_template(template: &mut Template, field: &TemplateField) {
    match field {
        TemplateField::Title(v) => template.title = v.clone(),
        TemplateField::Description(v) => template.description = v.clone(),
        TemplateField::Rule(v) => template.rule = v.clone(),
        TemplateField::Start(v) => template.start = *v,
        TemplateField::Home(v) => template.home = v.clone(),
        TemplateField::Nature(v) => template.nature = *v,
        TemplateField::Assignee(v) => template.assignee = *v,
        TemplateField::Checkpoint(v) => template.checkpoint = *v,
        TemplateField::CreatedAt(v) => template.created_at = *v,
        TemplateField::CreatedBy(v) => template.created_by = *v,
        TemplateField::Deleted(_) => {}
    }
}

fn template_field(template: &Template, name: &str) -> Option<Field> {
    let f = match name {
        "title" => TemplateField::Title(template.title.clone()),
        "description" => TemplateField::Description(template.description.clone()),
        "rule" => TemplateField::Rule(template.rule.clone()),
        "start" => TemplateField::Start(template.start),
        "home" => TemplateField::Home(template.home.clone()),
        "nature" => TemplateField::Nature(template.nature),
        "assignee" => TemplateField::Assignee(template.assignee),
        "checkpoint" => TemplateField::Checkpoint(template.checkpoint),
        "created_at" => TemplateField::CreatedAt(template.created_at),
        "created_by" => TemplateField::CreatedBy(template.created_by),
        "deleted" => TemplateField::Deleted(false),
        _ => return None,
    };
    Some(Field::Template(f))
}
