//! What every pane shows, in order, and the focus geometry over it (ADR
//! 0003 §Focus geometry). The view model and the commands both read a
//! [`Screen`], so focus and `Move*` act on exactly what is shown.
//!
//! Columns, left to right (docs/layout.md §Focus geometry), the way the
//! arrangement's flows lay them out: the tree; the selected source's lists
//! (one column down, a column each across); the open stash; the plan
//! ([`plan_columns`]); the detail's checklist. An open search or trash
//! overlay is one column of its own. In a list, focus runs over the todo rows
//! (or the placeholder when there are none), then upcoming occurrences, then
//! done rows unless folded.

use std::collections::BTreeMap;

use iwilldo_domain::query::{self, SectionItem};
use iwilldo_domain::{Assignee, Id, LocalDate, SpaceData, Task, TaskState, UserId};

use crate::event::{DropAt, Edge, Flow, PlanMode, RowRef, Source};

use super::host::Host;
use super::period;
use super::placing::{self, Target};
use super::rows::{self, Item, ListKey, Row, row_ref};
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
    /// False for the neighbouring months' days of a month's grid.
    pub in_period: bool,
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

/// Lists focus runs through with up and down; never without rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    pub pane: Pane,
    pub segments: Vec<Segment>,
}

impl Column {
    pub fn is_tree(&self) -> bool {
        self.segments.iter().any(|s| s.key == ListKey::Tree)
    }

