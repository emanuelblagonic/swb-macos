//! Driver tests of the pixel buffer objects (ADR 0181 section 3): a
//! transfer through the buffer of `PIXEL_PACK_BUFFER` or
//! `PIXEL_UNPACK_BUFFER` stays inside the buffer, and the driver has the
//! buffer bound only inside the layer's call.

use swb_gl_ffi::{
    BufferData, Bytes, BytesMut, GL_ARRAY_BUFFER, GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT,
    GL_FRAMEBUFFER, GL_NO_ERROR, GL_PIXEL_PACK_BUFFER, GL_PIXEL_UNPACK_BUFFER, GL_RGB, GL_RGB8,
    GL_RGBA, GL_RGBA8, GL_STATIC_DRAW, GL_TEXTURE_2D, GL_TEXTURE_2D_ARRAY, GL_UNSIGNED_BYTE,
    GlContext, PixelLayout, Pixels,
};

use super::{context, read_rgba, target};

const TIGHT: PixelLayout = PixelLayout::TIGHT;

/// A new buffer with `bytes`, bound to `target`.
fn buffer(gl: &mut GlContext, target: u32, bytes: &[u8]) -> swb_gl_ffi::Buffer {
    let buffer = gl.create_buffer().expect("buffer");
    gl.bind_buffer(target, Some(&buffer)).expect("bind");
    gl.buffer_data(
        target,
        BufferData::Bytes(Bytes::Slice(bytes)),
        GL_STATIC_DRAW,
    )
    .expect("data");
    buffer
}

/// The bytes of `buffer`.
fn contents(gl: &mut GlContext, buffer: &swb_gl_ffi::Buffer, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    assert!(
        gl.read_buffer_range(buffer, 0, BytesMut::Slice(&mut out))
            .expect("read")
    );
    out
}

/// Clears the 4 x 4 target to the color of the bytes `rgba`.
fn fill(gl: &GlContext, rgba: [u8; 4]) {
    gl.clear_color(rgba.map(|v| f32::from(v) / 255.0))
        .expect("clear color");
    gl.clear(GL_COLOR_BUFFER_BIT).expect("clear");
}

#[test]
fn a_pack_writes_into_the_buffer_and_stays_inside_it() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    fill(&gl, [255, 0, 128, 255]);
    let pack = buffer(&mut gl, GL_PIXEL_PACK_BUFFER, &[7u8; 64]);
    let read = |gl: &mut GlContext, size: [u32; 2], layout: &PixelLayout, offset| {
        gl.read_pixels_into_buffer(
            0,
            0,
            size[0],
            size[1],
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            layout,
            offset,
        )
    };
    read(&mut gl, [2, 2], &TIGHT, 4).expect("a pack inside the buffer");
    let bytes = contents(&mut gl, &pack, 64);
    assert_eq!(bytes[..4], [7; 4]);
    assert_eq!(bytes[4..20], [255, 0, 128, 255].repeat(4));
    assert_eq!(bytes[20..], [7; 44]);
    // The whole buffer, and one byte more in every way.
    read(&mut gl, [4, 4], &TIGHT, 0).expect("exactly the buffer");
    assert!(read(&mut gl, [4, 4], &TIGHT, 1).is_err());
    assert!(read(&mut gl, [1, 1], &TIGHT, 61).is_err());
    assert!(read(&mut gl, [1, 1], &TIGHT, u64::MAX).is_err());
    assert!(read(&mut gl, [0, 0], &TIGHT, 65).is_err());
    read(&mut gl, [0, 0], &TIGHT, 64).expect("nothing at the end");
    // Rows of 16 bytes, one row and one pixel skipped: 44 bytes.
    let layout = PixelLayout {
        alignment: 8,
        row_length: 3,
        skip_pixels: 1,
        skip_rows: 1,
        ..TIGHT
    };
    read(&mut gl, [2, 2], &layout, 20).expect("44 bytes from 20");
    assert!(read(&mut gl, [2, 2], &layout, 21).is_err());
    assert!(read(&mut gl, [2, 4], &layout, 0).is_err());
    // The driver has no pack buffer between the calls: a read into
    // memory writes the memory.
    assert_eq!(read_rgba(&mut gl, 4), [255, 0, 128, 255].repeat(16));
    // Without a buffer the pack is refused.
    gl.bind_buffer(GL_PIXEL_PACK_BUFFER, None).expect("unbind");
    assert!(read(&mut gl, [1, 1], &TIGHT, 0).is_err());
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

