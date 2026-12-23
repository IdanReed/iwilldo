//! The panes: the tree, the selected source's lists, the stash column, the
//! plan in its four modes, and the detail of the focused task
//! (`docs/layout.md`). Each is a header line and a body that scrolls to
//! keep its focused row in view; one-cell rules separate them, the heavy one
//! being the divider.

use iwilldo_core::{
    CommandId,
    event::{Flow, PaneId, PlanMode, Source},
    view_model::{DayVm, DetailVm, ListVm, RowKind},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{
    LeftColumn, Pane, focused_left, focused_pane,
    geometry::{self, DAY_ACROSS_FIT, DAY_ACROSS_MIN, DAY_COLUMN_MIN, DAY_MIN, SectionColumn},
    list_focused,
    placing::{self, Spot},
    rows::{Drawn, EditSpot, Fit, entry_line, list_lines, restyle, row_line, rule_line},
    text::{self, inline, left_right},
    theme::{Palette, Surface},
};
use crate::app::{App, Divider, Slot};

/// Lines that fit in `height`, scrolled so `focus` is visible (with a line
/// of context under it), with "↓ N more" when some are cut below.
pub fn scrolled(drawn: Drawn, height: usize, muted: Style) -> Vec<Line<'static>> {
    let Drawn {
        mut lines, focus, ..
    } = drawn;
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

/// The part of `drawn` that fits in `height` lines, from `offset` on, moved
/// as little as shows the focused row. What is cut is counted on the last
/// line, in `unit`s: "+3 more", or "↑ 2 ↓ 3" once scrolled.
pub fn clip(
    drawn: Drawn,
    height: usize,
    offset: &mut usize,
    unit: &str,
    muted: Style,
) -> Vec<Line<'static>> {
    let Drawn {
        mut lines,
        focus,
        rows,
        ..
    } = drawn;
    if lines.len() <= height {
        *offset = 0;
        return lines;
    }
    if height == 0 {
        return Vec::new();
    }
    // One line has no room to count.
    let window = if height > 1 { height - 1 } else { 1 };
    *offset = (*offset).min(lines.len() - window);
    if let Some(last) = focus {
        let first = rows.iter().copied().rfind(|r| *r <= last).unwrap_or(last);
        // A line of context below, and above it the header of the first row.
        let below = (last + 1 + usize::from(window > 2)).min(lines.len());
        *offset = (*offset).max(below.saturating_sub(window));
        let above = match rows.first() {
            Some(r) if *r == first => 0,
            _ => first,
        };
        if *offset > above && last < above + window {
            *offset = above;
        }
        *offset = (*offset).min(first);
    }
    let end = *offset + window;
    if height > 1 {
        let above = rows.iter().filter(|r| **r < *offset).count();
        let below = rows.iter().filter(|r| **r >= end).count();
        let text_below = lines[end..].iter().any(|l| l.width() > 0);
        lines.truncate(end);
        lines.push(Line::styled(
            match (above, below) {
                // The rest of a row, or text without rows (a description).
                (0, 0) if text_below => " …".to_owned(),
                (0, 0) => String::new(),
                (0, n) => format!(" +{n} {unit}"),
                (n, 0) => format!(" ↑ {n}"),
                (a, b) => format!(" ↑ {a} ↓ {b}"),
            },
            muted,
        ));
    } else {
        lines.truncate(end);
    }
    lines.drain(..*offset);
    lines
}

/// [`clip`] with the offset kept for `slot`.
fn clip_slot(
    app: &App,
    slot: Slot,
    drawn: Drawn,
    height: usize,
    p: &Palette,
) -> Vec<Line<'static>> {
    let mut scroll = app.scroll.borrow_mut();
    let offset = scroll.entry(slot).or_default();
    clip(drawn, height, offset, "more", p.muted())
}

