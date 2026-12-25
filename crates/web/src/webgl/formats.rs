//! The WebGL 2 format and type tables (WebGL 2 §3.7.6 and §5.14.8, OpenGL
//! ES 3.0.6 Tables 3.2, 3.3, 3.12, 3.13 and 3.14): the facts of each
//! internal format (bytes, the class of its values, color-renderable,
//! filterable, depth and stencil, its components and their bits), the
//! format and type pairs of uploads from data and from image sources, the
//! bytes of a pixel transfer (OpenGL ES 3.0.6 §3.7.2), the view types of
//! each type, the conversion of RGBA8 image pixels to every pair of the
//! image source table, and the format rules of `copyTex*` (§3.8.5).
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#3.7.6>,
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use swb_gpu_ipc::{
    CompressedFormat, InternalFormat, PixelFormat, PixelType, SizedFormat, UnsizedFormat,
};

pub(crate) use swb_gpu_ipc::transfer_size;
pub(super) use swb_gpu_ipc::{group_size, strides};

use super::uniforms::ValueClass;

// The formats and types of pixel transfers (OpenGL ES 3.0.6 Tables 3.2 to
// 3.5): the values of the protocol's sets, so that the browser and the GPU
// process name each value once.
pub(super) const RED: u32 = PixelFormat::Red.gl();
pub(super) const RG: u32 = PixelFormat::Rg.gl();
pub(super) const RGB: u32 = PixelFormat::Rgb.gl();
pub(super) const RGBA: u32 = PixelFormat::Rgba.gl();
pub(super) const ALPHA: u32 = PixelFormat::Alpha.gl();
pub(super) const LUMINANCE: u32 = PixelFormat::Luminance.gl();
pub(super) const LUMINANCE_ALPHA: u32 = PixelFormat::LuminanceAlpha.gl();
pub(super) const RED_INTEGER: u32 = PixelFormat::RedInteger.gl();
pub(super) const RG_INTEGER: u32 = PixelFormat::RgInteger.gl();
pub(super) const RGB_INTEGER: u32 = PixelFormat::RgbInteger.gl();
pub(super) const RGBA_INTEGER: u32 = PixelFormat::RgbaInteger.gl();
pub(super) const DEPTH_COMPONENT: u32 = PixelFormat::DepthComponent.gl();
pub(super) const DEPTH_STENCIL: u32 = PixelFormat::DepthStencil.gl();
pub(super) const BYTE: u32 = PixelType::Byte.gl();
pub(super) const UNSIGNED_BYTE: u32 = PixelType::UnsignedByte.gl();
pub(super) const SHORT: u32 = PixelType::Short.gl();
pub(super) const UNSIGNED_SHORT: u32 = PixelType::UnsignedShort.gl();
pub(super) const INT: u32 = PixelType::Int.gl();
pub(super) const UNSIGNED_INT: u32 = PixelType::UnsignedInt.gl();
pub(super) const FLOAT: u32 = PixelType::Float.gl();
pub(super) const HALF_FLOAT: u32 = PixelType::HalfFloat.gl();
pub(super) const UNSIGNED_SHORT_4_4_4_4: u32 = PixelType::UnsignedShort4444.gl();
pub(super) const UNSIGNED_SHORT_5_5_5_1: u32 = PixelType::UnsignedShort5551.gl();
pub(super) const UNSIGNED_SHORT_5_6_5: u32 = PixelType::UnsignedShort565.gl();
pub(super) const UNSIGNED_INT_2_10_10_10_REV: u32 = PixelType::UnsignedInt2101010Rev.gl();
pub(super) const UNSIGNED_INT_24_8: u32 = PixelType::UnsignedInt248.gl();
pub(super) const UNSIGNED_INT_10F_11F_11F_REV: u32 = PixelType::UnsignedInt10f11f11fRev.gl();
pub(super) const UNSIGNED_INT_5_9_9_9_REV: u32 = PixelType::UnsignedInt5999Rev.gl();
pub(super) const FLOAT_32_UNSIGNED_INT_24_8_REV: u32 = PixelType::Float32UnsignedInt248Rev.gl();

/// The kind of the values of a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Unsigned normalized fixed point (also the unsized formats).
    Unorm,
    /// Signed normalized fixed point.
    Snorm,
    /// Floating point (also the shared exponent and packed floats).
    Float,
    /// Signed integer.
    Int,
    /// Unsigned integer.
    Uint,
    /// Depth, with or without stencil.
    Depth,
}

/// The components of a format, a bit each.
pub(super) const R: u8 = 1;
pub(super) const G: u8 = 2;
pub(super) const B: u8 = 4;
pub(super) const A: u8 = 8;
/// Luminance (`LUMINANCE`, `LUMINANCE_ALPHA`): read from red.
const L: u8 = 16;

/// What a texture format is (OpenGL ES 3.0.6 Tables 3.12 to 3.14).
#[derive(Clone, Copy, Debug)]
pub(super) struct FormatInfo {
    /// Bytes per texel.
    pub(super) bytes: u32,
    pub(super) kind: Kind,
    /// The class of the values that a sampler reads (depth reads as
    /// float).
    pub(super) class: ValueClass,
    pub(super) color_renderable: bool,
    /// Filterable with `LINEAR`.
    pub(super) filterable: bool,
    pub(super) depth: bool,
    pub(super) stencil: bool,
    /// The components ([`R`], [`G`], [`B`], [`A`]; luminance as `L`).
    pub(super) components: u8,
    /// The bits of red, green, blue and alpha (0 for a missing one).
    pub(super) bits: [u8; 4],
    /// sRGB encoded.
    pub(super) srgb: bool,
    /// The `(format, type)` pairs of uploads from data (OpenGL ES 3.0.6
    /// Tables 3.2 and 3.3).
    pub(super) uploads: &'static [(u32, u32)],
}

/// One row of the sized format table.
struct Row {
    bytes: u32,
    kind: Kind,
    renderable: bool,
    filterable: bool,
    components: u8,
    bits: [u8; 4],
    uploads: &'static [(u32, u32)],
}

const fn row(
    bytes: u32,
    kind: Kind,
    flags: (bool, bool),
    components: u8,
    bits: [u8; 4],
    uploads: &'static [(u32, u32)],
) -> Row {
    Row {
        bytes,
        kind,
        renderable: flags.0,
        filterable: flags.1,
        components,
        bits,
        uploads,
    }
}

