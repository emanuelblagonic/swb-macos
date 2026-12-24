//! Pixel buffer objects against a [`Recorder`](super::sink::Recorder)
//! (ADR 0181 section 3): the bindings, the checks of the transfers that
//! go through a buffer and the records that they send. The error codes
//! and their order are compared with Chromium's in
//! `tests/webgl_chrome_mac.rs` (probe case `pbo`).

#![allow(clippy::unwrap_used, reason = "tests")]

use std::cell::RefCell;

use super::compressed::{CompressedImage, CompressedRegion, CompressedSource};
use super::context::{BufferInput, Context, ObjectKind, Param};
use super::reads::ReadDestination;
use super::sink::Recorder;
use super::tests::{context, error, own};
use super::uploads::{ImageSpec, PixelSource, Region};

const TEXTURE_2D: u32 = 0x0DE1;
const TEXTURE_3D: u32 = 0x806F;
const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
const PACK_BINDING: u32 = 0x88ED;
const UNPACK_BINDING: u32 = 0x88EF;
const STATIC_DRAW: u32 = 0x88E4;
const RGB: u32 = 0x1907;
const RGBA: u32 = 0x1908;
const RGBA8: u32 = 0x8058;
const RGB565: u32 = 0x8D62;
const UNSIGNED_BYTE: u32 = 0x1401;
const UNSIGNED_SHORT_5_6_5: u32 = 0x8363;
const DXT1: u32 = 0x83F0;
const INVALID_ENUM: u32 = 0x0500;
const INVALID_VALUE: u32 = 0x0501;
const INVALID_OPERATION: u32 = 0x0502;

/// A new buffer of `size` bytes, bound to `target`.
fn buffer(gl: &mut Context, target: u32, size: i64) -> u32 {
    let b = gl.create_buffer().unwrap();
    gl.bind_buffer(target, own(gl, b));
    gl.buffer_data(target, BufferInput::Size(size), STATIC_DRAW);
    assert_eq!(error(gl), 0);
    b
}

fn count(recorder: &RefCell<Recorder>) -> usize {
    recorder.borrow().commands.len()
}

fn last(recorder: &RefCell<Recorder>) -> String {
    recorder.borrow().commands.last().unwrap().1.clone()
}

fn spec(internal: u32, size: [i32; 2], format: u32, kind: u32) -> ImageSpec {
    ImageSpec {
        target: TEXTURE_2D,
        level: 0,
        internal: internal as i32,
        size: [size[0], size[1], 1],
        border: 0,
        format,
        kind,
    }
}

#[test]
fn the_pixel_buffer_targets_take_other_buffers() {
    let (mut gl, recorder) = context();
    assert!(matches!(gl.parameter(PACK_BINDING), Param::Null));
    assert!(matches!(gl.parameter(UNPACK_BINDING), Param::Null));
    let b = buffer(&mut gl, PIXEL_PACK_BUFFER, 16);
    assert!(last(&recorder).contains("target: PixelPack"));
    gl.bind_buffer(PIXEL_UNPACK_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).contains("target: PixelUnpack"));
    let bound = Param::Object(ObjectKind::Buffer, b);
    assert_eq!(gl.parameter(PACK_BINDING), bound);
    assert_eq!(gl.parameter(UNPACK_BINDING), bound);
    // An element array buffer binds to neither, and a buffer that was at
    // a pixel buffer target is no element array buffer.
    let e = gl.create_buffer().unwrap();
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, e));
    for target in [PIXEL_PACK_BUFFER, PIXEL_UNPACK_BUFFER] {
        gl.bind_buffer(target, own(&gl, e));
        assert_eq!(error(&mut gl), INVALID_OPERATION);
    }
    gl.bind_buffer(ELEMENT_ARRAY_BUFFER, own(&gl, b));
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.delete_buffer(own(&gl, b));
    assert!(matches!(gl.parameter(PACK_BINDING), Param::Null));
    assert!(matches!(gl.parameter(UNPACK_BINDING), Param::Null));
    assert_eq!(error(&mut gl), 0);
}

