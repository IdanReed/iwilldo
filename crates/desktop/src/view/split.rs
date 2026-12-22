//! The split: the left side (tree, the source's lists, the stash column)
//! and the plan, with the divider between them. The core keeps the plan's
//! share per mode and direction; dragging the divider moves it here, live,
//! and sends the share once it is released.

use std::rc::Rc;

use gpui::{
    AnyElement, Context, CursorStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, SharedString, Styled, Window,
    canvas, div, prelude::FluentBuilder, px,
};
use gpui_component::ActiveTheme;
use iwilldo_core::{
    CommandId, Event,
    event::{NavEvent, PaneId, SplitDirection},
};

use super::MainView;
use crate::geometry::{Geometry, Input};

/// How much of an edge's surroundings grabs it.
const GRAB: f32 = 11.;
/// From an edge's line to the start of its strip.
pub(crate) const HALF: Pixels = px((GRAB + 1.) / 2.);

/// A pane's edge while it is dragged, and until the core has the new width.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PaneDrag {
    pane: PaneId,
    /// Which of the pane's edges (the list columns have several).
    index: usize,
    /// Where the pointer took it, and how wide the pane was.
    from: Pixels,
    started: f32,
    width: f32,
    /// The button is still down.
    pub(crate) held: bool,
    /// The pointer moved: a click alone changes nothing.
    moved: bool,
}

type OnDown = Rc<dyn Fn(&mut MainView, &MouseDownEvent, &Window)>;
type OnMove = Rc<dyn Fn(&mut MainView, Point<Pixels>)>;
type OnRelease = Rc<dyn Fn(&mut MainView, &Window)>;

