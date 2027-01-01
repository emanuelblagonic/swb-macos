//! The geometry properties of SVG elements: `x`, `y`, `cx`, `cy`, `r`, `rx`, `ry`
//! (<https://svgwg.org/svg2-draft/geometry.html>) and `d`
//! (<https://svgwg.org/svg2-draft/paths.html#TheDProperty>), ADR 0213.
//!
//! The attributes of the same names are presentation attributes: `svg_attributes.rs` gives
//! their values as hints, so that a rule wins over an attribute and a transition begins at
//! the value of the attribute. The attribute `d` is not a hint: thousands of icons would each
//! have a style of their own. [`PathValue::Attribute`] says that no declaration sets `d`, and
//! layout then reads the attribute.
//!
//! The values are in a shared record of [`crate::ComputedStyle`] of their own, not in that
//! of `rare.rs`: every circle and rectangle has one.

use std::sync::{Arc, LazyLock};

use swb_css::{ParseError, Parser};

use super::compute::ComputeContext;
use super::path_data;
use super::rare::Record;
use crate::cssom::resolved::length_percentage_text;
use crate::parse::ParseResult;
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::smil;
use crate::values::{Length, LengthPercentage, SpecifiedLengthPercentage as Lp};

/// The computed value of `d`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PathValue {
    /// No declaration sets the property: the attribute has the path data.
    #[default]
    Attribute,
    /// `none`: no path.
    None,
    /// `path()`: the path data with absolute commands.
    Data(Arc<str>),
}

/// The computed values of the geometry properties.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgGeometry {
    /// `x`.
    pub x: LengthPercentage,
    /// `y`.
    pub y: LengthPercentage,
    /// `cx`.
    pub cx: LengthPercentage,
    /// `cy`.
    pub cy: LengthPercentage,
    /// `r`. An attribute can make it negative: then it is 0 for the shape.
    pub r: LengthPercentage,
    /// `rx`; `None` is `auto`. An attribute can make it negative: then it is `auto` for the
    /// shape.
    pub rx: Option<LengthPercentage>,
    /// `ry`, as `rx`.
    pub ry: Option<LengthPercentage>,
    /// `d`.
    pub d: PathValue,
}

impl Default for SvgGeometry {
    fn default() -> Self {
        SvgGeometry {
            x: LengthPercentage::ZERO,
            y: LengthPercentage::ZERO,
            cx: LengthPercentage::ZERO,
            cy: LengthPercentage::ZERO,
            r: LengthPercentage::ZERO,
            rx: None,
            ry: None,
            d: PathValue::Attribute,
        }
    }
}

impl Record for SvgGeometry {
    fn initial() -> &'static Self {
        static INITIAL: LazyLock<SvgGeometry> = LazyLock::new(SvgGeometry::default);
        &INITIAL
    }
}

/// `x`, `y`, `cx`, `cy`: `<length-percentage>`, or a number of px.
pub(super) fn parse_coordinate(p: &mut Parser<'_>) -> ParseResult<Lp> {
    parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE.with_quirks(true))
}

/// `r`: a coordinate that is not negative; the result of a function is cut at 0.
pub(super) fn parse_radius(p: &mut Parser<'_>) -> ParseResult<Lp> {
    let value = parse_length_percentage(p, LengthOptions::NON_NEGATIVE.with_quirks(true))?;
    Ok(match value {
        Lp::Length(l) if l.value < 0.0 => Lp::Length(Length::px(0.0)),
        Lp::Percentage(v) if v < 0.0 => Lp::Percentage(0.0),
        value => value,
    })
}

/// `rx`, `ry`: `auto` or a radius.
pub(super) fn parse_auto_radius(p: &mut Parser<'_>) -> ParseResult<Option<Lp>> {
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(None);
    }
    parse_radius(p).map(Some)
}

/// `d`: `none | path( <string> )`. The fill rule of `path()` is not allowed here, and an empty
/// string is `none` (measured in Chrome 159).
pub(super) fn parse_path_value(p: &mut Parser<'_>) -> ParseResult<PathValue> {
    if p.expect_ident_matching("none").is_ok() {
        return Ok(PathValue::None);
    }
    let mut arguments = p.expect_function_matching("path")?;
    arguments.parse_entirely(|p| {
        let data = p.expect_string()?;
        if data.trim().is_empty() {
            return Ok(PathValue::None);
        }
        let normalized = path_data::normalize(data).ok_or(ParseError::Invalid)?;
        Ok(PathValue::Data(Arc::from(normalized.computed)))
    })
}

/// The computed value of a geometry property. A negative length of an attribute stays.
pub(super) fn compute(value: &Lp, cx: &ComputeContext<'_>) -> LengthPercentage {
    value.compute(&cx.lengths)
}

/// The text of `rx` or `ry`.
pub(super) fn auto_text(value: Option<&LengthPercentage>) -> String {
    value.map_or_else(|| "auto".to_owned(), length_percentage_text)
}

impl PathValue {
    /// The text of the value; the engine writes the attribute instead of `none` where there is
    /// one.
    pub(super) fn text(&self) -> String {
        match self {
            PathValue::Attribute | PathValue::None => "none".to_owned(),
            PathValue::Data(data) => format!("path(\"{data}\")"),
        }
    }

    /// The value between `self` and `other` at `t`, if both are paths with the same commands.
    pub(crate) fn mixed(&self, other: &PathValue, t: f64) -> Option<PathValue> {
        let (PathValue::Data(a), PathValue::Data(b)) = (self, other) else {
            return None;
        };
        smil::mixed_path(a, b, t).map(|data| PathValue::Data(Arc::from(data)))
    }
}
