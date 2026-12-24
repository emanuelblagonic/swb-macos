//! `CanvasRenderingContext2D` (HTML "the 2D rendering context",
//! <https://html.spec.whatwg.org/multipage/canvas.html#2dcontext>): the
//! bindings over `swb_canvas::Canvas` (ADR 0051).
//!
//! The engine makes the canvas of an element (`EngineHost::new_canvas`) and
//! keeps it to paint the element; the context object holds it too, so a
//! draw goes from the generated glue to the canvas without a look-up. The
//! context of an element is in the element's side table
//! ([`Slot::Canvas2d`]): `getContext('2d')` returns the same object on each
//! call. Setting `width` or `height` (also to the old value, also with
//! `setAttribute`) resets the canvas ([`size_attribute_changed`]).
//!
//! The checks and results are Chromium's (measured, `tools/probes/canvas-2d.json`):
//! invalid values of the attributes keep the old value without an
//! exception, non-finite numbers of the drawing calls draw nothing, and the
//! errors of the pixel transfers are those of the probe cases. Departures:
//! `getImageData` with `{colorSpace: 'display-p3'}` labels the sRGB pixels
//! `display-p3` (no conversion), and a context whose canvas belongs to
//! another document draws there as usual but resolves `currentcolor` with
//! the current document's styles.

#![allow(
    clippy::many_single_char_names,
    reason = "the names of the standard: a to f of a matrix, x, y, w, h"
)]

mod effects;
mod members;
mod path_members;
mod pattern;
mod styles;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{Canvas, Family, FontSpec, Slant};
use swb_dom::{NodeId, QualName, ns};
use swb_js::{Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmResult};
use swb_style::Color;

use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::canvas_source::{self, Pixels, Resolved, VectorUse};
use crate::generated as g;
use crate::generated::types::{
    CanvasColorType, CanvasRenderingContext2DSettings, CanvasToneMapping, CanvasToneMappingMode,
    PredefinedColorSpace,
};
use crate::html::canvas::{ContextKind, existing_context};
use crate::state::{Slot, dom, engine_mut, set_side_object, side_object};

/// The most entries of the cache of parsed `font` strings of a context; a
/// full cache starts over.
const FONT_CACHE_ENTRIES: usize = 256;

/// The data of a context object.
pub(crate) struct ContextData {
    canvas: Rc<RefCell<Canvas>>,
    /// The canvas element, `None` for an `OffscreenCanvas`.
    element: Option<NodeId>,
    /// The `OffscreenCanvas` object.
    offscreen: Option<Gc<Object>>,
    /// The settings of `getContext` that `getContextAttributes()` returns.
    settings: Settings,
    /// The parsed `fillStyle` strings (Latin-1 bytes; `None`: invalid).
    colors: HashMap<Vec<u8>, Option<Color>>,
    /// The parsed `font` strings that do not depend on the element's style.
    fonts: HashMap<String, Rc<FontSpec>>,
    /// The last `font` string that depends on the element's style (`1em`,
    /// `larger`, `%`), the computed style that it was parsed against and its
    /// font. The setter still asks the engine for the element's style (the
    /// engine caches it; a changed style is a new `Arc`), and parses again
    /// only when the string or that `Arc` differs.
    relative_font: Option<(String, Arc<swb_style::ComputedStyle>, Rc<FontSpec>)>,
    /// The `CanvasGradient` objects that `fillStyle` was set to, by gradient
    /// (so that the getter returns the same object). Entries that no saved
    /// state holds any more are dropped when the table has grown
    /// (`styles::remember_gradient`).
    gradients: HashMap<usize, Gc<Object>>,
    /// The size at which the table of gradients is pruned next.
    gradients_limit: usize,
    /// The `CanvasPattern` objects that the styles were set to, like
    /// [`ContextData::gradients`].
    patterns: HashMap<usize, Gc<Object>>,
    /// The size at which the table of patterns is pruned next.
    patterns_limit: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    /// False for a context with `{alpha: false}`.
    pub(crate) alpha: bool,
    desynchronized: bool,
    will_read_frequently: bool,
    display_p3: bool,
}