/// The facts of a sized format (OpenGL ES 3.0.6 Tables 3.2, 3.13, 3.14).
#[allow(clippy::too_many_lines, reason = "one row per format of the table")]
pub(super) fn format_info(format: SizedFormat) -> FormatInfo {
    use Kind::{Depth, Float, Int, Snorm, Uint, Unorm};
    use SizedFormat as S;
    const RGB_: u8 = R | G | B;
    const RGBA_: u8 = R | G | B | A;
    const RG_: u8 = R | G;
    // (bytes, kind, (color-renderable, filterable), components, bits, uploads)
    let r = match format {
        S::R8 => row(
            1,
            Unorm,
            (true, true),
            R,
            [8, 0, 0, 0],
            &[(RED, UNSIGNED_BYTE)],
        ),
        S::R8Snorm => row(1, Snorm, (false, true), R, [8, 0, 0, 0], &[(RED, BYTE)]),
        S::R16f => row(
            2,
            Float,
            (false, true),
            R,
            [16, 0, 0, 0],
            &[(RED, HALF_FLOAT), (RED, FLOAT)],
        ),
        S::R32f => row(4, Float, (false, false), R, [32, 0, 0, 0], &[(RED, FLOAT)]),
        S::R8ui => row(
            1,
            Uint,
            (true, false),
            R,
            [8, 0, 0, 0],
            &[(RED_INTEGER, UNSIGNED_BYTE)],
        ),
        S::R8i => row(
            1,
            Int,
            (true, false),
            R,
            [8, 0, 0, 0],
            &[(RED_INTEGER, BYTE)],
        ),
        S::R16ui => row(
            2,
            Uint,
            (true, false),
            R,
            [16, 0, 0, 0],
            &[(RED_INTEGER, UNSIGNED_SHORT)],
        ),
        S::R16i => row(
            2,
            Int,
            (true, false),
            R,
            [16, 0, 0, 0],
            &[(RED_INTEGER, SHORT)],
        ),
        S::R32ui => row(
            4,
            Uint,
            (true, false),
            R,
            [32, 0, 0, 0],
            &[(RED_INTEGER, UNSIGNED_INT)],
        ),
        S::R32i => row(
            4,
            Int,
            (true, false),
            R,
            [32, 0, 0, 0],
            &[(RED_INTEGER, INT)],
        ),
        S::Rg8 => row(
            2,
            Unorm,
            (true, true),
            RG_,
            [8, 8, 0, 0],
            &[(RG, UNSIGNED_BYTE)],
        ),
        S::Rg8Snorm => row(2, Snorm, (false, true), RG_, [8, 8, 0, 0], &[(RG, BYTE)]),
        S::Rg16f => row(
            4,
            Float,
            (false, true),
            RG_,
            [16, 16, 0, 0],
            &[(RG, HALF_FLOAT), (RG, FLOAT)],
        ),
        S::Rg32f => row(
            8,
            Float,
            (false, false),
            RG_,
            [32, 32, 0, 0],
            &[(RG, FLOAT)],
        ),
        S::Rg8ui => row(
            2,
            Uint,
            (true, false),
            RG_,
            [8, 8, 0, 0],
            &[(RG_INTEGER, UNSIGNED_BYTE)],
        ),
        S::Rg8i => row(
            2,
            Int,
            (true, false),
            RG_,
            [8, 8, 0, 0],
            &[(RG_INTEGER, BYTE)],
        ),
        S::Rg16ui => row(
            4,
            Uint,
            (true, false),
            RG_,
            [16, 16, 0, 0],
            &[(RG_INTEGER, UNSIGNED_SHORT)],
        ),
        S::Rg16i => row(
            4,
            Int,
            (true, false),
            RG_,
            [16, 16, 0, 0],
            &[(RG_INTEGER, SHORT)],
        ),
        S::Rg32ui => row(
            8,
            Uint,
            (true, false),
            RG_,
            [32, 32, 0, 0],
            &[(RG_INTEGER, UNSIGNED_INT)],
        ),
        S::Rg32i => row(
            8,
            Int,
            (true, false),
            RG_,
            [32, 32, 0, 0],
            &[(RG_INTEGER, INT)],
        ),
        S::Rgb8 | S::Srgb8 => row(
            3,
            Unorm,
            (format == S::Rgb8, true),
            RGB_,
            [8, 8, 8, 0],
            &[(RGB, UNSIGNED_BYTE)],
        ),
        S::Rgb565 => row(
            2,
            Unorm,
            (true, true),
            RGB_,
            [5, 6, 5, 0],
            &[(RGB, UNSIGNED_BYTE), (RGB, UNSIGNED_SHORT_5_6_5)],
        ),
        S::Rgb8Snorm => row(3, Snorm, (false, true), RGB_, [8, 8, 8, 0], &[(RGB, BYTE)]),
        S::R11fG11fB10f => row(
            4,
            Float,
            (false, true),
            RGB_,
            [11, 11, 10, 0],
            &[
                (RGB, UNSIGNED_INT_10F_11F_11F_REV),
                (RGB, HALF_FLOAT),
                (RGB, FLOAT),
            ],
        ),
        S::Rgb9E5 => row(
            4,
            Float,
            (false, true),
            RGB_,
            [9, 9, 9, 0],
            &[
                (RGB, UNSIGNED_INT_5_9_9_9_REV),
                (RGB, HALF_FLOAT),
                (RGB, FLOAT),
            ],
        ),
        S::Rgb16f => row(
            6,
            Float,
            (false, true),
            RGB_,
            [16, 16, 16, 0],
            &[(RGB, HALF_FLOAT), (RGB, FLOAT)],
        ),
        S::Rgb32f => row(
            12,
            Float,
            (false, false),
            RGB_,
            [32, 32, 32, 0],
            &[(RGB, FLOAT)],
        ),
        S::Rgb8ui => row(
            3,
            Uint,
            (false, false),
            RGB_,
            [8, 8, 8, 0],
            &[(RGB_INTEGER, UNSIGNED_BYTE)],
        ),
        S::Rgb8i => row(
            3,
            Int,
            (false, false),
            RGB_,
            [8, 8, 8, 0],
            &[(RGB_INTEGER, BYTE)],
        ),
        S::Rgb16ui => row(
            6,
            Uint,
            (false, false),
            RGB_,
            [16, 16, 16, 0],
            &[(RGB_INTEGER, UNSIGNED_SHORT)],
        ),
        S::Rgb16i => row(
            6,
            Int,
            (false, false),
            RGB_,
            [16, 16, 16, 0],
            &[(RGB_INTEGER, SHORT)],
        ),
        S::Rgb32ui => row(
            12,
            Uint,
            (false, false),
            RGB_,
            [32, 32, 32, 0],
            &[(RGB_INTEGER, UNSIGNED_INT)],
        ),
        S::Rgb32i => row(
            12,
            Int,
            (false, false),
            RGB_,
            [32, 32, 32, 0],
            &[(RGB_INTEGER, INT)],
        ),
        S::Rgba8 | S::Srgb8Alpha8 => row(
            4,
            Unorm,
            (true, true),
            RGBA_,
            [8; 4],
            &[(RGBA, UNSIGNED_BYTE)],
        ),
        S::Rgba8Snorm => row(4, Snorm, (false, true), RGBA_, [8; 4], &[(RGBA, BYTE)]),
        S::Rgb5A1 => row(
            2,
            Unorm,
            (true, true),
            RGBA_,
            [5, 5, 5, 1],
            &[
                (RGBA, UNSIGNED_BYTE),
                (RGBA, UNSIGNED_SHORT_5_5_5_1),
                (RGBA, UNSIGNED_INT_2_10_10_10_REV),
            ],
        ),
        S::Rgba4 => row(
            2,
            Unorm,
            (true, true),
            RGBA_,
            [4; 4],
            &[(RGBA, UNSIGNED_BYTE), (RGBA, UNSIGNED_SHORT_4_4_4_4)],
        ),
        S::Rgb10A2 => row(
            4,
            Unorm,
            (true, true),
            RGBA_,
            [10, 10, 10, 2],
            &[(RGBA, UNSIGNED_INT_2_10_10_10_REV)],
        ),
        S::Rgba16f => row(
            8,
            Float,
            (false, true),
            RGBA_,
            [16; 4],
            &[(RGBA, HALF_FLOAT), (RGBA, FLOAT)],
        ),
        S::Rgba32f => row(16, Float, (false, false), RGBA_, [32; 4], &[(RGBA, FLOAT)]),
        S::Rgba8ui => row(
            4,
            Uint,
            (true, false),
            RGBA_,
            [8; 4],
            &[(RGBA_INTEGER, UNSIGNED_BYTE)],
        ),
        S::Rgba8i => row(
            4,
            Int,
            (true, false),
            RGBA_,
            [8; 4],
            &[(RGBA_INTEGER, BYTE)],
        ),
        S::Rgb10A2ui => row(
            4,
            Uint,
            (true, false),
            RGBA_,
            [10, 10, 10, 2],
            &[(RGBA_INTEGER, UNSIGNED_INT_2_10_10_10_REV)],
        ),
        S::Rgba16ui => row(
            8,
            Uint,
            (true, false),
            RGBA_,
            [16; 4],
            &[(RGBA_INTEGER, UNSIGNED_SHORT)],
        ),
        S::Rgba16i => row(
            8,
            Int,
            (true, false),
            RGBA_,
            [16; 4],
            &[(RGBA_INTEGER, SHORT)],
        ),
        S::Rgba32i => row(
            16,
            Int,
            (true, false),
            RGBA_,
            [32; 4],
            &[(RGBA_INTEGER, INT)],
        ),
        S::Rgba32ui => row(
            16,
            Uint,
            (true, false),
            RGBA_,
            [32; 4],
            &[(RGBA_INTEGER, UNSIGNED_INT)],
        ),
        S::DepthComponent16 => row(
            2,
            Depth,
            (false, false),
            0,
            [0; 4],
            &[
                (DEPTH_COMPONENT, UNSIGNED_SHORT),
                (DEPTH_COMPONENT, UNSIGNED_INT),
            ],
        ),
        S::DepthComponent24 => row(
            4,
            Depth,
            (false, false),
            0,
            [0; 4],
            &[(DEPTH_COMPONENT, UNSIGNED_INT)],
        ),
        S::DepthComponent32f => row(
            4,
            Depth,
            (false, false),
            0,
            [0; 4],
            &[(DEPTH_COMPONENT, FLOAT)],
        ),
        S::Depth24Stencil8 => row(
            4,
            Depth,
            (false, false),
            0,
            [0; 4],
            &[(DEPTH_STENCIL, UNSIGNED_INT_24_8)],
        ),
        S::Depth32fStencil8 => row(
            8,
            Depth,
            (false, false),
            0,
            [0; 4],
            &[(DEPTH_STENCIL, FLOAT_32_UNSIGNED_INT_24_8_REV)],
        ),
        // `EXT_texture_norm16`: a context has these formats only with the
        // extension, which makes `R16`, `RG16` and `RGBA16`
        // color-renderable.
        S::R16 => row(
            2,
            Unorm,
            (true, true),
            R,
            [16, 0, 0, 0],
            &[(RED, UNSIGNED_SHORT)],
        ),
        S::Rg16 => row(
            4,
            Unorm,
            (true, true),
            RG_,
            [16, 16, 0, 0],
            &[(RG, UNSIGNED_SHORT)],
        ),
        S::Rgb16 => row(
            6,
            Unorm,
            (false, true),
            RGB_,
            [16, 16, 16, 0],
            &[(RGB, UNSIGNED_SHORT)],
        ),
        S::Rgba16 => row(
            8,
            Unorm,
            (true, true),
            RGBA_,
            [16; 4],
            &[(RGBA, UNSIGNED_SHORT)],
        ),
        S::R16Snorm => row(2, Snorm, (false, true), R, [16, 0, 0, 0], &[(RED, SHORT)]),
        S::Rg16Snorm => row(4, Snorm, (false, true), RG_, [16, 16, 0, 0], &[(RG, SHORT)]),
        S::Rgb16Snorm => row(
            6,
            Snorm,
            (false, true),
            RGB_,
            [16, 16, 16, 0],
            &[(RGB, SHORT)],
        ),
        S::Rgba16Snorm => row(8, Snorm, (false, true), RGBA_, [16; 4], &[(RGBA, SHORT)]),
    };
    FormatInfo {
        bytes: r.bytes,
        kind: r.kind,
        class: match r.kind {
            Int => ValueClass::Int,
            Uint => ValueClass::Uint,
            _ => ValueClass::Float,
        },
        color_renderable: r.renderable,
        filterable: r.filterable,
        depth: r.kind == Depth,
        stencil: matches!(format, S::Depth24Stencil8 | S::Depth32fStencil8),
        components: r.components,
        bits: r.bits,
        srgb: matches!(format, S::Srgb8 | S::Srgb8Alpha8),
        uploads: r.uploads,
    }
}

