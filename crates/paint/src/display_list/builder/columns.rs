//! Painting of boxes in multi-column layout (ADR 0079): the rules between
//! the columns, and the decorations of a box that continues in several
//! columns (`box-decoration-break: slice`, CSS Fragmentation 3 §5.4,
//! <https://www.w3.org/TR/css-break-3/#break-decoration>).
//!
//! Chromium 148 (measured in `tools/probes/multi-column-paint.json`) paints
//! each piece with its own rectangle:
//!
//! - the borders of the piece (layout gives 0 at a break);
//! - the corner radii of the style, resolved against the piece, and 0 at a
//!   break;
//! - background layers that are positioned in the whole box (as if its
//!   pieces were below each other), inside the borders that the piece has,
//!   and painted in the piece;
//! - outer shadows that do not show a break edge; one with a negative
//!   spread has an edge there, as an inner shadow has (see below);
//! - inner shadows whose spread also runs along a break edge, but whose
//!   blur and offset do not;
//! - the whole border image, and the outline, around each piece.

use swb_layout::{BoxFragment, Edges, Point, Rect};
use swb_style::{BackgroundBox, BorderStyle, BoxShadow, Visibility};

use super::{Builder, resolve_radii, scale_radii, style_radii};
use crate::background::{BackgroundAreas, Positioning};
use crate::display_list::{DisplayItem, Radii};
use crate::{box_shadow, corner_shape};

/// Which edges of a box fragment are edges of its box, not column breaks:
/// (top, bottom). The bottom piece is the one that reaches the height of the
/// box: content that overflows can add pieces without a height after it.
fn real_edges(b: &BoxFragment) -> (bool, bool) {
    b.slice().map_or((true, true), |s| {
        (
            s.offset() <= 0.0,
            s.offset() + b.border_rect.height >= s.total() - 0.01,
        )
    })
}

/// The corner radii of the fragment `b`, whose border box is `rect`: those
/// of the style against `rect`, and square corners at a column break.
pub(crate) fn box_radii(b: &BoxFragment, rect: Rect) -> Radii {
    let (top, bottom) = real_edges(b);
    if top && bottom {
        return resolve_radii(&b.style, rect);
    }
    let mut radii = style_radii(&b.style, rect);
    let [top_left, top_right, bottom_right, bottom_left] = &mut radii;
    if !top {
        (*top_left, *top_right) = ((0.0, 0.0), (0.0, 0.0));
    }
    if !bottom {
        (*bottom_right, *bottom_left) = ((0.0, 0.0), (0.0, 0.0));
    }
    scale_radii(radii, rect)
}

/// Moves the positioning areas of the background of a piece to those of the
/// whole box. `border_rect` is the border box of the piece (the grid of a
/// table).
pub(super) fn position_in_box(areas: &mut BackgroundAreas, b: &BoxFragment, border_rect: Rect) {
    let Some(slice) = b.slice() else {
        return;
    };
    let whole = slice.whole(border_rect);
    areas.positioning = Some(Positioning {
        border: whole,
        // Chromium 148 takes off the borders that this piece has, not
        // those of the whole box.
        padding: whole.inset(&b.border),
    });
}

/// The border widths of the border image of `b` (top, right, bottom, left):
/// each piece has the whole image.
pub(super) fn image_widths(b: &BoxFragment) -> [f32; 4] {
    let e = b
        .slice()
        .map_or(b.border, |s| s.whole_edges(&b.border, &b.padding).0);
    [e.top, e.right, e.bottom, e.left]
}

/// `rect` grown by `by` px at each column break of `b`.
fn past_breaks(b: &BoxFragment, rect: Rect, top: f32, bottom: f32) -> Rect {
    let (real_top, real_bottom) = real_edges(b);
    rect.inset(&Edges {
        top: if real_top { 0.0 } else { -top },
        right: 0.0,
        bottom: if real_bottom { 0.0 } else { -bottom },
        left: 0.0,
    })
}

/// How far the outer shadows of a box reach at most.
fn shadow_extent(shadows: &[BoxShadow]) -> f32 {
    // Only these paint; a longer list must not cost more for each piece.
    shadows
        .iter()
        .take(box_shadow::MAX_SHADOWS)
        .filter(|s| !s.inset)
        .map(|s| s.x.abs().max(s.y.abs()) + s.spread.max(0.0) + 2.0 * s.blur.max(0.0) + 1.0)
        .fold(0.0, f32::max)
        .min(1.0e6)
}

