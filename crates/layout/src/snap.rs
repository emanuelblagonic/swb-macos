//! The snap containers of a layout and their snap areas (CSS Scroll Snap 1,
//! <https://drafts.csswg.org/css-scroll-snap-1/>; ADR 0077 section 13): where
//! the boxes with `scroll-snap-align` are in the content of the nearest scroll
//! container above them. The engine chooses the snap position
//! (`swb-engine`, `snap.rs`).
//!
//! The walk runs only for a document that has a scroll container with
//! `scroll-snap-type` (the engine looks for one with [`is_snap_container`]
//! first). The root element's `scroll-snap-type` is the viewport's; the
//! `body`'s counts for nothing unless it is a scroll container itself
//! (measured in Chromium 148).

use swb_dom::NodeId;
use swb_style::{InertStyle, Position, SnapAlign, SnapAxis, SnapStop, SnapType};

use crate::fragment::{BoxFragment, Fragment, FragmentTree};
use crate::geom::{Matrix, Point, Rect, Size};
use crate::positioned::{
    is_absolute_containing_block, is_fixed_containing_block, transform_matrix,
};

/// A scroll container that snaps.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapContainer {
    /// The element of the scroll container; `None` for the viewport (the
    /// root element's `scroll-snap-type`).
    pub node: Option<NodeId>,
    /// Snaps horizontally.
    pub x: bool,
    /// Snaps vertically.
    pub y: bool,
    /// `mandatory`; false is `proximity`.
    pub mandatory: bool,
    /// The `scroll-padding` in px: top, right, bottom, left.
    pub padding: [f32; 4],
    /// The snap areas in tree order.
    pub areas: Vec<SnapArea>,
}

/// A box that a scroll container snaps to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapArea {
    /// The element.
    pub node: NodeId,
    /// The border box with `scroll-margin`, from the origin of the scroll
    /// container's padding box when it is not scrolled.
    pub rect: Rect,
    /// The alignment on the horizontal axis (the inline axis).
    pub x: SnapAlign,
    /// The alignment on the vertical axis.
    pub y: SnapAlign,
    /// `scroll-snap-stop: always`.
    pub stop: bool,
}

/// True if `b` is a scroll container that snaps, or the root element of a
/// viewport that does.
pub fn is_snap_container(b: &BoxFragment) -> bool {
    b.style.rare().scroll_snap_type.is_some()
        && b.pseudo.is_none()
        && b.node.is_some()
        && (b.is_root || b.scrollable_overflow.is_some())
}

/// Which snap container the boxes below a box belong to: those in flow,
/// those that are absolutely positioned and those that are fixed. An index
/// into the containers with the origin of its padding box and the
/// transforms below it; `None` below a scroll container that does not snap
/// (its boxes snap to nothing further up).
#[derive(Clone, Copy)]
struct Above {
    flow: Option<Place>,
    absolute: Option<Place>,
    fixed: Option<Place>,
}

/// A snap container seen from a box in it.
#[derive(Clone, Copy)]
struct Place {
    index: usize,
    /// The origin of its padding box in layout coordinates.
    origin: Point,
    /// The transforms of the boxes between it and the current box, in
    /// layout coordinates.
    matrix: Matrix,
}

/// The snap containers of `tree` with their snap areas.
pub fn snap_containers(tree: &FragmentTree) -> Vec<SnapContainer> {
    let mut out = Vec::new();
    for root in tree.roots() {
        let mut above = Above {
            flow: None,
            absolute: None,
            fixed: None,
        };
        if root.is_root
            && let Some(kind) = root.style.rare().scroll_snap_type
        {
            let place = Place {
                index: out.len(),
                origin: Point::default(),
                matrix: Matrix::IDENTITY,
            };
            out.push(container(None, root, kind, tree.viewport));
            above.flow = Some(place);
            above.absolute = Some(place);
        }
        visit(root, Point::default(), above, &mut out);
    }
    out
}

/// The snap container for the style of `b` with the scrollport `port`.
fn container(node: Option<NodeId>, b: &BoxFragment, kind: SnapType, port: Size) -> SnapContainer {
    let [top, right, bottom, left] = InertStyle::scroll_padding(&b.style);
    let side = |v: Option<swb_style::LengthPercentage>, size: f32| {
        v.map_or(0.0, |v| v.resolve(size).max(0.0))
    };
    SnapContainer {
        node,
        x: matches!(kind.axis, SnapAxis::X | SnapAxis::Inline | SnapAxis::Both),
        y: matches!(kind.axis, SnapAxis::Y | SnapAxis::Block | SnapAxis::Both),
        mandatory: kind.mandatory,
        padding: [
            side(top, port.height),
            side(right, port.width),
            side(bottom, port.height),
            side(left, port.width),
        ],
        areas: Vec::new(),
    }
}