#[test]
fn a_pack_is_checked_against_its_buffer() {
    let (mut gl, recorder) = context();
    let read = |gl: &mut Context, rect: [i32; 4], format, offset| {
        gl.read_pixels_to_buffer(rect, format, UNSIGNED_BYTE, offset);
        error(gl)
    };
    // The offset before the buffer (Chromium, measured).
    assert_eq!(read(&mut gl, [0, 0, 1, 1], RGBA, 0), INVALID_OPERATION);
    assert_eq!(read(&mut gl, [0, 0, 1, 1], RGBA, -1), INVALID_VALUE);
    buffer(&mut gl, PIXEL_PACK_BUFFER, 64);
    let before = count(&recorder);
    for (rect, format, offset, code) in [
        ([0, 0, 1, 1], RGBA, -1, INVALID_VALUE),
        ([0, 0, 1, 1], 0, 0, INVALID_ENUM),
        // Formats of uploads only: no read buffer has them.
        ([0, 0, 1, 1], 0x1909, 0, INVALID_ENUM),
        ([0, 0, 1, 1], 0x84F9, 0, INVALID_ENUM),
        // `ALPHA` is a format of reads, but not of this read buffer.
        ([0, 0, 1, 1], 0x1906, 0, INVALID_OPERATION),
        ([0, 0, -1, 1], RGBA, 0, INVALID_VALUE),
        ([0, 0, 1, 1], RGB, 0, INVALID_OPERATION),
        ([0, 0, 4, 4], RGBA, 1, INVALID_OPERATION),
        ([0, 0, 1, 1], RGBA, 61, INVALID_OPERATION),
        ([0, 0, 0, 0], RGBA, 65, INVALID_OPERATION),
        // Nothing to write: no pixels, and no pixel inside.
        ([0, 0, 0, 0], RGBA, 64, 0),
        ([100, 100, 2, 2], RGBA, 0, 0),
    ] {
        assert_eq!(
            read(&mut gl, rect, format, offset),
            code,
            "{rect:?} {offset}"
        );
    }
    // The form with a view while the buffer is bound.
    let view = ReadDestination::View {
        element: Some("Uint8"),
        len: 64,
    };
    assert!(
        gl.read_pixels([0, 0, 1, 1], RGBA, UNSIGNED_BYTE, view)
            .is_none()
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    assert_eq!(count(&recorder), before, "no record of a refused pack");

    assert_eq!(read(&mut gl, [0, 0, 4, 4], RGBA, 0), 0);
    let record = last(&recorder);
    assert!(record.starts_with("Ext(PackPixels { x: 0, y: 0, width: 4, height: 4"));
    assert!(record.contains("row_length: 4, image_height: 0, skip_pixels: 0, skip_rows: 0"));
    assert!(record.ends_with("offset: 0 })"), "{record}");
    // A rectangle that is partly outside the 64 x 64 canvas: the part
    // inside, at its place in the whole transfer.
    assert_eq!(read(&mut gl, [-1, 62, 4, 4], RGBA, 0), 0);
    let record = last(&recorder);
    assert!(record.starts_with("Ext(PackPixels { x: 0, y: 62, width: 3, height: 2"));
    assert!(record.contains("row_length: 4, image_height: 0, skip_pixels: 1, skip_rows: 0"));
    // The pack parameters: rows of 16 bytes, 44 bytes for 2 x 2.
    for (pname, value) in [(0x0D02, 3), (0x0D03, 1), (0x0D04, 1), (0x0D05, 8)] {
        gl.pixel_store(pname, value);
    }
    assert_eq!(read(&mut gl, [0, 0, 2, 2], RGBA, 21), INVALID_OPERATION);
    assert_eq!(read(&mut gl, [0, 0, 2, 2], RGBA, 20), 0);
    let record = last(&recorder);
    assert!(record.contains("alignment: 8, row_length: 3, image_height: 0, skip_pixels: 1"));
    assert!(record.ends_with("skip_rows: 1, skip_images: 0 }, offset: 20 })"));
}

#[test]
fn uploads_from_the_unpack_buffer_are_checked() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    let rgba = |size| spec(RGBA, size, RGBA, UNSIGNED_BYTE);
    let image = |gl: &mut Context, spec, offset| {
        gl.tex_image_from_buffer(spec, false, offset);
        error(gl)
    };
    assert_eq!(
        image(&mut gl, rgba([2, 2]), 0),
        INVALID_OPERATION,
        "no buffer"
    );
    let mut bad_target = rgba([2, 2]);
    bad_target.target = 0;
    assert_eq!(image(&mut gl, bad_target, 0), INVALID_ENUM);
    buffer(&mut gl, PIXEL_UNPACK_BUFFER, 64);
    let start = gl.page.bytes();
    let before = count(&recorder);
    let short = spec(RGB565, [2, 2], RGB, UNSIGNED_SHORT_5_6_5);
    for (spec, offset, code) in [
        (rgba([2, 2]), 49, INVALID_OPERATION),
        (rgba([4, 4]), 1, INVALID_OPERATION),
        (rgba([2, 2]), -1, INVALID_VALUE),
        (spec(RGBA, [2, 2], RGB, UNSIGNED_BYTE), -1, INVALID_VALUE),
        (spec(RGBA, [2, 2], RGB, UNSIGNED_BYTE), 0, INVALID_OPERATION),
        (rgba([0, 0]), 65, INVALID_OPERATION),
        (short, 1, INVALID_OPERATION),
    ] {
        assert_eq!(image(&mut gl, spec, offset), code, "{spec:?} {offset}");
    }
    // The other forms while the buffer is bound, before their own checks.
    let bytes = [0u8; 16];
    let view = PixelSource::View {
        bytes: &bytes,
        element: Some("Uint8"),
    };
    gl.tex_image(bad_target, false, view.clone());
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.tex_image(rgba([2, 2]), false, PixelSource::Null);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // The flags that do not work on the bytes of a buffer.
    for pname in [0x9240, 0x9241] {
        gl.pixel_store(pname, 1);
        assert_eq!(image(&mut gl, rgba([2, 2]), 0), INVALID_OPERATION);
        gl.pixel_store(pname, 0);
    }
    // The two flags are the browser's own state: they send no record.
    assert_eq!(count(&recorder), before, "no record of a refused upload");
    assert_eq!(gl.page.bytes(), start);

    assert_eq!(image(&mut gl, rgba([4, 4]), 0), 0);
    assert_eq!(gl.page.bytes() - start, 64, "the image is charged");
    let record = last(&recorder);
    assert!(record.starts_with("Ext(UnpackImage { target: Texture2d, level: 0"));
    assert!(record.ends_with("source: 0 })"), "{record}");
    assert_eq!(image(&mut gl, short, 2), 0);
    assert_eq!(image(&mut gl, rgba([0, 0]), 64), 0);
    assert_eq!(image(&mut gl, rgba([4, 4]), 0), 0);
    // Regions of the 4 x 4 image.
    let region = |offset: [i32; 2], size: [i32; 2]| Region {
        level: 0,
        offset: [offset[0], offset[1], 0],
        size: [size[0], size[1], 1],
    };
    let sub = |gl: &mut Context, region, format, offset| {
        gl.tex_sub_image_from_buffer(TEXTURE_2D, region, (format, UNSIGNED_BYTE), false, offset);
        error(gl)
    };
    assert_eq!(sub(&mut gl, region([1, 1], [2, 2]), RGBA, 48), 0);
    let record = last(&recorder);
    assert!(record.starts_with(
        "Ext(UnpackSubImage { target: Texture2d, level: 0, offset: [1, 1, 0], size: [2, 2, 1]"
    ));
    assert!(record.ends_with("source: 48 })"));
    assert_eq!(
        sub(&mut gl, region([1, 1], [2, 2]), RGBA, 49),
        INVALID_OPERATION
    );
    assert_eq!(sub(&mut gl, region([1, 1], [4, 4]), RGBA, 0), INVALID_VALUE);
    assert_eq!(
        sub(&mut gl, region([1, 1], [4, 4]), RGBA, -1),
        INVALID_VALUE
    );
    assert_eq!(
        sub(&mut gl, region([0, 0], [2, 2]), RGB, 0),
        INVALID_OPERATION
    );
    gl.tex_sub_image(
        TEXTURE_2D,
        region([0, 0], [2, 2]),
        (RGBA, UNSIGNED_BYTE),
        false,
        view,
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    // Without the buffer the form with an offset has no source.
    gl.bind_buffer(PIXEL_UNPACK_BUFFER, None);
    assert_eq!(
        sub(&mut gl, region([0, 0], [1, 1]), RGBA, 0),
        INVALID_OPERATION
    );
}

/// The unpack parameters of a 3D upload count for the range in the
/// buffer.
#[test]
fn a_3d_upload_from_the_unpack_buffer_counts_the_skipped_images() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_3D, own(&gl, t));
    buffer(&mut gl, PIXEL_UNPACK_BUFFER, 64);
    let spec = ImageSpec {
        target: TEXTURE_3D,
        level: 0,
        internal: RGBA8 as i32,
        size: [2, 2, 2],
        border: 0,
        format: RGBA,
        kind: UNSIGNED_BYTE,
    };
    let image = |gl: &mut Context, offset| {
        gl.tex_image_from_buffer(spec, true, offset);
        error(gl)
    };
    assert_eq!(image(&mut gl, 32), 0);
    assert_eq!(image(&mut gl, 33), INVALID_OPERATION);
    // UNPACK_IMAGE_HEIGHT 3 and UNPACK_SKIP_IMAGES 1: 64 bytes.
    gl.pixel_store(0x806E, 3);
    gl.pixel_store(0x806D, 1);
    assert_eq!(image(&mut gl, 8), INVALID_OPERATION);
    assert_eq!(image(&mut gl, 0), 0);
    let record = last(&recorder);
    assert!(record.starts_with("Ext(UnpackImage { target: Texture3d"));
    assert!(record.contains("image_height: 3, skip_pixels: 0, skip_rows: 0, skip_images: 1"));
    let region = Region {
        level: 0,
        offset: [0, 0, 1],
        size: [2, 2, 1],
    };
    gl.pixel_store(0x806D, 0);
    gl.tex_sub_image_from_buffer(TEXTURE_3D, region, (RGBA, UNSIGNED_BYTE), true, 48);
    assert_eq!(error(&mut gl), 0);
    assert!(last(&recorder).starts_with("Ext(UnpackSubImage { target: Texture3d"));
    gl.tex_sub_image_from_buffer(TEXTURE_3D, region, (RGBA, UNSIGNED_BYTE), true, 49);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

