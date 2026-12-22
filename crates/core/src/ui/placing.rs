//! Quick add's second step (docs/layout.md §Quick add): the named task is
//! put in a list by moving a target over the left side of the split. The
//! panes show the target's source meanwhile; no preference changes until the
//! task is placed, so cancelling has nothing to put back.

use iwilldo_domain::capture::{Capture, parse_capture};
use iwilldo_domain::ops::{self, NewTask, Position};
use iwilldo_domain::{Id, LocalDate, SpaceData, query};

use crate::Cmd;
use crate::event::{CommandId, Flow, ListRef, NavEvent, PointerEvent, Source};
use crate::view_model::PlacingVm;

use super::commands::{self, set_focus};
use super::edit;
use super::format;
use super::host::{Host, commit_with};
use super::rows::{self, Item, ListKey, Row, row_ref};
use super::screen::{self, Dir, Screen};
use super::state::{Focus, Pane};

/// The task being placed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placing {
    /// The line as typed, for going back to it.
    text: String,
    title: String,
    /// The source the panes show, instead of the selected one.
    pub source: Source,
    cursor: Cursor,
}

/// Where the arrows left off. What it stands for now is a [`Target`]: a
/// remote change can take the list or the entry away.
#[derive(Clone, Debug, PartialEq)]
enum Cursor {
    List(ListKey),
    Entry(Row),
}

/// What the cursor is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Target {
    /// The list Enter puts the task in.
    pub list: Option<ListKey>,
    /// The tree entry, while the cursor is in the tree.
    pub entry: Option<Row>,
}

/// Whether a named task is placed here: a phone and the quick-add popup have
/// no panes to place it in.
pub(crate) fn available(h: &dyn Host) -> bool {
    !h.capture_only() && !h.mobile()
}

/// The name is in: the first list of the selected source is the target, or
/// the section typed.
pub(crate) fn start(h: &mut dyn Host, text: &str, parsed: &Capture) {
    let Some(space) = h.space() else {
        return;
    };
    let selected = screen::build(h).source;
    let (source, list) = match parsed.section {
        Some(section) => (source_of(space, section), Some(ListKey::Section(section))),
        None => (selected.clone(), None),
    };
    let first = first_list(space, &source);
    let cursor = match list.or(first) {
        Some(list) => Cursor::List(list),
        None => Cursor::Entry(entry_row(space, &source)),
    };
    let placing = Placing {
        text: text.to_owned(),
        title: parsed.title.clone(),
        source,
        cursor,
    };
    if h.ui().overlay.is_some() {
        commands::close_overlay(h);
    }
    let ui = h.ui_mut();
    ui.editing = None;
    ui.dialog = None;
    ui.placing = Some(placing);
}

/// Commands while placing; every other one is ignored.
pub(crate) fn command(h: &mut dyn Host, command: CommandId) -> Cmd {
    use CommandId::*;
    let screen = screen::build(h);
    match command {
        FocusUp => step(h, &screen, Dir::Up),
        FocusDown => step(h, &screen, Dir::Down),
        FocusLeft => step(h, &screen, Dir::Left),
        FocusRight => step(h, &screen, Dir::Right),
        Open => return enter(h, &screen),
        ScheduleToday => {
            let day = h.today();
            return place(h, section(&screen), false, Some(day));
        }
        Escape => rename(h),
        _ => {}
    }
    Cmd::done()
}

pub(crate) fn pointer(h: &mut dyn Host, event: PointerEvent) -> Cmd {
    match event {
        // A row stands for its list, a tree entry for its first one.
        PointerEvent::Click { row, .. } => match rows::parse(&row) {
            Some(entry @ (Row::Project(_) | Row::StashEntry | Row::Folder(_))) => {
                go_to_entry(h, entry);
                let screen = screen::build(h);
                enter(h, &screen)
            }
            Some(_) => place_in(h, &row.list),
            None => Cmd::done(),
        },
        PointerEvent::ToggleExpanded { id } => {
            if let Ok(id) = id.parse() {
                commands::toggle_expanded(h, id);
            }
            Cmd::done()
        }
        _ => Cmd::done(),
    }
}

/// Navigation while placing: a click on a list, system back, and the
/// dividers. `Err` gives back what `nav` handles as usual.
pub(crate) fn nav(h: &mut dyn Host, event: NavEvent) -> Result<Cmd, NavEvent> {
    match event {
        NavEvent::PlaceIn { list } => Ok(place_in(h, &list)),
        NavEvent::Back => {
            rename(h);
            Ok(Cmd::done())
        }
        NavEvent::SetPlanShare { .. } | NavEvent::SetPaneSize { .. } => Err(event),
        _ => Ok(Cmd::done()),
    }
}

