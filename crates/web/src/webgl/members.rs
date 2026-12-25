//! The members of `WebGL2RenderingContext`: the trait of the generated glue.
//! Each member delegates to `bindings.rs` or to the bindings file of its
//! area. No member is left under the rule for members that are not done
//! (ADR 0060 section 10; [`super::context::Context::not_done`] is the rule):
//! ADR 0180 and ADR 0181 brought the last ones.
//!
//! The file is not split: it is the one implementation of the generated
//! trait, each member is 3 to 10 lines that delegate to the other modules,
//! and a split by section would need a `mod` and an `impl` block for each
//! section without any gain in reading.

#![allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the members of the generated trait"
)]

use swb_js::{Gc, Object, Value};

use super::bindings as w;
use super::compressed::{CompressedImage, CompressedRegion};
use super::context::ObjectKind;
use super::draws::Elements;
use super::extension_bindings as x;
use super::framebuffer_bindings as fb;
use super::object_bindings as o;
use super::query_bindings as q;
use super::state::ClearInput;
use super::texture_bindings as tb;
use super::transform_feedback_bindings as tf;
use super::uniform_buffer_bindings as ub;
use super::uniforms::{Form, UniformData};
use super::uploads::{ImageSpec, Region};
use super::vertex::AttribInput;
use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::generated::types as t;
use crate::state::WebState;

impl g::web_gl2_rendering_context::WebGL2RenderingContextImpl for WebState {
    /// `readonly attribute (HTMLCanvasElement or OffscreenCanvas) canvas`.
    fn canvas(cx: &mut Cx<'_>, this: Platform) -> b::Result<t::HTMLCanvasElementOrOffscreenCanvas> {
        w::canvas(cx, this)
    }

    /// `readonly attribute GLsizei drawingBufferWidth`.
    fn drawing_buffer_width(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
        w::drawing_buffer_width(cx, this)
    }

    /// `readonly attribute GLsizei drawingBufferHeight`.
    fn drawing_buffer_height(cx: &mut Cx<'_>, this: Platform) -> b::Result<i32> {
        w::drawing_buffer_height(cx, this)
    }

    /// `readonly attribute GLenum drawingBufferFormat`.
    fn drawing_buffer_format(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        w::drawing_buffer_format(cx, this)
    }

    /// `attribute PredefinedColorSpace drawingBufferColorSpace`.
    fn drawing_buffer_color_space(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<t::PredefinedColorSpace> {
        w::drawing_buffer_color_space(cx, this)
    }

    /// `attribute PredefinedColorSpace drawingBufferColorSpace`.
    fn set_drawing_buffer_color_space(
        cx: &mut Cx<'_>,
        this: Platform,
        value: t::PredefinedColorSpace,
    ) -> b::Result<()> {
        w::set_drawing_buffer_color_space(cx, this, value)
    }

    /// `attribute PredefinedColorSpace unpackColorSpace`.
    fn unpack_color_space(cx: &mut Cx<'_>, this: Platform) -> b::Result<t::PredefinedColorSpace> {
        w::unpack_color_space(cx, this)
    }

    /// `attribute PredefinedColorSpace unpackColorSpace`.
    fn set_unpack_color_space(
        cx: &mut Cx<'_>,
        this: Platform,
        value: t::PredefinedColorSpace,
    ) -> b::Result<()> {
        w::set_unpack_color_space(cx, this, value)
    }

    /// `WebGLContextAttributes? getContextAttributes()`.
    fn get_context_attributes(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<Option<t::WebGLContextAttributes>> {
        w::get_context_attributes(cx, this)
    }

    /// `boolean isContextLost()`.
    fn is_context_lost(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        w::is_context_lost(cx, this)
    }

    /// `sequence<DOMString>? getSupportedExtensions()`.
    fn get_supported_extensions(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Vec<String>>> {
        x::get_supported_extensions(cx, this)
    }

    /// `object? getExtension(DOMString name)`.
    fn get_extension(
        cx: &mut Cx<'_>,
        this: Platform,
        name: String,
    ) -> b::Result<Option<Gc<Object>>> {
        x::get_extension(cx, this, &name)
    }

    /// `undefined drawingBufferStorage(GLenum sizedFormat, unsigned long width, unsigned long height)`.
    fn drawing_buffer_storage(
        cx: &mut Cx<'_>,
        this: Platform,
        sized_format: u32,
        width: u32,
        height: u32,
    ) -> b::Result<()> {
        w::drawing_buffer_storage(cx, this, sized_format, [width, height])
    }

    /// `undefined activeTexture(GLenum texture)`
    fn active_texture(cx: &mut Cx<'_>, this: Platform, texture: u32) -> b::Result<()> {
        w::active_texture(cx, this, texture)
    }

    /// `undefined attachShader(WebGLProgram program, WebGLShader shader)`
    fn attach_shader(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        shader: Platform,
    ) -> b::Result<()> {
        o::attach_shader(cx, this, program, shader)
    }

    /// `undefined bindAttribLocation(WebGLProgram program, GLuint index, DOMString name)`
    fn bind_attrib_location(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        index: u32,
        name: String,
    ) -> b::Result<()> {
        o::bind_attrib_location(cx, this, program, index, &name)
    }

    /// `undefined bindBuffer(GLenum target, WebGLBuffer? buffer)`.
    fn bind_buffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        buffer: Option<Platform>,
    ) -> b::Result<()> {
        w::bind_buffer(cx, this, target, buffer)
    }

    /// `undefined bindFramebuffer(GLenum target, WebGLFramebuffer? framebuffer)`
    fn bind_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        framebuffer: Option<Platform>,
    ) -> b::Result<()> {
        fb::bind_framebuffer(cx, this, target, framebuffer)
    }

    /// `undefined bindRenderbuffer(GLenum target, WebGLRenderbuffer? renderbuffer)`: not done.
    fn bind_renderbuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        renderbuffer: Option<Platform>,
    ) -> b::Result<()> {
        fb::bind_renderbuffer(cx, this, target, renderbuffer)
    }

    /// `undefined bindTexture(GLenum target, WebGLTexture? texture)`
    fn bind_texture(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        texture: Option<Platform>,
    ) -> b::Result<()> {
        tb::bind_texture(cx, this, target, texture)
    }

    /// `undefined blendColor(GLclampf red, GLclampf green, GLclampf blue, GLclampf alpha)`.
    fn blend_color(
        cx: &mut Cx<'_>,
        this: Platform,
        red: f32,
        green: f32,
        blue: f32,
        alpha: f32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.blend_color([red, green, blue, alpha]);
        Ok(())
    }

    /// `undefined blendEquation(GLenum mode)`.
    fn blend_equation(cx: &mut Cx<'_>, this: Platform, mode: u32) -> b::Result<()> {
        w::ctx(cx, this)?.blend_equation(mode, mode);
        Ok(())
    }

