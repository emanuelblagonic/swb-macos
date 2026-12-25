//! The texture and sampler members of `WebGL2RenderingContext`:
//! the conversions of the upload sources (WebGL 2 §5.14.8) between the
//! script's values and [`Context`] (`uploads.rs`, `samplers.rs`);
//! `members.rs` calls them from the trait of the generated glue.
//!
//! Image sources: a 2D canvas (its pixels straight unless
//! `UNPACK_PREMULTIPLY_ALPHA_WEBGL`), a WebGL canvas (its drawing buffer
//! now, the read of ADR 0060 section 4), an `ImageData`, and a decoded
//! `HTMLImageElement` (the engine's premultiplied pixels, made straight
//! again unless the flag is set). An image that is not complete, has no
//! `src` or is broken is `INVALID_VALUE` (Chromium, measured: probe case
//! `image-sources`); a source that is not origin-clean is a
//! `SecurityError` (WebGL 1 §5.14.8).
//!
//! The sources of ADR 0181 (Chromium, measured: probe cases
//! `bitmap-sources` and `video-sources`):
//!
//! - An `ImageBitmap` has its own orientation and alpha state: the pixels go
//!   as the bitmap holds them (premultiplied, or straight for a bitmap of
//!   `premultiplyAlpha: "none"`), and `UNPACK_FLIP_Y_WEBGL` and
//!   `UNPACK_PREMULTIPLY_ALPHA_WEBGL` do not apply (WebGL 1 §5.14.8). A
//!   closed bitmap is `INVALID_VALUE`.
//! - An `OffscreenCanvas` with a 2D context is a 2D canvas. One without a
//!   context uploads nothing and sets no error; one without pixels (a side
//!   of 0) is `INVALID_VALUE`.
//! - An `HTMLVideoElement` gives the frame that it shows now, at the size of
//!   the decoded frame ([`crate::EngineHost::video_pixels`]; Chrome 159: not
//!   the natural size of a video whose pixels are not square), also when the
//!   element has no box. A video without a frame (no data yet, a failed
//!   load, a build without the feature `media`) is `INVALID_VALUE`.

use std::sync::Arc;

use swb_canvas::Pixmap;
use swb_gpu_ipc::ErrorCode;
use swb_js::{Gc, Object, Slots, Value};

use super::bindings::{ctx, param_value};
use super::context::ObjectKind;
use super::object_bindings::{made, optional};
use super::uploads::{ImageSpec, Need, PixelSource, Region, SourceInfo};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::canvas_bitmap::unpremultiply;
use crate::canvas_offscreen::OffscreenPixels;
use crate::generated::types as t;

/// An image source of the generated union (`TexImageSource`).
pub(crate) type Source =
    t::ImageBitmapOrImageDataOrHTMLImageElementOrHTMLCanvasElementOrHTMLVideoElementOrOffscreenCanvas;

/// A view argument: where its bytes are. Nothing is copied before the
/// upload knows how many bytes it takes ([`Need::Bytes`]).
enum ViewArg {
    Null,
    OutOfRange,
    View {
        buffer: Gc<Object>,
        /// The byte offset of the first byte (`srcOffset` applied).
        from: usize,
        /// The bytes from there to the end of the view.
        available: usize,
        element: Option<&'static str>,
    },
}

/// The place of `view` from element `src_offset` on (WebGL 2 §5.14.8:
/// `srcOffset` counts the view's elements).
fn view_arg(cx: &mut Cx<'_>, view: Option<Gc<Object>>, src_offset: u64) -> b::Result<ViewArg> {
    let Some(view) = view else {
        return Ok(ViewArg::Null);
    };
    let Slots::View { element, .. } = cx.rt.slots_of(view)? else {
        return Err(Exception::NotOfType("ArrayBufferView".into()));
    };
    let (buffer, start, length) = crate::text_codec::byte_range(cx.rt, view)?;
    let size = super::bindings::element_size(element);
    let skip = usize::try_from(src_offset)
        .ok()
        .and_then(|o| o.checked_mul(size))
        .filter(|&o| o <= length);
    Ok(match skip {
        Some(skip) => ViewArg::View {
            buffer,
            from: start + skip,
            available: length - skip,
            element,
        },
        None => ViewArg::OutOfRange,
    })
}

