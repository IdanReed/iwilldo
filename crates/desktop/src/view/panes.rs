//! The panes (docs/layout.md): the left side (the tree, the selected
//! source's lists, the stash column), the plan beside or below it
//! ([`super::plan`], [`super::split`]), and the detail of the focused task.

use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, ClickEvent, Context, DragMoveEvent, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    text::TextView,
};
use iwilldo_core::{
    CommandId, Event,
    event::{DropAt, Edge, Flow, ListRef, Modifiers, PaneId, PointerEvent, Source},
    view_model::{ListVm, Phase, RowKind, SourceEntryVm},
};

use super::{
    MainView,
    rows::{
        Body, Density, DragKind, DragPreview, DraggedRows, ROW_HEIGHT, Style, assignee_chip,
        chip_color, drop_line,
    },
    sid,
    split::HALF,
};
use crate::{
    geometry::Geometry,
    layout::{Pane, item_key},
};

impl MainView {
    /// The area under the top bar: the panes, an overlay, or the welcome
    /// and loading screens.
    pub(crate) fn render_body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let vm = &self.vm;
        match (vm.phase, &vm.overlay) {
            (Phase::Loading, _) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child("Loading…")
                .into_any_element(),
            (Phase::Welcome, _) => self.render_welcome(cx),
            (Phase::Ready, Some(overlay)) => self.render_overlay(overlay, window, cx),
            (Phase::Ready, None) if vm.space.is_none() => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child("Waiting for the first sync…")
                .into_any_element(),
            (Phase::Ready, None) => div()
                .flex_1()
                .min_w_0()
                .relative()
                .flex()
                .child(self.render_split(window, cx))
                .children(self.render_detail(self.geometry(window).detail, cx))
                .children(self.edge_shield())
                .into_any_element(),
        }
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(welcome) = self.vm.welcome.clone() else {
            return div().flex_1().into_any_element();
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_size(self.em(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(welcome.title),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(welcome.message),
            )
            .child(
                self.tracked(
                    false,
                    "sign-in",
                    Button::new("sign-in")
                        .primary()
                        .label(welcome.sign_in)
                        .on_click(cx.listener(|this, _, _, _| {
                            this.send(Event::Settings(iwilldo_core::event::SettingsEvent::SignIn));
                        })),
                ),
            )
            // The sync label ("Sign in to sync") is in the status bar; under
            // the button it said the subtitle a third time (review D20).
            .into_any_element()
    }

    // ───────────────────────────── the left side ─────────────────────────────

    /// The tree, the selected source's lists (one column of them beside
    /// the plan, a column each above it) and the stash column.
    pub(crate) fn render_sources(&self, geometry: &Geometry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let start = self.lists_painted();
        let entries = self.render_entries(cx);
        self.mark_scroll(start, "sources-tree");
        let tree = div()
            .id("sources-tree")
            .flex_none()
            .w(px(geometry.tree))
            .h_full()
            .p_1()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .track_scroll(&self.scroll("sources-tree"))
            .child(entries);
        let lists = match self.vm.layout.sources_flow {
            Flow::Across => self.source_columns(geometry, cx),
            Flow::Down => self.source_stack(geometry, cx),
        };
        let stash = self
            .vm
            .sources
            .stash
            .as_ref()
            .map(|list| self.stash_column(list, geometry.stash, cx));
        div()
            .id("sources")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .child(tree)
            .child(lists)
            .when(stash.is_some(), |d| {
                d.child(
                    self.render_edge(PaneId::Stash, 0, cx)
                        .top_0()
                        .left(px(geometry.tree + geometry.lists) - HALF),
                )
            })
            .children(stash)
            .child(
                self.render_edge(PaneId::Tree, 0, cx)
                    .top_0()
                    .left(px(geometry.tree) - HALF),
            )
            .into_any_element()
    }

    /// The lists one above the other, in one scrolling column.
    fn source_stack(&self, geometry: &Geometry, cx: &mut Context<Self>) -> AnyElement {
        let density = self.density(geometry.lists);
        let start = self.lists_painted();
        let count = self.vm.sources.lists.len();
        let lists: Vec<AnyElement> = self
            .vm
            .sources
            .lists
            .iter()
            .enumerate()
            .map(|(i, list)| {
                let header = self.list_header(&list.title, &list.subtitle, cx);
                self.render_list(
                    Pane::Sources,
                    list,
                    Style {
                        header: Some(header),
                        upcoming: &[],
                        density,
                        body: Body::Flow,
                    },
                    cx,
                )
                .flex_shrink_0()
                .when(i > 0, |d| d.mt_2())
                // What is below the last list is its end, to drop on.
                .when(i + 1 == count, |d| d.flex_grow_1())
                .into_any_element()
            })
            .collect();
        self.mark_scroll(start, "sources-lists");
        div()
            .id("sources-lists")
            .flex_1()
            .min_w_0()
            .h_full()
            .p_1()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll("sources-lists"))
            .bg(self.shades.lists)
            .children(lists)
            .into_any_element()
    }

