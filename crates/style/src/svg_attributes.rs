//! SVG presentation attributes: attributes of SVG elements that set CSS
//! properties (SVG 2 §6.6,
//! <https://svgwg.org/svg2-draft/styling.html#PresentationAttributes>).
//!
//! Like the presentational hints of HTML, they are author-level
//! declarations with specificity zero that come before all author rules,
//! so style sheets and `style` attributes override them and inheritance
//! works as for any property. The value is parsed with the property's CSS
//! grammar; an invalid value is ignored.
//!
//! Supported: the fill and stroke properties (`fill`, `fill-opacity`,
//! `fill-rule`, `stroke`, `stroke-*`), `clip-path`, `clip-rule`,
//! `opacity`, `display`, `visibility`, `pointer-events`,
//! `shape-rendering`, the text properties (`font-family`, `font-size`,
//! `font-style`, `font-weight`, `font-stretch`, `letter-spacing`,
//! `word-spacing`, `text-anchor`, `dominant-baseline`), `vector-effect`,
//! `color`, `overflow`, `mask`, `mask-type`, `filter`, `flood-color`,
//! `flood-opacity`, `lighting-color`, `color-interpolation-filters`, `stop-color`,
//! `stop-opacity`, `marker-*`, `paint-order`, `transform-origin` and some more text and image properties
//! ([`PROPERTY_ATTRIBUTES`]), `transform` (in the SVG syntax of
//! the attribute, parsed by `svgtypes`), `width` and `height` of
//! `svg` elements, and the geometry attributes (`x`, `r`, `width`, ...) of the elements that
//! have them ([`geometry_property`], ADR 0213). Layout reads the other geometry: `d`, the points
//! of lines and polygons, the positions of text.
//!
//! SMIL animations (ADR 0049) reuse the parse of one attribute
//! ([`presentation_declarations`]) and replace the hints of the
//! attributes that they animate at the attribute level
//! ([`apply_animated_hints`]).

use std::str::FromStr;
use std::sync::Arc;

use swb_css::{ComponentValue, Parser, parse_component_values};
use swb_dom::{Document, ElementData, NodeId, is_html_whitespace, local_name};

use crate::parse::ParserContext;
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::properties::ids::{LonghandId, LonghandValue};
use crate::properties::specified::SpecifiedSize;
use crate::properties::transform::SpecifiedTransformFunction;
use crate::properties::{CssWideKeyword, PropertyDeclaration, parse_declaration};
use crate::values::{
    Display, Length, SpaceCollapse, SpecifiedLengthPercentage as Lp, TextDecorationLine,
};

/// The presentation attributes that map to the property of the same name.
const PROPERTY_ATTRIBUTES: &[&str] = &[
    "alignment-baseline",
    "baseline-shift",
    "clip",
    "clip-path",
    "clip-rule",
    "color",
    "color-interpolation-filters",
    "cursor",
    "direction",
    "display",
    "dominant-baseline",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flood-color",
    "flood-opacity",
    "font-family",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-weight",
    "image-rendering",
    "lighting-color",
    "marker-end",
    "marker-mid",
    "marker-start",
    "mask",
    "mask-type",
    "opacity",
    "overflow",
    "paint-order",
    "pointer-events",
    "shape-rendering",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "text-anchor",
    "text-decoration",
    "text-overflow",
    "text-rendering",
    "unicode-bidi",
    "vector-effect",
    "visibility",
];

/// The presentation attributes whose value is a length, where a number
/// without a unit means px (SVG 2 §6.6; CSS rejects such a value).
const LENGTH_ATTRIBUTES: &[&str] = &[
    "font-size",
    "letter-spacing",
    "transform-origin",
    "word-spacing",
];

/// True if the element `e` at `node` is an `svg` with a CSS box: its `width` and `height`
/// attributes are hints. On an `svg` inside SVG content they are not (Chrome 159: its
/// computed `width` is `auto`).
pub(crate) fn is_outer_svg(doc: &Document, node: NodeId, e: &ElementData) -> bool {
    *e.local_name() == local_name!("svg")
        && !doc
            .parent(node)
            .and_then(|parent| doc.element(parent))
            .is_some_and(|parent| {
                parent.name.ns == swb_dom::ns!(svg) && &**parent.local_name() != "foreignObject"
            })
}

