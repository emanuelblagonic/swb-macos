//! Textures of a context (WebGL 2 §5.14.8 and §6, OpenGL ES 3.0.6 §3.8):
//! the texture units, the objects with their target, immutable storage
//! (`texStorage2D`, `texStorage3D`) and parameters, the pixel store of
//! `pixelStorei` (kept in the browser; each upload record carries it),
//! `texSubImage3D` from an `ArrayBufferView` or from the pixels of a 2D
//! canvas, `generateMipmap`, `getTexParameter`. The bytes of each texture
//! count against the page's and the host's memory (ADR 0060 section 6).
//!
//! In step 5a a texture gets images only from `texStorage*`, so every
//! texture with images is immutable and has all its levels.
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.14.8>,
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use std::collections::HashMap;

use swb_gpu_ipc::{
    Command, ErrorCode, PixelFormat, PixelStore, PixelType, SizedFormat, TextureParameter,
    TextureTarget,
};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::limits::{
    MAX_3D_TEXTURE_SIZE, MAX_ARRAY_TEXTURE_LAYERS, MAX_CUBE_MAP_TEXTURE_SIZE, MAX_TEXTURE_SIZE,
};
use super::uniforms::ValueClass;

/// The most textures of a context (ADR 0060 section 6).
pub(crate) const MAX_TEXTURES: usize = 65_536;

const TEXTURE0: u32 = 0x84C0;
const TEXTURE_IMMUTABLE_FORMAT: u32 = 0x912F;
const TEXTURE_IMMUTABLE_LEVELS: u32 = 0x82DF;

// The formats and types of pixel transfers (OpenGL ES 3.0.6 Tables 3.2 to
// 3.5).
const RED: u32 = 0x1903;
const RG: u32 = 0x8227;
const RGB: u32 = 0x1907;
const RGBA: u32 = 0x1908;
const RED_INTEGER: u32 = 0x8D94;
const RG_INTEGER: u32 = 0x8228;
const RGB_INTEGER: u32 = 0x8D98;
const RGBA_INTEGER: u32 = 0x8D99;
const DEPTH_COMPONENT: u32 = 0x1902;
const DEPTH_STENCIL: u32 = 0x84F9;
const BYTE: u32 = 0x1400;
const UNSIGNED_BYTE: u32 = 0x1401;
const SHORT: u32 = 0x1402;
const UNSIGNED_SHORT: u32 = 0x1403;
const INT: u32 = 0x1404;
const UNSIGNED_INT: u32 = 0x1405;
const FLOAT: u32 = 0x1406;
const HALF_FLOAT: u32 = 0x140B;
const UNSIGNED_SHORT_4_4_4_4: u32 = 0x8033;
const UNSIGNED_SHORT_5_5_5_1: u32 = 0x8034;
const UNSIGNED_SHORT_5_6_5: u32 = 0x8363;
const UNSIGNED_INT_2_10_10_10_REV: u32 = 0x8368;
const UNSIGNED_INT_24_8: u32 = 0x84FA;
const UNSIGNED_INT_10F_11F_11F_REV: u32 = 0x8C3B;
const UNSIGNED_INT_5_9_9_9_REV: u32 = 0x8C3E;
const FLOAT_32_UNSIGNED_INT_24_8_REV: u32 = 0x8DAD;

// `pixelStorei` names (WebGL 1 §5.14.3 and §6.10, OpenGL ES 3.0.6 Table
// 3.1).
const PACK_ALIGNMENT: u32 = 0x0D05;
const UNPACK_ALIGNMENT: u32 = 0x0CF5;
const UNPACK_FLIP_Y_WEBGL: u32 = 0x9240;
const UNPACK_PREMULTIPLY_ALPHA_WEBGL: u32 = 0x9241;
const UNPACK_COLORSPACE_CONVERSION_WEBGL: u32 = 0x9243;
const BROWSER_DEFAULT_WEBGL: u32 = 0x9244;
const PACK_ROW_LENGTH: u32 = 0x0D02;
const PACK_SKIP_ROWS: u32 = 0x0D03;
const PACK_SKIP_PIXELS: u32 = 0x0D04;
const UNPACK_ROW_LENGTH: u32 = 0x0CF2;
const UNPACK_SKIP_ROWS: u32 = 0x0CF3;
const UNPACK_SKIP_PIXELS: u32 = 0x0CF4;
const UNPACK_SKIP_IMAGES: u32 = 0x806D;
const UNPACK_IMAGE_HEIGHT: u32 = 0x806E;

/// The four texture targets in the order of a unit's bindings.
const TARGETS: [TextureTarget; 4] = [
    TextureTarget::Texture2d,
    TextureTarget::CubeMap,
    TextureTarget::Texture3d,
    TextureTarget::Texture2dArray,
];

/// The place of a target in a unit's bindings.
pub(super) fn target_index(target: TextureTarget) -> usize {
    TARGETS
        .iter()
        .position(|&t| t == target)
        .expect("TARGETS has every texture target")
}

/// The immutable storage of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Storage {
    pub(super) format: SizedFormat,
    pub(super) levels: u32,
    pub(super) size: [u32; 3],
}

impl Storage {
    /// The size of a level (a 2D array keeps its layers).
    pub(super) fn level_size(&self, target: TextureTarget, level: u32) -> [u32; 3] {
        let side = |v: u32| (v >> level.min(31)).max(1);
        let depth = if target == TextureTarget::Texture3d {
            side(self.size[2])
        } else {
            self.size[2]
        };
        [side(self.size[0]), side(self.size[1]), depth]
    }
}

/// The parameters of a texture (OpenGL ES 3.0.6 Table 6.10, the
/// defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Params {
    ints: [i32; 9],
    lod: [f32; 2],
}

impl Default for Params {
    fn default() -> Params {
        Params {
            // MAG_FILTER LINEAR, MIN_FILTER NEAREST_MIPMAP_LINEAR, the
            // wraps REPEAT, BASE_LEVEL 0, MAX_LEVEL 1000, COMPARE_MODE
            // NONE, COMPARE_FUNC LEQUAL.
            ints: [0x2601, 0x2702, 0x2901, 0x2901, 0x2901, 0, 1000, 0, 0x0203],
            lod: [-1000.0, 1000.0],
        }
    }
}

