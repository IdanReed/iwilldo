//! What every pane shows, in order, and the focus geometry over it (ADR
//! 0003 §Focus geometry). The view model and the commands both read a
//! [`Screen`], so focus and `Move*` act on exactly what is shown.
//!
//! Columns, left to right: the sources pane (the entries, then the selected
//! source's lists, stacked), the plan's day columns (two weeks: seven
//! columns of two stacked days, week 1 above week 2; Today: one), and the
//! detail's checklist. An open search or trash overlay is one column of its
//! own. In a list, focus runs over the todo rows (or the placeholder when
//! there are none), then upcoming occurrences, then done rows unless folded.

use std::collections::BTreeMap;

use iwilldo_domain::query::{self, SectionItem};
use iwilldo_domain::{Assignee, Id, LocalDate, SpaceData, Task, TaskState, UserId};

use crate::event::{DropAt, Edge, PlanMode, RowRef, Source};

use super::host::Host;
use super::rows::{self, Item, ListKey, Row, list_target, row_ref};
use super::state::{Focus, Overlay, Pane, Prefs, prefs};

/// One list as shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListModel {
    pub key: ListKey,
    pub todo: Vec<Item>,
    /// Upcoming occurrences (day lists only).
    pub upcoming: Vec<Item>,
    pub done: Vec<Item>,
    pub folded: bool,
}

impl ListModel {
    fn new(key: ListKey) -> ListModel {
        ListModel {
            key,
            todo: Vec::new(),
            upcoming: Vec::new(),
            done: Vec::new(),
            folded: false,
        }
    }

    /// Whether an empty list shows a placeholder row (a focus and drop
    /// target): sections, days, the stash and checklists.
    pub fn placeholder(&self) -> bool {
        self.todo.is_empty()
            && matches!(
                self.key,
                ListKey::Section(_) | ListKey::Day(_) | ListKey::Stash | ListKey::Checklist(_)
            )
    }

    /// Rows in focus order.
    pub fn rows(&self) -> Vec<RowRef> {
        let mut rows: Vec<RowRef> = self.todo.iter().map(|&i| row_ref(self.key, i)).collect();
        if self.placeholder() {
            rows.push(row_ref(self.key, Item::Placeholder));
        }
        rows.extend(self.upcoming.iter().map(|&i| row_ref(self.key, i)));
        if !self.folded {
            rows.extend(self.done.iter().map(|&i| row_ref(self.key, i)));
        }
        rows
    }
}

/// A sources-pane entry.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub row: Row,
    pub source: Option<Source>,
    pub depth: u32,
    pub has_children: bool,
    pub expanded: bool,
}

impl Entry {
    pub fn row_ref(&self) -> RowRef {
        let item = match self.row {
            Row::TodayEntry => Item::Project(rows::today_entry_id()),
            Row::StashEntry => Item::Project(rows::stash_entry_id()),
            Row::Project(id) => Item::Project(id),
            Row::Folder(id) => Item::Folder(id),
            _ => Item::Placeholder,
        };
        row_ref(ListKey::Tree, item)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DayModel {
    pub date: LocalDate,
    pub list: ListModel,
}

/// One stacked list of a column.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Segment {
    pub key: ListKey,
    pub rows: Vec<RowRef>,
    /// `rows[..movable]` are the list's todo items (move and drop anchors).
    pub movable: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    pub pane: Pane,
    pub segments: Vec<Segment>,
    /// A plan column's weekday (0 = Monday) in two-weeks mode.
    pub weekday: Option<usize>,
}

/// A position in the geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pos {
    pub col: usize,
    pub seg: usize,
    pub row: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Screen {
    pub today: LocalDate,
    pub prefs: Prefs,
    pub me: Option<UserId>,
    /// The selected source (an unknown project falls back to Today).
    pub source: Source,
    pub entries: Vec<Entry>,
    pub source_lists: Vec<ListModel>,
    pub plan_mode: PlanMode,
    pub plan_days: Vec<DayModel>,
    /// The detail pane's row and checklist.
    pub detail: Option<RowRef>,
    pub checklist: Option<ListModel>,
    /// Search hits or trashed tasks, while that overlay is open.
    pub overlay_rows: Vec<RowRef>,
    pub columns: Vec<Column>,
    pub capture_only: bool,
}

/// The Yours/All filter.
pub(crate) struct Filter {
    me: Option<UserId>,
    yours: bool,
}

impl Filter {
    pub fn shows(&self, assignee: Assignee) -> bool {
        match self.me {
            Some(me) => query::visible(assignee, me, self.yours),
            None => true,
        }
    }