#[test]
fn uploads_from_the_unpack_buffer_stay_inside_it() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    let pattern: Vec<u8> = (0..64u8).map(|i| i * 3).collect();
    let _unpack = buffer(&mut gl, GL_PIXEL_UNPACK_BUFFER, &pattern);
    let texture = gl.create_texture().expect("texture");
    gl.active_texture(0).expect("unit");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    let image = |gl: &mut GlContext, size: [u32; 2], pixels| {
        gl.tex_image_2d_from(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8,
            size,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &TIGHT,
            pixels,
        )
    };
    image(&mut gl, [2, 2], Pixels::Buffer(4)).expect("16 bytes from 4");
    gl.framebuffer_texture_2d(
        GL_FRAMEBUFFER,
        GL_COLOR_ATTACHMENT0,
        GL_TEXTURE_2D,
        Some(&texture),
        0,
    )
    .expect("attach");
    assert_eq!(read_rgba(&mut gl, 2), pattern[4..20]);
    image(&mut gl, [4, 4], Pixels::Buffer(0)).expect("exactly the buffer");
    assert!(image(&mut gl, [4, 4], Pixels::Buffer(1)).is_err());
    assert!(image(&mut gl, [2, 2], Pixels::Buffer(49)).is_err());
    assert!(image(&mut gl, [2, 2], Pixels::Buffer(u64::MAX)).is_err());
    // A region from the buffer, and one from memory while the buffer is
    // bound for the page: the driver reads the memory.
    gl.tex_sub_image_2d_from(
        GL_TEXTURE_2D,
        0,
        [1, 1],
        [1, 1],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &TIGHT,
        Pixels::Buffer(8),
    )
    .expect("a region");
    gl.tex_sub_image_2d(
        GL_TEXTURE_2D,
        0,
        [0, 0],
        [1, 1],
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &TIGHT,
        Bytes::Slice(&[9, 8, 7, 6]),
    )
    .expect("a region from memory");
    let pixels = read_rgba(&mut gl, 2);
    assert_eq!(pixels[..4], [9, 8, 7, 6]);
    assert_eq!(pixels[12..], pattern[8..12]);
    let far = Pixels::Buffer(61);
    assert!(
        gl.tex_sub_image_2d_from(
            GL_TEXTURE_2D,
            0,
            [0, 0],
            [1, 1],
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &TIGHT,
            far
        )
        .is_err()
    );
    // Without a buffer an upload from it is refused.
    gl.bind_buffer(GL_PIXEL_UNPACK_BUFFER, None)
        .expect("unbind");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    assert!(image(&mut gl, [1, 1], Pixels::Buffer(0)).is_err());
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The RGB bytes that a `size` x `size` upload of `rgb` from the byte 0 of
/// the pixel unpack buffer gives, read back through the framebuffer.
fn uploaded_rgb(gl: &mut GlContext, size: u32) -> Vec<u8> {
    let texture = gl.create_texture().expect("texture");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    gl.tex_image_2d_from(
        GL_TEXTURE_2D,
        0,
        GL_RGB8,
        [size, size],
        GL_RGB,
        GL_UNSIGNED_BYTE,
        &TIGHT,
        Pixels::Buffer(0),
    )
    .expect("upload");
    gl.framebuffer_texture_2d(
        GL_FRAMEBUFFER,
        GL_COLOR_ATTACHMENT0,
        GL_TEXTURE_2D,
        Some(&texture),
        0,
    )
    .expect("attach");
    let rgba = read_rgba(gl, size);
    gl.delete_texture(texture).expect("delete");
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

/// An upload from the buffer gives the bytes that the buffer has, however
/// they came into it: a store without data and `glBufferSubData` after it,
/// or a store whose size the layer pads on macOS (ADR 0180: the same two
/// driver calls). Apple's accelerated renderer reads other bytes for such
/// a buffer when it converts the pixels (RGB here), so the layer gives the
/// driver the bytes itself on macOS (ADR 0181 section 3). The software
/// renderer of the checks reads the buffer correctly: this test shows the
/// fault only in a run by hand on the GPU (`driver.rs`, `context`).
#[test]
fn an_upload_reads_the_bytes_that_sub_data_wrote() {
    let mut gl = context();
    let (_framebuffer, _color) = target(&gl, 4, 0);
    for round in 0..40u8 {
        let rgb: Vec<u8> = (0..48u8)
            .map(|i| i.wrapping_mul(5).wrapping_add(round * 3 + 1))
            .collect();
        let unpack = gl.create_buffer().expect("buffer");
        gl.bind_buffer(GL_PIXEL_UNPACK_BUFFER, Some(&unpack))
            .expect("bind");
        gl.buffer_data(GL_PIXEL_UNPACK_BUFFER, BufferData::Size(48), GL_STATIC_DRAW)
            .expect("store");
        gl.buffer_sub_data(GL_PIXEL_UNPACK_BUFFER, 0, Bytes::Slice(&rgb))
            .expect("sub data");
        assert_eq!(uploaded_rgb(&mut gl, 4), rgb, "sub data, round {round}");
        // 27 bytes: a size that is no multiple of 16.
        gl.buffer_data(
            GL_PIXEL_UNPACK_BUFFER,
            BufferData::Bytes(Bytes::Slice(&rgb[..27])),
            GL_STATIC_DRAW,
        )
        .expect("store");
        assert_eq!(
            uploaded_rgb(&mut gl, 3),
            rgb[..27],
            "27 bytes, round {round}"
        );
        gl.delete_buffer(unpack).expect("delete");
    }
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// A 3D upload with an image height and a skipped image reads 64 bytes.
#[test]
fn a_3d_upload_from_the_unpack_buffer_counts_the_skipped_image() {
    let mut gl = context();
    let _unpack = buffer(&mut gl, GL_PIXEL_UNPACK_BUFFER, &[7u8; 64]);
    let array = gl.create_texture().expect("texture");
    gl.active_texture(0).expect("unit");
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, Some(&array))
        .expect("bind");
    let deep = PixelLayout {
        image_height: 3,
        skip_images: 1,
        ..TIGHT
    };
    let layers = |gl: &mut GlContext, offset| {
        gl.tex_image_3d_from(
            GL_TEXTURE_2D_ARRAY,
            0,
            GL_RGBA8,
            [2, 2, 2],
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &deep,
            Pixels::Buffer(offset),
        )
    };
    layers(&mut gl, 0).expect("64 bytes");
    assert!(layers(&mut gl, 8).is_err());
    let region = |gl: &mut GlContext, offset| {
        gl.tex_sub_image_3d_from(
            GL_TEXTURE_2D_ARRAY,
            0,
            [0, 0, 1],
            [2, 2, 1],
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &TIGHT,
            Pixels::Buffer(offset),
        )
    };
    region(&mut gl, 48).expect("the last 16 bytes");
    assert!(region(&mut gl, 49).is_err());
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The buffer functions work on a buffer of a pixel buffer target, and a
/// deleted buffer leaves the target.
#[test]
fn the_buffer_calls_take_the_pixel_buffer_targets() {
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let pack = buffer(&mut gl, GL_PIXEL_PACK_BUFFER, &[1u8; 16]);
    gl.buffer_sub_data(GL_PIXEL_PACK_BUFFER, 4, Bytes::Slice(&[2; 4]))
        .expect("sub data");
    let _source = buffer(&mut gl, GL_PIXEL_UNPACK_BUFFER, &[3u8; 8]);
    gl.copy_buffer_sub_data([GL_PIXEL_UNPACK_BUFFER, GL_PIXEL_PACK_BUFFER], 0, 12, 4)
        .expect("copy");
    let bytes = contents(&mut gl, &pack, 16);
    assert_eq!(bytes, [[1u8; 4], [2; 4], [1; 4], [3; 4]].concat());
    // The array buffer binding of the driver is not touched.
    let array = buffer(&mut gl, GL_ARRAY_BUFFER, &[5u8; 8]);
    gl.buffer_sub_data(GL_PIXEL_PACK_BUFFER, 0, Bytes::Slice(&[4; 4]))
        .expect("sub data");
    assert_eq!(contents(&mut gl, &array, 8), [5; 8]);
    assert_eq!(contents(&mut gl, &pack, 4), [4; 4]);
    gl.delete_buffer(pack).expect("delete");
    assert!(
        gl.read_pixels_into_buffer(0, 0, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, &TIGHT, 0)
            .is_err(),
        "the deleted buffer is not bound"
    );
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// macOS: a pack into a buffer that a vertex array object reads as
/// indices reaches the bounds of the draws (ADR 0179 section 5).
#[cfg(target_os = "macos")]
#[test]
fn a_pack_into_an_index_buffer_reaches_the_bounds_of_draws() {
    use swb_gl_ffi::{Error, GL_ELEMENT_ARRAY_BUFFER, GL_UNSIGNED_SHORT};

    use super::{FRAGMENT, VERTEX, positions, program};

    let mut gl = context();
    let _target = target(&gl, 4, 0);
    let program = program(&gl, VERTEX, FRAGMENT);
    gl.use_program(Some(&program)).expect("use");
    let _positions = positions(&mut gl, 0, &[-1.0, -1.0, 3.0, -1.0, -1.0, 3.0]);
    let indices = buffer(&mut gl, GL_ELEMENT_ARRAY_BUFFER, &[0, 0, 1, 0, 2, 0, 0, 0]);
    let draw = |gl: &GlContext| gl.draw_elements(0, 3, GL_UNSIGNED_SHORT, 0);
    draw(&gl).expect("the indices 0, 1, 2");
    // The pixel (9, 0, 0, 0) over the first index: the index 9.
    fill(&gl, [9, 0, 0, 0]);
    gl.bind_buffer(GL_PIXEL_PACK_BUFFER, Some(&indices))
        .expect("bind");
    gl.read_pixels_into_buffer(0, 0, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, &TIGHT, 0)
        .expect("pack");
    assert_eq!(contents(&mut gl, &indices, 4), [9, 0, 0, 0]);
    assert!(matches!(draw(&gl), Err(Error::OutOfRange)));
    // The same through a copy from a pixel buffer target.
    gl.buffer_sub_data(GL_PIXEL_PACK_BUFFER, 0, Bytes::Slice(&[0, 0]))
        .expect("sub data");
    draw(&gl).expect("the indices 0, 1, 2 again");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR);
}

/// The bytes of a transfer end with the last pixel of the last row: no
/// padding follows it (OpenGL ES 3.0.6 §3.7.2.1). A buffer that ends
/// there gives an upload, and takes a pack, on every driver.
#[test]
fn a_transfer_may_end_with_the_buffer_without_padding() {
    const GL_RGB: u32 = 0x1907;
    const GL_RGB8: u32 = 0x8051;
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    // 3 x 3 pixels of RGB with alignment 4: rows of 12 bytes at a stride
    // of 12; 5 x 3: rows of 15 bytes at a stride of 16, 47 bytes.
    let pattern: Vec<u8> = (0..47u8).map(|i| i * 5).collect();
    let _unpack = buffer(&mut gl, GL_PIXEL_UNPACK_BUFFER, &pattern);
    let texture = gl.create_texture().expect("texture");
    gl.active_texture(0).expect("unit");
    gl.bind_texture(GL_TEXTURE_2D, Some(&texture))
        .expect("bind");
    let padded = PixelLayout {
        alignment: 4,
        ..TIGHT
    };
    gl.tex_image_2d_from(
        GL_TEXTURE_2D,
        0,
        GL_RGB8,
        [5, 3],
        GL_RGB,
        GL_UNSIGNED_BYTE,
        &padded,
        Pixels::Buffer(0),
    )
    .expect("47 bytes");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "the upload");
    gl.framebuffer_texture_2d(
        GL_FRAMEBUFFER,
        GL_COLOR_ATTACHMENT0,
        GL_TEXTURE_2D,
        Some(&texture),
        0,
    )
    .expect("attach");
    // OpenGL ES reads RGBA only: rows of 20 bytes, with alignment 8 at a stride
    // of 24, 68 bytes.
    let padded = PixelLayout {
        alignment: 8,
        ..TIGHT
    };
    let row_of = |row: usize| -> Vec<u8> {
        let from = &pattern[row * 16..row * 16 + 15];
        let pixels = from.chunks(3).map(|p| [p[0], p[1], p[2], 255]);
        pixels.flatten().collect()
    };
    let mut back = vec![0u8; 68];
    gl.read_pixels(
        0,
        0,
        5,
        3,
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        &padded,
        BytesMut::Slice(&mut back),
    )
    .expect("read");
    for row in 0..3 {
        let at = row * 24;
        assert_eq!(back[at..at + 20], row_of(row), "row {row}");
    }
    // The same rows into a pack buffer of 68 bytes.
    let pack = buffer(&mut gl, GL_PIXEL_PACK_BUFFER, &[0xEE; 68]);
    gl.read_pixels_into_buffer(0, 0, 5, 3, GL_RGBA, GL_UNSIGNED_BYTE, &padded, 0)
        .expect("68 bytes");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "the pack");
    let packed = contents(&mut gl, &pack, 68);
    for row in 0..3 {
        let at = row * 24;
        assert_eq!(packed[at..at + 20], row_of(row), "row {row}");
    }
    assert_eq!(packed[20..24], [0xEE; 4], "the padding is not written");
}

