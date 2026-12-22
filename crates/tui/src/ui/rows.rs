//! Rows, lists and source entries as lines: the nature marker, the done
//! mark, the title (light Markdown) and the chips, cut to the column.

use iwilldo_core::view_model::{ChipVm, ListVm, RowKind, RowVm, SourceEntryVm};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

use super::{
    text::{self, inline, spans_width},
    theme::Palette,
};

/// How much room a row has: wide lists show every chip, day columns only
/// the short ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Wide,
    Compact,
}

/// The marker and done mark before a row's title (three columns; one for
/// a placeholder, which has neither).
fn prefix(p: &Palette, row: &RowVm) -> Vec<Span<'static>> {
    if row.kind == RowKind::Placeholder {
        return vec![Span::raw(" ")];
    }
    let marker = match p.nature(row.nature) {
        Some(c) if row.kind != RowKind::Placeholder => Span::styled("▍", Style::new().fg(c)),
        _ => Span::raw(" "),
    };
    let mark = match row.kind {
        RowKind::Placeholder => Span::raw("  "),
        RowKind::Upcoming | RowKind::Template => Span::styled("↻ ", p.muted()),
        RowKind::Task | RowKind::ChecklistItem if row.done => Span::styled("✓ ", p.muted()),
        RowKind::Task | RowKind::ChecklistItem => Span::raw("○ "),
    };
    vec![marker, mark]
}

/// A home chip as text: its icon (when it has one) and its label.
pub fn home_text(chip: &ChipVm) -> String {
    let icon = chip
        .short
        .chars()
        .next()
        .is_some_and(|c| !c.is_alphanumeric());
    if icon {
        format!("{} {}", chip.short, chip.label)
    } else {
        chip.label.clone()
    }
}

/// The title's style for the row's state.
fn title_style(p: &Palette, row: &RowVm) -> Style {
    let mut style = Style::new();
    match row.kind {
        RowKind::Placeholder | RowKind::Upcoming => {
            style = p.muted().add_modifier(Modifier::ITALIC);
        }
        _ if row.done => {
            style = p.muted().add_modifier(Modifier::CROSSED_OUT);
        }
        _ => {}
    }
    if row.cut {
        style = style.add_modifier(Modifier::DIM | Modifier::ITALIC);
    }
    style
}

/// The chips after a title, most important first.
fn extras(p: &Palette, row: &RowVm, fit: Fit) -> Vec<Vec<Span<'static>>> {
    let mut out = Vec::new();
    if let Some(assignee) = &row.assignee {
        out.push(vec![Span::styled(
            assignee.short.clone(),
            p.chip(assignee).add_modifier(Modifier::BOLD),
        )]);
    }
    if let Some(checklist) = &row.checklist {
        out.push(vec![Span::styled(checklist.clone(), p.muted())]);
    }
    if fit == Fit::Wide {
        if let Some(day) = &row.day {
            let style = if day.starts_with("overdue") {
                p.danger()
            } else {
                p.muted()
            };
            out.push(vec![Span::styled(day.clone(), style)]);
        }
        if row.stashed {
            out.push(vec![Span::styled("stash", p.muted())]);
        }
        if let Some(home) = &row.home {
            out.push(vec![Span::styled(home_text(home), p.chip(home))]);
        }
    }
    if row.has_description {
        out.push(vec![Span::styled("≡", p.muted())]);
    }
    if row.recurring && !matches!(row.kind, RowKind::Upcoming | RowKind::Template) {
        out.push(vec![Span::styled("↻", p.muted())]);
    }
    out
}

/// The most lines a title wraps to in a day column; the last one is cut.
pub const WRAP_LINES: usize = 3;

/// Removes trailing spaces from the end of `spans` (a wrapped line keeps
/// the space after its last word).
fn trim_end(spans: &mut Vec<Span<'static>>) {
    while let Some(last) = spans.last_mut() {
        let trimmed = last.content.trim_end();
        if trimmed.is_empty() {
            spans.pop();
            continue;
        }
        if trimmed.len() != last.content.len() {
            last.content = trimmed.to_owned().into();
        }
        break;
    }
}

