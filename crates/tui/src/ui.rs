//! Drawing the core's view model (PLAN §5 Layout), minimally: the sources
//! pane (entries, then the selected source's lists), the plan (two weeks as
//! two rows of seven days, or today), the detail pane, overlays and dialogs,
//! then the notice lines and the input/status line. Follows the terminal
//! palette unless `[theme]` says otherwise. M3 (C1) builds the full TUI on
//! this.

use iwilldo_config::{Color as ConfigColor, Config, NamedColor};
use iwilldo_core::{
    event::PlanMode,
    view_model::{
        DayVm, DetailVm, DialogVm, ListVm, NatureVm, OverlayVm, Phase, RowKind, RowVm,
        SourceEntryVm,
    },
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Wrap},
};

use crate::app::{App, QUIT_KEY, Target};

/// The colours `[theme]` picks (each `None` = the terminal's own).
struct Palette {
    accent: Option<Color>,
    muted: Option<Color>,
    danger: Color,
    must: Color,
    nice: Color,
}

fn color(c: ConfigColor) -> Option<Color> {
    match c {
        ConfigColor::Default => None,
        ConfigColor::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
        ConfigColor::Named(n) => Some(match n {
            NamedColor::Black => Color::Black,
            NamedColor::Red => Color::Red,
            NamedColor::Green => Color::Green,
            NamedColor::Yellow => Color::Yellow,
            NamedColor::Blue => Color::Blue,
            NamedColor::Magenta => Color::Magenta,
            NamedColor::Cyan => Color::Cyan,
            NamedColor::White => Color::Gray,
            NamedColor::BrightBlack => Color::DarkGray,
            NamedColor::BrightRed => Color::LightRed,
            NamedColor::BrightGreen => Color::LightGreen,
            NamedColor::BrightYellow => Color::LightYellow,
            NamedColor::BrightBlue => Color::LightBlue,
            NamedColor::BrightMagenta => Color::LightMagenta,
            NamedColor::BrightCyan => Color::LightCyan,
            NamedColor::BrightWhite => Color::White,
        }),
    }
}

impl Palette {
    fn of(config: &Config) -> Palette {
        let theme = &config.theme;
        Palette {
            accent: color(theme.accent),
            muted: color(theme.muted),
            danger: color(theme.danger).unwrap_or(Color::Red),
            must: color(theme.must).unwrap_or(Color::Red),
            nice: color(theme.nice).unwrap_or(Color::Green),
        }
    }

    fn muted(&self) -> Style {
        match self.muted {
            Some(c) => Style::new().fg(c),
            None => Style::new().add_modifier(Modifier::DIM),
        }
    }

    fn accent(&self) -> Style {
        match self.accent {
            Some(c) => Style::new().fg(c).add_modifier(Modifier::BOLD),
            None => Style::new().add_modifier(Modifier::BOLD),
        }
    }
}

pub fn draw(frame: &mut Frame, app: &App) {
    let palette = Palette::of(&app.config);
    let mut notices: Vec<Line> = app
        .notices
        .iter()
        .map(|n| Line::styled(n.as_str(), Style::new().fg(palette.danger)))
        .collect();
    if let Some(toast) = &app.vm.toast {
        let undo = if toast.undo {
            let keys = app.config.keymap.hint(iwilldo_core::CommandId::Undo);
            format!("  ({keys}: undo)")
        } else {
            String::new()
        };
        notices.push(Line::from(format!("{}{undo}", toast.message)));
    }
    let [body, notice_area, bottom] = Layout::vertical([
        Constraint::Min(3),
        Constraint::Length(u16::try_from(notices.len()).unwrap_or(u16::MAX)),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    match app.vm.phase {
        Phase::Loading => {
            frame.render_widget(Paragraph::new("Loading…").block(Block::bordered()), body);
        }
        Phase::Welcome => draw_welcome(frame, app, body),
        Phase::Ready => match &app.vm.overlay {
            Some(overlay) => draw_overlay(frame, app, &palette, overlay, body),
            None => draw_panes(frame, app, &palette, body),
        },
    }
    if let Some(dialog) = &app.vm.dialog {
        draw_dialog(frame, app, &palette, dialog, body);
    }
    frame.render_widget(Paragraph::new(notices), notice_area);
    draw_bottom(frame, app, &palette, bottom);
}

fn draw_welcome(frame: &mut Frame, app: &App, area: Rect) {
    let settings = app
        .config
        .keymap
        .hint(iwilldo_core::CommandId::OpenSettings);
    let text = vec![
        Line::styled(
            "Welcome to IWillDo",
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Line::from(""),
        Line::from(format!(
            "Sign in from Settings ({settings}) to sync your tasks."
        )),
        Line::from(format!("{QUIT_KEY} quits.")),
    ];
    frame.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" IWillDo ")),
        area,
    );
}

