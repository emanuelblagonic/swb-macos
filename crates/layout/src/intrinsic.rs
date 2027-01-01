//! Intrinsic (content-based) widths: min-content and max-content.
//!
//! <https://www.w3.org/TR/css-sizing-3/#intrinsic-sizes>. Used for
//! shrink-to-fit widths (floats, inline-blocks, absolutely positioned
//! boxes), for flex base sizes and for grid track sizes.

use swb_style::{BoxSizing, Clear, ComputedStyle, FlexBasis, FlexWrap, MaxSize, Size, SizeKeyword};

use crate::LayoutContext;
use crate::block::{
    BoxEdges, ContainingBlock, clamp_height, content_size, resolve_max_size, resolve_size,
};
use crate::box_tree::{
    BlockContainer, BlockLevelBox, BoxBase, IndependentBox, IndependentContents,
};
use crate::inline;
use crate::keywords::{Keywords, definite_height, widths_limit_to_content};

/// Min-content and max-content widths.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ContentSizes {
    pub(crate) min: f32,
    pub(crate) max: f32,
}

impl ContentSizes {
    /// Both sizes are `size`.
    pub(crate) fn both(size: f32) -> ContentSizes {
        ContentSizes {
            min: size,
            max: size,
        }
    }

    fn max_with(self, other: ContentSizes) -> ContentSizes {
        ContentSizes {
            min: self.min.max(other.min),
            max: self.max.max(other.max),
        }
    }

    /// The sizes with negative values raised to 0: a float contributes its
    /// margin box, at least 0, so a negative margin does not shrink the line
    /// (Chromium).
    pub(crate) fn non_negative(self) -> ContentSizes {
        ContentSizes {
            min: self.min.max(0.0),
            max: self.max.max(0.0),
        }
    }

    fn add(self, v: f32) -> ContentSizes {
        ContentSizes {
            min: self.min + v,
            max: self.max + v,
        }
    }
}

/// The content sizes of a box with inline-size containment (`contain`,
/// `container-type`): those of an empty box, or
/// `contain-intrinsic-inline-size`. A block that is not a formatting
/// context root (`contain` alone) has them too.
fn contained_sizes(style: &ComputedStyle) -> Option<ContentSizes> {
    style.has_inline_size_containment().then(|| {
        let w = style.contain_intrinsic_width.size();
        ContentSizes { min: w, max: w }
    })
}

/// Makes the definite content height of the box with style `style` the
/// base of the percentage heights of its children's intrinsic sizes
/// (Chromium resolves them against a definite height; `logo` in
/// `tools/probes/css-videojs-2a.json`: an inline SVG with `height: 100%`
/// in a flex container of height 40px is as wide as its ratio makes it).
/// A percentage `height` of the box resolves against the previous base
/// (`pct-height-in-pct-height`). `stretched` is the content height that the box stretches
/// to, if it does: it is definite too. Returns the previous base, which the caller restores.
fn enter_container(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    stretched: Option<f32>,
) -> Option<f32> {
    let v_edges = BoxEdges::resolve(style, 0.0).sum().vertical();
    let cb = ContainingBlock {
        width: 0.0,
        height: ctx.intrinsic_height_base,
    };
    let base = definite_height(style, cb, v_edges).or(stretched);
    let base = base.map(|height| clamp_height(style, height, cb, v_edges));
    std::mem::replace(&mut ctx.intrinsic_height_base, base)
}

/// Content-box sizes of an independent box's contents (kept).
pub(crate) fn independent_content_sizes(
    ctx: &mut LayoutContext<'_>,
    ib: &IndependentBox,
) -> ContentSizes {
    ctx.content_sizes_of(ib.base.id, |ctx, stretched, content_only| {
        compute_independent_sizes(ctx, ib, stretched, content_only)
    })
}

/// The min-content width of the content of a box with a ratio: the automatic minimum width
/// of a flex item, also if the ratio gives a smaller width (CSS Flexbox 1 §4.5; Chromium).
/// `None` for a box without a ratio.
pub(crate) fn least_ratio_width(ctx: &mut LayoutContext<'_>, ib: &IndependentBox) -> Option<f32> {
    if !crate::aspect::has_ratio(ib) {
        return None;
    }
    let saved = std::mem::replace(&mut ctx.intrinsic_content_only, true);
    let sizes = independent_content_sizes(ctx, ib);
    ctx.intrinsic_content_only = saved;
    Some(sizes.min)
}

/// The automatic minimum width of `ib` in a containing block with the definite height
/// `cb_height`, if it has one: its min-content width if its width comes from its height
/// through a ratio, else 0. `stretched` is the content height that it stretches to, if that
/// gives its width.
pub(crate) fn automatic_min_width(
    ctx: &mut LayoutContext<'_>,
    ib: &IndependentBox,
    cb_height: Option<f32>,
    stretched: Option<f32>,
) -> f32 {
    let style = &ib.base.style;
    // `overflow` does not apply to a select.
    let grows = if crate::aspect::is_select(ib) {
        crate::aspect::takes_width_from_height(style)
    } else {
        crate::aspect::grows_to_content_width(style)
    };
    if !crate::aspect::applies_to(ib)
        || !grows
        || crate::aspect::width_of_definite_height(style, cb_height, stretched).is_none()
    {
        return 0.0;
    }
    let least = with_height_base(ctx, cb_height, |ctx| {
        with_stretch(ctx, stretched, |ctx| least_ratio_width(ctx, ib))
    });
    least.unwrap_or(0.0)
}