/// Appends the rules of the user agent for elements of SVG that a selector of `ua.css` cannot tell
/// from HTML with the same names in a `foreignObject`.
/// <https://svgwg.org/svg2-draft/styling.html#UAStyleSheet>
fn user_agent_hints(e: &ElementData, outer: bool, out: &mut Vec<PropertyDeclaration>) {
    use LonghandValue as V;
    let mut set = |value: V| out.push(PropertyDeclaration::Value(value));
    if !outer {
        // Around the origin of the user space.
        set(V::TransformOrigin((Lp::ZERO, Lp::ZERO, Lp::ZERO)));
    }
    match &**e.local_name() {
        "text" => {
            set(V::Display(Display::Block));
            set(V::WhiteSpaceCollapse(SpaceCollapse::Collapse));
            set(V::TextWrapMode(false));
        }
        // An `a` with `href` is a link, but has only the cursor of one (measured: computed color
        // and decoration of an SVG `a`).
        "a" => {
            set(V::TextDecorationLine(TextDecorationLine::empty()));
            out.push(PropertyDeclaration::CssWide(
                LonghandId::Color,
                CssWideKeyword::Inherit,
            ));
        }
        _ => {}
    }
}

/// Appends the declarations of the presentation attributes of SVG element
/// `e` to `out`; `outer` as [`is_outer_svg`] says. `cx` is the author parser context of the
/// document.
pub(crate) fn collect_svg_hints(
    e: &ElementData,
    outer: bool,
    cx: &ParserContext,
    out: &mut Vec<PropertyDeclaration>,
) {
    let cx = ParserContext {
        quirks: false,
        ..cx.clone()
    };
    user_agent_hints(e, outer, out);
    for attr in e.attributes() {
        let name = &*attr.name.local;
        let value = &*attr.value;
        if attr.name.ns == swb_dom::ns!(xml) && name == "space" {
            if matches!(&**e.local_name(), "text" | "tspan" | "textPath") {
                // Measured in Chrome 159: a declaration, and any other value is
                // `default`.
                let preserved = value == "preserve";
                let value = if preserved { "pre" } else { "nowrap" };
                let tokens: Vec<ComponentValue> = parse_component_values(value);
                parse_declaration("white-space", &tokens, &cx, out);
            }
            continue;
        }
        if attr.name.ns != swb_dom::ns!() {
            continue;
        }
        if is_presentation_attribute(name) {
            declare_presentation(name, value, &cx, out);
        } else if name == "transform" {
            if let Some(matrix) = parse_transform_attribute(value) {
                out.push(PropertyDeclaration::Value(LonghandValue::Transform(
                    Arc::from([SpecifiedTransformFunction::Matrix(matrix)]),
                )));
            }
        } else if outer
            && (name == "width" || name == "height")
            && let Some(size) = svg_size(value)
        {
            out.push(PropertyDeclaration::Value(if name == "width" {
                LonghandValue::Width(size)
            } else {
                LonghandValue::Height(size)
            }));
        } else if let Some(property) = geometry_property(e.local_name(), name) {
            declare_geometry(property, value, &cx, out);
        }
    }
}

/// The geometry property that the attribute `name` of the SVG element `element` sets (SVG 2
/// §7.2, measured in Chrome 159). The attribute `d` is not one of them here:
/// [`crate::PathValue::Attribute`].
fn geometry_property(element: &str, name: &str) -> Option<LonghandId> {
    use LonghandId as L;
    let boxed = matches!(element, "rect" | "image" | "foreignObject" | "mask");
    Some(match (name, element) {
        ("x", "use" | "svg") => L::X,
        ("y", "use" | "svg") => L::Y,
        ("x", _) if boxed => L::X,
        ("y", _) if boxed => L::Y,
        ("width", _) if boxed => L::Width,
        ("height", _) if boxed => L::Height,
        ("cx", "circle" | "ellipse") => L::Cx,
        ("cy", "circle" | "ellipse") => L::Cy,
        ("r", "circle") => L::R,
        ("rx", "rect" | "ellipse") => L::Rx,
        ("ry", "rect" | "ellipse") => L::Ry,
        _ => return None,
    })
}

