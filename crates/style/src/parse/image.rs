//! `<image>` values: `url()`, linear gradients and `image-set()`.
//!
//! <https://www.w3.org/TR/css-images-4/>
//!
//! Supported: `url()`, `linear-gradient()`, `repeating-linear-gradient()`
//! and their legacy `-webkit-` forms, `radial-gradient()` and
//! `repeating-radial-gradient()`, `conic-gradient()` and
//! `repeating-conic-gradient()`, and `image-set()` /
//! `-webkit-image-set()` (the 1x candidate is chosen). Other gradients
//! (`-webkit-radial-gradient()`, `-webkit-gradient()`) and image
//! functions (`cross-fade()`, `element()`, `paint()`) parse as valid values
//! but produce no image.
//!
//! A gradient with a single color stop is valid (CSS Images 4; measured in
//! Chromium 148: it paints that color, also when repeating).

use std::sync::Arc;

use swb_css::{ComponentValue, ParseError, Parser};

use super::color::{parse_color, parse_space};
use super::length::{LengthOptions, parse_length_percentage};
use super::math::{CalcKind, parse_angle_math};
use super::{ParseResult, ParserContext, parse_angle};
use crate::properties::longhand::parse_position;
use crate::properties::specified::SpecifiedPosition;
use crate::values::{
    Color, ConicGradient, ConicItem, ConicPosition, GradientDirection, GradientItem, Image,
    Interpolation, LengthContext, LinearGradient, RadialExtent, RadialGradient, RadialShape,
    RadialSize, SpecifiedLengthPercentage,
};

/// A specified `<image>`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecifiedImage {
    /// An absolute (resolved) URL.
    Url(Arc<str>),
    /// A linear gradient.
    LinearGradient(Box<SpecifiedLinearGradient>),
    /// A radial gradient.
    RadialGradient(Box<SpecifiedRadialGradient>),
    /// A conic gradient.
    ConicGradient(Box<SpecifiedConicGradient>),
}

/// A specified conic gradient. Its angles and stop positions do not depend
/// on the element (percentages are of a turn).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecifiedConicGradient {
    from_deg: f32,
    position: Option<(SpecifiedPosition, SpecifiedPosition)>,
    interpolation: Option<Interpolation>,
    items: Vec<SpecifiedItem<ConicPosition>>,
    repeating: bool,
}

/// The specified size of a radial gradient.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecifiedRadialSize {
    /// A keyword.
    Extent(RadialExtent),
    /// The radius of a circle.
    Radius(SpecifiedLengthPercentage),
    /// The two radii of an ellipse.
    Radii(SpecifiedLengthPercentage, SpecifiedLengthPercentage),
}

/// One item of a specified color stop list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpecifiedItem<P = SpecifiedLengthPercentage> {
    /// A color stop with an optional position.
    Stop(Color, Option<P>),
    /// A transition hint.
    Hint(P),
}

/// A specified radial gradient.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecifiedRadialGradient {
    shape: Option<RadialShape>,
    size: Option<SpecifiedRadialSize>,
    position: Option<(SpecifiedPosition, SpecifiedPosition)>,
    interpolation: Option<Interpolation>,
    items: Vec<SpecifiedItem>,
    repeating: bool,
}

/// A specified linear gradient.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecifiedLinearGradient {
    /// The direction of the gradient line.
    pub(crate) direction: GradientDirection,
    /// True for the `-webkit-` syntax.
    pub(crate) prefixed: bool,
    /// The color space of `in <color space>`.
    pub(crate) interpolation: Option<Interpolation>,
    /// The color stops and their optional positions.
    pub(crate) stops: Vec<(Color, Option<SpecifiedLengthPercentage>)>,
    /// The transition hints, each with the index of the stop before it.
    pub(crate) hints: Vec<(usize, SpecifiedLengthPercentage)>,
    /// True for `repeating-linear-gradient()`.
    pub(crate) repeating: bool,
}

impl SpecifiedImage {
    /// Computes the image.
    pub(crate) fn compute(&self, ctx: &LengthContext) -> Image {
        match self {
            SpecifiedImage::Url(url) => Image::Url(Arc::clone(url)),
            SpecifiedImage::LinearGradient(g) => Image::LinearGradient(Arc::new(LinearGradient {
                direction: g.direction,
                prefixed: g.prefixed,
                interpolation: Interpolation::computed(
                    g.interpolation,
                    g.stops.iter().map(|(color, _)| *color),
                ),
                stops: g
                    .stops
                    .iter()
                    .map(|(color, pos)| (*color, pos.as_ref().map(|p| p.compute(ctx))))
                    .collect(),
                hints: g.hints.iter().map(|(i, p)| (*i, p.compute(ctx))).collect(),
                repeating: g.repeating,
            })),
            SpecifiedImage::RadialGradient(g) => g.compute(ctx),
            SpecifiedImage::ConicGradient(g) => g.compute(ctx),
        }
    }
}

