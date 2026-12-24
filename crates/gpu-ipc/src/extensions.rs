//! The WebGL extensions that swb knows (ADR 0181 section 2).
//!
//! The GPU process reports in `Ready` the set that its driver can serve
//! ([`Extension::needs_driver`]); the browser adds the extensions that
//! need nothing from the driver. The GPU process refuses every enum of an
//! extension that is not in the set that it reported
//! ([`crate::Command::extension`]); which of them a context has enabled is
//! the browser's own state (WebGL 1 §5.14.14: an extension is off until
//! `getExtension` returns its object).
//!
//! <https://registry.khronos.org/webgl/extensions/>

/// Declares [`Extension`] with the WebGL name of each extension.
macro_rules! extensions {
    ($( $(#[$doc:meta])* $variant:ident = $name:literal ),* $(,)?) => {
        /// A WebGL extension.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Extension {
            $( $(#[$doc])* #[doc = concat!("`", $name, "`")] $variant, )*
        }

        impl Extension {
            /// Every extension, in the order of the bits of an
            /// [`ExtensionSet`].
            pub const ALL: &[Extension] = &[ $( Extension::$variant ),* ];

            /// The name that `getExtension` takes.
            pub const fn name(self) -> &'static str {
                match self {
                    $( Extension::$variant => $name, )*
                }
            }
        }
    };
}

extensions!(
    ColorBufferFloat = "EXT_color_buffer_float",
    ColorBufferHalfFloat = "EXT_color_buffer_half_float",
    FloatBlend = "EXT_float_blend",
    TextureFloatLinear = "OES_texture_float_linear",
    TextureFilterAnisotropic = "EXT_texture_filter_anisotropic",
    TextureNorm16 = "EXT_texture_norm16",
    CompressedTextureS3tc = "WEBGL_compressed_texture_s3tc",
    CompressedTextureS3tcSrgb = "WEBGL_compressed_texture_s3tc_srgb",
    TextureCompressionRgtc = "EXT_texture_compression_rgtc",
    TextureCompressionBptc = "EXT_texture_compression_bptc",
    CompressedTextureEtc = "WEBGL_compressed_texture_etc",
    CompressedTextureAstc = "WEBGL_compressed_texture_astc",
    DepthClamp = "EXT_depth_clamp",
    /// Needs nothing from the driver.
    LoseContext = "WEBGL_lose_context",
    /// Needs nothing from the driver.
    DebugRendererInfo = "WEBGL_debug_renderer_info",
    /// Needs nothing from the driver.
    DebugShaders = "WEBGL_debug_shaders",
    /// Needs nothing from the driver.
    ParallelShaderCompile = "KHR_parallel_shader_compile",
    /// A name of WebGL 1 contexts only.
    TextureFloat = "OES_texture_float",
    /// A name of WebGL 1 contexts only.
    TextureHalfFloat = "OES_texture_half_float",
    /// A name of WebGL 1 contexts only.
    TextureHalfFloatLinear = "OES_texture_half_float_linear",
    /// A name of WebGL 1 contexts only.
    WebglColorBufferFloat = "WEBGL_color_buffer_float",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    VertexArrayObject = "OES_vertex_array_object",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    InstancedArrays = "ANGLE_instanced_arrays",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    ElementIndexUint = "OES_element_index_uint",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    StandardDerivatives = "OES_standard_derivatives",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    ShaderTextureLod = "EXT_shader_texture_lod",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    FragDepth = "EXT_frag_depth",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    DrawBuffers = "WEBGL_draw_buffers",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    BlendMinmax = "EXT_blend_minmax",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    Srgb = "EXT_sRGB",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    DepthTexture = "WEBGL_depth_texture",
    /// A name of WebGL 1 contexts only: WebGL 2 has its feature.
    FboRenderMipmap = "OES_fbo_render_mipmap",
);

impl Extension {
    /// The extension of `name` (ASCII case-insensitive, as `getExtension`
    /// compares: WebGL 1 §5.14.14).
    pub fn from_name(name: &str) -> Option<Extension> {
        Extension::ALL
            .iter()
            .copied()
            .find(|e| e.name().eq_ignore_ascii_case(name))
    }

    /// True if the GPU process decides whether the extension exists (its
    /// driver must have formats, enums or functions for it). The others
    /// are the browser's own, or name a feature that every driver of swb
    /// has (OpenGL ES 3.0 or OpenGL 4.1): the WebGL 1 extensions whose
    /// features are in WebGL 2.
    pub const fn needs_driver(self) -> bool {
        !matches!(
            self,
            Extension::LoseContext
                | Extension::DebugRendererInfo
                | Extension::DebugShaders
                | Extension::ParallelShaderCompile
                | Extension::VertexArrayObject
                | Extension::InstancedArrays
                | Extension::ElementIndexUint
                | Extension::StandardDerivatives
                | Extension::ShaderTextureLod
                | Extension::FragDepth
                | Extension::DrawBuffers
                | Extension::BlendMinmax
                | Extension::Srgb
                | Extension::DepthTexture
                | Extension::FboRenderMipmap
        )
    }

    const fn bit(self) -> u64 {
        1 << self as u32
    }
}

/// A set of extensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ExtensionSet(u64);

impl ExtensionSet {
    /// No extension.
    pub const EMPTY: ExtensionSet = ExtensionSet(0);

    /// The set of the bits `bits` of a message; bits of no extension are
    /// dropped.
    pub fn from_bits(bits: u64) -> ExtensionSet {
        let known = Extension::ALL.iter().fold(0, |all, e| all | e.bit());
        ExtensionSet(bits & known)
    }

    /// The bits of the set, for a message.
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// True if `extension` is in the set.
    pub const fn has(self, extension: Extension) -> bool {
        self.0 & extension.bit() != 0
    }

    /// Adds `extension`.
    pub fn insert(&mut self, extension: Extension) {
        self.0 |= extension.bit();
    }

    /// The set with `extension`.
    #[must_use]
    pub const fn with(self, extension: Extension) -> ExtensionSet {
        ExtensionSet(self.0 | extension.bit())
    }

    /// The extensions of the set, in the order of [`Extension::ALL`].
    pub fn iter(self) -> impl Iterator<Item = Extension> {
        Extension::ALL.iter().copied().filter(move |e| self.has(*e))
    }
}

#[cfg(test)]
mod tests {
    use super::{Extension, ExtensionSet};

    #[test]
    fn names_are_unique_and_compare_without_case() {
        for (i, a) in Extension::ALL.iter().enumerate() {
            assert!(Extension::ALL[i + 1..].iter().all(|b| b.name() != a.name()));
            assert_eq!(
                Extension::from_name(&a.name().to_ascii_uppercase()),
                Some(*a)
            );
        }
        assert!(Extension::ALL.len() <= 64, "an ExtensionSet has 64 bits");
        assert_eq!(Extension::from_name(" EXT_float_blend"), None);
        assert_eq!(Extension::from_name("OVR_multiview2"), None);
    }

    #[test]
    fn a_set_keeps_known_bits_only() {
        let mut set = ExtensionSet::EMPTY;
        assert!(!set.has(Extension::DepthClamp));
        set.insert(Extension::DepthClamp);
        let set = set.with(Extension::ColorBufferFloat);
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            [Extension::ColorBufferFloat, Extension::DepthClamp]
        );
        assert_eq!(ExtensionSet::from_bits(set.bits() | 1 << 63), set);
        assert!(Extension::DepthClamp.needs_driver() && !Extension::LoseContext.needs_driver());
    }
}
