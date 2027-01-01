//! Multi-column layout (CSS Multicol 1,
//! <https://www.w3.org/TR/css-multicol-1/>; ADR 0079).
//!
//! The content of a multi-column container is laid out once, in one column
//! of unlimited height: the *strip* ([`Strip`]). `split.rs` splits it at the
//! boxes that span the columns, `balance.rs` finds the height of the
//! columns, and `slice.rs` cuts the strip into columns (with `lines.rs`,
//! `children.rs` and `pieces.rs`; `items.rs`: rows of flex and grid items and
//! table cells; `floats.rs`; `need.rs`: what must stay together at a break;
//! `nested.rs`; `table.rs`: collapsed borders; `absolute.rs`: absolutely
//! positioned boxes). `flow.rs` has what layout keeps about a box for the
//! cuts and about its pieces; `facts.rs` has what the slicer must know about
//! a box before it cuts the boxes around it. A box in several columns becomes
//! several fragments with the same element, as an inline box on several lines
//! does, so painting, hit testing and the geometry of scripts need no
//! knowledge of columns.
//!
//! The pieces are children of the container: there is no box for a column.
//! Positions are left to right; in a right-to-left container the first
//! column is on the right.

mod absolute;
mod balance;
mod children;
mod facts;
mod floats;
mod flow;
mod items;
mod lines;
mod need;
mod nested;
mod pieces;
mod slice;
mod split;
mod table;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::sync::Arc;

use swb_style::{BorderStyle, ColumnFill, ColumnSpan, ComputedStyle, Direction, Gap, LegacyBox};

use crate::LayoutContext;
use crate::block::{Baselines, ChildrenLayout, ContainingBlock, SizeLimits, margin_or_zero};
use crate::box_tree::BlockContainer;
use crate::collapsed_margin::CollapsedMargin;
use crate::fragment::{BoxFragment, Fragment};
use crate::geom::{Point, Rect, Size};

use facts::{ChildKind, FactMap};
use pieces::attach;
use slice::{Columns, Pos, Slicer, Tail};
use split::Part;

pub(crate) use absolute::{CutBlock, Moved, place_absolute};
pub(crate) use flow::{ColumnsResult, FlowInfo, LineBox};
pub use flow::{Fragmentation, Slice, SlicePiece};

/// Differences below this are rounding errors (Chromium's layout unit is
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

/// What a box costs in the steps of [`STEP_BUDGET`] for each spanner that
/// divides it: its copy and the facts of its parts are much dearer than a
/// visit.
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

    /// The fragments added and the steps taken so far.
    #[cfg(test)]
    fn used(&self) -> (usize, usize) {
        let steps = STEP_BUDGET - self.steps.get();
        (FRAGMENT_BUDGET - self.fragments, steps)
    }
}

/// Takes `cost` from the steps that are left; false if none is left then.
fn charge(steps: &Cell<usize>, cost: usize) -> bool {
    let left = steps.get();
    steps.set(left.saturating_sub(cost));
    left > cost
}

/// True for a style that makes a multi-column container (§2), if the box is
/// a block container. A `-webkit-box` is a flex container for this (measured
/// in Chromium 148); with a `-webkit-line-clamp` it has columns, and no
/// clamp.
pub(crate) fn is_multicol(style: &ComputedStyle) -> bool {
    (style.column_width.is_some() || style.column_count.is_some())
        && matches!(style.legacy_box, LegacyBox::None | LegacyBox::LineClamp)
}

/// True for a style with `column-span: all`.
pub(crate) fn spans_all(style: &ComputedStyle) -> bool {
    style.rare().column_span == ColumnSpan::All
}

/// The layout units in which Chromium 148 places and balances columns: 1/64
/// device px, so 1/64 CSS px at a page scale of 1 (ADR 0063 section 5).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Units {
    /// The layout units in a CSS px.
    per_px: f32,
}

