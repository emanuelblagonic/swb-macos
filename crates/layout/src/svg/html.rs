//! The `foreignObject` element in inline SVG: HTML in a rectangle of the drawing (SVG 2 §12.4,
//! <https://svgwg.org/svg2-draft/embedded.html#ForeignObjectElement>, ADR 0225).
//!
//! The element is a shape of the content for its place, its bounding box and its groups
//! (opacity, clip path, mask, filter), and a box with a block container for its HTML. The box
//! belongs to the replaced box of the `<svg>`, whose layout gives it its size. Its fragment
//! is a child of the fragment of the `<svg>` and has the matrix from the units of the HTML to
//! the content box as its content ([`BoxContent::SvgHtml`]), which acts as a transform
//! (`positioned.rs`). Paint draws it at its place among the shapes.

use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{
    AspectRatio, BoxSizing, Clear, ComputedStyle, Display, Float, LengthPercentage,
    LengthPercentageOrAuto, MaxSize, MixBlendMode, Position, Size as StyleSize, ZIndex,
};

use super::draw::Viewport;
use super::{Geometry, Node, SvgContent, resolve_point, shape_size};
use crate::LayoutContext;
use crate::block::{BoxEdges, ContainingBlock, layout_sized};
use crate::box_tree::{BuildContext, BuildState, IndependentBox};
use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::geom::{Matrix, Rect, Size};

/// The rectangle of a `foreignObject`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HtmlGeometry {
    x: LengthPercentage,
    y: LengthPercentage,
    width: LengthPercentage,
    height: LengthPercentage,
}

impl HtmlGeometry {
    pub(super) fn of(style: &ComputedStyle) -> HtmlGeometry {
        let g = style.svg_geometry();
        HtmlGeometry {
            x: g.x.clone(),
            y: g.y.clone(),
            width: shape_size(&style.width),
            height: shape_size(&style.height),
        }
    }

    /// The rectangle of the element in `viewport`.
    pub(super) fn area(&self, viewport: Viewport) -> Rect {
        let size = (viewport.width, viewport.height);
        let origin = resolve_point(&self.x, &self.y, size);
        let corner = resolve_point(&self.width, &self.height, size);
        Rect::new(origin.x, origin.y, corner.x.max(0.0), corner.y.max(0.0))
    }
}

/// The place of the box of a `foreignObject` in the content box of the `<svg>`.
pub(super) struct HtmlPlace {
    pub(super) node: NodeId,
    pub(super) size: Size,
    /// From the border box, with its corner at the origin, to the content box.
    pub(super) matrix: Matrix,
}

impl SvgContent {
    /// The `foreignObject` elements with their styles, in document order.
    fn html_elements(&self) -> impl Iterator<Item = (NodeId, &Arc<ComputedStyle>)> {
        self.nodes.iter().filter_map(|node| match node {
            Node::Shape(shape) if matches!(shape.geometry, Geometry::Html(_)) => {
                Some((shape.node?, &shape.style))
            }
            _ => None,
        })
    }
}

/// The boxes of the `foreignObject` elements of `content`.
pub(crate) fn build_boxes(
    ctx: &BuildContext<'_>,
    content: &SvgContent,
    state: &mut BuildState,
) -> Vec<IndependentBox> {
    let mut boxes = Vec::new();
    for (node, style) in content.html_elements() {
        let style = state.made.html.of(style);
        boxes.extend(crate::box_tree::build_html_of_svg(ctx, node, style, state));
    }
    boxes
}

/// The style of the box of a `foreignObject` with the style `style`: a block of a given size.
/// What paints or moves the element as a shape does not act on the box a second time.
pub(crate) fn box_style(style: &ComputedStyle) -> ComputedStyle {
    let initial = ComputedStyle::initial();
    let auto = || LengthPercentageOrAuto::Auto;
    let zero = || LengthPercentageOrAuto::LengthPercentage(LengthPercentage::ZERO);
    let mut out = style.clone();
    out.display = Display::Block;
    (out.position, out.float, out.clear) = (Position::Static, Float::None, Clear::None);
    (out.top, out.right, out.bottom, out.left) = (auto(), auto(), auto(), auto());
    (out.margin_top, out.margin_right) = (zero(), zero());
    (out.margin_bottom, out.margin_left) = (zero(), zero());
    (out.width, out.height) = (StyleSize::Auto, StyleSize::Auto);
    (out.min_width, out.min_height) = (initial.min_width.clone(), initial.min_height.clone());
    (out.max_width, out.max_height) = (MaxSize::None, MaxSize::None);
    out.box_sizing = BoxSizing::BorderBox;
    out.aspect_ratio = AspectRatio::AUTO;
    out.z_index = ZIndex::Auto;
    out.transform = Arc::clone(&initial.transform);
    (out.translate, out.rotate, out.scale) = (None, None, None);
    (out.opacity, out.mix_blend_mode) = (1.0, MixBlendMode::Normal);
    out.filter = initial.filter.clone();
    out.clip_path = initial.clip_path.clone();
    out.mask_image = Arc::clone(&initial.mask_image);
    out
}

/// Lays out `boxes`, the HTML of the `<svg>` with the fragment `svg`, and adds them to it.
// Never inlined: its caller is on the stack once for each level of nesting.
#[inline(never)]
pub(crate) fn lay_out(
    ctx: &mut LayoutContext<'_>,
    boxes: &[IndependentBox],
    svg: &mut BoxFragment,
) {
    let BoxContent::Svg(content) = &svg.content else {
        return;
    };
    let area = svg.content_rect();
    let at = (area.x - svg.border_rect.x, area.y - svg.border_rect.y);
    let mut places = (content.html_places(Size::new(area.width, area.height))).into_iter();
    let mut children = Vec::with_capacity(boxes.len());
    for ib in boxes {
        // An element below the limit of the depth has no box.
        let Some(place) = places.find(|place| ib.base.node == Some(place.node)) else {
            break;
        };
        let size = place.size;
        let cb = ContainingBlock {
            width: size.width,
            height: Some(size.height),
        };
        let edges = BoxEdges::resolve(&ib.base.style, cb.width).sum();
        let width = (size.width - edges.horizontal()).max(0.0);
        let height = (size.height - edges.vertical()).max(0.0);
        let mut child = layout_sized(ctx, ib, width, Some(height), cb);
        (child.border_rect.x, child.border_rect.y) = at;
        child.content = BoxContent::SvgHtml(place.matrix);
        children.push(Fragment::Box(child));
    }
    svg.placeholders |= crate::fragment::hold_placeholders(&children);
    svg.children = Arc::new(children);
}
