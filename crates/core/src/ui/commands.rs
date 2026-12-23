//! The command set (ADR 0003 §Commands by row; `docs/fork/ui-commands.md`
//! §4–5). A command acts on the selection, else the focused row; a
//! multi-selection applies per row as the fork does.

use std::collections::BTreeSet;

use crux_core::Command;
use iwilldo_domain::drop::{self, DropSource, DropTarget};
use iwilldo_domain::ops::{self, Position, TaskPatch, TemplatePatch, TreePlacement};
use iwilldo_domain::query;
use iwilldo_domain::{Id, Nature, SpaceData, TaskState, Write};

use crate::effects::PlatformOperation;
use crate::event::{
    CommandId, DropAt, Flow, ListRef, PlanMode, RowRef, SettingsEvent, Source, SplitDirection,
};
use crate::{Cmd, Event};

use super::capture;
use super::dialogs;
use super::edit;
use super::format;
use super::host::{Host, commit_with};
use super::period;
use super::placing;
use super::rows::{self, Item, ListKey, Row, TaskList, row_ref};
use super::screen::{self, Dir, MoveTo, Pos, Screen};
use super::state::{
    ClipMode, Clipboard, Dialog, Focus, Overlay, Pane, RuleTarget, keys, prefs, set_arrangement,
    set_flag, set_plan_mode, set_plan_share, set_source, set_split,
};

/// What `GrowPlan` and `ShrinkPlan` change the plan's share by, in percent.
const SHARE_STEP: u32 = 5;

fn turned(flow: Flow) -> Flow {
    match flow {
        Flow::Down => Flow::Across,
        Flow::Across => Flow::Down,
    }
}

pub(crate) fn run(h: &mut dyn Host, command: CommandId) -> Cmd {
    use CommandId::*;
    // data's settings confirmation is modal over everything.
    if h.data_confirm().is_some() {
        return match command {
            Escape => h.answer_confirm(false),
            _ => Cmd::done(),
        };
    }
    if h.ui().editing.is_some() {
        return match command {
            Escape if capture::close_picker(h) => Cmd::done(),
            Escape => edit::cancel(h),
            Undo | Redo => Cmd::done(),
            _ => Cmd::done(),
        };
    }
    if h.ui().dialog.is_some() {
        return dialogs::command(h, command);
    }
    if h.ui().placing.is_some() {
        return placing::command(h, command);
    }
    // Available everywhere, overlays included.
    match command {
        Undo => return undo(h, false),
        Redo => return undo(h, true),
        Sync => return h.forward(Event::Settings(SettingsEvent::SyncNow)),
        Help => {
            if matches!(h.ui().overlay, Some(Overlay::Help)) {
                close_overlay(h);
            } else {
                open_overlay(h, Overlay::Help);
            }
            return Cmd::done();
        }
        Search => {
            super::nav::open_search(h);
            return Cmd::done();
        }
        OpenTrash => {
            open_overlay(h, Overlay::Trash);
            return Cmd::done();
        }
        OpenSettings => {
            open_overlay(h, Overlay::Settings);
            return h.refresh_settings();
        }
        QuickAdd => {
            edit::open_capture(h, "");
            return Cmd::done();
        }
        Escape => return escape(h),
        _ => {}
    }
    match h.ui().overlay {
        Some(Overlay::Settings | Overlay::Help) => return Cmd::done(),
        Some(Overlay::Trash)
            if !matches!(
                command,
                FocusDown
                    | FocusUp
                    | ExtendDown
                    | ExtendUp
                    | ToggleSelect
                    | RemoveFromList
                    | RestoreFromTrash
            ) =>
        {
            return Cmd::done();
        }
        _ => {}
    }
    let screen = screen::build(h);
    match command {
        ToggleDoneFold => toggle_done_fold(h),
        FocusDown => focus_step(h, &screen, Dir::Down),
        FocusUp => focus_step(h, &screen, Dir::Up),
        FocusLeft => focus_step(h, &screen, Dir::Left),
        FocusRight => focus_step(h, &screen, Dir::Right),
        ExtendDown => extend(h, &screen, true),
        ExtendUp => extend(h, &screen, false),
        ToggleSelect => toggle_select(h, &screen),
        Open => return open(h, &screen),
        MoveDown => return move_rows(h, &screen, Dir::Down),
        MoveUp => return move_rows(h, &screen, Dir::Up),
        MoveLeft => return move_rows(h, &screen, Dir::Left),
        MoveRight => return move_rows(h, &screen, Dir::Right),
        NewBelow => edit::new_next_to(h, &screen, true),
        NewAbove => edit::new_next_to(h, &screen, false),
        EditTitle => edit::edit_title(h, &screen),
        EditDescription => edit::edit_description(h, &screen),
        AddChecklistItem => edit::add_checklist_item(h, &screen),
        ToggleDone => return toggle_done(h, &screen),
        NatureRed => return nature(h, &screen, Nature::Red),
        NatureGreen => return nature(h, &screen, Nature::Green),
        NatureUnknown => return nature(h, &screen, Nature::Unknown),
        PickDate => {
            let rows = task_rows(&targets(h, &screen));
            if !rows.is_empty() {
                h.ui_mut().dialog = Some(Dialog::Date {
                    rows,
                    sheet: false,
                    error: None,
                });
            }
        }
        ScheduleToday => return schedule_today(h, &screen),
        Unschedule => return unschedule(h, &screen),
        Stash => return stash(h, &screen),
        MoveToProject => move_to_project(h, &screen),
        ConvertToTemplate => convert_to_template(h, &screen),
        Assign => assign(h, &screen),
        RollOverdue => return roll_overdue(h),
        RemoveFromList => return remove_from_list(h, &screen),
        Trash => return trash(h, &screen),
        RestoreFromTrash => return restore(h, &screen),
        Copy => return copy(h, &screen, ClipMode::Copy),
        Cut => return copy(h, &screen, ClipMode::Cut),
        Paste => return paste(h, &screen),
        ActionMenu => {
            let rows = targets(h, &screen);
            if !rows.is_empty() {
                dialogs::open(
                    h,
                    Dialog::Actions {
                        rows,
                        highlighted: 0,
                    },
                );
            }
        }
        ToggleStash => toggle_stash(h),
        ToggleDetail => {
            let on = !prefs(h).detail_pane;
            set_flag(h, keys::DETAIL_PANE, on);
            if on && prefs(h).zen {
                set_flag(h, keys::ZEN, false);
            }
        }
        ToggleSources => {
            let on = !prefs(h).sources_pane;
            set_flag(h, keys::SOURCES_PANE, on);
            if on && prefs(h).zen {
                set_flag(h, keys::ZEN, false);
            }
        }
        ToggleZen => {
            let on = !prefs(h).zen;
            set_flag(h, keys::ZEN, on);
        }
        TogglePlanMode => {
            let mode = match prefs(h).plan_mode {
                PlanMode::Today => PlanMode::Week,
                PlanMode::Week => PlanMode::TwoWeeks,
                PlanMode::TwoWeeks => PlanMode::Month,
                PlanMode::Month => PlanMode::Today,
            };
            change_plan_mode(h, mode);
        }
        PlanToday => change_plan_mode(h, PlanMode::Today),
        PlanWeek => change_plan_mode(h, PlanMode::Week),
        PlanTwoWeeks => change_plan_mode(h, PlanMode::TwoWeeks),
        PlanMonth => change_plan_mode(h, PlanMode::Month),
        ToggleSplit => {
            let split = match prefs(h).split {
                SplitDirection::SideBySide => SplitDirection::Stacked,
                SplitDirection::Stacked => SplitDirection::SideBySide,
            };
            set_split(h, split);
        }
        GrowPlan => {
            let share = prefs(h).arrangement.plan_share;
            set_plan_share(h, Some(share + SHARE_STEP));
        }
        ShrinkPlan => {
            let share = prefs(h).arrangement.plan_share;
            set_plan_share(h, Some(share - SHARE_STEP));
        }
        ResetSplit => set_plan_share(h, None),
        RotateSources => {
            let p = prefs(h);
            let flow = turned(p.arrangement.sources);
            set_arrangement(h, (p.split, p.plan_mode), Some(flow), None, None);
        }
        // A month stays a calendar.
        RotatePlan => {
            let p = prefs(h);
            let flow = turned(p.arrangement.plan);
            set_arrangement(h, (p.split, p.plan_mode), None, Some(flow), None);
        }
        PrevWeek => step_period(h, -1),
        NextWeek => step_period(h, 1),
        ThisWeek => h.ui_mut().period = None,
        ToggleYours => {
            // data owns the preference (the widget filters with it too).
            let on = !h.yours_only();
            let value = if on { "true" } else { "false" };
            h.set_pref(crate::data::keys::YOURS_ONLY, value.to_owned());
        }
        Undo | Redo | Sync | Help | Search | OpenTrash | OpenSettings | QuickAdd | Escape => {}
    }
    Cmd::done()
}