/// What the cursor is on, given what the screen shows: a list that is gone
/// gives way to the first one, and without any list the tree has it.
pub(crate) fn target(placing: &Placing, screen: &Screen) -> Target {
    let first = screen.source_lists.first().map(|l| l.key);
    let on_source = || {
        screen
            .entries
            .iter()
            .find(|e| e.source.as_ref() == Some(&screen.source))
            .map(|e| e.row)
    };
    match placing.cursor {
        Cursor::Entry(row) if screen.entries.iter().any(|e| e.row == row) => Target {
            list: first.filter(|_| !matches!(row, Row::Folder(_))),
            entry: Some(row),
        },
        Cursor::List(list) if columns(screen).iter().flatten().any(|&l| l == list) => Target {
            list: Some(list),
            entry: None,
        },
        _ => Target {
            list: first,
            entry: on_source().filter(|_| first.is_none()),
        },
    }
}

pub(crate) fn vm(placing: &Placing, screen: &Screen, space: &SpaceData) -> PlacingVm {
    PlacingVm {
        title: placing.title.clone(),
        destination: match (screen.target.list, screen.target.entry) {
            (Some(ListKey::Section(id)), _) => format::home(space, id),
            (Some(_), _) => "Stash".to_owned(),
            // Enter opens a folder.
            (None, Some(Row::Folder(_))) => String::new(),
            (None, _) => "Inbox".to_owned(),
        },
    }
}

// ───────────────────────────── the target ─────────────────────────────

/// The lists the target moves over, as they are laid out.
fn columns(screen: &Screen) -> Vec<Vec<ListKey>> {
    let lists = screen.source_lists.iter().map(|l| l.key);
    let mut columns: Vec<Vec<ListKey>> = match screen.prefs.arrangement.sources {
        Flow::Down => vec![lists.collect()],
        Flow::Across => lists.map(|l| vec![l]).collect(),
    };
    columns.extend(screen.stash.iter().map(|l| vec![l.key]));
    columns.retain(|c| !c.is_empty());
    columns
}

fn set_cursor(h: &mut dyn Host, cursor: Cursor) {
    if let Some(placing) = h.ui_mut().placing.as_mut() {
        placing.cursor = cursor;
    }
}

fn step(h: &mut dyn Host, screen: &Screen, dir: Dir) {
    match (screen.target.entry, screen.target.list) {
        (Some(entry), _) => step_tree(h, screen, entry, dir),
        (None, Some(list)) => step_lists(h, screen, list, dir),
        (None, None) => {}
    }
}

fn step_lists(h: &mut dyn Host, screen: &Screen, list: ListKey, dir: Dir) {
    let columns = columns(screen);
    let Some((col, at)) = columns
        .iter()
        .enumerate()
        .find_map(|(c, lists)| Some((c, lists.iter().position(|&l| l == list)?)))
    else {
        return;
    };
    let beside = |col: usize| {
        columns
            .get(col)
            .map(|lists| lists[at.min(lists.len() - 1)])
            .map(Cursor::List)
    };
    let next = match dir {
        Dir::Down => columns[col].get(at + 1).copied().map(Cursor::List),
        Dir::Up => at.checked_sub(1).map(|i| Cursor::List(columns[col][i])),
        Dir::Right => beside(col + 1),
        Dir::Left if col > 0 => beside(col - 1),
        Dir::Left => shown_entry(h, screen).map(Cursor::Entry),
    };
    if let Some(cursor) = next {
        set_cursor(h, cursor);
    }
}

fn step_tree(h: &mut dyn Host, screen: &Screen, entry: Row, dir: Dir) {
    let Some(at) = screen.entries.iter().position(|e| e.row == entry) else {
        return;
    };
    match dir {
        Dir::Up | Dir::Down => {
            let next = match dir {
                Dir::Up => at.checked_sub(1),
                _ => Some(at + 1),
            };
            if let Some(entry) = next.and_then(|i| screen.entries.get(i)) {
                go_to_entry(h, entry.row);
            }
        }
        Dir::Left | Dir::Right => match entry {
            Row::Folder(id) => {
                let e = &screen.entries[at];
                if e.has_children && e.expanded == (dir == Dir::Left) {
                    commands::toggle_expanded(h, id);
                }
            }
            _ if dir == Dir::Right => {
                if let Some(list) = screen.target.list {
                    set_cursor(h, Cursor::List(list));
                }
            }
            _ => {}
        },
    }
}

/// The cursor on a tree entry; a project or the stash shows its lists.
fn go_to_entry(h: &mut dyn Host, entry: Row) {
    let Some(space) = h.space() else {
        return;
    };
    let source = match entry {
        Row::StashEntry => Some(Source::Stash),
        Row::Project(id) => Some(project_source(space, id)),
        _ => None,
    };
    if let Some(placing) = h.ui_mut().placing.as_mut() {
        placing.cursor = Cursor::Entry(entry);
        if let Some(source) = source {
            placing.source = source;
        }
    }
}

