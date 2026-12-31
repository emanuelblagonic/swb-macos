//! Flex layout (CSS Flexible Box Layout Level 1, §9):
//! <https://www.w3.org/TR/css-flexbox-1/#layout-algorithm>.
//!
//! Supported: row and column directions (and reverse), wrapping, `order`,
//! flex-grow/shrink/basis, automatic minimum sizes, the container's own
//! min-height and max-height, `justify-content`, `align-items`/`align-self`
//! with first and last baselines, `align-content`, `safe` alignment, `gap`,
//! auto margins on both axes, and the container's baselines (§8.5).
//!
//! Lines and items are placed from the cross start. With `wrap-reverse`,
//! where the cross start is the bottom (or the right edge), the positions
//! are mirrored at the end.
//!
//! Absolutely positioned children get a placeholder (see
//! `positioned.rs`).

use swb_style::{
    Alignment, ComputedStyle, FlexBasis, FlexWrap, Gap, LengthPercentageOrAuto, SizeKeyword,
};

use crate::LayoutContext;
use crate::align::{alignment_baseline, resolve_self_alignment};
use crate::block::{
    Baselines, BoxEdges, ContainingBlock, SizeLimits, apply_relative_position, clamp_height,
    clamp_width, layout_flex_item, layout_item_of_height, natural_height,
};
use crate::box_tree::{IndependentBox, IndependentContents};
use crate::definite::depends_on_definite_height;
use crate::fragment::{BoxFragment, Fragment};
use crate::intrinsic::{self, ContentSizes};
use crate::keywords::{Keywords, definite_height, limits_to_content, width_is_definite};
use crate::positioned::{StaticParent, add_placeholders};

/// The result of laying out a flex container's contents.
pub(crate) struct FlexLayout {
    /// Item fragments relative to the container's content box.
    pub(crate) fragments: Vec<Fragment>,
    /// The container's content height, with its min-height and max-height
    /// applied.
    pub(crate) content_height: f32,
    /// The baselines, from the top of the content box (§8.5).
    pub(crate) baselines: Baselines,
}

/// The main and cross axes of a flex container, and the space in them.
struct Axes {
    row: bool,
    reverse: bool,
    /// `flex-wrap: wrap-reverse`: the cross start is the bottom of a row
    /// container and the right edge of a column container.
    wrap_reverse: bool,
    /// The container's inner main size, if definite.
    main_available: Option<f32>,
    /// The container's inner cross size, if definite.
    cross_available: Option<f32>,
    main_gap: f32,
    cross_gap: f32,
}

impl Axes {
    fn new(container: &ComputedStyle, cb: ContainingBlock) -> Self {
        let row = container.flex_direction.is_row();
        let main_available = if row { Some(cb.width) } else { cb.height };
        let cross_available = if row { cb.height } else { Some(cb.width) };
        let (main_gap, cross_gap) = if row {
            (&container.column_gap, &container.row_gap)
        } else {
            (&container.row_gap, &container.column_gap)
        };
        Axes {
            row,
            reverse: container.flex_direction.is_reverse(),
            wrap_reverse: container.flex_wrap == FlexWrap::WrapReverse,
            main_available,
            cross_available,
            main_gap: gap(main_gap, main_available.unwrap_or(0.0)),
            cross_gap: gap(cross_gap, cross_available.unwrap_or(0.0)),
        }
    }
}

/// The used size of a gap; percentages resolve against `basis`.
pub(crate) fn gap(g: &Gap, basis: f32) -> f32 {
    match g {
        Gap::Normal => 0.0,
        Gap::LengthPercentage(lp) => lp.resolve(basis),
    }
}

struct Item<'a> {
    box_: &'a IndependentBox,
    style: &'a ComputedStyle,
    /// Main-axis padding + border.
    main_edges: f32,
    cross_edges: f32,
    margin_main_start: Option<f32>,
    margin_main_end: Option<f32>,
    margin_cross_start: Option<f32>,
    margin_cross_end: Option<f32>,
    base_size: f32,
    min_main: f32,
    max_main: f32,
    hypothetical: f32,
    target: f32,
    frozen: bool,
    cross_size: f32,
    /// The size in the main axis is definite (§9.8): that of the container is, or the
    /// flex basis.
    main_is_definite: bool,
    /// For an item of a column: the content width and height of a layout that takes
    /// its height from the content.
    natural: Option<(f32, f32)>,
    fragment: Option<BoxFragment>,
}

impl Item<'_> {
    fn main_margins(&self) -> f32 {
        self.margin_main_start.unwrap_or(0.0) + self.margin_main_end.unwrap_or(0.0)
    }

    fn cross_margins(&self) -> f32 {
        self.margin_cross_start.unwrap_or(0.0) + self.margin_cross_end.unwrap_or(0.0)
    }

    fn outer_hypothetical(&self) -> f32 {
        self.hypothetical + self.main_edges + self.main_margins()
    }

    fn outer_target(&self) -> f32 {
        self.target + self.main_edges + self.main_margins()
    }

    fn outer_cross(&self) -> f32 {
        self.cross_size + self.cross_edges + self.cross_margins()
    }

    /// The outer cross size that counts when a row container grows to its content: an item
    /// that stretches counts with its minimum height only.
    fn outer_cross_for_growth(&self, container: &ComputedStyle) -> f32 {
        if !self.stretches(container, true) {
            return self.outer_cross();
        }
        let cb = ContainingBlock {
            width: 0.0,
            height: None,
        };
        let minimum = self.cross_limits(cb).clamp(0.0);
        minimum.min(self.cross_size) + self.cross_edges + self.cross_margins()
    }

    /// The height limits of an item of a row that was laid out at its main size.
    fn cross_limits(&self, cb: ContainingBlock) -> SizeLimits {
        // If a limit is the height of the content, the height that was measured is within
        // the limits: `max-height: min-content` makes it that of the content, and with
        // `min-height: min-content` it is at least that.
        SizeLimits::of_content_height(self.style, cb, self.cross_edges, self.cross_size)
    }

    fn align_self(&self, container: &ComputedStyle) -> Alignment {
        resolve_self_alignment(self.style.align_self, container.align_items)
    }

    /// The baseline that the item shares with others of its line. Items with
    /// an `auto` cross margin do not take part (§8.3).
    fn shared_baseline(&self, container: &ComputedStyle) -> Option<Shared> {
        if self.margin_cross_start.is_none() || self.margin_cross_end.is_none() {
            return None;
        }
        match self.align_self(container) {
            Alignment::Baseline => Some(Shared::First),
            Alignment::LastBaseline => Some(Shared::Last),
            _ => None,
        }
    }

    /// The outer cross size of the laid-out item before and after its
    /// baseline, from the cross start. In a column the baseline is the left
    /// edge of the border box (measured in Chrome 159).
    fn around_baseline(&self, shared: Shared, axes: &Axes) -> Around {
        let baseline = match &self.fragment {
            Some(f) if axes.row => alignment_baseline(f, shared == Shared::Last),
            _ => 0.0,
        };
        let above = self.margin_cross_start.unwrap_or(0.0) + baseline;
        let below = self.outer_cross() - above;
        let (before, after) = if axes.wrap_reverse {
            (below, above)
        } else {
            (above, below)
        };
        Around { before, after }
    }

    /// True if the item is stretched in the cross axis: `align-self:
    /// stretch`, an `auto` cross size and no `auto` cross margin (§9.4
    /// step 11).
    fn stretches(&self, container: &ComputedStyle, row: bool) -> bool {
        let cross_size = if row {
            &self.style.height
        } else {
            &self.style.width
        };
        matches!(
            self.align_self(container),
            Alignment::Stretch | Alignment::Normal
        ) && cross_size.is_auto()
            && self.margin_cross_start.is_some()
            && self.margin_cross_end.is_some()
    }
}

