//! Register values (ADR 0002 §Registers). Every replicated write sets one
//! field of one entity: a [`Write`] is `(id, Field)`, and `iwilldo-sync`
//! stamps it with an HLC to make a `Change`. One LWW register per
//! `(id, FieldKey)`; `home`, `day` and `stash` are single composite registers,
//! so a move is one atomic write (PLAN §3).
//!
//! Creation writes `CreatedAt` plus every field that differs from the
//! defaults (and always the required ones: see [`Kind::required`]). An entity
//! materialises once `CreatedAt` and its required fields are present, and
//! disappears for good once `Deleted(true)` is (deleted registers merge as
//! "true wins", so nothing resurrects a tombstone).

use serde::{Deserialize, Serialize};

use crate::date::LocalDate;
use crate::ids::{Id, UserId};
use crate::model::{
    Assignee, ChecklistParent, Creator, DayPlacement, Home, Nature, TaskState, TemplateLink,
};
use crate::order_key::OrderKey;

/// One field of one entity, with its new value.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Write {
    pub id: Id,
    pub field: Field,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Folder(FolderField),
    Project(ProjectField),
    Section(SectionField),
    Task(TaskField),
    Checklist(ChecklistField),
    Template(TemplateField),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderField {
    Title(String),
    Parent(Option<Id>),
    Key(OrderKey),
    CreatedAt(i64),
    Deleted(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectField {
    Title(String),
    Icon(String),
    Color(Option<String>),
    Inbox(bool),
    Parent(Option<Id>),
    DefaultAssignee(Option<UserId>),
    Key(OrderKey),
    CreatedAt(i64),
    CreatedBy(Creator),
    Deleted(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionField {
    Project(Id),
    Title(String),
    Key(OrderKey),
    CreatedAt(i64),
    CreatedBy(Creator),
    Deleted(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskField {
    Title(String),
    Description(String),
    State(TaskState),
    Nature(Nature),
    Home(Home),
    Day(Option<DayPlacement>),
    Stash(Option<OrderKey>),
    Assignee(Assignee),
    ToggledAt(i64),
    Template(Option<TemplateLink>),
    CreatedAt(i64),
    CreatedBy(Creator),
    TrashedAt(Option<i64>),
    Deleted(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecklistField {
    Parent(ChecklistParent),
    Text(String),
    Done(bool),
    CheckedAt(Option<i64>),
    Key(OrderKey),
    CreatedAt(i64),
    CreatedBy(Creator),
    Deleted(bool),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateField {
    Title(String),
    Description(String),
    Rule(String),
    Start(LocalDate),
    Home(Home),
    Nature(Nature),
    Assignee(Assignee),
    Checkpoint(LocalDate),
    CreatedAt(i64),
    CreatedBy(Creator),
    Deleted(bool),
}

/// The entity kind a field belongs to. An id has exactly one kind: a change
/// whose kind differs from the id's existing registers is invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folder,
    Project,
    Section,
    Task,
    Checklist,
    Template,
}

impl Kind {
    /// Registers an entity needs (besides `CreatedAt`) before it materialises.
    pub fn required(self) -> &'static [&'static str] {
        match self {
            Kind::Folder | Kind::Project => &[],
            Kind::Section => &["project"],
            Kind::Task => &["home"],
            Kind::Checklist => &["parent"],
            Kind::Template => &["home", "rule", "start"],
        }
    }
}

/// Identifies a register within an entity: the kind and the field's
/// snake_case name (its serde tag). Stored by `iwilldo-store` as
/// `"<kind>.<name>"`, e.g. `"task.home"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FieldKey {
    pub kind: Kind,
    pub name: &'static str,
}

impl FieldKey {
    /// `"<kind>.<name>"`.
    pub fn as_string(self) -> String {
        let kind = match self.kind {
            Kind::Folder => "folder",
            Kind::Project => "project",
            Kind::Section => "section",
            Kind::Task => "task",
            Kind::Checklist => "checklist",
            Kind::Template => "template",
        };
        format!("{kind}.{}", self.name)
    }

    /// Whether this is a `deleted` tombstone register ("true wins" merge).
    pub fn is_deleted(self) -> bool {
        self.name == "deleted"
    }
}

macro_rules! names {
    ($e:expr, $t:ident { $($v:ident => $n:literal),* $(,)? }) => {
        match $e { $($t::$v(..) => $n),* }
    };
}

impl Field {
    pub fn kind(&self) -> Kind {
        match self {
            Field::Folder(_) => Kind::Folder,
            Field::Project(_) => Kind::Project,
            Field::Section(_) => Kind::Section,
            Field::Task(_) => Kind::Task,
            Field::Checklist(_) => Kind::Checklist,
            Field::Template(_) => Kind::Template,
        }
    }

    pub fn key(&self) -> FieldKey {
        let name = match self {
            Field::Folder(f) => names!(f, FolderField {
                Title => "title", Parent => "parent", Key => "key",
                CreatedAt => "created_at", Deleted => "deleted",
            }),
            Field::Project(f) => names!(f, ProjectField {
                Title => "title", Icon => "icon", Color => "color", Inbox => "inbox",
                Parent => "parent", DefaultAssignee => "default_assignee", Key => "key",
                CreatedAt => "created_at", CreatedBy => "created_by", Deleted => "deleted",
            }),
            Field::Section(f) => names!(f, SectionField {
                Project => "project", Title => "title", Key => "key",
                CreatedAt => "created_at", CreatedBy => "created_by", Deleted => "deleted",
            }),
            Field::Task(f) => names!(f, TaskField {
                Title => "title", Description => "description", State => "state",
                Nature => "nature", Home => "home", Day => "day", Stash => "stash",
                Assignee => "assignee", ToggledAt => "toggled_at", Template => "template",
                CreatedAt => "created_at", CreatedBy => "created_by",
                TrashedAt => "trashed_at", Deleted => "deleted",
            }),
            Field::Checklist(f) => names!(f, ChecklistField {
                Parent => "parent", Text => "text", Done => "done", CheckedAt => "checked_at",
                Key => "key", CreatedAt => "created_at", CreatedBy => "created_by",
                Deleted => "deleted",
            }),
            Field::Template(f) => names!(f, TemplateField {
                Title => "title", Description => "description", Rule => "rule",
                Start => "start", Home => "home", Nature => "nature", Assignee => "assignee",
                Checkpoint => "checkpoint", CreatedAt => "created_at",
                CreatedBy => "created_by", Deleted => "deleted",
            }),
        };
        FieldKey {
            kind: self.kind(),
            name,
        }
    }

    /// `Some(true)` for a `Deleted(true)` tombstone of any kind.
    pub fn deleted_value(&self) -> Option<bool> {
        match self {
            Field::Folder(FolderField::Deleted(v))
            | Field::Project(ProjectField::Deleted(v))
            | Field::Section(SectionField::Deleted(v))
            | Field::Task(TaskField::Deleted(v))
            | Field::Checklist(ChecklistField::Deleted(v))
            | Field::Template(TemplateField::Deleted(v)) => Some(*v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_shape_is_stable() {
        let w = Write {
            id: Id::NIL,
            field: Field::Task(TaskField::Stash(None)),
        };
        assert_eq!(
            serde_json::to_string(&w).unwrap(),
            r#"{"id":"00000000-0000-0000-0000-000000000000","field":{"task":{"stash":null}}}"#
        );
        assert_eq!(w.field.key().as_string(), "task.stash");
        assert!(
            Field::Template(TemplateField::Deleted(true))
                .key()
                .is_deleted()
        );
    }
}
