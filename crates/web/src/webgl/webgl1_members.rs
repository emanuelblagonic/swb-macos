//! The members of `WebGLRenderingContext` (WebGL 1, ADR 0180 section 6):
//! the trait of the generated glue. A member that `WebGL2RenderingContext`
//! has with the same signature calls that member: the code of both
//! versions is one, and it asks the context for its version where the
//! rules differ (`webgl1.rs`). The members of the mixin
//! `WebGLRenderingContextOverloads` call the overload of WebGL 2 with the
//! same meaning.

#![allow(
    clippy::too_many_arguments,
    reason = "the members of the generated trait"
)]

use swb_js::{Gc, Object, Value};

use super::bindings::{self as w};
use super::texture_bindings::Source as ImageSource;
use super::webgl1::{self, Role};
use super::webgl1_textures::{self as textures, ImageCall};
use crate::bindings::{self as b, Cx, Platform};
use crate::generated::types as t;
use crate::generated::web_gl_rendering_context::WebGLRenderingContextImpl;
use crate::generated::web_gl2_rendering_context::WebGL2RenderingContextImpl as V2;
use crate::state::WebState;

/// The members that both interfaces have with one signature.
macro_rules! same {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        $(
            fn $name(cx: &mut Cx<'_>, this: Platform, $($arg: $ty),*) -> b::Result<$ret> {
                <WebState as V2>::$name(cx, this, $($arg),*)
            }
        )*
    };
}

type Floats = t::ObjectOrUnrestrictedFloatSequence;
type Ints = t::ObjectOrLongSequence;

/// `value` for the shared code: itself if the WebGL 1 context `this` has
/// it in `role`, else a value that no version has (`webgl1::NO_ENUM`).
pub(super) fn only(cx: &mut Cx<'_>, this: Platform, role: Role, value: u32) -> b::Result<u32> {
    let enabled = w::ctx(cx, this)?.enabled();
    Ok(webgl1::only(enabled, role, value))
}

/// The internal format, format and type of `texImage2D` for the shared
/// code (`webgl1_textures::image_format`).
fn image_format(cx: &mut Cx<'_>, this: Platform, call: ImageCall) -> b::Result<(i32, u32, u32)> {
    let enabled = w::ctx(cx, this)?.enabled();
    Ok(textures::image_format(enabled, call))
}

impl WebGLRenderingContextImpl for WebState {
    /// `blendColor`: the values are clamped to 0..1 (OpenGL ES 2.0.25
    /// §4.1.6; WebGL 2 keeps them). Chromium, measured: probe case
    /// `webgl1-draws`.
    fn blend_color(
        cx: &mut Cx<'_>,
        this: Platform,
        red: f32,
        green: f32,
        blue: f32,
        alpha: f32,
    ) -> b::Result<()> {
        let [red, green, blue, alpha] = [red, green, blue, alpha].map(|v| v.clamp(0.0, 1.0));
        <WebState as V2>::blend_color(cx, this, red, green, blue, alpha)
    }

