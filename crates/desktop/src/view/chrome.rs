//! The window's chrome: the top bar (the space, Yours/All, the text line
//! with the quick-add preview, the view buttons) and the bottom (the bulk
//! actions of a selection, the toast with Undo, the sync status and config
//! notices).

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    input::Input,
    tooltip::Tooltip,
};
use iwilldo_core::{
    CommandId,
    event::SplitDirection,
    view_model::{AccountVm, EditKind, OverlayVm, Phase, RowKind, SyncState},
};

use super::{LineMode, MainView, rows::RECEDED};
use crate::icons;

impl MainView {
    pub(crate) fn render_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let vm = &self.vm;
        let space_name = vm
            .space
            .as_ref()
            .map_or_else(|| "IWillDo".to_owned(), |s| s.name.clone());
        // Quick add's own line is in its popup.
        let idle = matches!(
            self.line_mode,
            LineMode::Idle | LineMode::Editor(EditKind::Capture, _)
        );
        let shared = vm.space.as_ref().is_some_and(|s| s.shared);
        let yours = vm.space.as_ref().is_some_and(|s| s.yours_only);
        // Nothing to add to before there is a space (loading, the welcome).
        let adds = vm.phase == Phase::Ready && vm.space.is_some();
        div()
            .flex_none()
            .h(self.em(40.))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.title_bar)
            // Its buttons do nothing while quick add places a task.
            .when(vm.placing.is_some(), |d| d.opacity(RECEDED))
            .child(self.command_button(
                "space",
                None,
                Some(&space_name),
                CommandId::OpenSettings,
                "Spaces and settings",
                cx,
            ))
            .when(shared, |d| {
                d.child(self.command_button(
                    "yours",
                    Some(Icon::new(IconName::User)),
                    Some(if yours { "Yours" } else { "All" }),
                    CommandId::ToggleYours,
                    "Yours ⇄ All",
                    cx,
                ))
            })
            .child(div().w(self.em(8.)))
            .map(|d| {
                if idle {
                    d.when(adds, |d| d.child(self.add_button(cx)))
                        .child(div().flex_1())
                } else {
                    d.child(self.render_line(cx))
                }
            })
            .child(div().w(self.em(8.)))
            // The pane toggles are drawn pressed while what they toggle is
            // on (review D15).
            .child(self.toggle_button(
                "toggle-sources",
                Some(Icon::new(IconName::PanelLeft)),
                None,
                CommandId::ToggleSources,
                "Sources pane",
                vm.layout.sources_visible && !vm.layout.zen,
                cx,
            ))
            .child(self.toggle_button(
                "toggle-stash",
                Some(Icon::new(IconName::GalleryVerticalEnd)),
                None,
                CommandId::ToggleStash,
                "Stash beside the project",
                vm.sources.stash.is_some() && !vm.layout.zen,
                cx,
            ))
            // The icon is the split as it is.
            .child(self.command_button(
                "toggle-split",
                Some(icons::named(match vm.layout.split {
                    SplitDirection::SideBySide => icons::COLUMNS,
                    SplitDirection::Stacked => icons::ROWS,
                })),
                None,
                CommandId::ToggleSplit,
                match vm.layout.split {
                    SplitDirection::SideBySide => "Put the plan below",
                    SplitDirection::Stacked => "Put the plan beside",
                },
                cx,
            ))
            .child(self.toggle_button(
                "toggle-detail",
                Some(Icon::new(IconName::PanelRight)),
                None,
                CommandId::ToggleDetail,
                "Detail pane",
                vm.layout.detail_visible && !vm.layout.zen,
                cx,
            ))
            .child(self.toggle_button(
                "zen",
                Some(Icon::new(IconName::Maximize)),
                None,
                CommandId::ToggleZen,
                "Zen",
                vm.layout.zen,
                cx,
            ))
            .child(self.command_button(
                "search",
                Some(Icon::new(IconName::Search)),
                None,
                CommandId::Search,
                "Search",
                cx,
            ))
            .child(self.command_button(
                "undo",
                Some(Icon::new(IconName::Undo2)),
                None,
                CommandId::Undo,
                "Undo",
                cx,
            ))
            .child(self.command_button(
                "redo",
                Some(Icon::new(IconName::Redo2)),
                None,
                CommandId::Redo,
                "Redo",
                cx,
            ))
            .child(self.toggle_button(
                "trash",
                Some(icons::named(icons::TRASH)),
                None,
                CommandId::OpenTrash,
                "Trash",
                matches!(vm.overlay, Some(OverlayVm::Trash { .. })),
                cx,
            ))
            .child(self.toggle_button(
                "settings",
                Some(Icon::new(IconName::Settings)),
                None,
                CommandId::OpenSettings,
                "Settings",
                matches!(vm.overlay, Some(OverlayVm::Settings(_))),
                cx,
            ))
            .child(self.toggle_button(
                "help",
                Some(icons::named(icons::KEYBOARD)),
                None,
                CommandId::Help,
                "Keys",
                matches!(vm.overlay, Some(OverlayVm::Help { .. })),
                cx,
            ))
            .into_any_element()
    }

    /// The text line of the search and of the editors but quick add.
    fn render_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        // A "+" only where something is added.
        let (prefix, label) = match &self.line_mode {
            LineMode::Editor(kind, _) => (
                adds_row(*kind).then_some(IconName::Plus),
                Some(editor_label(*kind)),
            ),
            _ => (Some(IconName::Search), None),
        };
        // Where a new row goes, echoed after the label (its ghost is drawn
        // there too): "after “Call the plumber”", "in Tue 15".
        let target = self.edit_target();
        let error = self.vm.editing.as_ref().and_then(|e| e.error.clone());
        div()
            .flex_1()
            .min_w_0()
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .when_some(label, |d, label| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_baseline()
                        .whitespace_nowrap()
                        .px_2()
                        .py(px(2.))
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .text_size(self.em(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label)
                        .when_some(target, |d, target| {
                            d.child(
                                div()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme.muted_foreground)
                                    .ml_1()
                                    .child(format!("· {target}")),
                            )
                        }),
                )
            })
            .child(
                self.tracked(
                    true,
                    "line",
                    div()
                        .flex_1()
                        .child(
                            Input::new(&self.line)
                                .small()
                                .when_some(prefix, |input, icon| {
                                    input.prefix(self.tracked(
                                        false,
                                        "line:icon",
                                        Icon::new(icon).small(),
                                    ))
                                }),
                        ),
                )
                .flex_1()
                .min_w_0(),
            )
            .when_some(error, |d, e| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(self.em(12.))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
            .into_any_element()
    }

    /// "Add a task" with its key: opens quick add's name.
    fn add_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        self.tracked(
            false,
            "quick-add",
            div()
                .id("quick-add")
                .h(self.em(28.))
                .w(self.em(260.))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(self.shades.card)
                .cursor_pointer()
                .hover(|s| s.bg(self.shades.card_hover))
                .child(
                    Icon::new(IconName::Plus)
                        .size(self.em(14.))
                        .text_color(theme.primary),
                )
                .child(div().flex_1().min_w_0().truncate().child("Add a task"))
                .child(self.key_cap(CommandId::QuickAdd, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    window.focus(&this.panes_focus, cx);
                    this.command(CommandId::QuickAdd);
                })),
        )
        .flex_none()
        .into_any_element()
    }

    /// The key of `command`, for a hint beside its label.
    fn key_cap(&self, command: CommandId, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex_none()
            .text_size(self.em(12.))
            .text_color(cx.theme().muted_foreground)
            .child(self.config.keymap.hint(command))
    }

    /// While a task is placed: its name, where it would go, and the keys.
    fn placing_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let placing = self.vm.placing.as_ref()?;
        let theme = cx.theme().clone();
        let arrows = [
            CommandId::FocusLeft,
            CommandId::FocusDown,
            CommandId::FocusUp,
            CommandId::FocusRight,
        ]
        .map(|c| self.arrow(c))
        .concat();
        let folder = placing.destination.is_empty();
        let action = |name: &'static str, label: &'static str, command: CommandId| {
            let button = Button::new(SharedString::from(format!("placing-{name}")))
                .small()
                .label(format!("{label} ({})", self.config.keymap.hint(command)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.panes_focus, cx);
                    this.command(command);
                }));
            self.tracked(
                false,
                format!("placing:{name}"),
                if name == "drop" {
                    button.primary()
                } else {
                    button.outline()
                },
            )
        };
        // Not wider than this: on a wide window the task and its buttons stay
        // together, and the buttons stay put while the target moves.
        let bar = div()
            .w_full()
            .max_w(self.em(1280.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(placing.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child("→"),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.primary)
                    .child(if folder {
                        "a folder: pick a project in it".to_owned()
                    } else {
                        placing.destination.clone()
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .text_size(self.em(12.))
                    .text_color(theme.muted_foreground)
                    .child(format!("{arrows} move")),
            )
            .child(action(
                "drop",
                if folder {
                    "Open the folder"
                } else {
                    "Add here"
                },
                CommandId::Open,
            ))
            .child(action("today", "Add to today", CommandId::ScheduleToday))
            .child(action("rename", "Change the name", CommandId::Escape));
        Some(
            self.tracked(
                false,
                "placing",
                div()
                    .flex()
                    .justify_center()
                    .px_2()
                    .py(px(6.))
                    .border_t_2()
                    .border_color(theme.primary)
                    .bg(theme.popover)
                    .child(bar),
            )
            .flex_none()
            .into_any_element(),
        )
    }

    /// The arrow bound to a move, or else its first key.
    fn arrow(&self, command: CommandId) -> String {
        const ARROWS: [(&str, &str); 4] =
            [("Left", "←"), ("Down", "↓"), ("Up", "↑"), ("Right", "→")];
        let hint = self.config.keymap.hint(command);
        let bound = ARROWS
            .iter()
            .find(|(key, _)| hint.split(" / ").any(|k| k == *key));
        match bound {
            Some((_, arrow)) => (*arrow).to_owned(),
            None => hint.split(" / ").next().unwrap_or_default().to_owned(),
        }
    }

    pub(crate) fn render_bottom(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let vm = &self.vm;
        let placing = self.placing_bar(cx);
        let selection = (vm.selection.count > 0 || vm.layout.select_mode).then(|| {
            let actions: Vec<AnyElement> = vm
                .selection
                .actions
                .iter()
                .map(|a| {
                    let command = a.command;
                    let hint = self.config.keymap.hint(command);
                    self.tracked(
                        false,
                        format!("bulk:{}", super::panes::serde_name(command)),
                        Button::new(SharedString::from(format!(
                            "bulk-{}",
                            super::panes::serde_name(command)
                        )))
                        .outline()
                        .xsmall()
                        .label(a.label.clone())
                        .tooltip(if hint.is_empty() {
                            a.label.clone()
                        } else {
                            format!("{} ({hint})", a.label)
                        })
                        .disabled(!a.enabled)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                window.focus(&this.panes_focus, cx);
                                this.command(command);
                            },
                        )),
                    )
                    .into_any_element()
                })
                .collect();
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .border_t_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .mr_2()
                        .child(vm.selection.label.clone()),
                )
                .children(actions)
                .child(div().flex_1())
                .child(self.command_button(
                    "clear-selection",
                    Some(Icon::new(IconName::Close)),
                    None,
                    CommandId::Escape,
                    "Clear the selection",
                    cx,
                ))
        });
        // No state icon until the replica has loaded: "synced" next to
        // "Starting…" says something untrue (review D19).
        let account = match &vm.account.account {
            AccountVm::SignedIn { name, email, .. } => {
                Some(format!("{name} · {email} · {}", vm.account.server_url))
            }
            _ => None,
        };
        let sync_icon = match vm.sync.state {
            _ if vm.phase == Phase::Loading => None,
            SyncState::Idle => Some(IconName::CircleCheck),
            SyncState::Syncing => Some(IconName::RefreshCw),
            SyncState::Offline | SyncState::SignedOut => Some(IconName::CircleX),
            SyncState::Error => Some(IconName::TriangleAlert),
        };
        let sync_color = match vm.sync.state {
            SyncState::Error => theme.danger,
            _ => theme.muted_foreground,
        };
        let toast = vm.toast.clone().map(|toast| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py(px(2.))
                .rounded(theme.radius)
                .bg(theme.foreground)
                .text_color(theme.background)
                .child(toast.message.clone())
                .when(toast.undo, |d| {
                    d.child(
                        self.tracked(
                            false,
                            "toast:undo",
                            div()
                                .id("toast-undo")
                                .px_1()
                                .cursor_pointer()
                                .font_weight(FontWeight::BOLD)
                                .underline()
                                .child("Undo")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    window.focus(&this.panes_focus, cx);
                                    this.command(CommandId::Undo);
                                })),
                        ),
                    )
                })
        });
        let status = div()
            .flex_none()
            .h(self.em(26.))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .text_size(self.em(12.))
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .id("sync")
                    // Who syncs, and where to.
                    .when_some(account, |d, account| {
                        d.tooltip(move |window, cx| Tooltip::new(account.clone()).build(window, cx))
                    })
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(sync_color)
                    .children(sync_icon.map(|i| Icon::new(i).size(self.em(12.))))
                    .child(vm.sync.label.clone()),
            )
            .when_some(vm.selection.clipboard.clone(), |d, c| d.child(c))
            .children(
                self.notices
                    .iter()
                    .map(|n| div().text_color(theme.danger).truncate().child(n.clone())),
            )
            .child(div().flex_1())
            .children(toast)
            .child(div().child(format!(
                    "{} keys",
                    self.config.keymap.hint(CommandId::Help).split(" / ").next().unwrap_or("?")
                )));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .children(selection)
            .children(placing)
            .child(status)
            .into_any_element()
    }
}

