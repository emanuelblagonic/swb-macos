//! Painting of boxes in multi-column layout (ADR 0177): the lines between
//! the columns, and the backgrounds, borders and shadows of a box that
//! continues in several columns.
//!
//! `box-decoration-break: slice` (CSS Fragmentation 3 §5.4,
//! <https://www.w3.org/TR/css-break-3/#break-decoration>): the box is
//! painted as if it were not broken, and each piece shows its part. A box
//! with a plain color and solid borders looks the same when each piece is
//! painted alone (its border is zero at a break), so only the others need the
//! clip at the edges of the piece.

use swb_layout::{BoxContent, BoxFragment, Edges, Point, Rect, has_rounded_corner};
use swb_style::{BorderStyle, ComputedStyle, Visibility};

use super::{Builder, resolve_radii};
use crate::display_list::DisplayItem;

/// The whole box around `b`, if `b` is a piece of a box in several columns
/// and does not look the same when it is painted alone.
pub(super) fn whole_box(b: &BoxFragment) -> Option<BoxFragment> {
    let slice = b.slice()?;
    let whole = slice.whole_box(b);
    let plain = !matches!(b.content, BoxContent::Table(_)) && is_plain(&whole);
    (!plain).then_some(whole)
}

/// True for a box with a background color and solid borders only.
fn is_plain(b: &BoxFragment) -> bool {
    let style = &b.style;
    let solid = |width: f32, line: BorderStyle| width <= 0.0 || line == BorderStyle::Solid;
    style.box_shadow.is_empty()
        && style.rare().border_image_source.is_none()
        && style.background_image.iter().all(Option::is_none)
        && solid(b.border.top, style.border_top_style)
        && solid(b.border.right, style.border_right_style)
        && solid(b.border.bottom, style.border_bottom_style)
        && solid(b.border.left, style.border_left_style)
        && !has_rounded_corner(&resolve_radii(style, b.border_rect))
}

/// The area in which the piece `b`, whose border box is `rect`, shows its
/// box: it ends at the breaks, and the shadows go beyond the other edges.
pub(super) fn cut(b: &BoxFragment, rect: Rect) -> Option<Rect> {
    let slice = b.slice()?;
    let ink = shadow_extent(&b.style);
    let is_first = slice.offset() <= 0.0;
    let is_last = slice.index + 1 == slice.pieces.len() && slice.after <= 0.0;
    Some(rect.inset(&Edges {
        top: if is_first { -ink } else { 0.0 },
        right: -ink,
        bottom: if is_last { -ink } else { 0.0 },
        left: -ink,
    }))
}

/// How far the outer shadows of a box reach at most.
fn shadow_extent(style: &ComputedStyle) -> f32 {
    style
        .box_shadow
        .iter()
        .filter(|s| !s.inset)
        .map(|s| s.x.abs().max(s.y.abs()) + s.spread.max(0.0) + 2.0 * s.blur + 1.0)
        .fold(0.0, f32::max)
}

impl Builder<'_> {
    /// The lines between the columns of `b`, whose border box starts at
    /// `origin`: above its background, below its content (CSS Multicol 1
    /// §5, <https://www.w3.org/TR/css-multicol-1/#column-gaps-and-rules>).
    pub(super) fn column_rules(&mut self, b: &BoxFragment, origin: Point) {
        if b.column_rules().is_empty() || b.style.visibility != Visibility::Visible {
            return;
        }
        let rare = b.style.rare();
        let color = rare.column_rule_color.resolve(b.style.color);
        // The styles look as for collapsed borders (§5.3).
        let style = match rare.column_rule_style {
            BorderStyle::Inset => BorderStyle::Ridge,
            BorderStyle::Outset => BorderStyle::Groove,
            other => other,
        };
        for rule in b.column_rules() {
            self.list.push(DisplayItem::Border {
                rect: rule.translate(origin),
                widths: [0.0, 0.0, 0.0, rule.width],
                colors: [color; 4],
                styles: [style; 4],
                radii: [(0.0, 0.0); 4],
            });
        }
    }
}