/// The pairs of an unsized format (OpenGL ES 3.0.6 Table 3.3). An image
/// of a floating-point type (`kind` is `FLOAT` or `HALF_FLOAT`; a WebGL 1
/// context with `OES_texture_float` or `OES_texture_half_float` makes
/// them) takes its format with that type only. Chrome 159 on macOS takes
/// only the pairs of the effective format in a WebGL 2 context (an image
/// of `RGBA` with `UNSIGNED_BYTE` refuses `UNSIGNED_SHORT_4_4_4_4`: probe
/// case `tex-sub-image-sources`); Chromium 148 on Linux takes the pairs of
/// the table (probe case `tex-image-calls`), and so does swb.
fn unsized_pairs(format: UnsizedFormat, kind: u32) -> &'static [(u32, u32)] {
    match (format, kind) {
        (UnsizedFormat::Rgba, FLOAT) => &[(RGBA, FLOAT)],
        (UnsizedFormat::Rgb, FLOAT) => &[(RGB, FLOAT)],
        (UnsizedFormat::LuminanceAlpha, FLOAT) => &[(LUMINANCE_ALPHA, FLOAT)],
        (UnsizedFormat::Luminance, FLOAT) => &[(LUMINANCE, FLOAT)],
        (UnsizedFormat::Alpha, FLOAT) => &[(ALPHA, FLOAT)],
        (UnsizedFormat::Rgba, HALF_FLOAT) => &[(RGBA, HALF_FLOAT)],
        (UnsizedFormat::Rgb, HALF_FLOAT) => &[(RGB, HALF_FLOAT)],
        (UnsizedFormat::LuminanceAlpha, HALF_FLOAT) => &[(LUMINANCE_ALPHA, HALF_FLOAT)],
        (UnsizedFormat::Luminance, HALF_FLOAT) => &[(LUMINANCE, HALF_FLOAT)],
        (UnsizedFormat::Alpha, HALF_FLOAT) => &[(ALPHA, HALF_FLOAT)],
        (UnsizedFormat::Rgba, _) => &[
            (RGBA, UNSIGNED_BYTE),
            (RGBA, UNSIGNED_SHORT_4_4_4_4),
            (RGBA, UNSIGNED_SHORT_5_5_5_1),
        ],
        (UnsizedFormat::Rgb, _) => &[(RGB, UNSIGNED_BYTE), (RGB, UNSIGNED_SHORT_5_6_5)],
        (UnsizedFormat::LuminanceAlpha, _) => &[(LUMINANCE_ALPHA, UNSIGNED_BYTE)],
        (UnsizedFormat::Luminance, _) => &[(LUMINANCE, UNSIGNED_BYTE)],
        (UnsizedFormat::Alpha, _) => &[(ALPHA, UNSIGNED_BYTE)],
    }
}

