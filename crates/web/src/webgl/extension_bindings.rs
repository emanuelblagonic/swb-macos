//! The script side of the WebGL extensions (ADR 0181 section 2):
//! `getSupportedExtensions`, `getExtension` and the extension objects, the
//! members of `WEBGL_lose_context`, `WEBGL_debug_shaders` and
//! `WEBGL_compressed_texture_astc`, and the arguments of the compressed
//! texture calls.
//!
//! An extension object has no state of its own: it names its context, and
//! its constants are on its prototype. `getExtension` returns the same
//! object each time (WebGL 1 §5.14.14); the context's data keeps them.
//! Both versions of WebGL use this one table (ADR 0183 section 1); the
//! members of the extensions that only WebGL 1 has are in
//! `webgl1_extensions.rs`.
//!
//! <https://registry.khronos.org/webgl/specs/latest/1.0/#5.14.14>

use swb_gpu_ipc::Extension;
use swb_js::{ClassId, Gc, GenericData, Object, Slots, Tracer, Value};

use super::bindings::{ContextData, ctx, data, object_ref};
use super::compressed::{CompressedImage, CompressedRegion, CompressedSource};
use super::context::Context;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;

/// The data of an extension object: the object of its context, and the
/// key of the context that enabled it (a restored context has another
/// key, and the objects of the lost one stay without effect).
pub(crate) struct ExtensionObject {
    context: Gc<Object>,
    key: u64,
}

impl GenericData for ExtensionObject {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.context);
    }

    fn heap_size(&self) -> usize {
        0
    }
}

/// The class of the objects of `extension` (the class strings are
/// Chromium's, measured: probe case `extension-list`).
fn class_of(extension: Extension) -> ClassId {
    use Extension as E;
    match extension {
        E::ColorBufferFloat => g::EXT_COLOR_BUFFER_FLOAT,
        E::ColorBufferHalfFloat => g::EXT_COLOR_BUFFER_HALF_FLOAT,
        E::FloatBlend => g::EXT_FLOAT_BLEND,
        E::TextureFloatLinear => g::OES_TEXTURE_FLOAT_LINEAR,
        E::TextureFilterAnisotropic => g::EXT_TEXTURE_FILTER_ANISOTROPIC,
        E::TextureNorm16 => g::EXT_TEXTURE_NORM16,
        E::CompressedTextureS3tc => g::WEB_GL_COMPRESSED_TEXTURE_S3_TC,
        E::CompressedTextureS3tcSrgb => g::WEB_GL_COMPRESSED_TEXTURE_S3_T_CS_RGB,
        E::TextureCompressionRgtc => g::EXT_TEXTURE_COMPRESSION_RGTC,
        E::TextureCompressionBptc => g::EXT_TEXTURE_COMPRESSION_BPTC,
        E::CompressedTextureEtc => g::WEB_GL_COMPRESSED_TEXTURE_ETC,
        E::CompressedTextureAstc => g::WEB_GL_COMPRESSED_TEXTURE_ASTC,
        E::DepthClamp => g::EXT_DEPTH_CLAMP,
        E::LoseContext => g::WEB_GL_LOSE_CONTEXT,
        E::DebugRendererInfo => g::WEB_GL_DEBUG_RENDERER_INFO,
        E::DebugShaders => g::WEB_GL_DEBUG_SHADERS,
        E::ParallelShaderCompile => g::KHR_PARALLEL_SHADER_COMPILE,
        E::TextureFloat => g::OES_TEXTURE_FLOAT,
        E::TextureHalfFloat => g::OES_TEXTURE_HALF_FLOAT,
        E::TextureHalfFloatLinear => g::OES_TEXTURE_HALF_FLOAT_LINEAR,
        E::WebglColorBufferFloat => g::WEB_GL_COLOR_BUFFER_FLOAT,
        E::VertexArrayObject => g::OES_VERTEX_ARRAY_OBJECT,
        E::InstancedArrays => g::ANGLE_INSTANCED_ARRAYS,
        E::ElementIndexUint => g::OES_ELEMENT_INDEX_UINT,
        E::StandardDerivatives => g::OES_STANDARD_DERIVATIVES,
        E::ShaderTextureLod => g::EXT_SHADER_TEXTURE_LOD,
        E::FragDepth => g::EXT_FRAG_DEPTH,
        E::DrawBuffers => g::WEB_GL_DRAW_BUFFERS,
        E::BlendMinmax => g::EXT_BLEND_MIN_MAX,
        E::Srgb => g::EX_TS_RGB,
        E::DepthTexture => g::WEB_GL_DEPTH_TEXTURE,
        E::FboRenderMipmap => g::OES_FBO_RENDER_MIPMAP,
    }
}

