//! Driver tests of the uniform blocks on macOS (ADR 0180): a draw whose
//! block has no buffer, or fewer bytes than the driver reads, does not
//! reach the driver (OpenGL 4.1 has no robust buffer access), and a
//! buffer that ends where the block's last member ends draws.

use swb_gl_ffi::{
    Buffer, BufferData, Bytes, Error, GL_ARRAY_BUFFER, GL_COLOR_BUFFER_BIT, GL_FRAGMENT_SHADER,
    GL_NO_ERROR, GL_STATIC_DRAW, GL_TRIANGLES, GL_UNIFORM_BUFFER, GlContext, Program,
};

use super::{VERTEX, context, floats, positions, program, read_rgba, target};

/// A block that ends at byte 44: `a` at 0, `b` at 16, `c` at 32. The
/// drivers of macOS give it 48 bytes.
const BLOCK_FRAGMENT: &str = "#version 300 es
precision mediump float;
layout(std140) uniform B { vec4 a; float b; vec3 c; };
out vec4 color;
void main() { color = vec4(c, a.a); }
";

/// Two blocks of 16 bytes; the program reads `B` only.
const TWO_BLOCKS_FRAGMENT: &str = "#version 300 es
precision mediump float;
layout(std140) uniform B { vec4 a; };
layout(std140) uniform C { vec4 c; };
out vec4 color;
void main() { color = a; }
";

/// The block of [`BLOCK_FRAGMENT`] with `c` = `rgb` and an alpha of 1: 11
/// floats, 44 bytes.
fn block(rgb: [f32; 3]) -> Vec<u8> {
    let [r, g, b] = rgb;
    floats(&[0.0, 0.0, 0.0, 1.0, 0.5, 0.0, 0.0, 0.0, r, g, b])
}

/// A new buffer with `bytes`, stored through `UNIFORM_BUFFER`.
fn uniform_buffer(gl: &mut GlContext, bytes: &[u8]) -> Buffer {
    let buffer = gl.create_buffer().expect("buffer");
    gl.bind_buffer(GL_UNIFORM_BUFFER, Some(&buffer))
        .expect("bind");
    store(gl, bytes);
    buffer
}

/// `bytes` as the new storage of the buffer bound to `UNIFORM_BUFFER`.
fn store(gl: &GlContext, bytes: &[u8]) {
    gl.buffer_data(
        GL_UNIFORM_BUFFER,
        BufferData::Bytes(Bytes::Slice(bytes)),
        GL_STATIC_DRAW,
    )
    .expect("data");
}

/// A context with a 4 x 4 target, a triangle that covers it in attribute
/// 0, and the program of `fragment` in use.
fn scene(fragment: &str) -> (GlContext, Program, Vec<Box<dyn std::any::Any>>) {
    let mut gl = context();
    let (framebuffer, color) = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, fragment);
    gl.use_program(Some(&program)).expect("use");
    let triangle = positions(&mut gl, 0, &[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    let keep: Vec<Box<dyn std::any::Any>> =
        vec![Box::new(framebuffer), Box::new(color), Box::new(triangle)];
    (gl, program, keep)
}

/// Clears the target to transparent black, draws the triangle and gives
/// the first pixel, or `None` if the layer refused the draw as out of
/// range (the target must be clear then).
fn draw(gl: &mut GlContext) -> Option<[u8; 4]> {
    gl.clear_color([0.0; 4]).expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    let result = gl.draw_arrays(GL_TRIANGLES, 0, 3);
    let pixels = read_rgba(gl, 4);
    let first = [pixels[0], pixels[1], pixels[2], pixels[3]];
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == first),
        "one color"
    );
    match result {
        Ok(()) => Some(first),
        Err(Error::OutOfRange) => {
            assert_eq!(first, [0; 4], "a refused draw draws nothing");
            None
        }
        Err(other) => panic!("{other}"),
    }
}

const RED: Option<[u8; 4]> = Some([255, 0, 0, 255]);
const GREEN: Option<[u8; 4]> = Some([0, 255, 0, 255]);
const BLUE: Option<[u8; 4]> = Some([0, 0, 255, 255]);