impl SpecifiedRadialGradient {
    fn compute(&self, ctx: &LengthContext) -> Image {
        let lp = |v: &SpecifiedLengthPercentage| v.compute(ctx);
        let size = self.size.as_ref().map(|size| match size {
            SpecifiedRadialSize::Extent(e) => RadialSize::Extent(*e),
            SpecifiedRadialSize::Radius(r) => RadialSize::Radius(lp(r)),
            SpecifiedRadialSize::Radii(x, y) => RadialSize::Radii(lp(x), lp(y)),
        });
        let position = self
            .position
            .as_ref()
            .map(|(x, y)| [x.compute_lengths(ctx), y.compute_lengths(ctx)]);
        let items = self
            .items
            .iter()
            .map(|item| match item {
                SpecifiedItem::Stop(color, position) => {
                    GradientItem::Stop(*color, position.as_ref().map(lp))
                }
                SpecifiedItem::Hint(position) => GradientItem::Hint(lp(position)),
            })
            .collect();
        Image::RadialGradient(Arc::new(RadialGradient {
            shape: self.shape,
            size,
            position,
            interpolation: Interpolation::computed(self.interpolation, colors(&self.items)),
            items,
            repeating: self.repeating,
        }))
    }
}

impl SpecifiedConicGradient {
    fn compute(&self, ctx: &LengthContext) -> Image {
        let position = self
            .position
            .as_ref()
            .map(|(x, y)| [x.compute_lengths(ctx), y.compute_lengths(ctx)]);
        let items = self
            .items
            .iter()
            .map(|item| match item {
                SpecifiedItem::Stop(color, position) => ConicItem::Stop(*color, *position),
                SpecifiedItem::Hint(position) => ConicItem::Hint(*position),
            })
            .collect();
        Image::ConicGradient(Arc::new(ConicGradient {
            from_deg: self.from_deg,
            position,
            interpolation: Interpolation::computed(self.interpolation, colors(&self.items)),
            items,
            repeating: self.repeating,
        }))
    }
}

/// The colors of the stops of `items`.
fn colors<P>(items: &[SpecifiedItem<P>]) -> impl Iterator<Item = Color> {
    items.iter().filter_map(|item| match item {
        SpecifiedItem::Stop(color, _) => Some(*color),
        SpecifiedItem::Hint(_) => None,
    })
}

/// Consumes an `<image>`. Returns `Ok(None)` for valid images that swb
/// cannot render (see the module documentation).
pub(crate) fn parse_image(
    p: &mut Parser<'_>,
    cx: &ParserContext,
) -> ParseResult<Option<SpecifiedImage>> {
    if let Ok(url) = p.expect_url() {
        // An empty URL is an invalid resource, not the base URL.
        // <https://www.w3.org/TR/css-values-4/#urls>
        if url.trim().is_empty() {
            return Ok(None);
        }
        return Ok(Some(SpecifiedImage::Url(cx.resolve_url(url))));
    }
    p.try_parse(|p| {
        let (name, mut args) = p.expect_function()?;
        let lower = name.to_ascii_lowercase();
        let repeating = lower.contains("repeating");
        match lower.as_str() {
            "linear-gradient" | "repeating-linear-gradient" => args
                .parse_entirely(|a| parse_linear_gradient(a, repeating, false))
                .map(|g| Some(SpecifiedImage::LinearGradient(Box::new(g)))),
            "-webkit-linear-gradient" | "-webkit-repeating-linear-gradient" => args
                .parse_entirely(|a| parse_linear_gradient(a, repeating, true))
                .map(|g| Some(SpecifiedImage::LinearGradient(Box::new(g)))),
            "image-set" | "-webkit-image-set" => parse_image_set(&mut args, cx),
            "radial-gradient" | "repeating-radial-gradient" => args
                .parse_entirely(|a| parse_radial_gradient(a, repeating))
                .map(|g| Some(SpecifiedImage::RadialGradient(Box::new(g)))),
            "conic-gradient" | "repeating-conic-gradient" => args
                .parse_entirely(|a| parse_conic_gradient(a, repeating))
                .map(|g| Some(SpecifiedImage::ConicGradient(Box::new(g)))),
            "-webkit-radial-gradient"
            | "-webkit-repeating-radial-gradient"
            | "-webkit-gradient"
            | "cross-fade"
            | "-webkit-cross-fade"
            | "element"
            | "-moz-element"
            | "paint" => Ok(None),
            _ => Err(ParseError::Unexpected),
        }
    })
}

