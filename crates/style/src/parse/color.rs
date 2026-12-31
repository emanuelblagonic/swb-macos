//! Color parsing: CSS Color 4 syntax and the HTML legacy color algorithm.
//!
//! <https://www.w3.org/TR/css-color-4/> and
//! <https://www.w3.org/TR/css-color-5/#color-mix>.
//!
//! The legacy syntaxes (`rgb()`, `hsl()`, `hwb()`, hex, names) are converted
//! to 8-bit sRGB at parse time. `lab()`, `lch()`, `oklab()`, `oklch()` and
//! `color()` keep their space and float coordinates as a
//! [`Wide`](crate::values::color_mix::Wide) color (ADR 0046), which paints
//! as the 8-bit sRGB color clipped to the gamut. The conversion matrices
//! are the ones published in CSS Color 4, section 18 ("Sample code for color
//! conversions").
//!
//! Relative colors (`rgb(from ...)`) are in [`super::relative_color`]. `light-dark()` always picks the
//! light color.

#![allow(clippy::many_single_char_names)] // Color math uses one-letter channel names.

use swb_css::{ComponentValue, ParseError, Parser};

use super::relative_color::{is_relative, parse_contrast, parse_relative};
use super::{ParseResult, parse_hue, parse_number};
use crate::values::color_mix::{self, HueMethod, Item, Mix, NONE_ALPHA, Space, Special, Wide};
use crate::values::{Color, ColorId, Rgba, named_color, system_color};

/// A parsed color.
#[derive(Clone, Copy)]
struct Parsed {
    color: Color,
    /// The channels of `rgb()`, `hsl()` and `hwb()` as written, for the functions that take a color: they
    /// are not rounded there.
    exact: Option<Wide>,
}

impl From<Color> for Parsed {
    fn from(color: Color) -> Parsed {
        Parsed { color, exact: None }
    }
}

/// Consumes a `<color>`.
pub(crate) fn parse_color(p: &mut Parser<'_>) -> ParseResult<Color> {
    parse_exact(p).map(|parsed| parsed.color)
}

/// Consumes a `<color>` that is an argument of a color function.
pub(crate) fn parse_item(p: &mut Parser<'_>) -> ParseResult<Item> {
    let Parsed { color, exact } = parse_exact(p)?;
    Ok(match (exact, color) {
        (Some(wide), _) => Item::Color(wide),
        (None, Color::CurrentColor) => Item::Current,
        (None, Color::Rgba(c)) => Item::Color(Wide::from_rgba(c)),
        (None, Color::Special(id)) => match id.get() {
            Special::Wide(wide) => Item::Color(wide),
            _ => Item::Waiting(id),
        },
    })
}

fn parse_exact(p: &mut Parser<'_>) -> ParseResult<Parsed> {
    p.try_parse(|p| {
        let value = p.next().ok_or(ParseError::EndOfInput)?;
        match value {
            ComponentValue::Hash { value, .. } => parse_hex(value)
                .map(|c| Color::Rgba(c).into())
                .ok_or(ParseError::Invalid),
            ComponentValue::Ident(name) => color_keyword(name)
                .map(Parsed::from)
                .ok_or(ParseError::Unexpected),
            ComponentValue::Function(f) => {
                let args = Parser::new(&f.arguments);
                parse_color_function(&f.name, args)
            }
            _ => Err(ParseError::Unexpected),
        }
    })
}

/// A color keyword: named colors, `transparent`, `currentColor`, system
/// colors (including the deprecated ones) and a few `-webkit-` keywords.
pub(crate) fn color_keyword(name: &str) -> Option<Color> {
    if name.eq_ignore_ascii_case("currentcolor") {
        return Some(Color::CurrentColor);
    }
    if let Some(c) = named_color(name).or_else(|| system_color(name)) {
        return Some(Color::Rgba(c));
    }
    let lower = name.to_ascii_lowercase();
    // Deprecated system colors map to the standard ones.
    // <https://www.w3.org/TR/css-color-4/#deprecated-system-colors>
    let mapped = match lower.as_str() {
        "activeborder" | "inactiveborder" | "threeddarkshadow" | "threedhighlight"
        | "threedlightshadow" | "threedshadow" | "windowframe" => "buttonborder",
        "activecaption" | "appworkspace" | "background" | "inactivecaption" | "infobackground"
        | "menu" | "scrollbar" | "window" => "canvas",
        "buttonshadow" | "threedface" => "buttonface",
        // Chromium's `-webkit-text` is the document's default text color.
        "captiontext" | "infotext" | "menutext" | "windowtext" | "-webkit-text" => "canvastext",
        "inactivecaptiontext" => "graytext",
        "-webkit-link" => "linktext",
        "-webkit-activelink" => "activetext",
        "-webkit-focus-ring-color" => return Some(Color::Rgba(Rgba::rgb(0x10, 0x10, 0x10))),
        _ => return None,
    };
    system_color(mapped).map(Color::Rgba)
}

/// Parses the digits of a hex color (without `#`).
pub(crate) fn parse_hex(digits: &str) -> Option<Rgba> {
    let bytes = digits.as_bytes();
    if !bytes.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let nibble = |i: usize| {
        bytes
            .get(i)
            .and_then(|b| (*b as char).to_digit(16))
            .map(|d| d as u8)
    };
    let short = |i: usize| nibble(i).map(|d| d * 17);
    let long = |i: usize| Some(nibble(i)? * 16 + nibble(i + 1)?);
    match bytes.len() {
        3 => Some(Rgba::rgb(short(0)?, short(1)?, short(2)?)),
        4 => Some(Rgba::new(short(0)?, short(1)?, short(2)?, short(3)?)),
        6 => Some(Rgba::rgb(long(0)?, long(2)?, long(4)?)),
        8 => Some(Rgba::new(long(0)?, long(2)?, long(4)?, long(6)?)),
        _ => None,
    }
}