/// [`automatic_min_width`] of a box in `area`, in a containing block with the height
/// `cb_height`.
pub(crate) fn automatic_min_in(
    ctx: &mut LayoutContext<'_>,
    ib: &IndependentBox,
    area: &crate::aspect::RatioArea,
    cb_height: Option<f32>,
) -> f32 {
    let height = area.height().filter(|_| crate::aspect::grows_in(ib, area));
    height.map_or(0.0, |height| {
        automatic_min_width(ctx, ib, cb_height, Some(height))
    })
}

/// [`automatic_min_width`] of a block box.
pub(crate) fn block_automatic_min_width(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    contents: &BlockContainer,
    marker: Option<&crate::box_tree::Marker>,
    cb_height: Option<f32>,
) -> f32 {
    if !crate::aspect::grows_to_content_width(&base.style)
        || crate::aspect::width_of_definite_height(&base.style, cb_height, None).is_none()
    {
        return 0.0;
    }
    if let Some(sizes) = contained_sizes(&base.style) {
        return sizes.min;
    }
    with_height_base(ctx, cb_height, |ctx| {
        block_own_sizes(ctx, base, contents, marker).min
    })
}

/// [`independent_content_sizes`] of a box in a containing block with the definite height
/// `cb_height`, if it has one. The box stretches to the content height `stretched`, if it does.
pub(crate) fn content_sizes_in(
    ctx: &mut LayoutContext<'_>,
    ib: &IndependentBox,
    cb_height: Option<f32>,
    stretched: Option<f32>,
) -> ContentSizes {
    with_height_base(ctx, cb_height, |ctx| {
        with_stretch(ctx, stretched, |ctx| independent_content_sizes(ctx, ib))
    })
}

