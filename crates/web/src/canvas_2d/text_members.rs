//! `fillText`, `strokeText`, `measureText`, `TextMetrics` and the keyword
//! values of the text styles of the 2D context (HTML "text styles",
//! <https://html.spec.whatwg.org/multipage/canvas.html#text-styles>; ADR
//! 0071).

use std::rc::Rc;

use swb_canvas::{Canvas, FontCaps, FontStretch, TextDirection, TextMetrics};
use swb_js::{Gc, GenericData, Object, Runtime, Tracer};
use swb_text::FontContext;

use super::data_of;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{CanvasFontStretch, CanvasFontVariantCaps};
use crate::state::{WebState, engine_mut};

/// Runs `f` with the canvas and the page's fonts; `rtl` is the direction
/// that `direction = 'inherit'` takes from the canvas element. Without fonts
/// (a host that lends none) `f` does not run.
fn with_text(
    rt: &mut Runtime,
    this: Platform,
    f: &mut dyn FnMut(&mut Canvas, &mut FontContext, bool),
) -> b::Result<()> {
    let data = data_of(rt, this)?;
    let (canvas, element) = (Rc::clone(&data.canvas), data.element);
    let inherit = canvas
        .try_borrow()
        .map_err(|_| Exception::type_error("the canvas is in use"))?
        .state()
        .text
        .direction
        == TextDirection::Inherit;
    let rtl = inherit
        && engine_mut(rt)?
            .computed_style(element, None)
            .is_some_and(|style| style.direction == swb_style::Direction::Rtl);
    let mut canvas = canvas
        .try_borrow_mut()
        .map_err(|_| Exception::type_error("the canvas is in use"))?;
    engine_mut(rt)?.with_canvas_fonts(&mut |fonts| f(&mut canvas, fonts, rtl));
    Ok(())
}

/// `fillText(text, x, y, maxWidth)`: the text drawn with the page's fonts
/// (ADR 0051 section 13). `direction = 'inherit'` reads the element's
/// `direction`.
pub(super) fn fill_text(
    rt: &mut Runtime,
    this: Platform,
    text: &str,
    (x, y): (f64, f64),
    max_width: Option<f64>,
) -> b::Result<()> {
    with_text(rt, this, &mut |canvas, fonts, rtl| {
        canvas.fill_text(fonts, text, x, y, max_width, rtl);
    })
}

/// `strokeText(text, x, y, maxWidth)`: the outlines of the glyphs in the
/// stroke style (ADR 0071).
pub(super) fn stroke_text(
    rt: &mut Runtime,
    this: Platform,
    text: &str,
    (x, y): (f64, f64),
    max_width: Option<f64>,
) -> b::Result<()> {
    with_text(rt, this, &mut |canvas, fonts, rtl| {
        canvas.stroke_text(fonts, text, x, y, max_width, rtl);
    })
}

/// The data of a `TextMetrics` object.
struct MetricsData(TextMetrics);

impl GenericData for MetricsData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        size_of::<MetricsData>()
    }
}

/// `measureText(text)`.
pub(super) fn measure_text(cx: &mut Cx<'_>, this: Platform, text: &str) -> b::Result<Gc<Object>> {
    let mut metrics = TextMetrics::default();
    with_text(cx.rt, this, &mut |canvas, fonts, rtl| {
        metrics = canvas.measure_text(fonts, text, rtl);
    })?;
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(MetricsData(metrics))?;
    Ok(cx.rt.new_host_object(realm, g::TEXT_METRICS, data)?)
}

/// The metrics of a `TextMetrics` object.
fn metrics_of(rt: &Runtime, this: Platform) -> b::Result<TextMetrics> {
    Ok(b::glue::generic_data::<MetricsData>(rt, this)?.0)
}

macro_rules! metrics_getters {
    ($($name:ident => $field:ident),*) => {
        impl g::text_metrics::TextMetricsImpl for WebState {
            $(fn $name(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
                Ok(metrics_of(cx.rt, this)?.$field)
            })*
        }
    };
}

metrics_getters!(
    width => width,
    actual_bounding_box_left => actual_left,
    actual_bounding_box_right => actual_right,
    font_bounding_box_ascent => font_ascent,
    font_bounding_box_descent => font_descent,
    actual_bounding_box_ascent => actual_ascent,
    actual_bounding_box_descent => actual_descent,
    hanging_baseline => hanging_baseline,
    alphabetic_baseline => alphabetic_baseline,
    ideographic_baseline => ideographic_baseline
);

/// The `fontStretch` keywords of both sides.
const STRETCHES: [(FontStretch, CanvasFontStretch); 9] = [
    (
        FontStretch::UltraCondensed,
        CanvasFontStretch::UltraCondensed,
    ),
    (
        FontStretch::ExtraCondensed,
        CanvasFontStretch::ExtraCondensed,
    ),
    (FontStretch::Condensed, CanvasFontStretch::Condensed),
    (FontStretch::SemiCondensed, CanvasFontStretch::SemiCondensed),
    (FontStretch::Normal, CanvasFontStretch::Normal),
    (FontStretch::SemiExpanded, CanvasFontStretch::SemiExpanded),
    (FontStretch::Expanded, CanvasFontStretch::Expanded),
    (FontStretch::ExtraExpanded, CanvasFontStretch::ExtraExpanded),
    (FontStretch::UltraExpanded, CanvasFontStretch::UltraExpanded),
];

/// The canvas value of a `fontStretch` keyword.
pub(super) fn stretch_of(stretch: FontStretch) -> CanvasFontStretch {
    STRETCHES
        .iter()
        .find(|s| s.0 == stretch)
        .map_or(CanvasFontStretch::Normal, |s| s.1)
}

/// The keyword of a `fontStretch` value.
pub(super) fn stretch_value(value: CanvasFontStretch) -> FontStretch {
    STRETCHES
        .iter()
        .find(|s| s.1 == value)
        .map_or(FontStretch::Normal, |s| s.0)
}

/// The `fontVariantCaps` values of both sides.
const CAPS: [(FontCaps, CanvasFontVariantCaps); 7] = [
    (FontCaps::Normal, CanvasFontVariantCaps::Normal),
    (FontCaps::SmallCaps, CanvasFontVariantCaps::SmallCaps),
    (FontCaps::AllSmallCaps, CanvasFontVariantCaps::AllSmallCaps),
    (FontCaps::PetiteCaps, CanvasFontVariantCaps::PetiteCaps),
    (
        FontCaps::AllPetiteCaps,
        CanvasFontVariantCaps::AllPetiteCaps,
    ),
    (FontCaps::Unicase, CanvasFontVariantCaps::Unicase),
    (FontCaps::TitlingCaps, CanvasFontVariantCaps::TitlingCaps),
];

/// The value of `fontVariantCaps` of a canvas value.
pub(super) fn caps_of(caps: FontCaps) -> CanvasFontVariantCaps {
    CAPS.iter()
        .find(|c| c.0 == caps)
        .map_or(CanvasFontVariantCaps::Normal, |c| c.1)
}

/// The canvas value of a `fontVariantCaps` value.
pub(super) fn caps_value(value: CanvasFontVariantCaps) -> FontCaps {
    CAPS.iter()
        .find(|c| c.1 == value)
        .map_or(FontCaps::Normal, |c| c.0)
}
