//! `ImageBitmap` and `createImageBitmap` (HTML "images",
//! <https://html.spec.whatwg.org/multipage/imagebitmap-and-animations.html>;
//! ADR 0071 section 8). A bitmap is an immutable set of premultiplied pixels
//! with an origin-clean flag; its bytes count in the canvas budget until
//! `close()` or the collection of the object, and the script heap sees a
//! share of them.
//!
//! The source is read when the function is called (a canvas that changes
//! after the call does not change the bitmap), the promise settles at once.
//! The sources are an `HTMLImageElement` (also an SVG image), an
//! `HTMLCanvasElement`, an `OffscreenCanvas`, an `ImageData`, a `Blob` and
//! another `ImageBitmap`. A `<video>` element gives no frame in swb (an
//! `InvalidStateError`, as a video without data in Chromium). The crop
//! rectangle, `resizeWidth`, `resizeHeight`, `resizeQuality` and
//! `imageOrientation: "flipY"` change the pixels; `premultiplyAlpha` and
//! `colorSpaceConversion` change nothing (Chromium 148, measured: the pixels of
//! a canvas are the same for every value, and swb converts no color space).
//! The Exif orientation of a file is applied by the decoder, for `"from-image"`
//! and `"none"` alike (Chromium 148, measured).
//!
//! Departures (ADR 0071 section 8): a bitmap is not a message value, so no
//! `postMessage` and no `structuredClone` of one.

use std::sync::Arc;

use swb_canvas::{ByteCharge, ImageSource, Pixmap, Quality};
use swb_js::{
    Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmError, VmResult,
};

use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::canvas_source::{self, PIXELS_HEAP_DIVISOR, Pixels, Source, SourceUse, VectorUse};
use crate::generated as g;
use crate::generated::types::{ImageBitmapOptions, ImageOrientation, ResizeQuality};
use crate::state::{WebState, dom, engine_mut};

/// The data of an `ImageBitmap` object.
struct BitmapData {
    /// The pixels and their origin-clean flag, `None` after `close()`.
    pixels: Option<(Arc<Pixmap>, bool)>,
    /// The bytes of `pixels` in the canvas budget (dropped with the object or at `close()`).
    charge: Option<ByteCharge>,
}

