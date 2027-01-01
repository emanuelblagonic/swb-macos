//! Image decoding: raster formats into premultiplied RGBA pixmaps, SVG
//! into a vector image (see [`crate::svg`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ImageDecoder;
use image::metadata::Orientation;
use swb_layout::{NaturalSize, Rect};
use swb_text::FontContext;
use thiserror::Error;
use tiny_skia::{IntSize, Pixmap};

use crate::avif;
use crate::raster::render_size;
use crate::reduce::{ReduceBudget, Reductions};
use crate::svg::{CountBudget, FrameBudget, SvgImage, VectorCache};

/// The most pixels of an SVG image that a canvas gets: 8 Mpx, 32 MiB.
const MAX_CANVAS_PIXELS: u32 = 8 * 1024 * 1024;

/// The MIME type of SVG images. Chromium decodes an image as SVG only if
/// its response has this type; it does not sniff SVG.
pub const SVG_MIME_TYPE: &str = "image/svg+xml";

/// The MIME types of the formats that swb decodes: the names from
/// Chromium's list of supported image types for the raster formats of
/// [`decode`], and SVG.
const SUPPORTED_TYPES: &[&str] = &[
    "image/png",
    "image/x-png",
    "image/apng",
    "image/jpeg",
    "image/jpg",
    "image/pjpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "image/bmp",
    "image/vnd.microsoft.icon",
    "image/x-icon",
    SVG_MIME_TYPE,
];

/// True if swb decodes images of the MIME type `essence` (type and
/// subtype, without parameters; ASCII case-insensitive). For the `type`
/// attribute of `<source>` elements.
pub fn is_supported_image_type(essence: &str) -> bool {
    SUPPORTED_TYPES
        .iter()
        .any(|t| t.eq_ignore_ascii_case(essence))
}

/// A decoded image.
#[derive(Debug)]
pub struct DecodedImage {
    /// A number that no other image of the process has (see
    /// [`DecodedImage::id`]).
    id: u64,
    kind: ImageKind,
    /// The reduced levels of a raster image, made when it is drawn small.
    reductions: Reductions,
    /// The file of a raster image whose colors the premultiplication changed
    /// ([`DecodedImage::straight`]).
    source: Option<Arc<[u8]>>,
}

/// The two kinds of images.
#[derive(Debug)]
pub(crate) enum ImageKind {
    /// Pixels, premultiplied RGBA. One pixel is one CSS px. Shared, so
    /// that a video frame is not copied ([`DecodedImage::from_shared_pixmap`]).
    Raster(Arc<Pixmap>),
    /// An SVG image, rendered at the size it is drawn at.
    Vector(Box<SvgImage>),
}

impl DecodedImage {
    /// The natural dimensions in CSS px. A raster image has both; an SVG
    /// image can lack any of them.
    pub fn natural_size(&self) -> NaturalSize {
        match &self.kind {
            ImageKind::Raster(pixmap) => {
                NaturalSize::fixed(pixmap.width() as f32, pixmap.height() as f32)
            }
            ImageKind::Vector(svg) => svg.natural_size(),
        }
    }

    /// The pixels of a raster image; `None` for a vector image.
    pub fn raster(&self) -> Option<&Pixmap> {
        match &self.kind {
            ImageKind::Raster(pixmap) => Some(pixmap.as_ref()),
            ImageKind::Vector(_) => None,
        }
    }

    /// The pixels of a raster image, shared (`drawImage` of Canvas 2D reads
    /// them without a copy); `None` for a vector image.
    pub fn shared_raster(&self) -> Option<Arc<Pixmap>> {
        match &self.kind {
            ImageKind::Raster(pixmap) => Some(Arc::clone(pixmap)),
            ImageKind::Vector(_) => None,
        }
    }

    /// The straight RGBA pixels of a raster image that premultiplied pixels
    /// do not hold: the colors under alpha 0, and the exact colors under a
    /// small alpha. WebGL textures and bitmaps of `premultiplyAlpha: "none"`
    /// have them (Chrome 159, measured), and pages keep data there. It is a
    /// new decode of the file. `None` if [`DecodedImage::raster`] has all
    /// that the file has.
    pub fn straight(&self) -> Option<Vec<u8>> {
        let (width, height, rgba) = decode_straight(self.source.as_deref()?)?;
        let raster = self.raster()?;
        ((width, height) == (raster.width(), raster.height())).then_some(rgba)
    }