impl GenericData for ContextData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for object in self.gradients.values().chain(self.patterns.values()) {
            tracer.object(*object);
        }
        if let Some(object) = self.offscreen {
            tracer.object(object);
        }
    }

    /// The bitmap's memory counts against the document's canvas budget, not
    /// the script heap.
    fn heap_size(&self) -> usize {
        self.colors.len() * 32 + (self.gradients.len() + self.patterns.len()) * 24
    }
}

/// The smallest size of the table of gradient objects that is pruned.
const GRADIENTS_PRUNE: usize = 64;

/// The data of `this`.
fn data_of(rt: &Runtime, this: Platform) -> b::Result<&ContextData> {
    b::glue::generic_data::<ContextData>(rt, this)
}

/// Runs `f` on the canvas of `this`.
fn with_canvas<R>(rt: &Runtime, this: Platform, f: impl FnOnce(&mut Canvas) -> R) -> b::Result<R> {
    let data = data_of(rt, this)?;
    let mut canvas = data
        .canvas
        .try_borrow_mut()
        .map_err(|_| Exception::type_error("the canvas is in use"))?;
    Ok(f(&mut canvas))
}

/// `getContext('2d', options)` of the canvas element `node`: its context,
/// made at the first call; `None` if the engine has no canvases.
pub(crate) fn get_context(
    cx: &mut Cx<'_>,
    node: NodeId,
    options: Value,
) -> b::Result<Option<Gc<Object>>> {
    if let ControlFlow::Break(answer) = existing_context(cx.rt, node, ContextKind::TwoD)? {
        return Ok(answer);
    }
    let settings = read_settings(cx, options)?;
    if let ControlFlow::Break(answer) = existing_context(cx.rt, node, ContextKind::TwoD)? {
        return Ok(answer);
    }
    let size = dom(cx.rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    let budget = engine_mut(cx.rt)?.canvas_budget();
    if let Some(budget) = &budget
        && budget.collection_due()
    {
        // The canvases that the page dropped go before the budget is full: a
        // script that sets the size after this call gets its bitmap too.
        canvas_source::collect_for_canvases(cx.rt, budget);
    }
    let Some(canvas) = engine_mut(cx.rt)?.new_canvas(node, size, !settings.alpha) else {
        return Ok(None);
    };
    if let Some(budget) = &budget
        && canvas.borrow().lacks_bitmap()
        && canvas_source::collect_for_canvases(cx.rt, budget)
    {
        canvas.borrow_mut().set_size(size.0, size.1);
    }
    let context = new_context(cx, canvas, settings, Some(node), None)?;
    set_side_object(cx.rt, node, Slot::Canvas2d, context)?;
    Ok(Some(context))
}

/// The settings of the options of `getContext('2d', options)`.
pub(crate) fn read_settings(cx: &mut Cx<'_>, options: Value) -> b::Result<Settings> {
    let realm = cx.realm();
    let options = match options {
        Value::Undefined | Value::Null | Value::Object(_) => options,
        // Chromium ignores options that are no dictionary (`'x'`, `5`).
        _ => Value::Undefined,
    };
    let settings = CanvasRenderingContext2DSettings::from_js(cx.rt, realm, options)?;
    Ok(Settings {
        alpha: settings.alpha,
        desynchronized: settings.desynchronized,
        will_read_frequently: settings.will_read_frequently,
        display_p3: settings.color_space == PredefinedColorSpace::DisplayP3,
    })
}

/// A context object for `canvas`, of an element or (`offscreen`) of an
/// `OffscreenCanvas`.
pub(crate) fn new_context(
    cx: &mut Cx<'_>,
    canvas: Rc<RefCell<Canvas>>,
    settings: Settings,
    element: Option<NodeId>,
    offscreen: Option<Gc<Object>>,
) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let class = if offscreen.is_some() {
        g::OFFSCREEN_CANVAS_RENDERING_CONTEXT2_D
    } else {
        g::CANVAS_RENDERING_CONTEXT2_D
    };
    let data = ContextData {
        canvas,
        element,
        offscreen,
        settings,
        colors: HashMap::new(),
        fonts: HashMap::new(),
        relative_font: None,
        gradients: HashMap::new(),
        gradients_limit: GRADIENTS_PRUNE,
        patterns: HashMap::new(),
        patterns_limit: GRADIENTS_PRUNE,
    };
    let data = cx.rt.alloc_host_data(data)?;
    Ok(cx.rt.new_host_object(realm, class, data)?)
}

