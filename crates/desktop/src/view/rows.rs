//! Rows and lists: drawing a `ListVm`'s rows (checkbox, nature marker,
//! title, chips), dragging them, and turning a release over the painted
//! rows into one `Pointer::Drop`.

use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, FontWeight, HighlightStyle,
    Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Render,
    SharedString, StatefulInteractiveElement, Styled, StyledText, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable};
use iwilldo_core::{
    Event,
    event::{DropAt, Edge, ItemRef, ListRef, Modifiers, NavEvent, PointerEvent, RowRef},
    view_model::{ChipVm, EditKind, ListVm, NatureVm, RowKind, RowVm},
};

use super::{DragState, MainView, sid};
use crate::{
    layout::{ListBox, Pane, RowBox, item_key, list_key},
    markdown::{self, Span},
    theme,
};

/// At the base text size, as every size here; [`MainView::em`] scales them.
pub const ROW_HEIGHT: f32 = 24.;

/// The space around a task's block, top and bottom: half the gap between
/// two of them. It belongs to the row, so a pointer between two blocks is
/// over one of them.
pub(crate) const BLOCK_GAP: Pixels = px(2.);
/// How far everything else recedes while quick add places a task.
pub(crate) const RECEDED: f32 = 0.5;

/// What a drag carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    /// Tasks and templates: they land in lists, days and sources.
    Tasks,
    /// Projects and folders: they move in the tree.
    Tree,
    /// Checklist items: they reorder within their checklist.
    Checklist,
}

/// What is being dragged: the dragged row, or the selection it belongs to.
#[derive(Clone, Debug)]
pub struct DraggedRows {
    pub rows: Vec<RowRef>,
    pub title: SharedString,
    pub kind: DragKind,
}

/// The drag preview that follows the pointer.
pub struct DragPreview {
    title: SharedString,
    count: usize,
}

impl DragPreview {
    pub(crate) fn new(title: SharedString, count: usize) -> Self {
        DragPreview { title, count }
    }
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.drag_border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_size(theme.font_size)
            // Drawn outside the root, which sets the font for everything else.
            .font_family(theme.font_family.clone())
            .opacity(0.92)
            .child(self.title.clone())
            .when(self.count > 1, |d| {
                d.child(
                    div()
                        .px_1()
                        .rounded(theme.radius)
                        .bg(theme.primary)
                        .text_color(theme.primary_foreground)
                        .child(format!("{}", self.count)),
                )
            })
    }
}

/// How rows of a list are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Density {
    /// A month's cell: one small line with the title alone, and a checkbox
    /// where the cell is wide enough for one (`checkbox`).
    Cell { checkbox: bool },
    /// A very narrow column: the checkbox and chips on a line of their own,
    /// the title wrapping under them.
    Tight,
    /// A narrow column: the title wraps (up to three lines) over the
    /// column's whole width, and the chips, in their short form, go on a
    /// line of their own under it.
    Compact,
    /// A column with room for the chips beside the title, which still
    /// wraps when it is long.
    Wide,
    /// One line: the title, then the chips (search, the detail's
    /// checklist).
    Full,
}

impl Density {
    /// Chips are in their short form: they compete with the title.
    fn short_chips(self) -> bool {
        matches!(self, Density::Tight | Density::Compact)
    }
}

/// The height of a row's first line (its title's line height), which the
/// checkbox and markers centre on.
pub const LINE_HEIGHT: f32 = 18.;
/// The most lines a plan title wraps to.
pub const TITLE_LINES: usize = 3;

impl Density {
    /// The density of a column of tasks `width` logical pixels wide.
    pub(crate) fn for_width(width: f32) -> Density {
        if width < 130. {
            Density::Tight
        } else if width < 380. {
            Density::Compact
        } else {
            Density::Wide
        }
    }

    /// The density of a month cell `width` logical pixels wide.
    pub(crate) fn cell(width: f32) -> Density {
        Density::Cell {
            checkbox: width >= 150.,
        }
    }
}

/// The height of a month cell's rows.
pub(crate) const CELL_ROW: f32 = 19.;

/// How a list's rows sit under its header.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Body {
    /// They take the height they need (the list is in a scrolling pane).
    #[default]
    Flow,
    /// They scroll under the header, in the scroll container of this name;
    /// the list is as high as its place allows.
    Scroll(String),
    /// Only this many fit; the rest are a "+N more".
    Limit(usize),
}

