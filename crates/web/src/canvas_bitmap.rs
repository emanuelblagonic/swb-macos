//! `ImageBitmap` and `createImageBitmap` (HTML "images",
//! <https://html.spec.whatwg.org/multipage/imagebitmap-and-animations.html>).
//! A bitmap is an immutable set of premultiplied pixels with an origin-clean
//! flag; its bytes count in the document's canvas budget until `close()` or
//! the collection of the object.

use std::sync::Arc;

use swb_canvas::{ByteCharge, ImageSource, Pixmap};
use swb_js::{
    Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmError, VmResult,
};

use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::canvas_source::{self, Pixels};
use crate::generated as g;
use crate::generated::types::{ImageBitmapOptions, ImageOrientation, ResizeQuality};
use crate::state::{WebState, engine_mut};

/// The data of an `ImageBitmap` object.
struct BitmapData {
    /// The pixels and their origin-clean flag, `None` after `close()`.
    pixels: Option<(Arc<Pixmap>, bool)>,
    charge: Option<ByteCharge>,
}

impl GenericData for BitmapData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    /// The pixels count in the canvas budget; the heap sees a part of them,
    /// so that a loop that makes bitmaps collects them.
    fn heap_size(&self) -> usize {
        size_of::<BitmapData>() + self.pixels.as_ref().map_or(0, |p| p.0.data().len() / 16)
    }
}

/// A new `ImageBitmap` of `pixels`, `None` when the canvas budget is full.
pub(crate) fn new_bitmap(
    rt: &mut Runtime,
    realm: u32,
    pixels: Arc<Pixmap>,
    origin_clean: bool,
) -> b::Result<Option<Gc<Object>>> {
    let Some(budget) = engine_mut(rt)?.canvas_budget() else {
        return Ok(None);
    };
    let Some(charge) = canvas_source::charge(rt, &budget, pixels.data().len() as u64) else {
        return Ok(None);
    };
    let data = rt.alloc_host_data(BitmapData {
        pixels: Some((pixels, origin_clean)),
        charge: Some(charge),
    })?;
    Ok(Some(rt.new_host_object(realm, g::IMAGE_BITMAP, data)?))
}

/// The pixels of an `ImageBitmap` with their origin-clean flag; `None` after
/// `close()`.
pub(crate) type Contents = Option<(Arc<Pixmap>, bool)>;

/// The pixels of a value that is an `ImageBitmap` (`Some(None)` after
/// `close()`), `None` for another value.
pub(crate) fn pixels_of(rt: &Runtime, value: Value) -> Option<Contents> {
    if !rt.implements(value, g::IMAGE_BITMAP) {
        return None;
    }
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    rt.heap()
        .generic::<BitmapData>(handle)
        .ok()
        .map(|data| data.pixels.clone())
}

/// The size of the pixels of `this`, 0 after `close()`.
fn size_of_bitmap(rt: &Runtime, this: Platform) -> b::Result<(u32, u32)> {
    Ok(b::glue::generic_data::<BitmapData>(rt, this)?
        .pixels
        .as_ref()
        .map_or((0, 0), |p| (p.0.width(), p.0.height())))
}

impl g::image_bitmap::ImageBitmapImpl for WebState {
    fn width(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(size_of_bitmap(cx.rt, this)?.0)
    }

    fn height(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(size_of_bitmap(cx.rt, this)?.1)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let data = b::glue::generic_data_mut::<BitmapData>(cx.rt, this)?;
        data.pixels = None;
        data.charge = None;
        Ok(())
    }
}

/// The `InvalidStateError` of a source that gives no pixels.
fn unusable() -> Exception {
    Exception::dom("InvalidStateError", "The image source is not usable.")
}

/// The `InvalidStateError` of a blob that is no image. It comes after the call in Chrome, so
/// its message does not name the operation (measured).
fn undecodable(rt: &mut Runtime, realm: u32) -> Exception {
    let error = b::dom_exception::create(
        rt,
        realm,
        g::DOM_EXCEPTION,
        "InvalidStateError",
        "The source image could not be decoded.",
    );
    Exception::Js(error.map_or_else(|error| error, |object| VmError::Throw(object.into())))
}

