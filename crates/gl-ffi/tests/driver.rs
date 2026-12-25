//! Tests that open EGL and make contexts (feature `driver-tests`; not in
//! `just check`). They run on Mesa's software renderer only:
//!
//! ```text
//! __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
//!     LP_NUM_THREADS=2 cargo test -p swb-gl-ffi --features driver-tests
//! ```
//!
//! Each test first checks that glvnd is limited to Mesa's vendor file and
//! that the renderer is llvmpipe, and panics otherwise, so that no test
//! runs on a GPU (docs/testing.md, "The EGL and OpenGL ES boundary").

use std::os::fd::OwnedFd;
use std::rc::Rc;

#[cfg(not(target_os = "macos"))]
use rustix::fs::{MemfdFlags, SealFlags};
use swb_gl_ffi::{
    Access, BufferData, Bytes, BytesMut, Display, FLOAT_LIMITS, GL_ALREADY_SIGNALED,
    GL_ARRAY_BUFFER, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_CONDITION_SATISFIED,
    GL_DRAW_FRAMEBUFFER, GL_ELEMENT_ARRAY_BUFFER, GL_FLOAT, GL_FRAGMENT_SHADER, GL_FRAMEBUFFER,
    GL_FRAMEBUFFER_COMPLETE, GL_HIGH_FLOAT, GL_MAX_TEXTURE_SIZE, GL_MAX_VIEWPORT_DIMS, GL_NEAREST,
    GL_NO_ERROR, GL_READ_FRAMEBUFFER, GL_RGBA, GL_RGBA8, GL_STATIC_DRAW, GL_TEXTURE_2D,
    GL_TEXTURE_2D_ARRAY, GL_TRIANGLES, GL_UNSIGNED_BYTE, GL_UNSIGNED_SHORT, GL_VERTEX_SHADER,
    GlContext, INTEGER_LIMITS, PixelLayout, Program, SharedMemory, transfer_size,
};

/// A context on Apple's software renderer (macOS, ADR 0179); panics unless
/// `SWB_WEBGL_RENDERER` is `software` and the renderer is that one. For a
/// run by hand on the GPU, set `SWB_WEBGL_RENDERER=accelerated` and
/// `SWB_DRIVER_TESTS_ON_GPU=1`.
#[cfg(target_os = "macos")]
fn context() -> GlContext {
    one_test_at_a_time();
    let choice = std::env::var(swb_gl_ffi::RENDERER_ENV).unwrap_or_default();
    let on_gpu = choice == "accelerated" && std::env::var_os("SWB_DRIVER_TESTS_ON_GPU").is_some();
    assert!(
        choice == "software" || on_gpu,
        "set SWB_WEBGL_RENDERER=software (the driver tests run on Apple's software renderer only)"
    );
    let display = Display::open().expect("a renderer with OpenGL 4.1");
    let context = GlContext::new(&display).expect("a context");
    let info = context.info().expect("the context's strings");
    assert!(
        info.renderer.contains("Apple Software Renderer") != on_gpu,
        "the driver tests run on Apple's software renderer only, not on {:?}",
        info.renderer
    );
    context
}

/// macOS: lets the tests of this binary use the driver one after the
/// other. The thread of a test takes a lock at its first context and keeps
/// it until the thread ends (the contexts of the test are gone then).
///
/// Apple's software renderer does not hold several threads that draw at
/// once: twice in about twelve runs of this binary a `glDrawArrays` never
/// came back (it waited in `cvmRequestFunctionPointerArrayWrite` of
/// `libCVMSPluginSupport` for a wake-up, while every other test thread had
/// ended). The GPU process draws on one thread.
#[cfg(target_os = "macos")]
fn one_test_at_a_time() {
    use std::cell::RefCell;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    static DRIVER: Mutex<()> = Mutex::new(());
    thread_local! {
        static HELD: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
    }
    HELD.with(|held| {
        held.borrow_mut()
            .get_or_insert_with(|| DRIVER.lock().unwrap_or_else(PoisonError::into_inner));
    });
}

/// A context on llvmpipe; panics unless glvnd is limited to Mesa's vendor
/// file and the renderer is llvmpipe.
#[cfg(not(target_os = "macos"))]
fn context() -> GlContext {
    let vendor_file = std::env::var("__EGL_VENDOR_LIBRARY_FILENAMES").unwrap_or_default();
    let names_mesa =
        std::fs::read_to_string(&vendor_file).is_ok_and(|text| text.contains("libEGL_mesa"));
    assert!(
        names_mesa,
        "set __EGL_VENDOR_LIBRARY_FILENAMES to Mesa's vendor file (llvmpipe only; got {vendor_file:?})"
    );
    let display = Display::open().expect("an EGL display with OpenGL ES 3.0 and robust access");
    let context = GlContext::new(&display).expect("a context");
    let info = context.info().expect("the context's strings");
    assert!(
        info.renderer.contains("llvmpipe"),
        "the driver tests run on llvmpipe only, not on {:?}",
        info.renderer
    );
    context
}

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }
";

const FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform vec4 u_color;
out vec4 color;
void main() { color = u_color; }
";

const TEXTURE_FRAGMENT: &str = "#version 300 es
precision mediump float;
precision mediump sampler2DArray;
uniform sampler2DArray u_texture;
uniform int u_layer;
out vec4 color;
void main() { color = texelFetch(u_texture, ivec3(ivec2(gl_FragCoord.xy), u_layer), 0); }
";

/// A linked program of the two sources.
fn program(gl: &GlContext, vertex: &str, fragment: &str) -> Program {
    let program = gl.create_program().expect("program");
    for (kind, source) in [(GL_VERTEX_SHADER, vertex), (GL_FRAGMENT_SHADER, fragment)] {
        let shader = gl.create_shader(kind).expect("shader");
        gl.shader_source(&shader, source.as_bytes())
            .expect("source");
        gl.compile_shader(&shader).expect("compile");
        assert!(
            gl.compile_status(&shader).expect("status"),
            "{}",
            gl.shader_info_log(&shader).unwrap_or_default()
        );
        gl.attach_shader(&program, &shader).expect("attach");
        gl.delete_shader(shader).expect("delete");
    }
    gl.link_program(&program).expect("link");
    assert!(gl.link_status(&program).expect("status"));
    program
}

