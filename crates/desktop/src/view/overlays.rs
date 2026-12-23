//! Overlays over the panes: search results, the trash and help (inside the
//! panes' key context: they have no text fields), and Settings (a layer of
//! its own, with fields).

use std::rc::Rc;

use gpui::{
    AnyElement, ClickEvent, ClipboardItem, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, prelude::FluentBuilder, px, relative,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    kbd::Kbd,
};
use iwilldo_core::{
    CommandId, Event,
    event::{
        Flow, ListRef, Modifiers, PlanMode, PointerEvent, SettingsEvent, SplitDirection,
        ThemeChoice,
    },
    view_model::{
        AccountVm, ArrangementVm, ListVm, OverlayVm, PaletteChoiceVm, SettingsVm, TrashRowVm,
    },
};

use super::{
    MainView, SettingsForm,
    rows::{BLOCK_GAP, Body, Density, ROW_HEIGHT, Style, assignee_chip},
    sid,
};
use crate::{
    layout::{Pane, item_key},
    theme,
};

impl MainView {
    pub(crate) fn render_overlay(
        &self,
        overlay: &OverlayVm,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let start = self.lists_painted();
        let body: AnyElement = match overlay {
            OverlayVm::Search { results, note, .. } => {
                let list = ListVm {
                    list: ListRef::Search,
                    title: "Search".into(),
                    subtitle: note.clone(),
                    rows: results.clone(),
                    done: Vec::new(),
                    done_folded: false,
                    accepts_drops: false,
                    target: false,
                };
                let header = self.list_header("Search", note, cx);
                // A readable measure: the chips stay near their titles on a
                // wide window (review D21).
                div()
                    .max_w(self.em(760.))
                    .child(self.render_list(
                        Pane::Overlay,
                        &list,
                        Style {
                            header: Some(header),
                            upcoming: &[],
                            density: Density::Full,
                            body: Body::Flow,
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            OverlayVm::Trash { rows, note } => self.render_trash(rows, note, cx),
            OverlayVm::Help { groups } => {
                let columns: Vec<AnyElement> = groups
                    .iter()
                    .map(|g| {
                        div()
                            .w(self.em(300.))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .pb_1()
                                    .child(g.title.clone()),
                            )
                            .children(g.commands.iter().map(|a| {
                                let keys = self.config.keymap.keys_for(a.command);
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(self.em(110.))
                                            .flex_none()
                                            .flex()
                                            .flex_wrap()
                                            .gap_1()
                                            .children(
                                                keys.into_iter().take(2).map(|k| {
                                                    Kbd::label(iwilldo_config::display(k))
                                                }),
                                            ),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(a.label.clone()),
                                    )
                            }))
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(self.em(15.))
                            .child("Keys"),
                    )
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child("Every key is remappable in ~/.config/iwilldo/config.toml."),
                    )
                    .child(div().flex().flex_wrap().gap_6().children(columns))
                    .into_any_element()
            }
            // Drawn as its own layer (it has fields).
            OverlayVm::Settings(_) => div().into_any_element(),
        };
        self.mark_scroll(start, "overlay");
        div()
            .id("overlay")
            .flex_1()
            .h_full()
            .p_3()
            .overflow_y_scroll()
            .track_scroll(&self.scroll("overlay"))
            .child(body)
            .into_any_element()
    }

    fn render_trash(&self, rows: &[TrashRowVm], note: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let shades = self.shades;
        let index = self.list_slot(Pane::Overlay, &ListRef::Trash, false);
        let items: Vec<AnyElement> =
            rows.iter()
                .map(|r| {
                    let as_row = iwilldo_core::view_model::RowVm {
                        row: r.row.clone(),
                        title: r.title.clone(),
                        kind: iwilldo_core::view_model::RowKind::Task,
                        done: r.done,
                        nature: iwilldo_core::view_model::NatureVm::Unknown,
                        assignee: None,
                        home: None,
                        day: None,
                        stashed: false,
                        recurring: false,
                        has_description: false,
                        checklist: None,
                        focused: r.focused,
                        selected: r.selected,
                        cut: false,
                        draggable: false,
                    };
                    let slot = self.push_row(index, &as_row);
                    let layout = Rc::clone(&self.layout);
                    let click = r.row.clone();
                    let menu = r.row.clone();
                    let menu_selected = r.selected;
                    let restore = r.row.clone();
                    let purge = r.row.clone();
                    let block = div()
                        .id(sid(&["trash", &item_key(&r.row.item)]))
                        .h(self.em(ROW_HEIGHT + 6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(8.))
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .cursor_pointer()
                        .bg(shades.card)
                        .map(|d| {
                            if r.selected {
                                d.bg(shades.card_selected)
                            } else {
                                d.hover(|s| s.bg(shades.card_hover))
                            }
                        })
                        .when(r.focused, |d| {
                            d.border_color(shades.accent)
                                .when_some(shades.card_focused.filter(|_| !r.selected), |d, bg| {
                                    d.bg(bg)
                                })
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(r.done, |d| d.line_through())
                                .child(r.title.clone()),
                        )
                        .children(r.home.as_ref().map(|home| {
                            super::rows::home_chip(home, false, self.vm.theme.dark, cx)
                        }))
                        .child(
                            div()
                                .flex_none()
                                .text_size(self.em(12.))
                                .text_color(theme.muted_foreground)
                                .child(r.subtitle.clone()),
                        )
                        .child(
                            self.tracked(
                                false,
                                format!("trash:restore:{}", r.title),
                                Button::new(sid(&["restore", &item_key(&r.row.item)]))
                                    .ghost()
                                    .xsmall()
                                    .label("Restore")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        window.focus(&this.panes_focus, cx);
                                        this.on_row(&restore, CommandId::RestoreFromTrash);
                                    })),
                            ),
                        )
                        .child(
                            self.tracked(
                                false,
                                format!("trash:purge:{}", r.title),
                                Button::new(sid(&["purge", &item_key(&r.row.item)]))
                                    .ghost()
                                    .xsmall()
                                    .label("Delete forever")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        window.focus(&this.panes_focus, cx);
                                        this.on_row(&purge, CommandId::RemoveFromList);
                                    })),
                            ),
                        )
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            window.focus(&this.panes_focus, cx);
                            let m = event.modifiers();
                            this.send(Event::Pointer(PointerEvent::Click {
                                row: click.clone(),
                                modifiers: Modifiers {
                                    range: m.shift,
                                    toggle: m.control || m.platform,
                                },
                            }));
                        }))
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                window.focus(&this.panes_focus, cx);
                                this.context_menu(&menu, menu_selected);
                            }),
                        );
                    // The gap to the next block belongs to the row.
                    div()
                        .relative()
                        .flex_none()
                        .py(BLOCK_GAP)
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    if let Some(r) = layout
                                        .borrow_mut()
                                        .lists
                                        .get_mut(index)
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
                        .child(block)
                        .into_any_element()
                })
                .collect();
        let layout = Rc::clone(&self.layout);
        div()
            .relative()
            .flex()
            .flex_col()
            .max_w(self.em(760.))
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
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_3()
                    .pb_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(self.em(15.))
                            .child("Trash"),
                    )
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(note.to_owned()),
                    ),
            )
            .children(items)
            .into_any_element()
    }

    /// A per-row button: a click on the row, then the command (as the
    /// keyboard does it).
    pub(crate) fn on_row(&self, row: &iwilldo_core::event::RowRef, command: CommandId) {
        self.send(Event::Pointer(PointerEvent::Click {
            row: row.clone(),
            modifiers: Modifiers::default(),
        }));
        self.command(command);
    }

    // ───────────────────────────── Settings ─────────────────────────────

    pub(crate) fn render_settings(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(OverlayVm::Settings(settings)) = &self.vm.overlay else {
            return None;
        };
        let form = self.settings.as_ref()?;
        let wide = window.viewport_size().width >= self.em(SETTINGS_WIDE);
        let theme = cx.theme().clone();
        let settings = settings.clone();
        // How this device looks, and who uses it: side by side where there is
        // room, so neither is below the other's end.
        let looks = vec![
            self.appearance_section(&settings, cx),
            self.layout_section(&settings, form, cx),
        ];
        let mut sections: Vec<AnyElement> = vec![self.account_section(&settings, form, cx)];
        if matches!(settings.account, AccountVm::SignedIn { .. }) {
            sections.push(self.profile_section(form, cx));
        }
        if let Some(space) = settings.space.clone() {
            sections.push(self.space_section(&space, form, cx));
        }
        if matches!(settings.account, AccountVm::SignedIn { .. }) {
            sections.push(self.spaces_section(form, cx));
            sections.push(self.tokens_section(&settings, form, cx));
        }
        Some(
            div()
                .id("settings")
                .size_full()
                .occlude()
                .bg(theme.background)
                .overflow_y_scroll()
                .child(
                    div()
                        .max_w(self.em(if wide { 1400. } else { 720. }))
                        .mx_auto()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(self.em(18.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Settings"),
                                )
                                .child(
                                    self.tracked(
                                        false,
                                        "settings:close",
                                        Button::new("settings-close")
                                            .ghost()
                                            .small()
                                            .icon(IconName::Close)
                                            .tooltip("Close (Esc)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                window.focus(&this.panes_focus, cx);
                                                this.command(CommandId::Escape);
                                            })),
                                    ),
                                ),
                        )
                        .when_some(settings.error.clone(), |d, e| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .p_2()
                                    .rounded(theme.radius)
                                    .border_1()
                                    .border_color(theme.danger)
                                    .text_color(theme.danger)
                                    .child(Icon::new(IconName::CircleAlert).small())
                                    .child(e),
                            )
                        })
                        .child(div().flex().gap_4().when(!wide, |d| d.flex_col()).children(
                            [looks, sections].map(|column| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .min_w_0()
                                    .when(wide, |d| d.flex_1())
                                    .children(column)
                            }),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_color(theme.muted_foreground)
                                .child(self.vm.sync.label.clone())
                                .child(self.settings_button(
                                    "sync-now",
                                    "Sync now",
                                    false,
                                    SettingsEvent::SyncNow,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .text_size(self.em(12.))
                                .text_color(theme.muted_foreground)
                                .child(settings.about.clone()),
                        ),
                )
                .into_any_element(),
        )
    }

    fn section(
        &self,
        title: &str,
        children: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(self.shades.lists)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .text_size(self.em(12.))
                    .child(title.to_uppercase()),
            )
            .children(children)
            .into_any_element()
    }

    fn settings_field(&self, name: &str, input: &Entity<InputState>) -> AnyElement {
        self.tracked(
            true,
            format!("settings:{name}"),
            div().flex_1().min_w_0().child(Input::new(input).small()),
        )
        .flex_1()
        .min_w_0()
        .into_any_element()
    }

    fn settings_button(
        &self,
        name: &str,
        label: &str,
        danger: bool,
        event: SettingsEvent,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = Button::new(SharedString::from(format!("settings-{name}")))
            .small()
            .label(label.to_owned())
            .on_click(cx.listener(move |this, _, _, _| {
                this.send(Event::Settings(event.clone()));
            }));
        // Settings' destructive buttons ask first (a confirmation with a
        // solid danger button), so here they are a calm red outline.
        let button = if danger {
            button.danger().outline()
        } else {
            button.outline()
        };
        self.tracked(false, format!("settings:{name}"), button)
            .into_any_element()
    }

    /// A button that sends what a field holds.
    fn settings_submit(
        &self,
        name: &str,
        label: &str,
        input: &Entity<InputState>,
        make: impl Fn(String) -> SettingsEvent + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = input.clone();
        self.tracked(
            false,
            format!("settings:{name}"),
            Button::new(SharedString::from(format!("settings-{name}")))
                .small()
                .outline()
                .label(label.to_owned())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let text = input.read(cx).value().trim().to_owned();
                    this.send(Event::Settings(make(text)));
                })),
        )
        .into_any_element()
    }

    fn account_section(
        &self,
        settings: &SettingsVm,
        form: &SettingsForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let mut rows: Vec<AnyElement> = Vec::new();
        match &settings.account {
            AccountVm::SignedOut => rows.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child("Not signed in")
                    .child(self.settings_button(
                        "sign-in",
                        "Sign in",
                        false,
                        SettingsEvent::SignIn,
                        cx,
                    ))
                    .into_any_element(),
            ),
            AccountVm::SigningIn => rows.push(
                div()
                    .text_color(theme.muted_foreground)
                    .child("Signing in… finish in the browser")
                    .into_any_element(),
            ),
            AccountVm::SignedIn { name, email, color } => rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(assignee_chip(
                        &iwilldo_core::view_model::ChipVm {
                            label: name.clone(),
                            short: name.chars().next().map(String::from).unwrap_or_default(),
                            color: color.clone(),
                        },
                        dark,
                        cx,
                    ))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(email.clone()),
                    )
                    .child(div().flex_1())
                    .child(self.settings_button(
                        "sign-out",
                        "Sign out",
                        true,
                        SettingsEvent::SignOut,
                        cx,
                    ))
                    .into_any_element(),
            ),
        }
        if settings.issuer.is_some() {
            // Debug builds: the server and issuer.
            let server = form.server.clone();
            let issuer = form.issuer.clone();
            rows.push(
                div()
                    .flex()
                    .gap_2()
                    .child(self.settings_field("server", &form.server))
                    .child(self.settings_field("issuer", &form.issuer))
                    .child(
                        self.tracked(
                            false,
                            "settings:apply-server",
                            Button::new("settings-apply-server")
                                .small()
                                .outline()
                                .label("Apply")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let url = server.read(cx).value().trim().to_owned();
                                    let issuer = issuer.read(cx).value().trim().to_owned();
                                    this.send(Event::Settings(SettingsEvent::SetServer {
                                        url,
                                        issuer,
                                    }));
                                })),
                        ),
                    )
                    .into_any_element(),
            );
        } else {
            rows.push(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("Server: {}", settings.server_url))
                    .into_any_element(),
            );
        }
        self.section("Account", rows, cx)
    }

    /// The profile's name and colour: the colour is a preset swatch (the
    /// current one ringed) or a custom `#rrggbb` in the field beside them
    /// (review D12).
    fn profile_section(&self, form: &SettingsForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let custom = !form.profile_color.read(cx).value().trim().is_empty();
        let swatches: Vec<AnyElement> = theme::PRESETS
            .iter()
            .map(|preset| {
                let color = form.profile_color.clone();
                let key = (*preset).to_owned();
                let on = !custom && form.profile_preset.as_deref() == Some(*preset);
                self.tracked(
                    false,
                    format!("settings:color:{preset}"),
                    div()
                        .id(SharedString::from(format!("swatch-{preset}")))
                        .size(self.em(22.))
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
                        .child(
                            div()
                                .size(self.em(14.))
                                .rounded_full()
                                .bg(theme::preset(preset, dark).unwrap_or(gpui::black())),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(settings) = &mut this.settings {
                                settings.profile_preset = Some(key.clone());
                            }
                            color.update(cx, |input, cx| input.set_value("", window, cx));
                            cx.notify();
                        })),
                )
                .into_any_element()
            })
            .collect();
        let name = form.profile_name.clone();
        let color = form.profile_color.clone();
        let rows = vec![
            div()
                .flex()
                .gap_2()
                .child(self.settings_field("profile_name", &form.profile_name))
                .child(
                    self.tracked(
                        false,
                        "settings:save-profile",
                        Button::new("settings-save-profile")
                            .small()
                            .outline()
                            .label("Save")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let name = name.read(cx).value().trim().to_owned();
                                let typed = color.read(cx).value().trim().to_owned();
                                let color = if typed.is_empty() {
                                    this.settings
                                        .as_ref()
                                        .and_then(|s| s.profile_preset.clone())
                                        .unwrap_or_default()
                                } else {
                                    typed
                                };
                                this.send(Event::Settings(SettingsEvent::SetProfile {
                                    name,
                                    color,
                                }));
                            })),
                    ),
                )
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(swatches)
                .child(
                    self.tracked(
                        true,
                        "settings:profile_color",
                        div()
                            .w(self.em(110.))
                            .ml_2()
                            .child(Input::new(&form.profile_color).small()),
                    ),
                )
                .into_any_element(),
        ];
        self.section("Your profile", rows, cx)
    }

    fn space_section(
        &self,
        space: &iwilldo_core::view_model::SpaceSettingsVm,
        form: &SettingsForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let dark = self.vm.theme.dark;
        let mut rows: Vec<AnyElement> = Vec::new();
        if space.is_owner {
            rows.push(
                div()
                    .flex()
                    .gap_2()
                    .child(self.settings_field("space_name", &form.space_name))
                    .child(self.settings_submit(
                        "rename-space",
                        "Rename",
                        &form.space_name,
                        |name| SettingsEvent::RenameSpace { name },
                        cx,
                    ))
                    .into_any_element(),
            );
        } else {
            rows.push(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(space.name.clone())
                    .into_any_element(),
            );
        }
        for member in &space.members {
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .h(self.em(ROW_HEIGHT))
                .child(assignee_chip(&member.chip, dark, cx))
                .child(member.chip.label.clone())
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(member.email.clone()),
                )
                .when(member.is_owner, |d| {
                    d.child(
                        div()
                            .text_size(self.em(12.))
                            .text_color(theme.muted_foreground)
                            .child("owner"),
                    )
                })
                .when(member.is_you, |d| {
                    d.child(
                        div()
                            .text_size(self.em(12.))
                            .text_color(theme.muted_foreground)
                            .child("you"),
                    )
                })
                .child(div().flex_1());
            if space.is_owner && !member.is_owner && !member.is_you {
                row = row.child(self.settings_button(
                    &format!("remove:{}", member.chip.label),
                    "Remove",
                    true,
                    SettingsEvent::RemoveMember {
                        user: member.user.clone(),
                    },
                    cx,
                ));
            }
            rows.push(row.into_any_element());
        }
        for invite in &space.invites {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(self.em(ROW_HEIGHT))
                    .child(Icon::new(IconName::User).small())
                    .child(format!("{invite} (invited)"))
                    .child(div().flex_1())
                    .when(space.is_owner, |d| {
                        d.child(self.settings_button(
                            &format!("cancel-invite:{invite}"),
                            "Cancel invite",
                            false,
                            SettingsEvent::CancelInvite {
                                username: invite.clone(),
                            },
                            cx,
                        ))
                    })
                    .into_any_element(),
            );
        }
        if space.is_owner {
            rows.push(
                div()
                    .flex()
                    .gap_2()
                    .child(self.settings_field("invite", &form.invite))
                    .child(self.settings_submit(
                        "invite",
                        "Invite",
                        &form.invite,
                        |username| SettingsEvent::Invite { username },
                        cx,
                    ))
                    .into_any_element(),
            );
            rows.push(
                div()
                    .flex()
                    .child(self.settings_button(
                        "delete-space",
                        "Delete this space…",
                        true,
                        SettingsEvent::DeleteSpace,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        self.section("This space", rows, cx)
    }

    fn spaces_section(&self, form: &SettingsForm, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(space) = &self.vm.space {
            for other in &space.others {
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(self.em(ROW_HEIGHT))
                        .child(other.name.clone())
                        .child(div().flex_1())
                        .child(self.settings_button(
                            &format!("switch:{}", other.name),
                            "Switch",
                            false,
                            SettingsEvent::SwitchSpace {
                                space: other.id.clone(),
                            },
                            cx,
                        ))
                        .into_any_element(),
                );
            }
        }
        rows.push(
            div()
                .flex()
                .gap_2()
                .child(self.settings_field("new_space", &form.new_space))
                .child(self.settings_submit(
                    "create-space",
                    "Create space",
                    &form.new_space,
                    |name| SettingsEvent::CreateSpace { name },
                    cx,
                ))
                .into_any_element(),
        );
        self.section("Spaces", rows, cx)
    }

    fn tokens_section(
        &self,
        settings: &SettingsVm,
        form: &SettingsForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(token) = settings.new_token.clone() {
            let copy = token.clone();
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.primary)
                    .child("Copy this token now: it is shown only once.")
                    .child(
                        div()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(self.em(12.))
                            .child(token),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                self.tracked(
                                    false,
                                    "settings:copy-token",
                                    Button::new("settings-copy-token")
                                        .small()
                                        .primary()
                                        .icon(IconName::Copy)
                                        .label("Copy")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy.clone(),
                                            ));
                                        })),
                                ),
                            )
                            .child(self.settings_button(
                                "dismiss-token",
                                "Done",
                                false,
                                SettingsEvent::DismissToken,
                                cx,
                            )),
                    )
                    .into_any_element(),
            );
        }
        for token in &settings.tokens {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(self.em(ROW_HEIGHT))
                    .child(Icon::new(IconName::Bot).small())
                    .child(token.name.clone())
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(token.created.clone()),
                    )
                    .child(div().flex_1())
                    .child(self.settings_button(
                        &format!("revoke:{}", token.name),
                        "Revoke",
                        true,
                        SettingsEvent::RevokeToken {
                            agent: token.agent.clone(),
                        },
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .gap_2()
                .child(self.settings_field("token_name", &form.token_name))
                .child(self.settings_submit(
                    "create-token",
                    "Create token",
                    &form.token_name,
                    |name| SettingsEvent::CreateToken { name },
                    cx,
                ))
                .into_any_element(),
        );
        self.section("Agent tokens (MCP and REST)", rows, cx)
    }

    /// The colour themes, each drawn in its own colours, and following the
    /// system between the last dark and the last light one.
    fn appearance_section(&self, settings: &SettingsVm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let choices = [
            (ThemeChoice::System, "system", "Follow the system"),
            (ThemeChoice::Light, "light", "Light"),
            (ThemeChoice::Dark, "dark", "Dark"),
        ]
        .into_iter()
        .map(|(choice, name, label)| {
            self.segment(
                format!("settings:theme:{name}"),
                label,
                choice == settings.theme,
                SettingsEvent::SetTheme { theme: choice },
                cx,
            )
        })
        .collect();
        let swatches: Vec<AnyElement> = settings
            .palettes
            .iter()
            .map(|p| self.palette_swatch(p, cx))
            .collect();
        let rows = vec![
            self.segments(choices, cx),
            div()
                .grid()
                .grid_cols(4)
                .gap_2()
                .children(swatches)
                .into_any_element(),
            div()
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                .child(
                    "Following the system uses the last dark and the last light theme you picked.",
                )
                .into_any_element(),
        ];
        self.section("Appearance", rows, cx)
    }

    /// A theme as a small window of its own: the tree, a list with a task,
    /// the plan, its accent and its name.
    fn palette_swatch(&self, choice: &PaletteChoiceVm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let s = theme::Shades::new(
            &choice.palette,
            &iwilldo_config::Theme::default(),
            choice.dark,
        );
        let name = choice.name;
        let bar = |color, width: f32| div().h(px(4.)).w(relative(width)).rounded_full().bg(color);
        let card = |mark, width: f32| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(4.))
                .h(self.em(12.))
                .rounded(px(3.))
                .bg(s.card)
                .child(div().size(px(5.)).flex_none().rounded(px(1.)).bg(mark))
                .child(bar(s.text, width))
        };
        let pane = |color| {
            div()
                .p(px(4.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .bg(color)
                .overflow_hidden()
        };
        let picture = div()
            .h(self.em(44.))
            .flex()
            .child(
                pane(s.tree)
                    .w(self.em(30.))
                    .child(bar(s.muted, 0.8))
                    .child(bar(s.accent, 1.))
                    .child(bar(s.muted, 0.6)),
            )
            .child(
                pane(s.lists)
                    .flex_1()
                    .child(card(s.accent, 0.7))
                    .child(card(s.must, 0.5)),
            )
            .child(pane(s.plan).flex_1().child(card(s.nice, 0.6)));
        let id = format!(
            "settings:palette:{}",
            choice.label.to_lowercase().replace(' ', "_")
        );
        self.tracked(
            false,
            id.clone(),
            div()
                .id(SharedString::from(id))
                .rounded(theme.radius)
                .border_2()
                .border_color(if choice.selected {
                    theme.primary
                } else {
                    theme.border
                })
                .bg(s.window)
                .text_color(s.text)
                .overflow_hidden()
                .cursor_pointer()
                .when(!choice.selected, |d| {
                    d.hover(|d| d.border_color(theme.muted_foreground))
                })
                .child(picture)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px(px(6.))
                        .h(self.em(24.))
                        .text_size(self.em(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(choice.label.clone()),
                        )
                        .when(choice.selected, |d| {
                            d.child(
                                Icon::new(IconName::Check)
                                    .size(self.em(12.))
                                    .text_color(s.accent),
                            )
                        }),
                )
                .on_click(cx.listener(move |this, _, _, _| {
                    this.send(Event::Settings(SettingsEvent::SetPalette { name }));
                })),
        )
        .into_any_element()
    }

    /// Every split and plan mode: how its lists and its days run, and the
    /// plan's share.
    fn layout_section(
        &self,
        settings: &SettingsVm,
        form: &SettingsForm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = |text: &str| {
            div()
                .text_size(self.em(12.))
                .text_color(theme.muted_foreground)
                .child(text.to_owned())
        };
        let mut rows =
            vec![muted("Each split and plan mode keeps a layout of its own.").into_any_element()];
        let mut split = None;
        for (i, (a, input)) in settings.arrangements.iter().zip(&form.shares).enumerate() {
            if split != Some(a.split) {
                split = Some(a.split);
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_2()
                        .when(i > 0, |d| d.mt_2())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(match a.split {
                                    SplitDirection::SideBySide => "Side by side",
                                    SplitDirection::Stacked => "Stacked",
                                }),
                        )
                        .child(muted("Lists run").w(self.em(FLOW_W)))
                        .child(muted("Days run").w(self.em(FLOW_W)))
                        .child(muted("Plan size").w(self.em(SHARE_W)))
                        .into_any_element(),
                );
            }
            rows.push(self.arrangement_row(a, input, cx));
        }
        rows.push(
            div()
                .flex()
                .items_center()
                .gap_3()
                .mt_1()
                .child(self.settings_button(
                    "reset-layout",
                    "Reset all layouts",
                    false,
                    SettingsEvent::ResetArrangements,
                    cx,
                ))
                .child(muted("Also forgets the widths you dragged."))
                .into_any_element(),
        );
        self.section("Layout", rows, cx)
    }

    fn arrangement_row(
        &self,
        a: &ArrangementVm,
        share: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let key = arrangement_key(a);
        let flow = |part: &str, current: Flow, cx: &mut Context<Self>| {
            let segments = [
                (Flow::Across, "across", "Across"),
                (Flow::Down, "down", "Down"),
            ]
            .map(|(flow, name, label)| {
                let (sources, plan) = if part == "sources" {
                    (Some(flow), None)
                } else {
                    (None, Some(flow))
                };
                self.segment(
                    format!("settings:{part}:{key}:{name}"),
                    label,
                    flow == current,
                    arrange(a, sources, plan, None),
                    cx,
                )
            });
            div()
                .w(self.em(FLOW_W))
                .flex()
                .child(self.segments(segments.into(), cx))
        };
        let step = |name: &str, label: &'static str, to: u32, cx: &mut Context<Self>| {
            let event = arrange(a, None, None, Some(to));
            self.tracked(
                false,
                format!("settings:share:{key}:{name}"),
                Button::new(SharedString::from(format!("share-{key}-{name}")))
                    .outline()
                    .small()
                    .label(label)
                    .disabled(to == a.plan_share)
                    .on_click(
                        cx.listener(move |this, _, _, _| this.send(Event::Settings(event.clone()))),
                    ),
            )
        };
        let less = a.plan_share.saturating_sub(SHARE_STEP).max(SHARES.0);
        let more = (a.plan_share + SHARE_STEP).min(SHARES.1);
        let mode = a.label.rsplit(" · ").next().unwrap_or(&a.label).to_owned();
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py(px(4.))
            .rounded(theme.radius)
            .bg(self.shades.card)
            .border_1()
            .border_color(if a.current {
                theme.primary
            } else {
                self.shades.card
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(mode)
                    .when(a.current, |d| {
                        d.child(
                            div()
                                .text_size(self.em(12.))
                                .text_color(theme.primary)
                                .child("on screen"),
                        )
                    }),
            )
            .child(flow("sources", a.sources, cx))
            .child(match a.plan {
                Some(plan) => flow("plan", plan, cx),
                None => div()
                    .w(self.em(FLOW_W))
                    .text_color(theme.muted_foreground)
                    .child("calendar"),
            })
            .child(
                div()
                    .w(self.em(SHARE_W))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(step("less", "−", less, cx))
                    .child(self.tracked(
                        true,
                        format!("settings:share:{key}"),
                        div().w(self.em(44.)).child(Input::new(share).small()),
                    ))
                    .child("%")
                    .child(step("more", "+", more, cx)),
            )
            .into_any_element()
    }

    /// One side of a switch.
    fn segment(
        &self,
        name: String,
        label: &'static str,
        on: bool,
        event: SettingsEvent,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = Button::new(SharedString::from(name.clone()))
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, _, _| {
                if !on {
                    this.send(Event::Settings(event.clone()));
                }
            }));
        self.tracked(false, name, button.ghost().selected(on))
            .into_any_element()
    }

    fn segments(&self, segments: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .flex()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(2.))
                    .p(px(1.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .children(segments),
            )
            .into_any_element()
    }
}

