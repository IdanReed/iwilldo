//! Row identity: `RowRef` (strings, as shells echo them) ⇄ ids, what a row
//! means for commands, and the drop sources and targets it stands for.

use iwilldo_domain::drop::{DropSource, DropTarget, Edge as DomainEdge};
use iwilldo_domain::ids::inbox_project_id;
use iwilldo_domain::{ChecklistParent, Id, LocalDate, SpaceData};

use crate::event::{DropAt, Edge, ItemRef, ListRef, RowRef};

/// The Today and Stash entries of the sources pane are `Project` rows with
/// these fixed ids (the Inbox entry is the inbox project's row).
pub(crate) fn today_entry_id() -> Id {
    Id::v5(Id::NIL, "source", "today")
}

pub(crate) fn stash_entry_id() -> Id {
    Id::v5(Id::NIL, "source", "stash")
}

/// A list, with parsed ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ListKey {
    Section(Id),
    Day(LocalDate),
    Stash,
    Overdue,
    Search,
    Trash,
    Tree,
    /// A task's or template's checklist.
    Checklist(Id),
}

pub(crate) fn list_key(list: &ListRef) -> Option<ListKey> {
    Some(match list {
        ListRef::Section { id } => ListKey::Section(id.parse().ok()?),
        ListRef::Day { date } => ListKey::Day(date.parse().ok()?),
        ListRef::Stash => ListKey::Stash,
        ListRef::Overdue => ListKey::Overdue,
        ListRef::Search => ListKey::Search,
        ListRef::Trash => ListKey::Trash,
        ListRef::Tree => ListKey::Tree,
        ListRef::Checklist { parent } => ListKey::Checklist(parent.parse().ok()?),
    })
}

pub(crate) fn list_ref(key: ListKey) -> ListRef {
    match key {
        ListKey::Section(id) => ListRef::Section { id: id.to_string() },
        ListKey::Day(date) => ListRef::Day {
            date: date.to_string(),
        },
        ListKey::Stash => ListRef::Stash,
        ListKey::Overdue => ListRef::Overdue,
        ListKey::Search => ListRef::Search,
        ListKey::Trash => ListRef::Trash,
        ListKey::Tree => ListRef::Tree,
        ListKey::Checklist(id) => ListRef::Checklist {
            parent: id.to_string(),
        },
    }
}

/// An item, with parsed ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Item {
    Task(Id),
    Template(Id),
    Upcoming(Id, LocalDate),
    Checklist(Id),
    Folder(Id),
    Project(Id),
    Placeholder,
}

pub(crate) fn item(item: &ItemRef) -> Option<Item> {
    Some(match item {
        ItemRef::Task { id } => Item::Task(id.parse().ok()?),
        ItemRef::Template { id } => Item::Template(id.parse().ok()?),
        ItemRef::Upcoming { template, date } => {
            Item::Upcoming(template.parse().ok()?, date.parse().ok()?)
        }
        ItemRef::ChecklistItem { id } => Item::Checklist(id.parse().ok()?),
        ItemRef::Folder { id } => Item::Folder(id.parse().ok()?),
        ItemRef::Project { id } => Item::Project(id.parse().ok()?),
        ItemRef::Placeholder => Item::Placeholder,
    })
}

pub(crate) fn item_ref(item: Item) -> ItemRef {
    match item {
        Item::Task(id) => ItemRef::Task { id: id.to_string() },
        Item::Template(id) => ItemRef::Template { id: id.to_string() },
        Item::Upcoming(template, date) => ItemRef::Upcoming {
            template: template.to_string(),
            date: date.to_string(),
        },
        Item::Checklist(id) => ItemRef::ChecklistItem { id: id.to_string() },
        Item::Folder(id) => ItemRef::Folder { id: id.to_string() },
        Item::Project(id) => ItemRef::Project { id: id.to_string() },
        Item::Placeholder => ItemRef::Placeholder,
    }
}

pub(crate) fn row_ref(list: ListKey, item: Item) -> RowRef {
    RowRef {
        list: list_ref(list),
        item: item_ref(item),
    }
}