#[test]
fn compressed_data_from_the_unpack_buffer_is_checked() {
    let (mut gl, recorder) = context();
    assert!(
        gl.enable_extension("WEBGL_compressed_texture_s3tc")
            .is_some()
    );
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    let image = |size: i32| CompressedImage {
        target: TEXTURE_2D,
        level: 0,
        format: DXT1,
        size: [size, size, 1],
        border: 0,
    };
    let from = |image_size, offset| CompressedSource::Buffer { image_size, offset };
    // The form against the binding comes before the target.
    let mut bad_target = image(4);
    bad_target.target = 0;
    assert!(
        gl.compressed_tex_image(bad_target, false, from(8, 0))
            .is_none()
    );
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    buffer(&mut gl, PIXEL_UNPACK_BUFFER, 40);
    assert!(
        gl.compressed_tex_image(bad_target, false, from(8, 0))
            .is_none()
    );
    assert_eq!(error(&mut gl), INVALID_ENUM);
    let view = CompressedSource::View(8);
    assert!(gl.compressed_tex_image(image(4), false, view).is_none());
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    for (size, source, code) in [
        (4, from(7, 0), INVALID_VALUE),
        (4, from(-8, 0), INVALID_VALUE),
        (4, from(7, 33), INVALID_VALUE),
        (4, from(8, 33), INVALID_OPERATION),
        (4, from(8, -1), INVALID_OPERATION),
        (8, from(32, 9), INVALID_OPERATION),
    ] {
        assert!(
            gl.compressed_tex_image(image(size), false, source)
                .is_none()
        );
        assert_eq!(error(&mut gl), code, "{source:?}");
    }
    let start = gl.page.bytes();
    let upload = gl
        .compressed_tex_image(image(8), false, from(32, 8))
        .unwrap();
    gl.compressed_upload(upload, &[0; 32]);
    assert_eq!(gl.page.bytes(), start, "not as the bytes of a view");
    gl.compressed_upload_from_buffer(upload);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.page.bytes() - start, 32);
    let record = last(&recorder);
    assert!(record.starts_with("Ext(UnpackCompressedImage { target: Texture2d, level: 0"));
    assert!(
        record.ends_with("size: [8, 8, 1], source: 8 })"),
        "{record}"
    );
    let region = |size: i32, format| CompressedRegion {
        target: TEXTURE_2D,
        level: 0,
        offset: [4, 0, 0],
        size: [size, size, 1],
        format,
    };
    let upload = gl
        .compressed_tex_sub_image(region(4, DXT1), false, from(8, 32))
        .unwrap();
    gl.compressed_upload_from_buffer(upload);
    let record = last(&recorder);
    assert!(record.starts_with(
        "Ext(UnpackCompressedSubImage { target: Texture2d, level: 0, offset: [4, 0, 0]"
    ));
    assert!(record.ends_with("source: 32 })"), "{record}");
    for (source, code) in [
        (from(8, 33), INVALID_OPERATION),
        (from(8, -1), INVALID_OPERATION),
        (from(7, -1), INVALID_VALUE),
        (view, INVALID_OPERATION),
    ] {
        assert!(
            gl.compressed_tex_sub_image(region(4, DXT1), false, source)
                .is_none()
        );
        assert_eq!(error(&mut gl), code, "{source:?}");
    }
}