/// Settings has two columns from this width of the window on.
const SETTINGS_WIDE: f32 = 1240.;
/// The widths of the layout table's columns.
const FLOW_W: f32 = 136.;
const SHARE_W: f32 = 140.;
/// The plan's share stays between these (the core clamps to them too).
pub(crate) const SHARES: (u32, u32) = (15, 85);
const SHARE_STEP: u32 = 5;

/// "side_by_side:week", for the names of its controls.
pub(crate) fn arrangement_key(a: &ArrangementVm) -> String {
    let split = match a.split {
        SplitDirection::SideBySide => "side_by_side",
        SplitDirection::Stacked => "stacked",
    };
    let mode = match a.mode {
        PlanMode::Today => "today",
        PlanMode::Week => "week",
        PlanMode::TwoWeeks => "two_weeks",
        PlanMode::Month => "month",
    };
    format!("{split}:{mode}")
}

/// Changes one arrangement; `None` leaves a value alone.
pub(crate) fn arrange(
    a: &ArrangementVm,
    sources: Option<Flow>,
    plan: Option<Flow>,
    plan_share: Option<u32>,
) -> SettingsEvent {
    SettingsEvent::SetArrangement {
        split: a.split,
        mode: a.mode,
        sources,
        plan,
        plan_share,
    }
}
