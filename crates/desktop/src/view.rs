//! The lists view: the add input over Inbox and Today, side by side.
//!
//! It renders the core's [`ViewModel`] and reports what the user did: a key
//! binding becomes `Event::Command`, a click `Event::Focus`/`Event::Toggle`,
//! Enter in the input `Event::Add`, and a drag `Event::Drag` with the drop
//! index computed from where the pointer was released. What any of it means
//! is the core's decision.

use std::{cell::RefCell, collections::HashMap, fmt::Write as _, path::PathBuf, rc::Rc};

use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    App, AppContext, Bounds, Context, DragMoveEvent, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use iwilldo_spike_core::{Event, ListId, ListVm, TaskVm, ViewModel};

use crate::keymap::{LISTS_CONTEXT, RunCommand};

/// How the view reaches the core: the threaded runtime in the app, a
/// same-thread one in tests.
pub trait CoreLink {
    fn send(&self, event: Event);
}

impl CoreLink for iwilldo_runtime::Runtime {
    fn send(&self, event: Event) {
        iwilldo_runtime::Runtime::send(self, event);
    }
}

pub const ROW_HEIGHT: Pixels = px(30.);

/// What is being dragged: a task, by its place in the list as displayed.
#[derive(Clone, Debug)]
pub struct DraggedTask {
    pub from: ListId,
    pub from_index: u32,
    pub title: SharedString,
}

/// The drag preview that follows the pointer.
pub struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(theme.primary)
            .bg(theme.background)
            .text_color(theme.foreground)
            .opacity(0.9)
            .child(self.0.clone())
    }
}

/// Where things were last painted, for computing drop indices (and for
/// tests, which can't rely on debug selectors in release builds).
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub input: Bounds<Pixels>,
    pub lists: HashMap<ListId, Bounds<Pixels>>,
    /// Each list's rows, top to bottom, as displayed.
    pub rows: HashMap<ListId, Vec<Bounds<Pixels>>>,
    pub toggles: HashMap<ListId, Vec<Bounds<Pixels>>>,
}

impl Layout {
    /// One line per element, window coordinates in logical pixels:
    /// `input x y w h`, `list <id> x y w h`, `row <id> <i> x y w h`,
    /// `toggle <id> <i> x y w h`.
    pub fn describe(&self) -> String {
        fn b(bounds: &Bounds<Pixels>) -> String {
            format!(
                "{} {} {} {}",
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height)
            )
        }
        let mut out = format!("input {}\n", b(&self.input));
        for list in ListId::ALL {
            let id = list.as_str();
            if let Some(bounds) = self.lists.get(&list) {
                let _ = writeln!(out, "list {id} {}", b(bounds));
            }
            for (kind, map) in [("row", &self.rows), ("toggle", &self.toggles)] {
                for (i, bounds) in map.get(&list).into_iter().flatten().enumerate() {
                    let _ = writeln!(out, "{kind} {id} {i} {}", b(bounds));
                }
            }
        }
        out
    }
}

pub struct TasksView {
    vm: ViewModel,
    link: Rc<dyn CoreLink>,
    input: Entity<InputState>,
    lists_focus: FocusHandle,
    layout: Rc<RefCell<Layout>>,
    /// Where a drop would land now, while a drag is over a list.
    drop_hint: Option<(ListId, usize)>,
    notices: Vec<String>,
    /// Where to report, once, that the loaded lists are on screen.
    ready_file: Option<PathBuf>,
    _subscriptions: Vec<Subscription>,
    _views: Task<()>,
}