/// Where a task row is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TaskList {
    Section(Id),
    Day(LocalDate),
    Overdue,
    Stash,
    Search,
    Trash,
}

/// What a row means for commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Row {
    Task { id: Id, at: TaskList },
    Template(Id),
    Upcoming { template: Id, date: LocalDate },
    Checklist { id: Id, parent: Id },
    Placeholder(ListKey),
    /// A tree project (the inbox included).
    Project(Id),
    Folder(Id),
    TodayEntry,
    StashEntry,
}

pub(crate) fn parse(row: &RowRef) -> Option<Row> {
    let list = list_key(&row.list)?;
    let item = item(&row.item)?;
    Some(match (list, item) {
        (_, Item::Placeholder) => Row::Placeholder(list),
        (ListKey::Section(s), Item::Task(id)) => Row::Task {
            id,
            at: TaskList::Section(s),
        },
        (ListKey::Day(d), Item::Task(id)) => Row::Task {
            id,
            at: TaskList::Day(d),
        },
        (ListKey::Overdue, Item::Task(id)) => Row::Task {
            id,
            at: TaskList::Overdue,
        },
        (ListKey::Stash, Item::Task(id)) => Row::Task {
            id,
            at: TaskList::Stash,
        },
        (ListKey::Search, Item::Task(id)) => Row::Task {
            id,
            at: TaskList::Search,
        },
        (ListKey::Trash, Item::Task(id)) => Row::Task {
            id,
            at: TaskList::Trash,
        },
        (_, Item::Template(id)) => Row::Template(id),
        (_, Item::Upcoming(template, date)) => Row::Upcoming { template, date },
        (ListKey::Checklist(parent), Item::Checklist(id)) => Row::Checklist { id, parent },
        (ListKey::Tree, Item::Project(id)) if id == today_entry_id() => Row::TodayEntry,
        (ListKey::Tree, Item::Project(id)) if id == stash_entry_id() => Row::StashEntry,
        (ListKey::Tree, Item::Project(id)) => Row::Project(id),
        (ListKey::Tree, Item::Folder(id)) => Row::Folder(id),
        _ => return None,
    })
}

impl Row {
    /// The task a row stands for (live rows; the trash's too).
    pub fn task(self) -> Option<Id> {
        match self {
            Row::Task { id, .. } => Some(id),
            _ => None,
        }
    }

    /// The task or template a row stands for.
    pub fn item_id(self) -> Option<Id> {
        match self {
            Row::Task { id, .. } | Row::Template(id) => Some(id),
            _ => None,
        }
    }

    /// Day rows: in a day column or the overdue group.
    pub fn is_day_row(self) -> bool {
        matches!(
            self,
            Row::Task {
                at: TaskList::Day(_) | TaskList::Overdue,
                ..
            }
        )
    }

    pub fn is_stash_row(self) -> bool {
        matches!(
            self,
            Row::Task {
                at: TaskList::Stash,
                ..
            }
        )
    }
}

/// The checklist parent behind an id.
pub(crate) fn checklist_parent(space: &SpaceData, id: Id) -> Option<ChecklistParent> {
    if space.tasks.contains_key(&id) {
        Some(ChecklistParent::Task(id))
    } else if space.templates.contains_key(&id) {
        Some(ChecklistParent::Template(id))
    } else {
        None
    }
}

pub(crate) fn domain_edge(edge: Edge) -> DomainEdge {
    match edge {
        Edge::Top => DomainEdge::Top,
        Edge::Bottom => DomainEdge::Bottom,
    }
}

/// The drop source a dragged row stands for (`None`: not draggable).
pub(crate) fn drop_source(row: &RowRef) -> Option<DropSource> {
    Some(match parse(row)? {
        Row::Task { id, at } => match at {
            TaskList::Section(_) | TaskList::Search => DropSource::Task(id),
            TaskList::Day(_) | TaskList::Overdue => DropSource::DayEntry(id),
            TaskList::Stash => DropSource::StashEntry(id),
            TaskList::Trash => return None,
        },
        Row::Template(id) => DropSource::Template(id),
        Row::Checklist { id, .. } => DropSource::Checklist(id),
        _ => return None,
    })
}