/// The sized format in which the driver stores an unsized image of the
/// floating-point type `kind` (ADR 0183 section 1): four 32-bit or 16-bit
/// floats for every format. OpenGL ES 2.0 with `OES_texture_float` stores
/// floats for the unsized formats; OpenGL ES 3.0 and OpenGL 4.1 store them
/// only for sized formats, and have no floating-point luminance or alpha
/// format. So the browser sends every such image as `RGBA` pixels
/// ([`float_rgba`]): what a sampler reads is then what OpenGL ES 3.0.6
/// Table 3.24 says for the format of the page. `None` for another type.
pub(super) fn float_storage(kind: u32) -> Option<SizedFormat> {
    match kind {
        FLOAT => Some(SizedFormat::Rgba32f),
        HALF_FLOAT => Some(SizedFormat::Rgba16f),
        _ => None,
    }
}

/// Tightly packed pixels of the unsized format `format` with a
/// floating-point type of `element` bytes (4: `FLOAT`, 2: `HALF_FLOAT`) as
/// `RGBA` pixels of the same type: red, green and blue are the luminance
/// (0 for `ALPHA`), alpha is 1 for a format without alpha.
pub(super) fn float_rgba(pixels: &[u8], format: UnsizedFormat, element: usize) -> Vec<u8> {
    let one: &[u8] = if element == 4 {
        &[0, 0, 0x80, 0x3F]
    } else {
        &[0, 0x3C]
    };
    let zero = &[0u8; 4][..element];
    let components = match format {
        UnsizedFormat::Rgba => return pixels.to_vec(),
        UnsizedFormat::Rgb => 3,
        UnsizedFormat::LuminanceAlpha => 2,
        UnsizedFormat::Luminance | UnsizedFormat::Alpha => 1,
    };
    let group = components * element;
    let mut out = Vec::with_capacity(pixels.len() / group.max(1) * 4 * element);
    for p in pixels.chunks_exact(group) {
        let part = |i: usize| &p[i * element..(i + 1) * element];
        let rgba: [&[u8]; 4] = match format {
            UnsizedFormat::Rgb => [part(0), part(1), part(2), one],
            UnsizedFormat::LuminanceAlpha => [part(0), part(0), part(0), part(1)],
            UnsizedFormat::Luminance => [part(0), part(0), part(0), one],
            UnsizedFormat::Alpha | UnsizedFormat::Rgba => [zero, zero, zero, part(0)],
        };
        for value in rgba {
            out.extend_from_slice(value);
        }
    }
    out
}

/// The internal format of a texture image: sized, or unsized with the type
/// of the call that made it (its effective format, OpenGL ES 3.0.6 Table
/// 3.12). An unsized format with the type `FLOAT` or `HALF_FLOAT` is an
/// image of `OES_texture_float` or `OES_texture_half_float` of a WebGL 1
/// context ([`float_storage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TexFormat {
    Sized(SizedFormat),
    Unsized(UnsizedFormat, u32),
    /// A format of a compressed texture extension (`compressedTexImage*`,
    /// `texStorage*`; ADR 0181 section 2).
    Compressed(CompressedFormat),
}

impl TexFormat {
    /// The format of `internal` as a `texImage*` call gives it with
    /// `kind`.
    pub(super) fn new(internal: InternalFormat, kind: u32) -> TexFormat {
        match internal {
            InternalFormat::Sized(format) => TexFormat::Sized(format),
            InternalFormat::Unsized(format) => TexFormat::Unsized(format, kind),
        }
    }

    /// The internal format of the records of images from pixels; `None`
    /// for a compressed format, which has its own records.
    pub(super) fn internal(self) -> Option<InternalFormat> {
        match self {
            TexFormat::Sized(format) => Some(InternalFormat::Sized(format)),
            TexFormat::Unsized(format, kind) => Some(match float_storage(kind) {
                Some(storage) => InternalFormat::Sized(storage),
                None => InternalFormat::Unsized(format),
            }),
            TexFormat::Compressed(_) => None,
        }
    }

    /// The unsized format and the bytes of a component of a
    /// floating-point image of WebGL 1 ([`float_storage`]); `None` for
    /// another image.
    pub(super) fn unsized_float(self) -> Option<(UnsizedFormat, usize)> {
        match self {
            TexFormat::Unsized(format, FLOAT) => Some((format, 4)),
            TexFormat::Unsized(format, HALF_FLOAT) => Some((format, 2)),
            _ => None,
        }
    }

    /// The effective sized format (Table 3.12); `None` for the luminance
    /// and alpha formats, which have none.
    pub(super) fn effective(self) -> Option<SizedFormat> {
        match self {
            TexFormat::Sized(format) => Some(format),
            TexFormat::Unsized(UnsizedFormat::Rgba, UNSIGNED_SHORT_4_4_4_4) => {
                Some(SizedFormat::Rgba4)
            }
            TexFormat::Unsized(UnsizedFormat::Rgba, UNSIGNED_SHORT_5_5_5_1) => {
                Some(SizedFormat::Rgb5A1)
            }
            // The floating-point images of WebGL 1: what the driver
            // stores.
            TexFormat::Unsized(_, kind @ (FLOAT | HALF_FLOAT)) => float_storage(kind),
            TexFormat::Unsized(UnsizedFormat::Rgba, _) => Some(SizedFormat::Rgba8),
            TexFormat::Unsized(UnsizedFormat::Rgb, UNSIGNED_SHORT_5_6_5) => {
                Some(SizedFormat::Rgb565)
            }
            TexFormat::Unsized(UnsizedFormat::Rgb, _) => Some(SizedFormat::Rgb8),
            TexFormat::Unsized(..) | TexFormat::Compressed(_) => None,
        }
    }

    /// True if two images have the same effective format (cube and mipmap
    /// completeness, OpenGL ES 3.0.6 §3.8.13).
    pub(super) fn same_as(self, other: TexFormat) -> bool {
        // Floating-point images of WebGL 1 share their storage format.
        if self.unsized_float().is_some() || other.unsized_float().is_some() {
            return self.unsized_float() == other.unsized_float();
        }
        match (self.effective(), other.effective()) {
            (Some(a), Some(b)) => a == b,
            (None, None) => match (self, other) {
                (TexFormat::Compressed(a), TexFormat::Compressed(b)) => a == b,
                _ => self.internal() == other.internal(),
            },
            _ => false,
        }
    }