/// WebGL 2 "Pixel store parameter constraints" for the transfers through
/// a buffer (Chromium, measured: probe case `pbo-2`): the skipped pixels
/// and the width are within the row length, which is the width when the
/// parameter is 0.
#[test]
fn the_pixel_store_constraints_hold_for_buffer_transfers() {
    const PACK_ROW_LENGTH: u32 = 0x0D02;
    const PACK_SKIP_PIXELS: u32 = 0x0D04;
    const PACK_SKIP_ROWS: u32 = 0x0D03;
    const UNPACK_ROW_LENGTH: u32 = 0x0CF2;
    const UNPACK_SKIP_PIXELS: u32 = 0x0CF4;
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    buffer(&mut gl, PIXEL_UNPACK_BUFFER, 4096);
    buffer(&mut gl, PIXEL_PACK_BUFFER, 4096);
    let before = count(&recorder);
    // (row length, skipped pixels, skipped rows, the error of a 4 x 4
    // transfer, the error of a read of no pixel)
    for (row_length, skip_pixels, skip_rows, code, empty) in [
        (0, 0, 0, 0, 0),
        (4, 0, 0, 0, 0),
        (3, 0, 0, INVALID_OPERATION, 0),
        (5, 2, 0, INVALID_OPERATION, 0),
        (6, 2, 0, 0, 0),
        (0, 2, 3, INVALID_OPERATION, INVALID_OPERATION),
        (0, 0, 3, 0, 0),
    ] {
        let case = format!("{row_length} {skip_pixels} {skip_rows}");
        for (pname, value) in [
            (UNPACK_ROW_LENGTH, row_length),
            (UNPACK_SKIP_PIXELS, skip_pixels),
            (PACK_ROW_LENGTH, row_length),
            (PACK_SKIP_PIXELS, skip_pixels),
            (PACK_SKIP_ROWS, skip_rows),
        ] {
            gl.pixel_store(pname, value);
        }
        assert_eq!(error(&mut gl), 0);
        let sent = count(&recorder);
        gl.tex_image_from_buffer(spec(RGBA, [4, 4], RGBA, UNSIGNED_BYTE), false, 0);
        assert_eq!(error(&mut gl), code, "upload {case}");
        gl.read_pixels_to_buffer([0, 0, 4, 4], RGBA, UNSIGNED_BYTE, 0);
        assert_eq!(error(&mut gl), code, "pack {case}");
        gl.read_pixels_to_buffer([0, 0, 0, 0], RGBA, UNSIGNED_BYTE, 0);
        assert_eq!(error(&mut gl), empty, "empty pack {case}");
        if code != 0 {
            assert_eq!(count(&recorder), sent, "no record of a refused transfer");
        }
    }
    assert!(count(&recorder) > before);
}
