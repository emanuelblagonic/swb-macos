//! Driver tests of the blits on macOS (ADR 0181 section 6): a blit
//! converts between sRGB buffers and other buffers, filters linear values,
//! and leaves the destination pixels whose source point is outside the
//! read buffer (`mac/blits.rs`). Apple's driver does neither on its two
//! renderers without the layer: run these tests on the accelerated one too
//! (`SWB_DRIVER_TESTS_ON_GPU=1`). The expected values are those of Chrome
//! 159 on the same machine (the probe file `webgl-framebuffers.json`,
//! cases `blit-outside` and `blit-srgb`); a filtered or converted value
//! can be 1 off.

use swb_gl_ffi::{
    Bytes, BytesMut, Framebuffer, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_DRAW_FRAMEBUFFER,
    GL_FLOAT, GL_FRAMEBUFFER, GL_FRAMEBUFFER_COMPLETE, GL_LINEAR, GL_NEAREST, GL_NO_ERROR,
    GL_READ_FRAMEBUFFER, GL_RGBA, GL_RGBA8, GL_SCISSOR_TEST, GL_TEXTURE_2D, GL_TEXTURE_2D_ARRAY,
    GL_TEXTURE_3D, GL_UNSIGNED_BYTE, GlContext, PixelLayout, Renderbuffer, Texture,
};

use super::context;

const GL_SRGB8_ALPHA8: u32 = 0x8C43;
const GL_RGBA16F: u32 = 0x881A;
const GL_TEXTURE_CUBE_MAP: u32 = 0x8513;
const GL_TEXTURE_CUBE_MAP_NEGATIVE_Y: u32 = 0x8518;

/// A framebuffer with a texture of `internal` and `size` at
/// `COLOR_ATTACHMENT0`, bound to both targets; the pixels are RGBA bytes
/// or nothing.
fn image(
    gl: &mut GlContext,
    internal: u32,
    size: [u32; 2],
    pixels: Option<&[u8]>,
) -> (Framebuffer, Texture) {
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    let kind = if internal == GL_RGBA16F {
        GL_FLOAT
    } else {
        GL_UNSIGNED_BYTE
    };
    let floats: Option<Vec<u8>> = pixels.filter(|_| kind == GL_FLOAT).map(|bytes| {
        let values = bytes.iter().map(|&byte| f32::from(byte) / 255.0);
        values.flat_map(f32::to_ne_bytes).collect()
    });
    let data = floats.as_deref().or(pixels).map(Bytes::Slice);
    let tight = PixelLayout::TIGHT;
    gl.tex_image_2d(
        GL_TEXTURE_2D,
        0,
        internal,
        size,
        GL_RGBA,
        kind,
        &tight,
        data,
    )
    .expect("image");
    let framebuffer = gl.create_framebuffer().expect("framebuffer");
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
        .expect("bind");
    let point = GL_COLOR_ATTACHMENT0;
    gl.framebuffer_texture_2d(GL_FRAMEBUFFER, point, GL_TEXTURE_2D, Some(&texture), 0)
        .expect("attach");
    assert_eq!(
        gl.check_framebuffer_status(GL_FRAMEBUFFER).expect("status"),
        GL_FRAMEBUFFER_COMPLETE
    );
    (framebuffer, texture)
}

/// The RGBA bytes of `width` x `height` pixels of `framebuffer`.
fn read(gl: &mut GlContext, framebuffer: &Framebuffer, width: u32, height: u32) -> Vec<u8> {
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(framebuffer))
        .expect("bind");
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
    let out = BytesMut::Slice(&mut pixels);
    gl.read_pixels(0, 0, width, height, format, kind, &tight, out)
        .expect("read");
    pixels
}

/// A blit of the color buffer from `from` to `to`, without an error of
/// the driver.
fn blit(
    gl: &mut GlContext,
    from: &Framebuffer,
    to: &Framebuffer,
    source: [i32; 4],
    destination: [i32; 4],
    filter: u32,
) {
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(from))
        .expect("bind");
    gl.bind_framebuffer(GL_DRAW_FRAMEBUFFER, Some(to))
        .expect("bind");
    gl.blit(source, destination, GL_COLOR_BUFFER_BIT, filter)
        .expect("blit");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// 8 x 8 pixels: the red value follows the column, the green value the
