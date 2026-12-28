//! The image sources of the canvas APIs (HTML "`CanvasImageSource`",
//! <https://html.spec.whatwg.org/multipage/canvas.html#canvasimagesource>):
//! what `drawImage`, `createPattern` and `createImageBitmap` read from a
//! `<canvas>` or `<img>` element, a `<video>` element, an `ImageBitmap` or an
//! `OffscreenCanvas` (ADR 0071 section 8). A video gives no frame yet: it
//! draws nothing. An SVG image is drawn at the size at which it shows on the
//! canvas ([`VectorUse`]), so that it stays sharp; an SVG `image` element draws
//! nothing.
//!
//! The memory of bitmaps, patterns and canvases counts in the budget of the
//! document or the worker ([`swb_canvas::DocumentCanvasState`]). The script heap
//! sees a share of it, so that a loop that makes them collects the dead ones;
//! a full budget runs a collection once ([`collect_for_canvases`]).

use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{ByteCharge, Canvas, DocumentCanvasState, Pixmap};
use swb_dom::NodeId;
use swb_js::{Runtime, Value};

use crate::bindings::{self as b, Exception};
use crate::generated as g;
use crate::state::{Slot, dom, engine_mut, side_object};

/// The member that takes the image: Chromium's messages differ by it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceUse {
    DrawImage,
    /// `drawImage` of an `OffscreenCanvasRenderingContext2D` (Chromium 148 lists the types in
    /// the order of `createPattern`).
    DrawImageOffscreen,
    CreatePattern,
    CreateImageBitmap,
}

impl SourceUse {
    /// The type that the `TypeError` of a source that is no image source
    /// names (the order of the names is Chromium's, measured).
    fn source_type(self) -> &'static str {
        match self {
            SourceUse::DrawImage => {
                "(CSSImageValue or HTMLImageElement or SVGImageElement or HTMLVideoElement or HTMLCanvasElement or ImageBitmap or OffscreenCanvas or VideoFrame)"
            }
            SourceUse::CreatePattern | SourceUse::DrawImageOffscreen => {
                "(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)"
            }
            SourceUse::CreateImageBitmap => {
                "(Blob or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or ImageData or OffscreenCanvas or SVGImageElement or VideoFrame)"
            }
        }
    }

    /// The `InvalidStateError` message of an image in the broken state.
    fn broken_message(self) -> &'static str {
        match self {
            SourceUse::DrawImage | SourceUse::DrawImageOffscreen | SourceUse::CreateImageBitmap => {
                "The HTMLImageElement provided is in the 'broken' state."
            }
            SourceUse::CreatePattern => "Source image is in the 'broken' state.",
        }
    }
}

/// The fewest heap bytes allocated since the last collection that make a
/// full canvas budget collect again.
const GC_RETRY_BYTES: usize = 1 << 20;

/// A full canvas budget collects again only after the script has allocated this part
/// (1 / 16) of the heap since the last collection (at least [`GC_RETRY_BYTES`]).
const GC_RETRY_HEAP_DIVISOR: usize = 16;

/// The part (1 / 16) of the pixels of a bitmap, a canvas or a pattern that the object adds
/// to its heap size, so that a loop that makes them collects them (the canvas budget counts
/// all of the pixels).
pub(crate) const PIXELS_HEAP_DIVISOR: usize = 16;

/// Runs a collection, so that the pixels of dead bitmaps, patterns and
/// canvases leave the canvas budget; true if it ran. It does not run again
/// before the script has allocated a part of the heap, so that a page that
/// really is over its budget does not collect at each call.
///
/// The caller must hold no object that only its Rust locals reach.
pub(crate) fn collect_for_canvases(rt: &mut Runtime) -> bool {
    let heap = rt.heap();
    if heap.allocated_since_gc() < (heap.heap_size() / GC_RETRY_HEAP_DIVISOR).max(GC_RETRY_BYTES) {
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

/// What a value that is an image source refers to.
pub(crate) enum Source {
    /// An `HTMLCanvasElement`.
    Canvas(NodeId),
    /// An `HTMLImageElement`.
    Image(NodeId),
    /// An `ImageBitmap`: its pixels, `None` after `close()`.
    Bitmap(Option<(Arc<Pixmap>, bool)>),
    /// An `OffscreenCanvas`: its canvas, and whether it has a context.
    Offscreen(Rc<RefCell<Canvas>>, bool),
    /// An `HTMLVideoElement`: swb gives no frame, so it draws nothing.
    Video,
    /// An SVG `image` element: it draws nothing.
    Nothing,
}

/// The kind of source of the value, or the `TypeError` for any other value.
pub(crate) fn source_of(rt: &Runtime, value: Value, usage: SourceUse) -> b::Result<Source> {
    if rt.implements(value, g::HTML_CANVAS_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_CANVAS_ELEMENT, "HTMLCanvasElement")?;
        return Ok(Source::Canvas(node));
    }
    if rt.implements(value, g::HTML_IMAGE_ELEMENT) {
        let node = b::convert::node(rt, value, g::HTML_IMAGE_ELEMENT, "HTMLImageElement")?;
        return Ok(Source::Image(node));
    }
    if rt.implements(value, g::HTML_VIDEO_ELEMENT) {
        return Ok(Source::Video);
    }
    if rt.implements(value, g::SVG_IMAGE_ELEMENT) {
        return Ok(Source::Nothing);
    }
    if let Some(bitmap) = crate::canvas_bitmap::pixels_of(rt, value) {
        return Ok(Source::Bitmap(bitmap));
    }
    if let Some((canvas, has_context)) = crate::canvas_offscreen::canvas_of(rt, value) {
        return Ok(Source::Offscreen(canvas, has_context));
    }
    Err(Exception::NotOfType(usage.source_type().into()))
}

/// The pixels and size of a source, copied out of the document state so
/// that a draw does not hold borrows of it.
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

/// The `InvalidStateError` of a canvas source without a size (`what` is `a canvas` or
/// `an OffscreenCanvas`: Chromium 148 names the kind).
fn empty_canvas(what: &str) -> Exception {
    Exception::dom(
        "InvalidStateError",
        format!("The image argument is {what} element with a width or height of 0."),
    )
}

/// The canvas `canvas`, borrowed: a `TypeError` while a draw of it runs a
/// script that reaches it again.
pub(crate) fn borrow(canvas: &RefCell<Canvas>) -> b::Result<Ref<'_, Canvas>> {
    canvas
        .try_borrow()
        .map_err(|_| Exception::type_error("the canvas is in use"))
}

