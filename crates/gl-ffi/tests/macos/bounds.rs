//! Driver tests of what only the macOS layer does (ADR 0179): the bounds
//! of the draws (OpenGL 4.1 has no robust buffer access; an out-of-range
//! draw crashes Apple's software renderer), primitive restart, the
//! formats that the core profile lacks, and the calls that it refuses.
//! A test that lets a read past a buffer through ends with a fault.

use swb_gl_ffi::{
    BufferData, Bytes, Error, GL_ARRAY_BUFFER, GL_COLOR_BUFFER_BIT, GL_COPY_WRITE_BUFFER,
    GL_ELEMENT_ARRAY_BUFFER, GL_FLOAT, GL_NEAREST, GL_NO_ERROR, GL_RGBA, GL_RGBA8, GL_STATIC_DRAW,
    GL_TEXTURE_2D, GL_TRIANGLES, GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_UNSIGNED_SHORT, GlContext,
    PixelLayout,
};

use super::{FRAGMENT, VERTEX, context, floats, positions, program, read_rgba, target};

const GL_POINTS: u32 = 0;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;

/// A triangle that covers the viewport.
const TRIANGLE: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];

/// A context with a 4 x 4 target, the color program in use (white) and
/// the triangle's positions in attribute 0.
fn scene() -> (GlContext, Vec<Box<dyn std::any::Any>>) {
    let mut gl = context();
    let (framebuffer, color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let location = gl
        .uniform_location(&program, "u_color")
        .expect("query")
        .expect("active");
    gl.uniform_float(&location, 4, &[1.0; 4]).expect("uniform");
    let buffer = positions(&mut gl, 0, &TRIANGLE);
    let keep: Vec<Box<dyn std::any::Any>> = vec![
        Box::new(framebuffer),
        Box::new(color),
        Box::new(program),
        Box::new(buffer),
    ];
    (gl, keep)
}

/// Clears the target, runs `draw`, and tells whether the target is white
/// then (`Some(true)`), still clear (`Some(false)`), or something else.
fn drawn(gl: &mut GlContext, draw: impl FnOnce(&mut GlContext)) -> Option<bool> {
    gl.clear_color([0.0; 4]).expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    draw(gl);
    let pixels = read_rgba(gl, 4);
    if pixels.iter().all(|&b| b == 255) {
        Some(true)
    } else if pixels.iter().all(|&b| b == 0) {
        Some(false)
    } else {
        None
    }
}

fn out_of_range(result: &Result<(), Error>) -> bool {
    matches!(result, Err(Error::OutOfRange))
}

#[test]
fn a_draw_past_the_end_of_an_array_buffer_is_not_done() {
    let (mut gl, _keep) = scene();
    assert_eq!(
        drawn(&mut gl, |gl| gl
            .draw_arrays(GL_TRIANGLES, 0, 3)
            .expect("draw")),
        Some(true)
    );
    for (first, count) in [
        (0, 4),
        (1, 3),
        (3, 1),
        (100_000, 3),
        (1, i32::MAX),
        (i32::MAX, i32::MAX),
        (0, -1),
        (-1, 3),
    ] {
        let state = drawn(&mut gl, |gl| {
            assert!(
                out_of_range(&gl.draw_arrays(GL_TRIANGLES, first, count)),
                "{first} {count}"
            );
        });
        assert_eq!(state, Some(false), "{first} {count}");
    }
    assert!(out_of_range(&gl.draw_arrays_instanced(
        GL_TRIANGLES,
        0,
        3,
        Some(-1)
    )));
    // An offset: 2 floats at 20 need 28 bytes of 24.
    gl.vertex_attrib_pointer(0, 2, GL_FLOAT, false, 0, 20)
        .expect("pointer");
    assert!(out_of_range(&gl.draw_arrays(GL_POINTS, 0, 1)));
    // A stride of 16: the vertices 0 and 1 end at 24, vertex 2 at 40.
    gl.vertex_attrib_pointer(0, 2, GL_FLOAT, false, 16, 0)
        .expect("pointer");
    assert!(gl.draw_arrays(GL_POINTS, 0, 2).is_ok());
    assert!(out_of_range(&gl.draw_arrays(GL_POINTS, 0, 3)));
    // No vertex and no instance: nothing is read.
    assert!(gl.draw_arrays(GL_POINTS, 1000, 0).is_ok());
    assert!(
        gl.draw_arrays_instanced(GL_POINTS, 0, 1000, Some(0))
            .is_ok()
    );
    // A smaller store for the same buffer.
    gl.vertex_attrib_pointer(0, 2, GL_FLOAT, false, 0, 0)
        .expect("pointer");
    gl.buffer_data(GL_ARRAY_BUFFER, BufferData::Size(16), GL_STATIC_DRAW)
        .expect("data");
    assert!(out_of_range(&gl.draw_arrays(GL_TRIANGLES, 0, 3)));
    assert!(gl.draw_arrays(GL_POINTS, 0, 2).is_ok());
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

const SCALED_VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
layout(location = 5) in float a_scale;
void main() { gl_Position = vec4(a_position * a_scale, 0.0, 1.0); }
";

/// An enabled attribute that the program does not read may be too short
/// (Chromium draws); the layer disables it in the driver for the draw
/// only. One that the program reads stops the draw.
#[test]
fn only_the_attributes_that_the_program_reads_stop_a_draw() {
    let (mut gl, _keep) = scene();
    let scale = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&scale)).expect("bind");
    let one = floats(&[1.0]);
    gl.buffer_data(
        GL_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&one)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.vertex_attrib_pointer(5, 1, GL_FLOAT, false, 0, 0)
        .expect("pointer");
    gl.enable_vertex_attrib_array(5).expect("enable");
    // The color program does not read attribute 5.
    assert_eq!(
        drawn(&mut gl, |gl| gl
            .draw_arrays(GL_TRIANGLES, 0, 3)
            .expect("draw")),
        Some(true)
    );
    // This one does.
    let scaled = program(&gl, SCALED_VERTEX, FRAGMENT);
    gl.use_program(Some(&scaled)).expect("use");
    let location = gl
        .uniform_location(&scaled, "u_color")
        .expect("query")
        .expect("active");
    gl.uniform_float(&location, 4, &[1.0; 4]).expect("uniform");
    assert_eq!(
        drawn(&mut gl, |gl| assert!(out_of_range(&gl.draw_arrays(
            GL_TRIANGLES,
            0,
            3
        )))),
        Some(false)
    );
    // With a scale for each vertex the draw runs, and it reads the array:
    // the layer enabled it again after the draw above (a disabled array
    // gives the scale 0 and no pixel).
    let three = floats(&[1.0, 1.0, 1.0]);
    gl.buffer_data(
        GL_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&three)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    assert_eq!(
        drawn(&mut gl, |gl| gl
            .draw_arrays(GL_TRIANGLES, 0, 3)
            .expect("draw")),
        Some(true)
    );
    // A divisor: one scale for each instance, or for each two.
    gl.buffer_data(
        GL_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&one)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.vertex_attrib_divisor(5, 1).expect("divisor");
    assert!(gl.draw_arrays(GL_TRIANGLES, 0, 3).is_ok());
    let instanced = |gl: &GlContext, n| gl.draw_arrays_instanced(GL_TRIANGLES, 0, 3, Some(n));
    assert!(instanced(&gl, 1).is_ok());
    assert!(out_of_range(&instanced(&gl, 2)));
    gl.vertex_attrib_divisor(5, 2).expect("divisor");
    assert!(instanced(&gl, 2).is_ok());
    assert!(out_of_range(&instanced(&gl, 3)));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

fn shorts(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn an_index_past_the_end_of_an_array_buffer_is_not_drawn() {
    let (mut gl, _keep) = scene();
    let elements = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&elements))
        .expect("bind");
    let indices = shorts(&[0, 1, 2, 0xFFFF, 9, 3]);
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&indices)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    let short = |gl: &GlContext, mode, count, offset| {
        gl.draw_elements(mode, count, GL_UNSIGNED_SHORT, offset)
    };
    assert_eq!(
        drawn(&mut gl, |gl| short(gl, GL_TRIANGLES, 3, 0).expect("draw")),
        Some(true)
    );
    // The index 9, the index 3, the restart index alone, and both.
    assert!(out_of_range(&short(&gl, GL_POINTS, 1, 8)));
    assert!(out_of_range(&short(&gl, GL_POINTS, 1, 10)));
    assert!(short(&gl, GL_POINTS, 1, 6).is_ok());
    assert!(out_of_range(&short(&gl, GL_POINTS, 2, 6)));
    // The restart index ends the triangle: 0 1 2, restart, then too few.
    assert_eq!(
        drawn(&mut gl, |gl| short(gl, GL_TRIANGLES, 4, 0).expect("draw")),
        Some(true)
    );
    // Indices past the end of the element array buffer.
    assert!(out_of_range(&short(&gl, GL_POINTS, 7, 0)));
    assert!(out_of_range(&short(&gl, GL_POINTS, 1, 12)));
    assert!(out_of_range(&short(&gl, GL_POINTS, i32::MAX, 0)));
    assert!(out_of_range(&short(&gl, GL_POINTS, 1, u64::from(u32::MAX))));
    assert!(out_of_range(&short(&gl, GL_POINTS, -1, 0)));
    // No index: nothing is read.
    assert!(short(&gl, GL_POINTS, 0, 1000).is_ok());
    // The same bytes as other index types: the bytes 0 0 1 0 2 0 are in
    // range, the byte 9 is not (and 0xFF is the restart index of bytes).
    let bytes = |gl: &GlContext, count, offset| {
        gl.draw_elements(GL_POINTS, count, GL_UNSIGNED_BYTE, offset)
    };
    assert!(bytes(&gl, 8, 0).is_ok());
    assert!(out_of_range(&bytes(&gl, 9, 0)));
    assert!(out_of_range(&gl.draw_elements(
        GL_POINTS,
        1,
        GL_UNSIGNED_INT,
        0
    )));
    assert!(
        gl.draw_elements(GL_POINTS, 1, GL_FLOAT, 0).is_err(),
        "not an index type"
    );
    // A write changes what the layer knows of the indices.
    let two = shorts(&[2]);
    gl.buffer_sub_data(GL_ELEMENT_ARRAY_BUFFER, 8, Bytes::Slice(&two))
        .expect("sub data");
    assert!(short(&gl, GL_POINTS, 1, 8).is_ok());
    assert!(out_of_range(&short(&gl, GL_POINTS, 6, 0)));
    let nine = shorts(&[9]);
    gl.buffer_sub_data(GL_ELEMENT_ARRAY_BUFFER, 0, Bytes::Slice(&nine))
        .expect("sub data");
    assert!(out_of_range(&short(&gl, GL_TRIANGLES, 3, 0)));
    // Instances of an indexed draw.
    assert!(
        gl.draw_elements_instanced(GL_POINTS, 2, GL_UNSIGNED_SHORT, 2, Some(3))
            .is_ok()
    );
    assert!(out_of_range(&gl.draw_elements_instanced(
        GL_POINTS,
        1,
        GL_UNSIGNED_SHORT,
        0,
        Some(3)
    )));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A buffer that got its indices at another target than