/// The entry of the shown source, or of what it is folded away in.
fn shown_entry(h: &dyn Host, screen: &Screen) -> Option<Row> {
    let space = h.space()?;
    let shown = |row: Row| screen.entries.iter().any(|e| e.row == row).then_some(row);
    let row = entry_row(space, &screen.source);
    if let Some(row) = shown(row) {
        return Some(row);
    }
    let Row::Project(mut id) = row else {
        return None;
    };
    let tree = query::tree(space);
    while let Some(parent) = tree.iter().find(|n| n.id == id).and_then(|n| n.parent) {
        let row = if space.folders.contains_key(&parent) {
            Row::Folder(parent)
        } else {
            Row::Project(parent)
        };
        if let Some(row) = shown(row) {
            return Some(row);
        }
        id = parent;
    }
    screen.entries.first().map(|e| e.row)
}

fn project_source(space: &SpaceData, id: Id) -> Source {
    screen::resolve_source(space, &Source::Project { id: id.to_string() })
}

fn source_of(space: &SpaceData, section: Id) -> Source {
    match space.project_of_section(section) {
        Some(project) => project_source(space, project.id),
        None => Source::Inbox,
    }
}

fn entry_row(space: &SpaceData, source: &Source) -> Row {
    match source {
        Source::Stash => Row::StashEntry,
        Source::Inbox => Row::Project(rows::inbox(space)),
        Source::Project { id } => Row::Project(id.parse().unwrap_or(rows::inbox(space))),
    }
}

fn first_list(space: &SpaceData, source: &Source) -> Option<ListKey> {
    match entry_row(space, source) {
        Row::Project(id) => query::project_sections(space, id)
            .first()
            .map(|&s| ListKey::Section(s)),
        _ => Some(ListKey::Stash),
    }
}

/// Back to the name, as it was typed.
fn rename(h: &mut dyn Host) {
    if let Some(placing) = h.ui_mut().placing.take() {
        edit::open_capture(h, &placing.text);
    }
}

// ───────────────────────────── placing ─────────────────────────────

/// The target's section; the stash and a folder have none (the Inbox).
fn section(screen: &Screen) -> Option<Id> {
    match screen.target.list {
        Some(ListKey::Section(id)) => Some(id),
        _ => None,
    }
}

fn enter(h: &mut dyn Host, screen: &Screen) -> Cmd {
    match (screen.target.entry, screen.target.list) {
        (Some(Row::Folder(id)), _) => {
            commands::toggle_expanded(h, id);
            Cmd::done()
        }
        (_, list) => place(h, section(screen), list == Some(ListKey::Stash), None),
    }
}

fn place_in(h: &mut dyn Host, list: &ListRef) -> Cmd {
    match rows::list_key(list) {
        Some(ListKey::Section(id)) => place(h, Some(id), false, None),
        Some(ListKey::Stash) => place(h, None, true, None),
        Some(ListKey::Day(date)) => {
            let section = section(&screen::build(h));
            place(h, section, false, Some(date))
        }
        _ => Cmd::done(),
    }
}

/// Adds the task and focuses it: in the day it was put on when the plan
/// shows it, else in its list. `section`: `None` is the Inbox.
fn place(h: &mut dyn Host, section: Option<Id>, stash: bool, day: Option<LocalDate>) -> Cmd {
    let (Some(placing), Some(space)) = (h.ui().placing.clone(), h.space()) else {
        return Cmd::done();
    };
    let new = match parse_capture(&placing.text, h.today(), space) {
        Ok(parsed) => {
            let typed = parsed.into_new_task();
            NewTask {
                section,
                position: Position::Last,
                day: day.map(|d| (d, Position::Last)).or(typed.day),
                stash: stash.then_some(Position::Last).or(typed.stash),
                ..typed
            }
        }
        Err(e) => {
            h.toast(edit::sentence(&e.message));
            return Cmd::done();
        }
    };
    let label = format!("Added “{}”", new.title);
    let (created, cmd) = commit_with(h, Some(label), move |s, c| {
        let created = ops::create_task(s, c, new)?;
        Ok((created.id, created.writes))
    });
    // Refused (and said so): the target stays.
    let Some(id) = created else {
        return cmd;
    };
    h.ui_mut().placing = None;
    commands::select_source(h, placing.source);
    h.ui_mut().selection.clear();
    h.ui_mut().anchor = None;
    if let Some(day) = day {
        let row = row_ref(ListKey::Day(day), Item::Task(id));
        let screen = screen::build(h);
        if let Some(pos) = screen.find(&row) {
            set_focus(h, Some(screen.focus_at(pos)));
            return cmd;
        }
    }
    if !stash {
        commands::go_to_task(h, id);
        return cmd;
    }
    commands::show_sources(h);
    let row = row_ref(ListKey::Stash, Item::Task(id));
    if !screen::build(h).contains(&row) {
        commands::select_source(h, Source::Stash);
    }
    set_focus(
        h,
        Some(Focus {
            row,
            pane: Pane::Sources,
        }),
    );
    cmd
}
