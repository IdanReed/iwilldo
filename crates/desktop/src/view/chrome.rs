//! The window's chrome: the top bar (the space, Yours/All, the text line
//! with the quick-add preview, the view buttons) and the bottom (the bulk
//! actions of a selection, the toast with Undo, the sync status and config
//! notices).

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, deferred, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable, button::Button, input::Input,
};
use iwilldo_core::{
    CommandId,
    event::SplitDirection,
    view_model::{DialogVm, EditKind, OverlayVm, Phase, RowKind, SyncState},
};

use super::{LineMode, MainView};
use crate::icons;

impl MainView {
    pub(crate) fn render_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let vm = &self.vm;
        let space_name = vm
            .space
            .as_ref()
            .map_or_else(|| "IWillDo".to_owned(), |s| s.name.clone());
        let (prefix, label) = match &self.line_mode {
            LineMode::Capture => (IconName::Plus, None),
            LineMode::Search => (IconName::Search, None),
            LineMode::Editor(kind, _) => (IconName::Plus, Some(editor_label(*kind))),
        };
        // Where a new row goes, echoed after the label (its ghost is drawn
        // there too): "after “Call the plumber”", "in Tue 15".
        let target = self.edit_target();
        let error = vm.editing.as_ref().and_then(|e| e.error.clone());
        let preview = match &vm.dialog {
            Some(DialogVm::Capture { preview }) => Some(preview.clone()),
            _ => None,
        };
        let line = div()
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
                        .text_size(px(12.))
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
                    div().flex_1().child(
                        Input::new(&self.line)
                            .small()
                            .prefix(Icon::new(prefix).small()),
                    ),
                )
                .flex_1()
                .min_w_0(),
            )
            .when_some(error, |d, e| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
            .when_some(preview, |d, preview| {
                // Painted after everything else (the panes come later in
                // the tree and would cover it), on an opaque surface that
                // takes the pointer.
                let mut lines = preview.into_iter();
                let first = lines.next();
                d.child(
                    deferred(
                        self.tracked(
                            false,
                            "capture-preview",
                            div()
                                .id("capture-preview")
                                .occlude()
                                .w(px(460.))
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .bg(theme.popover)
                                .text_color(theme.popover_foreground)
                                .border_1()
                                .border_color(theme.border)
                                .rounded(theme.radius_lg)
                                .shadow_md()
                                .children(
                                    first.map(|l| div().font_weight(FontWeight::SEMIBOLD).child(l)),
                                )
                                .children(
                                    lines
                                        .map(|l| div().text_color(theme.muted_foreground).child(l)),
                                ),
                        )
                        .absolute()
                        .top(px(32.))
                        .left_0(),
                    )
                    .with_priority(1),
                )
            });
        let shared = vm.space.as_ref().is_some_and(|s| s.shared);
        let yours = vm.space.as_ref().is_some_and(|s| s.yours_only);
        div()
            .flex_none()
            .h(px(40.))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.title_bar)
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
            .child(div().w(px(8.)))
            .child(line)
            .child(div().w(px(8.)))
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

    pub(crate) fn render_bottom(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let vm = &self.vm;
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
            .h(px(26.))
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(sync_color)
                    .children(sync_icon.map(|i| Icon::new(i).size(px(12.))))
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
        if !matches!(
            editing.kind,
            EditKind::NewTask
                | EditKind::NewChecklistItem
                | EditKind::NewProject
                | EditKind::NewFolder
                | EditKind::NewSection
        ) {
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
