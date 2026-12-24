//! WebGL 1 (`getContext('webgl')`, ADR 0180 section 6): what a
//! `WebGLRenderingContext` has less than a `WebGL2RenderingContext`, and
//! which values of the enumerations the extensions of a WebGL 1 context
//! add (ADR 0183 section 1): the extensions whose features WebGL 2 has,
//! and those of both versions.
//!
//! A WebGL 1 context is a [`Context`] of [`Version::WebGl1`]: the same
//! shadow, the same records, the same driver context (OpenGL ES 3.0 or
//! OpenGL 4.1). The members that both versions have call the same code;
//! where WebGL 1 takes fewer values, the code asks the predicates of this
//! module first. The specifications: WebGL 1
//! (<https://registry.khronos.org/webgl/specs/latest/1.0/>), OpenGL ES
//! 2.0.25, and the extension specifications of the Khronos registry
//! (<https://registry.khronos.org/webgl/extensions/>).

use swb_gpu_ipc::{Extension, ExtensionSet};

use super::context::Context;

/// The version of a context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Version {
    /// `getContext('webgl')` and `getContext('experimental-webgl')`.
    WebGl1,
    /// `getContext('webgl2')`.
    #[default]
    WebGl2,
}

/// A value that no enumeration of WebGL has. A member of
/// `WebGLRenderingContext` passes it to the shared code in place of a
/// value that only WebGL 2 has: the shared code then reports
/// `INVALID_ENUM` at the place of its own check, as it does for any
/// unknown value.
pub(crate) const NO_ENUM: u32 = 0xFFFF_FFFF;

/// The roles in which a member of `WebGLRenderingContext` takes an
/// enumeration value of which WebGL 2 has more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// The target of `bindBuffer`, `bufferData`, `bufferSubData` and
    /// `getBufferParameter`.
    BufferTarget,
    /// The usage of `bufferData`.
    BufferUsage,
    /// The capability of `enable`, `disable` and `isEnabled`.
    Capability,
    /// The mode of `blendEquation` and `blendEquationSeparate`.
    BlendEquation,
    /// A destination factor of `blendFunc` and `blendFuncSeparate`.
    BlendDestination,
    /// The target of `hint`.
    Hint,
    /// The name of `pixelStorei`.
    PixelStore,
    /// The target of `bindTexture`, `texParameter`, `getTexParameter` and
    /// `generateMipmap`.
    TextureTarget,
    /// The name of `texParameter` and `getTexParameter`.
    TextureParameter,
    /// The type of `vertexAttribPointer`.
    AttribType,
    /// The name of `getVertexAttrib`.
    AttribParameter,
    /// The type of `drawElements`.
    IndexType,
    /// The name of `getProgramParameter`.
    ProgramParameter,
    /// The target of the framebuffer members.
    FramebufferTarget,
    /// The attachment of the framebuffer members.
    Attachment,
    /// The format of `renderbufferStorage`.
    RenderbufferFormat,
    /// The name of `getFramebufferAttachmentParameter`.
    AttachmentParameter,
    /// The name of `getRenderbufferParameter`.
    RenderbufferParameter,
    /// The internal format of `copyTexImage2D`.
    CopyFormat,
    /// The format of `readPixels`.
    ReadFormat,
    /// The type of `readPixels`.
    ReadType,
    /// The name of `getParameter`.
    Parameter,
}

/// The names of `getParameter` in WebGL 1 (§5.14.3), sorted.
/// `SAMPLE_ALPHA_TO_COVERAGE` and `SAMPLE_COVERAGE` are not in the table
/// of the specification; Chromium answers them (measured: probe case
/// `webgl1-parameters`).
const PARAMETERS: [u32; 89] = [
    0x0B21, 0x0B44, 0x0B45, 0x0B46, 0x0B70, 0x0B71, 0x0B72, 0x0B73, 0x0B74, 0x0B90, 0x0B91, 0x0B92,
    0x0B93, 0x0B94, 0x0B95, 0x0B96, 0x0B97, 0x0B98, 0x0BA2, 0x0BD0, 0x0BE2, 0x0C10, 0x0C11, 0x0C22,
    0x0C23, 0x0CF5, 0x0D05, 0x0D33, 0x0D3A, 0x0D50, 0x0D52, 0x0D53, 0x0D54, 0x0D55, 0x0D56, 0x0D57,
    0x1F00, 0x1F01, 0x1F02, 0x2A00, 0x8005, 0x8009, 0x8037, 0x8038, 0x8069, 0x809E, 0x80A0, 0x80A8,
    0x80A9, 0x80AA, 0x80AB, 0x80C8, 0x80C9, 0x80CA, 0x80CB, 0x8192, 0x846D, 0x846E, 0x84E0, 0x84E8,
    0x8514, 0x851C, 0x86A3, 0x8800, 0x8801, 0x8802, 0x8803, 0x883D, 0x8869, 0x8872, 0x8894, 0x8895,
    0x8B4C, 0x8B4D, 0x8B8C, 0x8B8D, 0x8B9A, 0x8B9B, 0x8CA3, 0x8CA4, 0x8CA5, 0x8CA6, 0x8CA7, 0x8DFB,
    0x8DFC, 0x8DFD, 0x9240, 0x9241, 0x9243,
];

