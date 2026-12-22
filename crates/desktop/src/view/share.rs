//! A week's column: seven days one above the other that share the height by
//! what their rows need ([`crate::geometry::share_heights`]). Flexbox can't
//! say "take from the days with room to spare first", so this measures the
//! days and places them itself.

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Style, Window, point, px, relative, size,
};

pub(crate) struct ShareColumn {
    children: Vec<AnyElement>,
    /// The least height of a child.
    min: Pixels,
}

/// `children` one above the other, filling the parent's height (or more,
/// where they don't fit at `min` each: put it in a scrolling container).
pub(crate) fn share_column(children: Vec<AnyElement>, min: Pixels) -> ShareColumn {
    ShareColumn { children, min }
}

impl Element for ShareColumn {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        style.min_size.height = (self.min * self.children.len() as f32).into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = AvailableSpace::Definite(bounds.size.width);
        let needs: Vec<f32> = self
            .children
            .iter_mut()
            .map(|child| {
                let needed =
                    child.layout_as_root(size(width, AvailableSpace::MinContent), window, cx);
                f32::from(needed.height)
            })
            .collect();
        let heights = crate::geometry::share_heights(
            f32::from(bounds.size.height),
            &needs,
            f32::from(self.min),
        );
        // Edges on whole pixels, so the lines between days stay sharp.
        let mut end = 0.;
        let mut top = px(0.);
        for (child, height) in self.children.iter_mut().zip(heights) {
            end += height;
            let bottom = px(end.round());
            child.prepaint_as_root(
                bounds.origin + point(px(0.), top),
                size(width, AvailableSpace::Definite(bottom - top)),
                window,
                cx,
            );
            top = bottom;
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}
