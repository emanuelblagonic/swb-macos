//! The WebGL extensions of a context (ADR 0181 section 2): which of them
//! a context offers, which the page enabled with `getExtension`, and what
//! an enabled one changes: formats that become color-renderable or
//! filterable, enums that become valid (formats, texture parameters,
//! capabilities, `getParameter` names), the pairs of `readPixels`, and
//! the calls of `WEBGL_lose_context` and `WEBGL_debug_shaders`.
//!
//! An extension is off until `getExtension` returns its object (WebGL 1
//! §5.14.14); before that, its enums are `INVALID_ENUM` as for a context
//! that does not have it. The GPU process names the extensions that the
//! driver can serve (`Ready`); four are the browser's own. The rules that
//! the extension specifications leave open are Chromium's, measured: probe
//! cases `extension-list`, `ext-float` and `ext-misc` of
//! tools/probes/webgl-design.json.
//!
//! <https://registry.khronos.org/webgl/extensions/>

use swb_gpu_ipc::{
    Capability, CompressedFormat, ErrorCode, Extension, ExtensionSet, InternalFormat,
    RenderbufferFormat, SizedFormat, TextureParameter,
};

use super::context::{Context, ObjectRef, Param};
use super::formats::{
    BYTE, FLOAT, FormatInfo, HALF_FLOAT, INT, Kind, RED, RED_INTEGER, RG, RG_INTEGER, RGB, RGBA,
    RGBA_INTEGER, SHORT, UNSIGNED_BYTE, UNSIGNED_INT, UNSIGNED_INT_2_10_10_10_REV,
    UNSIGNED_INT_10F_11F_11F_REV, UNSIGNED_SHORT, UNSIGNED_SHORT_4_4_4_4, UNSIGNED_SHORT_5_5_5_1,
    UNSIGNED_SHORT_5_6_5,
};
use super::page::ContextShared;

/// `MAX_TEXTURE_MAX_ANISOTROPY_EXT`.
const MAX_TEXTURE_MAX_ANISOTROPY: u32 = 0x84FF;
/// `UNMASKED_VENDOR_WEBGL` and `UNMASKED_RENDERER_WEBGL`.
const UNMASKED_VENDOR: u32 = 0x9245;
const UNMASKED_RENDERER: u32 = 0x9246;
/// `COMPRESSED_TEXTURE_FORMATS`.
const COMPRESSED_TEXTURE_FORMATS: u32 = 0x86A3;
/// `IMPLEMENTATION_COLOR_READ_TYPE` and `_FORMAT`.
const IMPLEMENTATION_COLOR_READ_TYPE: u32 = 0x8B9A;
const IMPLEMENTATION_COLOR_READ_FORMAT: u32 = 0x8B9B;
/// `COMPLETION_STATUS_KHR`.
pub(super) const COMPLETION_STATUS: u32 = 0x91B1;

/// The extensions that only a WebGL 1 context names: a WebGL 2 context
/// has what they add without an extension.
const WEBGL1_ONLY: [Extension; 4] = [
    Extension::TextureFloat,
    Extension::TextureHalfFloat,
    Extension::TextureHalfFloatLinear,
    Extension::WebglColorBufferFloat,
];

/// The extensions that only a WebGL 2 context names.
const WEBGL2_ONLY: [Extension; 2] = [Extension::ColorBufferFloat, Extension::TextureNorm16];

/// The extensions that a context of WebGL `version` (1 or 2) offers on a
/// driver that serves `driver`. The browser's own extensions are always
/// there. A WebGL 1 context names the floating-point textures of the
/// driver (which every driver of swb has: OpenGL ES 3.0 or OpenGL 4.1) as
/// extensions, and `WEBGL_color_buffer_float` where the driver renders to
/// 32-bit floats.
pub(super) fn offered(driver: ExtensionSet, version: u8) -> ExtensionSet {
    let mut set = ExtensionSet::EMPTY;
    for &extension in Extension::ALL {
        let named = if version == 1 {
            !WEBGL2_ONLY.contains(&extension)
        } else {
            !WEBGL1_ONLY.contains(&extension)
        };
        let has = match extension {
            Extension::TextureFloat
            | Extension::TextureHalfFloat
            | Extension::TextureHalfFloatLinear => true,
            Extension::WebglColorBufferFloat => driver.has(Extension::ColorBufferFloat),
            e => !e.needs_driver() || driver.has(e),
        };
        if named && has {
            set.insert(extension);
        }
    }
    set
}