// ───────────────────────────── undo ─────────────────────────────

/// Undo (or redo), then follow ids it re-created: undoing a deletion and
/// redoing a creation bring an entity back under a new id (tombstones are
/// final), so the rows ui holds are rewritten (`data::current_id`).
pub(crate) fn undo(h: &mut dyn Host, redo: bool) -> Cmd {
    let cmd = if redo { h.redo() } else { h.undo() };
    follow_ids(h);
    cmd
}

fn follow_id(h: &dyn Host, id: &str) -> String {
    match id.parse::<Id>() {
        Ok(parsed) => h.current_id(parsed).to_string(),
        Err(_) => id.to_owned(),
    }
}

/// A row with every id it names followed to its current id.
pub(crate) fn follow_row(h: &dyn Host, row: &RowRef) -> RowRef {
    use crate::event::ItemRef;
    let list = match &row.list {
        ListRef::Section { id } => ListRef::Section {
            id: follow_id(h, id),
        },
        ListRef::Checklist { parent } => ListRef::Checklist {
            parent: follow_id(h, parent),
        },
        other => other.clone(),
    };
    let item = match &row.item {
        ItemRef::Task { id } => ItemRef::Task {
            id: follow_id(h, id),
        },
        ItemRef::Template { id } => ItemRef::Template {
            id: follow_id(h, id),
        },
        ItemRef::Upcoming { template, date } => ItemRef::Upcoming {
            template: follow_id(h, template),
            date: date.clone(),
        },
        ItemRef::ChecklistItem { id } => ItemRef::ChecklistItem {
            id: follow_id(h, id),
        },
        ItemRef::Folder { id } => ItemRef::Folder {
            id: follow_id(h, id),
        },
        ItemRef::Project { id } => ItemRef::Project {
            id: follow_id(h, id),
        },
        ItemRef::Placeholder => ItemRef::Placeholder,
    };
    RowRef { list, item }
}

/// Rewrites the rows ui holds (focus, selection, anchor, detail,
/// clipboard, the focus saved under an overlay) to current ids.
pub(crate) fn follow_ids(h: &mut dyn Host) {
    let ui = h.ui();
    let focus = ui.focus.clone().map(|f| Focus {
        row: follow_row(h, &f.row),
        pane: f.pane,
    });
    let selection: Vec<RowRef> = ui.selection.iter().map(|r| follow_row(h, r)).collect();
    let anchor = ui.anchor.as_ref().map(|r| follow_row(h, r));
    let detail = ui.detail.as_ref().map(|r| follow_row(h, r));
    let clipboard = ui.clipboard.clone().map(|c| Clipboard {
        mode: c.mode,
        rows: c.rows.iter().map(|r| follow_row(h, r)).collect(),
    });
    let saved = ui.saved.clone().map(|(f, s)| {
        (
            f.map(|f| Focus {
                row: follow_row(h, &f.row),
                pane: f.pane,
            }),
            s.iter().map(|r| follow_row(h, r)).collect(),
        )
    });
    let ui = h.ui_mut();
    ui.focus = focus;
    ui.selection = selection;
    ui.anchor = anchor;
    ui.detail = detail;
    ui.clipboard = clipboard;
    ui.saved = saved;
}

// ───────────────────────────── targets ─────────────────────────────

/// The selection (in display order), else the focused row.
pub(crate) fn targets(h: &dyn Host, screen: &Screen) -> Vec<RowRef> {
    let ui = h.ui();
    if !ui.selection.is_empty() {
        let mut rows: Vec<RowRef> = ui
            .selection
            .iter()
            .filter(|r| screen.contains(r))
            .cloned()
            .collect();
        rows.sort_by_key(|r| screen.order_of(r));
        if !rows.is_empty() {
            return rows;
        }
    }
    ui.focus.iter().map(|f| f.row.clone()).collect()
}

/// Live task rows (not the trash's), first appearance of each task.
pub(crate) fn task_rows(rows: &[RowRef]) -> Vec<RowRef> {
    let mut seen = BTreeSet::new();
    rows.iter()
        .filter(|r| match rows::parse(r) {
            Some(Row::Task { id, at }) => at != TaskList::Trash && seen.insert(id),
            _ => false,
        })
        .cloned()
        .collect()
}

pub(crate) fn task_ids(rows: &[RowRef]) -> Vec<Id> {
    task_rows(rows)
        .iter()
        .filter_map(|r| rows::parse(r).and_then(Row::task))
        .collect()
}

pub(crate) fn template_ids(rows: &[RowRef]) -> Vec<Id> {
    let mut seen = BTreeSet::new();
    rows.iter()
        .filter_map(|r| match rows::parse(r) {
            Some(Row::Template(id)) if seen.insert(id) => Some(id),
            _ => None,
        })
        .collect()
}

