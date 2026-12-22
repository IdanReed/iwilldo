//! The panes (PLAN §5 Layout): sources (Today, Inbox, Stash, the project
//! tree, then the selected source's lists) | the plan (two weeks of day
//! columns, Monday first, or Today) | the detail of the focused task.

use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, ClickEvent, Context, DragMoveEvent, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    text::TextView,
};
use iwilldo_core::{
    CommandId, Event,
    event::{DropAt, Edge, ListRef, Modifiers, PlanMode, PointerEvent, Source},
    view_model::{DayVm, Phase, RowKind, SourceEntryVm},
};

use super::{
    MainView,
    rows::{DragKind, DragPreview, DraggedRows, ROW_HEIGHT, assignee_chip, chip_color, drop_line},
    sid,
};
use crate::layout::Pane;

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
            (Phase::Ready, None) => {
                let layout = &vm.layout;
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(layout.sources_visible && !layout.zen, |d| {
                        d.child(self.render_sources(cx))
                    })
                    .child(self.render_plan(self.week_density(window), cx))
                    .children(self.render_detail(cx))
                    .into_any_element()
            }
        }
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Welcome to IWillDo"),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("Sign in to sync your spaces with the server."),
            )
            .child(
                self.tracked(
                    false,
                    "sign-in",
                    Button::new("sign-in")
                        .primary()
                        .label("Sign in")
                        .on_click(cx.listener(|this, _, _, _| {
                            this.send(Event::Settings(iwilldo_core::event::SettingsEvent::SignIn));
                        })),
                ),
            )
            // The sync label ("Sign in to sync") is in the status bar; under
            // the button it said the subtitle a third time (review D20).
            .into_any_element()
    }

    // ───────────────────────────── sources ─────────────────────────────

    fn render_sources(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let start = self.lists_painted();
        let entries = self.render_entries(cx);
        self.mark_scroll(start, "sources-tree");
        let start = self.lists_painted();
        let lists: Vec<AnyElement> = self
            .vm
            .sources
            .lists
            .iter()
            .map(|l| {
                // The overdue group's one action: roll it all to today
                // (PLAN §5 "roll overdue to today" as one action).
                let action = (l.list == ListRef::Overdue).then(|| {
                    let hint = self.config.keymap.hint(CommandId::RollOverdue);
                    self.tracked(
                        false,
                        "roll-overdue",
                        Button::new("cmd-roll-overdue")
                            .outline()
                            .xsmall()
                            .label("Roll to today")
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
                });
                let header = self.list_header_with(&l.title, &l.subtitle, action, cx);
                self.render_list(
                    Pane::Sources,
                    l,
                    Some(header),
                    &[],
                    super::rows::Density::Full,
                    cx,
                )
                .into_any_element()
            })
            .collect();
        self.mark_scroll(start, "sources-lists");
        let width = f32::from(self.config.layout.sources_width) / 100.;
        div()
            .id("sources")
            .flex_none()
            .w(relative(width))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("sources-tree")
                    .flex_none()
                    .max_h(relative(0.5))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll("sources-tree"))
                    .p_1()
                    .child(entries),
            )
            .child(div().h(px(1.)).bg(theme.border))
            .child(
                div()
                    .id("sources-lists")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll("sources-lists"))
                    .p_1()
                    .children(lists),
            )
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
            .flex()
            .items_baseline()
            .gap_2()
            .px(px(6.))
            .pt_1()
            .h(ROW_HEIGHT)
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
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child(subtitle.to_owned()),
            )
            .children(action)
            .into_any_element()
    }

    /// Today, Inbox, Stash and the project tree: one list (`ListRef::Tree`)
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
                .h(ROW_HEIGHT)
                .flex()
                .items_center()
                .gap(px(6.))
                // The icon and title line up with the entries' (a top-level
                // entry: its padding, then a chevron's width).
                .pl(px(4. + 14. + 6.))
                .pr(px(6.))
                .rounded(theme.radius)
                .cursor_pointer()
                .text_color(theme.muted_foreground)
                .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                .child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .flex()
                        .justify_center()
                        .child(Icon::new(IconName::Plus).size(px(14.))),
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
                            .pl(px(4. + 14. + 6. + 16. + 6.))
                            .pt_2()
                            .pb_1()
                            .text_size(px(11.))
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
        let mark = self.edit_mark(&entry.row, entry.focused);
        // A ghost lines its icon up with the entry's.
        let indent = px(14. * entry.depth as f32 + 14. + 4.);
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
                .w(px(16.))
                .child(icon.to_owned())
                .into_any_element(),
            (Some(Source::Today), _) => entry_icon(IconName::Sun, theme.primary),
            (Some(Source::Inbox), _) => entry_icon(IconName::Inbox, theme.muted_foreground),
            (Some(Source::Stash), _) => {
                entry_icon(IconName::GalleryVerticalEnd, theme.muted_foreground)
            }
            (None, _) => entry_icon(
                if entry.expanded {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                },
                color.unwrap_or(theme.muted_foreground),
            ),
            (Some(Source::Project { .. }), _) => div()
                .flex_none()
                .w(px(16.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .size(px(8.))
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
            .id(sid(&["entry", &slot.to_string()]))
            .relative()
            .h(ROW_HEIGHT)
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(4. + 14. * entry.depth as f32))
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
                    .id(sid(&["chevron", &slot.to_string()]))
                    .relative()
                    .flex_none()
                    .size(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(if entry.expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(12.))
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
                None => div().flex_none().w(px(14.)).into_any_element(),
            })
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(!entry.overdue.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(self.marks.must)
                        .child(entry.overdue.clone()),
                )
            })
            .when(!entry.count.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(11.))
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

    // ───────────────────────────── the plan ─────────────────────────────

    /// How dense a two-week day column is: from the window's width and the
    /// panes beside the plan.
    fn week_density(&self, window: &Window) -> super::rows::Density {
        let layout = &self.vm.layout;
        let mut share = 1.0;
        if layout.sources_visible && !layout.zen {
            share -= f32::from(self.config.layout.sources_width) / 100.;
        }
        if layout.detail_visible && !layout.zen && self.vm.detail.is_some() {
            share -= f32::from(self.config.layout.detail_width) / 100.;
        }
        let width = f32::from(window.viewport_size().width) * share / 7.;
        super::rows::Density::for_width(width)
    }

    fn render_plan(&self, columns: super::rows::Density, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let plan = self.vm.plan.clone();
        let two_weeks = plan.mode == PlanMode::TwoWeeks;
        // The mode is a two-way switch with the current mode pressed; the
        // week navigation only where there are weeks (review D16).
        let hint = self.config.keymap.hint(CommandId::TogglePlanMode);
        let segment = |name: &str, label: &str, on: bool, cx: &mut Context<Self>| {
            self.tracked(
                false,
                format!("plan-mode:{name}"),
                Button::new(SharedString::from(format!("plan-mode-{name}")))
                    .ghost()
                    .small()
                    .selected(on)
                    .label(label.to_owned())
                    .tooltip(if hint.is_empty() {
                        "Two weeks ⇄ Today".to_owned()
                    } else {
                        format!("Two weeks ⇄ Today ({hint})")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.panes_focus, cx);
                        if !on {
                            this.command(CommandId::TogglePlanMode);
                        }
                    })),
            )
            .into_any_element()
        };
        let modes = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(1.))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(segment("two-weeks", "Two weeks", two_weeks, cx))
            .child(segment("today", "Today", !two_weeks, cx));
        let header = div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(32.))
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mr_2()
                    .child(plan.title.clone()),
            )
            .when(two_weeks, |d| {
                d.child(self.command_button(
                    "prev-week",
                    Some(IconName::ChevronLeft),
                    None,
                    CommandId::PrevWeek,
                    "Previous week",
                    cx,
                ))
                .child(self.command_button(
                    "this-week",
                    None,
                    Some("This week"),
                    CommandId::ThisWeek,
                    "This week",
                    cx,
                ))
                .child(self.command_button(
                    "next-week",
                    Some(IconName::ChevronRight),
                    None,
                    CommandId::NextWeek,
                    "Next week",
                    cx,
                ))
            })
            .child(div().flex_1())
            .child(modes);
        let body: AnyElement = match plan.mode {
            PlanMode::Today => {
                let columns: Vec<AnyElement> = plan
                    .days
                    .iter()
                    .take(1)
                    .map(|day| self.render_day(day, super::rows::Density::Full, cx))
                    .collect();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(columns)
                    .into_any_element()
            }
            PlanMode::TwoWeeks => {
                let weeks: Vec<AnyElement> = plan
                    .days
                    .chunks(7)
                    .map(|week| {
                        let columns: Vec<AnyElement> = week
                            .iter()
                            .map(|day| self.render_day(day, columns, cx))
                            .collect();
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .border_b_1()
                            .border_color(theme.border)
                            .children(columns)
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .children(weeks)
                    .into_any_element()
            }
        };
        div()
            .id("plan")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_day(
        &self,
        day: &DayVm,
        density: super::rows::Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let header = div()
            .flex()
            .items_baseline()
            .justify_between()
            .px(px(6.))
            .h(ROW_HEIGHT)
            .flex_none()
            .child(
                div()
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
                    .child(if density == super::rows::Density::Full {
                        day.long_label.clone()
                    } else {
                        day.label.clone()
                    }),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .when(density != super::rows::Density::Tight, |d| {
                        d.child(day.list.subtitle.clone())
                    }),
            )
            .into_any_element();
        let scroll = format!("day:{}", day.date);
        let start = self.lists_painted();
        let list = self
            .render_list(
                Pane::Plan,
                &day.list,
                Some(header),
                &day.upcoming,
                density,
                cx,
            )
            .min_h_full();
        self.mark_scroll(start, &scroll);
        div()
            .id(sid(&["day", &day.date]))
            .flex_1()
            .min_w_0()
            .h_full()
            .border_r_1()
            .border_color(theme.border)
            .when(day.is_today, |d| d.bg(theme.primary.opacity(0.04)))
            .overflow_y_scroll()
            .track_scroll(&self.scroll(&scroll))
            .px_1()
            .child(list)
            .into_any_element()
    }

    // ───────────────────────────── the detail ─────────────────────────────

    fn render_detail(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layout = &self.vm.layout;
        let detail = self
            .vm
            .detail
            .clone()
            .filter(|_| layout.detail_visible && !layout.zen)?;
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let width = f32::from(self.config.layout.detail_width) / 100.;
        let row = detail.row.clone();
        let is_task = detail.kind == RowKind::Task;
        let toggle_row = row.clone();
        let mut facts: Vec<AnyElement> = Vec::new();
        facts.push(fact(IconName::Folder, &detail.home, &theme));
        if let Some(day) = &detail.day {
            facts.push(fact(IconName::Calendar, day, &theme));
        }
        if detail.stashed {
            facts.push(fact(IconName::GalleryVerticalEnd, "Stashed", &theme));
        }
        if let Some(rule) = &detail.recurrence {
            facts.push(fact(IconName::RefreshCw, rule, &theme));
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
            checklist_header,
            &[],
            super::rows::Density::Full,
            cx,
        );
        self.mark_scroll(start, "detail");
        let actions: Vec<AnyElement> = detail
            .actions
            .iter()
            .map(|a| {
                let command = a.command;
                let action_row = row.clone();
                let hint = self.config.keymap.hint(command);
                self.tracked(
                    false,
                    format!("detail:{}", serde_name(command)),
                    Button::new(sid(&["detail-action", &serde_name(command)]))
                        .outline()
                        .xsmall()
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
        Some(
            div()
                .id("detail")
                .flex_none()
                .w(relative(width))
                .h_full()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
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
                                        .size(px(14.))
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
                                                    .size(px(10.))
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
                                    .size(px(8.))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(c),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(16.))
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
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .children(facts),
                )
                .child(description)
                .child(checklist)
                .child(div().flex().flex_wrap().gap_1().children(actions))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(detail.created.clone()),
                )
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
                    .size(px(18.))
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
                        Some(c) => div().size(px(9.)).rounded_full().bg(c),
                        None => div()
                            .size(px(9.))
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
        icon: Option<IconName>,
        label: Option<&str>,
        command: CommandId,
        tooltip: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.toggle_button(
            name,
            icon.map(Icon::new),
            label,
            command,
            tooltip,
            false,
            cx,
        )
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
}

fn entry_icon(icon: IconName, color: gpui::Hsla) -> AnyElement {
    div()
        .flex_none()
        .w(px(16.))
        .flex()
        .justify_center()
        .child(Icon::new(icon).size(px(14.)).text_color(color))
        .into_any_element()
}

fn fact(icon: IconName, text: &str, theme: &gpui_component::Theme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            Icon::new(icon)
                .size(px(12.))
                .text_color(theme.muted_foreground),
        )
        .child(text.to_owned())
        .into_any_element()
}

/// A command's config name (`toggle_done`), for element names.
pub(crate) fn serde_name(command: CommandId) -> String {
    serde_json::to_value(command)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{command:?}"))
}