/// A framebuffer with an RGBA8 renderbuffer of `size` (`samples` 0: single
/// sample), bound for drawing and reading.
fn target(
    gl: &GlContext,
    size: i32,
    samples: i32,
) -> (swb_gl_ffi::Framebuffer, swb_gl_ffi::Renderbuffer) {
    let framebuffer = gl.create_framebuffer().expect("framebuffer");
    let color = gl.create_renderbuffer().expect("renderbuffer");
    gl.bind_renderbuffer(Some(&color)).expect("bind");
    gl.renderbuffer_storage(samples, GL_RGBA8, size, size)
        .expect("storage");
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
        .expect("bind");
    gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, Some(&color))
        .expect("attach");
    assert_eq!(
        gl.check_framebuffer_status(GL_FRAMEBUFFER).expect("status"),
        GL_FRAMEBUFFER_COMPLETE
    );
    gl.viewport(0, 0, size, size).expect("viewport");
    (framebuffer, color)
}

/// A shared memory object of `len` bytes, as the browser makes it on macOS.
#[cfg(target_os = "macos")]
fn sealed_file(len: u64) -> OwnedFd {
    swb_gl_ffi::shared_memory_file(len).expect("a shared memory object")
}

/// A sealed memfd of `len` bytes, as the browser makes it.
#[cfg(not(target_os = "macos"))]
fn sealed_file(len: u64) -> OwnedFd {
    let fd = rustix::fs::memfd_create("swb-test", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)
        .expect("memfd");
    rustix::fs::ftruncate(&fd, len).expect("size");
    rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW).expect("seals");
    fd
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A buffer of 2D positions for attribute 0, bound and enabled.
fn positions(gl: &mut GlContext, stride: i32, values: &[f32]) -> swb_gl_ffi::Buffer {
    let buffer = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&buffer))
        .expect("bind");
    let bytes = floats(values);
    gl.buffer_data(
        GL_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&bytes)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.vertex_attrib_pointer(0, 2, GL_FLOAT, false, stride, 0)
        .expect("pointer");
    gl.enable_vertex_attrib_array(0).expect("enable");
    buffer
}

/// The RGBA bytes of the read framebuffer's `size` x `size` pixels.
fn read_rgba(gl: &mut GlContext, size: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    gl.read_pixels(
        0,
        0,
        size,
        size,
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        BytesMut::Slice(&mut pixels),
    )
    .expect("read");
    pixels
}

#[test]
fn the_context_has_robust_access_and_the_limits() {
    let gl = context();
    let info = gl.info().expect("info");
    assert!(info.robust_access);
    #[cfg(not(target_os = "macos"))]
    {
        assert!(info.lose_context_on_reset);
        assert!(info.version.starts_with("OpenGL ES 3."), "{}", info.version);
        assert_eq!(gl.reset_status().expect("status"), Some(GL_NO_ERROR));
    }
    // The reset status is the restart status of CGL (ADR 0179 section 11).
    #[cfg(target_os = "macos")]
    {
        assert!(info.version.starts_with("4.1"), "{}", info.version);
        assert_eq!(gl.reset_status().expect("status"), Some(GL_NO_ERROR));
    }
    for &(pname, count) in INTEGER_LIMITS {
        assert_eq!(gl.integer_limit(pname).expect("limit").len(), count);
    }
    for &(pname, count) in FLOAT_LIMITS {
        assert_eq!(gl.float_limit(pname).expect("limit").len(), count);
    }
    assert!(gl.integer_limit(GL_MAX_TEXTURE_SIZE).expect("limit")[0] >= 2048);
    let dims = gl.integer_limit(GL_MAX_VIEWPORT_DIMS).expect("limit");
    assert!(dims[0] >= 2048 && dims[1] >= 2048);
    let [min, max, bits] = gl
        .shader_precision(GL_FRAGMENT_SHADER, GL_HIGH_FLOAT)
        .expect("precision");
    assert!(min > 0 && max > 0 && bits >= 16, "{min} {max} {bits}");
    assert!(
        gl.integer_limit(0x86A3).is_err(),
        "COMPRESSED_TEXTURE_FORMATS"
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    log::info!("display: {:?}", gl.display().info().kind);
}

#[test]
fn draws_are_read_back_into_memory_and_shared_memory() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 8, 0);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let color = gl
        .uniform_location(&program, "u_color")
        .expect("query")
        .expect("an active uniform");
    assert!(
        gl.uniform_location(&program, "nope")
            .expect("query")
            .is_none()
    );
    gl.uniform_float(&color, 4, &[1.0, 0.0, 0.0, 1.0])
        .expect("uniform");
    // A triangle that covers the lower left half, and one for the upper
    // right through indices.
    let buffer = positions(&mut gl, 8, &[-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0]);
    gl.clear_color([0.0, 0.0, 1.0, 1.0]).expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    let pixels = read_rgba(&mut gl, 8);
    let pixel = |p: &[u8], x: usize, y: usize| {
        [
            p[(y * 8 + x) * 4],
            p[(y * 8 + x) * 4 + 1],
            p[(y * 8 + x) * 4 + 2],
        ]
    };
    assert_eq!(pixel(&pixels, 0, 0), [255, 0, 0]);
    assert_eq!(pixel(&pixels, 7, 7), [0, 0, 255]);

    let indices: Vec<u8> = [1u16, 3, 2].iter().flat_map(|i| i.to_le_bytes()).collect();
    let elements = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&elements))
        .expect("bind");
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&indices)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.uniform_float(&color, 4, &[0.0, 1.0, 0.0, 1.0])
        .expect("uniform");
    gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
        .expect("draw");
    // Into shared memory, with a pack layout of rows of 9 pixels.
    let layout = PixelLayout {
        row_length: 9,
        alignment: 8,
        ..PixelLayout::TIGHT
    };
    let needed = transfer_size(GL_RGBA, GL_UNSIGNED_BYTE, [8, 8, 1], &layout).expect("size");
    let shared = SharedMemory::map(sealed_file(needed), needed, Access::ReadWrite).expect("map");
    let range = shared.range(0, needed).expect("range");
    gl.read_pixels(
        0,
        0,
        8,
        8,
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &layout,
        BytesMut::Shared(range),
    )
    .expect("read");
    let fence = gl.fence().expect("fence");
    let status = gl.client_wait(&fence, true, 5_000_000_000).expect("wait");
    assert!(status == GL_ALREADY_SIGNALED || status == GL_CONDITION_SATISFIED);
    gl.delete_fence(fence).expect("delete");
    let mut copy = vec![0u8; needed as usize];
    shared.read(0, &mut copy).expect("copy out");
    let at = |x: usize, y: usize| {
        let i = y * 9 * 4 + x * 4;
        [copy[i], copy[i + 1], copy[i + 2]]
    };
    assert_eq!(at(0, 0), [255, 0, 0]);
    assert_eq!(at(7, 7), [0, 255, 0]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    gl.delete_buffer(buffer).expect("delete");
    // The attribute lost its buffer with the delete.
    assert!(gl.draw_arrays(GL_TRIANGLES, 0, 3).is_err());
    gl.delete_buffer(elements).expect("delete");
    assert!(
        gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
            .is_err()
    );
    gl.delete_program(program).expect("delete");
}

