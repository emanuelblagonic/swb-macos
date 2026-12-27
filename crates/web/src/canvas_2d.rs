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

mod path_members;
mod pattern;
mod styles;
mod text_members;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{
    Canvas, Composite, Family, FontCaps, FontKerning, FontSpec, FontStretch, Gradient, Length,
    LineCap, LineJoin, Matrix, Quality, Slant, TextAlign, TextBaseline, TextDirection,
    TextRendering,
};
use swb_dom::{NodeId, QualName, ns};
use swb_js::{Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmResult};
use swb_style::Color;

use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    CanvasColorType, CanvasDirection, CanvasFontKerning, CanvasFontStretch, CanvasFontVariantCaps,
    CanvasLineCap, CanvasLineJoin, CanvasRenderingContext2DSettings, CanvasTextAlign,
    CanvasTextBaseline, CanvasTextRendering, CanvasToneMapping, CanvasToneMappingMode,
    DOMMatrix2DInit, ImageDataSettings, ImageSmoothingQuality, PredefinedColorSpace,
};
use crate::state::{Slot, WebState, dom, engine_mut, set_side_object, side_object};
use styles::{Which, get_style, new_gradient, set_style};

/// The most entries of the cache of parsed `font` strings of a context; a
/// full cache starts over.
const FONT_CACHE_ENTRIES: usize = 256;

/// The data of a context object.
pub(crate) struct ContextData {
    canvas: Rc<RefCell<Canvas>>,
    /// The canvas element.
    element: NodeId,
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
    /// The `CanvasPattern` objects that `fillStyle` was set to, as
    /// `gradients` (`styles::remember_pattern`).
    patterns: HashMap<usize, Gc<Object>>,
    /// The size at which the table of patterns is pruned next.
    patterns_limit: usize,
}

#[derive(Clone, Copy, Debug)]
struct Settings {
    alpha: bool,
    desynchronized: bool,
    will_read_frequently: bool,
    display_p3: bool,
}

impl GenericData for ContextData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for object in self.gradients.values().chain(self.patterns.values()) {
            tracer.object(*object);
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
    if let Some(context) = side_object(cx.rt, node, Slot::Canvas2d)? {
        return Ok(Some(context));
    }
    let realm = cx.realm();
    let options = match options {
        Value::Undefined | Value::Null | Value::Object(_) => options,
        // Chromium ignores options that are no dictionary (`'x'`, `5`).
        _ => Value::Undefined,
    };
    let settings = CanvasRenderingContext2DSettings::from_js(cx.rt, realm, options)?;
    let size = dom(cx.rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    let Some(canvas) = engine_mut(cx.rt)?.new_canvas(node, size, !settings.alpha) else {
        return Ok(None);
    };
    let data = ContextData {
        canvas,
        element: node,
        settings: Settings {
            alpha: settings.alpha,
            desynchronized: settings.desynchronized,
            will_read_frequently: settings.will_read_frequently,
            display_p3: settings.color_space == PredefinedColorSpace::DisplayP3,
        },
        colors: HashMap::new(),
        fonts: HashMap::new(),
        relative_font: None,
        gradients: HashMap::new(),
        gradients_limit: GRADIENTS_PRUNE,
        patterns: HashMap::new(),
        patterns_limit: GRADIENTS_PRUNE,
    };
    let data = cx.rt.alloc_host_data(data)?;
    let context = cx
        .rt
        .new_host_object(realm, g::CANVAS_RENDERING_CONTEXT2_D, data)?;
    set_side_object(cx.rt, node, Slot::Canvas2d, context)?;
    Ok(Some(context))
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

// ----- drawImage -----

/// The type that Chromium names in the `TypeError` of a `drawImage` source
/// that is no image source.
const PATTERN_SOURCE_TYPE: &str = "(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)";

/// The type that Chromium names in the `TypeError` of a `drawImage` source
/// that is no image source.
const IMAGE_SOURCE_TYPE: &str = "(CSSImageValue or HTMLImageElement or SVGImageElement or HTMLVideoElement or HTMLCanvasElement or ImageBitmap or OffscreenCanvas or VideoFrame)";

/// The member that takes the image: Chromium's messages differ by it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceUse {
    DrawImage,
    CreatePattern,
}

impl SourceUse {
    /// The type that the `TypeError` of a source that is no image source
    /// names (the order of the names is Chromium's, measured).
    fn source_type(self) -> &'static str {
        match self {
            SourceUse::DrawImage => IMAGE_SOURCE_TYPE,
            SourceUse::CreatePattern => PATTERN_SOURCE_TYPE,
        }
    }

