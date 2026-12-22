//! The three panes: sources (Today, Inbox, Stash, the project tree, then
//! the selected source's lists), the plan, and the detail of the focused
//! task. Each scrolls so its focused row stays in view.

use iwilldo_core::{
    event::PlanMode,
    view_model::{DayVm, DetailVm, RowKind},
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::{
    Pane, focused_pane, narrow,
    rows::{Drawn, EditSpot, Fit, entry_line, list_lines, row_line},
    text::{self, inline, left_right},
    theme::Palette,
};
use crate::app::App;

/// Lines that fit in `height`, scrolled so `focus` is visible (with a line
/// of context under it), with "↓ N more" when some are cut below.
pub fn scrolled(drawn: Drawn, height: usize, muted: Style) -> Vec<Line<'static>> {
    let Drawn { mut lines, focus } = drawn;
    if lines.len() <= height || height == 0 {
        return lines;
    }
    let offset = match focus {
        Some(f) if f + 2 > height => (f + 2 - height).min(lines.len() - height),
        _ => 0,
    };
    lines.drain(..offset);
    if lines.len() > height {
        let more = lines.len() - height + 1;
        lines.truncate(height - 1);
        lines.push(Line::styled(format!("  ↓ {more} more"), muted));
    }
    lines
}

pub fn draw(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let layout = &app.vm.layout;
    let detail = app.vm.detail.as_ref().filter(|_| layout.detail_visible);
    let sources = layout.sources_visible;
    if narrow(app, area.width) {
        let pane = match focused_pane(app) {
            Pane::Sources if sources => Pane::Sources,
            Pane::Detail if detail.is_some() => Pane::Detail,
            _ => Pane::Plan,
        };
        match (pane, detail) {
            (Pane::Detail, Some(d)) => draw_detail(frame, app, p, d, area),
            (pane, Some(d)) if area.height >= 24 => {
                let [main, below] =
                    Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)])
                        .areas(area);
                draw_main(frame, app, p, pane, main);
                draw_detail(frame, app, p, d, below);
            }
            (pane, _) => draw_main(frame, app, p, pane, area),
        }
        return;
    }
    let mut constraints = Vec::new();
    let (sources_w, detail_w) = side_widths(
        area.width,
        sources.then_some(app.config.layout.sources_width),
        detail.is_some().then_some(app.config.layout.detail_width),
    );
    if sources {
        constraints.push(Constraint::Length(sources_w));
    }
    constraints.push(Constraint::Fill(1));
    if detail.is_some() {
        constraints.push(Constraint::Length(detail_w));
    }
    let areas = Layout::horizontal(constraints).split(area);
    let mut next = areas.iter().copied();
    if sources {
        draw_sources(frame, app, p, next.next().unwrap_or_default());
    }
    draw_plan(frame, app, p, next.next().unwrap_or_default());
    if let Some(detail) = detail {
        draw_detail(frame, app, p, detail, next.next().unwrap_or_default());
    }
}

/// What the plan wants: seven readable day columns, their rules and its
/// border.
const PLAN_WANTS: u16 = 7 * MIN_DAY_WIDTH + 6 + 2;
/// The side panes don't shrink below these.
const SOURCES_MIN: u16 = 24;
const DETAIL_MIN: u16 = 32;

/// The sources and detail panes' widths: their `[layout]` percentages of
/// `total`, shrunk (down to their minimums) while the plan would be
/// narrower than seven readable day columns.
pub fn side_widths(total: u16, sources: Option<u16>, detail: Option<u16>) -> (u16, u16) {
    let of = |pct: Option<u16>| pct.map_or(0, |p| total * p / 100);
    let (mut s, mut d) = (of(sources), of(detail));
    let s_min = if sources.is_some() {
        SOURCES_MIN.min(s)
    } else {
        0
    };
    let d_min = if detail.is_some() {
        DETAIL_MIN.min(d)
    } else {
        0
    };
    while total.saturating_sub(s + d) < PLAN_WANTS && (s > s_min || d > d_min) {
        if d > d_min && (d - d_min >= s.saturating_sub(s_min) || s <= s_min) {
            d -= 1;
        } else {
            s -= 1;
        }
    }
    (s, d)
}

fn draw_main(frame: &mut Frame, app: &App, p: &Palette, pane: Pane, area: Rect) {
    match pane {
        Pane::Sources => draw_sources(frame, app, p, area),
        _ => draw_plan(frame, app, p, area),
    }
}