    fn task(&self, space: &SpaceData, id: Id) -> bool {
        space.tasks.get(&id).is_some_and(|t| self.shows(t.assignee))
    }
}

pub(crate) fn build(h: &dyn Host) -> Screen {
    let prefs = prefs(h);
    let today = h.today();
    let me = h.me();
    let ui = h.ui();
    let capture_only = h.capture_only();
    let mut screen = Screen {
        today,
        me,
        source: prefs.source.clone(),
        entries: Vec::new(),
        source_lists: Vec::new(),
        plan_mode: prefs.plan_mode,
        plan_days: Vec::new(),
        detail: None,
        checklist: None,
        overlay_rows: Vec::new(),
        columns: Vec::new(),
        capture_only,
        prefs,
    };
    let Some(space) = h.space() else {
        return screen;
    };
    if capture_only {
        return screen;
    }
    let filter = Filter {
        me,
        yours: screen.prefs.yours,
    };
    screen.source = resolve_source(space, &screen.prefs.source);
    screen.entries = entries(space, &screen.prefs);
    screen.source_lists = source_lists(space, today, &screen.source, &screen.prefs, &filter);
    let from = match screen.plan_mode {
        PlanMode::TwoWeeks => ui.plan_from.unwrap_or(today.monday()),
        PlanMode::Today => today,
    };
    let days = match screen.plan_mode {
        PlanMode::TwoWeeks => 14,
        PlanMode::Today => 1,
    };
    screen.plan_days = query::plan(space, from, days)
        .into_iter()
        .map(|day| DayModel {
            date: day.date,
            list: day_model(space, day.date, &day.list, &day.upcoming, &filter),
        })
        .collect();
    screen.detail = ui.detail.clone().filter(|row| detail_exists(space, row));
    screen.checklist = screen
        .detail
        .as_ref()
        .and_then(rows::parse)
        .and_then(|row| row.item_id())
        .and_then(|id| checklist_model(space, id));
    screen.overlay_rows = match &ui.overlay {
        Some(Overlay::Search { results, .. }) => results
            .iter()
            .filter(|id| space.tasks.get(id).is_some_and(|t| t.trashed_at.is_none()))
            .map(|&id| row_ref(ListKey::Search, Item::Task(id)))
            .collect(),
        Some(Overlay::Trash) => query::trash_list(space)
            .into_iter()
            .map(|id| row_ref(ListKey::Trash, Item::Task(id)))
            .collect(),
        _ => Vec::new(),
    };
    screen.columns = columns(&screen, ui.overlay.as_ref());
    screen
}

/// A project source that no longer exists (or is the inbox) resolves to
/// Today (or Inbox).
pub(crate) fn resolve_source(space: &SpaceData, source: &Source) -> Source {
    match source {
        Source::Project { id } => match id.parse::<Id>() {
            Ok(id) if id == rows::inbox(space) => Source::Inbox,
            Ok(id) if space.projects.contains_key(&id) => source.clone(),
            _ => Source::Today,
        },
        other => other.clone(),
    }
}

fn detail_exists(space: &SpaceData, row: &RowRef) -> bool {
    match rows::parse(row) {
        Some(Row::Task { id, .. }) => space.tasks.get(&id).is_some_and(|t| t.trashed_at.is_none()),
        Some(Row::Template(id)) => space.templates.contains_key(&id),
        Some(Row::Upcoming { template, .. }) => space.templates.contains_key(&template),
        _ => false,
    }
}

fn entries(space: &SpaceData, prefs: &Prefs) -> Vec<Entry> {
    let mut entries = vec![Entry {
        row: Row::TodayEntry,
        source: Some(Source::Today),
        depth: 0,
        has_children: false,
        expanded: false,
    }];
    if space.projects.contains_key(&rows::inbox(space)) {
        entries.push(Entry {
            row: Row::Project(rows::inbox(space)),
            source: Some(Source::Inbox),
            depth: 0,
            has_children: false,
            expanded: false,
        });
    }
    entries.push(Entry {
        row: Row::StashEntry,
        source: Some(Source::Stash),
        depth: 0,
        has_children: false,
        expanded: false,
    });
    let nodes = query::tree(space);
    let mut hidden_below: Option<u32> = None;
    for (i, node) in nodes.iter().enumerate() {
        if let Some(depth) = hidden_below {
            if node.depth > depth {
                continue;
            }
            hidden_below = None;
        }
        let has_children = nodes.get(i + 1).is_some_and(|n| n.parent == Some(node.id));
        let expanded = !prefs.collapsed.contains(&node.id);
        if has_children && !expanded {
            hidden_below = Some(node.depth);
        }
        let (row, source) = match node.kind {
            query::TreeKind::Folder => (Row::Folder(node.id), None),
            query::TreeKind::Project => (
                Row::Project(node.id),
                Some(Source::Project {
                    id: node.id.to_string(),
                }),
            ),
        };
        entries.push(Entry {
            row,
            source,
            depth: node.depth,
            has_children,
            expanded,
        });
    }
    entries
}

fn task_items(ids: &[Id], space: &SpaceData, filter: &Filter) -> Vec<Item> {
    ids.iter()
        .filter(|&&id| filter.task(space, id))
        .map(|&id| Item::Task(id))
        .collect()
}

fn section_model(space: &SpaceData, section: Id, prefs: &Prefs, filter: &Filter) -> ListModel {
    let view = query::section_items(space, section);
    let mut list = ListModel::new(ListKey::Section(section));
    list.todo = view
        .todo
        .iter()
        .filter(|item| match item {
            SectionItem::Task(id) => filter.task(space, *id),
            SectionItem::Template(_) => true,
        })
        .map(|item| match *item {
            SectionItem::Task(id) => Item::Task(id),
            SectionItem::Template(id) => Item::Template(id),
        })
        .collect();
    list.done = task_items(&view.done, space, filter);
    list.folded = prefs.folded.contains(&section);
    list
}

fn day_model(
    space: &SpaceData,
    date: LocalDate,
    view: &query::ListView<Id>,
    upcoming: &[query::Upcoming],
    filter: &Filter,
) -> ListModel {
    let mut list = ListModel::new(ListKey::Day(date));
    list.todo = task_items(&view.todo, space, filter);
    list.done = task_items(&view.done, space, filter);
    list.upcoming = upcoming
        .iter()
        .filter(|u| filter.shows(upcoming_assignee(space, u.template)))
        .map(|u| Item::Upcoming(u.template, u.date))
        .collect();
    list
}

/// The assignee an occurrence will get: the template's, else its project's
/// default.
pub(crate) fn upcoming_assignee(space: &SpaceData, template: Id) -> Assignee {
    let Some(t) = space.templates.get(&template) else {
        return Assignee::Unset;
    };
    if t.assignee != Assignee::Unset {
        return t.assignee;
    }
    space
        .project_of_section(t.home.section)
        .and_then(|p| p.default_assignee)
        .map_or(Assignee::Unset, Assignee::User)
}

fn source_lists(
    space: &SpaceData,
    today: LocalDate,
    source: &Source,
    prefs: &Prefs,
    filter: &Filter,
) -> Vec<ListModel> {
    match source {
        Source::Today => {
            let mut lists = Vec::new();
            let overdue = task_items(&query::overdue(space, today), space, filter);
            if !overdue.is_empty() {
                let mut list = ListModel::new(ListKey::Overdue);
                list.todo = overdue;
                lists.push(list);
            }
            let upcoming = if space.templates.is_empty() {
                Vec::new()
            } else {
                query::upcoming(space, today, today)
            };
            lists.push(day_model(
                space,
                today,
                &query::day_list(space, today),
                &upcoming,
                filter,
            ));
            lists
        }
        Source::Inbox => query::project_sections(space, rows::inbox(space))
            .into_iter()
            .map(|s| section_model(space, s, prefs, filter))
            .collect(),
        Source::Stash => {
            let view = query::stash_list(space);
            let mut list = ListModel::new(ListKey::Stash);
            list.todo = task_items(&view.todo, space, filter);
            list.done = task_items(&view.done, space, filter);
            vec![list]
        }
        Source::Project { id } => match id.parse::<Id>() {
            Ok(project) => query::project_sections(space, project)
                .into_iter()
                .map(|s| section_model(space, s, prefs, filter))
                .collect(),
            Err(_) => Vec::new(),
        },
    }
}

fn checklist_model(space: &SpaceData, parent: Id) -> Option<ListModel> {
    let parent_ref = rows::checklist_parent(space, parent)?;
    let mut list = ListModel::new(ListKey::Checklist(parent));
    list.todo = query::checklist(space, parent_ref)
        .into_iter()
        .map(Item::Checklist)
        .collect();
    Some(list)
}

fn segment(list: &ListModel) -> Segment {
    Segment {
        key: list.key,
        rows: list.rows(),
        movable: list.todo.len(),
    }
}

fn columns(screen: &Screen, overlay: Option<&Overlay>) -> Vec<Column> {
    match overlay {
        Some(Overlay::Search { .. }) | Some(Overlay::Trash) => {
            let key = match overlay {
                Some(Overlay::Search { .. }) => ListKey::Search,
                _ => ListKey::Trash,
            };
            return vec![Column {
                pane: Pane::Overlay,
                segments: vec![Segment {
                    key,
                    rows: screen.overlay_rows.clone(),
                    movable: 0,
                }],
                weekday: None,
            }];
        }
        Some(Overlay::Settings | Overlay::Help) => return Vec::new(),
        None => {}
    }
    let zen = screen.prefs.zen;
    let mut columns = Vec::new();
    if screen.prefs.sources_pane && !zen {
        let mut segments = vec![Segment {
            key: ListKey::Tree,
            rows: screen.entries.iter().map(Entry::row_ref).collect(),
            movable: 0,
        }];
        segments.extend(screen.source_lists.iter().map(segment));
        columns.push(Column {
            pane: Pane::Sources,
            segments,
            weekday: None,
        });
    }
    match screen.plan_mode {
        PlanMode::TwoWeeks if screen.plan_days.len() == 14 => {
            for weekday in 0..7 {
                columns.push(Column {
                    pane: Pane::Plan,
                    segments: vec![
                        segment(&screen.plan_days[weekday].list),
                        segment(&screen.plan_days[weekday + 7].list),
                    ],
                    weekday: Some(weekday),
                });
            }
        }
        _ => {
            for day in &screen.plan_days {
                columns.push(Column {
                    pane: Pane::Plan,
                    segments: vec![segment(&day.list)],
                    weekday: None,
                });
            }
        }
    }
    if screen.prefs.detail_pane
        && !zen
        && let Some(list) = &screen.checklist
    {
        columns.push(Column {
            pane: Pane::Detail,
            segments: vec![segment(list)],
            weekday: None,
        });
    }
    columns
}

impl Screen {
    pub fn row(&self, pos: Pos) -> &RowRef {
        &self.columns[pos.col].segments[pos.seg].rows[pos.row]
    }