    /// The `InvalidStateError` message of an image in the broken state.
    fn broken_message(self) -> &'static str {
        match self {
            SourceUse::DrawImage => "The HTMLImageElement provided is in the 'broken' state.",
            SourceUse::CreatePattern => "Source image is in the 'broken' state.",
        }
    }
}

/// What the first argument of `drawImage` is.
enum DrawSource {
    /// An `HTMLCanvasElement`.
    Canvas(NodeId),
    /// An `HTMLImageElement`.
    Image(NodeId),
    /// A source that draws nothing without an error (an `HTMLVideoElement`:
    /// video frames are not drawn yet).
    Nothing,
}

/// The kind of source of the value, or the `TypeError` for any other value.
fn draw_source(rt: &Runtime, value: Value, usage: SourceUse) -> b::Result<DrawSource> {
    if rt.implements(value, g::HTML_CANVAS_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_CANVAS_ELEMENT, "HTMLCanvasElement")?;
        return Ok(DrawSource::Canvas(node));
    }
    if rt.implements(value, g::HTML_IMAGE_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_IMAGE_ELEMENT, "HTMLImageElement")?;
        return Ok(DrawSource::Image(node));
    }
    if rt.implements(value, g::HTML_VIDEO_ELEMENT) {
        return Ok(DrawSource::Nothing);
    }
    Err(Exception::NotOfType(usage.source_type().into()))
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

/// The pixels and size of the source, copied out of the document state so
/// that the draw does not hold borrows of it.
struct Resolved {
    /// The size that the 3 and 5 argument forms draw at, in CSS pixels.
    natural: (f64, f64),
    /// Source pixels per CSS pixel along x and y (the density of an image).
    scale: (f64, f64),
    /// Which pixels.
    pixels: ResolvedPixels,
}

enum ResolvedPixels {
    /// The pixels are the destination canvas's own.
    Own,
    /// The pixels of a bitmap with the canvas's origin-clean flag.
    Shared(Arc<swb_canvas::Pixmap>, bool),
    /// Nothing to draw (no bitmap, no image).
    Nothing,
}