/// Draws `drawn` as the scrolling body of a pane, `slot`.
fn draw_body(frame: &mut Frame, app: &App, p: &Palette, slot: Slot, mut drawn: Drawn, area: Rect) {
    let spots = std::mem::take(&mut drawn.spots);
    let lines = clip_slot(app, slot.clone(), drawn, area.height.into(), p);
    let offset = app.scroll.borrow().get(&slot).copied().unwrap_or_default();
    placing::record(app, area, offset, &spots);
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn draw(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let panes = geometry::panes(app, area);
    for (pane, surface) in [
        (panes.tree, Surface::Tree),
        (panes.lists, Surface::Lists),
        (panes.stash, Surface::Lists),
        (panes.plan, Surface::Plan),
        (panes.detail, Surface::Detail),
    ] {
        if let Some(area) = pane {
            p.fill(frame.buffer_mut(), area, surface);
        }
    }
    for rule in &panes.rules {
        draw_rule(frame, *rule, "│", "─", p.rule());
    }
    let dragged = app.dragging();
    let style = |held: bool| if held { p.accent() } else { p.rule() };
    if let Some(split) = &panes.split {
        let held = dragged == Some(Divider::Plan);
        draw_rule(frame, split.divider, "┃", "━", style(held));
    }
    if let Some(area) = panes.tree {
        draw_tree(frame, app, p, area);
    }
    if let Some(area) = panes.lists {
        draw_lists(frame, app, p, &panes.sections, area);
    }
    // Over the panes: they own no divider's cells but the section columns'.
    for edge in &panes.edges {
        let held = match dragged {
            // The section columns move together.
            Some(Divider::Pane(PaneId::Section, _)) => edge.pane == PaneId::Section,
            Some(Divider::Pane(pane, _)) => edge.pane == pane,
            _ => false,
        };
        draw_rule(frame, edge.line, "│", "─", style(held));
    }
    if let (Some(area), Some(stash)) = (panes.stash, &app.vm.sources.stash) {
        let focused = focused_left(&app.vm) == Some(LeftColumn::Stash);
        let column = Column::whole(area);
        draw_list_column(frame, app, p, stash, column, focused);
    }
    if let Some(area) = panes.plan {
        draw_plan(frame, app, p, area);
    }
    if let (Some(area), Some(detail)) = (panes.detail, &app.vm.detail) {
        draw_detail(frame, app, p, detail, area);
    }
}

fn draw_rule(frame: &mut Frame, area: Rect, vertical: &str, horizontal: &str, style: Style) {
    let symbol = if area.width == 1 {
        vertical
    } else {
        horizontal
    };
    let area = area.intersection(frame.area());
    let buf = frame.buffer_mut();
    for at in area.positions() {
        buf[at].set_symbol(symbol).set_style(style);
    }
}

/// A pane's title: accented in the focused pane.
fn title_style(p: &Palette, focused: bool) -> Style {
    if focused { p.accent() } else { p.bold() }
}

/// Draws a pane: its header line, then its body from the next line on.
/// Returns the body's area.
fn draw_header(frame: &mut Frame, header: Line<'static>, area: Rect) -> Rect {
    frame.render_widget(
        Paragraph::new(header),
        Rect { height: 1, ..area }.intersection(area),
    );
    Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(1),
    )
}

fn draw_tree(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let vm = &app.vm;
    let title = vm
        .space
        .as_ref()
        .map_or_else(|| "Sources".to_owned(), |s| s.name.clone());
    let filter = vm
        .space
        .as_ref()
        .filter(|s| s.shared)
        .map(|s| Span::styled(if s.yours_only { "Yours" } else { "All" }, p.muted()));
    let width = area.width as usize;
    let focused = focused_left(vm) == Some(LeftColumn::Tree);
    let header = left_right(
        vec![Span::styled(format!(" {title}"), title_style(p, focused))],
        filter.into_iter().collect(),
        width,
        Style::new(),
    );
    let body = draw_header(frame, header, area);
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
        let spot = Spot::Entry(e.row.clone());
        drawn.spots.push((drawn.lines.len(), spot));
        drawn.push_lines(vec![entry_line(p, e, width, renames)], e.focused);
    }
    if let Some((_, ghost)) = after {
        drawn.push(ghost, false);
    }
    draw_body(frame, app, p, Slot::Tree, drawn, body);
}