    /// The bytes of the file that the image keeps for [`DecodedImage::straight`].
    pub fn kept_file_bytes(&self) -> usize {
        self.source.as_ref().map_or(0, |file| file.len())
    }

    /// True for an SVG image, which has no pixels of its own.
    pub fn is_vector(&self) -> bool {
        matches!(self.kind, ImageKind::Vector(_))
    }

    /// An SVG image of `concrete` CSS px drawn at `size` pixels, for a canvas, which reads
    /// pixels; from `cache` if it was drawn like this before. One that needs more work than
    /// the images of a frame may, or more than [`MAX_CANVAS_PIXELS`] pixels, has fewer pixels,
    /// so that the caller scales them. `None` for a raster image and for an empty size.
    pub fn vector_pixels(
        &self,
        concrete: (f32, f32),
        size: (u32, u32),
        cache: &VectorCache,
        fonts: &mut FontContext,
    ) -> Option<Arc<Pixmap>> {
        let ImageKind::Vector(svg) = &self.kind else {
            return None;
        };
        if !(concrete.0 > 0.0 && concrete.1 > 0.0) {
            return None;
        }
        let area = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let size = render_size(area, MAX_CANVAS_PIXELS)?;
        cache.get(
            svg,
            size,
            concrete,
            &mut FrameBudget::new(),
            &fonts.glyphs(),
        )
    }

    /// An image that shares `pixmap` (premultiplied RGBA, one pixel per CSS
    /// px): a frame of a video, which the media pipeline's pool takes back
    /// when no image holds it any more (ADR 0047 section 9). Each call makes
    /// a new image with a new [`DecodedImage::id`].
    pub fn from_shared_pixmap(pixmap: Arc<Pixmap>) -> DecodedImage {
        DecodedImage::new(ImageKind::Raster(pixmap))
    }