#[test]
fn a_multisample_resolve_and_a_flipped_blit() {
    let mut gl = context();
    let (multisample, _ms_color) = target(&gl, 4, 4);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let color = gl
        .uniform_location(&program, "u_color")
        .expect("query")
        .expect("active");
    gl.uniform_float(&color, 4, &[1.0, 1.0, 1.0, 1.0])
        .expect("uniform");
    // A triangle over the bottom row only: (-1,-1), (1,-1), (-1,-0.5)
    // covers the pixels of row 0.
    let _buffer = positions(&mut gl, 0, &[-1.0, -1.0, 3.0, -1.0, -1.0, -0.4]);
    gl.clear_color([0.0, 0.0, 0.0, 1.0]).expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    // Resolve into a single-sample target, then flip into another.
    let (resolve, _r) = target(&gl, 4, 0);
    let (flipped, _f) = target(&gl, 4, 0);
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&multisample))
        .expect("bind");
    gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(&resolve))
        .expect("bind");
    gl.blit_framebuffer([0, 0, 4, 4], [0, 0, 4, 4], GL_COLOR_BUFFER_BIT, GL_NEAREST)
        .expect("resolve");
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&resolve))
        .expect("bind");
    gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(&flipped))
        .expect("bind");
    gl.blit_framebuffer([0, 0, 4, 4], [0, 4, 4, 0], GL_COLOR_BUFFER_BIT, GL_NEAREST)
        .expect("flip");
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(&flipped))
        .expect("bind");
    let pixels = read_rgba(&mut gl, 4);
    // Row 0 of the drawing is row 3 of the flipped image.
    assert_eq!(&pixels[3 * 16..3 * 16 + 4], &[255, 255, 255, 255]);
    assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn texture_uploads_follow_the_unpack_layout() {
    let mut gl = context();
    let texture = gl.create_texture().expect("texture");
    gl.active_texture(0).expect("unit");
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, Some(&texture))
        .expect("bind");
    gl.tex_storage_3d(GL_TEXTURE_2D_ARRAY, 1, GL_RGBA8, [4, 4, 2])
        .expect("storage");
    let layout = PixelLayout {
        alignment: 8,
        row_length: 6,
        image_height: 7,
        skip_pixels: 1,
        skip_rows: 2,
        skip_images: 1,
    };
    let needed =
        transfer_size(GL_RGBA, GL_UNSIGNED_BYTE, [4, 4, 2], &layout).expect("size") as usize;
    let (stride, image) = (6 * 4, 6 * 4 * 7);
    let mut source = vec![7u8; needed];
    for z in 0..2 {
        for y in 0..4 {
            for x in 0..4 {
                let i = 4 + (2 + y) * stride + (1 + z) * image + x * 4;
                source[i..i + 4].copy_from_slice(&[
                    (x * 40) as u8,
                    (y * 40) as u8,
                    (z * 100 + 10) as u8,
                    255,
                ]);
            }
        }
    }
    assert!(
        gl.tex_sub_image_3d(
            GL_TEXTURE_2D_ARRAY,
            0,
            [0, 0, 0],
            [4, 4, 2],
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &layout,
            Bytes::Slice(&source[..needed - 1])
        )
        .is_err(),
        "one byte short"
    );
    gl.tex_sub_image_3d(
        GL_TEXTURE_2D_ARRAY,
        0,
        [0, 0, 0],
        [4, 4, 2],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &layout,
        Bytes::Slice(&source),
    )
    .expect("upload");
    gl.tex_parameteri(GL_TEXTURE_2D_ARRAY, 0x2801, GL_NEAREST as i32)
        .expect("min filter");
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, TEXTURE_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let sampler = gl
        .uniform_location(&program, "u_texture")
        .expect("query")
        .expect("active");
    gl.uniform_int(&sampler, 1, &[0]).expect("uniform");
    let layer = gl
        .uniform_location(&program, "u_layer")
        .expect("query")
        .expect("active");
    gl.uniform_int(&layer, 1, &[1]).expect("uniform");
    let _buffer = positions(&mut gl, 0, &[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    let pixels = read_rgba(&mut gl, 4);
    for y in 0..4 {
        for x in 0..4 {
            let i = (y * 4 + x) * 4;
            assert_eq!(
                &pixels[i..i + 4],
                &[(x * 40) as u8, (y * 40) as u8, 110, 255],
                "{x} {y}"
            );
        }
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn the_layer_refuses_what_would_read_or_write_other_memory() {
    let mut gl = context();
    let mut other = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    // An enabled attribute without a buffer, an indexed draw without an
    // element array buffer.
    gl.enable_vertex_attrib_array(1).expect("enable");
    assert!(gl.draw_arrays(GL_TRIANGLES, 0, 3).is_err());
    gl.disable_vertex_attrib_array(1).expect("disable");
    assert!(gl.draw_arrays(GL_TRIANGLES, 0, 3).is_ok());
    // The core profile of macOS gives INVALID_OPERATION for a draw without
    // a program; OpenGL ES draws nothing and gives no error.
    #[cfg(target_os = "macos")]
    assert_eq!(
        gl.get_error().expect("error"),
        swb_gl_ffi::GL_INVALID_OPERATION
    );
    assert!(
        gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
            .is_err()
    );
    // A pointer without an array buffer, and a buffer target outside the
    // subset.
    assert!(
        gl.vertex_attrib_pointer(0, 2, GL_FLOAT, false, 0, 64)
            .is_err()
    );
    let buffer = gl.create_buffer().expect("buffer");
    assert!(
        gl.bind_buffer(0x8F3F, Some(&buffer)).is_err(),
        "DRAW_INDIRECT_BUFFER"
    );
    assert!(
        gl.buffer_data(GL_ARRAY_BUFFER, BufferData::Size(16), GL_STATIC_DRAW)
            .is_err(),
        "no buffer bound"
    );
    // A handle of another context.
    assert!(other.bind_buffer(GL_ARRAY_BUFFER, Some(&buffer)).is_err());
    assert!(other.delete_buffer(buffer).is_err());
    // Too few bytes for a read; a pack layout with image parameters.
    let mut small = vec![0u8; 63];
    assert!(
        gl.read_pixels(
            0,
            0,
            4,
            4,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &PixelLayout::TIGHT,
            BytesMut::Slice(&mut small)
        )
        .is_err()
    );
    let mut enough = vec![0u8; 64];
    let image = PixelLayout {
        skip_images: 1,
        ..PixelLayout::TIGHT
    };
    assert!(
        gl.read_pixels(
            0,
            0,
            4,
            4,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &image,
            BytesMut::Slice(&mut enough)
        )
        .is_err()
    );
    // A read into read-only shared memory.
    let shared = SharedMemory::map(sealed_file(64), 64, Access::ReadOnly).expect("map");
    let range = shared.range(0, 64).expect("range");
    assert!(
        gl.read_pixels(
            0,
            0,
            4,
            4,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &PixelLayout::TIGHT,
            BytesMut::Shared(range)
        )
        .is_err()
    );
    // Uniform values that are not a multiple of the vector size.
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let color = gl
        .uniform_location(&program, "u_color")
        .expect("query")
        .expect("active");
    assert!(gl.uniform_float(&color, 4, &[1.0, 0.0, 0.0]).is_err());
    assert!(
        other
            .uniform_float(&color, 4, &[1.0, 0.0, 0.0, 1.0])
            .is_err()
    );
    // Nothing that was refused reached the driver.
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    assert_eq!(other.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn a_failed_compile_has_a_log() {
    let gl = context();
    let shader = gl.create_shader(GL_FRAGMENT_SHADER).expect("shader");
    gl.shader_source(&shader, b"#version 300 es\nvoid main() { undefined(); }\n")
        .expect("source");
    gl.compile_shader(&shader).expect("compile");
    assert!(!gl.compile_status(&shader).expect("status"));
    assert_ne!(gl.shader_info_log(&shader).expect("log"), "");
    let program = gl.create_program().expect("program");
    gl.attach_shader(&program, &shader).expect("attach");
    gl.link_program(&program).expect("link");
    assert!(!gl.link_status(&program).expect("status"));
    assert_ne!(gl.program_info_log(&program).expect("log"), "");
}

#[test]
fn contexts_on_one_thread_keep_their_own_state() {
    let mut first = context();
    let mut second = context();
    assert!(Rc::ptr_eq(first.display(), first.display()));
    let (_framebuffer, _color) = target(&first, 4, 0);
    let buffer = first.create_buffer().expect("buffer");
    first
        .bind_buffer(GL_ARRAY_BUFFER, Some(&buffer))
        .expect("bind");
    // The second context has no array buffer bound.
    assert!(
        second
            .vertex_attrib_pointer(0, 2, GL_FLOAT, false, 0, 0)
            .is_err()
    );
    first
        .vertex_attrib_pointer(0, 2, GL_FLOAT, false, 0, 0)
        .expect("pointer");
    first.enable_vertex_attrib_array(0).expect("enable");
    second.enable_vertex_attrib_array(0).expect("enable");
    assert!(first.draw_arrays(GL_TRIANGLES, 0, 0).is_ok());
    assert!(second.draw_arrays(GL_TRIANGLES, 0, 0).is_err());
    drop(second);
    assert!(first.draw_arrays(GL_TRIANGLES, 0, 0).is_ok());
    assert_eq!(first.get_error().expect("error"), GL_NO_ERROR);
}

/// Opening a display makes a test context current on this thread and
/// releases it; a context made before must make itself current again
/// (5a1 review: its calls ran with no context and gave zeros).
#[test]
fn a_display_opened_later_does_not_take_the_current_context() {
    let mut gl = context();
    let _again = Display::open().expect("a second display open");
    assert!(gl.integer_limit(GL_MAX_TEXTURE_SIZE).expect("limit")[0] >= 2048);
    gl.create_buffer().expect("a buffer after the display open");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// Vertex array objects of the page (M23 step 5b1): each has its own
/// attributes and element array buffer; the context's own one comes back
/// for `None` and after the bound one is deleted; a draw never reads
/// through an attribute or an element array without a buffer. The draws
/// run into a complete framebuffer, so that a vertex fetch would happen,
/// and the test asks the driver for its bindings.
#[test]
fn vertex_arrays_never_read_client_memory() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let array = gl.create_vertex_array().expect("a vertex array");
    gl.bind_vertex_array(Some(&array)).expect("bind");
    gl.enable_vertex_attrib_array(0).expect("enable");
    assert!(
        gl.draw_arrays(GL_TRIANGLES, 0, 3).is_err(),
        "an enabled attribute without a buffer"
    );
    let buffer = positions(&mut gl, 0, &[0.0; 6]);
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("a draw");
    assert!(
        gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
            .is_err(),
        "no element array buffer"
    );
    let indices = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&indices))
        .expect("bind");
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&[0, 0, 1, 0, 2, 0])),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.draw_elements_instanced(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0, Some(2))
        .expect("an instanced indexed draw");
    let (attribute, element) = gl.driver_bindings(0).expect("bindings");
    assert_ne!((attribute, element), (0, 0), "the driver has both buffers");
    // The context's own vertex array has neither.
    gl.bind_vertex_array(None).expect("bind the default");
    assert!(
        gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
            .is_err()
    );
    assert_eq!(gl.driver_bindings(0).expect("bindings"), (0, 0));
    // Deleted while not bound: the driver keeps both in the array (OpenGL
    // ES 3.0.6 Appendix D.1.2), and the draw runs.
    gl.delete_buffer(buffer).expect("delete");
    gl.delete_buffer(indices).expect("delete");
    gl.bind_vertex_array(Some(&array)).expect("bind");
    assert_eq!(
        gl.driver_bindings(0).expect("bindings"),
        (attribute, element),
        "the driver keeps the deleted buffers in the array"
    );
    gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
        .expect("the buffers live on in the array");
    gl.delete_vertex_array(array)
        .expect("delete the bound array");
    assert_eq!(gl.driver_bindings(0).expect("bindings"), (0, 0));
    gl.draw_arrays(GL_TRIANGLES, 0, 3)
        .expect("the context's own array is bound again");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The layer asks the driver before each draw: a buffer that the driver
/// has unbound from an enabled attribute or from the element array, which
/// the shadow does not know, refuses the draw and nothing reaches the
/// driver's draw.
#[test]
fn a_draw_is_refused_when_the_driver_has_no_buffer() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let array = gl.create_vertex_array().expect("a vertex array");
    gl.bind_vertex_array(Some(&array)).expect("bind");
    let buffer = positions(&mut gl, 0, &[0.0; 6]);
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("a draw");
    gl.delete_buffer_behind_the_shadow(&buffer)
        .expect("delete in the driver only");
    assert_eq!(gl.driver_bindings(0).expect("bindings").0, 0);
    assert!(
        gl.draw_arrays(GL_TRIANGLES, 0, 3).is_err(),
        "the driver has no buffer for attribute 0"
    );
    assert!(
        gl.draw_arrays_instanced(GL_TRIANGLES, 0, 3, Some(2))
            .is_err()
    );
    // A disabled attribute is not asked about.
    gl.disable_vertex_attrib_array(0).expect("disable");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("no attribute");
    // The element array buffer, in the same way.
    let indices = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&indices))
        .expect("bind");
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&[0, 0, 1, 0, 2, 0])),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
        .expect("an indexed draw");
    gl.delete_buffer_behind_the_shadow(&indices)
        .expect("delete in the driver only");
    assert_eq!(gl.driver_bindings(0).expect("bindings").1, 0);
    assert!(
        gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0)
            .is_err(),
        "the driver has no element array buffer"
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// `getBufferSubData` through a mapping of `COPY_READ_BUFFER`; a range
/// outside the buffer is refused by the driver and copies nothing.
#[test]
fn buffer_ranges_are_read_through_a_mapping() {
    let mut gl = context();
    let buffer = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&buffer))
        .expect("bind");
    let bytes: Vec<u8> = (0..64).collect();
    gl.buffer_data(
        GL_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&bytes)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    let mut out = vec![0u8; 8];
    assert!(
        gl.read_buffer_range(&buffer, 10, BytesMut::Slice(&mut out))
            .expect("read")
    );
    assert_eq!(out, bytes[10..18]);
    let mut far = vec![7u8; 8];
    assert!(
        !gl.read_buffer_range(&buffer, 60, BytesMut::Slice(&mut far))
            .expect("refused range")
    );
    assert_eq!(far, [7; 8], "nothing copied");
    assert_ne!(gl.get_error().expect("error"), GL_NO_ERROR);
    // The copy targets: copyBufferSubData within the buffer.
    gl.bind_buffer(0x8F36, Some(&buffer))
        .expect("COPY_READ_BUFFER");
    gl.bind_buffer(0x8F37, Some(&buffer))
        .expect("COPY_WRITE_BUFFER");
    gl.copy_buffer_sub_data([0x8F36, 0x8F37], 0, 32, 8)
        .expect("copy");
    gl.read_buffer_range(&buffer, 32, BytesMut::Slice(&mut out))
        .expect("read");
    assert_eq!(out, bytes[0..8]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// `len` readable bytes that end where an unreadable area starts: a read
/// past them by the driver ends the test with a fault.
struct Guarded {
    base: *mut std::ffi::c_void,
    total: usize,
    start: usize,
    len: usize,
}

/// The size of the guard area and the unit of the readable area: a
/// multiple of every page size of Linux (4, 16 and 64 KiB).
const GUARD: usize = 64 << 10;

impl Guarded {
    fn new(len: usize) -> Guarded {
        use rustix::mm::{MapFlags, MprotectFlags, ProtFlags};
        let readable = len.next_multiple_of(GUARD).max(GUARD);
        let total = readable + GUARD;
        // SAFETY: a new private anonymous mapping; no existing memory is
        // touched.
        let base = unsafe {
            rustix::mm::mmap_anonymous(
                std::ptr::null_mut(),
                total,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::PRIVATE,
            )
        }
        .expect("mmap");
        let guard = base.cast::<u8>().wrapping_add(readable).cast();
        // SAFETY: the last `GUARD` bytes of the mapping just made, page
        // aligned (`readable` is a multiple of every page size).
        unsafe { rustix::mm::mprotect(guard, GUARD, MprotectFlags::empty()) }.expect("mprotect");
        Guarded {
            base,
            total,
            start: readable - len,
            len,
        }
    }

    /// The readable bytes.
    fn bytes(&mut self) -> &mut [u8] {
        let start = self.base.cast::<u8>().wrapping_add(self.start);
        // SAFETY: `start..start + len` lies in the readable part of the
        // mapping, which lives as long as `self`; `&mut self` makes it the
        // only reference.
        unsafe { std::slice::from_raw_parts_mut(start, self.len) }
    }
}

impl Drop for Guarded {
    fn drop(&mut self) {
        // SAFETY: the mapping of `new`, no longer referenced (the slices of
        // `bytes` borrow `self`).
        let _ = unsafe { rustix::mm::munmap(self.base, self.total) };
    }
}

/// Every (internal format, format, type) of OpenGL ES 3.0.6 Tables 3.2 and
/// 3.3.
const UPLOADS: &[(u32, u32, u32)] = &[
    (0x8058, 0x1908, 0x1401), // RGBA8 RGBA UNSIGNED_BYTE
    (0x8057, 0x1908, 0x1401), // RGB5_A1
    (0x8056, 0x1908, 0x1401), // RGBA4
    (0x8C43, 0x1908, 0x1401), // SRGB8_ALPHA8
    (0x8F97, 0x1908, 0x1400), // RGBA8_SNORM BYTE
    (0x8056, 0x1908, 0x8033), // RGBA4 UNSIGNED_SHORT_4_4_4_4
    (0x8057, 0x1908, 0x8034), // RGB5_A1 UNSIGNED_SHORT_5_5_5_1
    (0x8059, 0x1908, 0x8368), // RGB10_A2 UNSIGNED_INT_2_10_10_10_REV
    (0x8057, 0x1908, 0x8368), // RGB5_A1
    (0x881A, 0x1908, 0x140B), // RGBA16F HALF_FLOAT
    (0x8814, 0x1908, 0x1406), // RGBA32F FLOAT
    (0x881A, 0x1908, 0x1406), // RGBA16F FLOAT
    (0x8D7C, 0x8D99, 0x1401), // RGBA8UI RGBA_INTEGER
    (0x8D8E, 0x8D99, 0x1400), // RGBA8I
    (0x8D76, 0x8D99, 0x1403), // RGBA16UI
    (0x8D88, 0x8D99, 0x1402), // RGBA16I
    (0x8D70, 0x8D99, 0x1405), // RGBA32UI
    (0x8D82, 0x8D99, 0x1404), // RGBA32I
    (0x906F, 0x8D99, 0x8368), // RGB10_A2UI
    (0x8051, 0x1907, 0x1401), // RGB8 RGB
    (0x8D62, 0x1907, 0x1401), // RGB565
    (0x8C41, 0x1907, 0x1401), // SRGB8
    (0x8F96, 0x1907, 0x1400), // RGB8_SNORM
    (0x8D62, 0x1907, 0x8363), // RGB565 UNSIGNED_SHORT_5_6_5
    (0x8C3A, 0x1907, 0x8C3B), // R11F_G11F_B10F 10F_11F_11F_REV
    (0x8C3D, 0x1907, 0x8C3E), // RGB9_E5 5_9_9_9_REV
    (0x881B, 0x1907, 0x140B), // RGB16F
    (0x8C3A, 0x1907, 0x140B), // R11F_G11F_B10F HALF_FLOAT
    (0x8C3D, 0x1907, 0x140B), // RGB9_E5 HALF_FLOAT
    (0x8815, 0x1907, 0x1406), // RGB32F
    (0x881B, 0x1907, 0x1406), // RGB16F FLOAT
    (0x8C3A, 0x1907, 0x1406), // R11F_G11F_B10F FLOAT
    (0x8C3D, 0x1907, 0x1406), // RGB9_E5 FLOAT
    (0x8D7D, 0x8D98, 0x1401), // RGB8UI RGB_INTEGER
    (0x8D8F, 0x8D98, 0x1400), // RGB8I
    (0x8D77, 0x8D98, 0x1403), // RGB16UI
    (0x8D89, 0x8D98, 0x1402), // RGB16I
    (0x8D71, 0x8D98, 0x1405), // RGB32UI
    (0x8D83, 0x8D98, 0x1404), // RGB32I
    (0x822B, 0x8227, 0x1401), // RG8 RG
    (0x8F95, 0x8227, 0x1400), // RG8_SNORM
    (0x822F, 0x8227, 0x140B), // RG16F
    (0x8230, 0x8227, 0x1406), // RG32F
    (0x822F, 0x8227, 0x1406), // RG16F FLOAT
    (0x8238, 0x8228, 0x1401), // RG8UI RG_INTEGER
    (0x8237, 0x8228, 0x1400), // RG8I
    (0x823A, 0x8228, 0x1403), // RG16UI
    (0x8239, 0x8228, 0x1402), // RG16I
    (0x823C, 0x8228, 0x1405), // RG32UI
    (0x823B, 0x8228, 0x1404), // RG32I
    (0x8229, 0x1903, 0x1401), // R8 RED
    (0x8F94, 0x1903, 0x1400), // R8_SNORM
    (0x822D, 0x1903, 0x140B), // R16F
    (0x822E, 0x1903, 0x1406), // R32F
    (0x822D, 0x1903, 0x1406), // R16F FLOAT
    (0x8232, 0x8D94, 0x1401), // R8UI RED_INTEGER
    (0x8231, 0x8D94, 0x1400), // R8I
    (0x8234, 0x8D94, 0x1403), // R16UI
    (0x8233, 0x8D94, 0x1402), // R16I
    (0x8236, 0x8D94, 0x1405), // R32UI
    (0x8235, 0x8D94, 0x1404), // R32I
    (0x81A5, 0x1902, 0x1403), // DEPTH_COMPONENT16 UNSIGNED_SHORT
    (0x81A6, 0x1902, 0x1405), // DEPTH_COMPONENT24 UNSIGNED_INT
    (0x81A5, 0x1902, 0x1405), // DEPTH_COMPONENT16 UNSIGNED_INT
    (0x8CAC, 0x1902, 0x1406), // DEPTH_COMPONENT32F FLOAT
    (0x88F0, 0x84F9, 0x84FA), // DEPTH24_STENCIL8 UNSIGNED_INT_24_8
    (0x8CAD, 0x84F9, 0x8DAD), // DEPTH32F_STENCIL8 FLOAT_32_UNSIGNED_INT_24_8_REV
    (0x1908, 0x1908, 0x1401), // RGBA (unsized)
    (0x1908, 0x1908, 0x8033), // RGBA 4_4_4_4
    (0x1908, 0x1908, 0x8034), // RGBA 5_5_5_1
    (0x1907, 0x1907, 0x1401), // RGB
    (0x1907, 0x1907, 0x8363), // RGB 5_6_5
    (0x190A, 0x190A, 0x1401), // LUMINANCE_ALPHA
    (0x1909, 0x1909, 0x1401), // LUMINANCE
    (0x1906, 0x1906, 0x1401), // ALPHA
];

/// The transfer sizes are the safety boundary (ADR 0060 section 8, M23
/// step 5b2): for every format and type of the tables, uploads with an
/// unusual unpack layout (alignment 8, a longer row, a taller image, every
/// skip) of `texImage2D`, `texSubImage2D`, `texImage3D` and
/// `texSubImage3D` read no byte past the computed size: the data ends where
/// an unreadable area starts. One byte less is refused before the driver.
#[test]
#[allow(clippy::too_many_lines, reason = "four uploads and their checks")]
fn uploads_read_exactly_the_computed_bytes() {
    let mut gl = context();
    let layout_3d = PixelLayout {
        alignment: 8,
        row_length: 6,
        image_height: 4,
        skip_pixels: 2,
        skip_rows: 1,
        skip_images: 1,
    };
    let layout_2d = PixelLayout {
        image_height: 0,
        skip_images: 0,
        ..layout_3d
    };
    let flat = gl.create_texture().expect("texture");
    let array = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D, Some(&flat)).expect("bind");
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, Some(&array))
        .expect("bind");
    for &(internal, format, kind) in UPLOADS {
        let name = format!("{internal:#x} {format:#x} {kind:#x}");
        let needed = transfer_size(format, kind, [3, 2, 2], &layout_3d).expect("size") as usize;
        let mut memory = Guarded::new(needed);
        memory.bytes().fill(0x3c);
        let data = Bytes::Slice(memory.bytes());
        gl.tex_image_3d(
            GL_TEXTURE_2D_ARRAY,
            0,
            internal,
            [3, 2, 2],
            format,
            kind,
            &layout_3d,
            Some(data),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        gl.tex_sub_image_3d(
            GL_TEXTURE_2D_ARRAY,
            0,
            [0, 0, 0],
            [3, 2, 2],
            format,
            kind,
            &layout_3d,
            data,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let short = Bytes::Slice(&memory.bytes()[1..]);
        assert!(
            gl.tex_image_3d(
                GL_TEXTURE_2D_ARRAY,
                0,
                internal,
                [3, 2, 2],
                format,
                kind,
                &layout_3d,
                Some(short)
            )
            .is_err(),
            "{name}"
        );
        let needed = transfer_size(format, kind, [3, 2, 1], &layout_2d).expect("size") as usize;
        let mut memory = Guarded::new(needed);
        let data = Bytes::Slice(memory.bytes());
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            internal,
            [3, 2],
            format,
            kind,
            &layout_2d,
            Some(data),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        gl.tex_sub_image_2d(
            GL_TEXTURE_2D,
            0,
            [0, 0],
            [3, 2],
            format,
            kind,
            &layout_2d,
            data,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            gl.tex_sub_image_2d(
                GL_TEXTURE_2D,
                0,
                [0, 0],
                [3, 2],
                format,
                kind,
                &layout_2d,
                Bytes::Slice(&memory.bytes()[1..])
            )
            .is_err(),
            "{name}"
        );
        assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "{name}");
    }
    // Image parameters in a 2D upload are refused; no data reads nothing.
    assert!(
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8,
            [3, 2],
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &layout_3d,
            None
        )
        .is_err()
    );
    gl.tex_image_2d(
        GL_TEXTURE_2D,
        0,
        GL_RGBA8,
        [3, 2],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &layout_2d,
        None,
    )
    .expect("no data");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// Samplers override the texture's filter; a copy reads the framebuffer.
