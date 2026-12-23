//! A month's calendar with its previous and next buttons, for the date
//! dialog and the capture sheet's date picker. What is on show is the
//! caller's; which days a month has is [`crate::dates`]'.

use std::rc::Rc;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use gpui_component::{
    ActiveTheme, IconName, Sizable,
    button::{Button, ButtonVariants},
};

use crate::{
    dates::{self, Ymd},
    layout::{Painted, tracked},
    theme::em,
};

pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// A click in the calendar.
#[derive(Clone, Debug)]
pub enum Pick {
    /// A day, `YYYY-MM-DD`.
    Day(String),
    /// So many months on.
    Turn(i32),
}

type OnPick = Rc<dyn Fn(&Pick, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug)]
pub struct Month {
    /// The year and month on show.
    pub on_show: (i32, u32),
    pub today: Option<Ymd>,
    pub selected: Option<Ymd>,
    /// A day's size, at the base text size.
    pub cell: f32,
}

pub fn month(
    month: Month,
    painted: &Painted,
    cx: &App,
    on: impl Fn(&Pick, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme().clone();
    let on: OnPick = Rc::new(on);
    let (year, shown) = month.on_show;
    let cell = em(month.cell, cx);
    let turn = |name: &'static str, icon: IconName, by: i32| {
        let on = Rc::clone(&on);
        tracked(
            painted,
            false,
            name,
            Button::new(name)
                .ghost()
                .xsmall()
                .icon(icon)
                .on_click(move |_, window, cx| on(&Pick::Turn(by), window, cx)),
        )
    };
    let weeks = dates::month_grid(year, shown).into_iter().map(|week| {
        div().flex().gap_1().children(week.into_iter().map(|day| {
            let text = day.format();
            let on = Rc::clone(&on);
            tracked(
                painted,
                false,
                format!("day:{text}"),
                div()
                    .id(SharedString::from(format!("cal-{text}")))
                    .size(cell)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .text_size(em(12., cx))
                    .when(day.month != shown, |d| d.text_color(theme.muted_foreground))
                    .when(Some(day) == month.today, |d| {
                        d.border_1()
                            .border_color(theme.primary)
                            .font_weight(FontWeight::BOLD)
                    })
                    .when(Some(day) == month.selected, |d| {
                        d.bg(theme.primary).text_color(theme.primary_foreground)
                    })
                    .hover(|s| s.bg(theme.list_hover))
                    .child(day.day.to_string())
                    .on_click(move |_, window, cx| on(&Pick::Day(text.clone()), window, cx)),
            )
        }))
    });
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(turn("date:prev-month", IconName::ChevronLeft, -1))
                .child(
                    div()
                        .w(em(150., cx))
                        .text_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!(
                            "{} {year}",
                            dates::MONTHS[(shown as usize).saturating_sub(1) % 12],
                        )),
                )
                .child(turn("date:next-month", IconName::ChevronRight, 1)),
        )
        .child(div().flex().gap_1().children(WEEKDAYS.iter().map(|w| {
            div()
                .w(cell)
                .text_center()
                .text_size(em(12., cx))
                .text_color(theme.muted_foreground)
                .child(*w)
        })))
        .children(weeks)
        .into_any_element()
}
