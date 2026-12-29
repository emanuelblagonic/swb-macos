//! `toDataURL` and `toBlob` (HTML "serializing bitmaps",
//! <https://html.spec.whatwg.org/multipage/canvas.html#serialising-bitmaps-to-a-file>;
//! ADR 0071 section 6). The types are PNG, JPEG (quality as given, 0.92 by
//! default; transparent pixels are black) and lossless WebP; another type
//! gives PNG. The bytes are not Chromium's: a script that decodes the file
//! gets the pixels (JPEG within its loss; Chromium's WebP is lossy).
//!
//! `toBlob` encodes at the call and calls the callback in a later task of
//! the event loop ([`Task::CanvasBlob`]), with `null` when there is no file.
//! `convertToBlob()` of an `OffscreenCanvas` encodes at the call and settles
//! its promise in such a task too (Chromium 148, measured: after a
//! `setTimeout(0)`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{Canvas, Pixmap};
use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, ScriptError, Value};

use crate::bindings::{self as b, Cx, Exception};
use crate::event_loop::{BlobWait, Task, page_now};
use crate::file_api::{BlobBytes, BlobData, new_blob_object};
use crate::generated::types::{BlobCallback, ImageEncodeOptions};
use crate::state::{dom, engine_mut, state_mut};

/// The memory that the JPEG encoder holds besides the bitmap: the RGB copy
/// (3 bytes) and the file (2 at most, measured on noise).
const JPEG_BYTES_PER_PIXEL: u64 = 5;

/// The memory that the WebP encoder holds besides the bitmap: the straight
/// RGBA copy (4 bytes), its working arrays and the file (measured: a peak of
/// 16 bytes a pixel with the 4 of the input, on noise).
const WEBP_BYTES_PER_PIXEL: u64 = 12;

/// The time between a `toBlob()` call and its callback's task, in ms of page
/// time.
const BLOB_DELAY_MS: f64 = 2.0;

/// What a serialization reads.
enum Subject {
    /// The canvas of a 2D context.
    Canvas(Rc<RefCell<Canvas>>),
    /// The drawing buffer of a WebGL canvas, charged to its canvas (for an
    /// `OffscreenCanvas`, the canvas without a bitmap that it keeps).
    #[cfg(feature = "webgl")]
    Drawing(Drawing, Rc<RefCell<Canvas>>),
    /// A canvas without a context: transparent, of this size.
    Blank((u32, u32)),
}

/// The pixels of a drawing buffer.
#[cfg(feature = "webgl")]
struct Drawing {
    /// Premultiplied.
    pixels: Arc<Pixmap>,
    /// The straight pixels of a canvas element with
    /// `premultipliedAlpha: false`: its PNG has them, so that a color under
    /// a low alpha stays (Chrome 159, measured; its `convertToBlob()` of an
    /// `OffscreenCanvas` loses the color).
    straight: Option<Arc<Vec<u8>>>,
}

/// An encoded image.
struct Encoded {
    mime: &'static str,
    bytes: Vec<u8>,
}

/// The type that a `type` argument gives.
fn mime_of(type_: &str) -> &'static str {
    if type_.eq_ignore_ascii_case("image/jpeg") {
        "image/jpeg"
    } else if type_.eq_ignore_ascii_case("image/webp") {
        "image/webp"
    } else {
        "image/png"
    }
}

/// The `quality` argument: a number from 0 to 1, else the default.
fn quality_of(value: Value) -> Option<f64> {
    value.as_number().filter(|q| (0.0..=1.0).contains(q))
}

/// The subject of the canvas element `node`, `None` for a size of 0.
fn element_subject(rt: &mut Runtime, node: NodeId) -> b::Result<Option<Subject>> {
    let size = dom(rt)?.canvas_size_of(node);
    if size.0 == 0 || size.1 == 0 {
        return Ok(None);
    }
    #[cfg(feature = "webgl")]
    if let Some(image) = crate::webgl::canvas_image(rt, node)? {
        // A WebGL canvas: its drawing buffer now (ADR 0060 section 4).
        return Ok(Some(match (image.pixels, image.canvas) {
            (Some(pixels), Some(canvas)) => {
                let straight = image.straight;
                Subject::Drawing(Drawing { pixels, straight }, canvas)
            }
            _ => Subject::Blank(size),
        }));
    }
    let canvas = crate::canvas_offscreen::element_canvas(rt, node)?;
    Ok(Some(canvas.map_or(Subject::Blank(size), Subject::Canvas)))
}

/// The `SecurityError` of a canvas that is not origin-clean.
fn check_clean(subject: &Subject, message: &'static str) -> b::Result<()> {
    if let Subject::Canvas(canvas) = subject
        && !crate::canvas_source::borrow(canvas)?.origin_clean()
    {
        return Err(Exception::dom("SecurityError", message));
    }
    Ok(())
}