    /// Each list in a column of its own, in a row that scrolls sideways
    /// when they don't fit.
    fn source_columns(&self, geometry: &Geometry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let density = self.density(geometry.column);
        let start = self.lists_painted();
        let count = self.vm.sources.lists.len();
        let all = geometry.column * count as f32;
        let fills = all + 1. > geometry.lists;
        let columns: Vec<AnyElement> = self
            .vm
            .sources
            .lists
            .iter()
            .enumerate()
            .map(|(i, list)| {
                let header = self.list_header(&list.title, &list.subtitle, cx);
                self.render_list(
                    Pane::Sources,
                    list,
                    Style {
                        header: Some(header),
                        upcoming: &[],
                        density,
                        body: Body::Scroll(format!(
                            "column:{}",
                            crate::layout::list_key(&list.list)
                        )),
                    },
                    cx,
                )
                .flex_none()
                .w(px(geometry.column))
                .h_full()
                .p_1()
                .when(!fills || i + 1 < count, |d| {
                    d.border_r_1().border_color(theme.border)
                })
                .into_any_element()
            })
            .collect();
        self.mark_scroll(start, "sources-lists");
        // The edges between the columns, and the last one's where something
        // is left beside it.
        let edges = if fills {
            count.saturating_sub(1)
        } else {
            count
        };
        let edges: Vec<gpui::Div> = (0..edges)
            .map(|i| {
                self.render_edge(PaneId::Section, i, cx)
                    .top_0()
                    .left(px(geometry.column * (i + 1) as f32) - HALF)
            })
            .collect();
        div()
            .id("sources-lists")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            // The wheel scrolls a column; sideways it scrolls the row.
            .map(|mut d| {
                d.style().restrict_scroll_to_axis = Some(true);
                d
            })
            .track_scroll(&self.scroll("sources-lists"))
            .bg(self.shades.lists)
            .child(
                div()
                    .relative()
                    .h_full()
                    .w(px(all))
                    .flex()
                    .children(columns)
                    .children(edges),
            )
            .into_any_element()
    }

    /// The stash beside whatever is selected.
    fn stash_column(&self, list: &ListVm, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let close = self.command_button(
            "close-stash",
            Some(Icon::new(IconName::Close)),
            None,
            CommandId::ToggleStash,
            "Close the stash",
            cx,
        );
        let header = self.list_header_with(&list.title, &list.subtitle, Some(close), cx);
        self.render_list(
            Pane::Sources,
            list,
            Style {
                header: Some(header),
                upcoming: &[],
                density: self.density(width),
                body: Body::Scroll("stash".into()),
            },
            cx,
        )
        .flex_none()
        .w(px(width))
        .h_full()
        .p_1()
        .bg(self.shades.tree)
        .border_l_1()
        .border_color(theme.border)
        .into_any_element()
    }

