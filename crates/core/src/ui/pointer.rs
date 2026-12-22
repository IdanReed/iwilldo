//! Pointer gestures: clicks (focus, range, toggle; mobile select mode),
//! activation, the done checkbox, drops (`drop::drop`, one undo entry per
//! drop), swipes (the schedule sheet) and tree expansion.

use iwilldo_domain::ops;

use crate::Cmd;
use crate::event::{CommandId, Modifiers, PointerEvent, RowRef, Source};

use super::commands::{self, select_range, select_source, selectable, set_focus, toggle_expanded};
use super::edit;
use super::host::Host;
use super::rows::{self, Row, TaskList};
use super::screen::{self, Screen};
use super::state::{Dialog, Focus, Pane};

pub(crate) fn handle(h: &mut dyn Host, event: PointerEvent) -> Cmd {
    match event {
        PointerEvent::Click { row, modifiers } => {
            click(h, &row, modifiers);
            Cmd::done()
        }
        PointerEvent::Activate { row } => activate(h, row),
        PointerEvent::ToggleDone { row } => toggle_done(h, &row),
        PointerEvent::Drop { rows, at } => {
            let screen = screen::build(h);
            commands::drop_rows(h, &screen, &rows, &at, None, None)
        }
        PointerEvent::Swipe { row } => {
            if rows::drop_source(&row).is_some() && rows::parse(&row).and_then(Row::task).is_some()
            {
                let screen = screen::build(h);
                focus_row(h, &screen, &row);
                h.ui_mut().dialog = Some(Dialog::Sheet {
                    row,
                    highlighted: 0,
                });
            }
            Cmd::done()
        }
        PointerEvent::Run { row, command } => run_on(h, row, command),
        PointerEvent::ToggleExpanded { id } => {
            if let Ok(id) = id.parse() {
                toggle_expanded(h, id);
            }
            Cmd::done()
        }
    }
}

/// The pane a clicked row is in. A row shown twice (the Today source's day
/// list is also the plan's today column) stays in the focused pane, else
/// goes to the plan.
fn pane_of(screen: &Screen, h: &dyn Host, row: &RowRef) -> Pane {
    let preferred = h.ui().focus.as_ref().map_or(Pane::Plan, |f| f.pane);
    let preferred = Some(preferred);
    screen
        .find(row, preferred)
        .map_or(Pane::Plan, |p| screen.pane(p))
}

fn focus_row(h: &mut dyn Host, screen: &Screen, row: &RowRef) {
    let pane = pane_of(screen, h, row);
    set_focus(
        h,
        Some(Focus {
            row: row.clone(),
            pane,
        }),
    );
}

/// `PointerEvent::Run`: the command on `row` alone, then the focus and the
/// selection as they were (editors and dialogs keep the rows they were
/// opened for).
fn run_on(h: &mut dyn Host, row: RowRef, command: CommandId) -> Cmd {
    let screen = screen::build(h);
    if !screen.contains(&row) {
        return Cmd::done();
    }
    let pane = pane_of(&screen, h, &row);
    let ui = h.ui_mut();
    let focus = ui.focus.replace(Focus { row, pane });
    let selection = std::mem::take(&mut ui.selection);
    let anchor = ui.anchor.clone();
    let cmd = commands::run(h, command);
    let ui = h.ui_mut();
    ui.focus = focus;
    ui.selection = selection;
    ui.anchor = anchor;
    cmd
}

fn click(h: &mut dyn Host, row: &RowRef, modifiers: Modifiers) {
    let screen = screen::build(h);
    let parsed = rows::parse(row);
    // Sources entries select their source.
    match parsed {
        Some(Row::TodayEntry) => select_source(h, Source::Today),
        Some(Row::StashEntry) => select_source(h, Source::Stash),
        Some(Row::Project(id)) => {
            // A stale row (the space is gone) selects nothing.
            if let Some(space) = h.space() {
                let source = screen::resolve_source(space, &Source::Project { id: id.to_string() });
                select_source(h, source);
            }
        }
        _ => {}
    }
    let toggle = modifiers.toggle || (h.ui().select_mode && !modifiers.range);
    if toggle && selectable(row) {
        let current = h.ui().focus.clone();
        let ui = h.ui_mut();
        // A first Ctrl-click keeps the focused row in the selection (the
        // fork: a single selected item is the focused one).
        if ui.selection.is_empty()
            && !ui.select_mode
            && let Some(f) = current
            && f.row != *row
            && selectable(&f.row)
        {
            ui.selection.push(f.row);
        }
        if let Some(i) = ui.selection.iter().position(|r| r == row) {
            ui.selection.remove(i);
        } else {
            ui.selection.push(row.clone());
        }
        ui.anchor = Some(row.clone());
        focus_row(h, &screen, row);
        return;
    }
    if modifiers.range
        && let Some(anchor) = h.ui().anchor.clone()
    {
        let pane = pane_of(&screen, h, row);
        if let (Some(a), Some(to)) = (
            screen.find(&anchor, Some(pane)),
            screen.find(row, Some(pane)),
        ) && a.col == to.col
        {
            select_range(h, &screen, a, to);
            focus_row(h, &screen, row);
            return;
        }
    }
    focus_row(h, &screen, row);
    let ui = h.ui_mut();
    ui.selection.clear();
    ui.anchor = Some(row.clone());
}

fn activate(h: &mut dyn Host, row: RowRef) -> Cmd {
    let screen = screen::build(h);
    match rows::parse(&row) {
        Some(Row::Task {
            id,
            at: TaskList::Search,
        }) => commands::go_to_task(h, id),
        Some(Row::Task { at, .. }) if at != TaskList::Trash => {
            focus_row(h, &screen, &row);
            edit::show_detail(h, row);
        }
        Some(Row::Template(_) | Row::Upcoming { .. }) => {
            focus_row(h, &screen, &row);
            edit::show_detail(h, row);
        }
        Some(Row::Checklist { .. } | Row::Placeholder(_)) => {
            focus_row(h, &screen, &row);
            h.ui_mut().selection.clear();
            let screen = screen::build(h);
            edit::edit_title(h, &screen);
        }
        Some(Row::Folder(id)) => toggle_expanded(h, id),
        Some(Row::Project(_) | Row::TodayEntry | Row::StashEntry) => {
            click(h, &row, Modifiers::default());
        }
        _ => {}
    }
    Cmd::done()
}

/// The checkbox of one row (not the selection).
fn toggle_done(h: &mut dyn Host, row: &RowRef) -> Cmd {
    match rows::parse(row) {
        Some(Row::Task { id, at }) if at != TaskList::Trash => {
            h.commit(
                None,
                Box::new(move |space, ctx| ops::toggle_done(space, ctx, &[id])),
            )
            .1
        }
        Some(Row::Checklist { id, .. }) => {
            h.commit(
                None,
                Box::new(move |space, ctx| ops::toggle_checklist_item(space, ctx, id)),
            )
            .1
        }
        _ => Cmd::done(),
    }
}