/// [`borrow`] for a change of the canvas.
pub(crate) fn borrow_mut(canvas: &RefCell<Canvas>) -> b::Result<RefMut<'_, Canvas>> {
    canvas
        .try_borrow_mut()
        .map_err(|_| Exception::type_error("the canvas is in use"))
}

/// The pixels of a canvas, `Own` if it is `own`.
fn of_canvas(
    canvas: &Rc<RefCell<Canvas>>,
    own: Option<&Rc<RefCell<Canvas>>>,
    what: &str,
) -> b::Result<Resolved> {
    let is_own = own.is_some_and(|own| Rc::ptr_eq(own, canvas));
    let canvas = borrow(canvas)?;
    let (w, h) = (canvas.width(), canvas.height());
    if w == 0 || h == 0 {
        return Err(empty_canvas(what));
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

/// How a caller draws an SVG image.
pub(crate) struct VectorUse<'a> {
    /// The size of one that has none, in CSS pixels: that of the canvas.
    pub(crate) default_size: (u32, u32),
    /// The pixels per CSS pixel of the image along x and y that the caller needs, from the size
    /// of the image.
    pub(crate) zoom: &'a dyn Fn((f64, f64)) -> (f64, f64),
}

/// Finds the pixels of the source; `own` is the canvas that draws, `vector` says how it draws an
/// SVG image; `usage` selects the messages of Chromium.
pub(crate) fn resolve(
    rt: &mut Runtime,
    source: &Source,
    own: Option<&Rc<RefCell<Canvas>>>,
    vector: &VectorUse<'_>,
    usage: SourceUse,
) -> b::Result<Resolved> {
    let nothing = Resolved {
        natural: (0.0, 0.0),
        scale: (1.0, 1.0),
        pixels: Pixels::Nothing,
    };
    match source {
        Source::Nothing | Source::Video => Ok(nothing),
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
        Source::Offscreen(canvas, _) => of_canvas(canvas, own, "an OffscreenCanvas"),
        Source::Canvas(node) => of_element(rt, *node, own),
        Source::Image(node) => of_image(rt, *node, vector, usage),
    }
}

/// [`resolve`] of a `<canvas>` element.
fn of_element(
    rt: &mut Runtime,
    node: NodeId,
    own: Option<&Rc<RefCell<Canvas>>>,
) -> b::Result<Resolved> {
    let (w, h) = dom(rt)?.canvas_size_of(node);
    if w == 0 || h == 0 {
        return Err(empty_canvas("a canvas"));
    }
    let natural = (f64::from(w), f64::from(h));
    #[cfg(feature = "webgl")]
    if let Some(image) = crate::webgl::canvas_image(rt, node)? {
        // A WebGL canvas: its drawing buffer now (ADR 0060 section
        // 4), which can be smaller than the canvas.
        let Some(pixels) = image.pixels else {
            return Ok(Resolved {
                natural,
                scale: (1.0, 1.0),
                pixels: Pixels::Transparent,
            });
        };
        let scale = (
            f64::from(pixels.width()) / natural.0,
            f64::from(pixels.height()) / natural.1,
        );
        return Ok(Resolved {
            natural,
            scale,
            pixels: Pixels::Shared(pixels, true),
        });
    }
    let Some(context) = side_object(rt, node, Slot::Canvas2d)? else {
        // A canvas that never made a context is transparent.
        return Ok(Resolved {
            natural,
            scale: (1.0, 1.0),
            pixels: Pixels::Transparent,
        });
    };
    match crate::canvas_2d::canvas_of_context(rt, context) {
        Some(canvas) => of_canvas(&canvas, own, "a canvas"),
        None => Ok(Resolved {
            natural,
            scale: (1.0, 1.0),
            pixels: Pixels::Transparent,
        }),
    }
}

/// [`resolve`] of an `<img>` element.
fn of_image(
    rt: &mut Runtime,
    node: NodeId,
    vector: &VectorUse<'_>,
    usage: SourceUse,
) -> b::Result<Resolved> {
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
            return Err(Exception::dom("InvalidStateError", usage.broken_message()));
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