    pub fn pane(&self, pos: Pos) -> Pane {
        self.columns[pos.col].pane
    }

    pub fn focus_at(&self, pos: Pos) -> Focus {
        Focus {
            row: self.row(pos).clone(),
            pane: self.pane(pos),
        }
    }

    pub fn segment(&self, pos: Pos) -> &Segment {
        &self.columns[pos.col].segments[pos.seg]
    }

    fn positions(&self) -> impl Iterator<Item = (Pos, &RowRef)> {
        self.columns.iter().enumerate().flat_map(|(col, column)| {
            column
                .segments
                .iter()
                .enumerate()
                .flat_map(move |(seg, segment)| {
                    segment
                        .rows
                        .iter()
                        .enumerate()
                        .map(move |(row, r)| (Pos { col, seg, row }, r))
                })
        })
    }

    /// Where a row is, preferring `pane`.
    pub fn find(&self, row: &RowRef, pane: Option<Pane>) -> Option<Pos> {
        let mut first = None;
        for (pos, r) in self.positions() {
            if r == row {
                if pane.is_none_or(|p| self.pane(pos) == p) {
                    return Some(pos);
                }
                first.get_or_insert(pos);
            }
        }
        first
    }

    pub fn locate(&self, focus: &Focus) -> Option<Pos> {
        self.find(&focus.row, Some(focus.pane))
    }

