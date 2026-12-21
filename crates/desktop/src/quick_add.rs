//! The quick-add popup (`iwilldo-desktop --quick-add`, PLAN §5 "Quick
//! capture"): one field with the core's live preview under it. Every
//! keystroke is `DialogEvent::Filter` (the preview), Enter is
//! `EditEvent::Submit` (a capture-only core captures and answers
//! `Platform::CloseWindow`), Escape closes the window.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, Styled, Subscription, Task, Window,
    canvas, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable,
    input::{Input, InputEvent, InputState},
};
use iwilldo_config::Config;
use iwilldo_core::{
    Event, ViewModel,
    event::{AppEvent, DialogEvent, EditEvent},
    view_model::DialogVm,
};

use crate::{
    keymap::{CloseQuickAdd, QUICK_ADD_CONTEXT},
    layout::{Control, Layout},
    theme,
    view::{CoreLink, ShellMsg},
};

pub struct QuickAddView {
    vm: ViewModel,
    config: Config,
    link: Rc<dyn CoreLink>,
    input: Entity<InputState>,
    /// The text as the core last heard it.
    sent: String,
    applied_dark: Option<bool>,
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
            InputEvent::PressEnter { .. } => {
                let text = input.read(cx).value().to_string();
                this.link.send(Event::Edit(EditEvent::Submit { text }));
            }
            _ => {}
        });
        let on_appearance = cx.observe_window_appearance(window, |this, window, _| {
            this.link.send(Event::App(AppEvent::SystemTheme {
                dark: is_dark(window),
            }));
        });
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
        input.update(cx, |input, cx| input.focus(window, cx));
        link.send(Event::App(AppEvent::SystemTheme {
            dark: is_dark(window),
        }));
        QuickAddView {
            vm: crate::loading(),
            config,
            link,
            input,
            sent: String::new(),
            applied_dark: None,
            steady: false,
            ready_file: None,
            layout: Rc::default(),
            _subscriptions: vec![on_input, on_appearance],
            _views: views,
        }
    }

    /// Screenshot runs: the caret doesn't blink.
    pub fn steady(&mut self) {
        self.steady = true;
    }

    /// Once the capture field is on screen, write the painted layout
    /// (`Layout::describe`) to `path`, once: the e2e tools type only then.
    pub fn report_ready_to(&mut self, path: PathBuf) {
        self.ready_file = Some(path);
    }

    fn report_ready(&mut self, window: &mut Window) {
        if self.vm.editing.is_none() {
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

    pub fn view_model(&self) -> &ViewModel {
        &self.vm
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn layout(&self) -> Layout {
        self.layout.borrow().clone()
    }

    pub fn set_view(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        if self.applied_dark != Some(vm.theme.dark) {
            theme::apply(
                vm.theme.dark,
                &self.config.theme,
                self.steady,
                Some(window),
                cx,
            );
            self.applied_dark = Some(vm.theme.dark);
        }
        if let Some(editing) = &vm.editing
            && self.vm.editing.as_ref().map(|e| &e.placeholder) != Some(&editing.placeholder)
        {
            let placeholder = editing.placeholder.clone();
            self.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }
        self.vm = vm;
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

impl Render for QuickAddView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.report_ready(window);
        *self.layout.borrow_mut() = Layout::default();
        let theme = cx.theme().clone();
        let preview = match &self.vm.dialog {
            Some(DialogVm::Capture { preview }) => preview.clone(),
            _ => Vec::new(),
        };
        let error = self.vm.editing.as_ref().and_then(|e| e.error.clone());
        let slot = {
            let mut layout = self.layout.borrow_mut();
            layout.inputs.push(Control {
                name: "line".into(),
                bounds: gpui::Bounds::default(),
            });
            layout.inputs.len() - 1
        };
        let layout = Rc::clone(&self.layout);
        let mut lines = preview.into_iter();
        let first = lines.next();
        div()
            .key_context(QUICK_ADD_CONTEXT)
            .on_action(cx.listener(|_, _: &CloseQuickAdd, window, _| window.remove_window()))
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_size(theme::FONT_SIZE)
            .font_family(theme.font_family.clone())
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(IconName::Plus).small())
                    .child("Quick add")
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(theme.muted_foreground)
                            .child("Enter adds · Esc closes"),
                    ),
            )
            .child(
                div().relative().child(Input::new(&self.input)).child(
                    canvas(
                        move |bounds, _, _| {
                            if let Some(c) = layout.borrow_mut().inputs.get_mut(slot) {
                                c.bounds = bounds;
                            }
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                ),
            )
            .when_some(error, |d, e| {
                d.child(div().text_color(theme.danger).child(e))
            })
            .when_some(first, |d, first| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .px_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(first))
                        .children(lines.map(|l| div().text_color(theme.muted_foreground).child(l))),
                )
            })
    }
}