/// The selected source's lists: its one list, or a project's sections, each
/// in a column of its own (`sections`) or one under the other.
fn draw_lists(frame: &mut Frame, app: &App, p: &Palette, sections: &[SectionColumn], area: Rect) {
    let vm = &app.vm;
    let lists = &vm.sources.lists;
    let focused = lists.iter().position(list_focused);
    let source = vm.sources.selected.clone();
    if !matches!(source, Source::Project { .. }) {
        if let Some(list) = lists.first() {
            let column = Column::whole(area);
            draw_list_column(frame, app, p, list, column, focused.is_some());
        }
        return;
    }
    if !sections.is_empty() {
        // Without the tree, the columns leave a line for the project.
        if sections.iter().all(|c| c.area.y > area.y) {
            let header = project_header(app, p, focused.is_some(), area.width.into());
            draw_header(frame, header, area);
        }
        draw_section_columns(frame, app, p, sections);
        return;
    }
    let width = area.width as usize;
    let header = project_header(app, p, focused.is_some(), width);
    let body = draw_header(frame, header, area);
    let edit = EditSpot::of(vm);
    let mut drawn = Drawn::new();
    for (i, list) in lists.iter().enumerate() {
        if i > 0 {
            drawn.push(Line::from(""), false);
        }
        let spot = Spot::List(list.list.clone());
        drawn.spots.push((drawn.lines.len(), spot));
        let lines = |width, header| {
            let edit = edit.as_ref();
            list_lines(p, list, &[], width, header, Fit::Column, edit)
        };
        drawn.extend(if list.target {
            let title = inline(&list.title, p.accent());
            let inner = lines(width.saturating_sub(2), false);
            placing::outlined(p, title, &list.subtitle, inner, width)
        } else {
            lines(width, true)
        });
    }
    let drawn = drawn.airy(body.height.into()).sides(p, width);
    draw_body(frame, app, p, Slot::Lists(source), drawn, body);
}

/// The selected project's name, with its count.
fn project_header(app: &App, p: &Palette, focused: bool, width: usize) -> Line<'static> {
    let mut title = vec![Span::raw(" ")];
    let mut count = String::new();
    if let Some(entry) = app.vm.sources.entries.iter().find(|e| e.selected) {
        if !entry.icon.is_empty() {
            title.push(Span::raw(format!("{} ", entry.icon)));
        }
        title.push(Span::styled(entry.title.clone(), title_style(p, focused)));
        count.clone_from(&entry.count);
    }
    if !count.is_empty() {
        count.push_str(" left");
    }
    let count = vec![Span::styled(count, p.muted())];
    left_right(title, count, width, Style::new())
}

/// A project's sections side by side; the first and last whole ones count
/// the hidden ones.
fn draw_section_columns(frame: &mut Frame, app: &App, p: &Palette, sections: &[SectionColumn]) {
    let lists = &app.vm.sources.lists;
    let shown = sections.iter().filter(|c| c.whole()).count();
    for (at, column) in sections.iter().enumerate() {
        let list = &lists[column.index];
        let column = Column {
            area: column.area,
            width: column.width.into(),
            hidden: Hidden {
                before: if at == 0 { column.index } else { 0 },
                after: if at + 1 == shown {
                    lists.len() - column.index - 1
                } else {
                    0
                },
            },
        };
        draw_list_column(frame, app, p, list, column, list_focused(list));
        if at + 1 < sections.len() {
            let area = column.area;
            let rule = Rect::new(area.right(), area.y, 1, area.height);
            draw_rule(frame, rule, "│", "─", p.rule());
        }
    }
}

/// A list's column: its place, its whole width (more than its place's when
/// the pane's edge cuts it off) and the columns hidden beside it.
#[derive(Clone, Copy, Debug)]
struct Column {
    area: Rect,
    width: usize,
    hidden: Hidden,
}

impl Column {
    fn whole(area: Rect) -> Column {
        Column {
            area,
            width: area.width.into(),
            hidden: Hidden::default(),
        }
    }
}

/// Columns scrolled out of view on either side of one.
#[derive(Clone, Copy, Debug, Default)]
struct Hidden {
    before: usize,
    after: usize,
}

impl Hidden {
    /// "‹2" before a title.
    fn before(self, p: &Palette) -> Option<Span<'static>> {
        (self.before > 0).then(|| Span::styled(format!("‹{}", self.before), p.muted()))
    }

    /// "3›" at the end of a header.
    fn after(self) -> Option<String> {
        (self.after > 0).then(|| format!("{}›", self.after))
    }
}

