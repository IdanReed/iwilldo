//! Drawing the core's view model (`docs/layout.md`): the left side (tree,
//! lists, stash) and the plan on either side of the divider, the detail
//! pane beside them; one pane at a time (the focused one) on a narrow
//! terminal; overlays over the panes, dialogs
//! over everything; then the notices, the toast and the status or input
//! line. Colours are the core's theme, or the terminal's own
//! ([`theme::Palette`]). Nothing here decides anything: every label, count and flag
//! comes pre-formatted from the core.

pub mod dialogs;
pub mod geometry;
mod overlays;
mod panes;
pub mod placing;
pub mod rows;
pub mod text;
pub mod theme;

use iwilldo_core::{
    CommandId, ViewModel,
    event::Source,
    view_model::{DialogVm, EditKind, ListVm, Phase},
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use crate::app::{App, QUIT_KEYS, Target};
use theme::{Palette, Surface};

/// The pane a narrow terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sources,
    Plan,
    Detail,
}

fn list_focused(list: &ListVm) -> bool {
    list.rows.iter().chain(&list.done).any(|r| r.focused)
}

/// A column of the left side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftColumn {
    Tree,
    Lists,
    Stash,
}

/// The left column holding the focus.
pub fn focused_left(vm: &ViewModel) -> Option<LeftColumn> {
    let s = &vm.sources;
    if s.entries.iter().any(|e| e.focused) {
        Some(LeftColumn::Tree)
    } else if s.lists.iter().any(list_focused) {
        Some(LeftColumn::Lists)
    } else if s.stash.iter().any(list_focused) {
        Some(LeftColumn::Stash)
    } else {
        None
    }
}

/// The pane holding the focus (the plan when nothing is focused).
pub fn focused_pane(app: &App) -> Pane {
    let vm = &app.vm;
    if focused_left(vm).is_some() {
        Pane::Sources
    } else if vm
        .detail
        .as_ref()
        .is_some_and(|d| list_focused(&d.checklist))
    {
        Pane::Detail
    } else {
        Pane::Plan
    }
}

/// Whether the terminal is too narrow for the panes side by side.
pub fn narrow(app: &App, width: u16) -> bool {
    width < app.config.layout.narrow_below
}

/// The screen in rows: the panes, `notices` lines, the status or input line.
fn screen_areas(area: Rect, notices: usize) -> [Rect; 3] {
    Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(u16::try_from(notices).unwrap_or(u16::MAX)),
        Constraint::Length(1),
    ])
    .areas(area)
}

/// Whether the panes are what the screen shows (not an overlay, a dialog,
/// the welcome screen or a capture line).
fn shows_panes(app: &App) -> bool {
    app.vm.phase == Phase::Ready && app.vm.overlay.is_none() && app.vm.dialog.is_none()
}

/// The panes on a terminal of this `area`, while the mouse could reach
/// them.
pub fn live_panes(app: &App, area: Rect) -> Option<geometry::Panes> {
    if !shows_panes(app) {
        return None;
    }
    let notices = app.notices.len() + usize::from(app.vm.toast.is_some());
    let [body, ..] = screen_areas(area, notices);
    Some(geometry::panes(app, body))
}