/// True if WebGL 1 with the extensions `enabled` has `value` in `role`
/// (WebGL 1 §5.14, OpenGL ES 2.0.25, and the extension specifications;
/// Chromium, measured: probe cases `webgl1-enums`, `webgl1-extensions`,
/// `webgl1-float` and `webgl1-ext-misc`).
pub(crate) fn has(enabled: ExtensionSet, role: Role, value: u32) -> bool {
    let ext = |extension: Extension| enabled.has(extension);
    match role {
        // ARRAY_BUFFER, ELEMENT_ARRAY_BUFFER.
        Role::BufferTarget => matches!(value, 0x8892 | 0x8893),
        // STREAM_DRAW, STATIC_DRAW, DYNAMIC_DRAW.
        Role::BufferUsage => matches!(value, 0x88E0 | 0x88E4 | 0x88E8),
        // All of WebGL 2 but RASTERIZER_DISCARD.
        Role::Capability => value != 0x8C89,
        // FUNC_ADD, FUNC_SUBTRACT, FUNC_REVERSE_SUBTRACT; MIN_EXT, MAX_EXT.
        Role::BlendEquation => match value {
            0x8007 | 0x8008 => ext(Extension::BlendMinmax),
            _ => matches!(value, 0x8006 | 0x800A | 0x800B),
        },
        // All of WebGL 2 but SRC_ALPHA_SATURATE (OpenGL ES 2.0.25 §4.1.6).
        Role::BlendDestination => value != 0x0308,
        // GENERATE_MIPMAP_HINT; FRAGMENT_SHADER_DERIVATIVE_HINT_OES.
        Role::Hint => match value {
            0x8B8B => ext(Extension::StandardDerivatives),
            _ => value == 0x8192,
        },
        // PACK_ALIGNMENT, UNPACK_ALIGNMENT and the three names of WebGL.
        Role::PixelStore => matches!(value, 0x0D05 | 0x0CF5 | 0x9240 | 0x9241 | 0x9243),
        // TEXTURE_2D, TEXTURE_CUBE_MAP.
        Role::TextureTarget => matches!(value, 0x0DE1 | 0x8513),
        // TEXTURE_MAG_FILTER, TEXTURE_MIN_FILTER, TEXTURE_WRAP_S,
        // TEXTURE_WRAP_T; TEXTURE_MAX_ANISOTROPY_EXT.
        Role::TextureParameter => match value {
            0x84FE => ext(Extension::TextureFilterAnisotropic),
            _ => matches!(value, 0x2800..=0x2803),
        },
        // BYTE, UNSIGNED_BYTE, SHORT, UNSIGNED_SHORT, FLOAT.
        Role::AttribType => matches!(value, 0x1400..=0x1403 | 0x1406),
        // All of WebGL 2 but VERTEX_ATTRIB_ARRAY_INTEGER;
        // VERTEX_ATTRIB_ARRAY_DIVISOR_ANGLE.
        Role::AttribParameter => match value {
            0x88FE => ext(Extension::InstancedArrays),
            _ => value != 0x88FD,
        },
        // UNSIGNED_BYTE, UNSIGNED_SHORT; UNSIGNED_INT.
        Role::IndexType => match value {
            0x1405 => ext(Extension::ElementIndexUint),
            _ => matches!(value, 0x1401 | 0x1403),
        },
        // DELETE_STATUS, LINK_STATUS, VALIDATE_STATUS, ATTACHED_SHADERS,
        // ACTIVE_UNIFORMS, ACTIVE_ATTRIBUTES; COMPLETION_STATUS_KHR.
        Role::ProgramParameter => match value {
            0x91B1 => ext(Extension::ParallelShaderCompile),
            _ => matches!(value, 0x8B80 | 0x8B82 | 0x8B83 | 0x8B85 | 0x8B86 | 0x8B89),
        },
        // FRAMEBUFFER.
        Role::FramebufferTarget => value == 0x8D40,
        // COLOR_ATTACHMENT0, DEPTH_ATTACHMENT, STENCIL_ATTACHMENT,
        // DEPTH_STENCIL_ATTACHMENT; COLOR_ATTACHMENT1_WEBGL and above.
        Role::Attachment => match value {
            0x8CE1..=0x8CEF => ext(Extension::DrawBuffers),
            _ => matches!(value, 0x8CE0 | 0x8D00 | 0x8D20 | 0x821A),
        },
        // RGBA4, RGB5_A1, RGB565, DEPTH_COMPONENT16, STENCIL_INDEX8,
        // DEPTH_STENCIL; SRGB8_ALPHA8_EXT; RGBA32F_EXT; RGBA16F_EXT
        // (`RGB16F_EXT` is a constant of the extension and no format of a
        // renderbuffer in Chromium).
        Role::RenderbufferFormat => match value {
            0x8C43 => ext(Extension::Srgb),
            0x8814 => ext(Extension::WebglColorBufferFloat),
            0x881A => ext(Extension::ColorBufferHalfFloat),
            _ => matches!(value, 0x8056 | 0x8057 | 0x8D62 | 0x81A5 | 0x8D48 | 0x84F9),
        },
        // OBJECT_TYPE, OBJECT_NAME, TEXTURE_LEVEL, TEXTURE_CUBE_MAP_FACE;
        // FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING_EXT;
        // FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE_EXT.
        Role::AttachmentParameter => match value {
            0x8210 => ext(Extension::Srgb),
            0x8211 => ext(Extension::WebglColorBufferFloat) || ext(Extension::ColorBufferHalfFloat),
            _ => matches!(value, 0x8CD0..=0x8CD3),
        },
        // All of WebGL 2 but RENDERBUFFER_SAMPLES.
        Role::RenderbufferParameter => value != 0x8CAB,
        // ALPHA, RGB, RGBA, LUMINANCE, LUMINANCE_ALPHA.
        Role::CopyFormat => matches!(value, 0x1906..=0x190A),
        // ALPHA, RGB, RGBA (OpenGL ES 2.0.25 §4.3.1).
        Role::ReadFormat => matches!(value, 0x1906..=0x1908),
        // UNSIGNED_BYTE and the three packed types; FLOAT with a
        // floating-point texture extension, HALF_FLOAT_OES with
        // `OES_texture_half_float` (`HALF_FLOAT` of WebGL 2 is no value).
        Role::ReadType => match value {
            0x1406 => ext(Extension::TextureFloat) || ext(Extension::TextureHalfFloat),
            HALF_FLOAT_OES => ext(Extension::TextureHalfFloat),
            _ => matches!(value, 0x1401 | 0x8363 | 0x8033 | 0x8034),
        },
        Role::Parameter => parameter(enabled, value),
    }
}