/// One list as a column: its title as the pane's header, its rows below.
fn draw_list_column(
    frame: &mut Frame,
    app: &App,
    p: &Palette,
    list: &ListVm,
    column: Column,
    focused: bool,
) {
    let Column {
        area,
        width,
        hidden,
    } = column;
    let whole = Spot::List(list.list.clone());
    placing::record(app, area, 0, &[(0, whole)]);
    let slot = Slot::List(list.list.clone());
    if list.target && area.height > 3 {
        // Its header in the outline's top, its rows inside.
        let mut title = Vec::new();
        title.extend(hidden.before(p));
        title.extend(inline(&list.title, p.accent()));
        let mut subtitle = list.subtitle.clone();
        if let Some(after) = hidden.after() {
            subtitle = format!("{subtitle} {after}").trim_start().to_owned();
        }
        let height = usize::from(area.height) - 2;
        let inner = list_lines(p, list, &[], width - 2, false, Fit::Column, None).airy(height);
        let mut lines = clip_slot(app, slot, inner, height, p);
        lines.resize(height, Line::default());
        let mut boxed = vec![placing::outline_top(p, title, &subtitle, width)];
        let sides = |line| placing::outline_sides(p, line, width);
        boxed.extend(lines.into_iter().map(sides));
        boxed.push(placing::outline_bottom(p, width));
        frame.render_widget(Paragraph::new(boxed), area);
        return;
    }
    let edit = EditSpot::of(&app.vm);
    let mut title = Vec::new();
    title.extend(hidden.before(p));
    title.push(Span::raw(" "));
    if edit.as_ref().is_some_and(|e| e.renames_list(list)) {
        title.push(Span::styled("✎ ", p.accent()));
    }
    title.extend(inline(&list.title, title_style(p, focused)));
    let mut right = vec![Span::styled(list.subtitle.clone(), p.muted())];
    if let Some(after) = hidden.after() {
        right.push(Span::styled(format!(" {after}"), p.muted()));
    }
    let body = draw_header(frame, left_right(title, right, width, Style::new()), area);
    let drawn =
        list_lines(p, list, &[], width, false, Fit::Column, edit.as_ref()).airy(body.height.into());
    draw_body(frame, app, p, slot, drawn, body);
}

/// The plan modes as the header's control names them, whole and short.
const MODES: [(PlanMode, &str, &str); 4] = [
    (PlanMode::Today, "Today", "T"),
    (PlanMode::Week, "Week", "W"),
    (PlanMode::TwoWeeks, "2 weeks", "2W"),
    (PlanMode::Month, "Month", "M"),
];

/// The plan's header: the mode control, the title, what is overdue (with
/// its key), and the keys that move the period; on one line where they fit,
/// else two.
fn plan_header(app: &App, p: &Palette, width: usize) -> Vec<Line<'static>> {
    let plan = &app.vm.plan;
    let keys = |c: CommandId| app.config.keymap.hint(c);
    let control = |short: bool| {
        let mut out = vec![Span::raw(" ")];
        for (i, (mode, name, letter)) in MODES.iter().enumerate() {
            if i > 0 {
                out.push(Span::raw(" "));
            }
            let name = if short { letter } else { name };
            if *mode == plan.mode {
                out.push(Span::styled(format!("[{name}]"), p.accent()));
            } else {
                out.push(Span::styled((*name).to_owned(), p.muted()));
            }
        }
        out
    };
    let modes = if text::spans_width(&control(false)) <= width {
        control(false)
    } else {
        control(true)
    };
    let title = Span::styled(
        format!(" {}", plan.title),
        title_style(p, focused_pane(app) == Pane::Plan),
    );
    // Today mode has the list itself.
    let overdue: Vec<Span<'static>> =
        if plan.mode == PlanMode::Today || plan.overdue_label.is_empty() {
            Vec::new()
        } else {
            let mut out = vec![Span::styled(plan.overdue_label.clone(), p.danger())];
            let roll = keys(CommandId::RollOverdue);
            if !roll.is_empty() {
                out.push(Span::styled(format!(" {roll}: to today"), p.muted()));
            }
            out
        };
    // Previous, this, next: nothing to move in Today mode.
    let mut period: Vec<Span<'static>> = Vec::new();
    if plan.mode != PlanMode::Today {
        let [prev, this, next] = [
            CommandId::PrevWeek,
            CommandId::ThisWeek,
            CommandId::NextWeek,
        ]
        .map(keys);
        if !prev.is_empty() && !next.is_empty() {
            period.push(Span::styled(format!("‹ {prev}"), p.muted()));
            if !this.is_empty() {
                period.push(Span::styled(format!("  {this}"), p.muted()));
            }
            period.push(Span::styled(format!("  {next} ›"), p.muted()));
        }
    }
    let gap = |left: Vec<Span<'static>>, right: Vec<Span<'static>>| -> Vec<Span<'static>> {
        if left.is_empty() || right.is_empty() {
            return left.into_iter().chain(right).collect();
        }
        left.into_iter()
            .chain([Span::raw("  ")])
            .chain(right)
            .collect()
    };
    let fits = |left: &[Span], right: &[Span]| {
        text::spans_width(left) + 2 + text::spans_width(right) <= width
    };
    let line = |left, right| left_right(left, right, width, Style::new());
    let left = gap(modes.clone(), vec![title.clone()]);
    let right = gap(overdue.clone(), period.clone());
    if fits(&left, &right) {
        return vec![line(left, right)];
    }
    let period = if fits(&modes, &period) {
        period
    } else {
        Vec::new()
    };
    let title = vec![title];
    // The label alone before a cut title.
    let overdue = if fits(&title, &overdue) {
        overdue
    } else {
        overdue.into_iter().take(1).collect()
    };
    vec![line(modes, period), line(title, overdue)]
}