pub fn draw(frame: &mut Frame, app: &App) {
    let p = Palette::new(app);
    let area = frame.area();
    app.hits.borrow_mut().clear();
    app.lines.borrow_mut().clear();
    p.fill(frame.buffer_mut(), area, Surface::Window);
    let mut notices: Vec<Line> = app
        .notices
        .iter()
        .map(|n| Line::styled(text::truncate(n, area.width as usize), p.danger()))
        .collect();
    if let Some(toast) = &app.vm.toast {
        let mut spans = vec![Span::raw(toast.message.clone())];
        if toast.undo {
            let keys = app.config.keymap.hint(CommandId::Undo);
            if !keys.is_empty() {
                spans.push(Span::styled(format!("  {keys}: undo"), p.muted()));
            }
        }
        notices.push(Line::from(spans));
    }
    let [body, notice_area, bottom] = screen_areas(area, notices.len());

    match app.vm.phase {
        Phase::Loading => {
            frame.render_widget(
                Paragraph::new(Line::styled("Loading…", p.muted()))
                    .block(Block::bordered().border_style(p.border())),
                body,
            );
        }
        Phase::Welcome if app.vm.overlay.is_none() => overlays::welcome(frame, app, &p, body),
        Phase::Welcome | Phase::Ready => match &app.vm.overlay {
            Some(overlay) => overlays::draw(frame, app, &p, overlay, body),
            // A capture-only view (the quick-add popup) has no panes.
            None if app.vm.plan.days.is_empty() && app.vm.dialog.is_some() => {}
            None => panes::draw(frame, app, &p, body),
        },
    }
    if let Some(dialog) = &app.vm.dialog {
        dialogs::draw(frame, app, &p, dialog, body);
    }
    frame.render_widget(Paragraph::new(notices), notice_area);
    draw_bottom(frame, app, &p, bottom);
    p.undim(frame.buffer_mut());
    if app.vm.placing.is_some() {
        placing::dim_rest(&p, frame.buffer_mut(), body);
    }
}

/// The input line's prompt for what is being typed.
fn prompt(app: &App, target: &Target) -> String {
    match target {
        Target::Search => String::new(),
        Target::Date => "Date (YYYY-MM-DD): ".to_owned(),
        Target::Prompt(p) => format!("{}: ", p.label()),
        Target::Filter => "› ".to_owned(),
        Target::Editor(kind, _) => match &app.vm.editing {
            Some(editing) if !editing.placeholder.is_empty() => {
                format!("{}: ", editing.placeholder.trim_end_matches('…'))
            }
            _ => match kind {
                EditKind::Description => "Description: ".to_owned(),
                _ => "> ".to_owned(),
            },
        },
    }
}

/// Whether the input is drawn inside a dialog or an overlay rather than on the bottom
/// line.
fn input_in_dialog(target: &Target, app: &App) -> bool {
    match target {
        Target::Filter | Target::Date | Target::Search => true,
        Target::Editor(EditKind::Capture, _) => {
            matches!(app.vm.dialog, Some(DialogVm::Capture { .. }))
        }
        _ => false,
    }
}

/// What to press next where nothing else on the screen says it: with a
/// selection or a full clipboard, in the tree, and in a space without a
/// project.
fn hints(app: &App, p: &Palette) -> Vec<Span<'static>> {
    let vm = &app.vm;
    if !shows_panes(app) || vm.placing.is_some() {
        return Vec::new();
    }
    let in_tree = vm.sources.entries.iter().find(|e| e.focused);
    let mut keys = Vec::new();
    if !vm.selection.label.is_empty() || vm.selection.clipboard.is_some() {
        if !vm.selection.label.is_empty() {
            keys.push((CommandId::ActionMenu, "actions"));
        }
        if vm.selection.clipboard.is_some() {
            keys.push((CommandId::Paste, "paste"));
        }
        keys.push((CommandId::Escape, "clear"));
    } else if let Some(entry) = in_tree {
        if entry.source == Some(Source::Stash) {
            keys.push((CommandId::NewBelow, "new task"));
        } else {
            keys.push((CommandId::NewBelow, "new project"));
            keys.push((CommandId::ActionMenu, "actions"));
        }
    } else if vm.sources.entries.iter().all(|e| !e.draggable) {
        // Only the Inbox and the Stash.
        keys.push((CommandId::QuickAdd, "new task"));
        keys.push((CommandId::NewBelow, "in the tree: new project"));
    }
    let mut out = Vec::new();
    for (command, label) in keys {
        let key = app.config.keymap.hint(command);
        if key.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(Span::styled(" · ", p.muted()));
        }
        out.push(Span::styled(key, p.bold()));
        out.push(Span::styled(format!(" {label}"), p.muted()));
    }
    out
}

