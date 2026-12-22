//! Rows, lists and source entries as lines: the nature marker, the done
//! mark, the title (light Markdown) and the chips, cut to the column.

use iwilldo_core::{
    ViewModel,
    event::{ListRef, RowRef},
    view_model::{ChipVm, EditKind, ListVm, RowKind, RowVm, SourceEntryVm},
};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

use super::{
    text::{self, inline, spans_width},
    theme::Palette,
};

/// How a row uses its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Every chip that fits, the title cut to one line.
    Wide,
    /// Every chip that fits, the title wrapped (the panes' columns).
    Column,
    /// Only the short chips, the title wrapped (calendar cells).
    Compact,
    /// Only the short chips, the title cut to one line.
    Dense,
}

impl Fit {
    /// The same chips on one line per row, for a list out of height.
    pub fn one_line(self) -> Fit {
        match self {
            Fit::Wide | Fit::Column => Fit::Wide,
            Fit::Compact | Fit::Dense => Fit::Dense,
        }
    }

    fn wraps(self) -> bool {
        matches!(self, Fit::Column | Fit::Compact)
    }

    fn all_chips(self) -> bool {
        matches!(self, Fit::Wide | Fit::Column)
    }
}

/// Calendar cells narrower than this leave out the todo mark: the title
/// needs the two columns more.
const MARK_FROM: usize = 12;

/// The marker and done mark before a row's title (three columns; one for
/// a placeholder, which has neither).
fn prefix(p: &Palette, row: &RowVm, width: usize, fit: Fit) -> Vec<Span<'static>> {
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
        RowKind::Task | RowKind::ChecklistItem if !fit.all_chips() && width < MARK_FROM => {
            Span::raw("")
        }
        RowKind::Task | RowKind::ChecklistItem => Span::raw("○ "),
    };
    vec![marker, mark]
}

/// A home chip as text: its icon (when it has one) and its label.
pub fn home_text(chip: &ChipVm) -> String {
    match icon(chip) {
        Some(icon) => format!("{icon} {}", chip.label),
        None => chip.label.clone(),
    }
}