/// Rows that can be selected: tasks, templates, checklist items.
pub(crate) fn selectable(row: &RowRef) -> bool {
    matches!(
        rows::parse(row),
        Some(Row::Task { .. } | Row::Template(_) | Row::Checklist { .. })
    )
}

fn single(h: &dyn Host, screen: &Screen) -> Option<RowRef> {
    let rows = targets(h, screen);
    (rows.len() == 1).then(|| rows[0].clone())
}

// ───────────────────────────── focus ─────────────────────────────

/// Focuses a row; a task, template or occurrence also becomes the detail.
pub(crate) fn set_focus(h: &mut dyn Host, focus: Option<Focus>) {
    if let Some(f) = &focus
        && matches!(
            rows::parse(&f.row),
            Some(Row::Task { at, .. }) if at != TaskList::Trash
        ) | matches!(
            rows::parse(&f.row),
            Some(Row::Template(_) | Row::Upcoming { .. })
        )
    {
        h.ui_mut().detail = Some(f.row.clone());
    }
    h.ui_mut().focus = focus;
}

fn focus_step(h: &mut dyn Host, screen: &Screen, dir: Dir) {
    let current = h.ui().focus.as_ref().and_then(|f| screen.locate(f));
    let next = match current {
        None => screen.default_pos(),
        Some(pos) => match dir {
            Dir::Down => screen.down(pos),
            Dir::Up => screen.up(pos),
            Dir::Left => screen.sideways(pos, false),
            Dir::Right => screen.sideways(pos, true),
        }
        .or(Some(pos)),
    };
    if let Some(pos) = next {
        set_focus(h, Some(screen.focus_at(pos)));
        let ui = h.ui_mut();
        if !ui.select_mode {
            ui.selection.clear();
        }
        ui.anchor = Some(screen.row(pos).clone());
    }
}

fn extend(h: &mut dyn Host, screen: &Screen, down: bool) {
    let Some(pos) = h.ui().focus.as_ref().and_then(|f| screen.locate(f)) else {
        focus_step(h, screen, Dir::Down);
        return;
    };
    let Some(next) = (if down {
        screen.down(pos)
    } else {
        screen.up(pos)
    }) else {
        return;
    };
    let anchor = h
        .ui()
        .anchor
        .clone()
        .and_then(|a| screen.find(&a))
        .filter(|a| a.col == pos.col)
        .unwrap_or(pos);
    select_range(h, screen, anchor, next);
    set_focus(h, Some(screen.focus_at(next)));
}

/// Selects the rows from `anchor` to `to` (one column).
pub(crate) fn select_range(h: &mut dyn Host, screen: &Screen, anchor: Pos, to: Pos) {
    let column = &screen.columns[to.col];
    let flat: Vec<(usize, usize)> = column
        .segments
        .iter()
        .enumerate()
        .flat_map(|(s, seg)| (0..seg.rows.len()).map(move |r| (s, r)))
        .collect();
    let index = |p: Pos| flat.iter().position(|&(s, r)| s == p.seg && r == p.row);
    let (Some(a), Some(b)) = (index(anchor), index(to)) else {
        return;
    };
    let (lo, hi) = (a.min(b), a.max(b));
    let rows: Vec<RowRef> = flat[lo..=hi]
        .iter()
        .map(|&(s, r)| column.segments[s].rows[r].clone())
        .filter(selectable)
        .collect();
    let ui = h.ui_mut();
    ui.selection = rows;
    ui.anchor = Some(screen.row(anchor).clone());
}

fn toggle_select(h: &mut dyn Host, screen: &Screen) {
    let Some(focus) = h.ui().focus.clone() else {
        return;
    };
    if !selectable(&focus.row) || !screen.contains(&focus.row) {
        return;
    }
    let ui = h.ui_mut();
    ui.select_mode = true;
    if let Some(i) = ui.selection.iter().position(|r| *r == focus.row) {
        ui.selection.remove(i);
    } else {
        ui.selection.push(focus.row);
    }
}

/// After rows left the screen: the focus moves to the next row below that
/// is still shown, else above (the fork's delete rule); the selection drops
/// rows that are gone.
pub(crate) fn repair(h: &mut dyn Host, before: &Screen) {
    let after = screen::build(h);
    h.ui_mut().selection.retain(|r| after.contains(r));
    let Some(focus) = h.ui().focus.clone() else {
        return;
    };
    if after.locate(&focus).is_some() {
        return;
    }
    let Some(pos) = before.locate(&focus) else {
        h.ui_mut().focus = None;
        return;
    };
    let column = &before.columns[pos.col];
    let flat: Vec<&RowRef> = column.segments.iter().flat_map(|s| s.rows.iter()).collect();
    let index = column.segments[..pos.seg]
        .iter()
        .map(|s| s.rows.len())
        .sum::<usize>()
        + pos.row;
    let candidate = flat[index + 1..]
        .iter()
        .chain(flat[..index].iter().rev())
        .find(|r| after.contains(r));
    let focus = candidate.map(|r| Focus {
        row: (*r).clone(),
        pane: column.pane,
    });
    set_focus(h, focus);
}

// ───────────────────────────── escape ─────────────────────────────

/// The Esc chain: selection (and select mode) → pending cut → overlay →
/// detail pane → focus. An open editor or dialog closes first (modal).
pub(crate) fn escape(h: &mut dyn Host) -> Cmd {
    let ui = h.ui_mut();
    if !ui.selection.is_empty() || ui.select_mode {
        ui.selection.clear();
        ui.select_mode = false;
        return Cmd::done();
    }
    if ui
        .clipboard
        .as_ref()
        .is_some_and(|c| c.mode == ClipMode::Cut)
    {
        ui.clipboard = None;
        return Cmd::done();
    }
    if ui.overlay.is_some() {
        close_overlay(h);
        return Cmd::done();
    }
    let p = prefs(h);
    if p.detail_pane && !p.zen {
        set_flag(h, keys::DETAIL_PANE, false);
        return Cmd::done();
    }
    h.ui_mut().focus = None;
    Cmd::done()
}

pub(crate) fn open_overlay(h: &mut dyn Host, overlay: Overlay) {
    let ui = h.ui_mut();
    if ui.overlay.is_none() {
        ui.saved = Some((ui.focus.take(), std::mem::take(&mut ui.selection)));
    } else {
        ui.focus = None;
        ui.selection.clear();
    }
    ui.overlay = Some(overlay);
}

pub(crate) fn close_overlay(h: &mut dyn Host) {
    let ui = h.ui_mut();
    ui.overlay = None;
    let (focus, selection) = ui.saved.take().unwrap_or_default();
    ui.focus = focus;
    ui.selection = selection;
}

// ───────────────────────────── open ─────────────────────────────

