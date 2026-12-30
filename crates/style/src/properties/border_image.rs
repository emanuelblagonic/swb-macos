//! `border-image` and its longhands (CSS Backgrounds 3 §6,
//! <https://drafts.csswg.org/css-backgrounds-3/#border-images>): the
//! grammar, the computed values and their texts (Chromium 148's, `tools/probes/border-image.json`).

use swb_css::{ParseError, Parser};

use super::ids::LonghandValue;
use super::longhand::keyword;
use crate::cssom::format_number;
use crate::cssom::resolved::length_percentage_text as lp_text;
use crate::parse::image::{SpecifiedImage, parse_image};
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::parse::{ParseResult, ParserContext, parse_non_negative_number};
use crate::values::{
    BorderImageRepeat, BorderImageSide, BorderImageSlice, LengthContext, LengthPercentage,
    SliceEdge, SpecifiedLengthPercentage as Lp,
};

/// The four sides of `border-image-width` or `border-image-outset`.
pub(crate) type Sides<L> = [BorderImageSide<L>; 4];

/// One to four values for the sides.
fn sides<T: Clone>(
    p: &mut Parser<'_>,
    mut one: impl FnMut(&mut Parser<'_>) -> ParseResult<T>,
) -> ParseResult<[T; 4]> {
    let top = one(p)?;
    let right = p.try_parse(&mut one).unwrap_or_else(|_| top.clone());
    let bottom = p.try_parse(&mut one).unwrap_or_else(|_| top.clone());
    let left = p.try_parse(&mut one).unwrap_or_else(|_| right.clone());
    Ok([top, right, bottom, left])
}

/// `none | <image>`.
pub(crate) fn parse_source(
    p: &mut Parser<'_>,
    cx: &ParserContext,
) -> ParseResult<Option<SpecifiedImage>> {
    if p.expect_ident_matching("none").is_ok() {
        return Ok(None);
    }
    parse_image(p, cx)
}

/// `[ <number [0,∞]> | <percentage [0,∞]> ]{1,4} && fill?`.
pub(crate) fn parse_slice(p: &mut Parser<'_>) -> ParseResult<BorderImageSlice> {
    let before = p.expect_ident_matching("fill").is_ok();
    let edges = sides(p, |p| {
        if let Ok(n) = p.try_parse(parse_non_negative_number) {
            return Ok(SliceEdge::Number(n));
        }
        match parse_length_percentage(p, LengthOptions::NON_NEGATIVE)? {
            Lp::Percentage(v) => Ok(SliceEdge::Percentage(v)),
            // `calc(10% + 5%)` is a percentage (Chromium 148 gives `15%`).
            Lp::Calc(c) => match Lp::Calc(c).compute(&LengthContext::DEFAULT) {
                LengthPercentage::Calc(c) if c.resolve(0.0) == 0.0 => {
                    Ok(SliceEdge::Percentage(c.resolve(1.0).max(0.0)))
                }
                LengthPercentage::Percent(v) => Ok(SliceEdge::Percentage(v)),
                _ => Err(ParseError::Invalid),
            },
            Lp::Length(_) => Err(ParseError::Invalid),
        }
    })?;
    let fill = before || p.expect_ident_matching("fill").is_ok();
    Ok(BorderImageSlice { edges, fill })
}

fn number_or_length(p: &mut Parser<'_>, opts: LengthOptions) -> ParseResult<BorderImageSide<Lp>> {
    // A unitless zero is the number.
    if let Ok(n) = p.try_parse(parse_non_negative_number) {
        return Ok(BorderImageSide::Number(n));
    }
    Ok(BorderImageSide::Length(parse_length_percentage(p, opts)?))
}

/// `[ <length-percentage [0,∞]> | <number [0,∞]> | auto ]{1,4}`.
pub(crate) fn parse_width(p: &mut Parser<'_>) -> ParseResult<Sides<Lp>> {
    sides(p, |p| {
        if p.expect_ident_matching("auto").is_ok() {
            return Ok(BorderImageSide::Auto);
        }
        number_or_length(p, LengthOptions::NON_NEGATIVE)
    })
}

/// `[ <length [0,∞]> | <number [0,∞]> ]{1,4}`.
pub(crate) fn parse_outset(p: &mut Parser<'_>) -> ParseResult<Sides<Lp>> {
    let opts = LengthOptions {
        percentage: false,
        ..LengthOptions::NON_NEGATIVE
    };
    sides(p, |p| number_or_length(p, opts))
}

/// `[ stretch | repeat | round | space ]{1,2}`: horizontal, vertical.
pub(crate) fn parse_repeat(p: &mut Parser<'_>) -> ParseResult<[BorderImageRepeat; 2]> {
    let x = keyword(p, BorderImageRepeat::from_ident)?;
    let y = keyword(p, BorderImageRepeat::from_ident).unwrap_or(x);
    Ok([x, y])
}

/// The initial values of the longhands, which `border` sets.
pub(crate) fn initial_values() -> [LonghandValue; 5] {
    use LonghandValue as V;
    let one = |n| [(); 4].map(|()| BorderImageSide::Number(n));
    [
        V::BorderImageSource(None),
        V::BorderImageSlice(BorderImageSlice::default()),
        V::BorderImageWidth(one(1.0)),
        V::BorderImageOutset(one(0.0)),
        V::BorderImageRepeat([BorderImageRepeat::Stretch; 2]),
    ]
}

/// `border-image`: `<source> || <slice> [ / <width> | / <width>? / <outset>
/// ]? || <repeat>`. `webkit` is `-webkit-border-image`: it has the same grammar and always
/// fills the middle when it has a slice (measured in Chromium 148; its text in `cssText` is
/// not written as a shorthand of its own, a departure).
pub(crate) fn parse_shorthand(
    p: &mut Parser<'_>,
    cx: &ParserContext,
    webkit: bool,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use LonghandValue as V;
    let mut values = initial_values().map(|v| (v, false));
    let mut set = |i: usize, v: LonghandValue| match values.get_mut(i) {
        Some(slot) if !slot.1 => {
            *slot = (v, true);
            Ok(())
        }
        _ => Err(ParseError::Invalid),
    };
    let mut any = false;
    while !p.is_exhausted() {
        any = true;
        if let Ok(mut slice) = p.try_parse(parse_slice) {
            slice.fill |= webkit;
            set(1, V::BorderImageSlice(slice))?;
            if p.try_parse(|p| p.expect_delim('/')).is_ok() {
                let width = p.try_parse(parse_width);
                let has_width = width.is_ok();
                if let Ok(width) = width {
                    set(2, V::BorderImageWidth(width))?;
                }
                if p.try_parse(|p| p.expect_delim('/')).is_ok() {
                    set(3, V::BorderImageOutset(parse_outset(p)?))?;
                } else if !has_width {
                    return Err(ParseError::Invalid);
                }
            }
        } else if let Ok(repeat) = p.try_parse(parse_repeat) {
            set(4, V::BorderImageRepeat(repeat))?;
        } else {
            set(0, V::BorderImageSource(parse_source(p, cx)?))?;
        }
    }
    if !any {
        return Err(ParseError::Invalid);
    }
    out.extend(values.map(|v| v.0));
    Ok(())
}

/// Four side texts, the shortest form.
fn sides_text(t: &[String; 4]) -> String {
    let [top, right, bottom, left] = t;
    let count = if left != right {
        4
    } else if bottom != top {
        3
    } else if right != top {
        2
    } else {
        1
    };
    t.get(..count).unwrap_or(t).join(" ")
}

/// `border-image-slice`: `fill` is last.
pub(crate) fn slice_text(v: &BorderImageSlice) -> String {
    let edges = sides_text(&v.edges.map(|e| match e {
        SliceEdge::Number(n) => format_number(f64::from(n)),
        SliceEdge::Percentage(f) => format!("{}%", format_number(f64::from(f) * 100.0)),
    }));
    if v.fill {
        format!("{edges} fill")
    } else {
        edges
    }
}

/// `border-image-width` and `border-image-outset`.
pub(crate) fn side_text(v: &[BorderImageSide; 4]) -> String {
    let [top, right, bottom, left] = v;
    sides_text(&[top, right, bottom, left].map(|s| match s {
        BorderImageSide::Auto => "auto".to_owned(),
        BorderImageSide::Number(n) => format_number(f64::from(*n)),
        BorderImageSide::Length(l) => lp_text(l),
    }))
}

#[cfg(test)]
mod tests {
    use crate::cssom::StyleDeclarations;

    /// The value of `property` after `style.property = css`.
    fn set(property: &str, css: &str) -> String {
        let mut block = StyleDeclarations::parse("", false);
        block.set_property(property, css, "");
        block.property_value(property)
    }

    /// The texts are Chromium 148's (`tools/probes/border-image.json`).
    #[test]
    fn declared_values_as_in_chrome() {
        for (property, css, text) in [
            (
                "border-image",
                "url(a.png) 30 round",
                "url(\"a.png\") 30 / 1 / 0 round",
            ),
            (
                "border-image",
                "url(a.png) 30 fill / 10px / 2 round stretch",
                "url(\"a.png\") 30 fill / 10px / 2 round stretch",
            ),
            (
                "border-image",
                "linear-gradient(red, blue) 1",
                "linear-gradient(red, blue) 1 / 1 / 0 stretch",
            ),
            ("border-image", "none", "none 100% / 1 / 0 stretch"),
            ("border-image", "30", "none 30 / 1 / 0 stretch"),
            ("border-image", "round", "none 100% / 1 / 0 round"),
            (
                "border-image",
                "url(a.png) 10% 20 30 20 / auto 2 / 1px 2 space",
                "url(\"a.png\") 10% 20 30 / auto 2 / 1px 2 space",
            ),
            (
                "border-image",
                "url(a.png) 30 / / 2",
                "url(\"a.png\") 30 / 1 / 2 stretch",
            ),
            ("border-image", "30 / ", ""),
            ("border-image", "round 30 round", ""),
            ("border-image-slice", "10 20 10 20", "10 20"),
            ("border-image-slice", "fill 10%", "10% fill"),
            ("border-image-slice", "-1", ""),
            ("border-image-slice", "calc(10% + 5%)", "calc(15%)"),
            ("border-image-width", "auto", "auto"),
            ("border-image-width", "1em 10% 2 auto", "1em 10% 2 auto"),
            ("border-image-outset", "1em 2", "1em 2"),
            ("border-image-repeat", "round round", "round"),
            ("border-image-repeat", "round space", "round space"),
        ] {
            assert_eq!(set(property, css), text, "{property}: {css}");
        }
    }
}