/// The JPEG or WebP of the pixels of `canvas` (or of `drawing`), charged to
/// the document's work and memory budgets.
fn encode_lossy(
    rt: &mut Runtime,
    canvas: &Rc<RefCell<Canvas>>,
    drawing: Option<&Arc<Pixmap>>,
    mime: &'static str,
    quality: Option<f64>,
) -> b::Result<Option<Encoded>> {
    let bytes_per_pixel = if mime == "image/jpeg" {
        JPEG_BYTES_PER_PIXEL
    } else {
        WEBP_BYTES_PER_PIXEL
    };
    let (pixels, _charge) = {
        let canvas = crate::canvas_source::borrow(canvas)?;
        let Some(pixels) = drawing.cloned().or_else(|| canvas.snapshot()) else {
            return Ok(None);
        };
        let charge = match drawing {
            Some(pixels) => canvas.encode_allowed_of(pixels, bytes_per_pixel),
            None => canvas.encode_allowed(bytes_per_pixel),
        };
        let Some(charge) = charge else {
            return Ok(None);
        };
        (pixels, charge)
    };
    rt.check_time()?;
    let bytes = engine_mut(rt)?.encode_image(&pixels, mime, quality);
    Ok(bytes.map(|bytes| Encoded { mime, bytes }))
}

/// The file of the subject in the type `type_`, `None` for a bitmap that
/// swb does not have or that the task's work does not allow to encode.
fn encode(
    rt: &mut Runtime,
    subject: &Subject,
    type_: &str,
    quality: Option<f64>,
) -> b::Result<Option<Encoded>> {
    let mime = mime_of(type_);
    if mime != "image/png" {
        return match subject {
            Subject::Canvas(canvas) => encode_lossy(rt, canvas, None, mime, quality),
            #[cfg(feature = "webgl")]
            Subject::Drawing(drawing, canvas) => {
                encode_lossy(rt, canvas, Some(&drawing.pixels), mime, quality)
            }
            // A canvas without a context: transparent pixels of its size,
            // in a canvas that the budget holds while it is encoded.
            Subject::Blank(size) => {
                let Some(budget) = engine_mut(rt)?.canvas_budget() else {
                    return Ok(None);
                };
                let blank = crate::canvas_source::new_canvas(rt, &budget, *size, false);
                encode_lossy(rt, &Rc::new(RefCell::new(blank)), None, mime, quality)
            }
        };
    }
    let png = match subject {
        Subject::Canvas(canvas) => crate::canvas_source::borrow(canvas)?.to_png(),
        #[cfg(feature = "webgl")]
        Subject::Drawing(drawing, canvas) => {
            let canvas = crate::canvas_source::borrow(canvas)?;
            let pixels = &drawing.pixels;
            match &drawing.straight {
                Some(bytes) => canvas.png_of_straight(pixels.width(), pixels.height(), bytes),
                None => canvas.png_of(pixels),
            }
        }
        Subject::Blank(size) => engine_mut(rt)?.blank_canvas_png(*size),
    };
    Ok(png.map(|bytes| Encoded {
        mime: "image/png",
        bytes,
    }))
}

/// `toDataURL(type, quality)` of the canvas element `node`: `data:,` for a
/// canvas of size 0 (HTML), a `SecurityError` for a canvas that is not
/// origin-clean, else the file of the bitmap (a canvas without a context is
/// transparent). `data:,` also for a bitmap that swb does not have (past a
/// limit) or that the task's work does not allow to encode.
pub(crate) fn to_data_url(
    cx: &mut Cx<'_>,
    node: NodeId,
    type_: &str,
    quality: Value,
) -> b::Result<String> {
    let Some(subject) = element_subject(cx.rt, node)? else {
        return Ok("data:,".to_owned());
    };
    check_clean(&subject, "Tainted canvases may not be exported.")?;
    let file = encode(cx.rt, &subject, type_, quality_of(quality))?;
    Ok(file.map_or_else(
        || "data:,".to_owned(),
        |file| {
            format!(
                "data:{};base64,{}",
                file.mime,
                crate::base64::encode_bytes(&file.bytes)
            )
        },
    ))
}

/// `toBlob(callback, type, quality)`: the bitmap is encoded now, the
/// callback runs in a later task, with `null` if there is no file.
pub(crate) fn to_blob(
    cx: &mut Cx<'_>,
    node: NodeId,
    callback: BlobCallback,
    type_: &str,
    quality: Value,
) -> b::Result<()> {
    let subject = element_subject(cx.rt, node)?;
    if let Some(subject) = &subject {
        check_clean(subject, "Tainted canvases may not be exported.")?;
    }
    let file = match &subject {
        Some(subject) => encode(cx.rt, subject, type_, quality_of(quality))?,
        None => None,
    };
    let realm = cx.realm();
    let blob = match file {
        Some(file) => Some(new_blob_object(
            cx.rt,
            realm,
            BlobData {
                bytes: BlobBytes::from_vec(file.bytes),
                kind: file.mime.to_owned(),
                file: None,
            },
        )?),
        None => None,
    };
    queue_blob(cx.rt, BlobWait::Callback(callback), blob)
}

