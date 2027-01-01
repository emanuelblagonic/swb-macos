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

use super::draw::Viewport;
use super::viewport::view_box;
use super::{Builder, MAX_DEPTH, attribute_length, is_inside_svg};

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
    /// The viewport, if it does not need the layout of the `<svg>`.
    pub(super) fn known(&self) -> Option<Viewport> {
        self.viewport
    }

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
        let svg = self.svg_around(node);
        Home {
            svg,
            viewport: svg.and_then(|svg| self.viewport_of(svg, 0)),
        }
    }

    /// The nearest `<svg>` around `node`.
    fn svg_around(&self, node: NodeId) -> Option<NodeId> {
        self.doc.ancestors(node).find(|&n| {
            let element = self.doc.element(n);
            element.is_some_and(|e| e.name.ns == ns!(svg) && &**e.local_name() == "svg")
        })
    }

    /// The viewport that the `<svg>` element `svg` gives its content, if it needs
    /// no layout.
    fn viewport_of(&self, svg: NodeId, depth: usize) -> Option<Viewport> {
        let e = self.doc.element(svg)?;
        if let Some(b) = view_box(e) {
            return Some(Viewport::of(b.width, b.height));
        }
        let style = self.styles.get(svg)?;
        if !is_inside_svg(self.doc, svg) {
            return content_size(style);
        }
        // Only its attributes give the size of a nested `<svg>`.
        let size = |name: &str| {
            let length = attribute_length(e, name, style.font_size);
            length.unwrap_or(LengthPercentage::Percent(1.0))
        };
        let around = self.svg_around(svg).filter(|_| depth < MAX_DEPTH);
        let around = || around.and_then(|svg| self.viewport_of(svg, depth + 1));
        let (width, height) = (size("width"), size("height"));
        let around = match (&width, &height) {
            (LengthPercentage::Px(_), LengthPercentage::Px(_)) => Viewport::default(),
            _ => around()?,
        };
        let used = |length: LengthPercentage, basis: f32| length.resolve(basis).max(0.0);
        Some(Viewport::of(
            used(width, around.width),
            used(height, around.height),
        ))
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