/// [`has`] for the names of `getParameter`.
fn parameter(enabled: ExtensionSet, value: u32) -> bool {
    match value {
        // MAX_TEXTURE_MAX_ANISOTROPY_EXT.
        0x84FF => enabled.has(Extension::TextureFilterAnisotropic),
        // DEPTH_CLAMP_EXT.
        0x864F => enabled.has(Extension::DepthClamp),
        // UNMASKED_VENDOR_WEBGL, UNMASKED_RENDERER_WEBGL.
        0x9245 | 0x9246 => enabled.has(Extension::DebugRendererInfo),
        // VERTEX_ARRAY_BINDING_OES.
        0x85B5 => enabled.has(Extension::VertexArrayObject),
        // FRAGMENT_SHADER_DERIVATIVE_HINT_OES.
        0x8B8B => enabled.has(Extension::StandardDerivatives),
        // MAX_DRAW_BUFFERS_WEBGL, MAX_COLOR_ATTACHMENTS_WEBGL,
        // DRAW_BUFFER0_WEBGL to DRAW_BUFFER15_WEBGL.
        0x8824 | 0x8CDF | 0x8825..=0x8834 => enabled.has(Extension::DrawBuffers),
        _ => PARAMETERS.contains(&value),
    }
}

/// `HALF_FLOAT_OES` of `OES_texture_half_float`: the type of 16-bit
/// floating-point pixels in WebGL 1. The shared code knows the type as
/// `HALF_FLOAT` of WebGL 2 ([`HALF_FLOAT`]).
pub(crate) const HALF_FLOAT_OES: u32 = 0x8D61;
/// `HALF_FLOAT` of WebGL 2, which is no value in WebGL 1.
pub(crate) const HALF_FLOAT: u32 = 0x140B;