/// Appends the declaration of a geometry property by its attribute with the value `value`. A
/// number is px. A negative radius stays, a negative size is not set (`auto`), and a value with
/// an error is 0 (also `auto`; measured in Chrome 159).
fn declare_geometry(
    property: LonghandId,
    value: &str,
    cx: &ParserContext,
    out: &mut Vec<PropertyDeclaration>,
) {
    let tokens: Vec<ComponentValue> = parse_component_values(value);
    if crate::properties::has_references(&tokens) {
        parse_declaration(property.name(), &tokens, cx, out);
        return;
    }
    let length = geometry_length(&tokens);
    let (zero, negative) = match &length {
        Lp::Length(l) => (l.value == 0.0, l.value < 0.0),
        Lp::Percentage(p) => (*p == 0.0, *p < 0.0),
        Lp::Calc(_) => (false, false),
    };
    let skipped = match property {
        LonghandId::Width | LonghandId::Height => negative,
        LonghandId::Rx | LonghandId::Ry => false,
        // The initial value.
        _ => zero,
    };
    if !skipped {
        out.extend(geometry_value(property, length).map(PropertyDeclaration::Value));
    }
}

/// The declaration of the geometry attribute `name` of the SVG element `element` with the value
/// `value` of a SMIL animation (ADR 0049 section 5); `None` if no property has the attribute.
/// A negative size is 0.
pub(crate) fn animated_geometry(
    element: &str,
    name: &str,
    value: &str,
) -> Option<PropertyDeclaration> {
    let property = geometry_property(element, name)?;
    let mut length = geometry_length(&parse_component_values(value));
    let negative = match &length {
        Lp::Length(l) => l.value < 0.0,
        Lp::Percentage(p) => *p < 0.0,
        Lp::Calc(_) => false,
    };
    if negative && matches!(property, LonghandId::Width | LonghandId::Height) {
        length = Lp::Length(Length::px(0.0));
    }
    geometry_value(property, length).map(PropertyDeclaration::Value)
}

/// The value of a geometry attribute: 0 for one with an error.
fn geometry_length(tokens: &[ComponentValue]) -> Lp {
    Parser::new(tokens)
        .parse_entirely(|p| {
            parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE.with_quirks(true))
        })
        .unwrap_or(Lp::Length(Length::px(0.0)))
}

/// The geometry property `property` with the value `length`.
fn geometry_value(property: LonghandId, length: Lp) -> Option<LonghandValue> {
    use LonghandValue as V;
    Some(match property {
        LonghandId::Width => V::Width(SpecifiedSize::LengthPercentage(length)),
        LonghandId::Height => V::Height(SpecifiedSize::LengthPercentage(length)),
        LonghandId::Rx => V::Rx(Some(length)),
        LonghandId::Ry => V::Ry(Some(length)),
        LonghandId::X => V::X(length),
        LonghandId::Y => V::Y(length),
        LonghandId::Cx => V::Cx(length),
        LonghandId::Cy => V::Cy(length),
        LonghandId::R => V::R(length),
        _ => return None,
    })
}

/// True if the attribute `name` of an SVG element is a presentation
/// attribute that sets the CSS property of the same name.
pub(crate) fn is_presentation_attribute(name: &str) -> bool {
    PROPERTY_ATTRIBUTES.contains(&name) || LENGTH_ATTRIBUTES.contains(&name)
}

/// The declarations of the presentation attribute `name` with the value
/// `value`, parsed as [`collect_svg_hints`] parses it; `None` if `name` is
/// not a presentation attribute or the value is invalid. For the values of
/// SMIL animations (ADR 0049 section 4).
pub(crate) fn presentation_declarations(
    name: &str,
    value: &str,
    cx: &ParserContext,
) -> Option<Vec<PropertyDeclaration>> {
    let mut out = Vec::new();
    let parsed = is_presentation_attribute(name) && declare_presentation(name, value, cx, &mut out);
    (parsed && !out.is_empty()).then_some(out)
}

