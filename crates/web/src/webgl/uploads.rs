//! Texture uploads and copies (WebGL 2 §3.7.6 and §5.14.8, WebGL 1
//! §5.14.8, OpenGL ES 3.0.6 §3.8.3 to §3.8.6): `texImage2D`, `texImage3D`,
//! `texSubImage2D`, `texSubImage3D` from an `ArrayBufferView` (or `null`)
//! and from image sources, `copyTexImage2D`, `copyTexSubImage2D`,
//! `copyTexSubImage3D` (the compressed calls are in `compressed.rs`), which without extensions
//! give `INVALID_ENUM` (WebGL 1 §6.19, ADR 0060 section 10).
//!
//! The checks run in Chromium's order (probe cases `tex-image-calls`,
//! `tex-image-3d-calls`, `copy-tex-calls`, `compressed-calls`). The data of
//! a view goes to the GPU process with the page's unpack parameters (the
//! layer of `swb-gl-ffi` computes the bytes that the driver reads from
//! them again); image sources and flipped or premultiplied views go
//! tightly packed. The pixels of a floating-point image of WebGL 1
//! (`OES_texture_float`, `OES_texture_half_float`) go as tightly packed
//! `RGBA` floats, which is what the driver stores for every such image
//! (`formats.rs`, `float_storage`; ADR 0183 section 1). Uploads over the
//! transfer area (64 MiB) go in parts of
//! whole rows (ADR 0060 section 2). A copy reads only the part of its
//! rectangle that lies in the read framebuffer: `copyTexImage2D` makes an
//! image of zeros first, so the pixels outside are zero, and
//! `copyTexSubImage*` leaves them as they were (WebGL 1 "Reading Pixels
//! Outside the Framebuffer").

use swb_gpu_ipc::{
    Command, ErrorCode, Extension, ImageTarget, PixelFormat, PixelStore, PixelType, TextureTarget,
    UnsizedFormat,
};

use super::context::{Context, MAX_BUFFER_DATA};
use super::formats::{
    FLOAT, FLOAT_32_UNSIGNED_INT_24_8_REV, FloatCopies, HALF_FLOAT, LUMINANCE_ALPHA, RGBA,
    TexFormat, UNSIGNED_BYTE, UNSIGNED_SHORT_4_4_4_4, UNSIGNED_SHORT_5_5_5_1, convert_rgba8,
    copy_compatible, copy_compatible_webgl1, copy_format, float_rgba, group_size, half, half_value,
    image_source_pairs, strides, transfer_size, view_types,
};
use super::framebuffers::FRAMEBUFFER_COMPLETE;
use super::textures::Image;

/// The pixels of an upload call (the bindings convert the overloads).
#[derive(Clone, Debug)]
pub(crate) enum PixelSource<'a> {
    /// The bytes of a view from its `srcOffset` on, and the name of the
    /// view's element type (`None` for a `DataView`).
    View {
        bytes: &'a [u8],
        element: Option<&'static str>,
    },
    /// `null`.
    Null,
    /// A `srcOffset` past the end of the view.
    OutOfRange,
    /// The RGBA pixels of a window `[x0, y0, x1, y1)` of an image source
    /// of `width` by `height` pixels, already flipped and premultiplied or
    /// not by the unpack parameters, top row first (the rows of the window
    /// in the flipped image); the window is what [`Need::Window`] asked for.
    Image {
        width: u32,
        height: u32,
        window: [u32; 4],
        rgba: Vec<u8>,
    },
}

/// What the bindings know of a source before they copy any of it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SourceInfo {
    /// A view: the bytes from its `srcOffset` to its end, and its element
    /// type.
    View {
        available: usize,
        element: Option<&'static str>,
    },
    /// An image source of this size.
    Image { width: u32, height: u32 },
}

/// What an upload takes of its source, after the checks (the order of
/// Chromium's errors does not change: the checks run first, the copy of the
/// source last).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// The first bytes of the view's data.
    Bytes(usize),
    /// A window `[x0, y0, x1, y1)` of the image in its final (flipped)
    /// orientation.
    Window([u32; 4]),
}

/// The arguments of a `texImage2D` or `texImage3D` call (depth 1 and the
/// 2D targets for `texImage2D`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ImageSpec {
    pub(crate) target: u32,
    pub(crate) level: i32,
    pub(crate) internal: i32,
    pub(crate) size: [i32; 3],
    pub(crate) border: i32,
    pub(crate) format: u32,
    pub(crate) kind: u32,
}

/// A `texSubImage*` or `copyTexSubImage*` region: the level, the offset
/// and the size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub(crate) level: i32,
    pub(crate) offset: [i32; 3],
    pub(crate) size: [i32; 3],
}

/// What the checks that do not need the pixels give.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Checked {
    pub(super) target: ImageTarget,
    pub(super) texture: u32,
    pub(super) level: u32,
    pub(super) offset: [u32; 3],
    pub(super) size: [u32; 3],
    pub(super) group: u64,
    pub(super) format: PixelFormat,
    pub(super) kind: PixelType,
    /// The image format of a `texImage*` (`None` for a sub upload).
    pub(super) new_format: Option<TexFormat>,
    /// The unsized format and the bytes of a component of a
    /// floating-point image of WebGL 1 (`TexFormat::unsized_float`), whose
    /// pixels go as `RGBA`; `None` for another image.
    pub(super) float: Option<(UnsizedFormat, usize)>,
}

/// The most bytes of one band of [`Context::fill_opaque`].
const FILL_BYTES: usize = 1 << 22;

/// The kind of source, for the checks before the pixels are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceKind {
    View,
    Null,
    Image,
    /// The pixel unpack buffer (`pixel_buffers.rs`).
    Buffer,
}

impl SourceInfo {
    fn kind(self) -> SourceKind {
        match self {
            SourceInfo::View { .. } => SourceKind::View,
            SourceInfo::Image { .. } => SourceKind::Image,
        }
    }
}

/// The unpack parameters of an image source upload: row length and alignment
/// do not apply.
fn image_store(unpack: PixelStore, three_d: bool) -> PixelStore {
    PixelStore {
        row_length: 0,
        alignment: 1,
        ..if three_d { unpack } else { flat(unpack) }
    }
}