/// `this` of a hand-written member: a context of either interface.
fn this_context(rt: &Runtime, call: &NativeCall) -> b::Result<Platform> {
    b::glue::this_platform(rt, call, g::CANVAS_RENDERING_CONTEXT2_D).or_else(|error| {
        b::glue::this_platform(rt, call, g::OFFSCREEN_CANVAS_RENDERING_CONTEXT2_D)
            .map_err(|_| error)
    })
}

/// The computed style of the canvas element of `element`, if there is one.
fn element_style(
    rt: &mut Runtime,
    element: Option<NodeId>,
) -> VmResult<Option<Arc<swb_style::ComputedStyle>>> {
    Ok(match element {
        Some(element) => engine_mut(rt)?.computed_style(element, None),
        None => None,
    })
}

/// The attribute change steps of `width` and `height` of a canvas element
/// (HTML: "whenever the width and height content attributes are set,
/// removed, changed, or redundantly set to the value they already have"):
/// the bitmap and the context state are reset to the new size.
pub(crate) fn size_attribute_changed(
    rt: &mut Runtime,
    element: NodeId,
    name: &QualName,
) -> VmResult<()> {
    if name.ns != ns!() || !matches!(&*name.local, "width" | "height") {
        return Ok(());
    }
    let Some(context) = side_object(rt, element, Slot::Canvas2d)? else {
        #[cfg(feature = "webgl")]
        crate::webgl::size_changed(rt, element)?;
        return Ok(());
    };
    let Some(size) = dom(rt)?.element(element).map(swb_dom::canvas_size) else {
        return Ok(());
    };
    let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(context.into()) else {
        return Ok(());
    };
    if let Ok(data) = rt.heap().generic::<ContextData>(handle)
        && let Ok(mut canvas) = data.canvas.try_borrow_mut()
    {
        canvas.set_size(size.0, size.1);
    }
    Ok(())
}

/// The `IndexSizeError` of a negative radius.
fn negative_radius(what: &str, radius: f64) -> Exception {
    Exception::dom(
        "IndexSizeError",
        format!("The {what}radius provided ({radius}) is negative."),
    )
}

/// `drawImage()` (HTML "drawImage"; the rules are Chromium's, measured: the
/// argument counts 3, 5 and 9 or more, `TypeError` for a source that is no
/// image source, `InvalidStateError` for a canvas of width or height 0,
/// nothing drawn and no error for an image that is not complete or that
/// failed, and for any number that is not finite).
fn draw_image(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    b::glue::run(
        rt,
        call,
        Context::Operation("CanvasRenderingContext2D", "drawImage"),
        g::DOM_EXCEPTION,
        |rt| {
            let this = this_context(rt, call)?;
            let count = call.argc();
            if count < 3 {
                return Err(Exception::type_error(format!(
                    "3 arguments required, but only {count} present."
                )));
            }
            if matches!(count, 4 | 6 | 7 | 8) {
                return Err(Exception::type_error(format!(
                    "Valid arities are: [3, 5, 9], but {count} arguments provided."
                )));
            }
            let first = rt.arg(call, 0);
            let source = canvas_source::source_of(rt, first)?;
            // The numbers: the extra arguments of a call with more than 9
            // are ignored (Chromium).
            let mut n = [0.0f64; 8];
            for (i, slot) in n.iter_mut().enumerate().take(count.min(9) - 1) {
                let value = rt.arg(call, i + 1);
                *slot = b::convert::unrestricted_double(rt, value)?;
            }
            let own = Rc::clone(&data_of(rt, this)?.canvas);
            let (default_size, zoom) = {
                let canvas = own
                    .try_borrow()
                    .map_err(|_| Exception::type_error("the canvas is in use"))?;
                let m = canvas.state().transform;
                let zoom = (m.a.hypot(m.b), m.c.hypot(m.d));
                ((canvas.width(), canvas.height()), zoom)
            };
            // The canvas pixels per CSS pixel of the image, for an SVG image.
            let zoom = |(width, height): (f64, f64)| match count {
                3 => zoom,
                5 => (zoom.0 * n[2] / width, zoom.1 * n[3] / height),
                _ => (zoom.0 * n[6] / n[2], zoom.1 * n[7] / n[3]),
            };
            let vector = VectorUse {
                default_size,
                zoom: &zoom,
            };
            let resolved = canvas_source::resolve(rt, &source, Some(&own), &vector)?;
            draw_resolved(rt, this, &resolved, count, n)?;
            Ok(Value::Undefined)
        },
    )
}