#[test]
fn a_block_without_a_buffer_or_with_too_few_bytes_is_not_drawn() {
    let (mut gl, program, _keep) = scene(BLOCK_FRAGMENT);
    let index = gl
        .uniform_block_index(&program, "B")
        .expect("query")
        .expect("active");
    assert_eq!(gl.uniform_block_index(&program, "C").expect("query"), None);
    // The driver's size of the block: the padded one.
    assert_eq!(gl.uniform_block_data_size(&program, index).ok(), Some(48));
    // No buffer at the binding point; the generic binding does not count.
    assert_eq!(draw(&mut gl), None);
    let red = uniform_buffer(&mut gl, &block([1.0, 0.0, 0.0]));
    assert_eq!(draw(&mut gl), None);
    // 44 bytes: the buffer ends where the last member ends.
    gl.bind_uniform_buffer(0, Some(&red), None).expect("base");
    assert_eq!(draw(&mut gl), RED);
    // 32 bytes: too few, also for a draw without vertices. (33 bytes have
    // storage of 48: the layer keeps the reads inside the storage, and
    // the browser side refuses what WebGL refuses.)
    store(&gl, &block([1.0, 0.0, 0.0])[..32]);
    assert_eq!(draw(&mut gl), None);
    assert!(matches!(
        gl.draw_arrays(GL_TRIANGLES, 0, 0),
        Err(Error::OutOfRange)
    ));
    // The buffer grows again after the bind.
    store(&gl, &block([0.0, 1.0, 0.0]));
    assert_eq!(draw(&mut gl), GREEN);
    // Another binding point: no buffer there, then one.
    gl.uniform_block_binding(&program, index, 3)
        .expect("binding");
    assert_eq!(draw(&mut gl), None);
    let blue = uniform_buffer(&mut gl, &block([0.0, 0.0, 1.0]));
    gl.bind_uniform_buffer(3, Some(&blue), None).expect("base");
    assert_eq!(draw(&mut gl), BLUE);
    // A deleted buffer leaves its binding points.
    gl.delete_buffer(blue).expect("delete");
    assert_eq!(draw(&mut gl), None);
    gl.uniform_block_binding(&program, index, 0)
        .expect("binding");
    assert_eq!(draw(&mut gl), GREEN);
    gl.bind_uniform_buffer(0, None, None).expect("unbind");
    assert_eq!(draw(&mut gl), None);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn a_range_gives_the_bytes_that_lie_inside_the_buffer() {
    let (mut gl, _program, _keep) = scene(BLOCK_FRAGMENT);
    // Three blocks at 0, 256 and 512 (the offset alignment of the drivers
    // of macOS is 256); the last one ends at 556.
    let mut bytes = Vec::new();
    for rgb in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
        bytes.extend(block(rgb));
        bytes.resize(bytes.len().next_multiple_of(256), 0);
    }
    bytes.truncate(556);
    let buffer = uniform_buffer(&mut gl, &bytes);
    let bind = |gl: &mut GlContext, offset: u64, size: u64| {
        gl.bind_uniform_buffer(0, Some(&buffer), Some((offset, size)))
            .expect("range");
        draw(gl)
    };
    assert_eq!(bind(&mut gl, 0, 44), RED);
    assert_eq!(bind(&mut gl, 256, 44), GREEN);
    assert_eq!(bind(&mut gl, 512, 44), BLUE);
    // A range that ends after the buffer: the bytes inside it count.
    assert_eq!(bind(&mut gl, 512, 1 << 40), BLUE);
    assert_eq!(bind(&mut gl, 256, 1 << 40), GREEN);
    // Too few bytes in the range or in the buffer after the offset.
    assert_eq!(bind(&mut gl, 0, 32), None);
    assert_eq!(bind(&mut gl, 768, 44), None);
    assert_eq!(bind(&mut gl, 1 << 40, 44), None);
    // The buffer shrinks after the bind: the range at 512 is outside it,
    // then it has 32 bytes of the 48.
    assert_eq!(bind(&mut gl, 512, 44), BLUE);
    store(&gl, &bytes[..300]);
    assert_eq!(draw(&mut gl), None);
    store(&gl, &bytes[..544]);
    assert_eq!(draw(&mut gl), None);
    store(&gl, &bytes[..556]);
    assert_eq!(draw(&mut gl), BLUE);
    assert_eq!(bind(&mut gl, 256, 44), GREEN);
    // What the layer refuses: no size, an offset that the driver does not
    // take, an index that the driver does not have.
    for (index, range) in [(0, (0, 0)), (0, (3, 44)), (100_000, (0, 44))] {
        assert!(matches!(
            gl.bind_uniform_buffer(index, Some(&buffer), Some(range)),
            Err(Error::Refused(_))
        ));
    }
    assert_eq!(draw(&mut gl), GREEN);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn every_active_block_needs_a_buffer_and_the_generic_binding_stays() {
    let (mut gl, program, _keep) = scene(TWO_BLOCKS_FRAGMENT);
    let block = |gl: &GlContext, name: &str| {
        gl.uniform_block_index(&program, name)
            .expect("query")
            .expect("active")
    };
    let (b, c) = (block(&gl, "B"), block(&gl, "C"));
    gl.uniform_block_binding(&program, b, 1).expect("binding");
    gl.uniform_block_binding(&program, c, 2).expect("binding");
    let red = uniform_buffer(&mut gl, &floats(&[1.0, 0.0, 0.0, 1.0]));
    gl.bind_uniform_buffer(1, Some(&red), None).expect("base");
    // The block that the program does not read has no buffer.
    assert_eq!(draw(&mut gl), None);
    let other = uniform_buffer(&mut gl, &floats(&[0.0; 4]));
    gl.bind_uniform_buffer(2, Some(&other), Some((0, 16)))
        .expect("range");
    // The generic binding is another buffer than those of the points.
    let generic = uniform_buffer(&mut gl, &floats(&[0.0; 2]));
    assert_eq!(draw(&mut gl), RED);
    // The draw gave the driver the indexed bindings; a store goes to the
    // buffer of the generic binding all the same.
    store(&gl, &floats(&[0.0, 0.0, 1.0, 1.0]));
    assert_eq!(draw(&mut gl), RED);
    gl.bind_uniform_buffer(1, Some(&generic), None)
        .expect("base");
    assert_eq!(draw(&mut gl), BLUE);
    // A buffer that gets its storage through another target: 12 bytes
    // have storage of 16, no bytes have none.
    gl.bind_buffer(GL_ARRAY_BUFFER, Some(&other)).expect("bind");
    for (bytes, expected) in [(12, BLUE), (0, None), (16, BLUE)] {
        gl.buffer_data(GL_ARRAY_BUFFER, BufferData::Size(bytes), GL_STATIC_DRAW)
            .expect("data");
        assert_eq!(draw(&mut gl), expected, "{bytes}");
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn a_program_in_use_whose_link_failed_does_not_draw() {
    let (mut gl, program, _keep) = scene(BLOCK_FRAGMENT);
    let buffer = uniform_buffer(&mut gl, &block([1.0, 0.0, 0.0]));
    gl.bind_uniform_buffer(0, Some(&buffer), None)
        .expect("base");
    assert_eq!(draw(&mut gl), RED);
    // A fragment shader that does not compile, attached and linked.
    let broken = gl.create_shader(GL_FRAGMENT_SHADER).expect("shader");
    gl.shader_source(&broken, b"#version 300 es\nvoid main() { nothing; }\n")
        .expect("source");
    gl.compile_shader(&broken).expect("compile");
    assert!(!gl.compile_status(&broken).expect("status"));
    gl.attach_shader(&program, &broken).expect("attach");
    gl.link_program(&program).expect("link");
    assert!(!gl.link_status(&program).expect("status"));
    assert!(matches!(
        gl.draw_arrays(GL_TRIANGLES, 0, 3),
        Err(Error::Refused(_))
    ));
}