/// A home chip's project icon (`short` is an initial without one).
fn icon(chip: &ChipVm) -> Option<&str> {
    let first = chip.short.chars().next()?;
    (!first.is_alphanumeric()).then_some(&chip.short)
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

type Chip = Vec<Span<'static>>;

/// The chips after a title that `fits` lets through: all of them, else with
/// the home as its icon alone, else without the least important ones.
fn chips_that_fit(p: &Palette, row: &RowVm, fit: Fit, fits: impl Fn(&[Chip]) -> bool) -> Vec<Chip> {
    let mut chips = extras(p, row, fit, false);
    if !fits(&chips) {
        chips = extras(p, row, fit, true);
    }
    while !chips.is_empty() && !fits(&chips) {
        chips.pop();
    }
    chips
}

/// A row's chips, most important first; `short`: a home is its icon.
fn extras(p: &Palette, row: &RowVm, fit: Fit, short: bool) -> Vec<Chip> {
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
    if fit.all_chips() {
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
            let text = if short {
                icon(home).map(str::to_owned)
            } else {
                Some(home_text(home))
            };
            out.extend(text.map(|t| vec![Span::styled(t, p.chip(home))]));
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

/// The most lines a title wraps to; the last one is cut.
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

/// One row as lines, `width` columns wide. Where `fit` wraps, a title takes
/// up to [`WRAP_LINES`] lines under its first column, so a narrow column
/// still shows whole titles, with the chips that fit after its last line.
/// `editing` marks the row the open editor renames.
pub fn row_lines(
    p: &Palette,
    row: &RowVm,
    width: usize,
    fit: Fit,
    editing: bool,
) -> Vec<Line<'static>> {
    if !fit.wraps() || row.kind == RowKind::Placeholder {
        return vec![row_line(p, row, width, fit, editing)];
    }
    let mut left = prefix(p, row, width, fit);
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
    let chips = chips_that_fit(p, row, fit, |chips| {
        last_w + chips.iter().map(|c| spans_width(c) + 1).sum::<usize>() <= room
    });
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
    let mut left = prefix(p, row, width, fit);
    if editing {
        left.push(Span::styled("✎ ", p.accent()));
    }
    let base = title_style(p, row);
    let mut title = inline(&row.title, base);
    // A calendar full of "Nothing planned" is noise.
    if row.kind == RowKind::Placeholder && !fit.all_chips() {
        title = vec![Span::styled("·", base)];
    }
    let title_w = spans_width(&title);
    // Chips give way to a readable title.
    let chips = chips_that_fit(p, row, fit, |chips| {
        let chips_w: usize = chips.iter().map(|c| spans_width(c) + 1).sum();
        let gap = usize::from(!chips.is_empty());
        width.saturating_sub(spans_width(&left) + chips_w + gap) >= title_w.min(12)
    });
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
    /// The first line of each row (headers and gaps are not rows).
    pub rows: Vec<usize>,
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
        self.rows.push(self.lines.len());
        for (i, line) in lines.into_iter().enumerate() {
            self.push(line, focused && i == last);
        }
    }

    pub fn extend(&mut self, other: Drawn) {
        if let Some(f) = other.focus {
            self.focus = Some(self.lines.len() + f);
        }
        let base = self.lines.len();
        self.rows.extend(other.rows.iter().map(|r| base + r));
        self.lines.extend(other.lines);
    }
}

/// Where the open editor (`ViewModel::editing`) shows in the panes: a ✎ on
/// the row, tree entry or section it renames, or a ghost line ("✎ New
/// task", the core's placeholder) where a new one will go, after its row or
/// before it (`EditingVm::above`). A row shown twice is marked only where
/// it is focused.
#[derive(Clone, Debug)]
pub struct EditSpot {
    pub row: RowRef,
    pub kind: EditKind,
    pub above: bool,
    pub label: String,
    /// Some copy of the row is focused: only that copy is marked.
    focused_copy: bool,
}

impl EditSpot {
    pub fn of(vm: &ViewModel) -> Option<EditSpot> {
        let e = vm.editing.as_ref()?;
        let lists = vm
            .sources
            .lists
            .iter()
            .chain(&vm.sources.stash)
            .chain(&vm.plan.overdue)
            .chain(vm.plan.days.iter().map(|d| &d.list))
            .chain(vm.detail.iter().map(|d| &d.checklist));
        let focused_copy = lists
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .chain(vm.plan.days.iter().flat_map(|d| &d.upcoming))
            .any(|r| r.row == e.row && r.focused)
            || vm
                .sources
                .entries
                .iter()
                .any(|x| x.row == e.row && x.focused);
        Some(EditSpot {
            row: e.row.clone(),
            kind: e.kind,
            above: e.above,
            label: e.placeholder.trim_end_matches('…').to_owned(),
            focused_copy,
        })
    }

    /// This copy of the row is the editor's.
    fn at(&self, row: &RowRef, focused: bool) -> bool {
        *row == self.row && (focused || !self.focused_copy)
    }

    /// The editor renames this row in place.
    fn renames(&self, row: &RowVm) -> bool {
        matches!(self.kind, EditKind::Title | EditKind::ChecklistItem)
            && self.at(&row.row, row.focused)
    }

    /// A new task or checklist item goes next to this row.
    fn new_beside(&self, row: &RowVm) -> bool {
        matches!(self.kind, EditKind::NewTask | EditKind::NewChecklistItem)
            && self.at(&row.row, row.focused)
    }

    /// The editor renames this list's section.
    pub fn renames_list(&self, list: &ListVm) -> bool {
        self.kind == EditKind::TreeTitle && self.row.list == list.list && list.list != ListRef::Tree
    }

    /// A new section goes after this list.
    fn new_after_list(&self, list: &ListVm) -> bool {
        self.kind == EditKind::NewSection
            && self.row.list == list.list
            && list.list != ListRef::Tree
    }

    /// The editor renames this tree entry.
    pub fn renames_entry(&self, e: &SourceEntryVm) -> bool {
        self.kind == EditKind::TreeTitle && self.at(&e.row, e.focused)
    }

    /// A new project or folder (beside it), or a task (from the Inbox
    /// or Stash entry, under it), goes next to this entry: the ghost's depth.
    pub fn new_beside_entry(&self, e: &SourceEntryVm) -> Option<u32> {
        if !self.at(&e.row, e.focused) {
            return None;
        }
        match self.kind {
            EditKind::NewProject | EditKind::NewFolder => Some(e.depth),
            EditKind::NewTask => Some(e.depth + 1),
            _ => None,
        }
    }

    /// The ghost line: `indent`, then ✎ and the placeholder.
    pub fn ghost(&self, p: &Palette, indent: &str, width: usize) -> Line<'static> {
        let spans = vec![
            Span::raw(indent.to_owned()),
            Span::styled("✎ ", p.accent()),
            Span::styled(self.label.clone(), p.muted().add_modifier(Modifier::ITALIC)),
        ];
        let mut spans = text::fit(spans, width);
        text::pad(&mut spans, width, Style::new());
        Line::from(spans)
    }
}