fn draw_panes(frame: &mut Frame, app: &App, palette: &Palette, area: Rect) {
    let layout = &app.vm.layout;
    let detail = app
        .vm
        .detail
        .as_ref()
        .filter(|_| layout.detail_visible && !layout.zen);
    let sources = layout.sources_visible && !layout.zen;
    let mut constraints = Vec::new();
    if sources {
        constraints.push(Constraint::Percentage(app.config.layout.sources_width));
    }
    constraints.push(Constraint::Min(20));
    if detail.is_some() {
        constraints.push(Constraint::Percentage(app.config.layout.detail_width));
    }
    let areas = Layout::horizontal(constraints).split(area);
    let mut next = areas.iter().copied();
    if sources {
        draw_sources(frame, palette, app, next.next().unwrap_or_default());
    }
    draw_plan(frame, palette, app, next.next().unwrap_or_default());
    if let Some(detail) = detail {
        draw_detail(frame, palette, detail, next.next().unwrap_or_default());
    }
}

fn draw_sources(frame: &mut Frame, palette: &Palette, app: &App, area: Rect) {
    let sources = &app.vm.sources;
    let mut lines: Vec<Line> = sources
        .entries
        .iter()
        .map(|e| entry_line(palette, e, area.width.saturating_sub(2)))
        .collect();
    for list in &sources.lists {
        lines.push(Line::from(""));
        lines.extend(list_lines(palette, list, true));
    }
    let title = app
        .vm
        .space
        .as_ref()
        .map_or_else(|| " Sources ".to_owned(), |s| format!(" {} ", s.name));
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(title)),
        area,
    );
}

fn entry_line(palette: &Palette, e: &SourceEntryVm, width: u16) -> Line<'static> {
    let indent = "  ".repeat(e.depth as usize);
    let fold = match (e.is_folder || e.has_children, e.expanded) {
        (true, true) => "▾ ",
        (true, false) => "▸ ",
        (false, _) => "",
    };
    let icon = if e.icon.is_empty() {
        String::new()
    } else {
        format!("{} ", e.icon)
    };
    let left = format!("{indent}{fold}{icon}{}", e.title);
    let right = match (e.count.as_str(), e.overdue.as_str()) {
        ("", "") => String::new(),
        (count, "") => count.to_owned(),
        (count, overdue) => format!("{count} !{overdue}"),
    };
    let pad = usize::from(width)
        .saturating_sub(left.chars().count() + right.chars().count())
        .max(1);
    let mut style = Style::new();
    if e.selected {
        style = style.patch(palette.accent());
    }
    if e.focused {
        style = style.add_modifier(Modifier::REVERSED);
    }
    Line::from(vec![
        Span::styled(left, style),
        Span::raw(" ".repeat(pad)),
        Span::styled(right, palette.muted()),
    ])
}