/// Parses the arguments of a linear gradient.
/// <https://www.w3.org/TR/css-images-4/#linear-gradients>
///
/// `legacy` selects the `-webkit-` syntax: a bare side means where the
/// gradient starts (`top` is `to bottom`), and angles are measured
/// counter-clockwise from the right.
fn parse_linear_gradient(
    p: &mut Parser<'_>,
    repeating: bool,
    legacy: bool,
) -> ParseResult<SpecifiedLinearGradient> {
    let (direction, interpolation) = parse_header(p, |p| {
        p.try_parse(|p| {
            if let Ok(angle) = parse_angle(p, true) {
                return Ok(GradientDirection::Angle(angle));
            }
            if !legacy {
                p.expect_ident_matching("to")?;
            }
            side(p)
        })
    });
    let direction = direction.unwrap_or(if legacy {
        GradientDirection::Side { x: 0, y: -1 }
    } else {
        GradientDirection::DOWN
    });
    let mut stops = Vec::new();
    let mut hints = Vec::new();
    for item in parse_color_stop_list(p)? {
        match item {
            SpecifiedItem::Stop(color, position) => stops.push((color, position)),
            // A hint follows a stop (the list parser).
            SpecifiedItem::Hint(position) => {
                hints.push((stops.len().saturating_sub(1), position));
            }
        }
    }
    Ok(SpecifiedLinearGradient {
        direction,
        prefixed: legacy,
        // Chrome reads it in the `-webkit-` syntax and ignores it.
        interpolation: interpolation.filter(|_| !legacy),
        stops,
        hints,
        repeating,
    })
}

/// The part of a gradient before the first comma: what `parse` reads, and a color interpolation
/// method (`in <color space>`) before or after it. Nothing is consumed if there is neither.
fn parse_header<T>(
    p: &mut Parser<'_>,
    parse: impl Fn(&mut Parser<'_>) -> ParseResult<T>,
) -> (Option<T>, Option<Interpolation>) {
    let method = |p: &mut Parser<'_>| {
        p.try_parse(|p| {
            p.expect_ident_matching("in")?;
            let (space, hue) = parse_space(p)?;
            Ok::<_, ParseError>(Interpolation { space, hue })
        })
        .ok()
    };
    p.try_parse(|p| {
        let before = method(p);
        let header = parse(p).ok();
        let interpolation = before.or_else(|| method(p));
        if header.is_none() && interpolation.is_none() {
            return Err(ParseError::Unexpected);
        }
        p.expect_comma()?;
        Ok((header, interpolation))
    })
    .unwrap_or((None, None))
}

/// The color interpolation method that the arguments `args` of the gradient function `name` (lower case)
/// give, and the one that they would have without it; `None` if they give none or are not valid.
pub(crate) fn written_method(
    name: &str,
    args: &[ComponentValue],
) -> Option<(Interpolation, Interpolation)> {
    let mut p = Parser::new(args);
    if name.ends_with("linear-gradient") {
        let prefixed = name.starts_with("-webkit-");
        let g = parse_linear_gradient(&mut p, false, prefixed).ok()?;
        let colors = g.stops.iter().map(|(color, _)| *color);
        Some((g.interpolation?, Interpolation::default_of(colors)))
    } else if name.ends_with("radial-gradient") {
        let g = parse_radial_gradient(&mut p, false).ok()?;
        Some((
            g.interpolation?,
            Interpolation::default_of(colors(&g.items)),
        ))
    } else {
        let g = parse_conic_gradient(&mut p, false).ok()?;
        Some((
            g.interpolation?,
            Interpolation::default_of(colors(&g.items)),
        ))
    }
}

/// `<color-stop-list>`: color stops with up to two positions each, and
/// transition hints between two stops (never first, last or two in a row).
/// A stop with two positions is two items. At least one stop is required
/// (CSS Images 4; Chromium accepts a single stop).
/// <https://www.w3.org/TR/css-images-4/#color-stop-syntax>
fn parse_color_stop_list(p: &mut Parser<'_>) -> ParseResult<Vec<SpecifiedItem>> {
    parse_stop_list(p, |p| {
        parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE)
    })
}

