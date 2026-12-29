//! Multi-column layout (CSS Multicol 1,
//! <https://www.w3.org/TR/css-multicol-1/>; ADR 0177).
//!
//! The content of a multi-column container is laid out once, in one column
//! of unlimited height: the *strip* ([`Strip`]). `split.rs` splits it at the
//! boxes that span the columns, `balance.rs` finds the height of the
//! columns, and `slice.rs` cuts the strip into columns. A box in several
//! columns becomes several fragments with the same element, as an inline
//! box on several lines does, so painting, hit testing and the geometry of
//! scripts need no knowledge of columns.
//!
//! The pieces are children of the container: there is no box for a column.
//! Positions are left to right; in a right-to-left container the first
//! column is on the right.

mod absolute;
mod balance;
mod facts;
mod flow;
mod nested;
mod slice;
mod split;
mod table;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::sync::Arc;

use swb_style::{BorderStyle, ColumnFill, ColumnSpan, ComputedStyle, Direction, Gap};

use crate::LayoutContext;
use crate::block::{Baselines, ChildrenLayout, ContainingBlock, SizeLimits, margin_or_zero};
use crate::collapsed_margin::CollapsedMargin;
use crate::fragment::{BoxFragment, Fragment};
use crate::geom::{Point, Rect, Size};

use facts::{ChildKind, FactMap};
use slice::{Columns, Pos, Slicer, Tail, attach};
use split::Part;

pub(crate) use absolute::{Moved, place_absolute};
pub(crate) use flow::{ColumnsResult, FlowInfo, LineBox};
pub use flow::{Fragmentation, Slice, SlicePiece};

/// Differences below this are rounding errors (Chrome's layout unit is
/// 1/64 px).
const EPSILON: f32 = 0.01;

/// The most columns of one container. The last one takes all the content
/// that is left. A page that needs more is hostile: `height: 1px` around a
/// long text.
const MAX_COLUMNS: usize = 10_000;

/// The most fragments that column breaks add in one layout pass. When none
/// is left, content stays in its column. The limit bounds the memory for
/// deep boxes in many short columns.
const FRAGMENT_BUDGET: usize = 200_000;

/// The most boxes that the walks which find the height of balanced columns
/// visit in one layout pass: with columns in columns, each walk of the outer
/// ones balances the inner ones. When none is left, columns are not
/// balanced.
const STEP_BUDGET: usize = 4_000_000;

/// What a box that a spanner divides costs in the steps of [`STEP_BUDGET`]:
/// its copy and the facts of its parts are much dearer than a visit.
const SPLIT_COST: usize = 100;

/// The most multi-column containers in each other. The content of deeper
/// ones is one column: each level builds the fragments of all levels below
/// it again.
const MAX_NESTING: usize = 4;

/// The work that columns may still do in a layout pass.
#[derive(Clone, Debug)]
pub(crate) struct ColumnBudget {
    /// The fragments that column breaks can still add.
    fragments: usize,
    /// The boxes that the measuring walks can still visit.
    steps: Cell<usize>,
}

impl Default for ColumnBudget {
    fn default() -> Self {
        ColumnBudget {
            fragments: FRAGMENT_BUDGET,
            steps: Cell::new(STEP_BUDGET),
        }
    }
}

impl ColumnBudget {
    /// True once a limit was reached.
    pub(crate) fn is_spent(&self) -> bool {
        self.fragments == 0 || self.steps.get() == 0
    }
}

/// Takes `cost` from the steps that are left; false if there were none.
fn charge(steps: &Cell<usize>, cost: usize) -> bool {
    let left = steps.get();
    steps.set(left.saturating_sub(cost));
    left > 0
}

/// True for a style that makes a multi-column container (§2).
pub(crate) fn is_multicol(style: &ComputedStyle) -> bool {
    style.column_width.is_some() || style.column_count.is_some()
}

/// The used number and width of the columns and the gap between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColumnSizes {
    pub(crate) count: usize,
    pub(crate) width: f32,
    pub(crate) gap: f32,
}

