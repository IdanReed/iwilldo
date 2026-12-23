//! The quick-add window (`iwilldo-desktop --quick-add`): the capture sheet
//! (docs/layout.md §The capture sheet), drawn from `DialogVm::Capture.sheet`.
//! The core holds every choice; the window keeps the texts being typed and
//! which part has the keyboard.
//!
//! - The name: every keystroke is `DialogEvent::Filter`.
//! - "When": a click is `CaptureWhen`, an arrow key `CaptureStep`.
//! - The date picker, while it is open: a click on a day is
//!   `CaptureWhen::Day`. The arrow keys in the calendar write the day into
//!   its date field, and a date in the field is sent when it is left or the
//!   task is added.
//! - "Where": every keystroke in its field is `CaptureFilter`, Up and Down
//!   are `CaptureStep`, a click on a place is `CaptureWhere`.
//! - Enter in any part, and the Add button, are `EditEvent::Submit` with the
//!   name (a capture-only core adds the task and answers
//!   `Platform::CloseWindow`). Escape closes the picker, then the window.
//!
//! A profile with no space yet has nothing to add to: the window says so
//! instead ([`notice`]) and offers to open the main window.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, ScrollHandle, Size,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::FluentBuilder,
    px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    input::{IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline},
};
use iwilldo_config::Config;
use iwilldo_core::{
    Event, ViewModel,
    event::{AppEvent, CapturePart, CaptureWhen, DialogEvent, EditEvent},
    view_model::{CapturePickerVm, CapturePlaceVm, CaptureSheetVm, DialogVm, Phase, ThemeVm},
};

use crate::{
    calendar::{self, Pick},
    dates::{self, Ymd},
    keymap::{
        CloseQuickAdd, MoveDay, NextField, NextWhen, PreviousField, PreviousWhen,
        QUICK_ADD_CALENDAR_CONTEXT, QUICK_ADD_CONTEXT, QUICK_ADD_NOTICE_CONTEXT,
        QUICK_ADD_WHEN_CONTEXT, SubmitForm,
    },
    layout::{Layout, tracked},
    theme::{self, Shades, em},
    view::{CoreLink, ShellMsg},
};

/// Starts the main window, in a process of its own.
pub type OpenMain = Box<dyn Fn() -> Result<(), String>>;

pub struct QuickAddView {
    vm: ViewModel,
    config: Config,
    link: Rc<dyn CoreLink>,
    input: Entity<InputState>,
    /// The text as the core last heard it.
    sent: String,
    when_focus: FocusHandle,
    /// The "where" field, and its text as the core last heard it.
    filter: Entity<InputState>,
    filter_sent: String,
    places: ScrollHandle,
    calendar_focus: FocusHandle,
    /// The picker's date field, and the month its calendar shows.
    date: Entity<InputState>,
    month: (i32, u32),
    /// The picker was asked for by a click: its calendar takes the keyboard.
    to_calendar: bool,
    /// Where Tab goes once the core has taken the typed date.
    after_picker: Option<Part>,
    /// The calendar and the places, scrolled together when even two places
    /// don't fit under the calendar.
    middle: ScrollHandle,
    /// Something was submitted: closing is the core's to decide, as the task
    /// may still be on its way to the disk.
    submitted: bool,
    /// The size last asked for, where the window follows its screen.
    asked: Option<Size<Pixels>>,
    /// The keyboard while the window shows a [`notice`].
    notice_focus: FocusHandle,
    open_main: Option<OpenMain>,
    /// Why the main window didn't start.
    open_error: Option<String>,
    applied_theme: Option<ThemeVm>,
    shades: Shades,
    steady: bool,
    /// Where to report, once, that the popup is on screen (the e2e tools).
    ready_file: Option<PathBuf>,
    layout: Rc<RefCell<Layout>>,
    _subscriptions: Vec<Subscription>,
    _views: Task<()>,
}