/// Draws the resolved source with the rectangles of the call's form.
fn draw_resolved(
    rt: &Runtime,
    this: Platform,
    resolved: &Resolved,
    count: usize,
    n: [f64; 8],
) -> b::Result<()> {
    let (nw, nh) = resolved.natural;
    let (kx, ky) = resolved.scale;
    // The source rectangle is in CSS pixels of the image; its pixels are
    // `kx` and `ky` times as many.
    let (src, dst) = match count {
        3 => ([0.0, 0.0, nw * kx, nh * ky], [n[0], n[1], nw, nh]),
        5 => ([0.0, 0.0, nw * kx, nh * ky], [n[0], n[1], n[2], n[3]]),
        _ => (
            [n[0] * kx, n[1] * ky, n[2] * kx, n[3] * ky],
            [n[4], n[5], n[6], n[7]],
        ),
    };
    with_canvas(rt, this, |canvas| match &resolved.pixels {
        Pixels::Nothing | Pixels::Transparent => {}
        Pixels::Shared(bitmap, origin_clean) => {
            let image = swb_canvas::ImageSource {
                width: bitmap.width(),
                height: bitmap.height(),
                data: bitmap.data(),
                origin_clean: *origin_clean,
            };
            canvas.draw_image(&image, src, dst);
        }
        Pixels::Own => {
            if let Some(bitmap) = canvas.snapshot() {
                let image = swb_canvas::ImageSource {
                    width: bitmap.width(),
                    height: bitmap.height(),
                    data: bitmap.data(),
                    origin_clean: canvas.origin_clean(),
                };
                canvas.draw_image(&image, src, dst);
            }
        }
    })
}

/// The canvas of a context object.
pub(crate) fn canvas_of_context(rt: &Runtime, context: Gc<Object>) -> Option<Rc<RefCell<Canvas>>> {
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(context.into())? else {
        return None;
    };
    rt.heap()
        .generic::<ContextData>(handle)
        .ok()
        .map(|data| Rc::clone(&data.canvas))
}

/// What `getContextAttributes()` returns.
fn attributes_of(rt: &Runtime, this: Platform) -> b::Result<CanvasRenderingContext2DSettings> {
    let s = data_of(rt, this)?.settings;
    Ok(CanvasRenderingContext2DSettings {
        alpha: s.alpha,
        color_space: if s.display_p3 {
            PredefinedColorSpace::DisplayP3
        } else {
            PredefinedColorSpace::Srgb
        },
        color_type: CanvasColorType::Unorm8,
        desynchronized: s.desynchronized,
        tone_mapping: CanvasToneMapping {
            mode: CanvasToneMappingMode::Standard,
        },
        will_read_frequently: s.will_read_frequently,
    })
}

// ----- text -----

/// The canvas font of a parsed `font` value (swb's text crate generic
/// families and the canvas crate's spec).
pub(crate) fn font_spec(font: &swb_style::CanvasFont) -> FontSpec {
    use swb_style::{FontFamily, FontStyle, GenericFamily as G};
    FontSpec {
        slant: match font.style {
            FontStyle::Normal => Slant::Normal,
            FontStyle::Italic => Slant::Italic,
            FontStyle::Oblique => Slant::Oblique,
        },
        small_caps: font.small_caps,
        weight: font.weight,
        stretch: font.stretch,
        size: font.size,
        families: font
            .families
            .iter()
            .map(|family| match family {
                FontFamily::Named(name) => Family::Named(Arc::clone(name)),
                FontFamily::Generic(generic) => Family::Generic(match generic {
                    G::Serif => swb_text::GenericFamily::Serif,
                    G::SansSerif => swb_text::GenericFamily::SansSerif,
                    G::Monospace => swb_text::GenericFamily::Monospace,
                    G::Cursive => swb_text::GenericFamily::Cursive,
                    G::Fantasy => swb_text::GenericFamily::Fantasy,
                    G::SystemUi => swb_text::GenericFamily::SystemUi,
                    G::Math => swb_text::GenericFamily::Math,
                    G::Emoji => swb_text::GenericFamily::Emoji,
                }),
            })
            .collect(),
        text: font.text.clone(),
    }
}