/// row (0x20, 0x30, ...).
fn ramp() -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..8u8 {
        for x in 0..8u8 {
            pixels.extend_from_slice(&[0x20 + x * 0x10, 0x20 + y * 0x10, 0, 255]);
        }
    }
    pixels
}

/// 4 x 4 pixels: the colors 0, 16, 32, ... and the alpha 64, 72, ...
fn steps() -> Vec<u8> {
    let mut pixels = Vec::new();
    for i in 0..16u8 {
        pixels.extend_from_slice(&[i * 16, i * 16, i * 16, 64 + i * 8]);
    }
    pixels
}

/// One component of each pixel.
fn component(pixels: &[u8], index: usize) -> Vec<u8> {
    let pixels = pixels.as_chunks::<4>().0;
    pixels.iter().map(|pixel| pixel[index]).collect()
}

/// True if no value of `got` is more than `tolerance` from `expected`.
fn near(got: &[u8], expected: &[u8], tolerance: u8) -> bool {
    got.len() == expected.len()
        && got
            .iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(*b) <= tolerance)
}

/// A blit of the ramp on both axes from `source` to `destination`: the
/// columns and rows `written` get `values` (red by the column, green by
/// the row), every other pixel stays.
struct Outside {
    source: [i32; 2],
    destination: [i32; 2],
    written: (usize, usize),
    values: &'static [u8],
}

impl Outside {
    fn check(&self, gl: &mut GlContext, filter: u32) {
        let (from, _from) = image(gl, GL_RGBA8, [8, 8], Some(&ramp()));
        let (to, _to) = image(gl, GL_RGBA8, [8, 8], Some(&[0; 256]));
        let ([s0, s1], [d0, d1]) = (self.source, self.destination);
        blit(gl, &from, &to, [s0, s0, s1, s1], [d0, d0, d1, d1], filter);
        let pixels = read(gl, &to, 8, 8);
        let inside = |at: usize| (self.written.0..self.written.1).contains(&at);
        for y in 0..8 {
            for x in 0..8 {
                let pixel = &pixels[(y * 8 + x) * 4..][..4];
                let expected = if inside(x) && inside(y) {
                    let value = |at: usize| self.values[at - self.written.0];
                    [value(x), value(y), 0, 255]
                } else {
                    [0; 4]
                };
                assert!(
                    near(pixel, &expected, 1),
                    "{:?} to {:?} with {filter:#x}: pixel {x}, {y} is {pixel:?}, not {expected:?}",
                    self.source,
                    self.destination,
                );
            }
        }
    }
}

#[test]
fn a_linear_blit_leaves_the_pixels_outside_the_read_buffer() {
    let mut gl = context();
    let outside = |source, destination, written, values| Outside {
        source,
        destination,
        written,
        values,
    };
    let linear = [
        outside([-2, 4], [1, 4], (2, 4), &[0x28, 0x48]),
        outside([-2, 4], [1, 7], (3, 7), &[0x20, 0x30, 0x40, 0x50]),
        outside([4, -2], [1, 7], (1, 5), &[0x50, 0x40, 0x30, 0x20]),
        outside([-2, 4], [2, 10], (5, 8), &[0x22, 0x2e, 0x3a]),
        outside([-2, 4], [10, 2], (2, 7), &[0x52, 0x46, 0x3a, 0x2e, 0x22]),
        outside(
            [0, 8],
            [-4, 12],
            (0, 8),
            &[0x3c, 0x44, 0x4c, 0x54, 0x5c, 0x64, 0x6c, 0x74],
        ),
        outside([-8, -1], [0, 8], (0, 0), &[]),
        // A pixel whose centre is the image of an edge of the read
        // buffer: written at the high edge of the written pixels only.
        outside([-1, 7], [0, 4], (1, 4), &[0x38, 0x58, 0x78]),
        outside([7, -1], [0, 4], (0, 4), &[0x78, 0x58, 0x38, 0x20]),
        outside([1, 9], [0, 4], (0, 4), &[0x38, 0x58, 0x78, 0x90]),
        outside([9, 1], [0, 4], (1, 4), &[0x78, 0x58, 0x38]),
    ];
    for case in &linear {
        case.check(&mut gl, GL_LINEAR);
    }
    // `NEAREST`: the driver's own blit.
    let nearest = [
        outside([-2, 4], [1, 7], (3, 7), &[0x20, 0x30, 0x40, 0x50]),
        outside([4, -2], [1, 7], (1, 5), &[0x50, 0x40, 0x30, 0x20]),
        outside(
            [0, 8],
            [0, 8],
            (0, 8),
            &[0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90],
        ),
    ];
    for case in &nearest {
        case.check(&mut gl, GL_NEAREST);
    }
}