impl QuickAddView {
    pub fn new(
        link: Rc<dyn CoreLink>,
        messages: UnboundedReceiver<ShellMsg>,
        config: Config,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let on_input = cx.subscribe_in(&input, window, |this, input, event, _, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                if text != this.sent {
                    this.sent.clone_from(&text);
                    this.link.send(Event::Dialog(DialogEvent::Filter { text }));
                }
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        let filter = cx.new(|cx| InputState::new(window, cx));
        let on_filter = cx.subscribe_in(&filter, window, |this, input, event, _, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                if text != this.filter_sent {
                    this.filter_sent.clone_from(&text);
                    this.dialog(DialogEvent::CaptureFilter { text });
                }
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        let date = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_placeholder("YYYY-MM-DD", window, cx);
            state
        });
        let on_date = cx.subscribe_in(&date, window, |this, input, event, _, cx| match event {
            InputEvent::Change => {
                if let Some(day) = Ymd::parse(&input.read(cx).value()) {
                    this.month = (day.year, day.month);
                }
                this.after_picker = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        let on_appearance = cx.observe_window_appearance(window, |this, window, _| {
            this.link.send(Event::App(AppEvent::SystemTheme {
                dark: is_dark(window),
            }));
        });
        // The display comes with the first, its scale with the second.
        let on_display =
            cx.observe_window_display(window, |this, window, cx| this.refit(window, cx));
        let on_bounds = cx.observe_window_bounds(window, |this, window, cx| this.refit(window, cx));
        let views = cx.spawn_in(window, async move |this, cx| {
            let mut messages = messages;
            while let Some(first) = messages.next().await {
                let mut batch = vec![first];
                while let Ok(next) = messages.try_recv() {
                    batch.push(next);
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    let mut newest = None;
                    for message in batch {
                        match message {
                            ShellMsg::View(vm) => newest = Some(vm),
                            ShellMsg::CopyText(text) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                            ShellMsg::CloseWindow => {
                                window.remove_window();
                                return;
                            }
                        }
                    }
                    if let Some(vm) = newest {
                        this.set_view(*vm, window, cx);
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |this, _| this.may_close()).unwrap_or(true)
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        link.send(Event::App(AppEvent::SystemTheme {
            dark: is_dark(window),
        }));
        let vm = crate::loading();
        let shades = Shades::of(&vm.theme, &config.theme);
        QuickAddView {
            vm,
            config,
            link,
            input,
            sent: String::new(),
            when_focus: cx.focus_handle(),
            filter,
            filter_sent: String::new(),
            places: ScrollHandle::new(),
            calendar_focus: cx.focus_handle(),
            date,
            month: (2026, 1),
            to_calendar: false,
            after_picker: None,
            middle: ScrollHandle::new(),
            submitted: false,
            asked: None,
            notice_focus: cx.focus_handle(),
            open_main: None,
            open_error: None,
            applied_theme: None,
            shades,
            steady: false,
            ready_file: None,
            layout: Rc::default(),
            _subscriptions: vec![
                on_input,
                on_filter,
                on_date,
                on_appearance,
                on_display,
                on_bounds,
            ],
            _views: views,
        }
    }

    /// A Wayland layer, opened at `size`: it learns which output it is on
    /// only once it is there, and takes that one's room.
    pub(crate) fn fit(&mut self, size: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.asked = Some(size);
        self.refit(window, cx);
    }

    fn refit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(asked), Some(display)) = (self.asked, window.display(cx)) else {
            return;
        };
        let screen = crate::wayland_screen(display.bounds().size, window.scale_factor());
        let text = theme::font_size(&self.config.theme);
        let size = crate::quick_add_size(text, Some(screen));
        if size != asked {
            self.asked = Some(size);
            window.resize(size);
        }
    }

    /// How to start the main window, for a profile with nothing to add to.
    pub fn opens_main_with(&mut self, open: OpenMain) {
        self.open_main = Some(open);
    }

    /// Screenshot runs: the caret doesn't blink.
    pub fn steady(&mut self) {
        self.steady = true;
    }

    /// Once the capture field (or the notice) is on screen, write the painted layout
    /// (`Layout::describe`) to `path`, once: the e2e tools type only then.
    pub fn report_ready_to(&mut self, path: PathBuf) {
        self.ready_file = Some(path);
    }

    fn report_ready(&mut self, window: &mut Window) {
        let asks = self.vm.editing.is_some() && self.vm.phase == Phase::Ready;
        if !asks && notice(&self.vm).is_none() {
            return;
        }
        let Some(path) = self.ready_file.take() else {
            return;
        };
        let layout = Rc::clone(&self.layout);
        // Next-frame callbacks run before that frame is presented: two hops
        // mean this frame is on screen.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, _| {
                let text = layout.borrow().describe();
                let tmp = path.with_extension("tmp");
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            });
        });
    }

    /// Fixture mode: the fields as they would be on the way to `vm`. The
    /// view model has no typed name; its filter is the "where" field's text.
    pub(crate) fn start_over(
        &mut self,
        vm: &ViewModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filter = sheet(vm).map(|s| s.filter.clone()).unwrap_or_default();
        for (field, text) in [(&self.input, String::new()), (&self.filter, filter)] {
            field.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    pub fn view_model(&self) -> &ViewModel {
        &self.vm
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Whether the keyboard is in the "where" field.
    pub fn choosing_where(&self, window: &Window, cx: &gpui::App) -> bool {
        self.handle(Part::Where, cx).is_focused(window)
    }

    pub fn layout(&self) -> Layout {
        self.layout.borrow().clone()
    }

    pub fn set_view(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        if self.applied_theme.as_ref() != Some(&vm.theme) {
            self.shades =
                theme::apply(&vm.theme, &self.config.theme, self.steady, Some(window), cx);
            self.applied_theme = Some(vm.theme.clone());
        }
        if let Some(editing) = &vm.editing
            && self.vm.editing.as_ref().map(|e| &e.placeholder) != Some(&editing.placeholder)
        {
            let placeholder = editing.placeholder.clone();
            self.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }
        self.follow_sheet(&vm, window, cx);
        match (notice(&self.vm).is_some(), notice(&vm).is_some()) {
            (false, true) => window.focus(&self.notice_focus, cx),
            // The main window signed in meanwhile.
            (true, false) => window.focus(&self.handle(Part::Name, cx), cx),
            _ => {}
        }
        self.vm = vm;
    }

    /// The fields, the calendar and the focus follow what the sheet shows.
    fn follow_sheet(&mut self, vm: &ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        let (old, new) = (sheet(&self.vm), sheet(vm));
        let Some(new) = new else {
            return;
        };
        if old.is_none() {
            let (text, placeholder) = (new.filter.clone(), new.filter_placeholder.clone());
            self.filter_sent.clone_from(&text);
            self.filter.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
                input.set_value(text, window, cx);
            });
        }
        let checked = |s: &CaptureSheetVm| s.places.iter().position(|p| p.checked);
        let place = |s: &CaptureSheetVm| checked(s).map(|i| s.places[i].section.clone());
        if old.is_none_or(|old| place(old) != place(new) || old.places.len() != new.places.len())
            && let Some(at) = checked(new)
        {
            self.places.scroll_to_item(at);
        }
        let was_open = old.is_some_and(|s| s.picker.is_some());
        match &new.picker {
            Some(picker) if !was_open => {
                let selected = picker.selected.as_deref().and_then(Ymd::parse);
                if let Some(day) = selected.or_else(|| Ymd::parse(&picker.today)) {
                    self.month = (day.year, day.month);
                }
                self.date
                    .update(cx, |input, cx| input.set_value("", window, cx));
                if std::mem::take(&mut self.to_calendar) {
                    window.focus(&self.calendar_focus, cx);
                }
            }
            // The keyboard was in the picker: it goes on in "when".
            None if was_open
                && [Part::Calendar, Part::Date]
                    .iter()
                    .any(|p| self.handle(*p, cx).is_focused(window)) =>
            {
                let next = self.after_picker.take().unwrap_or(Part::When);
                self.go(next, window, cx);
            }
            _ => {}
        }
    }
}

fn is_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    )
}