    /// A number that no other decoded image of the process has: the damage
    /// of a frame (`crate::damage`) tells a newly decoded image from the
    /// one that the last frame drew.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn kind(&self) -> &ImageKind {
        &self.kind
    }

    /// The reduced levels of a raster image.
    pub(crate) fn reductions(&self) -> &Reductions {
        &self.reductions
    }

    /// Makes the reduced copies that a draw which covers a box of `width` x `height` device
    /// px reads (ADR 0024). A thread that decodes an image does it for the thread that
    /// draws: the first halving of a photo takes some 20 ms. A draw that needs a smaller
    /// copy (`object-fit: contain`) makes it from these. A side of 0 is one that depends on
    /// the image. Nothing for an SVG image.
    pub fn reduce_for(&self, (width, height): (f32, f32)) {
        let ImageKind::Raster(pixels) = &self.kind else {
            return;
        };
        let scale = [
            width / pixels.width() as f32,
            height / pixels.height() as f32,
        ]
        .into_iter()
        .filter(|scale| scale.is_finite())
        .fold(0.0, f32::max);
        if scale > 0.0 {
            self.reductions
                .level(pixels, scale, scale, &mut ReduceBudget::new());
        }
    }

    pub(crate) fn new(kind: ImageKind) -> Self {
        /// The id of the next decoded image (0 means "no image").
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        DecodedImage {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            kind,
            reductions: Reductions::default(),
            source: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_pixmap(pixmap: Pixmap) -> Self {
        DecodedImage::new(ImageKind::Raster(Arc::new(pixmap)))
    }
}

/// Image decoding errors.
#[derive(Debug, Error)]
pub enum ImageError {
    /// The format is not supported or not recognized.
    #[error("unsupported image format")]
    Unsupported,
    /// The data is corrupt.
    #[error("cannot decode image: {0}")]
    Decode(String),
    /// The image is too large.
    #[error("image too large: {0}x{1}")]
    TooLarge(u32, u32),
    /// The SVG image is invalid or exceeds a limit.
    #[error("cannot decode SVG image: {0}")]
    Svg(String),
}

/// Images larger than this many pixels in either dimension are rejected.
pub(crate) const MAX_DIMENSION: u32 = 16_384;

/// Images with more pixels than this are rejected: 64 Mpx is 256 MiB as
/// RGBA.
pub(crate) const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// The allocation limit for the decoder: enough for `MAX_PIXELS` with 16
/// bits per channel.
const MAX_DECODER_ALLOC: u64 = MAX_PIXELS * 8;

/// Decodes an image with the given MIME type essence: SVG for
/// [`SVG_MIME_TYPE`], otherwise a raster format recognized from the data
/// (see [`decode`]).
pub fn decode_with_type(data: &[u8], mime_type: Option<&str>) -> Result<DecodedImage, ImageError> {
    decode_in_document(data, mime_type, &CountBudget::default())
}

/// Like [`decode_with_type`], for an image of a document whose SVG images
/// share `counting` (a [`CountBudget`] per document).
pub fn decode_in_document(
    data: &[u8],
    mime_type: Option<&str>,
    counting: &CountBudget,
) -> Result<DecodedImage, ImageError> {
    if mime_type == Some(SVG_MIME_TYPE) {
        Ok(DecodedImage::new(ImageKind::Vector(Box::new(
            crate::svg::decode_counting(data, counting)?,
        ))))
    } else {
        decode(data)
    }
}

/// Decodes PNG, JPEG, GIF (first frame), WebP, BMP, ICO and AVIF data.
///
/// The size is checked from the image header before the pixels are
/// decoded, so a small file that declares a huge image costs no memory.
pub fn decode(data: &[u8]) -> Result<DecodedImage, ImageError> {
    if avif::is_avif(data) {
        return decode_avif(data);
    }
    let Some((patched, no_pixel_data)) = gif_with_color_table(data) else {
        return decode_raster(data);
    };
    // A frame without pixel data (Leaflet's `emptyImageUrl`) is a
    // transparent image of the size of the screen in Chromium; other data
    // that the decoder refuses stays an error (a broken image).
    decode_raster(&patched).or_else(|error| {
        if !no_pixel_data {
            return Err(error);
        }
        let (_, width, height) = check_raster(&patched)?;
        let pixmap = Pixmap::new(width.max(1), height.max(1)).ok_or(error)?;
        Ok(DecodedImage::new(ImageKind::Raster(Arc::new(pixmap))))
    })
}

/// [`decode`] for data that the decoder accepts as it is. The orientation in
/// the Exif data of a JPEG or PNG file turns and mirrors the pixels
/// (`image-orientation: from-image`,
/// <https://www.w3.org/TR/css-images-3/#the-image-orientation>): phones save
/// every photo as the sensor lies. Chromium 148 does so for those two formats
/// only, and the natural size, backgrounds and `drawImage()` take the turned
/// image (`tools/probes/exif-orientation.json`).
fn decode_raster(data: &[u8]) -> Result<DecodedImage, ImageError> {
    let file = data;
    let (w, h, mut data) = raster_rgba(file)?;
    // The file stays only where the pixels lose colors, and never takes more
    // memory than they do (a file can have any amount of metadata).
    let source = (loses_colors(&data) && file.len() <= data.len().max(4096)).then(|| file.into());
    premultiply(&mut data);
    let pixmap = match IntSize::from_wh(w, h) {
        Some(size) => Pixmap::from_vec(data, size)
            .ok_or_else(|| ImageError::Decode("bad buffer size".into()))?,
        // A zero-size image: use one transparent pixel.
        None => Pixmap::new(1, 1).ok_or(ImageError::TooLarge(w, h))?,
    };
    let mut image = DecodedImage::new(ImageKind::Raster(Arc::new(pixmap)));
    image.source = source;
    Ok(image)
}

/// Whether a premultiplication of the straight `rgba` pixels changes a color
/// for good: one that is not black, under an alpha that is not 255.
fn loses_colors(rgba: &[u8]) -> bool {
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels
        .iter()
        .any(|&[r, g, b, a]| a != 255 && (r | g | b) != 0)
}

/// The straight (not premultiplied) RGBA pixels of a raster image that the
/// decoder accepts as it is, turned by its Exif orientation: the width, the
/// height and the bytes, rows top first.
fn raster_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>), ImageError> {
    let (format, mut decoder) = raster_decoder(data)?;
    let orientation = orientation_of(format, &mut decoder);
    let mut decoded = image::DynamicImage::from_decoder(decoder).map_err(|e| decode_error(&e))?;
    decoded.apply_orientation(orientation);
    let rgba = decoded.into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

/// How the Exif data of a still image turns it: `NoTransforms` for formats
/// that Chromium does not turn (WebP, GIF, BMP, ICO) and for Exif data that
/// cannot be read. The decoder reads only the first Exif directory and
/// ignores values other than 1 to 8.
pub(crate) fn orientation_of(
    format: image::ImageFormat,
    decoder: &mut impl ImageDecoder,
) -> Orientation {
    if !matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png) {
        return Orientation::NoTransforms;
    }
    decoder.orientation().unwrap_or(Orientation::NoTransforms)
}