/// A list: its header, todo rows (or placeholder), then done rows.
fn list_lines(palette: &Palette, list: &ListVm, header: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if header {
        lines.push(Line::from(vec![
            Span::styled(
                list.title.clone(),
                Style::new().add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  {}", list.subtitle), palette.muted()),
        ]));
    }
    lines.extend(list.rows.iter().map(|r| row_line(palette, r)));
    if !list.done_folded {
        lines.extend(list.done.iter().map(|r| row_line(palette, r)));
    } else if !list.done.is_empty() {
        lines.push(Line::styled(
            format!("  ({} done)", list.done.len()),
            palette.muted(),
        ));
    }
    lines
}

fn row_line(palette: &Palette, row: &RowVm) -> Line<'static> {
    let mut spans = Vec::new();
    let mut style = Style::new();
    match row.kind {
        RowKind::Placeholder => {
            style = palette.muted();
            spans.push(Span::raw("    "));
        }
        RowKind::Upcoming => {
            style = palette.muted().add_modifier(Modifier::ITALIC);
            spans.push(Span::styled("  ↻ ", style));
        }
        _ => {
            let check = if row.done { "[x] " } else { "[ ] " };
            spans.push(Span::raw(check));
        }
    }
    let marker = match row.nature {
        NatureVm::Red => Span::styled("● ", Style::new().fg(palette.must)),
        NatureVm::Green => Span::styled("● ", Style::new().fg(palette.nice)),
        NatureVm::Unknown => Span::raw(""),
    };
    spans.push(marker);
    if row.done {
        style = style
            .patch(palette.muted())
            .add_modifier(Modifier::CROSSED_OUT);
    }
    if row.cut {
        style = style.add_modifier(Modifier::DIM);
    }
    if row.selected {
        style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    }
    if row.focused {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let title = if row.kind == RowKind::Placeholder && row.title.is_empty() {
        "…".to_owned()
    } else {
        row.title.clone()
    };
    spans.push(Span::styled(title, style));
    let mut extras = Vec::new();
    if let Some(day) = &row.day {
        extras.push(day.clone());
    }
    if row.stashed {
        extras.push("stash".into());
    }
    if let Some(checklist) = &row.checklist {
        extras.push(checklist.clone());
    }
    if let Some(assignee) = &row.assignee {
        extras.push(assignee.short.clone());
    }
    if row.recurring && row.kind != RowKind::Upcoming {
        extras.push("↻".into());
    }
    if !extras.is_empty() {
        spans.push(Span::styled(
            format!("  {}", extras.join(" · ")),
            palette.muted(),
        ));
    }
    Line::from(spans)
}

fn draw_plan(frame: &mut Frame, palette: &Palette, app: &App, area: Rect) {
    let plan = &app.vm.plan;
    let block = Block::bordered().title(format!(" {} ", plan.title));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let weeks: Vec<&[DayVm]> = match plan.mode {
        PlanMode::Today => vec![&plan.days[..plan.days.len().min(1)]],
        PlanMode::TwoWeeks => plan.days.chunks(7).collect(),
    };
    let rows = Layout::vertical(vec![
        Constraint::Ratio(1, weeks.len().max(1) as u32);
        weeks.len()
    ])
    .split(inner);
    for (week, row_area) in weeks.iter().zip(rows.iter()) {
        let columns = Layout::horizontal(vec![
            Constraint::Ratio(1, week.len().max(1) as u32);
            week.len()
        ])
        .split(*row_area);
        for (i, (day, column)) in week.iter().zip(columns.iter()).enumerate() {
            draw_day(frame, palette, day, *column, i + 1 < week.len());
        }
    }
}

fn draw_day(frame: &mut Frame, palette: &Palette, day: &DayVm, area: Rect, divider: bool) {
    let mut header = Style::new();
    if day.is_today {
        header = palette.accent();
    } else if day.is_past {
        header = palette.muted();
    }
    let mut lines = vec![Line::from(vec![
        Span::styled(day.label.clone(), header),
        Span::styled(format!(" {}", day.list.subtitle), palette.muted()),
    ])];
    lines.extend(day.list.rows.iter().map(|r| row_line(palette, r)));
    lines.extend(day.upcoming.iter().map(|r| row_line(palette, r)));
    if !day.list.done_folded {
        lines.extend(day.list.done.iter().map(|r| row_line(palette, r)));
    }
    let borders = if divider {
        ratatui::widgets::Borders::RIGHT
    } else {
        ratatui::widgets::Borders::NONE
    };
    frame.render_widget(
        Paragraph::new(lines).block(Block::new().borders(borders)),
        area,
    );
}

fn draw_detail(frame: &mut Frame, palette: &Palette, detail: &DetailVm, area: Rect) {
    let mut lines = vec![Line::styled(
        detail.title.clone(),
        Style::new().add_modifier(Modifier::BOLD),
    )];
    let mut facts = vec![detail.home.clone()];
    if let Some(day) = &detail.day {
        facts.push(day.clone());
    }
    if detail.stashed {
        facts.push("stashed".into());
    }
    if let Some(rule) = &detail.recurrence {
        facts.push(rule.clone());
    }
    lines.push(Line::styled(facts.join(" · "), palette.muted()));
    lines.push(Line::from(""));
    lines.extend(detail.description.lines().map(|l| Line::from(l.to_owned())));
    if !detail.checklist.rows.is_empty() {
        lines.push(Line::from(""));
        lines.extend(list_lines(palette, &detail.checklist, false));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(detail.created.clone(), palette.muted()));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(" Details ")),
        area,
    );
}

