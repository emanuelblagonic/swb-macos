//! The content of an inline `<svg>` with the HTML of its `foreignObject` elements (ADR 0225):
//! each is the box of a child fragment, painted at its place among the shapes as a stacking
//! context of its own.

use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::svg::SvgContent;
use swb_layout::{Ancestry, BoxContent, BoxFragment, Fragment, Matrix, Point, Rect};

use super::Builder;
use crate::display_list::DisplayItem;
use crate::inline_svg::{Canvas, transform_group};

/// Paints the content `svg` of the box `b`, whose parent has its border box at `origin`.
/// `ancestry` is that of `b`.
pub(super) fn paint(
    builder: &mut Builder<'_>,
    (b, svg): (&BoxFragment, &Arc<SvgContent>),
    origin: Point,
    ancestry: &Ancestry,
) {
    let content = b.content_rect().translate(origin);
    let scale = builder.scale;
    if b.children.is_empty() {
        crate::inline_svg::paint(&mut Items(builder), svg, &b.style, content, scale);
        return;
    }
    let rect = b.border_rect.translate(origin);
    let groups = ancestry.group_transforms(b, rect);
    // The children of an `<svg>` do not scroll with it, but an absolutely positioned box in
    // them can be in the containing block of a scroll container outside.
    let (at, scroll) = (builder.scroll).enter(b, rect.origin(), builder.offsets);
    let outer = std::mem::replace(&mut builder.scroll, scroll);
    let mut canvas = WithHtml {
        children: b.children.iter(),
        at,
        content,
        ancestry: (ancestry.enter(b, rect, &groups, Point::default())).into_owned(),
        builder,
    };
    crate::inline_svg::paint(&mut canvas, svg, &b.style, content, scale);
    builder.scroll = outer;
}

/// The list of a builder, for a content without HTML.
struct Items<'b, 'a>(&'b mut Builder<'a>);

impl Canvas for Items<'_, '_> {
    fn push(&mut self, item: DisplayItem) {
        self.0.list.push(item);
    }

    fn html(&mut self, _: NodeId, _: &Matrix) {}
}

struct WithHtml<'b, 'a, 'f> {
    builder: &'b mut Builder<'a>,
    /// The boxes that are not painted yet.
    children: std::slice::Iter<'f, Fragment>,
    /// The place of the border box of the `<svg>` in the list, and its content box.
    at: Point,
    content: Rect,
    /// The ancestry of the children.
    ancestry: Ancestry,
}

impl Canvas for WithHtml<'_, '_, '_> {
    fn push(&mut self, item: DisplayItem) {
        self.builder.list.push(item);
    }

    fn html(&mut self, node: NodeId, to_list: &Matrix) {
        let child = self.children.find_map(|child| match child {
            Fragment::Box(b)
                if b.node == Some(node) && matches!(b.content, BoxContent::SvgHtml(_)) =>
            {
                Some(b)
            }
            _ => None,
        });
        let Some(child) = child else {
            return;
        };
        // The matrix of the box leads to the content box where layout put it. The content is
        // drawn from a whole pixel, and in the group of a filter in other coordinates.
        let moved = to_list.multiply(&Matrix::translate(-self.content.x, -self.content.y));
        let plain = moved.is_translation();
        let at = if plain {
            Point::new(self.at.x + moved.e, self.at.y + moved.f)
        } else {
            self.builder.list.push(transform_group(moved));
            self.at
        };
        self.builder.contexts.push(Vec::new());
        self.builder
            .box_contents(child, at, &[], &self.ancestry, true);
        self.builder.contexts.pop();
        if !plain {
            self.builder.list.push(DisplayItem::PopTransform);
        }
    }
}