fn pane_block(
    title: String,
    right: Option<Line<'static>>,
    focused: bool,
    p: &Palette,
) -> Block<'static> {
    let style = if focused { p.accent() } else { p.bold() };
    let mut block = Block::bordered().title(Line::styled(format!(" {title} "), style));
    if let Some(right) = right {
        block = block.title(right.right_aligned());
    }
    if !focused {
        block = block.border_style(p.muted());
    }
    block
}

fn draw_sources(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let vm = &app.vm;
    let title = vm
        .space
        .as_ref()
        .map_or_else(|| "Sources".to_owned(), |s| s.name.clone());
    let right = vm
        .space
        .as_ref()
        .filter(|s| s.shared)
        .map(|s| Line::styled(if s.yours_only { " Yours " } else { " All " }, p.muted()));
    let block = pane_block(title, right, focused_pane(app) == Pane::Sources, p);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = inner.width as usize;
    let mut drawn = Drawn::new();
    let edit = EditSpot::of(vm);
    // A new entry after its anchor goes after the anchor's subtree.
    let mut after: Option<(u32, Line<'static>)> = None;
    for e in &vm.sources.entries {
        if after.as_ref().is_some_and(|(depth, _)| e.depth <= *depth)
            && let Some((_, ghost)) = after.take()
        {
            drawn.push(ghost, false);
        }
        if let Some((s, depth)) = edit
            .as_ref()
            .and_then(|s| Some((s, s.new_beside_entry(e)?)))
        {
            let ghost = s.ghost(p, &"  ".repeat(depth as usize + 1), width);
            if s.above {
                drawn.push(ghost, false);
            } else {
                after = Some((e.depth, ghost));
            }
        }
        let renames = edit.as_ref().is_some_and(|s| s.renames_entry(e));
        drawn.push(entry_line(p, e, width, renames), e.focused);
    }
    if let Some((_, ghost)) = after {
        drawn.push(ghost, false);
    }
    for list in &vm.sources.lists {
        drawn.push(Line::from(""), false);
        drawn.extend(list_lines(
            p,
            list,
            &[],
            width,
            true,
            Fit::Wide,
            edit.as_ref(),
        ));
    }
    frame.render_widget(
        Paragraph::new(scrolled(drawn, inner.height as usize, p.muted())),
        inner,
    );
}

/// The smallest day column the grid draws: nine columns of title after the
/// marker and done mark, so a title wraps a word or two per line (two
/// lines for most). Narrower plans list the days instead (`docs/tui.md`,
/// "The screen").
pub const MIN_DAY_WIDTH: u16 = 12;

fn draw_plan(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let plan = &app.vm.plan;
    let block = pane_block(plan.title.clone(), None, focused_pane(app) == Pane::Plan, p);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    match plan.mode {
        PlanMode::Today => {
            if let Some(day) = plan.days.first() {
                draw_day(frame, app, p, day, inner, Fit::Wide);
            }
        }
        PlanMode::TwoWeeks if inner.width < 7 * MIN_DAY_WIDTH + 6 => {
            draw_agenda(frame, app, p, &plan.days, inner);
        }
        PlanMode::TwoWeeks => draw_grid(frame, app, p, &plan.days, inner),
    }
}

/// Two rows of seven day columns, with rules between them.
fn draw_grid(frame: &mut Frame, app: &App, p: &Palette, days: &[DayVm], area: Rect) {
    let weeks: Vec<&[DayVm]> = days.chunks(7).collect();
    if weeks.is_empty() || area.height < 3 {
        return;
    }
    let rule_rows = weeks.len() as u16 - 1;
    let week_h = (area.height - rule_rows) / weeks.len() as u16;
    // Column widths: seven columns and six one-cell rules.
    let usable = area.width - 6;
    let widths: Vec<u16> = (0..7)
        .map(|i| usable / 7 + u16::from(i < usable % 7))
        .collect();
    let muted = p.muted();
    for (w, week) in weeks.iter().enumerate() {
        let y = area.y + w as u16 * (week_h + 1);
        let height = if w + 1 == weeks.len() {
            area.bottom() - y
        } else {
            week_h
        };
        let mut x = area.x;
        for (i, day) in week.iter().enumerate() {
            let cell = Rect::new(x, y, widths[i], height);
            draw_day(frame, app, p, day, cell, Fit::Compact);
            x += widths[i];
            if i + 1 < 7 {
                vertical_rule(frame.buffer_mut(), x, y, height, muted);
                x += 1;
            }
        }
        if w + 1 < weeks.len() {
            let ry = y + height;
            let buf = frame.buffer_mut();
            let mut cx = area.x;
            for (i, w) in widths.iter().enumerate() {
                for dx in 0..*w {
                    buf[(cx + dx, ry)].set_symbol("─").set_style(muted);
                }
                cx += w;
                if i + 1 < 7 {
                    buf[(cx, ry)].set_symbol("┼").set_style(muted);
                    cx += 1;
                }
            }
        }
    }
}

fn vertical_rule(buf: &mut Buffer, x: u16, y: u16, height: u16, style: Style) {
    for dy in 0..height {
        buf[(x, y + dy)].set_symbol("│").set_style(style);
    }
}

/// One day: its header (today stands out, past days are muted), then its
/// rows, upcoming occurrences and done rows.
fn draw_day(frame: &mut Frame, app: &App, p: &Palette, day: &DayVm, area: Rect, fit: Fit) {
    let width = area.width as usize;
    let header = if day.is_today {
        p.accent()
    } else if day.is_past {
        p.muted()
    } else {
        p.bold()
    };
    let label = if day.is_today && fit == Fit::Compact {
        format!("{} •", day.label)
    } else {
        day.label.clone()
    };
    let mut drawn = Drawn::new();
    // The day's label comes first; its count only where there's room.
    let subtitle = &day.list.subtitle;
    let header_line = if text::width(&label) + 1 + text::width(subtitle) <= width {
        left_right(
            vec![Span::styled(label, header)],
            vec![Span::styled(subtitle.clone(), p.muted())],
            width,
            Style::new(),
        )
    } else {
        Line::from(text::fit(vec![Span::styled(label, header)], width))
    };
    drawn.push(header_line, false);
    let edit = EditSpot::of(&app.vm);
    let list = list_lines(
        p,
        &day.list,
        &day.upcoming,
        width,
        false,
        fit,
        edit.as_ref(),
    );
    drawn.extend(list);
    frame.render_widget(
        Paragraph::new(scrolled(drawn, area.height as usize, p.muted())),
        area,
    );
}

/// Two weeks as one list of days (a plan too narrow for columns).
fn draw_agenda(frame: &mut Frame, app: &App, p: &Palette, days: &[DayVm], area: Rect) {
    let width = area.width as usize;
    let edit = EditSpot::of(&app.vm);
    let mut drawn = Drawn::new();
    for (i, day) in days.iter().enumerate() {
        if i > 0 {
            drawn.push(Line::from(""), false);
        }
        let header = if day.is_today {
            p.accent()
        } else if day.is_past {
            p.muted()
        } else {
            p.bold()
        };
        drawn.push(
            left_right(
                vec![Span::styled(day.long_label.clone(), header)],
                vec![Span::styled(day.list.subtitle.clone(), p.muted())],
                width,
                Style::new(),
            ),
            false,
        );
        drawn.extend(list_lines(
            p,
            &day.list,
            &day.upcoming,
            width,
            false,
            Fit::Wide,
            edit.as_ref(),
        ));
    }
    frame.render_widget(
        Paragraph::new(scrolled(drawn, area.height as usize, p.muted())),
        area,
    );
}

fn draw_detail(frame: &mut Frame, app: &App, p: &Palette, d: &DetailVm, area: Rect) {
    let title = match d.kind {
        RowKind::Template => "Template",
        RowKind::Upcoming => "Upcoming",
        _ => "Details",
    };
    let block = pane_block(title.to_owned(), None, focused_pane(app) == Pane::Detail, p);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = inner.width as usize;
    let mut drawn = Drawn::new();

    // The title with its done mark and nature marker.
    let mut head = Vec::new();
    if let Some(c) = p.nature(d.nature) {
        head.push(Span::styled("▍", Style::new().fg(c)));
    }
    let mark = match d.kind {
        RowKind::Template | RowKind::Upcoming => "↻ ",
        _ if d.done => "✓ ",
        _ => "○ ",
    };
    head.push(Span::styled(mark, p.muted()));
    let title_style = if d.done {
        p.bold().patch(p.muted())
    } else {
        p.bold()
    };
    head.extend(inline(&d.title, title_style));
    for line in text::wrap(head, width, "  ") {
        drawn.push(line, false);
    }

    // Where it lives and when.
    let mut facts: Vec<Span<'static>> = Vec::new();
    let fact = |facts: &mut Vec<Span<'static>>, s: Span<'static>| {
        if !facts.is_empty() {
            facts.push(Span::styled(" · ", p.muted()));
        }
        facts.push(s);
    };
    if !d.home.is_empty() {
        fact(&mut facts, Span::styled(d.home.clone(), p.muted()));
    }
    if let Some(day) = &d.day {
        let style = if day.starts_with("overdue") {
            p.danger()
        } else {
            Style::new()
        };
        fact(&mut facts, Span::styled(day.clone(), style));
    }
    if d.stashed {
        fact(&mut facts, Span::raw("stashed"));
    }
    if let Some(rule) = &d.recurrence {
        fact(&mut facts, Span::raw(format!("↻ {rule}")));
    }
    if let Some(c) = p.nature(d.nature) {
        let label = if d.nature == iwilldo_core::view_model::NatureVm::Red {
            "must do"
        } else {
            "nice to do"
        };
        fact(&mut facts, Span::styled(label, Style::new().fg(c)));
    }
    if let Some(a) = &d.assignee {
        fact(&mut facts, Span::styled(format!("@{}", a.label), p.chip(a)));
    }
    for line in text::wrap(facts, width, "") {
        drawn.push(line, false);
    }
    drawn.push(Line::from(""), false);

    // The description.
    let editing_description = matches!(
        &app.vm.editing,
        Some(e) if e.kind == iwilldo_core::view_model::EditKind::Description
    );
    if editing_description {
        drawn.push(Line::styled("Editing the description…", p.muted()), false);
    } else if d.description.trim().is_empty() {
        let keys = app
            .config
            .keymap
            .hint(iwilldo_core::CommandId::EditDescription);
        let hint = if keys.is_empty() {
            "No description".to_owned()
        } else {
            format!("No description · {keys} to write one")
        };
        drawn.push(Line::styled(hint, p.muted()), false);
    } else {
        for line in text::markdown(&d.description, width, p.muted(), p.accent()) {
            drawn.push(line, false);
        }
    }

    // The checklist (with a new item's ghost line, even when it is empty).
    let edit = EditSpot::of(&app.vm);
    let items = d
        .checklist
        .rows
        .iter()
        .filter(|r| r.kind != RowKind::Placeholder);
    if items.clone().next().is_some()
        || list_has_focus(&d.checklist)
        || !d.checklist.done.is_empty()
        || edit
            .as_ref()
            .is_some_and(|e| e.row.list == d.checklist.list)
    {
        drawn.push(Line::from(""), false);
        drawn.extend(list_lines(
            p,
            &d.checklist,
            &[],
            width,
            true,
            Fit::Wide,
            edit.as_ref(),
        ));
    }

    // Who made it, and what the keys do here.
    drawn.push(Line::from(""), false);
    if !d.created.is_empty() {
        drawn.push(Line::styled(d.created.clone(), p.muted()), false);
    }
    let mut actions = d.actions.clone();
    app.config.keymap.fill_hints(&mut actions);
    // Each action whole on a line: its keys, then what it does.
    let mut line: Vec<Span<'static>> = Vec::new();
    let mut lines = Vec::new();
    for a in actions.iter().filter(|a| a.enabled && !a.hint.is_empty()) {
        let entry = [
            Span::styled(a.hint.clone(), p.bold()),
            Span::styled(format!(" {}", a.label), p.muted()),
        ];
        let w = text::spans_width(&entry);
        let used = text::spans_width(&line);
        if used > 0 && used + 2 + w > width {
            lines.push(Line::from(std::mem::take(&mut line)));
        }
        if !line.is_empty() {
            line.push(Span::raw("  "));
        }
        line.extend(text::fit(entry.to_vec(), width));
    }
    if !line.is_empty() {
        lines.push(Line::from(line));
    }
    if !lines.is_empty() {
        drawn.push(Line::from(""), false);
        for l in lines {
            drawn.push(l, false);
        }
    }
    frame.render_widget(
        Paragraph::new(scrolled(drawn, inner.height as usize, p.muted())),
        inner,
    );
}

fn list_has_focus(list: &iwilldo_core::view_model::ListVm) -> bool {
    list.rows.iter().chain(&list.done).any(|r| r.focused)
}

/// Rows of a list as they'd be drawn wide (search results).
pub fn result_lines(p: &Palette, rows_: &[iwilldo_core::view_model::RowVm], width: usize) -> Drawn {
    let mut drawn = Drawn::new();
    for row in rows_ {
        drawn.push(row_line(p, row, width, Fit::Wide, false), row.focused);
    }
    drawn
}