fn draw_plan(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let mut body = area;
    for line in plan_header(app, p, area.width.into()) {
        body = draw_header(frame, line, body);
    }
    if body.height == 0 || body.width == 0 {
        return;
    }
    let days = &app.vm.plan.days;
    let edit = EditSpot::of(&app.vm);
    let edit = edit.as_ref();
    let across = app.vm.layout.plan_flow == Flow::Across;
    let weeks = || days.chunks(7).map(|w| w.iter().collect()).collect();
    let weekdays = || {
        (0..days.len().min(7))
            .map(|i| days.iter().skip(i).step_by(7).collect())
            .collect()
    };
    let grid = |columns, kind| Grid { columns, kind };
    match app.vm.plan.mode {
        PlanMode::Today if across => draw_today_across(frame, app, p, edit, body),
        PlanMode::Today => draw_today(frame, app, p, edit, body),
        PlanMode::Week | PlanMode::TwoWeeks if across => {
            draw_days(
                frame,
                app,
                p,
                edit,
                &grid(weekdays(), GridKind::Across),
                body,
            );
        }
        PlanMode::Week | PlanMode::TwoWeeks => {
            draw_days(frame, app, p, edit, &grid(weeks(), GridKind::Down), body);
        }
        PlanMode::Month => {
            draw_days(
                frame,
                app,
                p,
                edit,
                &grid(weekdays(), GridKind::Calendar),
                body,
            );
        }
    }
}

/// The overdue group in a column left of today; today alone fills the
/// width.
fn draw_today_across(
    frame: &mut Frame,
    app: &App,
    p: &Palette,
    edit: Option<&EditSpot>,
    area: Rect,
) {
    let plan = &app.vm.plan;
    let mut cells: Vec<Cell> = plan.overdue.iter().map(Cell::Overdue).collect();
    cells.extend(plan.days.iter().map(Cell::Day));
    let focused = cells.iter().position(|c| match c {
        Cell::Overdue(list) => list_focused(list),
        Cell::Day(day) => day_focused(day),
    });
    // Without room for both, today.
    let focused = focused.or(cells.len().checked_sub(1));
    let columns = geometry::columns(area, cells.len(), DAY_COLUMN_MIN, focused, &mut 0);
    let count = columns.len();
    for (at, (i, rect)) in columns.into_iter().enumerate() {
        let width = rect.width.into();
        let (header, rows, list) = match cells[i] {
            Cell::Overdue(list) => {
                let title = inline(&list.title, p.bold());
                (
                    rule_line(p, title, &list.subtitle, width),
                    list_lines(p, list, &[], width, false, Fit::Column, edit),
                    &list.list,
                )
            }
            Cell::Day(day) => (
                day_header(p, day, width, Hidden::default()),
                day_rows(p, day, width, Fit::Column, edit),
                &day.list.list,
            ),
        };
        let body = draw_header(frame, header, rect);
        placing::record(app, rect, 0, &[(0, Spot::List(list.clone()))]);
        let rows = rows.airy(body.height.into());
        draw_body(frame, app, p, Slot::List(list.clone()), rows, body);
        if at + 1 < count {
            let rule = Rect::new(rect.right(), rect.y, 1, rect.height);
            draw_rule(frame, rule, "│", "─", p.rule());
        }
    }
}

