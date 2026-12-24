//! The extensions against a [`Recorder`](super::sink::Recorder) (ADR 0181
//! section 2): an extension is off until `getExtension`, what an enabled
//! one changes, the compressed texture calls and their records, and the
//! states of `WEBGL_lose_context`. Without a driver the context offers
//! every extension that swb knows. The error codes and their order are
//! compared with Chromium's in `tests/webgl_chrome_mac.rs` (probe cases
//! `extension-list`, `ext-float`, `ext-misc`, `ext-compressed`,
//! `ext-compressed-2`).

#![allow(clippy::unwrap_used, reason = "tests")]

use swb_gpu_ipc::Extension;

use super::compressed::{CompressedImage, CompressedRegion, CompressedSource};
use super::context::{Context, Param};
use super::tests::{context, error, errors, own};

const TEXTURE_2D: u32 = 0x0DE1;
const TEXTURE_3D: u32 = 0x806F;
const FRAMEBUFFER: u32 = 0x8D40;
const RENDERBUFFER: u32 = 0x8D41;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const COMPLETE: u32 = 0x8CD5;
const INCOMPLETE_ATTACHMENT: u32 = 0x8CD6;
const RGBA32F: u32 = 0x8814;
const RGBA16F: u32 = 0x881A;
const R16: u32 = 0x822A;
const DXT1: u32 = 0x83F0;
const DXT5: u32 = 0x83F3;
const INVALID_ENUM: u32 = 0x0500;
const INVALID_VALUE: u32 = 0x0501;
const INVALID_OPERATION: u32 = 0x0502;
const INVALID_FRAMEBUFFER_OPERATION: u32 = 0x0506;
const CONTEXT_LOST: u32 = 0x9242;
const TEXTURE_MAX_ANISOTROPY: u32 = 0x84FE;
const MAX_TEXTURE_MAX_ANISOTROPY: u32 = 0x84FF;
const DEPTH_CLAMP: u32 = 0x864F;

fn texture(gl: &mut Context, target: u32) -> u32 {
    let t = gl.create_texture().unwrap();
    gl.bind_texture(target, own(gl, t));
    t
}

fn last_record(recorder: &std::cell::RefCell<super::sink::Recorder>) -> String {
    recorder.borrow().commands.last().unwrap().1.clone()
}

#[test]
fn an_extension_is_off_until_get_extension() {
    let (mut gl, recorder) = context();
    let names = gl.supported_extensions().unwrap();
    assert!(names.contains(&"EXT_color_buffer_float") && names.contains(&"WEBGL_lose_context"));
    assert!(!names.contains(&"OES_texture_float"), "a WebGL 1 name");
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]), "{names:?}");
    texture(&mut gl, TEXTURE_2D);
    assert!(matches!(
        gl.parameter(MAX_TEXTURE_MAX_ANISOTROPY),
        Param::Null
    ));
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.tex_parameter(TEXTURE_2D, TEXTURE_MAX_ANISOTROPY, 4.0, true);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.set_capability(DEPTH_CLAMP, true);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    gl.tex_storage_2d(TEXTURE_2D, 1, R16, 4, 4);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert!(matches!(gl.parameter(0x9246), Param::Null));
    assert_eq!(error(&mut gl), INVALID_ENUM);

    // The name matches without regard to ASCII case; others are unknown.
    assert_eq!(
        gl.enable_extension("ext_TEXTURE_filter_anisotropic"),
        Some(Extension::TextureFilterAnisotropic)
    );
    assert_eq!(gl.enable_extension("OES_texture_float"), None);
    assert_eq!(
        gl.enable_extension("WEBKIT_EXT_texture_filter_anisotropic"),
        None
    );
    for name in [
        "EXT_depth_clamp",
        "EXT_texture_norm16",
        "WEBGL_debug_renderer_info",
    ] {
        assert!(gl.enable_extension(name).is_some(), "{name}");
    }
    assert!(matches!(gl.parameter(MAX_TEXTURE_MAX_ANISOTROPY), Param::Float(v) if v == 16.0));
    gl.tex_parameter(TEXTURE_2D, TEXTURE_MAX_ANISOTROPY, 4.0, true);
    assert_eq!(error(&mut gl), 0);
    let record = last_record(&recorder);
    assert!(
        record.starts_with("TexParameterFloat") && record.contains("MaxAnisotropy"),
        "{record}"
    );
    assert!(matches!(
        gl.tex_parameter_value(TEXTURE_2D, TEXTURE_MAX_ANISOTROPY),
        Param::Float(v) if v == 4.0
    ));
    for bad in [0.5, 17.0, f64::NAN, -1.0] {
        gl.tex_parameter(TEXTURE_2D, TEXTURE_MAX_ANISOTROPY, bad, true);
        assert_eq!(error(&mut gl), INVALID_VALUE, "{bad}");
    }
    gl.tex_parameter(TEXTURE_2D, TEXTURE_MAX_ANISOTROPY, 0.0, false);
    assert_eq!(error(&mut gl), INVALID_VALUE);
    let sampler = gl.create_sampler().unwrap();
    let sampler = own(&gl, sampler).unwrap();
    assert!(matches!(
        gl.sampler_parameter_value(sampler, TEXTURE_MAX_ANISOTROPY),
        Param::Float(v) if v == 1.0
    ));
    gl.sampler_parameter(sampler, TEXTURE_MAX_ANISOTROPY, 8.0, false);
    assert_eq!(error(&mut gl), 0);
    gl.set_capability(DEPTH_CLAMP, true);
    assert!(gl.is_enabled(DEPTH_CLAMP));
    assert_eq!(last_record(&recorder), "Enable { capability: DepthClamp }");
    gl.tex_storage_2d(TEXTURE_2D, 1, R16, 4, 4);
    assert_eq!(error(&mut gl), 0);
    // No driver names (ADR 0060 section 10).
    assert!(matches!(gl.parameter(0x9245), Param::Text("WebKit")));
    assert!(matches!(gl.parameter(0x9246), Param::Text("WebKit WebGL")));
}