fn draw_bottom(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let width = area.width as usize;
    if let Some(input) = app
        .input
        .as_ref()
        .filter(|i| !input_in_dialog(&i.target, app))
    {
        let prompt = prompt(app, &input.target);
        let shown = input.text().replace('\n', "⏎");
        let before = input.editor.before_cursor().replace('\n', "⏎");
        let mut spans = vec![
            Span::styled(prompt.clone(), p.bold()),
            Span::raw(shown.clone()),
        ];
        if let Some(error) = app.vm.editing.as_ref().and_then(|e| e.error.clone())
            && matches!(input.target, Target::Editor(..))
        {
            spans.push(Span::styled(format!("  {error}"), p.danger()));
        }
        frame.render_widget(Paragraph::new(Line::from(text::fit(spans, width))), area);
        let x = text::width(&prompt) + text::width(&before);
        frame.set_cursor_position((
            area.x + (x as u16).min(area.width.saturating_sub(1)),
            area.y,
        ));
        return;
    }
    if let Some(placing) = &app.vm.placing {
        let line = placing::bottom_line(app, p, placing, width);
        frame.render_widget(Paragraph::new(line), area);
        return;
    }
    let mut left: Vec<Span<'static>> = Vec::new();
    let push = |spans: &mut Vec<Span<'static>>, s: Span<'static>| {
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", p.muted()));
        }
        spans.push(s);
    };
    if let Some(pending) = app.keys.pending() {
        push(&mut left, Span::styled(format!("{pending} …"), p.accent()));
    }
    if let Some(items) = app.items() {
        let acts = crate::settings::actionable(&items);
        if let Some(&i) = acts.get(app.cursor.min(acts.len().saturating_sub(1))) {
            let item = &items[i];
            let hint = crate::settings::cell(item, app.cell).map_or(&item.hint, |c| &c.hint);
            push(&mut left, Span::raw(hint.clone()));
        }
    }
    if !app.vm.selection.label.is_empty() {
        push(
            &mut left,
            Span::styled(app.vm.selection.label.clone(), p.bold()),
        );
    }
    if let Some(clipboard) = &app.vm.selection.clipboard {
        push(&mut left, Span::raw(clipboard.clone()));
    }
    let keys = hints(app, p);
    if narrow(app, area.width) && app.vm.overlay.is_none() && app.vm.phase == Phase::Ready {
        let pane = match focused_pane(app) {
            Pane::Sources => "Sources",
            Pane::Plan => "Plan",
            Pane::Detail => "Details",
        };
        push(&mut left, Span::styled(format!("{pane} pane"), p.muted()));
    }
    let mut right: Vec<Span<'static>> = Vec::new();
    if !app.vm.sync.label.is_empty() {
        push(
            &mut right,
            Span::styled(app.vm.sync.label.clone(), p.sync(app.vm.sync.state)),
        );
    }
    if let Some(space) = app.vm.space.as_ref().filter(|s| s.shared) {
        let filter = if space.yours_only { "Yours" } else { "All" };
        push(&mut right, Span::styled(filter, p.muted()));
    }
    let help = app.config.keymap.hint(CommandId::Help);
    if !help.is_empty() {
        push(&mut right, Span::styled(format!("{help} help"), p.muted()));
    }
    if let Some(quit) = QUIT_KEYS
        .iter()
        .find(|k| app.config.keymap.command_for(k).is_none())
    {
        push(&mut right, Span::styled(format!("{quit} quit"), p.muted()));
    }
    // The hints show where there is room, before the quit key.
    let room = width.saturating_sub(text::spans_width(&left) + text::spans_width(&keys) + 4);
    let quit = right.len().saturating_sub(2);
    if !keys.is_empty() && text::spans_width(&right[..quit]) <= room {
        if text::spans_width(&right) > room {
            right.truncate(quit);
        }
        if !left.is_empty() {
            left.push(Span::styled(" · ", p.muted()));
        }
        left.extend(keys);
    }
    // The right side gives way first on a narrow line.
    while text::spans_width(&right) + text::spans_width(&left) + 1 > width && right.len() > 1 {
        right.drain(right.len().saturating_sub(2)..);
    }
    frame.render_widget(
        Paragraph::new(text::left_right(left, right, width, Style::new())),
        area,
    );
}

#[cfg(test)]
mod tests;