impl TasksView {
    /// A view of the core behind `link`, redrawn with every view model that
    /// arrives on `views`.
    pub fn new(
        link: Rc<dyn CoreLink>,
        views: UnboundedReceiver<ViewModel>,
        notices: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Add to Inbox…"));
        let subscription = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.submit(window, cx);
            }
        });
        let views_task = cx.spawn(async move |this, cx| {
            let mut views = views;
            while let Some(mut vm) = views.next().await {
                // Only the newest of a burst matters.
                while let Ok(newer) = views.try_recv() {
                    vm = newer;
                }
                let alive = this.update(cx, |this, cx| {
                    this.vm = vm;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let lists_focus = cx.focus_handle();
        window.focus(&lists_focus, cx);
        TasksView {
            vm: ViewModel::default(),
            link,
            input,
            lists_focus,
            layout: Rc::default(),
            drop_hint: None,
            notices,
            ready_file: None,
            _subscriptions: vec![subscription],
            _views: views_task,
        }
    }

    pub fn view_model(&self) -> &ViewModel {
        &self.vm
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Where a drop would land now (list, index), while a drag hovers a
    /// list.
    pub fn drop_hint(&self) -> Option<(ListId, usize)> {
        self.drop_hint
    }

    /// Once the loaded lists have been presented, write the painted layout
    /// ([`Layout::describe`]) to `path`. For tools that drive the real
    /// binary (the headless screenshot and pointer checks).
    pub fn report_ready_to(&mut self, path: PathBuf) {
        self.ready_file = Some(path);
    }

    /// Where everything was last painted.
    pub fn layout(&self) -> Layout {
        self.layout.borrow().clone()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.input.read(cx).value().to_string();
        self.link.send(Event::Add {
            list: ListId::Inbox,
            title,
        });
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// The index a drop at height `y` lands on in `list`: the number of rows
    /// whose middle is above it (0 = top, len = end), in the list as
    /// displayed before the drag.
    fn drop_index(&self, list: ListId, y: Pixels) -> usize {
        self.layout
            .borrow()
            .rows
            .get(&list)
            .map_or(0, |rows| rows.iter().filter(|b| b.center().y < y).count())
    }

    fn on_drag_move(
        &mut self,
        list: ListId,
        event: &DragMoveEvent<DraggedTask>,
        cx: &mut Context<Self>,
    ) {
        let hint = event
            .bounds
            .contains(&event.event.position)
            .then(|| (list, self.drop_index(list, event.event.position.y)));
        if hint.is_some() && self.drop_hint != hint {
            self.drop_hint = hint;
            cx.notify();
        } else if hint.is_none() && self.drop_hint.is_some_and(|(l, _)| l == list) {
            self.drop_hint = None;
            cx.notify();
        }
    }

    fn on_drop(
        &mut self,
        list: ListId,
        drag: &DraggedTask,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let to_index = self.drop_index(list, at.y);
        self.drop_hint = None;
        self.link.send(Event::Drag {
            from: drag.from,
            from_index: drag.from_index,
            to: list,
            to_index: u32::try_from(to_index).unwrap_or(u32::MAX),
        });
        cx.notify();
    }

    fn render_list(&self, list: &ListVm, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let id = list.id;
        let layout = Rc::clone(&self.layout);
        {
            let mut layout = layout.borrow_mut();
            layout
                .rows
                .insert(id, vec![Bounds::default(); list.tasks.len()]);
            layout
                .toggles
                .insert(id, vec![Bounds::default(); list.tasks.len()]);
        }
        let hint = self.drop_hint.and_then(|(l, i)| (l == id).then_some(i));
        let rows = list
            .tasks
            .iter()
            .enumerate()
            .map(|(i, task)| self.render_task(id, i, task, hint, cx))
            .collect::<Vec<_>>();
        let end_hint = hint == Some(list.tasks.len());

        div()
            .id(SharedString::from(format!("list-{}", id.as_str())))
            .flex_1()
            .flex()
            .flex_col()
            .min_w_0()
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(list.title.clone())
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(list.tasks.len().to_string()),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("list-body-{}", id.as_str())))
                    .relative()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .p_1()
                    .child(
                        canvas(
                            {
                                let layout = Rc::clone(&layout);
                                move |bounds, _, _| {
                                    layout.borrow_mut().lists.insert(id, bounds);
                                }
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .children(rows)
                    .when(end_hint, |d| d.child(drop_line(theme.primary)))
                    .on_drag_move(cx.listener(
                        move |this, event: &DragMoveEvent<DraggedTask>, _, cx| {
                            this.on_drag_move(id, event, cx);
                        },
                    ))
                    .on_drop(cx.listener(move |this, drag: &DraggedTask, window, cx| {
                        this.on_drop(id, drag, window.mouse_position(), cx);
                    })),
            )
    }

    fn render_task(
        &self,
        list: ListId,
        index: usize,
        task: &TaskVm,
        hint: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let layout = Rc::clone(&self.layout);
        let toggle_layout = Rc::clone(&self.layout);
        let focus_id = task.id.clone();
        let toggle_id = task.id.clone();
        let drag = DraggedTask {
            from: list,
            from_index: u32::try_from(index).unwrap_or(u32::MAX),
            title: task.title.clone().into(),
        };
        div()
            .flex()
            .flex_col()
            .when(hint == Some(index), |d| d.child(drop_line(theme.primary)))
            .child(
                div()
                    .id(SharedString::from(format!("task-{}", task.id)))
                    .relative()
                    .h(ROW_HEIGHT)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(task.focused, |d| d.bg(theme.list_active))
                    .hover(|s| s.bg(theme.secondary))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Some(slot) = layout
                                    .borrow_mut()
                                    .rows
                                    .get_mut(&list)
                                    .and_then(|rows| rows.get_mut(index))
                                {
                                    *slot = bounds;
                                }
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("toggle-{}", task.id)))
                            .relative()
                            .size_4()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.muted_foreground)
                            .when(task.done, |d| {
                                d.bg(theme.primary)
                                    .border_color(theme.primary)
                                    .text_color(theme.background)
                                    .text_xs()
                                    .child("✓")
                            })
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        if let Some(slot) = toggle_layout
                                            .borrow_mut()
                                            .toggles
                                            .get_mut(&list)
                                            .and_then(|t| t.get_mut(index))
                                        {
                                            *slot = bounds;
                                        }
                                    },
                                    |_, (), _, _| {},
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.link.send(Event::Toggle {
                                    id: toggle_id.clone(),
                                });
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .when(task.done, |d| {
                                d.line_through().text_color(theme.muted_foreground)
                            })
                            .child(task.title.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.lists_focus, cx);
                        this.link.send(Event::Focus {
                            id: focus_id.clone(),
                        });
                    }))
                    .on_drag(drag, |drag, _offset, _window, cx| {
                        cx.new(|_| DragPreview(drag.title.clone()))
                    }),
            )
    }
}