/// True if `orientation` swaps the width and the height.
pub(crate) fn swaps_axes(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

/// [`decode`] without the premultiplication, for a consumer that needs the
/// colors of transparent pixels (`createImageBitmap` with `premultiplyAlpha:
/// "none"`, ADR 0181): the width, the height and the straight RGBA bytes,
/// rows top first. `None` for data that cannot be decoded, for an image
/// without pixels, and for a format that is decoded premultiplied only
/// (AVIF); the caller then takes [`decode`].
pub fn decode_straight(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if avif::is_avif(data) {
        return None;
    }
    let (w, h, bytes) = raster_rgba(data).ok()?;
    (w > 0 && h > 0).then_some((w, h, bytes))
}

/// [`decode`] for an AVIF file (ADR 0055).
fn decode_avif(data: &[u8]) -> Result<DecodedImage, ImageError> {
    let image = avif::decode(data).map_err(avif_error)?;
    let size = IntSize::from_wh(image.width, image.height)
        .ok_or(ImageError::TooLarge(image.width, image.height))?;
    let pixmap = Pixmap::from_vec(image.data, size)
        .ok_or_else(|| ImageError::Decode("bad buffer size".into()))?;
    Ok(DecodedImage::new(ImageKind::Raster(Arc::new(pixmap))))
}

fn avif_error(e: avif::AvifError) -> ImageError {
    match e {
        avif::AvifError::TooLarge(w, h) => ImageError::TooLarge(w, h),
        e => ImageError::Decode(e.to_string()),
    }
}

/// The size of the color table that [`gif_with_color_table`] adds: 256
/// entries of 3 bytes.
const GIF_BLACK_TABLE: usize = 256 * 3;

/// A copy of a GIF whose first frame has no color table, with an all-black
/// global color table, and whether that frame has no pixel data (its first
/// data sub-block is the block terminator); `None` for any other data.
/// GIF 89a section 18 and
/// 20 (<https://www.w3.org/Graphics/GIF/spec-gif89a.txt>) give a frame its
/// local table or else the global one, and the decoder of the `image`
/// crate fails when there is neither ("no color table available for
/// current frame"). Chromium draws such a frame (Leaflet's
/// `emptyImageUrl` is one): its pixels are opaque black (measured, probe
/// `gif-without-color-table-pixels`), and a frame without pixel data is
/// transparent. The copy only makes the decoder accept the data; the
/// header checks of [`raster_decoder`] see the same size.
fn gif_with_color_table(data: &[u8]) -> Option<(Vec<u8>, bool)> {
    const GLOBAL_TABLE: u8 = 0x80;
    if !(data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")) {
        return None;
    }
    // Logical screen descriptor: width, height, packed flags, background
    // color index, pixel aspect ratio.
    let flags = *data.get(10)?;
    if flags & GLOBAL_TABLE != 0 {
        return None;
    }
    // Skip the extensions in front of the first image descriptor.
    let mut at = 13;
    loop {
        match *data.get(at)? {
            0x21 => {
                at += 2;
                loop {
                    let size = usize::from(*data.get(at)?);
                    at += 1 + size;
                    if size == 0 {
                        break;
                    }
                }
            }
            0x2C => break,
            _ => return None,
        }
    }
    // Image descriptor: separator, left, top, width, height, packed flags.
    let frame_flags = *data.get(at + 9)?;
    if frame_flags & GLOBAL_TABLE != 0 {
        return None;
    }
    // Table based image data: the LZW minimum code size, then the data
    // sub-blocks; a first block of size 0 ends the data at once.
    let no_pixel_data = data.get(at + 11) == Some(&0);
    let mut patched = Vec::with_capacity(data.len() + GIF_BLACK_TABLE);
    patched.extend_from_slice(data.get(..10)?);
    // A global table of 2^(7 + 1) entries.
    patched.push(flags | GLOBAL_TABLE | 0x07);
    patched.extend_from_slice(data.get(11..13)?);
    patched.resize(patched.len() + GIF_BLACK_TABLE, 0);
    patched.extend_from_slice(data.get(13..)?);
    Some((patched, no_pixel_data))
}

/// The width and height that the header of raster image data declares, if
/// they are acceptable; nothing is decoded. A caller can charge the
/// decoded size to a budget before it decodes.
pub fn raster_size(data: &[u8]) -> Option<(u32, u32)> {
    if avif::is_avif(data) {
        return avif::dimensions(data).ok();
    }
    check_raster(data).ok().map(|(_, w, h)| (w, h))
}

/// The format, width and height of raster image data whose header declares
/// an acceptable size. Nothing is decoded beyond the header.
pub(crate) fn check_raster(data: &[u8]) -> Result<(image::ImageFormat, u32, u32), ImageError> {
    let (format, decoder) = raster_decoder(data)?;
    let (width, height) = decoder.dimensions();
    Ok((format, width, height))
}

/// The format of raster image data and a decoder for it, after the size in
/// its header has been checked against the limits.
pub(crate) fn raster_decoder(
    data: &[u8],
) -> Result<(image::ImageFormat, impl ImageDecoder + '_), ImageError> {
    let format = image::guess_format(data).map_err(|_| ImageError::Unsupported)?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODER_ALLOC);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| decode_error(&e))?;
    let (w, h) = decoder.dimensions();
    if w > MAX_DIMENSION || h > MAX_DIMENSION || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(ImageError::TooLarge(w, h));
    }
    Ok((format, decoder))
}

