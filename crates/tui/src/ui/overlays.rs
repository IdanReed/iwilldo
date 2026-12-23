//! Views over the panes: search (`/`), the trash (`g t`), the keys (`?`),
//! settings (`g s`), and the welcome screen.

use iwilldo_core::{
    CommandId,
    view_model::{OverlayVm, TrashRowVm},
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use super::{
    panes::{clip, result_lines, scrolled},
    rows::{Drawn, Marked, home_text, menu_line},
    text,
    theme::{self, Palette, Surface},
};
use crate::{
    app::{App, Pressed, Slot, Target},
    settings::{self, Item, Tone},
};

pub fn draw(frame: &mut Frame, app: &App, p: &Palette, overlay: &OverlayVm, area: Rect) {
    frame.render_widget(Clear, area);
    p.fill(frame.buffer_mut(), area, Surface::Lists);
    match overlay {
        OverlayVm::Search {
            query,
            results,
            note,
        } => search(frame, app, p, query, results, note, area),
        OverlayVm::Trash { rows, note } => trash(frame, app, p, rows, note, area),
        OverlayVm::Help { groups } => help(frame, app, p, groups, area),
        OverlayVm::Settings(s) => {
            let items = settings::items(&app.vm, s);
            items_screen(frame, app, p, " Settings ", &items, area, false);
        }
    }
}

/// Key hints for a footer: "U restore · d delete forever".
fn hints(app: &App, p: &Palette, pairs: &[(CommandId, &str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (command, label) in pairs {
        let keys = app.config.keymap.hint(*command);
        if keys.is_empty() {
            continue;
        }
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", p.muted()));
        }
        spans.push(Span::styled(keys, p.bold()));
        spans.push(Span::styled(format!(" {label}"), p.muted()));
    }
    Line::from(spans)
}

fn with_footer(area: Rect) -> (Rect, Rect) {
    let [body, footer] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
    (body, footer)
}

/// The search box's widest.
const SEARCH_WIDTH: u16 = 104;

fn search(
    frame: &mut Frame,
    app: &App,
    p: &Palette,
    query: &str,
    results: &[iwilldo_core::view_model::RowVm],
    note: &str,
    area: Rect,
) {
    // No wider than keeps a result's chips in sight of its title.
    let width = area.width.min(SEARCH_WIDTH);
    let area = Rect {
        x: area.x + (area.width - width) / 2,
        width,
        ..area
    };
    let block = Block::bordered()
        .border_style(p.border())
        .title(Line::styled(" Search ", p.accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let (body, footer) = with_footer(inner);
    let width = body.width as usize;
    let typing = app.input.as_ref().filter(|i| i.target == Target::Search);
    let shown = typing.map_or(query, |i| i.text());
    let mut drawn = Drawn::new();
    drawn.push(
        Line::from(vec![
            Span::styled("/ ", p.bold()),
            Span::raw(shown.to_owned()),
        ]),
        false,
    );
    drawn.push(Line::from(""), false);
    drawn.extend(result_lines(p, results, width));
    if !note.is_empty() {
        drawn.push(Line::styled(note.to_owned(), p.muted()), false);
    }
    let drawn = drawn.airy(body.height.into());
    frame.render_widget(
        Paragraph::new(scrolled(drawn, body.height as usize, p.muted())),
        body,
    );
    if let Some(input) = typing {
        let x = 2 + text::width(input.editor.before_cursor());
        frame.set_cursor_position((
            body.x + (x as u16).min(body.width.saturating_sub(1)),
            body.y,
        ));
    }
    let footer_line = if typing.is_some() {
        Line::styled("Enter: to the results · Esc: close", p.muted())
    } else {
        hints(
            app,
            p,
            &[
                (CommandId::Open, "go to"),
                (CommandId::Search, "edit the query"),
                (CommandId::Escape, "close"),
            ],
        )
    };
    frame.render_widget(Paragraph::new(footer_line), footer);
}

fn trash_line(p: &Palette, row: &TrashRowVm, width: usize) -> Line<'static> {
    let mark = if row.done { "✓ " } else { "○ " };
    let mut title_style = Style::new();
    if row.done {
        title_style = p.muted();
    }
    let marked = Marked {
        focused: row.focused,
        selected: row.selected,
    };
    let mut left = vec![Span::styled(format!(" {mark}"), p.muted())];
    left.extend(text::inline(&row.title, title_style));
    // Where it goes back to; only the icon where the title needs the room.
    let mut right = vec![Span::styled(row.subtitle.clone(), p.muted())];
    if let Some(home) = &row.home {
        let used = text::spans_width(&left) + text::spans_width(&right) + 6;
        let whole = home_text(home);
        let shown = if used + text::width(&whole) <= width {
            whole
        } else {
            home.short.clone()
        };
        right.insert(0, Span::styled("  ", p.muted()));
        right.insert(0, Span::styled(shown, p.chip(home)));
    }
    menu_line(p, left, right, width, marked)
}

fn trash(frame: &mut Frame, app: &App, p: &Palette, rows: &[TrashRowVm], note: &str, area: Rect) {
    let block = Block::bordered()
        .border_style(p.border())
        .title(Line::styled(" Trash ", p.accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let (body, footer) = with_footer(inner);
    let width = body.width as usize;
    let mut drawn = Drawn::new();
    for row in rows {
        drawn.push(trash_line(p, row, width), row.focused);
    }
    if !note.is_empty() {
        if !rows.is_empty() {
            drawn.push(Line::from(""), false);
        }
        drawn.push(Line::styled(note.to_owned(), p.muted()), false);
    }
    frame.render_widget(
        Paragraph::new(scrolled(drawn, body.height as usize, p.muted())),
        body,
    );
    frame.render_widget(
        Paragraph::new(hints(
            app,
            p,
            &[
                (CommandId::RestoreFromTrash, "restore"),
                (CommandId::RemoveFromList, "delete forever"),
                (CommandId::ToggleSelect, "select"),
                (CommandId::Escape, "close"),
            ],
        )),
        footer,
    );
}

/// The commands in their groups, each with its keys in this keymap and what
/// it does; in as many columns as fit, scrolled with j/k.
fn help(
    frame: &mut Frame,
    app: &App,
    p: &Palette,
    groups: &[iwilldo_core::view_model::HelpGroupVm],
    area: Rect,
) {
    let block = Block::bordered()
        .border_style(p.border())
        .title(Line::styled(" Keys ", p.accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let (body, footer) = with_footer(inner);
    // As many columns as are at least 60 wide.
    let columns = ((body.width / 60).max(1) as usize).min(3);
    let width = (usize::from(body.width) / columns).saturating_sub(1);
    let mut lines: Vec<Vec<Line<'static>>> = Vec::new();
    let key_w = groups
        .iter()
        .flat_map(|g| &g.commands)
        .map(|a| text::width(&app.config.keymap.hint(a.command)))
        .max()
        .unwrap_or(0)
        .min(20);
    for group in groups {
        let mut block = vec![Line::from(Span::styled(group.title.clone(), p.accent()))];
        for action in &group.commands {
            let keys = app.config.keymap.hint(action.command);
            let keys = if keys.is_empty() {
                "—".to_owned()
            } else {
                keys
            };
            let pad = key_w.saturating_sub(text::width(&keys));
            let keys = Span::styled(format!("  {keys}{} ", " ".repeat(pad)), p.bold());
            // What it does runs on under itself, whole.
            let what = vec![
                Span::raw(action.label.clone()),
                Span::raw("  "),
                Span::styled(iwilldo_config::doc(action.command), p.muted()),
            ];
            let hang = text::width(&keys.content);
            let what = text::wrap(what, width.saturating_sub(hang).max(20), "");
            for (i, mut line) in what.into_iter().enumerate() {
                text::trim_end(&mut line.spans);
                line.spans.insert(
                    0,
                    if i == 0 {
                        keys.clone()
                    } else {
                        Span::raw(" ".repeat(hang))
                    },
                );
                block.push(line);
            }
        }
        block.push(Line::from(""));
        lines.push(block);
    }
    let total: usize = lines.iter().map(Vec::len).sum();
    let per_column = total.div_ceil(columns);
    let mut cols: Vec<Vec<Line<'static>>> = vec![Vec::new()];
    for block in lines {
        if cols
            .last()
            .is_some_and(|c| !c.is_empty() && c.len() + block.len() > per_column)
            && cols.len() < columns
        {
            cols.push(Vec::new());
        }
        if let Some(last) = cols.last_mut() {
            last.extend(block);
        }
    }
    let areas =
        Layout::horizontal(vec![Constraint::Ratio(1, cols.len() as u32); cols.len()]).split(body);
    let longest = cols.iter().map(Vec::len).max().unwrap_or(0);
    // `help_scroll` stops at the end too, or the way back would lag.
    let most = longest.saturating_sub(body.height as usize);
    app.help_scroll.set(app.help_scroll.get().min(most));
    let scroll = app.help_scroll.get();
    for (col, area) in cols.into_iter().zip(areas.iter()) {
        let width = area.width.saturating_sub(1) as usize;
        let shown: Vec<Line> = col
            .into_iter()
            .skip(scroll)
            .map(|l| Line::from(text::fit(l.spans, width)))
            .collect();
        frame.render_widget(Paragraph::new(shown), *area);
    }
    let more = if longest > body.height as usize {
        "j/k: scroll · "
    } else {
        ""
    };
    frame.render_widget(
        Paragraph::new(Line::styled(
            format!("{more}Esc: close · keys from your config.toml (iwilldo keys lists them)"),
            p.muted(),
        )),
        footer,
    );
}

fn tone(p: &Palette, tone: Tone, color: Option<&str>) -> Style {
    let style = match tone {
        Tone::Plain => Style::new(),
        Tone::Muted => p.muted(),
        Tone::Bold => p.bold(),
        Tone::Danger => p.danger(),
        Tone::Heading | Tone::Chosen => p.accent(),
        Tone::Sync(state) => p.sync(state),
    };
    match p.preset(color) {
        Some(c) => style.fg(c),
        None => style,
    }
}

/// Settings or welcome lines, with the highlighted one marked and in view;
/// remembers where they are for the mouse.
fn items_screen(
    frame: &mut Frame,
    app: &App,
    p: &Palette,
    title: &str,
    items: &[Item],
    area: Rect,
    centered: bool,
) {
    let block = Block::bordered()
        .border_style(p.border())
        .title(Line::styled(title.to_owned(), p.accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = inner.width as usize;
    let acts = settings::actionable(items);
    let current = acts
        .get(app.cursor.min(acts.len().saturating_sub(1)))
        .copied();
    let prompt = app.input.as_ref().and_then(|i| match &i.target {
        Target::Prompt(pr) => Some((pr.label(), i)),
        _ => None,
    });
    let mut drawn = Drawn::new();
    // What the mouse can press: the line, its columns, and what is there.
    let mut parts: Vec<(usize, std::ops::Range<usize>, Pressed)> = Vec::new();
    // The theme leaves a column for the highlight's edge.
    let edge = usize::from(p.themed_look() && width >= 4);
    for (i, item) in items.iter().enumerate() {
        let here = Some(i) == current;
        let nth = acts.binary_search(&i).ok();
        if let Some(line) = nth {
            parts.push((i, 0..width, Pressed { line, cell: None }));
        }
        let mut spans = vec![Span::raw(if item.indent { "  " } else { "" })];
        if item.act.is_some() {
            spans.push(Span::styled(if here { "› " } else { "  " }, p.accent()));
        }
        let cell = settings::cell(item, app.cell).filter(|_| here && prompt.is_none());
        for (n, seg) in item.segs.iter().enumerate() {
            let mut style = tone(p, seg.tone, seg.color.as_deref());
            if let Some((fg, bg)) = &seg.paint {
                if !p.themed_look() {
                    continue;
                }
                style = style.fg(theme::hex(fg)).bg(theme::hex(bg));
            }
            if cell.is_some_and(|c| c.segs.contains(&n)) {
                style = p.target(style);
            }
            let own = item.cells.iter().position(|c| c.segs.contains(&n));
            if let (Some(line), Some(at)) = (nth, own) {
                let x = edge + text::spans_width(&spans);
                let part = n - item.cells[at].segs.start;
                let cell = Some((at, part));
                parts.push((i, x..x + text::width(&seg.text), Pressed { line, cell }));
            }
            spans.push(Span::styled(seg.text.clone(), style));
        }
        // In the terminal's own colours a cell shows as the line's reverse,
        // so only the cell has it.
        let marked = Marked {
            focused: here && prompt.is_none() && (cell.is_none() || p.themed_look()),
            selected: false,
        };
        let line = menu_line(p, spans.clone(), Vec::new(), width, marked);
        let line = if marked.focused && p.themed_look() {
            // A swatch and a cell keep their own colours on the focused line.
            let plain = menu_line(p, spans, Vec::new(), width, Marked::default());
            let spans = line.spans.into_iter().zip(plain.spans);
            Line::from_iter(spans.map(
                |(marked, own)| {
                    if own.style.bg.is_some() { own } else { marked }
                },
            ))
        } else {
            line
        };
        if nth.is_some() {
            drawn.push_lines(vec![line], here);
        } else {
            drawn.push(line, false);
        }
    }
    let area = if centered {
        let height = (items.len() as u16).min(inner.height);
        let [_, middle, _] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(height),
            Constraint::Fill(2),
        ])
        .areas(inner);
        middle
    } else {
        inner
    };
    // The screen stays where it is under the mouse: it scrolls only as far
    // as shows the highlight.
    let height = usize::from(area.height);
    let cut = drawn.lines.len() > height;
    let (lines, offset) = {
        let mut scroll = app.scroll.borrow_mut();
        let offset = scroll.entry(Slot::Items).or_default();
        let lines = clip(drawn, height, offset, "more", p.muted());
        (lines, *offset)
    };
    frame.render_widget(Paragraph::new(lines), area);
    // The last line counts the rest where some is cut.
    let shown = offset..offset + height.saturating_sub(usize::from(cut));
    let parts = parts.into_iter().filter(|(line, ..)| shown.contains(line));
    app.lines
        .borrow_mut()
        .extend(parts.map(|(line, columns, pressed)| {
            let start = columns.start.min(width);
            let part = Rect {
                x: area.x + start as u16,
                y: area.y + (line - offset) as u16,
                width: (columns.end.min(width) - start) as u16,
                height: 1,
            };
            (part, pressed)
        }));
}

pub fn welcome(frame: &mut Frame, app: &App, p: &Palette, area: Rect) {
    let items = app.items().unwrap_or_default();
    let width = area.width.min(72);
    let height = area.height.min(items.len() as u16 + 4);
    let [_, column, _] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .areas(area);
    let [_, middle, _] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(2),
    ])
    .areas(column);
    items_screen(frame, app, p, " IWillDo ", &items, middle, true);
}