#[test]
fn a_limited_blit_follows_the_scissor_box_and_leaves_it() {
    let mut gl = context();
    let (from, _from) = image(&mut gl, GL_RGBA8, [8, 8], Some(&ramp()));
    let (to, _to) = image(&mut gl, GL_RGBA8, [8, 8], Some(&[0; 256]));
    let written = |pixels: &[u8]| -> Vec<usize> {
        let alpha = component(pixels, 3);
        (0..64).filter(|&i| alpha[i] != 0).collect()
    };
    let square = |columns: std::ops::Range<usize>, rows: std::ops::Range<usize>| -> Vec<usize> {
        rows.flat_map(|y| columns.clone().map(move |x| y * 8 + x))
            .collect()
    };
    // 6 pixels over 8, 2 of them outside the read buffer: the blit writes
    // the columns and rows 5 to 7. The scissor test is on: the blit writes
    // the common part, and the box is the page's afterwards.
    gl.enable(GL_SCISSOR_TEST).expect("enable");
    gl.scissor(2, 4, 4, 4).expect("scissor");
    blit(
        &mut gl,
        &from,
        &to,
        [-2, -2, 4, 4],
        [2, 2, 10, 10],
        GL_LINEAR,
    );
    assert_eq!(written(&read(&mut gl, &to, 8, 8)), square(5..6, 5..8));
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&to))
        .expect("bind");
    gl.clear_color([0.0, 0.0, 1.0, 1.0]).expect("color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    let blue = component(&read(&mut gl, &to, 8, 8), 2);
    let cleared: Vec<usize> = (0..64).filter(|&i| blue[i] == 255).collect();
    assert_eq!(cleared, square(2..6, 4..8));
    // The scissor test is off: it is off afterwards.
    gl.disable(GL_SCISSOR_TEST).expect("disable");
    gl.scissor(1, 2, 3, 4).expect("scissor");
    let (to, _to) = image(&mut gl, GL_RGBA8, [8, 8], Some(&[0; 256]));
    blit(
        &mut gl,
        &from,
        &to,
        [-2, -2, 4, 4],
        [2, 2, 10, 10],
        GL_LINEAR,
    );
    assert_eq!(written(&read(&mut gl, &to, 8, 8)), square(5..8, 5..8));
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&to))
        .expect("bind");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    assert_eq!(component(&read(&mut gl, &to, 8, 8), 2), [255; 64]);
    gl.enable(GL_SCISSOR_TEST).expect("enable");
    gl.clear_color([0.0, 0.0, 0.0, 0.0]).expect("color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    let blue = component(&read(&mut gl, &to, 8, 8), 2);
    let cleared: Vec<usize> = (0..64).filter(|&i| blue[i] == 0).collect();
    assert_eq!(cleared, square(1..4, 2..6));
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A blit of the steps from a buffer of the format `from` to one of the
/// format `to` with `size` pixels a side: the red values and the alpha
/// values of the result.
fn converted(
    gl: &mut GlContext,
    formats: [u32; 2],
    source: [i32; 4],
    size: u32,
    destination: [i32; 4],
    filter: u32,
) -> (Vec<u8>, Vec<u8>) {
    let (from, _from) = image(gl, formats[0], [4, 4], Some(&steps()));
    let zeros = vec![0; (size * size * 4) as usize];
    let (to, _to) = image(gl, formats[1], [size, size], Some(&zeros));
    blit(gl, &from, &to, source, destination, filter);
    let pixels = read(gl, &to, size, size);
    (component(&pixels, 0), component(&pixels, 3))
}

#[test]
fn a_blit_converts_between_srgb_and_linear_buffers() {
    let mut gl = context();
    let (srgb, rgba, float) = (GL_SRGB8_ALPHA8, GL_RGBA8, GL_RGBA16F);
    let whole = [0, 0, 4, 4];
    let alpha: Vec<u8> = (0..16).map(|i| 64 + i * 8).collect();
    let decoded = [
        0, 1, 4, 8, 13, 20, 30, 41, 55, 71, 90, 111, 134, 161, 190, 222,
    ];
    let encoded = [
        0, 71, 99, 120, 137, 152, 165, 177, 188, 198, 208, 216, 225, 233, 241, 248,
    ];
    let stored: Vec<u8> = (0..16).map(|i| i * 16).collect();
    // `NEAREST`, pixel for pixel: decoded, encoded, or the stored values.
    let pairs: [([u32; 2], &[u8]); 7] = [
        ([srgb, rgba], &decoded),
        ([srgb, float], &decoded),
        ([rgba, srgb], &encoded),
        ([float, srgb], &encoded),
        ([srgb, srgb], &stored),
        ([rgba, rgba], &stored),
        ([rgba, float], &stored),
    ];
    for (formats, expected) in pairs {
        let (red, got_alpha) = converted(&mut gl, formats, whole, 4, whole, GL_NEAREST);
        assert!(near(&red, expected, 1), "{formats:x?}: {red:?}");
        assert_eq!(got_alpha, alpha, "{formats:x?}");
    }
    // `LINEAR` to half the size: the mean of four pixels, of their linear
    // values.
    let halves: [([u32; 2], [u8; 4]); 5] = [
        ([srgb, rgba], [9, 21, 105, 153]),
        ([srgb, float], [9, 21, 105, 153]),
        ([rgba, srgb], [110, 145, 212, 229]),
        ([srgb, srgb], [52, 80, 172, 204]),
        ([rgba, rgba], [40, 72, 168, 200]),
    ];
    for (formats, expected) in halves {
        let (red, got_alpha) = converted(&mut gl, formats, whole, 2, [0, 0, 2, 2], GL_LINEAR);
        assert!(near(&red, &expected, 1), "{formats:x?}: {red:?}");
        assert_eq!(got_alpha, [84, 100, 148, 164], "{formats:x?}");
    }
    // Both axes reversed, to another size.
    let flipped = [
        222, 206, 185, 166, 148, 134, 166, 153, 136, 120, 105, 95, 99, 89, 77, 65, 55, 48, 53, 46,
        38, 31, 25, 20, 24, 21, 16, 12, 9, 7, 8, 6, 3, 2, 1, 0,
    ];
    let (source, destination) = ([4, 0, 0, 4], [0, 6, 6, 0]);
    let (red, _) = converted(&mut gl, [srgb, rgba], source, 6, destination, GL_LINEAR);
    assert!(near(&red, &flipped, 1), "{red:?}");
    // A source rectangle that leaves the read buffer, and a part of the
    // buffers: the other pixels stay.
    let outside = [
        0, 0, 0, 0, 0, 0, 0, 1, 2, 4, 0, 7, 9, 13, 18, 0, 26, 31, 39, 49, 0, 63, 72, 86, 102,
    ];
    let (source, destination) = ([-1, -1, 3, 3], [0, 0, 5, 5]);
    let (red, _) = converted(&mut gl, [srgb, rgba], source, 5, destination, GL_LINEAR);
    assert!(near(&red, &outside, 1), "{red:?}");
    let part = [
        0, 16, 21, 26, 0, 0, 39, 47, 56, 0, 0, 68, 80, 93, 0, 0, 121, 138, 155, 0, 0, 156, 175,
        195, 0,
    ];
    let (source, destination) = ([1, 1, 3, 4], [1, 0, 4, 5]);
    let (red, got_alpha) = converted(&mut gl, [srgb, rgba], source, 5, destination, GL_LINEAR);
    assert!(near(&red, &part, 1), "{red:?}");
    let part_alpha = [
        0, 96, 102, 107, 0, 0, 115, 121, 126, 0, 0, 135, 140, 145, 0, 0, 154, 159, 165, 0, 0, 167,
        172, 177, 0,
    ];
    assert!(near(&got_alpha, &part_alpha, 1), "{got_alpha:?}");
}

/// Attaches a new texture of `internal` and 3 x 3 pixels to the point
/// `index` of the bound framebuffer.
fn attach(gl: &mut GlContext, internal: u32, index: u32) -> Texture {
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
    let zeros = Some(Bytes::Slice(&[0; 36]));
    gl.tex_image_2d(
        GL_TEXTURE_2D,
        0,
        internal,
        [3, 3],
        format,
        kind,
        &tight,
        zeros,
    )
    .expect("image");
    let point = GL_COLOR_ATTACHMENT0 + index;
    gl.framebuffer_texture_2d(GL_FRAMEBUFFER, point, GL_TEXTURE_2D, Some(&texture), 0)
        .expect("attach");
    texture
}

/// The red values of the 3 x 3 pixels at the point `index` of
/// `framebuffer`.
fn red_of(gl: &mut GlContext, framebuffer: &Framebuffer, index: u32) -> Vec<u8> {
    gl.bind_framebuffer(GL_READ_FRAMEBUFFER, Some(framebuffer))
        .expect("bind");
    gl.read_buffer(GL_COLOR_ATTACHMENT0 + index)
        .expect("read buffer");
    let pixels = read(gl, framebuffer, 3, 3);
    gl.read_buffer(GL_COLOR_ATTACHMENT0).expect("read buffer");
    component(&pixels, 0)
}

/// The red values of 3 x 3 pixels in an sRGB and in another draw buffer.
type Pair = [[u8; 9]; 2];

#[test]
fn each_draw_buffer_gets_its_own_encoding() {
    let mut gl = context();
    let points = [
        GL_COLOR_ATTACHMENT0,
        GL_COLOR_ATTACHMENT0 + 1,
        GL_COLOR_ATTACHMENT0 + 2,
    ];
    // (the format of the read buffer; the values with `LINEAR` in an sRGB
    // and in another draw buffer; the values with `NEAREST`).
    let cases: [(u32, Pair, Pair); 2] = [
        (
            GL_RGBA8,
            [
                [65, 103, 129, 167, 182, 196, 221, 232, 242],
                [13, 35, 56, 99, 120, 141, 184, 205, 227],
            ],
            [
                [0, 99, 120, 188, 208, 216, 225, 241, 248],
                [0, 32, 48, 128, 160, 176, 192, 224, 240],
            ],
        ),
        (
            GL_SRGB8_ALPHA8,
            [
                [26, 43, 62, 105, 126, 146, 186, 207, 228],
                [3, 6, 12, 36, 53, 73, 125, 159, 198],
            ],
            [
                [0, 32, 48, 128, 160, 176, 192, 224, 240],
                [0, 4, 8, 55, 90, 111, 134, 190, 222],
            ],
        ),
    ];
    for (format, linear, nearest) in cases {
        let (from, _from) = image(&mut gl, format, [4, 4], Some(&steps()));
        let (to, _first) = image(&mut gl, GL_SRGB8_ALPHA8, [3, 3], Some(&[0; 36]));
        let _others = [
            attach(&mut gl, GL_RGBA8, 1),
            attach(&mut gl, GL_SRGB8_ALPHA8, 2),
        ];
        gl.draw_buffers(&points).expect("draw buffers");
        blit(&mut gl, &from, &to, [0, 0, 4, 4], [0, 0, 3, 3], GL_LINEAR);
        for (index, expected) in [(0, linear[0]), (1, linear[1]), (2, linear[0])] {
            let red = red_of(&mut gl, &to, index);
            assert!(
                near(&red, &expected, 1),
                "{format:#x}, buffer {index}: {red:?}"
            );
        }
        // Without the first draw buffer: it keeps its values, and the
        // draw buffers are the page's afterwards (a clear reaches the two
        // others only).
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&to))
            .expect("bind");
        gl.draw_buffers(&[0, points[1], points[2]])
            .expect("draw buffers");
        blit(&mut gl, &from, &to, [0, 0, 4, 4], [0, 0, 3, 3], GL_NEAREST);
        for (index, expected) in [(0, linear[0]), (1, nearest[1]), (2, nearest[0])] {
            let red = red_of(&mut gl, &to, index);
            assert!(
                near(&red, &expected, 1),
                "{format:#x}, buffer {index}: {red:?}"
            );
        }
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&to))
            .expect("bind");
        gl.clear_color([1.0, 1.0, 1.0, 1.0]).expect("color");
        gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
        let first = red_of(&mut gl, &to, 0);
        assert!(near(&first, &linear[0], 1), "{first:?}");
        assert_eq!(red_of(&mut gl, &to, 1), [255; 9]);
        assert_eq!(red_of(&mut gl, &to, 2), [255; 9]);
        assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
    }
}