/// How far a loss by `WEBGL_lose_context` is (`ContextShared::manual`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ManualLoss {
    /// The context was not lost by `loseContext`.
    #[default]
    No,
    /// `loseContext` ran; `webglcontextlost` did not fire yet.
    Pending,
    /// The page canceled `webglcontextlost`: `restoreContext` may restore.
    Canceled,
    /// The page did not cancel the event: the context stays lost.
    Kept,
    /// `restoreContext` queued the restore.
    Restoring,
}

impl ContextShared {
    /// `webglcontextlost` fired and the page canceled it or not. True for
    /// a loss by `loseContext`, which only `restoreContext` undoes
    /// (Chromium, measured: probe case `ext-misc`).
    pub(crate) fn manual_loss_event(&self, canceled: bool) -> bool {
        if self.manual.get() != ManualLoss::Pending {
            return self.manual.get() != ManualLoss::No;
        }
        self.manual.set(if canceled {
            ManualLoss::Canceled
        } else {
            ManualLoss::Kept
        });
        true
    }
}

/// The `format` and `type` pairs that `readPixels` takes from a read
/// buffer with the facts `info` whose sized format is `sized`, the
/// implementation's own pair first (`IMPLEMENTATION_COLOR_READ_FORMAT` and
/// `_TYPE`). OpenGL ES 3.0.6 §4.3.2 fixes `RGBA` with `UNSIGNED_BYTE` for
/// normalized formats (and `UNSIGNED_INT_2_10_10_10_REV` for `RGB10_A2`),
/// `RGBA_INTEGER` with `INT` or `UNSIGNED_INT` for integer formats,
/// `EXT_color_buffer_float` `RGBA` with `FLOAT` for floating-point
/// formats, `EXT_texture_norm16` `RGBA` with `UNSIGNED_SHORT`. The own
/// pair is the format's own components and type (Chromium, measured:
/// probe cases `ext-float` and `read-formats`); the driver of macOS takes
/// every pair of the right class. `None` for a depth format.
pub(super) fn read_pairs(info: &FormatInfo, sized: Option<SizedFormat>) -> Option<Vec<(u32, u32)>> {
    use SizedFormat as S;
    let base = match info.components.count_ones() {
        1 => RED,
        2 => RG,
        3 => RGB,
        _ => RGBA,
    };
    match info.kind {
        Kind::Float => {
            let own = match sized {
                Some(S::R11fG11fB10f) => (RGB, UNSIGNED_INT_10F_11F_11F_REV),
                _ if info.bits[0] == 16 => (base, HALF_FLOAT),
                _ => (base, FLOAT),
            };
            Some(vec![own, (RGBA, FLOAT)])
        }
        Kind::Unorm | Kind::Snorm if info.bits[0] == 16 => Some(vec![
            (base, UNSIGNED_SHORT),
            (RGBA, UNSIGNED_SHORT),
            (RGBA, UNSIGNED_BYTE),
        ]),
        Kind::Unorm | Kind::Snorm => {
            let own = match sized {
                Some(S::Rgb10A2) => (RGBA, UNSIGNED_INT_2_10_10_10_REV),
                Some(S::R8) => (RED, UNSIGNED_BYTE),
                Some(S::Rg8) => (RG, UNSIGNED_BYTE),
                Some(S::Rgb565) => (RGB, UNSIGNED_SHORT_5_6_5),
                Some(S::Rgba4) => (RGBA, UNSIGNED_SHORT_4_4_4_4),
                Some(S::Rgb5A1) => (RGBA, UNSIGNED_SHORT_5_5_5_1),
                _ => (RGBA, UNSIGNED_BYTE),
            };
            Some(with_own(own, (RGBA, UNSIGNED_BYTE)))
        }
        Kind::Int | Kind::Uint => Some(integer_pairs(info, sized)),
        Kind::Depth => None,
    }
}

