//! Drawing the core's view model (PLAN §5 "Layout"): the sources pane, the
//! plan (two rows of seven day columns, Monday first, or today alone) and
//! the detail pane side by side, sized from `[layout]`; one pane at a time
//! (the focused one) on a narrow terminal; overlays over the panes, dialogs
//! over everything; then the notices, the toast and the status or input
//! line. Colours follow the terminal palette unless `[theme]` says
//! otherwise. Nothing here decides anything: every label, count and flag
//! comes pre-formatted from the core.

pub mod dialogs;
mod overlays;
mod panes;
pub mod rows;
pub mod text;
pub mod theme;

use iwilldo_core::{
    CommandId,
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
use theme::Palette;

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

/// The pane holding the focus (the plan when nothing is focused).
pub fn focused_pane(app: &App) -> Pane {
    let vm = &app.vm;
    if vm.sources.entries.iter().any(|e| e.focused) || vm.sources.lists.iter().any(list_focused) {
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

pub fn draw(frame: &mut Frame, app: &App) {
    let p = Palette::of(&app.config);
    let area = frame.area();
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
    let [body, notice_area, bottom] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(u16::try_from(notices.len()).unwrap_or(u16::MAX)),
        Constraint::Length(1),
    ])
    .areas(area);

    match app.vm.phase {
        Phase::Loading => {
            frame.render_widget(
                Paragraph::new(Line::styled("Loading…", p.muted())).block(Block::bordered()),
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
}

/// The input line's prompt for what is being typed.
fn prompt(app: &App, target: &Target) -> String {
    match target {
        Target::Search => "/ ".to_owned(),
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

/// Whether the input is drawn inside a dialog rather than on the bottom
/// line.
fn input_in_dialog(target: &Target, app: &App) -> bool {
    match target {
        Target::Filter | Target::Date => true,
        Target::Editor(EditKind::Capture, _) => {
            matches!(app.vm.dialog, Some(DialogVm::Capture { .. }))
        }
        _ => false,
    }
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
            push(&mut left, Span::raw(items[i].hint.clone()));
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