/// Parses the value of the presentation attribute `name` (see
/// [`is_presentation_attribute`]) into `out`: a length attribute takes a
/// number without unit as px. True if the value is valid.
fn declare_presentation(
    name: &str,
    value: &str,
    cx: &ParserContext,
    out: &mut Vec<PropertyDeclaration>,
) -> bool {
    let mut tokens: Vec<ComponentValue> = parse_component_values(value);
    if LENGTH_ATTRIBUTES.contains(&name) {
        for token in &mut tokens {
            if let ComponentValue::Number(number) = token {
                *token = ComponentValue::Dimension {
                    number: *number,
                    unit: "px".into(),
                };
            }
        }
    }
    parse_declaration(name, &tokens, cx, out)
}

/// Replaces the hints of the attributes that SMIL animates at the level of
/// the attribute (`transform`; `width` and `height` of an `svg` element)
/// with the animated values in `animated` (ADR 0049 section 5): the
/// declarations of the attribute's longhand go, and the animated value's
/// come, if it is valid. `outer` as [`is_outer_svg`] says.
pub(crate) fn apply_animated_hints(
    outer: bool,
    animated: &crate::smil::ElementValues,
    out: &mut Vec<PropertyDeclaration>,
) {
    if let Some(value) = animated.attribute("transform") {
        out.retain(|d| !matches!(d, PropertyDeclaration::Value(LonghandValue::Transform(_))));
        if let Some(matrix) = parse_transform_attribute(value) {
            out.push(PropertyDeclaration::Value(LonghandValue::Transform(
                Arc::from([SpecifiedTransformFunction::Matrix(matrix)]),
            )));
        }
    }
    if !outer {
        return;
    }
    for name in ["width", "height"] {
        let Some(value) = animated.attribute(name) else {
            continue;
        };
        let width = name == "width";
        out.retain(|d| {
            !matches!(
                (d, width),
                (PropertyDeclaration::Value(LonghandValue::Width(_)), true)
                    | (PropertyDeclaration::Value(LonghandValue::Height(_)), false)
            )
        });
        if let Some(size) = svg_size(value) {
            out.push(PropertyDeclaration::Value(if width {
                LonghandValue::Width(size)
            } else {
                LonghandValue::Height(size)
            }));
        }
    }
}

/// The `transform` attribute (SVG 1.1 syntax: unitless numbers, angles in
/// degrees, `rotate(a cx cy)`, white space or commas between arguments)
/// as one matrix, or `None` if it is invalid (Chromium 148 then ignores
/// the whole attribute) or not finite.
/// <https://svgwg.org/svg2-draft/coords.html#TransformProperty>
fn parse_transform_attribute(value: &str) -> Option<[f32; 6]> {
    let t = svgtypes::Transform::from_str(value).ok()?;
    let m = [t.a, t.b, t.c, t.d, t.e, t.f].map(|v| v as f32);
    m.iter().all(|v| v.is_finite()).then_some(m)
}

/// The matrix of the `transform` attribute `value` (`None` if it has an
/// error), for the sum of SMIL animations.
pub(crate) fn transform_matrix(value: &str) -> Option<[f64; 6]> {
    parse_transform_attribute(value).map(|m| m.map(f64::from))
}

