//! The image sources of the canvas APIs (HTML "`CanvasImageSource`",
//! <https://html.spec.whatwg.org/multipage/canvas.html#canvasimagesource>):
//! what `drawImage`, `createPattern` and `createImageBitmap` read from a
//! `<canvas>`, `<img>` or `<video>` element, an `ImageBitmap` or an
//! `OffscreenCanvas`. A `<video>` element gives the frame that it shows now
//! (ADR 0181); one without a frame draws nothing. An SVG image is drawn at the
//! size at which it shows on the canvas ([`VectorUse`]), so that it stays
//! sharp; an SVG `image` element draws nothing.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{ByteCharge, Canvas, DocumentCanvasState, Pixmap};
use swb_dom::NodeId;
use swb_js::{Runtime, Value};

use crate::bindings::{self as b, Exception};
use crate::canvas_offscreen::OffscreenPixels;
use crate::generated as g;
use crate::reach::collect_canvases;
use crate::state::{dom, engine_mut};

/// The type that Chromium names in the `TypeError` of a `drawImage` source
/// that is no image source.
const IMAGE_SOURCE_TYPE: &str = "(CSSImageValue or HTMLImageElement or SVGImageElement or HTMLVideoElement or HTMLCanvasElement or ImageBitmap or OffscreenCanvas or VideoFrame)";

/// The fewest heap bytes allocated since the last collection that make a
/// full canvas budget collect again.
const GC_RETRY_BYTES: usize = 1 << 20;

/// Runs a collection, so that the pixels of dead bitmaps, patterns and
/// canvases leave the canvas budget (also of canvas elements that left the
/// document: [`collect_canvases`]); true if it ran. It does not run again
/// before the script has allocated a part of the heap or of the budget, so
/// that a page that really is over its budget does not collect at each call.
///
/// The caller must hold no object that only its Rust locals reach.
pub(crate) fn collect_for_canvases(rt: &mut Runtime, budget: &DocumentCanvasState) -> bool {
    let heap = rt.heap();
    if !budget.collection_pays()
        && heap.allocated_since_gc() < (heap.heap_size() / 16).max(GC_RETRY_BYTES)
    {
        return false;
    }
    budget.collected();
    if let Err(error) = collect_canvases(rt) {
        log::warn!("the search for dropped canvases failed: {error:?}");
    }
    true
}

/// [`DocumentCanvasState::charge`], after a collection if the budget is
/// full.
pub(crate) fn charge(
    rt: &mut Runtime,
    budget: &DocumentCanvasState,
    bytes: u64,
) -> Option<ByteCharge> {
    budget.charge(bytes).or_else(|| {
        collect_for_canvases(rt, budget)
            .then(|| budget.charge(bytes))
            .flatten()
    })
}

/// [`Canvas::new`], after a collection if the budget is full.
pub(crate) fn new_canvas(
    rt: &mut Runtime,
    budget: &DocumentCanvasState,
    (width, height): (u32, u32),
    opaque: bool,
) -> Canvas {
    let mut canvas = Canvas::new(width, height, opaque, budget);
    if canvas.lacks_bitmap() && collect_for_canvases(rt, budget) {
        canvas.set_size(width, height);
    }
    canvas
}

/// The pixels at exactly the size `size`: themselves, or a scaled copy (a video whose pixels are not
/// square, a reduced frame, a large SVG image). `opaque`: the pixels have no alpha. `None` when the
/// copy cannot be made (the canvas budget).
pub(crate) fn at_size(
    rt: &mut Runtime,
    pixels: Arc<Pixmap>,
    size: (u32, u32),
    opaque: bool,
) -> b::Result<Option<Arc<Pixmap>>> {
    if (pixels.width(), pixels.height()) == size {
        return Ok(Some(pixels));
    }
    let Some(budget) = engine_mut(rt)?.canvas_budget() else {
        return Ok(None);
    };
    let mut canvas = new_canvas(rt, &budget, size, opaque);
    let image = swb_canvas::ImageSource {
        width: pixels.width(),
        height: pixels.height(),
        data: pixels.data(),
        origin_clean: true,
    };
    let from = [0.0, 0.0, f64::from(image.width), f64::from(image.height)];
    let to = [0.0, 0.0, f64::from(size.0), f64::from(size.1)];
    canvas.draw_image(&image, from, to);
    Ok(canvas.snapshot())
}

