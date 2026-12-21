//! The main view (M2 minimal; M3 C2 builds the full GUI on it): one text
//! line over the sources pane and the plan, with dialogs, overlays, the
//! detail pane and a status line.
//!
//! It renders the core's [`ViewModel`] and reports what the user did:
//!
//! - a key binding becomes `Event::Command` ([`crate::keymap`]);
//! - a click `Pointer::Click` (Shift: range, Ctrl/Super: toggle), a double
//!   click `Pointer::Activate`, a checkbox `Pointer::ToggleDone`;
//! - a drag `Pointer::Drop { rows, at }`, one per gesture, with `at`
//!   computed from where the pointer was released over the rows as painted;
//! - the text line is the open editor (`EditEvent::Submit`/`Cancel`), the
//!   search box (`NavEvent::SearchQuery`), a list dialog's filter, or else
//!   quick capture (`Event::Capture`).
//!
//! What any of it means is the core's decision.

use std::{cell::RefCell, fmt::Write as _, path::PathBuf, rc::Rc};

use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme,
    input::{Input, InputEvent, InputState},
};
use iwilldo_config::Config;
use iwilldo_core::{
    CommandId, Event, ViewModel,
    event::{
        AppEvent, DialogEvent, DropAt, Edge, EditEvent, ListRef, Modifiers, NavEvent, PlanMode,
        PointerEvent, RowRef,
    },
    view_model::{
        AccountVm, DialogVm, EditKind, ListVm, NatureVm, OverlayVm, Phase, RowKind, RowVm,
        SourceEntryVm,
    },
};

use crate::keymap::{CancelInput, LINE_CONTEXT, LISTS_CONTEXT, RunCommand};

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

pub const ROW_HEIGHT: Pixels = px(26.);

/// Which pane a list is painted in (the Today source and the plan's today
/// column show the same list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Sources,
    Plan,
    Detail,
    Overlay,
}

impl Pane {
    fn name(self) -> &'static str {
        match self {
            Pane::Sources => "sources",
            Pane::Plan => "plan",
            Pane::Detail => "detail",
            Pane::Overlay => "overlay",
        }
    }
}

/// What is being dragged: the dragged row, or the selection it belongs to.
#[derive(Clone, Debug)]
pub struct DraggedRows {
    pub rows: Vec<RowRef>,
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

/// One painted row.
#[derive(Clone, Debug)]
pub struct RowBox {
    pub row: RowRef,
    pub title: String,
    pub bounds: Bounds<Pixels>,
    pub toggle: Option<Bounds<Pixels>>,
}

/// One painted list (a source list, a plan day, the source entries).
#[derive(Clone, Debug)]
pub struct ListBox {
    pub pane: Pane,
    pub list: ListRef,
    pub bounds: Bounds<Pixels>,
    pub rows: Vec<RowBox>,
}

/// Where things were last painted, for computing drops (and for tests and
/// the headless tools, which can't rely on debug selectors in release
/// builds).
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub input: Bounds<Pixels>,
    pub lists: Vec<ListBox>,
}

fn list_key(list: &ListRef) -> String {
    match list {
        ListRef::Section { id } => format!("section:{id}"),
        ListRef::Day { date } => format!("day:{date}"),
        ListRef::Stash => "stash".into(),
        ListRef::Overdue => "overdue".into(),
        ListRef::Search => "search".into(),
        ListRef::Trash => "trash".into(),
        ListRef::Tree => "tree".into(),
        ListRef::Checklist { parent } => format!("checklist:{parent}"),
    }
}