impl ContextData {
    /// The data after a restore (WebGL 1 §5.15.3): the new context `ctx`,
    /// no objects, no extensions. The object of `WEBGL_lose_context` stays
    /// the same object (Chromium, measured: probe case `ext-misc`); the
    /// page enables the other extensions again and gets new objects.
    pub(crate) fn restore(&mut self, ctx: Context) {
        let kept = self.extensions.remove(&Extension::LoseContext);
        let offscreen = self.offscreen.take();
        *self = ContextData::new(ctx, self.owner);
        self.offscreen = offscreen;
        if let Some(object) = kept {
            self.extensions.insert(Extension::LoseContext, object);
        }
    }
}

/// `getSupportedExtensions`: `null` when the context is lost.
pub(crate) fn get_supported_extensions(
    cx: &mut Cx<'_>,
    this: Platform,
) -> b::Result<Option<Vec<String>>> {
    let names = ctx(cx, this)?.supported_extensions();
    Ok(names.map(|names| names.into_iter().map(str::to_owned).collect()))
}

/// `getExtension(name)`: enables the extension and returns its object,
/// the same one each time; `null` for a name that the context does not
/// offer and for a lost context.
pub(crate) fn get_extension(
    cx: &mut Cx<'_>,
    this: Platform,
    name: &str,
) -> b::Result<Option<Gc<Object>>> {
    let data = data(cx, this)?;
    let Some(extension) = data.ctx.enable_extension(name) else {
        return Ok(None);
    };
    if let Some(object) = data.extensions.get(&extension) {
        return Ok(Some(*object));
    }
    let key = data.ctx.key();
    let realm = cx.realm();
    let host = cx.rt.alloc_host_data(ExtensionObject {
        context: this.object,
        key,
    })?;
    let object = cx.rt.new_host_object(realm, class_of(extension), host)?;
    self::data(cx, this)?.extensions.insert(extension, object);
    Ok(Some(object))
}

/// The context object of the extension object `this`: a
/// `WebGL2RenderingContext` or a `WebGLRenderingContext`.
fn context_of(cx: &mut Cx<'_>, this: Platform) -> b::Result<Platform> {
    let object = b::glue::generic_data::<ExtensionObject>(cx.rt, this)?.context;
    match cx.rt.host_object(Value::Object(object)) {
        Some((_, data)) => Ok(Platform { object, data }),
        None => Err(Exception::NotOfType("WebGLRenderingContext".into())),
    }
}