impl ColumnSizes {
    /// The pseudo-algorithm of §3.4
    /// (<https://www.w3.org/TR/css-multicol-1/#pseudo-algorithm>) for a
    /// container with a content box `available` px wide.
    pub(crate) fn of(style: &ComputedStyle, available: f32) -> Self {
        let gap = column_gap(style, available);
        let by_width = |width: f32| {
            let count = ((available + gap) / (width.max(1.0) + gap)).floor();
            (count.max(1.0) as usize).min(MAX_COLUMNS)
        };
        let count = match (style.column_width, style.column_count) {
            (Some(width), Some(count)) => by_width(width).min(count as usize),
            (Some(width), None) => by_width(width),
            (None, count) => count.map_or(1, |c| c as usize),
        }
        .clamp(1, MAX_COLUMNS);
        let gaps = gap * (count - 1) as f32;
        ColumnSizes {
            count,
            width: ((available - gaps) / count as f32).max(0.0),
            gap,
        }
    }

    fn stride(&self) -> f32 {
        self.width + self.gap
    }
}

/// The used `column-gap` of a multi-column container: `normal` is 1em
/// (§4.1).
pub(crate) fn column_gap(style: &ComputedStyle, available: f32) -> f32 {
    match &style.column_gap {
        Gap::Normal => style.font_size,
        Gap::LengthPercentage(gap) => gap.resolve(available).max(0.0),
    }
}

/// The content of a multi-column container before it is cut into columns.
#[derive(Clone, Debug)]
pub(crate) struct Strip {
    /// The style of the container.
    style: Arc<ComputedStyle>,
    /// An anonymous box without edges around the content, as wide as a
    /// column.
    root: Arc<BoxFragment>,
    /// The facts of the boxes of `root`.
    facts: Arc<FactMap>,
    sizes: ColumnSizes,
    /// The width of the content box of the container.
    available: f32,
    /// The most height of the columns: from `height` or `max-height`.
    limit: Option<f32>,
    /// True if `limit` comes from `height`.
    definite: bool,
    /// True if there are columns to the side of the container because of
    /// forced breaks.
    wraps: bool,
}

/// The columns of a container.
#[derive(Default)]
struct Placed {
    fragments: Vec<Fragment>,
    /// The height of the rows of columns and the spanners.
    height: f32,
    rules: Vec<Rect>,
    /// The most columns in a row.
    columns: usize,
}

/// Lays out the content of a multi-column container in its content box
/// `cb`. `limits` are its `min-height` and `max-height`; `strip` lays the
/// content out in a containing block as wide as a column.
pub(crate) fn layout(
    ctx: &mut LayoutContext<'_>,
    style: &Arc<ComputedStyle>,
    cb: ContainingBlock,
    limits: SizeLimits,
    strip: impl FnOnce(&mut LayoutContext<'_>, ContainingBlock) -> ChildrenLayout,
) -> ChildrenLayout {
    let depth = ctx.columns.map_or(1, |outer| outer.depth + 1);
    if depth > MAX_NESTING {
        return strip(ctx, cb);
    }
    let sizes = ColumnSizes::of(style, cb.width);
    let nested = ctx.columns.is_some();
    let outer = ctx.columns.replace(ColumnContext {
        width: cb.width,
        bfc_depth: ctx.bfc_depth + 1,
        depth,
    });
    let column = ContainingBlock {
        width: sizes.width,
        height: cb.height,
    };
    let mut content = strip(ctx, column);
    ctx.columns = outer;
    let base = crate::box_tree::BoxBase {
        node: None,
        pseudo: None,
        style: Arc::new(ComputedStyle::anonymous_from(style)),
        id: 0,
    };
    let mut root = crate::block::finish_fragment(
        &base,
        Rect::new(0.0, 0.0, sizes.width, content.content_height),
        &crate::block::BoxEdges::default(),
        std::mem::take(&mut content.fragments),
        content.baselines,
    );
    if let Some(flow) = content.take_flow(true) {
        root.record_flow(flow, false);
    }
    let limit = cb
        .height
        .map(|h| limits.clamp(h))
        .or(Some(limits.max()).filter(|m| m.is_finite()));
    // The facts are by address: the root must not move after this.
    let root = Arc::new(root);
    let mut strip = Strip {
        style: Arc::clone(style),
        facts: Arc::new(FactMap::of(&root)),
        root,
        sizes,
        available: cb.width,
        limit,
        definite: cb.height.is_some(),
        wraps: false,
    };
    let placed = strip.place(&mut ctx.column_budget);
    strip.wraps = limit.is_none() && placed.columns > sizes.count;
    let baselines = baselines(&placed.fragments);
    let right = placed
        .fragments
        .iter()
        .map(|f| match f {
            Fragment::Box(b) => b.border_rect.right(),
            Fragment::Text(t) => t.rect.right(),
        })
        .fold(0.0, f32::max);
    ChildrenLayout {
        inflow: Size::new(right, placed.height),
        fragments: placed.fragments,
        content_height: placed.height,
        start_margin: CollapsedMargin::default(),
        end_margin: CollapsedMargin::default(),
        collapsed_through: false,
        baselines,
        lines: Vec::new(),
        columns: Some(ColumnsResult {
            rules: placed.rules,
            strip: nested.then(|| Arc::new(strip)),
        }),
    }
}

/// The multi-column container whose strip is being laid out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ColumnContext {
    /// The width of the content box of the container.
    pub(crate) width: f32,
    /// The depth of the block formatting context of the strip: only boxes
    /// in it can span the columns (§6.1).
    pub(crate) bfc_depth: usize,
    /// The number of multi-column containers around the strip.
    depth: usize,
}