/// True if the value of a `font` can depend on the style of the canvas
/// element: it has a unit or a keyword relative to the parent's font (a
/// false positive only costs a style lookup).
fn font_is_relative(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if [
        "larger", "smaller", "bolder", "lighter", "calc", "var(", "%",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        return true;
    }
    // A unit after a number: `1em`, `2.5ex`, `1rem`, `3lh`.
    let bytes = lower.as_bytes();
    bytes.iter().enumerate().any(|(i, &c)| {
        let after_number = i > 0 && (bytes[i - 1].is_ascii_digit() || bytes[i - 1] == b'.');
        after_number
            && c.is_ascii_alphabetic()
            && [
                "em", "ex", "ch", "lh", "rem", "rex", "rch", "rlh", "cap", "ic",
            ]
            .iter()
            .any(|unit| lower[i..].starts_with(unit))
    })
}

/// The font of the string `value` for the element `element` of the page, or
/// `None` if it is not a valid `font` value.
pub(crate) fn parse_font(
    rt: &mut Runtime,
    element: Option<NodeId>,
    value: &str,
) -> VmResult<Option<FontSpec>> {
    let parent = match element {
        Some(element) if font_is_relative(value) => engine_mut(rt)?.computed_style(element, None),
        _ => None,
    };
    let parent = parent.unwrap_or_else(swb_style::ComputedStyle::initial);
    Ok(swb_style::parse_canvas_font(value, &parent).map(|font| font_spec(&font)))
}

/// The setter of `font`: a valid value replaces the font, any other string
/// keeps the old one. Parsed values that do not depend on the element are
/// cached by string; the last one that does (`1em`) is cached with the style
/// that it was parsed against.
fn set_font(rt: &mut Runtime, this: Platform, value: &str) -> b::Result<()> {
    let data = data_of(rt, this)?;
    let element = data.element;
    let spec = if let Some(spec) = data.fonts.get(value) {
        Some(Rc::clone(spec))
    } else if font_is_relative(value) {
        let parent = element_style(rt, element)?.unwrap_or_else(swb_style::ComputedStyle::initial);
        let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
        match &data.relative_font {
            Some((text, style, spec)) if text == value && Arc::ptr_eq(style, &parent) => {
                Some(Rc::clone(spec))
            }
            _ => {
                let parsed = swb_style::parse_canvas_font(value, &parent)
                    .map(|font| Rc::new(font_spec(&font)));
                if let Some(spec) = &parsed {
                    data.relative_font = Some((value.to_owned(), parent, Rc::clone(spec)));
                }
                parsed
            }
        }
    } else {
        let parsed = parse_font(rt, element, value)?.map(Rc::new);
        if let Some(spec) = &parsed {
            let data = b::glue::generic_data_mut::<ContextData>(rt, this)?;
            if data.fonts.len() >= FONT_CACHE_ENTRIES {
                data.fonts.clear();
            }
            data.fonts.insert(value.to_owned(), Rc::clone(spec));
        }
        parsed
    };
    if let Some(spec) = spec {
        with_canvas(rt, this, |c| c.state_mut().text.font = spec)?;
    }
    Ok(())
}

/// `fillText(text, x, y, maxWidth)`: the text drawn with the page's fonts
/// (ADR 0051 section 13).
fn fill_text(
    rt: &mut Runtime,
    this: Platform,
    text: &str,
    (x, y): (f64, f64),
    max_width: Option<f64>,
) -> b::Result<()> {
    effects::with_text(rt, this, &mut |canvas, fonts, rtl| {
        canvas.fill_text(fonts, text, x, y, max_width, rtl);
    })
}