/// The context object of the extension object `this` for a member that
/// draws or changes objects. `None` when the context was lost after the
/// extension was enabled (also when it was restored since: the page must
/// enable the extension again); the member then does nothing and makes no
/// error (Chrome 159, measured: probe case `webgl1-lost-extensions`; the
/// Khronos page `conformance/offscreencanvas/context-lost` wants it so).
pub(super) fn live_context_of(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Platform>> {
    let key = b::glue::generic_data::<ExtensionObject>(cx.rt, this)?.key;
    let context = context_of(cx, this)?;
    let ctx = ctx(cx, context)?;
    Ok((ctx.key() == key && ctx.live()).then_some(context))
}

impl g::web_gl_lose_context::WebGLLoseContextImpl for WebState {
    fn lose_context(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let context = context_of(cx, this)?;
        ctx(cx, context)?.lose_by_extension();
        Ok(())
    }

    /// The restore runs in a task (WebGL 1 §5.15.3), as that of a context
    /// that the GPU process lost.
    fn restore_context(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let context = context_of(cx, this)?;
        let data = data(cx, context)?;
        let owner = data.owner;
        if data.ctx.restore_by_extension() {
            let task = crate::event_loop::Task::WebGlContextRestore(owner);
            crate::event_loop::queue_task(cx.rt, task)?;
        }
        Ok(())
    }
}

impl g::web_gl_debug_shaders::WebGLDebugShadersImpl for WebState {
    fn get_translated_shader_source(
        cx: &mut Cx<'_>,
        this: Platform,
        shader: Platform,
    ) -> b::Result<String> {
        let context = context_of(cx, this)?;
        let shader = object_ref(cx.rt, shader)?;
        Ok(ctx(cx, context)?.translated_shader_source(shader))
    }
}

impl g::web_gl_compressed_texture_astc::WebGLCompressedTextureASTCImpl for WebState {
    /// The low dynamic range profile, which every driver with the
    /// formats has; swb does not ask the driver for the other.
    fn get_supported_profiles(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Vec<String>> {
        Ok(vec!["ldr".to_owned()])
    }
}

/// The data of a view argument of a compressed call: the buffer, the
/// offset of the first byte, and what the call sees. `srcOffset` and
/// `srcLengthOverride` count bytes for every view type, and an override
/// of 0 means the rest of the view (Chromium, measured: probe case
/// `ext-compressed-2`).
fn compressed_view(
    cx: &mut Cx<'_>,
    view: Gc<Object>,
    src_offset: u64,
    length_override: u32,
) -> b::Result<(Gc<Object>, usize, CompressedSource)> {
    let Slots::View { .. } = cx.rt.slots_of(view)? else {
        return Err(Exception::NotOfType("ArrayBufferView".into()));
    };
    let (buffer, start, length) = crate::text_codec::byte_range(cx.rt, view)?;
    let range = usize::try_from(src_offset)
        .ok()
        .filter(|&offset| offset <= length)
        .and_then(|offset| {
            let rest = length - offset;
            let len = match length_override {
                0 => rest,
                n => n as usize,
            };
            (len <= rest).then_some((offset, len))
        });
    Ok(match range {
        Some((offset, len)) => (buffer, start + offset, CompressedSource::View(len)),
        None => (buffer, start, CompressedSource::OutOfRange),
    })
}

/// `compressedTexImage2D` and `compressedTexImage3D` with `imageSize`
/// bytes of the pixel unpack buffer from `offset` on.
pub(crate) fn compressed_tex_image_from_buffer(
    cx: &mut Cx<'_>,
    this: Platform,
    (image, three_d): (CompressedImage, bool),
    (image_size, offset): (i32, i64),
) -> b::Result<()> {
    let source = CompressedSource::Buffer { image_size, offset };
    let gl = ctx(cx, this)?;
    if let Some(upload) = gl.compressed_tex_image(image, three_d, source) {
        gl.compressed_upload_from_buffer(upload);
    }
    Ok(())
}

/// `compressedTexSubImage2D` and `compressedTexSubImage3D`, as
/// [`compressed_tex_image_from_buffer`].
pub(crate) fn compressed_tex_sub_image_from_buffer(
    cx: &mut Cx<'_>,
    this: Platform,
    (region, three_d): (CompressedRegion, bool),
    (image_size, offset): (i32, i64),
) -> b::Result<()> {
    let source = CompressedSource::Buffer { image_size, offset };
    let gl = ctx(cx, this)?;
    if let Some(upload) = gl.compressed_tex_sub_image(region, three_d, source) {
        gl.compressed_upload_from_buffer(upload);
    }
    Ok(())
}

/// `compressedTexImage2D` and `compressedTexImage3D` with a view (the
/// view, `srcOffset`, `srcLengthOverride`).
pub(crate) fn compressed_tex_image(
    cx: &mut Cx<'_>,
    this: Platform,
    (image, three_d): (CompressedImage, bool),
    (view, src_offset, length_override): (Gc<Object>, u64, u32),
) -> b::Result<()> {
    let (buffer, from, source) = compressed_view(cx, view, src_offset, length_override)?;
    let Some(upload) = ctx(cx, this)?.compressed_tex_image(image, three_d, source) else {
        return Ok(());
    };
    let bytes = cx.rt.buffer_range(buffer, from, upload.len)?;
    ctx(cx, this)?.compressed_upload(upload, &bytes);
    Ok(())
}

/// `compressedTexSubImage2D` and `compressedTexSubImage3D`, as
/// [`compressed_tex_image`].
pub(crate) fn compressed_tex_sub_image(
    cx: &mut Cx<'_>,
    this: Platform,
    (region, three_d): (CompressedRegion, bool),
    (view, src_offset, length_override): (Gc<Object>, u64, u32),
) -> b::Result<()> {
    let (buffer, from, source) = compressed_view(cx, view, src_offset, length_override)?;
    let Some(upload) = ctx(cx, this)?.compressed_tex_sub_image(region, three_d, source) else {
        return Ok(());
    };
    let bytes = cx.rt.buffer_range(buffer, from, upload.len)?;
    ctx(cx, this)?.compressed_upload(upload, &bytes);
    Ok(())
}