/// `value` for the shared code: itself if WebGL 1 has it in `role`, else
/// [`NO_ENUM`]. `HALF_FLOAT_OES` becomes `HALF_FLOAT`.
pub(crate) fn only(enabled: ExtensionSet, role: Role, value: u32) -> u32 {
    if !has(enabled, role, value) {
        NO_ENUM
    } else if role == Role::ReadType && value == HALF_FLOAT_OES {
        HALF_FLOAT
    } else {
        value
    }
}

impl Context {
    /// The extensions that the page enabled.
    pub(crate) fn enabled(&self) -> ExtensionSet {
        self.extensions
    }

    /// True for a WebGL 1 context.
    pub(crate) fn webgl1(&self) -> bool {
        self.version == Version::WebGl1
    }

    /// True for a WebGL 1 context that did not enable `extension`: the
    /// feature of WebGL 2 that the extension stands for is not there.
    pub(crate) fn lacks(&self, extension: Extension) -> bool {
        self.webgl1() && !self.extensions.has(extension)
    }
}

/// `VERSION` and `SHADING_LANGUAGE_VERSION` of a WebGL 1 context (WebGL 1
/// §5.14.3; the form of Chromium's strings with swb's name).
pub(super) fn text(pname: u32) -> &'static str {
    if pname == 0x1F02 {
        "WebGL 1.0 (OpenGL ES 2.0 swb)"
    } else {
        "WebGL GLSL ES 1.0 (OpenGL ES GLSL ES 1.0 swb)"
    }
}

impl Context {
    /// Sets the version of a new context. A WebGL 1 context has no
    /// primitive restart (the maximum of an index type is a vertex): the
    /// GPU process turns it off, and the index check of the draws counts
    /// the maximum (`draws.rs`).
    pub(super) fn set_version(&mut self, version: Version) {
        self.version = version;
        if version == Version::WebGl1 {
            self.record(&swb_gpu_ipc::Command::PrimitiveRestart { on: false });
        }
    }

    /// The most characters of a name of an attribute or a uniform: 256 in
    /// WebGL 1 (§6.21), `longest` in WebGL 2.
    pub(super) fn name_limit(&self, longest: usize) -> usize {
        if self.webgl1() { 256 } else { longest }
    }

    /// `ANGLE_instanced_arrays`: a draw with instances needs an active
    /// attribute of the program whose divisor is 0, whether its array is
    /// enabled or not; a program without attributes has none (Chromium,
    /// measured: probe case `webgl1-draws`). False in a WebGL 2 context,
    /// which has no such rule.
    pub(super) fn webgl1_instances_lack_vertices(&self, link: &swb_glsl::Program) -> bool {
        let attribs = &self.shadow.vertex.current().attribs;
        let per_vertex = |location: u32| {
            attribs
                .get(location as usize)
                .is_some_and(|a| a.divisor == 0)
        };
        self.webgl1()
            && !link
                .attributes
                .iter()
                .any(|a| a.location.is_some_and(per_vertex))
    }