#[test]
fn samplers_and_copies() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    gl.clear_color([1.0, 0.0, 0.0, 1.0]).expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    gl.tex_image_2d(
        GL_TEXTURE_2D,
        0,
        GL_RGBA8,
        [4, 4],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        None,
    )
    .expect("image");
    gl.copy_tex_sub_image_2d(GL_TEXTURE_2D, 0, [1, 1], [0, 0], [2, 2])
        .expect("copy");
    let sampler = gl.create_sampler().expect("sampler");
    gl.bind_sampler(0, Some(&sampler)).expect("bind");
    gl.sampler_parameteri(&sampler, 0x2801, GL_NEAREST as i32)
        .expect("filter");
    gl.sampler_parameterf(&sampler, 0x813B, 0.0).expect("lod");
    assert!(other_context_refuses(&sampler));
    gl.bind_sampler(0, None).expect("unbind");
    gl.delete_sampler(sampler).expect("delete");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// True if another context refuses the sampler.
fn other_context_refuses(sampler: &swb_gl_ffi::Sampler) -> bool {
    let other = context();
    other.bind_sampler(0, Some(sampler)).is_err()
        && other.sampler_parameteri(sampler, 0x2801, 0x2600).is_err()
}

/// The sample counts of the renderbuffer formats: the driver writes at
/// most the counts that the layer asks for; a name that is no format gives
/// none. (An OpenGL ES 3.2 driver may give counts for integer formats too:
/// the browser gives none, as OpenGL ES 3.0.)
#[test]
fn sample_counts_of_the_renderbuffer_formats() {
    let gl = context();
    let rgba8 = gl.internalformat_samples(GL_RGBA8).expect("counts");
    assert!(rgba8.contains(&4), "{rgba8:?}");
    assert!(rgba8.windows(2).all(|w| w[0] > w[1]), "{rgba8:?}");
    let rgba8ui = gl.internalformat_samples(0x8D7C).expect("counts");
    assert!(rgba8ui.len() <= 16, "{rgba8ui:?}");
    let depth = gl.internalformat_samples(0x88F0).expect("counts");
    assert!(depth.contains(&4), "{depth:?}");
    assert_eq!(gl.internalformat_samples(0x1234).expect("counts"), []);
    // The driver raised INVALID_ENUM for the bad name only.
    assert_eq!(gl.get_error().expect("error"), 0x0500);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A layer of a 2D array texture as a color attachment: a clear reaches
/// that layer only.
#[test]
fn a_layer_of_an_array_texture_is_drawn() {
    let mut gl = context();
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, Some(&texture))
        .expect("bind");
    gl.tex_storage_3d(GL_TEXTURE_2D_ARRAY, 1, GL_RGBA8, [4, 4, 3])
        .expect("storage");
    let framebuffer = gl.create_framebuffer().expect("framebuffer");
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
        .expect("bind");
    let other = context();
    let foreign = other.create_texture().expect("texture");
    assert!(
        gl.framebuffer_texture_layer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, Some(&foreign), 0, 0)
            .is_err(),
        "a texture of another context"
    );
    for (layer, value) in [(0, 0.0), (1, 1.0), (2, 0.0)] {
        gl.framebuffer_texture_layer(
            GL_FRAMEBUFFER,
            GL_COLOR_ATTACHMENT0,
            Some(&texture),
            0,
            layer,
        )
        .expect("attach");
        assert_eq!(
            gl.check_framebuffer_status(GL_FRAMEBUFFER).expect("status"),
            GL_FRAMEBUFFER_COMPLETE
        );
        gl.clear_color([value, 0.0, 1.0 - value, 1.0])
            .expect("color");
        gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    }
    for (layer, red) in [(0, 0), (1, 255), (2, 0)] {
        gl.framebuffer_texture_layer(
            GL_FRAMEBUFFER,
            GL_COLOR_ATTACHMENT0,
            Some(&texture),
            0,
            layer,
        )
        .expect("attach");
        let pixels = read_rgba(&mut gl, 1);
        assert_eq!(pixels, [red, 0, 255 - red, 255], "layer {layer}");
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// Occlusion queries: a result after the fence of the commands, read
/// without waiting; a query without samples gives 0; the layer refuses
/// another context's query and targets outside the three.
#[test]
fn occlusion_queries_are_read_after_a_fence() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 8, &[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    let drew = gl.create_query().expect("query");
    let empty = gl.create_query().expect("query");
    gl.begin_query(0x8C2F, &drew).expect("begin");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    gl.end_query(0x8C2F).expect("end");
    gl.begin_query(0x8D6A, &empty).expect("begin");
    gl.end_query(0x8D6A).expect("end");
    let fence = gl.fence().expect("fence");
    let status = gl.client_wait(&fence, true, 10_000_000_000).expect("wait");
    assert!(
        status == GL_ALREADY_SIGNALED || status == GL_CONDITION_SATISFIED,
        "{status:#x}"
    );
    gl.delete_fence(fence).expect("delete");
    for (query, expected) in [(&drew, 1), (&empty, 0)] {
        assert!(gl.query_result_available(query).expect("available"));
        assert_eq!(gl.query_result(query).expect("result"), expected);
    }
    let tf = gl.create_query().expect("query");
    gl.begin_query(0x8C88, &tf).expect("begin");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    gl.end_query(0x8C88).expect("end");
    assert!(
        gl.begin_query(0x1234, &tf).is_err(),
        "a target outside the three"
    );
    assert!(gl.end_query(0x1234).is_err());
    let other = context();
    let foreign = other.create_query().expect("query");
    assert!(
        gl.begin_query(0x8C2F, &foreign).is_err(),
        "another context's query"
    );
    let fence = gl.fence().expect("fence");
    gl.client_wait(&fence, true, 10_000_000_000).expect("wait");
    gl.delete_fence(fence).expect("delete");
    assert!(gl.query_result_available(&tf).expect("available"));
    assert_eq!(gl.query_result(&tf).expect("result"), 0);
    gl.delete_query(drew).expect("delete");
    gl.delete_query(empty).expect("delete");
    gl.delete_query(tf).expect("delete");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

const UNIFORM_BLOCK_FRAGMENT: &str = "#version 300 es
precision mediump float;
layout(std140) uniform Colors { vec4 first; vec4 second; };
out vec4 color;
void main() { color = first + second; }
";

/// A uniform block reads the buffer of its binding point: the whole
/// buffer (`glBindBufferBase`) or a range of it (`glBindBufferRange`).
#[test]
fn uniform_blocks_read_the_buffers_of_their_binding_points() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, UNIFORM_BLOCK_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 0, &[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    assert_eq!(gl.active_uniform_blocks(&program).ok(), Some(1));
    let block = gl
        .uniform_block_index(&program, "Colors")
        .expect("query")
        .expect("active");
    assert_eq!(
        gl.uniform_block_index(&program, "first").expect("query"),
        None
    );
    assert_eq!(gl.uniform_block_data_size(&program, block).ok(), Some(32));
    assert!(gl.uniform_block_data_size(&program, block + 1).is_err());
    // Two blocks of data in one buffer at 0 and at 256 (a multiple of
    // every offset alignment): red and blue, green and blue.
    let mut bytes = floats(&[1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 1.0, 0.5]);
    bytes.resize(256, 0);
    bytes.extend(floats(&[0.0, 1.0, 0.0, 0.5, 0.0, 0.0, 1.0, 0.5]));
    let buffer = gl.create_buffer().expect("buffer");
    gl.bind_buffer(swb_gl_ffi::GL_UNIFORM_BUFFER, Some(&buffer))
        .expect("bind");
    gl.buffer_data(
        swb_gl_ffi::GL_UNIFORM_BUFFER,
        BufferData::Bytes(Bytes::Slice(&bytes)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    let drawn = |gl: &mut GlContext| {
        gl.clear_color([0.0; 4]).expect("clear color");
        gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
        gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
        read_rgba(gl, 4)[..4].to_vec()
    };
    gl.bind_uniform_buffer(0, Some(&buffer), None)
        .expect("base");
    assert_eq!(drawn(&mut gl), [255, 0, 255, 255]);
    gl.bind_uniform_buffer(0, Some(&buffer), Some((256, 32)))
        .expect("range");
    assert_eq!(drawn(&mut gl), [0, 255, 255, 255]);
    // Another binding point for the block.
    gl.bind_uniform_buffer(2, Some(&buffer), Some((0, 32)))
        .expect("range");
    gl.uniform_block_binding(&program, block, 2)
        .expect("binding");
    assert_eq!(drawn(&mut gl), [255, 0, 255, 255]);
    // What the layer refuses: a binding point or a block that the driver
    // does not have, a range without bytes.
    assert!(gl.uniform_block_binding(&program, block, 100_000).is_err());
    assert!(gl.uniform_block_binding(&program, block + 1, 0).is_err());
    assert!(
        gl.bind_uniform_buffer(100_000, Some(&buffer), None)
            .is_err()
    );
    assert!(
        gl.bind_uniform_buffer(0, Some(&buffer), Some((0, 0)))
            .is_err()
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

// What only the macOS layer does (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "macos/bounds.rs"]
mod macos;
#[cfg(target_os = "macos")]
#[path = "macos/blits.rs"]
mod macos_blits;
#[cfg(target_os = "macos")]
#[path = "macos/deletes.rs"]
mod macos_deletes;
#[cfg(target_os = "macos")]
#[path = "macos/levels.rs"]
mod macos_levels;
#[cfg(target_os = "macos")]
#[path = "macos/uniform_blocks.rs"]
mod macos_uniform_blocks;

#[path = "parts/pixel_buffers.rs"]
mod pixel_buffers;

#[path = "parts/transform_feedback.rs"]
mod transform_feedback;