/// `ELEMENT_ARRAY_BUFFER` has padding after its size in the driver: its
/// draws are done, and its size is still that of the page.
#[test]
fn indices_that_were_stored_at_a_copy_target_are_drawn() {
    let (mut gl, _keep) = scene();
    let elements = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_COPY_WRITE_BUFFER, Some(&elements))
        .expect("bind");
    gl.buffer_data(
        GL_COPY_WRITE_BUFFER,
        BufferData::Bytes(Bytes::Slice(&shorts(&[0, 1, 2]))),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&elements))
        .expect("bind");
    let short = |gl: &GlContext, mode, count, offset| {
        gl.draw_elements(mode, count, GL_UNSIGNED_SHORT, offset)
    };
    assert_eq!(
        drawn(&mut gl, |gl| short(gl, GL_TRIANGLES, 3, 0).expect("draw")),
        Some(true)
    );
    // The padding is not a part of the buffer.
    assert!(out_of_range(&short(&gl, GL_POINTS, 4, 0)));
    assert!(out_of_range(&short(&gl, GL_POINTS, 1, 6)));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

const LUMINANCE: u32 = 0x1909;
const ALPHA: u32 = 0x1906;
const LUMINANCE_ALPHA: u32 = 0x190A;
const RGB: u32 = 0x1907;