/// A color stop list whose positions `position` parses.
fn parse_stop_list<P: Clone>(
    p: &mut Parser<'_>,
    position: fn(&mut Parser<'_>) -> ParseResult<P>,
) -> ParseResult<Vec<SpecifiedItem<P>>> {
    enum Entry<P> {
        Hint(P),
        Stop(Color, Vec<P>),
    }
    let entries = p.parse_comma_separated(|item| {
        // A transition hint: a lone position.
        if let Ok(hint) = item.parse_entirely(position) {
            return Ok(Entry::Hint(hint));
        }
        // `<color> <position>{0,2}`.
        let color = parse_color(item)?;
        let mut positions = Vec::new();
        while positions.len() < 2 {
            match position(item) {
                Ok(p) => positions.push(p),
                Err(_) => break,
            }
        }
        Ok(Entry::Stop(color, positions))
    })?;
    let mut items = Vec::new();
    let mut previous_was_stop = false;
    for entry in entries {
        match entry {
            Entry::Hint(position) => {
                if !previous_was_stop {
                    return Err(ParseError::Invalid);
                }
                items.push(SpecifiedItem::Hint(position));
                previous_was_stop = false;
            }
            Entry::Stop(color, positions) => {
                if positions.is_empty() {
                    items.push(SpecifiedItem::Stop(color, None));
                }
                for position in positions {
                    items.push(SpecifiedItem::Stop(color, Some(position)));
                }
                previous_was_stop = true;
            }
        }
    }
    if !previous_was_stop {
        return Err(ParseError::Invalid);
    }
    Ok(items)
}

/// The arguments of a conic gradient:
/// `[ from <angle> ]? [ at <position> ]?, <angular-color-stop-list>`, with a
/// color interpolation method (`in <color space>`) before or after the first two.
/// <https://www.w3.org/TR/css-images-4/#conic-gradients>
fn parse_conic_gradient(
    p: &mut Parser<'_>,
    repeating: bool,
) -> ParseResult<SpecifiedConicGradient> {
    let (header, interpolation) = parse_header(p, |p| {
        let from = p
            .try_parse(|p| {
                p.expect_ident_matching("from")?;
                parse_angle(p, true)
            })
            .ok();
        let position = parse_center(p);
        if from.is_none() && position.is_none() {
            return Err(ParseError::Unexpected);
        }
        Ok((from, position))
    });
    let (from, position) = header.unwrap_or((None, None));
    let items = parse_stop_list(p, parse_conic_position)?;
    Ok(SpecifiedConicGradient {
        from_deg: from.unwrap_or(0.0),
        position,
        interpolation,
        items,
        repeating,
    })
}

/// `at <position>`.
fn parse_center(p: &mut Parser<'_>) -> Option<(SpecifiedPosition, SpecifiedPosition)> {
    p.try_parse(|p| {
        p.expect_ident_matching("at")?;
        parse_position(p)
    })
    .ok()
}

/// `<angle-percentage>` (or zero) of a conic stop or hint.
fn parse_conic_position(p: &mut Parser<'_>) -> ParseResult<ConicPosition> {
    if let Ok(angle) = parse_angle(p, true) {
        return Ok(ConicPosition::Degrees(angle));
    }
    p.try_parse(|p| {
        if p.peek().and_then(ComponentValue::as_function).is_none() {
            return match p.next() {
                Some(ComponentValue::Percentage(n)) => Ok(ConicPosition::Percent(n.value / 100.0)),
                _ => Err(ParseError::Unexpected),
            };
        }
        match parse_angle_math(p)? {
            (degrees, CalcKind::Percentage) => {
                let turn = degrees as f32 / 360.0;
                Ok(ConicPosition::Percent(if turn.is_finite() {
                    turn
                } else {
                    0.0
                }))
            }
            // A sum of an angle and a percentage is invalid (Chromium 148,
            // measured, case `cgs-computed-style` of `css-conic-gradient-style.json`).
            _ => Err(ParseError::Invalid),
        }
    })
}

/// The arguments of a radial gradient:
/// `[ <ending-shape> || <size> ]? [ at <position> ]?, <color-stop-list>`, with a color
/// interpolation method before or after the first three.
/// <https://www.w3.org/TR/css-images-3/#radial-gradients>
fn parse_radial_gradient(
    p: &mut Parser<'_>,
    repeating: bool,
) -> ParseResult<SpecifiedRadialGradient> {
    let (header, interpolation) = parse_header(p, parse_radial_header);
    let (shape, size, position) = header.unwrap_or((None, None, None));
    let items = parse_color_stop_list(p)?;
    Ok(SpecifiedRadialGradient {
        shape,
        size,
        position,
        interpolation,
        items,
        repeating,
    })
}

type RadialHeader = (
    Option<RadialShape>,
    Option<SpecifiedRadialSize>,
    Option<(SpecifiedPosition, SpecifiedPosition)>,
);

/// The shape, the size and the position of a radial gradient. Fails if there is
/// none; at least one of the shape, the size and the position is present.
fn parse_radial_header(p: &mut Parser<'_>) -> ParseResult<RadialHeader> {
    let mut shape = None;
    let mut size = None;
    for _ in 0..2 {
        if shape.is_none()
            && let Ok(s) = p.expect_one_of(&[
                ("circle", RadialShape::Circle),
                ("ellipse", RadialShape::Ellipse),
            ])
        {
            shape = Some(s);
        } else if size.is_none()
            && let Ok(s) = p.try_parse(parse_radial_size)
        {
            size = Some(s);
        } else {
            break;
        }
    }
    // A circle has a radius, not two radii; an ellipse two, not a radius.
    match (shape, &size) {
        (Some(RadialShape::Circle), Some(SpecifiedRadialSize::Radii(..)))
        | (Some(RadialShape::Ellipse), Some(SpecifiedRadialSize::Radius(_))) => {
            return Err(ParseError::Invalid);
        }
        _ => {}
    }
    let position = parse_center(p);
    if shape.is_none() && size.is_none() && position.is_none() {
        return Err(ParseError::Unexpected);
    }
    Ok((shape, size, position))
}

/// `<size>` of a radial gradient: an extent keyword, a length (a circle) or
/// two non-negative length-percentages (an ellipse).
fn parse_radial_size(p: &mut Parser<'_>) -> ParseResult<SpecifiedRadialSize> {
    if let Ok(extent) = p.expect_one_of(&[
        ("closest-side", RadialExtent::ClosestSide),
        ("closest-corner", RadialExtent::ClosestCorner),
        ("farthest-side", RadialExtent::FarthestSide),
        ("farthest-corner", RadialExtent::FarthestCorner),
    ]) {
        return Ok(SpecifiedRadialSize::Extent(extent));
    }
    let first = parse_length_percentage(p, LengthOptions::NON_NEGATIVE)?;
    if let Ok(second) = parse_length_percentage(p, LengthOptions::NON_NEGATIVE) {
        return Ok(SpecifiedRadialSize::Radii(first, second));
    }
    // One value is a circle's radius: a length, not a percentage.
    match first {
        SpecifiedLengthPercentage::Percentage(_) => Err(ParseError::Invalid),
        _ => Ok(SpecifiedRadialSize::Radius(first)),
    }
}

/// `<side-or-corner>`: one or two of `left`/`right` and `top`/`bottom`.
fn side(p: &mut Parser<'_>) -> ParseResult<GradientDirection> {
    let sides = [
        ("top", (0, -1)),
        ("right", (1, 0)),
        ("bottom", (0, 1)),
        ("left", (-1, 0)),
    ];
    let first: (i8, i8) = p.expect_one_of(&sides)?;
    let second = p.expect_one_of(&sides).unwrap_or((0, 0));
    if second != (0, 0) && (first.0 == 0) == (second.0 == 0) {
        return Err(ParseError::Invalid);
    }
    Ok(GradientDirection::Side {
        x: first.0 + second.0,
        y: first.1 + second.1,
    })
}

/// `image-set()`: chooses the candidate with resolution 1x (or the lowest
/// resolution if there is none).
/// <https://www.w3.org/TR/css-images-4/#image-set-notation>
fn parse_image_set(
    args: &mut Parser<'_>,
    cx: &ParserContext,
) -> ParseResult<Option<SpecifiedImage>> {
    let options = args.parse_comma_separated(|p| {
        let image = if let Ok(s) = p.expect_string() {
            Some(SpecifiedImage::Url(cx.resolve_url(s)))
        } else {
            parse_image(p, cx)?
        };
        let mut resolution = 1.0;
        for _ in 0..2 {
            if let Ok(r) = p.try_parse(parse_resolution) {
                resolution = r;
            } else if p.expect_function_matching("type").is_err() {
                break;
            }
        }
        Ok::<_, ParseError>((image, resolution))
    })?;
    let best = options
        .into_iter()
        .min_by(|a, b| {
            let key = |r: f32| (r - 1.0).abs() + if r < 1.0 { 0.5 } else { 0.0 };
            key(a.1).total_cmp(&key(b.1))
        })
        .ok_or(ParseError::Invalid)?;
    Ok(best.0)
}

/// `<resolution>` in dppx.
fn parse_resolution(p: &mut Parser<'_>) -> ParseResult<f32> {
    let (value, unit) = p.expect_dimension()?;
    let dppx = match unit.to_ascii_lowercase().as_str() {
        "x" | "dppx" => value,
        "dpi" => value / 96.0,
        "dpcm" => value * 2.54 / 96.0,
        _ => return Err(ParseError::Unexpected),
    };
    if dppx > 0.0 {
        Ok(dppx)
    } else {
        Err(ParseError::Invalid)
    }
}

/// True if `value` starts an `<image>` (for the `background` shorthand,
/// which must tell images from colors).
pub(crate) fn looks_like_image(value: &ComponentValue) -> bool {
    match value {
        ComponentValue::Url(_) => true,
        ComponentValue::Function(f) => {
            let name = f.name.to_ascii_lowercase();
            name == "url" || name.contains("gradient") || name.ends_with("image-set")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::test_util::parse_all;
    use crate::values::{LengthPercentage, Rgba};
    use url::Url;

    fn cx() -> ParserContext {
        let base = Url::parse("https://example.com/css/site.css").expect("valid URL");
        ParserContext::author(Some(Arc::new(base)), false)
    }

    #[allow(clippy::option_option)] // Invalid, valid without image, image.
    fn image(css: &str) -> Option<Option<Image>> {
        let cx = cx();
        parse_all(css, |p| parse_image(p, &cx))
            .ok()
            .map(|i| i.map(|i| i.compute(&LengthContext::DEFAULT)))
    }

    fn gradient(css: &str) -> Arc<LinearGradient> {
        match image(css) {
            Some(Some(Image::LinearGradient(g))) => g,
            other => panic!("{css}: expected a gradient, got {other:?}"),
        }
    }

    #[test]
    fn urls() {
        assert_eq!(
            image("url(a.png)"),
            Some(Some(Image::Url("https://example.com/css/a.png".into())))
        );
        assert_eq!(
            image("url('/b.png')"),
            Some(Some(Image::Url("https://example.com/b.png".into())))
        );
        assert_eq!(image("nope"), None);
        assert_eq!(image("url('')"), Some(None));
    }

    #[test]
    fn linear_gradients() {
        let red = Color::Rgba(Rgba::rgb(255, 0, 0));
        let blue = Color::Rgba(Rgba::rgb(0, 0, 255));
        let g = gradient("linear-gradient(red, blue)");
        assert_eq!(g.angle_in(100.0, 50.0), 180.0);
        assert_eq!(g.stops, vec![(red, None), (blue, None)]);
        assert!(!g.repeating);
        assert_eq!(
            gradient("linear-gradient(to right, red, blue)").angle_in(100.0, 50.0),
            90.0
        );
        assert_eq!(
            gradient("linear-gradient(to top left, red, blue)").angle_in(50.0, 50.0),
            315.0
        );
        assert_eq!(
            gradient("linear-gradient(45deg, red, blue)").angle_in(100.0, 50.0),
            45.0
        );
        assert_eq!(
            gradient("linear-gradient(-90deg, red, blue)").angle_in(100.0, 50.0),
            270.0
        );
        let g = gradient("repeating-linear-gradient(0deg, red 10px, blue 20%)");
        assert!(g.repeating);
        assert_eq!(g.stops[0].1, Some(LengthPercentage::Px(10.0)));
        assert_eq!(g.stops[1].1, Some(LengthPercentage::Percent(0.2)));
        let g = gradient("linear-gradient(red 0 50%, blue 50% 100%)");
        assert_eq!(g.stops.len(), 4);
        let g = gradient("linear-gradient(red, 30%, blue)");
        assert_eq!(g.stops.len(), 2);
        assert_eq!(
            gradient("-webkit-linear-gradient(top, red, blue)").angle_in(100.0, 50.0),
            180.0
        );
        assert_eq!(
            gradient("-webkit-linear-gradient(left, red, blue)").angle_in(100.0, 50.0),
            90.0
        );
        assert_eq!(
            gradient("linear-gradient(transparent, transparent)")
                .stops
                .len(),
            2
        );
        // A single stop is valid (CSS Images 4), also when repeating.
        assert_eq!(gradient("linear-gradient(red)").stops, vec![(red, None)]);
        assert_eq!(
            gradient("repeating-linear-gradient(90deg, red)").stops,
            vec![(red, None)]
        );
        assert_eq!(image("linear-gradient(red,)"), None);
        assert_eq!(image("linear-gradient(to middle, red, blue)"), None);
        assert_eq!(image("linear-gradient(red, 10%, 20%, blue)"), None);
        assert_eq!(image("linear-gradient(to top bottom, red, blue)"), None);
        assert_eq!(image("linear-gradient(10px red, blue)"), None);
    }

    /// The angle toward a corner makes the line perpendicular to the other diagonal; the
    /// `-webkit-` line goes from corner to corner.
    #[test]
    fn directions_toward_corners() {
        let angle = |css: &str| gradient(css).angle_in(200.0, 100.0).round();
        assert_eq!(angle("linear-gradient(to top right, red, blue)"), 27.0);
        assert_eq!(angle("linear-gradient(to right bottom, red, blue)"), 153.0);
        assert_eq!(angle("linear-gradient(to bottom left, red, blue)"), 207.0);
        assert_eq!(angle("linear-gradient(to left top, red, blue)"), 333.0);
        assert_eq!(angle("-webkit-linear-gradient(left top, red, blue)"), 117.0);
        assert_eq!(angle("-webkit-linear-gradient(45deg, red, blue)"), 45.0);
        assert_eq!(angle("-webkit-linear-gradient(red, blue)"), 180.0);
        // An empty box has no angle, and no NaN.
        let g = gradient("linear-gradient(to top right, red, blue)");
        assert!(g.angle_in(0.0, 0.0).is_finite());
    }

    #[test]
    fn color_interpolation_methods() {
        let method = |css: &str| {
            let method = match image(css) {
                Some(Some(Image::LinearGradient(g))) => g.interpolation,
                Some(Some(Image::RadialGradient(g))) => g.interpolation,
                Some(Some(Image::ConicGradient(g))) => g.interpolation,
                _ => return "invalid".to_owned(),
            };
            method.map_or_else(|| "-".to_owned(), Interpolation::text)
        };
        for (css, text) in [
            ("linear-gradient(in oklab, red, blue)", "in oklab"),
            (
                "linear-gradient(to left IN OKLCH longer HUE, red, blue)",
                "in oklch longer hue",
            ),
            (
                "linear-gradient(in hsl shorter hue 45deg, red, blue)",
                "in hsl",
            ),
            (
                "radial-gradient(circle at top in xyz, red, blue)",
                "in xyz-d65",
            ),
            (
                "conic-gradient(in lab from 1deg at top, red, blue)",
                "in lab",
            ),
            // The defaults of the stops.
            ("linear-gradient(in srgb, red, blue)", "-"),
            ("linear-gradient(in srgb, red, lab(50 0 0))", "in srgb"),
            ("linear-gradient(in oklab, red, lab(50 0 0))", "-"),
            ("-webkit-linear-gradient(in oklab, red, blue)", "-"),
            ("linear-gradient(in lab longer hue, red, blue)", "invalid"),
            ("linear-gradient(in oklab in oklab, red, blue)", "invalid"),
            ("linear-gradient(in oklch longer, red, blue)", "invalid"),
            ("linear-gradient(in oklab)", "invalid"),
        ] {
            assert_eq!(method(css), text, "{css}");
        }
    }

    #[test]
    fn conic_gradients() {
        use crate::values::{ConicItem, ConicPosition as At};
        let conic = |css: &str| match image(css) {
            Some(Some(Image::ConicGradient(g))) => g,
            other => panic!("{css}: expected a conic gradient, got {other:?}"),
        };
        let g = conic("conic-gradient(red, blue)");
        assert_eq!((g.from_deg, g.repeating, g.items.len()), (0.0, false, 2));
        assert_eq!(g.position, None);
        let g =
            conic("repeating-conic-gradient(from 1turn at 10% 20%, red 0, 30%, blue 90deg 50%)");
        assert!(g.repeating && g.position.is_some());
        assert_eq!(g.from_deg, 360.0);
        let at: Vec<Option<At>> = g
            .items
            .iter()
            .map(|item| match item {
                ConicItem::Stop(_, at) => *at,
                ConicItem::Hint(at) => Some(*at),
            })
            .collect();
        assert_eq!(
            at,
            [
                Some(At::Degrees(0.0)),
                Some(At::Percent(0.3)),
                Some(At::Degrees(90.0)),
                Some(At::Percent(0.5))
            ]
        );
        // Math functions of angles or of percentages.
        let g = conic(
            "conic-gradient(from calc(0.5turn), red calc(10% + 5%), blue calc(2 * 45deg), red calc(2 * 90deg))",
        );
        assert_eq!(g.from_deg, 180.0);
        let at: Vec<f64> = g
            .items
            .iter()
            .filter_map(|item| match item {
                ConicItem::Stop(_, at) => at.map(At::turns),
                ConicItem::Hint(_) => None,
            })
            .collect();
        assert!((at[0] - 0.15).abs() < 1e-6, "{at:?}");
        assert!((at[1] - 0.25).abs() < 1e-6, "{at:?}");
        assert!((at[2] - 0.5).abs() < 1e-6, "{at:?}");
        for bad in [
            "conic-gradient(red 10px, blue)",
            "conic-gradient(from 10%, red, blue)",
            "conic-gradient(red, 10deg, 20deg, blue)",
            "conic-gradient(at 10px 20px from 10deg, red, blue)",
            "conic-gradient(circle, red, blue)",
            "conic-gradient(red calc(10px + 1%), blue)",
            "conic-gradient(red calc(10% + 5deg), blue)",
            "conic-gradient(from 0deg,)",
            "conic-gradient(in oklab from 10deg in oklab, red, blue)",
            "conic-gradient(from 10deg in oklab at 10px 20px, red, blue)",
        ] {
            assert_eq!(image(bad), None, "{bad}");
        }
    }

    #[test]
    fn radial_gradients() {
        let radial = |css: &str| match image(css) {
            Some(Some(Image::RadialGradient(g))) => g,
            other => panic!("{css}: expected a radial gradient, got {other:?}"),
        };
        let g = radial("radial-gradient(red, blue)");
        assert_eq!((g.shape, &g.size, &g.position), (None, &None, &None));
        assert_eq!(g.effective_shape(), RadialShape::Ellipse);
        assert_eq!(g.items.len(), 2);
        assert!(!g.repeating);
        let g = radial("repeating-radial-gradient(circle, red 10px, blue 20%)");
        assert!(g.repeating);
        assert_eq!(g.shape, Some(RadialShape::Circle));
        // Shape and size in either order; a lone length is a circle.
        let g = radial("radial-gradient(closest-side circle at 30% 40%, red, blue)");
        assert_eq!(g.shape, Some(RadialShape::Circle));
        assert_eq!(g.size, Some(RadialSize::Extent(RadialExtent::ClosestSide)));
        assert!(g.position.is_some());
        let g = radial("radial-gradient(10px circle, red, blue)");
        assert_eq!(g.size, Some(RadialSize::Radius(LengthPercentage::Px(10.0))));
        let g = radial("radial-gradient(10px, red, blue)");
        assert_eq!(g.effective_shape(), RadialShape::Circle);
        let g = radial("radial-gradient(10px 20%, red, blue)");
        assert_eq!(
            g.size,
            Some(RadialSize::Radii(
                LengthPercentage::Px(10.0),
                LengthPercentage::Percent(0.2)
            ))
        );
        assert_eq!(g.effective_shape(), RadialShape::Ellipse);
        let g = radial("radial-gradient(ellipse 0 30px at right 10px bottom 20px, red, blue)");
        assert!(g.size.is_some() && g.position.is_some());
        let g = radial("radial-gradient(at top left, red, blue)");
        assert_eq!(g.shape, None);
        assert!(g.position.is_some());
        // Hints, double positions, a single stop.
        let g = radial("radial-gradient(red, 30%, blue 10px 20px)");
        assert_eq!(g.items.len(), 4);
        assert!(matches!(g.items[1], GradientItem::Hint(_)));
        assert_eq!(radial("radial-gradient(red)").items.len(), 1);
        assert_eq!(
            radial("repeating-radial-gradient(circle 0, red)")
                .items
                .len(),
            1
        );
        radial("radial-gradient(circle 0, red, blue)");
        radial("radial-gradient(ellipse 0 30px, red, blue)");
    }

    /// The forms that Chromium 148 drops (`rg-syntax-and-invalid`,
    /// `rg-explicit-sizes`).
    #[test]
    fn invalid_radial_gradients() {
        for css in [
            "circle 40%",
            "circle -5px",
            "circle 10px 20px",
            "ellipse 10px",
            "ellipse closest-side closest-corner",
            "circle circle",
            "circle at",
            "ellipse -1px 5px",
            "closest-side closest-corner",
            "farthest-side 10px",
            "at 10px 20px 30px 40px 50px",
            "circle ellipse",
            "40%",
        ] {
            assert_eq!(
                image(&format!("radial-gradient({css}, red, blue)")),
                None,
                "{css}"
            );
        }
        for css in [
            "red,,blue",
            "red, blue,",
            "red,50%,50%,blue",
            "red 10px 20px 30px",
            "30%, red, blue",
            "red, blue, 30%",
            "",
            "circle in oklab at 10px 20px, red, blue",
            "in foo, red, blue",
        ] {
            assert_eq!(image(&format!("radial-gradient({css})")), None, "{css}");
        }
    }

    #[test]
    fn unsupported_and_image_set() {
        assert_eq!(image("-webkit-radial-gradient(red, blue)"), Some(None));
        assert_eq!(
            image("image-set('a.png' 1x, 'b.png' 2x)"),
            Some(Some(Image::Url("https://example.com/css/a.png".into())))
        );
        assert_eq!(
            image("-webkit-image-set(url(b.png) 2x, url(a.png) 1x)"),
            Some(Some(Image::Url("https://example.com/css/a.png".into())))
        );
        assert_eq!(
            image("image-set(url(c.png) type('image/png'))"),
            Some(Some(Image::Url("https://example.com/css/c.png".into())))
        );
    }
}
