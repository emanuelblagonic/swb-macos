//! Which boxes depend on a definite height.
//!
//! A flex or grid container gives an item a height. Whether this height is definite
//! (CSS Flexbox 1 §9.8, <https://www.w3.org/TR/css-flexbox-1/#definite-sizes>) decides
//! what percentage heights inside the item mean: a share of it, or `auto`. For an item
//! without such a box inside both give the same layout. [`depends_on_definite_height`]
//! says which case an item is, so that the containers lay out an item again only if the
//! result can differ.

use swb_style::{ComputedStyle, FlexBasis, Gap, LengthPercentage, Position, SizeKeyword};

use crate::box_tree::{
    BlockContainer, BlockLevelBox, BoxBase, IndependentBox, IndependentContents, InlineItem,
};
use crate::control::ControlContents;

/// True if a box has a percentage or `stretch` as `height`, `min-height` or
/// `max-height`, or (if relatively positioned) a percentage `top` or `bottom`.
pub(crate) fn has_percentage_height(style: &ComputedStyle) -> bool {
    let percent = |lp: Option<&LengthPercentage>| lp.is_some_and(LengthPercentage::has_percentage);
    let stretch = Some(SizeKeyword::Stretch);
    percent(style.height.as_length_percentage())
        || percent(style.min_height.as_length_percentage())
        || percent(style.max_height.as_length_percentage())
        || style.height.keyword() == stretch
        || style.min_height.keyword() == stretch
        || style.max_height.keyword() == stretch
        || (style.position == Position::Relative
            && (percent(style.top.non_auto()) || percent(style.bottom.non_auto())))
}

/// True if the layout of the contents of `ib` differs with whether the content height
/// that its container gives it is definite. Boxes with an `auto` height in a block
/// container end the search: percentages inside them never have a base. Out-of-flow
/// boxes do not count, they are laid out later.
///
/// The recursion depth is bounded by the box tree depth (see `box_tree.rs`).
pub(crate) fn depends_on_definite_height(ib: &IndependentBox) -> bool {
    let style = ib.base.style.as_ref();
    match &ib.contents {
        IndependentContents::Flow(container) => container_depends(container),
        IndependentContents::Flex(items) => flex_depends(style, items),
        IndependentContents::Grid(_) => grid_depends(style),
        IndependentContents::Control(control) => match &control.contents {
            ControlContents::Flow(container) | ControlContents::File { container, .. } => {
                container_depends(container)
            }
            ControlContents::Flex(items) => flex_depends(style, items),
            ControlContents::Grid(_) => grid_depends(style),
            ControlContents::None | ControlContents::Date { .. } | ControlContents::Text { .. } => {
                false
            }
        },
        IndependentContents::Replaced(_) | IndependentContents::Table(_) => false,
    }
}

fn has_percentage_row_gap(style: &ComputedStyle) -> bool {
    matches!(&style.row_gap, Gap::LengthPercentage(lp) if lp.has_percentage())
}

/// The items of a column container have a definite height if the container has one, so
/// there the search goes on inside them. A stretched item of a row has a definite height
/// in both cases.
fn flex_depends(style: &ComputedStyle, items: &[IndependentBox]) -> bool {
    let column = !style.flex_direction.is_row();
    has_percentage_row_gap(style)
        || items.iter().any(|item| {
            let own = item.base.style.as_ref();
            !own.is_absolutely_positioned()
                && (has_percentage_height(own)
                    || (column && (has_percentage_basis(own) || depends_on_definite_height(item))))
        })
}

fn has_percentage_basis(style: &ComputedStyle) -> bool {
    match &style.flex_basis {
        FlexBasis::Size(size) => {
            let lp = size.as_length_percentage();
            lp.is_some_and(LengthPercentage::has_percentage)
                || size.keyword() == Some(SizeKeyword::Stretch)
        }
        FlexBasis::Content => false,
    }
}

/// The items take their percentages from their areas. The rows are sized a second time
/// against the resolved height, but a percentage gap and the number of rows that repeat
/// automatically need a definite one.
fn grid_depends(style: &ComputedStyle) -> bool {
    has_percentage_row_gap(style) || style.grid_template_rows.auto_repeat().is_some()
}

fn container_depends(container: &BlockContainer) -> bool {
    match container {
        BlockContainer::Blocks(children) => children.iter().any(|child| match child {
            BlockLevelBox::InInline(b) => block_depends(&b.block),
            other => block_depends(other),
        }),
        BlockContainer::Inline(ifc) => ifc.items.iter().any(|item| match item {
            InlineItem::StartBox { base, .. } => has_percentage_height(&base.style),
            InlineItem::Atomic { inner: ib, .. } | InlineItem::Float(ib) => {
                has_percentage_height(&ib.base.style)
            }
            InlineItem::EndBox { .. }
            | InlineItem::Text { .. }
            | InlineItem::LineBreak(_)
            | InlineItem::AbsolutelyPositioned(_) => false,
        }),
    }
}

fn block_depends(child: &BlockLevelBox) -> bool {
    match child {
        BlockLevelBox::Block { base, contents, .. } => {
            has_percentage_height(&base.style)
                || (is_anonymous(base) && container_depends(contents))
        }
        BlockLevelBox::Independent(ib) | BlockLevelBox::Float(ib) => {
            has_percentage_height(&ib.base.style)
        }
        // Box construction never nests boxes in inline boxes.
        BlockLevelBox::AbsolutelyPositioned(_) | BlockLevelBox::InInline(_) => false,
    }
}

/// An anonymous block passes the base of the percentages on.
fn is_anonymous(base: &BoxBase) -> bool {
    base.node.is_none()
}