impl ColumnContext {
    /// The number of multi-column containers around the strip.
    pub(crate) fn nesting(&self) -> usize {
        self.depth
    }

    /// True if a child with `style` of a box with the style `parent`, in a
    /// block formatting context of `bfc_depth`, spans the columns. A
    /// transformed parent keeps it in its column (measured in Chrome 159).
    pub(crate) fn takes_spanner(
        &self,
        bfc_depth: usize,
        style: &ComputedStyle,
        parent: &ComputedStyle,
    ) -> bool {
        style.rare().column_span == ColumnSpan::All
            && self.bfc_depth == bfc_depth
            && !parent.has_transform()
    }
}

/// The baselines of a container: the topmost first baseline and the lowest
/// last baseline of its columns (measured in Chrome 159).
fn baselines(fragments: &[Fragment]) -> Baselines {
    let mut out = Baselines::default();
    for fragment in fragments {
        let (first, last) = match fragment {
            Fragment::Box(b) => {
                let y = b.border_rect.y;
                (
                    b.first_baseline.map(|l| l + y),
                    b.last_baseline.map(|l| l + y),
                )
            }
            Fragment::Text(t) => {
                let line = Some(t.rect.y + t.baseline);
                (line, line)
            }
        };
        if let Some(first) = first {
            out.first = Some(out.first.map_or(first, |f| f.min(first)));
        }
        if let Some(last) = last {
            out.last = Some(out.last.map_or(last, |l| l.max(last)));
        }
    }
    out
}

impl Strip {
    /// The content and its facts.
    fn content(&self) -> (&BoxFragment, &FactMap) {
        (&self.root, &self.facts)
    }

    /// Cuts the strip into columns: a row of columns for the content
    /// before, between and after the spanners.
    fn place(&self, budget: &mut ColumnBudget) -> Placed {
        let mut placed = Placed::default();
        let Some(mut parts) = split::split(&self.root, &self.facts, &budget.steps) else {
            self.place_row(&self.root, &self.facts, true, &mut placed, budget);
            return placed;
        };
        let count = parts.len();
        let mut margin = CollapsedMargin::default();
        for (index, part) in parts.drain(..).enumerate() {
            match part {
                Part::Spanner(mut spanner) => {
                    let of = |m| CollapsedMargin::new(margin_or_zero(m, self.available));
                    margin = margin.adjoin(of(&spanner.style.margin_top));
                    placed.height += margin.solve();
                    spanner.border_rect.y += placed.height;
                    placed.height += spanner.border_rect.height;
                    margin = of(&spanner.style.margin_bottom);
                    placed.fragments.push(Fragment::Box(spanner));
                }
                Part::Columns(root) => {
                    placed.height += std::mem::take(&mut margin).solve();
                    let facts = FactMap::of(&root);
                    self.place_row(&root, &facts, index + 1 == count, &mut placed, budget);
                }
            }
        }
        placed.height += margin.solve();
        placed
    }