impl Focusable for QuickAddView {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

/// The parts Tab goes through; the picker's only while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Name,
    When,
    Calendar,
    Date,
    Where,
}

impl QuickAddView {
    fn dialog(&self, event: DialogEvent) {
        self.link.send(Event::Dialog(event));
    }

    fn picker(&self) -> Option<&CapturePickerVm> {
        sheet(&self.vm).and_then(|s| s.picker.as_ref())
    }

    /// Enter and Add. The core adds nothing while it can't read the date.
    fn submit(&mut self, cx: &gpui::App) {
        self.submitted = true;
        self.take_date(cx);
        let text = self.input.read(cx).value().to_string();
        self.link.send(Event::Edit(EditEvent::Submit { text }));
    }

    /// The notice's button and Enter: the main window, instead of this one.
    fn open_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open_main else {
            return;
        };
        match open() {
            Ok(()) => window.remove_window(),
            Err(e) => {
                self.open_error = Some(e);
                cx.notify();
            }
        }
    }

    /// Sends the date typed in the picker's field: the core takes it, which
    /// closes the picker, or shows what is wrong with it. Whether there was
    /// one.
    fn take_date(&self, cx: &gpui::App) -> bool {
        let Some(picker) = self.picker() else {
            return false;
        };
        let text = self.date.read(cx).value().trim().to_owned();
        if text.is_empty() {
            if picker.error.is_some() {
                // The refused date is gone: so is its picker.
                self.dialog(DialogEvent::Cancel);
            }
            return false;
        }
        self.dialog(DialogEvent::CaptureWhen {
            when: CaptureWhen::Day {
                date: Ymd::parse(&text).map_or(text, Ymd::format),
            },
        });
        true
    }

    /// The day marked in the calendar: the field's, else the sheet's.
    fn marked(&self, picker: &CapturePickerVm, cx: &gpui::App) -> Option<Ymd> {
        Ymd::parse(&self.date.read(cx).value())
            .or_else(|| picker.selected.as_deref().and_then(Ymd::parse))
    }

    /// An arrow key in the calendar.
    fn move_day(&mut self, days: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker() else {
            return;
        };
        let Some(from) = self
            .marked(picker, cx)
            .or_else(|| Ymd::parse(&picker.today))
        else {
            return;
        };
        let day = from.add_days(days);
        self.month = (day.year, day.month);
        self.date.update(cx, |input, cx| {
            input.set_value(day.format(), window, cx);
        });
        cx.notify();
    }

    fn handle(&self, part: Part, cx: &gpui::App) -> FocusHandle {
        match part {
            Part::Name => self.input.read(cx).focus_handle(cx),
            Part::When => self.when_focus.clone(),
            Part::Calendar => self.calendar_focus.clone(),
            Part::Date => self.date.read(cx).focus_handle(cx),
            Part::Where => self.filter.read(cx).focus_handle(cx),
        }
    }

    fn go(&self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.handle(part, cx), cx);
        if part == Part::Where {
            self.middle.scroll_to_bottom();
        } else {
            self.middle.set_offset(gpui::Point::default());
        }
        cx.notify();
    }

    fn tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        const ALL: [Part; 5] = [
            Part::Name,
            Part::When,
            Part::Calendar,
            Part::Date,
            Part::Where,
        ];
        if sheet(&self.vm).is_none() {
            return;
        }
        let in_picker = |i: usize| matches!(ALL[i], Part::Calendar | Part::Date);
        let from = ALL
            .iter()
            .position(|p| self.handle(*p, cx).is_focused(window));
        let by = if forward { 1 } else { ALL.len() - 1 };
        let open = self.picker().is_some();
        let mut at = (from.unwrap_or(ALL.len() - 1) + by) % ALL.len();
        while in_picker(at) && !open {
            at = (at + by) % ALL.len();
        }
        // Leaving the picker takes its date; the keyboard goes on once the
        // core has closed it.
        if from.is_some_and(in_picker) && !in_picker(at) && self.take_date(cx) {
            self.after_picker = Some(ALL[at]);
            return;
        }
        self.go(ALL[at], window, cx);
    }

    fn step(&self, part: CapturePart, forward: bool) {
        self.dialog(DialogEvent::CaptureStep { part, forward });
    }

    fn escape(&self, window: &mut Window) {
        if self.picker().is_some() {
            self.dialog(DialogEvent::Cancel);
        } else if self.may_close() {
            window.remove_window();
        }
    }

    /// Whether the window can go at once. Else the core answers
    /// `Platform::CloseWindow`, now or once it has saved the task.
    fn may_close(&self) -> bool {
        if !self.submitted || notice(&self.vm).is_some() {
            return true;
        }
        self.link.send(Event::Edit(EditEvent::Cancel));
        false
    }

    fn label(&self, text: &str, cx: &gpui::App) -> gpui::Div {
        div()
            .flex_none()
            .text_size(em(12., cx))
            .text_color(self.shades.muted)
            .child(text.to_owned())
    }

    /// The entries of "when" side by side, the checked one filled; a ring
    /// around them while the arrow keys choose there.
    fn render_when(
        &self,
        sheet: &CaptureSheetVm,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = cx.theme().clone();
        let focused = self.when_focus.is_focused(window);
        let entries: Vec<AnyElement> = sheet
            .when
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let when = entry.when.clone();
                let entry_div = div()
                    .id(("when", i))
                    .h(em(24., cx))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .map(|d| {
                        if entry.checked {
                            d.bg(theme.primary)
                                .text_color(theme.primary_foreground)
                                .font_weight(FontWeight::SEMIBOLD)
                        } else {
                            d.hover(|s| s.bg(theme.list_hover))
                        }
                    })
                    .child(entry.label.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go(Part::When, window, cx);
                        this.to_calendar = when == CaptureWhen::PickDay && this.picker().is_none();
                        this.dialog(DialogEvent::CaptureWhen { when: when.clone() });
                    }));
                tracked(&self.layout, false, format!("when:{i}"), entry_div)
                    .flex_auto()
                    .into_any_element()
            })
            .collect();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.label(&sheet.when_label, cx))
            .child(
                div()
                    .key_context(QUICK_ADD_WHEN_CONTEXT)
                    .track_focus(&self.when_focus)
                    .on_action(cx.listener(|this, _: &SubmitForm, _, cx| this.submit(cx)))
                    .on_action(cx.listener(|this, _: &NextWhen, _, _| {
                        this.step(CapturePart::When, true);
                    }))
                    .on_action(cx.listener(|this, _: &PreviousWhen, _, _| {
                        this.step(CapturePart::When, false);
                    }))
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .p(px(2.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(if focused { theme.primary } else { theme.border })
                    .bg(self.shades.card)
                    .children(entries),
            )
    }

    /// The calendar, beside it its shortcuts and the date field.
    fn render_picker(
        &self,
        picker: &CapturePickerVm,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = cx.theme().clone();
        let pick = |date: &str| DialogEvent::CaptureWhen {
            when: CaptureWhen::Day {
                date: date.to_owned(),
            },
        };
        let marked = self.marked(picker, cx);
        let quick: Vec<AnyElement> = picker
            .quick
            .iter()
            .enumerate()
            .map(|(i, q)| {
                let event = pick(&q.date);
                let button = Button::new(("quick", i))
                    .small()
                    .label(q.label.clone())
                    .tooltip(q.detail.clone())
                    .on_click(cx.listener(move |this, _, _, _| this.dialog(event.clone())));
                let button = if marked.is_some() && marked == Ymd::parse(&q.date) {
                    button.primary()
                } else {
                    button.outline()
                };
                tracked(&self.layout, false, format!("date:{}", q.label), button).into_any_element()
            })
            .collect();
        let calendar = calendar::month(
            calendar::Month {
                on_show: self.month,
                today: Ymd::parse(&picker.today),
                selected: marked,
                cell: 24.,
            },
            &self.layout,
            cx,
            cx.listener(move |this, clicked, _, cx| match clicked {
                Pick::Day(date) => this.dialog(pick(date)),
                Pick::Turn(by) => {
                    this.month = dates::shift_month(this.month.0, this.month.1, *by);
                    cx.notify();
                }
            }),
        );
        let focused = self.calendar_focus.is_focused(window);
        div()
            .flex_none()
            .flex()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .key_context(QUICK_ADD_CALENDAR_CONTEXT)
                    .track_focus(&self.calendar_focus)
                    .on_action(cx.listener(|this, _: &SubmitForm, _, cx| this.submit(cx)))
                    .on_action(cx.listener(|this, m: &MoveDay, window, cx| {
                        this.move_day(m.days, window, cx);
                    }))
                    .p_1()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(if focused { theme.primary } else { theme.border })
                    .child(calendar),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().flex_wrap().gap_1().children(quick))
                    .child(tracked(
                        &self.layout,
                        true,
                        "date",
                        Input::new(&self.date).small(),
                    ))
                    .when_some(picker.error.clone(), |d, error| {
                        d.child(
                            div()
                                .text_size(em(12., cx))
                                .text_color(theme.danger)
                                .child(error),
                        )
                    }),
            )
    }

    /// The chosen place, a field that filters, and the places.
    fn render_where(&self, sheet: &CaptureSheetVm, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme().clone();
        let places: Vec<AnyElement> = sheet
            .places
            .iter()
            .enumerate()
            .map(|(i, place)| {
                let row = self.render_place(i, place, cx);
                div()
                    .flex_none()
                    .when(!place.heading.is_empty(), |d| {
                        d.child(self.label(&place.heading, cx).px_2().pt_2().pb(px(2.)))
                    })
                    .child(row)
                    .into_any_element()
            })
            .collect();
        div()
            .flex_1()
            // The label, the field and two places.
            .min_h(em(112., cx))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.label(&sheet.where_label, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(sheet.place.clone()),
                    ),
            )
            .child(
                tracked(
                    &self.layout,
                    true,
                    "where",
                    Input::new(&self.filter)
                        .small()
                        .prefix(Icon::new(IconName::Search).small()),
                )
                .flex_none()
                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    this.step(CapturePart::Place, true);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                    this.step(CapturePart::Place, false);
                    cx.stop_propagation();
                })),
            )
            .child(
                div()
                    .id("places")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .rounded(theme.radius)
                    .bg(self.shades.lists)
                    .p(px(2.))
                    .overflow_y_scroll()
                    .track_scroll(&self.places)
                    .children(places)
                    .when(!sheet.empty.is_empty(), |d| {
                        d.child(self.label(&sheet.empty, cx).p_2())
                    }),
            )
    }

    fn render_place(
        &self,
        index: usize,
        place: &CapturePlaceVm,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = cx.theme().clone();
        let color = place
            .color
            .as_deref()
            .and_then(|c| theme::preset(c, self.vm.theme.dark))
            .unwrap_or(self.shades.muted);
        let section = place.section.clone();
        let checked = place.checked;
        let row = div()
            .id(("place", index))
            .h(em(24., cx))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(theme.radius)
            .cursor_pointer()
            .map(|d| {
                if checked {
                    d.bg(self.shades.card_selected)
                } else {
                    d.hover(|s| s.bg(theme.list_hover))
                }
            })
            .child(
                div()
                    .flex_none()
                    .w(em(16., cx))
                    .flex()
                    .justify_center()
                    .child(if place.icon.is_empty() {
                        div()
                            .size(em(8., cx))
                            .rounded_full()
                            .bg(color)
                            .into_any_element()
                    } else {
                        place.icon.clone().into_any_element()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(place.label.clone()),
            )
            .when(checked, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(em(12., cx))
                        .text_color(theme.primary),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go(Part::Where, window, cx);
                this.dialog(DialogEvent::CaptureWhere {
                    section: section.clone(),
                });
            }));
        tracked(&self.layout, false, format!("place:{}", place.label), row)
    }

    /// What else the name says, and the Add button.
    fn render_footer(&self, sheet: &CaptureSheetVm, cx: &mut Context<Self>) -> gpui::Div {
        let add = Button::new("add")
            .small()
            .primary()
            .label(sheet.add.clone())
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .children(sheet.notes.iter().map(|n| self.label(n, cx))),
            )
            .child(
                // Dimmed without a name, but it answers with what is missing.
                tracked(&self.layout, false, "add", add).when(!sheet.can_add, |d| d.opacity(0.5)),
            )
    }
}