    fn position(&self, mut index: usize) -> Option<(usize, usize)> {
        let rows: usize = self.segments.iter().map(|s| s.rows.len()).sum();
        index = index.min(rows.checked_sub(1)?);
        for (seg, segment) in self.segments.iter().enumerate() {
            if index < segment.rows.len() {
                return Some((seg, index));
            }
            index -= segment.rows.len();
        }
        None
    }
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
    /// The Yours/All filter (data's).
    pub yours: bool,
    /// The selected source (an unknown project falls back to the Inbox).
    pub source: Source,
    pub entries: Vec<Entry>,
    pub source_lists: Vec<ListModel>,
    /// The stash column beside the selected source.
    pub stash: Option<ListModel>,
    pub plan_mode: PlanMode,
    /// Unfinished tasks of earlier days, above today (today mode, `None`
    /// when there are none).
    pub overdue: Option<ListModel>,
    pub plan_days: Vec<DayModel>,
    /// The detail pane's row and checklist.
    pub detail: Option<RowRef>,
    pub checklist: Option<ListModel>,
    /// Search hits or trashed tasks, while that overlay is open.
    pub overlay_rows: Vec<RowRef>,
    pub columns: Vec<Column>,
    /// Where the task being placed would go.
    pub target: Target,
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
    let mut prefs = prefs(h);
    // Placing needs the left side, and shows what the target is in.
    if let Some(placing) = &h.ui().placing {
        prefs.source = placing.source.clone();
        prefs.sources_pane = true;
        prefs.zen = false;
    }
    let prefs = prefs;
    let today = h.today();
    let me = h.me();
    let ui = h.ui();
    let capture_only = h.capture_only();
    let mut screen = Screen {
        today,
        me,
        yours: h.yours_only(),
        source: prefs.source.clone(),
        entries: Vec::new(),
        source_lists: Vec::new(),
        stash: None,
        overdue: None,
        plan_mode: prefs.plan_mode,
        plan_days: Vec::new(),
        detail: None,
        checklist: None,
        overlay_rows: Vec::new(),
        columns: Vec::new(),
        target: Target::default(),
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
        yours: screen.yours,
    };
    screen.source = resolve_source(space, &screen.prefs.source);
    screen.entries = entries(space, &screen.prefs);
    screen.source_lists = source_lists(space, &screen.source, &screen.prefs, &filter);
    if screen.prefs.stash_pane && screen.source != Source::Stash {
        screen.stash = Some(stash_model(space, &filter));
    }
    if screen.plan_mode == PlanMode::Today {
        let mut list = ListModel::new(ListKey::Overdue);
        list.todo = task_items(&query::overdue(space, today), space, &filter);
        screen.overdue = Some(list).filter(|l| !l.todo.is_empty());
    }
    let shown = period::shown(screen.plan_mode, ui.period, today);
    screen.plan_days = query::plan(space, shown.from, shown.days)
        .into_iter()
        .map(|day| DayModel {
            date: day.date,
            in_period: shown.in_period(day.date),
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
    if let Some(placing) = &ui.placing {
        screen.target = placing::target(placing, &screen);
    }
    screen
}

/// A project source that no longer exists (or is the inbox) resolves to
/// the Inbox.
pub(crate) fn resolve_source(space: &SpaceData, source: &Source) -> Source {
    match source {
        Source::Project { id } => match id.parse::<Id>() {
            Ok(id) if id == rows::inbox(space) => Source::Inbox,
            Ok(id) if space.projects.contains_key(&id) => source.clone(),
            _ => Source::Inbox,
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
    let mut entries = Vec::new();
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
        .project_of_section(space.home_section(&t.home))
        .and_then(|p| p.default_assignee)
        .map_or(Assignee::Unset, Assignee::User)
}

fn source_lists(
    space: &SpaceData,
    source: &Source,
    prefs: &Prefs,
    filter: &Filter,
) -> Vec<ListModel> {
    match source {
        Source::Inbox => query::project_sections(space, rows::inbox(space))
            .into_iter()
            .map(|s| section_model(space, s, prefs, filter))
            .collect(),
        Source::Stash => vec![stash_model(space, filter)],
        Source::Project { id } => match id.parse::<Id>() {
            Ok(project) => query::project_sections(space, project)
                .into_iter()
                .map(|s| section_model(space, s, prefs, filter))
                .collect(),
            Err(_) => Vec::new(),
        },
    }
}

fn stash_model(space: &SpaceData, filter: &Filter) -> ListModel {
    let view = query::stash_list(space);
    let mut list = ListModel::new(ListKey::Stash);
    list.todo = task_items(&view.todo, space, filter);
    list.done = task_items(&view.done, space, filter);
    list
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

/// The plan's lists by column. Down: overdue above today, and a column of
/// seven days per week. Across, and in a month either way: overdue beside
/// today, and a column per weekday with a segment per week.
fn plan_columns(screen: &Screen) -> Vec<Vec<Segment>> {
    let mut days = screen.plan_days.iter().map(|d| segment(&d.list));
    let down = screen.prefs.arrangement.plan == Flow::Down;
    match screen.plan_mode {
        PlanMode::Today => {
            let lists = screen.overdue.iter().map(segment).chain(days);
            if down {
                vec![lists.collect()]
            } else {
                lists.map(|list| vec![list]).collect()
            }
        }
        PlanMode::Week | PlanMode::TwoWeeks if down => {
            let days: Vec<Segment> = days.collect();
            days.chunks(7).map(<[Segment]>::to_vec).collect()
        }
        PlanMode::Week | PlanMode::TwoWeeks | PlanMode::Month => {
            let mut weekdays = vec![Vec::new(); 7];
            for column in (0..7).cycle() {
                let Some(day) = days.next() else { break };
                weekdays[column].push(day);
            }
            weekdays
        }
    }
}

fn columns(screen: &Screen, overlay: Option<&Overlay>) -> Vec<Column> {
    let mut columns = Vec::new();
    let mut push = |pane: Pane, segments: Vec<Segment>| {
        if segments.iter().any(|s| !s.rows.is_empty()) {
            columns.push(Column { pane, segments });
        }
    };
    let flat = |key: ListKey, rows: Vec<RowRef>| Segment {
        key,
        rows,
        movable: 0,
    };
    match overlay {
        Some(Overlay::Search { .. }) => {
            push(
                Pane::Overlay,
                vec![flat(ListKey::Search, screen.overlay_rows.clone())],
            );
            return columns;
        }
        Some(Overlay::Trash) => {
            push(
                Pane::Overlay,
                vec![flat(ListKey::Trash, screen.overlay_rows.clone())],
            );
            return columns;
        }
        Some(Overlay::Settings | Overlay::Help) => return columns,
        None => {}
    }
    let zen = screen.prefs.zen;
    if screen.prefs.sources_pane && !zen {
        push(
            Pane::Sources,
            vec![flat(
                ListKey::Tree,
                screen.entries.iter().map(Entry::row_ref).collect(),
            )],
        );
        match screen.prefs.arrangement.sources {
            Flow::Down => push(
                Pane::Sources,
                screen.source_lists.iter().map(segment).collect(),
            ),
            Flow::Across => {
                for list in &screen.source_lists {
                    push(Pane::Sources, vec![segment(list)]);
                }
            }
        }
        if let Some(stash) = &screen.stash {
            push(Pane::Sources, vec![segment(stash)]);
        }
    }
    for column in plan_columns(screen) {
        push(Pane::Plan, column);
    }
    if screen.prefs.detail_pane
        && !zen
        && let Some(list) = &screen.checklist
    {
        push(Pane::Detail, vec![segment(list)]);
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

    /// Where a row is; no row is shown twice.
    pub fn find(&self, row: &RowRef) -> Option<Pos> {
        self.positions()
            .find(|(_, r)| *r == row)
            .map(|(pos, _)| pos)
    }

    pub fn locate(&self, focus: &Focus) -> Option<Pos> {
        self.find(&focus.row)
    }

    pub fn contains(&self, row: &RowRef) -> bool {
        self.find(row).is_some()
    }

    /// Display order of every row (selections act in this order).
    pub fn order_of(&self, row: &RowRef) -> usize {
        self.positions()
            .position(|(_, r)| r == row)
            .unwrap_or(usize::MAX)
    }

    /// Where focus enters the plan: the first row of [`Self::entry_day`].
    fn plan_pos(&self) -> Option<Pos> {
        let key = self.entry_day()?;
        self.positions()
            .map(|(pos, _)| pos)
            .find(|&pos| self.pane(pos) == Pane::Plan && self.segment(pos).key == key)
    }

    /// Where focus lands when nothing is focused: the plan, else the first
    /// row anywhere.
    pub fn default_pos(&self) -> Option<Pos> {
        self.plan_pos()
            .or_else(|| self.positions().next().map(|(pos, _)| pos))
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

    /// The adjacent column's row. Between plan columns the segment stays (the
    /// weekday in 2 weeks down, the week across and in a month); entering the plan lands on
    /// today, entering the tree on the selected entry, leaving it on the
    /// first row; anywhere else the index stays, clamped.
    pub fn sideways(&self, pos: Pos, right: bool) -> Option<Pos> {
        let col = if right {
            pos.col + 1
        } else {
            pos.col.checked_sub(1)?
        };
        let to = self.columns.get(col)?;
        let from = &self.columns[pos.col];
        if to.pane == Pane::Plan {
            if from.pane == Pane::Plan {
                let rows = to.segments.get(pos.seg)?.rows.len();
                return Some(Pos {
                    col,
                    seg: pos.seg,
                    row: pos.row.min(rows.checked_sub(1)?),
                });
            }
            // Back from the checklist: the task it belongs to.
            let shown = self
                .detail
                .as_ref()
                .filter(|_| from.pane == Pane::Detail)
                .and_then(|row| self.find(row))
                .filter(|p| p.col == col);
            return shown.or_else(|| self.plan_pos());
        }
        if to.is_tree()
            && let Some(row) = self
                .entries
                .iter()
                .position(|e| e.source.as_ref() == Some(&self.source))
        {
            return Some(Pos { col, seg: 0, row });
        }
        let index = if from.is_tree() {
            0
        } else if from.pane == Pane::Plan {
            pos.row
        } else {
            from.segments[..pos.seg]
                .iter()
                .map(|s| s.rows.len())
                .sum::<usize>()
                + pos.row
        };
        let (seg, row) = to.position(index)?;
        Some(Pos { col, seg, row })
    }

    /// What a `Move*` does to the rows `moving`, the focused one at `pos`
    /// (docs/layout.md §Moving); `None` where nothing moves.
    pub fn move_to(&self, pos: Pos, moving: &[RowRef], dir: Dir) -> Option<MoveTo> {
        let segment = self.segment(pos);
        if pos.row >= segment.movable {
            return None;
        }
        // Overdue rows only move on, into today: reordering them would
        // reschedule them to each other's past days.
        if segment.key != ListKey::Overdue
            && let Some(row) = neighbour(segment, pos.row, moving, dir)
        {
            return Some(MoveTo::Drop(DropAt::Row {
                row: row.clone(),
                edge: if dir == Dir::Down {
                    Edge::Bottom
                } else {
                    Edge::Top
                },
            }));
        }
        match segment.key {
            ListKey::Section(_) => match dir {
                Dir::Down => self.section_beside(segment.key, 1).map(into_top),
                Dir::Up => self.section_beside(segment.key, -1).map(into_end),
                Dir::Right => self.entry_day().map(into_end),
                Dir::Left => None,
            },
            ListKey::Stash if dir == Dir::Right => self.entry_day().map(into_end),
            ListKey::Overdue => match dir {
                // Today is below, or beside.
                Dir::Right if self.prefs.arrangement.plan == Flow::Down => None,
                Dir::Down | Dir::Right => self
                    .day(self.today)
                    .map(|_| into_top(ListKey::Day(self.today))),
                Dir::Left => Some(MoveTo::Unschedule),
                Dir::Up => None,
            },
            ListKey::Day(date) => self.move_from_day(date, pos.row, dir),
            _ => None,
        }
    }

    fn move_from_day(&self, date: LocalDate, row: usize, dir: Dir) -> Option<MoveTo> {
        // Days on: past a list's end, and sideways.
        let (along, across) = match self.plan_mode {
            PlanMode::Today => {
                return (dir == Dir::Left).then_some(MoveTo::Unschedule);
            }
            PlanMode::Week | PlanMode::TwoWeeks if self.prefs.arrangement.plan == Flow::Down => {
                (1, 7)
            }
            PlanMode::Week | PlanMode::TwoWeeks | PlanMode::Month => (7, 1),
        };
        let beside = |days: i32| self.day(date.add_days(days));
        match dir {
            Dir::Down => beside(along).map(|l| into_top(l.key)),
            Dir::Up => beside(-along).map(|l| into_end(l.key)),
            Dir::Right => beside(across).map(|l| at_index(l, row)),
            Dir::Left => Some(beside(-across).map_or(MoveTo::Unschedule, |l| at_index(l, row))),
        }
    }

    /// A shown day's list.
    fn day(&self, date: LocalDate) -> Option<&ListModel> {
        self.plan_days
            .iter()
            .find(|d| d.date == date)
            .map(|d| &d.list)
    }

    /// The day the left side leads to, for focus and for scheduling: today
    /// when it is shown, else the period's first day (in a month the 1st, not
    /// the neighbouring month's days above it).
    fn entry_day(&self) -> Option<ListKey> {
        self.day(self.today)
            .or_else(|| self.plan_days.iter().find(|d| d.in_period).map(|d| &d.list))
            .map(|l| l.key)
    }

    /// The section after (`1`) or before (`-1`) one of the selected source.
    fn section_beside(&self, key: ListKey, by: isize) -> Option<ListKey> {
        let at = self.source_lists.iter().position(|l| l.key == key)?;
        self.source_lists
            .get(at.checked_add_signed(by)?)
            .map(|l| l.key)
    }
}

/// What a `Move*` makes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MoveTo {
    Drop(DropAt),
    /// Off the plan's edge.
    Unschedule,
}

/// The todo row the moving ones trade places with, up or down in their list.
fn neighbour<'a>(
    segment: &'a Segment,
    row: usize,
    moving: &[RowRef],
    dir: Dir,
) -> Option<&'a RowRef> {
    let rows = &segment.rows[..segment.movable];
    let stays = |r: &&RowRef| !moving.contains(r);
    match dir {
        Dir::Down => {
            let last = rows.iter().rposition(|r| moving.contains(r)).unwrap_or(row);
            rows[last + 1..].iter().find(stays)
        }
        Dir::Up => {
            let first = rows.iter().position(|r| moving.contains(r)).unwrap_or(row);
            rows[..first].iter().rev().find(stays)
        }
        Dir::Left | Dir::Right => None,
    }
}

fn into_top(list: ListKey) -> MoveTo {
    MoveTo::Drop(DropAt::List {
        list: rows::list_ref(list),
        edge: Edge::Top,
    })
}

fn into_end(list: ListKey) -> MoveTo {
    MoveTo::Drop(DropAt::List {
        list: rows::list_ref(list),
        edge: Edge::Bottom,
    })
}

/// The todo row at `index` moves down for it; past the last, the list's end.
fn at_index(list: &ListModel, index: usize) -> MoveTo {
    match list.todo.get(index) {
        Some(&item) => MoveTo::Drop(DropAt::Row {
            row: row_ref(list.key, item),
            edge: Edge::Top,
        }),
        None => into_end(list.key),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// Per project: live todo tasks and overdue ones (the Yours/All filter
/// applied), in one pass; plus the space's overdue and stash counts.
#[derive(Default)]
pub(crate) struct Counts {
    pub projects: BTreeMap<Id, (usize, usize)>,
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
        let overdue = day.is_some_and(|d| d < today);
        if overdue {
            counts.overdue += 1;
        }
        if task.stash.is_some() {
            counts.stash += 1;
        }
        if let Some(section) = space.sections.get(&space.home_section(&task.home)) {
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
            yours: self.yours,
        }
    }
}