/// Which baselines the items of a line align by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shared {
    /// `align-self: baseline`: the first baselines, at the cross start of
    /// the line.
    First,
    /// `align-self: last baseline`: the last baselines, at its cross end.
    Last,
}

/// The space before and after a baseline in the cross axis.
#[derive(Clone, Copy, Debug)]
struct Around {
    before: f32,
    after: f32,
}

impl Around {
    /// The largest space of the items of a line that share the baseline
    /// `shared`; `None` if there are none.
    fn of_line(
        items: &[Item<'_>],
        shared: Shared,
        container: &ComputedStyle,
        axes: &Axes,
    ) -> Option<Around> {
        items
            .iter()
            .filter(|i| i.shared_baseline(container) == Some(shared))
            .map(|i| i.around_baseline(shared, axes))
            .reduce(|a, b| Around {
                before: a.before.max(b.before),
                after: a.after.max(b.after),
            })
    }

    fn size(self) -> f32 {
        self.before + self.after
    }
}

/// Lays out flex items inside a container whose content box is `cb`.
/// `cb.height` is the container's definite height, if any, already clamped
/// by its min-height and max-height (`limits`). Tables inside do not use
/// column percentages for their intrinsic widths (see
/// [`crate::table::TableCache::percent_free`]).
pub(crate) fn layout_flex(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    children: &[IndependentBox],
    cb: ContainingBlock,
    limits: SizeLimits,
) -> FlexLayout {
    crate::table::TableCache::percent_free(ctx, |ctx| {
        layout_flex_items(ctx, container, children, cb, limits)
    })
}

/// [`layout_flex`] without the table setting.
fn layout_flex_items(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    children: &[IndependentBox],
    cb: ContainingBlock,
    limits: SizeLimits,
) -> FlexLayout {
    let axes = Axes::new(container, cb);
    let mut items = collect_items(ctx, container, children, &axes, cb);
    // §9.3 step 5: a column container with an indefinite height breaks
    // lines at its max-height (at least its min-height).
    let line_limit = axes.main_available.unwrap_or(limits.max());
    let lines = collect_lines(container, &items, &axes, line_limit, ctx.scale);

    // §9.7: resolve flexible lengths, per line.
    let content_main = || {
        lines
            .iter()
            .map(|l| line_main_size(&items[l.clone()], axes.main_gap, Item::outer_hypothetical))
            .fold(0.0, f32::max)
    };
    let container_main = match axes.main_available {
        Some(available) if axes.row => available,
        Some(available) => limits.grow(available, content_main()),
        // §9.2 step 4, indefinite main size (a column container without a
        // height): the largest sum of the hypothetical sizes of a line,
        // clamped by the container's min-height and max-height.
        None => limits.clamp(content_main()),
    };
    for line in &lines {
        resolve_flexible_lengths(&mut items[line.clone()], container_main, axes.main_gap);
    }

    let cross = determine_cross_sizes(ctx, container, &mut items, &lines, &axes, cb, limits);
    let mut layout = place_items(
        container,
        &mut items,
        &lines,
        &cross,
        container_main,
        &axes,
        cb,
    );
    add_placeholders(children, &mut layout.fragments, StaticParent::Flex);
    layout
}

/// §9.2: the flex base size and hypothetical main size of every in-flow
/// child, in `order`.
fn collect_items<'a>(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    children: &'a [IndependentBox],
    axes: &Axes,
    cb: ContainingBlock,
) -> Vec<Item<'a>> {
    let mut ordered: Vec<&IndependentBox> = children
        .iter()
        .filter(|c| !c.base.style.is_absolutely_positioned())
        .collect();
    ordered.sort_by_key(|c| c.base.style.order);
    // The container's definite height is the base of the percentage heights
    // in the items' content sizes (see `intrinsic::enter_container`).
    let saved = std::mem::replace(&mut ctx.intrinsic_height_base, cb.height);
    let items = ordered
        .into_iter()
        .map(|b| new_item(ctx, container, b, axes, cb))
        .collect();
    ctx.intrinsic_height_base = saved;
    items
}

fn new_item<'a>(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    b: &'a IndependentBox,
    axes: &Axes,
    cb: ContainingBlock,
) -> Item<'a> {
    let style = b.base.style.as_ref();
    let edges = BoxEdges::resolve(style, cb.width);
    let (main_edges, cross_edges) = if axes.row {
        (edges.sum().horizontal(), edges.sum().vertical())
    } else {
        (edges.sum().vertical(), edges.sum().horizontal())
    };
    let margin = |m: &LengthPercentageOrAuto| m.resolve(cb.width);
    let (main_start, main_end, cross_start, cross_end) = if axes.row {
        (
            &style.margin_left,
            &style.margin_right,
            &style.margin_top,
            &style.margin_bottom,
        )
    } else {
        (
            &style.margin_top,
            &style.margin_bottom,
            &style.margin_left,
            &style.margin_right,
        )
    };
    let mut item = Item {
        box_: b,
        style,
        main_edges,
        cross_edges,
        margin_main_start: margin(main_start),
        margin_main_end: margin(main_end),
        margin_cross_start: margin(cross_start),
        margin_cross_end: margin(cross_end),
        base_size: 0.0,
        min_main: 0.0,
        max_main: f32::INFINITY,
        hypothetical: 0.0,
        target: 0.0,
        frozen: false,
        cross_size: 0.0,
        main_is_definite: true,
        natural: None,
        fragment: None,
    };

    let (main_size, min_prop, max_prop) = if axes.row {
        (&style.width, &style.min_width, &style.max_width)
    } else {
        (&style.height, &style.min_height, &style.max_height)
    };
    let keywords = main_keywords(ctx, &mut item, container, axes, cb);
    // In a column, the content gives a height that is not definite, as `auto` does: it is
    // the base size below.
    let of_content = |size: &swb_style::Size| {
        !axes.row && size.keyword().is_some_and(|k| k != SizeKeyword::Stretch)
    };
    let size_of = |size: &swb_style::Size| {
        keywords
            .size(size, axes.main_available, style.box_sizing, main_edges)
            .filter(|_| !of_content(size))
    };
    let definite_main = size_of(main_size);
    let basis = match &style.flex_basis {
        FlexBasis::Size(swb_style::Size::Auto) => definite_main,
        FlexBasis::Size(s) => size_of(s),
        FlexBasis::Content => None,
    };
    item.max_main = keywords
        .max_size(max_prop, axes.main_available, style.box_sizing, main_edges)
        .unwrap_or(f32::INFINITY);
    let automatic_min = min_prop.is_auto() && !no_automatic_min(style, axes.row);
    // A table is never narrower or lower than its content needs.
    let is_table = matches!(b.contents, IndependentContents::Table(_));
    let automatic_min = automatic_min || is_table;
    let (min_content, max_content) = if basis.is_some() && !automatic_min {
        (0.0, 0.0)
    } else if axes.row {
        row_automatic_sizes(ctx, &item, container, axes, cb)
    } else {
        let height = column_content_height(ctx, &mut item, container, axes, cb);
        (height, height)
    };
    item.main_is_definite = axes.main_available.is_some() || basis.is_some();
    item.base_size = basis.unwrap_or(max_content);
    item.min_main = match min_prop {
        swb_style::Size::Auto => automatic_min_main(
            style,
            axes.row,
            || min_content,
            item.max_main,
            definite_main,
        ),
        other => keywords
            .size(other, axes.main_available, style.box_sizing, main_edges)
            .unwrap_or(0.0),
    };
    if is_table {
        item.min_main = item.min_main.max(min_content);
    }
    item.hypothetical = item.base_size.min(item.max_main).max(item.min_main);
    item.target = item.hypothetical;
    item
}