impl Layout {
    /// One line per element, window coordinates in logical pixels:
    /// `input x y w h`, `list <pane> <list> x y w h`, `row <pane> <title> x
    /// y w h`, `toggle <pane> <title> x y w h`.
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
        for list in &self.lists {
            let pane = list.pane.name();
            let _ = writeln!(
                out,
                "list {pane} {} {}",
                list_key(&list.list),
                b(&list.bounds)
            );
            for row in &list.rows {
                let _ = writeln!(out, "row {pane} {} {}", row.title, b(&row.bounds));
                if let Some(toggle) = &row.toggle {
                    let _ = writeln!(out, "toggle {pane} {} {}", row.title, b(toggle));
                }
            }
        }
        out
    }

    /// Where a drop at `at` over list `index` lands: on the row under the
    /// pointer (`Top` above its middle, `Bottom` below), else at the list's
    /// start (above its rows) or end.
    pub fn drop_at(&self, index: usize, at: Point<Pixels>) -> Option<DropAt> {
        let list = self.lists.get(index)?;
        if let Some(row) = list
            .rows
            .iter()
            .find(|r| r.bounds.top() <= at.y && at.y < r.bounds.bottom())
        {
            let edge = if at.y < row.bounds.center().y {
                Edge::Top
            } else {
                Edge::Bottom
            };
            return Some(DropAt::Row {
                row: row.row.clone(),
                edge,
            });
        }
        let above = list.rows.first().is_some_and(|r| at.y < r.bounds.top());
        Some(DropAt::List {
            list: list.list.clone(),
            edge: if above { Edge::Top } else { Edge::Bottom },
        })
    }

    /// The painted row titled `title` in `pane`.
    pub fn row(&self, pane: Pane, title: &str) -> Option<&RowBox> {
        self.lists
            .iter()
            .filter(|l| l.pane == pane)
            .flat_map(|l| &l.rows)
            .find(|r| r.title == title)
    }

    /// The painted list `list` in `pane`.
    pub fn list(&self, pane: Pane, list: &ListRef) -> Option<&ListBox> {
        self.lists
            .iter()
            .find(|l| l.pane == pane && &l.list == list)
    }
}

/// What the text line is for now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineMode {
    /// Quick capture (PLAN §5 syntax).
    Capture,
    /// The open editor.
    Editor(EditKind, RowRef),
    Search,
    /// A list dialog's filter.
    Filter,
}

pub struct MainView {
    vm: ViewModel,
    config: Config,
    link: Rc<dyn CoreLink>,
    input: Entity<InputState>,
    line: LineMode,
    /// The line's text as the core last heard it (programmatic changes
    /// aren't echoed back).
    line_sent: String,
    lists_focus: FocusHandle,
    layout: Rc<RefCell<Layout>>,
    /// Where a drop would land now, while a drag hovers a list.
    drop_hint: Option<DropAt>,
    notices: Vec<String>,
    /// Where to report, once, that the loaded panes are on screen.
    ready_file: Option<PathBuf>,
    /// What was last written there.
    layout_written: Rc<RefCell<String>>,
    _subscriptions: Vec<Subscription>,
    _views: Task<()>,
}

