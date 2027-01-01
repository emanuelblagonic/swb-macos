//! `tab-size` (CSS Text 3 §4.2, <https://drafts.csswg.org/css-text-3/#tab-size-property>).

use swb_css::Parser;

use super::compute::ComputeContext;
use crate::cssom::resolved::{number, px};
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::parse::{ParseResult, parse_non_negative_number};
use crate::values::SpecifiedLengthPercentage as Lp;

/// The distance between two tab stops. `L` is the type of a length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabSize<L = f32> {
    /// As many spaces of the block container.
    Number(f32),
    Length(L),
}

impl TabSize {
    /// The initial value.
    pub(crate) const EIGHT: TabSize = TabSize::Number(8.0);

    pub(crate) fn text(self) -> String {
        match self {
            TabSize::Number(spaces) => number(spaces),
            TabSize::Length(length) => px(length),
        }
    }
}

impl TabSize<Lp> {
    pub(crate) fn compute(&self, cx: &ComputeContext<'_>) -> TabSize {
        match self {
            TabSize::Number(spaces) => TabSize::Number(*spaces),
            TabSize::Length(length) => TabSize::Length(cx.lp(length).resolve(0.0).max(0.0)),
        }
    }
}

/// `tab-size`: `<number [0,∞]> | <length [0,∞]>`.
pub(crate) fn parse(p: &mut Parser<'_>) -> ParseResult<TabSize<Lp>> {
    if let Ok(spaces) = p.try_parse(parse_non_negative_number) {
        return Ok(TabSize::Number(spaces));
    }
    parse_length_percentage(p, LengthOptions::NON_NEGATIVE_LENGTH).map(TabSize::Length)
}
