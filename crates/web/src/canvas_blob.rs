//! `toDataURL`, `toBlob` and `convertToBlob` (HTML "serializing bitmaps",
//! <https://html.spec.whatwg.org/multipage/canvas.html#serialising-bitmaps-to-a-file>).
//! The types are PNG, JPEG (quality as given, 0.92 by default) and lossless
//! WebP; another type gives PNG.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{Canvas, Pixmap};
use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, ScriptError, Value};

use crate::bindings::{self as b, Cx, Exception};
use crate::canvas_source;
use crate::event_loop::{Task, queue_task};
use crate::file_api::{BlobBytes, BlobData, new_blob_object};
use crate::generated::types::{BlobCallback, ImageEncodeOptions};
use crate::state::{dom, engine_mut, state_mut};

/// What a serialization reads.
enum Subject {
    /// The canvas of a 2D context.
    Canvas(Rc<RefCell<Canvas>>),
    /// The drawing buffer of a WebGL canvas, charged to its canvas (for an
    /// `OffscreenCanvas`, the canvas without a bitmap that it keeps).
    #[cfg(feature = "webgl")]
    Drawing(Drawing, Rc<RefCell<Canvas>>),
    /// A canvas without a bitmap: transparent, of this size.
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

/// The canvas of an element, `None` for a size of 0.
fn element_subject(rt: &mut Runtime, node: NodeId) -> b::Result<Option<Subject>> {
    let size = dom(rt)?
        .element(node)
        .map_or((300, 150), swb_dom::canvas_size);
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
        && !canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?
            .origin_clean()
    {
        return Err(Exception::security(message));
    }
    Ok(())
}

/// The JPEG or WebP of the pixels of `canvas` (or of `drawing`), charged to
/// the canvas's work budget.
fn encode_lossy(
    rt: &mut Runtime,
    canvas: &Rc<RefCell<Canvas>>,
    drawing: Option<&Arc<Pixmap>>,
    mime: &'static str,
    quality: Option<f64>,
) -> b::Result<Option<Encoded>> {
    let pixels = {
        let canvas = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        let Some(pixels) = drawing.cloned().or_else(|| canvas.snapshot()) else {
            return Ok(None);
        };
        let allowed = match drawing {
            Some(pixels) => canvas.encode_allowed_of(pixels),
            None => canvas.encode_allowed(),
        };
        if !allowed {
            return Ok(None);
        }
        pixels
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
        let lossy = match subject {
            Subject::Canvas(canvas) => encode_lossy(rt, canvas, None, mime, quality)?,
            #[cfg(feature = "webgl")]
            Subject::Drawing(drawing, canvas) => {
                encode_lossy(rt, canvas, Some(&drawing.pixels), mime, quality)?
            }
            // A canvas without a context: transparent pixels of its size.
            Subject::Blank(size) => {
                let Some(budget) = engine_mut(rt)?.canvas_budget() else {
                    return Ok(None);
                };
                let blank = canvas_source::new_canvas(rt, &budget, *size, false);
                encode_lossy(rt, &Rc::new(RefCell::new(blank)), None, mime, quality)?
            }
        };
        if lossy.is_some() {
            return Ok(lossy);
        }
    }
    let png = match subject {
        Subject::Canvas(canvas) => canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?
            .to_png(),
        #[cfg(feature = "webgl")]
        Subject::Drawing(drawing, canvas) => {
            let canvas = canvas
                .try_borrow()
                .map_err(|_| Exception::type_error("the canvas is in use"))?;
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

/// A `Blob` of `realm` with the file.
fn blob_of(rt: &mut Runtime, realm: u32, file: Encoded) -> b::Result<Gc<Object>> {
    new_blob_object(
        rt,
        realm,
        BlobData {
            bytes: BlobBytes::from_vec(file.bytes),
            kind: file.mime.to_owned(),
            file: None,
        },
    )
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
    check_clean(
        &subject,
        "Failed to execute 'toDataURL' on 'HTMLCanvasElement': Tainted canvases may not be exported.",
    )?;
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
        Some(file) => Some(blob_of(cx.rt, realm, file)?),
        None => None,
    };
    let event_loop = &mut state_mut(cx.rt)?.event_loop;
    let id = event_loop.next_blob;
    event_loop.next_blob += 1;
    event_loop.blobs.insert(id, (callback, blob));
    queue_task(cx.rt, Task::CanvasBlob(id))?;
    Ok(())
}

/// The task of a `toBlob()` call: calls its callback with the blob or
/// `null`. An exception is reported.
pub(crate) fn run_blob(rt: &mut Runtime, id: u64) -> Result<(), ScriptError> {
    let Ok(state) = state_mut(rt) else {
        return Ok(());
    };
    let Some((callback, blob)) = state.event_loop.blobs.remove(&id) else {
        return Ok(());
    };
    b::keep(rt, Value::Object(callback.0));
    if let Some(blob) = blob {
        b::keep(rt, Value::Object(blob));
    }
    let argument = blob.map_or(Value::Null, Value::Object);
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

/// The blob of `convertToBlob()`; errors reject the promise.
pub(crate) fn offscreen_blob(
    rt: &mut Runtime,
    realm: u32,
    canvas: &Rc<RefCell<Canvas>>,
    options: &ImageEncodeOptions,
) -> b::Result<Gc<Object>> {
    let (width, height) = {
        let c = canvas
            .try_borrow()
            .map_err(|_| Exception::type_error("the canvas is in use"))?;
        (c.width(), c.height())
    };
    if width == 0 || height == 0 {
        return Err(Exception::dom(
            "IndexSizeError",
            "The size of the OffscreenCanvas is zero.",
        ));
    }
    let subject = Subject::Canvas(Rc::clone(canvas));
    check_clean(&subject, "Tainted canvases may not be exported.")?;
    let file = encode(rt, &subject, &options.type_, options.quality)?
        .ok_or_else(|| Exception::dom("EncodingError", "The canvas could not be encoded."))?;
    blob_of(rt, realm, file)
}

/// The blob of `convertToBlob()` of an `OffscreenCanvas` with a WebGL
/// context: the file of `pixels`, its drawing buffer. `canvas` is the
/// canvas (without a bitmap) of the `OffscreenCanvas`, for the budgets.
#[cfg(feature = "webgl")]
pub(crate) fn drawing_blob(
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
    let file = encode(rt, &subject, &options.type_, options.quality)?
        .ok_or_else(|| Exception::dom("EncodingError", "The canvas could not be encoded."))?;
    blob_of(rt, realm, file)
}