impl Units {
    /// The units at the page scale `scale` (finite and above 0).
    fn at(scale: f32) -> Self {
        Units {
            per_px: 64.0 * scale,
        }
    }

    /// One unit in CSS px.
    fn one(self) -> f32 {
        1.0 / self.per_px
    }

    /// One device px in CSS px.
    fn device_px(self) -> f32 {
        64.0 / self.per_px
    }

    /// `v` rounded down. A value just below a unit (a rounding error of
    /// `f32`) is that unit.
    fn floor(self, v: f32) -> f32 {
        (v * self.per_px + 0.01).floor() / self.per_px
    }

    fn round(self, v: f32) -> f32 {
        (v * self.per_px).round() / self.per_px
    }

    /// `v` rounded up. A value just above a unit is that unit.
    fn ceil(self, v: f32) -> f32 {
        (v * self.per_px - 0.05).ceil() / self.per_px
    }
}

/// The used number and width of the columns and the gap between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColumnSizes {
    pub(crate) count: usize,
    /// The width of a column, in whole layout units.
    pub(crate) width: f32,
    /// The distance between the left edges of two columns. The edges are
    /// rounded one by one, so that no error adds up (measured in Chromium
    /// 148).
    stride: f32,
}

impl ColumnSizes {
    /// The pseudo-algorithm of §3.4
    /// (<https://www.w3.org/TR/css-multicol-1/#pseudo-algorithm>) for a
    /// container with a content box `available` px wide.
    pub(crate) fn of(style: &ComputedStyle, available: f32, scale: f32) -> Self {
        let units = Units::at(scale);
        let available = units.floor(available);
        let gap = units.floor(column_gap(style, available, scale));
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
        let width = ((available - gaps) / count as f32).max(0.0);
        ColumnSizes {
            count,
            width: units.floor(width),
            stride: width + gap,
        }
    }
}