    /// The facts of the format.
    pub(super) fn info(self) -> FormatInfo {
        match self {
            TexFormat::Sized(format) => format_info(format),
            TexFormat::Compressed(format) => compressed_info(format),
            TexFormat::Unsized(format, kind) if float_storage(kind).is_some() => {
                unsized_float_info(format, kind)
            }
            TexFormat::Unsized(format, kind) => {
                let pairs = unsized_pairs(format, kind);
                let luminance = |bytes: u32, components: u8| FormatInfo {
                    bytes,
                    kind: Kind::Unorm,
                    class: ValueClass::Float,
                    color_renderable: false,
                    filterable: true,
                    depth: false,
                    stencil: false,
                    components,
                    bits: [8, 0, 0, if components & A != 0 { 8 } else { 0 }],
                    srgb: false,
                    uploads: pairs,
                };
                match format {
                    UnsizedFormat::Luminance => luminance(1, L | R),
                    UnsizedFormat::LuminanceAlpha => luminance(2, L | R | A),
                    UnsizedFormat::Alpha => FormatInfo {
                        bits: [0, 0, 0, 8],
                        ..luminance(1, A)
                    },
                    _ => {
                        let effective = TexFormat::Unsized(format, kind)
                            .effective()
                            .unwrap_or(SizedFormat::Rgba8);
                        FormatInfo {
                            uploads: pairs,
                            ..format_info(effective)
                        }
                    }
                }
            }
        }
    }
}

/// The facts of an unsized image of the floating-point type `kind` (a
/// WebGL 1 context with `OES_texture_float` or `OES_texture_half_float`):
/// the bytes of its storage ([`float_storage`]), the components and bits
/// of the format of the page. Not color-renderable and, with 32 bits, not
/// filterable: the extensions add that (`Context::texture_info`).
fn unsized_float_info(format: UnsizedFormat, kind: u32) -> FormatInfo {
    let bits = if kind == FLOAT { 32 } else { 16 };
    let components = match format {
        UnsizedFormat::Rgba => R | G | B | A,
        UnsizedFormat::Rgb => R | G | B,
        UnsizedFormat::LuminanceAlpha => L | R | A,
        UnsizedFormat::Luminance => L | R,
        UnsizedFormat::Alpha => A,
    };
    let bit = |component: u8| if components & component != 0 { bits } else { 0 };
    FormatInfo {
        bytes: u32::from(bits) / 2,
        kind: Kind::Float,
        class: ValueClass::Float,
        color_renderable: false,
        filterable: kind == HALF_FLOAT,
        depth: false,
        stencil: false,
        components,
        bits: [bit(R), bit(G), bit(B), bit(A)],
        srgb: false,
        uploads: unsized_pairs(format, kind),
    }
}

/// The facts of a compressed format: filterable, never color-renderable,
/// no uploads from pixels, and no bytes per texel (an image's bytes are
/// those of its blocks, `CompressedFormat::image_size`). The formats with
/// signed or floating-point values read as floats too.
fn compressed_info(format: CompressedFormat) -> FormatInfo {
    FormatInfo {
        bytes: 0,
        kind: Kind::Unorm,
        class: ValueClass::Float,
        color_renderable: false,
        filterable: true,
        depth: false,
        stencil: false,
        components: R | G | B | A,
        bits: [8; 4],
        srgb: format.srgb(),
        uploads: &[],
    }
}

/// The pairs of uploads from an image source by internal format (WebGL 2
/// §5.14.8, the table of `texImage2D` with a `TexImageSource`).
pub(super) fn image_source_pairs(format: TexFormat) -> &'static [(u32, u32)] {
    use SizedFormat as S;
    let TexFormat::Sized(format) = format else {
        return match format {
            TexFormat::Unsized(f, kind) => unsized_pairs(f, kind),
            TexFormat::Sized(_) | TexFormat::Compressed(_) => &[],
        };
    };
    match format {
        S::R8 => &[(RED, UNSIGNED_BYTE)],
        S::R16f => &[(RED, HALF_FLOAT), (RED, FLOAT)],
        S::R32f => &[(RED, FLOAT)],
        S::R8ui => &[(RED_INTEGER, UNSIGNED_BYTE)],
        S::Rg8 => &[(RG, UNSIGNED_BYTE)],
        S::Rg16f => &[(RG, HALF_FLOAT), (RG, FLOAT)],
        S::Rg32f => &[(RG, FLOAT)],
        S::Rg8ui => &[(RG_INTEGER, UNSIGNED_BYTE)],
        S::Rgb8 | S::Srgb8 => &[(RGB, UNSIGNED_BYTE)],
        S::Rgb565 => &[(RGB, UNSIGNED_BYTE), (RGB, UNSIGNED_SHORT_5_6_5)],
        S::R11fG11fB10f => &[
            (RGB, UNSIGNED_INT_10F_11F_11F_REV),
            (RGB, HALF_FLOAT),
            (RGB, FLOAT),
        ],
        S::Rgb9E5 | S::Rgb16f => &[(RGB, HALF_FLOAT), (RGB, FLOAT)],
        S::Rgb32f => &[(RGB, FLOAT)],
        S::Rgb8ui => &[(RGB_INTEGER, UNSIGNED_BYTE)],
        S::Rgba8 | S::Srgb8Alpha8 => &[(RGBA, UNSIGNED_BYTE)],
        S::Rgb5A1 => &[(RGBA, UNSIGNED_BYTE), (RGBA, UNSIGNED_SHORT_5_5_5_1)],
        S::Rgb10A2 => &[(RGBA, UNSIGNED_INT_2_10_10_10_REV)],
        S::Rgba4 => &[(RGBA, UNSIGNED_BYTE), (RGBA, UNSIGNED_SHORT_4_4_4_4)],
        S::Rgba16f => &[(RGBA, HALF_FLOAT), (RGBA, FLOAT)],
        S::Rgba32f => &[(RGBA, FLOAT)],
        S::Rgba8ui => &[(RGBA_INTEGER, UNSIGNED_BYTE)],
        _ => &[],
    }
}

/// The typed array that an upload of `type` takes from an
/// `ArrayBufferView` (WebGL 2 §5.14.8, the table of `texImage2D`); the
/// names are those of the view's element type.
pub(super) fn view_types(kind: u32) -> &'static [&'static str] {
    match kind {
        UNSIGNED_BYTE => &["Uint8", "Uint8Clamped"],
        BYTE => &["Int8"],
        UNSIGNED_SHORT
        | UNSIGNED_SHORT_5_6_5
        | UNSIGNED_SHORT_4_4_4_4
        | UNSIGNED_SHORT_5_5_5_1
        | HALF_FLOAT => &["Uint16"],
        SHORT => &["Int16"],
        UNSIGNED_INT
        | UNSIGNED_INT_2_10_10_10_REV
        | UNSIGNED_INT_10F_11F_11F_REV
        | UNSIGNED_INT_5_9_9_9_REV
        | UNSIGNED_INT_24_8 => &["Uint32"],
        INT => &["Int32"],
        FLOAT => &["Float32"],
        _ => &[],
    }
}

/// The value of the IEEE half float `bits`.
pub(super) fn half_value(bits: u16) -> f32 {
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    let value = match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 if mantissa == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f32.powi(e - 15),
    };
    if bits & 0x8000 == 0 { value } else { -value }
}

