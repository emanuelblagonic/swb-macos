//! The size keywords `min-content`, `max-content`, `fit-content` and `stretch`.
//!
//! <https://drafts.csswg.org/css-sizing-4/#sizing-values>. They mean the same in `width`,
//! `min-width`, `max-width` and `flex-basis`, and in the properties of the height. What they
//! stand for depends on the box and on its containing block: [`Keywords`] has both for one
//! axis of a box, and resolves a size property with them.
//!
//! In the block axis, the three keywords of the content are the height of the content. It is
//! known only after the layout of the content, so most callers have no content height, and
//! the keywords then count as `auto` or `none` ([`Keywords::of_height`]).

use swb_style::{BoxSizing, ComputedStyle, FlexBasis, MaxSize, Size, SizeKeyword};

use crate::block::{ContainingBlock, margin_or_zero, resolve_max_size, resolve_size};
use crate::intrinsic::ContentSizes;

/// The content-box sizes that the keywords stand for in one axis of a box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Keywords {
    /// The content sizes of the box, if known.
    content: Option<ContentSizes>,
    /// The size with which the margin box fills the containing block; `None` if the
    /// containing block has no definite size.
    fill: Option<f32>,
    /// What `min-width: auto` stands for: more than 0 only for a box with a ratio
    /// (`intrinsic::automatic_min_width`).
    automatic_min: f32,
}

impl Keywords {
    /// The keywords of a box with the content sizes `content` that has the space `fill`.
    pub(crate) fn new(content: ContentSizes, fill: Option<f32>) -> Self {
        Keywords {
            content: Some(content),
            fill,
            automatic_min: 0.0,
        }
    }

    /// The keywords of a box whose content sizes are not known.
    pub(crate) fn fill_only(fill: Option<f32>) -> Self {
        Keywords {
            content: None,
            fill,
            automatic_min: 0.0,
        }
    }

    /// The same keywords with the automatic minimum width `width`.
    pub(crate) fn with_automatic_min(self, width: f32) -> Self {
        Keywords {
            automatic_min: width,
            ..self
        }
    }

    /// The width that `min-width` gives a box with `style` whose horizontal padding and
    /// border are `edges`; percentages refer to `basis`.
    pub(crate) fn min_width(self, style: &ComputedStyle, basis: Option<f32>, edges: f32) -> f32 {
        if style.min_width.is_auto() {
            return self.automatic_min;
        }
        self.size(&style.min_width, basis, style.box_sizing, edges)
            .unwrap_or(0.0)
    }

    /// The keywords of the widths of a box with `style`. `sizes` (its content sizes) runs
    /// only if one of its width properties, or `flex-basis`, is a keyword of the content.
    pub(crate) fn of_width(
        style: &ComputedStyle,
        fill: Option<f32>,
        sizes: impl FnOnce() -> ContentSizes,
    ) -> Self {
        let basis = match &style.flex_basis {
            FlexBasis::Size(size) => size.keyword(),
            FlexBasis::Content => None,
        };
        let used = [
            style.width.keyword(),
            style.min_width.keyword(),
            style.max_width.keyword(),
            basis,
        ];
        Keywords {
            content: used.into_iter().any(is_of_content).then(sizes),
            fill,
            automatic_min: 0.0,
        }
    }

    /// The keywords of the heights of a box with `style` and the vertical padding and border
    /// `edges` in `cb`, without a content height.
    pub(crate) fn of_height(style: &ComputedStyle, cb: ContainingBlock, edges: f32) -> Self {
        let margins = || {
            margin_or_zero(&style.margin_top, cb.width)
                + margin_or_zero(&style.margin_bottom, cb.width)
        };
        Keywords {
            content: None,
            fill: cb.height.map(|h| (h - margins() - edges).max(0.0)),
            automatic_min: 0.0,
        }
    }

    /// The same keywords with the content height `height`.
    pub(crate) fn with_content_height(self, height: f32) -> Self {
        let content = ContentSizes {
            min: height,
            max: height,
        };
        Keywords {
            content: Some(content),
            ..self
        }
    }