/// Runs an upload call with a view argument: the checks and the size of
/// the data first (`need`), then a copy of only those bytes (`call`).
fn with_view<N, C>(
    cx: &mut Cx<'_>,
    this: Platform,
    arg: &ViewArg,
    need: N,
    call: C,
) -> b::Result<()>
where
    N: FnOnce(&mut super::context::Context, SourceInfo) -> Option<Need>,
    C: FnOnce(&mut super::context::Context, PixelSource<'_>),
{
    match *arg {
        ViewArg::Null => call(ctx(cx, this)?, PixelSource::Null),
        ViewArg::OutOfRange => call(ctx(cx, this)?, PixelSource::OutOfRange),
        ViewArg::View {
            buffer,
            from,
            available,
            element,
        } => {
            let info = SourceInfo::View { available, element };
            let Some(Need::Bytes(n)) = need(ctx(cx, this)?, info) else {
                return Ok(());
            };
            let bytes = cx.rt.buffer_range(buffer, from, n)?;
            call(
                ctx(cx, this)?,
                PixelSource::View {
                    bytes: &bytes,
                    element,
                },
            );
        }
    }
    Ok(())
}

/// Premultiplies straight RGBA pixels by their alpha (rounded).
fn premultiply_in_place(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3];
        for c in &mut p[..3] {
            *c = swb_canvas::premultiply(*c, a);
        }
    }
}

/// Reverses the order of the rows of an image `width` pixels wide.
fn flip_rows(rgba: &mut [u8], width: u32) {
    let row = width as usize * 4;
    if row == 0 {
        return;
    }
    let rows = rgba.len() / row;
    for i in 0..rows / 2 {
        let (top, bottom) = rgba.split_at_mut((rows - 1 - i) * row);
        top[i * row..(i + 1) * row].swap_with_slice(&mut bottom[..row]);
    }
}

/// Where the pixels of an image source are.
enum Pixels {
    Canvas(super::sources::CanvasSource),
    /// Premultiplied pixels (a drawing buffer, a decoded image).
    Premultiplied(Arc<Pixmap>),
    ImageData(super::sources::DataSource),
    /// The straight pixels, for a straight upload, of an image of this width,
    /// or of an `ImageBitmap`.
    Straight(Arc<Vec<u8>>, u32),
    /// The straight pixels of a WebGL canvas with
    /// `premultipliedAlpha: false`, of this width.
    StraightCanvas(Arc<Vec<u8>>, u32),
    /// No pixels (the size is 0 x 0).
    None,
}

/// The window `[x0, y0, x1, y1)` of the final image in the source's
/// orientation: the flip selects the rows from the other end.
fn source_window([x0, y0, x1, y1]: [u32; 4], height: u32, flip: bool) -> [u32; 4] {
    if flip {
        [x0, height.saturating_sub(y1), x1, height.saturating_sub(y0)]
    } else {
        [x0, y0, x1, y1]
    }
}

/// An image source, loaded as far as its size: the pixels are read for the
/// region of an upload only.
struct ImageSource {
    width: u32,
    height: u32,
    pixels: Pixels,
    /// The source has its own orientation and alpha state (an
    /// `ImageBitmap`): its pixels go as they are, and the unpack flags do
    /// not apply.
    own_state: bool,
    /// The source is an `HTMLImageElement` or an `HTMLVideoElement`.
    is_element: bool,
}