    pub fn contains(&self, row: &RowRef) -> bool {
        self.find(row, None).is_some()
    }

    /// Display order of every row (selections act in this order).
    pub fn order_of(&self, row: &RowRef) -> usize {
        self.positions()
            .position(|(_, r)| r == row)
            .unwrap_or(usize::MAX)
    }

    /// Where focus lands when nothing is focused: the plan's today column,
    /// else the plan's first column, else the first row anywhere.
    pub fn default_pos(&self) -> Option<Pos> {
        let today = rows::list_ref(ListKey::Day(self.today));
        for (pos, r) in self.positions() {
            if self.pane(pos) == Pane::Plan && r.list == today {
                return Some(pos);
            }
        }
        self.positions()
            .find(|(pos, _)| self.pane(*pos) == Pane::Plan)
            .or_else(|| self.positions().next())
            .map(|(pos, _)| pos)
    }

    pub fn down(&self, pos: Pos) -> Option<Pos> {
        let column = &self.columns[pos.col];
        if pos.row + 1 < column.segments[pos.seg].rows.len() {
            return Some(Pos {
                row: pos.row + 1,
                ..pos
            });
        }
        (pos.seg + 1..column.segments.len())
            .find(|&s| !column.segments[s].rows.is_empty())
            .map(|seg| Pos { seg, row: 0, ..pos })
    }