    pub(crate) fn list_header(
        &self,
        title: &str,
        subtitle: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.list_header_with(title, subtitle, None, cx)
    }

    /// A list's header: its title, its subtitle, and an optional button
    /// after them.
    pub(crate) fn list_header_with(
        &self,
        title: &str,
        subtitle: &str,
        action: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px(px(6.))
            .h(self.em(ROW_HEIGHT))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(self.em(12.))
                            .text_color(theme.muted_foreground)
                            .child(subtitle.to_owned()),
                    ),
            )
            .children(action)
            .into_any_element()
    }

    /// Inbox, Stash and the project tree: one list (`ListRef::Tree`)
    /// whose rows select sources, take dropped tasks, and are dragged to
    /// reorder and nest projects and folders.
    fn render_entries(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let index = self.list_slot(Pane::Sources, &ListRef::Tree, true);
        let entries = self.vm.sources.entries.clone();
        let children: Vec<AnyElement> = entries
            .iter()
            .map(|entry| self.render_entry(index, entry, cx))
            .collect();
        let layout = Rc::clone(&self.layout);
        let hint_end = matches!(
            &self.drag.hint,
            Some(DropAt::List {
                list: ListRef::Tree,
                edge: Edge::Bottom
            })
        ) && self.drag.kind == Some(DragKind::Tree);
        div()
            .id("entries")
            .relative()
            .flex()
            .flex_col()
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
            .children(self.tree_footer(&entries, cx))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedRows>, _, cx| {
                    this.on_drag_move(index, event, cx);
                }),
            )
            .on_drop(cx.listener(move |this, drag: &DraggedRows, window, cx| {
                this.on_drop(index, drag, window.mouse_position(), cx);
            }))
            .into_any_element()
    }

    /// Under the tree: "+ New project" (the core's `NewBelow` on the Inbox
    /// entry, which makes a top-level project, as `o` there does), and on a
    /// first run a line saying there are none yet. Folders and the rest are
    /// in each entry's menu (a right-click).
    fn tree_footer(&self, entries: &[SourceEntryVm], cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let inbox = entries
            .iter()
            .find(|e| e.source == Some(Source::Inbox))?
            .row
            .clone();
        let empty = !entries
            .iter()
            .any(|e| matches!(e.source, None | Some(Source::Project { .. })));
        let button = self.tracked(
            false,
            "tree:new-project",
            div()
                .id("tree-new-project")
                .h(self.em(ROW_HEIGHT))
                .flex()
                .items_center()
                .gap(px(6.))
                // The icon and title line up with the entries' (a top-level
                // entry: its padding, then a chevron's width).
                .pl(self.em(4. + 14. + 6.))
                .pr(px(6.))
                .rounded(theme.radius)
                .cursor_pointer()
                .text_color(theme.muted_foreground)
                // No place for quick add's task.
                .when(self.vm.placing.is_some(), |d| {
                    d.opacity(super::rows::RECEDED)
                })
                .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                .child(
                    div()
                        .flex_none()
                        .w(self.em(16.))
                        .flex()
                        .justify_center()
                        .child(Icon::new(IconName::Plus).size(self.em(14.))),
                )
                .child("New project")
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.panes_focus, cx);
                    this.send(Event::Pointer(PointerEvent::Run {
                        row: inbox.clone(),
                        command: CommandId::NewBelow,
                    }));
                })),
        );
        Some(
            div()
                .flex()
                .flex_col()
                .when(empty, |d| {
                    d.child(
                        div()
                            .pl(self.em(4. + 14. + 6. + 16. + 6.))
                            .pt_2()
                            .pb_1()
                            .text_size(self.em(12.))
                            .text_color(theme.muted_foreground)
                            .child("No projects yet"),
                    )
                })
                .child(button)
                .into_any_element(),
        )
    }

    fn render_entry(
        &self,
        list: usize,
        entry: &SourceEntryVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let as_row = iwilldo_core::view_model::RowVm {
            row: entry.row.clone(),
            title: entry.title.clone(),
            kind: RowKind::Task,
            done: false,
            nature: iwilldo_core::view_model::NatureVm::Unknown,
            assignee: None,
            home: None,
            day: None,
            stashed: false,
            recurring: false,
            has_description: false,
            checklist: None,
            focused: entry.focused,
            selected: entry.selected,
            cut: false,
            draggable: false,
        };
        let slot = self.push_row(list, &as_row);
        // Quick add's cursor is on the entry; the others recede while it is
        // in a list.
        let placing = self.vm.placing.is_some();
        let placed = placing && entry.target;
        if placed && let Some(l) = self.layout.borrow_mut().lists.get_mut(list) {
            l.rows[slot].target = true;
        }
        let recedes = placing && !self.vm.sources.entries.iter().any(|e| e.target);
        let mark = self.edit_mark(&entry.row, entry.focused);
        // A ghost lines its icon up with the entry's.
        let indent = self.em(14. * entry.depth as f32 + 14. + 4.);
        let editing = mark == Some(super::rows::EditMark::Editing);
        let title = if editing {
            self.typed(cx)
        } else {
            entry.title.clone()
        };
        let hint = match &self.drag.hint {
            Some(DropAt::Row { row, edge }) if *row == entry.row => Some(*edge),
            _ => None,
        };
        // Tasks land on the entry as a whole; tree nodes go between rows.
        let target = hint.is_some() && self.drag.kind == Some(DragKind::Tasks);
        let line = hint.filter(|_| self.drag.kind == Some(DragKind::Tree));
        let color = chip_color(entry.color.as_deref(), dark);
        let icon: AnyElement = match (&entry.source, entry.icon.as_str()) {
            (_, icon) if !icon.is_empty() => div()
                .flex_none()
                .w(self.em(16.))
                .child(icon.to_owned())
                .into_any_element(),
            (Some(Source::Inbox), _) => self.entry_icon(IconName::Inbox, theme.muted_foreground),
            (Some(Source::Stash), _) => {
                self.entry_icon(IconName::GalleryVerticalEnd, theme.muted_foreground)
            }
            (None, _) => self.entry_icon(
                if entry.expanded {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                },
                color.unwrap_or(theme.muted_foreground),
            ),
            (Some(Source::Project { .. }), _) => div()
                .flex_none()
                .w(self.em(16.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .size(self.em(8.))
                        .rounded_full()
                        .bg(color.unwrap_or(theme.muted_foreground)),
                )
                .into_any_element(),
        };
        let chevron_id = match &entry.row.item {
            iwilldo_core::event::ItemRef::Folder { id }
            | iwilldo_core::event::ItemRef::Project { id }
                if entry.is_folder || entry.has_children =>
            {
                Some(id.clone())
            }
            _ => None,
        };
        let layout_row = Rc::clone(&self.layout);
        let layout_chevron = Rc::clone(&self.layout);
        let click_row = entry.row.clone();
        let menu_row = entry.row.clone();
        let element = div()
            .id(sid(&["entry", &item_key(&entry.row.item)]))
            .relative()
            .h(self.em(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(self.em(4. + 14. * entry.depth as f32))
            .pr(px(6.))
            .rounded(theme.radius)
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .when(entry.selected, |d| {
                d.bg(theme.sidebar_accent)
                    .text_color(theme.sidebar_accent_foreground)
            })
            .when(entry.focused, |d| d.border_color(theme.list_active_border))
            .when(editing, |d| {
                d.bg(theme.primary.opacity(0.08))
                    .border_color(theme.primary)
            })
            .when(target, |d| {
                d.bg(theme.drop_target).border_color(theme.drag_border)
            })
            .when(recedes, |d| d.opacity(super::rows::RECEDED))
            .when(placed, |d| {
                d.bg(theme.primary.opacity(0.2))
                    .border_2()
                    .border_color(theme.primary)
            })
            .when(!entry.selected && !target, |d| {
                d.hover(|s| s.bg(theme.list_hover))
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
            .child(match chevron_id {
                Some(id) => div()
                    .id(sid(&["chevron", &item_key(&entry.row.item)]))
                    .relative()
                    .flex_none()
                    .size(self.em(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(if entry.expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(self.em(12.))
                        .text_color(theme.muted_foreground),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Some(r) = layout_chevron
                                    .borrow_mut()
                                    .lists
                                    .get_mut(list)
                                    .and_then(|l| l.rows.get_mut(slot))
                                {
                                    r.chevron = Some(bounds);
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
                        this.send(Event::Pointer(PointerEvent::ToggleExpanded {
                            id: id.clone(),
                        }));
                    }))
                    .into_any_element(),
                None => div().flex_none().w(self.em(14.)).into_any_element(),
            })
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(!entry.overdue.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(self.em(12.))
                        .text_color(self.shades.must)
                        .child(entry.overdue.clone()),
                )
            })
            .when(!entry.count.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(self.em(12.))
                        .text_color(theme.muted_foreground)
                        .child(entry.count.clone()),
                )
            })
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
            // The entry's menu (a project's or folder's: edit, new project,
            // sub-project, folder, section, move, delete).
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.panes_focus, cx);
                    this.context_menu(&menu_row, false);
                }),
            );
        let element = if entry.draggable {
            let drag = self.dragged(&as_row, &entry.title);
            element
                .on_drag(drag, |drag, _, _, cx| {
                    cx.new(|_| DragPreview::new(drag.title.clone(), drag.rows.len()))
                })
                .into_any_element()
        } else {
            element.into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .when(line == Some(Edge::Top), |d| {
                d.child(drop_line(theme.primary))
            })
            .when(mark == Some(super::rows::EditMark::NewAbove), |d| {
                d.child(self.ghost_row(indent, cx))
            })
            .child(element)
            .when(mark == Some(super::rows::EditMark::NewBelow), |d| {
                d.child(self.ghost_row(indent, cx))
            })
            .when(line == Some(Edge::Bottom), |d| {
                d.child(drop_line(theme.primary))
            })
            .into_any_element()
    }

    // ───────────────────────────── the detail ─────────────────────────────

    fn render_detail(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layout = &self.vm.layout;
        let detail = self
            .vm
            .detail
            .clone()
            .filter(|_| layout.detail_visible && !layout.zen)?;
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let row = detail.row.clone();
        let is_task = detail.kind == RowKind::Task;
        let toggle_row = row.clone();
        let mut facts: Vec<AnyElement> = Vec::new();
        facts.push(self.fact(IconName::Folder, &detail.home, &theme));
        if let Some(day) = &detail.day {
            facts.push(self.fact(IconName::Calendar, day, &theme));
        }
        if detail.stashed {
            facts.push(self.fact(IconName::GalleryVerticalEnd, "Stashed", &theme));
        }
        if let Some(rule) = &detail.recurrence {
            facts.push(self.fact(IconName::RefreshCw, rule, &theme));
        }
        if let Some(chip) = &detail.assignee {
            facts.push(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(assignee_chip(chip, dark, cx))
                    .child(chip.label.clone())
                    .into_any_element(),
            );
        }
        // The nature, set with a click (review D5): a task's or template's
        // three-way switch, the current one ringed.
        if matches!(detail.kind, RowKind::Task | RowKind::Template) {
            facts.push(self.nature_switch(&row, detail.nature, cx));
        }
        let description: AnyElement = if detail.description.trim().is_empty() {
            div()
                .text_color(theme.muted_foreground)
                .italic()
                .child("No description")
                .into_any_element()
        } else {
            TextView::markdown(
                sid(&["description", &format!("{:?}", detail.row.item)]),
                detail.description.clone(),
            )
            .selectable(true)
            .into_any_element()
        };
        let edit_row = row.clone();
        let description = self.tracked(
            false,
            "description",
            div()
                .id("description")
                .p_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .cursor_text()
                .hover(|s| s.border_color(theme.ring))
                .child(description)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.click_count() >= 2 || event.is_keyboard() {
                        return;
                    }
                    window.focus(&this.panes_focus, cx);
                    this.on_detail_row(&edit_row, CommandId::EditDescription);
                })),
        );
        // A checklist with no rows at all (not even the "No items" slot to
        // add one) is read-only and empty, as an upcoming occurrence's:
        // no heading over nothing (review D9).
        let checklist_header = (!detail.checklist.rows.is_empty()
            || !detail.checklist.done.is_empty())
        .then(|| self.list_header(&detail.checklist.title, &detail.checklist.subtitle, cx));
        let start = self.lists_painted();
        let checklist = self.render_list(
            Pane::Detail,
            &detail.checklist,
            Style {
                header: checklist_header,
                upcoming: &[],
                density: Density::Full,
                body: Body::Flow,
            },
            cx,
        );
        self.mark_scroll(start, "detail");
        let actions: Vec<AnyElement> = detail
            .actions
            .iter()
            // The nature has its dots beside the title.
            .filter(|a| {
                !matches!(
                    a.command,
                    CommandId::NatureRed | CommandId::NatureGreen | CommandId::NatureUnknown
                )
            })
            .map(|a| {
                let command = a.command;
                let action_row = row.clone();
                let hint = self.config.keymap.hint(command);
                self.tracked(
                    false,
                    format!("detail:{}", serde_name(command)),
                    Button::new(sid(&["detail-action", &serde_name(command)]))
                        .outline()
                        // The size whose text is the body's.
                        .large()
                        .label(a.label.clone())
                        .tooltip(if hint.is_empty() {
                            a.label.clone()
                        } else {
                            format!("{} ({hint})", a.label)
                        })
                        .disabled(!a.enabled)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&this.panes_focus, cx);
                            this.on_detail_row(&action_row, command);
                        })),
                )
                .into_any_element()
            })
            .collect();
        let pane = div()
            .id("detail")
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .bg(self.shades.detail)
            .border_l_1()
            .border_color(theme.border)
            .overflow_y_scroll()
            .track_scroll(&self.scroll("detail"))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .when(is_task, |d| {
                        d.child(
                            self.tracked(
                                false,
                                "detail:toggle",
                                div()
                                    .id("detail-toggle")
                                    .mt(px(3.))
                                    .size(self.em(14.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(if detail.done {
                                        theme.primary
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .when(detail.done, |d| {
                                        d.bg(theme.primary).child(
                                            Icon::new(IconName::Check)
                                                .size(self.em(10.))
                                                .text_color(theme.primary_foreground),
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        this.send(Event::Pointer(PointerEvent::ToggleDone {
                                            row: toggle_row.clone(),
                                        }));
                                    })),
                            ),
                        )
                    })
                    .when_some(self.nature_color(detail.nature), |d, c| {
                        d.child(
                            div()
                                .mt(px(6.))
                                .size(self.em(8.))
                                .flex_none()
                                .rounded_full()
                                .bg(c),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .text_size(self.em(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(detail.done, |d| {
                                d.line_through().text_color(theme.muted_foreground)
                            })
                            .child(super::rows::title_text(&detail.title, theme.muted)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .children(facts),
            )
            .child(description)
            .child(checklist)
            .child(div().flex().flex_wrap().gap_1().children(actions))
            .child(
                div()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .child(detail.created.clone()),
            );
        Some(
            div()
                .relative()
                .flex_none()
                .w(px(width))
                .h_full()
                .child(pane)
                .child(self.render_edge(PaneId::Detail, 0, cx).top_0().left(-HALF))
                .into_any_element(),
        )
    }

    /// Must do | Nice to do | none, as three dots (the current one ringed):
    /// a click runs the nature command on the detail's row, as `1`/`2`/`3`.
    fn nature_switch(
        &self,
        row: &iwilldo_core::event::RowRef,
        current: iwilldo_core::view_model::NatureVm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use iwilldo_core::view_model::NatureVm;
        let theme = cx.theme().clone();
        let dots: Vec<AnyElement> = [
            (NatureVm::Red, "red", CommandId::NatureRed, "Must do"),
            (
                NatureVm::Green,
                "green",
                CommandId::NatureGreen,
                "Nice to do",
            ),
            (
                NatureVm::Unknown,
                "none",
                CommandId::NatureUnknown,
                "Clear nature",
            ),
        ]
        .into_iter()
        .map(|(nature, name, command, label)| {
            let on = nature == current;
            let hint = self.config.keymap.hint(command);
            let tip = if hint.is_empty() {
                label.to_owned()
            } else {
                format!("{label} ({hint})")
            };
            let fill = self.nature_color(nature);
            let row = row.clone();
            self.tracked(
                false,
                format!("detail:nature:{name}"),
                div()
                    .id(SharedString::from(format!("detail-nature-{name}")))
                    .size(self.em(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if on {
                        theme.foreground
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(theme.list_hover))
                    .child(match fill {
                        Some(c) => div().size(self.em(9.)).rounded_full().bg(c),
                        None => div()
                            .size(self.em(9.))
                            .rounded_full()
                            .border_1()
                            .border_color(theme.muted_foreground),
                    })
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.panes_focus, cx);
                        this.on_detail_row(&row, command);
                    })),
            )
            .into_any_element()
        })
        .collect();
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .children(dots)
            .into_any_element()
    }

    /// A detail button: the detail's task is the row the command acts on
    /// (a click on it, then the command, as with the keyboard).
    fn on_detail_row(&self, row: &iwilldo_core::event::RowRef, command: CommandId) {
        if self.vm.selection.focus.as_ref() != Some(row) {
            self.send(Event::Pointer(PointerEvent::Click {
                row: row.clone(),
                modifiers: Modifiers::default(),
            }));
        }
        self.command(command);
    }

    /// A small toolbar button that runs a core command.
    pub(crate) fn command_button(
        &self,
        name: &str,
        icon: Option<Icon>,
        label: Option<&str>,
        command: CommandId,
        tooltip: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.toggle_button(name, icon, label, command, tooltip, false, cx)
    }

    /// A toolbar button that runs a core command, drawn pressed (`on`)
    /// when what it toggles is on (a pane shown, zen, the plan's mode).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn toggle_button(
        &self,
        name: &str,
        icon: Option<Icon>,
        label: Option<&str>,
        command: CommandId,
        tooltip: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hint = self.config.keymap.hint(command);
        let tooltip = if hint.is_empty() {
            tooltip.to_owned()
        } else {
            format!("{tooltip} ({hint})")
        };
        let mut button = Button::new(SharedString::from(format!("cmd-{name}")))
            .ghost()
            .small()
            .selected(on)
            .tooltip(tooltip)
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.panes_focus, cx);
                this.command(command);
            }));
        if let Some(icon) = icon {
            button = button.icon(icon);
        }
        if let Some(label) = label {
            button = button.label(label.to_owned());
        }
        self.tracked(false, name.to_owned(), button)
            .into_any_element()
    }

    fn entry_icon(&self, icon: IconName, color: gpui::Hsla) -> AnyElement {
        div()
            .flex_none()
            .w(self.em(16.))
            .flex()
            .justify_center()
            .child(Icon::new(icon).size(self.em(14.)).text_color(color))
            .into_any_element()
    }

    fn fact(&self, icon: IconName, text: &str, theme: &gpui_component::Theme) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Icon::new(icon)
                    .size(self.em(12.))
                    .text_color(theme.muted_foreground),
            )
            .child(text.to_owned())
            .into_any_element()
    }
}

/// A command's config name (`toggle_done`), for element names.
pub(crate) fn serde_name(command: CommandId) -> String {
    serde_json::to_value(command)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{command:?}"))
}