fn open(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let Some(focus) = h.ui().focus.clone() else {
        return Cmd::done();
    };
    match rows::parse(&focus.row) {
        Some(Row::Task {
            id,
            at: TaskList::Search,
        }) => go_to_task(h, id),
        Some(Row::Task {
            at: TaskList::Trash,
            ..
        }) => {}
        Some(Row::Task { .. } | Row::Template(_) | Row::Checklist { .. } | Row::Placeholder(_)) => {
            edit::edit_title(h, screen)
        }
        // The occurrence in the detail, then its template.
        Some(Row::Upcoming { template, .. }) => {
            if prefs(h).detail_pane && h.ui().detail.as_ref() == Some(&focus.row) {
                go_to_template(h, template);
            } else {
                edit::show_detail(h, focus.row);
            }
        }
        Some(Row::Project(id)) => {
            // A stale row (the space is gone) selects nothing.
            if let Some(space) = h.space() {
                let source = screen::resolve_source(space, &Source::Project { id: id.to_string() });
                select_source(h, source);
            }
        }
        Some(Row::Folder(id)) => toggle_expanded(h, id),
        Some(Row::StashEntry) => select_source(h, Source::Stash),
        None => {}
    }
    Cmd::done()
}

/// The template's row in its project, focused (and so in the detail).
pub(crate) fn go_to_template(h: &mut dyn Host, id: Id) {
    let home = h
        .space()
        .and_then(|s| Some(s.home_section(&s.templates.get(&id)?.home)));
    if let Some(section) = home {
        go_to(h, section, Item::Template(id));
    }
}

/// `D`: folds or unfolds the done tasks of the focused row's section (its
/// list's section, or a task's home section).
fn toggle_done_fold(h: &mut dyn Host) {
    let Some(focus) = h.ui().focus.clone() else {
        return;
    };
    let section = match &focus.row.list {
        ListRef::Section { id } => id.parse::<Id>().ok(),
        _ => match rows::parse(&focus.row) {
            Some(Row::Task { id, .. }) => h
                .space()
                .and_then(|s| s.tasks.get(&id).map(|t| s.home_section(&t.home))),
            _ => None,
        },
    };
    if let Some(section) = section {
        toggle_expanded(h, section);
    }
}

/// Selects a source, clearing a selection in the old one.
pub(crate) fn select_source(h: &mut dyn Host, source: Source) {
    let current = prefs(h).source;
    if current != source {
        h.ui_mut().selection.clear();
    }
    set_source(h, &source);
}

/// Opens the stash beside the selected source, or closes it. Opening shows
/// a hidden sources pane; while the stash is the selected source there is
/// nothing to open.
fn toggle_stash(h: &mut dyn Host) {
    let before = screen::build(h);
    if before.source == Source::Stash {
        return;
    }
    let p = &before.prefs;
    if p.stash_pane && p.sources_pane && !p.zen {
        set_flag(h, keys::STASH_PANE, false);
        leave_column(h, &before);
        return;
    }
    set_flag(h, keys::STASH_PANE, true);
    show_sources(h);
}

/// Opens the left side of the split: a hidden sources pane, a zen view.
pub(crate) fn show_sources(h: &mut dyn Host) {
    let p = prefs(h);
    if !p.sources_pane {
        set_flag(h, keys::SOURCES_PANE, true);
    }
    if p.zen {
        set_flag(h, keys::ZEN, false);
    }
}

/// After a column closed: a focus that was in it moves to the column on its
/// left; the selection drops rows that are gone.
fn leave_column(h: &mut dyn Host, before: &Screen) {
    let after = screen::build(h);
    h.ui_mut().selection.retain(|r| after.contains(r));
    let Some(focus) = h.ui().focus.clone() else {
        return;
    };
    if after.contains(&focus.row) {
        return;
    }
    let focus = before
        .locate(&focus)
        .and_then(|pos| before.sideways(pos, false))
        .map(|pos| before.focus_at(pos))
        .filter(|f| after.contains(&f.row));
    set_focus(h, focus);
}

/// Changes the plan's mode, keeping the period it shows.
pub(crate) fn change_plan_mode(h: &mut dyn Host, mode: PlanMode) {
    let from = prefs(h).plan_mode;
    let period = period::change(from, mode, h.ui().period, h.today());
    h.ui_mut().period = period;
    set_plan_mode(h, mode);
}

fn step_period(h: &mut dyn Host, by: i32) {
    let period = period::step(prefs(h).plan_mode, h.ui().period, by, h.today());
    h.ui_mut().period = period;
}

/// Folders and projects of the tree; sections fold their done tasks.
pub(crate) fn toggle_expanded(h: &mut dyn Host, id: Id) {
    let Some(space) = h.space() else {
        return;
    };
    let key = if space.sections.contains_key(&id) {
        keys::FOLDED
    } else if space.folders.contains_key(&id) || space.projects.contains_key(&id) {
        keys::COLLAPSED
    } else {
        return;
    };
    let p = prefs(h);
    let mut set = if key == keys::FOLDED {
        p.folded
    } else {
        p.collapsed
    };
    if !set.remove(&id) {
        set.insert(id);
    }
    h.set_pref(key, super::state::encode_ids(&set));
}

/// Closes overlays and focuses a task in its section (a search hit).
pub(crate) fn go_to_task(h: &mut dyn Host, id: Id) {
    // An orphan shows in the inbox (read repair, ADR 0002).
    let home = h
        .space()
        .and_then(|s| Some(s.home_section(&s.tasks.get(&id)?.home)));
    if let Some(section) = home {
        go_to(h, section, Item::Task(id));
    }
}

/// A section's row, focused beside its project's other lists.
fn go_to(h: &mut dyn Host, section: Id, item: Item) {
    let project = h.space().and_then(|s| s.project_of_section(section));
    let Some(project) = project.map(|p| p.id) else {
        return;
    };
    close_overlay(h);
    let Some(space) = h.space() else {
        return;
    };
    let source = screen::resolve_source(
        space,
        &Source::Project {
            id: project.to_string(),
        },
    );
    select_source(h, source);
    show_sources(h);
    let row = row_ref(ListKey::Section(section), item);
    let ui = h.ui_mut();
    ui.selection.clear();
    set_focus(
        h,
        Some(Focus {
            row,
            pane: Pane::Sources,
        }),
    );
}

// ───────────────────────────── state ─────────────────────────────

fn toggle_done(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let rows = targets(h, screen);
    if let [row] = rows.as_slice()
        && let Some(Row::Checklist { id, .. }) = rows::parse(row)
    {
        return h
            .commit(
                None,
                Box::new(move |space, ctx| ops::toggle_checklist_item(space, ctx, id)),
            )
            .1;
    }
    let ids = task_ids(&rows);
    if ids.is_empty() {
        return Cmd::done();
    }
    // A single row: focus follows to the neighbour (below, else above) in
    // the same list whose state is the row's old state.
    let follow = if rows.len() == 1 && h.ui().selection.is_empty() {
        done_neighbour(h, screen, ids[0])
    } else {
        None
    };
    let (applied, cmd) = h.commit(
        None,
        Box::new(move |space, ctx| ops::toggle_done(space, ctx, &ids)),
    );
    if applied && let Some(focus) = follow {
        set_focus(h, Some(focus));
    }
    cmd
}