/// How [`MainView::render_list`] draws a list.
pub(crate) struct Style<'a> {
    pub(crate) header: Option<AnyElement>,
    /// Read-only rows after the list's own (a day's upcoming occurrences).
    pub(crate) upcoming: &'a [RowVm],
    pub(crate) density: Density,
    pub(crate) body: Body,
}

/// Every task list on screen, left to right.
pub(crate) fn task_lists(vm: &iwilldo_core::ViewModel) -> impl Iterator<Item = &ListVm> {
    vm.sources
        .lists
        .iter()
        .chain(&vm.sources.stash)
        .chain(&vm.plan.overdue)
        .chain(vm.plan.days.iter().map(|d| &d.list))
}

/// Where the open one-line editor acts, as a row shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditMark {
    /// A new row goes right above this one.
    NewAbove,
    /// A new row goes right below this one.
    NewBelow,
    /// This row is being renamed.
    Editing,
}

/// Whether some painted copy of `row` is the focused one.
pub(crate) fn focused_anywhere(vm: &iwilldo_core::ViewModel, row: &RowRef) -> bool {
    let in_lists = task_lists(vm)
        .chain(vm.detail.iter().map(|d| &d.checklist))
        .flat_map(|l| l.rows.iter().chain(&l.done))
        .chain(vm.plan.days.iter().flat_map(|d| &d.upcoming))
        .any(|r| r.row == *row && r.focused);
    in_lists
        || vm
            .sources
            .entries
            .iter()
            .any(|e| e.row == *row && e.focused)
}

/// A colour preset or `#rrggbb` for the current theme.
pub(crate) fn chip_color(color: Option<&str>, dark: bool) -> Option<Hsla> {
    color.and_then(|c| theme::preset(c, dark))
}