fn parse_color_function(name: &str, mut args: Parser<'_>) -> ParseResult<Parsed> {
    let lower = name.to_ascii_lowercase();
    let color = match lower.as_str() {
        "color-mix" => args.parse_entirely(parse_color_mix)?,
        "contrast-color" => args.parse_entirely(parse_contrast)?,
        "rgb" | "rgba" | "hsl" | "hsla" | "hwb" | "lab" | "lch" | "oklab" | "oklch" | "color"
        | "alpha"
            if is_relative(&args) =>
        {
            parse_relative(&lower, &mut args)?
        }
        "rgb" | "rgba" => return parse_rgb(&mut args),
        "hsl" | "hsla" => return parse_hsl(&mut args),
        "hwb" => return args.parse_entirely(parse_hwb),
        "lab" | "lch" | "oklab" | "oklch" => {
            color_mix::wide_color(args.parse_entirely(|p| parse_lab_like(p, &lower))?)
        }
        "color" => color_mix::wide_color(args.parse_entirely(parse_color_space_function)?),
        "light-dark" => {
            let colors = args.parse_comma_separated(parse_exact)?;
            return match colors.as_slice() {
                [light, _dark] => Ok(*light),
                _ => Err(ParseError::Invalid),
            };
        }
        _ => return Err(ParseError::Unexpected),
    };
    Ok(color.into())
}

/// One channel of a modern color function: a number, or a percentage (as a
/// fraction of `percent_scale`).
fn modern_channel(p: &mut Parser<'_>, percent_scale: f32) -> ParseResult<f32> {
    if let Ok(v) = p.expect_percentage() {
        return Ok(v / 100.0 * percent_scale);
    }
    parse_number(p)
}

/// `<alpha-value>`: a number (0..1) or a percentage, clamped.
fn alpha_value(p: &mut Parser<'_>) -> ParseResult<f32> {
    let a = if let Ok(v) = p.expect_percentage() {
        v / 100.0
    } else {
        parse_number(p)?
    };
    Ok(a.clamp(0.0, 1.0))
}

/// `rgb()` and `rgba()`: the legacy comma syntax or the modern syntax.
/// <https://www.w3.org/TR/css-color-4/#rgb-functions>
fn parse_rgb(args: &mut Parser<'_>) -> ParseResult<Parsed> {
    let (channels, alpha, none) = match args.parse_entirely(parse_rgb_legacy) {
        Ok((channels, alpha)) => (channels, alpha, 0),
        Err(_) => args.parse_entirely(|p| modern(p, |p, _| channel_or_none(p, 255.0)))?,
    };
    let exact = Wide::new(
        Space::Srgb,
        channels.map(|v| v.clamp(0.0, 255.0) / 255.0),
        alpha,
    );
    let [r, g, b] = channels;
    Ok(legacy_color(exact, none, Rgba::from_f32(r, g, b, alpha)))
}

/// The color of `rgb()`, `hsl()` or `hwb()` with the channels `exact`: 8-bit sRGB (`rounded`), but
/// with a component that is `none` (the bits of `none`) it keeps its space.
fn legacy_color(exact: Wide, none: u8, rounded: Rgba) -> Parsed {
    if none != 0 {
        return color_mix::wide_color(exact.with_none(none)).into();
    }
    Parsed {
        color: Color::Rgba(rounded),
        exact: Some(exact.as_legacy()),
    }
}

/// The three channels of the modern syntax, which `channel` parses, and the alpha; and the bits of
/// those that are `none`.
fn modern(
    p: &mut Parser<'_>,
    channel: impl Fn(&mut Parser<'_>, usize) -> ParseResult<(f32, bool)>,
) -> ParseResult<([f32; 3], f32, u8)> {
    let mut channels = [0.0; 3];
    let mut none = 0;
    for (i, value) in channels.iter_mut().enumerate() {
        let missing;
        (*value, missing) = channel(p, i)?;
        none |= u8::from(missing) << i;
    }
    let (alpha, missing) = alpha_or_none(p)?;
    Ok((channels, alpha, none | (u8::from(missing) * NONE_ALPHA)))
}

fn parse_rgb_legacy(p: &mut Parser<'_>) -> ParseResult<([f32; 3], f32)> {
    let percent = p
        .peek()
        .is_some_and(|v| matches!(v, ComponentValue::Percentage(_)));
    let channel = |p: &mut Parser<'_>| -> ParseResult<f32> {
        if percent {
            Ok(p.expect_percentage()? * 2.55)
        } else {
            parse_number(p)
        }
    };
    let r = channel(p)?;
    p.expect_comma()?;
    let g = channel(p)?;
    p.expect_comma()?;
    let b = channel(p)?;
    let a = if p.expect_comma().is_ok() {
        alpha_value(p)?
    } else {
        1.0
    };
    Ok(([r, g, b], a))
}