/// Finds the pixels of the source. A canvas of width or height 0 is an
/// `InvalidStateError`.
fn resolve_source(
    rt: &mut Runtime,
    this: Platform,
    source: &DrawSource,
    usage: SourceUse,
) -> b::Result<Resolved> {
    let nothing = |natural: (f64, f64)| Resolved {
        natural,
        scale: (1.0, 1.0),
        pixels: ResolvedPixels::Nothing,
    };
    match source {
        DrawSource::Nothing => Ok(nothing((0.0, 0.0))),
        DrawSource::Canvas(node) => {
            let (w, h) = dom(rt)?
                .element(*node)
                .map_or((300, 150), swb_dom::canvas_size);
            if w == 0 || h == 0 {
                return Err(Exception::dom(
                    "InvalidStateError",
                    "The image argument is a canvas element with a width or height of 0.",
                ));
            }
            let natural = (f64::from(w), f64::from(h));
            #[cfg(feature = "webgl")]
            if let Some(image) = crate::webgl::canvas_image(rt, *node)? {
                // A WebGL canvas: its drawing buffer now (ADR 0060 section
                // 4), which can be smaller than the canvas.
                let Some(pixels) = image.pixels else {
                    return Ok(nothing(natural));
                };
                let scale = (
                    f64::from(pixels.width()) / natural.0,
                    f64::from(pixels.height()) / natural.1,
                );
                return Ok(Resolved {
                    natural,
                    scale,
                    pixels: ResolvedPixels::Shared(pixels, true),
                });
            }
            let Some(context) = side_object(rt, *node, Slot::Canvas2d)? else {
                // A canvas that never made a context is transparent.
                return Ok(nothing(natural));
            };
            let Some(canvas) = canvas_of_context(rt, context) else {
                return Ok(nothing(natural));
            };
            if Rc::ptr_eq(&canvas, &data_of(rt, this)?.canvas) {
                return Ok(Resolved {
                    natural,
                    scale: (1.0, 1.0),
                    pixels: ResolvedPixels::Own,
                });
            }
            let canvas = canvas
                .try_borrow()
                .map_err(|_| Exception::type_error("the canvas is in use"))?;
            let pixels = canvas.snapshot().map_or(ResolvedPixels::Nothing, |bitmap| {
                ResolvedPixels::Shared(bitmap, canvas.origin_clean())
            });
            Ok(Resolved {
                natural,
                scale: (1.0, 1.0),
                pixels,
            })
        }
        DrawSource::Image(node) => {
            let image = match engine_mut(rt)?.image_pixels(*node) {
                crate::ImageDraw::Pixels(image) => image,
                crate::ImageDraw::Nothing => return Ok(nothing((0.0, 0.0))),
                // HTML: an image in the "broken" state is an
                // `InvalidStateError` (Chromium, measured).
                crate::ImageDraw::Broken => {
                    return Err(Exception::dom("InvalidStateError", usage.broken_message()));
                }
            };
            let clean = image.origin_clean;
            let natural = (f64::from(image.width), f64::from(image.height));
            let scale = (
                f64::from(image.pixels.width()) / natural.0.max(1.0),
                f64::from(image.pixels.height()) / natural.1.max(1.0),
            );
            Ok(Resolved {
                natural,
                scale,
                pixels: ResolvedPixels::Shared(image.pixels, clean),
            })
        }
    }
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
            let this = b::glue::this_platform(rt, call, g::CANVAS_RENDERING_CONTEXT2_D)?;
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
            let source = draw_source(rt, first, SourceUse::DrawImage)?;
            // The numbers: the extra arguments of a call with more than 9
            // are ignored (Chromium).
            let mut n = [0.0f64; 8];
            for (i, slot) in n.iter_mut().enumerate().take(count.min(9) - 1) {
                let value = rt.arg(call, i + 1);
                *slot = b::convert::unrestricted_double(rt, value)?;
            }
            let resolved = resolve_source(rt, this, &source, SourceUse::DrawImage)?;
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
        ResolvedPixels::Nothing => {}
        ResolvedPixels::Shared(bitmap, origin_clean) => {
            let image = swb_canvas::ImageSource {
                width: bitmap.width(),
                height: bitmap.height(),
                data: bitmap.data(),
                origin_clean: *origin_clean,
            };
            canvas.draw_image(&image, src, dst);
        }
        ResolvedPixels::Own => {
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
        let parent = engine_mut(rt)?
            .computed_style(element, None)
            .unwrap_or_else(swb_style::ComputedStyle::initial);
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
        let parsed = parse_font(rt, Some(element), value)?.map(Rc::new);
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
        with_canvas(rt, this, |c| c.state_mut().text.set_font(spec))?;
    }
    Ok(())
}

// ----- toDataURL -----

