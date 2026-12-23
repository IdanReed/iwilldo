//! Dialogs over the screen: list choices (the action menu, the project
//! picker with its filter, assignees, "Move to…", the schedule sheet),
//! confirmations, the date picker, the repeat-rule editor, the project form
//! and the quick-add line with its live preview.

use iwilldo_core::{
    event::{RuleFreq, RuleSpec},
    view_model::{ChoiceVm, DialogVm},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use super::{
    panes::scrolled,
    rows::{Drawn, Marked, menu_line},
    text::{self, inline},
    theme::{Palette, Surface},
};
use crate::{
    app::{App, Target},
    forms::{EndKind, MONTHS, ProjectField, ProjectFormState, RuleField, RuleForm, WEEKDAYS},
};

/// The details of a list dialog's choices: an action-menu entry shows the
/// keys of this keymap for its command (`ChoiceVm::command`), in place of
/// the core's default hint (which `detail` may still carry); other details
/// (paths, emails, dates) stay.
pub fn choice_details(app: &App, choices: &[ChoiceVm]) -> Vec<String> {
    choices
        .iter()
        .map(|c| match c.command {
            Some(command) => {
                let keys = app.config.keymap.hint(command);
                if c.detail.is_empty() || c.detail == c.hint {
                    keys
                } else if keys.is_empty() {
                    c.detail.clone()
                } else {
                    format!("{}  {keys}", c.detail)
                }
            }
            None => c.detail.clone(),
        })
        .collect()
}

/// A centred box `width` × `height` (clamped to `area`).
fn popup(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 3,
        width,
        height,
    }
}