    /// Places a row of columns with the content of `root`.
    fn place_row(
        &self,
        root: &BoxFragment,
        facts: &FactMap,
        last: bool,
        placed: &mut Placed,
        budget: &mut ColumnBudget,
    ) {
        let limit = self.limit.map(|l| (l - placed.height).max(1.0));
        let columns = self.columns_of(root, facts, limit, last, &budget.steps);
        let origin = |column: usize| Point::new(self.column_x(column), 0.0);
        let steps = &budget.steps;
        let mut slicer = Slicer::building(&columns, facts, budget.fragments, &origin, steps);
        let sliced = slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
        let left = slicer.budget;
        budget.fragments = left;
        placed.columns = placed.columns.max(slicer.report.columns);
        let height = columns.rest;
        let top = placed.height;
        let mut filled = Vec::new();
        for piece in sliced.pieces {
            let column = piece.column;
            let Fragment::Box(piece) = attach(piece, 0.0) else {
                continue;
            };
            if has_content(&piece) {
                filled.push(column);
            }
            let children = Arc::try_unwrap(piece.children).unwrap_or_else(|c| (*c).clone());
            placed
                .fragments
                .extend(children.into_iter().map(|mut child| {
                    child.move_by(self.column_x(column), top);
                    child
                }));
        }
        self.add_rules(&filled, top, height, &mut placed.rules);
        placed.height += height;
    }

    /// The columns for the content of `root` in at most `limit` px.
    fn columns_of(
        &self,
        root: &BoxFragment,
        facts: &FactMap,
        limit: Option<f32>,
        last: bool,
        steps: &Cell<usize>,
    ) -> Columns {
        let of = |rest: f32| Columns {
            first: Vec::new(),
            rest,
            limit: MAX_COLUMNS,
        };
        let total = root.border_rect.height + facts.get(root).overflow;
        let balanced = self.style.rare().column_fill == ColumnFill::Balance || !last;
        if !balanced {
            return match limit {
                Some(limit) if self.definite => of(limit),
                Some(limit) if total > limit => of(limit),
                _ => {
                    let forced = facts.get(root).forced;
                    of(if forced {
                        self.balanced(root, facts, total, steps)
                    } else {
                        total.max(1.0)
                    })
                }
            };
        }
        let height = self.balanced(root, facts, total, steps);
        of(limit
            .map_or(height, |l| height.min(l))
            .max(if total > 0.0 { 1.0 } else { 0.0 }))
    }

    /// The height of balanced columns for the content of `root`, which is
    /// `total` px high in the strip.
    fn balanced(
        &self,
        root: &BoxFragment,
        facts: &FactMap,
        total: f32,
        steps: &Cell<usize>,
    ) -> f32 {
        let mut measure = |height: f32| {
            let columns = Columns {
                first: Vec::new(),
                rest: height,
                limit: MAX_COLUMNS,
            };
            let mut slicer = Slicer::measuring(&columns, facts, steps);
            slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
            slicer.report
        };
        let mut runs = vec![total];
        let mut unavoidable = false;
        if facts.get(root).forced {
            let columns = Columns {
                first: Vec::new(),
                rest: total,
                limit: MAX_COLUMNS,
            };
            let mut slicer = Slicer::measuring(&columns, facts, steps);
            slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
            unavoidable = slicer.report.violated;
            runs = balance::runs(&slicer.forced, total);
        } else if self.sizes.count == 1 {
            return total;
        }
        let count = self.sizes.count.max(runs.len());
        let low = balance::lowest(&runs, count);
        balance::search(low, total, &mut measure, &|r| {
            r.columns <= count && (unavoidable || !r.violated)
        })
    }

    /// The left edge of a column in the content box of the container.
    fn column_x(&self, column: usize) -> f32 {
        // In whole layout units (1/64 px), as Chrome 159 places columns.
        let x = (column as f32 * self.sizes.stride() * 64.0).round() / 64.0;
        if self.style.direction == Direction::Rtl {
            self.available - self.sizes.width - x
        } else {
            x
        }
    }

    /// Adds the rules between the columns of a row, each between two
    /// columns with content (§5).
    fn add_rules(&self, filled: &[usize], top: f32, height: f32, rules: &mut Vec<Rect>) {
        let rare = self.style.rare();
        let width = rare.column_rule_width;
        if matches!(
            rare.column_rule_style,
            BorderStyle::None | BorderStyle::Hidden
        ) || width <= 0.0
            || height <= 0.0
        {
            return;
        }
        for pair in filled.windows(2) {
            let [a, b] = pair else { continue };
            let (a, b) = (self.column_x(*a), self.column_x(*b));
            let middle = (a.min(b) + self.sizes.width + a.max(b)) / 2.0;
            rules.push(Rect::new(middle - width / 2.0, top, width, height));
        }
    }
}

/// True if a column holds something that counts as content for the rules.
fn has_content(column: &BoxFragment) -> bool {
    column.children.iter().any(|child| match child {
        Fragment::Box(child) => ChildKind::of(column, child) != ChildKind::Positioned,
        Fragment::Text(_) => true,
    })
}