fn done_neighbour(h: &dyn Host, screen: &Screen, id: Id) -> Option<Focus> {
    let space = h.space()?;
    let state = space.tasks.get(&id)?.state;
    let focus = h.ui().focus.as_ref()?;
    let pos = screen.locate(focus)?;
    let rows = &screen.segment(pos).rows;
    let same = |r: &&RowRef| {
        rows::parse(r)
            .and_then(Row::task)
            .and_then(|t| space.tasks.get(&t))
            .is_some_and(|t| t.state == state && t.id != id)
    };
    rows[pos.row + 1..]
        .iter()
        .find(same)
        .or_else(|| rows[..pos.row].iter().rev().find(same))
        .map(|r| Focus {
            row: r.clone(),
            pane: screen.pane(pos),
        })
}

fn nature(h: &mut dyn Host, screen: &Screen, nature: Nature) -> Cmd {
    let rows = targets(h, screen);
    let tasks = task_ids(&rows);
    let templates = template_ids(&rows);
    if tasks.is_empty() && templates.is_empty() {
        return Cmd::done();
    }
    h.commit(
        None,
        Box::new(move |space, ctx| {
            let patches: Vec<(Id, TaskPatch)> = tasks
                .iter()
                .map(|&id| {
                    (
                        id,
                        TaskPatch {
                            nature: Some(nature),
                            ..TaskPatch::default()
                        },
                    )
                })
                .collect();
            let mut batch = Chain::new(space);
            batch.run(|s| ops::update_tasks(s, ctx, &patches))?;
            for &id in &templates {
                batch.run(|s| {
                    ops::update_template(
                        s,
                        ctx,
                        id,
                        TemplatePatch {
                            nature: Some(nature),
                            ..TemplatePatch::default()
                        },
                    )
                })?;
            }
            Ok(batch.finish())
        }),
    )
    .1
}

// ───────────────────────────── planning ─────────────────────────────

fn schedule_today(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let rows = targets(h, screen);
    let today = h.today();
    schedule_on(h, &rows, Some(today))
}

/// Schedules (`Some`) or unschedules (`None`) the rows' tasks; tasks the
/// command leaves as they are (already on that day, not scheduled) are
/// skipped, so a no-op makes no batch and no toast.
pub(crate) fn schedule_on(
    h: &mut dyn Host,
    rows: &[RowRef],
    date: Option<iwilldo_domain::LocalDate>,
) -> Cmd {
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    let today = h.today();
    let ids: Vec<Id> = task_ids(rows)
        .into_iter()
        .filter(|id| {
            let day = space
                .tasks
                .get(id)
                .and_then(|t| t.day.as_ref())
                .map(|d| d.date);
            match date {
                Some(date) => day != Some(date),
                None => day.is_some(),
            }
        })
        .collect();
    if ids.is_empty() {
        return Cmd::done();
    }
    let before = screen::build(h);
    let n = ids.len();
    let cmd = match date {
        Some(date) => {
            let when = if date == today {
                "today".to_owned()
            } else {
                format::day_month(date)
            };
            let label = format!("Scheduled {} for {when}", format::tasks(n));
            h.commit(
                Some(label),
                Box::new(move |space, ctx| ops::schedule(space, ctx, &ids, date, Position::Last)),
            )
            .1
        }
        None => {
            let label = format!("Unscheduled {}", format::tasks(n));
            h.commit(
                Some(label),
                Box::new(move |space, ctx| ops::unschedule(space, ctx, &ids)),
            )
            .1
        }
    };
    repair(h, &before);
    cmd
}

fn unschedule(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let rows = targets(h, screen);
    schedule_on(h, &rows, None)
}

/// The fork's `S`: a drop on the stash (prepend). Stash rows are skipped,
/// a day row leaves its day, done tasks are refused (by the drop rules).
fn stash(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let rows: Vec<RowRef> = targets(h, screen)
        .into_iter()
        .filter(|r| rows::parse(r).is_some_and(|row| !row.is_stash_row()))
        .collect();
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    let accepted = rows
        .iter()
        .filter_map(rows::drop_source)
        .filter(|&s| drop::can_drop(space, s, DropTarget::Stash))
        .count();
    if accepted == 0 {
        return Cmd::done();
    }
    let label = format!("Stashed {}", format::tasks(accepted));
    let at = DropAt::List {
        list: ListRef::Stash,
        edge: crate::event::Edge::Top,
    };
    drop_rows(h, screen, &rows, &at, Follow::Moved, Some(label))
}

fn move_to_project(h: &mut dyn Host, screen: &Screen) {
    let rows = targets(h, screen);
    if let [row] = rows.as_slice()
        && let Some(Row::Project(id) | Row::Folder(id)) = rows::parse(row)
    {
        if h.space().is_some_and(|s| id != rows::inbox(s)) {
            dialogs::open(
                h,
                Dialog::TreeParent {
                    node: id,
                    filter: String::new(),
                    highlighted: 0,
                },
            );
        }
        return;
    }
    let items: Vec<RowRef> = rows
        .into_iter()
        .filter(|r| rows::parse(r).and_then(Row::item_id).is_some())
        .filter(|r| {
            !matches!(
                rows::parse(r),
                Some(Row::Task {
                    at: TaskList::Trash,
                    ..
                })
            )
        })
        .collect();
    if !items.is_empty() {
        dialogs::open(
            h,
            Dialog::Projects {
                rows: items,
                filter: String::new(),
                highlighted: 0,
            },
        );
    }
}

pub(crate) fn move_rows_to_project(h: &mut dyn Host, rows: &[RowRef], project: Id) -> Cmd {
    let mut seen = BTreeSet::new();
    let ids: Vec<Id> = rows
        .iter()
        .filter_map(|r| rows::parse(r).and_then(Row::item_id))
        .filter(|id| seen.insert(*id))
        .collect();
    if ids.is_empty() {
        return Cmd::done();
    }
    let name = h
        .space()
        .and_then(|s| s.projects.get(&project))
        .map(|p| p.title.clone())
        .unwrap_or_default();
    let label = format!("Moved {} to {name}", format::tasks(ids.len()));
    let before = screen::build(h);
    let cmd = h
        .commit(
            Some(label),
            Box::new(move |space, ctx| ops::move_to_project(space, ctx, &ids, project)),
        )
        .1;
    repair(h, &before);
    cmd
}

