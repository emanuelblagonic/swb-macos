//! The image sources of the canvas APIs (HTML "`CanvasImageSource`",
//! <https://html.spec.whatwg.org/multipage/canvas.html#canvasimagesource>):
//! what `drawImage`, `createPattern` and `createImageBitmap` read from a
//! `<canvas>`, `<img>` or `<video>` element, an `ImageBitmap` or an
//! `OffscreenCanvas`. A `<video>` element gives the frame that it shows now
//! (ADR 0181); one without a frame draws nothing, and so does an SVG image.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{ByteCharge, Canvas, DocumentCanvasState, Pixmap};
use swb_dom::NodeId;
use swb_js::{Runtime, Value};

use crate::bindings::{self as b, Exception};
use crate::canvas_offscreen::OffscreenPixels;
use crate::generated as g;
use crate::state::{Slot, dom, engine_mut, side_object};

/// The type that Chromium names in the `TypeError` of a `drawImage` source
/// that is no image source.
const IMAGE_SOURCE_TYPE: &str = "(CSSImageValue or HTMLImageElement or SVGImageElement or HTMLVideoElement or HTMLCanvasElement or ImageBitmap or OffscreenCanvas or VideoFrame)";

/// The fewest heap bytes allocated since the last collection that make a
/// full canvas budget collect again.
const GC_RETRY_BYTES: usize = 1 << 20;

/// Runs a collection, so that the pixels of dead bitmaps, patterns and
/// canvases leave the canvas budget; true if it ran. It does not run again
/// before the script has allocated a part of the heap, so that a page that
/// really is over its budget does not collect at each call.
///
/// The caller must hold no object that only its Rust locals reach.
pub(crate) fn collect_for_canvases(rt: &mut Runtime) -> bool {
    let heap = rt.heap();
    if heap.allocated_since_gc() < (heap.heap_size() / 16).max(GC_RETRY_BYTES) {
        return false;
    }
    rt.collect();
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
        collect_for_canvases(rt)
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
    if canvas.lacks_bitmap() && collect_for_canvases(rt) {
        canvas.set_size(width, height);
    }
    canvas
}

/// [`DocumentCanvasState::blank`], after a collection if the budget is full.
pub(crate) fn blank(
    rt: &mut Runtime,
    budget: &DocumentCanvasState,
    (width, height): (u32, u32),
) -> Option<Arc<Pixmap>> {
    budget.blank(width, height).or_else(|| {
        collect_for_canvases(rt)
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

/// Finds the pixels of the source; `own` is the canvas that draws.
pub(crate) fn resolve(
    rt: &mut Runtime,
    source: &Source,
    own: Option<&Rc<RefCell<Canvas>>>,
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
        Source::Image(node) => of_image(rt, *node),
        // HTML "check the usability of the image argument": a video without
        // a frame (its `readyState` is `HAVE_NOTHING` or `HAVE_METADATA`) is
        // "bad" and draws nothing.
        Source::Video(node) => Ok(match engine_mut(rt)?.video_pixels(*node) {
            Some(frame) => {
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
    let canvas = side_object(rt, node, Slot::Canvas2d)?
        .and_then(|context| crate::canvas_2d::canvas_of_context(rt, context));
    match canvas {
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
fn of_image(rt: &mut Runtime, node: NodeId) -> b::Result<Resolved> {
    let nothing = Resolved {
        natural: (0.0, 0.0),
        scale: (1.0, 1.0),
        pixels: Pixels::Nothing,
    };
    let image = match engine_mut(rt)?.image_pixels(node) {
        crate::ImageDraw::Pixels(image) => image,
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