pub fn draw(frame: &mut Frame, app: &App, p: &Palette, dialog: &DialogVm, area: Rect) {
    let wanted: u16 = match dialog {
        DialogVm::Date { .. } => 48,
        DialogVm::Confirm { .. } => 60,
        DialogVm::Project { .. } | DialogVm::Choose { .. } => 64,
        DialogVm::Rule { .. } | DialogVm::Capture { .. } => 76,
    };
    let max_w = wanted.min(area.width);
    let inner_w = max_w.saturating_sub(2) as usize;
    let mut cursor: Option<(u16, u16)> = None;
    let at = |focused: bool| Marked {
        focused,
        selected: false,
    };
    let (title, drawn, footer): (String, Drawn, Line<'static>) = match dialog {
        DialogVm::Choose {
            title,
            filter,
            choices,
            highlighted,
        } => {
            let mut drawn = Drawn::new();
            if filter.is_some() {
                let typing = app.input.as_ref().filter(|i| i.target == Target::Filter);
                let shown = typing.map_or_else(
                    || filter.clone().unwrap_or_default(),
                    |i| i.text().to_owned(),
                );
                if let Some(i) = typing {
                    cursor = Some((2 + text::width(i.editor.before_cursor()) as u16, 0));
                }
                drawn.push(
                    Line::from(vec![Span::styled("› ", p.accent()), Span::raw(shown)]),
                    false,
                );
            }
            let details = choice_details(app, choices);
            for (i, (choice, detail)) in choices.iter().zip(details).enumerate() {
                let here = i as u32 == *highlighted;
                let mut style = if choice.enabled {
                    Style::new()
                } else {
                    p.muted()
                };
                if !choice.enabled {
                    style = style.add_modifier(Modifier::CROSSED_OUT);
                }
                let mut left = vec![Span::raw(if choice.checked { "✓ " } else { "  " })];
                if !choice.icon.is_empty() {
                    left.push(Span::raw(format!("{} ", choice.icon)));
                } else if let Some(c) = p.preset(choice.color.as_deref()) {
                    left.push(Span::styled("● ", Style::new().fg(c)));
                }
                left.push(Span::styled(choice.label.clone(), style));
                let right = if detail.is_empty() {
                    Vec::new()
                } else {
                    vec![Span::styled(detail, p.muted())]
                };
                let line = menu_line(p, left, right, inner_w, at(here));
                drawn.push(line, here);
            }
            if choices.is_empty() {
                drawn.push(Line::styled("  Nothing matches", p.muted()), false);
            }
            let footer = if filter.is_some() {
                Line::styled("type to filter · ↑↓ · Enter pick · Esc close", p.muted())
            } else {
                Line::styled("j/k · Enter pick · Esc close", p.muted())
            };
            (title.clone(), drawn, footer)
        }
        DialogVm::Confirm {
            title,
            message,
            confirm,
            destructive,
        } => {
            let mut drawn = Drawn::new();
            for line in text::wrap(inline(message, Style::new()), inner_w, "") {
                drawn.push(line, false);
            }
            let style = if *destructive { p.danger() } else { p.bold() };
            let footer = Line::from(vec![
                Span::styled(format!("Enter/y: {confirm}"), style),
                Span::styled("  ·  Esc/n: cancel", p.muted()),
            ]);
            (title.clone(), drawn, footer)
        }
        DialogVm::Date {
            title,
            selected,
            quick,
            error,
            ..
        } => {
            let mut drawn = Drawn::new();
            if let Some(selected) = selected {
                drawn.push(
                    Line::from(vec![
                        Span::styled("Now on ", p.muted()),
                        Span::raw(selected.clone()),
                    ]),
                    false,
                );
            }
            for (i, q) in quick.iter().enumerate() {
                let here = i == app.date_highlight
                    && !app.input.as_ref().is_some_and(|i| i.target == Target::Date);
                let line = menu_line(
                    p,
                    vec![
                        Span::styled(format!(" {} ", i + 1), p.bold()),
                        Span::raw(q.label.clone()),
                    ],
                    vec![Span::styled(q.date.clone(), p.muted())],
                    inner_w,
                    at(here),
                );
                drawn.push(line, here);
            }
            let typing = app.input.as_ref().filter(|i| i.target == Target::Date);
            drawn.push(Line::from(""), false);
            match typing {
                Some(input) => {
                    let label = "Date: ";
                    cursor = Some((
                        (text::width(label) + text::width(input.editor.before_cursor())) as u16,
                        drawn.lines.len() as u16,
                    ));
                    drawn.push(
                        Line::from(vec![
                            Span::styled(label, p.bold()),
                            Span::raw(input.text().to_owned()),
                            Span::styled("   YYYY-MM-DD", p.muted()),
                        ]),
                        false,
                    );
                }
                None => drawn.push(
                    Line::styled("Tab: type a date (YYYY-MM-DD)", p.muted()),
                    false,
                ),
            }
            if let Some(error) = error {
                for line in text::wrap(vec![Span::styled(error.clone(), p.danger())], inner_w, "") {
                    drawn.push(line, false);
                }
            }
            let footer = Line::styled(
                format!("1–{} or Enter pick · x clear · Esc cancel", quick.len()),
                p.muted(),
            );
            (title.clone(), drawn, footer)
        }
        DialogVm::Rule {
            title,
            text,
            error,
            rule,
            ..
        } => {
            let fallback;
            let form = match &app.rule {
                Some(f) => f,
                None => {
                    fallback = RuleForm::new(rule);
                    &fallback
                }
            };
            let mut drawn = rule_lines(p, form, inner_w);
            drawn.push(Line::from(""), false);
            let style = if error.is_some() {
                p.danger()
            } else {
                p.muted()
            };
            for line in text::wrap(vec![Span::styled(text.clone(), style)], inner_w, "") {
                drawn.push(line, false);
            }
            let footer = Line::styled(
                "↑↓ field · ←→ change · Space/1–7 days · Enter save · Esc cancel",
                p.muted(),
            );
            (title.clone(), drawn, footer)
        }
        DialogVm::Project {
            form,
            colors,
            members,
            ..
        } => {
            let fallback;
            let state = match &app.project {
                Some(s) => s,
                None => {
                    fallback = ProjectFormState::new(form, colors, members);
                    &fallback
                }
            };
            let (drawn, at) = project_lines(p, state, members, inner_w);
            cursor = at;
            let footer = Line::styled("↑↓ field · ←→ choose · Enter save · Esc cancel", p.muted());
            let title = if form.title.is_empty() {
                "New project"
            } else {
                "Edit project"
            };
            (title.to_owned(), drawn, footer)
        }
        DialogVm::Capture { preview, .. } => {
            let mut drawn = Drawn::new();
            let typing = app
                .input
                .as_ref()
                .filter(|i| matches!(i.target, Target::Editor(..)));
            let shown = typing.map_or("", |i| i.text()).to_owned();
            if let Some(i) = typing {
                cursor = Some((2 + text::width(i.editor.before_cursor()) as u16, 0));
            }
            let placeholder = app
                .vm
                .editing
                .as_ref()
                .map(|e| e.placeholder.clone())
                .unwrap_or_default();
            if shown.is_empty() {
                drawn.push(
                    Line::from(vec![
                        Span::styled("› ", p.accent()),
                        Span::styled(placeholder, p.muted()),
                    ]),
                    false,
                );
            } else {
                drawn.push(
                    Line::from(vec![Span::styled("› ", p.accent()), Span::raw(shown)]),
                    false,
                );
            }
            if let Some(error) = app.vm.editing.as_ref().and_then(|e| e.error.clone()) {
                drawn.push(Line::styled(error, p.danger()), false);
            }
            if !preview.is_empty() {
                drawn.push(Line::from(""), false);
            }
            for line in preview {
                for l in text::wrap(vec![Span::styled(line.clone(), p.muted())], inner_w, "  ") {
                    drawn.push(l, false);
                }
            }
            // The panes behind the popup are where the task goes next.
            let next = if app.vm.plan.days.is_empty() {
                "Enter add"
            } else {
                "Enter pick its list"
            };
            let footer = Line::styled(format!("{next} · Esc cancel"), p.muted());
            ("Quick add".to_owned(), drawn, footer)
        }
    };
    let content_h = drawn.lines.len() as u16;
    let height = (content_h + 4).min(area.height);
    let rect = popup(area, max_w, height);
    frame.render_widget(Clear, rect);
    p.fill(frame.buffer_mut(), rect, Surface::Popup);
    // A task's title in it is Markdown, as in its row.
    let mut heading = vec![Span::raw(" ")];
    heading.extend(inline(&title, p.accent()));
    heading.push(Span::raw(" "));
    let block = Block::bordered()
        .border_style(p.border())
        .title(Line::from(heading));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let body_h = inner.height.saturating_sub(2);
    let body = Rect {
        height: body_h,
        ..inner
    };
    frame.render_widget(
        Paragraph::new(scrolled(drawn, body_h as usize, p.muted())),
        body,
    );
    let footer_area = Rect {
        y: inner.bottom().saturating_sub(1),
        height: 1.min(inner.height),
        ..inner
    };
    frame.render_widget(Paragraph::new(footer), footer_area);
    if let Some((x, y)) = cursor
        && y < body_h
    {
        frame.set_cursor_position((
            (inner.x + x).min(inner.right().saturating_sub(1)),
            inner.y + y,
        ));
    }
}