/// What the size keywords stand for in the main axis of an item. In a column, the content
/// height is known only if `min-height` or `max-height` needs it.
fn main_keywords(
    ctx: &mut LayoutContext<'_>,
    item: &mut Item<'_>,
    container: &ComputedStyle,
    axes: &Axes,
    cb: ContainingBlock,
) -> Keywords {
    let fill = axes
        .main_available
        .map(|main| (main - item.main_edges - item.main_margins()).max(0.0));
    if axes.row {
        Keywords::of_width(item.style, fill, || {
            let (min, max) = row_content_sizes(ctx, item, container, axes, cb);
            ContentSizes { min, max }
        })
    } else if limits_to_content(item.style) {
        let height = column_content_height(ctx, item, container, axes, cb);
        Keywords::new(ContentSizes::both(height), fill)
    } else {
        Keywords::fill_only(fill)
    }
}

/// The content sizes of an item of a row: the smallest width and the flex base size
/// that it takes from its content.
fn row_content_sizes(
    ctx: &mut LayoutContext<'_>,
    item: &Item<'_>,
    container: &ComputedStyle,
    axes: &Axes,
    cb: ContainingBlock,
) -> (f32, f32) {
    let stretched = stretched_height(item, container, axes);
    let sizes = intrinsic::with_stretch(ctx, stretched, |ctx| {
        intrinsic::independent_content_sizes(ctx, item.box_)
    });
    let edges = BoxEdges::resolve(item.style, cb.width);
    let ratio = ratio_width(item, container, axes, cb).or_else(|| {
        // Without a definite height, the limits of the height count.
        let has_ratio = crate::aspect::has_ratio(item.box_);
        let limited = has_ratio.then(|| {
            let cb = (Some(cb.width), cb.height);
            crate::aspect::limited_width(item.style, &edges, cb, sizes.max)
        });
        limited.flatten().filter(|&width| width != sizes.max)
    });
    // The flex base size of an item with a ratio and a stretched height is from the ratio
    // (§9.2 step 3 B; Chromium 148, `stretch-row-*`).
    let image = crate::replaced::row_flex_width(item.box_, stretched, cb, &edges);
    let ratio = ratio.or(image);
    let max = ratio.unwrap_or(sizes.max);
    let min = match crate::table::least_width(ctx, item.box_) {
        Some(width) => (width - item.main_edges).max(0.0),
        None => intrinsic::compressed_width(item.box_).unwrap_or(sizes.min),
    };
    (image.unwrap_or_else(|| min.max(ratio.unwrap_or(0.0))), max)
}

/// [`row_content_sizes`] for the automatic minimum width and the flex base size: if the
/// content of an item with a ratio needs more than the ratio gives, that is the minimum.
fn row_automatic_sizes(
    ctx: &mut LayoutContext<'_>,
    item: &Item<'_>,
    container: &ComputedStyle,
    axes: &Axes,
    cb: ContainingBlock,
) -> (f32, f32) {
    let (min, max) = row_content_sizes(ctx, item, container, axes, cb);
    let stretched = stretched_height(item, container, axes);
    let least = intrinsic::with_stretch(ctx, stretched, |ctx| {
        intrinsic::least_ratio_width(ctx, item.box_)
    });
    (min.max(least.unwrap_or(0.0)), max)
}

/// The content height that an item of a row stretches to if the container has a definite
/// height and one line.
fn stretched_height(item: &Item<'_>, container: &ComputedStyle, axes: &Axes) -> Option<f32> {
    let cross = axes
        .cross_available
        .filter(|_| is_single_line(container) && item.stretches(container, true))?;
    Some((cross - item.cross_edges - item.cross_margins()).max(0.0))
}

/// The content height of an item of a column at its cross size.
fn column_content_height(
    ctx: &mut LayoutContext<'_>,
    item: &mut Item<'_>,
    container: &ComputedStyle,
    axes: &Axes,
    cb: ContainingBlock,
) -> f32 {
    let width = column_cross_size(ctx, item, container, axes, cb);
    let cross = column_cross_is_definite(item, container, axes).then_some(width);
    let edges = BoxEdges::resolve(item.style, cb.width);
    if let Some(height) = crate::replaced::column_flex_height(item.box_, cross, cb, &edges) {
        return height;
    }
    let height = natural_height(ctx, item.box_, width, cb);
    if takes_natural_height(item.box_, cb) {
        item.natural = Some((width, height));
    }
    height
}

/// The automatic minimum size of a flex item in the main axis (`row` for a
/// row container), content box (CSS Flexbox 1 §4.5,
/// <https://drafts.csswg.org/css-flexbox-1/#min-size-auto>): the content
/// size suggestion `min_content`, capped by `max_main` and by the
/// specified size suggestion `definite_main`. Scroll containers (but not
/// `overflow: clip` boxes) have no automatic minimum; neither have items
/// with size containment in the main axis (measured in Chromium 148, also
/// for `contain-intrinsic-size`; inline-size containment for a row, ADR
/// 0038). `min_content` runs only if needed.
pub(crate) fn automatic_min_main(
    style: &ComputedStyle,
    row: bool,
    min_content: impl FnOnce() -> f32,
    max_main: f32,
    definite_main: Option<f32>,
) -> f32 {
    if no_automatic_min(style, row) {
        return 0.0;
    }
    let content = min_content().min(max_main);
    definite_main.map_or(content, |d| content.min(d))
}