/// An IEEE half float of `value` (round to nearest even; a value below
/// the normal range of half floats is 0: the values of image conversions
/// are in [0, 1] from 8 bits).
pub(super) fn half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x007f_ffff;
    if value == 0.0 || exponent <= 0 {
        // Values in [0, 1] from 8 bits are never below the half normal
        // range except 0.
        return sign;
    }
    if exponent >= 31 {
        return sign | 0x7c00;
    }
    let mut out = u32::from(sign) | ((exponent as u32) << 10) | (mantissa >> 13);
    let rest = mantissa & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && out & 1 == 1) {
        out += 1;
    }
    out as u16
}

/// An unsigned float of `mantissa_bits` bits and a 5 bit exponent (OpenGL
/// ES 3.0.6 §2.1.3 and §2.1.4): the 11 and 10 bit floats of
/// `R11F_G11F_B10F`, from a value in [0, 1].
fn small_float(value: f32, mantissa_bits: u32) -> u32 {
    let h = u32::from(half(value));
    // A half has a 5 bit exponent and 10 mantissa bits: drop the sign and
    // the low mantissa bits (truncated).
    (h & 0x7fff) >> (10 - mantissa_bits)
}

/// RGBA8 pixels converted to an upload of `format` and `type` (WebGL 2
/// §5.14.8: the source is converted to the format and type of the call,
/// tightly packed): the pairs of [`image_source_pairs`]. Normalized values
/// are `v / 255`; packed formats round to the nearest value. `None` for a
/// pair outside the table.
pub(super) fn convert_rgba8(pixels: &[u8], format: u32, kind: u32) -> Option<Vec<u8>> {
    let pick: &[usize] = match format {
        RGBA | RGBA_INTEGER => &[0, 1, 2, 3],
        RGB | RGB_INTEGER => &[0, 1, 2],
        RG | RG_INTEGER => &[0, 1],
        RED | RED_INTEGER | LUMINANCE => &[0],
        ALPHA => &[3],
        LUMINANCE_ALPHA => &[0, 3],
        _ => return None,
    };
    let scale = |v: u8, max: u32| (u32::from(v) * max + 127) / 255;
    let unit = |v: u8| f32::from(v) / 255.0;
    let chunks = pixels.as_chunks::<4>().0;
    let mut out = Vec::new();
    match kind {
        UNSIGNED_BYTE => {
            out.reserve(chunks.len() * pick.len());
            for p in chunks {
                out.extend(pick.iter().map(|&i| p[i]));
            }
        }
        HALF_FLOAT => {
            for p in chunks {
                for &i in pick {
                    out.extend_from_slice(&half(unit(p[i])).to_le_bytes());
                }
            }
        }
        FLOAT => {
            for p in chunks {
                for &i in pick {
                    out.extend_from_slice(&unit(p[i]).to_le_bytes());
                }
            }
        }
        // 5_6_5 and 5_5_5_1 keep the high bits of each value (Chromium,
        // measured on llvmpipe: probe case `texture-pixels`); 4_4_4_4 and
        // the others round to the nearest value.
        UNSIGNED_SHORT_5_6_5 if format == RGB => {
            for p in chunks {
                let v = (u32::from(p[0] >> 3) << 11)
                    | (u32::from(p[1] >> 2) << 5)
                    | u32::from(p[2] >> 3);
                out.extend_from_slice(&(v as u16).to_le_bytes());
            }
        }
        UNSIGNED_SHORT_4_4_4_4 if format == RGBA => {
            for p in chunks {
                let v = (scale(p[0], 15) << 12)
                    | (scale(p[1], 15) << 8)
                    | (scale(p[2], 15) << 4)
                    | scale(p[3], 15);
                out.extend_from_slice(&(v as u16).to_le_bytes());
            }
        }
        UNSIGNED_SHORT_5_5_5_1 if format == RGBA => {
            for p in chunks {
                let v = (u32::from(p[0] >> 3) << 11)
                    | (u32::from(p[1] >> 3) << 6)
                    | (u32::from(p[2] >> 3) << 1)
                    | u32::from(p[3] >> 7);
                out.extend_from_slice(&(v as u16).to_le_bytes());
            }
        }
        UNSIGNED_INT_2_10_10_10_REV if format == RGBA => {
            for p in chunks {
                let v = scale(p[0], 1023)
                    | (scale(p[1], 1023) << 10)
                    | (scale(p[2], 1023) << 20)
                    | (scale(p[3], 3) << 30);
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        UNSIGNED_INT_10F_11F_11F_REV if format == RGB => {
            for p in chunks {
                let v = small_float(unit(p[0]), 6)
                    | (small_float(unit(p[1]), 6) << 11)
                    | (small_float(unit(p[2]), 5) << 22);
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        _ => return None,
    }
    Some(out)
}

/// The floating-point formats that a context copies into
/// ([`copy_format`]): those that its extensions make color-renderable,
/// and with them the three-component formats of the same bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FloatCopies {
    /// `EXT_color_buffer_half_float` or `EXT_color_buffer_float`: the
    /// 16-bit formats.
    pub(super) half: bool,
    /// `EXT_color_buffer_float`: the 32-bit formats and `R11F_G11F_B10F`.
    pub(super) float: bool,
}

/// The internal formats of `copyTexImage2D` (Chromium, measured: probe
/// cases `copy-tex-calls` and `copy-formats`): the unsized formats, the
/// normalized and the integer formats of OpenGL ES 3.0, and the
/// floating-point formats of `floats`. The others, among them `RGB9_E5`,
/// the signed normalized and the depth formats, are `INVALID_ENUM`.
pub(super) fn copy_format(internal: u32, floats: FloatCopies) -> Option<TexFormat> {
    use SizedFormat as S;
    match InternalFormat::from_gl(internal)? {
        InternalFormat::Unsized(format) => Some(TexFormat::Unsized(format, UNSIGNED_BYTE)),
        InternalFormat::Sized(format) => {
            let taken = match format_info(format).kind {
                // The formats of `EXT_texture_norm16` are not in the
                // measured set.
                Kind::Unorm | Kind::Int | Kind::Uint => format.extension().is_none(),
                Kind::Float => match format {
                    S::R16f | S::Rg16f | S::Rgb16f | S::Rgba16f => floats.half,
                    S::R32f | S::Rg32f | S::Rgb32f | S::Rgba32f | S::R11fG11fB10f => floats.float,
                    _ => false,
                },
                _ => false,
            };
            taken.then_some(TexFormat::Sized(format))
        }
    }
}

/// True if a copy from a read buffer of `source` into an image of
/// `dest` is allowed (OpenGL ES 3.0.6 §3.8.5; Chromium, measured: probe
/// cases `copy-tex-calls` and `copy-formats`): the destination's
/// components are among the source's (luminance reads red), both are
/// normalized, both floating-point or both integers of one sign, a sized
/// destination has the source's bits in each of its components, an
/// unsized destination takes a source of at most 8 bits a component
/// (`RGB10_A2` copies only into `RGB10_A2`), and the sRGB encoding agrees.
pub(super) fn copy_compatible(dest: TexFormat, source: &FormatInfo) -> bool {
    if matches!(dest, TexFormat::Compressed(_)) {
        // No copy into a compressed image (the WebGL compressed texture
        // extensions).
        return false;
    }
    let to = dest.info();
    let wanted = to.components & !L;
    if wanted & !source.components != 0 {
        return false;
    }
    let classes_agree = matches!(
        (to.kind, source.kind),
        (Kind::Unorm, Kind::Unorm)
            | (Kind::Float, Kind::Float)
            | (Kind::Int, Kind::Int)
            | (Kind::Uint, Kind::Uint)
    );
    if !classes_agree || to.srgb != source.srgb {
        return false;
    }
    match dest {
        TexFormat::Sized(_) => [R, G, B, A]
            .iter()
            .enumerate()
            .all(|(i, bit)| wanted & bit == 0 || to.bits[i] == source.bits[i]),
        _ => source.bits.iter().all(|&bits| bits <= 8),
    }
}

/// [`copy_compatible`] for a WebGL 1 context (OpenGL ES 2.0.25 §3.7.2
/// Table 3.9): only the components count, and a floating-point value that a
/// normalized image takes is clamped (Chrome 159, measured with 7 sources
/// and 15 destinations, with `EXT_color_buffer_half_float` and
/// `WEBGL_color_buffer_float`); no copy reads or writes an sRGB image, also
/// not one from the other. The driver has an `RGB`, a luminance or an
/// alpha image of floats as `RGBA`, where its copy would store the source's
/// other components, so of the floating-point images only `RGBA` takes a
/// copy; Chrome copies into the others too.
pub(super) fn copy_compatible_webgl1(dest: TexFormat, source: &FormatInfo) -> bool {
    if dest
        .unsized_float()
        .is_some_and(|(base, _)| base != UnsizedFormat::Rgba)
        || matches!(dest, TexFormat::Compressed(_))
    {
        return false;
    }
    let to = dest.info();
    let colors = |kind: Kind| matches!(kind, Kind::Unorm | Kind::Float);
    to.components & !L & !source.components == 0
        && colors(to.kind)
        && colors(source.kind)
        && !to.srgb
        && !source.srgb
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_gpu_ipc::{Extension, PixelStore, RenderbufferFormat};

    #[test]
    fn copies_of_webgl_1_ask_only_for_the_components() {
        use UnsizedFormat::{Alpha, Luminance, LuminanceAlpha, Rgb, Rgba};
        let base = |format, kind| TexFormat::Unsized(format, kind);
        let image = |format, kind| base(format, kind).info();
        for kind in [UNSIGNED_BYTE, FLOAT, HALF_FLOAT] {
            let (rgba, rgb) = (image(Rgba, kind), image(Rgb, kind));
            for to in [Rgba, Rgb, Alpha, Luminance, LuminanceAlpha] {
                let dest = base(to, UNSIGNED_BYTE);
                assert!(copy_compatible_webgl1(dest, &rgba), "{to:?} {kind:#x}");
                assert_eq!(
                    copy_compatible_webgl1(dest, &rgb),
                    matches!(to, Rgb | Luminance),
                    "{to:?} {kind:#x}"
                );
            }
            assert!(copy_compatible_webgl1(base(Rgba, FLOAT), &rgba));
            assert!(!copy_compatible_webgl1(base(Rgba, FLOAT), &rgb));
            assert!(!copy_compatible_webgl1(base(Luminance, FLOAT), &rgba));
        }
        // No copy with an sRGB image (`EXT_sRGB`), also not between two.
        let srgb = format_info(SizedFormat::Srgb8Alpha8);
        let to_srgb = TexFormat::Sized(SizedFormat::Srgb8Alpha8);
        assert!(!copy_compatible_webgl1(to_srgb, &srgb));
        assert!(!copy_compatible_webgl1(base(Rgba, UNSIGNED_BYTE), &srgb));
        let depth = format_info(SizedFormat::DepthComponent16);
        assert!(!copy_compatible_webgl1(
            base(Luminance, UNSIGNED_BYTE),
            &depth
        ));
    }

    #[test]
    fn transfer_sizes() {
        let tight = PixelStore::TIGHT;
        assert_eq!(transfer_size(4, [16, 16, 1], &tight), Some(1024));
        let aligned = PixelStore {
            alignment: 4,
            ..tight
        };
        // Rows of 3 bytes padded to 4, the last row not.
        assert_eq!(transfer_size(1, [3, 2, 1], &aligned), Some(7));
        let skips = PixelStore {
            skip_images: 1,
            image_height: 4,
            ..tight
        };
        assert_eq!(transfer_size(1, [2, 2, 1], &skips), Some(8 + 4));
        assert_eq!(transfer_size(4, [0, 5, 1], &tight), Some(0));
    }

    /// Every upload pair of the sized formats is a pair of OpenGL ES 3.0.6
    /// Table 3.2 with its bytes per pixel, and the image source pairs are
    /// among the upload pairs.
    #[test]
    fn the_tables_agree() {
        for &format in SizedFormat::ALL {
            let info = format_info(format);
            assert!(!info.uploads.is_empty(), "{format:?}");
            for &(f, t) in info.uploads {
                assert!(group_size(f, t).is_some(), "{format:?}");
            }
            for pair in image_source_pairs(TexFormat::Sized(format)) {
                assert!(info.uploads.contains(pair), "{format:?} {pair:?}");
                assert!(convert_rgba8(&[1, 2, 3, 4], pair.0, pair.1).is_some());
            }
            // The zero fill of the GPU process uses an upload pair.
            let (f, t) = format.upload_pair();
            assert!(info.uploads.contains(&(f.gl(), t.gl())), "{format:?}");
        }
        // OpenGL ES 3.0 has 54; `EXT_texture_norm16` adds 8.
        assert_eq!(SizedFormat::ALL.len(), 62);
        let dxt1 = CompressedFormat::from_gl(0x83F0).expect("DXT1 is in the table");
        let compressed = TexFormat::Compressed(dxt1);
        assert!(compressed.internal().is_none() && compressed.effective().is_none());
        assert!(compressed.same_as(compressed) && !compressed.info().color_renderable);
        assert!(!copy_compatible(
            compressed,
            &format_info(SizedFormat::Rgba8)
        ));
        assert_eq!(image_source_pairs(compressed), []);
        assert_eq!(copy_format(0x805B, FloatCopies::default()), None, "RGBA16");
        let rgba = TexFormat::Unsized(UnsizedFormat::Rgba, UNSIGNED_SHORT_4_4_4_4);
        assert_eq!(rgba.effective(), Some(SizedFormat::Rgba4));
        assert!(rgba.same_as(TexFormat::Sized(SizedFormat::Rgba4)));
        assert_eq!(rgba.info().uploads.len(), 3);
        let l = TexFormat::Unsized(UnsizedFormat::Luminance, UNSIGNED_BYTE);
        assert!(!l.same_as(rgba) && l.info().filterable && l.info().bytes == 1);
    }

    #[test]
    fn conversions() {
        let p = [255, 128, 0, 51];
        assert_eq!(
            convert_rgba8(&p, RGB, UNSIGNED_BYTE),
            Some(vec![255, 128, 0])
        );
        assert_eq!(
            convert_rgba8(&p, LUMINANCE_ALPHA, UNSIGNED_BYTE),
            Some(vec![255, 51])
        );
        assert_eq!(convert_rgba8(&p, ALPHA, UNSIGNED_BYTE), Some(vec![51]));
        assert_eq!(
            convert_rgba8(&p, RED, FLOAT),
            Some(1.0f32.to_le_bytes().to_vec())
        );
        assert_eq!(convert_rgba8(&p, RED, HALF_FLOAT), Some(vec![0x00, 0x3c]));
        assert_eq!(half(0.5), 0x3800);
        // 565 keeps the high bits: 31, 32, 0.
        assert_eq!(
            convert_rgba8(&p, RGB, UNSIGNED_SHORT_5_6_5),
            Some(((31u16 << 11) | (32 << 5)).to_le_bytes().to_vec())
        );
        assert_eq!(
            convert_rgba8(&[128, 199, 255, 64], RGBA_INTEGER, UNSIGNED_BYTE),
            Some(vec![128, 199, 255, 64])
        );
        // 1.0 as an 11 bit float: exponent 15, mantissa 0.
        assert_eq!(small_float(1.0, 6), 15 << 6);
        assert_eq!(convert_rgba8(&p, RGBA, SHORT), None);
    }

    #[test]
    fn copy_rules() {
        let rgba8 = format_info(SizedFormat::Rgba8);
        let rgb8 = format_info(SizedFormat::Rgb8);
        let base = |f| TexFormat::Unsized(f, UNSIGNED_BYTE);
        assert!(copy_compatible(base(UnsizedFormat::Rgba), &rgba8));
        assert!(!copy_compatible(base(UnsizedFormat::Rgba), &rgb8));
        assert!(copy_compatible(base(UnsizedFormat::Luminance), &rgb8));
        assert!(!copy_compatible(base(UnsizedFormat::Alpha), &rgb8));
        assert!(copy_compatible(TexFormat::Sized(SizedFormat::R8), &rgba8));
        assert!(!copy_compatible(
            TexFormat::Sized(SizedFormat::Rgb565),
            &rgba8
        ));
        assert!(!copy_compatible(
            TexFormat::Sized(SizedFormat::Srgb8Alpha8),
            &rgba8
        ));
        assert!(!copy_compatible(
            TexFormat::Sized(SizedFormat::Rgba8ui),
            &rgba8
        ));
        let rgba8ui = format_info(SizedFormat::Rgba8ui);
        assert!(copy_compatible(
            TexFormat::Sized(SizedFormat::R8ui),
            &rgba8ui
        ));
        assert!(!copy_compatible(
            TexFormat::Sized(SizedFormat::Rgba8i),
            &rgba8ui
        ));
        assert!(!copy_compatible(
            TexFormat::Sized(SizedFormat::Rgba16ui),
            &rgba8ui
        ));
        let none = FloatCopies::default();
        assert!(copy_format(0x8814, none).is_none(), "RGBA32F");
        assert!(copy_format(RED, none).is_none());
        assert!(copy_format(0x8058, none).is_some(), "RGBA8");
    }

    /// Chrome's answers of probe case `copy-formats`.
    #[test]
    fn copy_rules_of_the_float_formats() {
        use SizedFormat as S;
        const RGBA16F: u32 = 0x881A;
        const RGB16F: u32 = 0x881B;
        const RGBA32F: u32 = 0x8814;
        const RGB32F: u32 = 0x8815;
        const R11F_G11F_B10F: u32 = 0x8C3A;
        const RGB9_E5: u32 = 0x8C3D;
        let half = FloatCopies {
            half: true,
            float: false,
        };
        let both = FloatCopies {
            half: true,
            float: true,
        };
        for format in [RGBA16F, RGB16F] {
            assert!(copy_format(format, half).is_some());
        }
        for format in [RGBA32F, RGB32F, R11F_G11F_B10F] {
            assert!(copy_format(format, half).is_none());
            assert!(copy_format(format, both).is_some());
        }
        assert!(copy_format(RGB9_E5, both).is_none());
        let to = |dest: SizedFormat, source: SizedFormat| {
            copy_compatible(TexFormat::Sized(dest), &format_info(source))
        };
        // The components of the destination are among the source's, with
        // the same bits.
        assert!(to(S::Rgba16f, S::Rgba16f));
        assert!(to(S::Rgb16f, S::Rgba16f));
        assert!(to(S::R16f, S::Rg16f));
        assert!(!to(S::Rg16f, S::R16f));
        assert!(!to(S::Rgba32f, S::Rgba16f));
        assert!(!to(S::Rgba16f, S::Rgba32f));
        assert!(to(S::R32f, S::Rgba32f));
        assert!(to(S::R11fG11fB10f, S::R11fG11fB10f));
        assert!(!to(S::Rgb16f, S::R11fG11fB10f));
        assert!(!to(S::R11fG11fB10f, S::Rgba16f));
        // No copy between floating-point and normalized images.
        assert!(!to(S::Rgba8, S::Rgba16f));
        assert!(!to(S::Rgba16f, S::Rgba8));
        let base = |f| TexFormat::Unsized(f, UNSIGNED_BYTE);
        assert!(!copy_compatible(
            base(UnsizedFormat::Rgba),
            &format_info(S::Rgba16f)
        ));
        // An unsized destination: a source of at most 8 bits.
        assert!(copy_compatible(
            base(UnsizedFormat::Rgba),
            &format_info(S::Rgba4)
        ));
        assert!(copy_compatible(
            base(UnsizedFormat::Rgb),
            &format_info(S::Rgb565)
        ));
        for format in [UnsizedFormat::Rgba, UnsizedFormat::Alpha] {
            assert!(!copy_compatible(base(format), &format_info(S::Rgb10A2)));
        }
        assert!(to(S::Rgb10A2, S::Rgb10A2));
    }

    /// The facts of `swb-gpu-ipc`'s enums (what the GPU process clears and
    /// uploads with) equal the browser's table, for every format.
    #[test]
    fn the_table_agrees_with_the_protocol_enums() {
        for &format in SizedFormat::ALL {
            let info = format_info(format);
            let (f, t) = format.upload_pair();
            assert!(
                info.uploads.is_empty() || info.uploads.contains(&(f.gl(), t.gl())),
                "{format:?}: the upload pair {f:?}, {t:?}"
            );
            let group = group_size(f.gl(), t.gl());
            assert!(group.is_some(), "{format:?}: the group of its upload pair");
        }
        for &renderbuffer in RenderbufferFormat::ALL {
            let Some(format) = SizedFormat::from_gl(renderbuffer.gl()) else {
                // `STENCIL_INDEX8` is not a texture format.
                assert_eq!(renderbuffer, RenderbufferFormat::StencilIndex8);
                continue;
            };
            let info = format_info(format);
            let integer = match info.kind {
                Kind::Int => Some(false),
                Kind::Uint => Some(true),
                _ => None,
            };
            assert_eq!(renderbuffer.integer(), integer, "{renderbuffer:?}");
            assert_eq!(renderbuffer.has_depth(), info.depth, "{renderbuffer:?}");
            assert_eq!(renderbuffer.has_stencil(), info.stencil, "{renderbuffer:?}");
            // The floating-point formats are renderable with an extension
            // only (`Context::extended_info`), those of `EXT_texture_norm16`
            // exist with it only.
            let with_extension = renderbuffer
                .extensions()
                .iter()
                .any(|e| *e != Extension::TextureNorm16);
            assert_eq!(
                info.color_renderable || info.depth || info.stencil,
                !with_extension,
                "{renderbuffer:?}"
            );
        }
    }
}