fn convert_to_template(h: &mut dyn Host, screen: &Screen) {
    let Some(row) = single(h, screen) else {
        return;
    };
    let Some(space) = h.space() else {
        return;
    };
    let dialog = match rows::parse(&row) {
        Some(Row::Task { id, at }) if at != TaskList::Trash => {
            if space.tasks.get(&id).is_none_or(|t| t.template.is_some()) {
                return;
            }
            Dialog::Rule {
                target: RuleTarget::Task(id),
                rule: dialogs::default_rule(),
                error: None,
            }
        }
        Some(Row::Template(id)) => match space.templates.get(&id) {
            Some(template) => Dialog::Rule {
                target: RuleTarget::Template(id),
                rule: dialogs::rule_spec(&template.rule),
                error: None,
            },
            None => return,
        },
        _ => return,
    };
    h.ui_mut().dialog = Some(dialog);
}

fn assign(h: &mut dyn Host, screen: &Screen) {
    let shared = h.space().is_some_and(|s| s.members.len() > 1);
    let rows: Vec<RowRef> = targets(h, screen)
        .into_iter()
        .filter(|r| {
            matches!(
                rows::parse(r),
                Some(Row::Template(_))
                    | Some(Row::Task {
                        at: TaskList::Section(_)
                            | TaskList::Day(_)
                            | TaskList::Overdue
                            | TaskList::Stash
                            | TaskList::Search,
                        ..
                    })
            )
        })
        .collect();
    if !shared || rows.is_empty() {
        return;
    }
    dialogs::open(
        h,
        Dialog::Assignee {
            rows,
            highlighted: 0,
        },
    );
}

fn roll_overdue(h: &mut dyn Host) -> Cmd {
    let today = h.today();
    let n = h.space().map_or(0, |s| query::overdue(s, today).len());
    if n == 0 {
        return Cmd::done();
    }
    let before = screen::build(h);
    let label = format!("Moved {} to today", format::tasks(n));
    let cmd = h
        .commit(
            Some(label),
            Box::new(|space, ctx| Ok(ops::roll_overdue(space, ctx))),
        )
        .1;
    repair(h, &before);
    cmd
}

// ───────────────────────────── removal ─────────────────────────────

fn remove_from_list(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let rows = targets(h, screen);
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    // The trash: purge, after a confirmation.
    let trashed: Vec<Id> = rows
        .iter()
        .filter_map(|r| match rows::parse(r) {
            Some(Row::Task {
                id,
                at: TaskList::Trash,
            }) => Some(id),
            _ => None,
        })
        .collect();
    if !trashed.is_empty() {
        dialogs::confirm_purge(h, trashed);
        return Cmd::done();
    }
    // A tree node: delete it, after a confirmation.
    if let [row] = rows.as_slice() {
        match rows::parse(row) {
            Some(Row::Project(id)) => {
                if id == rows::inbox(space) {
                    h.toast("The inbox can't be deleted".to_owned());
                } else {
                    dialogs::confirm_delete_project(h, id);
                }
                return Cmd::done();
            }
            Some(Row::Folder(id)) => {
                dialogs::confirm_delete_folder(h, id);
                return Cmd::done();
            }
            _ => {}
        }
    }
    let mut trash = Vec::new();
    let mut unschedule = Vec::new();
    let mut unstash = Vec::new();
    let mut templates = Vec::new();
    let mut checklist = Vec::new();
    for row in &rows {
        match rows::parse(row) {
            Some(Row::Task { id, at }) => match at {
                TaskList::Section(_) | TaskList::Search => trash.push(id),
                TaskList::Day(_) | TaskList::Overdue => unschedule.push(id),
                TaskList::Stash => unstash.push(id),
                TaskList::Trash => {}
            },
            Some(Row::Template(id)) => templates.push(id),
            Some(Row::Checklist { id, .. }) => checklist.push(id),
            _ => {}
        }
    }
    let n = trash.len() + unschedule.len() + unstash.len() + templates.len();
    if n + checklist.len() == 0 {
        return Cmd::done();
    }
    let label = if n == 0 {
        None
    } else if trash.len() == n {
        Some(format!("Moved {} to the trash", format::tasks(n)))
    } else if unschedule.len() == n {
        Some(format!("Unscheduled {}", format::tasks(n)))
    } else if unstash.len() == n {
        Some(format!("Removed {} from the stash", format::tasks(n)))
    } else if templates.len() == n {
        Some(format!(
            "Deleted {}",
            format::plural(n, "template", "templates")
        ))
    } else {
        Some(format!("Removed {}", format::plural(n, "item", "items")))
    };
    let cmd = h
        .commit(
            label,
            Box::new(move |space, ctx| {
                let mut batch = Chain::new(space);
                batch.run(|s| ops::trash(s, ctx, &trash))?;
                batch.run(|s| ops::unschedule(s, ctx, &unschedule))?;
                batch.run(|s| ops::unstash(s, ctx, &unstash))?;
                batch.run(|s| ops::delete_templates(s, ctx, &templates))?;
                batch.run(|s| ops::delete_checklist_items(s, ctx, &checklist))?;
                Ok(batch.finish())
            }),
        )
        .1;
    repair(h, screen);
    cmd
}

fn trash(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let ids = task_ids(&targets(h, screen));
    if ids.is_empty() {
        return Cmd::done();
    }
    let label = format!("Moved {} to the trash", format::tasks(ids.len()));
    let cmd = h
        .commit(
            Some(label),
            Box::new(move |space, ctx| ops::trash(space, ctx, &ids)),
        )
        .1;
    repair(h, screen);
    cmd
}

fn restore(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let ids: Vec<Id> = targets(h, screen)
        .iter()
        .filter_map(|r| match rows::parse(r) {
            Some(Row::Task {
                id,
                at: TaskList::Trash,
            }) => Some(id),
            _ => None,
        })
        .collect();
    if ids.is_empty() {
        return Cmd::done();
    }
    let label = format!("Restored {}", format::tasks(ids.len()));
    let cmd = h
        .commit(
            Some(label),
            Box::new(move |space, ctx| ops::restore(space, ctx, &ids)),
        )
        .1;
    repair(h, screen);
    cmd
}

// ───────────────────────────── moves ─────────────────────────────

fn move_rows(h: &mut dyn Host, screen: &Screen, dir: Dir) -> Cmd {
    let Some(focus) = h.ui().focus.clone() else {
        return Cmd::done();
    };
    let Some(pos) = screen.locate(&focus) else {
        return Cmd::done();
    };
    match rows::parse(&focus.row) {
        Some(Row::Project(id) | Row::Folder(id)) => return move_tree_key(h, id, dir),
        Some(Row::Task { .. } | Row::Template(_) | Row::Checklist { .. }) => {}
        _ => return Cmd::done(),
    }
    let mut moving = targets(h, screen);
    if !moving.contains(&focus.row) {
        moving = vec![focus.row.clone()];
    }
    let at = match screen.move_to(pos, &moving, dir) {
        Some(MoveTo::Drop(at)) => at,
        Some(MoveTo::Unschedule) => return schedule_on(h, &moving, None),
        None => return Cmd::done(),
    };
    // A task scheduled from the left keeps its row there, and the focus: the
    // next one is a `j` away.
    let schedules =
        matches!(focus.row.list, ListRef::Section { .. } | ListRef::Stash) && dir == Dir::Right;
    let follow = if schedules {
        Follow::Stay
    } else {
        Follow::Moved
    };
    drop_rows(h, screen, &moving, &at, follow, None)
}

