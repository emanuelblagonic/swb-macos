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
//! `HTMLCanvasElement`, a `<video>` element (its frame now), an
//! `OffscreenCanvas`, an `ImageData`, a `Blob` and another `ImageBitmap`. The
//! crop rectangle, `resizeWidth`, `resizeHeight`, `resizeQuality` and
//! `imageOrientation: "flipY"` change the pixels; `premultiplyAlpha` and
//! `colorSpaceConversion` change nothing for a 2D canvas (Chromium 148,
//! measured: the pixels of a canvas are the same for every value, and swb
//! converts no color space).
//! The Exif orientation of a file is applied by the decoder, for `"from-image"`
//! and `"none"` alike (Chromium 148, measured).
//!
//! A bitmap made with `premultiplyAlpha: "none"` is a bitmap of straight
//! pixels for WebGL (ADR 0181): a texture upload takes them as they are, with
//! the colors of its transparent pixels (WebGL 1 §5.14.8; Chromium, measured:
//! probe case `bitmap-sources`). It keeps them next to the premultiplied
//! pixels, which the 2D canvas draws, and only when the image has a pixel
//! that is not opaque (both sets are the same for an opaque image). The
//! straight pixels are those of the source for an `ImageData`, a `Blob` and
//! an `HTMLImageElement` (decoded without the premultiplication); for the other sources, and after
//! a resize, they come from the premultiplied pixels (a transparent pixel is
//! black, as in Chromium for a canvas).

use std::sync::Arc;

use swb_canvas::{ByteCharge, ImageSource, Pixmap, Quality};
use swb_js::{
    Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmError, VmResult,
};

use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::canvas_source::{self, PIXELS_HEAP_DIVISOR, Pixels, Source, SourceUse, VectorUse};
use crate::generated as g;
use crate::generated::types::{
    ImageBitmapOptions, ImageOrientation, PremultiplyAlpha, ResizeQuality,
};
use crate::state::{WebState, dom, engine_mut};

/// The data of an `ImageBitmap` object.
struct BitmapData {
    /// The pixels and their origin-clean flag, `None` after `close()`.
    pixels: Option<(Arc<Pixmap>, bool)>,
    /// The straight RGBA pixels of a bitmap made with `premultiplyAlpha:
    /// "none"`, if they differ from the premultiplied ones (the bitmap is
    /// not opaque).
    straight: Option<Arc<Vec<u8>>>,
    /// The bytes of `pixels` and of `straight` in the canvas budget (dropped with the object or
    /// at `close()`).
    charge: Option<ByteCharge>,
    straight_charge: Option<ByteCharge>,
}

impl GenericData for BitmapData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    /// The pixels count in the canvas budget; the heap sees a part of them,
    /// so that a loop that makes bitmaps collects them.
    fn heap_size(&self) -> usize {
        let pixels = self.pixels.as_ref().map_or(0, |p| p.0.data().len());
        let straight = self.straight.as_ref().map_or(0, |s| s.len());
        size_of::<BitmapData>() + (pixels + straight) / PIXELS_HEAP_DIVISOR
    }
}

/// The pixels of an `ImageBitmap` as a texture source (WebGL 1 §5.14.8: the
/// bitmap has its own orientation and alpha state, and the unpack parameters
/// `UNPACK_FLIP_Y_WEBGL` and `UNPACK_PREMULTIPLY_ALPHA_WEBGL` do not apply).
#[cfg(feature = "webgl")]
#[derive(Clone, Debug)]
pub(crate) struct TexturePixels {
    /// The premultiplied pixels.
    pub(crate) pixels: Arc<Pixmap>,
    /// The straight RGBA pixels of a bitmap of straight pixels
    /// (`premultiplyAlpha: "none"`), when they differ from `pixels`: the
    /// upload takes them in place of `pixels`.
    pub(crate) straight: Option<Arc<Vec<u8>>>,
    pub(crate) origin_clean: bool,
}

/// What a texture upload takes of `bitmap`; `None` after `close()`.
#[cfg(feature = "webgl")]
pub(crate) fn texture_pixels(rt: &Runtime, bitmap: Platform) -> b::Result<Option<TexturePixels>> {
    let data = b::glue::generic_data::<BitmapData>(rt, bitmap)?;
    Ok(data
        .pixels
        .as_ref()
        .map(|(pixels, origin_clean)| TexturePixels {
            pixels: Arc::clone(pixels),
            straight: data.straight.clone(),
            origin_clean: *origin_clean,
        }))
}