impl GenericData for BitmapData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    /// The pixels count in the canvas budget; the heap sees a part of them,
    /// so that a loop that makes bitmaps collects them.
    fn heap_size(&self) -> usize {
        size_of::<BitmapData>()
            + self
                .pixels
                .as_ref()
                .map_or(0, |p| p.0.data().len() / PIXELS_HEAP_DIVISOR)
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

/// The `InvalidStateError` of a bitmap that cannot be made at its size.
fn allocation() -> Exception {
    Exception::dom(
        "InvalidStateError",
        "The ImageBitmap could not be allocated.",
    )
}

/// The `InvalidStateError` of a blob that is no image. It comes after the call in Chromium, so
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

/// What the source of a call gives.
enum Given {
    /// The pixels.
    Pixels(Input),
    /// A bitmap of this size without content: an SVG image without a size of its own that
    /// `resizeWidth` and `resizeHeight` size (Chromium 148, measured: its pixels are transparent).
    Blank(u32, u32),
}

/// The `InvalidStateError` of an SVG image that `createImageBitmap` cannot size (the messages
/// are Chromium's).
fn check_vector(
    rt: &mut Runtime,
    node: swb_dom::NodeId,
    resize: (Option<u32>, Option<u32>),
    whole: bool,
) -> b::Result<Option<(u32, u32)>> {
    let crate::ImageDraw::Vector(vector) = engine_mut(rt)?.image_pixels(node, (300.0, 150.0))
    else {
        return Ok(None);
    };
    let both = resize.0.zip(resize.1);
    let message = if vector.width == 0.0 {
        "The image source's width is 0."
    } else if vector.height == 0.0 {
        "The image source's height is 0."
    } else if !vector.has_width_and_height && both.is_none() {
        "The image element contains an SVG image without natural dimensions, and no resize options are specified."
    } else {
        // The bitmap of a whole image has the image's rounded size; one that no bitmap can have
        // is refused before the image is drawn. Chromium makes bitmaps of up to 100000 x 100 and
        // 20000 x 20000 here (departure, ADR 0071 section 9).
        if whole
            && !swb_canvas::bitmap_size_allowed(
                vector.width.round() as u32,
                vector.height.round() as u32,
            )
        {
            return Err(allocation());
        }
        return Ok(both.filter(|_| !vector.has_width_and_height));
    };
    Err(Exception::dom("InvalidStateError", message))
}

/// The `InvalidStateError` of a canvas source without a size (the messages are Chromium's).
fn empty_source(width: u32) -> Exception {
    let side = if width == 0 { "width" } else { "height" };
    Exception::dom(
        "InvalidStateError",
        format!("The image source's {side} is 0."),
    )
}

/// The pixels of the `image` argument. `sizes` are `resizeWidth` and `resizeHeight`, which size
/// an SVG image that has no size of its own; `resize` is `sizes` for a call without a crop: an SVG
/// image is drawn at that size; `whole` is true for a call without a crop and resize options.
fn input_of(
    rt: &mut Runtime,
    realm: u32,
    image: Value,
    sizes: (Option<u32>, Option<u32>),
    resize: (Option<u32>, Option<u32>),
    whole: bool,
) -> b::Result<Given> {
    if let Some(blob) = crate::file_api::blob_of(rt, image) {
        let bytes = blob.bytes.to_vec();
        rt.check_time()?;
        return match engine_mut(rt)?.decode_image(&bytes) {
            Some(pixels) => Ok(Given::Pixels(Input::new(pixels, true))),
            None => Err(undecodable(rt, realm)),
        };
    }
    if rt.implements(image, g::IMAGE_DATA)
        && let Value::Object(object) = image
        && let Some(data) = crate::image_data::pixels_of(rt, object)?
    {
        return input_of_image_data(rt, &data).map(Given::Pixels);
    }
    let source = canvas_source::source_of(rt, image, SourceUse::CreateImageBitmap)?;
    match &source {
        Source::Canvas(node) => {
            let (w, h) = dom(rt)?
                .element(*node)
                .map_or((300, 150), swb_dom::canvas_size);
            if w == 0 || h == 0 {
                return Err(empty_source(w));
            }
        }
        // A closed bitmap is not usable (Chromium 148, measured; `drawImage` says "detached").
        Source::Bitmap(None) => return Err(unusable()),
        Source::Offscreen(canvas, has_context) => {
            let (w, h) = {
                let canvas = canvas
                    .try_borrow()
                    .map_err(|_| Exception::type_error("the canvas is in use"))?;
                (canvas.width(), canvas.height())
            };
            if w == 0 || h == 0 {
                return Err(empty_source(w));
            }
            if !has_context {
                return Err(allocation());
            }
        }
        Source::Image(node) => {
            if let Some((width, height)) = check_vector(rt, *node, sizes, whole)? {
                return Ok(Given::Blank(width, height));
            }
        }
        _ => {}
    }
    let zoom = |(width, height): (f64, f64)| {
        let x = resize.0.map(|w| f64::from(w) / width);
        let y = resize.1.map(|h| f64::from(h) / height);
        (x.or(y).unwrap_or(1.0), y.or(x).unwrap_or(1.0))
    };
    let vector = VectorUse {
        default_size: (300, 150),
        zoom: &zoom,
    };
    let resolved =
        canvas_source::resolve(rt, &source, None, &vector, SourceUse::CreateImageBitmap)?;
    match resolved.pixels {
        Pixels::Shared(pixels, origin_clean) => Ok(Given::Pixels(Input {
            pixels,
            origin_clean,
            natural: resolved.natural,
        })),
        Pixels::Transparent => {
            // A canvas without a context: transparent, of its size.
            let (w, h) = (resolved.natural.0 as u32, resolved.natural.1 as u32);
            let budget = engine_mut(rt)?.canvas_budget().ok_or_else(unusable)?;
            let canvas = canvas_source::new_canvas(rt, &budget, (w, h), false);
            let pixels = canvas.snapshot().ok_or_else(allocation)?;
            Ok(Given::Pixels(Input::new(pixels, true)))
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

/// The source rectangle in the image's CSS pixels.
type Crop = (f64, f64, f64, f64);

/// The output size of a bitmap of a source rectangle `cw` by `ch` with the resize options (HTML
/// "create an ImageBitmap": the missing side keeps the aspect ratio, rounded up; Chromium 148,
/// measured).
fn output_size(cw: f64, ch: f64, options: &ImageBitmapOptions) -> (u32, u32) {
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
    (width as u32, height as u32)
}

/// Applies the crop rectangle, `resizeWidth`, `resizeHeight`, `resizeQuality` and
/// `imageOrientation` to the input.
fn transform_input(
    rt: &mut Runtime,
    input: Input,
    crop: Option<Crop>,
    options: &ImageBitmapOptions,
) -> b::Result<Input> {
    let flip = options.image_orientation == ImageOrientation::FlipY;
    let resized = options.resize_width.is_some() || options.resize_height.is_some();
    let (nw, nh) = input.natural;
    // An SVG image is drawn at a size that a budget may cap: the bitmap has its own size, the
    // rounded natural one.
    let own = (nw.round(), nh.round());
    let capped = (
        f64::from(input.pixels.width()),
        f64::from(input.pixels.height()),
    ) != own;
    if crop.is_none() && !flip && !resized && !capped {
        return Ok(input);
    }
    let (sx, sy, sw, sh) = crop.unwrap_or((0.0, 0.0, nw, nh));
    let (cw, ch) = (sw.abs(), sh.abs());
    let (sx, sy) = (sx + sw.min(0.0), sy + sh.min(0.0));
    let (width, height) = if crop.is_none() && !resized {
        (own.0 as u32, own.1 as u32)
    } else {
        output_size(cw, ch, options)
    };
    if !swb_canvas::bitmap_size_allowed(width, height) {
        return Err(allocation());
    }
    // A crop that is resized is cut out first, so that the resize does not read the pixels
    // around it (Chromium 148, measured: the edge of the result follows the crop).
    let cropped;
    let (input, sx, sy, cw, ch) = if crop.is_some() && resized {
        let (w, h) = (cw.round(), ch.round());
        cropped = cut_out(rt, &input, (sx, sy, w, h))?;
        (&cropped, 0.0, 0.0, w, h)
    } else {
        (&input, sx, sy, cw, ch)
    };
    let budget = engine_mut(rt)?.canvas_budget().ok_or_else(allocation)?;
    let mut canvas = canvas_source::new_canvas(rt, &budget, (width, height), false);
    if canvas.snapshot().is_none() {
        return Err(allocation());
    }
    if flip {
        canvas.translate(0.0, f64::from(height));
        canvas.scale(1.0, -1.0);
    }
    let state = canvas.state_mut();
    state.smoothing = options.resize_quality != ResizeQuality::Pixelated;
    state.smoothing_quality = if options.resize_quality == ResizeQuality::High {
        Quality::High
    } else {
        Quality::Low
    };
    let (nw, nh) = input.natural;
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

/// The part `(x, y, width, height)` of the input in its CSS pixels, as pixels of the size of
/// the part (transparent where the part leaves the image).
fn cut_out(rt: &mut Runtime, input: &Input, (x, y, w, h): Crop) -> b::Result<Input> {
    let (width, height) = (w as u32, h as u32);
    if !swb_canvas::bitmap_size_allowed(width, height) {
        return Err(allocation());
    }
    let budget = engine_mut(rt)?.canvas_budget().ok_or_else(allocation)?;
    let mut canvas = canvas_source::new_canvas(rt, &budget, (width, height), false);
    if canvas.snapshot().is_none() {
        return Err(allocation());
    }
    canvas.state_mut().smoothing = false;
    let (nw, nh) = input.natural;
    let kx = f64::from(input.pixels.width()) / nw.max(1.0);
    let ky = f64::from(input.pixels.height()) / nh.max(1.0);
    let image = ImageSource {
        width: input.pixels.width(),
        height: input.pixels.height(),
        data: input.pixels.data(),
        origin_clean: input.origin_clean,
    };
    canvas.draw_image(&image, [x * kx, y * ky, w * kx, h * ky], [0.0, 0.0, w, h]);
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
/// `createImageBitmap(image, sx, sy, sw, sh, options)` of the global `interface` (`Window` or
/// `WorkerGlobalScope`, which the messages name).
pub(crate) fn create_image_bitmap(
    rt: &mut Runtime,
    call: &NativeCall,
    interface: &'static str,
) -> VmResult<NativeReturn> {
    b::glue::run_promise(
        rt,
        call,
        Context::Operation(interface, "createImageBitmap"),
        g::DOM_EXCEPTION,
        |rt| {
            let count = call.argc();
            if count == 0 {
                return Err(Exception::type_error(
                    "1 argument required, but only 0 present.",
                ));
            }
            if matches!(count, 3 | 4) {
                return Err(Exception::type_error("Overload resolution failed."));
            }
            let image = rt.arg(call, 0);
            let realm = call.realm();
            // The type of the source is checked first (a `TypeError` for any other value).
            check_source_type(rt, image)?;
            let crop = if count >= 5 {
                Some(read_crop(rt, call)?)
            } else {
                None
            };
            let options = rt.arg(call, if count >= 5 { 5 } else { 1 });
            let options = ImageBitmapOptions::from_js(rt, realm, options)?;
            if options.resize_width == Some(0) || options.resize_height == Some(0) {
                return Err(allocation());
            }
            let resize = if crop.is_none() {
                (options.resize_width, options.resize_height)
            } else {
                (None, None)
            };
            let given = input_of(
                rt,
                realm,
                image,
                (options.resize_width, options.resize_height),
                resize,
                crop.is_none() && resize == (None, None),
            )?;
            let input = match given {
                Given::Pixels(input) => transform_input(rt, input, crop, &options)?,
                Given::Blank(width, height) => blank_input(rt, (width, height))?,
            };
            let bitmap =
                new_bitmap(rt, realm, input.pixels, input.origin_clean)?.ok_or_else(allocation)?;
            let promise = b::convert::promise(rt, realm, Value::Object(bitmap))?;
            Ok(Value::Object(promise))
        },
    )
}

/// The `TypeError` of an `image` argument that is no image source.
fn check_source_type(rt: &mut Runtime, image: Value) -> b::Result<()> {
    if crate::file_api::blob_of(rt, image).is_some() || rt.implements(image, g::IMAGE_DATA) {
        return Ok(());
    }
    canvas_source::source_of(rt, image, SourceUse::CreateImageBitmap).map(drop)
}

/// A transparent input of `size`.
fn blank_input(rt: &mut Runtime, (width, height): (u32, u32)) -> b::Result<Input> {
    if !swb_canvas::bitmap_size_allowed(width, height) {
        return Err(allocation());
    }
    let budget = engine_mut(rt)?.canvas_budget().ok_or_else(allocation)?;
    let canvas = canvas_source::new_canvas(rt, &budget, (width, height), false);
    let pixels = canvas.snapshot().ok_or_else(allocation)?;
    Ok(Input::new(pixels, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(width: Option<u32>, height: Option<u32>) -> ImageBitmapOptions {
        ImageBitmapOptions {
            color_space_conversion: crate::generated::types::ColorSpaceConversion::Default,
            image_orientation: ImageOrientation::FromImage,
            premultiply_alpha: crate::generated::types::PremultiplyAlpha::Default,
            resize_height: height,
            resize_quality: ResizeQuality::Low,
            resize_width: width,
        }
    }

    /// Chromium 148, measured (probe `bm-options`): the side that is not given keeps the aspect
    /// ratio and rounds up.
    #[test]
    fn the_missing_side_of_a_resize_keeps_the_ratio_and_rounds_up() {
        assert_eq!(output_size(3.0, 2.0, &options(None, None)), (3, 2));
        assert_eq!(output_size(3.0, 2.0, &options(Some(6), None)), (6, 4));
        assert_eq!(output_size(3.0, 2.0, &options(None, Some(4))), (6, 4));
        assert_eq!(output_size(3.0, 2.0, &options(None, Some(1))), (2, 1));
        assert_eq!(output_size(3.0, 2.0, &options(Some(1), None)), (1, 1));
        assert_eq!(output_size(3.0, 2.0, &options(Some(7), None)), (7, 5));
        assert_eq!(output_size(3.0, 2.0, &options(Some(9), Some(2))), (9, 2));
    }

    #[test]
    fn a_size_that_is_too_large_saturates() {
        assert_eq!(
            output_size(1.0, 1.0, &options(Some(u32::MAX), Some(u32::MAX))),
            (u32::MAX, u32::MAX)
        );
        assert_eq!(
            output_size(1.0, 1.0, &options(Some(u32::MAX), None)).0,
            u32::MAX
        );
        assert_eq!(output_size(1e300, 1.0, &options(None, None)).0, u32::MAX);
        assert_eq!(output_size(f64::NAN, 1.0, &options(None, None)).0, 0);
    }
}
