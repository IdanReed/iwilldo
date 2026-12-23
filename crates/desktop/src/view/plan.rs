//! The plan (docs/layout.md §Plan): today (with what is overdue), a week
//! or two as columns from Monday down to Sunday, or a month's calendar.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
};
use iwilldo_core::{
    CommandId,
    event::{Flow, ListRef, PlanMode},
    view_model::{DayVm, ListVm, RowKind},
};

use super::{
    MainView,
    rows::{Body, CELL_ROW, Density, RECEDED, Style},
    share::share_column,
};
use crate::{geometry::Geometry, layout::Pane};

const HEADER_ROW: f32 = 32.;
/// The plan's width from which the mode switch fits beside the title, and
/// from which the period's buttons and the overdue count fit there too.
const MODES_WITH_TITLE: f32 = 400.;
const MODES_WITH_ALL: f32 = 680.;
/// A day's header in the week columns and the calendar.
const DAY_HEADER: f32 = 24.;
/// A week's day never gets smaller than its header and one row.
const DAY_MIN: f32 = DAY_HEADER + 32. + 5.;
/// A calendar's row never gets smaller than its header and two rows.
const WEEK_MIN: f32 = DAY_HEADER + 2. * 19. + 4.;
const WEEKDAYS: f32 = 20.;

/// One segment of the mode switch: its element name, label and command.
const MODES: [(PlanMode, &str, &str, CommandId); 4] = [
    (PlanMode::Today, "today", "Today", CommandId::PlanToday),
    (PlanMode::Week, "week", "Week", CommandId::PlanWeek),
    (
        PlanMode::TwoWeeks,
        "two-weeks",
        "2 weeks",
        CommandId::PlanTwoWeeks,
    ),
    (PlanMode::Month, "month", "Month", CommandId::PlanMonth),
];

impl MainView {
    pub(crate) fn render_plan(&self, geometry: &Geometry, cx: &mut Context<Self>) -> AnyElement {
        let plan = &self.vm.plan;
        let (header, header_height) = self.plan_header(geometry.plan_width / self.scale(), cx);
        let column = geometry.plan_column(plan.mode);
        let body = match plan.mode {
            PlanMode::Today => self.render_today(geometry, cx),
            PlanMode::Week | PlanMode::TwoWeeks if self.vm.layout.plan_flow == Flow::Across => {
                self.render_week_rows(column, cx)
            }
            PlanMode::Week | PlanMode::TwoWeeks => self.render_weeks(column, cx),
            PlanMode::Month => self.render_month(column, geometry.plan_height - header_height, cx),
        };
        div()
            .id("plan")
            .size_full()
            .bg(self.shades.plan)
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    /// The plan's header (for `width` at the base text size) and its height: the title and the period's
    /// navigation, what is overdue, and the mode switch. On two lines when
    /// the plan is narrow, the switch still at the first one's end, where
    /// every mode has it; the switch only fills a line of its own when
    /// there is no room for the title beside it.
    fn plan_header(&self, width: f32, cx: &mut Context<Self>) -> (AnyElement, f32) {
        let theme = cx.theme().clone();
        let plan = &self.vm.plan;
        let today = plan.mode == PlanMode::Today;
        let one_line = width
            >= if today {
                MODES_WITH_TITLE
            } else {
                MODES_WITH_ALL
            };
        let title = div()
            .flex_shrink_1()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .mr_1()
            .child(plan.title.clone());
        let nav = (!today).then(|| self.period_nav(width, cx));
        // Today mode shows the overdue tasks themselves.
        let overdue = (!today && !plan.overdue_label.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .when(one_line, |d| {
                    d.child(
                        div()
                            .text_size(self.em(12.))
                            .text_color(self.shades.must)
                            .child(plan.overdue_label.clone()),
                    )
                })
                .child(self.roll_button(
                    if one_line {
                        "Roll to today"
                    } else {
                        &plan.overdue_label
                    },
                    cx,
                ))
        });
        let row = || {
            div()
                .flex_none()
                .h(self.em(HEADER_ROW))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
        };
        let fill = width < MODES_WITH_TITLE;
        let modes = self.mode_switch(fill, cx);
        let spacer = || div().flex_1();
        let header = div()
            .flex_none()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(theme.border)
            // Its buttons do nothing while quick add places a task.
            .when(self.vm.placing.is_some(), |d| d.opacity(RECEDED));
        if one_line {
            let header = header.child(
                row()
                    .child(title)
                    .children(nav)
                    .child(spacer())
                    .children(overdue)
                    .child(modes.ml_2()),
            );
            (
                header.into_any_element(),
                f32::from(self.em(HEADER_ROW)) + 1.,
            )
        } else {
            let second = row().h(self.em(HEADER_ROW - 4.)).pb_1();
            let header = if fill {
                header.child(row().child(modes.flex_1())).child(
                    second
                        .child(title)
                        .child(spacer())
                        .children(overdue)
                        .children(nav),
                )
            } else {
                header
                    .child(row().child(title).child(spacer()).child(modes.ml_2()))
                    .child(second.children(nav).child(spacer()).children(overdue))
            };
            (
                header.into_any_element(),
                f32::from(self.em(HEADER_ROW) + self.em(HEADER_ROW - 4.)) + 1.,
            )
        }
    }