/// `own` and then `fixed`, once if they are the same pair.
fn with_own(own: (u32, u32), fixed: (u32, u32)) -> Vec<(u32, u32)> {
    if own == fixed {
        vec![fixed]
    } else {
        vec![own, fixed]
    }
}

/// [`read_pairs`] of an integer format: its components with its type,
/// then the pair of OpenGL ES.
fn integer_pairs(info: &FormatInfo, sized: Option<SizedFormat>) -> Vec<(u32, u32)> {
    let signed = info.kind == Kind::Int;
    let format = match info.components.count_ones() {
        1 => RED_INTEGER,
        2 => RG_INTEGER,
        _ => RGBA_INTEGER,
    };
    let kind = match (info.bits[0], signed) {
        _ if sized == Some(SizedFormat::Rgb10A2ui) => UNSIGNED_INT_2_10_10_10_REV,
        (8, true) => BYTE,
        (8, false) => UNSIGNED_BYTE,
        (16, true) => SHORT,
        (16, false) => UNSIGNED_SHORT,
        (_, true) => INT,
        (_, false) => UNSIGNED_INT,
    };
    let fixed = (RGBA_INTEGER, if signed { INT } else { UNSIGNED_INT });
    with_own((format, kind), fixed)
}

impl Context {
    /// The WebGL version of the context (1 or 2). The WebGL 1 context
    /// sets it; this code only asks.
    #[allow(
        clippy::unused_self,
        reason = "the WebGL 1 context will keep the version in the context"
    )]
    pub(super) fn webgl_version(&self) -> u8 {
        2
    }

    /// The extensions that the context offers.
    pub(super) fn offered_extensions(&self) -> ExtensionSet {
        offered(self.limits.extensions, self.webgl_version())
    }

    /// `getSupportedExtensions`: the names, sorted; `None` when the
    /// context is lost.
    pub(crate) fn supported_extensions(&mut self) -> Option<Vec<&'static str>> {
        if !self.live() {
            return None;
        }
        let mut names: Vec<&'static str> = self
            .offered_extensions()
            .iter()
            .map(Extension::name)
            .collect();
        names.sort_unstable();
        Some(names)
    }

    /// `getExtension(name)`: enables the extension and names it; `None`
    /// for a lost context and a name that the context does not offer. The
    /// name matches without regard to ASCII case (WebGL 1 §5.14.14).
    /// `EXT_color_buffer_float` enables `EXT_float_blend` with it
    /// (Chromium, measured: a blended draw to `RGBA32F` works with it
    /// alone).
    pub(crate) fn enable_extension(&mut self, name: &str) -> Option<Extension> {
        if !self.live() {
            return None;
        }
        let offered = self.offered_extensions();
        let extension = Extension::from_name(name).filter(|&e| offered.has(e))?;
        self.extensions.insert(extension);
        if extension == Extension::ColorBufferFloat && offered.has(Extension::FloatBlend) {
            self.extensions.insert(Extension::FloatBlend);
        }
        Some(extension)
    }

    /// True if one of `extensions` is enabled, or if the list is empty.
    fn any_enabled(&self, extensions: &[Extension]) -> bool {
        extensions.is_empty() || extensions.iter().any(|&e| self.extensions.has(e))
    }

    /// The sized format `value`, if the context has it: the formats of
    /// `EXT_texture_norm16` only with the extension. (Chromium's
    /// `texStorage2D` takes them without it, measured; swb follows the
    /// extension's specification.)
    pub(super) fn sized_format(&self, value: u32) -> Option<SizedFormat> {
        SizedFormat::from_gl(value).filter(|f| f.extension().is_none_or(|e| self.extensions.has(e)))
    }

    /// The internal format `value` of `texImage*`, as
    /// [`Context::sized_format`].
    pub(super) fn internal_format(&self, value: u32) -> Option<InternalFormat> {
        InternalFormat::from_gl(value).filter(|f| match f {
            InternalFormat::Sized(sized) => {
                sized.extension().is_none_or(|e| self.extensions.has(e))
            }
            InternalFormat::Unsized(_) => true,
        })
    }

    /// The renderbuffer format `value`, if the context has it: the
    /// floating-point and 16-bit formats only with an extension that
    /// makes them color-renderable.
    pub(super) fn renderbuffer_format(&self, value: u32) -> Option<RenderbufferFormat> {
        RenderbufferFormat::from_gl(value).filter(|f| self.any_enabled(f.extensions()))
    }

    /// The compressed format `value`, if its extension is enabled.
    pub(super) fn compressed_format(&self, value: u32) -> Option<CompressedFormat> {
        CompressedFormat::from_gl(value).filter(|f| self.extensions.has(f.extension()))
    }

    /// The texture or sampler parameter `pname`, if the context has it:
    /// `TEXTURE_MAX_ANISOTROPY_EXT` only with its extension.
    pub(super) fn texture_parameter_name(&self, pname: u32) -> Option<TextureParameter> {
        TextureParameter::from_gl(pname).filter(|&p| {
            p != TextureParameter::MaxAnisotropy
                || self.extensions.has(Extension::TextureFilterAnisotropic)
        })
    }

    /// The capability `cap`, if the context has it: `DEPTH_CLAMP_EXT`
    /// only with its extension.
    pub(super) fn capability(&self, cap: u32) -> Option<Capability> {
        Capability::from_gl(cap)
            .filter(|&c| c != Capability::DepthClamp || self.extensions.has(Extension::DepthClamp))
    }

    /// The facts `info` of the sized format `sized` with what the enabled
    /// extensions add: `EXT_color_buffer_half_float` makes the 16-bit
    /// floating-point formats with 1, 2 and 4 components color-renderable,
    /// `EXT_color_buffer_float` those, the same 32-bit formats and
    /// `R11F_G11F_B10F`; `OES_texture_float_linear` makes the 32-bit
    /// floating-point formats filterable.
    pub(super) fn extended_info(
        &self,
        sized: Option<SizedFormat>,
        mut info: FormatInfo,
    ) -> FormatInfo {
        use SizedFormat as S;
        let Some(format) = sized else {
            return info;
        };
        let float = self.extensions.has(Extension::ColorBufferFloat);
        let half = self.extensions.has(Extension::ColorBufferHalfFloat);
        match format {
            S::R16f | S::Rg16f | S::Rgba16f => info.color_renderable = float || half,
            S::R32f | S::Rg32f | S::Rgba32f | S::R11fG11fB10f => info.color_renderable = float,
            _ => {}
        }
        if matches!(format, S::R32f | S::Rg32f | S::Rgb32f | S::Rgba32f) {
            info.filterable = self.extensions.has(Extension::TextureFloatLinear);
        }
        info
    }

    /// True if a blended draw would write a 32-bit floating-point color
    /// attachment of the draw framebuffer without `EXT_float_blend`:
    /// `INVALID_OPERATION`, before the framebuffer's own state (Chromium,
    /// measured: probe case `ext-float`). With `EXT_color_buffer_float`,
    /// which enables the blend, this is never true; without it such a
    /// framebuffer is incomplete, so only the error code depends on it.
    pub(super) fn float_blend_missing(&self) -> bool {
        if self.extensions.has(Extension::FloatBlend) || !self.capability_on(Capability::Blend) {
            return false;
        }
        let framebuffers = &self.shadow.framebuffers;
        let Some(state) = framebuffers
            .draw
            .and_then(|id| framebuffers.framebuffers.get(&id))
        else {
            return false;
        };
        state.points.iter().flatten().any(|&attached| {
            self.attached_image(attached)
                .is_some_and(|facts| facts.info.kind == Kind::Float && facts.info.bits[0] == 32)
        })
    }

    /// The `getParameter` answers that the extensions own; `None` for
    /// another name and for a name whose extension is off.
    pub(super) fn extension_parameter(&self, pname: u32) -> Option<Param> {
        let has = |e: Extension| self.extensions.has(e);
        match pname {
            MAX_TEXTURE_MAX_ANISOTROPY if has(Extension::TextureFilterAnisotropic) => {
                Some(Param::Float(f64::from(self.limits.max_anisotropy)))
            }
            // No driver names reach the page (ADR 0060 section 10): the
            // strings of `VENDOR` and `RENDERER`.
            UNMASKED_VENDOR if has(Extension::DebugRendererInfo) => Some(Param::Text("WebKit")),
            UNMASKED_RENDERER if has(Extension::DebugRendererInfo) => {
                Some(Param::Text("WebKit WebGL"))
            }
            COMPRESSED_TEXTURE_FORMATS => Some(Param::Uint32Array(self.compressed_formats())),
            IMPLEMENTATION_COLOR_READ_FORMAT | IMPLEMENTATION_COLOR_READ_TYPE => {
                let (_, info, attached) = self.read_image().ok()?;
                let sized = attached
                    .and_then(|a| self.attached_image(a))
                    .and_then(|facts| SizedFormat::from_gl(facts.format));
                let (format, kind) = read_pairs(&info, sized)?.first().copied()?;
                let value = if pname == IMPLEMENTATION_COLOR_READ_FORMAT {
                    format
                } else {
                    kind
                };
                Some(Param::Int(i64::from(value)))
            }
            _ => None,
        }
    }

    /// `COMPRESSED_TEXTURE_FORMATS`: the formats of the enabled
    /// extensions, in the order in which a context can enable them.
    pub(super) fn compressed_formats(&self) -> Vec<u32> {
        self.extensions
            .iter()
            .flat_map(CompressedFormat::of)
            .map(CompressedFormat::gl)
            .collect()
    }

    /// `getTranslatedShaderSource` of `WEBGL_debug_shaders`: "" for a
    /// shader that did not compile, and with `INVALID_OPERATION` for a
    /// shader that is deleted or of another context (Chromium, measured).
    /// swb answers with the page's source: the text for the driver is made
    /// at the link, from the checked tree (ADR 0061).
    pub(crate) fn translated_shader_source(&mut self, shader: ObjectRef) -> String {
        if !self.live() {
            return String::new();
        }
        let Some(id) = self.own(shader) else {
            return String::new();
        };
        if let Some(source) = self.shader_source_if_compiled(id) {
            return source;
        }
        self.error(ErrorCode::InvalidOperation);
        String::new()
    }

    /// `loseContext` of `WEBGL_lose_context`: the context is lost at once
    /// and `webglcontextlost` fires in a task; `INVALID_OPERATION` for a
    /// context that is lost already.
    pub(crate) fn lose_by_extension(&mut self) {
        if !self.live() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.shared.manual.set(ManualLoss::Pending);
        self.page.lose_restorable(&self.shared);
    }

    /// `restoreContext` of `WEBGL_lose_context`: true if the caller must
    /// queue the restore. `INVALID_OPERATION` for a context that is not
    /// lost, that was lost in another way, whose `webglcontextlost` did
    /// not fire yet, or was not canceled. A second call while the restore
    /// waits does nothing.
    pub(crate) fn restore_by_extension(&mut self) -> bool {
        let state = self.shared.manual.get();
        if self.live() || !matches!(state, ManualLoss::Canceled | ManualLoss::Restoring) {
            self.error(ErrorCode::InvalidOperation);
            return false;
        }
        self.shared.manual.set(ManualLoss::Restoring);
        state == ManualLoss::Canceled
    }
}