fn draw_overlay(frame: &mut Frame, app: &App, palette: &Palette, overlay: &OverlayVm, area: Rect) {
    let (title, lines): (&str, Vec<Line>) = match overlay {
        OverlayVm::Search {
            query,
            results,
            note,
        } => {
            let mut lines = vec![Line::from(format!("/ {query}")), Line::from("")];
            lines.extend(results.iter().map(|r| row_line(palette, r)));
            if !note.is_empty() {
                lines.push(Line::styled(note.clone(), palette.muted()));
            }
            (" Search ", lines)
        }
        OverlayVm::Trash { rows, note } => {
            let mut lines: Vec<Line> = rows
                .iter()
                .map(|r| {
                    let mut style = Style::new();
                    if r.selected {
                        style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
                    }
                    if r.focused {
                        style = style.add_modifier(Modifier::REVERSED);
                    }
                    Line::from(vec![
                        Span::styled(r.title.clone(), style),
                        Span::styled(format!("  {}", r.subtitle), palette.muted()),
                    ])
                })
                .collect();
            if !note.is_empty() {
                lines.push(Line::styled(note.clone(), palette.muted()));
            }
            (" Trash ", lines)
        }
        OverlayVm::Settings(settings) => {
            let account = match &settings.account {
                iwilldo_core::view_model::AccountVm::SignedOut => "Signed out".to_owned(),
                iwilldo_core::view_model::AccountVm::SigningIn => "Signing in…".to_owned(),
                iwilldo_core::view_model::AccountVm::SignedIn { name, email, .. } => {
                    format!("{name} <{email}>")
                }
            };
            let mut lines = vec![
                Line::from(format!("Account: {account}")),
                Line::from(format!("Server: {}", settings.server_url)),
            ];
            if let Some(space) = &settings.space {
                lines.push(Line::from(format!(
                    "Space: {} ({} members)",
                    space.name,
                    space.members.len()
                )));
            }
            if let Some(error) = &settings.error {
                lines.push(Line::styled(error.clone(), Style::new().fg(palette.danger)));
            }
            lines.push(Line::styled(settings.about.clone(), palette.muted()));
            (" Settings ", lines)
        }
        OverlayVm::Help { groups } => {
            let mut lines = Vec::new();
            for group in groups {
                lines.push(Line::styled(
                    group.title.clone(),
                    Style::new().add_modifier(Modifier::BOLD),
                ));
                for action in &group.commands {
                    let keys = app.config.keymap.hint(action.command);
                    lines.push(Line::from(vec![
                        Span::raw(format!("  {keys:<18} ")),
                        Span::raw(action.label.clone()),
                        Span::styled(
                            format!("  {}", iwilldo_config::doc(action.command)),
                            palette.muted(),
                        ),
                    ]));
                }
            }
            (" Keys ", lines)
        }
    };
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(title)),
        area,
    );
}