/// The used `column-gap` of a multi-column container: `normal` is 1em
/// (§4.1), in whole device px (measured in Chromium 148 at the scales 0.9, 1
/// and 1.1).
pub(crate) fn column_gap(style: &ComputedStyle, available: f32, scale: f32) -> f32 {
    match &style.column_gap {
        Gap::Normal => (style.font_size * scale).round() / scale,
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
    /// The parts of `root` between the boxes that span the columns, if there
    /// is such a box. They are made once: a container in the columns of
    /// another one is cut many times.
    parts: Option<Arc<[Part]>>,
    sizes: ColumnSizes,
    units: Units,
    /// The width of the content box of the container.
    available: f32,
    /// The most height of the columns: from `height` or `max-height`.
    limit: Option<f32>,
    /// True if `limit` comes from `height`.
    definite: bool,
    /// The height of the columns and the spanners, when the container is not
    /// in the columns of another one.
    height: f32,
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
    baselines: Baselines,
}

impl Placed {
    /// Adds the baselines of content whose top is at `top`: a container has
    /// the topmost first baseline and the lowest last baseline of its
    /// columns and spanners (measured in Chromium 148).
    fn add_baselines(&mut self, own: Baselines, top: f32) {
        let own = own.offset(top);
        let first = own.first.into_iter().chain(self.baselines.first);
        let last = own.last.into_iter().chain(self.baselines.last);
        self.baselines = Baselines {
            first: first.reduce(f32::min),
            last: last.reduce(f32::max),
        };
    }
}

/// Lays out the content of a multi-column container in its content box
/// `cb`. `limits` are its `min-height` and `max-height`; `strip` lays the
/// content, the boxes of `container`, out in a containing block as wide as a
/// column.
// Never inlined: its frame is large, and the caller (`layout_contents`) is on the stack once for
// each level of nesting.
#[inline(never)]
pub(crate) fn layout(
    ctx: &mut LayoutContext<'_>,
    style: &Arc<ComputedStyle>,
    container: &BlockContainer,
    cb: ContainingBlock,
    limits: SizeLimits,
    strip: impl FnOnce(&mut LayoutContext<'_>, ContainingBlock) -> ChildrenLayout,
) -> ChildrenLayout {
    let depth = ctx.columns.map_or(1, |outer| outer.depth + 1);
    if depth > MAX_NESTING {
        return strip(ctx, cb);
    }
    let sizes = ColumnSizes::of(style, cb.width, ctx.scale);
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
    root.record_flow(content.take_flow(true), false);
    crate::positioned::measure_in_columns(ctx, container, &mut root);
    let limit = cb
        .height
        .map(|h| limits.clamp(h))
        .or(Some(limits.max()).filter(|m| m.is_finite()));
    // The facts are by address: the root must not move after this.
    let root = Arc::new(root);
    let facts = FactMap::of(&root);
    let mut strip = Strip {
        style: Arc::clone(style),
        parts: split::split(&root, &facts, &ctx.column_budget.steps).map(Arc::from),
        facts: Arc::new(facts),
        root,
        sizes,
        units: Units::at(ctx.scale),
        available: cb.width,
        limit,
        definite: cb.height.is_some(),
        height: 0.0,
        wraps: false,
    };
    let placed = strip.place(&mut ctx.column_budget);
    strip.height = placed.height;
    strip.wraps = limit.is_none() && placed.columns > sizes.count;
    // The columns are scrollable overflow with their whole width (measured in
    // Chromium 148).
    let last = strip.column_x(placed.columns.saturating_sub(1)) + strip.sizes.width;
    let right = placed
        .fragments
        .iter()
        .map(|f| match f {
            Fragment::Box(b) => b.border_rect.right(),
            Fragment::Text(t) => t.rect.right(),
        })
        .fold(last, f32::max);
    ChildrenLayout {
        inflow: Size::new(right, placed.height),
        fragments: placed.fragments,
        content_height: placed.height,
        baselines: placed.baselines,
        columns: Some(ColumnsResult {
            rules: placed.rules,
            strip: nested.then(|| Arc::new(strip)),
        }),
        ..ChildrenLayout::default()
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
    /// The context of the content of a box that spans the columns: `None` if
    /// the container is not in the columns of another one.
    pub(crate) fn around_spanner(self) -> Option<Self> {
        (self.depth > 1).then_some(ColumnContext {
            bfc_depth: usize::MAX,
            depth: self.depth - 1,
            ..self
        })
    }

    /// The number of multi-column containers around the strip.
    pub(crate) fn nesting(&self) -> usize {
        self.depth
    }

    /// True if a child with `style` of a box with the style `parent`, in a
    /// block formatting context of `bfc_depth`, spans the columns. A
    /// transformed parent keeps it in its column (measured in Chromium 148).
    pub(crate) fn takes_spanner(
        &self,
        bfc_depth: usize,
        style: &ComputedStyle,
        parent: &ComputedStyle,
    ) -> bool {
        spans_all(style) && self.bfc_depth == bfc_depth && !parent.has_transform()
    }
}

/// The baselines of a fragment, relative to its border box.
fn baselines_of(b: &BoxFragment) -> Baselines {
    Baselines {
        first: b.first_baseline,
        last: b.last_baseline,
    }
}

impl Strip {
    /// The content and its facts.
    fn content(&self) -> (&BoxFragment, &FactMap) {
        (&self.root, &self.facts)
    }

    /// How much higher the balanced columns of the strip are than its content
    /// divided by their number.
    fn slack(&self) -> f32 {
        let facts = self.facts.get(&self.root);
        if self.limit.is_some() || self.wraps || facts.forced || facts.spanners > 0 {
            return 0.0;
        }
        let least = (self.root.border_rect.height - facts.slack) / self.sizes.count as f32;
        (self.height - least).max(0.0)
    }

    /// Cuts the strip into columns: a row of columns for the content
    /// before, between and after the spanners.
    fn place(&self, budget: &mut ColumnBudget) -> Placed {
        let mut placed = Placed::default();
        let Some(parts) = &self.parts else {
            self.place_row(&self.root, &self.facts, true, &mut placed, budget);
            return placed;
        };
        let count = parts.len();
        let mut margin = CollapsedMargin::default();
        for (index, part) in parts.iter().enumerate() {
            match part {
                Part::Spanner(spanner) => {
                    let mut spanner = spanner.clone();
                    let of = |m| CollapsedMargin::new(margin_or_zero(m, self.available));
                    margin = margin.adjoin(of(&spanner.style.margin_top));
                    placed.height += margin.solve();
                    spanner.border_rect.y += placed.height;
                    placed.add_baselines(baselines_of(&spanner), spanner.border_rect.y);
                    placed.height += spanner.border_rect.height;
                    margin = of(&spanner.style.margin_bottom);
                    placed.fragments.push(Fragment::Box(spanner));
                }
                Part::Columns(root, facts) => {
                    placed.height += std::mem::take(&mut margin).solve();
                    self.place_row(root, facts, index + 1 == count, &mut placed, budget);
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
        let limit = self
            .limit
            .map(|l| (l - placed.height).max(self.units.device_px()));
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
            let lines = root.flow().is_some_and(|f| !f.lines.is_empty());
            if lines {
                placed.add_baselines(baselines_of(&piece), top);
            } else {
                for child in piece.children.iter() {
                    if let Fragment::Box(child) = child {
                        placed.add_baselines(baselines_of(child), top + child.border_rect.y);
                    }
                }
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
        let of = |rest: f32| Columns::uniform(rest, self.units.one());
        let total = root.border_rect.height + facts.get(root).below();
        let balanced = self.style.rare().column_fill == ColumnFill::Balance || !last;
        if !balanced {
            return match limit {
                Some(limit) if self.definite => of(limit),
                Some(limit) if total > limit => of(limit),
                _ => {
                    // The forced breaks alone make columns (measured in
                    // Chromium 148).
                    let forced = facts.get(root).forced;
                    of(if forced {
                        self.balanced(root, facts, total, 1, steps)
                    } else {
                        total.max(self.units.device_px())
                    })
                }
            };
        }
        let height = self.balanced(root, facts, total, self.sizes.count, steps);
        of(limit.map_or(height, |l| height.min(l)).max(if total > 0.0 {
            self.units.device_px()
        } else {
            0.0
        }))
    }

    /// The height of `count` balanced columns, or one for each part between
    /// forced breaks if these are more, for the content of `root`, which is
    /// `total` px high in the strip.
    fn balanced(
        &self,
        root: &BoxFragment,
        facts: &FactMap,
        total: f32,
        count: usize,
        steps: &Cell<usize>,
    ) -> f32 {
        let columns = |height: f32| Columns::uniform(height, self.units.one());
        let mut measure = |height: f32| Slicer::measure(&columns(height), facts, root, steps).1;
        let mut runs = vec![total];
        let mut unavoidable = false;
        if facts.get(root).forced {
            let columns = columns(total);
            let mut slicer = Slicer::measuring(&columns, facts, steps);
            slicer.slice_box(root, Pos::default(), 0.0, Tail::default());
            unavoidable = slicer.report.violated;
            let end = root.border_rect.height + facts.get(root).overflow;
            runs = balance::runs(&slicer.forced, end.max(slicer.reached));
        } else if count == 1 {
            return total;
        }
        let count = count.max(runs.len());
        if let [content] = runs.as_mut_slice() {
            *content = (*content - facts.get(root).slack).max(0.0);
        }
        let low = balance::lowest(&runs, count).max(facts.get(root).least);
        balance::search((low.min(total), total), self.units, &mut measure, &|r| {
            r.columns <= count && (unavoidable || !r.violated)
        })
    }

    /// The left edge of a column in the content box of the container.
    fn column_x(&self, column: usize) -> f32 {
        let x = self.units.round(column as f32 * self.sizes.stride);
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