#[cfg(test)]
mod tests {
    use super::{offered, read_pairs};
    use crate::webgl::formats::{
        FLOAT, HALF_FLOAT, RED, RGBA, TexFormat, UNSIGNED_BYTE, UNSIGNED_SHORT,
    };
    use swb_gpu_ipc::{Extension, ExtensionSet, SizedFormat};

    #[test]
    fn a_context_offers_the_names_of_its_version() {
        let driver = ExtensionSet::EMPTY
            .with(Extension::ColorBufferFloat)
            .with(Extension::TextureFloatLinear)
            .with(Extension::TextureNorm16);
        let two = offered(driver, 2);
        assert!(two.has(Extension::ColorBufferFloat) && two.has(Extension::TextureNorm16));
        assert!(two.has(Extension::LoseContext) && two.has(Extension::DebugShaders));
        assert!(!two.has(Extension::TextureFloat) && !two.has(Extension::WebglColorBufferFloat));
        assert!(
            !two.has(Extension::CompressedTextureS3tc),
            "the driver has none"
        );
        let one = offered(driver, 1);
        assert!(one.has(Extension::TextureFloat) && one.has(Extension::TextureHalfFloat));
        assert!(
            one.has(Extension::TextureHalfFloatLinear) && one.has(Extension::TextureFloatLinear)
        );
        assert!(one.has(Extension::WebglColorBufferFloat) && one.has(Extension::LoseContext));
        assert!(!one.has(Extension::ColorBufferFloat) && !one.has(Extension::TextureNorm16));
        assert!(!offered(ExtensionSet::EMPTY, 1).has(Extension::WebglColorBufferFloat));
    }