const SAMPLE_FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform sampler2D u_texture;
out vec4 color;
void main() { color = texture(u_texture, vec2(0.5)); }
";

/// A compressed image that replaces a `LUMINANCE` or an `ALPHA` image of a
/// texture samples with its own channels: no swizzle is left (with the
/// swizzle of `LUMINANCE` the magenta block was white, with that of
/// `ALPHA` black).
#[test]
fn a_compressed_image_after_a_luminance_or_alpha_image_has_no_swizzle() {
    /// `COMPRESSED_RGB_S3TC_DXT1_EXT`.
    const DXT1: u32 = 0x83F0;
    /// One block: both colors are 5 6 5 magenta, every texel takes the
    /// first.
    const MAGENTA: [u8; 8] = [0x1F, 0xF8, 0x1F, 0xF8, 0, 0, 0, 0];
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, SAMPLE_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 0, &TRIANGLE);
    for (format, sampled) in [(LUMINANCE, [100, 100, 100, 255]), (ALPHA, [0, 0, 0, 100])] {
        let texture = gl.create_texture().expect("texture");
        gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
            .expect("bind");
        for pname in [GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER] {
            gl.tex_parameteri(GL_TEXTURE_2D, pname, GL_NEAREST as i32)
                .expect("filter");
        }
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            format,
            [1, 1],
            format,
            GL_UNSIGNED_BYTE,
            &PixelLayout::TIGHT,
            Some(Bytes::Slice(&[100])),
        )
        .expect("image");
        gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
        assert_eq!(read_rgba(&mut gl, 4)[..4], sampled, "{format:#x}");
        gl.compressed_tex_image(GL_TEXTURE_2D, 0, DXT1, [4, 4, 1], Bytes::Slice(&MAGENTA))
            .expect("compressed image");
        gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
        assert_eq!(
            read_rgba(&mut gl, 4)[..4],
            [255, 0, 255, 255],
            "{format:#x}"
        );
        assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "{format:#x}");
    }
}