/// [`DocumentCanvasState::blank`], after a collection if the budget is full.
pub(crate) fn blank(
    rt: &mut Runtime,
    budget: &DocumentCanvasState,
    (width, height): (u32, u32),
) -> Option<Arc<Pixmap>> {
    budget.blank(width, height).or_else(|| {
        collect_for_canvases(rt, budget)
            .then(|| budget.blank(width, height))
            .flatten()
    })
}

/// What a value that is an image source refers to.
pub(crate) enum Source {
    /// An `HTMLCanvasElement`.
    Canvas(NodeId),
    /// An `HTMLImageElement`.
    Image(NodeId),
    /// An `ImageBitmap`: its pixels, `None` after `close()`.
    Bitmap(Option<(Arc<Pixmap>, bool)>),
    /// An `OffscreenCanvas` without a WebGL context.
    Offscreen(Rc<RefCell<Canvas>>),
    /// An `OffscreenCanvas` of this size with a WebGL context (the context
    /// object).
    #[cfg(feature = "webgl")]
    OffscreenGl(swb_js::Gc<swb_js::Object>, (u32, u32)),
    /// An `HTMLVideoElement`.
    Video(NodeId),
    /// A source that draws nothing without an error (an SVG `image`).
    Nothing,
}

/// The kind of source of the value, or the `TypeError` for any other value.
pub(crate) fn source_of(rt: &Runtime, value: Value) -> b::Result<Source> {
    if rt.implements(value, g::HTML_CANVAS_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_CANVAS_ELEMENT, "HTMLCanvasElement")?;
        return Ok(Source::Canvas(node));
    }
    if rt.implements(value, g::HTML_IMAGE_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_IMAGE_ELEMENT, "HTMLImageElement")?;
        return Ok(Source::Image(node));
    }
    if rt.implements(value, g::HTML_VIDEO_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_VIDEO_ELEMENT, "HTMLVideoElement")?;
        return Ok(Source::Video(node));
    }
    if rt.implements(value, g::SVG_IMAGE_ELEMENT) {
        return Ok(Source::Nothing);
    }
    if let Some(bitmap) = crate::canvas_bitmap::pixels_of(rt, value) {
        return Ok(Source::Bitmap(bitmap));
    }
    match crate::canvas_offscreen::pixels_of(rt, value) {
        Some(OffscreenPixels::Detached) => return Ok(Source::Bitmap(None)),
        Some(OffscreenPixels::Canvas(canvas)) => return Ok(Source::Offscreen(canvas)),
        #[cfg(feature = "webgl")]
        Some(OffscreenPixels::WebGl(context, size)) => {
            return Ok(Source::OffscreenGl(context, size));
        }
        None => {}
    }
    Err(Exception::NotOfType(IMAGE_SOURCE_TYPE.into()))
}

/// The pixels and size of a source, copied out of the document state so that
/// a draw does not hold borrows of it.
pub(crate) struct Resolved {
    /// The size that the source draws at, in CSS pixels.
    pub(crate) natural: (f64, f64),
    /// Source pixels per CSS pixel along x and y (the density of an image).
    pub(crate) scale: (f64, f64),
    /// Which pixels.
    pub(crate) pixels: Pixels,
}

/// The pixels of a resolved source.
pub(crate) enum Pixels {
    /// The pixels are the destination canvas's own.
    Own,
    /// The pixels of a bitmap with its origin-clean flag.
    Shared(Arc<Pixmap>, bool),
    /// No bitmap: a canvas without a context (transparent black).
    Transparent,
    /// Nothing to draw (no image).
    Nothing,
}