/// The forms' label column.
const LABEL_W: usize = 18;

fn field_line(
    p: &Palette,
    label: &str,
    value: Vec<Span<'static>>,
    focused: bool,
    width: usize,
) -> Line<'static> {
    let mut spans = vec![
        Span::styled(if focused { "› " } else { "  " }, p.accent()),
        Span::styled(
            format!("{label:<LABEL_W$}"),
            if focused { p.bold() } else { p.muted() },
        ),
    ];
    spans.extend(value);
    Line::from(text::fit(spans, width))
}

fn choice(p: &Palette, value: &str, focused: bool) -> Vec<Span<'static>> {
    if focused {
        vec![
            Span::styled("‹ ", p.muted()),
            Span::styled(value.to_owned(), p.bold()),
            Span::styled(" ›", p.muted()),
        ]
    } else {
        vec![Span::raw(value.to_owned())]
    }
}

fn unit(spec: &RuleSpec) -> &'static str {
    let one = spec.interval == 1;
    match (spec.freq, one) {
        (RuleFreq::Daily, true) => "day",
        (RuleFreq::Daily, false) => "days",
        (RuleFreq::Weekly, true) => "week",
        (RuleFreq::Weekly, false) => "weeks",
        (RuleFreq::Monthly, true) => "month",
        (RuleFreq::Monthly, false) => "months",
        (RuleFreq::Yearly, true) => "year",
        (RuleFreq::Yearly, false) => "years",
    }
}

