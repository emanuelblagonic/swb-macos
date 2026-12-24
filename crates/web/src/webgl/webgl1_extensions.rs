//! The members of the extension objects of a WebGL 1 context whose
//! features WebGL 2 has (ADR 0180 section 6): `OES_vertex_array_object`,
//! `ANGLE_instanced_arrays` and `WEBGL_draw_buffers`. Each member calls
//! the member of `WebGL2RenderingContext` that has the feature, on the
//! extension's context. The table of the extensions and `getExtension`
//! are those of every extension (`extensions.rs`, `extension_bindings.rs`;
//! ADR 0183 section 1).
//!
//! The specifications are in the Khronos registry
//! (<https://registry.khronos.org/webgl/extensions/>); what Chromium does
//! is measured (probe case `webgl1-extensions`).

use swb_js::{Gc, Object};

use super::bindings::{self as w};
use super::extension_bindings::live_context_of as context;
use super::webgl1::Role;
use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::generated::web_gl2_rendering_context::WebGL2RenderingContextImpl as V2;
use crate::state::WebState;

impl g::oes_vertex_array_object::OESVertexArrayObjectImpl for WebState {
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

impl g::angle_instanced_arrays::ANGLEInstancedArraysImpl for WebState {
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

impl g::web_gl_draw_buffers::WebGLDrawBuffersImpl for WebState {
    /// `undefined drawBuffersWEBGL(sequence<GLenum> buffers)`.
    fn draw_buffers_webgl(cx: &mut Cx<'_>, this: Platform, buffers: Vec<u32>) -> b::Result<()> {
        match context(cx, this)? {
            Some(context) => <WebState as V2>::draw_buffers(cx, context, buffers),
            None => Ok(()),
        }
    }
}