impl PixelSource<'_> {
    fn kind(&self) -> SourceKind {
        match self {
            PixelSource::Image { .. } => SourceKind::Image,
            PixelSource::Null => SourceKind::Null,
            _ => SourceKind::View,
        }
    }
}

/// Why the pixels of an upload are not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PixelsError {
    /// An error of the call.
    Code(ErrorCode),
    /// The region of an image source is over what an upload takes.
    TooLarge,
}

/// The target of a `texImage2D`-like call (`TEXTURE_2D` or a cube face) or
/// of a 3D call (`TEXTURE_3D`, `TEXTURE_2D_ARRAY`).
pub(super) fn image_target(target: u32, three_d: bool) -> Option<ImageTarget> {
    ImageTarget::from_gl(target).filter(|t| t.is_3d() == three_d)
}

/// The image (face, level) of `target` and level `level`.
pub(super) fn slot(target: ImageTarget, level: u32) -> (u32, u32) {
    (target.face(), level)
}

/// Premultiplies tightly packed pixels of `format` and `kind`: `RGBA` and
/// `LUMINANCE_ALPHA` with bytes, floats and half floats, and `RGBA` with
/// the packed types that have alpha. Other data is left as it is.
/// (Chromium, measured: probe cases `unpack-16bit` and
/// `webgl1-float-pixels`.)
fn premultiply(pixels: &mut [u8], format: u32, kind: u32) {
    let components = match format {
        RGBA => 4,
        LUMINANCE_ALPHA => 2,
        _ => return,
    };
    match kind {
        UNSIGNED_BYTE => {
            for p in pixels.chunks_exact_mut(components) {
                let a = u32::from(p[components - 1]);
                for c in &mut p[..components - 1] {
                    *c = ((u32::from(*c) * a + 127) / 255) as u8;
                }
            }
        }
        UNSIGNED_SHORT_4_4_4_4 | UNSIGNED_SHORT_5_5_5_1 if format == RGBA => {
            for p in pixels.as_chunks_mut::<2>().0 {
                let v = u16::from_ne_bytes(*p);
                let out = if kind == UNSIGNED_SHORT_4_4_4_4 {
                    let a = v & 15;
                    let c = |shift: u16| (((v >> shift) & 15) * a + 7) / 15;
                    c(12) << 12 | c(8) << 8 | c(4) << 4 | a
                } else if v & 1 == 0 {
                    0
                } else {
                    v
                };
                p.copy_from_slice(&out.to_ne_bytes());
            }
        }
        FLOAT => {
            for p in pixels.chunks_exact_mut(components * 4) {
                let (colors, alpha) = p.as_chunks_mut::<4>().0.split_at_mut(components - 1);
                let a = alpha.first().map_or(1.0, |a| f32::from_ne_bytes(*a));
                for c in colors {
                    *c = (f32::from_ne_bytes(*c) * a).to_ne_bytes();
                }
            }
        }
        HALF_FLOAT => {
            let value = |p: [u8; 2]| half_value(u16::from_ne_bytes(p));
            for p in pixels.chunks_exact_mut(components * 2) {
                let (colors, alpha) = p.as_chunks_mut::<2>().0.split_at_mut(components - 1);
                let a = alpha.first().map_or(1.0, |a| value(*a));
                for c in colors {
                    *c = half(value(*c) * a).to_ne_bytes();
                }
            }
        }
        _ => {}
    }
}

/// The region of `size` of `bytes` (with the unpack parameters `store`)
/// tightly packed, rows flipped (the last row first) if `flip`.
fn repack(
    bytes: &[u8],
    group: u64,
    size: [u32; 3],
    store: &PixelStore,
    flip: bool,
) -> Option<Vec<u8>> {
    let (stride, image) = strides(group, size, store)?;
    let row = usize::try_from(u64::from(size[0]) * group).ok()?;
    let mut out = Vec::with_capacity(row * size[1] as usize * size[2] as usize);
    for z in 0..u64::from(size[2]) {
        for y in 0..u64::from(size[1]) {
            let source_row = if flip { u64::from(size[1]) - 1 - y } else { y };
            let start = u64::from(store.skip_pixels) * group
                + (u64::from(store.skip_rows) + source_row) * stride
                + (u64::from(store.skip_images) + z) * image;
            let start = usize::try_from(start).ok()?;
            out.extend_from_slice(bytes.get(start..start.checked_add(row)?)?);
        }
    }
    Some(out)
}

/// The window `[x0, y0, x1, y1)` of an image of `image` pixels that an
/// upload region of `size` reads (WebGL 2 "Pixel store parameters for
/// uploads from TexImageSource": the skips select the region;
/// `UNPACK_ROW_LENGTH` and `UNPACK_ALIGNMENT` are ignored; slice `k` starts
/// `image_height * k` rows lower), checked against the image before
/// anything is read or allocated.
fn image_window(
    store: &PixelStore,
    image: (u32, u32),
    size: [u32; 3],
) -> Result<[u32; 4], PixelsError> {
    let outside = PixelsError::Code(ErrorCode::InvalidOperation);
    let [w, h, d] = size.map(u64::from);
    let (iw, ih) = (u64::from(image.0), u64::from(image.1));
    let rows_per_image = if store.image_height > 0 {
        u64::from(store.image_height)
    } else {
        h
    };
    let x0 = u64::from(store.skip_pixels);
    if x0 + w > iw {
        return Err(outside);
    }
    let first = u64::from(store.skip_rows) + u64::from(store.skip_images) * rows_per_image;
    if w == 0 || h == 0 || d == 0 {
        return Ok([0; 4]);
    }
    // The last slice is the lowest: its rows must be in the image.
    let last_top = (d - 1)
        .checked_mul(rows_per_image)
        .and_then(|n| n.checked_add(first))
        .ok_or(outside)?;
    let bottom = last_top.saturating_add(h);
    if bottom > ih {
        return Err(outside);
    }
    // The window holds the rows between the slices too.
    let window = w.saturating_mul(bottom - first).saturating_mul(4);
    let total = w.saturating_mul(h).saturating_mul(d).saturating_mul(4);
    if total.max(window) > MAX_BUFFER_DATA * 4 {
        return Err(PixelsError::TooLarge);
    }
    // Within the image (`u32`): checked above.
    Ok([x0, first, x0 + w, bottom].map(|v| v as u32))
}

