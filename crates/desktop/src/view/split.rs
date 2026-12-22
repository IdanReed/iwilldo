//! The split: the left side (tree, the source's lists, the stash column)
//! and the plan, with the divider between them. The core keeps the plan's
//! share per mode and direction; dragging the divider moves it here, live,
//! and sends the share once it is released.

use std::rc::Rc;

use gpui::{
    AnyElement, Context, CursorStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::ActiveTheme;
use iwilldo_core::{
    CommandId, Event,
    event::{NavEvent, SplitDirection},
};

use super::MainView;
use crate::geometry::{Geometry, Input};

/// How much of the divider's surroundings grabs it.
const GRAB: f32 = 11.;

/// The divider while it is dragged, and until the core has the new share.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Divider {
    /// The plan's share, 0–1.
    share: f32,
    /// The button is still down.
    pub(crate) held: bool,
    /// The pointer moved: a click alone changes nothing.
    moved: bool,
}

impl MainView {
    pub(crate) fn left_visible(&self) -> bool {
        self.vm.layout.sources_visible && !self.vm.layout.zen
    }

    pub(crate) fn detail_visible(&self) -> bool {
        self.vm.layout.detail_visible && !self.vm.layout.zen && self.vm.detail.is_some()
    }

    /// How the panes share the window now.
    pub(crate) fn geometry(&self, window: &Window) -> Geometry {
        let layout = &self.vm.layout;
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let detail = if self.detail_visible() {
            width * f32::from(self.config.layout.detail_width) / 100.
        } else {
            0.
        };
        Geometry::new(&Input {
            width,
            height: f32::from(size.height) - self.chrome.get(),
            detail,
            left: self.left_visible(),
            stash: self.vm.sources.stash.is_some(),
            lists: self.vm.sources.lists.len(),
            tree_percent: f32::from(self.config.layout.sources_width),
            tree_sized: self.config.layout.sources_width
                != iwilldo_config::Layout::default().sources_width,
            split: layout.split,
            share: self
                .divider
                .map_or(layout.plan_share as f32 / 100., |d| d.share),
        })
    }

    /// The left side and the plan, in the split's direction.
    pub(crate) fn render_split(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let geometry = self.geometry(window);
        let left = self
            .left_visible()
            .then(|| self.render_sources(&geometry, cx));
        let stacked = self.vm.layout.split == SplitDirection::Stacked;
        let divided = left.is_some();
        let plan = self.render_plan(&geometry, cx);
        let bounds = Rc::clone(&self.split_bounds);
        let chrome = Rc::clone(&self.chrome);
        let held = self.divider.is_some_and(|d| d.held);
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .when(stacked, |d| d.flex_col())
            .child(
                canvas(
                    move |b, window, _| {
                        bounds.set(b);
                        // What the bars leave: known once painted (the
                        // status bar grows with a selection or a toast).
                        let around = f32::from(window.viewport_size().height - b.size.height);
                        if (around - chrome.get()).abs() > 0.5 {
                            chrome.set(around);
                            window.on_next_frame(|window, _| window.refresh());
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .children(left)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .map(|d| {
                        if stacked {
                            d.w_full().h(px(geometry.plan_height))
                        } else {
                            d.h_full().w(px(geometry.plan_width))
                        }
                    })
                    .when(!divided, |d| d.size_full())
                    .when(divided, |d| {
                        d.border_color(theme.border).map(|d| {
                            if stacked {
                                d.border_t_1()
                            } else {
                                d.border_l_1()
                            }
                        })
                    })
                    .child(plan)
                    .when(divided, |d| d.child(self.render_divider(stacked, cx))),
            )
            // While the divider is held nothing under the pointer reacts,
            // and the cursor stays what it is on the divider.
            .when(held, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor(resize_cursor(stacked)),
                )
            })
            .into_any_element()
    }

    /// The divider: a strip over the plan's edge, wider than the line it
    /// moves, with a grip in its middle.
    fn render_divider(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let held = self.divider.is_some_and(|d| d.held);
        let view = cx.entity().downgrade();
        let bounds = Rc::clone(&self.split_bounds);
        let line = div()
            .absolute()
            .map(|d| {
                let middle = px((GRAB - 3.) / 2.);
                if stacked {
                    d.top(middle).left_0().w_full().h(px(3.))
                } else {
                    d.left(middle).top_0().h_full().w(px(3.))
                }
            })
            .flex()
            .items_center()
            .justify_center()
            .when(held, |d| d.bg(theme.primary))
            .group_hover("divider", |s| s.bg(theme.primary.opacity(0.6)))
            .child(
                div()
                    .rounded_full()
                    .bg(theme.muted_foreground.opacity(0.7))
                    .map(|d| {
                        if stacked {
                            d.w(px(36.)).h(px(3.))
                        } else {
                            d.w(px(3.)).h(px(36.))
                        }
                    }),
            );
        let strip = div()
            .id("divider")
            .group("divider")
            .size_full()
            .occlude()
            .cursor(resize_cursor(stacked))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        this.divider = None;
                        this.command(CommandId::ResetSplit);
                    } else {
                        let geometry = this.geometry(window);
                        this.divider = Some(Divider {
                            share: share(&geometry, stacked),
                            held: true,
                            moved: false,
                        });
                    }
                    cx.notify();
                }),
            )
            .child(line)
            // The drag is followed over the whole window, whatever is
            // under the pointer.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, (), window, _| {
                        if !held {
                            return;
                        }
                        let up = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if !phase.capture() {
                                return;
                            }
                            let area = bounds.get();
                            let share = if stacked {
                                (area.bottom() - event.position.y) / area.size.height
                            } else {
                                (area.right() - event.position.x) / area.size.width
                            };
                            let _ = view.update(cx, |this, cx| {
                                this.move_divider(share);
                                cx.notify();
                            });
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                            if phase.capture() {
                                let _ = up.update(cx, |this, cx| {
                                    this.release_divider(window);
                                    cx.notify();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        let half = px(-(GRAB + 1.) / 2.);
        self.tracked(false, "divider", strip)
            .absolute()
            .map(|d| {
                if stacked {
                    d.top(half).left_0().w_full().h(px(GRAB))
                } else {
                    d.left(half).top_0().h_full().w(px(GRAB))
                }
            })
            .into_any_element()
    }

    fn move_divider(&mut self, share: f32) {
        if let Some(divider) = self.divider.as_mut().filter(|d| d.held) {
            divider.share = share.clamp(0.15, 0.85);
            divider.moved = true;
        }
    }

    /// The divider was let go: the share it shows is the core's to keep.
    /// The live share stays until the core's next view model has it.
    fn release_divider(&mut self, window: &Window) {
        let Some(divider) = self.divider.filter(|d| d.held) else {
            return;
        };
        if !divider.moved {
            self.divider = None;
            return;
        }
        let percent = self.geometry(window).percent(self.vm.layout.split);
        self.divider = Some(Divider {
            share: percent as f32 / 100.,
            held: false,
            ..divider
        });
        self.send(Event::Nav(NavEvent::SetPlanShare { percent }));
    }
}

fn share(geometry: &Geometry, stacked: bool) -> f32 {
    if stacked {
        geometry.plan_height / geometry.height.max(1.)
    } else {
        geometry.plan_width / geometry.width.max(1.)
    }
}

fn resize_cursor(stacked: bool) -> CursorStyle {
    if stacked {
        CursorStyle::ResizeUpDown
    } else {
        CursorStyle::ResizeLeftRight
    }
}
