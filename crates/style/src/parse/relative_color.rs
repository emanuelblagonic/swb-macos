//! Relative colors, `alpha()` and `contrast-color()`: colors made of another color (ADR 0208).
//!
//! `rgb(from <color> r g b / alpha)` gives the channels of the origin color in the space of the function
//! as numbers, also in math functions. What the specification leaves open is as in Chrome 159 (measured:
//! `crates/engine/tests/data/relative-colors.txt`):
//!
//! - The channels are not clamped, but the lightness of `lab()` and its relatives, a negative chroma and
//!   the alpha are. The result of `rgb()`, `hsl()` and `hwb()` is a `color(srgb ...)`.
//! - A channel of the origin that is `none` is 0 in a math function and stays `none` where its keyword
//!   stands alone.
//!
//! <https://www.w3.org/TR/css-color-5/#relative-colors>

use std::sync::Arc;

use swb_css::{ComponentValue, ParseError, Parser};

use super::color::{parse_item, parse_predefined_space};
use super::math::{CalcKind, parse_channel_math};
use super::{ParseResult, parse_angle};
use crate::values::color_mix::{self, Item, NONE_ALPHA, Space, Special, Wide};
use crate::values::{Color, ColorFunction, ColorId, Relative};

/// True if the arguments begin with `from`.
pub(super) fn is_relative(args: &Parser<'_>) -> bool {
    args.peek().is_some_and(|v| v.is_ident("from"))
}

/// The arguments of the relative color function `name` (lower case), which begin with `from`.
pub(super) fn parse_relative(name: &str, p: &mut Parser<'_>) -> ParseResult<Color> {
    let all = p.remaining();
    p.expect_ident_matching("from")?;
    let origin = parse_item(p)?;
    let function = match name {
        "rgb" | "rgba" => ColorFunction::Rgb,
        "hsl" | "hsla" => ColorFunction::In(Space::Hsl),
        "color" => ColorFunction::In(parse_predefined_space(p)?),
        "alpha" => ColorFunction::Alpha,
        _ => ColorFunction::In(Space::from_name(name).ok_or(ParseError::Unexpected)?),
    };
    color_of(name, function, origin, p.remaining(), all)
}

/// The argument of `contrast-color()`.
pub(super) fn parse_contrast(p: &mut Parser<'_>) -> ParseResult<Color> {
    let all = p.remaining();
    let origin = parse_item(p)?;
    let function = ColorFunction::Contrast;
    color_of("contrast-color", function, origin, p.remaining(), all)
}

/// The color of `function`: computed, or waiting for `currentcolor`. `args` is what follows the origin
/// color, `all` are the arguments of the function `name`.
fn color_of(
    name: &str,
    function: ColorFunction,
    origin: Item,
    args: &[ComponentValue],
    all: &[ComponentValue],
) -> ParseResult<Color> {
    // A color that waits is evaluated too: it must be valid.
    let color = evaluate(function, origin.resolve(Wide::TRANSPARENT), args)?;
    if let Item::Color(_) = origin {
        return Ok(color_mix::wide_color(color));
    }
    let source = (name.to_owned(), all.to_vec());
    let relative = Relative::new(function, origin, args.to_vec(), source);
    ColorId::intern(Special::Relative(Arc::new(relative)))
        .map(Color::Special)
        .ok_or(ParseError::Invalid)
}

/// The color that `function` makes of `origin`; `args` is what follows the origin color.
pub(crate) fn evaluate(
    function: ColorFunction,
    origin: Wide,
    args: &[ComponentValue],
) -> ParseResult<Wide> {
    let mut p = Parser::new(args);
    p.parse_entirely(|p| match function {
        ColorFunction::Rgb => channels(p, origin, Space::Srgb, &RGB),
        ColorFunction::In(space) => channels(p, origin, space, &Units::of(space)),
        ColorFunction::Alpha => {
            let alpha = origin.alpha();
            let names = [("alpha", alpha); 4];
            p.expect_delim('/')?;
            let missing = origin.missing() & NONE_ALPHA != 0;
            let none = if missing { 15 } else { 0 };
            let (alpha, missing) = component(p, &names, none, Kind::Scaled(1.0))?;
            Ok(origin.as_result().with_alpha(alpha, missing))
        }
        ColorFunction::Contrast => Ok(contrast(origin)),
    })
}