/// One row as lines, `width` columns wide. Wide lists cut the title to one
/// line; day columns (`Fit::Compact`) wrap it, up to [`WRAP_LINES`] lines
/// under the title's first column, so a narrow column still shows whole
/// titles, with the chips that fit after its last line. `editing` marks
/// the row the open editor renames.
pub fn row_lines(
    p: &Palette,
    row: &RowVm,
    width: usize,
    fit: Fit,
    editing: bool,
) -> Vec<Line<'static>> {
    if fit == Fit::Wide || row.kind == RowKind::Placeholder {
        return vec![row_line(p, row, width, fit, editing)];
    }
    let mut left = prefix(p, row);
    if editing {
        left.push(Span::styled("✎ ", p.accent()));
    }
    let indent = spans_width(&left);
    let room = width.saturating_sub(indent);
    if room < 3 {
        return vec![row_line(p, row, width, fit, editing)];
    }
    let mut lines: Vec<Vec<Span<'static>>> =
        text::wrap(inline(&row.title, title_style(p, row)), room, "")
            .into_iter()
            .map(|l| l.spans)
            .collect();
    if lines.len() > WRAP_LINES {
        let mut rest: Vec<Span<'static>> = lines
            .split_off(WRAP_LINES - 1)
            .into_iter()
            .flatten()
            .collect();
        trim_end(&mut rest);
        lines.push(text::fit(rest, room));
    }
    for line in &mut lines {
        trim_end(line);
    }
    // The chips that fit after the last line, most important first.
    let last_w = lines.last().map_or(0, |l| spans_width(l));
    let mut chips = extras(p, row, fit);
    let chips_w =
        |chips: &[Vec<Span<'static>>]| -> usize { chips.iter().map(|c| spans_width(c) + 1).sum() };
    while !chips.is_empty() && last_w + chips_w(&chips) > room {
        chips.pop();
    }
    let mut right: Vec<Span<'static>> = Vec::new();
    for (i, chip) in chips.into_iter().enumerate() {
        if i > 0 {
            right.push(Span::raw(" "));
        }
        right.extend(chip);
    }
    let count = lines.len();
    lines
        .into_iter()
        .enumerate()
        .map(|(i, title)| {
            let mut spans = if i == 0 {
                left.clone()
            } else {
                vec![Span::raw(" ".repeat(indent))]
            };
            spans.extend(title);
            let mut line = if i + 1 == count && !right.is_empty() {
                text::left_right(spans, std::mem::take(&mut right), width, Style::new())
            } else {
                let mut spans = text::fit(spans, width);
                text::pad(&mut spans, width, Style::new());
                Line::from(spans)
            };
            if row.selected {
                line = restyle(line, |s| p.selected(s));
            }
            if row.focused {
                line = restyle(line, |s| p.focused(s));
            }
            line
        })
        .collect()
}

/// One row on one line, `width` columns wide. `editing` marks the row the
/// open editor renames.
pub fn row_line(p: &Palette, row: &RowVm, width: usize, fit: Fit, editing: bool) -> Line<'static> {
    let mut left = prefix(p, row);
    if editing {
        left.push(Span::styled("✎ ", p.accent()));
    }
    let base = title_style(p, row);
    let mut title = inline(&row.title, base);
    // A day column too narrow for "Nothing planned" shows a dot.
    if row.kind == RowKind::Placeholder
        && fit == Fit::Compact
        && spans_width(&left) + spans_width(&title) > width
    {
        title = vec![Span::styled("·", base)];
    }
    let title_w = spans_width(&title);
    let mut chips = extras(p, row, fit);
    let room = |chips: &[Vec<Span<'static>>]| {
        let chips_w: usize = chips.iter().map(|c| spans_width(c) + 1).sum();
        width.saturating_sub(spans_width(&left) + chips_w + usize::from(!chips.is_empty()))
    };
    // Chips give way (least important first) to a readable title.
    while !chips.is_empty() && room(&chips) < title_w.min(12) {
        chips.pop();
    }
    let mut right: Vec<Span<'static>> = Vec::new();
    for (i, chip) in chips.into_iter().enumerate() {
        if i > 0 {
            right.push(Span::raw(" "));
        }
        right.extend(chip);
    }
    left.extend(title);
    let mut line = if right.is_empty() {
        let mut spans = text::fit(left, width);
        text::pad(&mut spans, width, Style::new());
        Line::from(spans)
    } else {
        text::left_right(left, right, width, Style::new())
    };
    if row.selected {
        line = restyle(line, |s| p.selected(s));
    }
    if row.focused {
        line = restyle(line, |s| p.focused(s));
    }
    line
}