/// `hsl()` and `hsla()`.
/// <https://www.w3.org/TR/css-color-4/#the-hsl-notation>
fn parse_hsl(args: &mut Parser<'_>) -> ParseResult<Parsed> {
    let legacy: ParseResult<_> = args.parse_entirely(|p| {
        let h = parse_hue(p)?;
        p.expect_comma()?;
        let s = p.expect_percentage()?;
        p.expect_comma()?;
        let l = p.expect_percentage()?;
        let a = if p.expect_comma().is_ok() {
            alpha_value(p)?
        } else {
            1.0
        };
        Ok(([h, s, l], a, 0))
    });
    let (channels, alpha, none) = match legacy {
        Ok(v) => v,
        Err(_) => args.parse_entirely(parse_hue_and_two)?,
    };
    let exact = hue_color(Space::Hsl, channels, alpha);
    let [h, s, l] = exact.coords();
    let [r, g, b] = hsl_to_srgb(h, s.min(1.0), l.min(1.0)).map(|v| v * 255.0);
    Ok(legacy_color(exact, none, Rgba::from_f32(r, g, b, alpha)))
}

/// `hwb()`. <https://www.w3.org/TR/css-color-4/#the-hwb-notation>
fn parse_hwb(p: &mut Parser<'_>) -> ParseResult<Parsed> {
    let (channels, alpha, none) = parse_hue_and_two(p)?;
    let exact = hue_color(Space::Hwb, channels, alpha);
    Ok(legacy_color(exact, none, exact.to_rgba()))
}

/// A hue, two channels of which 100% is 100, and an alpha.
fn parse_hue_and_two(p: &mut Parser<'_>) -> ParseResult<([f32; 3], f32, u8)> {
    modern(p, |p, i| {
        if i == 0 {
            hue_or_none(p)
        } else {
            channel_or_none(p, 100.0)
        }
    })
}

/// The color of `hsl()` or `hwb()`: the hue is in 0 to 360, the others are not negative.
fn hue_color(space: Space, [hue, x, y]: [f32; 3], alpha: f32) -> Wide {
    let hue = hue.rem_euclid(360.0);
    Wide::new(space, [hue, x.max(0.0) / 100.0, y.max(0.0) / 100.0], alpha)
}

/// A channel of a modern color function: its value and whether it is
/// `none` (the value is then 0).
fn channel_or_none(p: &mut Parser<'_>, percent_scale: f32) -> ParseResult<(f32, bool)> {
    if p.expect_ident_matching("none").is_ok() {
        return Ok((0.0, true));
    }
    modern_channel(p, percent_scale).map(|v| (v, false))
}

/// A hue channel of a modern color function, in degrees, and whether it is
/// `none`.
fn hue_or_none(p: &mut Parser<'_>) -> ParseResult<(f32, bool)> {
    if p.expect_ident_matching("none").is_ok() {
        return Ok((0.0, true));
    }
    parse_hue(p).map(|v| (v, false))
}

/// The optional `/ <alpha-value>` of a modern color function, and whether
/// it is `none`.
fn alpha_or_none(p: &mut Parser<'_>) -> ParseResult<(f32, bool)> {
    if p.expect_delim('/').is_err() {
        return Ok((1.0, false));
    }
    if p.expect_ident_matching("none").is_ok() {
        return Ok((0.0, true));
    }
    alpha_value(p).map(|v| (v, false))
}

/// `lab()`, `lch()`, `oklab()` and `oklch()`. The lightness is clamped,
/// the chroma is not negative, the hue is in 0 to 360 (measured in Chromium
/// 148, `css-videojs-2b.json`).
/// <https://www.w3.org/TR/css-color-4/#specifying-lab-lch>
fn parse_lab_like(p: &mut Parser<'_>, name: &str) -> ParseResult<Wide> {
    let (space, l_scale, ab_scale) = match name {
        "lab" => (Space::Lab, 100.0, 125.0),
        "lch" => (Space::Lch, 100.0, 150.0),
        "oklab" => (Space::Oklab, 1.0, 0.4),
        "oklch" => (Space::Oklch, 1.0, 0.4),
        _ => return Err(ParseError::Unexpected),
    };
    let polar = space.is_polar();
    let ([l, second, third], alpha, none) = modern(p, |p, i| match i {
        0 => channel_or_none(p, l_scale),
        2 if polar => hue_or_none(p),
        _ => channel_or_none(p, ab_scale),
    })?;
    let (second, third) = if polar {
        (second.max(0.0), third.rem_euclid(360.0))
    } else {
        (second, third)
    };
    Ok(Wide::new(space, [l.clamp(0.0, l_scale), second, third], alpha).with_none(none))
}

/// `color(<colorspace> c1 c2 c3 [/ alpha])`. The coordinates are not
/// clamped.
/// <https://www.w3.org/TR/css-color-4/#color-function>
fn parse_color_space_function(p: &mut Parser<'_>) -> ParseResult<Wide> {
    let space = parse_predefined_space(p)?;
    let (c, alpha, none) = modern(p, |p, _| channel_or_none(p, 1.0))?;
    Ok(Wide::new(space, c, alpha).with_none(none))
}

/// The name of a color space of `color()`.
pub(super) fn parse_predefined_space(p: &mut Parser<'_>) -> ParseResult<Space> {
    Space::from_name(&p.expect_ident()?.to_ascii_lowercase())
        .filter(|space| space.is_predefined())
        .ok_or(ParseError::Invalid)
}