    /// The size that `keyword` stands for, if it is known.
    pub(crate) fn resolve(self, keyword: SizeKeyword) -> Option<f32> {
        match keyword {
            SizeKeyword::MinContent => self.content.map(|c| c.min),
            SizeKeyword::MaxContent => self.content.map(|c| c.max),
            SizeKeyword::FitContent => {
                let content = self.content?;
                let fill = self.fill.unwrap_or(f32::INFINITY);
                Some(content.max.min(fill).max(content.min))
            }
            SizeKeyword::Stretch => self.fill,
        }
    }

    /// [`resolve_size`], also for the keywords.
    pub(crate) fn size(
        self,
        size: &Size,
        basis: Option<f32>,
        box_sizing: BoxSizing,
        edges: f32,
    ) -> Option<f32> {
        match size {
            Size::Keyword(keyword) => self.resolve(*keyword),
            _ => resolve_size(size, basis, box_sizing, edges),
        }
    }

    /// [`resolve_max_size`], also for the keywords.
    pub(crate) fn max_size(
        self,
        size: &MaxSize,
        basis: Option<f32>,
        box_sizing: BoxSizing,
        edges: f32,
    ) -> Option<f32> {
        match size {
            MaxSize::Keyword(keyword) => self.resolve(*keyword),
            _ => resolve_max_size(size, basis, box_sizing, edges),
        }
    }
}

/// True for a keyword that stands for a size of the content.
fn is_of_content(keyword: Option<SizeKeyword>) -> bool {
    keyword.is_some_and(|k| k != SizeKeyword::Stretch)
}

/// The definite content height that `height` gives a box with `style` and the vertical
/// padding and border `edges` in `cb`: a length, a percentage of a definite height or
/// `stretch`.
pub(crate) fn definite_height(
    style: &ComputedStyle,
    cb: ContainingBlock,
    edges: f32,
) -> Option<f32> {
    Keywords::of_height(style, cb, edges).size(&style.height, cb.height, style.box_sizing, edges)
}

/// True if `width` does not depend on the content: a length, a percentage, or `stretch` in a
/// definite space (`available`).
pub(crate) fn width_is_definite(style: &ComputedStyle, available: bool) -> bool {
    style.width.as_length_percentage().is_some()
        || (available && style.width.keyword() == Some(SizeKeyword::Stretch))
}

/// True if `min-width` or `max-width` is a width of the content.
pub(crate) fn widths_limit_to_content(style: &ComputedStyle) -> bool {
    is_of_content(style.min_width.keyword()) || is_of_content(style.max_width.keyword())
}

/// True if `min-height` or `max-height` is the height of the content.
pub(crate) fn limits_to_content(style: &ComputedStyle) -> bool {
    is_of_content(style.min_height.keyword()) || is_of_content(style.max_height.keyword())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_stand_for_sizes() {
        let content = ContentSizes {
            min: 30.0,
            max: 90.0,
        };
        let of = |fill| {
            let keywords = Keywords::new(content, fill);
            [
                SizeKeyword::MinContent,
                SizeKeyword::MaxContent,
                SizeKeyword::FitContent,
                SizeKeyword::Stretch,
            ]
            .map(|k| keywords.resolve(k))
        };
        assert_eq!(of(Some(60.0)), [30.0, 90.0, 60.0, 60.0].map(Some));
        assert_eq!(of(Some(10.0)), [30.0, 90.0, 30.0, 10.0].map(Some));
        assert_eq!(of(Some(200.0)), [30.0, 90.0, 90.0, 200.0].map(Some));
        assert_eq!(of(None), [Some(30.0), Some(90.0), Some(90.0), None]);
        // Without the content sizes, only `stretch` is known.
        let unknown = Keywords::fill_only(Some(60.0));
        assert_eq!(unknown.resolve(SizeKeyword::FitContent), None);
        assert_eq!(unknown.resolve(SizeKeyword::Stretch), Some(60.0));
    }
}