impl Builder<'_> {
    /// The outer shadows of a box fragment. Those of a piece are those of a
    /// box that goes on past each break, clipped there.
    pub(super) fn fragment_outer_shadows(
        &mut self,
        b: &BoxFragment,
        rect: Rect,
        radii: Radii,
        native: bool,
    ) {
        if b.slice().is_none() || native || b.style.box_shadow.is_empty() {
            self.outer_shadows(b, rect, radii, native);
            return;
        }
        let s = &b.style;
        let ink = shadow_extent(&s.box_shadow);
        let (top, bottom) = real_edges(b);
        self.list.push(DisplayItem::PushClip(rect.inset(&Edges {
            top: if top { -ink } else { 0.0 },
            right: -ink,
            bottom: if bottom { -ink } else { 0.0 },
            left: -ink,
        })));
        // As `outer_shadows`, but each shadow has its own rectangle.
        let opaque = s.background_color.resolve(s.color).a == 255
            && s.background_clip
                .last()
                .copied()
                .unwrap_or(BackgroundBox::BorderBox)
                == BackgroundBox::BorderBox;
        let shapes = corner_shape::shapes(s);
        let outer = s.box_shadow.iter().take(box_shadow::MAX_SHADOWS);
        for shadow in outer.rev().filter(|s| !s.inset) {
            let (top, bottom) = if shadow.spread < 0.0 {
                // The shadow's edge at a break is the piece's edge moved in
                // by the spread, and out by the blur radius and by the offset
                // that points past it.
                let blur = shadow.blur.clamp(0.0, 1.0e6);
                (
                    blur + shadow.y.clamp(0.0, 1.0e6),
                    blur + (-shadow.y).clamp(0.0, 1.0e6),
                )
            } else {
                (ink, ink)
            };
            let area = past_breaks(b, rect, top, bottom);
            let one = std::slice::from_ref(shadow);
            let items = box_shadow::outer(one, s.color, area, radii, opaque, shapes);
            self.list.extend(items);
        }
        self.list.push(DisplayItem::PopClip);
    }

    /// The inner shadows of a box fragment. In a piece, Chromium 148 moves each break edge of
    /// the padding box outwards by the blur radius and by the offset that
    /// points to that edge, so only the spread shows there.
    pub(super) fn fragment_inner_shadows(
        &mut self,
        b: &BoxFragment,
        rect: Rect,
        radii: Radii,
        native: bool,
    ) {
        let s = &b.style;
        if b.slice().is_none() || native || s.box_shadow.is_empty() {
            self.inner_shadows(b, rect, radii, native);
            return;
        }
        let padding = rect.inset(&b.border);
        let radii = crate::clip_path::shrink(radii, &b.border);
        let inset = s.box_shadow.iter().take(box_shadow::MAX_SHADOWS);
        self.list.push(DisplayItem::PushClip(padding));
        for shadow in inset.rev().filter(|s| s.inset) {
            let blur = shadow.blur.clamp(0.0, 1.0e6);
            let top = blur + shadow.y.clamp(0.0, 1.0e6);
            let bottom = blur + (-shadow.y).clamp(0.0, 1.0e6);
            let area = past_breaks(b, padding, top, bottom);
            let one = std::slice::from_ref(shadow);
            self.list
                .extend(box_shadow::inner(one, s.color, area, radii));
        }
        self.list.push(DisplayItem::PopClip);
    }

    /// The rules between the columns of `b`, whose border box starts at
    /// `origin`: above its background, below its content (CSS Multicol 1
    /// §5, <https://www.w3.org/TR/css-multicol-1/#column-gaps-and-rules>).
    /// Each rule is one border side of its width, so it looks as a collapsed
    /// border of its style (§5.3).
    pub(super) fn column_rules(&mut self, b: &BoxFragment, origin: Point) {
        if b.column_rules().is_empty() || b.style.visibility != Visibility::Visible {
            return;
        }
        let rare = b.style.rare();
        let color = rare.column_rule_color.resolve(b.style.color);
        let style = match rare.column_rule_style {
            BorderStyle::None | BorderStyle::Hidden => return,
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