    pub fn up(&self, pos: Pos) -> Option<Pos> {
        if pos.row > 0 {
            return Some(Pos {
                row: pos.row - 1,
                ..pos
            });
        }
        let column = &self.columns[pos.col];
        (0..pos.seg)
            .rev()
            .find(|&s| !column.segments[s].rows.is_empty())
            .map(|seg| Pos {
                seg,
                row: column.segments[seg].rows.len() - 1,
                ..pos
            })
    }

    /// The same index in the adjacent column (clamped). Plan columns keep
    /// their week; entering the sources pane lands in its lists, not its
    /// entries, unless it has none.
    pub fn sideways(&self, pos: Pos, right: bool) -> Option<Pos> {
        let target = if right {
            pos.col + 1
        } else {
            pos.col.checked_sub(1)?
        };
        let to = self.columns.get(target)?;
        let from = &self.columns[pos.col];
        if from.weekday.is_some() && to.weekday.is_some() {
            let rows = to.segments[pos.seg].rows.len();
            return (rows > 0).then(|| Pos {
                col: target,
                seg: pos.seg,
                row: pos.row.min(rows - 1),
            });
        }
        let index = self.flat_index(pos);
        let candidates: Vec<(usize, usize)> = flat(to, false);
        let candidates = if candidates.is_empty() {
            flat(to, true)
        } else {
            candidates
        };
        let &(seg, row) = candidates.get(index.min(candidates.len().checked_sub(1)?))?;
        Some(Pos {
            col: target,
            seg,
            row,
        })
    }

    /// A row's index among its column's list rows (entries: among entries).
    fn flat_index(&self, pos: Pos) -> usize {
        let column = &self.columns[pos.col];
        if column.segments[pos.seg].key == ListKey::Tree {
            return pos.row;
        }
        column.segments[..pos.seg]
            .iter()
            .filter(|s| s.key != ListKey::Tree)
            .map(|s| s.rows.len())
            .sum::<usize>()
            + pos.row
    }