/// A percentage of `color-mix()`: a `<percentage>`, or a math function that
/// gives one. The result of a math function is clamped to 0..=100
/// (`calc(infinity * 1%)` is 100%, as in Chromium); `NaN` is not
/// supported.
fn mix_percentage(p: &mut Parser<'_>) -> Option<f32> {
    if let Ok(v) = p.expect_percentage() {
        return Some(v);
    }
    p.try_parse(|p| {
        let expr = super::math::parse_math_function(p)?;
        if expr.kind != super::math::CalcKind::Percentage {
            return Err(ParseError::Invalid);
        }
        let fraction = expr.as_number_or_percentage().ok_or(ParseError::Invalid)?;
        Ok((fraction * 100.0).clamp(0.0, 100.0))
    })
    .ok()
}

/// What follows `in` in a `<color-interpolation-method>`: a color space, and for one with a hue
/// `<method> hue`.
/// <https://www.w3.org/TR/css-color-4/#color-interpolation-method>
pub(crate) fn parse_space(p: &mut Parser<'_>) -> ParseResult<(Space, HueMethod)> {
    let name = p.expect_ident()?.to_ascii_lowercase();
    let space = Space::from_name(&name).ok_or(ParseError::Invalid)?;
    if !space.is_polar() {
        return Ok((space, HueMethod::Shorter));
    }
    let method = p.try_parse(|p| {
        let m = p.expect_one_of(&[
            ("shorter", HueMethod::Shorter),
            ("longer", HueMethod::Longer),
            ("increasing", HueMethod::Increasing),
            ("decreasing", HueMethod::Decreasing),
        ])?;
        p.expect_ident_matching("hue")?;
        Ok::<_, ParseError>(m)
    });
    Ok((space, method.unwrap_or(HueMethod::Shorter)))
}

