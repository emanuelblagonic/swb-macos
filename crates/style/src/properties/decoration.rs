//! The properties that place the lines of `text-decoration`: their thickness, the offset and
//! the position of underlines, and the gaps around glyphs (CSS Text Decoration 4 §2,
//! <https://drafts.csswg.org/css-text-decor-4/>). `display_list/builder/decoration.rs` of `swb-paint`
//! uses them.

use swb_css::{ParseError, Parser};

use super::compute::ComputeContext;
use crate::cssom::resolved::length_percentage_text;
use crate::parse::ParseResult;
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::values::{LengthPercentage, SpecifiedLengthPercentage as Lp};

/// `text-decoration-thickness`: how thick the lines of an element are. `L` is the type of the
/// lengths: percentages are of the font size.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DecorationThickness<L = LengthPercentage> {
    /// A tenth of the font size.
    #[default]
    Auto,
    /// The thickness that the font gives its underlines.
    FromFont,
    Length(L),
}

impl DecorationThickness<Lp> {
    pub(crate) fn compute(&self, cx: &ComputeContext<'_>) -> DecorationThickness {
        match self {
            DecorationThickness::Auto => DecorationThickness::Auto,
            DecorationThickness::FromFont => DecorationThickness::FromFont,
            DecorationThickness::Length(length) => DecorationThickness::Length(cx.lp(length)),
        }
    }
}

impl DecorationThickness {
    pub(crate) fn text(&self) -> String {
        match self {
            DecorationThickness::Auto => "auto".to_owned(),
            DecorationThickness::FromFont => "from-font".to_owned(),
            DecorationThickness::Length(length) => length_percentage_text(length),
        }
    }
}

/// `text-decoration-thickness`: `auto | from-font | <length-percentage>`. Negative lengths are
/// valid, and draw the thinnest line (Chrome 159).
pub(crate) fn parse_thickness(p: &mut Parser<'_>) -> ParseResult<DecorationThickness<Lp>> {
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(DecorationThickness::Auto);
    }
    if p.expect_ident_matching("from-font").is_ok() {
        return Ok(DecorationThickness::FromFont);
    }
    parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE).map(DecorationThickness::Length)
}

/// `text-underline-offset`: `auto | <length-percentage>`; `None` is `auto`.
pub(crate) fn parse_offset(p: &mut Parser<'_>) -> ParseResult<Option<Lp>> {
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(None);
    }
    parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE).map(Some)
}

/// Where `text-underline-position` puts the underlines of horizontal text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnderlinePlace {
    /// Near the baseline.
    #[default]
    Auto,
    /// Where the font has them.
    FromFont,
    /// Below the descenders.
    Under,
}

/// The side of vertical text of `text-underline-position`. No effect: swb has no vertical text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnderlineSide {
    Left,
    Right,
}

/// `text-underline-position`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnderlinePosition {
    pub place: UnderlinePlace,
    pub side: Option<UnderlineSide>,
}

impl UnderlinePosition {
    pub(crate) fn text(self) -> String {
        let place = match self.place {
            UnderlinePlace::Auto => None,
            UnderlinePlace::FromFont => Some("from-font"),
            UnderlinePlace::Under => Some("under"),
        };
        let side = self.side.map(|side| match side {
            UnderlineSide::Left => "left",
            UnderlineSide::Right => "right",
        });
        match (place, side) {
            (None, None) => "auto".to_owned(),
            (Some(place), Some(side)) => format!("{place} {side}"),
            (Some(one), None) | (None, Some(one)) => one.to_owned(),
        }
    }
}

/// `text-underline-position`: `auto | [ from-font | under ] || [ left | right ]`.
pub(crate) fn parse_position(p: &mut Parser<'_>) -> ParseResult<UnderlinePosition> {
    let mut position = UnderlinePosition::default();
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(position);
    }
    let places = [
        ("from-font", UnderlinePlace::FromFont),
        ("under", UnderlinePlace::Under),
    ];
    let sides = [
        ("left", UnderlineSide::Left),
        ("right", UnderlineSide::Right),
    ];
    while !p.is_exhausted() {
        if position.place == UnderlinePlace::Auto
            && let Ok(place) = p.expect_one_of(&places)
        {
            position.place = place;
        } else if position.side.is_none()
            && let Ok(side) = p.expect_one_of(&sides)
        {
            position.side = Some(side);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if position == UnderlinePosition::default() {
        return Err(ParseError::EndOfInput);
    }
    Ok(position)
}