    /// The drop a `Move*` makes for the rows `moving`, the focused one at
    /// `pos` (ADR 0003 §Focus geometry); `None` where nothing can move.
    pub fn move_drop(&self, pos: Pos, moving: &[RowRef], dir: Dir, space: &SpaceData) -> Option<DropAt> {
        let segment = self.segment(pos);
        if pos.row >= segment.movable {
            return None;
        }
        let column = &self.columns[pos.col];
        let droppable = |s: &Segment| list_target(space, s.key).is_some();
        match dir {
            Dir::Down | Dir::Up => {
                let down = dir == Dir::Down;
                let movable = &segment.rows[..segment.movable];
                let next = if down {
                    // past the last moving row of this list
                    let last = movable
                        .iter()
                        .rposition(|r| moving.contains(r))
                        .unwrap_or(pos.row);
                    movable[last + 1..].iter().find(|r| !moving.contains(r))
                } else {
                    let first = movable
                        .iter()
                        .position(|r| moving.contains(r))
                        .unwrap_or(pos.row);
                    movable[..first].iter().rev().find(|r| !moving.contains(r))
                };
                if let Some(row) = next {
                    return Some(DropAt::Row {
                        row: row.clone(),
                        edge: if down { Edge::Bottom } else { Edge::Top },
                    });
                }
                if matches!(segment.key, ListKey::Checklist(_)) {
                    return None;
                }
                let others: Vec<usize> = if down {
                    (pos.seg + 1..column.segments.len()).collect()
                } else {
                    (0..pos.seg).rev().collect()
                };
                others
                    .into_iter()
                    .map(|s| &column.segments[s])
                    .find(|s| droppable(s))
                    .map(|s| DropAt::List {
                        list: rows::list_ref(s.key),
                        edge: if down { Edge::Top } else { Edge::Bottom },
                    })
            }
            Dir::Left | Dir::Right => {
                if matches!(segment.key, ListKey::Checklist(_)) {
                    return None;
                }
                let right = dir == Dir::Right;
                // Plan columns: the next day, wrapping between the weeks.
                if let Some(weekday) = column.weekday {
                    let (target_day, seg) = match (right, weekday, pos.seg) {
                        (true, 6, 0) => (Some(0), 1),
                        (false, 0, 1) => (Some(6), 0),
                        (true, d, s) if d < 6 => (Some(d + 1), s),
                        (false, d, s) if d > 0 => (Some(d - 1), s),
                        _ => (None, pos.seg),
                    };
                    if let Some(day) = target_day {
                        let col = self
                            .columns
                            .iter()
                            .position(|c| c.weekday == Some(day))?;
                        return Some(drop_at_index(&self.columns[col].segments[seg], pos.row));
                    }
                }
                let target = if right {
                    pos.col + 1
                } else {
                    pos.col.checked_sub(1)?
                };
                let to = self.columns.get(target)?;
                if to.weekday.is_some() && column.weekday.is_some() {
                    return Some(drop_at_index(&to.segments[pos.seg], pos.row));
                }
                let index = column.segments[..pos.seg]
                    .iter()
                    .filter(|s| droppable(s))
                    .map(|s| s.movable)
                    .sum::<usize>()
                    + pos.row;
                let mut skipped = 0;
                let targets: Vec<&Segment> = to.segments.iter().filter(|s| droppable(s)).collect();
                for (i, s) in targets.iter().enumerate() {
                    if index - skipped < s.movable {
                        return Some(DropAt::Row {
                            row: s.rows[index - skipped].clone(),
                            edge: Edge::Top,
                        });
                    }
                    skipped += s.movable;
                    if i + 1 == targets.len() {
                        return Some(DropAt::List {
                            list: rows::list_ref(s.key),
                            edge: Edge::Bottom,
                        });
                    }
                }
                None
            }
        }
    }
}

/// The row at `index` with edge `Top`, or the list's end.
fn drop_at_index(segment: &Segment, index: usize) -> DropAt {
    if index < segment.movable {
        DropAt::Row {
            row: segment.rows[index].clone(),
            edge: Edge::Top,
        }
    } else {
        DropAt::List {
            list: rows::list_ref(segment.key),
            edge: Edge::Bottom,
        }
    }
}

/// `(segment, row)` of a column's list rows (or its entries).
fn flat(column: &Column, tree: bool) -> Vec<(usize, usize)> {
    column
        .segments
        .iter()
        .enumerate()
        .filter(|(_, s)| (s.key == ListKey::Tree) == tree)
        .flat_map(|(seg, s)| (0..s.rows.len()).map(move |row| (seg, row)))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Per project: live todo tasks and overdue ones (the Yours/All filter
/// applied), in one pass; plus Today's and the stash's counts.
#[derive(Default)]
pub(crate) struct Counts {
    pub projects: BTreeMap<Id, (usize, usize)>,
    pub today: usize,
    pub overdue: usize,
    pub stash: usize,
}

pub(crate) fn counts(space: &SpaceData, today: LocalDate, filter: &Filter) -> Counts {
    let mut counts = Counts::default();
    let live = |t: &&Task| t.trashed_at.is_none() && t.state == TaskState::Todo;
    for task in space.tasks.values().filter(live) {
        if !filter.shows(task.assignee) {
            continue;
        }
        let day = task.day.as_ref().map(|d| d.date);
        if day == Some(today) {
            counts.today += 1;
        }
        let overdue = day.is_some_and(|d| d < today);
        if overdue {
            counts.overdue += 1;
        }
        if task.stash.is_some() {
            counts.stash += 1;
        }
        if let Some(section) = space.sections.get(&task.home.section) {
            let entry = counts.projects.entry(section.project).or_default();
            entry.0 += 1;
            if overdue {
                entry.1 += 1;
            }
        }
    }
    counts
}

impl Screen {
    pub fn filter(&self) -> Filter {
        Filter {
            me: self.me,
            yours: self.prefs.yours,
        }
    }
}
