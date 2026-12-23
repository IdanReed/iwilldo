//! Dialogs: every `DialogVm` kind (and the description editor) as a modal
//! over the window, drawn from the view model each frame.
//!
//! The core owns whether a dialog is open and what it offers, so the modal
//! is part of this view's render rather than gpui-component's dialog host
//! (which owns its own open/closed state and animates its entrance); it is
//! built from gpui-component's controls and its dialog surface's tokens.

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, Textarea},
};
use iwilldo_core::{
    Event,
    event::{DialogEvent, RuleEnd, RuleFreq},
    view_model::{ChoiceVm, DialogVm},
};

use super::{Form, FormKind, MainView, rows::chip_color, sid};
use crate::{
    dates::{self, Ymd},
    theme,
};

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

impl MainView {
    /// The modal layer, when a dialog (or the description editor) is open.
    /// The quick-add preview isn't modal: it hangs under the text line.
    pub(crate) fn render_modal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let _ = window;
        let (title, body, footer, width): (String, AnyElement, Option<AnyElement>, f32) =
            match (&self.vm.dialog, &self.form) {
                (Some(DialogVm::Capture { .. }), _) | (None, None) => return None,
                (
                    None,
                    Some(Form {
                        kind: FormKind::Description(editor),
                        ..
                    }),
                ) => (
                    "Description".to_owned(),
                    self.tracked(
                        true,
                        "description",
                        div().h(self.em(240.)).child(Textarea::new(editor).h_full()),
                    )
                    .into_any_element(),
                    Some(self.footer("Save", false, "Markdown · Ctrl-Enter saves", cx)),
                    560.,
                ),
                (None, Some(_)) => return None,
                (Some(DialogVm::Choose { .. }), _) => self.choose_dialog(cx),
                (Some(DialogVm::Date { .. }), _) => self.date_dialog(cx),
                (Some(DialogVm::Rule { .. }), _) => self.rule_dialog(cx),
                (Some(DialogVm::Project { .. }), _) => self.project_dialog(cx),
                (
                    Some(DialogVm::Confirm {
                        title,
                        message,
                        confirm,
                        destructive,
                    }),
                    _,
                ) => (
                    title.clone(),
                    div().child(message.clone()).into_any_element(),
                    Some(self.footer(confirm, *destructive, "", cx)),
                    420.,
                ),
            };
        Some(self.framed(&title, body, footer, width, cx))
    }

    /// Quick add's name: one line, and what the capture syntax made of it
    /// where some was typed. Where the task goes is asked next.
    pub(crate) fn render_name(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editing = self.vm.editing.as_ref()?;
        let Some(DialogVm::Capture { preview, .. }) = &self.vm.dialog else {
            return None;
        };
        let theme = cx.theme().clone();
        let text = self.line.read(cx).value().trim().to_owned();
        // Nothing to say about a plain name.
        let plain = text.is_empty() || preview[..] == [format!("Task: {text}")];
        let muted = |text: String| {
            div()
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.tracked(true, "line", Input::new(&self.line)))
            .when_some(editing.error.clone(), |d, e| {
                d.child(
                    div()
                        .text_size(self.em(12.))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
            .when(!plain, |d| {
                d.child(
                    self.tracked(
                        false,
                        "capture-preview",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .px_1()
                            .children(preview.iter().map(|l| muted(l.clone()))),
                    ),
                )
            });
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .child(muted("Enter: choose where it goes · Esc: cancel".to_owned()).flex_1())
            .into_any_element();
        Some(self.framed(
            "Add a task",
            body.into_any_element(),
            Some(footer),
            480.,
            cx,
        ))
    }

    /// A dialog's box over the dimmed window.
    fn framed(
        &self,
        title: &str,
        body: AnyElement,
        footer: Option<AnyElement>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .bg(gpui::hsla(
                0.,
                0.,
                0.,
                if self.vm.theme.dark { 0.55 } else { 0.25 },
            ))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("dialog")
                    .mt(relative(0.1))
                    .w(self.em(width))
                    .max_h(relative(0.8))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(theme.radius_lg)
                    .shadow_lg()
                    .overflow_y_scroll()
                    // Titles name rows, whose titles are inline Markdown
                    // (review D10).
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(self.em(15.))
                            .child(super::rows::title_text(title, theme.muted)),
                    )
                    .child(body)
                    .children(footer),
            )
            .into_any_element()
    }

    /// Cancel and the answer button.
    fn footer(
        &self,
        label: &str,
        destructive: bool,
        hint: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let ok = Button::new("dialog-ok")
            .small()
            .label(label.to_owned())
            .on_click(cx.listener(|this, _, _, cx| this.submit_form(cx)));
        let ok = if destructive {
            ok.danger()
        } else {
            ok.primary()
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .child(hint.to_owned()),
            )
            .child(
                self.tracked(
                    false,
                    "dialog:cancel",
                    Button::new("dialog-cancel")
                        .small()
                        .ghost()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, _| this.cancel_form())),
                ),
            )
            .child(self.tracked(false, "dialog:ok", ok))
            .into_any_element()
    }

    fn choose_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> (String, AnyElement, Option<AnyElement>, f32) {
        let Some(DialogVm::Choose {
            title,
            choices,
            highlighted,
            ..
        }) = self.vm.dialog.clone()
        else {
            unreachable!()
        };
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let filter = match self.form.as_ref().map(|f| &f.kind) {
            Some(FormKind::Filter(input)) => Some(
                self.tracked(
                    true,
                    "filter",
                    Input::new(input)
                        .small()
                        .prefix(Icon::new(IconName::Search).small()),
                )
                .into_any_element(),
            ),
            _ => None,
        };
        let items: Vec<AnyElement> = choices
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let index = u32::try_from(i).unwrap_or(u32::MAX);
                self.choice_row(index, c, index == highlighted, dark, cx)
            })
            .collect();
        let empty = choices.is_empty().then(|| {
            div()
                .text_color(theme.muted_foreground)
                .child("Nothing to choose")
                .into_any_element()
        });
        let body = div()
            .flex()
            .flex_col()
            .gap_2()
            .children(filter)
            .child(div().flex().flex_col().children(items).children(empty))
            .into_any_element();
        (title, body, None, 420.)
    }

    fn choice_row(
        &self,
        index: u32,
        c: &ChoiceVm,
        highlighted: bool,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let color = chip_color(c.color.as_deref(), dark);
        let (detail, key) = choice_texts(c, &self.config.keymap);
        self.tracked(
            false,
            format!("choice:{}", c.label),
            div()
                .id(sid(&["choice", &index.to_string()]))
                .h(self.em(26.))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .rounded(theme.radius)
                .when(c.enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(theme.list_hover))
                })
                .when(highlighted, |d| d.bg(theme.list_active))
                .when(!c.enabled, |d| {
                    d.text_color(theme.muted_foreground).opacity(0.6)
                })
                .child(div().w(self.em(14.)).flex_none().when(c.checked, |d| {
                    d.child(Icon::new(IconName::Check).size(self.em(12.)))
                }))
                .when(!c.icon.is_empty(), |d| d.child(c.icon.clone()))
                .when(c.icon.is_empty() && color.is_some(), |d| {
                    d.child(
                        div()
                            .size(self.em(8.))
                            .rounded_full()
                            .bg(color.unwrap_or(theme.muted_foreground)),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().child(c.label.clone()))
                .when(!detail.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(self.em(12.))
                            .text_color(theme.muted_foreground)
                            .child(detail),
                    )
                })
                .when(!key.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .min_w(px(28.))
                            .text_right()
                            .text_size(self.em(12.))
                            .text_color(theme.muted_foreground)
                            .child(key),
                    )
                })
                .on_click(cx.listener(move |this, _, _, _| {
                    this.send(Event::Dialog(DialogEvent::Choose { index }));
                })),
        )
        .into_any_element()
    }

    fn date_dialog(&self, cx: &mut Context<Self>) -> (String, AnyElement, Option<AnyElement>, f32) {
        let Some(DialogVm::Date {
            title,
            selected,
            today,
            quick,
            error,
        }) = self.vm.dialog.clone()
        else {
            unreachable!()
        };
        let theme = cx.theme().clone();
        let (input, month) = match self.form.as_ref().map(|f| &f.kind) {
            Some(FormKind::Date { input, month }) => (Some(input.clone()), *month),
            _ => (
                None,
                Ymd::parse(&today).map_or((2026, 1), |d| (d.year, d.month)),
            ),
        };
        let quick_buttons: Vec<AnyElement> = quick
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let date = q.date.clone();
                let chosen = selected.as_deref() == Some(q.date.as_str());
                let button = Button::new(sid(&["quick", &i.to_string()]))
                    .small()
                    .label(q.label.clone())
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.send(Event::Dialog(DialogEvent::Date {
                            date: Some(date.clone()),
                        }));
                    }));
                let button = if chosen {
                    button.primary()
                } else {
                    button.outline()
                };
                self.tracked(false, format!("date:{}", q.label), button)
                    .into_any_element()
            })
            .collect();
        let today = Ymd::parse(&today);
        let selected = selected.as_deref().and_then(Ymd::parse);
        let weeks: Vec<AnyElement> = dates::month_grid(month.0, month.1)
            .into_iter()
            .map(|week| {
                div()
                    .flex()
                    .gap_1()
                    .children(week.into_iter().map(|day| {
                        let in_month = day.month == month.1;
                        let is_today = Some(day) == today;
                        let is_selected = Some(day) == selected;
                        let text = day.format();
                        self.tracked(
                            false,
                            format!("day:{text}"),
                            div()
                                .id(SharedString::from(format!("cal-{text}")))
                                .size(self.em(30.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(theme.radius)
                                .cursor_pointer()
                                .text_size(self.em(12.))
                                .when(!in_month, |d| d.text_color(theme.muted_foreground))
                                .when(is_today, |d| {
                                    d.border_1()
                                        .border_color(theme.primary)
                                        .font_weight(FontWeight::BOLD)
                                })
                                .when(is_selected, |d| {
                                    d.bg(theme.primary).text_color(theme.primary_foreground)
                                })
                                .hover(|s| s.bg(theme.list_hover))
                                .child(day.day.to_string())
                                .on_click(cx.listener(move |this, _, _, _| {
                                    this.send(Event::Dialog(DialogEvent::Date {
                                        date: Some(text.clone()),
                                    }));
                                })),
                        )
                    }))
                    .into_any_element()
            })
            .collect();
        let calendar = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.month_button("date:prev-month", IconName::ChevronLeft, -1, cx))
                    .child(
                        div()
                            .w(self.em(150.))
                            .text_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!(
                                "{} {}",
                                dates::MONTHS[(month.1 as usize).saturating_sub(1) % 12],
                                month.0
                            )),
                    )
                    .child(self.month_button("date:next-month", IconName::ChevronRight, 1, cx)),
            )
            .child(div().flex().gap_1().children(WEEKDAYS.iter().map(|w| {
                div()
                    .w(self.em(30.))
                    .text_center()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .child(*w)
            })))
            .children(weeks);
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().flex_wrap().gap_1().children(quick_buttons))
            .child(calendar)
            .when_some(input, |d, input| {
                d.child(self.tracked(true, "date", Input::new(&input).small()))
            })
            // A typed date the core couldn't read; the picker stays open.
            .when_some(error, |d, error| {
                d.child(
                    self.tracked(
                        false,
                        "date:error",
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(self.em(12.))
                            .text_color(theme.danger)
                            .child(Icon::new(IconName::CircleAlert).small())
                            .child(error),
                    ),
                )
            })
            .into_any_element();
        let footer = div()
            .flex()
            .gap_2()
            .child(div().flex_1())
            .child(
                self.tracked(
                    false,
                    "date:clear",
                    Button::new("date-clear")
                        .small()
                        .outline()
                        .label("No date")
                        .on_click(cx.listener(|this, _, _, _| {
                            this.send(Event::Dialog(DialogEvent::Date { date: None }));
                        })),
                ),
            )
            .child(
                self.tracked(
                    false,
                    "dialog:cancel",
                    Button::new("date-cancel")
                        .small()
                        .ghost()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, _| {
                            this.send(Event::Dialog(DialogEvent::Cancel));
                        })),
                ),
            )
            .into_any_element();
        (title, body, Some(footer), 300.)
    }

    fn month_button(
        &self,
        name: &str,
        icon: IconName,
        step: i32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.tracked(
            false,
            name.to_owned(),
            Button::new(SharedString::from(name.to_owned()))
                .ghost()
                .xsmall()
                .icon(icon)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Form {
                        kind: FormKind::Date { month, .. },
                        ..
                    }) = &mut this.form
                    {
                        *month = dates::shift_month(month.0, month.1, step);
                        cx.notify();
                    }
                })),
        )
        .into_any_element()
    }

    /// Edits the rule editor's fields.
    fn edit_rule(
        &self,
        name: String,
        label: String,
        on: bool,
        cx: &mut Context<Self>,
        edit: impl Fn(&mut iwilldo_core::event::RuleSpec) + 'static,
    ) -> AnyElement {
        // The dialog's normal button size (review D11).
        let button = Button::new(SharedString::from(name.replace(':', "-")))
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Form {
                    kind: FormKind::Rule { spec, .. },
                    ..
                }) = &mut this.form
                {
                    edit(spec);
                    cx.notify();
                }
            }));
        let button = if on {
            button.primary()
        } else {
            button.outline()
        };
        self.tracked(false, name, button).into_any_element()
    }

    fn stepper(
        &self,
        name: &str,
        value: String,
        cx: &mut Context<Self>,
        edit: impl Fn(&mut iwilldo_core::event::RuleSpec, i64) + 'static + Clone,
    ) -> AnyElement {
        let down = edit.clone();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(self.edit_rule(
                format!("rule:{name}:-"),
                "−".into(),
                false,
                cx,
                move |s| {
                    down(s, -1);
                },
            ))
            .child(
                div()
                    .min_w(px(28.))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
            .child(
                self.edit_rule(format!("rule:{name}:+"), "+".into(), false, cx, move |s| {
                    edit(s, 1);
                }),
            )
            .into_any_element()
    }

    fn rule_dialog(&self, cx: &mut Context<Self>) -> (String, AnyElement, Option<AnyElement>, f32) {
        let Some(DialogVm::Rule {
            title, text, error, ..
        }) = self.vm.dialog.clone()
        else {
            unreachable!()
        };
        let theme = cx.theme().clone();
        let Some(Form {
            kind: FormKind::Rule { spec, until },
            ..
        }) = &self.form
        else {
            return (title, div().into_any_element(), None, 460.);
        };
        let spec = spec.clone();
        let until = until.clone();
        let freqs: Vec<AnyElement> = [
            (RuleFreq::Daily, "Daily"),
            (RuleFreq::Weekly, "Weekly"),
            (RuleFreq::Monthly, "Monthly"),
            (RuleFreq::Yearly, "Yearly"),
        ]
        .into_iter()
        .map(|(freq, label)| {
            self.edit_rule(
                format!("rule:freq:{}", label.to_lowercase()),
                label.into(),
                spec.freq == freq,
                cx,
                move |s| s.freq = freq,
            )
        })
        .collect();
        let unit = match spec.freq {
            RuleFreq::Daily => "day(s)",
            RuleFreq::Weekly => "week(s)",
            RuleFreq::Monthly => "month(s)",
            RuleFreq::Yearly => "year(s)",
        };
        let mut rows: Vec<AnyElement> = vec![
            div().flex().gap_1().children(freqs).into_any_element(),
            self.labelled(
                "Every",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        self.stepper("interval", spec.interval.to_string(), cx, |s, d| {
                            s.interval = step(s.interval, d, 1, 99);
                        }),
                    )
                    .child(unit)
                    .into_any_element(),
            ),
        ];
        if spec.freq == RuleFreq::Weekly {
            let days: Vec<AnyElement> = WEEKDAYS
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let day = u32::try_from(i).unwrap_or(0);
                    self.edit_rule(
                        format!("rule:day:{}", name.to_lowercase()),
                        (*name).into(),
                        spec.weekdays.contains(&day),
                        cx,
                        move |s| {
                            if let Some(at) = s.weekdays.iter().position(|d| *d == day) {
                                s.weekdays.remove(at);
                            } else {
                                s.weekdays.push(day);
                                s.weekdays.sort_unstable();
                            }
                        },
                    )
                })
                .collect();
            rows.push(self.labelled("On", div().flex().gap_1().children(days).into_any_element()));
        }
        if spec.freq == RuleFreq::Yearly {
            let month = spec.month.map_or("—".to_owned(), |m| {
                dates::MONTHS[(m as usize).saturating_sub(1) % 12].to_owned()
            });
            rows.push(self.labelled(
                "Month",
                self.stepper("month", month, cx, |s, d| {
                    s.month = Some(step(s.month.unwrap_or(1), d, 1, 12));
                }),
            ));
        }
        if matches!(spec.freq, RuleFreq::Monthly | RuleFreq::Yearly) {
            let day = spec.month_day.map_or("—".to_owned(), |d| d.to_string());
            rows.push(self.labelled(
                "Day",
                self.stepper("month-day", day, cx, |s, d| {
                    s.month_day = Some(step(s.month_day.unwrap_or(1), d, 1, 31));
                }),
            ));
        }
        let ends: Vec<AnyElement> = vec![
            self.edit_rule(
                "rule:end:never".into(),
                "Never".into(),
                spec.end == RuleEnd::Never,
                cx,
                |s| s.end = RuleEnd::Never,
            ),
            self.edit_rule(
                "rule:end:count".into(),
                "After".into(),
                matches!(spec.end, RuleEnd::Count { .. }),
                cx,
                |s| {
                    if !matches!(s.end, RuleEnd::Count { .. }) {
                        s.end = RuleEnd::Count { count: 10 };
                    }
                },
            ),
            self.edit_rule(
                "rule:end:until".into(),
                "Until".into(),
                matches!(spec.end, RuleEnd::Until { .. }),
                cx,
                |s| {
                    if !matches!(s.end, RuleEnd::Until { .. }) {
                        s.end = RuleEnd::Until {
                            date: String::new(),
                        };
                    }
                },
            ),
        ];
        let end_detail: Option<AnyElement> = match &spec.end {
            RuleEnd::Never => None,
            RuleEnd::Count { count } => Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.stepper("count", count.to_string(), cx, |s, d| {
                        if let RuleEnd::Count { count } = &mut s.end {
                            *count = step(*count, d, 1, 999);
                        }
                    }))
                    .child("times")
                    .into_any_element(),
            ),
            RuleEnd::Until { .. } => Some(
                self.tracked(
                    true,
                    "until",
                    div().w(self.em(140.)).child(Input::new(&until).small()),
                )
                .into_any_element(),
            ),
        };
        rows.push(
            self.labelled(
                "Ends",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex().gap_1().children(ends))
                    .children(end_detail)
                    .into_any_element(),
            ),
        );
        rows.push(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_color(if error.is_some() {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .child(
                    Icon::new(if error.is_some() {
                        IconName::CircleAlert
                    } else {
                        IconName::RefreshCw
                    })
                    .small(),
                )
                .child(text)
                .into_any_element(),
        );
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .children(rows)
            .into_any_element();
        (
            title,
            body,
            Some(self.footer("Save", false, "Enter saves", cx)),
            460.,
        )
    }

    fn project_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> (String, AnyElement, Option<AnyElement>, f32) {
        let Some(DialogVm::Project {
            colors, members, ..
        }) = self.vm.dialog.clone()
        else {
            unreachable!()
        };
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let Some(Form {
            kind:
                FormKind::Project {
                    form,
                    title,
                    icon,
                    color,
                },
            ..
        }) = &self.form
        else {
            return ("Project".into(), div().into_any_element(), None, 460.);
        };
        let form = form.clone();
        let (title, icon, color) = (title.clone(), icon.clone(), color.clone());
        let typed_color = color.read(cx).value().trim().to_owned();
        let current_color = if typed_color.is_empty() {
            form.color.clone()
        } else {
            typed_color
        };
        let mut swatches: Vec<AnyElement> =
            vec![self.project_swatch("none", None, current_color.is_empty(), dark, cx)];
        for key in &colors {
            swatches.push(self.project_swatch(
                key,
                Some(key.clone()),
                current_color == *key,
                dark,
                cx,
            ));
        }
        // Unset is "Anyone", as the assignee list names it (review X3);
        // each member by the user id the core gives (`ChoiceVm.id`).
        let mut assignees: Vec<AnyElement> = vec![self.project_assignee(
            "Anyone".into(),
            String::new(),
            None,
            form.default_assignee.is_empty(),
            cx,
        )];
        for member in &members {
            assignees.push(self.project_assignee(
                member.label.clone(),
                member.id.clone(),
                chip_color(member.color.as_deref(), dark),
                !member.id.is_empty() && form.default_assignee == member.id,
                cx,
            ));
        }
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                self.labelled(
                    "Name",
                    self.tracked(
                        true,
                        "title",
                        div().flex_1().child(Input::new(&title).small()),
                    )
                    .flex_1()
                    .into_any_element(),
                ),
            )
            .child(
                self.labelled(
                    "Icon",
                    self.tracked(
                        true,
                        "icon",
                        div().w(self.em(80.)).child(Input::new(&icon).small()),
                    )
                    .into_any_element(),
                ),
            )
            .child(
                self.labelled(
                    "Colour",
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .children(swatches)
                        .child(self.tracked(
                            true,
                            "color",
                            div().w(self.em(84.)).child(Input::new(&color).small()),
                        ))
                        .into_any_element(),
                ),
            )
            .when(!members.is_empty(), |d| {
                d.child(
                    self.labelled(
                        "Default assignee",
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .children(assignees)
                            .into_any_element(),
                    ),
                )
            })
            .child(
                div()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .child("New tasks scheduled in this project go to the default assignee."),
            )
            .into_any_element();
        let header = if form.title.is_empty() {
            "New project".to_owned()
        } else {
            format!("Edit “{}”", form.title)
        };
        (
            header,
            body,
            Some(self.footer("Save", false, "Enter saves", cx)),
            460.,
        )
    }

    fn project_swatch(
        &self,
        name: &str,
        key: Option<String>,
        on: bool,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let fill = key.as_deref().and_then(|k| theme::preset(k, dark));
        self.tracked(
            false,
            format!("project:color:{name}"),
            div()
                .id(SharedString::from(format!("project-color-{name}")))
                .size(self.em(20.))
                .rounded_full()
                .cursor_pointer()
                .border_2()
                .border_color(if on { theme.foreground } else { theme.border })
                .when_some(fill, |d, c| d.bg(c))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(Form {
                        kind: FormKind::Project { form, color, .. },
                        ..
                    }) = &mut this.form
                    {
                        form.color = key.clone().unwrap_or_default();
                        color.update(cx, |input, cx| input.set_value("", window, cx));
                        cx.notify();
                    }
                })),
        )
        .into_any_element()
    }

    fn project_assignee(
        &self,
        label: String,
        id: String,
        color: Option<gpui::Hsla>,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let name = format!("project:assignee:{label}");
        let unknown = id.is_empty() && label != "Anyone";
        let button = Button::new(SharedString::from(name.replace(':', "-")))
            .xsmall()
            .label(label)
            .disabled(unknown)
            .when_some(color, |b, c| {
                b.icon(Icon::new(IconName::User).text_color(c))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Form {
                    kind: FormKind::Project { form, .. },
                    ..
                }) = &mut this.form
                {
                    form.default_assignee.clone_from(&id);
                    cx.notify();
                }
            }));
        let _ = theme;
        let button = if on {
            button.primary()
        } else {
            button.outline()
        };
        self.tracked(false, name, button).into_any_element()
    }
}