/// The decoded value of an sRGB byte as a byte (OpenGL ES 3.0.6 §3.8.16).
fn decoded(value: u8) -> u8 {
    let c = f64::from(value) / 255.0;
    let linear = if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    };
    (linear * 255.0).round() as u8
}

#[test]
fn a_converted_blit_of_many_bands_keeps_the_bindings_of_the_page() {
    let mut gl = context();
    // 1200 x 900 sRGB pixels: more than one band of 4 MiB. The red value
    // follows the row, the green value the column.
    let (width, height) = (1200u32, 900u32);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&[(y % 251) as u8, (x % 241) as u8, 7, 255]);
        }
    }
    let (from, _from) = image(&mut gl, GL_SRGB8_ALPHA8, [width, height], Some(&pixels));
    let (to, _to) = image(&mut gl, GL_RGBA8, [width, height], None);
    // The page's texture of the unit, its scissor box, and a part of the
    // destination only.
    let (page, _page_texture) = image(&mut gl, GL_RGBA8, [1, 1], Some(&[0; 4]));
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&to))
        .expect("bind");
    gl.clear_color([0.0, 0.0, 0.0, 0.0]).expect("color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
    gl.enable(GL_SCISSOR_TEST).expect("enable");
    gl.scissor(10, 20, 1100, 860).expect("scissor");
    let (w, h) = (width as i32, height as i32);
    blit(&mut gl, &from, &to, [0, 0, w, h], [0, h, w, 0], GL_NEAREST);
    gl.disable(GL_SCISSOR_TEST).expect("disable");
    // The read framebuffer is still the source.
    let source = {
        let mut pixel = [0u8; 4];
        let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
        gl.read_pixels(
            5,
            3,
            1,
            1,
            format,
            kind,
            &tight,
            BytesMut::Slice(&mut pixel),
        )
        .expect("read");
        pixel
    };
    assert_eq!(source, [3, 5, 7, 255]);
    let got = read(&mut gl, &to, width, height);
    for y in 0..height {
        for x in 0..width {
            let pixel = &got[((y * width + x) * 4) as usize..][..4];
            let inside = (10..1110).contains(&x) && (20..880).contains(&y);
            let expected = if inside {
                let row = height - 1 - y;
                [
                    decoded((row % 251) as u8),
                    decoded((x % 241) as u8),
                    decoded(7),
                    255,
                ]
            } else {
                [0; 4]
            };
            assert!(
                near(pixel, &expected, 1),
                "pixel {x}, {y}: {pixel:?}, not {expected:?}"
            );
        }
    }
    // The texture of the unit is still the page's: an upload reaches it.
    let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
    let white = Bytes::Slice(&[255; 4]);
    gl.tex_sub_image_2d(
        GL_TEXTURE_2D,
        0,
        [0, 0],
        [1, 1],
        format,
        kind,
        &tight,
        white,
    )
    .expect("upload");
    assert_eq!(read(&mut gl, &page, 1, 1), [255; 4]);
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// 2 x 2 sRGB pixels with the red values 64, 128, 192 and 255.
const SMALL: [u8; 16] = [
    64, 0, 0, 255, 128, 0, 0, 255, 192, 0, 0, 255, 255, 0, 0, 255,
];

/// A framebuffer with one image of `SMALL` (sRGB): a level of a texture,
/// a face of a cube map, a layer of a 3D or an array texture.
fn layered(gl: &mut GlContext, target: u32) -> (Framebuffer, Texture) {
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(target, Some(&texture)).expect("bind");
    let (format, kind, tight) = (GL_RGBA, GL_UNSIGNED_BYTE, PixelLayout::TIGHT);
    let framebuffer = gl.create_framebuffer().expect("framebuffer");
    gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
        .expect("bind");
    let point = GL_COLOR_ATTACHMENT0;
    let small = Some(Bytes::Slice(&SMALL));
    match target {
        GL_TEXTURE_2D => {
            // Level 1 of a texture of 4 x 4.
            gl.tex_image_2d(
                target,
                0,
                GL_SRGB8_ALPHA8,
                [4, 4],
                format,
                kind,
                &tight,
                None,
            )
            .expect("image");
            gl.tex_image_2d(
                target,
                1,
                GL_SRGB8_ALPHA8,
                [2, 2],
                format,
                kind,
                &tight,
                small,
            )
            .expect("image");
            gl.framebuffer_texture_2d(GL_FRAMEBUFFER, point, target, Some(&texture), 1)
                .expect("attach");
        }
        GL_TEXTURE_CUBE_MAP => {
            for face in 0..6 {
                let face = 0x8515 + face;
                let data = small.filter(|_| face == GL_TEXTURE_CUBE_MAP_NEGATIVE_Y);
                gl.tex_image_2d(face, 0, GL_SRGB8_ALPHA8, [2, 2], format, kind, &tight, data)
                    .expect("image");
            }
            let face = GL_TEXTURE_CUBE_MAP_NEGATIVE_Y;
            gl.framebuffer_texture_2d(GL_FRAMEBUFFER, point, face, Some(&texture), 0)
                .expect("attach");
        }
        _ => {
            let mut layers = vec![0; 32];
            layers.extend_from_slice(&SMALL);
            let data = Some(Bytes::Slice(&layers));
            gl.tex_image_3d(
                target,
                0,
                GL_SRGB8_ALPHA8,
                [2, 2, 3],
                format,
                kind,
                &tight,
                data,
            )
            .expect("image");
            gl.framebuffer_texture_layer(GL_FRAMEBUFFER, point, Some(&texture), 0, 2)
                .expect("attach");
        }
    }
    assert_eq!(
        gl.check_framebuffer_status(GL_FRAMEBUFFER).expect("status"),
        GL_FRAMEBUFFER_COMPLETE
    );
    (framebuffer, texture)
}

#[test]
fn every_kind_of_image_is_converted() {
    let mut gl = context();
    let expected = [decoded(64), decoded(128), decoded(192), 255];
    let targets = [
        GL_TEXTURE_2D,
        GL_TEXTURE_CUBE_MAP,
        GL_TEXTURE_3D,
        GL_TEXTURE_2D_ARRAY,
    ];
    for target in targets {
        let (from, _from) = layered(&mut gl, target);
        let (to, _to) = image(&mut gl, GL_RGBA8, [2, 2], Some(&[0; 16]));
        blit(&mut gl, &from, &to, [0, 0, 2, 2], [0, 0, 2, 2], GL_NEAREST);
        let red = component(&read(&mut gl, &to, 2, 2), 0);
        assert!(near(&red, &expected, 1), "from {target:#x}: {red:?}");
        // The other way: the image gets the encoded values back.
        let (linear, _linear) = image(&mut gl, GL_RGBA8, [2, 2], Some(&[0; 16]));
        blit(
            &mut gl,
            &from,
            &linear,
            [0, 0, 2, 2],
            [0, 0, 2, 2],
            GL_NEAREST,
        );
        blit(&mut gl, &to, &from, [0, 0, 2, 2], [2, 2, 0, 0], GL_NEAREST);
        let red = component(&read(&mut gl, &from, 2, 2), 0);
        assert!(
            near(&red, &[255, 192, 128, 64], 2),
            "to {target:#x}: {red:?}"
        );
    }
    // Renderbuffers: an sRGB one into an `RGBA8` one, and a multisampled
    // sRGB one into an sRGB texture (the driver resolves it; the values
    // stay).
    let renderbuffer = |gl: &mut GlContext, samples: i32, format: u32| {
        let framebuffer = gl.create_framebuffer().expect("framebuffer");
        let color = gl.create_renderbuffer().expect("renderbuffer");
        gl.bind_renderbuffer(Some(&color)).expect("bind");
        gl.renderbuffer_storage(samples, format, 2, 2)
            .expect("storage");
        gl.bind_framebuffer(GL_FRAMEBUFFER, Some(&framebuffer))
            .expect("bind");
        gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, Some(&color))
            .expect("attach");
        gl.clear_color([0.2, 0.2, 0.2, 0.5]).expect("color");
        gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
        let objects: (Framebuffer, Renderbuffer) = (framebuffer, color);
        objects
    };
    let (single, _single) = renderbuffer(&mut gl, 0, GL_SRGB8_ALPHA8);
    let (to, _to) = image(&mut gl, GL_RGBA8, [2, 2], Some(&[0; 16]));
    blit(
        &mut gl,
        &single,
        &to,
        [0, 0, 2, 2],
        [0, 0, 2, 2],
        GL_NEAREST,
    );
    let pixels = read(&mut gl, &to, 2, 2);
    assert!(near(&pixels[..4], &[51, 51, 51, 128], 1), "{pixels:?}");
    let (multisampled, _multisampled) = renderbuffer(&mut gl, 4, GL_SRGB8_ALPHA8);
    let (to, _to) = image(&mut gl, GL_SRGB8_ALPHA8, [2, 2], Some(&[0; 16]));
    blit(
        &mut gl,
        &multisampled,
        &to,
        [0, 0, 2, 2],
        [0, 0, 2, 2],
        GL_NEAREST,
    );
    let pixels = read(&mut gl, &to, 2, 2);
    assert!(near(&pixels[..4], &[124, 124, 124, 128], 1), "{pixels:?}");
}