/// The `InvalidStateError` of a canvas source without a size.
fn empty_canvas() -> Exception {
    Exception::dom(
        "InvalidStateError",
        "The image argument is a canvas element with a width or height of 0.",
    )
}

/// The pixels of a canvas, `Own` if it is `own`.
fn of_canvas(
    canvas: &Rc<RefCell<Canvas>>,
    own: Option<&Rc<RefCell<Canvas>>>,
) -> b::Result<Resolved> {
    let is_own = own.is_some_and(|own| Rc::ptr_eq(own, canvas));
    let canvas = canvas
        .try_borrow()
        .map_err(|_| Exception::type_error("the canvas is in use"))?;
    let (w, h) = (canvas.width(), canvas.height());
    if w == 0 || h == 0 {
        return Err(empty_canvas());
    }
    let pixels = if is_own {
        Pixels::Own
    } else {
        canvas.snapshot().map_or(Pixels::Transparent, |bitmap| {
            Pixels::Shared(bitmap, canvas.origin_clean())
        })
    };
    Ok(Resolved {
        natural: (f64::from(w), f64::from(h)),
        scale: (1.0, 1.0),
        pixels,
    })
}

/// The default size of an image (<https://www.w3.org/TR/css-images-3/#default-object-size>).
pub(crate) const DEFAULT_SIZE: (u32, u32) = (300, 150);

/// How a caller draws an SVG image.
pub(crate) struct VectorUse<'a> {
    /// The size of one that has none, in CSS pixels: that of the canvas.
    pub(crate) default_size: (u32, u32),
    /// The pixels per CSS pixel of the image along x and y that the caller needs, from the size
    /// of the image.
    pub(crate) zoom: &'a dyn Fn((f64, f64)) -> (f64, f64),
}

/// Finds the pixels of the source; `own` is the canvas that draws, `vector` says how it draws an
/// SVG image.
pub(crate) fn resolve(
    rt: &mut Runtime,
    source: &Source,
    own: Option<&Rc<RefCell<Canvas>>>,
    vector: &VectorUse<'_>,
) -> b::Result<Resolved> {
    let nothing = |natural: (f64, f64)| Resolved {
        natural,
        scale: (1.0, 1.0),
        pixels: Pixels::Nothing,
    };
    match source {
        Source::Nothing => Ok(nothing((0.0, 0.0))),
        Source::Bitmap(bitmap) => {
            let Some((pixels, clean)) = bitmap else {
                return Err(Exception::dom(
                    "InvalidStateError",
                    "The image source is detached",
                ));
            };
            Ok(Resolved {
                natural: (f64::from(pixels.width()), f64::from(pixels.height())),
                scale: (1.0, 1.0),
                pixels: Pixels::Shared(Arc::clone(pixels), *clean),
            })
        }
        Source::Offscreen(canvas) => of_canvas(canvas, own),
        #[cfg(feature = "webgl")]
        Source::OffscreenGl(context, (w, h)) => {
            if *w == 0 || *h == 0 {
                return Err(empty_canvas());
            }
            let image = crate::webgl::offscreen_image(rt, *context);
            Ok(of_drawing_buffer(image, (f64::from(*w), f64::from(*h))))
        }
        Source::Canvas(node) => of_element(rt, *node, own),
        Source::Image(node) => of_image(rt, *node, vector),
        // HTML "check the usability of the image argument": a video without
        // a frame (its `readyState` is `HAVE_NOTHING` or `HAVE_METADATA`) is
        // "bad" and draws nothing.
        Source::Video(node) => Ok(match engine_mut(rt)?.video_pixels(*node) {
            Some(crate::VideoPixels { image: frame, .. }) => {
                let natural = (f64::from(frame.width), f64::from(frame.height));
                Resolved {
                    natural,
                    scale: (
                        f64::from(frame.pixels.width()) / natural.0.max(1.0),
                        f64::from(frame.pixels.height()) / natural.1.max(1.0),
                    ),
                    pixels: Pixels::Shared(frame.pixels, frame.origin_clean),
                }
            }
            None => nothing((0.0, 0.0)),
        }),
    }
}