/// True if the automatic minimum size of a flex item is 0 in the main axis
/// of a row or a column container (see [`automatic_min_main`]).
fn no_automatic_min(style: &ComputedStyle, row: bool) -> bool {
    let overflow = if row {
        style.overflow_x
    } else {
        style.overflow_y
    };
    let contained = if row {
        style.has_inline_size_containment()
    } else {
        style.has_size_containment()
    };
    overflow.is_scroll_container() || contained
}

/// [`stretched_height`] for the content sizes of a container with one line and the content
/// height `height`: percentages in margins and padding count as 0.
pub(crate) fn intrinsic_stretch(
    item: &IndependentBox,
    container: &ComputedStyle,
    height: f32,
) -> Option<f32> {
    let style = &item.base.style;
    let align = resolve_self_alignment(style.align_self, container.align_items);
    let margin = |m: &LengthPercentageOrAuto| m.non_auto().map(|m| m.resolve(0.0));
    let margins = margin(&style.margin_top)? + margin(&style.margin_bottom)?;
    let stretches = matches!(align, Alignment::Stretch | Alignment::Normal);
    let edges = BoxEdges::resolve(style, 0.0).sum().vertical();
    (stretches && style.height.is_auto()).then(|| (height - margins - edges).max(0.0))
}

/// The transferred size suggestion of a row item with an `aspect-ratio` and a definite
/// height, or one that stretches in a container with a definite height (§4.5): that
/// height through the ratio. It is the item's automatic minimum width, as in Chromium,
/// even if the content is narrower. `None` for other items.
fn ratio_width(
    item: &Item<'_>,
    container: &ComputedStyle,
    axes: &Axes,
    cb: ContainingBlock,
) -> Option<f32> {
    if !crate::aspect::applies_to(item.box_) {
        return None;
    }
    let height = definite_height(item.style, cb, item.cross_edges)
        .or_else(|| stretched_height(item, container, axes))?;
    let height = clamp_height(item.style, height, cb, item.cross_edges);
    let edges = BoxEdges::resolve(item.style, cb.width);
    crate::aspect::transferred_width(item.style, height, Some(cb.width), &edges)
}

/// True if an item of a column container takes the width of the container
/// before the lines are known: it stretches, and the container has a definite
/// width and one line (§9.8). In a multi-line container it stretches to its
/// line later.
fn fills_column(item: &Item<'_>, container: &ComputedStyle) -> bool {
    is_single_line(container) && item.stretches(container, false)
}

/// The content-box width of an item of a column container: its `width` if
/// definite, the available width if it fills it, else fit-content; then
/// clamped by `min-width` and `max-width`.
fn column_cross_size(
    ctx: &mut LayoutContext<'_>,
    item: &Item<'_>,
    container: &ComputedStyle,
    axes: &Axes,
    cb: ContainingBlock,
) -> f32 {
    let style = item.style;
    let available = axes
        .cross_available
        .map(|c| (c - item.cross_edges - item.cross_margins()).max(0.0));
    let automatic_min = intrinsic::automatic_min_width(ctx, item.box_, cb.height, None);
    let keywords = Keywords::of_width(style, available, || {
        intrinsic::independent_content_sizes(ctx, item.box_)
    });
    let keywords = keywords.with_automatic_min(automatic_min);
    let width = keywords
        .size(
            &style.width,
            Some(cb.width),
            style.box_sizing,
            item.cross_edges,
        )
        .unwrap_or_else(|| match available {
            Some(available) if fills_column(item, container) => available,
            available => {
                let sizes = intrinsic::independent_content_sizes(ctx, item.box_);
                available.map_or(sizes.max, |a| sizes.max.min(a.max(sizes.min)))
            }
        });
    clamp_width(style, width, cb.width, item.cross_edges, keywords)
}

/// True if the width of an item of a column container is definite or
/// stretched, not fit-content.
fn column_cross_is_definite(item: &Item<'_>, container: &ComputedStyle, axes: &Axes) -> bool {
    let style = item.style;
    let available = axes.cross_available.is_some();
    width_is_definite(style, available) || (available && fills_column(item, container))
}

/// The tolerance of the line-fit test for `f32` rounding noise in the line
/// limit (the sizes it adds are multiples of 1/64 px, see [`layout_units`]).
const LINE_FIT_EPSILON: f32 = 0.001;

/// `size` truncated to 1/64 device px at the page scale `scale`. Chromium
/// measures the sizes that it adds up for a line break in units of 1/64
/// device px and truncates each one (measured: four items of `25.001%` of
/// 1000 px fit one line, four of `25.003%` do not; `20% + 60% + 20%` of 976
/// px fits one line, while the `f32` sum is a little more than 976: BBC's
/// cookie banner; at scale 2 four items of `25.001%` do not fit, `z4-flex-*`
/// of `tools/probes/zoom-scale.json`). The small addition keeps a size that
/// is a multiple of 1/64 device px in `f32` noise (for example 249.99998
/// for 250) from losing one unit.
fn layout_units(size: f32, scale: f32) -> f32 {
    (size * scale * 64.0 + 0.01).floor() / (64.0 * scale)
}

/// §9.3: collects the items into flex lines of at most `line_limit` (the
/// outer hypothetical main sizes and the gaps, each truncated to 1/64 px as
/// Chromium does; a line has at least one item).
fn collect_lines(
    container: &ComputedStyle,
    items: &[Item<'_>],
    axes: &Axes,
    line_limit: f32,
    scale: f32,
) -> Vec<std::ops::Range<usize>> {
    if is_single_line(container) {
        return std::iter::once(0..items.len()).collect();
    }
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0.0;
    let gap = layout_units(axes.main_gap, scale);
    for (i, item) in items.iter().enumerate() {
        let size = layout_units(item.outer_hypothetical(), scale);
        let with_gap = if i > start { used + gap + size } else { size };
        if i > start && with_gap > line_limit + LINE_FIT_EPSILON {
            lines.push(start..i);
            start = i;
            used = size;
        } else {
            used = with_gap;
        }
    }
    lines.push(start..items.len());
    lines
}

/// The outer main size of a line: `size` of each item plus the gaps.
fn line_main_size<'a>(items: &[Item<'a>], gap: f32, size: impl Fn(&Item<'a>) -> f32) -> f32 {
    items.iter().map(size).sum::<f32>() + gap * gap_count(items.len())
}

/// True if the container is single-line (`flex-wrap: nowrap`). A
/// multi-line container that has only one line is not single-line.
fn is_single_line(container: &ComputedStyle) -> bool {
    container.flex_wrap == FlexWrap::Nowrap
}

/// The cross sizes of a container's lines and of the container.
struct CrossSizes {
    lines: Vec<f32>,
    /// The container's inner cross size.
    container: f32,
    /// The container's cross size minus the lines and the gaps between
    /// them (negative if they overflow).
    free: f32,
}