#[test]
fn float_formats_become_renderable_and_filterable() {
    let (mut gl, _) = context();
    let t = texture(&mut gl, TEXTURE_2D);
    gl.tex_storage_2d(TEXTURE_2D, 1, RGBA32F, 4, 4);
    let f = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, f));
    gl.framebuffer_texture_2d(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, own(&gl, t), 0);
    assert_eq!(
        gl.check_framebuffer_status(FRAMEBUFFER),
        INCOMPLETE_ATTACHMENT
    );
    // A blended draw into it: the missing `EXT_float_blend` comes first.
    assert!(!gl.float_blend_missing());
    gl.set_capability(0x0BE2, true);
    assert!(gl.float_blend_missing());
    let r = gl.create_renderbuffer().unwrap();
    gl.bind_renderbuffer(RENDERBUFFER, own(&gl, r));
    gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA16F, [4, 4], false);
    assert_eq!(error(&mut gl), INVALID_ENUM);

    assert!(gl.enable_extension("EXT_color_buffer_half_float").is_some());
    assert_eq!(
        gl.check_framebuffer_status(FRAMEBUFFER),
        INCOMPLETE_ATTACHMENT
    );
    gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA16F, [4, 4], false);
    assert_eq!(error(&mut gl), 0);
    gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA32F, [4, 4], false);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert!(gl.float_blend_missing());

    assert!(gl.enable_extension("EXT_color_buffer_float").is_some());
    assert!(gl.extensions.has(Extension::FloatBlend), "enabled with it");
    assert!(!gl.float_blend_missing());
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), COMPLETE);
    gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA32F, [4, 4], false);
    assert_eq!(error(&mut gl), 0);
    // RGB16F is never color-renderable.
    gl.renderbuffer_storage(RENDERBUFFER, 0, 0x881B, [4, 4], false);
    assert_eq!(error(&mut gl), INVALID_ENUM);
    // The pair of the implementation: RGBA and FLOAT.
    assert!(matches!(gl.parameter(0x8B9B), Param::Int(0x1908)));
    assert!(matches!(gl.parameter(0x8B9A), Param::Int(0x1406)));
    // A renderbuffer of a floating-point format is an attachment like the
    // texture.
    gl.framebuffer_renderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, own(&gl, r));
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), COMPLETE);
    gl.framebuffer_texture_2d(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, own(&gl, t), 0);
    // A mipmap needs a filterable format too.
    gl.generate_mipmap(TEXTURE_2D);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert!(gl.enable_extension("OES_texture_float_linear").is_some());
    gl.generate_mipmap(TEXTURE_2D);
    assert_eq!(error(&mut gl), 0);
    gl.bind_framebuffer(FRAMEBUFFER, None);
    assert!(
        matches!(gl.parameter(0x8B9A), Param::Int(0x1401)),
        "the drawing buffer"
    );
}

fn image(size: [i32; 2], level: i32, format: u32) -> CompressedImage {
    CompressedImage {
        target: TEXTURE_2D,
        level,
        format,
        size: [size[0], size[1], 1],
        border: 0,
    }
}

fn region(offset: [i32; 2], size: [i32; 2], format: u32) -> CompressedRegion {
    CompressedRegion {
        target: TEXTURE_2D,
        level: 0,
        offset: [offset[0], offset[1], 0],
        size: [size[0], size[1], 1],
        format,
    }
}