impl ImageSource {
    /// The RGBA pixels of `window` of the image in its final orientation
    /// (flipped if `flip`), premultiplied or straight; the rows of the
    /// window top first.
    fn read(
        &self,
        cx: &mut Cx<'_>,
        window: [u32; 4],
        (flip, premultiply): (bool, bool),
    ) -> b::Result<Vec<u8>> {
        let [x0, _, x1, _] = window;
        let source = source_window(window, self.height, flip);
        let mut rgba = match &self.pixels {
            Pixels::Canvas(canvas) => canvas.read(source, premultiply)?,
            Pixels::Premultiplied(pixmap) => {
                let mut bytes = super::sources::crop_rgba(pixmap.data(), pixmap.width(), source);
                if !premultiply {
                    unpremultiply(&mut bytes);
                }
                bytes
            }
            Pixels::ImageData(data) => {
                let mut bytes = data.read(cx.rt, source)?;
                if premultiply {
                    premultiply_in_place(&mut bytes);
                }
                bytes
            }
            Pixels::Straight(data, width) => super::sources::crop_rgba(data, *width, source),
            Pixels::StraightCanvas(data, width) => {
                let mut bytes = super::sources::crop_rgba(data, *width, source);
                if premultiply {
                    premultiply_in_place(&mut bytes);
                }
                bytes
            }
            Pixels::None => Vec::new(),
        };
        if flip {
            flip_rows(&mut rgba, x1.saturating_sub(x0));
        }
        Ok(rgba)
    }
}

/// The `SecurityError` of a source that is not origin-clean (WebGL 1
/// §5.14.8).
fn tainted(what: &str) -> Exception {
    Exception::security(format!(
        "The {what} contains cross-origin data, which may not be loaded."
    ))
}

/// The size and the pixels of the image that the `img` element `node` shows; `None` with the
/// error `INVALID_VALUE` for one without pixels.
fn element_source(
    cx: &mut Cx<'_>,
    this: Platform,
    node: swb_dom::NodeId,
) -> b::Result<Option<(u32, u32, Pixels)>> {
    let image = match crate::state::engine_mut(cx.rt)?.image_pixels(node, (300.0, 150.0)) {
        crate::ImageDraw::Pixels(image) => Some(image),
        crate::ImageDraw::Vector(vector) => vector_image(cx, node, vector)?,
        _ => None,
    };
    let Some(image) = image else {
        ctx(cx, this)?.error(ErrorCode::InvalidValue);
        return Ok(None);
    };
    if !image.origin_clean {
        return Err(tainted("image element"));
    }
    let (w, h) = (image.pixels.width(), image.pixels.height());
    // The colors that the premultiplied pixels lost, if the upload wants straight ones.
    let straight = if ctx(cx, this)?.unpack_flags().1 {
        None
    } else {
        crate::state::engine_mut(cx.rt)?.image_straight(node)
    };
    // A decode of a large image takes long.
    cx.rt.check_time()?;
    let pixels = match straight {
        Some(straight) if straight.len() == w as usize * h as usize * 4 => {
            Pixels::Straight(straight, w)
        }
        _ => Pixels::Premultiplied(image.pixels),
    };
    Ok(Some((w, h, pixels)))
}

/// An SVG image as a texture: Chromium draws it at the `width` and the `height` of the element,
/// if the image has a size or the element has one of the two attributes (measured). The image
/// is laid out at its own size, with the element's for what it does not say, and that stretches
/// to the texture (`preserveAspectRatio` does not keep the ratio). `None` for an image without
/// a size, and for one that is too large for the canvas budget.
fn vector_image(
    cx: &mut Cx<'_>,
    node: swb_dom::NodeId,
    vector: crate::VectorDraw,
) -> b::Result<Option<crate::ImagePixels>> {
    use crate::generated::html_image_element::HTMLImageElementImpl;
    let element = crate::state::dom(cx.rt)?.element(node);
    let has = |name| element.is_some_and(|e| e.attr(name).is_some());
    if !(vector.has_size || has("width") || has("height")) {
        return Ok(None);
    }
    let width = <crate::state::WebState as HTMLImageElementImpl>::width(cx, node)?;
    let height = <crate::state::WebState as HTMLImageElementImpl>::height(cx, node)?;
    let size = (width, height);
    let default_size = (width as f32, height as f32);
    let engine = crate::state::engine_mut(cx.rt)?;
    let crate::ImageDraw::Vector(vector) = engine.image_pixels(node, default_size) else {
        return Ok(None);
    };
    let image = engine.vector_pixels(node, vector, size);
    // A large image takes long.
    cx.rt.check_time()?;
    let Some(mut image) = image else {
        return Ok(None);
    };
    let pixels = Arc::clone(&image.pixels);
    let Some(pixels) = crate::canvas_source::at_size(cx.rt, pixels, size, false)? else {
        return Ok(None);
    };
    image.pixels = pixels;
    Ok(Some(image))
}