/// The pixels of an image source with their natural size in CSS pixels.
struct Input {
    pixels: Arc<Pixmap>,
    origin_clean: bool,
    natural: (f64, f64),
}

impl Input {
    fn new(pixels: Arc<Pixmap>, origin_clean: bool) -> Input {
        let natural = (f64::from(pixels.width()), f64::from(pixels.height()));
        Input {
            pixels,
            origin_clean,
            natural,
        }
    }
}

/// The pixels of the `image` argument.
fn input_of(rt: &mut Runtime, realm: u32, image: Value) -> b::Result<Input> {
    if let Some(blob) = crate::file_api::blob_of(rt, image) {
        let bytes = blob.bytes.to_vec();
        rt.check_time()?;
        return match engine_mut(rt)?.decode_image(&bytes) {
            Some(pixels) => Ok(Input::new(pixels, true)),
            None => Err(undecodable(rt, realm)),
        };
    }
    if let Value::Object(object) = image
        && let Some(data) = crate::image_data::pixels_of(rt, object)?
    {
        return input_of_image_data(rt, &data);
    }
    let source = canvas_source::source_of(rt, image).map_err(|error| match error {
        Exception::NotOfType(_) => Exception::NotOfType(
            "(Blob or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or ImageData or OffscreenCanvas or SVGImageElement or VideoFrame)"
                .into(),
        ),
        other => other,
    })?;
    let resolved = canvas_source::resolve(rt, &source, None)?;
    match resolved.pixels {
        Pixels::Shared(pixels, origin_clean) => Ok(Input {
            pixels,
            origin_clean,
            natural: resolved.natural,
        }),
        Pixels::Transparent => {
            let (w, h) = (resolved.natural.0 as u32, resolved.natural.1 as u32);
            let budget = engine_mut(rt)?.canvas_budget().ok_or_else(unusable)?;
            let pixels = canvas_source::blank(rt, &budget, (w, h)).ok_or_else(unusable)?;
            Ok(Input::new(pixels, true))
        }
        Pixels::Nothing | Pixels::Own => Err(unusable()),
    }
}

/// The pixels of an `ImageData` (straight RGBA), premultiplied by drawing
/// them into a canvas.
fn input_of_image_data(rt: &mut Runtime, data: &crate::image_data::Pixels) -> b::Result<Input> {
    if data.bytes.is_empty() {
        return Err(Exception::dom(
            "InvalidStateError",
            "The source data has been detached.",
        ));
    }
    let budget = engine_mut(rt)?.canvas_budget().ok_or_else(unusable)?;
    let mut canvas = canvas_source::new_canvas(rt, &budget, (data.width, data.height), false);
    let size = (data.width, data.height);
    let all = (0, 0, i64::from(data.width), i64::from(data.height));
    canvas.write_pixels(&data.bytes, size, (0, 0), all);
    let pixels = canvas.snapshot().ok_or_else(allocation)?;
    Ok(Input::new(pixels, true))
}

fn allocation() -> Exception {
    Exception::dom(
        "InvalidStateError",
        "The ImageBitmap could not be allocated.",
    )
}

/// The source rectangle in the image's CSS pixels.
type Crop = (f64, f64, f64, f64);