/// A list entry's secondary text and key: the key is this keymap's for the
/// command the entry runs (`ChoiceVm.command`), else the core's default
/// (`hint`); `detail` shows when it is more than that hint (a project's
/// path, a member's email), as the core still repeats the hint there.
pub(crate) fn choice_texts(c: &ChoiceVm, keymap: &iwilldo_config::Keymap) -> (String, String) {
    let key = match c.command {
        Some(command) => keymap
            .keys_for(command)
            .first()
            .map(|k| iwilldo_config::display(k))
            .unwrap_or_default(),
        None => c.hint.clone(),
    };
    let detail = if !c.hint.is_empty() && c.detail == c.hint {
        String::new()
    } else {
        c.detail.clone()
    };
    (detail, key)
}

fn step(value: u32, delta: i64, min: u32, max: u32) -> u32 {
    let next = i64::from(value) + delta;
    u32::try_from(next.clamp(i64::from(min), i64::from(max))).unwrap_or(min)
}

impl MainView {
    fn labelled(&self, label: &str, control: AnyElement) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().w(self.em(110.)).flex_none().child(label.to_owned()))
            .child(control)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use iwilldo_core::{CommandId, view_model::ChoiceVm};

    use super::choice_texts;

    fn choice(detail: &str, command: Option<CommandId>, hint: &str) -> ChoiceVm {
        ChoiceVm {
            label: "x".into(),
            detail: detail.into(),
            icon: String::new(),
            color: None,
            enabled: true,
            checked: false,
            id: String::new(),
            command,
            hint: hint.into(),
        }
    }

    /// docs/desktop.md's contract request 1, now `ChoiceVm.command`: the
    /// action menu shows this keymap's keys, not the defaults.
    #[test]
    fn menu_keys_follow_this_keymap() {
        let defaults = iwilldo_config::Keymap::default();
        let pick = choice("s", Some(CommandId::PickDate), "s");
        assert_eq!(choice_texts(&pick, &defaults), (String::new(), "s".into()));
        let loaded = iwilldo_config::parse("[keymap]\nctrl-d = 'pick_date'\ns = 'none'\n");
        assert!(loaded.issues.is_empty(), "{:?}", loaded.issues);
        assert_eq!(choice_texts(&pick, &loaded.config.keymap).1, "Ctrl-d");
        // No command: the core's hint. A path stays as the detail.
        let open = choice("Enter", None, "Enter");
        assert_eq!(
            choice_texts(&open, &defaults),
            (String::new(), "Enter".into())
        );
        let path = choice("Areas", None, "");
        assert_eq!(
            choice_texts(&path, &defaults),
            ("Areas".into(), String::new())
        );
    }
}