impl MainView {
    /// A view of the core behind `link`, redrawn with every view model that
    /// arrives on `views`.
    pub fn new(
        link: Rc<dyn CoreLink>,
        views: UnboundedReceiver<ViewModel>,
        config: Config,
        notices: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(CAPTURE_PLACEHOLDER));
        let on_input = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.submit(window, cx),
            InputEvent::Change => this.changed(cx),
            _ => {}
        });
        let on_activation = cx.observe_window_activation(window, |this, window, _| {
            this.link.send(Event::App(if window.is_window_active() {
                AppEvent::Foreground
            } else {
                AppEvent::Background
            }));
        });
        let views_task = cx.spawn_in(window, async move |this, cx| {
            let mut views = views;
            while let Some(mut vm) = views.next().await {
                // Only the newest of a burst matters.
                while let Ok(newer) = views.try_recv() {
                    vm = newer;
                }
                let alive = this.update_in(cx, |this, window, cx| {
                    this.set_view(vm, window, cx);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let lists_focus = cx.focus_handle();
        window.focus(&lists_focus, cx);
        MainView {
            vm: crate::loading(),
            config,
            link,
            input,
            line: LineMode::Capture,
            line_sent: String::new(),
            lists_focus,
            layout: Rc::default(),
            drop_hint: None,
            notices,
            ready_file: None,
            layout_written: Rc::default(),
            _subscriptions: vec![on_input, on_activation],
            _views: views_task,
        }
    }

    pub fn view_model(&self) -> &ViewModel {
        &self.vm
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub fn line(&self) -> &LineMode {
        &self.line
    }

    /// Where a drop would land now, while a drag hovers a list.
    pub fn drop_hint(&self) -> Option<&DropAt> {
        self.drop_hint.as_ref()
    }

    /// Once the loaded panes have been presented, write the painted layout
    /// ([`Layout::describe`]) to `path`, and again whenever it changes
    /// (atomically, by rename). For tools that drive the real binary (the
    /// headless screenshot and pointer checks).
    pub fn report_ready_to(&mut self, path: PathBuf) {
        self.ready_file = Some(path);
    }

    /// Where everything was last painted.
    pub fn layout(&self) -> Layout {
        self.layout.borrow().clone()
    }

    /// Takes a new view model; the text line follows the open editor,
    /// search or filter.
    fn set_view(&mut self, vm: ViewModel, window: &mut Window, cx: &mut Context<Self>) {
        let line = match (&vm.editing, &vm.dialog, &vm.overlay) {
            (Some(e), _, _) => LineMode::Editor(e.kind, e.row.clone()),
            (
                None,
                Some(DialogVm::Choose {
                    filter: Some(_), ..
                }),
                _,
            ) => LineMode::Filter,
            (None, _, Some(OverlayVm::Search { .. })) => LineMode::Search,
            _ => LineMode::Capture,
        };
        if line != self.line {
            let (text, placeholder) = match (&line, &vm.editing, &vm.overlay, &vm.dialog) {
                (LineMode::Editor(..), Some(e), _, _) => (e.text.clone(), e.placeholder.clone()),
                (LineMode::Search, _, Some(OverlayVm::Search { query, .. }), _) => {
                    (query.clone(), "Search…".to_owned())
                }
                (LineMode::Filter, _, _, Some(DialogVm::Choose { filter, .. })) => {
                    (filter.clone().unwrap_or_default(), "Filter…".to_owned())
                }
                _ => (String::new(), CAPTURE_PLACEHOLDER.to_owned()),
            };
            self.line_sent.clone_from(&text);
            self.input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.set_placeholder(placeholder, window, cx);
            });
            if line == LineMode::Capture {
                window.focus(&self.lists_focus, cx);
            } else {
                self.input.update(cx, |input, cx| input.focus(window, cx));
            }
            self.line = line;
        }
        if vm.theme.dark != self.vm.theme.dark || self.vm.phase == Phase::Loading {
            gpui_component::Theme::change(
                if vm.theme.dark {
                    gpui_component::ThemeMode::Dark
                } else {
                    gpui_component::ThemeMode::Light
                },
                Some(window),
                cx,
            );
        }
        self.vm = vm;
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        match &self.line {
            LineMode::Capture => {
                if text.trim().is_empty() {
                    return;
                }
                self.link.send(Event::Capture { text });
                self.line_sent.clear();
                self.input
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            LineMode::Editor(..) => self.link.send(Event::Edit(EditEvent::Submit { text })),
            LineMode::Filter => self.link.send(Event::Command {
                command: CommandId::Open,
            }),
            // Enter leaves the search box: keys then act on the results.
            LineMode::Search => window.focus(&self.lists_focus, cx),
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if text == self.line_sent {
            return;
        }
        self.line_sent.clone_from(&text);
        match &self.line {
            LineMode::Search => self
                .link
                .send(Event::Nav(NavEvent::SearchQuery { query: text })),
            LineMode::Filter | LineMode::Editor(EditKind::Capture, _) => {
                self.link.send(Event::Dialog(DialogEvent::Filter { text }));
            }
            LineMode::Editor(..) | LineMode::Capture => {}
        }
    }

    fn cancel_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.line {
            LineMode::Editor(..) => self.link.send(Event::Edit(EditEvent::Cancel)),
            LineMode::Search | LineMode::Filter => self.link.send(Event::Command {
                command: CommandId::Escape,
            }),
            LineMode::Capture => {
                self.line_sent.clear();
                self.input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                window.focus(&self.lists_focus, cx);
            }
        }
    }

    fn on_drag_move(
        &mut self,
        index: usize,
        event: &DragMoveEvent<DraggedRows>,
        cx: &mut Context<Self>,
    ) {
        let inside = event.bounds.contains(&event.event.position);
        let hint = inside
            .then(|| self.layout.borrow().drop_at(index, event.event.position))
            .flatten();
        let ours = self.drop_hint.as_ref().is_some_and(|h| {
            let layout = self.layout.borrow();
            layout.lists.get(index).is_some_and(|l| match h {
                DropAt::Row { row, .. } => l.rows.iter().any(|r| &r.row == row),
                DropAt::List { list, .. } => &l.list == list,
                DropAt::Project { .. } => false,
            })
        });
        if hint.is_some() && self.drop_hint != hint {
            self.drop_hint = hint;
            cx.notify();
        } else if hint.is_none() && ours {
            self.drop_hint = None;
            cx.notify();
        }
    }

    fn on_drop(
        &mut self,
        index: usize,
        drag: &DraggedRows,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.drop_hint = None;
        let target = self.layout.borrow().drop_at(index, at);
        if let Some(at) = target {
            self.link.send(Event::Pointer(PointerEvent::Drop {
                rows: drag.rows.clone(),
                at,
            }));
        }
        cx.notify();
    }

    /// The rows a drag of `row` carries: the selection, if `row` is in it.
    fn dragged(&self, row: &RowVm) -> Vec<RowRef> {
        if !row.selected {
            return vec![row.row.clone()];
        }
        let mut rows: Vec<RowRef> = Vec::new();
        let lists = self
            .vm
            .sources
            .lists
            .iter()
            .chain(self.vm.plan.days.iter().map(|d| &d.list));
        for r in lists.flat_map(|l| l.rows.iter().chain(&l.done)) {
            if r.selected && !rows.contains(&r.row) {
                rows.push(r.row.clone());
            }
        }
        rows
    }

    fn new_list_slot(&self, pane: Pane, list: ListRef, rows: usize) -> usize {
        let mut layout = self.layout.borrow_mut();
        layout.lists.push(ListBox {
            pane,
            list,
            bounds: Bounds::default(),
            rows: Vec::with_capacity(rows),
        });
        layout.lists.len() - 1
    }

    /// A list body (its rows), the drop target for its pane.
    fn render_rows(
        &self,
        pane: Pane,
        list: &ListVm,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let rows: Vec<&RowVm> = if list.done_folded {
            list.rows.iter().collect()
        } else {
            list.rows.iter().chain(&list.done).collect()
        };
        let index = self.new_list_slot(pane, list.list.clone(), rows.len());
        let children: Vec<_> = rows
            .iter()
            .map(|row| self.render_row(index, row, cx))
            .collect();
        let hint_end = matches!(
            &self.drop_hint,
            Some(DropAt::List { list: l, edge: Edge::Bottom }) if *l == list.list
        );
        let layout = Rc::clone(&self.layout);
        div()
            .id(SharedString::from(format!(
                "body-{}-{}",
                pane.name(),
                list_key(&list.list)
            )))
            .relative()
            .flex()
            .flex_col()
            .min_h(ROW_HEIGHT)
            .pb_2()
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(slot) = layout.borrow_mut().lists.get_mut(index) {
                            slot.bounds = bounds;
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .children(children)
            .when(hint_end, |d| d.child(drop_line(theme.primary)))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedRows>, _, cx| {
                    this.on_drag_move(index, event, cx);
                }),
            )
            .on_drop(cx.listener(move |this, drag: &DraggedRows, window, cx| {
                this.on_drop(index, drag, window.mouse_position(), cx);
            }))
    }

    fn render_row(
        &self,
        list: usize,
        row: &RowVm,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let slot = {
            let mut layout = self.layout.borrow_mut();
            let rows = &mut layout.lists[list].rows;
            rows.push(RowBox {
                row: row.row.clone(),
                title: row.title.clone(),
                bounds: Bounds::default(),
                toggle: None,
            });
            rows.len() - 1
        };
        let hint = match &self.drop_hint {
            Some(DropAt::Row { row: r, edge }) if *r == row.row => Some(*edge),
            _ => None,
        };
        let layout = Rc::clone(&self.layout);
        let toggle_layout = Rc::clone(&self.layout);
        let click_row = row.row.clone();
        let toggle_row = row.row.clone();
        let is_task = matches!(row.kind, RowKind::Task | RowKind::ChecklistItem);
        let title = if row.kind == RowKind::Placeholder && row.title.is_empty() {
            "…".to_owned()
        } else {
            row.title.clone()
        };
        let nature = match row.nature {
            NatureVm::Red => Some(gpui::red()),
            NatureVm::Green => Some(gpui::green()),
            NatureVm::Unknown => None,
        };
        let mut extras = Vec::new();
        if let Some(day) = &row.day {
            extras.push(day.clone());
        }
        if let Some(checklist) = &row.checklist {
            extras.push(checklist.clone());
        }
        if let Some(chip) = &row.assignee {
            extras.push(chip.short.clone());
        }
        let element = div()
            .id(SharedString::from(format!("row-{list}-{slot}")))
            .relative()
            .h(ROW_HEIGHT)
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .rounded_sm()
            .cursor_pointer()
            .when(row.focused, |d| d.bg(theme.list_active))
            .when(row.selected && !row.focused, |d| d.bg(theme.secondary))
            .when(row.cut, |d| d.opacity(0.5))
            .hover(|s| s.bg(theme.secondary))
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(r) = layout
                            .borrow_mut()
                            .lists
                            .get_mut(list)
                            .and_then(|l| l.rows.get_mut(slot))
                        {
                            r.bounds = bounds;
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when(is_task, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("toggle-{list}-{slot}")))
                        .relative()
                        .size_4()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.muted_foreground)
                        .when(row.done, |d| {
                            d.bg(theme.primary)
                                .border_color(theme.primary)
                                .text_color(theme.background)
                                .text_xs()
                                .child("✓")
                        })
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    if let Some(r) = toggle_layout
                                        .borrow_mut()
                                        .lists
                                        .get_mut(list)
                                        .and_then(|l| l.rows.get_mut(slot))
                                    {
                                        r.toggle = Some(bounds);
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
                            this.link.send(Event::Pointer(PointerEvent::ToggleDone {
                                row: toggle_row.clone(),
                            }));
                        })),
                )
            })
            .when_some(nature, |d, color| {
                d.child(div().size_2().flex_none().rounded_full().bg(color))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .when(row.done, |d| {
                        d.line_through().text_color(theme.muted_foreground)
                    })
                    .when(
                        matches!(row.kind, RowKind::Placeholder | RowKind::Upcoming),
                        |d| d.text_color(theme.muted_foreground),
                    )
                    .child(title.clone()),
            )
            .when(!extras.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(extras.join(" · ")),
                )
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.lists_focus, cx);
                let row = click_row.clone();
                if event.click_count() >= 2 {
                    this.link
                        .send(Event::Pointer(PointerEvent::Activate { row }));
                    return;
                }
                let m = event.modifiers();
                this.link.send(Event::Pointer(PointerEvent::Click {
                    row,
                    modifiers: Modifiers {
                        range: m.shift,
                        toggle: m.control || m.platform,
                    },
                }));
            }));
        let element = if row.draggable {
            let drag = DraggedRows {
                rows: self.dragged(row),
                title: title.into(),
            };
            element
                .on_drag(drag, |drag, _offset, _window, cx| {
                    cx.new(|_| DragPreview(drag.title.clone()))
                })
                .into_any_element()
        } else {
            element.into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .when(hint == Some(Edge::Top), |d| {
                d.child(drop_line(theme.primary))
            })
            .child(element)
            .when(hint == Some(Edge::Bottom), |d| {
                d.child(drop_line(theme.primary))
            })
    }

    fn render_entries(
        &self,
        entries: &[SourceEntryVm],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // The entries are a list of their own (`ListRef::Tree`): drops on
        // them move tasks to that source.
        let as_rows = ListVm {
            list: ListRef::Tree,
            title: String::new(),
            subtitle: String::new(),
            rows: entries
                .iter()
                .map(|e| RowVm {
                    row: e.row.clone(),
                    title: format!(
                        "{}{}{}",
                        "  ".repeat(e.depth as usize),
                        icon(&e.icon),
                        e.title
                    ),
                    kind: RowKind::Template,
                    done: false,
                    nature: NatureVm::Unknown,
                    assignee: None,
                    home: None,
                    day: (!e.count.is_empty()).then(|| {
                        if e.overdue.is_empty() {
                            e.count.clone()
                        } else {
                            format!("{} · {} overdue", e.count, e.overdue)
                        }
                    }),
                    stashed: false,
                    recurring: false,
                    has_description: false,
                    checklist: None,
                    focused: e.focused,
                    selected: e.selected,
                    cut: false,
                    draggable: !e.is_folder || e.depth > 0,
                })
                .collect(),
            done: Vec::new(),
            done_folded: false,
            accepts_drops: true,
        };
        self.render_rows(Pane::Sources, &as_rows, cx)
    }

    fn render_list(
        &self,
        pane: Pane,
        list: &ListVm,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .px_2()
                    .pt_2()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(list.title.clone())
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(list.subtitle.clone()),
                    ),
            )
            .child(self.render_rows(pane, list, cx))
    }

    fn render_sources(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let entries = self.vm.sources.entries.clone();
        let lists: Vec<_> = self
            .vm
            .sources
            .lists
            .clone()
            .iter()
            .map(|l| self.render_list(Pane::Sources, l, cx))
            .collect();
        let width = f32::from(self.config.layout.sources_width) / 100.;
        div()
            .id("sources")
            .flex_none()
            .w(gpui::relative(width))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(self.render_entries(&entries, cx))
            .children(lists)
    }

    fn render_plan(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let plan = self.vm.plan.clone();
        let weeks: Vec<Vec<_>> = match plan.mode {
            PlanMode::Today => vec![plan.days.iter().take(1).collect()],
            PlanMode::TwoWeeks => plan.days.chunks(7).map(|w| w.iter().collect()).collect(),
        };
        let rows: Vec<_> = weeks
            .into_iter()
            .map(|week| {
                let columns: Vec<_> = week
                    .into_iter()
                    .map(|day| {
                        let mut list = day.list.clone();
                        list.rows.extend(day.upcoming.iter().cloned());
                        list.title = day.label.clone();
                        div()
                            .flex_1()
                            .min_w_0()
                            .border_r_1()
                            .border_color(theme.border)
                            .when(day.is_today, |d| d.text_color(theme.primary))
                            .child(self.render_list(Pane::Plan, &list, cx))
                    })
                    .collect();
                div()
                    .flex_1()
                    .flex()
                    .border_b_1()
                    .border_color(theme.border)
                    .children(columns)
            })
            .collect();
        div()
            .id("plan")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(plan.title.clone()),
            )
            .children(rows)
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let layout = &self.vm.layout;
        let detail = self
            .vm
            .detail
            .clone()
            .filter(|_| layout.detail_visible && !layout.zen)?;
        let theme = cx.theme().clone();
        let width = f32::from(self.config.layout.detail_width) / 100.;
        let mut facts = vec![detail.home.clone()];
        facts.extend(detail.day.clone());
        facts.extend(detail.recurrence.clone());
        Some(
            div()
                .id("detail")
                .flex_none()
                .w(gpui::relative(width))
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .border_1()
                .border_color(theme.border)
                .rounded_md()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(detail.title.clone()),
                )
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(facts.join(" · ")),
                )
                .child(div().child(detail.description.clone()))
                .child(self.render_list(Pane::Detail, &detail.checklist, cx))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(detail.created.clone()),
                ),
        )
    }

    fn render_overlay(
        &self,
        overlay: &OverlayVm,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let body = match overlay {
            OverlayVm::Search { results, note, .. } => {
                let list = ListVm {
                    list: ListRef::Search,
                    title: "Search".into(),
                    subtitle: note.clone(),
                    rows: results.clone(),
                    done: Vec::new(),
                    done_folded: false,
                    accepts_drops: false,
                };
                div().child(self.render_list(Pane::Overlay, &list, cx))
            }
            OverlayVm::Trash { rows, note } => div()
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Trash"))
                .children(rows.iter().map(|r| {
                    div()
                        .when(r.focused, |d| d.bg(theme.list_active))
                        .child(format!("{}  —  {}", r.title, r.subtitle))
                }))
                .child(div().text_color(theme.muted_foreground).child(note.clone())),
            OverlayVm::Settings(settings) => {
                let (account, signed_in) = match &settings.account {
                    AccountVm::SignedOut => ("Signed out".to_owned(), false),
                    AccountVm::SigningIn => ("Signing in…".to_owned(), false),
                    AccountVm::SignedIn { name, email, .. } => (format!("{name} <{email}>"), true),
                };
                let (label, event) = if signed_in {
                    ("Sign out", iwilldo_core::event::SettingsEvent::SignOut)
                } else {
                    ("Sign in", iwilldo_core::event::SettingsEvent::SignIn)
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(format!("Account: {account}"))
                    .child(format!("Server: {}", settings.server_url))
                    .child(
                        button("settings-account", label, theme.primary).on_click(cx.listener(
                            move |this, _, _, _| this.link.send(Event::Settings(event.clone())),
                        )),
                    )
                    .when_some(settings.error.clone(), |d, e| {
                        d.child(div().text_color(theme.danger).child(e))
                    })
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(settings.about.clone()),
                    )
            }
            OverlayVm::Help { groups } => div().children(groups.iter().map(|g| {
                div()
                    .pb_2()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(g.title.clone()),
                    )
                    .children(g.commands.iter().map(|a| {
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(140.))
                                    .text_color(theme.muted_foreground)
                                    .child(self.config.keymap.hint(a.command)),
                            )
                            .child(a.label.clone())
                    }))
            })),
        };
        div()
            .id("overlay")
            .flex_1()
            .p_3()
            .overflow_y_scroll()
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .child(body)
    }

    fn render_dialog(&self, dialog: &DialogVm, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let send = |event: DialogEvent| {
            cx.listener(
                move |this: &mut Self, _: &ClickEvent, _: &mut Window, _: &mut Context<Self>| {
                    this.link.send(Event::Dialog(event.clone()));
                },
            )
        };
        let (title, body) = match dialog {
            DialogVm::Choose {
                title,
                choices,
                highlighted,
                ..
            } => (
                title.clone(),
                div()
                    .flex()
                    .flex_col()
                    .children(choices.iter().enumerate().map(|(i, c)| {
                        let index = u32::try_from(i).unwrap_or(u32::MAX);
                        div()
                            .id(SharedString::from(format!("choice-{i}")))
                            .flex()
                            .justify_between()
                            .px_2()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(index == *highlighted, |d| d.bg(theme.list_active))
                            .when(!c.enabled, |d| d.text_color(theme.muted_foreground))
                            .child(format!("{}{}", if c.checked { "✓ " } else { "" }, c.label))
                            .child(
                                div()
                                    .text_color(theme.muted_foreground)
                                    .child(c.detail.clone()),
                            )
                            .on_click(send(DialogEvent::Choose { index }))
                    })),
            ),
            DialogVm::Confirm {
                title,
                message,
                confirm,
                destructive,
            } => (
                title.clone(),
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(message.clone())
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                button(
                                    "confirm",
                                    confirm,
                                    if *destructive {
                                        theme.danger
                                    } else {
                                        theme.primary
                                    },
                                )
                                .on_click(send(DialogEvent::Confirm)),
                            )
                            .child(
                                button("cancel", "Cancel", theme.border)
                                    .on_click(send(DialogEvent::Cancel)),
                            ),
                    ),
            ),
            DialogVm::Date { title, quick, .. } => (
                title.clone(),
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(quick.iter().enumerate().map(|(i, q)| {
                        button(&format!("date-{i}"), &q.label, theme.primary).on_click(send(
                            DialogEvent::Date {
                                date: Some(q.date.clone()),
                            },
                        ))
                    }))
                    .child(
                        button("date-clear", "Clear", theme.border)
                            .on_click(send(DialogEvent::Date { date: None })),
                    )
                    .child(
                        button("date-cancel", "Cancel", theme.border)
                            .on_click(send(DialogEvent::Cancel)),
                    ),
            ),
            DialogVm::Rule { title, text, .. } => (
                title.clone(),
                div().flex().gap_2().child(text.clone()).child(
                    button("rule-cancel", "Cancel", theme.border)
                        .on_click(send(DialogEvent::Cancel)),
                ),
            ),
            DialogVm::Project { form, .. } => (
                "Project".to_owned(),
                div().flex().gap_2().child(form.title.clone()).child(
                    button("project-cancel", "Cancel", theme.border)
                        .on_click(send(DialogEvent::Cancel)),
                ),
            ),
            DialogVm::Capture { preview } => (
                "Quick add".to_owned(),
                div()
                    .flex()
                    .flex_col()
                    .children(preview.iter().map(|p| div().child(p.clone()))),
            ),
        };
        div()
            .id("dialog")
            .absolute()
            .top(px(48.))
            .left(gpui::relative(0.2))
            .w(gpui::relative(0.6))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .bg(theme.background)
            .border_1()
            .border_color(theme.primary)
            .rounded_md()
            .shadow_lg()
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
            .child(body)
    }
}