    same! {
        fn canvas() -> t::HTMLCanvasElementOrOffscreenCanvas;
        fn drawing_buffer_width() -> i32;
        fn drawing_buffer_height() -> i32;
        fn drawing_buffer_format() -> u32;
        fn drawing_buffer_color_space() -> t::PredefinedColorSpace;
        fn set_drawing_buffer_color_space(value: t::PredefinedColorSpace) -> ();
        fn unpack_color_space() -> t::PredefinedColorSpace;
        fn set_unpack_color_space(value: t::PredefinedColorSpace) -> ();
        fn get_context_attributes() -> Option<t::WebGLContextAttributes>;
        fn is_context_lost() -> bool;
        fn get_supported_extensions() -> Option<Vec<String>>;
        fn get_extension(name: String) -> Option<Gc<Object>>;
        fn drawing_buffer_storage(sized_format: u32, width: u32, height: u32) -> ();
        fn active_texture(texture: u32) -> ();
        fn attach_shader(program: Platform, shader: Platform) -> ();
        fn bind_attrib_location(program: Platform, index: u32, name: String) -> ();
        fn bind_renderbuffer(target: u32, renderbuffer: Option<Platform>) -> ();
        fn clear(mask: u32) -> ();
        fn clear_color(red: f32, green: f32, blue: f32, alpha: f32) -> ();
        fn clear_depth(depth: f32) -> ();
        fn clear_stencil(s: i32) -> ();
        fn color_mask(red: bool, green: bool, blue: bool, alpha: bool) -> ();
        fn compile_shader(shader: Platform) -> ();
        fn copy_tex_sub_image2_d(target: u32, level: i32, xoffset: i32, yoffset: i32, x: i32, y: i32, width: i32, height: i32) -> ();
        fn create_buffer() -> Gc<Object>;
        fn create_framebuffer() -> Gc<Object>;
        fn create_program() -> Gc<Object>;
        fn create_renderbuffer() -> Gc<Object>;
        fn create_shader(type_: u32) -> Option<Gc<Object>>;
        fn create_texture() -> Gc<Object>;
        fn cull_face(mode: u32) -> ();
        fn delete_buffer(buffer: Option<Platform>) -> ();
        fn delete_framebuffer(framebuffer: Option<Platform>) -> ();
        fn delete_program(program: Option<Platform>) -> ();
        fn delete_renderbuffer(renderbuffer: Option<Platform>) -> ();
        fn delete_shader(shader: Option<Platform>) -> ();
        fn delete_texture(texture: Option<Platform>) -> ();
        fn depth_func(func: u32) -> ();
        fn depth_mask(flag: bool) -> ();
        fn depth_range(z_near: f32, z_far: f32) -> ();
        fn detach_shader(program: Platform, shader: Platform) -> ();
        fn disable_vertex_attrib_array(index: u32) -> ();
        fn draw_arrays(mode: u32, first: i32, count: i32) -> ();
        fn enable_vertex_attrib_array(index: u32) -> ();
        fn finish() -> ();
        fn flush() -> ();
        fn front_face(mode: u32) -> ();
        fn get_active_attrib(program: Platform, index: u32) -> Option<Gc<Object>>;
        fn get_active_uniform(program: Platform, index: u32) -> Option<Gc<Object>>;
        fn get_attached_shaders(program: Platform) -> Option<Vec<Gc<Object>>>;
        fn get_attrib_location(program: Platform, name: String) -> i32;
        fn get_error() -> u32;
        fn get_program_info_log(program: Platform) -> Option<String>;
        fn get_shader_parameter(shader: Platform, pname: u32) -> Value;
        fn get_shader_precision_format(shadertype: u32, precisiontype: u32) -> Option<Gc<Object>>;
        fn get_shader_info_log(shader: Platform) -> Option<String>;
        fn get_shader_source(shader: Platform) -> Option<String>;
        fn get_uniform(program: Platform, location: Platform) -> Value;
        fn get_uniform_location(program: Platform, name: String) -> Option<Gc<Object>>;
        fn get_vertex_attrib_offset(index: u32, pname: u32) -> i64;
        fn is_buffer(buffer: Option<Platform>) -> bool;
        fn is_framebuffer(framebuffer: Option<Platform>) -> bool;
        fn is_program(program: Option<Platform>) -> bool;
        fn is_renderbuffer(renderbuffer: Option<Platform>) -> bool;
        fn is_shader(shader: Option<Platform>) -> bool;
        fn is_texture(texture: Option<Platform>) -> bool;
        fn line_width(width: f32) -> ();
        fn link_program(program: Platform) -> ();
        fn polygon_offset(factor: f32, units: f32) -> ();
        fn sample_coverage(value: f32, invert: bool) -> ();
        fn scissor(x: i32, y: i32, width: i32, height: i32) -> ();
        fn shader_source(shader: Platform, source: String) -> ();
        fn stencil_func(func: u32, ref_: i32, mask: u32) -> ();
        fn stencil_func_separate(face: u32, func: u32, ref_: i32, mask: u32) -> ();
        fn stencil_mask(mask: u32) -> ();
        fn stencil_mask_separate(face: u32, mask: u32) -> ();
        fn stencil_op(fail: u32, zfail: u32, zpass: u32) -> ();
        fn stencil_op_separate(face: u32, fail: u32, zfail: u32, zpass: u32) -> ();
        fn uniform1f(location: Option<Platform>, x: f32) -> ();
        fn uniform2f(location: Option<Platform>, x: f32, y: f32) -> ();
        fn uniform3f(location: Option<Platform>, x: f32, y: f32, z: f32) -> ();
        fn uniform4f(location: Option<Platform>, x: f32, y: f32, z: f32, w: f32) -> ();
        fn uniform1i(location: Option<Platform>, x: i32) -> ();
        fn uniform2i(location: Option<Platform>, x: i32, y: i32) -> ();
        fn uniform3i(location: Option<Platform>, x: i32, y: i32, z: i32) -> ();
        fn uniform4i(location: Option<Platform>, x: i32, y: i32, z: i32, w: i32) -> ();
        fn use_program(program: Option<Platform>) -> ();
        fn validate_program(program: Platform) -> ();
        fn vertex_attrib1f(index: u32, x: f32) -> ();
        fn vertex_attrib2f(index: u32, x: f32, y: f32) -> ();
        fn vertex_attrib3f(index: u32, x: f32, y: f32, z: f32) -> ();
        fn vertex_attrib4f(index: u32, x: f32, y: f32, z: f32, w: f32) -> ();
        fn vertex_attrib1fv(index: u32, values: t::ObjectOrUnrestrictedFloatSequence) -> ();
        fn vertex_attrib2fv(index: u32, values: t::ObjectOrUnrestrictedFloatSequence) -> ();
        fn vertex_attrib3fv(index: u32, values: t::ObjectOrUnrestrictedFloatSequence) -> ();
        fn vertex_attrib4fv(index: u32, values: t::ObjectOrUnrestrictedFloatSequence) -> ();
        fn viewport(x: i32, y: i32, width: i32, height: i32) -> ();
        fn make_xr_compatible() -> Gc<Object>;
    }