impl QuickAddView {
    /// Why nothing can be added, and the way out.
    fn render_notice(&self, notice: Notice, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme().clone();
        let open = Button::new("open-main")
            .primary()
            .label("Open IWillDo")
            .on_click(cx.listener(|this, _, window, cx| this.open_main(window, cx)));
        let close = Button::new("close")
            .outline()
            .label("Close")
            .on_click(cx.listener(|_, _, window, _| window.remove_window()));
        div()
            .key_context(QUICK_ADD_NOTICE_CONTEXT)
            .track_focus(&self.notice_focus)
            .on_action(cx.listener(|this, _: &SubmitForm, window, cx| this.open_main(window, cx)))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_size(em(22., cx))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(notice.title),
            )
            .child(
                div()
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child(notice.message),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(tracked(&self.layout, false, "open-main", open))
                    .child(tracked(&self.layout, false, "close", close)),
            )
            .when_some(self.open_error.clone(), |d, e| {
                d.child(div().text_center().text_color(theme.danger).child(e))
            })
    }
}

impl Render for QuickAddView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.report_ready(window);
        *self.layout.borrow_mut() = Layout::default();
        let theme = cx.theme().clone();
        let notice = notice(&self.vm);
        let error = self.vm.editing.as_ref().and_then(|e| e.error.clone());
        let sheet = sheet(&self.vm).cloned();
        let title = sheet
            .as_ref()
            .map_or_else(|| "Quick add".to_owned(), |s| s.title.clone());
        let mut body: Vec<gpui::Div> = Vec::new();
        if let Some(s) = &sheet {
            body.push(self.render_when(s, window, cx));
            let picker = s.picker.as_ref();
            let picker = picker.map(|p| self.render_picker(p, window, cx));
            // On a small screen the places give up their height first.
            let middle = div()
                .id("middle")
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .overflow_y_scroll()
                .track_scroll(&self.middle)
                .children(picker)
                .child(self.render_where(s, cx));
            body.push(div().flex_1().min_h_0().child(middle));
            body.push(self.render_footer(s, cx));
        }
        div()
            .key_context(QUICK_ADD_CONTEXT)
            .on_action(cx.listener(|this, _: &CloseQuickAdd, window, _| this.escape(window)))
            .on_action(cx.listener(|this, _: &NextField, window, cx| this.tab(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousField, window, cx| {
                this.tab(false, window, cx);
            }))
            // A text field has Tab bound itself.
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                this.tab(true, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                this.tab(false, window, cx);
                cx.stop_propagation();
            }))
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_size(theme.font_size)
            .font_family(theme.font_family.clone())
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(self.label(
                        if notice.is_some() {
                            "Enter opens IWillDo · Esc closes"
                        } else {
                            "Tab next · Enter adds · Esc closes"
                        },
                        cx,
                    )),
            )
            .map(|d| match notice {
                Some(notice) => d.child(self.render_notice(notice, cx)),
                None => d
                    .child(
                        tracked(
                            &self.layout,
                            true,
                            "line",
                            // The name in the text's own size, not a control's.
                            Input::new(&self.input).text_size(theme.font_size),
                        )
                        .flex_none(),
                    )
                    .when_some(error, |d, e| {
                        d.child(div().flex_none().text_color(theme.danger).child(e))
                    })
                    .children(body),
            })
    }
}

struct Notice {
    title: String,
    message: String,
}

/// What to say when the profile has no space to add to: nobody signed in, or
/// the first sync is still to come (this process doesn't sync).
fn notice(vm: &ViewModel) -> Option<Notice> {
    if let Some(welcome) = &vm.welcome {
        return Some(Notice {
            title: welcome.title.clone(),
            message: welcome.message.clone(),
        });
    }
    (vm.phase == Phase::Ready && vm.space.is_none()).then(|| Notice {
        title: "Waiting for the first sync…".to_owned(),
        message: "Open IWillDo to fetch your tasks.".to_owned(),
    })
}

fn sheet(vm: &ViewModel) -> Option<&CaptureSheetVm> {
    match &vm.dialog {
        Some(DialogVm::Capture { sheet, .. }) => sheet.as_ref(),
        _ => None,
    }
}