/// Queues the task that settles `wait` with `blob`. Chromium encodes on another thread, so
/// it runs after the timers and messages that are due at the call (measured: a
/// `setTimeout(0)` and a message come first, a timer of 30 ms later).
fn queue_blob(rt: &mut Runtime, wait: BlobWait, blob: Option<Gc<Object>>) -> b::Result<()> {
    let due = page_now(rt) + BLOB_DELAY_MS;
    let state = state_mut(rt)?;
    let id = state.event_loop.next_blob;
    state.event_loop.next_blob += 1;
    state.event_loop.blobs.insert(id, (wait, blob));
    state.event_loop.tasks.push(due, Task::CanvasBlob(id));
    Ok(())
}

/// The task of a `toBlob()` or `convertToBlob()` call: calls its callback with the blob or
/// `null`, or resolves its promise with the blob. An exception is reported.
pub(crate) fn run_blob(rt: &mut Runtime, id: u64) -> Result<(), ScriptError> {
    let Ok(state) = state_mut(rt) else {
        return Ok(());
    };
    let Some((wait, blob)) = state.event_loop.blobs.remove(&id) else {
        return Ok(());
    };
    b::keep(rt, Value::Object(wait.object()));
    if let Some(blob) = blob {
        b::keep(rt, Value::Object(blob));
    }
    let callback = match wait {
        BlobWait::Callback(callback) => callback,
        BlobWait::Promise(promise) => {
            let value = blob.map_or(Value::Undefined, Value::Object);
            return rt
                .resolve_pending_promise(promise, value)
                .map_err(crate::runtime::task_error);
        }
    };
    let argument: Value = blob.map_or(Value::Null, |blob: Gc<Object>| Value::Object(blob));
    let result = rt.call_function(Value::Object(callback.0), Value::Undefined, &[argument]);
    match result {
        Ok(_) => Ok(()),
        Err(error @ (ScriptError::Terminated(_) | ScriptError::Internal(_))) => Err(error),
        Err(error) => {
            let site = crate::errors::Site::named("a toBlob callback");
            crate::errors::report_callback(rt, callback.0, &site, &error)
                .map_err(crate::runtime::task_error)
        }
    }
}

// ----- convertToBlob -----

/// `convertToBlob(options)` of an `OffscreenCanvas` whose canvas is `canvas`: a promise that
/// resolves in a later task with a blob of the bitmap now. The errors are rejections
/// (Chromium 148, measured): `IndexSizeError` for a size of 0, `InvalidStateError` for a canvas
/// without a context, `SecurityError` for one that is not origin-clean.
pub(crate) fn convert_to_blob(
    rt: &mut Runtime,
    realm: u32,
    canvas: &Rc<RefCell<Canvas>>,
    has_context: bool,
    options: &ImageEncodeOptions,
) -> b::Result<Gc<Object>> {
    {
        let canvas = crate::canvas_source::borrow(canvas)?;
        if canvas.width() == 0 || canvas.height() == 0 {
            return Err(Exception::dom(
                "IndexSizeError",
                "The size of \"OffscreenCanvas\" is zero.",
            ));
        }
        if !has_context {
            return Err(Exception::dom(
                "InvalidStateError",
                "\"OffscreenCanvas\" has no rendering context.",
            ));
        }
        if !canvas.origin_clean() {
            return Err(Exception::dom(
                "SecurityError",
                "Tainted \"OffscreenCanvas\" may not be exported.",
            ));
        }
    }
    let subject = Subject::Canvas(Rc::clone(canvas));
    subject_to_blob(rt, realm, &subject, options)
}

/// [`convert_to_blob`] of an `OffscreenCanvas` with a WebGL context: the file
/// of `pixels`, its drawing buffer. `canvas` is the canvas (without a bitmap)
/// of the `OffscreenCanvas`, for the budgets.
#[cfg(feature = "webgl")]
pub(crate) fn drawing_to_blob(
    rt: &mut Runtime,
    realm: u32,
    pixels: Arc<Pixmap>,
    canvas: &Rc<RefCell<Canvas>>,
    options: &ImageEncodeOptions,
) -> b::Result<Gc<Object>> {
    let drawing = Drawing {
        pixels,
        straight: None,
    };
    let subject = Subject::Drawing(drawing, Rc::clone(canvas));
    subject_to_blob(rt, realm, &subject, options)
}

/// A promise that resolves in a later task with a blob of the file of
/// `subject`.
fn subject_to_blob(
    rt: &mut Runtime,
    realm: u32,
    subject: &Subject,
    options: &ImageEncodeOptions,
) -> b::Result<Gc<Object>> {
    let quality = Some(options.quality).filter(|q| (0.0..=1.0).contains(q));
    let file = encode(rt, subject, &options.type_, quality)?.ok_or_else(|| {
        Exception::dom("EncodingError", "The OffscreenCanvas could not be encoded.")
    })?;
    let blob = new_blob_object(
        rt,
        realm,
        BlobData {
            bytes: BlobBytes::from_vec(file.bytes),
            kind: file.mime.to_owned(),
            file: None,
        },
    )?;
    let promise = rt.new_pending_promise(realm)?;
    queue_blob(rt, BlobWait::Promise(promise), Some(blob))?;
    Ok(promise)
}