/// The place of an integer parameter in [`Params::ints`].
fn int_index(parameter: TextureParameter) -> Option<usize> {
    Some(match parameter {
        TextureParameter::MagFilter => 0,
        TextureParameter::MinFilter => 1,
        TextureParameter::WrapS => 2,
        TextureParameter::WrapT => 3,
        TextureParameter::WrapR => 4,
        TextureParameter::BaseLevel => 5,
        TextureParameter::MaxLevel => 6,
        TextureParameter::CompareMode => 7,
        TextureParameter::CompareFunc => 8,
        TextureParameter::MinLod | TextureParameter::MaxLod => return None,
    })
}

impl Params {
    /// `TEXTURE_BASE_LEVEL` and `TEXTURE_MAX_LEVEL`.
    pub(super) fn levels(&self) -> (u32, u32) {
        (
            self.ints[5].max(0).cast_unsigned(),
            self.ints[6].max(0).cast_unsigned(),
        )
    }

    /// The levels that sampling reads of a texture with `levels` levels:
    /// `base..=last` with a mipmap `TEXTURE_MIN_FILTER`, only the base
    /// level with `NEAREST` or `LINEAR` (OpenGL ES 3.0.6 §3.8.13; Chromium,
    /// measured, probe case `feedback-filter`).
    pub(super) fn sampled_levels(&self, levels: u32) -> (u32, u32) {
        let (base, max) = self.levels();
        if matches!(self.ints[1], 0x2700..=0x2703) {
            (base, max.min(levels.saturating_sub(1)))
        } else {
            (base, base)
        }
    }
}

/// A texture object.
#[derive(Debug, Default)]
pub(super) struct TextureState {
    /// The target of its first binding (WebGL 1 §5.14.8: fixed after).
    pub(super) target: Option<TextureTarget>,
    pub(super) storage: Option<Storage>,
    pub(super) params: Params,
    /// `deleteTexture` was called; the state stays while a framebuffer
    /// that is not bound still has it attached (OpenGL ES 3.0.6 §4.4.2.3).
    pub(super) deleted: bool,
    /// The attachment points that have it.
    pub(super) attachments: u32,
    /// The bytes charged for its storage.
    bytes: u64,
}

/// The pixel store parameters of `pixelStorei` (WebGL 1 §5.14.3, OpenGL
/// ES 3.0.6 Table 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PixelStoreState {
    pub(crate) unpack: PixelStore,
    pub(crate) flip_y: bool,
    pub(crate) premultiply: bool,
    colorspace: u32,
    /// `PACK_ALIGNMENT`, `PACK_ROW_LENGTH`, `PACK_SKIP_PIXELS`,
    /// `PACK_SKIP_ROWS`.
    pack: [u32; 4],
}

impl PixelStoreState {
    /// The pack parameters of `readPixels` (no image height or image
    /// skips).
    pub(crate) fn pack(&self) -> PixelStore {
        let [alignment, row_length, skip_pixels, skip_rows] = self.pack;
        PixelStore {
            alignment,
            row_length,
            skip_pixels,
            skip_rows,
            ..PixelStore::TIGHT
        }
    }
}

impl Default for PixelStoreState {
    fn default() -> PixelStoreState {
        PixelStoreState {
            unpack: PixelStore {
                alignment: 4,
                ..PixelStore::TIGHT
            },
            flip_y: false,
            premultiply: false,
            colorspace: BROWSER_DEFAULT_WEBGL,
            pack: [4, 0, 0, 0],
        }
    }
}

/// The textures of a context.
#[derive(Debug)]
pub(crate) struct TextureUnits {
    pub(super) textures: HashMap<u32, TextureState>,
    /// The bindings of each unit, in the order of [`TARGETS`].
    pub(super) units: Vec<[Option<u32>; 4]>,
    /// `ACTIVE_TEXTURE - TEXTURE0`.
    pub(super) active: u32,
    pub(super) store: PixelStoreState,
}

impl TextureUnits {
    /// No textures and `units` empty units.
    pub(crate) fn new(units: u32) -> TextureUnits {
        TextureUnits {
            textures: HashMap::new(),
            units: vec![[None; 4]; units as usize],
            active: 0,
            store: PixelStoreState::default(),
        }
    }

    /// The texture bound to `target` of the active unit.
    pub(super) fn bound(&self, target: TextureTarget) -> Option<u32> {
        self.units
            .get(self.active as usize)
            .and_then(|unit| unit[target_index(target)])
    }
}

/// What a texture format is (OpenGL ES 3.0.6 Tables 3.13 and 3.14).
#[derive(Clone, Copy, Debug)]
pub(super) struct FormatInfo {
    /// Bytes per texel.
    pub(super) bytes: u32,
    /// The class of the values that a sampler reads (depth reads as
    /// float).
    pub(super) class: ValueClass,
    pub(super) color_renderable: bool,
    /// Filterable with `LINEAR` (and so `generateMipmap`).
    pub(super) filterable: bool,
    pub(super) depth: bool,
    pub(super) stencil: bool,
    /// The `(format, type)` pairs of uploads (OpenGL ES 3.0.6 Table 3.2).
    uploads: &'static [(u32, u32)],
}