/// The RGBA8 pixels of an upload region of `size` from the window `window`
/// of an image of `image` pixels, held in `rgba`.
fn image_pixels(
    store: &PixelStore,
    image: (u32, u32),
    (window, rgba): ([u32; 4], &[u8]),
    size: [u32; 3],
) -> Result<Vec<u8>, PixelsError> {
    let outside = PixelsError::Code(ErrorCode::InvalidOperation);
    let wanted = image_window(store, image, size)?;
    if wanted == [0; 4] {
        return Ok(Vec::new());
    }
    let [wx0, wy0, wx1, wy1] = window;
    let [x0, first, x1, bottom] = wanted.map(u64::from);
    let [w, h, d] = size.map(u64::from);
    let ww = u64::from(wx1.saturating_sub(wx0));
    let rows = u64::from(wy1.saturating_sub(wy0));
    if wx0 > x0 as u32
        || wx1 < x1 as u32
        || wy0 > first as u32
        || wy1 < bottom as u32
        || ww * rows * 4 > rgba.len() as u64
    {
        return Err(outside);
    }
    let rows_per_image = if store.image_height > 0 {
        u64::from(store.image_height)
    } else {
        h
    };
    let total = w * h * d * 4;
    let mut out = Vec::with_capacity(usize::try_from(total).map_err(|_| PixelsError::TooLarge)?);
    for k in 0..d {
        let top = first + k * rows_per_image;
        for y in top..top + h {
            let start = usize::try_from(((y - u64::from(wy0)) * ww + (x0 - u64::from(wx0))) * 4)
                .map_err(|_| outside)?;
            let end = start + usize::try_from(w * 4).map_err(|_| outside)?;
            out.extend_from_slice(rgba.get(start..end).ok_or(outside)?);
        }
    }
    Ok(out)
}

/// The parts of an upload of `size` over the transfer area: whole rows of
/// one slice each, at most [`MAX_BUFFER_DATA`] bytes. Each part is
/// `(slice, first row, rows, start, len)` in the data, read with the
/// unpack parameters without the row and image skips.
fn parts(group: u64, size: [u32; 3], store: &PixelStore) -> Option<Vec<[u64; 5]>> {
    let (stride, image) = strides(group, size, store)?;
    let row = u64::from(store.skip_pixels) * group + u64::from(size[0]) * group;
    let rows = if row >= MAX_BUFFER_DATA {
        1
    } else {
        ((MAX_BUFFER_DATA - row) / stride.max(1) + 1).min(u64::from(size[1]))
    };
    let mut out = Vec::new();
    for z in 0..u64::from(size[2]) {
        let mut y = 0;
        while y < u64::from(size[1]) {
            let count = rows.min(u64::from(size[1]) - y);
            let start = (u64::from(store.skip_rows) + y) * stride
                + (u64::from(store.skip_images) + z) * image;
            out.push([z, y, count, start, (count - 1) * stride + row]);
            y += count;
        }
    }
    Some(out)
}

