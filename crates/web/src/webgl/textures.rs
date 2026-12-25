//! Textures of a context (WebGL 2 §5.14.8 and §6, OpenGL ES 3.0.6 §3.8):
//! the texture units, the objects with their target, their images (by
//! cube face and level, each with its internal format and size; made by
//! `texImage*`, `copyTexImage2D`, `texStorage*` and `generateMipmap`) and
//! parameters, the pixel store of `pixelStorei` (kept in the browser; each
//! upload record carries it), `generateMipmap`, `texParameter*`,
//! `getTexParameter`. The bytes of each image count against the page's
//! and the host's memory (ADR 0060 section 6). The uploads and copies are
//! in `uploads.rs`, the format tables in `formats.rs`.
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.14.8>,
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use std::collections::HashMap;

use swb_gpu_ipc::{Command, ErrorCode, PixelStore, TextureParameter, TextureTarget};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::formats::TexFormat;
pub(crate) use super::formats::transfer_size;
pub(super) use super::formats::{FormatInfo, format_info, group_size};
use super::limits::{
    MAX_3D_TEXTURE_SIZE, MAX_ARRAY_TEXTURE_LAYERS, MAX_CUBE_MAP_TEXTURE_SIZE, MAX_TEXTURE_SIZE,
};

/// The most textures of a context (ADR 0060 section 6).
pub(crate) const MAX_TEXTURES: usize = 65_536;

const TEXTURE0: u32 = 0x84C0;
const TEXTURE_IMMUTABLE_FORMAT: u32 = 0x912F;
const TEXTURE_IMMUTABLE_LEVELS: u32 = 0x82DF;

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

/// `floor(log2(max side)) + 1`: the most levels of a size.
pub(super) fn max_levels(side: u32) -> u32 {
    32 - side.max(1).leading_zeros()
}

/// The size of level `level` of a texture of `target` whose level 0 has
/// `size` (a 2D array keeps its layers).
pub(super) fn level_size(target: TextureTarget, size: [u32; 3], level: u32) -> [u32; 3] {
    let side = |v: u32| (v >> level.min(31)).max(1);
    let depth = if target == TextureTarget::Texture3d {
        side(size[2])
    } else {
        size[2]
    };
    [side(size[0]), side(size[1]), depth]
}

/// One image of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Image {
    pub(super) format: TexFormat,
    /// Width, height and depth (1 for the 2D targets).
    pub(super) size: [u32; 3],
}

impl Image {
    /// The bytes that the image costs in the driver.
    pub(super) fn bytes(&self) -> u64 {
        let [w, h, d] = self.size.map(u64::from);
        match self.format {
            TexFormat::Compressed(format) => format.image_size(self.size).unwrap_or(u64::MAX),
            format => w * h * d * u64::from(format.info().bytes),
        }
    }
}

/// The integer parameters of [`Params::ints`].
const MAG_FILTER: usize = 0;
const MIN_FILTER: usize = 1;
const COMPARE_MODE: usize = 7;

/// The parameters of a texture or a sampler (OpenGL ES 3.0.6 Tables 6.10
/// and 6.11, the defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Params {
    pub(super) ints: [i32; 9],
    /// `TEXTURE_MIN_LOD` and `TEXTURE_MAX_LOD` as the page gave them.
    pub(super) lod: [f32; 2],
    /// `TEXTURE_MAX_ANISOTROPY_EXT` (`EXT_texture_filter_anisotropic`).
    pub(super) anisotropy: f32,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            // MAG_FILTER LINEAR, MIN_FILTER NEAREST_MIPMAP_LINEAR, the
            // wraps REPEAT, BASE_LEVEL 0, MAX_LEVEL 1000, COMPARE_MODE
            // NONE, COMPARE_FUNC LEQUAL.
            ints: [0x2601, 0x2702, 0x2901, 0x2901, 0x2901, 0, 1000, 0, 0x0203],
            lod: [-1000.0, 1000.0],
            anisotropy: 1.0,
        }
    }
}