/// Inline-styled title text.
pub(crate) fn title_text(title: &str, code_bg: Hsla) -> StyledText {
    let (text, spans) = markdown::inline(title);
    let highlights = spans.into_iter().map(|(range, span)| {
        let style = match span {
            Span::Bold => HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
            Span::Italic => HighlightStyle {
                font_style: Some(gpui::FontStyle::Italic),
                ..Default::default()
            },
            Span::Code => HighlightStyle {
                background_color: Some(code_bg),
                ..Default::default()
            },
            Span::Strike => HighlightStyle {
                strikethrough: Some(gpui::StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
                ..Default::default()
            },
        };
        (range, style)
    });
    StyledText::new(text).with_highlights(highlights)
}

/// A member's chip: initials on the member's colour.
pub(crate) fn assignee_chip(chip: &ChipVm, dark: bool, cx: &gpui::App) -> impl IntoElement {
    let theme = cx.theme();
    let bg = chip_color(chip.color.as_deref(), dark).unwrap_or(theme.muted);
    div()
        .flex_none()
        .size(theme::em(16., cx))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_color(theme::readable_on(bg))
        .text_size(theme::em(10., cx))
        .font_weight(FontWeight::SEMIBOLD)
        .child(chip.short.clone())
}

/// A home chip ("🏠 Home › Week" with the project's colour), or just its
/// short form.
pub(crate) fn home_chip(chip: &ChipVm, compact: bool, dark: bool, cx: &gpui::App) -> AnyElement {
    let theme = cx.theme();
    let color = chip_color(chip.color.as_deref(), dark);
    // A project's emoji is a home's short form; initials alone ("I" for
    // the Inbox) read as a stray letter, even as a text caret (the review's
    // D14 "pointer"), so those homes keep the whole chip.
    let emoji = !chip.short.is_empty() && !chip.short.chars().any(char::is_alphanumeric);
    if compact && emoji {
        return div()
            .flex_none()
            .text_size(theme::em(12., cx))
            .text_color(color.unwrap_or(theme.muted_foreground))
            .child(chip.short.clone())
            .into_any_element();
    }
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px_1()
        .rounded(theme.radius)
        .border_1()
        .border_color(color.map_or(theme.border, |c| c.opacity(0.5)))
        .text_size(theme::em(12., cx))
        .text_color(theme.muted_foreground)
        .when_some(color, |d, c| {
            d.child(div().size(theme::em(6., cx)).rounded_full().bg(c))
        })
        .child(chip.label.clone())
        .into_any_element()
}

impl MainView {
    pub(crate) fn nature_color(&self, nature: NatureVm) -> Option<Hsla> {
        match nature {
            NatureVm::Red => Some(self.shades.must),
            NatureVm::Green => Some(self.shades.nice),
            NatureVm::Unknown => None,
        }
    }

    fn new_list_slot(&self, pane: Pane, list: &ListRef, accepts: bool, rows: usize) -> usize {
        let mut layout = self.layout.borrow_mut();
        layout.lists.push(ListBox {
            pane,
            list: list.clone(),
            bounds: Bounds::default(),
            rows: Vec::with_capacity(rows),
            accepts_drops: accepts,
            scrolls: Vec::new(),
            clip: None,
            hidden: 0,
            ghost: None,
        });
        layout.lists.len() - 1
    }

    /// A list: an optional header, its rows (todo rows or the placeholder,
    /// then `upcoming`, then done rows unless folded), the drop target of
    /// its pane.
    pub(crate) fn render_list(
        &self,
        pane: Pane,
        list: &ListVm,
        style: Style,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = cx.theme().clone();
        let Style {
            header,
            upcoming,
            density,
            body,
        } = style;
        let mut rows: Vec<&RowVm> = list.rows.iter().chain(upcoming).collect();
        let mut done: Vec<&RowVm> = if list.done_folded {
            Vec::new()
        } else {
            list.done.iter().collect()
        };
        let cell = matches!(density, Density::Cell { .. });
        // Quick add puts its task here: the task shows at its place, and
        // every other list recedes.
        let placing = self.vm.placing.as_ref().filter(|_| pane != Pane::Overlay);
        let placed = placing.filter(|_| pane == Pane::Sources && list.target);
        if placed.is_some() {
            rows.retain(|r| r.kind != RowKind::Placeholder);
        }
        // A day whose rows are all done or upcoming has a placeholder with
        // nothing to say: it only takes a line while it has the focus. The
        // day's whole area takes drops.
        rows.retain(|r| r.kind != RowKind::Placeholder || !r.title.is_empty() || r.focused);
        if cell && rows.len() > 1 {
            // "Nothing planned" over an upcoming occurrence would cost a
            // cell one of its few lines.
            rows.retain(|r| r.kind != RowKind::Placeholder || r.focused);
        }
        let mut hidden: Vec<&RowVm> = Vec::new();
        if let Body::Limit(limit) = body
            && rows.len() + done.len() > limit
        {
            // "+N more" takes a row's place.
            let keep = limit.saturating_sub(1);
            hidden = rows.split_off(keep.min(rows.len()));
            hidden.extend(done.split_off(keep.saturating_sub(rows.len()).min(done.len())));
        }
        let index = self.new_list_slot(
            pane,
            &list.list,
            list.accepts_drops,
            rows.len() + done.len(),
        );
        let hint_top = self.list_hint(&list.list, Edge::Top) && list.accepts_drops;
        let hint_end = self.list_hint(&list.list, Edge::Bottom) && list.accepts_drops;
        let children: Vec<AnyElement> = rows
            .iter()
            .map(|row| self.render_row(index, row, density, cx))
            .collect();
        // A month cell has no line to spare for the fold.
        let fold = (!list.done.is_empty() && !cell).then(|| self.render_done_fold(list, cx));
        let done_rows: Vec<AnyElement> = done
            .iter()
            .map(|row| self.render_row(index, row, density, cx))
            .collect();
        let more = hidden.first().map(|first| {
            self.layout.borrow_mut().lists[index].hidden = hidden.len();
            self.render_more(&list_key(&list.list), hidden.len(), first, cx)
        });
        let layout = Rc::clone(&self.layout);
        // A task being dragged can go to any day: every day says so, and
        // the one under the pointer is filled.
        let target =
            pane == Pane::Plan && list.accepts_drops && self.drag.kind == Some(DragKind::Tasks);
        let hovered = target && self.hovers(&list.list);
        let content: Vec<AnyElement> = hint_top
            .then(|| drop_line(theme.primary).into_any_element())
            .into_iter()
            .chain(children)
            .chain(more)
            .chain(placed.map(|p| self.placing_ghost(index, &p.title, cx)))
            .chain(hint_end.then(|| drop_line(theme.primary).into_any_element()))
            .chain(fold)
            .chain(done_rows)
            .collect();
        let content: Vec<AnyElement> = match body {
            Body::Flow | Body::Limit(_) => content,
            Body::Scroll(name) => {
                self.layout.borrow_mut().lists[index]
                    .scrolls
                    .push(name.clone());
                vec![self.scrolling(index, &name, content)]
            }
        };
        div()
            .id(sid(&["list", pane.name(), &list_key(&list.list)]))
            .relative()
            .flex()
            .flex_col()
            .min_h(self.em(ROW_HEIGHT))
            .when(!cell, |d| d.pb_1())
            .when(hovered, |d| d.bg(theme.drop_target))
            .when(placing.is_some() && placed.is_none(), |d| {
                d.opacity(RECEDED)
            })
            .when(placed.is_some(), |d| d.bg(theme.primary.opacity(0.07)))
            .when(placing.is_some(), |d| {
                let to = list.list.clone();
                d.cursor_pointer().on_click(cx.listener(
                    move |this, event: &ClickEvent, window, cx| {
                        // A row's click is its own.
                        if this.layout.borrow().on_row(index, event.position()) {
                            return;
                        }
                        window.focus(&this.panes_focus, cx);
                        this.send(Event::Nav(NavEvent::PlaceIn { list: to.clone() }));
                    },
                ))
            })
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
            .children(header)
            .children(content)
            .when(target, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset(px(2.))
                        .rounded(theme.radius)
                        .border_1()
                        .map(|d| {
                            if hovered {
                                d.border_color(theme.primary)
                            } else {
                                d.border_dashed().border_color(theme.primary.opacity(0.45))
                            }
                        }),
                )
            })
            .when(placed.is_some(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset(px(1.))
                        .rounded(theme.radius)
                        .border_2()
                        .border_color(theme.primary),
                )
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedRows>, _, cx| {
                    this.on_drag_move(index, event, cx);
                }),
            )
            .on_drop(cx.listener(move |this, drag: &DraggedRows, window, cx| {
                this.on_drop(index, drag, window.mouse_position(), cx);
            }))
    }

    /// Rows that scroll under their list's header.
    fn scrolling(&self, index: usize, name: &str, content: Vec<AnyElement>) -> AnyElement {
        let layout = Rc::clone(&self.layout);
        let handle = self.scroll(name);
        div()
            .relative()
            .flex_auto()
            .min_h_0()
            .flex()
            .flex_col()
            // Outer containers scroll only once this one is at its end.
            .on_scroll(move |_, _, cx| {
                let (y, max) = (handle.offset().y, handle.max_offset().y);
                if px(0.) > y && y > -max {
                    cx.stop_propagation();
                }
            })
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(slot) = layout.borrow_mut().lists.get_mut(index) {
                            slot.clip = Some(bounds);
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
                    .id(sid(&["scroll", name]))
                    .flex_auto()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll(name))
                    .children(content),
            )
            .into_any_element()
    }

    /// A month cell's "+N more": focuses the first row it stands for, and
    /// the focused cell scrolls.
    fn render_more(
        &self,
        list: &str,
        count: usize,
        first: &RowVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let row = first.row.clone();
        let name = format!("more:{list}");
        self.tracked(
            false,
            name.clone(),
            div()
                .id(SharedString::from(name))
                .h(self.em(CELL_ROW))
                .flex()
                .items_center()
                .px(px(6.))
                .rounded(theme.radius)
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                .cursor_pointer()
                .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                .child(format!("+{count} more"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.panes_focus, cx);
                    this.send(Event::Pointer(PointerEvent::Click {
                        row: row.clone(),
                        modifiers: Modifiers::default(),
                    }));
                })),
        )
        .into_any_element()
    }

    /// Whether a drop would land in `list` now.
    pub(crate) fn hovers(&self, list: &ListRef) -> bool {
        match &self.drag.hint {
            Some(DropAt::Row { row, .. }) => row.list == *list,
            Some(DropAt::List { list: l, .. }) => l == list,
            _ => false,
        }
    }

    /// Whether `at` is where list `index` shows: inside every container it
    /// scrolls in, not over what those cut off.
    fn shows_at(&self, index: usize, at: Point<Pixels>) -> bool {
        let layout = self.layout.borrow();
        let Some(list) = layout.lists.get(index) else {
            return false;
        };
        list.scrolls.iter().all(|name| {
            // A list's own rows scroll under its header, which shows.
            list.bounds.contains(&at) && list.clip.is_some() && list.scrolls.first() == Some(name)
                || self.scroll(name).bounds().contains(&at)
        })
    }

    fn list_hint(&self, list: &ListRef, edge: Edge) -> bool {
        matches!(&self.drag.hint, Some(DropAt::List { list: l, edge: e }) if l == list && *e == edge)
    }

    /// "Done (3)" under a section's rows: folds them (`ToggleExpanded`
    /// with the section's id).
    fn render_done_fold(&self, list: &ListVm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let label = format!("Done · {}", list.done.len());
        let ListRef::Section { id } = &list.list else {
            return div()
                .px(px(8.))
                .pt_1()
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                .child(label)
                .into_any_element();
        };
        let id = id.clone();
        let name = format!("fold:{id}");
        self.tracked(
            false,
            name.clone(),
            div()
                .id(SharedString::from(name))
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .pt_1()
                .cursor_pointer()
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                .child(
                    Icon::new(if list.done_folded {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .xsmall(),
                )
                .child(label)
                .on_click(cx.listener(move |this, _, _, _| {
                    this.send(Event::Pointer(PointerEvent::ToggleExpanded {
                        id: id.clone(),
                    }));
                })),
        )
        .into_any_element()
    }

    /// The rows a drag of `row` carries: the selection, if `row` is in it.
    pub(crate) fn dragged(&self, row: &RowVm, title: &str) -> DraggedRows {
        let kind = match &row.row.item {
            ItemRef::Folder { .. } | ItemRef::Project { .. } => DragKind::Tree,
            ItemRef::ChecklistItem { .. } => DragKind::Checklist,
            _ => DragKind::Tasks,
        };
        let mut rows: Vec<RowRef> = Vec::new();
        if row.selected {
            for r in task_lists(&self.vm).flat_map(|l| l.rows.iter().chain(&l.done)) {
                if r.selected && !rows.contains(&r.row) {
                    rows.push(r.row.clone());
                }
            }
        }
        if rows.is_empty() {
            rows.push(row.row.clone());
        }
        DraggedRows {
            rows,
            title: title.to_owned().into(),
            kind,
        }
    }

    pub(crate) fn on_drag_move(
        &mut self,
        index: usize,
        event: &DragMoveEvent<DraggedRows>,
        cx: &mut Context<Self>,
    ) {
        let kind = event.drag(cx).kind;
        let inside = event.bounds.contains(&event.event.position)
            && self.shows_at(index, event.event.position);
        let hint = inside
            .then(|| {
                let layout = self.layout.borrow();
                // A list's header or end shows an indicator only where the
                // core accepts drops (`ListVm.accepts_drops`); the drop is
                // sent either way, and the core decides.
                let accepts = layout.lists.get(index).is_some_and(|l| l.accepts_drops);
                layout
                    .drop_at(index, event.event.position)
                    .filter(|at| accepts || matches!(at, DropAt::Row { .. }))
            })
            .flatten();
        let ours = self.drag.hint.as_ref().is_some_and(|h| {
            let layout = self.layout.borrow();
            layout.lists.get(index).is_some_and(|l| match h {
                DropAt::Row { row, .. } => l.rows.iter().any(|r| &r.row == row),
                DropAt::List { list, .. } => &l.list == list,
                DropAt::Project { .. } => false,
            })
        });
        if self.drag.kind != Some(kind) {
            self.drag.kind = Some(kind);
            cx.notify();
        }
        if hint.is_some() && self.drag.hint != hint {
            self.drag.hint = hint;
            cx.notify();
        } else if hint.is_none() && ours {
            self.drag.hint = None;
            cx.notify();
        }
    }

    pub(crate) fn on_drop(
        &mut self,
        index: usize,
        drag: &DraggedRows,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.drag = DragState::default();
        let target = self.layout.borrow().drop_at(index, at);
        if let Some(at) = target {
            self.send(Event::Pointer(PointerEvent::Drop {
                rows: drag.rows.clone(),
                at,
            }));
        }
        cx.notify();
    }

    /// One row of a list (`list` is its slot in the layout).
    pub(crate) fn render_row(
        &self,
        list: usize,
        row: &RowVm,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let shades = self.shades;
        let dark = self.vm.theme.dark;
        let cell = matches!(density, Density::Cell { .. });
        let slot = self.push_row(list, row);
        let hint = match &self.drag.hint {
            Some(DropAt::Row { row: r, edge }) if *r == row.row => Some(*edge),
            _ => None,
        };
        let is_task = matches!(row.kind, RowKind::Task | RowKind::ChecklistItem);
        let placeholder = row.kind == RowKind::Placeholder;
        let mark = self.edit_mark(&row.row, row.focused);
        let editing = mark == Some(EditMark::Editing);
        let title_str = if editing {
            // A rename shows what is typed, in place.
            self.typed(cx)
        } else if placeholder && matches!(density, Density::Cell { .. }) && !row.focused {
            // Thirty empty days needn't all say so.
            String::new()
        } else {
            row.title.clone()
        };
        let muted = theme.muted_foreground;
        let mut meta: Vec<AnyElement> = Vec::new();
        // A template's ↻ is its leading marker; other recurring rows (the
        // instances and upcoming occurrences) carry it with the chips.
        if row.recurring && row.kind != RowKind::Template {
            meta.push(meta_icon(IconName::RefreshCw, muted, self.em(12.)));
        }
        if row.has_description {
            meta.push(meta_icon(IconName::FileText, muted, self.em(12.)));
        }
        if row.stashed && !matches!(row.row.list, ListRef::Stash) {
            meta.push(meta_icon(IconName::GalleryVerticalEnd, muted, self.em(12.)));
        }
        if let Some(checklist) = &row.checklist {
            meta.push(meta_text(checklist.clone(), muted, self.em(12.)));
        }
        // A plan day doesn't repeat its own date.
        if let Some(day) = row
            .day
            .as_ref()
            .filter(|_| !matches!(row.row.list, ListRef::Day { .. }))
        {
            let overdue = day.starts_with("overdue");
            meta.push(meta_text(
                day.clone(),
                if overdue { self.shades.must } else { muted },
                self.em(12.),
            ));
        }
        if let Some(home) = &row.home {
            meta.push(home_chip(home, density.short_chips(), dark, cx));
        }
        if let Some(chip) = &row.assignee {
            meta.push(assignee_chip(chip, dark, cx).into_any_element());
        }
        let nature = self.nature_color(row.nature);
        let click_row = row.row.clone();
        let menu_row = row.row.clone();
        let menu_selected = row.selected;
        let toggle_row = row.row.clone();
        let layout_toggle = Rc::clone(&self.layout);
        let layout_row = Rc::clone(&self.layout);
        let title_color = if row.done || placeholder || row.kind == RowKind::Upcoming {
            muted
        } else {
            theme.foreground
        };
        // The checkbox and markers sit on the title's first line.
        let lead = |child: AnyElement| {
            div()
                .flex_none()
                .h(self.em(LINE_HEIGHT))
                .flex()
                .items_center()
                .child(child)
                .into_any_element()
        };
        let mut markers: Vec<AnyElement> = Vec::new();
        if is_task && density != (Density::Cell { checkbox: false }) {
            markers.push(lead(
                div()
                    .id(sid(&["toggle", &item_key(&row.row.item)]))
                    .relative()
                    .size(self.em(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if row.done { theme.primary } else { muted })
                    .when(row.done, |d| {
                        d.bg(theme.primary).child(
                            Icon::new(IconName::Check)
                                .size(self.em(10.))
                                .text_color(theme.primary_foreground),
                        )
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Some(r) = layout_toggle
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
                        this.send(Event::Pointer(PointerEvent::ToggleDone {
                            row: toggle_row.clone(),
                        }));
                    }))
                    .into_any_element(),
            ));
        }
        if row.kind == RowKind::Template {
            markers.push(lead(
                Icon::new(IconName::RefreshCw)
                    .size(self.em(12.))
                    .text_color(muted)
                    .into_any_element(),
            ));
        }
        if let Some(color) = nature {
            markers.push(lead(
                div()
                    .size(self.em(7.))
                    .flex_none()
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
            ));
        }
        let title = div()
            .min_w_0()
            .text_color(title_color)
            .when(row.done, |d| d.line_through())
            .when(row.kind == RowKind::Upcoming, |d| d.italic())
            .child(title_text(&title_str, shades.window.opacity(0.6)));
        let chips = |meta: Vec<AnyElement>| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(5.))
                .min_h(self.em(16.))
                .children(meta)
        };
        // Full: one line, the chips after the title. Compact: the title
        // wraps beside the markers, the chips under it. Tight (a column too
        // narrow for words beside the checkbox): the markers and chips on
        // a line of their own, the title under them over the whole width.
        let body: Vec<AnyElement> = match density {
            Density::Full => {
                let mut body = markers;
                body.push(title.flex_1().truncate().into_any_element());
                body.extend(meta);
                body
            }
            Density::Cell { .. } => {
                let mut body = markers;
                body.push(title.flex_1().truncate().into_any_element());
                body
            }
            Density::Wide => {
                let mut body = markers;
                body.push(
                    title
                        .flex_1()
                        .line_height(self.em(LINE_HEIGHT))
                        .line_clamp(TITLE_LINES)
                        .text_ellipsis()
                        .into_any_element(),
                );
                if !meta.is_empty() {
                    body.push(
                        div()
                            .flex_none()
                            .h(self.em(LINE_HEIGHT))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .children(meta)
                            .into_any_element(),
                    );
                }
                body
            }
            Density::Compact => {
                let mut body = markers;
                body.push(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            title
                                .w_full()
                                .line_height(self.em(LINE_HEIGHT))
                                .line_clamp(TITLE_LINES)
                                .text_ellipsis(),
                        )
                        .when(!meta.is_empty(), |d| d.child(chips(meta)))
                        .into_any_element(),
                );
                body
            }
            Density::Tight => {
                let head = (!markers.is_empty() || !meta.is_empty()).then(|| {
                    div()
                        .flex()
                        .items_start()
                        .gap(px(4.))
                        .children(markers)
                        .child(
                            chips(meta)
                                .flex_1()
                                .min_w_0()
                                .min_h(self.em(LINE_HEIGHT))
                                .justify_end(),
                        )
                });
                vec![
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .children(head)
                        .child(
                            title
                                .w_full()
                                .line_height(self.em(LINE_HEIGHT))
                                .line_clamp(TITLE_LINES)
                                .text_ellipsis(),
                        )
                        .into_any_element(),
                ]
            }
        };
        let element = div()
            .id(sid(&["row", &item_key(&row.row.item)]))
            .relative()
            .flex_none()
            .flex()
            .gap(px(6.))
            .map(|d| match density {
                Density::Full => d.px(px(8.)).h(self.em(ROW_HEIGHT + 4.)).items_center(),
                Density::Cell { .. } => d
                    .px(px(4.))
                    .gap(px(4.))
                    .h(self.em(CELL_ROW - 2.))
                    .text_size(self.em(12.))
                    .items_center(),
                Density::Wide | Density::Compact => d.px(px(8.)).py(px(4.)).items_start(),
                Density::Tight => d.px(px(5.)).py(px(4.)).items_start(),
            })
            .rounded(if cell { px(3.) } else { theme.radius })
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .when(!placeholder, |d| d.bg(shades.card))
            .when(row.selected, |d| d.bg(shades.card_selected))
            .when(row.focused, |d| {
                d.border_color(shades.accent)
                    .when_some(shades.card_focused.filter(|_| !row.selected), |d, bg| {
                        d.bg(bg)
                    })
            })
            .when(editing, |d| {
                d.bg(shades.card_selected).border_color(shades.accent)
            })
            .when(row.cut, |d| d.opacity(0.45))
            .when(!row.selected && !placeholder && !editing, |d| {
                d.hover(|s| s.bg(shades.card_hover))
            })
            .children(body)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                window.focus(&this.panes_focus, cx);
                let row = click_row.clone();
                if event.click_count() >= 2 {
                    this.send(Event::Pointer(PointerEvent::Activate { row }));
                    return;
                }
                let m = event.modifiers();
                this.send(Event::Pointer(PointerEvent::Click {
                    row,
                    modifiers: Modifiers {
                        range: m.shift,
                        toggle: m.control || m.platform,
                    },
                }));
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.panes_focus, cx);
                    this.context_menu(&menu_row, menu_selected);
                }),
            );
        let element = if row.draggable {
            let drag = self.dragged(row, &title_str);
            element
                .on_drag(drag, |drag, _offset, _window, cx| {
                    cx.new(|_| DragPreview::new(drag.title.clone(), drag.rows.len()))
                })
                .into_any_element()
        } else {
            element.into_any_element()
        };
        let block = div()
            .relative()
            .flex_none()
            .map(|d| {
                if cell {
                    d.px(px(2.)).py(px(1.))
                } else {
                    d.px(px(4.)).py(BLOCK_GAP)
                }
            })
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(r) = layout_row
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
            .child(element);
        div()
            .flex()
            .flex_col()
            .when(hint == Some(Edge::Top), |d| {
                d.child(drop_line(theme.primary))
            })
            .when(mark == Some(EditMark::NewAbove), |d| {
                d.child(self.ghost_row(px(0.), cx))
            })
            .child(block)
            .when(mark == Some(EditMark::NewBelow), |d| {
                d.child(self.ghost_row(px(0.), cx))
            })
            .when(hint == Some(Edge::Bottom), |d| {
                d.child(drop_line(theme.primary))
            })
            .into_any_element()
    }

    /// Where the open one-line editor (in the text line) acts, as a mark on
    /// `row`: a new row's ghost above or below it (`EditingVm.above`), or
    /// the row itself being edited. One copy of the row carries it: the
    /// focused one, else the first painted.
    pub(crate) fn edit_mark(&self, row: &RowRef, focused: bool) -> Option<EditMark> {
        let editing = self.vm.editing.as_ref()?;
        if editing.row != *row
            || !(focused || (!self.edit_anchor_focused && !self.edit_mark_drawn.get()))
        {
            return None;
        }
        let mark = match editing.kind {
            EditKind::NewTask
            | EditKind::NewChecklistItem
            | EditKind::NewProject
            | EditKind::NewFolder
            | EditKind::NewSection => {
                if editing.above {
                    EditMark::NewAbove
                } else {
                    EditMark::NewBelow
                }
            }
            EditKind::Title | EditKind::ChecklistItem | EditKind::TreeTitle => EditMark::Editing,
            EditKind::Description | EditKind::Capture => return None,
        };
        self.edit_mark_drawn.set(true);
        Some(mark)
    }

    /// The text typed in the line (what a mark shows).
    pub(crate) fn typed(&self, cx: &gpui::App) -> String {
        self.line.read(cx).value().to_string()
    }

    /// A new row's ghost where the editor will put it: what is typed, or
    /// what is being made ("New task").
    pub(crate) fn ghost_row(&self, indent: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let text = self.typed(cx);
        let label = self
            .vm
            .editing
            .as_ref()
            .map_or("", |e| super::chrome::editor_label(e.kind));
        self.tracked(false, "edit:ghost", self.ghost(&text, label, indent, cx))
            .into_any_element()
    }

    /// The task quick add is placing, at the end of the list it would go to.
    fn placing_ghost(&self, index: usize, title: &str, cx: &mut Context<Self>) -> AnyElement {
        let layout = Rc::clone(&self.layout);
        self.tracked(
            false,
            "placing:ghost",
            self.ghost(title, "", px(0.), cx).child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(slot) = layout.borrow_mut().lists.get_mut(index) {
                            slot.ghost = Some(bounds);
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
        .into_any_element()
    }

    /// A block for a task that isn't there yet: `text`, or `label` where
    /// nothing is typed.
    fn ghost(&self, text: &str, label: &str, indent: Pixels, cx: &mut Context<Self>) -> gpui::Div {
        let theme = cx.theme().clone();
        div()
            .relative()
            .h(self.em(ROW_HEIGHT + 4.))
            .mx(px(4.))
            .my(BLOCK_GAP)
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(8.) + indent)
            .pr(px(8.))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.primary)
            .bg(self.shades.card)
            .child(
                Icon::new(IconName::Plus)
                    .size(self.em(12.))
                    .text_color(theme.primary),
            )
            .child(div().flex_1().min_w_0().truncate().map(|d| {
                if text.is_empty() {
                    d.italic()
                        .text_color(theme.muted_foreground)
                        .child(label.to_owned())
                } else {
                    d.child(text.to_owned())
                }
            }))
    }

    /// A right-click on a row: the core's action menu, as a desktop's
    /// context menu works. On a row of the selection it is the selection's
    /// menu (as a drag of a selected row carries the selection, core.md
    /// §Pointer gestures); any other row is clicked first (focused, the
    /// selection cleared), then the menu opens for it.
    ///
    /// (`PointerEvent::Run { row, ActionMenu }` would keep the focus, but
    /// the menu's command entries then run on the focus, not on the row
    /// the menu was opened for: a request to the core in docs/desktop.md.)
    pub(crate) fn context_menu(&self, row: &RowRef, selected: bool) {
        if !(selected && self.vm.selection.count > 0) {
            self.send(Event::Pointer(PointerEvent::Click {
                row: row.clone(),
                modifiers: Modifiers::default(),
            }));
        }
        self.command(iwilldo_core::CommandId::ActionMenu);
    }

    /// Records a row in its list's layout slot; returns its index there.
    pub(crate) fn push_row(&self, list: usize, row: &RowVm) -> usize {
        let mut layout = self.layout.borrow_mut();
        let rows = &mut layout.lists[list].rows;
        rows.push(RowBox {
            row: row.row.clone(),
            title: row.title.clone(),
            bounds: Bounds::default(),
            toggle: None,
            chevron: None,
            focused: row.focused,
            target: false,
        });
        rows.len() - 1
    }

    /// A list slot for rows drawn outside `render_list` (the tree).
    pub(crate) fn list_slot(&self, pane: Pane, list: &ListRef, accepts: bool) -> usize {
        self.new_list_slot(pane, list, accepts, 0)
    }
}

fn meta_icon(icon: IconName, color: Hsla, size: Pixels) -> AnyElement {
    Icon::new(icon)
        .size(size)
        .text_color(color)
        .flex_none()
        .into_any_element()
}

fn meta_text(text: String, color: Hsla, size: Pixels) -> AnyElement {
    div()
        .flex_none()
        .text_size(size)
        .text_color(color)
        .child(text)
        .into_any_element()
}

pub(crate) fn drop_line(color: Hsla) -> impl IntoElement {
    div().h(px(2.)).mx_1().flex_none().rounded_full().bg(color)
}