/// §9.4: lays out every item at its main size, determines the cross size
/// of every line and of the container, grows the lines for
/// `align-content: stretch`, and stretches items.
fn determine_cross_sizes(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    items: &mut [Item<'_>],
    lines: &[std::ops::Range<usize>],
    axes: &Axes,
    cb: ContainingBlock,
    limits: SizeLimits,
) -> CrossSizes {
    measure_cross_sizes(ctx, container, items, axes, cb);
    let cross = line_cross_sizes(container, items, lines, axes, limits);
    stretch_items(ctx, container, items, lines, &cross.lines, axes, cb);
    cross
}

/// §9.4 step 7: the hypothetical cross size of every item, from a layout at
/// its main size.
fn measure_cross_sizes(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    items: &mut [Item<'_>],
    axes: &Axes,
    cb: ContainingBlock,
) {
    for item in items.iter_mut() {
        let (w, h) = if axes.row {
            (item.target, None)
        } else {
            // An image with a fit-content width takes its width from its
            // flexed height.
            let edges = BoxEdges::resolve(item.style, cb.width);
            let ratio_width = (!column_cross_is_definite(item, container, axes))
                .then(|| crate::replaced::column_flex_width(item.box_, item.target, cb, &edges))
                .flatten()
                .map(|width| {
                    let height = Some(item.target);
                    let least = intrinsic::automatic_min_width(ctx, item.box_, cb.height, height);
                    let keywords = Keywords::fill_only(None).with_automatic_min(least);
                    clamp_width(item.style, width, cb.width, item.cross_edges, keywords)
                });
            let cross =
                ratio_width.unwrap_or_else(|| column_cross_size(ctx, item, container, axes, cb));
            (cross, Some(item.target))
        };
        let fragment = match h {
            Some(h) => layout_column_item(ctx, item, w, h, cb),
            None => layout_flex_item(ctx, item.box_, w, None, cb),
        };
        item.cross_size = if axes.row {
            fragment.border_rect.height - item.cross_edges
        } else {
            fragment.border_rect.width - item.cross_edges
        };
        item.fragment = Some(fragment);
    }
}

/// The cross size of the content of a line (§9.4 step 8): the largest `size`
/// of an item, or the space of the items that share a baseline.
fn content_cross_size<'a>(
    items: &[Item<'a>],
    container: &ComputedStyle,
    axes: &Axes,
    size: impl Fn(&Item<'a>) -> f32,
) -> f32 {
    let largest = items.iter().map(size).fold(0.0, f32::max);
    [Shared::First, Shared::Last]
        .into_iter()
        .filter_map(|shared| Around::of_line(items, shared, container, axes))
        .map(Around::size)
        .fold(largest, f32::max)
}

/// §9.4 steps 8, 15 and 9: the cross size of every line and of the
/// container, then `align-content: stretch`.
fn line_cross_sizes(
    container: &ComputedStyle,
    items: &[Item<'_>],
    lines: &[std::ops::Range<usize>],
    axes: &Axes,
    limits: SizeLimits,
) -> CrossSizes {
    // Step 8: the largest outer cross size of the line's items, and of the
    // items that share a baseline together. A single-line container uses its definite cross size, or else clamps
    // the line by its min and max cross size. (Only a row container's cross
    // size, its height, can be indefinite.)
    let mut line_cross: Vec<f32> = lines
        .iter()
        .map(|l| content_cross_size(&items[l.clone()], container, axes, Item::outer_cross))
        .collect();
    let single_line = is_single_line(container);
    let container_size = |content: f32| match axes.cross_available {
        Some(available) if axes.row => limits.grow(available, content),
        Some(available) => available,
        None => limits.clamp(content),
    };
    if single_line && let Some(first) = line_cross.first_mut() {
        // A row container that grows from its `aspect-ratio` does not grow to the content of
        // items that stretch: they take the height that the ratio gives (Chromium 148,
        // `grow-row-*` of `aspect-ratio-controls.json`). Their contribution is their minimum.
        let content = match lines.first() {
            Some(line) if axes.row && axes.cross_available.is_some() => {
                content_cross_size(&items[line.clone()], container, axes, |i| {
                    i.outer_cross_for_growth(container)
                })
            }
            _ => *first,
        };
        *first = container_size(content);
    }

    // Step 15, needed by step 9: the container's inner cross size.
    let gaps = axes.cross_gap * gap_count(lines.len());
    let total = line_cross.iter().sum::<f32>() + gaps;
    let container_cross = container_size(total);

    // Step 9: `align-content: stretch` (and `normal`, and in Chrome 159 also
    // `last baseline`) grows the lines of a
    // multi-line container equally to fill the container, before the items
    // stretch. The specification says this only for a definite cross size;
    // Chromium also does it for an indefinite one that min-height makes
    // larger than the lines.
    if !single_line
        && matches!(
            container.align_content,
            Alignment::Stretch | Alignment::Normal | Alignment::LastBaseline
        )
        && container_cross > total
    {
        let extra = (container_cross - total) / line_cross.len().max(1) as f32;
        for c in &mut line_cross {
            *c += extra;
        }
    }
    let free = container_cross - (line_cross.iter().sum::<f32>() + gaps);
    CrossSizes {
        lines: line_cross,
        container: container_cross,
        free,
    }
}

/// §9.4 step 11: items with an auto cross size and `align-self: stretch`
/// take the cross size of their line (`line_cross`).
fn stretch_items(
    ctx: &mut LayoutContext<'_>,
    container: &ComputedStyle,
    items: &mut [Item<'_>],
    lines: &[std::ops::Range<usize>],
    line_cross: &[f32],
    axes: &Axes,
    cb: ContainingBlock,
) {
    for (li, line) in lines.iter().enumerate() {
        for item in &mut items[line.clone()] {
            if !item.stretches(container, axes.row) {
                continue;
            }
            let target_cross = (line_cross[li] - item.cross_edges - item.cross_margins()).max(0.0);
            let target_cross = if axes.row {
                item.cross_limits(cb).clamp(target_cross)
            } else {
                let keywords = Keywords::of_width(item.style, Some(target_cross), || {
                    intrinsic::independent_content_sizes(ctx, item.box_)
                });
                clamp_width(
                    item.style,
                    target_cross,
                    cb.width,
                    item.cross_edges,
                    keywords,
                )
            };
            // The height of a stretched item is definite, also if it does not change.
            let changes = (target_cross - item.cross_size).abs() > 0.01;
            if changes || (axes.row && depends_on_definite_height(item.box_)) {
                item.fragment = Some(if axes.row {
                    layout_flex_item(ctx, item.box_, item.target, Some(target_cross), cb)
                } else {
                    layout_column_item(ctx, item, target_cross, item.target, cb)
                });
                item.cross_size = target_cross;
            }
        }
    }
}

/// Lays out an item of a column with the content-box `width` and `height`.
fn layout_column_item(
    ctx: &mut LayoutContext<'_>,
    item: &Item<'_>,
    width: f32,
    height: f32,
    cb: ContainingBlock,
) -> BoxFragment {
    // The layout that measured the item, if nothing changes.
    let measured = item
        .natural
        .is_some_and(|(w, h)| w == width && (h - height).abs() <= 0.01);
    if measured && !(item.main_is_definite && depends_on_definite_height(item.box_)) {
        return layout_flex_item(ctx, item.box_, width, None, cb);
    }
    if item.main_is_definite {
        layout_flex_item(ctx, item.box_, width, Some(height), cb)
    } else {
        layout_item_of_height(ctx, item.box_, width, height, cb)
    }
}

/// True if a layout of `item` without a given height has the height of its content:
/// neither its own `height` nor `min-height` and `max-height` count.
fn takes_natural_height(item: &IndependentBox, cb: ContainingBlock) -> bool {
    let style = item.base.style.as_ref();
    let is_container = matches!(
        item.contents,
        IndependentContents::Flow(_) | IndependentContents::Flex(_) | IndependentContents::Grid(_)
    );
    is_container
        && style.height.is_auto()
        && !limits_to_content(style)
        && SizeLimits::of_height(style, cb, 0.0).is_none()
}

/// The number of gaps between `count` items or lines.
fn gap_count(count: usize) -> f32 {
    count.saturating_sub(1) as f32
}

/// §9.5 and §9.6: `align-content`, then main-axis and cross-axis
/// alignment of the items in each line.
fn place_items(
    container: &ComputedStyle,
    items: &mut [Item<'_>],
    lines: &[std::ops::Range<usize>],
    cross: &CrossSizes,
    container_main: f32,
    axes: &Axes,
    cb: ContainingBlock,
) -> FlexLayout {
    let line_cross = &cross.lines;
    // `align-content` applies only to multi-line containers. Stretched lines
    // already fill the container (see `line_cross_sizes`).
    let (mut cross_pos, cross_between) = if is_single_line(container) {
        (0.0, 0.0)
    } else {
        distribute_cross(container.align_content, cross.free, lines.len(), axes)
    };

    // `left` and `right` are `start` in a column.
    let justify = match container.justify_content {
        Alignment::Right | Alignment::SafeRight if !axes.row => Alignment::Start,
        a => a,
    };

    let mut fragments = Vec::with_capacity(items.len());
    let mut baselines = BaselineChoice::default();
    for (li, line) in lines.iter().enumerate() {
        let line_items = &mut items[line.clone()];
        let mut free =
            container_main - line_main_size(line_items, axes.main_gap, Item::outer_target);
        let auto_margins = line_items
            .iter()
            .map(|i| {
                usize::from(i.margin_main_start.is_none())
                    + usize::from(i.margin_main_end.is_none())
            })
            .sum::<usize>();
        let auto_margin = if auto_margins > 0 && free > 0.0 {
            let m = free / auto_margins as f32;
            free = 0.0;
            m
        } else {
            0.0
        };
        let (mut main_pos, between) = distribute(justify, free, line_items.len(), axes.reverse);
        let first = Around::of_line(line_items, Shared::First, container, axes);
        let last = Around::of_line(line_items, Shared::Last, container, axes);
        let order: Vec<usize> = if axes.reverse {
            (0..line_items.len()).rev().collect()
        } else {
            (0..line_items.len()).collect()
        };
        for (n, &idx) in order.iter().enumerate() {
            let item = &mut line_items[idx];
            if n > 0 {
                main_pos += axes.main_gap + between;
            }
            main_pos += item.margin_main_start.unwrap_or(auto_margin);
            let (offset, outer, margin) =
                cross_place(item, container, line_cross[li], (first, last), axes);
            if let Some(mut fragment) = item.fragment.take() {
                let from_start = cross_pos + offset;
                let cross_position = margin
                    + if axes.wrap_reverse {
                        cross.container - from_start - outer
                    } else {
                        from_start
                    };
                let (x, y) = if axes.row {
                    (main_pos, cross_position)
                } else {
                    (cross_position, main_pos)
                };
                fragment.border_rect.x = x;
                fragment.border_rect.y = y;
                // The lines from the top or the left.
                let from_top = if axes.wrap_reverse {
                    lines.len() - 1 - li
                } else {
                    li
                };
                let shared = item.shared_baseline(container).filter(|_| axes.row);
                baselines.add(&fragment, shared, (from_top, lines.len()));
                apply_relative_position(&mut fragment, cb);
                fragments.push(Fragment::Box(fragment));
            }
            main_pos += item.target + item.main_edges + item.margin_main_end.unwrap_or(auto_margin);
        }
        cross_pos += line_cross[li] + axes.cross_gap + cross_between;
    }

    FlexLayout {
        fragments,
        content_height: if axes.row {
            cross.container
        } else {
            container_main
        },
        baselines: baselines.get(),
    }
}

/// The place of an item in a line of the cross size `line`: the offset of its margin
/// box from the cross start of the line, the size of the margin box, and the margin at its
/// top or left. `shared` are the baselines of the line.
fn cross_place(
    item: &Item<'_>,
    container: &ComputedStyle,
    line: f32,
    shared: (Option<Around>, Option<Around>),
    axes: &Axes,
) -> (f32, f32, f32) {
    let free = line - item.outer_cross();
    // §8.1 and §9.6 step 14: an `auto` cross margin takes the free
    // space of the line and wins over `align-self`. With no free
    // space (the item overflows), it is 0.
    let autos = usize::from(item.margin_cross_start.is_none())
        + usize::from(item.margin_cross_end.is_none());
    if autos > 0 {
        let share = free.max(0.0) / autos as f32;
        let outer = item.outer_cross() + share * autos as f32;
        return (0.0, outer, item.margin_cross_start.unwrap_or(share));
    }
    let offset = match (item.shared_baseline(container), shared) {
        (Some(Shared::First), (Some(line), _)) => {
            line.before - item.around_baseline(Shared::First, axes).before
        }
        (Some(Shared::Last), (_, Some(line))) => {
            free - line.after + item.around_baseline(Shared::Last, axes).after
        }
        _ => distribute_cross(item.align_self(container), free, 1, axes).0,
    };
    (
        offset,
        item.outer_cross(),
        item.margin_cross_start.unwrap_or(0.0),
    )
}

/// Chooses the baselines of a flex container (§8.5,
/// <https://www.w3.org/TR/css-flexbox-1/#flex-baselines>) from the items of
/// its first and of its last line, in visual order (as Chromium: in
/// `row-reverse` and `column-reverse` the last item in order-modified
/// document order comes first).
#[derive(Default)]
struct BaselineChoice {
    /// The baseline of the first item of the first line.
    first_item: Option<f32>,
    /// The baseline that the items of the first line share: of those that
    /// align by their first baselines, else by their last baselines.
    first_shared: [Option<f32>; 2],
    /// The baseline of the last item of the last line.
    last_item: Option<f32>,
    /// The baseline that the items of the last line share, like
    /// `first_shared`.
    last_shared: [Option<f32>; 2],
}

impl BaselineChoice {
    /// Adds an item of line `line` of `count`, placed at its final position
    /// before relative positioning (relative offsets do not move the
    /// baseline).
    fn add(
        &mut self,
        fragment: &BoxFragment,
        shared: Option<Shared>,
        (line, count): (usize, usize),
    ) {
        let baseline = |last| fragment.border_rect.y + alignment_baseline(fragment, last);
        if line == 0 {
            self.first_item.get_or_insert(baseline(false));
        }
        if line + 1 == count {
            self.last_item = Some(baseline(true));
        }
        if let Some(shared) = shared {
            let value = baseline(shared == Shared::Last);
            if line == 0 {
                self.first_shared[shared as usize].get_or_insert(value);
            }
            if line + 1 == count {
                self.last_shared[shared as usize].get_or_insert(value);
            }
        }
    }

    /// The container's baselines; `None` without items.
    fn get(&self) -> Baselines {
        Baselines {
            first: self.first_shared[0]
                .or(self.first_shared[1])
                .or(self.first_item),
            last: self.last_shared[1]
                .or(self.last_shared[0])
                .or(self.last_item),
        }
    }
}

/// Where `count` lines or items go in an axis with the space `free` left
/// over (negative if they overflow): the space before the first of them, from
/// the left or the top, and the space added between two of them. `reversed` is
/// true if the axis runs to the left or up.
///
/// `space-between` without space to share is `flex-start`; the other
/// distributions and the `safe` alignments are then `start`, which does not
/// depend on the direction of the axis (measured in Chrome 159).
fn distribute(align: Alignment, free: f32, count: usize, reversed: bool) -> (f32, f32) {
    if align.is_safe() && free < 0.0 {
        return (0.0, 0.0);
    }
    let n = count as f32;
    let (flex_start, flex_end) = if reversed { (free, 0.0) } else { (0.0, free) };
    match align.position() {
        Alignment::End | Alignment::SelfEnd | Alignment::Right => (free, 0.0),
        Alignment::FlexEnd => (flex_end, 0.0),
        Alignment::Center => (free / 2.0, 0.0),
        Alignment::SpaceBetween if count > 1 && free > 0.0 => (0.0, free / (n - 1.0)),
        Alignment::SpaceAround if count > 0 && free > 0.0 => (free / n / 2.0, free / n),
        Alignment::SpaceEvenly if count > 0 && free > 0.0 => (free / (n + 1.0), free / (n + 1.0)),
        Alignment::Start
        | Alignment::SelfStart
        | Alignment::Left
        | Alignment::SpaceAround
        | Alignment::SpaceEvenly => (0.0, 0.0),
        _ => (flex_start, 0.0),
    }
}

/// [`distribute`] in the cross axis, with the space before the first line or
/// item from the cross start.
fn distribute_cross(align: Alignment, free: f32, count: usize, axes: &Axes) -> (f32, f32) {
    let (before, between) = distribute(align, free, count, axes.wrap_reverse);
    if axes.wrap_reverse {
        (free - before - between * gap_count(count), between)
    } else {
        (before, between)
    }
}

/// §9.7 "Resolving Flexible Lengths" for one line. Flex factors are summed
/// and divided in `f64`, so that huge factors do not overflow to infinity.
fn resolve_flexible_lengths(items: &mut [Item<'_>], container_main: f32, gap: f32) {
    let gaps = gap * gap_count(items.len());
    let sum_hypothetical: f32 = items.iter().map(Item::outer_hypothetical).sum::<f32>() + gaps;
    let grow = sum_hypothetical < container_main;
    let factor = |i: &Item<'_>| {
        f64::from(if grow {
            i.style.flex_grow
        } else {
            i.style.flex_shrink
        })
    };
    for item in items.iter_mut() {
        item.target = item.base_size;
        if factor(item) == 0.0
            || (grow && item.base_size > item.hypothetical)
            || (!grow && item.base_size < item.hypothetical)
        {
            item.target = item.hypothetical;
            item.frozen = true;
        } else {
            item.frozen = false;
        }
    }
    let initial_free = |items: &[Item<'_>]| {
        container_main
            - gaps
            - items
                .iter()
                .map(|i| {
                    let size = if i.frozen { i.target } else { i.base_size };
                    size + i.main_edges + i.main_margins()
                })
                .sum::<f32>()
    };
    let start_free = f64::from(initial_free(items));
    for _ in 0..=items.len() {
        if items.iter().all(|i| i.frozen) {
            break;
        }
        let mut free = f64::from(initial_free(items));
        let factor_sum: f64 = items.iter().filter(|i| !i.frozen).map(factor).sum();
        if factor_sum < 1.0 {
            let scaled = start_free * factor_sum;
            if scaled.abs() < free.abs() {
                free = scaled;
            }
        }
        if grow {
            for item in items.iter_mut().filter(|i| !i.frozen) {
                if factor_sum > 0.0 {
                    let share = free * factor(item) / factor_sum;
                    item.target = item.base_size + share as f32;
                }
            }
        } else {
            let scaled_sum: f64 = items
                .iter()
                .filter(|i| !i.frozen)
                .map(|i| factor(i) * f64::from(i.base_size))
                .sum();
            for item in items.iter_mut().filter(|i| !i.frozen) {
                if scaled_sum > 0.0 {
                    let ratio = factor(item) * f64::from(item.base_size) / scaled_sum;
                    item.target = item.base_size + (free * ratio) as f32;
                }
            }
        }
        // Fix min/max violations.
        let mut total_violation = 0.0;
        for item in items.iter_mut().filter(|i| !i.frozen) {
            let clamped = item.target.min(item.max_main).max(item.min_main).max(0.0);
            total_violation += clamped - item.target;
            item.target = clamped;
        }
        for item in items.iter_mut().filter(|i| !i.frozen) {
            let at_min = item.target <= item.min_main && total_violation > 0.0;
            let at_max = item.target >= item.max_main && total_violation < 0.0;
            if total_violation == 0.0 || at_min || at_max {
                item.frozen = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::FragmentRef;
    use crate::test_support::{TestLayout, body, layout_html};

    /// The first baseline of the element `id`, from its border box top.
    fn first_baseline(l: &TestLayout, id: &str) -> Option<f32> {
        let node = l.node(id);
        let mut baseline = None;
        l.tree.walk(|f, _| {
            if let FragmentRef::Box(b) = f
                && b.node == Some(node)
            {
                baseline = b.first_baseline;
            }
        });
        baseline
    }

    #[test]
    fn single_line_is_clamped_by_the_container_min_and_max_height() {
        let l = layout_html(&body(
            "<div id=min style='display:flex; min-height:60px; align-items:center'>\
             <div id=a style='width:10px; height:20px'></div></div>\
             <div id=max style='display:flex; max-height:30px; align-items:flex-end'>\
             <div id=b style='width:10px; height:50px'></div></div>\
             <div id=s style='display:flex; min-height:40px'><div id=c>x</div></div>",
        ));
        assert_eq!(l.rect("min").height, 60.0);
        assert_eq!(l.rect("a").y, 20.0);
        let max = l.rect("max");
        assert_eq!(max.height, 30.0);
        assert_eq!(l.rect("b").y, max.y - 20.0);
        assert_eq!(l.rect("c").height, 40.0);
    }

    #[test]
    fn definite_height_is_clamped_before_flexing() {
        let l = layout_html(&body(
            "<div style='display:flex; flex-direction:column; height:300px; max-height:100px'>\
             <div id=g style='flex:1'></div><div style='height:20px'></div></div>\
             <div id=r style='display:flex; height:10px; min-height:40px'><div id=s>x</div></div>",
        ));
        assert_eq!(l.rect("g").height, 80.0);
        assert_eq!(l.rect("r").height, 40.0);
        assert_eq!(l.rect("s").height, 40.0);
    }

    #[test]
    fn column_main_size_is_clamped_by_the_container_min_height() {
        let l = layout_html(&body(
            "<div style='display:flex; flex-direction:column; min-height:100px'>\
             <div id=g style='flex:1'></div><div style='height:20px'></div></div>",
        ));
        assert_eq!(l.rect("g").height, 80.0);
    }

    #[test]
    fn column_lines_break_at_the_container_max_height() {
        let l = layout_html(&body(
            "<div id=c style='display:flex; flex-direction:column; flex-wrap:wrap; \
             max-height:60px; width:200px; align-content:flex-start'>\
             <div style='width:40px; height:25px'></div><div style='width:40px; height:25px'></div>\
             <div id=third style='width:40px; height:25px'></div></div>",
        ));
        // The container is as high as its longest line.
        assert_eq!(l.rect("c").height, 50.0);
        let third = l.rect("third");
        assert_eq!((third.x, third.y), (40.0, 0.0));

        // A min-height above the max-height wins, also for line breaking.
        let l = layout_html(&body(
            "<div id=c style='display:flex; flex-direction:column; flex-wrap:wrap; \
             min-height:100px; max-height:50px; width:200px; align-content:flex-start'>\
             <div style='width:40px; height:25px'></div><div style='width:40px; height:25px'></div>\
             <div id=third style='width:40px; height:25px'></div></div>",
        ));
        assert_eq!(l.rect("c").height, 100.0);
        let third = l.rect("third");
        assert_eq!((third.x, third.y), (0.0, 50.0));
    }

    #[test]
    fn lines_grow_for_align_content_before_items_stretch() {
        let l = layout_html(&body(
            "<div style='display:flex; flex-wrap:wrap; width:100px; min-height:100px'>\
             <div id=a style='width:100px'>a</div><div id=b style='width:100px'>b</div></div>\
             <div style='display:flex; flex-wrap:wrap; height:60px'><div id=c>c</div></div>",
        ));
        assert_eq!(l.rect("a").height, 50.0);
        assert_eq!((l.rect("b").y, l.rect("b").height), (50.0, 50.0));
        // A multi-line container with one line stretches it too.
        assert_eq!(l.rect("c").height, 60.0);
    }

    #[test]
    fn baseline_comes_from_the_first_item_of_the_first_line() {
        let l = layout_html(&body(
            "<div id=empty style='display:flex'><div style='width:10px; height:30px'></div>\
             <div style='margin-top:4px'>text</div></div>\
             <div id=reverse style='display:flex; flex-direction:row-reverse'>\
             <div style='width:10px; height:30px'></div><div style='margin-top:4px'>text</div></div>\
             <div id=column style='display:flex; flex-direction:column'>\
             <div style='height:12px; margin-top:3px; border-bottom:2px solid'></div><div>text</div></div>\
             <div id=aligned style='display:flex'><div style='width:10px; height:30px'></div>\
             <div style='margin-top:4px; align-self:baseline'>text</div></div>\
             <div id=relative style='display:flex'>\
             <div style='width:10px; height:30px; position:relative; top:5px'></div></div>\
             <div id=none style='display:flex'></div>",
        ));
        // An item without a baseline gets one at its bottom border edge.
        assert_eq!(first_baseline(&l, "empty"), Some(30.0));
        let text = first_baseline(&l, "reverse").expect("the text item has a baseline");
        assert!(text > 4.0 && text < 24.0, "{text}");
        assert_eq!(first_baseline(&l, "column"), Some(17.0));
        assert_eq!(first_baseline(&l, "aligned"), Some(text));
        assert_eq!(first_baseline(&l, "relative"), Some(30.0));
        assert_eq!(first_baseline(&l, "none"), None);
    }

    #[test]
    fn column_items_use_their_width() {
        let l = layout_html(
            "<!DOCTYPE html><body style='margin:0'>\
             <div style='display:flex; flex-direction:column; width:600px'>\
             <div id=s style='width:200px; height:20px'></div></div>\
             <div style='display:flex; flex-direction:column; align-items:center; width:600px'>\
             <div id=c style='width:200px; height:20px'></div></div>",
        );
        assert_eq!(l.rect("s").width, 200.0);
        let c = l.rect("c");
        assert_eq!((c.x, c.width), (200.0, 200.0));
    }

    #[test]
    fn nested_flex_containers_lay_out_items_a_bounded_number_of_times() {
        const DEPTH: usize = 30;
        let column = "<div style='display:flex; flex-direction:column'>".repeat(DEPTH);
        let l = layout_html(&format!("<!DOCTYPE html><body>{column}x"));
        assert!(
            l.uncached_layouts <= 4 * DEPTH,
            "{} layouts",
            l.uncached_layouts
        );

        // Row containers whose first item is shorter than its sibling: the
        // item is stretched (laid out again) at every level.
        let mut html = String::from("x");
        for i in 0..DEPTH {
            html = format!(
                "<div style='display:flex'><div>{html}</div><div style='height:{}px'>b</div></div>",
                100 + 10 * i
            );
        }
        let l = layout_html(&format!("<!DOCTYPE html><body>{html}"));
        assert!(
            l.uncached_layouts <= 8 * DEPTH,
            "{} layouts",
            l.uncached_layouts
        );
    }

    #[test]
    fn nested_flex_containers_with_much_content_stay_linear() {
        // Many items inside deeply nested containers: the cache must keep
        // every level's results (cheap, because subtrees are shared).
        const DEPTH: usize = 20;
        let column = "<div style='display:flex; flex-direction:column'>".repeat(DEPTH);
        let content = "<div>x</div>".repeat(2000);
        let l = layout_html(&format!("<!DOCTYPE html><body>{column}{content}"));
        assert!(
            l.uncached_layouts <= 4 * (DEPTH + 2000),
            "{} layouts",
            l.uncached_layouts
        );
    }
}