/// A 2D canvas element as a texture source (WebGL 2 §5.14.8): its size and
/// a handle to read the region of an upload from (no pixels are copied
/// before the region is known). A canvas without a 2D context is
/// transparent black.
#[cfg(feature = "webgl")]
pub(crate) struct CanvasSource {
    /// The width in pixels.
    pub(crate) width: u32,
    /// The height in pixels.
    pub(crate) height: u32,
    canvas: Option<Rc<RefCell<Canvas>>>,
}

#[cfg(feature = "webgl")]
impl CanvasSource {
    /// The RGBA pixels of the window `[x0, y0, x1, y1)` (clipped to the
    /// canvas), rows top first, premultiplied or straight.
    pub(crate) fn read(&self, window: [u32; 4], premultiplied: bool) -> b::Result<Vec<u8>> {
        let [x0, y0, x1, y1] = window;
        let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let bytes = w as usize * h as usize * 4;
        let Some(canvas) = &self.canvas else {
            return Ok(vec![0; bytes]);
        };
        let canvas = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !premultiplied {
            let mut out = vec![0; bytes];
            canvas.read_pixels(i64::from(x0), i64::from(y0), w, h, &mut out);
            return Ok(out);
        }
        let Some(pixmap) = canvas.snapshot() else {
            return Ok(vec![0; bytes]);
        };
        Ok(crop_rgba(pixmap.data(), pixmap.width(), [x0, y0, x1, y1]))
    }
}

/// The window `[x0, y0, x1, y1)` of RGBA pixels `width` wide; a part outside
/// `data` stays transparent black.
#[cfg(feature = "webgl")]
pub(crate) fn crop_rgba(data: &[u8], width: u32, window: [u32; 4]) -> Vec<u8> {
    let [x0, y0, x1, y1] = window;
    let (w, h) = (
        x1.saturating_sub(x0) as usize,
        y1.saturating_sub(y0) as usize,
    );
    let mut out = Vec::with_capacity(w * h * 4);
    for y in y0 as usize..y0 as usize + h {
        let start = (y * width as usize + x0 as usize) * 4;
        match data.get(start..start + w * 4) {
            Some(row) => out.extend_from_slice(row),
            None => out.resize(out.len() + w * 4, 0),
        }
    }
    out
}