    /// `undefined blendEquationSeparate(GLenum modeRGB, GLenum modeAlpha)`.
    fn blend_equation_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        mode_rgb: u32,
        mode_alpha: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.blend_equation(mode_rgb, mode_alpha);
        Ok(())
    }

    /// `undefined blendFunc(GLenum sfactor, GLenum dfactor)`.
    fn blend_func(cx: &mut Cx<'_>, this: Platform, sfactor: u32, dfactor: u32) -> b::Result<()> {
        w::blend_func(cx, this, sfactor, dfactor)
    }

    /// `undefined blendFuncSeparate(GLenum srcRGB, GLenum dstRGB, GLenum srcAlpha, GLenum dstAlpha)`.
    fn blend_func_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        src_rgb: u32,
        dst_rgb: u32,
        src_alpha: u32,
        dst_alpha: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.blend_func_separate([src_rgb, dst_rgb, src_alpha, dst_alpha]);
        Ok(())
    }

    /// `GLenum checkFramebufferStatus(GLenum target)`
    fn check_framebuffer_status(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<u32> {
        w::check_framebuffer_status(cx, this, target)
    }

    /// `undefined clear(GLbitfield mask)`.
    fn clear(cx: &mut Cx<'_>, this: Platform, mask: u32) -> b::Result<()> {
        w::clear(cx, this, mask)
    }

    /// `undefined clearColor(GLclampf red, GLclampf green, GLclampf blue, GLclampf alpha)`.
    fn clear_color(
        cx: &mut Cx<'_>,
        this: Platform,
        red: f32,
        green: f32,
        blue: f32,
        alpha: f32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.clear_color([red, green, blue, alpha]);
        Ok(())
    }

    /// `undefined clearDepth(GLclampf depth)`.
    fn clear_depth(cx: &mut Cx<'_>, this: Platform, depth: f32) -> b::Result<()> {
        w::ctx(cx, this)?.clear_depth(depth);
        Ok(())
    }

    /// `undefined clearStencil(GLint s)`.
    fn clear_stencil(cx: &mut Cx<'_>, this: Platform, s: i32) -> b::Result<()> {
        w::ctx(cx, this)?.clear_stencil(s);
        Ok(())
    }

    /// `undefined colorMask(GLboolean red, GLboolean green, GLboolean blue, GLboolean alpha)`.
    fn color_mask(
        cx: &mut Cx<'_>,
        this: Platform,
        red: bool,
        green: bool,
        blue: bool,
        alpha: bool,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.color_mask([red, green, blue, alpha]);
        Ok(())
    }

    /// `undefined compileShader(WebGLShader shader)`
    fn compile_shader(cx: &mut Cx<'_>, this: Platform, shader: Platform) -> b::Result<()> {
        o::compile_shader(cx, this, shader)
    }

    /// `undefined copyTexImage2D(GLenum target, GLint level, GLenum internalformat, GLint x, GLint y, GLsizei width, GLsizei height, GLint border)`
    fn copy_tex_image2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        border: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.copy_tex_image_2d(
            target,
            level,
            internalformat,
            [x, y, width, height],
            border,
        );
        Ok(())
    }

    /// `undefined copyTexSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint x, GLint y, GLsizei width, GLsizei height)`
    fn copy_tex_sub_image2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
        };
        w::ctx(cx, this)?.copy_tex_sub_image(target, region, [x, y], false);
        Ok(())
    }

    /// `WebGLBuffer createBuffer()`.
    fn create_buffer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        w::create_buffer(cx, this)
    }

    /// `WebGLFramebuffer createFramebuffer()`
    fn create_framebuffer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        fb::create_framebuffer(cx, this)
    }

    /// `WebGLProgram createProgram()`
    fn create_program(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        o::create_program(cx, this)
    }

    /// `WebGLRenderbuffer createRenderbuffer()`: not done.
    fn create_renderbuffer(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        fb::create_renderbuffer(cx, this)
    }

    /// `WebGLShader? createShader(GLenum type)`
    fn create_shader(cx: &mut Cx<'_>, this: Platform, type_: u32) -> b::Result<Option<Gc<Object>>> {
        o::create_shader(cx, this, type_)
    }

    /// `WebGLTexture createTexture()`
    fn create_texture(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        tb::create_texture(cx, this)
    }

    /// `undefined cullFace(GLenum mode)`.
    fn cull_face(cx: &mut Cx<'_>, this: Platform, mode: u32) -> b::Result<()> {
        w::ctx(cx, this)?.cull_face(mode);
        Ok(())
    }

    /// `undefined deleteBuffer(WebGLBuffer? buffer)`.
    fn delete_buffer(cx: &mut Cx<'_>, this: Platform, buffer: Option<Platform>) -> b::Result<()> {
        w::delete_buffer(cx, this, buffer)
    }

    /// `undefined deleteFramebuffer(WebGLFramebuffer? framebuffer)`
    fn delete_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        framebuffer: Option<Platform>,
    ) -> b::Result<()> {
        o::delete(cx, this, framebuffer, ObjectKind::Framebuffer)
    }

    /// `undefined deleteProgram(WebGLProgram? program)`
    fn delete_program(cx: &mut Cx<'_>, this: Platform, program: Option<Platform>) -> b::Result<()> {
        o::delete(cx, this, program, ObjectKind::Program)
    }

    /// `undefined deleteRenderbuffer(WebGLRenderbuffer? renderbuffer)`: not done.
    fn delete_renderbuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        renderbuffer: Option<Platform>,
    ) -> b::Result<()> {
        o::delete(cx, this, renderbuffer, ObjectKind::Renderbuffer)
    }

    /// `undefined deleteShader(WebGLShader? shader)`
    fn delete_shader(cx: &mut Cx<'_>, this: Platform, shader: Option<Platform>) -> b::Result<()> {
        o::delete(cx, this, shader, ObjectKind::Shader)
    }

    /// `undefined deleteTexture(WebGLTexture? texture)`
    fn delete_texture(cx: &mut Cx<'_>, this: Platform, texture: Option<Platform>) -> b::Result<()> {
        o::delete(cx, this, texture, ObjectKind::Texture)
    }

    /// `undefined depthFunc(GLenum func)`.
    fn depth_func(cx: &mut Cx<'_>, this: Platform, func: u32) -> b::Result<()> {
        w::ctx(cx, this)?.depth_func(func);
        Ok(())
    }

    /// `undefined depthMask(GLboolean flag)`.
    fn depth_mask(cx: &mut Cx<'_>, this: Platform, flag: bool) -> b::Result<()> {
        w::depth_mask(cx, this, flag)
    }

    /// `undefined depthRange(GLclampf zNear, GLclampf zFar)`.
    fn depth_range(cx: &mut Cx<'_>, this: Platform, z_near: f32, z_far: f32) -> b::Result<()> {
        w::ctx(cx, this)?.depth_range(z_near, z_far);
        Ok(())
    }

    /// `undefined detachShader(WebGLProgram program, WebGLShader shader)`
    fn detach_shader(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        shader: Platform,
    ) -> b::Result<()> {
        o::detach_shader(cx, this, program, shader)
    }

    /// `undefined disable(GLenum cap)`.
    fn disable(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<()> {
        w::disable(cx, this, cap)
    }

    /// `undefined disableVertexAttribArray(GLuint index)`.
    fn disable_vertex_attrib_array(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<()> {
        w::disable_vertex_attrib_array(cx, this, index)
    }

    /// `undefined drawArrays(GLenum mode, GLint first, GLsizei count)`
    fn draw_arrays(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        first: i32,
        count: i32,
    ) -> b::Result<()> {
        w::draw_arrays(cx, this, mode, first, count)
    }

    /// `undefined drawElements(GLenum mode, GLsizei count, GLenum type, GLintptr offset)`
    fn draw_elements(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        count: i32,
        type_: u32,
        offset: i64,
    ) -> b::Result<()> {
        w::draw_elements(cx, this, mode, count, type_, offset)
    }

    /// `undefined enable(GLenum cap)`.
    fn enable(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<()> {
        w::enable(cx, this, cap)
    }

    /// `undefined enableVertexAttribArray(GLuint index)`.
    fn enable_vertex_attrib_array(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<()> {
        w::enable_vertex_attrib_array(cx, this, index)
    }

    /// `undefined finish()`.
    fn finish(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        w::finish(cx, this)
    }

    /// `undefined flush()`.
    fn flush(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        w::flush(cx, this)
    }

    /// `undefined framebufferRenderbuffer(GLenum target, GLenum attachment, GLenum renderbuffertarget, WebGLRenderbuffer? renderbuffer)`: not done.
    fn framebuffer_renderbuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        renderbuffertarget: u32,
        renderbuffer: Option<Platform>,
    ) -> b::Result<()> {
        fb::framebuffer_renderbuffer(
            cx,
            this,
            (target, attachment, renderbuffertarget),
            renderbuffer,
        )
    }

    /// `undefined framebufferTexture2D(GLenum target, GLenum attachment, GLenum textarget, WebGLTexture? texture, GLint level)`
    fn framebuffer_texture2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        textarget: u32,
        texture: Option<Platform>,
        level: i32,
    ) -> b::Result<()> {
        fb::framebuffer_texture_2d(cx, this, target, attachment, textarget, texture, level)
    }

    /// `undefined frontFace(GLenum mode)`.
    fn front_face(cx: &mut Cx<'_>, this: Platform, mode: u32) -> b::Result<()> {
        w::ctx(cx, this)?.front_face(mode);
        Ok(())
    }

    /// `undefined generateMipmap(GLenum target)`
    fn generate_mipmap(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<()> {
        w::generate_mipmap(cx, this, target)
    }

    /// `WebGLActiveInfo? getActiveAttrib(WebGLProgram program, GLuint index)`
    fn get_active_attrib(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        index: u32,
    ) -> b::Result<Option<Gc<Object>>> {
        o::get_active_attrib(cx, this, program, index)
    }

    /// `WebGLActiveInfo? getActiveUniform(WebGLProgram program, GLuint index)`
    fn get_active_uniform(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        index: u32,
    ) -> b::Result<Option<Gc<Object>>> {
        o::get_active_uniform(cx, this, program, index)
    }

    /// `sequence<WebGLShader>? getAttachedShaders(WebGLProgram program)`
    fn get_attached_shaders(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
    ) -> b::Result<Option<Vec<Gc<Object>>>> {
        o::get_attached_shaders(cx, this, program)
    }

    /// `GLint getAttribLocation(WebGLProgram program, DOMString name)`
    fn get_attrib_location(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        name: String,
    ) -> b::Result<i32> {
        o::get_attrib_location(cx, this, program, &name)
    }

    /// `any getBufferParameter(GLenum target, GLenum pname)`.
    fn get_buffer_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Value> {
        w::get_buffer_parameter(cx, this, target, pname)
    }

    /// `any getParameter(GLenum pname)`.
    fn get_parameter(cx: &mut Cx<'_>, this: Platform, pname: u32) -> b::Result<Value> {
        w::get_parameter(cx, this, pname)
    }

    /// `GLenum getError()`.
    fn get_error(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        w::get_error(cx, this)
    }

    /// `any getFramebufferAttachmentParameter(GLenum target, GLenum attachment, GLenum pname)`
    fn get_framebuffer_attachment_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        pname: u32,
    ) -> b::Result<Value> {
        fb::get_framebuffer_attachment_parameter(cx, this, target, attachment, pname)
    }

    /// `any getProgramParameter(WebGLProgram program, GLenum pname)`
    fn get_program_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        pname: u32,
    ) -> b::Result<Value> {
        o::get_program_parameter(cx, this, program, pname)
    }

    /// `DOMString? getProgramInfoLog(WebGLProgram program)`
    fn get_program_info_log(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
    ) -> b::Result<Option<String>> {
        o::get_program_info_log(cx, this, program)
    }

    /// `any getRenderbufferParameter(GLenum target, GLenum pname)`: not done.
    fn get_renderbuffer_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Value> {
        fb::get_renderbuffer_parameter(cx, this, target, pname)
    }

    /// `any getShaderParameter(WebGLShader shader, GLenum pname)`
    fn get_shader_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        shader: Platform,
        pname: u32,
    ) -> b::Result<Value> {
        o::get_shader_parameter(cx, this, shader, pname)
    }

    /// `WebGLShaderPrecisionFormat? getShaderPrecisionFormat(GLenum shadertype, GLenum precisiontype)`
    fn get_shader_precision_format(
        cx: &mut Cx<'_>,
        this: Platform,
        shadertype: u32,
        precisiontype: u32,
    ) -> b::Result<Option<Gc<Object>>> {
        tb::get_shader_precision_format(cx, this, shadertype, precisiontype)
    }

    /// `DOMString? getShaderInfoLog(WebGLShader shader)`
    fn get_shader_info_log(
        cx: &mut Cx<'_>,
        this: Platform,
        shader: Platform,
    ) -> b::Result<Option<String>> {
        o::get_shader_info_log(cx, this, shader)
    }

    /// `DOMString? getShaderSource(WebGLShader shader)`
    fn get_shader_source(
        cx: &mut Cx<'_>,
        this: Platform,
        shader: Platform,
    ) -> b::Result<Option<String>> {
        o::get_shader_source(cx, this, shader)
    }

    /// `any getTexParameter(GLenum target, GLenum pname)`
    fn get_tex_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Value> {
        w::get_tex_parameter(cx, this, target, pname)
    }

    /// `any getUniform(WebGLProgram program, WebGLUniformLocation location)`
    fn get_uniform(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        location: Platform,
    ) -> b::Result<Value> {
        o::get_uniform(cx, this, program, location)
    }

    /// `WebGLUniformLocation? getUniformLocation(WebGLProgram program, DOMString name)`
    fn get_uniform_location(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        name: String,
    ) -> b::Result<Option<Gc<Object>>> {
        o::get_uniform_location(cx, this, program, &name)
    }

    /// `any getVertexAttrib(GLuint index, GLenum pname)`.
    fn get_vertex_attrib(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        pname: u32,
    ) -> b::Result<Value> {
        w::get_vertex_attrib(cx, this, index, pname)
    }

    /// `GLintptr getVertexAttribOffset(GLuint index, GLenum pname)`.
    fn get_vertex_attrib_offset(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        pname: u32,
    ) -> b::Result<i64> {
        w::get_vertex_attrib_offset(cx, this, index, pname)
    }

    /// `undefined hint(GLenum target, GLenum mode)`.
    fn hint(cx: &mut Cx<'_>, this: Platform, target: u32, mode: u32) -> b::Result<()> {
        w::ctx(cx, this)?.hint(target, mode);
        Ok(())
    }

    /// `GLboolean isBuffer(WebGLBuffer? buffer)`.
    fn is_buffer(cx: &mut Cx<'_>, this: Platform, buffer: Option<Platform>) -> b::Result<bool> {
        w::is_buffer(cx, this, buffer)
    }

    /// `GLboolean isEnabled(GLenum cap)`.
    fn is_enabled(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<bool> {
        w::is_enabled(cx, this, cap)
    }

    /// `GLboolean isFramebuffer(WebGLFramebuffer? framebuffer)`
    fn is_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        framebuffer: Option<Platform>,
    ) -> b::Result<bool> {
        o::is(cx, this, framebuffer, ObjectKind::Framebuffer)
    }

    /// `GLboolean isProgram(WebGLProgram? program)`
    fn is_program(cx: &mut Cx<'_>, this: Platform, program: Option<Platform>) -> b::Result<bool> {
        o::is(cx, this, program, ObjectKind::Program)
    }

    /// `GLboolean isRenderbuffer(WebGLRenderbuffer? renderbuffer)`: not done.
    fn is_renderbuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        renderbuffer: Option<Platform>,
    ) -> b::Result<bool> {
        o::is(cx, this, renderbuffer, ObjectKind::Renderbuffer)
    }

    /// `GLboolean isShader(WebGLShader? shader)`
    fn is_shader(cx: &mut Cx<'_>, this: Platform, shader: Option<Platform>) -> b::Result<bool> {
        o::is(cx, this, shader, ObjectKind::Shader)
    }

    /// `GLboolean isTexture(WebGLTexture? texture)`
    fn is_texture(cx: &mut Cx<'_>, this: Platform, texture: Option<Platform>) -> b::Result<bool> {
        o::is(cx, this, texture, ObjectKind::Texture)
    }

    /// `undefined lineWidth(GLfloat width)`.
    fn line_width(cx: &mut Cx<'_>, this: Platform, width: f32) -> b::Result<()> {
        w::ctx(cx, this)?.line_width(width);
        Ok(())
    }

    /// `undefined linkProgram(WebGLProgram program)`
    fn link_program(cx: &mut Cx<'_>, this: Platform, program: Platform) -> b::Result<()> {
        o::link_program(cx, this, program)
    }

    /// `undefined pixelStorei(GLenum pname, GLint param)`
    fn pixel_storei(cx: &mut Cx<'_>, this: Platform, pname: u32, param: i32) -> b::Result<()> {
        w::pixel_storei(cx, this, pname, param)
    }

    /// `undefined polygonOffset(GLfloat factor, GLfloat units)`.
    fn polygon_offset(cx: &mut Cx<'_>, this: Platform, factor: f32, units: f32) -> b::Result<()> {
        w::ctx(cx, this)?.polygon_offset(factor, units);
        Ok(())
    }

    /// `undefined renderbufferStorage(GLenum target, GLenum internalformat, GLsizei width, GLsizei height)`: not done.
    fn renderbuffer_storage(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        internalformat: u32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.renderbuffer_storage(target, 0, internalformat, [width, height], false);
        Ok(())
    }

    /// `undefined sampleCoverage(GLclampf value, GLboolean invert)`.
    fn sample_coverage(cx: &mut Cx<'_>, this: Platform, value: f32, invert: bool) -> b::Result<()> {
        w::ctx(cx, this)?.sample_coverage(value, invert);
        Ok(())
    }

    /// `undefined scissor(GLint x, GLint y, GLsizei width, GLsizei height)`.
    fn scissor(
        cx: &mut Cx<'_>,
        this: Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.scissor(x, y, width, height);
        Ok(())
    }

    /// `undefined shaderSource(WebGLShader shader, DOMString source)`
    fn shader_source(
        cx: &mut Cx<'_>,
        this: Platform,
        shader: Platform,
        source: String,
    ) -> b::Result<()> {
        o::shader_source(cx, this, shader, source)
    }

    /// `undefined stencilFunc(GLenum func, GLint ref, GLuint mask)`.
    fn stencil_func(
        cx: &mut Cx<'_>,
        this: Platform,
        func: u32,
        ref_: i32,
        mask: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.stencil_func(None, func, ref_, mask);
        Ok(())
    }

    /// `undefined stencilFuncSeparate(GLenum face, GLenum func, GLint ref, GLuint mask)`.
    fn stencil_func_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        face: u32,
        func: u32,
        ref_: i32,
        mask: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.stencil_func(Some(face), func, ref_, mask);
        Ok(())
    }

    /// `undefined stencilMask(GLuint mask)`.
    fn stencil_mask(cx: &mut Cx<'_>, this: Platform, mask: u32) -> b::Result<()> {
        w::ctx(cx, this)?.stencil_mask(None, mask);
        Ok(())
    }

    /// `undefined stencilMaskSeparate(GLenum face, GLuint mask)`.
    fn stencil_mask_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        face: u32,
        mask: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.stencil_mask(Some(face), mask);
        Ok(())
    }

    /// `undefined stencilOp(GLenum fail, GLenum zfail, GLenum zpass)`.
    fn stencil_op(
        cx: &mut Cx<'_>,
        this: Platform,
        fail: u32,
        zfail: u32,
        zpass: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.stencil_op(None, [fail, zfail, zpass]);
        Ok(())
    }

    /// `undefined stencilOpSeparate(GLenum face, GLenum fail, GLenum zfail, GLenum zpass)`.
    fn stencil_op_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        face: u32,
        fail: u32,
        zfail: u32,
        zpass: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.stencil_op(Some(face), [fail, zfail, zpass]);
        Ok(())
    }

    /// `undefined texParameterf(GLenum target, GLenum pname, GLfloat param)`
    fn tex_parameterf(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
        param: f32,
    ) -> b::Result<()> {
        w::tex_parameter(cx, this, target, pname, f64::from(param), true)
    }

    /// `undefined texParameteri(GLenum target, GLenum pname, GLint param)`
    fn tex_parameteri(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
        param: i32,
    ) -> b::Result<()> {
        w::tex_parameter(cx, this, target, pname, f64::from(param), false)
    }

    /// `undefined uniform1f(WebGLUniformLocation? location, GLfloat x)`
    fn uniform1f(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: f32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(1),
            Some(UniformData::Float(vec![x])),
        )
    }

    /// `undefined uniform2f(WebGLUniformLocation? location, GLfloat x, GLfloat y)`
    fn uniform2f(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: f32,
        y: f32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(2),
            Some(UniformData::Float(vec![x, y])),
        )
    }

    /// `undefined uniform3f(WebGLUniformLocation? location, GLfloat x, GLfloat y, GLfloat z)`
    fn uniform3f(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: f32,
        y: f32,
        z: f32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(3),
            Some(UniformData::Float(vec![x, y, z])),
        )
    }

    /// `undefined uniform4f(WebGLUniformLocation? location, GLfloat x, GLfloat y, GLfloat z, GLfloat w)`
    fn uniform4f(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: f32,
        y: f32,
        z: f32,
        w: f32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(4),
            Some(UniformData::Float(vec![x, y, z, w])),
        )
    }

    /// `undefined uniform1i(WebGLUniformLocation? location, GLint x)`
    fn uniform1i(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: i32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(1),
            Some(UniformData::Int(vec![x])),
        )
    }

    /// `undefined uniform2i(WebGLUniformLocation? location, GLint x, GLint y)`
    fn uniform2i(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: i32,
        y: i32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(2),
            Some(UniformData::Int(vec![x, y])),
        )
    }

    /// `undefined uniform3i(WebGLUniformLocation? location, GLint x, GLint y, GLint z)`
    fn uniform3i(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: i32,
        y: i32,
        z: i32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(3),
            Some(UniformData::Int(vec![x, y, z])),
        )
    }

    /// `undefined uniform4i(WebGLUniformLocation? location, GLint x, GLint y, GLint z, GLint w)`
    fn uniform4i(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        x: i32,
        y: i32,
        z: i32,
        w: i32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(4),
            Some(UniformData::Int(vec![x, y, z, w])),
        )
    }

    /// `undefined useProgram(WebGLProgram? program)`
    fn use_program(cx: &mut Cx<'_>, this: Platform, program: Option<Platform>) -> b::Result<()> {
        o::use_program(cx, this, program)
    }

    /// `undefined validateProgram(WebGLProgram program)`
    fn validate_program(cx: &mut Cx<'_>, this: Platform, program: Platform) -> b::Result<()> {
        o::validate_program(cx, this, program)
    }

    /// `undefined vertexAttrib1f(GLuint index, GLfloat x)`.
    fn vertex_attrib1f(cx: &mut Cx<'_>, this: Platform, index: u32, x: f32) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Float(vec![x], 1));
        Ok(())
    }

    /// `undefined vertexAttrib2f(GLuint index, GLfloat x, GLfloat y)`.
    fn vertex_attrib2f(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        x: f32,
        y: f32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Float(vec![x, y], 2));
        Ok(())
    }

    /// `undefined vertexAttrib3f(GLuint index, GLfloat x, GLfloat y, GLfloat z)`.
    fn vertex_attrib3f(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        x: f32,
        y: f32,
        z: f32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Float(vec![x, y, z], 3));
        Ok(())
    }

    /// `undefined vertexAttrib4f(GLuint index, GLfloat x, GLfloat y, GLfloat z, GLfloat w)`.
    fn vertex_attrib4f(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        x: f32,
        y: f32,
        z: f32,
        w: f32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Float(vec![x, y, z, w], 4));
        Ok(())
    }

    /// `undefined vertexAttrib1fv(GLuint index, Float32List values)`.
    fn vertex_attrib1fv(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        values: t::ObjectOrUnrestrictedFloatSequence,
    ) -> b::Result<()> {
        o::vertex_attrib_fv(cx, this, index, 1, values)
    }

    /// `undefined vertexAttrib2fv(GLuint index, Float32List values)`.
    fn vertex_attrib2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        values: t::ObjectOrUnrestrictedFloatSequence,
    ) -> b::Result<()> {
        o::vertex_attrib_fv(cx, this, index, 2, values)
    }

    /// `undefined vertexAttrib3fv(GLuint index, Float32List values)`.
    fn vertex_attrib3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        values: t::ObjectOrUnrestrictedFloatSequence,
    ) -> b::Result<()> {
        o::vertex_attrib_fv(cx, this, index, 3, values)
    }

    /// `undefined vertexAttrib4fv(GLuint index, Float32List values)`.
    fn vertex_attrib4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        values: t::ObjectOrUnrestrictedFloatSequence,
    ) -> b::Result<()> {
        o::vertex_attrib_fv(cx, this, index, 4, values)
    }

    /// `undefined vertexAttribPointer(GLuint index, GLint size, GLenum type, GLboolean normalized, GLsizei stride, GLintptr offset)`.
    fn vertex_attrib_pointer(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        size: i32,
        type_: u32,
        normalized: bool,
        stride: i32,
        offset: i64,
    ) -> b::Result<()> {
        w::vertex_attrib_pointer(cx, this, index, size, type_, normalized, stride, offset)
    }

    /// `undefined viewport(GLint x, GLint y, GLsizei width, GLsizei height)`.
    fn viewport(
        cx: &mut Cx<'_>,
        this: Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        w::viewport(cx, this, x, y, width, height)
    }

    /// `Promise<undefined> makeXRCompatible()`.
    fn make_xr_compatible(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        w::make_xr_compatible(cx, this)
    }

    /// `undefined copyBufferSubData(GLenum readTarget, GLenum writeTarget, GLintptr readOffset, GLintptr writeOffset, GLsizeiptr size)`.
    fn copy_buffer_sub_data(
        cx: &mut Cx<'_>,
        this: Platform,
        read_target: u32,
        write_target: u32,
        read_offset: i64,
        write_offset: i64,
        size: i64,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.copy_buffer_sub_data(
            [read_target, write_target],
            read_offset,
            write_offset,
            size,
        );
        Ok(())
    }

    /// `undefined getBufferSubData(GLenum target, GLintptr srcByteOffset, object dstBuffer, optional unsigned long long dstOffset, optional GLuint length)`.
    fn get_buffer_sub_data(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        src_byte_offset: i64,
        dst_buffer: Gc<Object>,
        dst_offset: u64,
        length: u32,
    ) -> b::Result<()> {
        o::get_buffer_sub_data(
            cx,
            this,
            (target, src_byte_offset),
            dst_buffer,
            (dst_offset, length),
        )
    }

    /// `undefined blitFramebuffer(GLint srcX0, GLint srcY0, GLint srcX1, GLint srcY1, GLint dstX0, GLint dstY0, GLint dstX1, GLint dstY1, GLbitfield mask, GLenum filter)`: not done.
    fn blit_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        src_x0: i32,
        src_y0: i32,
        src_x1: i32,
        src_y1: i32,
        dst_x0: i32,
        dst_y0: i32,
        dst_x1: i32,
        dst_y1: i32,
        mask: u32,
        filter: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.blit_framebuffer(
            [src_x0, src_y0, src_x1, src_y1],
            [dst_x0, dst_y0, dst_x1, dst_y1],
            mask,
            filter,
        );
        Ok(())
    }

    /// `undefined framebufferTextureLayer(GLenum target, GLenum attachment, WebGLTexture? texture, GLint level, GLint layer)`: not done.
    fn framebuffer_texture_layer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        texture: Option<Platform>,
        level: i32,
        layer: i32,
    ) -> b::Result<()> {
        fb::framebuffer_texture_layer(cx, this, (target, attachment), texture, level, layer)
    }

    /// `undefined invalidateFramebuffer(GLenum target, sequence<GLenum> attachments)`: not done.
    fn invalidate_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachments: Vec<u32>,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.invalidate_framebuffer(target, &attachments, None);
        Ok(())
    }

    /// `undefined invalidateSubFramebuffer(GLenum target, sequence<GLenum> attachments, GLint x, GLint y, GLsizei width, GLsizei height)`: not done.
    fn invalidate_sub_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachments: Vec<u32>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.invalidate_framebuffer(target, &attachments, Some([x, y, width, height]));
        Ok(())
    }

    /// `undefined readBuffer(GLenum src)`
    fn read_buffer(cx: &mut Cx<'_>, this: Platform, src: u32) -> b::Result<()> {
        w::read_buffer(cx, this, src)
    }

    /// `any getInternalformatParameter(GLenum target, GLenum internalformat, GLenum pname)`: not done.
    fn get_internalformat_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        internalformat: u32,
        pname: u32,
    ) -> b::Result<Value> {
        fb::get_internalformat_parameter(cx, this, (target, internalformat), pname)
    }

    /// `undefined renderbufferStorageMultisample(GLenum target, GLsizei samples, GLenum internalformat, GLsizei width, GLsizei height)`: not done.
    fn renderbuffer_storage_multisample(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        samples: i32,
        internalformat: u32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.renderbuffer_storage(
            target,
            samples,
            internalformat,
            [width, height],
            true,
        );
        Ok(())
    }

    /// `undefined texStorage2D(GLenum target, GLsizei levels, GLenum internalformat, GLsizei width, GLsizei height)`
    fn tex_storage2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        levels: i32,
        internalformat: u32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        w::tex_storage_2d(cx, this, target, levels, internalformat, width, height)
    }

    /// `undefined texStorage3D(GLenum target, GLsizei levels, GLenum internalformat, GLsizei width, GLsizei height, GLsizei depth)`
    fn tex_storage3_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        levels: i32,
        internalformat: u32,
        width: i32,
        height: i32,
        depth: i32,
    ) -> b::Result<()> {
        w::tex_storage_3d(
            cx,
            this,
            target,
            levels,
            internalformat,
            [width, height, depth],
        )
    }

    /// `undefined texImage3D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLsizei depth, GLint border, GLenum format, GLenum type, GLintptr pboOffset)`: not done.
    fn tex_image3_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        format: u32,
        type_: u32,
        pbo_offset: i64,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, depth],
            border,
            format,
            kind: type_,
        };
        w::ctx(cx, this)?.tex_image_from_buffer(spec, true, pbo_offset);
        Ok(())
    }

    /// `undefined texImage3D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLsizei depth, GLint border, GLenum format, GLenum type, TexImageSource source)`
    fn tex_image3_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        format: u32,
        type_: u32,
        source: super::texture_bindings::Source,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, depth],
            border,
            format,
            kind: type_,
        };
        tb::tex_image_source(cx, this, (spec, true), true, &source)
    }

    /// `undefined texImage3D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLsizei depth, GLint border, GLenum format, GLenum type, object? srcData)`
    fn tex_image3_d_3(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        format: u32,
        type_: u32,
        src_data: Option<Gc<Object>>,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, depth],
            border,
            format,
            kind: type_,
        };
        tb::tex_image_view(cx, this, (spec, true), src_data, 0)
    }

    /// `undefined texImage3D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLsizei depth, GLint border, GLenum format, GLenum type, object srcData, unsigned long long srcOffset)`
    fn tex_image3_d_4(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        format: u32,
        type_: u32,
        src_data: Gc<Object>,
        src_offset: u64,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, depth],
            border,
            format,
            kind: type_,
        };
        tb::tex_image_view(cx, this, (spec, true), Some(src_data), src_offset)
    }

    /// `undefined texSubImage3D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint zoffset, GLsizei width, GLsizei height, GLsizei depth, GLenum format, GLenum type, GLintptr pboOffset)`: not done.
    fn tex_sub_image3_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        zoffset: i32,
        width: i32,
        height: i32,
        depth: i32,
        format: u32,
        type_: u32,
        pbo_offset: i64,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, zoffset],
            size: [width, height, depth],
        };
        let pair = (format, type_);
        w::ctx(cx, this)?.tex_sub_image_from_buffer(target, region, pair, true, pbo_offset);
        Ok(())
    }

    /// `undefined texSubImage3D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint zoffset, GLsizei width, GLsizei height, GLsizei depth, GLenum format, GLenum type, TexImageSource source)`
    fn tex_sub_image3_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        zoffset: i32,
        width: i32,
        height: i32,
        depth: i32,
        format: u32,
        type_: u32,
        source: super::texture_bindings::Source,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, zoffset],
            size: [width, height, depth],
        };
        tb::tex_sub_image_source(
            cx,
            this,
            (target, region, true),
            ((format, type_), true),
            &source,
        )
    }

    /// `undefined texSubImage3D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint zoffset, GLsizei width, GLsizei height, GLsizei depth, GLenum format, GLenum type, object? srcData, optional unsigned long long srcOffset)`
    fn tex_sub_image3_d_3(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        zoffset: i32,
        width: i32,
        height: i32,
        depth: i32,
        format: u32,
        type_: u32,
        src_data: Option<Gc<Object>>,
        src_offset: u64,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, zoffset],
            size: [width, height, depth],
        };
        tb::tex_sub_image_view(
            cx,
            this,
            (target, region, true),
            (format, type_),
            src_data,
            src_offset,
        )
    }

    /// `undefined copyTexSubImage3D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint zoffset, GLint x, GLint y, GLsizei width, GLsizei height)`
    fn copy_tex_sub_image3_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        zoffset: i32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, zoffset],
            size: [width, height, 1],
        };
        w::ctx(cx, this)?.copy_tex_sub_image(target, region, [x, y], true);
        Ok(())
    }

    /// `undefined compressedTexImage3D(GLenum target, GLint level, GLenum internalformat, GLsizei width, GLsizei height, GLsizei depth, GLint border, GLsizei imageSize, GLintptr offset)`
    fn compressed_tex_image3_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: u32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        image_size: i32,
        offset: i64,
    ) -> b::Result<()> {
        let image = CompressedImage {
            target,
            level,
            format: internalformat,
            size: [width, height, depth],
            border,
        };
        x::compressed_tex_image_from_buffer(cx, this, (image, true), (image_size, offset))
    }

    /// `undefined compressedTexImage3D(GLenum target, GLint level, GLenum internalformat, GLsizei width, GLsizei height, GLsizei depth, GLint border, object srcData, optional unsigned long long srcOffset, optional GLuint srcLengthOverride)`
    fn compressed_tex_image3_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: u32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        src_data: Gc<Object>,
        src_offset: u64,
        src_length_override: u32,
    ) -> b::Result<()> {
        let image = CompressedImage {
            target,
            level,
            format: internalformat,
            size: [width, height, depth],
            border,
        };
        x::compressed_tex_image(
            cx,
            this,
            (image, true),
            (src_data, src_offset, src_length_override),
        )
    }

    /// `undefined compressedTexSubImage3D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint zoffset, GLsizei width, GLsizei height, GLsizei depth, GLenum format, GLsizei imageSize, GLintptr offset)`
    fn compressed_tex_sub_image3_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        zoffset: i32,
        width: i32,
        height: i32,
        depth: i32,
        format: u32,
        image_size: i32,
        offset: i64,
    ) -> b::Result<()> {
        let region = CompressedRegion {
            target,
            level,
            offset: [xoffset, yoffset, zoffset],
            size: [width, height, depth],
            format,
        };
        x::compressed_tex_sub_image_from_buffer(cx, this, (region, true), (image_size, offset))
    }

    /// `undefined compressedTexSubImage3D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLint zoffset, GLsizei width, GLsizei height, GLsizei depth, GLenum format, object srcData, optional unsigned long long srcOffset, optional GLuint srcLengthOverride)`
    fn compressed_tex_sub_image3_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        zoffset: i32,
        width: i32,
        height: i32,
        depth: i32,
        format: u32,
        src_data: Gc<Object>,
        src_offset: u64,
        src_length_override: u32,
    ) -> b::Result<()> {
        let region = CompressedRegion {
            target,
            level,
            offset: [xoffset, yoffset, zoffset],
            size: [width, height, depth],
            format,
        };
        x::compressed_tex_sub_image(
            cx,
            this,
            (region, true),
            (src_data, src_offset, src_length_override),
        )
    }

    /// `GLint getFragDataLocation(WebGLProgram program, DOMString name)`
    fn get_frag_data_location(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        name: String,
    ) -> b::Result<i32> {
        o::get_frag_data_location(cx, this, program, &name)
    }

    /// `undefined uniform1ui(WebGLUniformLocation? location, GLuint v0)`
    fn uniform1ui(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        v0: u32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(1),
            Some(UniformData::Uint(vec![v0])),
        )
    }

    /// `undefined uniform2ui(WebGLUniformLocation? location, GLuint v0, GLuint v1)`
    fn uniform2ui(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        v0: u32,
        v1: u32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(2),
            Some(UniformData::Uint(vec![v0, v1])),
        )
    }

    /// `undefined uniform3ui(WebGLUniformLocation? location, GLuint v0, GLuint v1, GLuint v2)`
    fn uniform3ui(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        v0: u32,
        v1: u32,
        v2: u32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(3),
            Some(UniformData::Uint(vec![v0, v1, v2])),
        )
    }

    /// `undefined uniform4ui(WebGLUniformLocation? location, GLuint v0, GLuint v1, GLuint v2, GLuint v3)`
    fn uniform4ui(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        v0: u32,
        v1: u32,
        v2: u32,
        v3: u32,
    ) -> b::Result<()> {
        o::uniform(
            cx,
            this,
            location,
            Form::Vector(4),
            Some(UniformData::Uint(vec![v0, v1, v2, v3])),
        )
    }

    /// `undefined uniform1uiv(WebGLUniformLocation? location, Uint32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform1uiv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnsignedLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_uiv(cx, this, location, 1, data, (src_offset, src_length))
    }

    /// `undefined uniform2uiv(WebGLUniformLocation? location, Uint32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform2uiv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnsignedLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_uiv(cx, this, location, 2, data, (src_offset, src_length))
    }

    /// `undefined uniform3uiv(WebGLUniformLocation? location, Uint32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform3uiv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnsignedLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_uiv(cx, this, location, 3, data, (src_offset, src_length))
    }

    /// `undefined uniform4uiv(WebGLUniformLocation? location, Uint32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform4uiv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnsignedLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_uiv(cx, this, location, 4, data, (src_offset, src_length))
    }

    /// `undefined uniformMatrix3x2fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix3x2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 3,
                rows: 2,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix4x2fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix4x2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 4,
                rows: 2,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix2x3fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix2x3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 2,
                rows: 3,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix4x3fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix4x3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 4,
                rows: 3,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix2x4fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix2x4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 2,
                rows: 4,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix3x4fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix3x4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 3,
                rows: 4,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined vertexAttribI4i(GLuint index, GLint x, GLint y, GLint z, GLint w)`.
    fn vertex_attrib_i4i(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        x: i32,
        y: i32,
        z: i32,
        w: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Int(vec![x, y, z, w]));
        Ok(())
    }

    /// `undefined vertexAttribI4iv(GLuint index, Int32List values)`.
    fn vertex_attrib_i4iv(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        values: t::ObjectOrLongSequence,
    ) -> b::Result<()> {
        o::vertex_attrib_iv(cx, this, index, values)
    }

    /// `undefined vertexAttribI4ui(GLuint index, GLuint x, GLuint y, GLuint z, GLuint w)`.
    fn vertex_attrib_i4ui(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        x: u32,
        y: u32,
        z: u32,
        w: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_value(index, AttribInput::Uint(vec![x, y, z, w]));
        Ok(())
    }

    /// `undefined vertexAttribI4uiv(GLuint index, Uint32List values)`.
    fn vertex_attrib_i4uiv(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        values: t::ObjectOrUnsignedLongSequence,
    ) -> b::Result<()> {
        o::vertex_attrib_uiv(cx, this, index, values)
    }

    /// `undefined vertexAttribIPointer(GLuint index, GLint size, GLenum type, GLsizei stride, GLintptr offset)`.
    fn vertex_attrib_i_pointer(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        size: i32,
        type_: u32,
        stride: i32,
        offset: i64,
    ) -> b::Result<()> {
        w::vertex_attrib_i_pointer(cx, this, index, (size, type_), stride, offset)
    }

    /// `undefined vertexAttribDivisor(GLuint index, GLuint divisor)`.
    fn vertex_attrib_divisor(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        divisor: u32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.vertex_attrib_divisor(index, divisor);
        Ok(())
    }

    /// `undefined drawArraysInstanced(GLenum mode, GLint first, GLsizei count, GLsizei instanceCount)`.
    fn draw_arrays_instanced(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        first: i32,
        count: i32,
        instance_count: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.draw_arrays_instanced(mode, first, count, Some(instance_count));
        Ok(())
    }

    /// `undefined drawElementsInstanced(GLenum mode, GLsizei count, GLenum type, GLintptr offset, GLsizei instanceCount)`.
    fn draw_elements_instanced(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        count: i32,
        type_: u32,
        offset: i64,
        instance_count: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.draw_indexed(Elements {
            mode,
            count,
            kind: type_,
            offset,
            instances: Some(instance_count),
            range: None,
        });
        Ok(())
    }

    /// `undefined drawRangeElements(GLenum mode, GLuint start, GLuint end, GLsizei count, GLenum type, GLintptr offset)`.
    fn draw_range_elements(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        start: u32,
        end: u32,
        count: i32,
        type_: u32,
        offset: i64,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.draw_indexed(Elements {
            mode,
            count,
            kind: type_,
            offset,
            instances: None,
            range: Some((start, end)),
        });
        Ok(())
    }

    /// `undefined drawBuffers(sequence<GLenum> buffers)`
    fn draw_buffers(cx: &mut Cx<'_>, this: Platform, buffers: Vec<u32>) -> b::Result<()> {
        w::draw_buffers(cx, this, &buffers)
    }

    /// `undefined clearBufferfv(GLenum buffer, GLint drawbuffer, Float32List values, optional unsigned long long srcOffset)`.
    fn clear_bufferfv(
        cx: &mut Cx<'_>,
        this: Platform,
        buffer: u32,
        drawbuffer: i32,
        values: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
    ) -> b::Result<()> {
        o::clear_buffer_fv(cx, this, (buffer, drawbuffer), values, src_offset)
    }

    /// `undefined clearBufferiv(GLenum buffer, GLint drawbuffer, Int32List values, optional unsigned long long srcOffset)`.
    fn clear_bufferiv(
        cx: &mut Cx<'_>,
        this: Platform,
        buffer: u32,
        drawbuffer: i32,
        values: t::ObjectOrLongSequence,
        src_offset: u64,
    ) -> b::Result<()> {
        o::clear_buffer_iv(cx, this, (buffer, drawbuffer), values, src_offset)
    }

    /// `undefined clearBufferuiv(GLenum buffer, GLint drawbuffer, Uint32List values, optional unsigned long long srcOffset)`.
    fn clear_bufferuiv(
        cx: &mut Cx<'_>,
        this: Platform,
        buffer: u32,
        drawbuffer: i32,
        values: t::ObjectOrUnsignedLongSequence,
        src_offset: u64,
    ) -> b::Result<()> {
        o::clear_buffer_uiv(cx, this, (buffer, drawbuffer), values, src_offset)
    }

    /// `undefined clearBufferfi(GLenum buffer, GLint drawbuffer, GLfloat depth, GLint stencil)`.
    fn clear_bufferfi(
        cx: &mut Cx<'_>,
        this: Platform,
        buffer: u32,
        drawbuffer: i32,
        depth: f32,
        stencil: i32,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.clear_buffer(
            buffer,
            drawbuffer,
            ClearInput::DepthStencil(depth, stencil),
        );
        Ok(())
    }

    /// `WebGLQuery createQuery()`: not done.
    fn create_query(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        q::create_query(cx, this)
    }

    /// `undefined deleteQuery(WebGLQuery? query)`: not done.
    fn delete_query(cx: &mut Cx<'_>, this: Platform, query: Option<Platform>) -> b::Result<()> {
        o::delete(cx, this, query, ObjectKind::Query)
    }

    /// `GLboolean isQuery(WebGLQuery? query)`: not done.
    fn is_query(cx: &mut Cx<'_>, this: Platform, query: Option<Platform>) -> b::Result<bool> {
        o::is(cx, this, query, ObjectKind::Query)
    }

    /// `undefined beginQuery(GLenum target, WebGLQuery query)`: not done.
    fn begin_query(cx: &mut Cx<'_>, this: Platform, target: u32, query: Platform) -> b::Result<()> {
        q::begin_query(cx, this, target, query)
    }

    /// `undefined endQuery(GLenum target)`: not done.
    fn end_query(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<()> {
        q::end_query(cx, this, target)
    }

    /// `WebGLQuery? getQuery(GLenum target, GLenum pname)`: not done.
    fn get_query(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Option<Gc<Object>>> {
        q::get_query(cx, this, target, pname)
    }

    /// `any getQueryParameter(WebGLQuery query, GLenum pname)`: not done.
    fn get_query_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        query: Platform,
        pname: u32,
    ) -> b::Result<Value> {
        q::get_query_parameter(cx, this, query, pname)
    }

    /// `WebGLSampler createSampler()`
    fn create_sampler(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        tb::create_sampler(cx, this)
    }

    /// `undefined deleteSampler(WebGLSampler? sampler)`
    fn delete_sampler(cx: &mut Cx<'_>, this: Platform, sampler: Option<Platform>) -> b::Result<()> {
        o::delete(cx, this, sampler, ObjectKind::Sampler)
    }

    /// `GLboolean isSampler(WebGLSampler? sampler)`
    fn is_sampler(cx: &mut Cx<'_>, this: Platform, sampler: Option<Platform>) -> b::Result<bool> {
        o::is(cx, this, sampler, ObjectKind::Sampler)
    }

    /// `undefined bindSampler(GLuint unit, WebGLSampler? sampler)`
    fn bind_sampler(
        cx: &mut Cx<'_>,
        this: Platform,
        unit: u32,
        sampler: Option<Platform>,
    ) -> b::Result<()> {
        tb::bind_sampler(cx, this, unit, sampler)
    }

    /// `undefined samplerParameteri(WebGLSampler sampler, GLenum pname, GLint param)`
    fn sampler_parameteri(
        cx: &mut Cx<'_>,
        this: Platform,
        sampler: Platform,
        pname: u32,
        param: i32,
    ) -> b::Result<()> {
        tb::sampler_parameter(cx, this, sampler, (pname, f64::from(param), false))
    }

    /// `undefined samplerParameterf(WebGLSampler sampler, GLenum pname, GLfloat param)`
    fn sampler_parameterf(
        cx: &mut Cx<'_>,
        this: Platform,
        sampler: Platform,
        pname: u32,
        param: f32,
    ) -> b::Result<()> {
        tb::sampler_parameter(cx, this, sampler, (pname, f64::from(param), true))
    }

    /// `any getSamplerParameter(WebGLSampler sampler, GLenum pname)`
    fn get_sampler_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        sampler: Platform,
        pname: u32,
    ) -> b::Result<Value> {
        tb::get_sampler_parameter(cx, this, sampler, pname)
    }

    /// `WebGLSync? fenceSync(GLenum condition, GLbitfield flags)`: not done.
    fn fence_sync(
        cx: &mut Cx<'_>,
        this: Platform,
        condition: u32,
        flags: u32,
    ) -> b::Result<Option<Gc<Object>>> {
        q::fence_sync(cx, this, condition, flags)
    }

    /// `GLboolean isSync(WebGLSync? sync)`: not done.
    fn is_sync(cx: &mut Cx<'_>, this: Platform, sync: Option<Platform>) -> b::Result<bool> {
        q::is_sync(cx, this, sync)
    }

    /// `undefined deleteSync(WebGLSync? sync)`: not done.
    fn delete_sync(cx: &mut Cx<'_>, this: Platform, sync: Option<Platform>) -> b::Result<()> {
        q::delete_sync(cx, this, sync)
    }

    /// `GLenum clientWaitSync(WebGLSync sync, GLbitfield flags, GLuint64 timeout)`: not done.
    fn client_wait_sync(
        cx: &mut Cx<'_>,
        this: Platform,
        sync: Platform,
        flags: u32,
        timeout: u64,
    ) -> b::Result<u32> {
        q::client_wait_sync(cx, this, sync, flags, timeout)
    }

    /// `undefined waitSync(WebGLSync sync, GLbitfield flags, GLint64 timeout)`: not done.
    fn wait_sync(
        cx: &mut Cx<'_>,
        this: Platform,
        sync: Platform,
        flags: u32,
        timeout: i64,
    ) -> b::Result<()> {
        q::wait_sync(cx, this, sync, flags, timeout)
    }

    /// `any getSyncParameter(WebGLSync sync, GLenum pname)`: not done.
    fn get_sync_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        sync: Platform,
        pname: u32,
    ) -> b::Result<Value> {
        q::get_sync_parameter(cx, this, sync, pname)
    }

    /// `WebGLTransformFeedback createTransformFeedback()`
    fn create_transform_feedback(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        tf::create(cx, this)
    }

    /// `undefined deleteTransformFeedback(WebGLTransformFeedback? tf)`
    fn delete_transform_feedback(
        cx: &mut Cx<'_>,
        this: Platform,
        tf: Option<Platform>,
    ) -> b::Result<()> {
        o::delete(cx, this, tf, ObjectKind::TransformFeedback)
    }

    /// `GLboolean isTransformFeedback(WebGLTransformFeedback? tf)`
    fn is_transform_feedback(
        cx: &mut Cx<'_>,
        this: Platform,
        tf: Option<Platform>,
    ) -> b::Result<bool> {
        o::is(cx, this, tf, ObjectKind::TransformFeedback)
    }

    /// `undefined bindTransformFeedback(GLenum target, WebGLTransformFeedback? tf)`
    fn bind_transform_feedback(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        tf: Option<Platform>,
    ) -> b::Result<()> {
        tf::bind(cx, this, target, tf)
    }

    /// `undefined beginTransformFeedback(GLenum primitiveMode)`
    fn begin_transform_feedback(
        cx: &mut Cx<'_>,
        this: Platform,
        primitive_mode: u32,
    ) -> b::Result<()> {
        tf::begin(cx, this, primitive_mode)
    }

    /// `undefined endTransformFeedback()`
    fn end_transform_feedback(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        tf::end(cx, this)
    }

    /// `undefined transformFeedbackVaryings(WebGLProgram program, sequence<DOMString> varyings, GLenum bufferMode)`
    fn transform_feedback_varyings(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        varyings: Vec<String>,
        buffer_mode: u32,
    ) -> b::Result<()> {
        tf::varyings(cx, this, program, varyings, buffer_mode)
    }

    /// `WebGLActiveInfo? getTransformFeedbackVarying(WebGLProgram program, GLuint index)`
    fn get_transform_feedback_varying(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        index: u32,
    ) -> b::Result<Option<Gc<Object>>> {
        tf::get_varying(cx, this, program, index)
    }

    /// `undefined pauseTransformFeedback()`
    fn pause_transform_feedback(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        tf::pause(cx, this, false)
    }

    /// `undefined resumeTransformFeedback()`
    fn resume_transform_feedback(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        tf::pause(cx, this, true)
    }

    /// `undefined bindBufferBase(GLenum target, GLuint index, WebGLBuffer? buffer)`
    /// (`TRANSFORM_FEEDBACK_BUFFER` and `UNIFORM_BUFFER`).
    fn bind_buffer_base(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        index: u32,
        buffer: Option<Platform>,
    ) -> b::Result<()> {
        if !tf::bind_buffer(cx, this, target, index, buffer, None)? {
            ub::bind_buffer_base(cx, this, target, index, buffer)?;
        }
        Ok(())
    }

    /// `undefined bindBufferRange(GLenum target, GLuint index, WebGLBuffer? buffer, GLintptr offset, GLsizeiptr size)`
    /// (`TRANSFORM_FEEDBACK_BUFFER` and `UNIFORM_BUFFER`).
    fn bind_buffer_range(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        index: u32,
        buffer: Option<Platform>,
        offset: i64,
        size: i64,
    ) -> b::Result<()> {
        if !tf::bind_buffer(cx, this, target, index, buffer, Some((offset, size)))? {
            ub::bind_buffer_range(cx, this, (target, index), buffer, (offset, size))?;
        }
        Ok(())
    }

    /// `any getIndexedParameter(GLenum target, GLuint index)` (the names
    /// of the transform feedback buffers and of `UNIFORM_BUFFER`).
    fn get_indexed_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        index: u32,
    ) -> b::Result<Value> {
        if let Some(value) = tf::get_indexed_parameter(cx, this, target, index)? {
            return Ok(value);
        }
        ub::get_indexed_parameter(cx, this, target, index)
    }

    /// `sequence<GLuint>? getUniformIndices(WebGLProgram program, sequence<DOMString> uniformNames)`: not done.
    fn get_uniform_indices(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        uniform_names: Vec<String>,
    ) -> b::Result<Option<Vec<u32>>> {
        o::get_uniform_indices(cx, this, program, &uniform_names)
    }

    /// `any getActiveUniforms(WebGLProgram program, sequence<GLuint> uniformIndices, GLenum pname)`: not done.
    fn get_active_uniforms(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        uniform_indices: Vec<u32>,
        pname: u32,
    ) -> b::Result<Value> {
        o::get_active_uniforms(cx, this, program, &uniform_indices, pname)
    }

    /// `GLuint getUniformBlockIndex(WebGLProgram program, DOMString uniformBlockName)`.
    fn get_uniform_block_index(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        uniform_block_name: String,
    ) -> b::Result<u32> {
        ub::get_uniform_block_index(cx, this, program, &uniform_block_name)
    }

    /// `any getActiveUniformBlockParameter(WebGLProgram program, GLuint uniformBlockIndex, GLenum pname)`.
    fn get_active_uniform_block_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        uniform_block_index: u32,
        pname: u32,
    ) -> b::Result<Value> {
        ub::get_active_uniform_block_parameter(cx, this, program, uniform_block_index, pname)
    }

    /// `DOMString? getActiveUniformBlockName(WebGLProgram program, GLuint uniformBlockIndex)`.
    fn get_active_uniform_block_name(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        uniform_block_index: u32,
    ) -> b::Result<Option<String>> {
        ub::get_active_uniform_block_name(cx, this, program, uniform_block_index)
    }

    /// `undefined uniformBlockBinding(WebGLProgram program, GLuint uniformBlockIndex, GLuint uniformBlockBinding)`.
    fn uniform_block_binding(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        uniform_block_index: u32,
        uniform_block_binding: u32,
    ) -> b::Result<()> {
        ub::uniform_block_binding(
            cx,
            this,
            program,
            uniform_block_index,
            uniform_block_binding,
        )
    }

    /// `WebGLVertexArrayObject createVertexArray()`.
    fn create_vertex_array(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        o::create_vertex_array(cx, this)
    }

    /// `undefined deleteVertexArray(WebGLVertexArrayObject? vertexArray)`.
    fn delete_vertex_array(
        cx: &mut Cx<'_>,
        this: Platform,
        vertex_array: Option<Platform>,
    ) -> b::Result<()> {
        o::delete(cx, this, vertex_array, ObjectKind::VertexArray)
    }

    /// `GLboolean isVertexArray(WebGLVertexArrayObject? vertexArray)`.
    fn is_vertex_array(
        cx: &mut Cx<'_>,
        this: Platform,
        vertex_array: Option<Platform>,
    ) -> b::Result<bool> {
        o::is(cx, this, vertex_array, ObjectKind::VertexArray)
    }

    /// `undefined bindVertexArray(WebGLVertexArrayObject? array)`.
    fn bind_vertex_array(
        cx: &mut Cx<'_>,
        this: Platform,
        array: Option<Platform>,
    ) -> b::Result<()> {
        o::bind_vertex_array(cx, this, array)
    }

    /// `undefined bufferData(GLenum target, GLsizeiptr size, GLenum usage)`.
    fn buffer_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        size: i64,
        usage: u32,
    ) -> b::Result<()> {
        w::buffer_data_1(cx, this, target, size, usage)
    }

    /// `undefined bufferData(GLenum target, object? srcData, GLenum usage)`.
    fn buffer_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        src_data: Option<Gc<Object>>,
        usage: u32,
    ) -> b::Result<()> {
        w::buffer_data_2(cx, this, target, src_data, usage)
    }

    /// `undefined bufferData(GLenum target, object srcData, GLenum usage, unsigned long long srcOffset, optional GLuint length)`.
    fn buffer_data_3(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        src_data: Gc<Object>,
        usage: u32,
        src_offset: u64,
        length: u32,
    ) -> b::Result<()> {
        w::buffer_data_3(cx, this, target, src_data, usage, src_offset, length)
    }

    /// `undefined bufferSubData(GLenum target, GLintptr dstByteOffset, object srcData)`.
    fn buffer_sub_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        dst_byte_offset: i64,
        src_data: Gc<Object>,
    ) -> b::Result<()> {
        o::buffer_sub_data(cx, this, target, dst_byte_offset, src_data)
    }

    /// `undefined bufferSubData(GLenum target, GLintptr dstByteOffset, object srcData, unsigned long long srcOffset, optional GLuint length)`.
    fn buffer_sub_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        dst_byte_offset: i64,
        src_data: Gc<Object>,
        src_offset: u64,
        length: u32,
    ) -> b::Result<()> {
        o::buffer_sub_data_range(
            cx,
            this,
            (target, dst_byte_offset),
            src_data,
            (src_offset, length),
        )
    }

    /// `undefined texImage2D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLint border, GLenum format, GLenum type, object? pixels)`
    fn tex_image2_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        border: i32,
        format: u32,
        type_: u32,
        pixels: Option<Gc<Object>>,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, 1],
            border,
            format,
            kind: type_,
        };
        tb::tex_image_view(cx, this, (spec, false), pixels, 0)
    }

    /// `undefined texImage2D(GLenum target, GLint level, GLint internalformat, GLenum format, GLenum type, TexImageSource source)`
    fn tex_image2_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        format: u32,
        type_: u32,
        source: super::texture_bindings::Source,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [0, 0, 1],
            border: 0,
            format,
            kind: type_,
        };
        tb::tex_image_source(cx, this, (spec, false), false, &source)
    }

    /// `undefined texImage2D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLint border, GLenum format, GLenum type, GLintptr pboOffset)`: not done.
    fn tex_image2_d_3(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        border: i32,
        format: u32,
        type_: u32,
        pbo_offset: i64,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, 1],
            border,
            format,
            kind: type_,
        };
        w::ctx(cx, this)?.tex_image_from_buffer(spec, false, pbo_offset);
        Ok(())
    }

    /// `undefined texImage2D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLint border, GLenum format, GLenum type, TexImageSource source)`
    fn tex_image2_d_4(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        border: i32,
        format: u32,
        type_: u32,
        source: super::texture_bindings::Source,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, 1],
            border,
            format,
            kind: type_,
        };
        tb::tex_image_source(cx, this, (spec, false), true, &source)
    }

    /// `undefined texImage2D(GLenum target, GLint level, GLint internalformat, GLsizei width, GLsizei height, GLint border, GLenum format, GLenum type, object srcData, unsigned long long srcOffset)`
    fn tex_image2_d_5(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        width: i32,
        height: i32,
        border: i32,
        format: u32,
        type_: u32,
        src_data: Gc<Object>,
        src_offset: u64,
    ) -> b::Result<()> {
        let spec = ImageSpec {
            target,
            level,
            internal: internalformat,
            size: [width, height, 1],
            border,
            format,
            kind: type_,
        };
        tb::tex_image_view(cx, this, (spec, false), Some(src_data), src_offset)
    }

    /// `undefined texSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width, GLsizei height, GLenum format, GLenum type, object? pixels)`
    fn tex_sub_image2_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        pixels: Option<Gc<Object>>,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
        };
        tb::tex_sub_image_view(
            cx,
            this,
            (target, region, false),
            (format, type_),
            pixels,
            0,
        )
    }

    /// `undefined texSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLenum format, GLenum type, TexImageSource source)`
    fn tex_sub_image2_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        format: u32,
        type_: u32,
        source: super::texture_bindings::Source,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, 0],
            size: [0, 0, 1],
        };
        tb::tex_sub_image_source(
            cx,
            this,
            (target, region, false),
            ((format, type_), false),
            &source,
        )
    }

    /// `undefined texSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width, GLsizei height, GLenum format, GLenum type, GLintptr pboOffset)`: not done.
    fn tex_sub_image2_d_3(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        pbo_offset: i64,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
        };
        let pair = (format, type_);
        w::ctx(cx, this)?.tex_sub_image_from_buffer(target, region, pair, false, pbo_offset);
        Ok(())
    }

    /// `undefined texSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width, GLsizei height, GLenum format, GLenum type, TexImageSource source)`
    fn tex_sub_image2_d_4(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        source: super::texture_bindings::Source,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
        };
        tb::tex_sub_image_source(
            cx,
            this,
            (target, region, false),
            ((format, type_), true),
            &source,
        )
    }

    /// `undefined texSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width, GLsizei height, GLenum format, GLenum type, object srcData, unsigned long long srcOffset)`
    fn tex_sub_image2_d_5(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        src_data: Gc<Object>,
        src_offset: u64,
    ) -> b::Result<()> {
        let region = Region {
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
        };
        tb::tex_sub_image_view(
            cx,
            this,
            (target, region, false),
            (format, type_),
            Some(src_data),
            src_offset,
        )
    }

    /// `undefined compressedTexImage2D(GLenum target, GLint level, GLenum internalformat, GLsizei width, GLsizei height, GLint border, GLsizei imageSize, GLintptr offset)`
    fn compressed_tex_image2_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: u32,
        width: i32,
        height: i32,
        border: i32,
        image_size: i32,
        offset: i64,
    ) -> b::Result<()> {
        let image = CompressedImage {
            target,
            level,
            format: internalformat,
            size: [width, height, 1],
            border,
        };
        x::compressed_tex_image_from_buffer(cx, this, (image, false), (image_size, offset))
    }

    /// `undefined compressedTexImage2D(GLenum target, GLint level, GLenum internalformat, GLsizei width, GLsizei height, GLint border, object srcData, optional unsigned long long srcOffset, optional GLuint srcLengthOverride)`
    fn compressed_tex_image2_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: u32,
        width: i32,
        height: i32,
        border: i32,
        src_data: Gc<Object>,
        src_offset: u64,
        src_length_override: u32,
    ) -> b::Result<()> {
        let image = CompressedImage {
            target,
            level,
            format: internalformat,
            size: [width, height, 1],
            border,
        };
        x::compressed_tex_image(
            cx,
            this,
            (image, false),
            (src_data, src_offset, src_length_override),
        )
    }

    /// `undefined compressedTexSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width, GLsizei height, GLenum format, GLsizei imageSize, GLintptr offset)`
    fn compressed_tex_sub_image2_d_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        image_size: i32,
        offset: i64,
    ) -> b::Result<()> {
        let region = CompressedRegion {
            target,
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
            format,
        };
        x::compressed_tex_sub_image_from_buffer(cx, this, (region, false), (image_size, offset))
    }

    /// `undefined compressedTexSubImage2D(GLenum target, GLint level, GLint xoffset, GLint yoffset, GLsizei width, GLsizei height, GLenum format, object srcData, optional unsigned long long srcOffset, optional GLuint srcLengthOverride)`
    fn compressed_tex_sub_image2_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        src_data: Gc<Object>,
        src_offset: u64,
        src_length_override: u32,
    ) -> b::Result<()> {
        let region = CompressedRegion {
            target,
            level,
            offset: [xoffset, yoffset, 0],
            size: [width, height, 1],
            format,
        };
        x::compressed_tex_sub_image(
            cx,
            this,
            (region, false),
            (src_data, src_offset, src_length_override),
        )
    }

    /// `undefined uniform1fv(WebGLUniformLocation? location, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform1fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Vector(1),
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniform2fv(WebGLUniformLocation? location, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Vector(2),
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniform3fv(WebGLUniformLocation? location, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Vector(3),
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniform4fv(WebGLUniformLocation? location, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Vector(4),
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniform1iv(WebGLUniformLocation? location, Int32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform1iv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_iv(cx, this, location, 1, data, (src_offset, src_length))
    }

    /// `undefined uniform2iv(WebGLUniformLocation? location, Int32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform2iv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_iv(cx, this, location, 2, data, (src_offset, src_length))
    }

    /// `undefined uniform3iv(WebGLUniformLocation? location, Int32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform3iv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_iv(cx, this, location, 3, data, (src_offset, src_length))
    }

    /// `undefined uniform4iv(WebGLUniformLocation? location, Int32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform4iv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        data: t::ObjectOrLongSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_iv(cx, this, location, 4, data, (src_offset, src_length))
    }

    /// `undefined uniformMatrix2fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 2,
                rows: 2,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix3fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 3,
                rows: 3,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined uniformMatrix4fv(WebGLUniformLocation? location, GLboolean transpose, Float32List data, optional unsigned long long srcOffset, optional GLuint srcLength)`
    fn uniform_matrix4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        location: Option<Platform>,
        transpose: bool,
        data: t::ObjectOrUnrestrictedFloatSequence,
        src_offset: u64,
        src_length: u32,
    ) -> b::Result<()> {
        o::uniform_fv(
            cx,
            this,
            location,
            Form::Matrix {
                columns: 4,
                rows: 4,
                transpose,
            },
            data,
            (src_offset, src_length),
        )
    }

    /// `undefined readPixels(GLint x, GLint y, GLsizei width, GLsizei height, GLenum format, GLenum type, object? dstData)`.
    fn read_pixels_1(
        cx: &mut Cx<'_>,
        this: Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        dst_data: Option<Gc<Object>>,
    ) -> b::Result<()> {
        fb::read_pixels(
            cx,
            this,
            [x, y, width, height],
            (format, type_),
            dst_data,
            0,
        )
    }

    /// `undefined readPixels(GLint x, GLint y, GLsizei width, GLsizei height, GLenum format, GLenum type, GLintptr offset)`:
    /// into the buffer bound to `PIXEL_PACK_BUFFER`.
    fn read_pixels_2(
        cx: &mut Cx<'_>,
        this: Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        offset: i64,
    ) -> b::Result<()> {
        w::ctx(cx, this)?.read_pixels_to_buffer([x, y, width, height], format, type_, offset);
        Ok(())
    }

    /// `undefined readPixels(GLint x, GLint y, GLsizei width, GLsizei height, GLenum format, GLenum type, object dstData, unsigned long long dstOffset)`.
    fn read_pixels_3(
        cx: &mut Cx<'_>,
        this: Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        dst_data: Gc<Object>,
        dst_offset: u64,
    ) -> b::Result<()> {
        fb::read_pixels(
            cx,
            this,
            [x, y, width, height],
            (format, type_),
            Some(dst_data),
            dst_offset,
        )
    }
}