pub const CAPTURE_PLACEHOLDER: &str = "Add a task… (title @today #project !r +stash)";

fn icon(icon: &str) -> String {
    if icon.is_empty() {
        String::new()
    } else {
        format!("{icon} ")
    }
}

fn button(id: &str, label: &str, color: gpui::Hsla) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_owned()))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(color)
        .cursor_pointer()
        .child(label.to_owned())
}

fn drop_line(color: gpui::Hsla) -> impl IntoElement {
    div().h(px(2.)).mx_1().rounded_full().bg(color)
}

impl Focusable for MainView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.lists_focus.clone()
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.vm.phase == Phase::Ready
            && let Some(path) = self.ready_file.clone()
        {
            let layout = Rc::clone(&self.layout);
            let written = Rc::clone(&self.layout_written);
            // Next-frame callbacks run before that frame is presented: two
            // hops mean this frame is on screen.
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| {
                    let text = layout.borrow().describe();
                    if *written.borrow() != text {
                        let tmp = path.with_extension("tmp");
                        if std::fs::write(&tmp, &text).is_ok()
                            && std::fs::rename(&tmp, &path).is_ok()
                        {
                            *written.borrow_mut() = text;
                        }
                    }
                });
            });
        }
        // Rebuilt by this render's elements.
        *self.layout.borrow_mut() = Layout::default();
        let theme = cx.theme().clone();
        let vm = self.vm.clone();
        let layout = &vm.layout;
        let main: gpui::AnyElement = match (vm.phase, &vm.overlay) {
            (Phase::Loading, _) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child("Loading…")
                .into_any_element(),
            (Phase::Welcome, _) => div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(div().text_xl().child("Welcome to IWillDo"))
                .child(
                    button("sign-in", "Sign in", theme.primary).on_click(cx.listener(
                        |this, _, _, _| {
                            this.link
                                .send(Event::Settings(iwilldo_core::event::SettingsEvent::SignIn));
                        },
                    )),
                )
                .into_any_element(),
            (Phase::Ready, Some(overlay)) => self.render_overlay(overlay, cx).into_any_element(),
            (Phase::Ready, None) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap_2()
                .when(layout.sources_visible && !layout.zen, |d| {
                    d.child(self.render_sources(cx))
                })
                .child(self.render_plan(cx))
                .children(self.render_detail(cx))
                .into_any_element(),
        };
        let mut status: Vec<String> = Vec::new();
        if !vm.selection.label.is_empty() {
            status.push(vm.selection.label.clone());
        }
        status.extend(vm.selection.clipboard.clone());
        if !vm.sync.label.is_empty() {
            status.push(vm.sync.label.clone());
        }
        let input_layout = Rc::clone(&self.layout);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .child(
                div()
                    .key_context(LINE_CONTEXT)
                    .relative()
                    .on_action(cx.listener(|this, _: &CancelInput, window, cx| {
                        this.cancel_input(window, cx);
                    }))
                    .child(Input::new(&self.input))
                    .child(
                        canvas(
                            move |bounds, _, _| input_layout.borrow_mut().input = bounds,
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .when_some(vm.editing.as_ref().and_then(|e| e.error.clone()), |d, e| {
                        d.child(div().text_color(theme.danger).child(e))
                    }),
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
                    .min_h_0()
                    .flex()
                    .child(main),
            )
            .children(vm.dialog.as_ref().map(|d| self.render_dialog(d, cx)))
            .children(
                self.notices
                    .iter()
                    .map(|n| div().text_color(theme.danger).child(n.clone())),
            )
            .when_some(vm.toast.clone(), |d, toast| {
                let undo = toast.undo.then(|| self.config.keymap.hint(CommandId::Undo));
                d.child(div().child(match undo {
                    Some(keys) if !keys.is_empty() => format!("{}  ({keys}: undo)", toast.message),
                    _ => toast.message,
                }))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(status.join(" · ")),
            )
    }
}