/// The drawing buffer of a canvas with a WebGL context as a source: its
/// size and pixels (the straight ones of a context with straight colors).
/// A size of 0 without pixels (a lost context, a failed read).
fn drawing_buffer_source(image: Option<super::CanvasImage>) -> (u32, u32, Pixels) {
    match image.map(|i| (i.pixels, i.straight)) {
        Some((Some(pixmap), straight)) => (
            pixmap.width(),
            pixmap.height(),
            match straight {
                Some(straight) => Pixels::StraightCanvas(straight, pixmap.width()),
                None => Pixels::Premultiplied(pixmap),
            },
        ),
        _ => (0, 0, Pixels::None),
    }
}

/// An image source with its size; `None` for a source that uploads nothing:
/// one without pixels (the error is set), and an `OffscreenCanvas` without
/// a context (no error).
fn load_source(cx: &mut Cx<'_>, this: Platform, source: &Source) -> b::Result<Option<ImageSource>> {
    let mut own_state = false;
    let (width, height, pixels) = match *source {
        Source::HTMLCanvasElement(node) => {
            if super::has_context(cx.rt, node)? {
                let (w, h) = crate::state::dom(cx.rt)?
                    .element(node)
                    .map_or((300, 150), swb_dom::canvas_size);
                // The canvas of a lost context, as an `OffscreenCanvas`
                // below; the size 0 is an error first (Chrome 159, measured).
                if w != 0 && h != 0 && super::canvas_lost(cx.rt, node)? {
                    ctx(cx, this)?.error(ErrorCode::InvalidOperation);
                    return Ok(None);
                }
                drawing_buffer_source(super::canvas_image(cx.rt, node)?)
            } else {
                let canvas = super::sources::canvas_source(cx.rt, node)?;
                (canvas.width, canvas.height, Pixels::Canvas(canvas))
            }
        }
        Source::ImageData(image) => {
            let Some(data) = super::sources::data_source(cx.rt, image.object)? else {
                return Err(Exception::NotOfType("ImageData".into()));
            };
            (data.width, data.height, Pixels::ImageData(data))
        }
        Source::HTMLImageElement(node) => {
            let Some(loaded) = element_source(cx, this, node)? else {
                return Ok(None);
            };
            loaded
        }
        Source::HTMLVideoElement(node) => {
            let Some(frame) = crate::state::engine_mut(cx.rt)?.video_pixels(node) else {
                ctx(cx, this)?.error(ErrorCode::InvalidValue);
                return Ok(None);
            };
            if !frame.image.origin_clean {
                return Err(tainted("video element"));
            }
            let (pixels, (w, h)) = (frame.image.pixels, frame.decoded);
            let Some(pixels) = crate::canvas_source::at_size(cx.rt, pixels, (w, h), true)? else {
                ctx(cx, this)?.error(ErrorCode::OutOfMemory);
                return Ok(None);
            };
            (w, h, Pixels::Premultiplied(pixels))
        }
        Source::ImageBitmap(bitmap) => {
            let Some(bitmap) = crate::canvas_bitmap::texture_pixels(cx.rt, bitmap)? else {
                ctx(cx, this)?.error(ErrorCode::InvalidValue);
                return Ok(None);
            };
            if !bitmap.origin_clean {
                return Err(tainted("image bitmap"));
            }
            own_state = true;
            let (w, h) = (bitmap.pixels.width(), bitmap.pixels.height());
            // Without straight pixels the bitmap is premultiplied or opaque.
            let pixels = bitmap.straight.map_or_else(
                || Pixels::Premultiplied(bitmap.pixels),
                |straight| Pixels::Straight(straight, w),
            );
            (w, h, pixels)
        }
        Source::OffscreenCanvas(canvas) => {
            match crate::canvas_offscreen::texture_pixels(cx.rt, canvas)? {
                // A canvas that was transferred has no pixels, as a canvas
                // of the size 0.
                (OffscreenPixels::Detached, _) => {
                    ctx(cx, this)?.error(ErrorCode::InvalidValue);
                    return Ok(None);
                }
                (OffscreenPixels::WebGl(context, _), _) => {
                    // Chromium, measured: the canvas of a lost context is
                    // an `INVALID_OPERATION`.
                    if super::offscreen_lost(cx.rt, context) {
                        ctx(cx, this)?.error(ErrorCode::InvalidOperation);
                        return Ok(None);
                    }
                    drawing_buffer_source(super::offscreen_image(cx.rt, context))
                }
                (OffscreenPixels::Canvas(canvas), has_context) => {
                    let canvas = super::sources::offscreen_source(canvas)?;
                    // Without a context the call does nothing (Chromium,
                    // measured); a canvas without pixels is an error first.
                    if !has_context && canvas.width != 0 && canvas.height != 0 {
                        return Ok(None);
                    }
                    (canvas.width, canvas.height, Pixels::Canvas(canvas))
                }
            }
        }
    };
    // A canvas of width or height 0 has no pixels (Chromium, measured).
    if width == 0 || height == 0 {
        ctx(cx, this)?.error(ErrorCode::InvalidValue);
        return Ok(None);
    }
    Ok(Some(ImageSource {
        width,
        height,
        pixels,
        own_state,
        is_element: matches!(
            source,
            Source::HTMLImageElement(_) | Source::HTMLVideoElement(_)
        ),
    }))
}