/// `toDataURL()` of the canvas element `node`: `data:,` for a canvas of size
/// 0 (HTML), a `SecurityError` for a canvas that is not origin-clean, else
/// the PNG of the bitmap (a canvas without a context is transparent). Every
/// `type` gives a PNG: the standard says so for a type that is not
/// supported, and swb has no other encoder. `data:,` also for a bitmap that
/// swb does not have (past a limit) or that the task's work does not allow
/// to encode.
pub(crate) fn to_data_url(cx: &mut Cx<'_>, node: NodeId) -> b::Result<String> {
    let (w, h) = dom(cx.rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    if w == 0 || h == 0 {
        return Ok("data:,".to_owned());
    }
    #[cfg(feature = "webgl")]
    if let Some(image) = crate::webgl::canvas_image(cx.rt, node)? {
        // A WebGL canvas: the PNG of its drawing buffer now (ADR 0060
        // section 4), charged to the document's canvas budget.
        let png = match (image.pixels, image.canvas) {
            (Some(pixels), Some(canvas)) => canvas
                .try_borrow()
                .map_err(|_| Exception::type_error("the canvas is in use"))?
                .png_of(&pixels),
            _ => engine_mut(cx.rt)?.blank_canvas_png((w, h)),
        };
        return Ok(data_url(png));
    }
    let canvas =
        side_object(cx.rt, node, Slot::Canvas2d)?.and_then(|c| canvas_of_context(cx.rt, c));
    let png = if let Some(canvas) = canvas {
        let canvas = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        if !canvas.origin_clean() {
            return Err(Exception::dom(
                "SecurityError",
                "Failed to execute 'toDataURL' on 'HTMLCanvasElement': Tainted canvases may not be exported.",
            ));
        }
        canvas.to_png()
    } else {
        // No bitmap: the PNG of a transparent image, charged to the
        // document's work budget.
        engine_mut(cx.rt)?.blank_canvas_png((w, h))
    };
    Ok(data_url(png))
}

/// The `data:` URL of a PNG file; `data:,` without one.
fn data_url(png: Option<Vec<u8>>) -> String {
    png.map_or_else(
        || "data:,".to_owned(),
        |png| {
            format!(
                "data:image/png;base64,{}",
                crate::base64::encode_bytes(&png)
            )
        },
    )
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

impl g::canvas_rendering_context2_d::CanvasRenderingContext2DImpl for WebState {
    fn canvas(cx: &mut Cx<'_>, this: Platform) -> b::Result<NodeId> {
        Ok(data_of(cx.rt, this)?.element)
    }

    fn global_alpha(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().global_alpha)
    }

    fn set_global_alpha(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.set_global_alpha(value))
    }

    fn global_composite_operation(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().composite.name().to_owned())
    }

    fn set_global_composite_operation(
        cx: &mut Cx<'_>,
        this: Platform,
        value: String,
    ) -> b::Result<()> {
        if let Some(op) = Composite::from_name(&value) {
            with_canvas(cx.rt, this, |c| c.state_mut().composite = op)?;
        }
        Ok(())
    }

    fn image_smoothing_enabled(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        with_canvas(cx.rt, this, |c| c.state().smoothing)
    }

    fn set_image_smoothing_enabled(cx: &mut Cx<'_>, this: Platform, value: bool) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().smoothing = value)
    }

    fn image_smoothing_quality(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<ImageSmoothingQuality> {
        with_canvas(cx.rt, this, |c| match c.state().smoothing_quality {
            Quality::Low => ImageSmoothingQuality::Low,
            Quality::Medium => ImageSmoothingQuality::Medium,
            Quality::High => ImageSmoothingQuality::High,
        })
    }

    fn set_image_smoothing_quality(
        cx: &mut Cx<'_>,
        this: Platform,
        value: ImageSmoothingQuality,
    ) -> b::Result<()> {
        let quality = match value {
            ImageSmoothingQuality::Low => Quality::Low,
            ImageSmoothingQuality::Medium => Quality::Medium,
            ImageSmoothingQuality::High => Quality::High,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().smoothing_quality = quality)
    }

    fn fill_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        get_style(rt, call, Which::Fill)
    }

    fn set_fill_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        set_style(rt, call, Which::Fill)
    }

    fn stroke_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        get_style(rt, call, Which::Stroke)
    }

    fn set_stroke_style(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        set_style(rt, call, Which::Stroke)
    }

    // ----- line styles -----

    fn line_width(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().line.width())
    }

    fn set_line_width(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().line.set_width(value))
    }

    fn line_cap(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasLineCap> {
        with_canvas(cx.rt, this, |c| match c.state().line.cap {
            LineCap::Butt => CanvasLineCap::Butt,
            LineCap::Round => CanvasLineCap::Round,
            LineCap::Square => CanvasLineCap::Square,
        })
    }

    fn set_line_cap(cx: &mut Cx<'_>, this: Platform, value: CanvasLineCap) -> b::Result<()> {
        let cap = match value {
            CanvasLineCap::Butt => LineCap::Butt,
            CanvasLineCap::Round => LineCap::Round,
            CanvasLineCap::Square => LineCap::Square,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().line.cap = cap)
    }

    fn line_join(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasLineJoin> {
        with_canvas(cx.rt, this, |c| match c.state().line.join {
            LineJoin::Miter => CanvasLineJoin::Miter,
            LineJoin::Round => CanvasLineJoin::Round,
            LineJoin::Bevel => CanvasLineJoin::Bevel,
        })
    }

    fn set_line_join(cx: &mut Cx<'_>, this: Platform, value: CanvasLineJoin) -> b::Result<()> {
        let join = match value {
            CanvasLineJoin::Miter => LineJoin::Miter,
            CanvasLineJoin::Round => LineJoin::Round,
            CanvasLineJoin::Bevel => LineJoin::Bevel,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().line.join = join)
    }

    fn miter_limit(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().line.miter_limit())
    }

    fn set_miter_limit(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().line.set_miter_limit(value))
    }

    fn line_dash_offset(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        with_canvas(cx.rt, this, |c| c.state().line.dash_offset())
    }

    fn set_line_dash_offset(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.state_mut().line.set_dash_offset(value))
    }

    fn set_line_dash(cx: &mut Cx<'_>, this: Platform, segments: Vec<f64>) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.set_line_dash(&segments))
    }

    fn get_line_dash(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<f64>> {
        with_canvas(cx.rt, this, |c| c.state().line.dash().to_vec())
    }

    fn stroke_rect(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.stroke_rect(x, y, w, h))
    }

    fn get_context_attributes(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<CanvasRenderingContext2DSettings> {
        let s = data_of(cx.rt, this)?.settings;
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

    fn save(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::save)
    }

    fn restore(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::restore)
    }

    fn reset(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::reset)
    }

    fn is_context_lost(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<bool> {
        Ok(false)
    }

    fn scale(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.scale(x, y))
    }

    fn rotate(cx: &mut Cx<'_>, this: Platform, angle: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.rotate(angle))
    }

    fn translate(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.translate(x, y))
    }

    fn transform(
        cx: &mut Cx<'_>,
        this: Platform,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |canvas| {
            canvas.transform(&Matrix::new(a, b, c, d, e, f));
        })
    }

    fn get_transform(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let values = with_canvas(cx.rt, this, |c| c.state().transform.values())?;
        let realm = cx.realm();
        Ok(crate::dom_matrix::new_matrix_2d(cx.rt, realm, values)?)
    }

    fn set_transform_1(
        cx: &mut Cx<'_>,
        this: Platform,
        a: f64,
        b: f64,
        c: f64,
        d: f64,
        e: f64,
        f: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |canvas| {
            canvas.set_transform(&Matrix::new(a, b, c, d, e, f));
        })
    }

    fn set_transform_2(
        cx: &mut Cx<'_>,
        this: Platform,
        transform: DOMMatrix2DInit,
    ) -> b::Result<()> {
        let [a, b, c, d, e, f] = crate::dom_matrix::values_of_2d_init(&transform)?;
        with_canvas(cx.rt, this, |canvas| {
            canvas.set_transform(&Matrix::new(a, b, c, d, e, f));
        })
    }

    fn reset_transform(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.set_transform(&Matrix::IDENTITY))
    }

    fn clear_rect(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.clear_rect(x, y, w, h))
    }

    fn fill_rect(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64, w: f64, h: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.fill_rect(x, y, w, h))
    }

    fn draw_image(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        draw_image(rt, call)
    }

    fn create_linear_gradient(
        cx: &mut Cx<'_>,
        this: Platform,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> b::Result<Gc<Object>> {
        new_gradient(cx, this, Gradient::linear(x0, y0, x1, y1))
    }

    /// A negative radius is an `IndexSizeError`.
    fn create_radial_gradient(
        cx: &mut Cx<'_>,
        this: Platform,
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> b::Result<Gc<Object>> {
        for r in [r0, r1] {
            if r < 0.0 {
                return Err(negative_radius("", r));
            }
        }
        new_gradient(cx, this, Gradient::radial(x0, y0, r0, x1, y1, r1))
    }

    fn create_conic_gradient(
        cx: &mut Cx<'_>,
        this: Platform,
        start_angle: f64,
        x: f64,
        y: f64,
    ) -> b::Result<Gc<Object>> {
        new_gradient(cx, this, Gradient::conic(start_angle, x, y))
    }

    fn begin_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::begin_path)
    }

    // ----- text -----

    fn font(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().text.font_text())
    }

    fn set_font(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        set_font(cx.rt, this, &value)
    }

    fn text_align(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasTextAlign> {
        with_canvas(cx.rt, this, |c| match c.state().text.align {
            TextAlign::Start => CanvasTextAlign::Start,
            TextAlign::End => CanvasTextAlign::End,
            TextAlign::Left => CanvasTextAlign::Left,
            TextAlign::Right => CanvasTextAlign::Right,
            TextAlign::Center => CanvasTextAlign::Center,
        })
    }

    fn set_text_align(cx: &mut Cx<'_>, this: Platform, value: CanvasTextAlign) -> b::Result<()> {
        let align = match value {
            CanvasTextAlign::Start => TextAlign::Start,
            CanvasTextAlign::End => TextAlign::End,
            CanvasTextAlign::Left => TextAlign::Left,
            CanvasTextAlign::Right => TextAlign::Right,
            CanvasTextAlign::Center => TextAlign::Center,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.align = align)
    }

    fn text_baseline(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasTextBaseline> {
        with_canvas(cx.rt, this, |c| match c.state().text.baseline {
            TextBaseline::Top => CanvasTextBaseline::Top,
            TextBaseline::Hanging => CanvasTextBaseline::Hanging,
            TextBaseline::Middle => CanvasTextBaseline::Middle,
            TextBaseline::Alphabetic => CanvasTextBaseline::Alphabetic,
            TextBaseline::Ideographic => CanvasTextBaseline::Ideographic,
            TextBaseline::Bottom => CanvasTextBaseline::Bottom,
        })
    }

    fn set_text_baseline(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasTextBaseline,
    ) -> b::Result<()> {
        let baseline = match value {
            CanvasTextBaseline::Top => TextBaseline::Top,
            CanvasTextBaseline::Hanging => TextBaseline::Hanging,
            CanvasTextBaseline::Middle => TextBaseline::Middle,
            CanvasTextBaseline::Alphabetic => TextBaseline::Alphabetic,
            CanvasTextBaseline::Ideographic => TextBaseline::Ideographic,
            CanvasTextBaseline::Bottom => TextBaseline::Bottom,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.baseline = baseline)
    }

    /// Chromium (measured): `inherit` reads back as the element's direction.
    fn direction(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasDirection> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.direction)?;
        Ok(match value {
            TextDirection::Ltr => CanvasDirection::Ltr,
            TextDirection::Rtl => CanvasDirection::Rtl,
            TextDirection::Inherit => {
                let element = data_of(cx.rt, this)?.element;
                let rtl = engine_mut(cx.rt)?
                    .computed_style(element, None)
                    .is_some_and(|style| style.direction == swb_style::Direction::Rtl);
                if rtl {
                    CanvasDirection::Rtl
                } else {
                    CanvasDirection::Ltr
                }
            }
        })
    }

    fn set_direction(cx: &mut Cx<'_>, this: Platform, value: CanvasDirection) -> b::Result<()> {
        let direction = match value {
            CanvasDirection::Ltr => TextDirection::Ltr,
            CanvasDirection::Rtl => TextDirection::Rtl,
            CanvasDirection::Inherit => TextDirection::Inherit,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.direction = direction)
    }

    fn fill_text(
        cx: &mut Cx<'_>,
        this: Platform,
        text: String,
        x: f64,
        y: f64,
        max_width: Option<f64>,
    ) -> b::Result<()> {
        text_members::fill_text(cx.rt, this, &text, (x, y), max_width)
    }

    fn stroke_text(
        cx: &mut Cx<'_>,
        this: Platform,
        text: String,
        x: f64,
        y: f64,
        max_width: Option<f64>,
    ) -> b::Result<()> {
        text_members::stroke_text(cx.rt, this, &text, (x, y), max_width)
    }

    fn measure_text(cx: &mut Cx<'_>, this: Platform, text: String) -> b::Result<Gc<Object>> {
        text_members::measure_text(cx, this, &text)
    }

    fn lang(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| {
            c.state()
                .text
                .style
                .lang
                .as_deref()
                .map_or_else(|| "inherit".to_owned(), str::to_owned)
        })
    }

    /// Chromium (measured): setting `lang` builds the font again from the
    /// string of `font`, so `fontStretch` and a `fontVariantCaps` other than
    /// `small-caps` are lost.
    fn set_lang(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        let lang = (value != "inherit").then(|| Rc::from(value.as_str()));
        with_canvas(cx.rt, this, |c| {
            let style = &mut c.state_mut().text.style;
            style.lang = lang;
            style.stretch = FontStretch::Normal;
            if style.caps != FontCaps::SmallCaps {
                style.caps = FontCaps::Normal;
            }
        })
    }

    fn letter_spacing(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().text.style.letter_spacing.text())
    }

    fn set_letter_spacing(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Some(length) = Length::parse(&value) {
            with_canvas(cx.rt, this, |c| {
                c.state_mut().text.style.letter_spacing = length;
            })?;
        }
        Ok(())
    }

    fn word_spacing(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        with_canvas(cx.rt, this, |c| c.state().text.style.word_spacing.text())
    }

    fn set_word_spacing(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Some(length) = Length::parse(&value) {
            with_canvas(cx.rt, this, |c| {
                c.state_mut().text.style.word_spacing = length;
            })?;
        }
        Ok(())
    }

    fn font_kerning(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasFontKerning> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.kerning)?;
        Ok(match value {
            FontKerning::Auto => CanvasFontKerning::Auto,
            FontKerning::Normal => CanvasFontKerning::Normal,
            FontKerning::None => CanvasFontKerning::None,
        })
    }

    fn set_font_kerning(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasFontKerning,
    ) -> b::Result<()> {
        let kerning = match value {
            CanvasFontKerning::Auto => FontKerning::Auto,
            CanvasFontKerning::Normal => FontKerning::Normal,
            CanvasFontKerning::None => FontKerning::None,
        };
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.kerning = kerning)
    }

    fn font_stretch(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasFontStretch> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.stretch)?;
        Ok(text_members::stretch_of(value))
    }

    fn set_font_stretch(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasFontStretch,
    ) -> b::Result<()> {
        let stretch = text_members::stretch_value(value);
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.stretch = stretch)
    }

    fn font_variant_caps(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasFontVariantCaps> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.caps)?;
        Ok(text_members::caps_of(value))
    }

    fn set_font_variant_caps(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasFontVariantCaps,
    ) -> b::Result<()> {
        let caps = text_members::caps_value(value);
        with_canvas(cx.rt, this, |c| c.state_mut().text.style.caps = caps)
    }

    fn text_rendering(cx: &mut Cx<'_>, this: Platform) -> b::Result<CanvasTextRendering> {
        let value = with_canvas(cx.rt, this, |c| c.state().text.style.rendering)?;
        Ok(match value {
            TextRendering::Auto => CanvasTextRendering::Auto,
            TextRendering::OptimizeSpeed => CanvasTextRendering::OptimizeSpeed,
            TextRendering::OptimizeLegibility => CanvasTextRendering::OptimizeLegibility,
            TextRendering::GeometricPrecision => CanvasTextRendering::GeometricPrecision,
        })
    }

    fn set_text_rendering(
        cx: &mut Cx<'_>,
        this: Platform,
        value: CanvasTextRendering,
    ) -> b::Result<()> {
        let rendering = match value {
            CanvasTextRendering::Auto => TextRendering::Auto,
            CanvasTextRendering::OptimizeSpeed => TextRendering::OptimizeSpeed,
            CanvasTextRendering::OptimizeLegibility => TextRendering::OptimizeLegibility,
            CanvasTextRendering::GeometricPrecision => TextRendering::GeometricPrecision,
        };
        with_canvas(cx.rt, this, |c| {
            c.state_mut().text.style.rendering = rendering;
        })
    }

    fn create_pattern(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        pattern::create_pattern(rt, call)
    }

    fn fill(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::fill(rt, call)
    }

    fn stroke(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::stroke(rt, call)
    }

    fn clip(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::clip(rt, call)
    }

    fn is_point_in_path(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::is_point_in_path(rt, call)
    }

    fn is_point_in_stroke(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
        path_members::is_point_in_stroke(rt, call)
    }

    fn round_rect(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        radii: Value,
    ) -> b::Result<()> {
        let radii = crate::canvas_path2d::read_radii(cx.rt, radii, [x, y, w, h])?;
        if let Some(radii) = radii {
            with_canvas(cx.rt, this, |c| c.round_rect((x, y, w, h), radii))?;
        }
        Ok(())
    }

    fn close_path(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        with_canvas(cx.rt, this, Canvas::close_path)
    }

    fn move_to(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.move_to(x, y))
    }

    fn line_to(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.line_to(x, y))
    }

    fn quadratic_curve_to(
        cx: &mut Cx<'_>,
        this: Platform,
        cpx: f64,
        cpy: f64,
        x: f64,
        y: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.quadratic_curve_to(cpx, cpy, x, y))
    }

    fn bezier_curve_to(
        cx: &mut Cx<'_>,
        this: Platform,
        cp1x: f64,
        cp1y: f64,
        cp2x: f64,
        cp2y: f64,
        x: f64,
        y: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| {
            c.bezier_curve_to(cp1x, cp1y, cp2x, cp2y, x, y);
        })
    }

    fn arc_to(
        cx: &mut Cx<'_>,
        this: Platform,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        radius: f64,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.arc_to((x1, y1), (x2, y2), radius))?
            .map_err(|_| negative_radius("", radius))
    }

    fn rect(cx: &mut Cx<'_>, this: Platform, x: f64, y: f64, w: f64, h: f64) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| c.rect(x, y, w, h))
    }

    fn arc(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
        counterclockwise: bool,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| {
            c.arc((x, y), radius, (start_angle, end_angle), counterclockwise)
        })?
        .map_err(|_| negative_radius("", radius))
    }

    fn ellipse(
        cx: &mut Cx<'_>,
        this: Platform,
        x: f64,
        y: f64,
        radius_x: f64,
        radius_y: f64,
        rotation: f64,
        start_angle: f64,
        end_angle: f64,
        counterclockwise: bool,
    ) -> b::Result<()> {
        with_canvas(cx.rt, this, |c| {
            c.ellipse(
                (x, y),
                (radius_x, radius_y),
                rotation,
                (start_angle, end_angle),
                counterclockwise,
            )
        })?
        .map_err(|_| {
            if radius_x < 0.0 {
                negative_radius("major-axis ", radius_x)
            } else {
                negative_radius("minor-axis ", radius_y)
            }
        })
    }

    /// `createImageData(sw, sh)`: negative sizes count by their absolute
    /// value.
    fn create_image_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        sw: i32,
        sh: i32,
        settings: ImageDataSettings,
    ) -> b::Result<Gc<Object>> {
        let _ = data_of(cx.rt, this)?;
        let (w, h) = (side(sw, "width")?, side(sh, "height")?);
        let p3 = settings.color_space == Some(PredefinedColorSpace::DisplayP3);
        new_image_data(cx, w, h, p3)
    }

    fn create_image_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        image_data: Platform,
    ) -> b::Result<Gc<Object>> {
        let _ = data_of(cx.rt, this)?;
        let Some(pixels) = crate::image_data::pixels_of(cx.rt, image_data.object)? else {
            return Err(Exception::NotOfType("ImageData".into()));
        };
        new_image_data(cx, pixels.width, pixels.height, pixels.display_p3)
    }

    /// `getImageData(sx, sy, sw, sh)`: a negative size flips the rectangle.
    fn get_image_data(
        cx: &mut Cx<'_>,
        this: Platform,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        settings: ImageDataSettings,
    ) -> b::Result<Gc<Object>> {
        // The origin-clean flag comes first (Chromium, measured: a tainted
        // canvas answers `getImageData(0, 0, 0, 1)` with a `SecurityError`,
        // not an `IndexSizeError`).
        if !with_canvas(cx.rt, this, |c| c.origin_clean())? {
            return Err(Exception::security(
                "The canvas has been tainted by cross-origin data.",
            ));
        }
        let (w, h) = (side(sw, "width")?, side(sh, "height")?);
        let x = if sw < 0 {
            i64::from(sx) + i64::from(sw)
        } else {
            i64::from(sx)
        };
        let y = if sh < 0 {
            i64::from(sy) + i64::from(sh)
        } else {
            i64::from(sy)
        };
        let bytes = image_bytes(cx.rt, w, h)?;
        let mut out = Vec::new();
        out.try_reserve_exact(bytes)
            .map_err(|_| Exception::range_error("Out of memory at ImageData creation"))?;
        out.resize(bytes, 0u8);
        with_canvas(cx.rt, this, |c| c.read_pixels(x, y, w, h, &mut out))?;
        let p3 = settings.color_space == Some(PredefinedColorSpace::DisplayP3);
        let realm = cx.realm();
        crate::image_data::create(cx.rt, realm, w, h, p3, out)
    }

    fn put_image_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        image_data: Platform,
        dx: i32,
        dy: i32,
    ) -> b::Result<()> {
        put(cx, this, image_data, (dx, dy), None)
    }

    fn put_image_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        image_data: Platform,
        dx: i32,
        dy: i32,
        dirty_x: i32,
        dirty_y: i32,
        dirty_width: i32,
        dirty_height: i32,
    ) -> b::Result<()> {
        put(
            cx,
            this,
            image_data,
            (dx, dy),
            Some((dirty_x, dirty_y, dirty_width, dirty_height)),
        )
    }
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