fn drop_line(color: gpui::Hsla) -> impl IntoElement {
    div().h(px(2.)).mx_1().rounded_full().bg(color)
}

impl Focusable for TasksView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.lists_focus.clone()
    }
}

impl Render for TasksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.vm.loaded
            && let Some(path) = self.ready_file.take()
        {
            let layout = Rc::clone(&self.layout);
            // Next-frame callbacks run before that frame is presented: two
            // hops mean this frame is on screen.
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| {
                    let _ = std::fs::write(&path, layout.borrow().describe());
                });
            });
        }
        let theme = cx.theme().clone();
        let lists: Vec<_> = self
            .vm
            .lists
            .clone()
            .iter()
            .map(|list| self.render_list(list, cx))
            .collect();
        let notices: Vec<String> = self
            .notices
            .iter()
            .cloned()
            .chain(self.vm.error.clone())
            .collect();
        let input_layout = Rc::clone(&self.layout);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .child(
                div().relative().child(Input::new(&self.input)).child(
                    canvas(
                        move |bounds, _, _| input_layout.borrow_mut().input = bounds,
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                ),
            )
            .child(
                div()
                    .id("lists")
                    .key_context(LISTS_CONTEXT)
                    .track_focus(&self.lists_focus)
                    .on_action(cx.listener(|this, action: &RunCommand, _, _| {
                        this.link.send(Event::Command {
                            command: action.command,
                        });
                    }))
                    .flex_1()
                    .flex()
                    .gap_3()
                    .when(!self.vm.loaded, |d| {
                        d.items_center()
                            .justify_center()
                            .text_color(theme.muted_foreground)
                            .child("Loading…")
                    })
                    .children(lists),
            )
            .children(
                notices
                    .into_iter()
                    .map(|n| div().text_color(theme.danger).child(n)),
            )
    }
}
