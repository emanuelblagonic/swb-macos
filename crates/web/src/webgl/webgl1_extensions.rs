//! The extension objects of a WebGL 1 context (ADR 0180 section 6):
//! `getExtension` and `getSupportedExtensions` for the extensions of
//! [`Extension`], and the members of their interfaces. Each member calls
//! the member of `WebGL2RenderingContext` that has the feature, on the
//! extension's context.
//!
//! The specifications are in the Khronos registry
//! (<https://registry.khronos.org/webgl/extensions/>); what Chromium does
//! is measured (probe case `webgl1-extensions`).

use swb_js::{ClassId, Gc, GenericData, Object, Tracer, Value};

use swb_gpu_ipc::ErrorCode;

use super::bindings::{self as w};
use super::webgl1::{Extension, Role};
use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::generated::web_gl2_rendering_context::WebGL2RenderingContextImpl as V2;
use crate::state::WebState;

/// The data of an extension object: its context object, and the key of
/// the context that enabled it (a restored context has another key, and
/// the extension objects of the lost one stay without effect).
struct ExtensionData {
    context: Gc<Object>,
    key: u64,
}

impl GenericData for ExtensionData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.object(self.context);
    }

    fn heap_size(&self) -> usize {
        0
    }
}

/// The class of the objects of `extension`.
fn class(extension: Extension) -> ClassId {
    match extension {
        Extension::VertexArrayObject => g::OES_VERTEX_ARRAY_OBJECT,
        Extension::InstancedArrays => g::ANGLE_INSTANCED_ARRAYS,
        Extension::ElementIndexUint => g::OES_ELEMENT_INDEX_UINT,
        Extension::StandardDerivatives => g::OES_STANDARD_DERIVATIVES,
        Extension::ShaderTextureLod => g::EXT_SHADER_TEXTURE_LOD,
        Extension::FragDepth => g::EXT_FRAG_DEPTH,
        Extension::DrawBuffers => g::WEBGL_DRAW_BUFFERS,
        Extension::BlendMinmax => g::EXT_BLEND_MINMAX,
        Extension::Srgb => g::EXT_S_RGB,
        Extension::DepthTexture => g::WEBGL_DEPTH_TEXTURE,
        Extension::FboRenderMipmap => g::OES_FBO_RENDER_MIPMAP,
    }
}