/// The facts of a sized format.
#[allow(clippy::too_many_lines, reason = "one arm per format of the table")]
pub(super) fn format_info(format: SizedFormat) -> FormatInfo {
    use SizedFormat as S;
    use ValueClass::{Float, Int, Uint};
    // (bytes, class, color-renderable, filterable, uploads)
    let (bytes, class, renderable, filterable, uploads): (u32, _, _, _, &'static [(u32, u32)]) =
        match format {
            S::R8 => (1, Float, true, true, &[(RED, UNSIGNED_BYTE)]),
            S::R8Snorm => (1, Float, false, true, &[(RED, BYTE)]),
            S::R16f => (2, Float, false, true, &[(RED, HALF_FLOAT), (RED, FLOAT)]),
            S::R32f => (4, Float, false, false, &[(RED, FLOAT)]),
            S::R8ui => (1, Uint, true, false, &[(RED_INTEGER, UNSIGNED_BYTE)]),
            S::R8i => (1, Int, true, false, &[(RED_INTEGER, BYTE)]),
            S::R16ui => (2, Uint, true, false, &[(RED_INTEGER, UNSIGNED_SHORT)]),
            S::R16i => (2, Int, true, false, &[(RED_INTEGER, SHORT)]),
            S::R32ui => (4, Uint, true, false, &[(RED_INTEGER, UNSIGNED_INT)]),
            S::R32i => (4, Int, true, false, &[(RED_INTEGER, INT)]),
            S::Rg8 => (2, Float, true, true, &[(RG, UNSIGNED_BYTE)]),
            S::Rg8Snorm => (2, Float, false, true, &[(RG, BYTE)]),
            S::Rg16f => (4, Float, false, true, &[(RG, HALF_FLOAT), (RG, FLOAT)]),
            S::Rg32f => (8, Float, false, false, &[(RG, FLOAT)]),
            S::Rg8ui => (2, Uint, true, false, &[(RG_INTEGER, UNSIGNED_BYTE)]),
            S::Rg8i => (2, Int, true, false, &[(RG_INTEGER, BYTE)]),
            S::Rg16ui => (4, Uint, true, false, &[(RG_INTEGER, UNSIGNED_SHORT)]),
            S::Rg16i => (4, Int, true, false, &[(RG_INTEGER, SHORT)]),
            S::Rg32ui => (8, Uint, true, false, &[(RG_INTEGER, UNSIGNED_INT)]),
            S::Rg32i => (8, Int, true, false, &[(RG_INTEGER, INT)]),
            S::Rgb8 => (3, Float, true, true, &[(RGB, UNSIGNED_BYTE)]),
            S::Srgb8 => (3, Float, false, true, &[(RGB, UNSIGNED_BYTE)]),
            S::Rgb565 => (
                2,
                Float,
                true,
                true,
                &[(RGB, UNSIGNED_BYTE), (RGB, UNSIGNED_SHORT_5_6_5)],
            ),
            S::Rgb8Snorm => (3, Float, false, true, &[(RGB, BYTE)]),
            S::R11fG11fB10f => (
                4,
                Float,
                false,
                true,
                &[
                    (RGB, UNSIGNED_INT_10F_11F_11F_REV),
                    (RGB, HALF_FLOAT),
                    (RGB, FLOAT),
                ],
            ),
            S::Rgb9E5 => (
                4,
                Float,
                false,
                true,
                &[
                    (RGB, UNSIGNED_INT_5_9_9_9_REV),
                    (RGB, HALF_FLOAT),
                    (RGB, FLOAT),
                ],
            ),
            S::Rgb16f => (6, Float, false, true, &[(RGB, HALF_FLOAT), (RGB, FLOAT)]),
            S::Rgb32f => (12, Float, false, false, &[(RGB, FLOAT)]),
            S::Rgb8ui => (3, Uint, false, false, &[(RGB_INTEGER, UNSIGNED_BYTE)]),
            S::Rgb8i => (3, Int, false, false, &[(RGB_INTEGER, BYTE)]),
            S::Rgb16ui => (6, Uint, false, false, &[(RGB_INTEGER, UNSIGNED_SHORT)]),
            S::Rgb16i => (6, Int, false, false, &[(RGB_INTEGER, SHORT)]),
            S::Rgb32ui => (12, Uint, false, false, &[(RGB_INTEGER, UNSIGNED_INT)]),
            S::Rgb32i => (12, Int, false, false, &[(RGB_INTEGER, INT)]),
            S::Rgba8 | S::Srgb8Alpha8 => (4, Float, true, true, &[(RGBA, UNSIGNED_BYTE)]),
            S::Rgba8Snorm => (4, Float, false, true, &[(RGBA, BYTE)]),
            S::Rgb5A1 => (
                2,
                Float,
                true,
                true,
                &[
                    (RGBA, UNSIGNED_BYTE),
                    (RGBA, UNSIGNED_SHORT_5_5_5_1),
                    (RGBA, UNSIGNED_INT_2_10_10_10_REV),
                ],
            ),
            S::Rgba4 => (
                2,
                Float,
                true,
                true,
                &[(RGBA, UNSIGNED_BYTE), (RGBA, UNSIGNED_SHORT_4_4_4_4)],
            ),
            S::Rgb10A2 => (4, Float, true, true, &[(RGBA, UNSIGNED_INT_2_10_10_10_REV)]),
            S::Rgba16f => (8, Float, false, true, &[(RGBA, HALF_FLOAT), (RGBA, FLOAT)]),
            S::Rgba32f => (16, Float, false, false, &[(RGBA, FLOAT)]),
            S::Rgba8ui => (4, Uint, true, false, &[(RGBA_INTEGER, UNSIGNED_BYTE)]),
            S::Rgba8i => (4, Int, true, false, &[(RGBA_INTEGER, BYTE)]),
            S::Rgb10A2ui => (
                4,
                Uint,
                true,
                false,
                &[(RGBA_INTEGER, UNSIGNED_INT_2_10_10_10_REV)],
            ),
            S::Rgba16ui => (8, Uint, true, false, &[(RGBA_INTEGER, UNSIGNED_SHORT)]),
            S::Rgba16i => (8, Int, true, false, &[(RGBA_INTEGER, SHORT)]),
            S::Rgba32i => (16, Int, true, false, &[(RGBA_INTEGER, INT)]),
            S::Rgba32ui => (16, Uint, true, false, &[(RGBA_INTEGER, UNSIGNED_INT)]),
            S::DepthComponent16 => (
                2,
                Float,
                false,
                false,
                &[
                    (DEPTH_COMPONENT, UNSIGNED_SHORT),
                    (DEPTH_COMPONENT, UNSIGNED_INT),
                ],
            ),
            S::DepthComponent24 => (4, Float, false, false, &[(DEPTH_COMPONENT, UNSIGNED_INT)]),
            S::DepthComponent32f => (4, Float, false, false, &[(DEPTH_COMPONENT, FLOAT)]),
            S::Depth24Stencil8 => (
                4,
                Float,
                false,
                false,
                &[(DEPTH_STENCIL, UNSIGNED_INT_24_8)],
            ),
            S::Depth32fStencil8 => (
                8,
                Float,
                false,
                false,
                &[(DEPTH_STENCIL, FLOAT_32_UNSIGNED_INT_24_8_REV)],
            ),
        };
    let depth = matches!(
        format,
        S::DepthComponent16
            | S::DepthComponent24
            | S::DepthComponent32f
            | S::Depth24Stencil8
            | S::Depth32fStencil8
    );
    FormatInfo {
        bytes,
        class,
        color_renderable: renderable,
        filterable,
        depth,
        stencil: matches!(format, S::Depth24Stencil8 | S::Depth32fStencil8),
        uploads,
    }
}

/// The bytes of one pixel group of `format` and `type` (OpenGL ES 3.0.6
/// §3.7.2).
pub(super) fn group_size(format: u32, kind: u32) -> Option<u64> {
    let packed = match kind {
        UNSIGNED_SHORT_5_6_5 | UNSIGNED_SHORT_4_4_4_4 | UNSIGNED_SHORT_5_5_5_1 => Some(2),
        UNSIGNED_INT_2_10_10_10_REV
        | UNSIGNED_INT_10F_11F_11F_REV
        | UNSIGNED_INT_5_9_9_9_REV
        | UNSIGNED_INT_24_8 => Some(4),
        FLOAT_32_UNSIGNED_INT_24_8_REV => Some(8),
        _ => None,
    };
    let components = match format {
        RED | RED_INTEGER | DEPTH_COMPONENT => 1,
        RG | RG_INTEGER | DEPTH_STENCIL => 2,
        RGB | RGB_INTEGER => 3,
        RGBA | RGBA_INTEGER => 4,
        _ => return None,
    };
    if packed.is_some() {
        return packed;
    }
    let element = match kind {
        UNSIGNED_BYTE | BYTE => 1,
        UNSIGNED_SHORT | SHORT | HALF_FLOAT => 2,
        UNSIGNED_INT | INT | FLOAT => 4,
        _ => return None,
    };
    Some(components * element)
}

/// The bytes that an upload of `size` reads with the unpack parameters
/// `store` (OpenGL ES 3.0.6 §3.7.4; the same rule as the GPU process's).
pub(crate) fn transfer_size(group: u64, size: [u32; 3], store: &PixelStore) -> Option<u64> {
    let [width, height, depth] = size.map(u64::from);
    if width == 0 || height == 0 || depth == 0 {
        return Some(0);
    }
    let row = if store.row_length > 0 {
        u64::from(store.row_length)
    } else {
        width
    };
    let stride = row
        .checked_mul(group)?
        .checked_next_multiple_of(u64::from(store.alignment))?;
    let rows = if store.image_height > 0 {
        u64::from(store.image_height)
    } else {
        height
    };
    let image = stride.checked_mul(rows)?;
    let terms = [
        u64::from(store.skip_pixels).checked_mul(group)?,
        u64::from(store.skip_rows).checked_mul(stride)?,
        u64::from(store.skip_images).checked_mul(image)?,
        (depth - 1).checked_mul(image)?,
        (height - 1).checked_mul(stride)?,
        width.checked_mul(group)?,
    ];
    terms
        .iter()
        .try_fold(0u64, |total, &t| total.checked_add(t))
}

/// The typed array that an upload of `type` takes from an
/// `ArrayBufferView` (WebGL 2 §5.14.8, the table of `texImage2D`); the
/// names are those of the view's element type.
fn view_types(kind: u32) -> &'static [&'static str] {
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

/// The pixels of a `texSubImage3D` call (the bindings convert the
/// overloads).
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
    /// The RGBA pixels of an image source (a 2D canvas), already flipped
    /// and premultiplied or not by the unpack parameters, top row first.
    Image {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
}

/// What the checks of a `texSubImage3D` that do not need the pixels give.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UploadChecked {
    target: TextureTarget,
    level: u32,
    offset: [u32; 3],
    size: [u32; 3],
    group: u64,
    format: PixelFormat,
    kind: PixelType,
}