    /// Today / Week / 2 weeks / Month, the current one pressed.
    fn mode_switch(&self, fill: bool, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme().clone();
        let current = self.vm.plan.mode;
        let segments: Vec<AnyElement> = MODES
            .into_iter()
            .map(|(mode, name, label, command)| {
                let on = mode == current;
                let hint = self.config.keymap.hint(command);
                self.tracked(
                    false,
                    format!("plan-mode:{name}"),
                    Button::new(SharedString::from(format!("plan-mode-{name}")))
                        .ghost()
                        .small()
                        .selected(on)
                        .when(fill, |b| b.w_full())
                        .label(label)
                        .tooltip(if hint.is_empty() {
                            format!("Plan: {label}")
                        } else {
                            format!("Plan: {label} ({hint})")
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.panes_focus, cx);
                            if !on {
                                this.command(command);
                            }
                        })),
                )
                .when(fill, |d| d.flex_1())
                .into_any_element()
            })
            .collect();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(1.))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .children(segments)
    }

    /// Previous / this / next, a week or a month at a time.
    fn period_nav(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let (previous, this, next) = if self.vm.plan.mode == PlanMode::Month {
            ("Previous month", "This month", "Next month")
        } else {
            ("Previous week", "This week", "Next week")
        };
        // Narrow: a dot-in-calendar button instead of its words.
        let words = width >= 330.;
        div()
            .flex_none()
            .flex()
            .items_center()
            .child(self.command_button(
                "prev-week",
                Some(Icon::new(IconName::ChevronLeft)),
                None,
                CommandId::PrevWeek,
                previous,
                cx,
            ))
            .child(self.command_button(
                "this-week",
                (!words).then(|| Icon::new(IconName::Calendar)),
                words.then_some(this),
                CommandId::ThisWeek,
                this,
                cx,
            ))
            .child(self.command_button(
                "next-week",
                Some(Icon::new(IconName::ChevronRight)),
                None,
                CommandId::NextWeek,
                next,
                cx,
            ))
            .into_any_element()
    }

    /// The overdue tasks' one action: all of them to today (PLAN §5).
    fn roll_button(&self, label: &str, cx: &mut Context<Self>) -> AnyElement {
        let hint = self.config.keymap.hint(CommandId::RollOverdue);
        self.tracked(
            false,
            "roll-overdue",
            Button::new("cmd-roll-overdue")
                .outline()
                .xsmall()
                .label(label.to_owned())
                .tooltip(if hint.is_empty() {
                    "Roll overdue to today".to_owned()
                } else {
                    format!("Roll overdue to today ({hint})")
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    window.focus(&this.panes_focus, cx);
                    this.command(CommandId::RollOverdue);
                })),
        )
        .flex_none()
        .into_any_element()
    }

    // ───────────────────────────── today ─────────────────────────────

    /// Today; what is overdue above it, or in a column on its left.
    fn render_today(&self, geometry: &Geometry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let plan = &self.vm.plan;
        let across = self.vm.layout.plan_flow == Flow::Across && plan.overdue.is_some();
        let (beside, width) = if across {
            let beside = geometry.overdue_column();
            (beside, geometry.plan_width - beside)
        } else {
            (geometry.plan_width, geometry.plan_width)
        };
        let start = self.lists_painted();
        let overdue = plan.overdue.as_ref().map(|list| {
            let label = if beside >= 260. * self.scale() {
                "Roll to today"
            } else {
                "Roll"
            };
            let action = self.roll_button(label, cx);
            let header = self.list_header_with(&list.title, &list.subtitle, Some(action), cx);
            let list = self.render_list(
                Pane::Plan,
                list,
                Style {
                    header: Some(header),
                    upcoming: &[],
                    density: self.density(beside),
                    body: Body::Flow,
                },
                cx,
            );
            if across {
                self.mark_scroll(start, "plan-overdue");
                div()
                    .id("plan-overdue")
                    .flex_none()
                    .w(px(beside))
                    .h_full()
                    .p_1()
                    .border_r_1()
                    .border_color(theme.border)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll("plan-overdue"))
                    .child(list)
                    .into_any_element()
            } else {
                div()
                    .flex_none()
                    .pb_1()
                    .mb_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(list)
                    .into_any_element()
            }
        });
        let start = if across { self.lists_painted() } else { start };
        let density = self.density(width);
        let today: Vec<AnyElement> = plan
            .days
            .iter()
            .take(1)
            .map(|day| {
                let header = self.list_header(&day.list.title, &day.list.subtitle, cx);
                self.render_list(
                    Pane::Plan,
                    &day.list,
                    Style {
                        header: Some(header),
                        upcoming: &day.upcoming,
                        density,
                        body: Body::Flow,
                    },
                    cx,
                )
                // Everything below the rows is today's, to drop on.
                .flex_grow_1()
                .flex_shrink_0()
                .into_any_element()
            })
            .collect();
        self.mark_scroll(start, "plan");
        let (left, above) = if across {
            (overdue, None)
        } else {
            (None, overdue)
        };
        let day = div()
            .id("plan-today")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .p_1()
            .overflow_y_scroll()
            .track_scroll(&self.scroll("plan"))
            .children(above)
            .children(today);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(left)
            .child(day)
            .into_any_element()
    }

    // ───────────────────────────── weeks ─────────────────────────────

    fn render_weeks(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let density = self.density(width);
        let weeks: Vec<AnyElement> = self
            .vm
            .plan
            .days
            .chunks(7)
            .enumerate()
            .map(|(i, week)| {
                let start = self.lists_painted();
                let days: Vec<AnyElement> = week
                    .iter()
                    .enumerate()
                    .map(|(n, day)| {
                        self.render_day(day, width, density, cx)
                            .when(n > 0, |d| d.border_t_1().border_color(theme.border))
                            .into_any_element()
                    })
                    .collect();
                let scroll = format!("week:{i}");
                self.mark_scroll(start, &scroll);
                div()
                    .id(SharedString::from(scroll.clone()))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(i > 0, |d| d.border_l_1().border_color(theme.border))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll(&scroll))
                    .child(share_column(days, self.em(DAY_MIN)))
                    .into_any_element()
            })
            .collect();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(weeks)
            .into_any_element()
    }

    /// Each week a row of equally wide days; where they'd get too narrow to
    /// read, the rows scroll sideways together.
    fn render_week_rows(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let density = self.density(width);
        let start = self.lists_painted();
        let weeks: Vec<AnyElement> = self
            .vm
            .plan
            .days
            .chunks(7)
            .enumerate()
            .map(|(i, week)| {
                let days: Vec<AnyElement> = week
                    .iter()
                    .enumerate()
                    .map(|(n, day)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
                                self.render_day(day, width, density, cx)
                                    .when(n > 0, |d| d.border_l_1().border_color(theme.border)),
                            )
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex_1()
                    .min_h_0()
                    .w(px(width * 7.))
                    .flex()
                    .when(i > 0, |d| d.border_t_1().border_color(theme.border))
                    .children(days)
                    .into_any_element()
            })
            .collect();
        self.mark_scroll(start, "plan-weeks");
        let mut scroller = div()
            .id("plan-weeks")
            .flex_1()
            .min_h_0()
            .overflow_x_scroll()
            .track_scroll(&self.scroll("plan-weeks"))
            .child(
                div()
                    .h_full()
                    .w(px(width * 7.))
                    .flex()
                    .flex_col()
                    .children(weeks),
            );
        // The wheel over a day scrolls the day, not the week.
        scroller.style().restrict_scroll_to_axis = Some(true);
        scroller.into_any_element()
    }

    /// A day of a week: its header stays, its rows scroll.
    fn render_day(
        &self,
        day: &DayVm,
        width: f32,
        density: Density,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme().clone();
        let label = if width >= 260. * self.scale() {
            &day.long_label
        } else {
            &day.label
        };
        let header = div()
            .flex_none()
            .h(self.em(DAY_HEADER))
            .flex()
            .items_center()
            .gap_2()
            .px(px(8.))
            .child(self.day_label(day, label.clone(), cx))
            .child(
                div()
                    .flex_none()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .child(day.list.subtitle.clone()),
            )
            .into_any_element();
        self.render_list(
            Pane::Plan,
            &day.list,
            Style {
                header: Some(header),
                upcoming: &day.upcoming,
                density,
                body: Body::Scroll(format!("day:{}", day.date)),
            },
            cx,
        )
        .size_full()
        .when(day.is_today && !self.hovers(&day.list.list), |d| {
            d.bg(theme.primary.opacity(0.06))
        })
    }

    /// A day's name: today stands out, earlier days recede.
    fn day_label(&self, day: &DayVm, label: String, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme();
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_weight(if day.is_today {
                FontWeight::BOLD
            } else {
                FontWeight::SEMIBOLD
            })
            .text_color(if day.is_today {
                theme.primary
            } else if day.is_past {
                theme.muted_foreground
            } else {
                theme.foreground
            })
            .child(label)
    }

    // ───────────────────────────── the month ─────────────────────────────

    fn render_month(&self, width: f32, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let days = &self.vm.plan.days;
        let weeks = days.len().div_ceil(7).max(1);
        let cell = ((height - f32::from(self.em(WEEKDAYS))) / weeks as f32)
            .max(self.em(WEEK_MIN).into())
            .floor();
        let fits = ((cell - f32::from(self.em(DAY_HEADER)) - 3.) / f32::from(self.em(CELL_ROW)))
            .floor()
            .max(1.) as usize;
        let density = Density::cell(width / self.scale());
        let names = days.iter().take(7).map(|day| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(6.))
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                // "Mon 21".
                .child(day.label.split(' ').next().unwrap_or("").to_owned())
        });
        let start = self.lists_painted();
        let rows: Vec<AnyElement> = days
            .chunks(7)
            .enumerate()
            .map(|(i, week)| {
                let cells: Vec<AnyElement> = week
                    .iter()
                    .enumerate()
                    .map(|(n, day)| self.render_cell(day, n == 0, fits, density, cx))
                    .collect();
                div()
                    .flex_1()
                    .min_h(self.em(WEEK_MIN))
                    .flex()
                    .when(i > 0, |d| d.border_t_1().border_color(theme.border))
                    .children(cells)
                    .into_any_element()
            })
            .collect();
        self.mark_scroll(start, "plan");
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(self.em(WEEKDAYS))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(theme.border)
                    .children(names),
            )
            .child(
                div()
                    .id("plan-month")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll("plan"))
                    .children(rows),
            )
            .into_any_element()
    }

    /// A day of the calendar: as many rows as fit, then "+N more"; the
    /// focused day scrolls through all of them.
    fn render_cell(
        &self,
        day: &DayVm,
        first: bool,
        fits: usize,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let focused = holds_focus(day);
        // The first of a month says which month begins.
        let number = day.label.rsplit(' ').next().unwrap_or("").to_owned();
        let label = if number == "1" {
            day.long_label.rsplit(", ").next().map_or(number, |date| {
                // "1 December" → "1 Dec".
                let mut words = date.splitn(2, ' ');
                let day = words.next().unwrap_or("");
                let month: String = words.next().unwrap_or("").chars().take(3).collect();
                format!("{day} {month}")
            })
        } else {
            number
        };
        let header = div()
            .flex_none()
            .h(self.em(DAY_HEADER))
            .flex()
            .items_center()
            .px(px(6.))
            .text_size(self.em(12.))
            .child(self.day_label(day, label, cx))
            .into_any_element();
        let hovered = self.hovers(&day.list.list);
        self.render_list(
            Pane::Plan,
            &day.list,
            Style {
                header: Some(header),
                upcoming: &day.upcoming,
                density,
                body: if focused {
                    Body::Scroll(format!("day:{}", day.date))
                } else {
                    Body::Limit(fits)
                },
            },
            cx,
        )
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .overflow_hidden()
        .when(!first, |d| d.border_l_1().border_color(theme.border))
        .when(!day.in_period, |d| {
            d.when(!hovered, |d| d.bg(theme.muted.opacity(0.4)))
                .opacity(0.55)
        })
        .when(day.is_today && !hovered, |d| {
            d.bg(theme.primary.opacity(0.06))
        })
        .into_any_element()
    }
}

/// Whether the focus is on one of the day's rows (its own copy: the same
/// task on the left side has a `ListRef` of its own).
fn holds_focus(day: &DayVm) -> bool {
    let list: &ListVm = &day.list;
    list.rows
        .iter()
        .chain(&list.done)
        .chain(&day.upcoming)
        .any(|r| r.focused && (r.kind != RowKind::Placeholder || list.rows.len() > 1))
        && matches!(list.list, ListRef::Day { .. })
}