    /// The limits of the checker that the version sets: a WebGL 1 context
    /// takes GLSL ES 1.00 only, with tokens of at most 256 characters
    /// (WebGL 1 §6.20), and the shader extensions that it enabled.
    pub(super) fn webgl1_checker_limits(&self) -> swb_glsl::Limits {
        let defaults = swb_glsl::Limits::default();
        if !self.webgl1() {
            return defaults;
        }
        let has = |extension: Extension| self.extensions.has(extension);
        swb_glsl::Limits {
            webgl1: true,
            token_length: 256,
            extensions: swb_glsl::Extensions {
                standard_derivatives: has(Extension::StandardDerivatives),
                shader_texture_lod: has(Extension::ShaderTextureLod),
                frag_depth: has(Extension::FragDepth),
                draw_buffers: has(Extension::DrawBuffers),
            },
            ..defaults
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(extensions: &[Extension]) -> ExtensionSet {
        let mut enabled = ExtensionSet::EMPTY;
        for &extension in extensions {
            enabled.insert(extension);
        }
        enabled
    }

    /// The names of `getParameter` are sorted and without a repeat.
    #[test]
    fn the_parameter_names_are_sorted() {
        assert!(PARAMETERS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    /// Values that only WebGL 2 has become [`NO_ENUM`]; the others pass.
    #[test]
    fn values_of_webgl_2_are_no_values() {
        let none = ExtensionSet::EMPTY;
        for (role, webgl1, webgl2) in [
            (Role::BufferTarget, 0x8892, 0x8A11), // ARRAY_BUFFER, UNIFORM_BUFFER
            (Role::BufferUsage, 0x88E4, 0x88E5),  // STATIC_DRAW, STATIC_READ
            (Role::Capability, 0x0B71, 0x8C89),   // DEPTH_TEST, RASTERIZER_DISCARD
            (Role::TextureTarget, 0x8513, 0x806F), // TEXTURE_CUBE_MAP, TEXTURE_3D
            (Role::TextureParameter, 0x2802, 0x8072), // TEXTURE_WRAP_S, TEXTURE_WRAP_R
            (Role::AttribType, 0x1406, 0x1404),   // FLOAT, INT
            (Role::FramebufferTarget, 0x8D40, 0x8CA9), // FRAMEBUFFER, DRAW_FRAMEBUFFER
            (Role::RenderbufferFormat, 0x8056, 0x8058), // RGBA4, RGBA8
            (Role::ReadFormat, 0x1908, 0x1903),   // RGBA, RED
            (Role::Parameter, 0x0D33, 0x8073),    // MAX_TEXTURE_SIZE, MAX_3D_TEXTURE_SIZE
        ] {
            assert_eq!(only(none, role, webgl1), webgl1, "{role:?}");
            assert_eq!(only(none, role, webgl2), NO_ENUM, "{role:?}");
        }
    }

    /// A value of an extension is a value once the page enabled it.
    #[test]
    fn an_extension_adds_its_values() {
        for (extension, role, value) in [
            (Extension::BlendMinmax, Role::BlendEquation, 0x8007),
            (Extension::StandardDerivatives, Role::Hint, 0x8B8B),
            (Extension::StandardDerivatives, Role::Parameter, 0x8B8B),
            (Extension::InstancedArrays, Role::AttribParameter, 0x88FE),
            (Extension::ElementIndexUint, Role::IndexType, 0x1405),
            (Extension::DrawBuffers, Role::Attachment, 0x8CE1),
            (Extension::DrawBuffers, Role::Parameter, 0x8824),
            (Extension::Srgb, Role::RenderbufferFormat, 0x8C43),
            (Extension::Srgb, Role::AttachmentParameter, 0x8210),
            (Extension::VertexArrayObject, Role::Parameter, 0x85B5),
            (
                Extension::TextureFilterAnisotropic,
                Role::TextureParameter,
                0x84FE,
            ),
            (Extension::TextureFilterAnisotropic, Role::Parameter, 0x84FF),
            (Extension::DepthClamp, Role::Parameter, 0x864F),
            (Extension::DebugRendererInfo, Role::Parameter, 0x9246),
            (
                Extension::ParallelShaderCompile,
                Role::ProgramParameter,
                0x91B1,
            ),
            (
                Extension::WebglColorBufferFloat,
                Role::RenderbufferFormat,
                0x8814,
            ),
            (
                Extension::ColorBufferHalfFloat,
                Role::RenderbufferFormat,
                0x881A,
            ),
            (
                Extension::ColorBufferHalfFloat,
                Role::AttachmentParameter,
                0x8211,
            ),
            (Extension::TextureFloat, Role::ReadType, 0x1406),
            (Extension::TextureHalfFloat, Role::ReadType, HALF_FLOAT_OES),
        ] {
            assert!(!has(ExtensionSet::EMPTY, role, value), "{extension:?}");
            assert!(has(with(&[extension]), role, value), "{extension:?}");
            // Another extension does not add it.
            let other = if extension == Extension::FragDepth {
                Extension::Srgb
            } else {
                Extension::FragDepth
            };
            assert!(!has(with(&[other]), role, value), "{extension:?}");
        }
    }

    /// The type of 16-bit floats has its own value in WebGL 1; the shared
    /// code gets the value of WebGL 2, which a page cannot pass.
    #[test]
    fn the_half_float_type_of_webgl_1() {
        let half = with(&[Extension::TextureHalfFloat]);
        assert_eq!(only(half, Role::ReadType, HALF_FLOAT_OES), HALF_FLOAT);
        assert_eq!(only(half, Role::ReadType, HALF_FLOAT), NO_ENUM);
        assert_eq!(only(half, Role::ReadType, 0x1406), 0x1406);
        // `RGB16F_EXT` is no format of a renderbuffer.
        let both = with(&[
            Extension::ColorBufferHalfFloat,
            Extension::WebglColorBufferFloat,
        ]);
        assert!(!has(both, Role::RenderbufferFormat, 0x881B));
        assert!(!has(both, Role::RenderbufferFormat, 0x8815));
    }
}