/// `color-mix([in <space> [<hue-method> hue]?,]? <color> <percentage>?, <color>
/// <percentage>?)`. A mix of two concrete colors is computed here; a mix with
/// `currentcolor` stays a mix until the used value ([`Mix`]).
/// <https://www.w3.org/TR/css-color-5/#color-mix>
fn parse_color_mix(p: &mut Parser<'_>) -> ParseResult<Color> {
    let (space, hue) = if p.expect_ident_matching("in").is_ok() {
        let method = parse_space(p)?;
        p.expect_comma()?;
        method
    } else {
        (Space::Oklab, HueMethod::Shorter)
    };
    let item = |p: &mut Parser<'_>| -> ParseResult<(Item, Option<f32>)> {
        let mut pct = mix_percentage(p);
        let item = parse_item(p)?;
        if pct.is_none() {
            pct = mix_percentage(p);
        }
        if pct.is_some_and(|v| !(0.0..=100.0).contains(&v)) {
            return Err(ParseError::Invalid);
        }
        Ok((item, pct))
    };
    let (first, p1) = item(p)?;
    p.expect_comma()?;
    let (second, p2) = item(p)?;
    let (p1, p2) = match (p1, p2) {
        (None, None) => (50.0, 50.0),
        (Some(a), None) => (a, 100.0 - a),
        (None, Some(b)) => (100.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    if p1 + p2 <= 0.0 {
        return Err(ParseError::Invalid);
    }
    let special = match (first, second) {
        (Item::Color(a), Item::Color(b)) => {
            return Ok(color_mix::wide_color(color_mix::mix(
                space,
                hue,
                a,
                b,
                [p1, p2],
            )));
        }
        _ => Special::Mix(Mix::new(space, hue, first, second, [p1, p2])),
    };
    ColorId::intern(special)
        .map(Color::Special)
        .ok_or(ParseError::Invalid)
}

// ----- Color space conversions (CSS Color 4, section 18) -----

pub(crate) type Matrix = [[f32; 3]; 3];

pub(crate) fn mul(m: &Matrix, v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

pub(crate) const LINEAR_SRGB_TO_XYZ_D65: Matrix = [
    [0.412_390_8, 0.357_584_33, 0.180_480_8],
    [0.212_639, 0.715_168_7, 0.072_192_32],
    [0.019_330_818, 0.119_194_78, 0.950_532_14],
];

const XYZ_D65_TO_LINEAR_SRGB: Matrix = [
    [3.240_97, -1.537_383_2, -0.498_610_76],
    [-0.969_243_65, 1.875_967_5, 0.041_555_06],
    [0.055_630_08, -0.203_976_96, 1.056_971_5],
];

const D50_TO_D65: Matrix = [
    [0.955_473_4, -0.023_098_454, 0.063_259_24],
    [-0.028_369_706, 1.009_995_4, 0.021_041_442],
    [0.012_314_015, -0.020_507_65, 1.330_365_9],
];

const D65_TO_D50: Matrix = [
    [1.047_929_8, 0.022_946_87, -0.050_192_264],
    [0.029_627_81, 0.990_434_4, -0.017_073_8],
    [-0.009_243_041, 0.015_055_191, 0.751_874_3],
];

pub(crate) const P3_TO_XYZ_D65: Matrix = [
    [0.486_570_95, 0.265_667_7, 0.198_217_29],
    [0.228_974_56, 0.691_738_5, 0.079_286_91],
    [0.0, 0.045_113_38, 1.043_944_4],
];

/// The D50 white point.
const D50_WHITE: [f32; 3] = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];

pub(crate) fn d50_to_d65(v: [f32; 3]) -> [f32; 3] {
    mul(&D50_TO_D65, v)
}

pub(crate) fn d65_to_d50(v: [f32; 3]) -> [f32; 3] {
    mul(&D65_TO_D50, v)
}

pub(crate) fn xyz_d65_to_linear_srgb(v: [f32; 3]) -> [f32; 3] {
    mul(&XYZ_D65_TO_LINEAR_SRGB, v)
}

pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    let abs = c.abs();
    if abs <= 0.040_45 {
        c / 12.92
    } else {
        c.signum() * ((abs + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb(c: f32) -> f32 {
    let abs = c.abs();
    if abs > 0.003_130_8 {
        c.signum() * (1.055 * abs.powf(1.0 / 2.4) - 0.055)
    } else {
        12.92 * c
    }
}

pub(crate) fn linear_srgb_to_rgba(linear: [f32; 3], alpha: f32) -> Rgba {
    let [r, g, b] = linear.map(|c| linear_to_srgb(c) * 255.0);
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    Rgba::from_f32(finite(r), finite(g), finite(b), alpha)
}

const LAB_KAPPA: f32 = 24389.0 / 27.0;
const LAB_EPSILON: f32 = 216.0 / 24389.0;

pub(crate) fn lab_to_xyz_d50([l, a, b]: [f32; 3]) -> [f32; 3] {
    let f1 = (l + 16.0) / 116.0;
    let f0 = a / 500.0 + f1;
    let f2 = f1 - b / 200.0;
    let x = if f0.powi(3) > LAB_EPSILON {
        f0.powi(3)
    } else {
        (116.0 * f0 - 16.0) / LAB_KAPPA
    };
    let y = if l > LAB_KAPPA * LAB_EPSILON {
        f1.powi(3)
    } else {
        l / LAB_KAPPA
    };
    let z = if f2.powi(3) > LAB_EPSILON {
        f2.powi(3)
    } else {
        (116.0 * f2 - 16.0) / LAB_KAPPA
    };
    [x * D50_WHITE[0], y * D50_WHITE[1], z * D50_WHITE[2]]
}

pub(crate) fn xyz_d50_to_lab(xyz: [f32; 3]) -> [f32; 3] {
    let f = |i: usize| {
        let v = xyz[i] / D50_WHITE[i];
        if v > LAB_EPSILON {
            v.cbrt()
        } else {
            (LAB_KAPPA * v + 16.0) / 116.0
        }
    };
    let (f0, f1, f2) = (f(0), f(1), f(2));
    [116.0 * f1 - 16.0, 500.0 * (f0 - f1), 200.0 * (f1 - f2)]
}

/// HSL to sRGB (0..1), saturation and lightness as fractions.
/// <https://www.w3.org/TR/css-color-4/#hsl-to-rgb>
pub(crate) fn hsl_to_srgb(hue: f32, sat: f32, light: f32) -> [f32; 3] {
    let hue = hue.rem_euclid(360.0);
    let f = |n: f32| {
        let k = (n + hue / 30.0) % 12.0;
        let a = sat * light.min(1.0 - light);
        light - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// HWB to sRGB (0..1). <https://www.w3.org/TR/css-color-4/#hwb-to-rgb>
pub(crate) fn hwb_to_srgb(hue: f32, white: f32, black: f32) -> [f32; 3] {
    if white + black >= 1.0 {
        let gray = white / (white + black);
        return [gray; 3];
    }
    hsl_to_srgb(hue, 1.0, 0.5).map(|c| c * (1.0 - white - black) + white)
}

// ----- HTML legacy colors -----

/// The rules for parsing a legacy color value (for `bgcolor`, `color`,
/// `text` and similar attributes).
/// <https://html.spec.whatwg.org/multipage/common-microsyntaxes.html#rules-for-parsing-a-legacy-colour-value>
pub(crate) fn parse_legacy_color(input: &str) -> Option<Rgba> {
    let input = input.trim_matches(swb_dom::is_html_whitespace);
    if input.is_empty() || input.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some(c) = named_color(input) {
        return Some(c);
    }
    let chars: Vec<char> = input.chars().collect();
    if chars.len() == 4
        && chars[0] == '#'
        && chars[1..].iter().all(char::is_ascii_hexdigit)
        && let Some(c) = parse_hex(&input[1..])
    {
        return Some(c);
    }
    // Replace code points above U+FFFF with "00", truncate to 128 code
    // points, drop a leading '#', replace non-hex digits with '0'.
    let mut s: Vec<u8> = Vec::with_capacity(chars.len());
    for c in chars {
        if u32::from(c) > 0xFFFF {
            s.extend_from_slice(b"00");
        } else if c.is_ascii_hexdigit() {
            s.push(c as u8);
        } else {
            s.push(b'0');
        }
    }
    s.truncate(128);
    if input.starts_with('#') && !s.is_empty() {
        s.remove(0);
    }
    while s.is_empty() || !s.len().is_multiple_of(3) {
        s.push(b'0');
    }
    let len = s.len() / 3;
    let mut parts: Vec<&[u8]> = s.chunks(len).collect();
    if len > 8 {
        for part in &mut parts {
            *part = &part[len - 8..];
        }
    }
    while parts[0].len() > 2 && parts.iter().all(|p| p[0] == b'0') {
        for part in &mut parts {
            *part = &part[1..];
        }
    }
    let channel = |part: &[u8]| -> Option<u8> {
        let text = std::str::from_utf8(&part[..part.len().min(2)]).ok()?;
        u8::from_str_radix(text, 16).ok()
    };
    Some(Rgba::rgb(
        channel(parts[0])?,
        channel(parts[1])?,
        channel(parts[2])?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::test_util::parse_all;

    fn c(css: &str) -> Option<Color> {
        parse_all(css, parse_color).ok()
    }

    #[allow(clippy::unnecessary_wraps)] // Matches the result type of `c()`.
    fn rgba(r: u8, g: u8, b: u8, a: u8) -> Option<Color> {
        Some(Color::Rgba(Rgba::new(r, g, b, a)))
    }

    #[test]
    fn hex_and_keywords() {
        let cases: &[(&str, Option<Color>)] = &[
            ("#f00", rgba(255, 0, 0, 255)),
            ("#F008", rgba(255, 0, 0, 0x88)),
            ("#ff6600", rgba(255, 0x66, 0, 255)),
            ("#11223344", rgba(0x11, 0x22, 0x33, 0x44)),
            ("#12345", None),
            ("#ggg", None),
            ("red", rgba(255, 0, 0, 255)),
            ("RebeccaPurple", rgba(0x66, 0x33, 0x99, 255)),
            ("transparent", rgba(0, 0, 0, 0)),
            ("currentColor", Some(Color::CurrentColor)),
            ("LinkText", rgba(0, 0, 0xEE, 255)),
            ("ThreeDFace", rgba(0xEF, 0xEF, 0xEF, 255)),
            ("WindowText", rgba(0, 0, 0, 255)),
            ("-webkit-link", rgba(0, 0, 0xEE, 255)),
            ("notacolor", None),
            ("10px", None),
        ];
        for (css, expected) in cases {
            assert_eq!(c(css), *expected, "{css}");
        }
    }

    #[test]
    fn rgb_and_hsl() {
        let cases: &[(&str, Option<Color>)] = &[
            ("rgb(255, 0, 0)", rgba(255, 0, 0, 255)),
            ("rgba(255, 0, 0, 0.5)", rgba(255, 0, 0, 128)),
            ("rgb(100%, 50%, 0%)", rgba(255, 128, 0, 255)),
            ("rgb(255 0 0 / 50%)", rgba(255, 0, 0, 128)),
            ("rgb(100% 0 0)", rgba(255, 0, 0, 255)),
            ("rgba(0 0 0 / 0.1)", rgba(0, 0, 0, 26)),
            ("rgb(300, -10, 0)", rgba(255, 0, 0, 255)),
            ("rgb(1.5, 2, 3)", rgba(2, 2, 3, 255)),
            ("rgb(255, 0%, 0)", None),
            ("rgb(255, 0 0)", None),
            ("rgb(255 0)", None),
            ("rgb(none, 0, 0)", None),
            ("hsl(0, 100%, 50%)", rgba(255, 0, 0, 255)),
            ("hsl(120deg 100% 25%)", rgba(0, 128, 0, 255)),
            ("hsla(240, 100%, 50%, 0.5)", rgba(0, 0, 255, 128)),
            ("hsl(0.5turn 100 50 / 1)", rgba(0, 255, 255, 255)),
            ("hsl(0, 100, 50)", None),
            ("hwb(0 0% 0%)", rgba(255, 0, 0, 255)),
            ("hwb(0 50% 50%)", rgba(128, 128, 128, 255)),
            ("light-dark(white, black)", rgba(255, 255, 255, 255)),
        ];
        for (css, expected) in cases {
            assert_eq!(c(css), *expected, "{css}");
        }
    }

    /// The computed text of a color, as `getComputedStyle` shows it.
    fn text(css: &str) -> Option<String> {
        c(css).map(|color| color.resolved_text(Rgba::BLACK))
    }

    /// The values are those that Chromium 148 gave (`css-videojs-2b.json`).
    #[test]
    fn wide_colors_keep_their_space() {
        let cases: &[(&str, Option<&str>)] = &[
            (
                "oklch(0.628 0.2577 29.23)",
                Some("oklch(0.628 0.2577 29.23)"),
            ),
            (
                "oklch(62.8% 0.2577 29.23)",
                Some("oklch(0.628 0.2577 29.23)"),
            ),
            ("oklch(0.5 none 30)", Some("oklch(0.5 none 30)")),
            ("oklch(none none none)", Some("oklch(none none none)")),
            ("oklch(0.5 0.1 30 / none)", Some("oklch(0.5 0.1 30 / none)")),
            ("oklch(0.5 0.1 30 / 50%)", Some("oklch(0.5 0.1 30 / 0.5)")),
            ("oklch(0.5 0.1 30 / 2)", Some("oklch(0.5 0.1 30)")),
            ("oklch(0.5 0.1 30 / -1)", Some("oklch(0.5 0.1 30 / 0)")),
            ("oklch(2 0.1 30)", Some("oklch(1 0.1 30)")),
            ("oklch(-1 0.1 30)", Some("oklch(0 0.1 30)")),
            ("oklch(0.5 -0.1 30)", Some("oklch(0.5 0 30)")),
            ("oklch(0.5 0.1 390)", Some("oklch(0.5 0.1 30)")),
            ("oklch(0.5 0.1 -30)", Some("oklch(0.5 0.1 330)")),
            ("oklch(0.5 0.1 0.5turn)", Some("oklch(0.5 0.1 180)")),
            ("oklch(50% 50% 30)", Some("oklch(0.5 0.2 30)")),
            ("oklch(0.5 0.00001 30)", Some("oklch(0.5 0.00001 30)")),
            ("oklch(1e-7 0 0)", Some("oklch(1.00000e-7 0 0)")),
            ("oklch(0.5, 0.1, 30)", None),
            ("oklch(0.5 0.1)", None),
            ("oklab(0.5 50% -50%)", Some("oklab(0.5 0.2 -0.2)")),
            ("oklab(2 0 0)", Some("oklab(1 0 0)")),
            ("lab(50% 40 30)", Some("lab(50 40 30)")),
            ("lab(50 100% -100%)", Some("lab(50 125 -125)")),
            ("lab(120 0 0)", Some("lab(100 0 0)")),
            ("lab(50 none 30 / 0.3)", Some("lab(50 none 30 / 0.3)")),
            ("lch(50% 100% 30)", Some("lch(50 150 30)")),
            ("lch(120 200 380)", Some("lch(100 200 20)")),
            ("color(srgb 2 -1 0.5)", Some("color(srgb 2 -1 0.5)")),
            ("color(srgb 50% 0% 100%)", Some("color(srgb 0.5 0 1)")),
            ("color(xyz 0.5 0.5 0.5)", Some("color(xyz-d65 0.5 0.5 0.5)")),
            ("color(srgb none 0 0)", Some("color(srgb none 0 0)")),
            (
                "color(display-p3 1 0 0 / 50%)",
                Some("color(display-p3 1 0 0 / 0.5)"),
            ),
            ("color(rec2020 1 0 0)", Some("color(rec2020 1 0 0)")),
            ("color(foo 1 0 0)", None),
            ("color(srgb 1 0)", None),
            (
                "color(srgb 1234567 0 0)",
                Some("color(srgb 1.23457e+6 0 0)"),
            ),
            ("rgb(none 0 0)", Some("color(srgb none 0 0)")),
            ("hsl(400 none 150% / 0.5)", Some("hsl(40 none 150% / 0.5)")),
            ("hwb(none 80% 80%)", Some("hwb(none 80% 80%)")),
        ];
        for (css, expected) in cases {
            assert_eq!(text(css).as_deref(), *expected, "{css}");
        }
    }

    #[test]
    fn wide_colors_paint_clipped_to_srgb() {
        let paint = |css: &str| c(css).map(|color| color.resolve(Rgba::BLACK));
        assert_eq!(
            paint("color(srgb 0.5 0.5 0.5)"),
            Some(Rgba::rgb(128, 128, 128))
        );
        assert_eq!(paint("color(srgb 2 -1 0.5)"), Some(Rgba::rgb(255, 0, 128)));
        assert_eq!(paint("color(display-p3 1 0 0)"), Some(Rgba::rgb(255, 0, 0)));
        assert_eq!(paint("oklch(0.5 0.1 120)"), Some(Rgba::rgb(92, 107, 33)));
        assert_eq!(paint("lab(50% 20 30)"), Some(Rgba::rgb(161, 105, 69)));
        assert_eq!(paint("oklab(0.7 -0.1 0.1 / 0.5)").map(|c| c.a), Some(128));
    }

    #[test]
    fn mixes_of_wide_colors_use_their_coordinates() {
        // The mix of two `oklch()` colors in `oklab` has the average of
        // their rectangular coordinates, not of 8-bit sRGB ones.
        assert_eq!(
            text("color-mix(in oklab, oklch(0.5 0.1 30 / 0.5), oklch(0.7 0.1 50 / 0.5))")
                .as_deref(),
            Some("oklab(0.6 0.0754407 0.0633022 / 0.5)")
        );
        // A missing chroma takes the other color's; the hue stays.
        assert_eq!(
            text("color-mix(in oklch, oklch(0.5 none 30), oklch(0.7 0.1 50))").as_deref(),
            Some("oklch(0.6 0.1 40)")
        );
    }

    fn close(a: Option<Color>, b: Rgba) -> bool {
        let Some(a) = a.map(|c| c.resolve(Rgba::BLACK)) else {
            return false;
        };
        let d = |x: u8, y: u8| (i16::from(x) - i16::from(y)).abs() <= 1;
        d(a.r, b.r) && d(a.g, b.g) && d(a.b, b.b) && d(a.a, b.a)
    }

    #[test]
    fn lab_and_friends() {
        // sRGB red in CSS Lab (D50) and LCH, from CSS Color 4.
        assert!(close(c("lab(54.29 80.82 69.91)"), Rgba::rgb(255, 0, 0)));
        assert!(close(c("lch(54.29 106.84 40.85)"), Rgba::rgb(255, 0, 0)));
        assert!(close(c("oklab(0.628 0.225 0.126)"), Rgba::rgb(255, 0, 0)));
        assert!(close(c("oklch(62.8% 0.2577 29.23)"), Rgba::rgb(255, 0, 0)));
        assert!(close(c("oklch(1 0 0)"), Rgba::rgb(255, 255, 255)));
        assert!(close(c("lab(0 0 0 / 0.5)"), Rgba::new(0, 0, 0, 128)));
        assert!(close(c("color(srgb 1 0.5 0)"), Rgba::rgb(255, 128, 0)));
        assert!(close(c("color(srgb-linear 1 0 0)"), Rgba::rgb(255, 0, 0)));
        assert!(close(
            c("color(xyz 0.9505 1 1.089)"),
            Rgba::rgb(255, 255, 255)
        ));
        assert!(close(c("color(display-p3 0 0 0)"), Rgba::rgb(0, 0, 0)));
        assert_eq!(c("color(unknown 1 0 0)"), None);
    }

    #[test]
    fn color_mix() {
        assert!(close(
            c("color-mix(in srgb, red, blue)"),
            Rgba::rgb(128, 0, 128)
        ));
        assert!(close(
            c("color-mix(in srgb, red 25%, blue)"),
            Rgba::rgb(64, 0, 191)
        ));
        assert!(close(
            c("color-mix(in srgb, white 50%, transparent)"),
            Rgba::new(255, 255, 255, 128)
        ));
        assert!(close(
            c("color-mix(in srgb, red 20%, blue 20%)"),
            Rgba::new(128, 0, 128, 102)
        ));
        assert!(c("color-mix(in oklab, red, blue)").is_some());
        assert!(c("color-mix(in oklch longer hue, red, blue)").is_some());
        assert_eq!(c("color-mix(in srgb red, blue)"), None);
        assert_eq!(c("color-mix(in srgb, red, blue, green)"), None);
        assert_eq!(c("color-mix(in srgb, red -10%, blue)"), None);
        assert_eq!(c("color-mix(in srgb shorter hue, red, blue)"), None);
        assert_eq!(c("color-mix(in srgb, red 0%, blue 0%)"), None);
        assert_eq!(c("color-mix(in nope, red, blue)"), None);
    }

    #[test]
    fn color_mix_accepts_calc_percentages() {
        let purple = Rgba::rgb(128, 0, 128);
        assert!(close(c("color-mix(in srgb, red calc(50%), blue)"), purple));
        assert!(close(
            c("color-mix(in srgb, calc(20% + 30%) red, blue)"),
            purple
        ));
        // Clamped to 100%, as Chromium does for `calc(infinity * 1%)`.
        assert!(close(
            c("color-mix(in srgb, red calc(infinity * 1%), blue)"),
            Rgba::rgb(255, 0, 0)
        ));
        assert!(close(
            c("color-mix(in srgb, red calc(-20%), blue)"),
            Rgba::rgb(0, 0, 255)
        ));
        // A number or a length is not a percentage.
        assert_eq!(c("color-mix(in srgb, red calc(50), blue)"), None);
        assert_eq!(c("color-mix(in srgb, red calc(5px), blue)"), None);
    }

    #[test]
    fn color_mix_with_currentcolor_resolves_per_element() {
        let css = "color-mix(in srgb, currentcolor 50%, transparent)";
        let used = |current| c(css).map(|color| color.resolve(current));
        assert_eq!(used(Rgba::rgb(255, 0, 0)), Some(Rgba::new(255, 0, 0, 128)));
        assert_eq!(used(Rgba::rgb(0, 0, 255)), Some(Rgba::new(0, 0, 255, 128)));
        let color = c(css).expect("parses");
        assert_eq!(
            color.computed_text(),
            "color-mix(in srgb, currentcolor, rgba(0, 0, 0, 0))"
        );
        assert_eq!(
            color.resolved_text(Rgba::rgb(0, 128, 0)),
            "color(srgb 0 0.501961 0 / 0.5)"
        );
        // A mix inside a mix.
        let Some(Color::Special(id)) =
            c("color-mix(in srgb, color-mix(in srgb, currentcolor, red), blue)")
        else {
            panic!("a mix that waits");
        };
        assert!(id.waits());
        assert_eq!(
            Color::Special(id).resolved_text(Rgba::rgb(0, 255, 0)),
            "color(srgb 0.25 0.25 0.5)"
        );
    }

    /// Each level that parsed or wrote the levels below it more than once would take minutes here.
    #[test]
    fn deep_colors_that_wait_are_parsed_once() {
        let nested = |open: &str, close: &str| {
            let css = format!("{}currentcolor{}", open.repeat(30), close.repeat(30));
            c(&css);
        };
        nested("rgb(from ", " r g b)");
        nested("contrast-color(", ")");
        nested("color-mix(in srgb, red, ", ")");
        nested(
            "color-mix(in srgb, red, rgb(from light-dark(red, ",
            ") r g b))",
        );
    }

    /// Such a color is evaluated for each element: a long one is none.
    #[test]
    fn long_colors_that_wait_are_invalid() {
        let long = |n| {
            c(&format!(
                "rgb(from currentcolor calc(r{}) g b)",
                " + 1".repeat(n)
            ))
        };
        assert!(long(10).is_some());
        assert!(long(10_000).is_none());
    }

    #[test]
    fn legacy_colors() {
        let cases: &[(&str, Option<Rgba>)] = &[
            ("#ff6600", Some(Rgba::rgb(255, 0x66, 0))),
            ("#f6f6ef", Some(Rgba::rgb(0xf6, 0xf6, 0xef))),
            ("ff6600", Some(Rgba::rgb(255, 0x66, 0))),
            ("#fff", Some(Rgba::rgb(255, 255, 255))),
            ("red", Some(Rgba::rgb(255, 0, 0))),
            (" Blue ", Some(Rgba::rgb(0, 0, 255))),
            ("transparent", None),
            ("", None),
            ("chucknorris", Some(Rgba::rgb(0xc0, 0, 0))),
            ("#abcd", Some(Rgba::rgb(0xab, 0xcd, 0))),
            ("#1234567890", Some(Rgba::rgb(0x12, 0x56, 0x90))),
        ];
        for (input, expected) in cases {
            assert_eq!(parse_legacy_color(input), *expected, "{input}");
        }
    }
}
