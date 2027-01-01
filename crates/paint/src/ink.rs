//! The ink of a box with its descendants: the bounding box that the percentages and
//! the fractions of a `filter` element refer to outside of inline SVG (Filter Effects 1
//! §8, <https://drafts.fxtf.org/filter-effects-1/#FilterEffectsRegion>, says the border
//! box; Chrome 159 takes what the box paints, ADR 0215).
//!
//! Measured: the border boxes, the text, the shadows (three standard deviations of the
//! blur), the outlines and the output of filters count, for descendants too, also for
//! positioned, transformed, transparent and hidden ones and for those that paint nothing.
//! What `overflow` cuts away does not count.
//!
//! Departure: the content of an `<svg>` with visible overflow does not count beyond its
//! box.

use std::cell::Cell;

use swb_layout::svg::BoxEffectsPass;
use swb_layout::{BoxFragment, Fragment, Rect, Size, transform_matrix};
use swb_style::{BoxShadow, ComputedStyle, FilterFunction, OutlineStyle};

/// The most fragments that the boxes of one display list look at: each box with a
/// filter looks at all of its descendants.
pub(crate) const MAX_FRAGMENTS: usize = 1_000_000;

/// The ink of boxes.
pub(crate) struct Ink<'a> {
    effects: &'a BoxEffectsPass<'a>,
    /// The fragments that are left.
    left: &'a Cell<usize>,
}

impl<'a> Ink<'a> {
    pub(crate) fn new(effects: &'a BoxEffectsPass<'a>, left: &'a Cell<usize>) -> Self {
        Ink { effects, left }
    }

    /// The ink of `b`, before its own filter and transform, in the space of its border
    /// box. `None` past the limit.
    pub(crate) fn of(&self, b: &BoxFragment) -> Option<Rect> {
        self.left.set(self.left.get().checked_sub(1)?);
        let border = Rect::new(0.0, 0.0, b.border_rect.width, b.border_rect.height);
        let mut own = border;
        for shadow in b.style.box_shadow.iter().filter(|s| !s.inset) {
            own = own.union(&shadow_of(&border, shadow));
        }
        if b.style.outline_width > 0.0 && b.style.outline_style != OutlineStyle::None {
            own = own.union(&border.outset(b.style.outline_width + b.style.outline_offset));
        }
        let mut content: Option<Rect> = None;
        for child in b.children.iter().filter(|child| !child.is_ellipsized()) {
            let ink = match child {
                Fragment::Text(text) => text_ink(&text.style, text.rect),
                Fragment::Box(child) => self.of_child(child)?,
            };
            content = Some(content.map_or(ink, |content| content.union(&ink)));
        }
        let content = content.and_then(|content| clipped(b, content));
        Some(content.map_or(own, |content| own.union(&content)))
    }

    /// The ink of `child` in the space of its parent.
    fn of_child(&self, child: &BoxFragment) -> Option<Rect> {
        let mut ink = self.of(child)?;
        let size = Size::new(child.border_rect.width, child.border_rect.height);
        if child.style.has_filter() {
            let functions = (self.effects).filter(&child.style.filter, size, || Some(ink));
            ink = filtered(ink, functions.as_deref().unwrap_or_default());
        }
        let ink = ink.translate(child.border_rect.origin());
        Some(match transform_matrix(child, child.border_rect) {
            Some(matrix) => matrix.map_visible(&ink),
            None => ink,
        })
    }
}

/// The part of `content` that the `overflow` of `b` shows.
fn clipped(b: &BoxFragment, content: Rect) -> Option<Rect> {
    let (x, y) = (b.style.clips_x(), b.style.clips_y());
    if !(x || y) {
        return Some(content);
    }
    let edges = b.padding_rect().relative_to(b.border_rect.origin());
    let window = Rect::new(
        if x { edges.x } else { content.x },
        if y { edges.y } else { content.y },
        if x { edges.width } else { content.width },
        if y { edges.height } else { content.height },
    );
    content.intersection(&window)
}

/// Where the blurred `shadow` of `rect` has ink.
fn shadow_of(rect: &Rect, shadow: &BoxShadow) -> Rect {
    // The standard deviation is half of the blur radius.
    let reach = shadow.spread + 1.5 * shadow.blur.max(0.0);
    rect.outset(reach)
        .translate(swb_layout::Point::new(shadow.x, shadow.y))
}

fn text_ink(style: &ComputedStyle, rect: Rect) -> Rect {
    let mut ink = rect;
    for shadow in style.text_shadow.iter() {
        let moved = rect.translate(swb_layout::Point::new(shadow.x, shadow.y));
        ink = ink.union(&moved.outset(1.5 * shadow.blur.max(0.0)));
    }
    ink
}

/// How far a blur reaches, in standard deviations: three box blurs of the width
/// 3 · √(2π) / 4 (Chrome 159 rounds that to device px, which are not known here).
const BLUR: f32 = 2.82;

/// The output of `functions` for `ink`.
fn filtered(ink: Rect, functions: &[FilterFunction]) -> Rect {
    let mut ink = ink;
    for function in functions {
        match function {
            FilterFunction::Blur(sigma) => ink = ink.outset(BLUR * sigma.max(0.0)),
            FilterFunction::DropShadow(s) => {
                let moved = ink.translate(swb_layout::Point::new(s.x, s.y));
                ink = ink.union(&moved.outset(BLUR * s.blur.max(0.0)));
            }
            FilterFunction::Graph(graph) => {
                let [x, y, width, height] = graph.region;
                ink = Rect::new(x, y, width, height);
            }
            _ => {}
        }
    }
    ink
}