    #[test]
    fn the_pairs_of_a_read_follow_the_format() {
        const RGBA_INTEGER: u32 = 0x8D99;
        let pairs = |f: SizedFormat| read_pairs(&TexFormat::Sized(f).info(), Some(f));
        assert_eq!(pairs(SizedFormat::Rgba8), Some(vec![(RGBA, UNSIGNED_BYTE)]));
        assert_eq!(
            pairs(SizedFormat::Rgba16f),
            Some(vec![(RGBA, HALF_FLOAT), (RGBA, FLOAT)])
        );
        assert_eq!(
            pairs(SizedFormat::R32f),
            Some(vec![(RED, FLOAT), (RGBA, FLOAT)])
        );
        assert_eq!(
            pairs(SizedFormat::R11fG11fB10f).map(|p| p[0].1),
            Some(0x8C3B)
        );
        assert_eq!(
            pairs(SizedFormat::R16),
            Some(vec![
                (RED, UNSIGNED_SHORT),
                (RGBA, UNSIGNED_SHORT),
                (RGBA, UNSIGNED_BYTE)
            ])
        );
        assert_eq!(pairs(SizedFormat::Rgb10A2).map(|p| p.len()), Some(2));
        // The integer formats: their components and type, then the pair
        // of OpenGL ES (once when both are the same).
        assert_eq!(
            pairs(SizedFormat::Rgba8ui),
            Some(vec![(RGBA_INTEGER, UNSIGNED_BYTE), (RGBA_INTEGER, 0x1405)])
        );
        assert_eq!(
            pairs(SizedFormat::R16i),
            Some(vec![(0x8D94, 0x1402), (RGBA_INTEGER, 0x1404)])
        );
        assert_eq!(
            pairs(SizedFormat::Rg8i),
            Some(vec![(0x8228, 0x1400), (RGBA_INTEGER, 0x1404)])
        );
        assert_eq!(
            pairs(SizedFormat::Rgba32ui),
            Some(vec![(RGBA_INTEGER, 0x1405)])
        );
        assert_eq!(
            pairs(SizedFormat::Rgb10A2ui).map(|p| p[0]),
            Some((RGBA_INTEGER, 0x8368))
        );
        // The small normalized formats.
        assert_eq!(
            pairs(SizedFormat::R8),
            Some(vec![(RED, UNSIGNED_BYTE), (RGBA, UNSIGNED_BYTE)])
        );
        assert_eq!(
            pairs(SizedFormat::Rgb565).map(|p| p[0]),
            Some((0x1907, 0x8363))
        );
        assert_eq!(pairs(SizedFormat::Rgb8), Some(vec![(RGBA, UNSIGNED_BYTE)]));
        assert_eq!(pairs(SizedFormat::DepthComponent16), None);
    }
}