/// How the numbers of a function stand for the coordinates of a [`Wide`] color.
struct Units {
    names: [&'static str; 3],
    /// What the coordinate 1 is.
    size: [f32; 3],
    /// What 100% is; the hue takes no percentages.
    percent: [f32; 3],
}

const RGB: Units = Units {
    names: ["r", "g", "b"],
    size: [255.0; 3],
    percent: [255.0; 3],
};

impl Units {
    fn of(space: Space) -> Units {
        let (names, size, percent) = match space {
            Space::Lab => (["l", "a", "b"], [1.0; 3], [100.0, 125.0, 125.0]),
            Space::Oklab => (["l", "a", "b"], [1.0; 3], [1.0, 0.4, 0.4]),
            Space::Lch => (["l", "c", "h"], [1.0; 3], [100.0, 150.0, 1.0]),
            Space::Oklch => (["l", "c", "h"], [1.0; 3], [1.0, 0.4, 1.0]),
            Space::Hsl => (["h", "s", "l"], [1.0, 100.0, 100.0], [100.0; 3]),
            Space::Hwb => (["h", "w", "b"], [1.0, 100.0, 100.0], [100.0; 3]),
            Space::XyzD50 | Space::XyzD65 => (["x", "y", "z"], [1.0; 3], [1.0; 3]),
            _ => (["r", "g", "b"], [1.0; 3], [1.0; 3]),
        };
        Units {
            names,
            size,
            percent,
        }
    }
}

/// `<channel>{3} [/ <alpha>]?`: a color in `space` made of `origin`.
fn channels(p: &mut Parser<'_>, origin: Wide, space: Space, units: &Units) -> ParseResult<Wide> {
    let origin = origin.to(space);
    let coords = origin.coords();
    let named = |i: usize| (units.names[i], coords[i] * units.size[i]);
    let names = [named(0), named(1), named(2), ("alpha", origin.alpha())];
    let mut c = [0.0; 3];
    let mut none = 0;
    for (i, coordinate) in c.iter_mut().enumerate() {
        let kind = if space.hue_index() == Some(i) {
            Kind::Hue
        } else {
            Kind::Scaled(units.percent[i])
        };
        let (value, missing) = component(p, &names, origin.missing(), kind)?;
        *coordinate = value / units.size[i];
        none |= u8::from(missing) << i;
    }
    let (alpha, missing) = if p.expect_delim('/').is_ok() {
        component(p, &names, origin.missing(), Kind::Scaled(1.0))?
    } else {
        (origin.alpha(), origin.missing() & NONE_ALPHA != 0)
    };
    none |= u8::from(missing) * NONE_ALPHA;
    let c = match space {
        Space::Lab | Space::Oklab => [c[0].clamp(0.0, units.percent[0]), c[1], c[2]],
        Space::Lch | Space::Oklch => [c[0].clamp(0.0, units.percent[0]), c[1].max(0.0), c[2]],
        _ => c,
    };
    Ok(Wide::new(space, c, alpha).with_none(none).as_result())
}

/// What a component takes beside numbers.
#[derive(Clone, Copy)]
enum Kind {
    /// Percentages; the value is what 100% is.
    Scaled(f32),
    /// Angles. The value is in 0 to 360.
    Hue,
}

/// One component: its value and whether it is `none`. `names` are the channels of the origin color,
/// `none` those that are missing.
fn component(
    p: &mut Parser<'_>,
    names: &[(&'static str, f32); 4],
    none: u8,
    kind: Kind,
) -> ParseResult<(f32, bool)> {
    let of_kind = |value: f64| {
        let value = match kind {
            // An infinite angle is 0.
            Kind::Hue if !value.is_finite() => 0.0,
            Kind::Hue => value.rem_euclid(360.0),
            Kind::Scaled(_) if value.is_nan() => 0.0,
            Kind::Scaled(_) => value.clamp(f32::MIN.into(), f32::MAX.into()),
        };
        value as f32
    };
    if let Ok(name) = p.expect_ident() {
        if name.eq_ignore_ascii_case("none") {
            return Ok((0.0, true));
        }
        let channel = |(channel, _): &(&str, f32)| channel.eq_ignore_ascii_case(name);
        let at = names.iter().position(channel);
        let at = at.ok_or(ParseError::Unexpected)?;
        return Ok((of_kind(names[at].1.into()), none & (1 << at) != 0));
    }
    if let Ok(number) = p.expect_number() {
        return Ok((of_kind(number.into()), false));
    }
    if let (Kind::Scaled(whole), Ok(percent)) = (kind, p.expect_percentage()) {
        return Ok((
            of_kind(f64::from(percent) / 100.0 * f64::from(whole)),
            false,
        ));
    }
    if let (Kind::Hue, Some(ComponentValue::Dimension { .. })) = (kind, p.peek()) {
        return Ok((of_kind(parse_angle(p, false)?.into()), false));
    }
    let (value, unit) = parse_channel_math(p, names)?;
    let value = match (unit, kind) {
        (CalcKind::Number, _) | (CalcKind::Angle, Kind::Hue) => value,
        (CalcKind::Percentage, Kind::Scaled(whole)) => value * f64::from(whole),
        _ => return Err(ParseError::Invalid),
    };
    Ok((of_kind(value), false))
}

/// Black or white, whichever has more contrast with `color` by the formula of WCAG 2 (measured in
/// Chrome 159; the specification leaves the algorithm open). The alpha does not matter.
/// <https://www.w3.org/TR/css-color-5/#contrast-color>
fn contrast(color: Wide) -> Wide {
    let [r, g, b] = color.to_linear();
    let light = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0) + 0.05;
    let level = if 1.05 / light > light / 0.05 {
        1.0
    } else {
        0.0
    };
    Wide::new(Space::Srgb, [level; 3], 1.0).as_legacy()
}