/// A new `ImageBitmap` of `pixels`, `None` when the canvas budget is full.
pub(crate) fn new_bitmap(
    rt: &mut Runtime,
    realm: u32,
    pixels: Arc<Pixmap>,
    origin_clean: bool,
) -> b::Result<Option<Gc<Object>>> {
    new_bitmap_of(rt, realm, (pixels, origin_clean), None)
}

/// A new `ImageBitmap` of `pixels` with their origin-clean flag; `straight`
/// is the straight pixels of a bitmap made with `premultiplyAlpha: "none"`,
/// when they differ from `pixels`. `None` when the canvas budget is full.
fn new_bitmap_of(
    rt: &mut Runtime,
    realm: u32,
    (pixels, origin_clean): (Arc<Pixmap>, bool),
    straight: Option<Vec<u8>>,
) -> b::Result<Option<Gc<Object>>> {
    let Some(budget) = engine_mut(rt)?.canvas_budget() else {
        return Ok(None);
    };
    let Some(charge) = canvas_source::charge(rt, &budget, pixels.data().len() as u64) else {
        return Ok(None);
    };
    let straight_charge = match &straight {
        Some(bytes) => match canvas_source::charge(rt, &budget, bytes.len() as u64) {
            Some(charge) => Some(charge),
            None => return Ok(None),
        },
        None => None,
    };
    let data = rt.alloc_host_data(BitmapData {
        pixels: Some((pixels, origin_clean)),
        straight: straight.map(Arc::new),
        charge: Some(charge),
        straight_charge,
    })?;
    Ok(Some(rt.new_host_object(realm, g::IMAGE_BITMAP, data)?))
}

/// What an `ImageBitmap` holds, for a message (`structured.rs`): the pixels
/// never change, so a clone of the bitmap shares them.
#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) pixels: Arc<Pixmap>,
    pub(crate) straight: Option<Arc<Vec<u8>>>,
    pub(crate) origin_clean: bool,
}

impl Shared {
    /// The bytes that it keeps alive.
    pub(crate) fn byte_len(&self) -> usize {
        self.pixels.data().len() + self.straight.as_ref().map_or(0, |s| s.len())
    }
}

/// What an `ImageBitmap` object holds.
pub(crate) enum Held {
    /// Nothing: after `close()` or a transfer.
    Closed,
    Pixels(Shared),
}

/// What a value that is an `ImageBitmap` holds, `None` for another value.
pub(crate) fn held_of(rt: &Runtime, value: Value) -> Option<Held> {
    if !rt.implements(value, g::IMAGE_BITMAP) {
        return None;
    }
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    let data = rt.heap().generic::<BitmapData>(handle).ok()?;
    Some(match &data.pixels {
        Some((pixels, origin_clean)) => Held::Pixels(Shared {
            pixels: Arc::clone(pixels),
            straight: data.straight.clone(),
            origin_clean: *origin_clean,
        }),
        None => Held::Closed,
    })
}

/// A new `ImageBitmap` of `shared` in `realm` (the bitmap of a message);
/// `None` when the canvas budget is full.
pub(crate) fn new_shared(
    rt: &mut Runtime,
    realm: u32,
    shared: Shared,
) -> b::Result<Option<Gc<Object>>> {
    let Some(budget) = engine_mut(rt)?.canvas_budget() else {
        return Ok(None);
    };
    let Some(charge) = canvas_source::charge(rt, &budget, shared.pixels.data().len() as u64) else {
        return Ok(None);
    };
    let straight_charge = match &shared.straight {
        Some(bytes) => match canvas_source::charge(rt, &budget, bytes.len() as u64) {
            Some(charge) => Some(charge),
            None => return Ok(None),
        },
        None => None,
    };
    let data = rt.alloc_host_data(BitmapData {
        pixels: Some((shared.pixels, shared.origin_clean)),
        straight: shared.straight,
        charge: Some(charge),
        straight_charge,
    })?;
    Ok(Some(rt.new_host_object(realm, g::IMAGE_BITMAP, data)?))
}

