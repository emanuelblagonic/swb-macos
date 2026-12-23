//! The members of the 2D context for shadows, `filter`, the text styles,
//! `measureText` and `strokeText` (ADR 0167).

use std::rc::Rc;

use swb_canvas::{Canvas, FontCaps, TextDirection, TextMetrics};
use swb_js::{Gc, GenericData, Object, Runtime, Tracer};
use swb_text::FontContext;

use super::{data_of, element_style, with_canvas};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{CanvasFontStretch, CanvasFontVariantCaps};
use crate::state::{WebState, engine_mut};

/// Runs `f` with the canvas and the page's fonts; `rtl` is the direction
/// that `direction = 'inherit'` takes from the canvas element. Without fonts
/// (a worker without a font context) `f` does not run.
pub(super) fn with_text(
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
        && element_style(rt, element)?.is_some_and(|s| s.direction == swb_style::Direction::Rtl);
    let mut canvas = canvas
        .try_borrow_mut()
        .map_err(|_| Exception::type_error("the canvas is in use"))?;
    engine_mut(rt)?.with_canvas_fonts(&mut |fonts| f(&mut canvas, fonts, rtl));
    Ok(())
}

/// `strokeText(text, x, y, maxWidth)`.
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
    em_height_ascent => em_ascent,
    em_height_descent => em_descent,
    hanging_baseline => hanging_baseline,
    alphabetic_baseline => alphabetic_baseline,
    ideographic_baseline => ideographic_baseline
);

/// The percent of each `fontStretch` keyword.
const STRETCHES: [(&str, f32, CanvasFontStretch); 9] = [
    ("ultra-condensed", 50.0, CanvasFontStretch::UltraCondensed),
    ("extra-condensed", 62.5, CanvasFontStretch::ExtraCondensed),
    ("condensed", 75.0, CanvasFontStretch::Condensed),
    ("semi-condensed", 87.5, CanvasFontStretch::SemiCondensed),
    ("normal", 100.0, CanvasFontStretch::Normal),
    ("semi-expanded", 112.5, CanvasFontStretch::SemiExpanded),
    ("expanded", 125.0, CanvasFontStretch::Expanded),
    ("extra-expanded", 150.0, CanvasFontStretch::ExtraExpanded),
    ("ultra-expanded", 200.0, CanvasFontStretch::UltraExpanded),
];

/// The keyword and percent of a `fontStretch` value.
pub(super) fn stretch_value(value: CanvasFontStretch) -> (&'static str, f32) {
    STRETCHES
        .iter()
        .find(|s| s.2 == value)
        .map_or(("normal", 100.0), |s| (s.0, s.1))
}

/// The value of a `fontStretch` keyword.
pub(super) fn stretch_of(name: &str) -> CanvasFontStretch {
    STRETCHES
        .iter()
        .find(|s| s.0 == name)
        .map_or(CanvasFontStretch::Normal, |s| s.2)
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

/// The getter of `shadowColor`.
pub(super) fn shadow_color(rt: &mut Runtime, this: Platform) -> b::Result<String> {
    let shadow = with_canvas(rt, this, |c| c.state().shadow.clone())?;
    let [r, g, b, a] = shadow.color;
    Ok(shadow.text.as_deref().map_or_else(
        || swb_style::canvas_color_text(swb_style::Rgba::new(r, g, b, a)),
        str::to_owned,
    ))
}

/// The setter of `shadowColor`: a string that is no color is ignored.
pub(super) fn set_shadow_color(rt: &mut Runtime, this: Platform, value: &str) -> b::Result<()> {
    let Some(color) = swb_style::parse_canvas_color(value) else {
        return Ok(());
    };
    let element = data_of(rt, this)?.element;
    let fill = super::styles::fill_of(rt, element, color)?;
    with_canvas(rt, this, |c| {
        let shadow = &mut c.state_mut().shadow;
        shadow.color = fill.color;
        shadow.text = fill.text;
    })
}

/// The setter of `filter`: a value that is no filter list is ignored.
pub(super) fn set_filter(rt: &mut Runtime, this: Platform, value: &str) -> b::Result<()> {
    let element = data_of(rt, this)?.element;
    if let Some(filter) = engine_mut(rt)?.canvas_filter(value, element) {
        with_canvas(rt, this, |c| c.state_mut().filter = filter)?;
    }
    Ok(())
}