/// As the test before, for the images of a 3D upload: the rows of the
/// last image come from behind the images before it.
#[test]
fn a_3d_transfer_may_end_with_the_buffer_without_padding() {
    const GL_RGB: u32 = 0x1907;
    const GL_RGB8: u32 = 0x8051;
    let mut gl = context();
    let _target = target(&gl, 4, 0);
    // 5 x 3 x 2 pixels of RGB with alignment 4: rows of 15 bytes at a
    // stride of 16, images of 48 bytes, 48 + 32 + 15 = 95 bytes.
    let pattern: Vec<u8> = (0..95u8).map(|i| i.wrapping_mul(5)).collect();
    let _unpack = buffer(&mut gl, GL_PIXEL_UNPACK_BUFFER, &pattern);
    let array = gl.create_texture().expect("texture");
    gl.active_texture(0).expect("unit");
    gl.bind_texture(GL_TEXTURE_2D_ARRAY, Some(&array))
        .expect("bind");
    let padded = PixelLayout {
        alignment: 4,
        ..TIGHT
    };
    gl.tex_image_3d_from(
        GL_TEXTURE_2D_ARRAY,
        0,
        GL_RGB8,
        [5, 3, 2],
        GL_RGB,
        GL_UNSIGNED_BYTE,
        &padded,
        Pixels::Buffer(0),
    )
    .expect("95 bytes");
    // A region of 3 x 2 x 2 pixels: rows of 9 bytes at a stride of 12,
    // 24 + 12 + 9 = 45 bytes, the last 45 of the buffer.
    gl.tex_sub_image_3d_from(
        GL_TEXTURE_2D_ARRAY,
        0,
        [1, 1, 0],
        [3, 2, 2],
        GL_RGB,
        GL_UNSIGNED_BYTE,
        &padded,
        Pixels::Buffer(50),
    )
    .expect("45 bytes");
    assert_eq!(gl.get_error().expect("error"), GL_NO_ERROR, "the uploads");
    for layer in 0..2usize {
        gl.framebuffer_texture_layer(
            GL_FRAMEBUFFER,
            GL_COLOR_ATTACHMENT0,
            Some(&array),
            0,
            i32::try_from(layer).expect("small"),
        )
        .expect("attach");
        let mut back = vec![0u8; 60];
        gl.read_pixels(
            0,
            0,
            5,
            3,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            &TIGHT,
            BytesMut::Slice(&mut back),
        )
        .expect("read");
        for row in 0..3usize {
            for column in 0..5usize {
                let inside = (1..3).contains(&row) && (1..4).contains(&column);
                let from = if inside {
                    50 + layer * 24 + (row - 1) * 12 + (column - 1) * 3
                } else {
                    layer * 48 + row * 16 + column * 3
                };
                let at = (row * 5 + column) * 4;
                assert_eq!(
                    back[at..at + 3],
                    pattern[from..from + 3],
                    "layer {layer}, row {row}, column {column}"
                );
            }
        }
    }
}