/// The place of an integer parameter in [`Params::ints`].
pub(super) fn int_index(parameter: TextureParameter) -> Option<usize> {
    Some(match parameter {
        TextureParameter::MagFilter => MAG_FILTER,
        TextureParameter::MinFilter => MIN_FILTER,
        TextureParameter::WrapS => 2,
        TextureParameter::WrapT => 3,
        TextureParameter::WrapR => 4,
        TextureParameter::BaseLevel => 5,
        TextureParameter::MaxLevel => 6,
        TextureParameter::CompareMode => COMPARE_MODE,
        TextureParameter::CompareFunc => 8,
        TextureParameter::MinLod | TextureParameter::MaxLod | TextureParameter::MaxAnisotropy => {
            return None;
        }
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

    /// `TEXTURE_MIN_FILTER`.
    pub(super) fn min_filter(&self) -> i32 {
        self.ints[MIN_FILTER]
    }

    /// `TEXTURE_COMPARE_MODE` is `COMPARE_REF_TO_TEXTURE`.
    pub(super) fn compares(&self) -> bool {
        self.ints[COMPARE_MODE] != 0
    }
}

/// A texture object.
#[derive(Debug, Default)]
pub(super) struct TextureState {
    /// The target of its first binding (WebGL 1 §5.14.8: fixed after).
    pub(super) target: Option<TextureTarget>,
    /// The levels of `texStorage*`: the texture is immutable.
    pub(super) immutable: Option<u32>,
    /// The images by cube face (0 for the other targets) and level.
    pub(super) images: HashMap<(u32, u32), Image>,
    pub(super) params: Params,
    /// `deleteTexture` was called; the state stays while a framebuffer
    /// that is not bound still has it attached (OpenGL ES 3.0.6 §4.4.2.3).
    pub(super) deleted: bool,
    /// The attachment points that have it.
    pub(super) attachments: u32,
    /// The bytes charged for its images.
    pub(super) bytes: u64,
}

impl TextureState {
    /// The image of `face` and `level`.
    pub(super) fn image(&self, face: u32, level: u32) -> Option<Image> {
        self.images.get(&(face, level)).copied()
    }

    /// The image of the base level (of the first face of a cube map).
    pub(super) fn base(&self) -> Option<Image> {
        self.image(0, self.levels().0)
    }

    /// `TEXTURE_BASE_LEVEL` and `TEXTURE_MAX_LEVEL` as the texture uses
    /// them: an immutable texture clamps the base level to its levels and
    /// the maximum level to the range from there to its last level
    /// (OpenGL ES 3.0.6 §3.8.13). The GPU process gives the driver these
    /// values (`swb_gpu`, `execute/levels.rs`): OpenGL 4.1 has no such
    /// clamp.
    pub(super) fn levels(&self) -> (u32, u32) {
        let (base, max) = self.params.levels();
        match self.immutable {
            Some(levels) => {
                let last = levels.saturating_sub(1);
                let base = base.min(last);
                (base, max.clamp(base, last))
            }
            None => (base, max),
        }
    }

    /// The levels that sampling reads with the minifying filter
    /// `min_filter` (the texture's, or a sampler's): `base..=last` with a
    /// mipmap filter, only the base level with `NEAREST` or `LINEAR`
    /// (OpenGL ES 3.0.6 §3.8.13; Chromium, measured, probe cases
    /// `feedback-filter` and `sampler-draws`). The last level is the
    /// storage's last, or for a mutable texture the last of a full chain
    /// from the base level's size, capped by `TEXTURE_MAX_LEVEL`.
    pub(super) fn sampled_levels(&self, min_filter: i32) -> (u32, u32) {
        let (base, max) = self.levels();
        if !matches!(min_filter, 0x2700..=0x2703) {
            return (base, base);
        }
        let last = match (self.immutable, self.base()) {
            (Some(levels), _) => levels.saturating_sub(1),
            (None, Some(image)) => {
                let [w, h, d] = image.size;
                let largest = if self.target == Some(TextureTarget::Texture3d) {
                    w.max(h).max(d)
                } else {
                    w.max(h)
                };
                base + max_levels(largest) - 1
            }
            (None, None) => base,
        };
        (base, max.min(last))
    }

    /// True if level `level` has an image at each face (six of a cube
    /// map, else one) with the size `size` and the format of `format`.
    fn level_is(&self, level: u32, size: [u32; 3], format: TexFormat) -> bool {
        let faces = if self.target == Some(TextureTarget::CubeMap) {
            6
        } else {
            1
        };
        (0..faces).all(|face| {
            self.image(face, level)
                .is_some_and(|image| image.size == size && image.format.same_as(format))
        })
    }

    /// True if the texture has a base image and, for a cube map, is cube
    /// complete: the six base images have one square size and one format
    /// (OpenGL ES 3.0.6 §3.8.13).
    pub(super) fn cube_complete(&self) -> bool {
        self.base().is_some_and(|base| {
            let cube = self.target == Some(TextureTarget::CubeMap);
            (!cube || base.size[0] == base.size[1])
                && self.level_is(self.levels().0, base.size, base.format)
        })
    }

    /// True if the texture is mipmap complete (OpenGL ES 3.0.6 §3.8.13):
    /// each level that a mipmap filter reads has images of the size of
    /// its place in the chain and of the format of the base level. An
    /// immutable texture is.
    pub(super) fn mipmap_complete(&self) -> bool {
        const NEAREST_MIPMAP_NEAREST: i32 = 0x2700;
        let (Some(base), Some(target)) = (self.base(), self.target) else {
            return false;
        };
        if self.immutable.is_some() {
            return true;
        }
        let (first, last) = self.sampled_levels(NEAREST_MIPMAP_NEAREST);
        (first..=last).all(|level| {
            self.level_is(
                level,
                level_size(target, base.size, level - first),
                base.format,
            )
        })
    }

    /// True if a framebuffer can use the image of the texture at `level`
    /// (OpenGL ES 3.0.6 §4.4.4.1): a cube map is cube complete; the level
    /// of a texture that is not immutable is one that a mipmap filter
    /// reads (from the base level to the last of the chain, capped by
    /// `TEXTURE_MAX_LEVEL`), and if it is not the base level, the texture
    /// is mipmap complete.
    pub(super) fn attachable(&self, level: u32) -> bool {
        const NEAREST_MIPMAP_NEAREST: i32 = 0x2700;
        if self.target == Some(TextureTarget::CubeMap) && !self.cube_complete() {
            return false;
        }
        if self.immutable.is_some() {
            return true;
        }
        let (base, last) = self.sampled_levels(NEAREST_MIPMAP_NEAREST);
        (base..=last).contains(&level) && (level == base || self.mipmap_complete())
    }

    /// True if a sampler with the minifying filter `min_filter` reads the
    /// images of the texture: it is cube complete, and mipmap complete if
    /// the filter reads mipmaps. Sampling another texture gives opaque
    /// black, and reads no image.
    pub(super) fn complete(&self, min_filter: i32) -> bool {
        self.cube_complete() && (!matches!(min_filter, 0x2700..=0x2703) || self.mipmap_complete())
    }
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

impl Context {
    /// A texture argument: `INVALID_OPERATION` for another context's, an
    /// invalidated or a deleted texture.
    fn texture_arg(&mut self, object: ObjectRef) -> Option<u32> {
        self.object_arg(
            object,
            |shadow, id| {
                shadow
                    .textures
                    .textures
                    .get(&id)
                    .is_some_and(|t| !t.deleted)
            },
            ErrorCode::InvalidOperation,
        )
    }

    /// The texture bound to `target` of the active unit: `INVALID_ENUM`
    /// for a target that is not one of the four, `INVALID_OPERATION` when
    /// none is bound.
    pub(super) fn bound_texture(&mut self, target: u32) -> Option<(TextureTarget, u32)> {
        let Some(target) = TextureTarget::from_gl(target) else {
            self.error(ErrorCode::InvalidEnum);
            return None;
        };
        self.bound_of(target).map(|id| (target, id))
    }

    /// The texture bound to `target` of the active unit;
    /// `INVALID_OPERATION` when none is bound.
    pub(super) fn bound_of(&mut self, target: TextureTarget) -> Option<u32> {
        let id = self.shadow.textures.bound(target);
        if id.is_none() {
            self.error(ErrorCode::InvalidOperation);
        }
        id
    }

    /// The largest side and depth of a level 0 image of `target`.
    pub(super) fn max_sides(&self, target: TextureTarget) -> (u32, u32) {
        match target {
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
        }
    }

    /// True if an image of `size` at `level` fits the limits of `target`
    /// (OpenGL ES 3.0.6 §3.8.3: each side at most the largest side shifted
    /// by the level; the layers of an array are not shifted).
    pub(super) fn image_fits(&self, target: TextureTarget, level: u32, size: [u32; 3]) -> bool {
        let (side, depth) = self.max_sides(target);
        if level >= max_levels(side) {
            return false;
        }
        let shifted = side >> level;
        let depth = if target == TextureTarget::Texture3d {
            depth >> level
        } else {
            depth
        };
        size[0] <= shifted && size[1] <= shifted && size[2] <= depth
    }

    /// Sets the image of `face` and `level` of texture `id` (`None` removes
    /// it); see [`Context::set_images`].
    pub(super) fn set_image(
        &mut self,
        id: u32,
        face: u32,
        level: u32,
        image: Option<Image>,
    ) -> bool {
        self.set_images(id, &[(face, level, image)])
    }

    /// Sets the images `(face, level, image)` of texture `id` (`None`
    /// removes one) as one step: charges the difference between the new
    /// bytes and the bytes of the images that they replace (a refund if it
    /// is negative), so that an image of the same size again costs nothing.
    /// False with `OUT_OF_MEMORY` (and nothing changed) when the limits do
    /// not allow the difference.
    pub(super) fn set_images(&mut self, id: u32, images: &[(u32, u32, Option<Image>)]) -> bool {
        let Some(state) = self.shadow.textures.textures.get(&id) else {
            return false;
        };
        let new: u64 = images.iter().map(|i| i.2.map_or(0, |i| i.bytes())).sum();
        let old: u64 = images
            .iter()
            .map(|&(face, level, _)| state.image(face, level).map_or(0, |i| i.bytes()))
            .sum();
        if new > old {
            if !self.page.charge(&self.shared, new - old, new - old) {
                self.error(ErrorCode::OutOfMemory);
                return false;
            }
        } else if old > new {
            self.page.refund(&self.shared, old - new, old - new);
        }
        let Some(state) = self.shadow.textures.textures.get_mut(&id) else {
            return false;
        };
        for &(face, level, image) in images {
            match image {
                Some(image) => state.images.insert((face, level), image),
                None => state.images.remove(&(face, level)),
            };
        }
        state.bytes = state.bytes + new - old;
        true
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
    /// framebuffers (OpenGL ES 3.0.6 §3.8.1 and §4.4.2.3). A framebuffer that
    /// is not bound keeps the image, as does the driver: the bytes go back
    /// when the state ends ([`Context::end_texture_if_free`]).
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
        for unit in &mut self.shadow.textures.units {
            for binding in unit.iter_mut() {
                if *binding == Some(id) {
                    *binding = None;
                }
            }
        }
        self.detach_from_bound_framebuffers(|a| a.texture() == Some(id));
        self.end_texture_if_free(id);
        self.record(&Command::DeleteTexture { texture: id });
    }

    /// Drops the state of a deleted texture that no framebuffer has and
    /// gives its bytes back.
    pub(super) fn end_texture_if_free(&mut self, id: u32) {
        let textures = &mut self.shadow.textures.textures;
        if textures
            .get(&id)
            .is_some_and(|t| t.deleted && t.attachments == 0)
            && let Some(state) = textures.remove(&id)
        {
            self.page.refund(&self.shared, state.bytes, state.bytes);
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
    /// (`INVALID_OPERATION`); then the memory limits. Every level (and
    /// face) gets its image; the old images go.
    fn tex_storage(&mut self, target: u32, levels: i32, format: u32, size: [i32; 3]) {
        let Some((target, id)) = self.bound_texture(target) else {
            return;
        };
        if levels < 1 || size.iter().any(|&s| s < 1) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let size = size.map(i32::cast_unsigned);
        if !self.image_fits(target, 0, size)
            || (target == TextureTarget::CubeMap && size[0] != size[1])
        {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(format) = self.sized_format(format) else {
            match self.compressed_format(format) {
                Some(compressed) => {
                    self.compressed_storage((target, id), levels.cast_unsigned(), compressed, size);
                }
                None => self.error(ErrorCode::InvalidEnum),
            }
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
                .is_some_and(|t| t.immutable.is_some())
        {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let faces = if target == TextureTarget::CubeMap {
            6
        } else {
            1
        };
        let images: Vec<((u32, u32), Image)> = (0..levels)
            .flat_map(|level| {
                let image = Image {
                    format: TexFormat::Sized(format),
                    size: level_size(target, size, level),
                };
                (0..faces).map(move |face| ((face, level), image))
            })
            .collect();
        let bytes: u64 = images.iter().map(|(_, i)| i.bytes()).sum();
        if !self.page.charge(&self.shared, bytes, bytes) {
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        if let Some(state) = self.shadow.textures.textures.get_mut(&id) {
            let old = std::mem::replace(&mut state.bytes, bytes);
            self.page.refund(&self.shared, old, old);
            state.images = images.into_iter().collect();
            state.immutable = Some(levels);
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

    /// `texParameteri` and `texParameterf` (OpenGL ES 3.0.6 §3.8.7, WebGL 2
    /// §5.14.8), in Chromium's order (probe case `sampler-calls`): the
    /// target (`INVALID_ENUM`), the bound texture (`INVALID_OPERATION`), the
    /// name (`INVALID_ENUM`), the value (`INVALID_ENUM`; a negative level
    /// `INVALID_VALUE`).
    pub(crate) fn tex_parameter(&mut self, target: u32, pname: u32, value: f64, float: bool) {
        if !self.live() {
            return;
        }
        let Some((target, id)) = self.bound_texture(target) else {
            return;
        };
        let Some(parameter) = self.texture_parameter_name(pname) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Some(params) = self
            .shadow
            .textures
            .textures
            .get(&id)
            .map(|state| state.params)
        else {
            return;
        };
        let Some((params, command)) = self.parameter_value(params, parameter, value, float) else {
            return;
        };
        if let Some(state) = self.shadow.textures.textures.get_mut(&id) {
            state.params = params;
        }
        self.record(&match command {
            ParameterValue::Int(value) => Command::TexParameter {
                target,
                parameter,
                value,
            },
            ParameterValue::Float(value) => Command::TexParameterFloat {
                target,
                parameter,
                value,
            },
        });
    }

    /// The new parameters after setting `parameter` to `value` and the
    /// value of the record (shared by textures and samplers); `None` with
    /// the error for a value outside the parameter's set.
    pub(super) fn parameter_value(
        &mut self,
        mut params: Params,
        parameter: TextureParameter,
        value: f64,
        float: bool,
    ) -> Option<(Params, ParameterValue)> {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "OpenGL ES 3.0.6 §2.3.1: a float for an integer parameter is rounded; the cast saturates"
        )]
        let int = if float {
            value.round() as i32
        } else {
            value as i32
        };
        if parameter == TextureParameter::MaxAnisotropy {
            // `EXT_texture_filter_anisotropic`: a value under 1 is
            // `INVALID_VALUE`, and so is one over the maximum (Chromium,
            // measured: probe case `ext-float`; the extension lets a
            // driver clamp it).
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a GLfloat argument or a GLint, as the call gives"
            )]
            let value = if float { value as f32 } else { int as f32 };
            if !(value >= 1.0 && value <= self.limits.max_anisotropy) {
                self.error(ErrorCode::InvalidValue);
                return None;
            }
            params.anisotropy = value;
            return Some((params, ParameterValue::Float(value)));
        }
        let Some(i) = int_index(parameter) else {
            // `TEXTURE_MIN_LOD` and `TEXTURE_MAX_LOD`: kept as given
            // (Chromium answers a NaN and an infinity, measured). The
            // protocol carries a finite float, so a NaN goes to the driver
            // as 0 and an infinity as the largest float.
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a GLfloat argument or a GLint, as the call gives"
            )]
            let lod = if float { value as f32 } else { int as f32 };
            params.lod[usize::from(parameter == TextureParameter::MaxLod)] = lod;
            let sent = if lod.is_nan() {
                0.0
            } else {
                lod.clamp(f32::MIN, f32::MAX)
            };
            return Some((params, ParameterValue::Float(sent)));
        };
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
            return None;
        }
        params.ints[i] = int;
        Some((params, ParameterValue::Int(int)))
    }

    /// `getTexParameter` (WebGL 2 §5.14.8): `null` with `INVALID_ENUM` for
    /// a bad target, with `INVALID_OPERATION` when no texture is bound, with
    /// `INVALID_ENUM` for a bad name (Chromium's order, measured).
    pub(crate) fn tex_parameter_value(&mut self, target: u32, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some((_, id)) = self.bound_texture(target) else {
            return Param::Null;
        };
        let parameter = self.texture_parameter_name(pname);
        if parameter.is_none()
            && !matches!(pname, TEXTURE_IMMUTABLE_FORMAT | TEXTURE_IMMUTABLE_LEVELS)
        {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        let Some(state) = self.shadow.textures.textures.get(&id) else {
            return Param::Null;
        };
        match parameter {
            Some(p) => params_value(&state.params, p),
            None if pname == TEXTURE_IMMUTABLE_FORMAT => Param::Bool(state.immutable.is_some()),
            None => Param::Int(i64::from(state.immutable.unwrap_or(0))),
        }
    }

    /// `generateMipmap` (OpenGL ES 3.0.6 §3.8.10, Chromium's answers of
    /// probe case `tex-image-calls`): the base level must exist and have
    /// a width and a height (Chromium, measured in both versions, probe
    /// case `mip-level-ranges`: a base level with a width or a height of 0
    /// is `INVALID_OPERATION`; a depth of 0 is not), its format be unsized or
    /// color-renderable and filterable, a cube map must be cube complete;
    /// the levels after the base get their images.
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
        let (base, max) = state.levels();
        let faces = if target == TextureTarget::CubeMap {
            6
        } else {
            1
        };
        let images: Vec<Option<Image>> = (0..faces).map(|f| state.image(f, base)).collect();
        let first = images
            .first()
            .copied()
            .flatten()
            .filter(|first| first.size[0] != 0 && first.size[1] != 0);
        let ok = first.is_some_and(|first| {
            // A floating-point image of WebGL 1 needs a filterable
            // format only (Chromium, measured: probe case `webgl1-float`).
            let info = self.texture_info(first.format);
            let mippable = match first.format {
                TexFormat::Unsized(..) if first.format.unsized_float().is_some() => info.filterable,
                TexFormat::Unsized(..) => true,
                _ => info.color_renderable && info.filterable,
            };
            let cube_complete = images
                .iter()
                .all(|i| i.is_some_and(|i| i.size == first.size && i.format.same_as(first.format)))
                && (faces == 1 || first.size[0] == first.size[1]);
            mippable && cube_complete
        });
        let Some(first) = first.filter(|first| ok && !self.webgl1_has_no_mipmaps(first)) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        // A mutable texture gets the images of the chain.
        if state.immutable.is_none() {
            let largest = if target == TextureTarget::Texture3d {
                first.size.iter().copied().max().unwrap_or(1)
            } else {
                first.size[0].max(first.size[1])
            };
            let last = max.min(base + max_levels(largest) - 1);
            let mut chain = Vec::new();
            for level in base + 1..=last {
                let image = Image {
                    format: first.format,
                    size: level_size(target, first.size, level - base),
                };
                chain.extend((0..faces).map(|face| (face, level, Some(image))));
            }
            // The whole chain is charged at once: nothing is kept when the
            // charge fails.
            if !self.set_images(id, &chain) {
                return;
            }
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

    /// Whether `UNPACK_COLORSPACE_CONVERSION_WEBGL` has its default value (and not `NONE`).
    pub(crate) fn unpack_converts_colors(&self) -> bool {
        self.shadow.textures.store.colorspace != 0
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
            0x8919 => Some(self.sampler_binding()), // SAMPLER_BINDING
            _ => None,
        }
    }
}

/// The value of a record of `texParameter*` or `samplerParameter*`.
#[derive(Clone, Copy, Debug)]
pub(super) enum ParameterValue {
    Int(i32),
    Float(f32),
}

/// The `getTexParameter` and `getSamplerParameter` answer of `parameter`:
/// an enum or level as a number, a level of detail as a float.
pub(super) fn params_value(params: &Params, parameter: TextureParameter) -> Param {
    match parameter {
        TextureParameter::MinLod => Param::Float(f64::from(params.lod[0])),
        TextureParameter::MaxLod => Param::Float(f64::from(params.lod[1])),
        TextureParameter::MaxAnisotropy => Param::Float(f64::from(params.anisotropy)),
        p => int_index(p)
            .and_then(|i| params.ints.get(i))
            .map_or(Param::Null, |&v| Param::Int(i64::from(v))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(max_levels(16), 5);
        assert_eq!(max_levels(2048), 12);
        assert_eq!(max_levels(1), 1);
        assert_eq!(
            level_size(TextureTarget::Texture2dArray, [16, 16, 23], 4),
            [1, 1, 23]
        );
        assert_eq!(
            level_size(TextureTarget::Texture3d, [16, 16, 23], 4),
            [1, 1, 1]
        );
    }

    #[test]
    fn sampled_levels_follow_the_filter() {
        let mut t = TextureState {
            target: Some(TextureTarget::Texture2d),
            ..TextureState::default()
        };
        let image = Image {
            format: TexFormat::Sized(swb_gpu_ipc::SizedFormat::Rgba8),
            size: [4, 4, 1],
        };
        t.images.insert((0, 0), image);
        // NEAREST_MIPMAP_NEAREST: a full chain of 3 levels from 4 x 4.
        assert_eq!(t.sampled_levels(0x2700), (0, 2));
        assert_eq!(t.sampled_levels(0x2601), (0, 0));
        t.params.ints[6] = 1;
        assert_eq!(t.sampled_levels(0x2700), (0, 1));
        t.immutable = Some(1);
        assert_eq!(t.sampled_levels(0x2700), (0, 0));
    }

    /// A texture of `target` with images of an 8 x 8 chain at `levels` of
    /// each of `faces`.
    fn chain(target: TextureTarget, faces: u32, levels: &[u32]) -> TextureState {
        let mut t = TextureState {
            target: Some(target),
            ..TextureState::default()
        };
        for face in 0..faces {
            for &level in levels {
                let image = Image {
                    format: TexFormat::Sized(swb_gpu_ipc::SizedFormat::Rgba8),
                    size: [8 >> level, 8 >> level, 1],
                };
                t.images.insert((face, level), image);
            }
        }
        t
    }

    /// The levels of 0 to 3 that a framebuffer can use, with the base
    /// level `base` and the maximum level `max`.
    fn attachable(t: &mut TextureState, base: i32, max: i32) -> [bool; 4] {
        t.params.ints[5] = base;
        t.params.ints[6] = max;
        [0, 1, 2, 3].map(|level| t.attachable(level))
    }

    #[test]
    fn a_mutable_texture_attaches_the_levels_of_its_range() {
        // Chrome's answers of probe case `mip-level-ranges`, but for a
        // maximum level below the base level.
        let mut full = chain(TextureTarget::Texture2d, 1, &[0, 1, 2, 3]);
        assert!(full.mipmap_complete());
        assert_eq!(attachable(&mut full, 0, 0), [true, false, false, false]);
        assert_eq!(attachable(&mut full, 0, 1), [true, true, false, false]);
        assert_eq!(attachable(&mut full, 1, 2), [false, true, true, false]);
        assert_eq!(attachable(&mut full, 0, 1000), [true; 4]);
        assert_eq!(attachable(&mut full, 3, 1000), [false, false, false, true]);
        assert_eq!(attachable(&mut full, 4, 1000), [false; 4]);
        assert_eq!(attachable(&mut full, 1, 0), [false; 4]);
        // Without the last levels the texture is mipmap complete only in
        // a range that ends before them.
        let mut part = chain(TextureTarget::Texture2d, 1, &[0, 1]);
        assert!(!part.mipmap_complete());
        assert_eq!(attachable(&mut part, 0, 1000), [true, false, false, false]);
        assert_eq!(attachable(&mut part, 0, 1), [true, true, false, false]);
        assert!(part.mipmap_complete());
        assert!(part.complete(0x2700));
    }

    #[test]
    fn an_immutable_texture_attaches_every_level() {
        let mut t = chain(TextureTarget::Texture2d, 1, &[0, 1, 2, 3]);
        t.immutable = Some(4);
        assert_eq!(attachable(&mut t, 1, 0), [true; 4]);
        assert_eq!(attachable(&mut t, 9, 9), [true; 4]);
        assert!(t.mipmap_complete());
    }

    #[test]
    fn a_cube_map_with_a_missing_face_is_not_complete() {
        let mut cube = chain(TextureTarget::CubeMap, 6, &[0]);
        assert!(cube.cube_complete());
        assert!(cube.attachable(0));
        assert!(cube.complete(0x2601));
        // A mipmap filter needs the other levels too.
        assert!(!cube.complete(0x2700));
        cube.images.remove(&(3, 0));
        assert!(!cube.cube_complete());
        assert!(!cube.attachable(0));
        assert!(!cube.complete(0x2601));
        // A face of another size.
        let mut odd = chain(TextureTarget::CubeMap, 6, &[0]);
        if let Some(image) = odd.images.get_mut(&(5, 0)) {
            image.size = [4, 4, 1];
        }
        assert!(!odd.cube_complete());
    }
}