/// A header inside a pane: the title, a rule, then the subtitle where there
/// is room for both.
pub fn rule_line(
    p: &Palette,
    title: Vec<Span<'static>>,
    subtitle: &str,
    width: usize,
) -> Line<'static> {
    // In line with the pane's title, past the rows' markers.
    let title = std::iter::once(Span::raw(" ")).chain(title).collect();
    let mut spans = text::fit(title, width);
    let used = spans_width(&spans);
    let right = if subtitle.is_empty() || used + 3 + text::width(subtitle) > width {
        String::new()
    } else {
        format!(" {subtitle}")
    };
    let rule = width.saturating_sub(used + 1 + text::width(&right));
    if rule > 0 {
        spans.push(Span::styled(
            format!(" {}{right}", "─".repeat(rule)),
            p.muted(),
        ));
    }
    Line::from(spans)
}

/// A list: optionally its header, then its todo rows (or placeholder), its
/// upcoming occurrences, and its done rows (or the fold that hides them);
/// with the open editor's mark or ghost line (`edit`).
pub fn list_lines(
    p: &Palette,
    list: &ListVm,
    upcoming: &[RowVm],
    width: usize,
    header: bool,
    fit: Fit,
    edit: Option<&EditSpot>,
) -> Drawn {
    let mut out = Drawn::new();
    if header {
        let mut title = Vec::new();
        if edit.is_some_and(|e| e.renames_list(list)) {
            title.push(Span::styled("✎ ", p.accent()));
        }
        title.extend(inline(&list.title, p.bold()));
        out.push(rule_line(p, title, &list.subtitle, width), false);
    }
    let renames = |r: &RowVm| edit.is_some_and(|e| e.renames(r));
    let ghost = |e: &EditSpot| e.ghost(p, " ", width);
    for row in &list.rows {
        let beside = edit.filter(|e| e.new_beside(row));
        // A new row in an empty list takes its placeholder's place.
        if let Some(e) = beside.filter(|_| row.kind == RowKind::Placeholder) {
            out.push(ghost(e), false);
            continue;
        }
        if let Some(e) = beside.filter(|e| e.above) {
            out.push(ghost(e), false);
        }
        out.push_lines(row_lines(p, row, width, fit, renames(row)), row.focused);
        if let Some(e) = beside.filter(|e| !e.above) {
            out.push(ghost(e), false);
        }
    }
    for row in upcoming {
        out.push_lines(row_lines(p, row, width, fit, false), row.focused);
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
            out.push_lines(row_lines(p, row, width, fit, renames(row)), row.focused);
        }
    }
    if let Some(e) = edit.filter(|e| e.new_after_list(list)) {
        out.push(Line::from(""), false);
        out.push(e.ghost(p, "", width), false);
    }
    out
}

/// A sources entry: the tree's indent and fold, the icon (or colour dot),
/// the title, then the counts. `editing` marks the entry being renamed.
pub fn entry_line(p: &Palette, e: &SourceEntryVm, width: usize, editing: bool) -> Line<'static> {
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
    if editing {
        left.push(Span::styled("✎ ", p.accent()));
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