fn decode_error(e: &image::ImageError) -> ImageError {
    ImageError::Decode(e.to_string())
}

pub(crate) fn premultiply(data: &mut [u8]) {
    let (pixels, _) = data.as_chunks_mut::<4>();
    for px in pixels {
        let a = u32::from(px[3]);
        if a == 255 {
            continue;
        }
        for c in &mut px[..3] {
            *c = mul_255(u32::from(*c), a) as u8;
        }
    }
}

/// `a * b / 255`, rounded to nearest, for `a` and `b` in 0 to 255.
pub(crate) fn mul_255(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let pixels = rgba.repeat((width * height) as usize);
        let img = image::RgbaImage::from_raw(width, height, pixels).unwrap();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn mul_255_matches_the_16_bit_formula() {
        for a in 0..=255u16 {
            for b in 0..=255u16 {
                let expected = (a * b + 127) / 255;
                assert_eq!(mul_255(u32::from(a), u32::from(b)), u32::from(expected));
            }
        }
    }

    /// The files of `tests/data/exif/` (`tools/make_exif_cases.py`): 64 x 32
    /// px, green at the top left (16 px), a blue bar at the top (x 24 to 40,
    /// 8 px), red elsewhere.
    fn exif_file(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/exif")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// Where the pixel (`x`, `y`) of a 64 x 32 picture goes under the Exif
    /// orientation `value` (1 to 8), and the size of the result
    /// (<https://www.cipa.jp/std/documents/e/DC-008-2012_E.pdf>, tag 0x0112).
    fn oriented(value: u8, x: u32, y: u32) -> ((u32, u32), (u32, u32)) {
        let (width, height) = (64, 32);
        let (to_x, to_y) = (width - 1 - x, height - 1 - y);
        match value {
            1 => ((x, y), (width, height)),
            2 => ((to_x, y), (width, height)),
            3 => ((to_x, to_y), (width, height)),
            4 => ((x, to_y), (width, height)),
            5 => ((y, x), (height, width)),
            6 => ((to_y, x), (height, width)),
            7 => ((to_y, to_x), (height, width)),
            _ => ((y, to_x), (height, width)),
        }
    }

    /// The size of the decoded image and whether the marks are where
    /// orientation `o` puts them (`o` 1 is the picture as it is stored).
    fn marks_follow(name: &str, o: u8) -> ((u32, u32), bool) {
        let image = decode(&exif_file(name)).unwrap();
        let raster = image.raster().unwrap();
        let size = (raster.width(), raster.height());
        let is = |at: (u32, u32), rgb: [u8; 3]| {
            let p = raster.pixel(at.0, at.1).unwrap().demultiply();
            [p.red(), p.green(), p.blue()]
                .iter()
                .zip(rgb)
                .all(|(a, b)| a.abs_diff(b) < 40)
        };
        let ok = [
            ((8, 8), [0, 255, 0]),
            ((32, 4), [0, 0, 255]),
            ((50, 20), [255, 0, 0]),
            ((8, 24), [255, 0, 0]),
        ]
        .iter()
        .all(|&((x, y), rgb)| is(oriented(o, x, y).0, rgb));
        (size, ok)
    }

    /// Chromium 148 turns JPEG and PNG files by all eight values of the Exif
    /// orientation (`tools/probes/exif-orientation.json`).
    #[test]
    fn the_exif_orientation_turns_and_mirrors_the_pixels() {
        for o in 1..=8 {
            let expected_size = oriented(o, 0, 0).1;
            for name in [format!("jpeg-o{o}.jpg"), format!("png-o{o}.png")] {
                assert_eq!(marks_follow(&name, o), (expected_size, true), "{name}");
            }
        }
    }

    /// Unusual and damaged Exif data: the values 0 and 9, an orientation of
    /// the type LONG, and an entry that is cut turn nothing (Chromium 148);
    /// both byte orders, an entry after another one, and an Exif segment
    /// after another APP1 segment turn.
    #[test]
    fn unusual_exif_data_turns_as_chromium_does() {
        for name in [
            "jpeg-none.jpg",
            "jpeg-o0.jpg",
            "jpeg-o9.jpg",
            "jpeg-long-o6.jpg",
            "jpeg-cut-o6.jpg",
        ] {
            assert_eq!(marks_follow(name, 1), ((64, 32), true), "{name}");
        }
        for name in ["jpeg-le-o6.jpg", "jpeg-after-o6.jpg", "jpeg-second-o6.jpg"] {
            assert_eq!(marks_follow(name, 6), ((32, 64), true), "{name}");
        }
    }

    /// Chromium 148 turns no WebP file, whatever its Exif data says.
    #[test]
    fn a_webp_file_is_not_turned() {
        assert_eq!(marks_follow("webp-o6.webp", 1), ((64, 32), true));
    }

    /// Damaged Exif data does not stop the decoder: every file that cuts the
    /// Exif segment of an orientation file at a byte, or sets one byte of it
    /// to a value that makes a length, a count or an offset large, decodes or
    /// fails without a panic, quickly. The size is that of the picture, turned
    /// or not.
    #[test]
    fn hostile_exif_data_is_bounded() {
        let start = std::time::Instant::now();
        let file = exif_file("jpeg-after-o6.jpg");
        // The segment: FF E1, the length, "Exif\0\0", the TIFF structure.
        let end = 4 + usize::from(u16::from_be_bytes([file[4], file[5]]));
        assert_eq!(&file[2..4], b"\xff\xe1");
        let mut variants = 0;
        for at in 6..end {
            for value in [0x00, 0x7f, 0xff] {
                let mut data = file.clone();
                data[at] = value;
                let size = decode(&data).map(|i| i.natural_size());
                assert!(size.is_ok(), "byte {at} = {value:#x}");
                variants += 1;
            }
        }
        // Cut inside the segment: the file is damaged and may fail.
        for cut in 2..end {
            let _ = decode(&file[..cut]);
            variants += 1;
        }
        // An IFD that points to itself, a count over the end, an offset over
        // the end.
        let tiff = b"MM\0*\0\0\0\x08\xff\xff\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\x08";
        for tiff in [
            &tiff[..],
            b"MM\0*\xff\xff\xff\xff",
            b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\x08\0\0\0",
        ] {
            let mut segment = b"\xff\xe1".to_vec();
            segment.extend(((tiff.len() + 8) as u16).to_be_bytes());
            segment.extend(b"Exif\0\0");
            segment.extend(tiff);
            let mut data = file[..2].to_vec();
            data.extend(segment);
            data.extend(&file[end..]);
            assert!(decode(&data).is_ok());
            variants += 1;
        }
        assert!(variants > 100);
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    #[test]
    fn an_image_with_colors_under_its_alpha_gives_them_back() {
        // Alpha 0 and 3 lose the color in premultiplied pixels.
        for alpha in [0, 3, 128] {
            let image = decode(&png(2, 1, [200, 100, 50, alpha])).unwrap();
            assert_eq!(
                image.straight(),
                Some([200, 100, 50, alpha].repeat(2)),
                "{alpha}"
            );
        }
        // Nothing is lost: no file stays.
        for rgba in [[200, 100, 50, 255], [0, 0, 0, 0], [0, 0, 0, 7]] {
            let image = decode(&png(2, 1, rgba)).unwrap();
            assert!(image.source.is_none(), "{rgba:?}");
            assert_eq!(image.straight(), None);
        }
    }

    #[test]
    fn an_image_is_reduced_ahead_of_its_draw() {
        let image = DecodedImage::from_pixmap(Pixmap::new(400, 300).unwrap());
        // No reduction for a box that is large, or unknown in both sides.
        for size in [
            (300.0, 300.0),
            (1000.0, 60.0),
            (0.0, 0.0),
            (f32::NAN, f32::INFINITY),
        ] {
            image.reduce_for(size);
            assert_eq!(image.reductions().bytes(), 0, "{size:?}");
        }
        // `cover` draws it at 0.2, `contain` at 0.15.
        image.reduce_for((60.0, 60.0));
        let made = image.reductions().bytes();
        assert_eq!(made, (200 * 150 + 100 * 75) * 4);
        let mut none = ReduceBudget::with_pixels(0);
        for scale in [0.2, 0.15] {
            let pixels = image.raster().unwrap();
            let level = image.reductions().level(pixels, scale, scale, &mut none);
            let size = level.map(|level| (level.width(), level.height()));
            assert!(matches!(size, Some((100, 75))), "{scale}: {size:?}");
        }
        assert!(!none.skipped());
        // The height depends on the image.
        let image = DecodedImage::from_pixmap(Pixmap::new(400, 300).unwrap());
        image.reduce_for((60.0, 0.0));
        assert_eq!(image.reductions().bytes(), made);
    }

    #[test]
    fn decodes_png_and_premultiplies() {
        let image = decode(&png(1, 1, [255, 0, 0, 128])).unwrap();
        assert_eq!(image.natural_size(), NaturalSize::fixed(1.0, 1.0));
        let px = image.raster().unwrap().pixel(0, 0).unwrap();
        assert_eq!(px.alpha(), 128);
        assert_eq!(px.red(), 128);
    }

    #[test]
    fn a_straight_decode_keeps_the_color_of_a_transparent_pixel() {
        let (w, h, data) = decode_straight(&png(1, 1, [200, 100, 50, 0])).unwrap();
        assert_eq!((w, h, data), (1, 1, vec![200, 100, 50, 0]));
        assert_eq!(decode_straight(b"no image"), None);
    }

    /// The header of a 24-bit BMP file without pixel data.
    pub(crate) fn bmp_header(width: i32, height: i32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&54u32.to_le_bytes()); // file size
        out.extend_from_slice(&[0; 4]); // reserved
        out.extend_from_slice(&54u32.to_le_bytes()); // pixel data offset
        out.extend_from_slice(&40u32.to_le_bytes()); // info header size
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&24u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&[0; 24]); // compression, sizes, colors
        out
    }

    #[test]
    fn rejects_huge_images_before_decoding() {
        // 54 bytes that declare a 20000x20000 image: decoding would need
        // 1.6 GB of RGBA.
        assert!(matches!(
            decode(&bmp_header(20_000, 20_000)),
            Err(ImageError::TooLarge(20_000, 20_000))
        ));
        assert!(matches!(
            decode(&bmp_header(16_000, 16_000)),
            Err(ImageError::TooLarge(16_000, 16_000))
        ));
        assert!(check_raster(&bmp_header(20_000, 20_000)).is_err());
    }

    #[test]
    fn supported_types() {
        for t in [
            "image/png",
            "IMAGE/PNG",
            "image/webp",
            "image/avif",
            "image/svg+xml",
            "image/x-icon",
        ] {
            assert!(is_supported_image_type(t), "{t}");
        }
        for t in [
            "image/jxl",
            "image/heic",
            "video/webm",
            "image/png; a=b",
            "",
        ] {
            assert!(!is_supported_image_type(t), "{t}");
        }
    }

    /// A GIF of `width` x `height` with `frame` as the rest of the data
    /// after the 13-byte header (no global color table).
    fn gif_without_table(width: u16, height: u16, frame: &[u8]) -> Vec<u8> {
        let mut out = b"GIF89a".to_vec();
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0]);
        out.extend_from_slice(frame);
        out
    }

    #[test]
    fn decodes_a_gif_without_color_table() {
        // Leaflet's `emptyImageUrl`: one frame, no table, no pixel data.
        let leaflet = b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\0\x3b";
        let image = decode(&gif_without_table(1, 1, leaflet)).unwrap();
        assert_eq!(image.natural_size(), NaturalSize::fixed(1.0, 1.0));
        assert_eq!(image.raster().unwrap().pixel(0, 0).unwrap().alpha(), 0);
        // 2 x 1 with pixel data (indexes 0 and 1; LZW with minimum code
        // size 2: clear, 0, 1, end): Chromium draws opaque black.
        let frame = b"\x2c\0\0\0\0\x02\0\x01\0\0\x02\x02\x44\x0a\0\x3b";
        let image = decode(&gif_without_table(2, 1, frame)).unwrap();
        let pixmap = image.raster().unwrap();
        for x in 0..2 {
            let px = pixmap.pixel(x, 0).unwrap();
            assert_eq!(
                (px.red(), px.green(), px.blue(), px.alpha()),
                (0, 0, 0, 255)
            );
        }
    }

    #[test]
    fn a_broken_gif_without_color_table_stays_an_error() {
        // Pixel data that is not valid LZW (a code above the table) and a
        // file cut after the image descriptor: broken images, not
        // transparent ones.
        let corrupt = b"\x2c\0\0\0\0\x02\0\x01\0\0\x02\x02\xff\xff\0\x3b";
        assert!(decode(&gif_without_table(2, 1, corrupt)).is_err());
        let truncated = b"\x2c\0\0\0\0\x02\0\x01\0\0";
        assert!(decode(&gif_without_table(2, 1, truncated)).is_err());
    }

    #[test]
    fn a_huge_gif_without_color_table_is_refused() {
        // A 65535 x 65535 screen and a frame with no data: no allocation.
        let frame = b"\x2c\0\0\0\0\xff\xff\xff\xff\0\x02\0\x3b";
        let result = decode(&gif_without_table(65535, 65535, frame));
        assert!(matches!(result, Err(ImageError::TooLarge(65535, 65535))));
    }

    #[test]
    fn a_gif_with_a_table_is_not_changed() {
        let mut with_global = gif_without_table(1, 1, b"\x3b");
        with_global[10] = 0x80;
        assert!(gif_with_color_table(&with_global).is_none());
        let with_local = gif_without_table(1, 1, b"\x2c\0\0\0\0\x01\0\x01\0\x80");
        assert!(gif_with_color_table(&with_local).is_none());
        assert!(gif_with_color_table(b"GIF89a").is_none());
        assert!(gif_with_color_table(b"GIF89a\x01\0\x01\0\0\0\0\x21").is_none());
        assert!(gif_with_color_table(b"not a gif at all").is_none());
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode(b"not an image").is_err());
    }

    #[test]
    fn the_mime_type_selects_svg() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"/>"#;
        let image = decode_with_type(svg, Some(SVG_MIME_TYPE)).unwrap();
        assert!(image.raster().is_none());
        assert_eq!(image.natural_size(), NaturalSize::fixed(4.0, 2.0));
        // Without the type, SVG is not sniffed.
        assert!(decode_with_type(svg, Some("image/png")).is_err());
        assert!(decode_with_type(svg, None).is_err());
        // A PNG with the SVG type is not an SVG image.
        let png = png(1, 1, [0, 0, 0, 255]);
        assert!(decode_with_type(&png, Some(SVG_MIME_TYPE)).is_err());
    }
}
