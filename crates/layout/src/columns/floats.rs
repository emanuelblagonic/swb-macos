//! The floats of a column strip for the slicer (ADR 0079): the column of a
//! float, and the boxes beside one that a break moves away from it.

use std::collections::BinaryHeap;

use swb_style::{Display, MaxSize, TextAlign};

use crate::block::{ContainingBlock, margin_or_zero, relative_offset};
use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::scroll::is_scroll_container;

use super::EPSILON;
use super::children::OpenEnd;
use super::facts::{float_margin, float_top_margin, is_solid, strip_top};
use super::flow::HeightRule;
use super::items::Child;
use super::need::Need;
use super::pieces::push_pieces;
use super::slice::{Content, Pos, Slicer, Tail};

/// The floats of a block formatting context that were cut.
#[derive(Debug, Default)]
pub(super) struct Floats {
    /// The lowest end of a float: the bottom of its border box in the strip
    /// and its place.
    pub(super) lowest: Option<(f32, Pos)>,
    /// The place of the last float, with its margin.
    last: Option<Pos>,
    /// The ends of the floats with their margins.
    open: BinaryHeap<OpenEnd>,
    /// The lowest end of the floats that end at this place of the strip.
    row: Option<(f32, Pos)>,
}

impl Floats {
    /// The end of the floats that end at `top` in the strip: a float that
    /// starts there is below them, not beside them. The tops of the floats of
    /// a context do not decrease in the strip (CSS 2.2 §9.5.1 rule 5).
    fn above(&mut self, top: f32) -> Option<Pos> {
        while let Some(open) = self.open.peek()
            && open.bottom <= top + EPSILON
        {
            let row = self.row.filter(|(y, _)| open.bottom <= y + EPSILON);
            self.row = Some(row.map_or((open.bottom, open.end), |(y, end)| {
                (y.max(open.bottom), end.later(open.end))
            }));
            self.open.pop();
        }
        let (bottom, end) = self.row?;
        (top <= bottom + EPSILON).then_some(end)
    }
}

/// True if the floats in `child` have no effect outside it, and the reverse.
pub(super) fn is_context(child: &BoxFragment) -> bool {
    let style = &child.style;
    !matches!(style.display, Display::Block | Display::ListItem)
        || is_scroll_container(style)
        || style.has_layout_containment()
        || style.has_paint_containment()
        || child.strip().is_some()
}

impl Slicer<'_> {
    /// The place of the margin box of a float, `gap` px below `from`, where
    /// `above` is its top margin. The gap can be lost at the end of a column
    /// ([`Slicer::skip`]). With a negative margin the border box is higher: if
    /// its top is still in the column, the place stays there too, also past the
    /// end of the column (measured in Chromium 148).
    pub(super) fn float_place(&self, from: Pos, gap: f32, above: f32) -> Pos {
        let at = Pos {
            y: from.y + gap,
            ..from
        };
        if above < 0.0 && self.room(at) > above + EPSILON {
            at
        } else {
            self.skip(from, gap)
        }
    }

    /// Cuts the float `child` of `b`. The place of its margin box in the flow
    /// is `at` ([`Slicer::float_place`]). It goes to the next column if its
    /// first part does not fit there with the top margin, which stays (measured
    /// in Chromium 148). As in the strip, it is not above the float before it,
    /// and it stays below a float that it does not fit beside.
    pub(super) fn slice_float(
        &mut self,
        b: &BoxFragment,
        (index, child): (usize, &BoxFragment),
        at: Pos,
        strip_y: f32,
        content: &mut Content,
    ) {
        let height = child.border_rect.height;
        let above = float_top_margin(b, child);
        let below = float_margin(b, child);
        let top = strip_top(b, child);
        let bottom = top + height;
        let last = self.floats.last;
        let row_end = self.floats.above(strip_y + top - above);
        let mut at = [last, row_end].into_iter().flatten().fold(at, Pos::later);
        // The margin box of a float that is not cut stays in one column
        // (measured in Chromium 148).
        let whole = above + height + below;
        if whole > self.room(at) + EPSILON {
            let need = if is_solid(child) || above + height <= self.room(at) + EPSILON {
                whole
            } else {
                // Not a piece of one layout unit.
                let need = self.need(child, Tail::default(), Need::AllowedBreak, 0.0);
                above + need.max(self.columns.unit)
            };
            if need > self.room(at) + EPSILON && at.y > EPSILON {
                self.shorten(need - self.room(at));
                at = self.next_column(at);
            }
        }
        let over = whole - self.room(at);
        if is_solid(child) && over > EPSILON {
            self.report.violated = true;
            self.shorten(over);
        }
        self.floats.last = Some(at);
        let start = Pos {
            y: at.y + above,
            ..at
        };
        let outer = std::mem::take(&mut self.floats);
        let sliced = self.slice_box(child, start, strip_y + top, Tail::default());
        self.floats = outer;
        if self.floats.lowest.is_none_or(|(_, end)| end < sliced.end) {
            self.floats.lowest = Some((strip_y + bottom, sliced.end));
        }
        self.floats.open.push(OpenEnd {
            bottom: strip_y + bottom + below,
            // The margin can go past the end of the column.
            end: Pos {
                y: sliced.end.y + below,
                ..sliced.end
            },
        });
        // The height of a formatting context root includes its floats.
        let inner_bottom = b.border_rect.height - b.border.bottom - b.padding.bottom;
        if bottom <= inner_bottom + EPSILON
            && content.end.is_none_or(|(_, y)| y + EPSILON < bottom)
            && !matches!(b.flow(), Some(f) if f.height == HeightRule::Exact)
        {
            content.end = Some((sliced.end, bottom));
        }
        push_pieces(content, b, index, child, sliced.pieces);
    }

    /// Gives the pieces of `child` in the columns after the floats beside it
    /// the whole width of `b` (measured in Chromium 148). A float narrows only
    /// boxes with a formatting context of their own; what is in the box keeps
    /// its size.
    pub(super) fn leave_floats(
        &self,
        b: &BoxFragment,
        child: &Child<'_>,
        strip_y: f32,
        from: usize,
        content: &mut Content,
    ) {
        let Some((bottom, end)) = self.floats.lowest.filter(|_| self.build) else {
            return;
        };
        let own = child.fragment;
        let style = &own.style;
        // Only these are beside floats, and margins that are `auto` or an
        // alignment place them in the free space.
        let is_context =
            !matches!(style.display, Display::Block | Display::ListItem) || own.strip().is_some();
        if bottom <= strip_y + child.top
            || !is_context
            || style.margin_left.is_auto()
            || style.margin_right.is_auto()
            || matches!(
                b.style.text_align,
                TextAlign::WebkitCenter | TextAlign::WebkitRight | TextAlign::WebkitLeft
            )
        {
            return;
        }
        let area = b.content_rect();
        let left = area.x + margin_or_zero(&style.margin_left, area.width);
        let right = area.right() - margin_or_zero(&style.margin_right, area.width);
        let fills = style.width.is_auto()
            && style.max_width == MaxSize::None
            && !matches!(own.content, BoxContent::Table(_));
        let width = if fills {
            (right - left).max(0.0)
        } else {
            own.border_rect.width
        };
        let cb = ContainingBlock {
            width: area.width,
            height: None,
        };
        let x = left + relative_offset(style, cb).0;
        for (index, piece) in content.pieces.iter_mut().skip(from) {
            if *index != child.index || piece.column <= end.column {
                continue;
            }
            if let Fragment::Box(piece) = &mut piece.fragment {
                (piece.border_rect.x, piece.border_rect.width) = (x, width);
            }
        }
    }
}