#[test]
fn compressed_images_follow_the_block_rules() {
    use CompressedSource::{OutOfRange, View};
    let (mut gl, recorder) = context();
    texture(&mut gl, TEXTURE_2D);
    assert!(
        gl.compressed_tex_image(image([4, 4], 0, DXT1), false, View(8))
            .is_none()
    );
    assert_eq!(error(&mut gl), INVALID_ENUM, "the extension is off");
    assert!(
        gl.enable_extension("WEBGL_compressed_texture_s3tc")
            .is_some()
    );
    assert!(
        matches!(gl.parameter(0x86A3), Param::Uint32Array(v) if v == [DXT1, 0x83F1, 0x83F2, DXT5])
    );

    let start = gl.page.bytes();
    let upload = gl
        .compressed_tex_image(image([8, 8], 0, DXT1), false, View(32))
        .unwrap();
    assert_eq!(upload.len, 32);
    gl.compressed_upload(upload, &[0; 32]);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.page.bytes() - start, 32);
    assert!(last_record(&recorder).starts_with("Ext(CompressedTexImage"));
    let fails = |gl: &mut Context, size: [i32; 2], level: i32, source, code: u32| {
        assert!(
            gl.compressed_tex_image(image(size, level, DXT1), false, source)
                .is_none()
        );
        assert_eq!(error(gl), code, "{size:?} at {level}");
    };
    fails(&mut gl, [8, 8], 0, View(31), INVALID_VALUE);
    fails(&mut gl, [8, 8], 0, OutOfRange, INVALID_VALUE);
    let no_buffer = CompressedSource::Buffer {
        image_size: 32,
        offset: 0,
    };
    fails(&mut gl, [8, 8], 0, no_buffer, INVALID_OPERATION);
    fails(&mut gl, [5, 5], 0, View(32), INVALID_OPERATION);
    fails(&mut gl, [3, 3], 1, View(8), INVALID_OPERATION);
    fails(&mut gl, [-1, 4], 0, View(8), INVALID_VALUE);
    assert!(
        gl.compressed_tex_image(image([6, 6], 1, DXT1), false, View(32))
            .is_some()
    );
    assert!(
        gl.compressed_tex_image(image([0, 0], 0, DXT1), false, View(0))
            .is_some()
    );
    let mut bordered = image([4, 4], 0, DXT1);
    bordered.border = 1;
    assert!(gl.compressed_tex_image(bordered, false, View(8)).is_none());
    assert_eq!(error(&mut gl), INVALID_VALUE);

    // Regions of the 8 x 8 image.
    let upload = gl
        .compressed_tex_sub_image(region([4, 0], [4, 4], DXT1), false, View(8))
        .unwrap();
    gl.compressed_upload(upload, &[0; 8]);
    assert!(last_record(&recorder).starts_with("Ext(CompressedTexSubImage"));
    assert_eq!(gl.page.bytes() - start, 32, "a region costs nothing");
    let fails = |gl: &mut Context, offset, size, format, len, code: u32| {
        assert!(
            gl.compressed_tex_sub_image(region(offset, size, format), false, View(len))
                .is_none()
        );
        assert_eq!(error(gl), code, "{offset:?} {size:?}");
    };
    fails(&mut gl, [2, 0], [4, 4], DXT1, 8, INVALID_OPERATION);
    fails(&mut gl, [0, 0], [2, 2], DXT1, 8, INVALID_OPERATION);
    fails(&mut gl, [4, 4], [8, 8], DXT1, 32, INVALID_VALUE);
    fails(&mut gl, [0, 0], [4, 4], DXT5, 16, INVALID_OPERATION);
    fails(&mut gl, [0, 0], [4, 4], 0x8058, 8, INVALID_ENUM);
    fails(&mut gl, [0, 0], [4, 4], DXT1, 9, INVALID_VALUE);
    // No pixels and no copy into a compressed image.
    gl.generate_mipmap(TEXTURE_2D);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

/// `texStorage2D/3D` with a compressed format: every level, in whole
/// blocks at level 0.
#[test]
fn compressed_storage_has_every_level() {
    use CompressedSource::View;
    let (mut gl, recorder) = context();
    assert!(
        gl.enable_extension("WEBGL_compressed_texture_s3tc")
            .is_some()
    );
    texture(&mut gl, TEXTURE_2D);
    let before = gl.page.bytes();
    gl.tex_storage_2d(TEXTURE_2D, 3, DXT1, 8, 8);
    assert_eq!(error(&mut gl), 0);
    assert!(last_record(&recorder).starts_with("Ext(CompressedTexStorage"));
    assert_eq!(gl.page.bytes() - before, 32 + 8 + 8);
    assert!(
        gl.compressed_tex_image(image([8, 8], 0, DXT1), false, View(32))
            .is_none()
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION, "immutable");
    assert!(
        gl.compressed_tex_sub_image(region([0, 0], [8, 8], DXT1), false, View(32))
            .is_some()
    );
    texture(&mut gl, TEXTURE_2D);
    gl.tex_storage_2d(TEXTURE_2D, 1, DXT1, 6, 6);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.tex_storage_2d(TEXTURE_2D, 5, DXT1, 8, 8);
    assert_eq!(error(&mut gl), INVALID_OPERATION, "too many levels");
    // A 3D texture takes no S3TC format.
    texture(&mut gl, TEXTURE_3D);
    gl.tex_storage_3d(TEXTURE_3D, 1, DXT1, [4, 4, 4]);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    let cube = CompressedImage {
        target: TEXTURE_3D,
        size: [4, 4, 4],
        ..image([4, 4], 0, DXT1)
    };
    assert!(gl.compressed_tex_image(cube, true, View(32)).is_none());
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert!(gl.compressed_tex_image(cube, false, View(32)).is_none());
    assert_eq!(
        error(&mut gl),
        INVALID_ENUM,
        "the 2D call takes no 3D target"
    );
}