/// Collects the containers and the areas in `b`, whose parent has the
/// border-box origin `origin` in layout coordinates (not scrolled).
fn visit(b: &BoxFragment, origin: Point, above: Above, out: &mut Vec<SnapContainer>) {
    let rect = b.border_rect.translate(origin);
    let mut own = match b.style.position {
        Position::Fixed => above.fixed,
        Position::Absolute => above.absolute,
        _ => above.flow,
    };
    let mut below = above;
    if b.style.position == Position::Fixed {
        below.absolute = above.fixed;
    }
    if let Some(matrix) = transform_matrix(b, rect) {
        for place in [
            &mut own,
            &mut below.flow,
            &mut below.absolute,
            &mut below.fixed,
        ]
        .into_iter()
        .flatten()
        {
            place.matrix = place.matrix.multiply(&matrix);
        }
    }
    area(b, rect, own, out);
    below.flow = own;
    if !b.is_root && b.scrollable_overflow.is_some() {
        // The boxes in a scroll container snap to it or to nothing.
        below.flow = b.style.rare().scroll_snap_type.map(|kind| {
            let port = b.scrollport();
            out.push(container(
                b.node.filter(|_| b.pseudo.is_none()),
                b,
                kind,
                Size::new(port.width, port.height),
            ));
            Place {
                index: out.len() - 1,
                origin: rect.origin() + port.origin(),
                matrix: Matrix::IDENTITY,
            }
        });
    }
    if is_absolute_containing_block(b) || b.in_positioned_inline {
        below.absolute = below.flow;
    }
    if is_fixed_containing_block(b) {
        below.fixed = below.flow;
    }
    for child in b.children.iter() {
        if let Fragment::Box(child) = child {
            visit(child, rect.origin(), below, out);
        }
    }
}

/// Adds the snap area of `b`, if it has one, to its container. The
/// fragments of an element that is split across lines are one area.
fn area(b: &BoxFragment, rect: Rect, place: Option<Place>, out: &mut [SnapContainer]) {
    let rare = b.style.rare();
    let [block, inline] = rare.scroll_snap_align;
    if (block, inline) == (SnapAlign::None, SnapAlign::None) || b.pseudo.is_some() {
        return;
    }
    let (Some(node), Some(place)) = (b.node, place) else {
        return;
    };
    let Some(container) = out.get_mut(place.index) else {
        return;
    };
    let [top, right, bottom, left] = InertStyle::scroll_margin(&b.style);
    let painted = place
        .matrix
        .map_rect(&rect)
        .translate(Point::default() - place.origin);
    let rect = Rect::new(
        painted.x - left,
        painted.y - top,
        (painted.width + left + right).max(0.0),
        (painted.height + top + bottom).max(0.0),
    );
    if ![rect.x, rect.y, rect.width, rect.height]
        .iter()
        .all(|v| v.is_finite())
    {
        return;
    }
    if let Some(last) = container.areas.last_mut()
        && last.node == node
    {
        last.rect = last.rect.union(&rect);
        return;
    }
    container.areas.push(SnapArea {
        node,
        rect,
        x: inline,
        y: block,
        stop: rare.scroll_snap_stop == SnapStop::Always,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::layout_html;

    fn containers(html: &str) -> Vec<SnapContainer> {
        snap_containers(&layout_html(html).tree)
    }

    #[test]
    fn areas_belong_to_the_nearest_scroll_container() {
        let found = containers(
            "<style>body{margin:0} .a{scroll-snap-align:start end; width:100px; height:50px}</style>
             <div style='overflow:auto; border:5px solid; width:200px; height:100px;
                         scroll-snap-type:x mandatory; scroll-padding:10px 5%'>
               <div class=a></div>
               <div style='overflow:hidden; height:60px'><div class=a></div></div>
               <div class=a style='position:absolute; left:0; top:0'></div>
               <div class=a style='transform:translate(30px, 0); scroll-margin-left:7px;
                                   scroll-snap-stop:always'></div>
             </div>",
        );
        let [c] = &found[..] else {
            panic!("{found:?}");
        };
        assert!(c.x && !c.y && c.mandatory);
        assert_eq!(c.padding, [10.0, 10.0, 10.0, 10.0]);
        let rects: Vec<_> = c.areas.iter().map(|a| (a.rect, a.stop)).collect();
        assert_eq!(
            rects,
            [
                (Rect::new(0.0, 0.0, 100.0, 50.0), false),
                (Rect::new(23.0, 110.0, 107.0, 50.0), true),
            ]
        );
        assert_eq!(
            (c.areas[0].x, c.areas[0].y),
            (SnapAlign::End, SnapAlign::Start)
        );
    }

    /// The engine looks for a snap container with [`is_snap_container`] while it walks the
    /// tree for the scroll containers anyway; a document without one pays no more.
    #[test]
    fn a_document_without_a_snap_container_has_none() {
        let laid_out = layout_html(
            "<style>body{margin:0} .a{scroll-snap-align:start;height:50px} \
             .s{overflow:auto;height:100px} #t{scroll-snap-type:x mandatory}</style>
             <div class=s><div class=a></div><div class=a style='height:300px'></div></div>
             <div id=t style='height:100px'><div class=a></div></div>",
        );
        let mut found = 0;
        laid_out.tree.walk(|fragment, _| {
            if let crate::fragment::FragmentRef::Box(b) = fragment {
                found += usize::from(is_snap_container(b));
            }
        });
        // Areas without a container, and a type on a box that does not scroll.
        assert_eq!(found, 0);
        assert_eq!(snap_containers(&laid_out.tree).len(), 0);
    }

    /// The `body`'s type is not the viewport's (Chromium 148: `viewport-body-only`).
    #[test]
    fn the_type_of_the_body_is_not_the_viewports() {
        let found = containers(
            "<style>body{margin:0;scroll-snap-type:y mandatory} div{scroll-snap-align:start;height:500px}</style>
             <div></div><div></div>",
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn the_viewport_snaps_with_the_type_of_the_root() {
        let found = containers(
            "<style>html{scroll-snap-type:y proximity} body{margin:0}
             div{scroll-snap-align:start; height:500px}</style>
             <div></div><div></div><div style='position:fixed'></div>",
        );
        let [c] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!((c.node, c.y, c.mandatory), (None, true, false));
        let tops: Vec<f32> = c.areas.iter().map(|a| a.rect.y).collect();
        assert_eq!(tops, [0.0, 500.0]);
    }
}