/// Applies the crop rectangle, `resizeWidth`, `resizeHeight` and
/// `imageOrientation` to the input.
fn transform_input(
    rt: &mut Runtime,
    input: Input,
    crop: Option<Crop>,
    options: &ImageBitmapOptions,
) -> b::Result<Input> {
    let flip = options.image_orientation == ImageOrientation::FlipY;
    if crop.is_none() && !flip && options.resize_width.is_none() && options.resize_height.is_none()
    {
        return Ok(input);
    }
    let (nw, nh) = input.natural;
    let (sx, sy, sw, sh) = crop.unwrap_or((0.0, 0.0, nw, nh));
    let (cw, ch) = (sw.abs(), sh.abs());
    let (sx, sy) = (sx + sw.min(0.0), sy + sh.min(0.0));
    let width = options.resize_width.map_or_else(
        || {
            options
                .resize_height
                .map_or(cw, |h| (cw * f64::from(h) / ch).ceil())
        },
        f64::from,
    );
    let height = options.resize_height.map_or_else(
        || {
            options
                .resize_width
                .map_or(ch, |w| (ch * f64::from(w) / cw).ceil())
        },
        f64::from,
    );
    // `as u32` saturates; a size that is too large has no bitmap.
    let (width, height) = (width as u32, height as u32);
    let budget = engine_mut(rt)?.canvas_budget().ok_or_else(allocation)?;
    let mut canvas = canvas_source::new_canvas(rt, &budget, (width, height), false);
    if canvas.snapshot().is_none() {
        return Err(allocation());
    }
    if flip {
        canvas.translate(0.0, f64::from(height));
        canvas.scale(1.0, -1.0);
    }
    canvas.state_mut().smoothing = options.resize_quality != ResizeQuality::Pixelated;
    let kx = f64::from(input.pixels.width()) / nw.max(1.0);
    let ky = f64::from(input.pixels.height()) / nh.max(1.0);
    let image = ImageSource {
        width: input.pixels.width(),
        height: input.pixels.height(),
        data: input.pixels.data(),
        origin_clean: input.origin_clean,
    };
    canvas.draw_image(
        &image,
        [sx * kx, sy * ky, cw * kx, ch * ky],
        [0.0, 0.0, f64::from(width), f64::from(height)],
    );
    rt.check_time()?;
    let pixels = canvas.snapshot().ok_or_else(allocation)?;
    Ok(Input::new(pixels, input.origin_clean))
}

/// The crop rectangle of the five- and six-argument forms.
fn read_crop(rt: &mut Runtime, call: &NativeCall) -> b::Result<Crop> {
    let mut n = [0.0; 4];
    for (i, slot) in n.iter_mut().enumerate() {
        let value = rt.arg(call, i + 1);
        *slot = f64::from(b::convert::long(rt, value, b::convert::IntMode::Plain)?);
    }
    let [sx, sy, sw, sh] = n;
    for (side, what) in [(sw, "width"), (sh, "height")] {
        if side == 0.0 {
            return Err(Exception::range_error(format!(
                "The crop rect {what} is 0."
            )));
        }
    }
    Ok((sx, sy, sw, sh))
}

/// `createImageBitmap(image, options)` and
/// `createImageBitmap(image, sx, sy, sw, sh, options)`.
pub(crate) fn create_image_bitmap(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    b::glue::run_promise(
        rt,
        call,
        Context::Operation("Window", "createImageBitmap"),
        g::DOM_EXCEPTION,
        |rt| {
            let count = call.argc();
            if count == 0 {
                return Err(Exception::type_error(
                    "1 argument required, but only 0 present.",
                ));
            }
            if matches!(count, 3 | 4) {
                return Err(Exception::type_error(format!(
                    "Valid arities are: [1, 2, 5, 6], but {count} arguments provided."
                )));
            }
            let image = rt.arg(call, 0);
            let crop = if count >= 5 {
                Some(read_crop(rt, call)?)
            } else {
                None
            };
            let options = rt.arg(call, if count >= 5 { 5 } else { 1 });
            let options = ImageBitmapOptions::from_js(rt, call.realm(), options)?;
            if options.resize_width == Some(0) || options.resize_height == Some(0) {
                return Err(Exception::dom(
                    "InvalidStateError",
                    "The options's resizeWidth or resizeHeight is 0.",
                ));
            }
            let input = input_of(rt, call.realm(), image)?;
            let input = transform_input(rt, input, crop, &options)?;
            let realm = call.realm();
            let bitmap =
                new_bitmap(rt, realm, input.pixels, input.origin_clean)?.ok_or_else(allocation)?;
            let promise = b::convert::promise(rt, realm, Value::Object(bitmap))?;
            Ok(Value::Object(promise))
        },
    )
}