/// `close()` of the `ImageBitmap` object `bitmap` (also the end of a
/// transfer); nothing for another object.
pub(crate) fn close(rt: &mut Runtime, bitmap: Gc<Object>) {
    let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(bitmap.into()) else {
        return;
    };
    if let Ok(data) = rt.heap_mut().generic_mut::<BitmapData>(handle) {
        data.pixels = None;
        data.straight = None;
        data.charge = None;
        data.straight_charge = None;
    }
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
        data.straight = None;
        data.charge = None;
        data.straight_charge = None;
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
    /// The straight RGBA pixels of the source (the size of `pixels`), where
    /// the source has them and the bitmap wants them.
    straight: Option<Vec<u8>>,
}

impl Input {
    fn new(pixels: Arc<Pixmap>, origin_clean: bool) -> Input {
        let natural = (f64::from(pixels.width()), f64::from(pixels.height()));
        Input {
            pixels,
            origin_clean,
            natural,
            straight: None,
        }
    }
}

/// The pixels of a `Blob`: decoded straight if the bitmap wants straight
/// pixels and the format has such a decode, else premultiplied.
fn input_of_blob(rt: &mut Runtime, realm: u32, bytes: &[u8], straight: bool) -> b::Result<Input> {
    rt.check_time()?;
    if straight && let Some((width, height, rgba)) = engine_mut(rt)?.decode_image_straight(bytes) {
        let mut premultiplied = rgba.clone();
        swb_canvas::premultiply_frame(&mut premultiplied, false, false);
        let pixels = swb_canvas::pixmap_from_rgba(width, height, premultiplied)
            .ok_or_else(|| undecodable(rt, realm))?;
        let mut input = Input::new(Arc::new(pixels), true);
        input.straight = Some(rgba);
        return Ok(input);
    }
    match engine_mut(rt)?.decode_image(bytes) {
        Some(pixels) => Ok(Input::new(pixels, true)),
        None => Err(undecodable(rt, realm)),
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
/// image is drawn at that size; `whole` is true for a call without a crop and resize options;
/// `straight` asks for the straight pixels of a source that has them.
fn input_of(
    rt: &mut Runtime,
    realm: u32,
    image: Value,
    sizes: (Option<u32>, Option<u32>),
    resize: (Option<u32>, Option<u32>),
    whole: bool,
    straight: bool,
) -> b::Result<Given> {
    if let Some(blob) = crate::file_api::blob_of(rt, image) {
        let bytes = blob.bytes.to_vec();
        return input_of_blob(rt, realm, &bytes, straight).map(Given::Pixels);
    }
    if rt.implements(image, g::IMAGE_DATA)
        && let Value::Object(object) = image
        && let Some(data) = crate::image_data::pixels_of(rt, object)?
    {
        let mut input = input_of_image_data(rt, &data)?;
        if straight {
            input.straight = Some(data.bytes);
        }
        return Ok(Given::Pixels(input));
    }
    if straight
        && rt.implements(image, g::IMAGE_BITMAP)
        && let Some((_, swb_js::HostData::Generic(handle))) = rt.host_object(image)
        && let Ok(data) = rt.heap().generic::<BitmapData>(handle)
        && let (Some((pixels, clean)), Some(bytes)) = (&data.pixels, &data.straight)
    {
        let mut input = Input::new(Arc::clone(pixels), *clean);
        input.straight = Some(bytes.to_vec());
        return Ok(Given::Pixels(input));
    }
    let source = canvas_source::source_of(rt, image, SourceUse::CreateImageBitmap)?;
    match &source {
        Source::Canvas(node) => {
            let (w, h) = dom(rt)?.canvas_size_of(*node);
            if w == 0 || h == 0 {
                return Err(empty_source(w));
            }
        }
        // A closed bitmap is not usable (Chromium 148, measured; `drawImage` says "detached").
        Source::Bitmap(None) => return Err(unusable()),
        #[cfg(feature = "webgl")]
        Source::OffscreenGl(_, (w, h)) if *w == 0 || *h == 0 => return Err(empty_source(*w)),
        Source::Offscreen(canvas, has_context) => {
            let (w, h) = {
                let canvas = canvas_source::borrow(canvas)?;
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
        default_size: canvas_source::DEFAULT_SIZE,
        zoom: &zoom,
    };
    let resolved =
        canvas_source::resolve(rt, &source, None, &vector, SourceUse::CreateImageBitmap)?;
    match resolved.pixels {
        Pixels::Shared(mut pixels, origin_clean) => {
            // A frame whose pixels are not square (Chrome 159: the bitmap has the natural size).
            if matches!(source, Source::Video(_)) {
                let size = (resolved.natural.0 as u32, resolved.natural.1 as u32);
                pixels = canvas_source::at_size(rt, pixels, size, true)?.ok_or_else(unusable)?;
            }
            let kept = match source {
                Source::Image(node) if straight => {
                    let kept = engine_mut(rt)?.image_straight(node);
                    rt.check_time()?;
                    kept
                }
                _ => None,
            };
            let bytes = pixels.data().len();
            Ok(Given::Pixels(Input {
                pixels,
                origin_clean,
                natural: resolved.natural,
                straight: kept.filter(|s| s.len() == bytes).map(|s| s.to_vec()),
            }))
        }
        Pixels::Transparent => {
            // A canvas without a context: transparent, of its size.
            let (w, h) = (resolved.natural.0 as u32, resolved.natural.1 as u32);
            let budget = engine_mut(rt)?.canvas_budget().ok_or_else(unusable)?;
            let pixels = canvas_source::blank(rt, &budget, (w, h)).ok_or_else(allocation)?;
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
    // The straight pixels follow a crop and a flip; a resize filters the
    // premultiplied pixels, and the bitmap takes its straight pixels from
    // the result.
    let size = (input.pixels.width(), input.pixels.height());
    let straight = input
        .straight
        .as_deref()
        .filter(|_| !resized && input.natural == (f64::from(size.0), f64::from(size.1)))
        .and_then(|bytes| crop_straight(bytes, size, (sx, sy, cw, ch), flip));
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
    let mut output = Input::new(pixels, input.origin_clean);
    output.straight = straight;
    Ok(output)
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

/// The rectangle `(x, y, width, height)` (whole pixels) of straight RGBA
/// `bytes` of `size`, rows reversed if `flip`; the part outside the image is
/// transparent black. `None` for a rectangle that is not of whole pixels or
/// whose bytes cannot be allocated.
fn crop_straight(
    bytes: &[u8],
    size: (u32, u32),
    (x, y, width, height): Crop,
    flip: bool,
) -> Option<Vec<u8>> {
    let whole = |v: f64| (v.fract() == 0.0 && v.abs() < 1e9).then_some(v as i64);
    let (x, y, w, h) = (whole(x)?, whole(y)?, whole(width)?, whole(height)?);
    let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
    let length = w.checked_mul(h)?.checked_mul(4)?;
    let source_length = (size.0 as usize)
        .checked_mul(size.1 as usize)?
        .checked_mul(4)?;
    if length as u64 > swb_canvas::DOCUMENT_BYTES || bytes.len() != source_length {
        return None;
    }
    let mut out = vec![0; length];
    // The columns of the rectangle that the image has.
    let first = x.clamp(0, i64::from(size.0));
    let last = (x + w as i64).clamp(first, i64::from(size.0));
    let count = (last - first) as usize * 4;
    for row in 0..h {
        let source_row = y + row as i64;
        if source_row < 0 || source_row >= i64::from(size.1) || count == 0 {
            continue;
        }
        let from = (source_row as usize * size.0 as usize + first as usize) * 4;
        let out_row = if flip { h - 1 - row } else { row };
        let to = (out_row * w + (first - x) as usize) * 4;
        out[to..to + count].copy_from_slice(&bytes[from..from + count]);
    }
    Some(out)
}

/// The straight pixels that a bitmap of straight pixels keeps: those of the
/// source, or the premultiplied pixels made straight; `None` for an opaque
/// image, whose two sets are equal.
fn kept_straight(input: &mut Input) -> Option<Vec<u8>> {
    let premultiplied = input.pixels.data();
    if premultiplied.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
        return None;
    }
    let from_source = input
        .straight
        .take()
        .filter(|bytes| bytes.len() == premultiplied.len());
    Some(from_source.unwrap_or_else(|| {
        let mut bytes = premultiplied.to_vec();
        unpremultiply(&mut bytes);
        bytes
    }))
}

/// Makes premultiplied RGBA pixels straight (rounded half up in integers).
/// This is not `swb_canvas`'s `getImageData` conversion, which follows the
/// measured `f32` steps of Chromium's 2D canvas and can differ by 1 (see the
/// roadmap item on the conversions of the texture uploads).
pub(crate) fn unpremultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a == 0 || a == 255 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
    }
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
            // `colorSpaceConversion` changes nothing: swb converts no image
            // to another color space.
            let straight = options.premultiply_alpha == PremultiplyAlpha::None;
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
                straight,
            )?;
            let mut input = match given {
                Given::Pixels(input) => transform_input(rt, input, crop, &options)?,
                Given::Blank(width, height) => blank_input(rt, (width, height))?,
            };
            let kept = if straight {
                kept_straight(&mut input)
            } else {
                None
            };
            let bitmap = new_bitmap_of(rt, realm, (input.pixels, input.origin_clean), kept)?
                .ok_or_else(allocation)?;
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
            color_space_conversion: g::types::ColorSpaceConversion::Default,
            image_orientation: ImageOrientation::FromImage,
            premultiply_alpha: PremultiplyAlpha::Default,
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

    /// A 2 x 2 image of straight pixels: the pixels 1 to 4, each of four
    /// equal bytes.
    const IMAGE: [u8; 16] = [1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4];

    #[test]
    fn a_crop_of_straight_pixels_keeps_the_values() {
        let crop = |rect, flip| crop_straight(&IMAGE, (2, 2), rect, flip);
        assert_eq!(crop((0.0, 0.0, 2.0, 2.0), false).unwrap(), IMAGE);
        assert_eq!(
            crop((1.0, 0.0, 1.0, 2.0), false).unwrap(),
            [2, 2, 2, 2, 4, 4, 4, 4]
        );
        // A flip reverses the rows of the result.
        assert_eq!(
            crop((0.0, 0.0, 2.0, 2.0), true).unwrap(),
            [3, 3, 3, 3, 4, 4, 4, 4, 1, 1, 1, 1, 2, 2, 2, 2]
        );
    }

    #[test]
    fn a_crop_outside_the_image_is_transparent_black() {
        let got = crop_straight(&IMAGE, (2, 2), (-1.0, 1.0, 3.0, 2.0), false).unwrap();
        assert_eq!(
            got,
            [
                0, 0, 0, 0, 3, 3, 3, 3, 4, 4, 4, 4, // the second row of the image
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // below the image
            ]
        );
        let far = crop_straight(&IMAGE, (2, 2), (5.0, 5.0, 1.0, 1.0), true).unwrap();
        assert_eq!(far, [0, 0, 0, 0]);
    }

    #[test]
    fn a_crop_that_is_not_of_whole_pixels_or_too_large_gives_nothing() {
        assert!(crop_straight(&IMAGE, (2, 2), (0.5, 0.0, 1.0, 1.0), false).is_none());
        assert!(crop_straight(&IMAGE, (2, 2), (0.0, 0.0, -1.0, 1.0), false).is_none());
        assert!(crop_straight(&IMAGE, (2, 2), (0.0, 0.0, 1e8, 1e8), false).is_none());
        assert!(crop_straight(&IMAGE, (2, 2), (0.0, 0.0, f64::NAN, 1.0), false).is_none());
        // Bytes that are not those of the size.
        assert!(crop_straight(&IMAGE[..8], (2, 2), (0.0, 0.0, 1.0, 1.0), false).is_none());
        assert!(crop_straight(&IMAGE, (u32::MAX, u32::MAX), (0.0, 0.0, 1.0, 1.0), false).is_none());
    }

    #[test]
    fn unpremultiply_rounds_and_leaves_transparent_and_opaque_pixels() {
        let mut pixels = [128, 0, 0, 128, 0, 64, 0, 64, 7, 8, 9, 255, 0, 0, 0, 0];
        unpremultiply(&mut pixels);
        assert_eq!(
            pixels,
            [255, 0, 0, 128, 0, 255, 0, 64, 7, 8, 9, 255, 0, 0, 0, 0]
        );
    }
}