/// What an edge does when it is taken, dragged and let go.
struct Edge {
    down: OnDown,
    moved: OnMove,
    released: OnRelease,
}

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
        let sizes = &layout.sizes;
        // The edge being dragged, else what the core keeps.
        let sized = |pane: PaneId, kept: Option<u32>| match self.pane_drag {
            Some(drag) if drag.pane == pane => Some(drag.width),
            _ => kept.map(|permille| width * permille as f32 / 1000.),
        };
        let detail = if self.detail_visible() {
            sized(PaneId::Detail, sizes.detail)
                .unwrap_or(width * f32::from(self.config.layout.detail_width) / 100.)
        } else {
            0.
        };
        let tree = sized(PaneId::Tree, sizes.tree);
        Geometry::new(&Input {
            width,
            height: f32::from(size.height) - self.chrome.get(),
            detail,
            left: self.left_visible(),
            stash: self.vm.sources.stash.is_some(),
            lists: self.vm.sources.lists.len(),
            tree_percent: match tree {
                Some(tree) => tree / width.max(1.) * 100.,
                None => f32::from(self.config.layout.sources_width),
            },
            tree_sized: tree.is_some()
                || self.config.layout.sources_width
                    != iwilldo_config::Layout::default().sources_width,
            column: sized(PaneId::Section, sizes.section),
            stash_width: sized(PaneId::Stash, sizes.stash),
            split: layout.split,
            plan_flow: layout.plan_flow,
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

    /// The plan's divider: a strip over its edge, with a grip in its middle.
    fn render_divider(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        let bounds = Rc::clone(&self.split_bounds);
        let held = self.divider.is_some_and(|d| d.held);
        let on = Edge {
            down: Rc::new(move |this: &mut Self, event, window| {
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
            }),
            moved: Rc::new(move |this: &mut Self, at| {
                let area = bounds.get();
                this.move_divider(if stacked {
                    (area.bottom() - at.y) / area.size.height
                } else {
                    (area.right() - at.x) / area.size.width
                });
            }),
            released: Rc::new(Self::release_divider),
        };
        self.render_strip("divider".into(), stacked, held, true, on, cx)
            .map(|d| {
                if stacked {
                    d.top(-HALF).left_0()
                } else {
                    d.left(-HALF).top_0()
                }
            })
            .into_any_element()
    }

    /// A pane's edge, to be placed with its middle on the line it moves
    /// (`left(edge - HALF)`). `index` tells the edges of one pane apart.
    pub(crate) fn render_edge(
        &self,
        pane: PaneId,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let held = self
            .pane_drag
            .is_some_and(|d| d.held && d.pane == pane && d.index == index);
        let name = match pane {
            PaneId::Tree => "divider:tree".to_owned(),
            PaneId::Section => format!("divider:section:{index}"),
            PaneId::Stash => "divider:stash".to_owned(),
            PaneId::Detail => "divider:detail".to_owned(),
        };
        let on = Edge {
            down: Rc::new(move |this: &mut Self, event, window| {
                if event.click_count >= 2 {
                    this.pane_drag = None;
                    this.send(Event::Nav(NavEvent::SetPaneSize {
                        pane,
                        permille: None,
                    }));
                } else {
                    let width = this.geometry(window).pane(pane);
                    this.pane_drag = Some(PaneDrag {
                        pane,
                        index,
                        from: event.position.x,
                        started: width,
                        width,
                        held: true,
                        moved: false,
                    });
                }
            }),
            moved: Rc::new(|this: &mut Self, at| this.move_edge(at.x)),
            released: Rc::new(Self::release_edge),
        };
        self.render_strip(name, false, held, false, on, cx)
    }

    /// What every edge that drags is: a strip wider than the line it moves,
    /// which lights up under the pointer. The drag is followed over the
    /// whole window, whatever is under the pointer.
    fn render_strip(
        &self,
        name: String,
        stacked: bool,
        held: bool,
        grip: bool,
        on: Edge,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = cx.theme().clone();
        let view = cx.entity().downgrade();
        let group = SharedString::from(name.clone());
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
            .group_hover(group.clone(), |s| s.bg(theme.primary.opacity(0.6)))
            .when(grip, |d| {
                d.child(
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
                )
            });
        let Edge {
            down,
            moved,
            released,
        } = on;
        let strip = div()
            .id(group.clone())
            .group(group)
            .size_full()
            .occlude()
            .cursor(resize_cursor(stacked))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    down(this, event, window);
                    cx.notify();
                }),
            )
            .child(line)
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, (), window, _| {
                        if !held {
                            return;
                        }
                        let up = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase.capture() {
                                let _ = view.update(cx, |this, cx| {
                                    moved(this, event.position);
                                    cx.notify();
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                            if phase.capture() {
                                let _ = up.update(cx, |this, cx| {
                                    released(this, window);
                                    cx.notify();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            );
        self.tracked(false, name, strip).absolute().map(|d| {
            if stacked {
                d.w_full().h(px(GRAB))
            } else {
                d.h_full().w(px(GRAB))
            }
        })
    }

    /// While an edge is held nothing under the pointer reacts, and the
    /// cursor stays what it is on the edge.
    pub(crate) fn edge_shield(&self) -> Option<AnyElement> {
        self.pane_drag.filter(|d| d.held).map(|_| {
            div()
                .absolute()
                .inset_0()
                .occlude()
                .cursor(resize_cursor(false))
                .into_any_element()
        })
    }

    fn move_edge(&mut self, x: Pixels) {
        if let Some(drag) = self.pane_drag.as_mut().filter(|d| d.held) {
            let by = f32::from(x - drag.from);
            drag.width = drag.started
                + match drag.pane {
                    PaneId::Tree => by,
                    // Every column grows: the one that is held stays under
                    // the pointer.
                    PaneId::Section => by / (drag.index + 1) as f32,
                    PaneId::Stash | PaneId::Detail => -by,
                };
            drag.moved = true;
        }
    }

    /// The edge was let go: the width it shows is the core's to keep. The
    /// live width stays until the core's next view model has it.
    fn release_edge(&mut self, window: &Window) {
        let Some(drag) = self.pane_drag.filter(|d| d.held) else {
            return;
        };
        if !drag.moved {
            self.pane_drag = None;
            return;
        }
        let width = self.geometry(window).pane(drag.pane);
        self.pane_drag = Some(PaneDrag {
            width,
            held: false,
            ..drag
        });
        let share = width / f32::from(window.viewport_size().width).max(1.);
        self.send(Event::Nav(NavEvent::SetPaneSize {
            pane: drag.pane,
            permille: Some((share * 1000.).round() as u32),
        }));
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