/// Whether an upload of `image` converts its colors: `unpackColorSpace` is `display-p3`, and the
/// pixels are not in that space. `UNPACK_COLORSPACE_CONVERSION_WEBGL` of `NONE` keeps the pixels
/// of an image and a video element only (Chrome 159, measured for every source).
fn to_display_p3(cx: &mut Cx<'_>, this: Platform, image: &ImageSource) -> b::Result<bool> {
    if super::bindings::unpack_color_space(cx, this)? != t::PredefinedColorSpace::DisplayP3 {
        return Ok(false);
    }
    let labelled = matches!(&image.pixels, Pixels::ImageData(data) if data.display_p3);
    let kept = image.is_element && !ctx(cx, this)?.unpack_converts_colors();
    Ok(!labelled && !kept)
}

/// The pixels of the window that an upload asked for, as the source of the
/// call.
fn window_source(
    cx: &mut Cx<'_>,
    this: Platform,
    image: &ImageSource,
    window: [u32; 4],
) -> b::Result<PixelSource<'static>> {
    // Without a flip, and "premultiplied" so that no pixel is changed.
    let flags = if image.own_state {
        (false, true)
    } else {
        ctx(cx, this)?.unpack_flags()
    };
    let rgba = if to_display_p3(cx, this, image)? {
        // The colors change in straight pixels, also those of a bitmap that is premultiplied.
        let mut rgba = image.read(cx, window, (flags.0, false))?;
        super::unpack_colors::srgb_to_p3(&mut rgba);
        if flags.1 && !matches!(image.pixels, Pixels::Straight(..)) {
            premultiply_in_place(&mut rgba);
        }
        // Many pixels take long.
        cx.rt.check_time()?;
        rgba
    } else {
        image.read(cx, window, flags)?
    };
    Ok(PixelSource::Image {
        width: image.width,
        height: image.height,
        window,
        rgba,
    })
}

