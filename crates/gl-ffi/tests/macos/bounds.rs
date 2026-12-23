//! Driver tests of what only the macOS layer does (ADR 0179): the bounds
//! of the draws (OpenGL 4.1 has no robust buffer access; an out-of-range
//! draw crashes Apple's software renderer), primitive restart, the
//! formats that the core profile lacks, and the calls that it refuses.
//! A test that lets a read past a buffer through ends with a fault.

use swb_gl_ffi::{
    BufferData, Bytes, Error, GL_ARRAY_BUFFER, GL_COLOR_BUFFER_BIT, GL_ELEMENT_ARRAY_BUFFER,
    GL_FLOAT, GL_NEAREST, GL_NO_ERROR, GL_RGBA, GL_STATIC_DRAW, GL_TEXTURE_2D, GL_TRIANGLES,
    GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_UNSIGNED_SHORT, GlContext, PixelLayout,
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
