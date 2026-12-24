//! The extensions that the driver can serve (ADR 0181 section 2), for
//! `Ready`.
//!
//! What can be measured is measured on the probe context: a format is
//! color-renderable if a framebuffer with a texture of it is complete, a
//! compressed format exists if the driver takes one block of it. So the
//! answer is the driver's own on every platform (Apple's two renderers
//! differ from each other and from Mesa). What a call cannot show comes
//! from the kind of the context and the driver's extension names:
//! OpenGL 4.1 filters and blends every floating-point format and has the
//! depth clamp (OpenGL 4.1 §3.8.11, §4.1.7, §2.20), OpenGL ES 3.0 only
//! with `OES_texture_float_linear`, `EXT_float_blend` and
//! `EXT_depth_clamp`.

use swb_gl_ffi::{Bytes, Error, GL_COLOR_ATTACHMENT0, GL_NO_ERROR, GlContext, compressed_block};
use swb_gpu_ipc::{CompressedFormat, Extension, ExtensionSet, RenderbufferFormat, SizedFormat};

const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;

/// The compressed texture extensions.
const COMPRESSED: [Extension; 6] = [
    Extension::CompressedTextureS3tc,
    Extension::CompressedTextureS3tcSrgb,
    Extension::TextureCompressionRgtc,
    Extension::TextureCompressionBptc,
    Extension::CompressedTextureEtc,
    Extension::CompressedTextureAstc,
];

/// Takes the driver's error flags; true if there was none.
fn no_error(gl: &GlContext) -> Result<bool, Error> {
    let mut clean = true;
    // A driver has a handful of flags; the bound guards a context that is
    // lost and answers with an error forever.
    for _ in 0..16 {
        if gl.get_error()? == GL_NO_ERROR {
            break;
        }
        clean = false;
    }
    Ok(clean)
}

/// What the driver does with the sized format `format`: it gives a
/// texture storage of it, and a framebuffer with that texture is
/// complete.
fn probe_format(gl: &GlContext, format: u32) -> Result<(bool, bool), Error> {
    let texture = gl.create_texture()?;
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))?;
    gl.tex_storage_2d(GL_TEXTURE_2D, 1, format, 4, 4)?;
    let stored = no_error(gl)?;
    let mut renderable = false;
    if stored {
        let framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))?;
        gl.framebuffer_texture_2d(
            GL_FRAMEBUFFER,
            GL_COLOR_ATTACHMENT0,
            GL_TEXTURE_2D,
            Some(&texture),
            0,
        )?;
        let complete = gl.check_framebuffer_status(GL_FRAMEBUFFER)? == GL_FRAMEBUFFER_COMPLETE;
        renderable = no_error(gl)? && complete;
        gl.bind_framebuffer(GL_FRAMEBUFFER, None)?;
        gl.delete_framebuffer(framebuffer)?;
    }
    gl.bind_texture(GL_TEXTURE_2D, None)?;
    gl.delete_texture(texture)?;
    Ok((stored, renderable))
}

/// True if the driver takes one block of the compressed format.
fn probe_compressed(gl: &mut GlContext, format: CompressedFormat) -> Result<bool, Error> {
    let [width, height, bytes] = format.block();
    if compressed_block(format.gl()) != Some(format.block()) {
        // The two tables differ: a fault of swb, found by the test below.
        return Ok(false);
    }
    let zeros = [0u8; 16];
    let Some(block) = zeros.get(..bytes as usize) else {
        return Ok(false);
    };
    let texture = gl.create_texture()?;
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))?;
    gl.compressed_tex_image(
        GL_TEXTURE_2D,
        0,
        format.gl(),
        [width, height, 1],
        Bytes::Slice(block),
    )?;
    let taken = no_error(gl)?;
    gl.bind_texture(GL_TEXTURE_2D, None)?;
    gl.delete_texture(texture)?;
    Ok(taken)
}

/// What the probes found.
#[derive(Clone, Copy, Debug, Default)]
struct Facts {
    /// `R16F`, `RG16F` and `RGBA16F` are color-renderable.
    half_float: bool,
    /// Those and `R32F`, `RG32F`, `RGBA32F` and `R11F_G11F_B10F` are.
    float: bool,
    /// The 8 formats of `EXT_texture_norm16` exist and `R16`, `RG16` and
    /// `RGBA16` are color-renderable.
    norm16: bool,
    /// The compressed extensions whose formats the driver takes.
    compressed: ExtensionSet,
    /// `MAX_TEXTURE_MAX_ANISOTROPY_EXT`, 0 without the extension.
    anisotropy: f32,
}

