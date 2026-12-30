//! What the percentages in a definition refer to: a clip path, a paint server
//! or a mask of inline SVG.
//!
//! The specifications say "the nearest SVG viewport" of the element that has
//! the length. Chrome 159 takes it at its word (measured): the lengths of the
//! definition and of its content are percentages of the viewport of the `<svg>`
//! that the definition is in, not of that of the element that uses it; also
//! with `objectBoundingBox` units, where 50% of a viewport 100 wide is 50 times
//! the bounding box, and also in the content of a pattern with a `viewBox`.
//!
//! The definition is often in another `<svg>`, in many pages one of the size 0.
//! The commands of an `<svg>` are made without the layout of the others, so
//! the size of another one is read from its styles.

use swb_dom::{NodeId, ns};
use swb_style::{BoxSizing, ComputedStyle, LengthPercentage, Size};

use super::Builder;
use super::draw::Viewport;
use super::viewport::view_box;

/// The `<svg>` that a definition is in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Home {
    /// The nearest `<svg>` element around the definition.
    svg: Option<NodeId>,
    /// Its viewport, if its `viewBox` or its styles give it. `None` for sizes
    /// that need its layout (a percentage).
    viewport: Option<Viewport>,
}

/// The `<svg>` whose commands are being made.
#[derive(Clone, Copy, Default)]
pub(super) struct Outer {
    pub(super) svg: Option<NodeId>,
    pub(super) viewport: Viewport,
}

impl Home {
    /// The viewport for the commands of `outer`.
    pub(super) fn viewport(&self, outer: &Outer) -> Viewport {
        if self.svg == outer.svg {
            return outer.viewport;
        }
        self.viewport.unwrap_or(outer.viewport)
    }
}

impl Builder<'_> {
    /// The `<svg>` that `node` is in.
    pub(super) fn home(&self, node: NodeId) -> Home {
        let svg = self.doc.ancestors(node).find(|&n| {
            let element = self.doc.element(n);
            element.is_some_and(|e| e.name.ns == ns!(svg) && &**e.local_name() == "svg")
        });
        let view_box = svg.and_then(|n| self.doc.element(n)).and_then(view_box);
        let viewport = match view_box {
            Some(b) => Some(Viewport::of(b.width, b.height)),
            None => svg
                .and_then(|n| self.styles.get(n))
                .and_then(|s| content_size(s)),
        };
        Home { svg, viewport }
    }
}

/// The size of the content box of an `<svg>` without a `viewBox` that `style`
/// gives without a layout: `auto` is the default size of a replaced element.
fn content_size(style: &ComputedStyle) -> Option<Viewport> {
    let px = |l: &LengthPercentage| match l {
        LengthPercentage::Px(px) => *px,
        _ => 0.0,
    };
    let size = |size: &Size, default: f32, edges: f32| match size {
        Size::Auto => Some(default),
        Size::LengthPercentage(LengthPercentage::Px(px)) => Some(match style.box_sizing {
            BoxSizing::ContentBox => *px,
            BoxSizing::BorderBox => (px - edges).max(0.0),
        }),
        _ => None,
    };
    let across = px(&style.padding_left)
        + px(&style.padding_right)
        + style.border_left_width
        + style.border_right_width;
    let down = px(&style.padding_top)
        + px(&style.padding_bottom)
        + style.border_top_width
        + style.border_bottom_width;
    Some(Viewport::of(
        size(&style.width, 300.0, across)?,
        size(&style.height, 150.0, down)?,
    ))
}