/// The list container a list stands for as a drop target.
pub(crate) fn list_target(space: &SpaceData, list: ListKey) -> Option<DropTarget> {
    Some(match list {
        ListKey::Section(id) => DropTarget::Section(id),
        ListKey::Day(date) => DropTarget::Day(date),
        ListKey::Stash => DropTarget::Stash,
        ListKey::Checklist(parent) => match checklist_parent(space, parent)? {
            ChecklistParent::Task(id) => DropTarget::TaskChecklist(id),
            ChecklistParent::Template(id) => DropTarget::TemplateChecklist(id),
        },
        ListKey::Overdue | ListKey::Search | ListKey::Trash | ListKey::Tree => return None,
    })
}

/// A sources-pane entry as a drop target for tasks.
pub(crate) fn entry_target(space: &SpaceData, today: LocalDate, row: Row) -> Option<DropTarget> {
    Some(match row {
        Row::TodayEntry => DropTarget::Day(today),
        Row::StashEntry => DropTarget::Stash,
        Row::Project(id) => DropTarget::Project(id),
        Row::Folder(_) => return None,
        _ => return None,
    })
    .filter(|t| match t {
        DropTarget::Project(id) => space.projects.contains_key(id),
        _ => true,
    })
}

/// Where a drop of rows lands (`None`: nowhere a task can go).
pub(crate) fn drop_target(
    space: &SpaceData,
    today: LocalDate,
    at: &DropAt,
) -> Option<(DropTarget, DomainEdge)> {
    match at {
        DropAt::Row { row, edge } => {
            let target = match parse(row)? {
                Row::Task { id, at } => match at {
                    TaskList::Section(_) | TaskList::Search => DropTarget::Task(id),
                    TaskList::Day(_) | TaskList::Overdue => DropTarget::DayEntry(id),
                    TaskList::Stash => DropTarget::StashEntry(id),
                    TaskList::Trash => return None,
                },
                Row::Template(id) => DropTarget::Template(id),
                Row::Checklist { id, .. } => DropTarget::Checklist(id),
                Row::Placeholder(list) => list_target(space, list)?,
                entry @ (Row::Project(_) | Row::TodayEntry | Row::StashEntry | Row::Folder(_)) => {
                    entry_target(space, today, entry)?
                }
                Row::Upcoming { .. } => return None,
            };
            Some((target, domain_edge(*edge)))
        }
        DropAt::List { list, edge } => {
            Some((list_target(space, list_key(list)?)?, domain_edge(*edge)))
        }
        DropAt::Project { id, edge } => {
            let id: Id = id.parse().ok()?;
            let row = if id == today_entry_id() {
                Row::TodayEntry
            } else if id == stash_entry_id() {
                Row::StashEntry
            } else {
                Row::Project(id)
            };
            Some((entry_target(space, today, row)?, domain_edge(*edge)))
        }
    }
}

/// The list a drop target shows its rows in, and the row an item gets
/// there (focus follows moved rows).
pub(crate) fn landing(space: &SpaceData, target: DropTarget) -> Option<ListKey> {
    Some(match target {
        DropTarget::Task(id) => ListKey::Section(space.tasks.get(&id)?.home.section),
        DropTarget::Template(id) => ListKey::Section(space.templates.get(&id)?.home.section),
        DropTarget::DayEntry(id) => ListKey::Day(space.tasks.get(&id)?.day.as_ref()?.date),
        DropTarget::StashEntry(_) | DropTarget::Stash => ListKey::Stash,
        DropTarget::Checklist(id) => {
            ListKey::Checklist(space.checklist.get(&id)?.parent.id())
        }
        DropTarget::TaskChecklist(id) | DropTarget::TemplateChecklist(id) => ListKey::Checklist(id),
        DropTarget::Section(id) => ListKey::Section(id),
        DropTarget::Project(id) => {
            ListKey::Section(*iwilldo_domain::query::project_sections(space, id).first()?)
        }
        DropTarget::Day(date) => ListKey::Day(date),
    })
}

/// The inbox project of a space.
pub(crate) fn inbox(space: &SpaceData) -> Id {
    inbox_project_id(space.id)
}
