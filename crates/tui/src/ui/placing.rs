//! Quick add's second step (`docs/layout.md`, Quick add): the named task
//! stands as a block where it would land, its list in an outline, the rest
//! of the screen dimmed, and the bottom line says where Enter puts it.

use iwilldo_core::{
    CommandId, ViewModel,
    event::{ItemRef, ListRef, RowRef},
    view_model::{ListVm, NatureVm, PlacingVm, RowKind, RowVm},
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
};

use super::{
    rows::{Drawn, restyle},
    text::{self, spans_width},
    theme::Palette,
};
use crate::app::App;

/// Marks the cells [`dim_rest`] leaves alone. Nothing else on the screen
/// blinks, and it is gone before the terminal sees it.
const SPARED: Modifier = Modifier::SLOW_BLINK;

/// A place the mouse can put the task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A list or a day, any part of it.
    List(ListRef),
    /// A tree entry.
    Entry(RowRef),
}

/// Puts the task being placed into the view: a focused row at the end of the
/// target list (where the core adds it), so that everything that keeps the
/// focus in view keeps the target in view. A target in the tree is the
/// focused entry.
pub fn show_target(vm: &mut ViewModel) {
    let Some(placing) = &vm.placing else {
        return;
    };
    for entry in &mut vm.sources.entries {
        entry.focused = entry.target;
    }
    let lists = vm.sources.lists.iter_mut().chain(&mut vm.sources.stash);
    for list in lists {
        for row in list.rows.iter_mut().chain(&mut list.done) {
            row.focused = false;
        }
        if list.target {
            list.rows.retain(|r| r.kind != RowKind::Placeholder);
            list.rows.push(ghost(list, placing));
        }
    }
}

/// The row the task would be. Its id is empty: it isn't one yet.
fn ghost(list: &ListVm, placing: &PlacingVm) -> RowVm {
    RowVm {
        row: RowRef {
            list: list.list.clone(),
            item: ItemRef::Task { id: String::new() },
        },
        title: placing.title.clone(),
        kind: RowKind::Task,
        done: false,
        nature: NatureVm::Unknown,
        assignee: None,
        home: None,
        day: None,
        stashed: false,
        recurring: false,
        has_description: false,
        checklist: None,
        focused: true,
        selected: false,
        cut: false,
        draggable: false,
    }
}

/// Whether the row is the task being placed.
pub fn is_ghost(row: &RowVm) -> bool {
    matches!(&row.row.item, ItemRef::Task { id } if id.is_empty())
}

/// `style` on a line of the target.
pub fn spare(style: Style) -> Style {
    style.add_modifier(SPARED)
}

/// The outline's top, with the list's title and subtitle in it.
pub fn outline_top(
    p: &Palette,
    title: Vec<Span<'static>>,
    subtitle: &str,
    width: usize,
) -> Line<'static> {
    let edge = p.accent();
    let mut spans = vec![Span::styled("┏━ ", edge)];
    spans.extend(text::fit(title, width.saturating_sub(5)));
    spans.push(Span::raw(" "));
    let used = spans_width(&spans);
    let right = if subtitle.is_empty() || used + text::width(subtitle) + 5 > width {
        String::new()
    } else {
        format!(" {subtitle} ")
    };
    let tail = 1 + usize::from(!right.is_empty());
    let rule = width.saturating_sub(used + text::width(&right) + tail);
    spans.push(Span::styled("━".repeat(rule), edge));
    if !right.is_empty() {
        spans.push(Span::styled(right, p.muted()));
        spans.push(Span::styled("━", edge));
    }
    spans.push(Span::styled("┓", edge));
    restyle(Line::from(spans), spare)
}

pub fn outline_bottom(p: &Palette, width: usize) -> Line<'static> {
    let rule = "━".repeat(width.saturating_sub(2));
    Line::styled(format!("┗{rule}┛"), spare(p.accent()))
}