/// Every span of `line` through `f`.
pub fn restyle(line: Line<'static>, f: impl Fn(Style) -> Style) -> Line<'static> {
    Line::from(
        line.spans
            .into_iter()
            .map(|s| Span::styled(s.content, f(s.style)))
            .collect::<Vec<_>>(),
    )
}

/// What a list draws: its lines, and which one is focused (for scrolling).
#[derive(Default)]
pub struct Drawn {
    pub lines: Vec<Line<'static>>,
    pub focus: Option<usize>,
}

impl Drawn {
    pub fn new() -> Drawn {
        Drawn::default()
    }

    pub fn push(&mut self, line: Line<'static>, focused: bool) {
        if focused {
            self.focus = Some(self.lines.len());
        }
        self.lines.push(line);
    }

    /// A row drawn on several lines; scrolling keeps its last one in view.
    pub fn push_lines(&mut self, lines: Vec<Line<'static>>, focused: bool) {
        let last = lines.len().saturating_sub(1);
        for (i, line) in lines.into_iter().enumerate() {
            self.push(line, focused && i == last);
        }
    }

    pub fn extend(&mut self, other: Drawn) {
        if let Some(f) = other.focus {
            self.focus = Some(self.lines.len() + f);
        }
        self.lines.extend(other.lines);
    }
}

/// A list: optionally its header, then its todo rows (or placeholder), its
/// upcoming occurrences, and its done rows (or the fold that hides them).
pub fn list_lines(
    p: &Palette,
    list: &ListVm,
    upcoming: &[RowVm],
    width: usize,
    header: bool,
    fit: Fit,
    editing: Option<&iwilldo_core::event::RowRef>,
) -> Drawn {
    let mut out = Drawn::new();
    if header {
        out.push(
            text::left_right(
                inline(&list.title, p.bold()),
                vec![Span::styled(list.subtitle.clone(), p.muted())],
                width,
                Style::new(),
            ),
            false,
        );
    }
    let is_editing = |r: &RowVm| editing.is_some_and(|e| *e == r.row);
    for row in list.rows.iter().chain(upcoming) {
        out.push_lines(row_lines(p, row, width, fit, is_editing(row)), row.focused);
    }
    if list.done_folded {
        if !list.done.is_empty() {
            out.push(
                Line::styled(format!("  ▸ {} done", list.done.len()), p.muted()),
                false,
            );
        }
    } else {
        for row in &list.done {
            out.push_lines(row_lines(p, row, width, fit, is_editing(row)), row.focused);
        }
    }
    out
}

/// A sources entry: the tree's indent and fold, the icon (or colour dot),
/// the title, then the counts.
pub fn entry_line(p: &Palette, e: &SourceEntryVm, width: usize) -> Line<'static> {
    let mut left = vec![Span::raw("  ".repeat(e.depth as usize))];
    let fold = match (e.is_folder || e.has_children, e.expanded) {
        (true, true) => "▾ ",
        (true, false) => "▸ ",
        (false, _) => "  ",
    };
    left.push(Span::styled(fold, p.muted()));
    let color = p.preset(e.color.as_deref());
    if !e.icon.is_empty() {
        left.push(Span::raw(format!("{} ", e.icon)));
    } else if let Some(c) = color {
        left.push(Span::styled("● ", Style::new().fg(c)));
    }
    let mut title = Style::new();
    if e.selected {
        title = p.accent();
    }
    left.push(Span::styled(e.title.clone(), title));
    let mut right = Vec::new();
    if !e.count.is_empty() {
        right.push(Span::styled(e.count.clone(), p.muted()));
    }
    if !e.overdue.is_empty() {
        if !right.is_empty() {
            right.push(Span::raw(" "));
        }
        right.push(Span::styled(format!("!{}", e.overdue), p.danger()));
    }
    let mut line = text::left_right(left, right, width, Style::new());
    if e.focused {
        line = restyle(line, |s| p.focused(s));
    }
    line
}