/// `texImage2D` and `texImage3D` with a view or `null`.
pub(crate) fn tex_image_view(
    cx: &mut Cx<'_>,
    this: Platform,
    (spec, three_d): (ImageSpec, bool),
    view: Option<Gc<Object>>,
    src_offset: u64,
) -> b::Result<()> {
    let arg = view_arg(cx, view, src_offset)?;
    with_view(
        cx,
        this,
        &arg,
        |gl, info| gl.tex_image_need(spec, three_d, info),
        |gl, source| gl.tex_image(spec, three_d, source),
    )
}

/// `texImage2D` and `texImage3D` with an image source; `sized` is false for
/// the form without a size, which takes the source's.
pub(crate) fn tex_image_source(
    cx: &mut Cx<'_>,
    this: Platform,
    (mut spec, three_d): (ImageSpec, bool),
    sized: bool,
    source: &Source,
) -> b::Result<()> {
    // The source comes first: one without pixels is `INVALID_VALUE` before
    // every other check (Chromium, measured: probe case
    // `source-check-order`). A source keeps its pixels where they are; only
    // the window of the upload is read, after the checks. Only a buffer
    // at `PIXEL_UNPACK_BUFFER` comes before the source (probe case `pbo-2`).
    let gl = ctx(cx, this)?;
    if !gl.live() || gl.image_form_with_unpack_buffer() {
        return Ok(());
    }
    let Some(image) = load_source(cx, this, source)? else {
        return Ok(());
    };
    if !sized {
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        spec.size = [side(image.width), side(image.height), 1];
    }
    let info = SourceInfo::Image {
        width: image.width,
        height: image.height,
    };
    let Some(Need::Window(window)) = ctx(cx, this)?.tex_image_need(spec, three_d, info) else {
        return Ok(());
    };
    let pixels = window_source(cx, this, &image, window)?;
    ctx(cx, this)?.tex_image(spec, three_d, pixels);
    Ok(())
}

/// `texSubImage2D` and `texSubImage3D` with a view or `null`.
pub(crate) fn tex_sub_image_view(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, region, three_d): (u32, Region, bool),
    format_type: (u32, u32),
    view: Option<Gc<Object>>,
    src_offset: u64,
) -> b::Result<()> {
    let arg = view_arg(cx, view, src_offset)?;
    with_view(
        cx,
        this,
        &arg,
        |gl, info| gl.tex_sub_image_need((target, region), format_type, three_d, info),
        |gl, source| gl.tex_sub_image(target, region, format_type, three_d, source),
    )
}

/// True if the image source is a canvas whose pixels Chromium has in the
/// GPU: with a WebGL context, an `OffscreenCanvas`, or with a 2D context
/// that drew ([`crate::canvas_2d::is_drawn`]).
pub(crate) fn is_canvas(rt: &mut swb_js::Runtime, source: &Source) -> b::Result<bool> {
    match *source {
        Source::HTMLCanvasElement(node) => {
            Ok(super::has_context(rt, node)? || crate::canvas_2d::is_drawn(rt, node)?)
        }
        Source::OffscreenCanvas(_) => Ok(true),
        _ => Ok(false),
    }
}

/// `texSubImage2D` and `texSubImage3D` with an image source; `sized` is
/// false for the form without a size.
pub(crate) fn tex_sub_image_source(
    cx: &mut Cx<'_>,
    this: Platform,
    (target, mut region, three_d): (u32, Region, bool),
    (format_type, sized): ((u32, u32), bool),
    source: &Source,
) -> b::Result<()> {
    // The source comes first, as in `tex_image_source`.
    let gl = ctx(cx, this)?;
    if !gl.live() || gl.image_form_with_unpack_buffer() {
        return Ok(());
    }
    let Some(image) = load_source(cx, this, source)? else {
        return Ok(());
    };
    if !sized {
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        region.size = [side(image.width), side(image.height), 1];
    }
    let info = SourceInfo::Image {
        width: image.width,
        height: image.height,
    };
    let format_type = if !three_d && is_canvas(cx.rt, source)? {
        ctx(cx, this)?.canvas_sub_image_pair(target, region.level, format_type)
    } else {
        format_type
    };
    let need = ctx(cx, this)?.tex_sub_image_need((target, region), format_type, three_d, info);
    let Some(Need::Window(window)) = need else {
        return Ok(());
    };
    let pixels = window_source(cx, this, &image, window)?;
    ctx(cx, this)?.tex_sub_image(target, region, format_type, three_d, pixels);
    Ok(())
}