fn draw_dialog(frame: &mut Frame, app: &App, palette: &Palette, dialog: &DialogVm, area: Rect) {
    let (title, lines): (String, Vec<Line>) = match dialog {
        DialogVm::Choose {
            title,
            filter,
            choices,
            highlighted,
        } => {
            let mut lines = Vec::new();
            if filter.is_some() {
                let text = match &app.input {
                    Some(input) if input.target == Target::Filter => input.text.clone(),
                    _ => filter.clone().unwrap_or_default(),
                };
                lines.push(Line::from(format!("› {text}")));
            }
            for (i, choice) in choices.iter().enumerate() {
                let mut style = if choice.enabled {
                    Style::new()
                } else {
                    palette.muted()
                };
                if i as u32 == *highlighted {
                    style = style.add_modifier(Modifier::REVERSED);
                }
                let check = if choice.checked { "✓ " } else { "  " };
                lines.push(Line::from(vec![
                    Span::styled(format!("{check}{}", choice.label), style),
                    Span::styled(format!("  {}", choice.detail), palette.muted()),
                ]));
            }
            (title.clone(), lines)
        }
        DialogVm::Confirm {
            title,
            message,
            confirm,
            destructive,
        } => {
            let style = if *destructive {
                Style::new().fg(palette.danger)
            } else {
                Style::new()
            };
            (
                title.clone(),
                vec![
                    Line::from(message.clone()),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled(format!("Enter: {confirm}"), style),
                        Span::raw("  ·  Esc: cancel"),
                    ]),
                ],
            )
        }
        DialogVm::Date {
            title,
            selected,
            quick,
            ..
        } => {
            let mut lines: Vec<Line> = quick
                .iter()
                .enumerate()
                .map(|(i, q)| Line::from(format!("{}  {}  {}", i + 1, q.label, q.date)))
                .collect();
            if let Some(selected) = selected {
                lines.push(Line::styled(format!("now: {selected}"), palette.muted()));
            }
            lines.push(Line::styled("x clears · Esc cancels", palette.muted()));
            (title.clone(), lines)
        }
        DialogVm::Rule { title, text, .. } => (
            title.clone(),
            vec![
                Line::from(text.clone()),
                Line::styled("Esc cancels", palette.muted()),
            ],
        ),
        DialogVm::Project { form, .. } => (
            "Project".to_owned(),
            vec![
                Line::from(form.title.clone()),
                Line::styled("Esc cancels", palette.muted()),
            ],
        ),
        DialogVm::Capture { preview } => (
            "Quick add".to_owned(),
            preview.iter().map(|p| Line::from(p.clone())).collect(),
        ),
    };
    let height = (lines.len() as u16 + 2).min(area.height);
    let width = (area.width * 2 / 3).max(30).min(area.width);
    let popup = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 3,
        width,
        height,
    };
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(format!(" {title} "))),
        popup,
    );
}

fn draw_bottom(frame: &mut Frame, app: &App, palette: &Palette, area: Rect) {
    if let Some(input) = app.input.as_ref().filter(|i| i.target != Target::Filter) {
        let prompt = match (&input.target, &app.vm.editing) {
            (Target::Search, _) => "/ ".to_owned(),
            (_, Some(editing)) if !editing.placeholder.is_empty() => {
                format!("{}: ", editing.placeholder.trim_end_matches('…'))
            }
            _ => "> ".to_owned(),
        };
        let text = input.text.replace('\n', "⏎");
        let mut spans = vec![
            Span::styled(prompt.clone(), Style::new().add_modifier(Modifier::BOLD)),
            Span::raw(text.clone()),
        ];
        if let Some(error) = app.vm.editing.as_ref().and_then(|e| e.error.clone()) {
            spans.push(Span::styled(
                format!("  {error}"),
                Style::new().fg(palette.danger),
            ));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        let x = area.x + (prompt.chars().count() + text.chars().count()) as u16;
        frame.set_cursor_position((x.min(area.right().saturating_sub(1)), area.y));
        return;
    }
    let mut parts = Vec::new();
    if let Some(pending) = app.keys.pending() {
        parts.push(format!("{pending} …"));
    }
    if !app.vm.selection.label.is_empty() {
        parts.push(app.vm.selection.label.clone());
    }
    if let Some(clipboard) = &app.vm.selection.clipboard {
        parts.push(clipboard.clone());
    }
    if !app.vm.sync.label.is_empty() {
        parts.push(app.vm.sync.label.clone());
    }
    let help = app.config.keymap.hint(iwilldo_core::CommandId::Help);
    if !help.is_empty() {
        parts.push(format!("{help} keys"));
    }
    parts.push(format!("{QUIT_KEY} quit"));
    frame.render_widget(
        Paragraph::new(parts.join(" · ")).style(palette.muted()),
        area,
    );
}

#[cfg(test)]
mod tests;