/// The names of the extensions that a WebGL 1 context has; none for a
/// WebGL 2 context (its extensions are not in this table).
pub(super) fn supported(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<String>> {
    if !w::ctx(cx, this)?.webgl1() {
        return Ok(Vec::new());
    }
    Ok(Extension::ALL
        .iter()
        .map(|(_, name)| (*name).to_owned())
        .collect())
}

/// `getExtension(name)` for the extensions of this table: enables the
/// extension and gives its object, the same at every call (WebGL 1
/// §5.14.14). `None` for another name, for a WebGL 2 context and for a
/// lost context.
pub(super) fn get(cx: &mut Cx<'_>, this: Platform, name: &str) -> b::Result<Option<Gc<Object>>> {
    let data = w::data(cx, this)?;
    if !data.ctx.webgl1() || !data.ctx.live() {
        return Ok(None);
    }
    let Some(extension) = Extension::of_name(name) else {
        return Ok(None);
    };
    if let Some((_, object)) = data.extensions.iter().find(|(e, _)| *e == extension) {
        return Ok(Some(*object));
    }
    data.ctx.enable(extension);
    let key = data.ctx.key();
    let realm = cx.realm();
    let context = this.object;
    let handle = cx.rt.alloc_host_data(ExtensionData { context, key })?;
    let object = cx.rt.new_host_object(realm, class(extension), handle)?;
    w::data(cx, this)?.extensions.push((extension, object));
    Ok(Some(object))
}

/// The context object of the extension object `this`. `None`, with
/// `INVALID_OPERATION` on the context, when the context was lost after
/// the extension was enabled.
fn context(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Platform>> {
    let (object, key) = {
        let data = b::glue::generic_data::<ExtensionData>(cx.rt, this)?;
        (data.context, data.key)
    };
    let Some((_, data)) = cx.rt.host_object(Value::Object(object)) else {
        return Ok(None);
    };
    let context = Platform { object, data };
    let ctx = w::ctx(cx, context)?;
    if ctx.key() != key || !ctx.live() {
        ctx.error(ErrorCode::InvalidOperation);
        return Ok(None);
    }
    Ok(Some(context))
}

impl g::oes_vertex_array_object::OES_vertex_array_objectImpl for WebState {
    /// `WebGLVertexArrayObjectOES createVertexArrayOES()`.
    fn create_vertex_array_oes(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::create_vertex_array(cx, context),
            None => w::invalidated(cx, g::WEB_GL_VERTEX_ARRAY_OBJECT_OES),
        }
    }

    /// `undefined deleteVertexArrayOES(WebGLVertexArrayObjectOES? arrayObject)`.
    fn delete_vertex_array_oes(
        cx: &mut Cx<'_>,
        this: Platform,
        array: Option<Platform>,
    ) -> b::Result<()> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::delete_vertex_array(cx, context, array),
            None => Ok(()),
        }
    }

    /// `GLboolean isVertexArrayOES(WebGLVertexArrayObjectOES? arrayObject)`.
    fn is_vertex_array_oes(
        cx: &mut Cx<'_>,
        this: Platform,
        array: Option<Platform>,
    ) -> b::Result<bool> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::is_vertex_array(cx, context, array),
            None => Ok(false),
        }
    }

    /// `undefined bindVertexArrayOES(WebGLVertexArrayObjectOES? arrayObject)`.
    fn bind_vertex_array_oes(
        cx: &mut Cx<'_>,
        this: Platform,
        array: Option<Platform>,
    ) -> b::Result<()> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::bind_vertex_array(cx, context, array),
            None => Ok(()),
        }
    }
}

impl g::angle_instanced_arrays::ANGLE_instanced_arraysImpl for WebState {
    /// `undefined drawArraysInstancedANGLE(GLenum mode, GLint first, GLsizei count, GLsizei primcount)`.
    fn draw_arrays_instanced_angle(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        first: i32,
        count: i32,
        primcount: i32,
    ) -> b::Result<()> {
        match context(cx, this)? {
            Some(context) => {
                <WebState as V2>::draw_arrays_instanced(cx, context, mode, first, count, primcount)
            }
            None => Ok(()),
        }
    }

    /// `undefined drawElementsInstancedANGLE(GLenum mode, GLsizei count, GLenum type, GLintptr offset, GLsizei primcount)`.
    fn draw_elements_instanced_angle(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        count: i32,
        type_: u32,
        offset: i64,
        primcount: i32,
    ) -> b::Result<()> {
        let Some(context) = context(cx, this)? else {
            return Ok(());
        };
        // `UNSIGNED_INT` only with `OES_element_index_uint`.
        let type_ = super::webgl1_members::only(cx, context, Role::IndexType, type_)?;
        <WebState as V2>::draw_elements_instanced(
            cx, context, mode, count, type_, offset, primcount,
        )
    }

    /// `undefined vertexAttribDivisorANGLE(GLuint index, GLuint divisor)`.
    fn vertex_attrib_divisor_angle(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        divisor: u32,
    ) -> b::Result<()> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::vertex_attrib_divisor(cx, context, index, divisor),
            None => Ok(()),
        }
    }
}

impl g::webgl_draw_buffers::WEBGL_draw_buffersImpl for WebState {
    /// `undefined drawBuffersWEBGL(sequence<GLenum> buffers)`.
    fn draw_buffers_webgl(cx: &mut Cx<'_>, this: Platform, buffers: Vec<u32>) -> b::Result<()> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::draw_buffers(cx, context, buffers),
            None => Ok(()),
        }
    }
}