/// Where the focus goes when rows moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Follow {
    /// With them, into the list they landed in.
    Moved,
    /// Nowhere; when its row left the list, to the next one there.
    Stay,
}

/// A drop of `rows` (display order) at `at`: one undo entry; focus and
/// selection follow the moved rows.
pub(crate) fn drop_rows(
    h: &mut dyn Host,
    before: &Screen,
    rows: &[RowRef],
    at: &DropAt,
    focus: Follow,
    label: Option<String>,
) -> Cmd {
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    let mut rows = rows.to_vec();
    rows.sort_by_key(|r| before.order_of(r));
    // Tree nodes move in the tree.
    let nodes: Vec<Id> = rows
        .iter()
        .filter_map(|r| match rows::parse(r) {
            Some(Row::Project(id) | Row::Folder(id)) if id != rows::inbox(space) => Some(id),
            _ => None,
        })
        .collect();
    if !nodes.is_empty() {
        return drop_tree_nodes(h, before, &nodes, at);
    }
    let sources: Vec<DropSource> = rows.iter().filter_map(rows::drop_source).collect();
    let Some((target, edge)) = rows::drop_target(space, at) else {
        return Cmd::done();
    };
    if sources.is_empty() {
        return Cmd::done();
    }
    let landing = rows::landing(space, target);
    let accepted = sources
        .iter()
        .filter(|&&s| drop::can_drop(space, s, target))
        .count();
    if accepted == 0 {
        return Cmd::done();
    }
    let label = label.or_else(|| Some(format!("Moved {}", moved_label(&rows, accepted))));
    let (applied, cmd) = h.commit(
        label,
        Box::new(move |space, ctx| Ok(drop::drop(space, ctx, &sources, target, edge))),
    );
    if applied {
        match focus {
            Follow::Moved => follow(h, before, &rows, landing),
            Follow::Stay => repair(h, before),
        }
    }
    cmd
}

fn moved_label(rows: &[RowRef], n: usize) -> String {
    if rows
        .iter()
        .all(|r| matches!(rows::parse(r), Some(Row::Checklist { .. })))
    {
        format::plural(n, "item", "items")
    } else {
        format::tasks(n)
    }
}

/// Focus and selection follow moved rows into `landing` (the fork re-keys
/// the selection to the rows' new keys in the target list).
fn follow(h: &mut dyn Host, before: &Screen, moved: &[RowRef], landing: Option<ListKey>) {
    let after = screen::build(h);
    let relocate = |row: &RowRef| -> Option<(RowRef, Pane)> {
        let item = rows::item(&row.item)?;
        if let Some(list) = landing {
            let new = row_ref(list, item);
            if let Some(p) = after.find(&new) {
                return Some((new, after.pane(p)));
            }
        }
        after.find(row).map(|p| (row.clone(), after.pane(p)))
    };
    let selection: Vec<RowRef> = h.ui().selection.clone();
    if !selection.is_empty() {
        let moved_set: Vec<&RowRef> = moved.iter().collect();
        let new: Vec<RowRef> = selection
            .iter()
            .filter_map(|r| {
                if moved_set.contains(&r) {
                    relocate(r).map(|(n, _)| n)
                } else {
                    after.contains(r).then(|| r.clone())
                }
            })
            .collect();
        h.ui_mut().selection = new;
    }
    if let Some(focus) = h.ui().focus.clone()
        && moved.contains(&focus.row)
        && let Some((row, pane)) = relocate(&focus.row)
    {
        h.ui_mut().focus = Some(Focus { row, pane });
        return;
    }
    repair(h, before);
}

/// `Move*` on a tree node: reorder among its siblings (up/down), nest into
/// the previous sibling (right), or move out next to its parent (left).
fn move_tree_key(h: &mut dyn Host, id: Id, dir: Dir) -> Cmd {
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    let nodes = query::tree(space);
    let Some(node) = nodes.iter().find(|n| n.id == id) else {
        return Cmd::done();
    };
    let siblings: Vec<Id> = nodes
        .iter()
        .filter(|n| n.parent == node.parent)
        .map(|n| n.id)
        .collect();
    let at = siblings
        .iter()
        .position(|&s| s == id)
        .expect("among siblings");
    let placement = match dir {
        Dir::Up if at > 0 => TreePlacement::Beside {
            sibling: siblings[at - 1],
            after: false,
        },
        Dir::Down if at + 1 < siblings.len() => TreePlacement::Beside {
            sibling: siblings[at + 1],
            after: true,
        },
        Dir::Right if at > 0 => TreePlacement::Under {
            parent: Some(siblings[at - 1]),
            last: true,
        },
        Dir::Left => match node.parent {
            Some(parent) => TreePlacement::Beside {
                sibling: parent,
                after: true,
            },
            None => return Cmd::done(),
        },
        _ => return Cmd::done(),
    };
    h.commit(
        Some("Moved".to_owned()),
        Box::new(move |space, ctx| ops::move_tree_node(space, ctx, id, placement)),
    )
    .1
}

/// Pointer drops of tree nodes: above a row → before it; below a folder (or
/// an expanded project with children) → its first child; below another row
/// → after it; on the Inbox and Stash entries → the top level's start; on
/// a project (`DropAt::Project`) → under it; on the tree → the top level.
fn drop_tree_nodes(h: &mut dyn Host, before: &Screen, nodes: &[Id], at: &DropAt) -> Cmd {
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    let expanded_parent = |id: Id| {
        before
            .entries
            .iter()
            .any(|e| e.row == Row::Project(id) && e.has_children && e.expanded)
    };
    let placement = match at {
        DropAt::Row { row, edge } => match rows::parse(row) {
            Some(Row::Folder(id)) if *edge == crate::event::Edge::Bottom => TreePlacement::Under {
                parent: Some(id),
                last: false,
            },
            Some(Row::Project(id)) if id == rows::inbox(space) => TreePlacement::Under {
                parent: None,
                last: false,
            },
            Some(Row::Project(id))
                if *edge == crate::event::Edge::Bottom && expanded_parent(id) =>
            {
                TreePlacement::Under {
                    parent: Some(id),
                    last: false,
                }
            }
            Some(Row::Project(id) | Row::Folder(id)) => TreePlacement::Beside {
                sibling: id,
                after: *edge == crate::event::Edge::Bottom,
            },
            Some(Row::StashEntry) => TreePlacement::Under {
                parent: None,
                last: false,
            },
            _ => return Cmd::done(),
        },
        DropAt::List {
            list: ListRef::Tree,
            edge,
        } => TreePlacement::Under {
            parent: None,
            last: *edge == crate::event::Edge::Bottom,
        },
        DropAt::Project { id, edge } => match id.parse::<Id>() {
            Ok(id) if space.projects.contains_key(&id) && id != rows::inbox(space) => {
                TreePlacement::Under {
                    parent: Some(id),
                    last: *edge == crate::event::Edge::Bottom,
                }
            }
            _ => return Cmd::done(),
        },
        DropAt::List { .. } => return Cmd::done(),
    };
    // Several nodes keep their order: each goes after the previous one.
    let nodes = nodes.to_vec();
    h.commit(
        Some("Moved".to_owned()),
        Box::new(move |space, ctx| {
            let mut batch = Chain::new(space);
            let mut previous: Option<Id> = None;
            for &node in &nodes {
                let placement = match previous {
                    None => placement,
                    Some(p) => TreePlacement::Beside {
                        sibling: p,
                        after: true,
                    },
                };
                if let TreePlacement::Beside { sibling, .. } = placement
                    && sibling == node
                {
                    continue;
                }
                batch.run(|s| ops::move_tree_node(s, ctx, node, placement))?;
                previous = Some(node);
            }
            Ok(batch.finish())
        }),
    )
    .1
}