/// A column of Today mode's row.
enum Cell<'a> {
    Overdue(&'a ListVm),
    Day(&'a DayVm),
}

/// The overdue group, then today, in one scrolling column.
fn draw_today(frame: &mut Frame, app: &App, p: &Palette, edit: Option<&EditSpot>, area: Rect) {
    let plan = &app.vm.plan;
    let width = area.width as usize;
    let mut drawn = Drawn::new();
    if let Some(overdue) = &plan.overdue {
        drawn.extend(list_lines(p, overdue, &[], width, true, Fit::Column, edit));
        drawn.push(Line::from(""), false);
    }
    for day in &plan.days {
        let spot = Spot::List(day.list.list.clone());
        drawn.spots.push((drawn.lines.len(), spot));
        drawn.push(day_header(p, day, width, Hidden::default()), false);
        drawn.extend(day_rows(p, day, width, Fit::Column, edit));
    }
    let drawn = drawn.airy(area.height.into());
    draw_body(frame, app, p, Slot::Plan(plan.mode), drawn, area);
}

const CELL_MIN: u16 = 6;

/// How a grid of days uses its room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GridKind {
    /// A column per week, each sharing its height between its own days.
    Down,
    /// A row per week: a column per weekday, a row as high in every column,
    /// scrolling sideways.
    Across,
    /// A month: like a row per week, all of it in view, in small cells.
    Calendar,
}

struct Grid<'a> {
    columns: Vec<Vec<&'a DayVm>>,
    kind: GridKind,
}

/// Columns of days.
fn draw_days(
    frame: &mut Frame,
    app: &App,
    p: &Palette,
    edit: Option<&EditSpot>,
    grid: &Grid,
    area: Rect,
) {
    let Grid { columns, kind } = grid;
    let (min, fit) = match kind {
        GridKind::Down => (DAY_COLUMN_MIN, Fit::Column),
        GridKind::Across => {
            let narrow = super::narrow(app, frame.area().width);
            let squeeze = !narrow && area.width + 1 >= 7 * (DAY_ACROSS_FIT + 1);
            let min = if squeeze {
                DAY_ACROSS_FIT
            } else {
                DAY_ACROSS_MIN
            };
            (min, Fit::Tall)
        }
        GridKind::Calendar => (CELL_MIN, Fit::Compact),
    };
    let find = |f: fn(&DayVm) -> bool| columns.iter().position(|c| c.iter().any(|d| f(d)));
    let focused = find(day_focused);
    let mode = app.vm.plan.mode;
    let shown = if *kind == GridKind::Across {
        let mut scroll = app.scroll.borrow_mut();
        // At first, today is in view.
        let start = !scroll.contains_key(&Slot::Days(mode));
        let show = focused.or_else(|| find(|d| d.is_today).filter(|_| start));
        let offset = scroll.entry(Slot::Days(mode)).or_default();
        geometry::columns(area, columns.len(), min, show, offset)
    } else {
        // Which weeks or weekdays show follows the focus alone: with nothing
        // focused, from Monday.
        geometry::columns(area, columns.len(), min, focused, &mut 0)
    };
    let height = area.height as usize;
    let wants = |airy: bool| {
        let mut wants: Vec<Vec<usize>> = shown
            .iter()
            .map(|(i, rect)| {
                columns[*i]
                    .iter()
                    .enumerate()
                    .map(|(at, d)| {
                        let rows = day_rows(p, d, rect.width.into(), fit, edit);
                        // The next day's header stands off the last block.
                        let next = usize::from(at + 1 < columns[*i].len());
                        1 + if airy {
                            rows.airy_height() + next
                        } else {
                            rows.lines.len()
                        }
                    })
                    .collect()
            })
            .collect();
        if *kind != GridKind::Down {
            let weeks = wants.iter().map(Vec::len).max().unwrap_or(0);
            let most: Vec<usize> = (0..weeks)
                .map(|w| wants.iter().filter_map(|c| c.get(w)).max().copied())
                .map(Option::unwrap_or_default)
                .collect();
            wants.fill(most);
        }
        wants
    };
    // Blank lines between the blocks when every day has room for them. A
    // calendar's cells stay tight: they are for the overview.
    let spaced = wants(true);
    let airy = p.themed_look()
        && *kind != GridKind::Calendar
        && spaced.iter().all(|c| c.iter().sum::<usize>() <= height);
    let wants = if airy { spaced } else { wants(false) };
    // The day (week) the focus is in, when they don't all fit.
    let segment = focused.and_then(|c| columns[c].iter().position(|d| day_focused(d)));
    let mut scroll = app
        .scroll
        .borrow()
        .get(&Slot::Plan(mode))
        .copied()
        .unwrap_or_default();
    let count = shown.len();
    for (at, ((i, rect), wants)) in shown.into_iter().zip(&wants).enumerate() {
        let heights = geometry::share_heights(wants, height);
        let hidden = match kind {
            GridKind::Across => Hidden {
                before: if at == 0 { i } else { 0 },
                after: if at + 1 == count {
                    columns.len() - i - 1
                } else {
                    0
                },
            },
            _ => Hidden::default(),
        };
        let mut drawn = Drawn::new();
        for (day, h) in columns[i].iter().zip(&heights) {
            drawn.rows.push(drawn.lines.len());
            let spot = Spot::List(day.list.list.clone());
            drawn.spots.push((drawn.lines.len(), spot));
            let cell = DayCell {
                day,
                width: rect.width.into(),
                height: *h,
                fit,
                // A day of a row is a column of its own: it scrolls rather
                // than cut its titles.
                scrolls: *kind == GridKind::Across,
                airy,
                hidden,
            };
            drawn.lines.extend(day_cell(app, p, edit, &cell));
        }
        drawn.focus = segment.map(|s| (s + 1) * DAY_MIN - 1);
        let unit = match kind {
            GridKind::Down => "days",
            GridKind::Across | GridKind::Calendar => "weeks",
        };
        let spots = std::mem::take(&mut drawn.spots);
        let lines = clip(drawn, height, &mut scroll, unit, p.muted());
        placing::record(app, rect, scroll, &spots);
        frame.render_widget(Paragraph::new(lines), rect);
        if at + 1 < count {
            let rule = Rect::new(rect.right(), rect.y, 1, rect.height);
            draw_rule(frame, rule, "│", "─", p.rule());
        }
    }
    app.scroll.borrow_mut().insert(Slot::Plan(mode), scroll);
}