// ----- Textures -----

pub(crate) fn create_texture(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_texture();
    made(cx, this, ObjectKind::Texture, id)
}

pub(crate) fn bind_texture(
    cx: &mut Cx<'_>,
    this: Platform,
    target: u32,
    texture: Option<Platform>,
) -> b::Result<()> {
    let object = optional(cx.rt, texture)?;
    ctx(cx, this)?.bind_texture(target, object);
    Ok(())
}

// ----- Samplers -----

pub(crate) fn create_sampler(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
    let id = ctx(cx, this)?.create_sampler();
    made(cx, this, ObjectKind::Sampler, id)
}

pub(crate) fn bind_sampler(
    cx: &mut Cx<'_>,
    this: Platform,
    unit: u32,
    sampler: Option<Platform>,
) -> b::Result<()> {
    let sampler = optional(cx.rt, sampler)?;
    ctx(cx, this)?.bind_sampler(unit, sampler);
    Ok(())
}

/// `samplerParameteri` and `samplerParameterf`.
pub(crate) fn sampler_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    sampler: Platform,
    (pname, value, float): (u32, f64, bool),
) -> b::Result<()> {
    let Some(sampler) = optional(cx.rt, Some(sampler))? else {
        return Ok(());
    };
    ctx(cx, this)?.sampler_parameter(sampler, pname, value, float);
    Ok(())
}

pub(crate) fn get_sampler_parameter(
    cx: &mut Cx<'_>,
    this: Platform,
    sampler: Platform,
    pname: u32,
) -> b::Result<Value> {
    let Some(sampler) = optional(cx.rt, Some(sampler))? else {
        return Ok(Value::Null);
    };
    let param = ctx(cx, this)?.sampler_parameter_value(sampler, pname);
    param_value(cx, this, param)
}

/// `getShaderPrecisionFormat`: the driver's answer (`Ready`), `null` with
/// `INVALID_ENUM` for a bad shader or precision type.
pub(crate) fn get_shader_precision_format(
    cx: &mut Cx<'_>,
    this: Platform,
    shader: u32,
    precision: u32,
) -> b::Result<Option<Gc<Object>>> {
    let Some(format) = ctx(cx, this)?.shader_precision_format(shader, precision) else {
        return Ok(None);
    };
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(format)?;
    Ok(Some(cx.rt.new_host_object(
        realm,
        crate::generated::WEB_GL_SHADER_PRECISION_FORMAT,
        data,
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flipped_window_reads_the_rows_from_the_other_end() {
        assert_eq!(source_window([1, 0, 3, 2], 10, false), [1, 0, 3, 2]);
        assert_eq!(source_window([1, 0, 3, 2], 10, true), [1, 8, 3, 10]);
        assert_eq!(source_window([0, 3, 1, 4], 4, true), [0, 0, 1, 1]);
        // Only the window is copied: 2 x 1 pixels of a wide image.
        let data: Vec<u8> = (0..4 * 3 * 4).map(|i| i as u8).collect();
        let crop = crate::webgl::sources::crop_rgba(&data, 4, [1, 2, 3, 3]);
        assert_eq!(crop, data[(2 * 4 + 1) * 4..(2 * 4 + 3) * 4]);
    }

    #[test]
    fn flips_and_alpha() {
        let mut rgba = vec![1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];
        flip_rows(&mut rgba, 1);
        assert_eq!(rgba, [3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1]);
        let mut p = vec![255, 128, 0, 128];
        premultiply_in_place(&mut p);
        assert_eq!(p, [128, 64, 0, 128]);
        unpremultiply(&mut p);
        assert_eq!(p, [255, 128, 0, 128]);
    }
}