    // ----- The members that take fewer values than in WebGL 2 -----

    fn bind_buffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        buffer: Option<Platform>,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::BufferTarget, target)?;
        <WebState as V2>::bind_buffer(cx, this, target, buffer)
    }

    fn buffer_data_1(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        size: i64,
        usage: u32,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::BufferTarget, target)?;
        let usage = only(cx, this, Role::BufferUsage, usage)?;
        <WebState as V2>::buffer_data_1(cx, this, target, size, usage)
    }

    fn get_buffer_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Value> {
        let target = only(cx, this, Role::BufferTarget, target)?;
        <WebState as V2>::get_buffer_parameter(cx, this, target, pname)
    }

    fn enable(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<()> {
        let cap = only(cx, this, Role::Capability, cap)?;
        <WebState as V2>::enable(cx, this, cap)
    }

    fn disable(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<()> {
        let cap = only(cx, this, Role::Capability, cap)?;
        <WebState as V2>::disable(cx, this, cap)
    }

    fn is_enabled(cx: &mut Cx<'_>, this: Platform, cap: u32) -> b::Result<bool> {
        let cap = only(cx, this, Role::Capability, cap)?;
        <WebState as V2>::is_enabled(cx, this, cap)
    }

    fn blend_equation(cx: &mut Cx<'_>, this: Platform, mode: u32) -> b::Result<()> {
        let mode = only(cx, this, Role::BlendEquation, mode)?;
        <WebState as V2>::blend_equation(cx, this, mode)
    }

    fn blend_equation_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        rgb: u32,
        alpha: u32,
    ) -> b::Result<()> {
        let rgb = only(cx, this, Role::BlendEquation, rgb)?;
        let alpha = only(cx, this, Role::BlendEquation, alpha)?;
        <WebState as V2>::blend_equation_separate(cx, this, rgb, alpha)
    }

    fn blend_func(cx: &mut Cx<'_>, this: Platform, sfactor: u32, dfactor: u32) -> b::Result<()> {
        let dfactor = only(cx, this, Role::BlendDestination, dfactor)?;
        <WebState as V2>::blend_func(cx, this, sfactor, dfactor)
    }

    fn blend_func_separate(
        cx: &mut Cx<'_>,
        this: Platform,
        src_rgb: u32,
        dst_rgb: u32,
        src_alpha: u32,
        dst_alpha: u32,
    ) -> b::Result<()> {
        let dst_rgb = only(cx, this, Role::BlendDestination, dst_rgb)?;
        let dst_alpha = only(cx, this, Role::BlendDestination, dst_alpha)?;
        <WebState as V2>::blend_func_separate(cx, this, src_rgb, dst_rgb, src_alpha, dst_alpha)
    }

    fn hint(cx: &mut Cx<'_>, this: Platform, target: u32, mode: u32) -> b::Result<()> {
        let target = only(cx, this, Role::Hint, target)?;
        <WebState as V2>::hint(cx, this, target, mode)
    }

    fn pixel_storei(cx: &mut Cx<'_>, this: Platform, pname: u32, param: i32) -> b::Result<()> {
        let pname = only(cx, this, Role::PixelStore, pname)?;
        <WebState as V2>::pixel_storei(cx, this, pname, param)
    }

    fn bind_texture(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        texture: Option<Platform>,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::TextureTarget, target)?;
        <WebState as V2>::bind_texture(cx, this, target, texture)
    }

    fn tex_parameterf(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
        param: f32,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::TextureTarget, target)?;
        let pname = only(cx, this, Role::TextureParameter, pname)?;
        <WebState as V2>::tex_parameterf(cx, this, target, pname, param)
    }

    fn tex_parameteri(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
        param: i32,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::TextureTarget, target)?;
        let pname = only(cx, this, Role::TextureParameter, pname)?;
        <WebState as V2>::tex_parameteri(cx, this, target, pname, param)
    }

    fn get_tex_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Value> {
        let target = only(cx, this, Role::TextureTarget, target)?;
        let pname = only(cx, this, Role::TextureParameter, pname)?;
        <WebState as V2>::get_tex_parameter(cx, this, target, pname)
    }

    fn generate_mipmap(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<()> {
        let target = only(cx, this, Role::TextureTarget, target)?;
        <WebState as V2>::generate_mipmap(cx, this, target)
    }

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
        let internalformat = only(cx, this, Role::CopyFormat, internalformat)?;
        <WebState as V2>::copy_tex_image2_d(
            cx,
            this,
            target,
            level,
            internalformat,
            x,
            y,
            width,
            height,
            border,
        )
    }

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
        let type_ = only(cx, this, Role::AttribType, type_)?;
        <WebState as V2>::vertex_attrib_pointer(
            cx, this, index, size, type_, normalized, stride, offset,
        )
    }

    fn get_vertex_attrib(
        cx: &mut Cx<'_>,
        this: Platform,
        index: u32,
        pname: u32,
    ) -> b::Result<Value> {
        let pname = only(cx, this, Role::AttribParameter, pname)?;
        <WebState as V2>::get_vertex_attrib(cx, this, index, pname)
    }

    fn draw_elements(
        cx: &mut Cx<'_>,
        this: Platform,
        mode: u32,
        count: i32,
        type_: u32,
        offset: i64,
    ) -> b::Result<()> {
        let type_ = only(cx, this, Role::IndexType, type_)?;
        <WebState as V2>::draw_elements(cx, this, mode, count, type_, offset)
    }

    fn get_program_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        program: Platform,
        pname: u32,
    ) -> b::Result<Value> {
        let pname = only(cx, this, Role::ProgramParameter, pname)?;
        <WebState as V2>::get_program_parameter(cx, this, program, pname)
    }

    fn bind_framebuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        framebuffer: Option<Platform>,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::FramebufferTarget, target)?;
        <WebState as V2>::bind_framebuffer(cx, this, target, framebuffer)
    }

    fn check_framebuffer_status(cx: &mut Cx<'_>, this: Platform, target: u32) -> b::Result<u32> {
        let target = only(cx, this, Role::FramebufferTarget, target)?;
        <WebState as V2>::check_framebuffer_status(cx, this, target)
    }

    fn framebuffer_renderbuffer(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        renderbuffertarget: u32,
        renderbuffer: Option<Platform>,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::FramebufferTarget, target)?;
        let attachment = only(cx, this, Role::Attachment, attachment)?;
        <WebState as V2>::framebuffer_renderbuffer(
            cx,
            this,
            target,
            attachment,
            renderbuffertarget,
            renderbuffer,
        )
    }

    fn framebuffer_texture2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        textarget: u32,
        texture: Option<Platform>,
        level: i32,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::FramebufferTarget, target)?;
        let attachment = only(cx, this, Role::Attachment, attachment)?;
        // No texture: Chromium does not look at `textarget` (measured:
        // probe case `webgl1-draws`).
        let textarget = if texture.is_some() { textarget } else { 0x0DE1 };
        <WebState as V2>::framebuffer_texture2_d(
            cx, this, target, attachment, textarget, texture, level,
        )
    }

    fn get_framebuffer_attachment_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        attachment: u32,
        pname: u32,
    ) -> b::Result<Value> {
        let target = only(cx, this, Role::FramebufferTarget, target)?;
        let attachment = only(cx, this, Role::Attachment, attachment)?;
        let pname = only(cx, this, Role::AttachmentParameter, pname)?;
        <WebState as V2>::get_framebuffer_attachment_parameter(cx, this, target, attachment, pname)
    }

    fn renderbuffer_storage(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        internalformat: u32,
        width: i32,
        height: i32,
    ) -> b::Result<()> {
        let internalformat = only(cx, this, Role::RenderbufferFormat, internalformat)?;
        <WebState as V2>::renderbuffer_storage(cx, this, target, internalformat, width, height)
    }

    fn get_renderbuffer_parameter(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        pname: u32,
    ) -> b::Result<Value> {
        let pname = only(cx, this, Role::RenderbufferParameter, pname)?;
        <WebState as V2>::get_renderbuffer_parameter(cx, this, target, pname)
    }

    fn get_parameter(cx: &mut Cx<'_>, this: Platform, pname: u32) -> b::Result<Value> {
        let pname = only(cx, this, Role::Parameter, pname)?;
        <WebState as V2>::get_parameter(cx, this, pname)
    }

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
        let call = ImageCall::new(
            (internalformat, format, type_),
            target,
            level,
            pixels.is_some(),
        );
        let (internalformat, format, type_) = image_format(cx, this, call)?;
        <WebState as V2>::tex_image2_d_1(
            cx,
            this,
            target,
            level,
            internalformat,
            width,
            height,
            border,
            format,
            type_,
            pixels,
        )
    }

    fn tex_image2_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: i32,
        format: u32,
        type_: u32,
        source: ImageSource,
    ) -> b::Result<()> {
        // An image source makes no image of a depth format.
        let call = ImageCall {
            formats: (internalformat, format, type_),
            depth: false,
        };
        let (internalformat, format, type_) = image_format(cx, this, call)?;
        <WebState as V2>::tex_image2_d_2(
            cx,
            this,
            target,
            level,
            internalformat,
            format,
            type_,
            source,
        )
    }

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
        let (format, type_) =
            w::ctx(cx, this)?.webgl1_sub_image_format(target, level, (format, type_), false);
        <WebState as V2>::tex_sub_image2_d_1(
            cx, this, target, level, xoffset, yoffset, width, height, format, type_, pixels,
        )
    }

    fn tex_sub_image2_d_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        format: u32,
        type_: u32,
        source: ImageSource,
    ) -> b::Result<()> {
        let canvas = super::texture_bindings::is_canvas(cx.rt, &source)?;
        let (format, type_) =
            w::ctx(cx, this)?.webgl1_sub_image_format(target, level, (format, type_), canvas);
        <WebState as V2>::tex_sub_image2_d_2(
            cx, this, target, level, xoffset, yoffset, format, type_, source,
        )
    }

    // ----- The members of `WebGLRenderingContextOverloads` -----

    /// `undefined bufferData(GLenum target, AllowSharedBufferSource? data, GLenum usage)`.
    fn buffer_data_2(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        data: Option<Gc<Object>>,
        usage: u32,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::BufferTarget, target)?;
        let usage = only(cx, this, Role::BufferUsage, usage)?;
        <WebState as V2>::buffer_data_2(cx, this, target, data, usage)
    }

    /// `undefined bufferSubData(GLenum target, GLintptr offset, AllowSharedBufferSource data)`.
    fn buffer_sub_data(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        offset: i64,
        data: Gc<Object>,
    ) -> b::Result<()> {
        let target = only(cx, this, Role::BufferTarget, target)?;
        <WebState as V2>::buffer_sub_data_1(cx, this, target, offset, data)
    }

    /// `undefined compressedTexImage2D(target, level, internalformat, width, height, border, data)`.
    fn compressed_tex_image2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        internalformat: u32,
        width: i32,
        height: i32,
        border: i32,
        data: Gc<Object>,
    ) -> b::Result<()> {
        <WebState as V2>::compressed_tex_image2_d_2(
            cx,
            this,
            target,
            level,
            internalformat,
            width,
            height,
            border,
            data,
            0,
            0,
        )
    }

    /// `undefined compressedTexSubImage2D(target, level, xoffset, yoffset, width, height, format, data)`.
    fn compressed_tex_sub_image2_d(
        cx: &mut Cx<'_>,
        this: Platform,
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        width: i32,
        height: i32,
        format: u32,
        data: Gc<Object>,
    ) -> b::Result<()> {
        <WebState as V2>::compressed_tex_sub_image2_d_2(
            cx, this, target, level, xoffset, yoffset, width, height, format, data, 0, 0,
        )
    }

    /// `undefined readPixels(x, y, width, height, format, type, ArrayBufferView? pixels)`.
    fn read_pixels(
        cx: &mut Cx<'_>,
        this: Platform,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        format: u32,
        type_: u32,
        pixels: Option<Gc<Object>>,
    ) -> b::Result<()> {
        let format = only(cx, this, Role::ReadFormat, format)?;
        let type_ = only(cx, this, Role::ReadType, type_)?;
        <WebState as V2>::read_pixels_1(cx, this, x, y, width, height, format, type_, pixels)
    }

    /// `undefined uniform1fv(WebGLUniformLocation? location, Float32List v)`.
    fn uniform1fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform1fv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform2fv(WebGLUniformLocation? location, Float32List v)`.
    fn uniform2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform2fv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform3fv(WebGLUniformLocation? location, Float32List v)`.
    fn uniform3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform3fv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform4fv(WebGLUniformLocation? location, Float32List v)`.
    fn uniform4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform4fv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform1iv(WebGLUniformLocation? location, Int32List v)`.
    fn uniform1iv(cx: &mut Cx<'_>, this: Platform, l: Option<Platform>, v: Ints) -> b::Result<()> {
        <WebState as V2>::uniform1iv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform2iv(WebGLUniformLocation? location, Int32List v)`.
    fn uniform2iv(cx: &mut Cx<'_>, this: Platform, l: Option<Platform>, v: Ints) -> b::Result<()> {
        <WebState as V2>::uniform2iv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform3iv(WebGLUniformLocation? location, Int32List v)`.
    fn uniform3iv(cx: &mut Cx<'_>, this: Platform, l: Option<Platform>, v: Ints) -> b::Result<()> {
        <WebState as V2>::uniform3iv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniform4iv(WebGLUniformLocation? location, Int32List v)`.
    fn uniform4iv(cx: &mut Cx<'_>, this: Platform, l: Option<Platform>, v: Ints) -> b::Result<()> {
        <WebState as V2>::uniform4iv(cx, this, l, v, 0, 0)
    }

    /// `undefined uniformMatrix2fv(WebGLUniformLocation? location, GLboolean transpose, Float32List value)`.
    fn uniform_matrix2fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        transpose: bool,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform_matrix2fv(cx, this, l, transpose, v, 0, 0)
    }

    /// `undefined uniformMatrix3fv(WebGLUniformLocation? location, GLboolean transpose, Float32List value)`.
    fn uniform_matrix3fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        transpose: bool,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform_matrix3fv(cx, this, l, transpose, v, 0, 0)
    }

    /// `undefined uniformMatrix4fv(WebGLUniformLocation? location, GLboolean transpose, Float32List value)`.
    fn uniform_matrix4fv(
        cx: &mut Cx<'_>,
        this: Platform,
        l: Option<Platform>,
        transpose: bool,
        v: Floats,
    ) -> b::Result<()> {
        <WebState as V2>::uniform_matrix4fv(cx, this, l, transpose, v, 0, 0)
    }
}