fn day_focused(day: &DayVm) -> bool {
    list_focused(&day.list) || day.upcoming.iter().any(|r| r.focused)
}

/// A day's header: today stands out, past days and the neighbouring months'
/// are muted. At the ends of a row of days it counts the `hidden` ones.
fn day_header(p: &Palette, day: &DayVm, width: usize, hidden: Hidden) -> Line<'static> {
    let style = if day.is_today {
        p.accent()
    } else if day.is_past || !day.in_period {
        p.muted()
    } else {
        p.bold()
    };
    let mut label = day.label.clone();
    if day.is_today {
        label.push_str(" •");
    }
    let subtitle = if day.list.rows.iter().all(|r| r.kind == RowKind::Placeholder) {
        ""
    } else {
        &day.list.subtitle
    };
    let label = vec![Span::styled(label, style)];
    let after = hidden.after();
    let subtitle = after.as_deref().unwrap_or(subtitle);
    let mut line = rule_line(p, label, subtitle, width);
    if let Some(before) = hidden.before(p) {
        // In the place of the space before the label.
        line.spans[0] = before;
        line.spans.insert(1, Span::raw(" "));
        let spans = text::fit(std::mem::take(&mut line.spans), width);
        line = Line::from(spans);
    }
    line
}

/// A day's rows, upcoming occurrences and done rows.
fn day_rows(p: &Palette, day: &DayVm, width: usize, fit: Fit, edit: Option<&EditSpot>) -> Drawn {
    let mut drawn = list_lines(p, &day.list, &day.upcoming, width, false, fit, edit);
    if !day.in_period {
        for (i, line) in drawn.lines.iter_mut().enumerate() {
            if drawn.focus != Some(i) {
                *line = restyle(std::mem::take(line), |s| {
                    if p.themed_look() && s.fg.is_some() {
                        s
                    } else {
                        s.patch(p.muted())
                    }
                });
            }
        }
    }
    drawn
}

/// A day's place in a grid.
struct DayCell<'a> {
    day: &'a DayVm,
    width: usize,
    height: usize,
    fit: Fit,
    /// Rows keep their lines when they don't all fit.
    scrolls: bool,
    /// Blank lines between the blocks.
    airy: bool,
    hidden: Hidden,
}