/// The extensions of a driver with the `facts`, of desktop OpenGL
/// (`desktop`) or OpenGL ES, with the extension names `names`.
fn decide(facts: &Facts, desktop: bool, names: &[String]) -> ExtensionSet {
    let named = |name: &str| names.iter().any(|n| n == name);
    let mut set = facts.compressed;
    let mut add = |extension: Extension, has: bool| {
        if has {
            set.insert(extension);
        }
    };
    add(Extension::ColorBufferHalfFloat, facts.half_float);
    add(Extension::ColorBufferFloat, facts.float);
    add(
        Extension::FloatBlend,
        facts.float && (desktop || named("GL_EXT_float_blend")),
    );
    add(
        Extension::TextureFloatLinear,
        desktop || named("GL_OES_texture_float_linear"),
    );
    add(Extension::TextureNorm16, facts.norm16);
    add(Extension::TextureFilterAnisotropic, facts.anisotropy >= 1.0);
    add(
        Extension::DepthClamp,
        desktop || named("GL_EXT_depth_clamp"),
    );
    set
}

/// The extensions that the driver of the probe context `gl` can serve,
/// and its largest anisotropy (0 without the extension). `names` are the
/// driver's extension names.
pub(crate) fn detect(gl: &mut GlContext, names: &[String]) -> Result<(ExtensionSet, f32), Error> {
    use RenderbufferFormat as F;
    no_error(gl)?;
    let renderable = |formats: &[RenderbufferFormat]| -> Result<bool, Error> {
        let mut all = true;
        for format in formats {
            all &= probe_format(gl, format.gl())?.1;
        }
        Ok(all)
    };
    let half_float = renderable(&[F::R16f, F::Rg16f, F::Rgba16f])?;
    let float = half_float && renderable(&[F::R32f, F::Rg32f, F::Rgba32f, F::R11fG11fB10f])?;
    let mut norm16 = renderable(&[F::R16, F::Rg16, F::Rgba16])?;
    for format in SizedFormat::ALL {
        if format.extension() == Some(Extension::TextureNorm16) {
            norm16 &= probe_format(gl, format.gl())?.0;
        }
    }
    let mut compressed = ExtensionSet::EMPTY;
    for extension in COMPRESSED {
        let mut all = true;
        for format in CompressedFormat::of(extension) {
            all &= probe_compressed(gl, format)?;
        }
        if all {
            compressed.insert(extension);
        }
    }
    let mut anisotropy = 0.0;
    if names
        .iter()
        .any(|n| n == "GL_EXT_texture_filter_anisotropic")
    {
        let value = gl.max_anisotropy()?;
        if no_error(gl)? && value.is_finite() && value >= 1.0 {
            anisotropy = value.min(64.0);
        }
    }
    let facts = Facts {
        half_float,
        float,
        norm16,
        compressed,
        anisotropy,
    };
    let set = decide(&facts, cfg!(target_os = "macos"), names);
    log::debug!(
        "extensions of the driver: {:?}",
        set.iter().collect::<Vec<_>>()
    );
    Ok((set, anisotropy))
}

#[cfg(test)]
mod tests {
    use super::{COMPRESSED, Facts, decide};
    use swb_gl_ffi::compressed_block;
    use swb_gpu_ipc::{CompressedFormat, Extension, ExtensionSet};

    #[test]
    fn the_block_tables_of_both_crates_agree() {
        let mut count = 0;
        for extension in COMPRESSED {
            for format in CompressedFormat::of(extension) {
                assert_eq!(compressed_block(format.gl()), Some(format.block()));
                count += 1;
            }
        }
        assert_eq!(count, 54);
    }

    #[test]
    fn desktop_opengl_has_what_opengl_es_names() {
        let facts = Facts {
            half_float: true,
            float: true,
            norm16: false,
            compressed: ExtensionSet::EMPTY.with(Extension::CompressedTextureS3tc),
            anisotropy: 16.0,
        };
        let has = |set: ExtensionSet, e: Extension| set.has(e);
        let desktop = decide(&facts, true, &[]);
        for extension in [
            Extension::ColorBufferFloat,
            Extension::ColorBufferHalfFloat,
            Extension::FloatBlend,
            Extension::TextureFloatLinear,
            Extension::TextureFilterAnisotropic,
            Extension::DepthClamp,
            Extension::CompressedTextureS3tc,
        ] {
            assert!(has(desktop, extension), "{extension:?}");
        }
        assert!(!has(desktop, Extension::TextureNorm16));
        assert!(!has(desktop, Extension::LoseContext), "the browser's own");
        // OpenGL ES: by the driver's names.
        let es = decide(&facts, false, &[]);
        assert!(has(es, Extension::ColorBufferFloat) && !has(es, Extension::FloatBlend));
        assert!(!has(es, Extension::TextureFloatLinear) && !has(es, Extension::DepthClamp));
        let names = [
            "GL_EXT_float_blend",
            "GL_OES_texture_float_linear",
            "GL_EXT_depth_clamp",
        ]
        .map(str::to_owned);
        let es = decide(&facts, false, &names);
        assert!(has(es, Extension::FloatBlend) && has(es, Extension::TextureFloatLinear));
        assert!(has(es, Extension::DepthClamp));
        // Nothing found: only what the kind of the context gives.
        let bare = decide(&Facts::default(), false, &names);
        assert_eq!(
            bare.iter().collect::<Vec<_>>(),
            [Extension::TextureFloatLinear, Extension::DepthClamp]
        );
    }
}