// ───────────────────────────── clipboard ─────────────────────────────

fn copy(h: &mut dyn Host, screen: &Screen, mode: ClipMode) -> Cmd {
    let Some(space) = h.space() else {
        return Cmd::done();
    };
    let rows: Vec<RowRef> = targets(h, screen)
        .into_iter()
        .filter(|r| {
            matches!(
                rows::parse(r),
                Some(Row::Template(_))
                    | Some(Row::Task {
                        at: TaskList::Section(_)
                            | TaskList::Day(_)
                            | TaskList::Overdue
                            | TaskList::Stash
                            | TaskList::Search,
                        ..
                    })
            )
        })
        .collect();
    if rows.is_empty() {
        return Cmd::done();
    }
    let text = rows
        .iter()
        .filter_map(|r| {
            let id = rows::parse(r)?.item_id()?;
            space
                .tasks
                .get(&id)
                .map(|t| t.title.clone())
                .or_else(|| space.templates.get(&id).map(|t| t.title.clone()))
        })
        .collect::<Vec<_>>()
        .join("\n");
    h.ui_mut().clipboard = Some(Clipboard { mode, rows });
    Command::notify_shell(PlatformOperation::CopyText { text }).into()
}

fn paste(h: &mut dyn Host, screen: &Screen) -> Cmd {
    let Some(clip) = h.ui().clipboard.clone() else {
        return Cmd::done();
    };
    // After the focused row; with nothing focused (mobile), at the end of
    // the list in view: today's in the plan, else the selected source's
    // first list.
    let at = match h.ui().focus.clone() {
        Some(focus) => DropAt::Row {
            row: focus.row,
            edge: crate::event::Edge::Bottom,
        },
        None => {
            let list = match screen.prefs.mobile_tab {
                crate::event::MobileTab::Plan => Some(rows::list_ref(ListKey::Day(screen.today))),
                crate::event::MobileTab::Sources => {
                    screen.source_lists.first().map(|l| rows::list_ref(l.key))
                }
            };
            let Some(list) = list else {
                return Cmd::done();
            };
            DropAt::List {
                list,
                edge: crate::event::Edge::Bottom,
            }
        }
    };
    match clip.mode {
        ClipMode::Cut => {
            if let DropAt::Row { row, .. } = &at
                && clip.rows.contains(row)
            {
                return Cmd::done();
            }
            h.ui_mut().clipboard = None;
            h.ui_mut().selection = clip.rows.clone();
            drop_rows(h, screen, &clip.rows, &at, Follow::Moved, None)
        }
        ClipMode::Copy => {
            let Some(space) = h.space() else {
                return Cmd::done();
            };
            let Some((target, edge)) = rows::drop_target(space, &at) else {
                return Cmd::done();
            };
            let landing = rows::landing(space, target);
            let mut seen = BTreeSet::new();
            let ids: Vec<Id> = clip
                .rows
                .iter()
                .filter_map(|r| rows::parse(r).and_then(Row::item_id))
                .filter(|id| seen.insert(*id))
                .filter(|id| space.tasks.contains_key(id) || space.templates.contains_key(id))
                .collect();
            if ids.is_empty() {
                return Cmd::done();
            }
            let label = format!("Pasted {}", format::tasks(ids.len()));
            let (pasted, cmd) = commit_with(h, Some(label), move |space, ctx| {
                drop::paste_copies(space, ctx, &ids, target, edge)
            });
            if let (Some(ids), Some(list)) = (pasted, landing) {
                let space = h.space().expect("pasted into it");
                let rows: Vec<RowRef> = ids
                    .iter()
                    .map(|&id| {
                        let item = if space.templates.contains_key(&id) {
                            Item::Template(id)
                        } else {
                            Item::Task(id)
                        };
                        row_ref(list, item)
                    })
                    .collect();
                let after = screen::build(h);
                let rows: Vec<RowRef> = rows.into_iter().filter(|r| after.contains(r)).collect();
                if let Some(last) = rows.last().and_then(|r| after.find(r)) {
                    set_focus(h, Some(after.focus_at(last)));
                }
                h.ui_mut().selection = if rows.len() > 1 { rows } else { Vec::new() };
            }
            cmd
        }
    }
}

// ───────────────────────────── batches ─────────────────────────────

/// Several operations as one batch: each reads the space as the previous
/// ones left it; the writes are compacted (one per register, the last).
pub(crate) struct Chain {
    work: SpaceData,
    writes: Vec<Write>,
}

impl Chain {
    pub fn new(space: &SpaceData) -> Chain {
        Chain {
            work: space.clone(),
            writes: Vec::new(),
        }
    }

    pub fn run(
        &mut self,
        op: impl FnOnce(&SpaceData) -> iwilldo_domain::DomainResult<Vec<Write>>,
    ) -> iwilldo_domain::DomainResult<()> {
        let writes = op(&self.work)?;
        self.work.apply(&writes);
        self.writes.extend(writes);
        Ok(())
    }

    pub fn finish(self) -> Vec<Write> {
        let mut last = std::collections::HashMap::new();
        for (i, w) in self.writes.iter().enumerate() {
            last.insert((w.id, w.field.key()), i);
        }
        self.writes
            .into_iter()
            .enumerate()
            .filter(|(i, w)| last[&(w.id, w.field.key())] == *i)
            .map(|(_, w)| w)
            .collect()
    }
}

/// Whether a task row is todo.
pub(crate) fn is_todo(space: &SpaceData, id: Id) -> bool {
    space
        .tasks
        .get(&id)
        .is_some_and(|t| t.state == TaskState::Todo)
}