/// One day in exactly its cell's height: its header, then as many rows as
/// fit (on one line each when they don't all fit whole), scrolled to the
/// focus.
fn day_cell(app: &App, p: &Palette, edit: Option<&EditSpot>, cell: &DayCell) -> Vec<Line<'static>> {
    let DayCell { day, width, .. } = *cell;
    let mut lines = vec![day_header(p, day, width, cell.hidden)];
    let room = cell.height.saturating_sub(1);
    let mut rows = day_rows(p, day, width, cell.fit, edit);
    if rows.lines.len() > room && !cell.scrolls {
        rows = day_rows(p, day, width, cell.fit.one_line(), edit);
    }
    if cell.airy {
        rows = rows.airy(room);
    }
    let slot = Slot::List(day.list.list.clone());
    lines.extend(clip_slot(app, slot, rows, room, p));
    lines.resize(cell.height, Line::from(""));
    lines
}

fn draw_detail(frame: &mut Frame, app: &App, p: &Palette, d: &DetailVm, area: Rect) {
    let title = match d.kind {
        RowKind::Template => "Template",
        RowKind::Upcoming => "Upcoming",
        _ => "Details",
    };
    let focused = focused_pane(app) == Pane::Detail;
    let header = Line::styled(format!(" {title}"), title_style(p, focused));
    let inner = draw_header(frame, header, area);
    let width = inner.width as usize;
    // The text stands in line with the checklist's rows, past their marker.
    let text_w = width.saturating_sub(1);
    let inset = |mut line: Line<'static>| {
        line.spans.insert(0, Span::raw(" "));
        line
    };
    let mut drawn = Drawn::new();

    // The title with its done mark and nature marker.
    let marker = match p.nature(d.nature) {
        Some(c) => Span::styled("▍", Style::new().fg(c)),
        None => Span::raw(" "),
    };
    let mut head = Vec::new();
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
    for (i, mut line) in text::wrap(head, text_w, "  ").into_iter().enumerate() {
        let first = if i == 0 {
            marker.clone()
        } else {
            Span::raw(" ")
        };
        line.spans.insert(0, first);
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
    for line in text::wrap(facts, text_w, "") {
        drawn.push(inset(line), false);
    }
    drawn.push(Line::from(""), false);

    // The description.
    let editing_description = matches!(
        &app.vm.editing,
        Some(e) if e.kind == iwilldo_core::view_model::EditKind::Description
    );
    if editing_description {
        let hint = Line::from(Span::styled("Editing the description…", p.muted()));
        drawn.push(inset(hint), false);
    } else if d.kind == RowKind::Upcoming {
        // Nothing here can be edited: the template is what makes it.
        let hint = if d.home.is_empty() {
            "Edit its template".to_owned()
        } else {
            format!("Edit its template in {}", d.home)
        };
        for line in text::wrap(vec![Span::styled(hint, p.muted())], text_w, "") {
            drawn.push(inset(line), false);
        }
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
        drawn.push(inset(Line::from(Span::styled(hint, p.muted()))), false);
    } else {
        for line in text::markdown(&d.description, text_w, p.muted(), p.accent()) {
            drawn.push(inset(line), false);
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
        || list_focused(&d.checklist)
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
            Fit::Column,
            edit.as_ref(),
        ));
    }

    // Who made it, and what the keys do here.
    drawn.push(Line::from(""), false);
    if !d.created.is_empty() {
        let created = Line::from(Span::styled(d.created.clone(), p.muted()));
        drawn.push(inset(created), false);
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
        if used > 0 && used + 2 + w > text_w {
            lines.push(Line::from(std::mem::take(&mut line)));
        }
        if !line.is_empty() {
            line.push(Span::raw("  "));
        }
        line.extend(text::fit(entry.to_vec(), text_w));
    }
    if !line.is_empty() {
        lines.push(Line::from(line));
    }
    if !lines.is_empty() {
        drawn.push(Line::from(""), false);
        for l in lines {
            drawn.push(inset(l), false);
        }
    }
    let slot = Slot::Detail(d.row.clone());
    let drawn = drawn.airy(inner.height.into());
    draw_body(frame, app, p, slot, drawn, inner);
}

/// Rows of a list as they'd be drawn wide (search results).
pub fn result_lines(p: &Palette, rows_: &[iwilldo_core::view_model::RowVm], width: usize) -> Drawn {
    let mut drawn = Drawn::new();
    for row in rows_ {
        let line = row_line(p, row, width, Fit::Wide, false);
        drawn.push_row(p, row, vec![line]);
    }
    drawn
}