fn rule_lines(p: &Palette, form: &RuleForm, width: usize) -> Drawn {
    let mut drawn = Drawn::new();
    let spec = form.spec();
    for field in form.fields() {
        let here = form.field == field;
        let (label, value) = match field {
            RuleField::Freq => (
                "Repeats",
                choice(
                    p,
                    match form.freq {
                        RuleFreq::Daily => "Daily",
                        RuleFreq::Weekly => "Weekly",
                        RuleFreq::Monthly => "Monthly",
                        RuleFreq::Yearly => "Yearly",
                    },
                    here,
                ),
            ),
            RuleField::Interval => (
                "Every",
                vec![
                    Span::styled(form.interval.text().to_owned(), p.bold()),
                    Span::raw(format!(" {}", unit(&spec))),
                ],
            ),
            RuleField::Weekdays => {
                let mut spans = Vec::new();
                for (i, day) in WEEKDAYS.iter().enumerate() {
                    let on = form.weekdays.contains(&(i as u32));
                    let mut style = if on { p.bold() } else { p.muted() };
                    if here && i == form.weekday {
                        style = p.focused(style);
                    }
                    let shown = if on {
                        format!("[{day}]")
                    } else {
                        format!(" {day} ")
                    };
                    spans.push(Span::styled(shown, style));
                }
                ("On", spans)
            }
            RuleField::Month => ("Month", choice(p, MONTHS[(form.month - 1) as usize], here)),
            RuleField::MonthDay => (
                "Day of month",
                vec![Span::styled(form.month_day.text().to_owned(), p.bold())],
            ),
            RuleField::End => (
                "Ends",
                choice(
                    p,
                    match form.end {
                        EndKind::Never => "Never",
                        EndKind::Count => "After a number of times",
                        EndKind::Until => "On a date",
                    },
                    here,
                ),
            ),
            RuleField::Count => (
                "Times",
                vec![Span::styled(form.count.text().to_owned(), p.bold())],
            ),
            RuleField::Until => (
                "Last date",
                vec![
                    Span::styled(form.until.text().to_owned(), p.bold()),
                    Span::styled("  YYYY-MM-DD", p.muted()),
                ],
            ),
        };
        drawn.push(field_line(p, label, value, here, width), here);
    }
    drawn
}

/// The project form's lines, and where the text cursor goes (column, line).
fn project_lines(
    p: &Palette,
    state: &ProjectFormState,
    members: &[ChoiceVm],
    width: usize,
) -> (Drawn, Option<(u16, u16)>) {
    let mut drawn = Drawn::new();
    let mut cursor = None;
    for field in state.fields() {
        let here = state.field == field;
        let text_field = |editor: &crate::edit::LineEditor| {
            (
                vec![Span::styled(editor.text().to_owned(), p.bold())],
                Some(text::width(editor.before_cursor())),
            )
        };
        let ((value, at), label) = match field {
            ProjectField::Title => (text_field(&state.title), "Title"),
            ProjectField::Icon => (text_field(&state.icon), "Icon (emoji)"),
            ProjectField::Custom => (text_field(&state.custom), "Colour #rrggbb"),
            ProjectField::Color => {
                let value = state.color_value();
                let mut spans = Vec::new();
                if let Some(c) = p.preset(Some(&value)) {
                    spans.push(Span::styled("● ", Style::new().fg(c)));
                }
                let name = match state.color {
                    0 => "None".to_owned(),
                    i if i <= state.colors.len() => value,
                    _ => "Custom".to_owned(),
                };
                spans.extend(choice(p, &name, here));
                ((spans, None), "Colour")
            }
            ProjectField::Assignee => {
                let name = state
                    .assignee(members)
                    .map_or_else(|| "Nobody (shared)".to_owned(), |m| m.label.clone());
                ((choice(p, &name, here), None), "Default assignee")
            }
        };
        if here && let Some(at) = at {
            cursor = Some(((2 + LABEL_W + at) as u16, drawn.lines.len() as u16));
        }
        drawn.push(field_line(p, label, value, here, width), here);
    }
    (drawn, cursor)
}