/// The canvas element `node` as a texture source. A canvas that is not
/// origin-clean is a `SecurityError` (WebGL 1 §5.14.8).
#[cfg(feature = "webgl")]
pub(crate) fn canvas_source(rt: &mut Runtime, node: NodeId) -> b::Result<CanvasSource> {
    let (w, h) = dom(rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    let canvas = crate::canvas_offscreen::element_canvas(rt, node)?;
    let Some(canvas) = canvas else {
        return Ok(CanvasSource {
            width: w,
            height: h,
            canvas: None,
        });
    };
    let (width, height) = {
        let c = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !c.origin_clean() {
            return Err(Exception::security(
                "The canvas has been tainted by cross-origin data.",
            ));
        }
        (c.width(), c.height())
    };
    Ok(CanvasSource {
        width,
        height,
        canvas: Some(canvas),
    })
}

/// True if the canvas element `node` was drawn on and its 2D context has no
/// `willReadFrequently`. Chromium holds such a bitmap in the GPU, and
/// `texSubImage2D` has other rules for it
/// (`webgl::Context::canvas_sub_image_pair`; Chrome 159, measured with 11
/// kinds of canvases).
#[cfg(feature = "webgl")]
pub(crate) fn is_drawn(rt: &mut Runtime, node: NodeId) -> b::Result<bool> {
    if let Some(context) = side_object(rt, node, Slot::Canvas2d)?
        && let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(context.into())
        && let Ok(data) = rt.heap().generic::<ContextData>(handle)
        && data.settings.will_read_frequently
    {
        return Ok(false);
    }
    let canvas = crate::canvas_offscreen::element_canvas(rt, node)?;
    Ok(canvas.is_some_and(|canvas| canvas.try_borrow().is_ok_and(|c| c.drawn())))
}

/// The canvas of an `OffscreenCanvas` with a 2D context as a texture source;
/// a canvas that is not origin-clean is a `SecurityError`.
#[cfg(feature = "webgl")]
pub(crate) fn offscreen_source(canvas: Rc<RefCell<Canvas>>) -> b::Result<CanvasSource> {
    let (width, height) = {
        let c = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !c.origin_clean() {
            return Err(Exception::security(
                "The canvas has been tainted by cross-origin data.",
            ));
        }
        (c.width(), c.height())
    };
    Ok(CanvasSource {
        width,
        height,
        canvas: Some(canvas),
    })
}

// ----- ImageData -----

/// The bytes of an image of `w` by `h` pixels, or the `RangeError` of
/// Chromium when the script heap cannot hold them.
fn image_bytes(rt: &mut Runtime, w: u32, h: u32) -> b::Result<usize> {
    let out_of_memory = || Exception::range_error("Out of memory at ImageData creation");
    let bytes = u64::from(w) * u64::from(h) * 4;
    let bytes = usize::try_from(bytes).map_err(|_| out_of_memory())?;
    if !rt.array_buffer_fits(bytes) {
        return Err(out_of_memory());
    }
    Ok(bytes)
}

/// The absolute size of a `createImageData` or `getImageData` argument,
/// or the `IndexSizeError` for 0.
fn side(value: i32, what: &str) -> b::Result<u32> {
    if value == 0 {
        return Err(Exception::dom(
            "IndexSizeError",
            format!("The source {what} is 0."),
        ));
    }
    Ok(value.unsigned_abs())
}

/// A new `ImageData` of `w` by `h` transparent pixels.
fn new_image_data(cx: &mut Cx<'_>, w: u32, h: u32, display_p3: bool) -> b::Result<Gc<Object>> {
    let bytes = image_bytes(cx.rt, w, h)?;
    let mut zeros = Vec::new();
    zeros
        .try_reserve_exact(bytes)
        .map_err(|_| Exception::range_error("Out of memory at ImageData creation"))?;
    zeros.resize(bytes, 0u8);
    let realm = cx.realm();
    crate::image_data::create(cx.rt, realm, w, h, display_p3, zeros)
}

/// `putImageData()` with the dirty rectangle `dirty` (the whole image
/// without one).
fn put(
    cx: &mut Cx<'_>,
    this: Platform,
    image_data: Platform,
    (dx, dy): (i32, i32),
    dirty: Option<(i32, i32, i32, i32)>,
) -> b::Result<()> {
    let _ = data_of(cx.rt, this)?;
    let Some(pixels) = crate::image_data::pixels_of(cx.rt, image_data.object)? else {
        return Err(Exception::NotOfType("ImageData".into()));
    };
    // A detached buffer puts nothing (HTML: "If data's buffer is detached,
    // throw an InvalidStateError"; Chromium draws nothing).
    if pixels.bytes.is_empty() {
        return Err(Exception::dom(
            "InvalidStateError",
            "The source data has been detached.",
        ));
    }
    let size = (pixels.width, pixels.height);
    let dirty = dirty.map_or(
        (0, 0, i64::from(pixels.width), i64::from(pixels.height)),
        |(x, y, w, h)| (i64::from(x), i64::from(y), i64::from(w), i64::from(h)),
    );
    with_canvas(cx.rt, this, |c| {
        c.write_pixels(&pixels.bytes, size, (i64::from(dx), i64::from(dy)), dirty);
    })
}

#[cfg(test)]
mod tests {
    use super::font_is_relative;

    #[test]
    fn only_fonts_with_relative_units_ask_for_the_elements_style() {
        for relative in [
            "1em serif",
            "2.5EX serif",
            "larger serif",
            "bold 120% serif",
            "1rem a",
        ] {
            assert!(font_is_relative(relative), "{relative}");
        }
        for absolute in [
            "8px \"Press Start 2P\", monospace",
            "12pt system-ui",
            "bold 16px sans-serif",
            "italic 10px Emoji",
            "9px 'Exo 2'",
        ] {
            assert!(!font_is_relative(absolute), "{absolute}");
        }
    }
}