impl Context {
    /// The checks of `texImage2D` and `texImage3D` that do not need the
    /// pixels, in Chromium's order: the target (`INVALID_ENUM`), the bound
    /// texture (`INVALID_OPERATION`), the internal format
    /// (`INVALID_VALUE`, also one outside the table of an image source), the
    /// format and type (`INVALID_ENUM`), the level,
    /// sizes and border (`INVALID_VALUE`), the combination, a depth format
    /// of a 3D texture and an immutable texture (`INVALID_OPERATION`).
    pub(crate) fn tex_image_checks(
        &mut self,
        spec: ImageSpec,
        three_d: bool,
        source: SourceKind,
    ) -> Option<Checked> {
        if !self.live() || self.other_form_with_unpack_buffer(source) {
            return None;
        }
        let Some(target) = image_target(spec.target, three_d) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        let texture = self.bound_of(target.texture_target())?;
        // An image source takes only the formats of its table (WebGL 2
        // §5.14.8); another is `INVALID_VALUE` (Chromium, measured: probe
        // case `image-sources`).
        let Some(internal) = u32::try_from(spec.internal)
            .ok()
            .and_then(|value| self.internal_format(value))
            .filter(|&f| {
                source != SourceKind::Image
                    || !image_source_pairs(TexFormat::new(f, spec.kind)).is_empty()
            })
        else {
            // A compressed format of an enabled extension is
            // `INVALID_OPERATION` (Chromium, measured: probe case
            // `ext-compressed`).
            let compressed = u32::try_from(spec.internal)
                .ok()
                .and_then(|value| self.compressed_format(value));
            self.error(if compressed.is_some() {
                ErrorCode::InvalidOperation
            } else {
                ErrorCode::InvalidValue
            });
            return None;
        };
        let (Some(format), Some(kind)) = (
            PixelFormat::from_gl(spec.format),
            PixelType::from_gl(spec.kind),
        ) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        if spec.level < 0 || spec.size.iter().any(|&s| s < 0) || spec.border != 0 {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let level = spec.level.cast_unsigned();
        let size = spec.size.map(i32::cast_unsigned);
        let cube = target.texture_target() == TextureTarget::CubeMap;
        if !self.image_fits(target.texture_target(), level, size)
            || (cube && size[0] != size[1])
            || self.webgl1_level_is_wrong(level, size)
        {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let new_format = TexFormat::new(internal, spec.kind);
        let info = new_format.info();
        let pairs = if source == SourceKind::Image {
            image_source_pairs(new_format)
        } else {
            info.uploads
        };
        let immutable = self
            .shadow
            .textures
            .textures
            .get(&texture)
            .is_some_and(|t| t.immutable.is_some());
        // An unsized format with a floating-point type is an image of a
        // WebGL 1 context (the member layer of WebGL 1 lets the type
        // through only with its extension).
        let float = new_format.unsized_float();
        if !pairs.contains(&(spec.format, spec.kind))
            || (target == ImageTarget::Texture3d && info.depth)
            || immutable
            || (float.is_some() && !self.webgl1())
        {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let group = group_size(spec.format, spec.kind)?;
        Some(Checked {
            target,
            texture,
            level,
            offset: [0; 3],
            size,
            group,
            format,
            kind,
            new_format: Some(new_format),
            float,
        })
    }

    /// `texImage2D` and `texImage3D` (WebGL 2 §5.14.8, OpenGL ES 3.0.6
    /// §3.8.3).
    pub(crate) fn tex_image(&mut self, spec: ImageSpec, three_d: bool, source: PixelSource<'_>) {
        let Some(mut checked) = self.tex_image_checks(spec, three_d, source.kind()) else {
            return;
        };
        let Some((pixels, store)) = self.upload_pixels(&mut checked, three_d, source) else {
            return;
        };
        let Some(format) = checked.new_format else {
            return;
        };
        let image = Image {
            format,
            size: checked.size,
        };
        let (face, level) = slot(checked.target, checked.level);
        if !self.set_image(checked.texture, face, level, Some(image)) {
            return;
        }
        let large = pixels
            .as_deref()
            .is_some_and(|p| p.len() as u64 > MAX_BUFFER_DATA);
        let inline = if large { None } else { pixels.as_deref() };
        let data = match inline {
            Some(bytes) => match self.inline_or_transfer(bytes) {
                Some(data) => Some(data),
                None => return,
            },
            None => None,
        };
        let store = match (&pixels, checked.target.is_3d()) {
            // No data: no unpack parameters (the GPU process fills zeros).
            (None, _) => PixelStore::TIGHT,
            (Some(_), true) => store,
            (Some(_), false) => flat(store),
        };
        let Some(internal) = format.internal() else {
            return;
        };
        self.record(&Command::TexImage {
            target: checked.target,
            level: checked.level,
            internal,
            size: checked.size,
            format: checked.format,
            kind: checked.kind,
            store,
            pixels: data,
        });
        match pixels {
            Some(pixels) if large => self.send_parts(&checked, &store, &pixels),
            None => self.fill_opaque(&checked),
            Some(_) => {}
        }
    }

    /// Sets the alpha of a new floating-point image of WebGL 1 that has
    /// no alpha (`RGB`, `LUMINANCE`) and no data to 1: the image of the
    /// driver has an alpha component, and a sampler must read 1 from it
    /// (OpenGL ES 3.0.6 Table 3.24). The rows go in bands of at most
    /// [`FILL_BYTES`]; the image is in the page's budget already.
    fn fill_opaque(&mut self, checked: &Checked) {
        let Some((UnsizedFormat::Rgb | UnsizedFormat::Luminance, element)) = checked.float else {
            return;
        };
        let [width, height, _] = checked.size;
        let row = width as usize * 4 * element;
        if row == 0 || height == 0 {
            return;
        }
        let pixel: &[u8] = if element == 4 {
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80, 0x3F]
        } else {
            &[0, 0, 0, 0, 0, 0, 0, 0x3C]
        };
        let rows = (FILL_BYTES / row).clamp(1, height as usize);
        let band = pixel.repeat(width as usize * rows);
        let mut y = 0;
        while y < height {
            let count = (rows as u32).min(height - y);
            let Some(bytes) = band.get(..count as usize * row) else {
                return;
            };
            let Some(data) = self.inline_or_transfer(bytes) else {
                return;
            };
            let part = Checked {
                offset: [0, y, 0],
                size: [width, count, 1],
                ..*checked
            };
            self.record(&sub_record(&part, PixelStore::TIGHT, data));
            if self.shared.lost.get() {
                return;
            }
            y += count;
        }
    }

    /// The checks of `texSubImage2D` and `texSubImage3D` that do not need
    /// the pixels, in Chromium's order: the target (`INVALID_ENUM`), the
    /// bound texture (`INVALID_OPERATION`), the format and type
    /// (`INVALID_ENUM`), the negative values (`INVALID_VALUE`), `null` of
    /// `texSubImage2D` (`INVALID_VALUE`), a missing image
    /// (`INVALID_OPERATION`), the region (`INVALID_VALUE`), the combination
    /// with the image's format (`INVALID_OPERATION`).
    pub(crate) fn tex_sub_image_checks(
        &mut self,
        target: u32,
        region: Region,
        (format, kind): (u32, u32),
        three_d: bool,
        source: SourceKind,
    ) -> Option<Checked> {
        if !self.live() || self.other_form_with_unpack_buffer(source) {
            return None;
        }
        let Some(image_target) = image_target(target, three_d) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        let texture = self.bound_of(image_target.texture_target())?;
        let (Some(pixel_format), Some(pixel_type)) =
            (PixelFormat::from_gl(format), PixelType::from_gl(kind))
        else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        // WebGL 2 §5 "No ArrayBufferView matching texture type
        // FLOAT_32_UNSIGNED_INT_24_8_REV": `INVALID_ENUM` for a view of
        // `texSubImage3D` (Chromium, measured in step 5a3b).
        let view = matches!(source, SourceKind::View | SourceKind::Null);
        if three_d && kind == FLOAT_32_UNSIGNED_INT_24_8_REV && view {
            self.error(ErrorCode::InvalidEnum);
            return None;
        }
        let Some(group) = group_size(format, kind) else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        if region.level < 0
            || region.offset.iter().any(|&v| v < 0)
            || region.size.iter().any(|&v| v < 0)
            || (!three_d && source == SourceKind::Null)
        {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let level = region.level.cast_unsigned();
        let Some(image) = self
            .shadow
            .textures
            .textures
            .get(&texture)
            .and_then(|t| t.image(image_target.face(), level))
        else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        let offset = region.offset.map(i32::cast_unsigned);
        let size = region.size.map(i32::cast_unsigned);
        if (0..3).any(|i| u64::from(offset[i]) + u64::from(size[i]) > u64::from(image.size[i])) {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let pairs = if source == SourceKind::Image {
            image_source_pairs(image.format)
        } else {
            image.format.info().uploads
        };
        if !pairs.contains(&(format, kind)) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(Checked {
            target: image_target,
            texture,
            level,
            offset,
            size,
            group,
            format: pixel_format,
            kind: pixel_type,
            new_format: None,
            float: image.format.unsized_float(),
        })
    }

    /// `texSubImage2D` and `texSubImage3D` (WebGL 2 §5.14.8, OpenGL ES
    /// 3.0.6 §3.8.5).
    pub(crate) fn tex_sub_image(
        &mut self,
        target: u32,
        region: Region,
        (format, kind): (u32, u32),
        three_d: bool,
        source: PixelSource<'_>,
    ) {
        let Some(mut checked) =
            self.tex_sub_image_checks(target, region, (format, kind), three_d, source.kind())
        else {
            return;
        };
        let Some((Some(pixels), store)) = self.upload_pixels(&mut checked, three_d, source) else {
            return;
        };
        if checked.size.contains(&0) {
            return;
        }
        let store = if three_d { store } else { flat(store) };
        if pixels.len() as u64 > MAX_BUFFER_DATA {
            self.send_parts(&checked, &store, &pixels);
            return;
        }
        let Some(data) = self.inline_or_transfer(&pixels) else {
            return;
        };
        self.record(&sub_record(&checked, store, data));
    }

    /// What a checked upload takes of its source, in Chromium's order: for a
    /// view the flip and premultiply flags of a 3D call, the view's type,
    /// the pixel store constraints and the data's length (each
    /// `INVALID_OPERATION`); for an image source the region against the
    /// image (`INVALID_OPERATION`, or `OUT_OF_MEMORY` for a region that
    /// cannot be sent). `None` after an error.
    fn plan(&mut self, checked: &Checked, three_d: bool, info: SourceInfo) -> Option<Need> {
        let unpack = self.shadow.textures.store.unpack;
        let (flip, premultiplied) = self.unpack_flags();
        let kind = checked.kind.gl();
        match info {
            SourceInfo::View { available, element } => {
                if checked.new_format.is_some() && kind == FLOAT_32_UNSIGNED_INT_24_8_REV {
                    return self.fail(ErrorCode::InvalidOperation);
                }
                if three_d && (flip || premultiplied) {
                    return self.fail(ErrorCode::InvalidOperation);
                }
                if !element.is_some_and(|e| view_types(kind).contains(&e)) {
                    return self.fail(ErrorCode::InvalidOperation);
                }
                let size = checked.size;
                let store = if three_d { unpack } else { flat(unpack) };
                if !store_takes(&store, size, three_d) {
                    return self.fail(ErrorCode::InvalidOperation);
                }
                let needed = transfer_size(checked.group, size, &store)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n <= available);
                match needed {
                    Some(n) => Some(Need::Bytes(n)),
                    None => self.fail(ErrorCode::InvalidOperation),
                }
            }
            SourceInfo::Image { width, height } => {
                let store = image_store(unpack, three_d);
                match image_window(&store, (width, height), checked.size) {
                    Ok(window) => Some(Need::Window(window)),
                    Err(e) => self.pixels_error(e),
                }
            }
        }
    }

    /// Records `code` and gives `None`.
    pub(super) fn fail<T>(&mut self, code: ErrorCode) -> Option<T> {
        self.error(code);
        None
    }

    /// Records the error of [`PixelsError`] and gives `None`.
    fn pixels_error<T>(&mut self, error: PixelsError) -> Option<T> {
        match error {
            PixelsError::Code(code) => self.fail(code),
            PixelsError::TooLarge => {
                self.upload_too_large();
                None
            }
        }
    }

    /// The first check phase of `texImage2D` and `texImage3D` with a view
    /// or an image source: the checks, then what the upload takes of the
    /// source (the errors are recorded; the bindings copy only that and call
    /// [`Context::tex_image`]).
    pub(crate) fn tex_image_need(
        &mut self,
        spec: ImageSpec,
        three_d: bool,
        info: SourceInfo,
    ) -> Option<Need> {
        let checked = self.tex_image_checks(spec, three_d, info.kind())?;
        self.plan(&checked, three_d, info)
    }

    /// [`Context::tex_image_need`] for `texSubImage2D` and `texSubImage3D`.
    pub(crate) fn tex_sub_image_need(
        &mut self,
        (target, region): (u32, Region),
        format_type: (u32, u32),
        three_d: bool,
        info: SourceInfo,
    ) -> Option<Need> {
        let checked =
            self.tex_sub_image_checks(target, region, format_type, three_d, info.kind())?;
        self.plan(&checked, three_d, info)
    }

    /// The data of a checked upload for its record
    /// ([`Context::source_pixels`]). The pixels of a floating-point image
    /// of WebGL 1 become tightly packed `RGBA` pixels, and `checked` then
    /// names that format and its group.
    #[allow(clippy::type_complexity, reason = "the pixels and their layout")]
    fn upload_pixels(
        &mut self,
        checked: &mut Checked,
        three_d: bool,
        source: PixelSource<'_>,
    ) -> Option<(Option<Vec<u8>>, PixelStore)> {
        let (pixels, store) = self.source_pixels(checked, three_d, source)?;
        let Some((base, element)) = checked.float else {
            return Some((pixels, store));
        };
        let pixels = pixels.map(|tight| float_rgba(&tight, base, element));
        checked.format = PixelFormat::Rgba;
        checked.group = 4 * element as u64;
        Some((pixels, PixelStore::TIGHT))
    }

    /// The data of an upload after the checks of the source (see
    /// [`Context::plan`]); `null` of `texSubImage3D` is `INVALID_OPERATION`.
    /// `None` after an error; `Some((None, _))` for `null` of `texImage*`.
    /// The data of a floating-point image of WebGL 1 is tightly packed.
    #[allow(clippy::type_complexity, reason = "the pixels and their layout")]
    fn source_pixels(
        &mut self,
        checked: &Checked,
        three_d: bool,
        source: PixelSource<'_>,
    ) -> Option<(Option<Vec<u8>>, PixelStore)> {
        let unpack = self.shadow.textures.store.unpack;
        let (flip, premultiplied) = self.unpack_flags();
        let kind = checked.kind.gl();
        let format = checked.format.gl();
        match source {
            PixelSource::Null if checked.new_format.is_some() => Some((None, unpack)),
            PixelSource::Null | PixelSource::OutOfRange => self.fail(ErrorCode::InvalidOperation),
            PixelSource::View { bytes, element } => {
                let info = SourceInfo::View {
                    available: bytes.len(),
                    element,
                };
                let Some(Need::Bytes(n)) = self.plan(checked, three_d, info) else {
                    return None;
                };
                let size = checked.size;
                let store = if three_d { unpack } else { flat(unpack) };
                let Some(bytes) = bytes.get(..n) else {
                    return self.fail(ErrorCode::InvalidOperation);
                };
                if flip || premultiplied || checked.float.is_some() {
                    let Some(mut tight) = repack(bytes, checked.group, size, &store, flip) else {
                        return self.fail(ErrorCode::InvalidOperation);
                    };
                    if premultiplied {
                        premultiply(&mut tight, format, kind);
                    }
                    return Some((Some(tight), PixelStore::TIGHT));
                }
                Some((Some(bytes.to_vec()), store))
            }
            PixelSource::Image {
                width,
                height,
                window,
                rgba,
            } => {
                let store = image_store(unpack, three_d);
                let pixels =
                    match image_pixels(&store, (width, height), (window, &rgba), checked.size) {
                        Ok(pixels) => pixels,
                        Err(e) => return self.pixels_error(e),
                    };
                let Some(converted) = convert_rgba8(&pixels, format, kind) else {
                    return self.fail(ErrorCode::InvalidOperation);
                };
                Some((Some(converted), PixelStore::TIGHT))
            }
        }
    }

    /// Sends the data of a checked upload in parts of whole rows (each at
    /// most the transfer area), as sub uploads of the region.
    fn send_parts(&mut self, checked: &Checked, store: &PixelStore, pixels: &[u8]) {
        let Some(parts) = parts(checked.group, checked.size, store) else {
            self.upload_too_large();
            return;
        };
        let part_store = PixelStore {
            skip_rows: 0,
            skip_images: 0,
            image_height: 0,
            ..*store
        };
        for [z, y, rows, start, len] in parts {
            let Some(bytes) = usize::try_from(start)
                .ok()
                .zip(usize::try_from(len).ok())
                .and_then(|(s, n)| pixels.get(s..s.checked_add(n)?))
            else {
                self.upload_too_large();
                return;
            };
            let Some(data) = self.inline_or_transfer(bytes) else {
                return;
            };
            let part = Checked {
                offset: [
                    checked.offset[0],
                    checked.offset[1] + y as u32,
                    checked.offset[2] + z as u32,
                ],
                size: [checked.size[0], rows as u32, 1],
                ..*checked
            };
            self.record(&sub_record(&part, part_store, data));
            if self.shared.lost.get() {
                return;
            }
        }
    }

    /// `OUT_OF_MEMORY` for an upload region that cannot be sent.
    fn upload_too_large(&mut self) {
        if self.warned.insert("texture upload size") {
            log::warn!("WebGL: a texture upload is over what swb sends: OUT_OF_MEMORY");
        }
        self.error(ErrorCode::OutOfMemory);
    }

    /// `copyTexImage2D` (OpenGL ES 3.0.6 §3.8.5, WebGL 1 §5.14.6), in
    /// Chromium's order: the target (`INVALID_ENUM`), the bound texture
    /// (`INVALID_OPERATION`), the internal format (`INVALID_ENUM`; the
    /// floating-point formats need their extension), a negative level or
    /// size and the border (`INVALID_VALUE`), a read framebuffer that is
    /// not complete (`INVALID_FRAMEBUFFER_OPERATION`), a level or a size
    /// over the limits (`INVALID_VALUE`), an immutable texture, the read
    /// buffer, the formats and a feedback loop (`INVALID_OPERATION`).
    #[allow(clippy::too_many_arguments, reason = "the arguments of copyTexImage2D")]
    pub(crate) fn copy_tex_image_2d(
        &mut self,
        target: u32,
        level: i32,
        internal: u32,
        rect: [i32; 4],
        border: i32,
    ) {
        if !self.live() {
            return;
        }
        let Some(target) = image_target(target, false) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Some(texture) = self.bound_of(target.texture_target()) else {
            return;
        };
        let Some(format) = copy_format(internal, self.float_copies()) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let [x, y, width, height] = rect;
        if level < 0 || width < 0 || height < 0 || border != 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if self.read_framebuffer_is_incomplete() {
            return;
        }
        let level = level.cast_unsigned();
        let size = [width.cast_unsigned(), height.cast_unsigned(), 1];
        let cube = target.texture_target() == TextureTarget::CubeMap;
        if !self.image_fits(target.texture_target(), level, size)
            || (cube && size[0] != size[1])
            || self.webgl1_level_is_wrong(level, size)
        {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if self
            .shadow
            .textures
            .textures
            .get(&texture)
            .is_some_and(|t| t.immutable.is_some())
        {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some(read_size) = self.copy_source(format, (texture, target, level, 0)) else {
            return;
        };
        let image = Image { format, size };
        if !self.set_image(texture, target.face(), level, Some(image)) {
            return;
        }
        let (zero_format, zero_kind) = match format {
            TexFormat::Sized(sized) => sized.upload_pair(),
            TexFormat::Unsized(base, _) => (unsized_pixel_format(base), PixelType::UnsignedByte),
            // `copyTexImage2D` takes no compressed format.
            TexFormat::Compressed(_) => return,
        };
        let Some(internal) = format.internal() else {
            return;
        };
        self.record(&Command::TexImage {
            target,
            level,
            internal,
            size,
            format: zero_format,
            kind: zero_kind,
            store: PixelStore::TIGHT,
            pixels: None,
        });
        self.record_copy(target, level, [0; 3], [x, y], size, read_size);
    }

    /// `copyTexSubImage2D` and `copyTexSubImage3D` (OpenGL ES 3.0.6
    /// §3.8.5): the order of `copyTexImage2D` without the format, and with
    /// the region in the image (`INVALID_VALUE`) after the read
    /// framebuffer. A missing level of a
    /// 2D texture has the size 0 x 0 (`INVALID_VALUE` for a region that is
    /// not empty); a missing level of a 3D texture is no error and copies
    /// nothing (Chromium, measured).
    pub(crate) fn copy_tex_sub_image(
        &mut self,
        target: u32,
        region: Region,
        source: [i32; 2],
        three_d: bool,
    ) {
        if !self.live() {
            return;
        }
        let Some(target) = image_target(target, three_d) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Some(texture) = self.bound_of(target.texture_target()) else {
            return;
        };
        if region.level < 0
            || region.offset.iter().any(|&v| v < 0)
            || region.size.iter().any(|&v| v < 0)
        {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if self.read_framebuffer_is_incomplete() {
            return;
        }
        let level = region.level.cast_unsigned();
        let image = self
            .shadow
            .textures
            .textures
            .get(&texture)
            .and_then(|t| t.image(target.face(), level));
        let Some(image) = image else {
            if !three_d && region.size[..2] != [0, 0] {
                self.error(ErrorCode::InvalidValue);
            }
            return;
        };
        let offset = region.offset.map(i32::cast_unsigned);
        let size = region.size.map(i32::cast_unsigned);
        let outside = u64::from(offset[0]) + u64::from(size[0]) > u64::from(image.size[0])
            || u64::from(offset[1]) + u64::from(size[1]) > u64::from(image.size[1])
            || offset[2] >= image.size[2];
        if outside {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let dest = (texture, target, level, offset[2]);
        let Some(read_size) = self.copy_source(image.format, dest) else {
            return;
        };
        self.record_copy(
            target,
            level,
            offset,
            source,
            [size[0], size[1], 1],
            read_size,
        );
    }

    /// The floating-point formats that `copyTexImage2D` takes: those of
    /// the enabled float color buffer extensions (Chromium, measured: probe
    /// case `copy-formats`).
    fn float_copies(&self) -> FloatCopies {
        let float = self.extensions.has(Extension::ColorBufferFloat);
        FloatCopies {
            half: float || self.extensions.has(Extension::ColorBufferHalfFloat),
            float,
        }
    }

    /// True, with `INVALID_FRAMEBUFFER_OPERATION`, if the read framebuffer
    /// of a copy is not complete. Chromium checks this after the values
    /// that are wrong on their own (a negative level, offset or size, a
    /// border) and before every check against the texture (measured:
    /// probe case `copy-float-pixels`).
    fn read_framebuffer_is_incomplete(&mut self) -> bool {
        let incomplete = self
            .shadow
            .framebuffers
            .read
            .is_some_and(|id| self.framebuffer_status(id) != FRAMEBUFFER_COMPLETE);
        if incomplete {
            self.error(ErrorCode::InvalidFramebufferOperation);
        }
        incomplete
    }

    /// The read framebuffer of a copy into an image of `format` (the
    /// texture, target, level and layer of the destination; a copy into a
    /// layer of a 3D or 2D array texture that the read buffer has is a
    /// feedback loop, another layer is not: Chromium, measured, probe case
    /// `framebuffer-layer-calls`): its size, or `None`
    /// with the error of an incomplete framebuffer, a missing read buffer,
    /// formats that do not match, or a copy into an attached image.
    fn copy_source(
        &mut self,
        format: TexFormat,
        dest: (u32, ImageTarget, u32, u32),
    ) -> Option<[u32; 2]> {
        let (size, info, attached) = match self.read_image() {
            Ok(read) => read,
            Err(code) => {
                self.error(code);
                return None;
            }
        };
        let feedback = attached.is_some_and(|a| a.is_image(dest.0, dest.1, dest.2, dest.3));
        let compatible = if self.webgl1() {
            copy_compatible_webgl1(format, &info)
        } else {
            copy_compatible(format, &info)
        };
        if !compatible || feedback {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(size)
    }

    /// Records the copy of the part of the source rectangle at `source` of
    /// `size` that lies in the read framebuffer of `read` pixels.
    fn record_copy(
        &mut self,
        target: ImageTarget,
        level: u32,
        offset: [u32; 3],
        source: [i32; 2],
        size: [u32; 3],
        read: [u32; 2],
    ) {
        let clip = |start: i32, len: u32, limit: u32| {
            let start = i64::from(start);
            let first = start.max(0);
            let end = (start + i64::from(len)).min(i64::from(limit));
            (end > first).then(|| (first, (first - start) as u32, (end - first) as u32))
        };
        let (Some((x, dx, width)), Some((y, dy, height))) = (
            clip(source[0], size[0], read[0]),
            clip(source[1], size[1], read[1]),
        ) else {
            return;
        };
        self.record(&Command::CopyTexSubImage {
            target,
            level,
            offset: [offset[0] + dx, offset[1] + dy, offset[2]],
            x: x as u32,
            y: y as u32,
            width,
            height,
        });
    }
}

/// WebGL 2 "Pixel store parameter constraints": the skipped pixels and
/// the width are within the row length, and for a 3D transfer the skipped
/// rows and the height within the image height. A row length or an image
/// height of 0 is the width or the height, so skipped pixels need a row
/// length (Chromium, measured: probe case `pbo-2`).
pub(super) fn store_takes(store: &PixelStore, size: [u32; 3], three_d: bool) -> bool {
    let within = |skip: u32, side: u32, length: u32| {
        let length = if length > 0 { length } else { side };
        u64::from(skip) + u64::from(side) <= u64::from(length)
    };
    within(store.skip_pixels, size[0], store.row_length)
        && (!three_d || within(store.skip_rows, size[1], store.image_height))
}

/// The unpack parameters of a 2D upload: no image height and no image
/// skips (WebGL 2: `UNPACK_SKIP_IMAGES` applies only to 3D entry points).
pub(super) fn flat(store: PixelStore) -> PixelStore {
    PixelStore {
        image_height: 0,
        skip_images: 0,
        ..store
    }
}

/// The pixel format of an unsized internal format.
fn unsized_pixel_format(format: UnsizedFormat) -> PixelFormat {
    match format {
        UnsizedFormat::Alpha => PixelFormat::Alpha,
        UnsizedFormat::Rgb => PixelFormat::Rgb,
        UnsizedFormat::Rgba => PixelFormat::Rgba,
        UnsizedFormat::Luminance => PixelFormat::Luminance,
        UnsizedFormat::LuminanceAlpha => PixelFormat::LuminanceAlpha,
    }
}

/// The sub upload record of a checked region.
fn sub_record<'a>(
    checked: &Checked,
    store: PixelStore,
    data: swb_gpu_ipc::Data<'a>,
) -> Command<'a> {
    if checked.target.is_3d() {
        Command::TexSubImage3d {
            target: checked.target.texture_target(),
            level: checked.level,
            offset: checked.offset,
            size: checked.size,
            format: checked.format,
            kind: checked.kind,
            store,
            pixels: data,
        }
    } else {
        Command::TexSubImage2d {
            target: checked.target,
            level: checked.level,
            offset: [checked.offset[0], checked.offset[1]],
            size: [checked.size[0], checked.size[1]],
            format: checked.format,
            kind: checked.kind,
            store: flat(store),
            pixels: data,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chromium, measured (probe case `pbo-2`).
    #[test]
    fn the_constraints_of_the_pixel_store_parameters() {
        let store = |row_length, skip_pixels, image_height, skip_rows| PixelStore {
            row_length,
            skip_pixels,
            image_height,
            skip_rows,
            ..PixelStore::TIGHT
        };
        let size = [4, 4, 2];
        for (row_length, skip_pixels, takes) in [
            (0, 0, true),
            (4, 0, true),
            (3, 0, false),
            (5, 2, false),
            (6, 2, true),
            (0, 2, false),
        ] {
            let store = store(row_length, skip_pixels, 0, 0);
            assert_eq!(store_takes(&store, size, false), takes, "{store:?}");
            assert_eq!(store_takes(&store, size, true), takes, "{store:?}");
        }
        for (image_height, skip_rows, takes) in [
            (3, 0, false),
            (5, 2, false),
            (6, 2, true),
            (0, 2, false),
            (4, 0, true),
        ] {
            let store = store(0, 0, image_height, skip_rows);
            assert_eq!(store_takes(&store, size, true), takes, "{store:?}");
            // The rows of a 2D transfer have no image to stay in.
            assert!(store_takes(&store, size, false), "{store:?}");
        }
        // A transfer of no pixel still has its skipped pixels.
        assert!(!store_takes(&store(0, 2, 0, 0), [0, 0, 1], false));
        assert!(store_takes(&store(5, 2, 0, 0), [0, 0, 1], false));
    }

    #[test]
    fn regions_of_images() {
        let rgba: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
        let store = PixelStore {
            skip_pixels: 1,
            skip_rows: 2,
            ..PixelStore::TIGHT
        };
        let out = image_pixels(&store, (4, 4), ([0, 0, 4, 4], &rgba), [2, 1, 1]).unwrap();
        assert_eq!(out, rgba[(2 * 4 + 1) * 4..(2 * 4 + 3) * 4]);
        let outside = Err(PixelsError::Code(ErrorCode::InvalidOperation));
        assert_eq!(
            image_pixels(&store, (4, 4), ([0, 0, 4, 4], &rgba), [4, 1, 1]),
            outside
        );
        let tight = &PixelStore::TIGHT;
        assert_eq!(
            image_pixels(tight, (4, 4), ([0, 0, 4, 4], &rgba), [4, 4, 2]),
            outside
        );
        // A large region of a 1 x 1 image fails before any allocation.
        let one = [1, 2, 3, 4];
        let huge = [1 << 15, 1 << 15, 1 << 10];
        assert_eq!(
            image_pixels(tight, (1, 1), ([0, 0, 1, 1], &one), huge),
            outside
        );
        assert_eq!(
            image_pixels(tight, (1, 1), ([0, 0, 1, 1], &one), [1, 1, 1 << 30]),
            outside
        );
        let deep = PixelStore {
            skip_images: u32::MAX,
            image_height: u32::MAX,
            ..PixelStore::TIGHT
        };
        assert_eq!(
            image_pixels(&deep, (1, 1), ([0, 0, 1, 1], &one), [1, 1, 2]),
            outside
        );
        // Overlapping slices are bounded.
        let overlap = PixelStore {
            image_height: 1,
            ..PixelStore::TIGHT
        };
        let big = vec![0; 4096 * 4096 * 4];
        assert_eq!(
            image_pixels(
                &overlap,
                (4096, 4096),
                ([0, 0, 4096, 4096], &big),
                [4096, 2048, 2048]
            ),
            Err(PixelsError::TooLarge)
        );
    }

    #[test]
    fn repacking_flips_and_drops_the_padding() {
        // 3 x 2 RGB bytes, rows padded to 4 bytes, one row skipped.
        let store = PixelStore {
            alignment: 4,
            skip_rows: 1,
            ..PixelStore::TIGHT
        };
        let bytes: Vec<u8> = (0..12).collect();
        let size = [1, 2, 1];
        assert_eq!(
            repack(&bytes, 3, size, &store, false),
            Some(vec![4, 5, 6, 8, 9, 10])
        );
        assert_eq!(
            repack(&bytes, 3, size, &store, true),
            Some(vec![8, 9, 10, 4, 5, 6])
        );
        assert_eq!(repack(&bytes[..10], 3, size, &store, false), None);
        let mut p = vec![255, 128, 0, 128];
        premultiply(&mut p, RGBA, UNSIGNED_BYTE);
        assert_eq!(p, [128, 64, 0, 128]);
    }

    #[test]
    fn parts_cover_the_rows() {
        // 16384 x 2048 RGBA: 128 MiB in two parts of 1024 rows.
        let tight = PixelStore::TIGHT;
        let p = parts(4, [16384, 2048, 1], &tight).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], [0, 0, 1024, 0, 1024 * 65536]);
        assert_eq!(p[1][1], 1024);
        // With skips the start includes them, the length does not.
        let skips = PixelStore {
            skip_rows: 2,
            skip_pixels: 1,
            ..tight
        };
        let p = parts(4, [16384, 2048, 2], &skips).unwrap();
        assert_eq!(p[0][3], 2 * 65536);
        assert_eq!(p.len(), 6);
        assert!(p.iter().all(|part| part[4] <= MAX_BUFFER_DATA));
    }
}
