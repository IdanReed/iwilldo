//! One space's data, materialised from its registers (ADR 0002 §SpaceData).
//! Every operation reads a `SpaceData` and returns [`Write`]s; a batch
//! (an MCP call with 100 entries, a multi-select action) applies each
//! operation's writes to a working copy before the next one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::fields::{Field, FieldKey, Write};
use crate::ids::{Id, SpaceId};
use crate::model::{
    AgentProfile, ChecklistItem, Folder, Member, MemberProfile, Project, Section, Task, Template,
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
        let _ = writes;
        todo!("A-domain")
    }

    /// The current value of one register, if the entity exists (materialised
    /// or incomplete). For a materialised entity every field has a value
    /// (written or default). Undo builds inverses from this.
    pub fn value(&self, id: Id, key: FieldKey) -> Option<Field> {
        let _ = (id, key);
        todo!("A-domain")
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
}