#[test]
fn lose_context_waits_for_restore_context() {
    let (mut gl, _) = context();
    assert!(!gl.restore_by_extension());
    assert_eq!(error(&mut gl), INVALID_OPERATION, "not lost");
    gl.lose_by_extension();
    assert!(!gl.live());
    assert_eq!(errors(&mut gl), [CONTEXT_LOST]);
    assert!(gl.supported_extensions().is_none());
    assert_eq!(gl.enable_extension("WEBGL_lose_context"), None);
    gl.lose_by_extension();
    assert_eq!(error(&mut gl), INVALID_OPERATION, "lost already");
    assert!(!gl.restore_by_extension());
    assert_eq!(error(&mut gl), INVALID_OPERATION, "the event did not fire");
    assert!(gl.shared.manual_loss_event(true));
    assert!(gl.restore_by_extension());
    assert!(!gl.restore_by_extension(), "the restore waits already");
    assert_eq!(error(&mut gl), 0);

    // The page did not cancel the event: the context stays lost.
    let (mut gl, _) = context();
    gl.lose_by_extension();
    assert!(gl.shared.manual_loss_event(false));
    assert!(!gl.restore_by_extension());
    assert_eq!(errors(&mut gl), [CONTEXT_LOST, INVALID_OPERATION]);

    // A loss by the GPU process is not the extension's.
    let (mut gl, _) = context();
    gl.page.lose_restorable(&gl.shared);
    assert!(!gl.shared.manual_loss_event(true));
    assert!(!gl.restore_by_extension());
    assert_eq!(errors(&mut gl), [CONTEXT_LOST, INVALID_OPERATION]);
}

#[test]
fn debug_shaders_and_the_completion_status() {
    let (mut gl, _) = context();
    let shader = gl.create_shader(0x8B31).unwrap().unwrap();
    let shader = own(&gl, shader).unwrap();
    assert!(matches!(gl.shader_parameter(shader, 0x91B1), Param::Null));
    assert_eq!(error(&mut gl), INVALID_ENUM);
    assert!(gl.enable_extension("KHR_parallel_shader_compile").is_some());
    assert!(matches!(
        gl.shader_parameter(shader, 0x91B1),
        Param::Bool(true)
    ));
    let source = "#version 300 es\nvoid main() { gl_Position = vec4(0.0); }\n";
    gl.shader_source(shader, source.to_owned());
    assert_eq!(gl.translated_shader_source(shader), "", "not compiled");
    gl.compile_shader(shader);
    assert_eq!(gl.translated_shader_source(shader), source);
    // A new source changes the answer at the next compile only.
    let later = "#version 300 es\nvoid main() { gl_Position = vec4(1.0); }\n";
    gl.shader_source(shader, later.to_owned());
    assert_eq!(gl.translated_shader_source(shader), source);
    gl.shader_source(shader, later.to_owned());
    assert_eq!(gl.translated_shader_source(shader), source);
    assert_eq!(
        gl.shared.retained.get(),
        (source.len() + later.len()) as u64
    );
    gl.compile_shader(shader);
    assert_eq!(gl.translated_shader_source(shader), later);
    assert_eq!(gl.shared.retained.get(), later.len() as u64);
    gl.shader_source(shader, "nothing".to_owned());
    assert_eq!(gl.shared.retained.get(), (later.len() + 7) as u64);
    gl.compile_shader(shader);
    assert_eq!(
        gl.translated_shader_source(shader),
        "",
        "the compile failed"
    );
    assert_eq!(error(&mut gl), 0);
    // The kept source of a compile ends with the shader.
    gl.shader_source(shader, source.to_owned());
    gl.compile_shader(shader);
    gl.shader_source(shader, later.to_owned());
    gl.delete_shader(Some(shader));
    assert_eq!(gl.shared.retained.get(), 0);
    assert_eq!(gl.translated_shader_source(shader), "");
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    let _ = INVALID_FRAMEBUFFER_OPERATION;
}