/// A `texSubImage3D` region: the level, the offset and the size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub(crate) level: i32,
    pub(crate) offset: [i32; 3],
    pub(crate) size: [i32; 3],
}

/// `floor(log2(max side)) + 1`: the most levels of a size.
fn max_levels(side: u32) -> u32 {
    32 - side.max(1).leading_zeros()
}

impl Context {
    /// A texture argument: `INVALID_OPERATION` for another context's, an
    /// invalidated or a deleted texture.
    fn texture_arg(&mut self, object: ObjectRef) -> Option<u32> {
        let id = self.own(object)?;
        if self
            .shadow
            .textures
            .textures
            .get(&id)
            .is_none_or(|t| t.deleted)
        {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(id)
    }

    /// The texture bound to `target` of the active unit: `INVALID_ENUM`
    /// for a target that is not one of the four, `INVALID_OPERATION` when
    /// none is bound.
    fn bound_texture(&mut self, target: u32) -> Option<(TextureTarget, u32)> {
        let Some(target) = TextureTarget::from_gl(target) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        let Some(id) = self.shadow.textures.bound(target) else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        Some((target, id))
    }

    /// `createTexture`.
    pub(crate) fn create_texture(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.textures.textures.len();
        let id = self.new_id(ObjectKind::Texture, live, MAX_TEXTURES)?;
        self.shadow
            .textures
            .textures
            .insert(id, TextureState::default());
        self.record(&Command::CreateTexture { texture: id });
        Some(id)
    }

    /// `isTexture`: a texture of this context that was bound once and is
    /// not deleted.
    pub(crate) fn is_texture(&mut self, texture: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        texture.is_some_and(|t| {
            t.context == self.shared.key
                && self
                    .shadow
                    .textures
                    .textures
                    .get(&t.id)
                    .is_some_and(|t| !t.deleted && t.target.is_some())
        })
    }

    /// `activeTexture`: a unit past `MAX_COMBINED_TEXTURE_IMAGE_UNITS` is
    /// `INVALID_ENUM`.
    pub(crate) fn active_texture(&mut self, texture: u32) {
        if !self.live() {
            return;
        }
        let unit = texture.wrapping_sub(TEXTURE0);
        if unit as usize >= self.shadow.textures.units.len() {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        self.shadow.textures.active = unit;
        self.record(&Command::ActiveTexture { unit });
    }

    /// `bindTexture` (WebGL 1 §5.14.8): a texture keeps the target of its
    /// first binding; another target is `INVALID_OPERATION`.
    pub(crate) fn bind_texture(&mut self, target: u32, texture: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(target) = TextureTarget::from_gl(target) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let id = match texture {
            None => None,
            Some(object) => {
                let id = self.texture_arg(object);
                let Some(state) = id.and_then(|id| self.shadow.textures.textures.get_mut(&id))
                else {
                    return;
                };
                if state.target.is_some_and(|t| t != target) {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                state.target = Some(target);
                id
            }
        };
        let active = self.shadow.textures.active as usize;
        if let Some(unit) = self.shadow.textures.units.get_mut(active) {
            unit[target_index(target)] = id;
        }
        self.record(&Command::BindTexture {
            target,
            texture: id,
        });
    }

    /// `deleteTexture`: unbinds it from every unit and from the bound
    /// framebuffers (OpenGL ES 3.0.6 §3.8.1 and §4.4.2.3) and gives its
    /// bytes back.
    pub(crate) fn delete_texture(&mut self, texture: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(texture) = texture else { return };
        let Some(id) = self.own(texture) else { return };
        let Some(state) = self.shadow.textures.textures.get_mut(&id) else {
            return;
        };
        if state.deleted {
            return;
        }
        state.deleted = true;
        let bytes = std::mem::take(&mut state.bytes);
        self.page.refund(&self.shared, bytes, bytes);
        for unit in &mut self.shadow.textures.units {
            for binding in unit.iter_mut() {
                if *binding == Some(id) {
                    *binding = None;
                }
            }
        }
        self.detach_from_bound_framebuffers(id);
        self.end_texture_if_free(id);
        self.record(&Command::DeleteTexture { texture: id });
    }

    /// Drops the state of a deleted texture that no framebuffer has.
    pub(super) fn end_texture_if_free(&mut self, id: u32) {
        if self
            .shadow
            .textures
            .textures
            .get(&id)
            .is_some_and(|t| t.deleted && t.attachments == 0)
        {
            self.shadow.textures.textures.remove(&id);
        }
    }

    /// `texStorage2D` (OpenGL ES 3.0.6 §3.8.4).
    pub(crate) fn tex_storage_2d(
        &mut self,
        target: u32,
        levels: i32,
        format: u32,
        width: i32,
        height: i32,
    ) {
        if !self.live() {
            return;
        }
        if !matches!(
            TextureTarget::from_gl(target),
            Some(TextureTarget::Texture2d | TextureTarget::CubeMap)
        ) {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        self.tex_storage(target, levels, format, [width, height, 1]);
    }

    /// `texStorage3D` (OpenGL ES 3.0.6 §3.8.4).
    pub(crate) fn tex_storage_3d(&mut self, target: u32, levels: i32, format: u32, size: [i32; 3]) {
        if !self.live() {
            return;
        }
        if !matches!(
            TextureTarget::from_gl(target),
            Some(TextureTarget::Texture3d | TextureTarget::Texture2dArray)
        ) {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        self.tex_storage(target, levels, format, size);
    }

    /// The checks of both `texStorage*` calls, in the order of OpenGL ES
    /// 3.0.6 §3.8.4: the bound texture, the sizes (`INVALID_VALUE`), the
    /// format (`INVALID_ENUM`), the levels and an immutable texture
    /// (`INVALID_OPERATION`); then the memory limits.
    fn tex_storage(&mut self, target: u32, levels: i32, format: u32, size: [i32; 3]) {
        let Some((target, id)) = self.bound_texture(target) else {
            return;
        };
        if levels < 1 || size.iter().any(|&s| s < 1) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let size = size.map(i32::cast_unsigned);
        let (max_side, max_depth) = match target {
            TextureTarget::Texture2d => (self.limits.count(MAX_TEXTURE_SIZE), 1),
            TextureTarget::CubeMap => (self.limits.count(MAX_CUBE_MAP_TEXTURE_SIZE), 1),
            TextureTarget::Texture3d => {
                let side = self.limits.count(MAX_3D_TEXTURE_SIZE);
                (side, side)
            }
            TextureTarget::Texture2dArray => (
                self.limits.count(MAX_TEXTURE_SIZE),
                self.limits.count(MAX_ARRAY_TEXTURE_LAYERS),
            ),
        };
        if size[0] > max_side
            || size[1] > max_side
            || size[2] > max_depth
            || (target == TextureTarget::CubeMap && size[0] != size[1])
        {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(format) = SizedFormat::from_gl(format) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let info = format_info(format);
        let largest = if target == TextureTarget::Texture3d {
            size[0].max(size[1]).max(size[2])
        } else {
            size[0].max(size[1])
        };
        let levels = levels.cast_unsigned();
        if levels > max_levels(largest)
            || (target == TextureTarget::Texture3d && info.depth)
            || self
                .shadow
                .textures
                .textures
                .get(&id)
                .is_some_and(|t| t.storage.is_some())
        {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let storage = Storage {
            format,
            levels,
            size,
        };
        let faces = if target == TextureTarget::CubeMap {
            6
        } else {
            1
        };
        let bytes: u64 = (0..levels)
            .map(|level| {
                let [w, h, d] = storage.level_size(target, level).map(u64::from);
                w * h * d * u64::from(info.bytes) * faces
            })
            .sum();
        if !self.page.charge(&self.shared, bytes, bytes) {
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        if let Some(state) = self.shadow.textures.textures.get_mut(&id) {
            state.storage = Some(storage);
            state.bytes = bytes;
        }
        self.record(&if target == TextureTarget::Texture3d
            || target == TextureTarget::Texture2dArray
        {
            Command::TexStorage3d {
                target,
                levels,
                format,
                size,
            }
        } else {
            Command::TexStorage2d {
                target,
                levels,
                format,
                width: size[0],
                height: size[1],
            }
        });
    }

    /// The checks of `texSubImage3D` that do not need the pixels, with
    /// their errors, in their order (an image source calls this before it
    /// reads and copies the source); `None` if one failed. `image` is true
    /// for an image source.
    pub(crate) fn tex_sub_image_3d_checks(
        &mut self,
        target: u32,
        region: Region,
        (format, kind): (u32, u32),
        image: bool,
    ) -> Option<UploadChecked> {
        if !self.live() {
            return None;
        }
        if !matches!(
            TextureTarget::from_gl(target),
            Some(TextureTarget::Texture3d | TextureTarget::Texture2dArray)
        ) {
            self.error(ErrorCode::InvalidEnum);
            return None;
        }
        let (target, id) = self.bound_texture(target)?;
        let (Some(pixel_format), Some(pixel_type)) =
            (PixelFormat::from_gl(format), PixelType::from_gl(kind))
        else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        // WebGL 2 §5 "No ArrayBufferView matching texture type
        // FLOAT_32_UNSIGNED_INT_24_8_REV": `INVALID_ENUM` for a view.
        if kind == FLOAT_32_UNSIGNED_INT_24_8_REV && !image {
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
        {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        let level = region.level.cast_unsigned();
        let Some(storage) = self
            .shadow
            .textures
            .textures
            .get(&id)
            .and_then(|t| t.storage)
        else {
            self.error(ErrorCode::InvalidOperation);
            return None;
        };
        // A level past the storage has no image (Chromium,
        // measured: `INVALID_OPERATION`).
        if level >= storage.levels {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let image_size = storage.level_size(target, level);
        let offset = region.offset.map(i32::cast_unsigned);
        let size = region.size.map(i32::cast_unsigned);
        if (0..3).any(|i| u64::from(offset[i]) + u64::from(size[i]) > u64::from(image_size[i])) {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        if !format_info(storage.format)
            .uploads
            .contains(&(format, kind))
        {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(UploadChecked {
            target,
            level,
            offset,
            size,
            group,
            format: pixel_format,
            kind: pixel_type,
        })
    }

    /// `texSubImage3D` from a view or an image (WebGL 2 §5.14.8, OpenGL ES
    /// 3.0.6 §3.8.5).
    pub(crate) fn tex_sub_image_3d(
        &mut self,
        target: u32,
        region: Region,
        format: u32,
        kind: u32,
        source: PixelSource<'_>,
    ) {
        let image = matches!(source, PixelSource::Image { .. });
        let Some(UploadChecked {
            target,
            level,
            offset,
            size,
            group,
            format: pixel_format,
            kind: pixel_type,
        }) = self.tex_sub_image_3d_checks(target, region, (format, kind), image)
        else {
            return;
        };
        let unpack = self.shadow.textures.store.unpack;
        let (pixels, store) = match source {
            // `null` and a `srcOffset` past the view: `INVALID_OPERATION`
            // (Chromium, measured: probe case `texture-calls`).
            PixelSource::Null | PixelSource::OutOfRange => {
                self.error(ErrorCode::InvalidOperation);
                return;
            }
            PixelSource::View { bytes, element } => {
                if !element.is_some_and(|e| view_types(kind).contains(&e)) {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                let Some(needed) = transfer_size(group, size, &unpack) else {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                let Some(bytes) = usize::try_from(needed).ok().and_then(|n| bytes.get(..n)) else {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                (bytes.to_vec(), unpack)
            }
            PixelSource::Image {
                width,
                height,
                rgba,
            } => {
                let pixels = match image_pixels(&unpack, (width, height), &rgba, size) {
                    Ok(pixels) => pixels,
                    Err(RegionError::Outside) => {
                        self.error(ErrorCode::InvalidOperation);
                        return;
                    }
                    Err(RegionError::TooLarge) => {
                        self.upload_too_large();
                        return;
                    }
                };
                let Some(converted) = convert_rgba8(&pixels, format, kind) else {
                    self.not_done("texSubImage3D (this format and type from an image)");
                    return;
                };
                (converted, PixelStore::TIGHT)
            }
        };
        if size.contains(&0) {
            return;
        }
        // The protocol's transfer area holds 64 MiB; the uploads in parts
        // of ADR 0060 section 2 are not done (as for `bufferData`).
        if pixels.len() as u64 > super::context::MAX_BUFFER_DATA {
            self.upload_too_large();
            return;
        }
        let Some(data) = self.inline_or_transfer(&pixels) else {
            return;
        };
        self.record(&Command::TexSubImage3d {
            target,
            level,
            offset,
            size,
            format: pixel_format,
            kind: pixel_type,
            store,
            pixels: data,
        });
    }

    /// `OUT_OF_MEMORY` for an upload over the transfer area.
    fn upload_too_large(&mut self) {
        if self.warned.insert("texSubImage3D size") {
            log::warn!("WebGL: texSubImage3D is over what swb uploads at once: OUT_OF_MEMORY");
        }
        self.error(ErrorCode::OutOfMemory);
    }

    /// `texParameteri` and `texParameterf` (OpenGL ES 3.0.6 §3.8.7, WebGL 2
    /// §5.14.8): a name that is not settable is `INVALID_ENUM`, a value
    /// outside its set `INVALID_ENUM` (a negative level `INVALID_VALUE`).
    pub(crate) fn tex_parameter(&mut self, target: u32, pname: u32, value: f64, float: bool) {
        if !self.live() {
            return;
        }
        let Some((target, id)) = self.bound_texture(target) else {
            return;
        };
        let Some(parameter) = TextureParameter::from_gl(pname) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        #[allow(
            clippy::cast_possible_truncation,
            reason = "OpenGL ES 3.0.6 §2.3.1: a float for an integer parameter is rounded; the cast saturates"
        )]
        let int = if float {
            value.round() as i32
        } else {
            value as i32
        };
        let Some(state) = self.shadow.textures.textures.get_mut(&id) else {
            return;
        };
        match int_index(parameter) {
            None => {
                // `TEXTURE_MIN_LOD` and `TEXTURE_MAX_LOD`.
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "a GLfloat argument or a GLint, as the call gives"
                )]
                let mut lod = value as f32;
                let i = usize::from(parameter == TextureParameter::MaxLod);
                // The protocol carries only a finite float. A NaN or an
                // infinity is recorded as its integer conversion (OpenGL ES
                // 3.0.6 §2.3.1 does not say what a state float does with
                // them); the shadow keeps the recorded value.
                let finite = float && lod.is_finite();
                if float && !finite {
                    lod = int as f32;
                }
                state.params.lod[i] = lod;
                self.record(&if finite {
                    Command::TexParameterFloat {
                        target,
                        parameter,
                        value: lod,
                    }
                } else {
                    Command::TexParameter {
                        target,
                        parameter,
                        value: int,
                    }
                });
            }
            Some(i) => {
                if !parameter.allows(int) {
                    let level = matches!(
                        parameter,
                        TextureParameter::BaseLevel | TextureParameter::MaxLevel
                    );
                    self.error(if level {
                        ErrorCode::InvalidValue
                    } else {
                        ErrorCode::InvalidEnum
                    });
                    return;
                }
                state.params.ints[i] = int;
                self.record(&Command::TexParameter {
                    target,
                    parameter,
                    value: int,
                });
            }
        }
    }

    /// `getTexParameter`: `null` with `INVALID_ENUM` for a bad target or
    /// name, with `INVALID_OPERATION` when no texture is bound.
    pub(crate) fn tex_parameter_value(&mut self, target: u32, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(target_kind) = TextureTarget::from_gl(target) else {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        };
        let parameter = TextureParameter::from_gl(pname);
        if parameter.is_none()
            && !matches!(pname, TEXTURE_IMMUTABLE_FORMAT | TEXTURE_IMMUTABLE_LEVELS)
        {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        let Some(state) = self
            .shadow
            .textures
            .bound(target_kind)
            .and_then(|id| self.shadow.textures.textures.get(&id))
        else {
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        };
        match parameter {
            Some(TextureParameter::MinLod) => Param::Float(f64::from(state.params.lod[0])),
            Some(TextureParameter::MaxLod) => Param::Float(f64::from(state.params.lod[1])),
            Some(p) => int_index(p)
                .and_then(|i| state.params.ints.get(i))
                .map_or(Param::Null, |&v| Param::Int(i64::from(v))),
            None if pname == TEXTURE_IMMUTABLE_FORMAT => Param::Bool(state.storage.is_some()),
            None => Param::Int(i64::from(state.storage.map_or(0, |s| s.levels))),
        }
    }

    /// `generateMipmap` (OpenGL ES 3.0.6 §3.8.10): the base level must
    /// exist and its format be color-renderable and filterable.
    pub(crate) fn generate_mipmap(&mut self, target: u32) {
        if !self.live() {
            return;
        }
        let Some((target, id)) = self.bound_texture(target) else {
            return;
        };
        let Some(state) = self.shadow.textures.textures.get(&id) else {
            return;
        };
        let (base, _) = state.params.levels();
        let ok = state.storage.is_some_and(|s| {
            let info = format_info(s.format);
            base < s.levels && info.color_renderable && info.filterable
        });
        if !ok {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.record(&Command::GenerateMipmap { target });
    }

    /// `pixelStorei` (WebGL 1 §5.14.3 and §6.10, OpenGL ES 3.0.6 §3.7.1):
    /// kept in the browser; the upload records carry the unpack values.
    pub(crate) fn pixel_store(&mut self, pname: u32, param: i32) {
        if !self.live() {
            return;
        }
        let store = &mut self.shadow.textures.store;
        let count = u32::try_from(param);
        match pname {
            PACK_ALIGNMENT | UNPACK_ALIGNMENT => {
                if !matches!(param, 1 | 2 | 4 | 8) {
                    self.error(ErrorCode::InvalidValue);
                    return;
                }
                let value = param.cast_unsigned();
                if pname == PACK_ALIGNMENT {
                    store.pack[0] = value;
                } else {
                    store.unpack.alignment = value;
                }
            }
            UNPACK_FLIP_Y_WEBGL => store.flip_y = param != 0,
            UNPACK_PREMULTIPLY_ALPHA_WEBGL => store.premultiply = param != 0,
            UNPACK_COLORSPACE_CONVERSION_WEBGL => {
                if !matches!(param.cast_unsigned(), 0 | BROWSER_DEFAULT_WEBGL) {
                    // Chromium, measured.
                    self.error(ErrorCode::InvalidValue);
                    return;
                }
                store.colorspace = param.cast_unsigned();
            }
            PACK_ROW_LENGTH | PACK_SKIP_ROWS | PACK_SKIP_PIXELS | UNPACK_ROW_LENGTH
            | UNPACK_SKIP_ROWS | UNPACK_SKIP_PIXELS | UNPACK_SKIP_IMAGES | UNPACK_IMAGE_HEIGHT => {
                let Ok(value) = count else {
                    self.error(ErrorCode::InvalidValue);
                    return;
                };
                match pname {
                    PACK_ROW_LENGTH => store.pack[1] = value,
                    PACK_SKIP_PIXELS => store.pack[2] = value,
                    PACK_SKIP_ROWS => store.pack[3] = value,
                    UNPACK_ROW_LENGTH => store.unpack.row_length = value,
                    UNPACK_SKIP_ROWS => store.unpack.skip_rows = value,
                    UNPACK_SKIP_PIXELS => store.unpack.skip_pixels = value,
                    UNPACK_SKIP_IMAGES => store.unpack.skip_images = value,
                    _ => store.unpack.image_height = value,
                }
            }
            _ => self.error(ErrorCode::InvalidEnum),
        }
    }

    /// The flip and premultiply flags of image uploads.
    pub(crate) fn unpack_flags(&self) -> (bool, bool) {
        let store = &self.shadow.textures.store;
        (store.flip_y, store.premultiply)
    }

    /// The `getParameter` answers of the texture state, `None` for another
    /// name.
    pub(super) fn texture_parameter(&self, pname: u32) -> Option<Param> {
        let t = &self.shadow.textures;
        let int = |v: u32| Some(Param::Int(i64::from(v)));
        let binding = |target: TextureTarget| {
            Some(
                t.bound(target)
                    .map_or(Param::Null, |id| Param::Object(ObjectKind::Texture, id)),
            )
        };
        match pname {
            0x84E0 => int(TEXTURE0 + t.active), // ACTIVE_TEXTURE
            0x8069 => binding(TextureTarget::Texture2d),
            0x8514 => binding(TextureTarget::CubeMap),
            0x806A => binding(TextureTarget::Texture3d),
            0x8C1D => binding(TextureTarget::Texture2dArray),
            PACK_ALIGNMENT => int(t.store.pack[0]),
            PACK_ROW_LENGTH => int(t.store.pack[1]),
            PACK_SKIP_PIXELS => int(t.store.pack[2]),
            PACK_SKIP_ROWS => int(t.store.pack[3]),
            UNPACK_ALIGNMENT => int(t.store.unpack.alignment),
            UNPACK_ROW_LENGTH => int(t.store.unpack.row_length),
            UNPACK_SKIP_ROWS => int(t.store.unpack.skip_rows),
            UNPACK_SKIP_PIXELS => int(t.store.unpack.skip_pixels),
            UNPACK_SKIP_IMAGES => int(t.store.unpack.skip_images),
            UNPACK_IMAGE_HEIGHT => int(t.store.unpack.image_height),
            UNPACK_FLIP_Y_WEBGL => Some(Param::Bool(t.store.flip_y)),
            UNPACK_PREMULTIPLY_ALPHA_WEBGL => Some(Param::Bool(t.store.premultiply)),
            UNPACK_COLORSPACE_CONVERSION_WEBGL => int(t.store.colorspace),
            _ => None,
        }
    }
}

/// Why [`image_pixels`] gives no pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegionError {
    /// The region does not fit in the image.
    Outside,
    /// The region is over what an upload takes at once.
    TooLarge,
}

/// The RGBA8 pixels of an upload region of `size` from an image of `image`
/// pixels with the unpack parameters (WebGL 2 §5.14.8: the row length,
/// image height and skips apply to image sources; slice `k` of the region
/// starts `image_height * k` rows lower). The region is checked against
/// the image before anything is allocated, and the allocation is the
/// region's bytes.
fn image_pixels(
    store: &PixelStore,
    image: (u32, u32),
    rgba: &[u8],
    size: [u32; 3],
) -> Result<Vec<u8>, RegionError> {
    let [w, h, d] = size.map(u64::from);
    let (iw, ih) = (u64::from(image.0), u64::from(image.1));
    let rows_per_image = if store.image_height > 0 {
        u64::from(store.image_height)
    } else {
        h
    };
    let x0 = u64::from(store.skip_pixels);
    let row_length = if store.row_length > 0 {
        u64::from(store.row_length)
    } else {
        iw
    };
    if x0 + w > row_length.min(iw) || iw * ih * 4 > rgba.len() as u64 {
        return Err(RegionError::Outside);
    }
    if w == 0 || h == 0 || d == 0 {
        return Ok(Vec::new());
    }
    // The last slice is the lowest: its rows must be in the image.
    let first = u64::from(store.skip_rows) + u64::from(store.skip_images) * rows_per_image;
    let last_top = (d - 1)
        .checked_mul(rows_per_image)
        .and_then(|n| n.checked_add(first))
        .ok_or(RegionError::Outside)?;
    if last_top.saturating_add(h) > ih {
        return Err(RegionError::Outside);
    }
    let total = w.saturating_mul(h).saturating_mul(d).saturating_mul(4);
    if total > super::context::MAX_BUFFER_DATA * 4 {
        return Err(RegionError::TooLarge);
    }
    let mut out = Vec::with_capacity(usize::try_from(total).map_err(|_| RegionError::TooLarge)?);
    for k in 0..d {
        let top = first + k * rows_per_image; // within the image: checked above
        for y in top..top + h {
            let start = usize::try_from((y * iw + x0) * 4).map_err(|_| RegionError::Outside)?;
            let end = start + usize::try_from(w * 4).map_err(|_| RegionError::Outside)?;
            out.extend_from_slice(rgba.get(start..end).ok_or(RegionError::Outside)?);
        }
    }
    Ok(out)
}

/// RGBA8 pixels converted to an upload of `format` and `type`; the
/// unsigned byte formats only (the other conversions of WebGL 2 §5.14.8
/// are not done).
fn convert_rgba8(pixels: &[u8], format: u32, kind: u32) -> Option<Vec<u8>> {
    if kind != UNSIGNED_BYTE {
        return None;
    }
    let take = match format {
        RGBA => 4,
        RGB => 3,
        RG => 2,
        RED => 1,
        _ => return None,
    };
    if take == 4 {
        return Some(pixels.to_vec());
    }
    Some(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| p[..take].iter().copied())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn regions_of_images() {
        let rgba: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
        let store = PixelStore {
            skip_pixels: 1,
            skip_rows: 2,
            ..PixelStore::TIGHT
        };
        let out = image_pixels(&store, (4, 4), &rgba, [2, 1, 1]).unwrap();
        assert_eq!(out, rgba[(2 * 4 + 1) * 4..(2 * 4 + 3) * 4]);
        let outside = Err(RegionError::Outside);
        assert_eq!(image_pixels(&store, (4, 4), &rgba, [4, 1, 1]), outside);
        let tight = &PixelStore::TIGHT;
        assert_eq!(image_pixels(tight, (4, 4), &rgba, [4, 4, 2]), outside);
        // A large region of a 1 x 1 image fails before any allocation.
        let one = [1, 2, 3, 4];
        let huge = [1 << 15, 1 << 15, 1 << 10];
        assert_eq!(image_pixels(tight, (1, 1), &one, huge), outside);
        assert_eq!(image_pixels(tight, (1, 1), &one, [1, 1, 1 << 30]), outside);
        let deep = PixelStore {
            skip_images: u32::MAX,
            image_height: u32::MAX,
            ..PixelStore::TIGHT
        };
        assert_eq!(image_pixels(&deep, (1, 1), &one, [1, 1, 2]), outside);
        // Overlapping slices are bounded.
        let overlap = PixelStore {
            image_height: 1,
            ..PixelStore::TIGHT
        };
        let big = vec![0; 4096 * 4096 * 4];
        assert_eq!(
            image_pixels(&overlap, (4096, 4096), &big, [4096, 2048, 2048]),
            Err(RegionError::TooLarge)
        );
        assert_eq!(
            convert_rgba8(&[1, 2, 3, 4], RGB, UNSIGNED_BYTE),
            Some(vec![1, 2, 3])
        );
        assert_eq!(convert_rgba8(&[1, 2, 3, 4], RGBA, FLOAT), None);
    }

    #[test]
    fn levels() {
        assert_eq!(max_levels(16), 5);
        assert_eq!(max_levels(2048), 12);
        assert_eq!(max_levels(1), 1);
        let s = Storage {
            format: SizedFormat::Rgba8,
            levels: 5,
            size: [16, 16, 23],
        };
        assert_eq!(s.level_size(TextureTarget::Texture2dArray, 4), [1, 1, 23]);
        assert_eq!(s.level_size(TextureTarget::Texture3d, 4), [1, 1, 1]);
    }
}