/// [`resolve`] of a `<canvas>` element.
fn of_element(
    rt: &mut Runtime,
    node: NodeId,
    own: Option<&Rc<RefCell<Canvas>>>,
) -> b::Result<Resolved> {
    let (w, h) = dom(rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
    if w == 0 || h == 0 {
        return Err(empty_canvas());
    }
    let natural = (f64::from(w), f64::from(h));
    let resolved = |pixels| Resolved {
        natural,
        scale: (1.0, 1.0),
        pixels,
    };
    #[cfg(feature = "webgl")]
    if let Some(image) = crate::webgl::canvas_image(rt, node)? {
        return Ok(of_drawing_buffer(Some(image), natural));
    }
    match crate::canvas_offscreen::element_canvas(rt, node)? {
        Some(canvas) => of_canvas(&canvas, own),
        // A canvas that never made a context is transparent.
        None => Ok(resolved(Pixels::Transparent)),
    }
}

/// [`resolve`] of a canvas of the size `natural` with a WebGL context: its
/// drawing buffer now (ADR 0060 section 4), which can be smaller than the
/// canvas. Without pixels (a lost context) the canvas is transparent.
#[cfg(feature = "webgl")]
fn of_drawing_buffer(image: Option<crate::webgl::CanvasImage>, natural: (f64, f64)) -> Resolved {
    let Some(pixels) = image.and_then(|image| image.pixels) else {
        return Resolved {
            natural,
            scale: (1.0, 1.0),
            pixels: Pixels::Transparent,
        };
    };
    let scale = (
        f64::from(pixels.width()) / natural.0,
        f64::from(pixels.height()) / natural.1,
    );
    Resolved {
        natural,
        scale,
        pixels: Pixels::Shared(pixels, true),
    }
}

/// [`resolve`] of an `<img>` element.
fn of_image(rt: &mut Runtime, node: NodeId, vector: &VectorUse<'_>) -> b::Result<Resolved> {
    let nothing = Resolved {
        natural: (0.0, 0.0),
        scale: (1.0, 1.0),
        pixels: Pixels::Nothing,
    };
    let default_size = (vector.default_size.0 as f32, vector.default_size.1 as f32);
    let image = match engine_mut(rt)?.image_pixels(node, default_size) {
        crate::ImageDraw::Pixels(image) => image,
        crate::ImageDraw::Vector(image) => {
            let natural = (f64::from(image.width), f64::from(image.height));
            let zoom = (vector.zoom)(natural);
            // `as u32` saturates and makes 0 of a NaN: a size without pixels.
            let size = (
                (natural.0 * zoom.0.abs()).round() as u32,
                (natural.1 * zoom.1.abs()).round() as u32,
            );
            let drawn = engine_mut(rt)?.vector_pixels(node, image, size);
            // A large image takes long.
            rt.check_time()?;
            let Some(drawn) = drawn else {
                return Ok(nothing);
            };
            let scale = (
                f64::from(drawn.pixels.width()) / natural.0,
                f64::from(drawn.pixels.height()) / natural.1,
            );
            return Ok(Resolved {
                natural,
                scale,
                pixels: Pixels::Shared(drawn.pixels, drawn.origin_clean),
            });
        }
        crate::ImageDraw::Nothing => return Ok(nothing),
        // HTML: an image in the "broken" state is an `InvalidStateError`
        // (Chromium, measured).
        crate::ImageDraw::Broken => {
            return Err(Exception::dom(
                "InvalidStateError",
                "The HTMLImageElement provided is in the 'broken' state.",
            ));
        }
    };
    let natural = (f64::from(image.width), f64::from(image.height));
    let scale = (
        f64::from(image.pixels.width()) / natural.0.max(1.0),
        f64::from(image.pixels.height()) / natural.1.max(1.0),
    );
    Ok(Resolved {
        natural,
        scale,
        pixels: Pixels::Shared(image.pixels, image.origin_clean),
    })
}