/// `compute` with the definite height `height` as the base of percentage heights, if it is one.
pub(crate) fn with_height_base<R>(
    ctx: &mut LayoutContext<'_>,
    height: Option<f32>,
    compute: impl FnOnce(&mut LayoutContext<'_>) -> R,
) -> R {
    let saved = std::mem::replace(&mut ctx.intrinsic_height_base, height);
    let result = compute(ctx);
    ctx.intrinsic_height_base = saved;
    result
}

/// `compute` for a box that stretches to the content height `stretched`, if it does.
pub(crate) fn with_stretch<R>(
    ctx: &mut LayoutContext<'_>,
    stretched: Option<f32>,
    compute: impl FnOnce(&mut LayoutContext<'_>) -> R,
) -> R {
    let saved = std::mem::replace(&mut ctx.intrinsic_stretch, stretched);
    let result = compute(ctx);
    ctx.intrinsic_stretch = saved;
    result
}

fn compute_independent_sizes(
    ctx: &mut LayoutContext<'_>,
    ib: &IndependentBox,
    stretched: Option<f32>,
    content_only: bool,
) -> ContentSizes {
    // Size and inline-size containment (`contain`, `container-type`; ADR
    // 0038): the inline sizes of an empty box, or
    // `contain-intrinsic-inline-size` (measured in Chromium 148,
    // `containment-shrink-to-fit`). Replaced elements have their natural
    // size from the box tree.
    // A block, flex or grid container with an aspect ratio and a definite
    // height is as wide as the ratio makes it (CSS Sizing 4 §5.1; Chromium),
    // also with containment.
    if !content_only
        && crate::aspect::applies_to(ib)
        && let base = ctx.intrinsic_height_base
        && let Some(w) = crate::aspect::width_of_definite_height(&ib.base.style, base, stretched)
    {
        return ContentSizes { min: w, max: w };
    }
    if !matches!(ib.contents, IndependentContents::Replaced(_))
        && let Some(sizes) = contained_sizes(&ib.base.style)
    {
        let style = &ib.base.style;
        // An empty multi-column container still has its columns and gaps
        // (`contain-inline-size` in `tools/probes/multi-column-swb.json`).
        let columns = matches!(ib.contents, IndependentContents::Flow(_))
            && crate::columns::is_multicol(style)
            && style.contain_intrinsic_width.length.is_none();
        return if columns {
            columns_content_sizes(style, sizes, ctx.scale)
        } else {
            sizes
        };
    }
    match &ib.contents {
        IndependentContents::Flow(container) => {
            let saved = enter_container(ctx, &ib.base.style, stretched);
            let sizes = flow_root_content_sizes(ctx, container, &ib.base.style);
            ctx.intrinsic_height_base = saved;
            with_inside_marker(ctx, sizes, container, ib.marker.as_ref())
        }
        IndependentContents::Flex(items) => {
            let saved = enter_container(ctx, &ib.base.style, stretched);
            let sizes = flex_content_sizes(ctx, &ib.base.style, items);
            ctx.intrinsic_height_base = saved;
            sizes
        }
        IndependentContents::Grid(items) => {
            let saved = enter_container(ctx, &ib.base.style, stretched);
            let sizes = crate::grid::content_sizes(ctx, &ib.base, items);
            ctx.intrinsic_height_base = saved;
            sizes
        }
        IndependentContents::Replaced(r) => {
            let edges = BoxEdges::resolve(&ib.base.style, 0.0);
            let base = ctx.intrinsic_height_base;
            let heights = (base, stretched);
            let w = crate::replaced::natural_content_width(&ib.base.style, r, heights, &edges);
            ContentSizes { min: w, max: w }
        }
        IndependentContents::Table(table) => {
            // The table's contribution without margins, border and padding.
            let style = &ib.base.style;
            let outer = crate::table::table_outer_sizes(ctx, ib, table);
            let edges = BoxEdges::resolve(style, 0.0).sum().horizontal() + fixed_margins(style);
            ContentSizes {
                min: (outer.min - edges).max(0.0),
                max: (outer.max - edges).max(0.0),
            }
        }
        IndependentContents::Control(control) => {
            let saved = enter_container(ctx, &ib.base.style, stretched);
            let sizes = crate::control::content_sizes(ctx, &ib.base, control);
            ctx.intrinsic_height_base = saved;
            sizes
        }
    }
}

/// Content-box sizes of a flex container with style `style` and `items`.
///
/// Chromium's rules (measured, `tools/probes/flex-intrinsic.json`), which
/// follow <https://drafts.csswg.org/css-flexbox-1/#intrinsic-main-sizes>
/// only in part:
///
/// - A single-line row container: the min-content size is the sum of the
///   items' min-content contributions, the max-content size the sum of
///   their max-content contributions, plus the gaps (percentage gaps count
///   as 0). The spec's flex-fraction algorithm is not used.
/// - A multi-line row container: the min-content size is the largest
///   min-content contribution (no gaps); the max-content size is the sum
///   as above, but at least the min-content size.
/// - A column container: the largest contribution of each kind.
pub(crate) fn flex_content_sizes(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    items: &[IndependentBox],
) -> ContentSizes {
    let row = style.flex_direction.is_row();
    let single_line = style.flex_wrap == FlexWrap::Nowrap;
    let mut sizes = ContentSizes::default();
    let in_flow = items
        .iter()
        .filter(|item| !item.base.style.is_absolutely_positioned());
    let mut count = 0_usize;
    for item in in_flow {
        count += 1;
        let stretched = ctx
            .intrinsic_height_base
            .filter(|_| row && single_line)
            .and_then(|height| crate::flex::intrinsic_stretch(item, style, height));
        let c = with_stretch(ctx, stretched, |ctx| {
            crate::table::TableCache::percent_free(ctx, |ctx| flex_item_contribution(ctx, item))
        });
        if !row {
            sizes = sizes.max_with(c.plain);
        } else if single_line {
            sizes.min += c.clamped.min;
            sizes.max += c.clamped.max;
        } else {
            sizes.min = sizes.min.max(c.plain.min);
            sizes.max += c.clamped.max;
        }
    }
    if row && count > 1 {
        // The gaps between the items of one line; percentages resolve
        // against 0 for intrinsic sizes.
        let gaps = crate::flex::gap(&style.column_gap, 0.0) * (count - 1) as f32;
        sizes.max += gaps;
        if single_line {
            sizes.min += gaps;
        }
    }
    if row && !single_line {
        // The limited maxima can add up to less than the largest unlimited
        // minimum; the max-content size is never below the min-content size
        // (Chromium 148 in a `max-content` grid track). The users of these
        // sizes in swb do not go below the min-content size either, so no
        // test shows this line.
        sizes.max = sizes.max.max(sizes.min);
    }
    sizes
}

/// The contribution of a flex item to the intrinsic sizes of its row
/// container (margin box).
struct FlexContribution {
    /// The item's min-content and max-content contributions.
    plain: ContentSizes,
    /// `plain` adjusted by a definite `flex-basis`.
    clamped: ContentSizes,
}

impl FlexContribution {
    /// A contribution that no `flex-basis` limits.
    fn unclamped(plain: ContentSizes) -> FlexContribution {
        FlexContribution {
            plain,
            clamped: plain,
        }
    }
}

/// The contribution of `item` to its row container. If the item has a
/// definite `flex-basis`, the contribution is limited by it
/// ([`limit_by_basis`]), and the minimum width undoes a reduction below
/// the plain contribution (CSS Flexbox 1 §9.9.3 "clamped by its flex base
/// size",
/// <https://drafts.csswg.org/css-flexbox-1/#intrinsic-item-contributions>).
/// With `flex-basis: auto`, `content` or a percentage, no limit applies
/// (measured in Chromium: `flex-shrink: 0` text items contribute their
/// min-content size, not their max-content size).
fn flex_item_contribution(ctx: &mut LayoutContext<'_>, item: &IndependentBox) -> FlexContribution {
    let style = &item.base.style;
    let mut content = None;
    let automatic = own_automatic_min(ctx, item);
    let plain = match &item.contents {
        IndependentContents::Table(_)
        | IndependentContents::Replaced(_)
        | IndependentContents::Control(_) => independent_outer_sizes(ctx, item),
        _ => outer_sizes(style, automatic, || {
            let c = independent_content_sizes(ctx, item);
            content = Some(c);
            c
        }),
    };
    let edge_sum = BoxEdges::resolve(style, 0.0).sum().horizontal();
    // A `flex-basis` that does not depend on the container (not `auto`,
    // `content`, a keyword or a percentage).
    let FlexBasis::Size(basis) = &style.flex_basis else {
        return FlexContribution::unclamped(plain);
    };
    let Some(basis) = resolve_size(basis, None, style.box_sizing, edge_sum) else {
        return FlexContribution::unclamped(plain);
    };
    let outer = edge_sum + fixed_margins(style);
    let keywords = Keywords::of_width(style, None, || {
        *content.get_or_insert_with(|| independent_content_sizes(ctx, item))
    });
    let max_width = keywords
        .max_size(&style.max_width, None, style.box_sizing, edge_sum)
        .unwrap_or(f32::INFINITY);
    let limit = |c: f32| limit_by_basis(style, c, basis + outer, max_width + outer);
    let mut clamped = ContentSizes {
        min: limit(plain.min),
        max: limit(plain.max),
    };
    // The minimum width undoes a reduction below the plain contribution
    // (it wins over `max-width`, as in Chromium 148). It can need the
    // content sizes, so compute it only then.
    if clamped.min < plain.min || clamped.max < plain.max {
        let mut floor = flex_min_width(ctx, item, content, edge_sum, max_width) + outer;
        if matches!(item.contents, IndependentContents::Table(_)) {
            // A table is never narrower than its min-content width, whatever
            // its basis, `width`, `min-width` and `max-width` (measured in
            // Chromium 148).
            floor = floor.max(plain.min);
        }
        let raise = |v: f32, c: f32| if v < c { v.max(floor) } else { v };
        clamped.min = raise(clamped.min, plain.min);
        clamped.max = raise(clamped.max, plain.max);
    }
    FlexContribution { plain, clamped }
}

/// The basis limits of §9.9.3 for a contribution `c` (margin box) of an
/// item with the definite basis `basis_outer` and the `max-width`
/// `max_outer` (both margin box): at most the basis if the item cannot
/// grow, at least the basis if it cannot shrink, then `max-width`. The
/// caller applies the minimum width.
fn limit_by_basis(style: &ComputedStyle, c: f32, basis_outer: f32, max_outer: f32) -> f32 {
    let mut v = c;
    if style.flex_grow <= 0.0 {
        v = v.min(basis_outer);
    }
    if style.flex_shrink <= 0.0 {
        v = v.max(basis_outer);
    }
    v.min(max_outer)
}

/// The used minimum width (content box) of a row flex item, for the lower
/// limit of its contribution: `min-width`, or for `auto` the automatic
/// minimum size (CSS Flexbox 1 §4.5) with the item's min-content size
/// (`content` if known), a definite `width` and `max_width` (content box).
fn flex_min_width(
    ctx: &mut LayoutContext<'_>,
    item: &IndependentBox,
    content: Option<ContentSizes>,
    edge_sum: f32,
    max_width: f32,
) -> f32 {
    let style = &item.base.style;
    match &style.min_width {
        Size::Auto => {
            let width = resolve_size(&style.width, None, style.box_sizing, edge_sum);
            let min_content = || {
                let content = content.unwrap_or_else(|| independent_content_sizes(ctx, item));
                let least = least_ratio_width(ctx, item).unwrap_or(0.0);
                content.min.max(least)
            };
            crate::flex::automatic_min_main(style, true, min_content, max_width, width)
        }
        other => {
            let sizes = || content.unwrap_or_else(|| independent_content_sizes(ctx, item));
            Keywords::of_width(style, None, sizes)
                .size(other, None, style.box_sizing, edge_sum)
                .unwrap_or(0.0)
        }
    }
}

/// [`automatic_min_width`] of a box in the container whose content sizes are computed.
fn own_automatic_min(ctx: &mut LayoutContext<'_>, ib: &IndependentBox) -> f32 {
    let (base, stretched) = (ctx.intrinsic_height_base, ctx.intrinsic_stretch);
    automatic_min_width(ctx, ib, base, stretched)
}

/// Margin-box sizes of an independent box, honoring a fixed `width`.
pub(crate) fn independent_outer_sizes(
    ctx: &mut LayoutContext<'_>,
    ib: &IndependentBox,
) -> ContentSizes {
    let style = &ib.base.style;
    if let IndependentContents::Table(table) = &ib.contents {
        // The height that the table stretches to is not that of its cells.
        return with_stretch(ctx, None, |ctx| {
            crate::table::table_outer_sizes(ctx, ib, table)
        });
    }
    if let IndependentContents::Replaced(r) = &ib.contents {
        // Percentages count as `auto`; with a percentage `width` or
        // `max-width`, the min-content contribution is the `min-width`
        // (Chromium: compressible replaced elements, CSS Sizing 3 §5.2.2).
        let edges = BoxEdges::resolve(style, 0.0);
        let extra = edges.sum().horizontal() + fixed_margins(style);
        let heights = (ctx.intrinsic_height_base, ctx.intrinsic_stretch);
        let max = crate::replaced::intrinsic_width(style, r, heights, &edges) + extra;
        let percentage = |lp: Option<&swb_style::LengthPercentage>| {
            lp.is_some_and(swb_style::LengthPercentage::has_percentage)
        };
        let min = if percentage(style.width.as_length_percentage())
            || percentage(style.max_width.as_length_percentage())
        {
            let edge_sum = edges.sum().horizontal();
            let min_width =
                resolve_size(&style.min_width, None, style.box_sizing, edge_sum).unwrap_or(0.0);
            min_width + extra
        } else {
            max
        };
        return ContentSizes { min, max };
    }
    let automatic = own_automatic_min(ctx, ib);
    let sizes = outer_sizes(style, automatic, || {
        let sizes = independent_content_sizes(ctx, ib);
        if crate::aspect::applies_to(ib) {
            crate::aspect::limited_sizes(style, ctx.intrinsic_height_base, sizes)
        } else {
            sizes
        }
    });
    let Some(width) = compressed_width(ib) else {
        return sizes;
    };
    let edge_sum = BoxEdges::resolve(style, 0.0).sum().horizontal();
    let max = resolve_max_size(&style.max_width, None, style.box_sizing, edge_sum);
    let min = resolve_size(&style.min_width, None, style.box_sizing, edge_sum);
    let width = width
        .min(max.unwrap_or(f32::INFINITY))
        .max(min.unwrap_or(0.0));
    ContentSizes {
        min: width + edge_sum + fixed_margins(style),
        max: sizes.max,
    }
}

/// The min-content width (content box, without `min-width` and `max-width`)
/// of a control that is a compressible replaced element with a percentage in
/// its `width`, which counts as 0; `None` for other boxes
/// ([`crate::control::is_compressible`]).
pub(crate) fn compressed_width(ib: &IndependentBox) -> Option<f32> {
    let IndependentContents::Control(control) = &ib.contents else {
        return None;
    };
    let style = &ib.base.style;
    let width = style.width.as_length_percentage()?;
    if !width.has_percentage() || !crate::control::is_compressible(control) {
        return None;
    }
    let edge_sum = BoxEdges::resolve(style, 0.0).sum().horizontal();
    Some(content_size(width.resolve(0.0), style.box_sizing, edge_sum))
}

fn block_level_outer_sizes(ctx: &mut LayoutContext<'_>, b: &BlockLevelBox) -> ContentSizes {
    match b {
        BlockLevelBox::Block {
            base,
            contents,
            marker,
        } => {
            let base_height = ctx.intrinsic_height_base;
            let marker = marker.as_ref();
            let automatic = block_automatic_min_width(ctx, base, contents, marker, base_height);
            outer_sizes(&base.style, automatic, || {
                let sizes = block_content_sizes(ctx, base, contents, marker);
                crate::aspect::limited_sizes(&base.style, base_height, sizes)
            })
        }
        BlockLevelBox::Independent(ib) | BlockLevelBox::Float(ib) => {
            independent_outer_sizes(ctx, ib)
        }
        BlockLevelBox::AbsolutelyPositioned(_) => ContentSizes::default(),
        BlockLevelBox::InInline(b) => block_level_outer_sizes(ctx, &b.block),
    }
}

/// Content-box sizes of the block box `base` that is no formatting context root (kept).
pub(crate) fn block_content_sizes(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    contents: &BlockContainer,
    marker: Option<&crate::box_tree::Marker>,
) -> ContentSizes {
    let height_base = ctx.intrinsic_height_base;
    if let Some(w) = crate::aspect::width_of_definite_height(&base.style, height_base, None) {
        return ContentSizes { min: w, max: w };
    }
    if let Some(sizes) = contained_sizes(&base.style) {
        return sizes;
    }
    block_own_sizes(ctx, base, contents, marker)
}

/// [`block_content_sizes`] of the content alone, not from the ratio of the box.
fn block_own_sizes(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    contents: &BlockContainer,
    marker: Option<&crate::box_tree::Marker>,
) -> ContentSizes {
    ctx.content_sizes_of(base.id, |ctx, _, _| {
        // An anonymous block is not between a percentage height and its base.
        let saved = match base.node {
            Some(_) => enter_container(ctx, &base.style, None),
            None => ctx.intrinsic_height_base,
        };
        let sizes = container_content_sizes(ctx, contents, &base.style);
        ctx.intrinsic_height_base = saved;
        with_inside_marker(ctx, sizes, contents, marker)
    })
}

/// `sizes`, the content sizes of the list item contents `container`, with
/// the width of an inside marker. It is in the first line: with inline
/// content it adds to the max-content width; with block content, the first
/// block's line is as wide as the marker and its text, which the maximum
/// of the widths approximates. The min-content width is at least the
/// marker's. An outside marker takes no room in the content box.
fn with_inside_marker(
    ctx: &mut LayoutContext<'_>,
    sizes: ContentSizes,
    container: &BlockContainer,
    marker: Option<&crate::box_tree::Marker>,
) -> ContentSizes {
    let Some(marker) = marker.filter(|m| !m.outside) else {
        return sizes;
    };
    let width = crate::list_marker::shape_marker(ctx, marker).width;
    let max = match container {
        BlockContainer::Inline(_) => sizes.max + width,
        BlockContainer::Blocks(_) => sizes.max.max(width),
    };
    ContentSizes {
        min: sizes.min.max(width),
        max,
    }
}

/// The content sizes of a block container as one column.
pub(crate) fn container_content_sizes(
    ctx: &mut LayoutContext<'_>,
    container: &BlockContainer,
    style: &ComputedStyle,
) -> ContentSizes {
    match container {
        BlockContainer::Inline(ifc) => inline::content_sizes(ctx, ifc, style),
        BlockContainer::Blocks(children) => blocks_content_sizes(ctx, children),
    }
}

/// The content sizes of a block container that establishes a block
/// formatting context, which can be a multi-column container.
fn flow_root_content_sizes(
    ctx: &mut LayoutContext<'_>,
    container: &BlockContainer,
    style: &ComputedStyle,
) -> ContentSizes {
    let multicol = crate::columns::is_multicol(style);
    let outer = std::mem::replace(&mut ctx.skip_spanners, multicol);
    let sizes = container_content_sizes(ctx, container, style);
    ctx.skip_spanners = outer;
    if multicol {
        let sizes = columns_content_sizes(style, sizes, ctx.scale);
        let spanners = spanner_sizes(ctx, container);
        ContentSizes {
            min: sizes.min.max(spanners.min),
            max: sizes.max.max(spanners.max),
        }
    } else {
        sizes
    }
}

/// The content sizes of a multi-column container with the content sizes
/// `content` in one column (measured in Chromium 148): `column-count` times
/// the content with the gaps, where a column is at least `column-width`
/// wide for the max-content size and at most that for the min-content
/// size. The boxes that span the columns are not in it.
fn columns_content_sizes(style: &ComputedStyle, content: ContentSizes, scale: f32) -> ContentSizes {
    let width = style.column_width;
    let count = style.column_count.unwrap_or(1).max(1) as f32;
    let gaps = crate::columns::column_gap(style, 0.0, scale) * (count - 1.0);
    ContentSizes {
        min: match width {
            Some(width) => content.min.min(width),
            None => content.min * count + gaps,
        },
        max: content.max.max(width.unwrap_or(0.0)) * count + gaps,
    }
}

/// True for a box that spans the columns around it. Box construction makes
/// such a box independent.
fn is_spanner(child: &BlockLevelBox) -> bool {
    matches!(child, BlockLevelBox::Independent(ib)
        if crate::columns::spans_all(&ib.base.style))
}

/// The content sizes of the boxes that span all columns, which are among
/// the block-level descendants of `container`.
fn spanner_sizes(ctx: &mut LayoutContext<'_>, container: &BlockContainer) -> ContentSizes {
    let BlockContainer::Blocks(children) = container else {
        return ContentSizes::default();
    };
    let mut sizes = ContentSizes::default();
    for child in children {
        let child = match child {
            BlockLevelBox::InInline(b) => &b.block,
            other => other,
        };
        let spanner = match child {
            _ if is_spanner(child) => block_level_outer_sizes(ctx, child),
            BlockLevelBox::Block { contents, .. } => spanner_sizes(ctx, contents),
            _ => continue,
        };
        sizes = sizes.max_with(spanner);
    }
    sizes
}

/// The content sizes of block-level children, with floats as in Chromium's
/// `BlockLayoutAlgorithm::ComputeMinMaxSizes`: floats and a box that
/// establishes a BFC after them share a "line", so their max-content
/// widths add up; a float or BFC root with `clear` starts a new line on the
/// cleared sides, and any other in-flow box ends the line.
///
/// Parts of this function are derived from Chromium's
/// `third_party/blink/renderer/core/layout/block_layout_algorithm.cc`
/// (`ComputeMinMaxSizes`; Copyright The Chromium Authors, BSD-3-Clause);
/// see `THIRD_PARTY_NOTICES.md`.
fn blocks_content_sizes(ctx: &mut LayoutContext<'_>, children: &[BlockLevelBox]) -> ContentSizes {
    let mut sizes = ContentSizes::default();
    let mut left = 0.0_f32;
    let mut right = 0.0_f32;
    for child in children {
        let child = match child {
            BlockLevelBox::InInline(b) => &b.block,
            other => other,
        };
        if matches!(child, BlockLevelBox::AbsolutelyPositioned(_))
            || ctx.skip_spanners && is_spanner(child)
        {
            continue;
        }
        let floating = matches!(child, BlockLevelBox::Float(_));
        let new_fc = matches!(child, BlockLevelBox::Independent(_));
        let child_sizes = block_level_outer_sizes(ctx, child);
        sizes.min = sizes.min.max(child_sizes.min);
        if floating || new_fc {
            let clear = child_style(child).map_or(Clear::None, |s| s.clear);
            if clear != Clear::None {
                sizes.max = sizes.max.max(left + right);
            }
            if matches!(clear, Clear::Left | Clear::Both) {
                left = 0.0;
            }
            if matches!(clear, Clear::Right | Clear::Both) {
                right = 0.0;
            }
        }
        if floating {
            let contribution = child_sizes.non_negative().max;
            if child_style(child).is_some_and(|s| s.float == swb_style::Float::Right) {
                right += contribution;
            } else {
                left += contribution;
            }
            sizes.max = sizes.max.max(left + right);
        } else {
            let line = if new_fc { left + right } else { 0.0 };
            sizes.max = sizes.max.max(line + child_sizes.max);
            left = 0.0;
            right = 0.0;
        }
    }
    sizes
}

/// The style of a block-level box.
fn child_style(b: &BlockLevelBox) -> Option<&ComputedStyle> {
    match b {
        BlockLevelBox::Block { base, .. } => Some(&base.style),
        BlockLevelBox::Independent(ib)
        | BlockLevelBox::Float(ib)
        | BlockLevelBox::AbsolutelyPositioned(ib) => Some(&ib.base.style),
        BlockLevelBox::InInline(b) => child_style(&b.block),
    }
}

/// Adds padding, border and fixed margins to content sizes; a fixed
/// `width` replaces the content sizes, and a keyword gives both the same size of the
/// content (`fit-content` each its own, and `stretch` is `auto`: the space is not known).
fn outer_sizes(
    style: &ComputedStyle,
    automatic_min: f32,
    content: impl FnOnce() -> ContentSizes,
) -> ContentSizes {
    let edge_sum = BoxEdges::resolve(style, 0.0).sum().horizontal();
    let mut content = Some(content);
    let mut sizes = ContentSizes::default();
    let fixed = definite_size(&style.width, style.box_sizing, edge_sum);
    if fixed.is_none() || widths_limit_to_content(style) {
        sizes = content.take().map_or(sizes, |content| content());
    }
    let of_property = |size: &Size| match size.keyword() {
        Some(SizeKeyword::MinContent) => Some(ContentSizes::both(sizes.min)),
        Some(SizeKeyword::MaxContent) => Some(ContentSizes::both(sizes.max)),
        Some(SizeKeyword::FitContent) => Some(sizes),
        Some(SizeKeyword::Stretch) => None,
        None => definite_size(size, style.box_sizing, edge_sum).map(ContentSizes::both),
    };
    let inner = of_property(&style.width).unwrap_or(sizes);
    let max = match &style.max_width {
        MaxSize::None => None,
        MaxSize::Keyword(keyword) => of_property(&Size::Keyword(*keyword)),
        MaxSize::LengthPercentage(lp) => of_property(&Size::LengthPercentage(lp.clone())),
    };
    let max = max.unwrap_or(ContentSizes::both(f32::INFINITY));
    let min = if style.min_width.is_auto() {
        // `max-width` limits the automatic minimum.
        ContentSizes {
            min: max.min.min(automatic_min),
            max: max.max.min(automatic_min),
        }
    } else {
        of_property(&style.min_width).unwrap_or_default()
    };
    ContentSizes {
        min: inner.min.min(max.min).max(min.min),
        max: inner.max.min(max.max).max(min.max),
    }
    .add(edge_sum + fixed_margins(style))
}

/// A size property that does not depend on the containing block, as a content-box size.
fn definite_size(size: &Size, box_sizing: BoxSizing, edges: f32) -> Option<f32> {
    let lp = size.as_length_percentage()?;
    (!lp.has_percentage()).then(|| content_size(lp.resolve(0.0), box_sizing, edges))
}

/// The sum of the left and right margins that do not depend on the
/// containing block (percentages and `auto` count as 0), for intrinsic
/// sizes.
pub(crate) fn fixed_margins(style: &ComputedStyle) -> f32 {
    let m = |lp: &swb_style::LengthPercentageOrAuto| match lp.non_auto() {
        Some(lp) if !lp.has_percentage() => lp.resolve(0.0),
        _ => 0.0,
    };
    m(&style.margin_left) + m(&style.margin_right)
}

#[cfg(test)]
mod tests {
    // The widths in these tests were measured with Chromium 148
    // (`tools/probes/flex-intrinsic.json`).

    /// The width of the flex container `#f` as a float in a box of
    /// `avail` px, that is its min-content size for 0 and its max-content
    /// size for a large `avail`.
    fn width(container_style: &str, items: &str, avail: u32) -> f32 {
        let html = format!(
            "<style>.a {{ width: 50px; height: 10px }}</style>\
             <div style='width: {avail}px'><div style='float: left'>\
             <div id=f style='display: flex; {container_style}'>{items}</div></div></div>"
        );
        let l = crate::test_support::layout_html(&crate::test_support::body(&html));
        l.rect("f").width
    }

    fn items(n: usize, style: &str) -> String {
        format!("<div class=a style='{style}'></div>").repeat(n)
    }

    #[test]
    fn a_single_line_row_adds_the_contributions_and_gaps() {
        assert_eq!(width("", &items(3, ""), 0), 150.0);
        assert_eq!(width("", &items(3, "margin: 0 5px"), 0), 180.0);
        assert_eq!(width("gap: 10px", &items(3, ""), 0), 170.0);
        assert_eq!(width("gap: 10%", &items(3, ""), 0), 150.0);
        assert_eq!(
            width("flex-direction: row-reverse", &items(3, ""), 0),
            150.0
        );
    }

    #[test]
    fn a_multi_line_row_and_a_column_take_the_largest_contribution() {
        assert_eq!(width("flex-wrap: wrap", &items(3, ""), 0), 50.0);
        assert_eq!(width("flex-wrap: wrap; gap: 10px", &items(3, ""), 0), 50.0);
        assert_eq!(
            width("flex-wrap: wrap; gap: 10px", &items(3, ""), 3000),
            170.0
        );
        assert_eq!(width("flex-direction: column", &items(3, ""), 0), 50.0);
        assert_eq!(width("flex-direction: column", &items(3, ""), 3000), 50.0);
    }

    #[test]
    fn a_definite_flex_basis_limits_the_contributions() {
        // Cannot grow: at most the basis.
        assert_eq!(width("", &items(3, "flex: 0 1 20px"), 0), 60.0);
        assert_eq!(width("", &items(3, "flex: 0 1 20px"), 3000), 60.0);
        // Cannot shrink: at least the basis.
        assert_eq!(width("", &items(3, "flex: 0 0 100px"), 0), 300.0);
        assert_eq!(width("", &items(3, "flex: 0 0 100px"), 3000), 300.0);
        // Can grow and shrink: no limit.
        assert_eq!(width("", &items(3, "flex: 1 1 20px"), 0), 150.0);
        // A wrapping container: the largest minimum, the sum of the limited maxima.
        assert_eq!(
            width("flex-wrap: wrap", &items(3, "flex: 0 0 100px"), 0),
            50.0
        );
        assert_eq!(
            width("flex-wrap: wrap", &items(3, "flex: 0 0 100px"), 3000),
            300.0
        );
        assert_eq!(
            width("flex-wrap: wrap", &items(3, "flex-basis: 0"), 3000),
            50.0
        );
        // `min-width: auto` keeps a text item at its min-content size.
        let text = "<span style='flex-basis: 0'>aaaa bbbb</span>".repeat(3);
        assert_eq!(width("", &text, 3000), width("", &text, 0));
        // An automatic basis or a percentage does not limit.
        assert_eq!(width("", &items(3, "flex: 0 0 auto"), 0), 150.0);
        assert_eq!(width("", &items(3, "flex: 0 0 50%"), 0), 150.0);
    }

    #[test]
    fn max_width_limits_a_basis_and_min_width_wins_over_it() {
        // A basis that the item cannot shrink below, then `max-width`.
        assert_eq!(
            width("", &items(3, "flex: 0 0 200px; max-width: 80px"), 0),
            240.0
        );
        // `min-width` above `max-width`: the used width is `min-width`,
        // whatever the basis does.
        for flex in ["0 1 25px", "0 0 25px", "1 1 25px"] {
            let style = format!("flex: {flex}; min-width: 20px; max-width: 10px");
            assert_eq!(width("", &items(3, &style), 0), 60.0, "{flex}");
            assert_eq!(width("", &items(3, &style), 3000), 60.0, "{flex}");
        }
        let style = "flex: 0 1 25px; min-width: 20px; max-width: 10px";
        assert_eq!(width("flex-wrap: wrap", &items(3, style), 0), 20.0);
        assert_eq!(width("flex-wrap: wrap", &items(3, style), 3000), 60.0);
    }

    #[test]
    fn a_multi_line_row_is_at_least_its_min_content_size() {
        // A `max-content` grid track takes the max-content size as it is (a
        // float would not go below the min-content size anyway).
        let in_track = |container_style: &str, items: &str| {
            let html = format!(
                "<style>.a {{ width: 50px; height: 10px }}</style>\
                 <div style='display: grid; grid-template-columns: max-content; width: 3000px'>\
                 <div id=f style='display: flex; {container_style}'>{items}</div></div>"
            );
            let l = crate::test_support::layout_html(&crate::test_support::body(&html));
            l.rect("f").width
        };
        // The limited maxima (3 x 10 px, gaps 2 x 5 px) are below the
        // largest unlimited item (50 px).
        let narrow = items(3, "flex: 0 1 10px; overflow: hidden");
        assert_eq!(in_track("flex-wrap: wrap; column-gap: 5px", &narrow), 50.0);
        assert_eq!(in_track("column-gap: 5px", &narrow), 40.0);
    }

    #[test]
    fn a_table_item_is_not_narrower_than_its_min_content_width() {
        let table = |style: &str| {
            format!("<table style='border-spacing: 0; {style}'><td style='padding: 0'>aaaaaaaa</td></table>")
                .repeat(2)
        };
        let plain = width("", &table(""), 0);
        assert!(plain > 100.0, "{plain}");
        for style in [
            "flex: 0 1 10px; max-width: 20px",
            "flex: 0 0 40px; max-width: 20px",
            "flex: 0 1 10px; min-width: 0",
            "flex: 0 1 10px; width: 30px",
        ] {
            assert_eq!(width("", &table(style), 0), plain, "{style}");
            assert_eq!(width("", &table(style), 3000), plain, "{style}");
        }
        assert_eq!(width("", &table("flex: 0 0 200px"), 0), 400.0);
    }

    #[test]
    fn the_minimum_width_undoes_a_reduction() {
        assert_eq!(
            width("", &items(3, "flex: 0 1 20px; min-width: 30px"), 0),
            90.0
        );
        let wide = "<div style='flex: 0 1 20px'>aaaaaaaaaaaa</div>".repeat(2);
        let clamped = "<div style='flex: 0 1 20px; overflow: hidden'>aaaaaaaaaaaa</div>".repeat(2);
        assert!(width("", &wide, 0) > 40.0);
        assert_eq!(width("", &clamped, 0), 40.0);
    }

    /// The width of the flex item `#t` (`flex: 0 0 auto`) whose block has
    /// `padding-left: 24px`, a 100 px inline-block `#l` and `floats`.
    fn item_width(floats_before: &str, floats_after: &str) -> f32 {
        let html = format!(
            "<style>.f {{ float: left; margin-left: -24px; width: 16px; height: 16px }}</style>\
             <div style='display: flex; width: 400px'><div id=t style='flex: 0 0 auto'>\
             <div style='padding-left: 24px'>{floats_before}\
             <span id=l style='display: inline-block; width: 100px; height: 10px'></span>\
             {floats_after}</div></div></div>"
        );
        let l = crate::test_support::layout_html(&crate::test_support::body(&html));
        l.rect("t").width
    }

    #[test]
    fn a_float_with_a_negative_margin_box_adds_nothing_to_the_line() {
        // Chromium 148 (`tools/probes/float-negative-margin.json`, the
        // `box-*` cases): each float adds its margin box, at least 0.
        let neg = "<div class=f></div>";
        let pos = "<div class=f style='margin-left: 0; width: 20px'></div>";
        let right = "<div class=f style='float: right; margin-left: 0; width: 10px'></div>";
        assert_eq!(item_width(neg, ""), 124.0);
        assert_eq!(item_width("", neg), 124.0);
        assert_eq!(item_width(&format!("{pos}{neg}"), ""), 144.0);
        assert_eq!(item_width(&format!("{neg}{pos}"), ""), 144.0);
        assert_eq!(item_width(&format!("{neg}{right}"), ""), 134.0);
        // A margin box above 0 adds as it is.
        let wide = "<div class=f style='width: 30px'></div>";
        assert_eq!(item_width(wide, ""), 130.0);
    }

    #[test]
    fn a_negative_float_margin_does_not_change_the_min_content_width() {
        let html = "<style>.f { float: left; margin-left: -24px; width: 150px; height: 16px }</style>\
             <div style='width: 0'><div id=t style='float: left'>\
             <div style='padding-left: 24px'><div class=f></div>\
             <span style='display: inline-block; width: 100px; height: 10px'></span>\
             </div></div></div>";
        let l = crate::test_support::layout_html(&crate::test_support::body(html));
        // The margin box (126 px) is wider than the inline-block (100 px).
        assert_eq!(l.rect("t").width, 150.0);
    }
}