/// The `width` or `height` attribute of an `svg` element as a size, as
/// Chromium 148 maps it (measured, `tools/probes/inline-svg.json`): a
/// `<length-percentage>` where numbers are px, `calc()` included, white
/// space around it ignored; `auto` maps to nothing; a negative length is
/// 0; any other value is `100%` (the initial value of the attribute in
/// SVG 1.1).
fn svg_size(value: &str) -> Option<SpecifiedSize> {
    let value = value.trim_matches(is_html_whitespace);
    if value.eq_ignore_ascii_case("auto") {
        return None;
    }
    let tokens: Vec<ComponentValue> = parse_component_values(value);
    let parsed = Parser::new(&tokens).parse_entirely(|p| {
        parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE.with_quirks(true))
    });
    let lp = match parsed {
        Ok(Lp::Length(l)) if l.value < 0.0 => Lp::Length(Length::px(0.0)),
        Ok(Lp::Percentage(p)) if p < 0.0 => Lp::Percentage(0.0),
        Ok(lp) => lp,
        Err(_) => Lp::Percentage(1.0),
    };
    Some(SpecifiedSize::LengthPercentage(lp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::LengthUnit;

    fn size(v: &str) -> Option<SpecifiedSize> {
        svg_size(v)
    }

    #[test]
    fn svg_sizes() {
        let px = |v| Some(SpecifiedSize::LengthPercentage(Lp::Length(Length::px(v))));
        assert_eq!(size("10"), px(10.0));
        assert_eq!(size(" 12 "), px(12.0));
        assert_eq!(size("10px"), px(10.0));
        assert_eq!(size("-10"), px(0.0));
        assert_eq!(size("auto"), None);
        assert_eq!(
            size("50%"),
            Some(SpecifiedSize::LengthPercentage(Lp::Percentage(0.5)))
        );
        assert_eq!(
            size("abc"),
            Some(SpecifiedSize::LengthPercentage(Lp::Percentage(1.0)))
        );
        assert_eq!(
            size("10 px"),
            Some(SpecifiedSize::LengthPercentage(Lp::Percentage(1.0)))
        );
        assert_eq!(
            size("1em"),
            Some(SpecifiedSize::LengthPercentage(Lp::Length(Length {
                value: 1.0,
                unit: LengthUnit::Em
            })))
        );
    }

    #[test]
    fn a_number_without_a_unit_is_px() {
        let cx = ParserContext::author(None, false);
        let value = |name: &str, text: &str| {
            let out = presentation_declarations(name, text, &cx)?;
            match out.into_iter().next()? {
                PropertyDeclaration::Value(value) => Some(value),
                _ => None,
            }
        };
        let px = |v| Some(LonghandValue::LetterSpacing(Lp::Length(Length::px(v))));
        assert_eq!(value("letter-spacing", "13"), px(13.0));
        assert_eq!(value("letter-spacing", " 1.5 "), px(1.5));
        assert_eq!(value("letter-spacing", "-5"), px(-5.0));
        assert_eq!(value("letter-spacing", "13px"), px(13.0));
        assert_eq!(value("letter-spacing", "1e2"), px(100.0));
        assert_eq!(value("letter-spacing", "inf"), None);
        assert_eq!(
            value("transform-origin", "5 6"),
            value("transform-origin", "5px 6px")
        );
        assert!(value("transform-origin", "5 6").is_some());
    }

    #[test]
    fn text_presentation_attributes_set_the_text_properties() {
        use swb_css::MediaEnvironment;
        use swb_dom::parse_html;

        use crate::values::{DominantBaseline, TextAnchor, VectorEffect};
        use crate::{ElementStates, Stylist, compute_styles};

        let doc = parse_html(
            "<!DOCTYPE html><svg id=s text-anchor=middle dominant-baseline=middle \
             font-size=13 letter-spacing=2 font-family='Liberation Mono' font-weight=bold>\
             <text id=t vector-effect=non-scaling-stroke>x</text>\
             <text id=u dominant-baseline=text-top font-size=bogus>y</text></svg>",
        );
        let base = url::Url::parse("https://example.com/").expect("valid URL");
        let stylist = Stylist::new(doc.quirks_mode);
        let map = compute_styles(
            &doc,
            &stylist,
            &MediaEnvironment::default(),
            &ElementStates::default(),
            &base,
        );
        let style = |id: &str| {
            let node = doc.element_by_id(id).expect("an element");
            map.get(node).expect("a style").clone()
        };
        let t = style("t");
        // `text-anchor`, `dominant-baseline` and the font properties are inherited,
        // `vector-effect` is not.
        assert_eq!(t.text_anchor, TextAnchor::Middle);
        assert_eq!(t.dominant_baseline, DominantBaseline::Middle);
        assert_eq!(t.vector_effect, VectorEffect::NonScalingStroke);
        assert_eq!((t.font_size, t.letter_spacing), (13.0, 2.0));
        assert_eq!(t.font_weight, 700.0);
        assert_eq!(style("s").dominant_baseline, DominantBaseline::Middle);
        // `text-top` is not a value and a font size that is not a length is ignored:
        // the inherited values stay.
        let u = style("u");
        assert_eq!(u.dominant_baseline, DominantBaseline::Middle);
        assert_eq!(u.font_size, 13.0);
    }

    #[test]
    fn presentation_attributes_cascade() {
        use swb_css::MediaEnvironment;
        use swb_dom::parse_html;

        use crate::values::{Color, LengthPercentage, Rgba, SvgPaint, TransformFunction};
        use crate::{ElementStates, Stylist, compute_styles};

        let doc = parse_html(
            "<!DOCTYPE html><svg id=s fill=red stroke-width=3 width=10 height=abc \
             transform='translate(1 2)' opacity=0.5><rect id=a class=c fill=green />\
             <rect id=b /><rect id=c style='fill: yellow' fill=green /><rect id=d fill=inherit \
             stroke-width=-1 /><rect id=e fill=bogus /></svg><div id=h fill=red></div><svg id=n display=none></svg>",
        );
        let base = url::Url::parse("https://example.com/").expect("valid URL");
        let mut stylist = Stylist::new(doc.quirks_mode);
        stylist.add_author_sheet(
            &swb_css::parse_stylesheet(".c { fill: blue } svg { stroke-width: 2 }"),
            &base,
        );
        let map = compute_styles(
            &doc,
            &stylist,
            &MediaEnvironment::default(),
            &ElementStates::default(),
            &base,
        );
        let style = |id: &str| {
            let node = doc.element_by_id(id).expect("an element");
            map.get(node).expect("a style").clone()
        };
        let color = |r, g, b| SvgPaint::Color(Color::Rgba(Rgba::rgb(r, g, b)));
        let s = style("s");
        // A style sheet beats the attribute; the attribute beats inheritance.
        assert_eq!(s.stroke_width, LengthPercentage::Px(2.0));
        assert_eq!(s.fill, color(255, 0, 0));
        assert_eq!(s.opacity, 0.5);
        assert_eq!(style("n").display, Display::None);
        assert_eq!(
            &*s.transform,
            &[TransformFunction::Matrix([1.0, 0.0, 0.0, 1.0, 1.0, 2.0])]
        );
        assert_eq!(style("a").fill, color(0, 0, 255));
        assert_eq!(style("b").fill, color(255, 0, 0));
        assert_eq!(style("c").fill, color(255, 255, 0));
        assert_eq!(style("d").fill, color(255, 0, 0));
        assert_eq!(style("d").stroke_width, LengthPercentage::Px(2.0));
        assert_eq!(style("e").fill, color(255, 0, 0));
        // SVG content transforms about the origin of its user space.
        assert_eq!(style("b").transform_origin.x, LengthPercentage::ZERO);
        // HTML elements have no presentation attributes.
        assert_eq!(style("h").fill, SvgPaint::BLACK);
    }

    #[test]
    fn transform_attributes() {
        assert_eq!(
            parse_transform_attribute("translate(10 30)"),
            Some([1.0, 0.0, 0.0, 1.0, 10.0, 30.0])
        );
        assert_eq!(
            parse_transform_attribute("translate(10,30) scale(2)"),
            Some([2.0, 0.0, 0.0, 2.0, 10.0, 30.0])
        );
        assert_eq!(parse_transform_attribute("translate(30 30) bogus"), None);
        assert_eq!(parse_transform_attribute("scale(1e39)"), None);
        let r = parse_transform_attribute("rotate(90 50 50)").expect("valid");
        assert!((r[1] - 1.0).abs() < 1e-6 && (r[4] - 100.0).abs() < 1e-4 && r[5].abs() < 1e-4);
    }
}