impl MainView {
    /// A new row's place in words, from the editor's anchor row: "after
    /// “Call the plumber”" (or before, `EditingVm.above`), or "in Tue 15"
    /// for an empty list's slot.
    fn edit_target(&self) -> Option<String> {
        let editing = self.vm.editing.as_ref()?;
        if !adds_row(editing.kind) {
            return None;
        }
        let vm = &self.vm;
        let lists = super::rows::task_lists(vm).chain(vm.detail.iter().map(|d| &d.checklist));
        for list in lists {
            if let Some(row) = list
                .rows
                .iter()
                .chain(&list.done)
                .find(|r| r.row == editing.row)
            {
                return Some(if row.kind == RowKind::Placeholder {
                    format!("in {}", list.title)
                } else {
                    side(editing.above, &row.title)
                });
            }
        }
        vm.sources
            .entries
            .iter()
            .find(|e| e.row == editing.row)
            .map(|e| side(editing.above, &e.title))
    }
}

fn side(above: bool, title: &str) -> String {
    let (text, _) = crate::markdown::inline(title);
    format!("{} “{text}”", if above { "before" } else { "after" })
}

/// Whether the editor makes a new row (else it changes one).
fn adds_row(kind: EditKind) -> bool {
    matches!(
        kind,
        EditKind::NewTask
            | EditKind::NewChecklistItem
            | EditKind::NewProject
            | EditKind::NewFolder
            | EditKind::NewSection
    )
}

pub(crate) fn editor_label(kind: EditKind) -> &'static str {
    match kind {
        EditKind::Title => "Rename",
        EditKind::Description => "Description",
        EditKind::NewTask => "New task",
        EditKind::ChecklistItem => "Checklist item",
        EditKind::NewChecklistItem => "New checklist item",
        EditKind::TreeTitle => "Rename",
        EditKind::NewSection => "New section",
        EditKind::NewFolder => "New folder",
        EditKind::NewProject => "New project",
        EditKind::Capture => "Quick add",
    }
}