/// `line`, two columns narrower than `width`, between the outline's sides.
pub fn outline_sides(p: &Palette, mut line: Line<'static>, width: usize) -> Line<'static> {
    text::pad(&mut line.spans, width.saturating_sub(2), Style::new());
    let side = || Span::styled("┃", p.accent());
    line.spans.insert(0, side());
    line.spans.push(side());
    restyle(line, spare)
}

/// Dims every cell that isn't the target's.
pub fn dim_rest(p: &Palette, buf: &mut Buffer, area: Rect) {
    for at in area.intersection(buf.area).positions() {
        let cell = &mut buf[at];
        if cell.modifier.contains(SPARED) {
            cell.modifier.remove(SPARED);
        } else {
            p.dim(cell);
        }
    }
}

/// Remembers where the lists (or tree entries) of `drawn` are on the
/// screen, for the mouse: `area` shows it from line `offset` on.
pub fn record(app: &App, area: Rect, offset: usize, spots: &[(usize, Spot)]) {
    if app.vm.placing.is_none() {
        return;
    }
    let mut hits = app.hits.borrow_mut();
    for (i, (start, spot)) in spots.iter().enumerate() {
        let end = spots.get(i + 1).map_or(usize::MAX, |(next, _)| *next);
        let top = start.saturating_sub(offset).min(area.height.into()) as u16;
        let bottom = end.saturating_sub(offset).min(area.height.into()) as u16;
        if top < bottom {
            let rect = Rect::new(area.x, area.y + top, area.width, bottom - top);
            hits.push((rect, spot.clone()));
        }
    }
}

/// What a press at `at` would place the task on.
pub fn spot_at(app: &App, at: Position) -> Option<Spot> {
    let hits = app.hits.borrow();
    let hit = hits.iter().rev().find(|(area, _)| area.contains(at))?;
    Some(hit.1.clone())
}

/// The bottom line: where the task goes, and the keys that place it, from
/// the keymap. The last ones give way on a narrow terminal.
pub fn bottom_line(app: &App, p: &Palette, placing: &PlacingVm, width: usize) -> Line<'static> {
    let keymap = &app.config.keymap;
    let folder = placing.destination.is_empty();
    let place = if folder {
        vec![Span::styled(" Pick a project in this folder", p.accent())]
    } else {
        vec![
            Span::raw(" Add to "),
            Span::styled(placing.destination.clone(), p.accent()),
        ]
    };
    let mut parts: Vec<Vec<Span<'static>>> = Vec::new();
    let mut part = |keys: String, label: &str| {
        if !keys.is_empty() {
            parts.push(vec![
                Span::styled(keys, p.bold()),
                Span::styled(format!(" {label}"), p.muted()),
            ]);
        }
    };
    let open = if folder { "open or close" } else { "add" };
    part(keymap.hint(CommandId::Open), open);
    part(keymap.hint(CommandId::ScheduleToday), "add to today");
    part(moves(app), "move");
    part(keymap.hint(CommandId::Escape), "back to the name");
    let mut line = place;
    let mut used = spans_width(&line);
    for part in parts {
        let w = spans_width(&part) + 3;
        if used + w > width {
            break;
        }
        used += w;
        line.push(Span::styled(" · ", p.muted()));
        line.extend(part);
    }
    Line::from(text::fit(line, width))
}

/// The keys that move the target: the arrows, unless the keymap has others.
fn moves(app: &App) -> String {
    let keymap = &app.config.keymap;
    let arrows = [
        ("left", CommandId::FocusLeft),
        ("down", CommandId::FocusDown),
        ("up", CommandId::FocusUp),
        ("right", CommandId::FocusRight),
    ];
    if arrows
        .iter()
        .all(|(key, command)| keymap.command_for(key) == Some(*command))
    {
        return "←↓↑→".to_owned();
    }
    let keys: Vec<String> = arrows
        .iter()
        .map(|(_, command)| keymap.hint(*command))
        .filter(|keys| !keys.is_empty())
        .collect();
    keys.join(" ")
}

/// The target list in its outline, `width` columns wide, for a column of
/// lists one under the other. `inner` is two columns narrower.
pub fn outlined(
    p: &Palette,
    title: Vec<Span<'static>>,
    subtitle: &str,
    inner: Drawn,
    width: usize,
) -> Drawn {
    let mut out = Drawn::new();
    out.push(outline_top(p, title, subtitle, width), false);
    let start = out.lines.len();
    out.extend(inner);
    out.outline = Some((start, out.lines.len()));
    out.push(outline_bottom(p, width), false);
    out
}