/// `LUMINANCE`, `ALPHA` and `LUMINANCE_ALPHA` sample as OpenGL ES 3.0.6
/// Table 3.24 says, and the unsized formats take every type of Table 3.3.
#[test]
fn luminance_and_alpha_textures_sample_as_in_opengl_es() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, SAMPLE_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 0, &TRIANGLE);
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    for pname in [GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER] {
        gl.tex_parameteri(GL_TEXTURE_2D, pname, GL_NEAREST as i32)
            .expect("filter");
    }
    let cases: [(u32, u32, &[u8], [u8; 4]); 7] = [
        (LUMINANCE, GL_UNSIGNED_BYTE, &[100], [100, 100, 100, 255]),
        (ALPHA, GL_UNSIGNED_BYTE, &[100], [0, 0, 0, 100]),
        (
            LUMINANCE_ALPHA,
            GL_UNSIGNED_BYTE,
            &[100, 50],
            [100, 100, 100, 50],
        ),
        // After a luminance image, a color image has no swizzle left.
        (GL_RGBA, GL_UNSIGNED_BYTE, &[1, 2, 3, 4], [1, 2, 3, 4]),
        (RGB, GL_UNSIGNED_BYTE, &[1, 2, 3], [1, 2, 3, 255]),
        // 5 6 5: red 31, green 0, blue 31. 4 4 4 4: 15, 0, 15, 0.
        (RGB, 0x8363, &[0x1F, 0xF8], [255, 0, 255, 255]),
        (GL_RGBA, 0x8033, &[0xF0, 0xF0], [255, 0, 255, 0]),
    ];
    for (format, kind, data, expected) in cases {
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            format,
            [1, 1],
            format,
            kind,
            &PixelLayout::TIGHT,
            Some(Bytes::Slice(data)),
        )
        .expect("image");
        gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
        let pixels = read_rgba(&mut gl, 4);
        assert_eq!(pixels[..4], expected, "{format:#x} {kind:#x}");
        assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "{format:#x}");
    }
    // An update of a luminance image.
    gl.tex_image_2d(
        GL_TEXTURE_2D,
        0,
        LUMINANCE_ALPHA,
        [1, 1],
        LUMINANCE_ALPHA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        None,
    )
    .expect("image");
    gl.tex_sub_image_2d(
        GL_TEXTURE_2D,
        0,
        [0, 0],
        [1, 1],
        LUMINANCE_ALPHA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        Bytes::Slice(&[7, 9]),
    )
    .expect("sub image");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    assert_eq!(read_rgba(&mut gl, 4)[..4], [7, 7, 7, 9]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    // A storage call that fails (no such format) leaves the luminance
    // image and its swizzle.
    gl.tex_storage_2d(GL_TEXTURE_2D, 1, LUMINANCE_ALPHA, 1, 1)
        .expect("storage");
    assert_ne!(gl.get_error().expect("error"), GL_NO_ERROR);
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    assert_eq!(read_rgba(&mut gl, 4)[..4], [7, 7, 7, 9]);
    // The storage of a sized format after the luminance image: the
    // swizzle goes.
    gl.tex_storage_2d(GL_TEXTURE_2D, 1, GL_RGBA8, 1, 1)
        .expect("storage");
    gl.tex_sub_image_2d(
        GL_TEXTURE_2D,
        0,
        [0, 0],
        [1, 1],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        Bytes::Slice(&[10, 20, 30, 40]),
    )
    .expect("sub image");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    assert_eq!(read_rgba(&mut gl, 4)[..4], [10, 20, 30, 40]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A copy from the framebuffer into an `ALPHA` or a `LUMINANCE_ALPHA`
/// texture stores the framebuffer's alpha (OpenGL ES 3.0.6 Table 3.15),
/// also for a copy of more rows than the layer reads at once.
#[test]
fn a_copy_into_an_alpha_texture_stores_the_alpha_of_the_framebuffer() {
    const TEXTURE_2D_ARRAY: u32 = 0x8C1A;
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, SAMPLE_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 0, &TRIANGLE);
    let cases = [
        (LUMINANCE, [255, 255, 255, 255]),
        (ALPHA, [0, 0, 0, 191]),
        (LUMINANCE_ALPHA, [255, 255, 255, 191]),
        (GL_RGBA, [255, 128, 64, 191]),
    ];
    for (format, expected) in cases {
        gl.clear_color([1.0, 0.5, 0.25, 0.75]).expect("clear color");
        gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
        let texture = gl.create_texture().expect("texture");
        gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
            .expect("bind");
        for pname in [GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER] {
            gl.tex_parameteri(GL_TEXTURE_2D, pname, GL_NEAREST as i32)
                .expect("filter");
        }
        gl.tex_image_2d(
            GL_TEXTURE_2D,
            0,
            format,
            [4, 4],
            format,
            GL_UNSIGNED_BYTE,
            &PixelLayout::TIGHT,
            Some(Bytes::Slice(&[9; 64])),
        )
        .expect("image");
        gl.copy_tex_sub_image_2d(GL_TEXTURE_2D, 0, [1, 1], [0, 0], [3, 3])
            .expect("copy");
        gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
        let pixels = read_rgba(&mut gl, 4);
        // The program samples the middle of the texture, which the copy
        // wrote.
        assert_eq!(pixels[..4], expected, "{format:#x}");
        assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "{format:#x}");
        gl.delete_texture(texture).expect("delete");
    }
    // A layer of an array texture, from a framebuffer of 2,048 rows of
    // 1,024 pixels (8 MiB of RGBA: two reads).
    let (_large, _large_color) = target(&gl, 2048, 0);
    gl.clear_color([0.0, 0.0, 0.0, 0.5]).expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(TEXTURE_2D_ARRAY, Some(&texture))
        .expect("bind");
    gl.tex_image_3d(
        TEXTURE_2D_ARRAY,
        0,
        LUMINANCE_ALPHA,
        [1024, 2048, 2],
        LUMINANCE_ALPHA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        None,
    )
    .expect("image");
    gl.copy_tex_sub_image_3d(TEXTURE_2D_ARRAY, 0, [0, 0, 1], [0, 0], [1024, 2048])
        .expect("copy");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The same for the storage of an array texture (`glTexStorage3D`): no
/// swizzle is left of a luminance image of the texture.
#[test]
fn the_storage_of_an_array_texture_has_no_swizzle() {
    const TEXTURE_2D_ARRAY: u32 = 0x8C1A;
    const ARRAY_FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform mediump sampler2DArray u_texture;
out vec4 color;
void main() { color = texture(u_texture, vec3(0.5, 0.5, 0.0)); }
";
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, ARRAY_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 0, &TRIANGLE);
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(TEXTURE_2D_ARRAY, Some(&texture))
        .expect("bind");
    for pname in [GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER] {
        gl.tex_parameteri(TEXTURE_2D_ARRAY, pname, GL_NEAREST as i32)
            .expect("filter");
    }
    gl.tex_image_3d(
        TEXTURE_2D_ARRAY,
        0,
        LUMINANCE,
        [1, 1, 1],
        LUMINANCE,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        Some(Bytes::Slice(&[100])),
    )
    .expect("image");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    assert_eq!(read_rgba(&mut gl, 4)[..4], [100, 100, 100, 255]);
    gl.tex_storage_3d(TEXTURE_2D_ARRAY, 1, GL_RGBA8, [1, 1, 1])
        .expect("storage");
    gl.tex_sub_image_3d(
        TEXTURE_2D_ARRAY,
        0,
        [0, 0, 0],
        [1, 1, 1],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &PixelLayout::TIGHT,
        Bytes::Slice(&[10, 20, 30, 40]),
    )
    .expect("sub image");
    gl.draw_arrays(GL_TRIANGLES, 0, 3).expect("draw");
    assert_eq!(read_rgba(&mut gl, 4)[..4], [10, 20, 30, 40]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A deleted buffer keeps its size while a vertex array object reads it,
/// through every way that a reference comes and goes: a new pointer, a new
/// element array binding, the deletion of the vertex array object.
#[test]
fn a_deleted_buffer_is_known_while_a_vertex_array_object_reads_it() {
    let (mut gl, _keep) = scene();
    let array = gl.create_vertex_array().expect("vertex array");
    gl.bind_vertex_array(Some(&array)).expect("bind");
    let buffer = positions(&mut gl, 0, &TRIANGLE);
    let elements = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&elements))
        .expect("bind");
    let indices = shorts(&[0, 1, 2]);
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&indices)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    let indexed = |gl: &GlContext| gl.draw_elements(GL_TRIANGLES, 3, GL_UNSIGNED_SHORT, 0);
    // Deleted while another vertex array object is bound: the object
    // keeps both buffers, and a draw through it reads them.
    gl.bind_vertex_array(None).expect("bind");
    gl.delete_buffer(buffer).expect("delete");
    gl.delete_buffer(elements).expect("delete");
    gl.bind_vertex_array(Some(&array)).expect("bind");
    assert_eq!(drawn(&mut gl, |gl| indexed(gl).expect("draw")), Some(true));
    assert!(out_of_range(&gl.draw_arrays(GL_TRIANGLES, 0, 4)));
    // The pointer and the binding move to new buffers: the deleted ones
    // have no reference left, and the new ones count.
    let short = positions(&mut gl, 0, &TRIANGLE[..4]);
    assert!(out_of_range(&indexed(&gl)));
    let other = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&other))
        .expect("bind");
    let two = shorts(&[0, 1]);
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&two)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    assert!(gl.draw_elements(GL_POINTS, 2, GL_UNSIGNED_SHORT, 0).is_ok());
    assert!(out_of_range(&indexed(&gl)));
    // The deletion of the bound vertex array object ends its references.
    gl.delete_vertex_array(array).expect("delete");
    gl.delete_buffer(short).expect("delete");
    gl.delete_buffer(other).expect("delete");
    assert_eq!(
        drawn(&mut gl, |gl| gl
            .draw_arrays(GL_TRIANGLES, 0, 3)
            .expect("draw")),
        Some(true)
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// 20,000 vertex array objects with a buffer each: the buffers are
/// deleted while no object that reads them is bound, then the objects. The
/// layer's part of each deletion does not grow with their number (a
/// search through the objects for each deletion took minutes here).
#[test]
fn many_deletions_of_buffers_and_vertex_array_objects_are_fast() {
    const COUNT: usize = 20_000;
    let (mut gl, _keep) = scene();
    let start = std::time::Instant::now();
    let mut arrays = Vec::new();
    let mut buffers = Vec::new();
    for _ in 0..COUNT {
        let array = gl.create_vertex_array().expect("vertex array");
        gl.bind_vertex_array(Some(&array)).expect("bind");
        buffers.push(positions(&mut gl, 0, &TRIANGLE));
        arrays.push(array);
    }
    gl.bind_vertex_array(None).expect("bind");
    let made = start.elapsed();
    for buffer in buffers {
        gl.delete_buffer(buffer).expect("delete");
    }
    // The last object still draws through its deleted buffer.
    gl.bind_vertex_array(arrays.last()).expect("bind");
    assert_eq!(
        drawn(&mut gl, |gl| gl
            .draw_arrays(GL_TRIANGLES, 0, 3)
            .expect("draw")),
        Some(true)
    );
    gl.bind_vertex_array(None).expect("bind");
    for array in arrays {
        gl.delete_vertex_array(array).expect("delete");
    }
    let all = start.elapsed();
    println!("{COUNT} vertex array objects: made in {made:?}, all in {all:?}");
    assert!(
        all < std::time::Duration::from_secs(5),
        "{COUNT} deletions took {all:?}"
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A draw without a vertex (no indices, or restart indices only) is not
/// refused for an attribute with a divisor that is too short for the
/// instances: it draws nothing (Chromium gives no error either), and the
/// driver does not get the array.
#[test]
fn a_draw_without_a_vertex_is_not_refused() {
    let (mut gl, _keep) = scene();
    // Attribute 1: one float for each instance, in a buffer of one float.
    let instanced = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&instanced))
        .expect("bind");
    let one = floats(&[1.0]);
    gl.buffer_data(
        GL_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&one)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    gl.vertex_attrib_pointer(1, 1, GL_FLOAT, false, 0, 0)
        .expect("pointer");
    gl.enable_vertex_attrib_array(1).expect("enable");
    gl.vertex_attrib_divisor(1, 1).expect("divisor");
    let elements = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_ELEMENT_ARRAY_BUFFER, Some(&elements))
        .expect("bind");
    let indices = shorts(&[0xFFFF, 0xFFFF, 0xFFFF, 0, 1, 2]);
    gl.buffer_data(
        GL_ELEMENT_ARRAY_BUFFER,
        BufferData::Bytes(Bytes::Slice(&indices)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    let draw = |gl: &GlContext, count, offset, instances| {
        gl.draw_elements_instanced(
            GL_TRIANGLES,
            count,
            GL_UNSIGNED_SHORT,
            offset,
            Some(instances),
        )
    };
    // Restart indices only, and no index, with 1,000 instances.
    assert_eq!(
        drawn(&mut gl, |gl| draw(gl, 3, 0, 1000).expect("draw")),
        Some(false)
    );
    assert_eq!(
        drawn(&mut gl, |gl| draw(gl, 0, 0, 1000).expect("draw")),
        Some(false)
    );
    assert_eq!(
        drawn(&mut gl, |gl| gl
            .draw_arrays_instanced(GL_TRIANGLES, 0, 0, Some(1000))
            .expect("draw")),
        Some(false)
    );
    // The array is on again after the draw: one instance fits, and the
    // program does not read attribute 1, so more instances draw too.
    assert_eq!(
        drawn(&mut gl, |gl| draw(gl, 3, 6, 1).expect("draw")),
        Some(true)
    );
    assert_eq!(
        drawn(&mut gl, |gl| draw(gl, 3, 6, 2).expect("draw")),
        Some(true)
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// An attribute of 3 bytes whose last vertex ends exactly at the end of
/// its buffer is drawn, for buffers of whole pages too (a driver that read
/// 4 bytes for it would read past the buffer; the test cannot see such a
/// read unless it faults, so it is a check, not a proof). One vertex more
/// is refused.
#[test]
fn an_attribute_of_three_bytes_at_the_end_of_a_buffer_is_drawn() {
    const COLOR_VERTEX: &str = "#version 300 es
layout(location = 0) in vec3 a_color;
out vec3 v_color;
void main() {
    v_color = a_color;
    vec2 corners[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    gl_Position = vec4(corners[gl_VertexID % 3], 0.0, 1.0);
}
";
    const COLOR_FRAGMENT: &str = "#version 300 es
precision mediump float;
in vec3 v_color;
out vec4 color;
void main() { color = vec4(v_color, 1.0); }
";
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let program = program(&gl, COLOR_VERTEX, COLOR_FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    gl.enable_vertex_attrib_array(0).expect("enable");
    // 16 KiB is the page size of the Apple M1.
    for size in [3usize, 16 << 10, 1 << 20, 16 << 20] {
        let data = vec![255u8; size];
        let buffer = gl.create_buffer().expect("buffer");
        gl.bind_buffer(GL_ARRAY_BUFFER, Some(&buffer))
            .expect("bind");
        gl.buffer_data(
            GL_ARRAY_BUFFER,
            BufferData::Bytes(Bytes::Slice(&data)),
            GL_STATIC_DRAW,
        )
        .expect("data");
        let offset = size % 3;
        let count = i32::try_from((size - offset) / 3).expect("a count");
        gl.vertex_attrib_pointer(0, 3, GL_UNSIGNED_BYTE, true, 0, offset as u64)
            .expect("pointer");
        if count >= 3 {
            assert_eq!(
                drawn(&mut gl, |gl| gl
                    .draw_arrays(GL_TRIANGLES, count - 3, 3)
                    .expect("draw")),
                Some(true),
                "{size}"
            );
        }
        assert!(gl.draw_arrays(GL_POINTS, count - 1, 1).is_ok(), "{size}");
        assert!(
            out_of_range(&gl.draw_arrays(GL_POINTS, count - 1, 2)),
            "{size}"
        );
        assert!(out_of_range(&gl.draw_arrays(GL_POINTS, count, 1)), "{size}");
        gl.delete_buffer(buffer).expect("delete");
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The calls that the core profile refuses where OpenGL ES takes them.
#[test]
fn calls_of_opengl_es_that_the_core_profile_refuses_give_no_error() {
    let gl = context();
    gl.line_width(5.0).expect("line width");
    gl.hint(0x8192, 0x1102)
        .expect("GENERATE_MIPMAP_HINT NICEST");
    gl.hint(0x8B8B, 0x1102)
        .expect("FRAGMENT_SHADER_DERIVATIVE_HINT");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    // The limits that OpenGL 4.1 does not have.
    let limit = |pname| gl.integer_limit(pname).expect("limit")[0];
    assert_eq!(limit(0x8D6B), i64::from(u32::MAX) - 1, "MAX_ELEMENT_INDEX");
    assert!(limit(0x8B4B) >= 60, "MAX_VARYING_COMPONENTS");
    assert!(limit(0x9111) > 0, "MAX_SERVER_WAIT_TIMEOUT");
    let points = gl.float_limit(0x846D).expect("ALIASED_POINT_SIZE_RANGE");
    assert!(points[0] <= 1.0 && points[1] >= 1.0, "{points:?}");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}