/// Which image the page deletes while its framebuffer is not bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gone {
    Read,
    Draw,
}

/// A framebuffer keeps an image that the page deletes, and a blit converts
/// its pixels as before, also when another object has the name of the image
/// now (`mac/attachments.rs`).
#[test]
fn a_blit_converts_the_pixels_of_a_deleted_image() {
    const SOURCE: [u8; 4] = [124, 188, 231, 255];
    const EXPECTED: [u8; 4] = [51, 128, 204, 255];
    for renderbuffer in [false, true] {
        for gone in [Gone::Read, Gone::Draw] {
            for reuse in [false, true] {
                let mut gl = context();
                let case = format!("renderbuffer {renderbuffer}, {gone:?}, name reused {reuse}");
                let (from, read_texture) = image(&mut gl, GL_SRGB8_ALPHA8, [8, 8], None);
                let read_buffer = renderbuffer.then(|| own_storage(&mut gl, GL_SRGB8_ALPHA8, 8));
                gl.clear_color([0.2, 0.5, 0.8, 1.0]).expect("color");
                gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
                let (to, draw_texture) = image(&mut gl, GL_RGBA8, [16, 16], None);
                let draw_buffer = renderbuffer.then(|| own_storage(&mut gl, GL_RGBA8, 16));
                gl.clear_color([0.0; 4]).expect("color");
                gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
                assert_eq!(read(&mut gl, &from, 1, 1), SOURCE, "{case}");
                gl.bind_framebuffer(GL_FRAMEBUFFER, None).expect("bind");
                let [texture, buffer] = match gone {
                    Gone::Read => [Some(Ok(read_texture)), read_buffer.map(Err)],
                    Gone::Draw => [Some(Ok(draw_texture)), draw_buffer.map(Err)],
                };
                for object in [texture, buffer].into_iter().flatten() {
                    match object {
                        Ok(texture) => gl.delete_texture(texture),
                        Err(buffer) => gl.delete_renderbuffer(buffer),
                    }
                    .expect("delete");
                }
                let mut others = Vec::new();
                if reuse {
                    others.push(image(&mut gl, GL_RGBA8, [2, 2], None));
                    let _ = own_storage(&mut gl, GL_RGBA8, 2);
                }
                blit(
                    &mut gl,
                    &from,
                    &to,
                    [0, 0, 8, 8],
                    [0, 0, 16, 16],
                    GL_NEAREST,
                );
                let got = read(&mut gl, &to, 16, 16);
                assert!(
                    near(&got, &EXPECTED.repeat(256), 1),
                    "{case}: {:?}",
                    &got[..4]
                );
            }
        }
    }
}

/// A new renderbuffer of `internal` and `side` in place of the texture of
/// the bound framebuffer.
fn own_storage(gl: &mut GlContext, internal: u32, side: i32) -> Renderbuffer {
    let renderbuffer = gl.create_renderbuffer().expect("renderbuffer");
    gl.bind_renderbuffer(Some(&renderbuffer)).expect("bind");
    gl.renderbuffer_storage(0, internal, side, side)
        .expect("storage");
    gl.framebuffer_renderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, Some(&renderbuffer))
        .expect("attach");
    renderbuffer
}
