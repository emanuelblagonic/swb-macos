//! The texture calls of step 5b2 against a [`Recorder`](super::sink::Recorder):
//! the records of uploads (no data, parts over the transfer area, flipped
//! views), copies cut to the read framebuffer, samplers, and the memory of
//! images and mipmaps. The error codes and their order are compared with
//! Chromium's in `tests/webgl.rs` (probe cases `tex-image-calls`,
//! `tex-image-3d-calls`, `copy-tex-calls`, `sampler-calls`,
//! `sampler-draws`).

#![allow(clippy::unwrap_used, reason = "tests")]

use std::cell::RefCell;

use super::sink::Recorder;
use super::tests::{context, error, own};
use super::uploads::{ImageSpec, Need, PixelSource, Region, SourceInfo};

const TEXTURE_2D: u32 = 0x0DE1;
const RGBA8: i32 = 0x8058;
const RGBA: u32 = 0x1908;
const UNSIGNED_BYTE: u32 = 0x1401;
const UNPACK_FLIP_Y_WEBGL: u32 = 0x9240;
const UNPACK_SKIP_ROWS: u32 = 0x0CF3;

fn records(recorder: &RefCell<Recorder>, from: usize) -> Vec<String> {
    recorder.borrow().commands[from..]
        .iter()
        .map(|(_, text)| text.clone())
        .collect()
}

fn spec(size: [i32; 2]) -> ImageSpec {
    ImageSpec {
        target: TEXTURE_2D,
        level: 0,
        internal: RGBA8,
        size: [size[0], size[1], 1],
        border: 0,
        format: RGBA,
        kind: UNSIGNED_BYTE,
    }
}

/// An image without data is recorded without unpack parameters (the GPU
/// process fills it with zeros); its bytes are charged, a new image of the
/// level gives the old bytes back, and so do a delete and the images of
/// `generateMipmap`.
#[test]
fn images_and_their_memory() {
    let (mut gl, recorder) = context();
    let start = gl.page.bytes();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.pixel_store(UNPACK_SKIP_ROWS, 7);
    let before = recorder.borrow().commands.len();
    gl.tex_image(spec([4, 4]), false, PixelSource::Null);
    assert_eq!(error(&mut gl), 0);
    let record = records(&recorder, before).pop().unwrap();
    assert!(record.starts_with("TexImage"), "{record}");
    assert!(
        record.contains("pixels: None") && record.contains("skip_rows: 0"),
        "{record}"
    );
    assert_eq!(gl.page.bytes() - start, 64);
    gl.generate_mipmap(TEXTURE_2D);
    assert_eq!(gl.page.bytes() - start, 64 + 16 + 4);
    gl.tex_image(spec([2, 2]), false, PixelSource::Null);
    assert_eq!(gl.page.bytes() - start, 16 + 16 + 4);
    gl.delete_texture(own(&gl, t));
    assert_eq!(gl.page.bytes(), start);
}

/// A view of more than 64 MiB goes as an image without data and sub
/// uploads of whole rows, each at most 64 MiB.
#[test]
fn a_large_upload_goes_in_parts() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    let data = vec![3u8; 4096 * 4097 * 4];
    let before = recorder.borrow().commands.len();
    let view = PixelSource::View {
        bytes: &data,
        element: Some("Uint8"),
    };
    gl.tex_image(spec([4096, 4097]), false, view);
    assert_eq!(error(&mut gl), 0);
    let all = records(&recorder, before);
    assert_eq!(all.len(), 3, "{all:#?}");
    assert!(all[0].starts_with("TexImage") && all[0].contains("pixels: None"));
    assert!(all[1].contains("TexSubImage2d") && all[1].contains("size: [4096, 4096]"));
    assert!(all[2].contains("offset: [0, 4096]") && all[2].contains("size: [4096, 1]"));
    // The first part through the transfer area, the last row inline.
    assert_eq!(recorder.borrow().transferred.len(), 4096 * 4096 * 4);
    assert!(all[2].contains("Inline("));
}

/// A flipped view is recorded tightly packed, its last row first.
#[test]
fn a_flipped_view_is_packed_and_flipped() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.pixel_store(UNPACK_FLIP_Y_WEBGL, 1);
    let before = recorder.borrow().commands.len();
    let bytes: Vec<u8> = (0..8).collect();
    let view = PixelSource::View {
        bytes: &bytes,
        element: Some("Uint8"),
    };
    gl.tex_image(spec([1, 2]), false, view);
    assert_eq!(error(&mut gl), 0);
    let record = records(&recorder, before).pop().unwrap();
    assert!(
        record.contains("Inline([4, 5, 6, 7, 0, 1, 2, 3])"),
        "{record}"
    );
    assert!(record.contains("alignment: 1"), "{record}");
}

/// `copyTexImage2D` records an image of zeros and the copy of the part of
/// the rectangle in the drawing buffer (64 x 64); `copyTexSubImage2D` of a
/// rectangle wholly outside records nothing.
#[test]
fn copies_are_cut_to_the_read_framebuffer() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    let before = recorder.borrow().commands.len();
    gl.copy_tex_image_2d(TEXTURE_2D, 0, RGBA, [-2, 62, 4, 4], 0);
    assert_eq!(error(&mut gl), 0);
    let all = records(&recorder, before);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert!(all[0].contains("pixels: None"), "{}", all[0]);
    assert!(
        all[1].contains("offset: [2, 0, 0], x: 0, y: 62, width: 2, height: 2"),
        "{}",
        all[1]
    );
    let region = Region {
        level: 0,
        offset: [0, 0, 0],
        size: [4, 4, 1],
    };
    let before = recorder.borrow().commands.len();
    gl.copy_tex_sub_image(TEXTURE_2D, region, [100, 100], false);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(records(&recorder, before), Vec::<String>::new());
}

/// Samplers: the records, the unit's binding, the delete that unbinds.
#[test]
fn samplers_record_and_unbind() {
    let (mut gl, recorder) = context();
    let before = recorder.borrow().commands.len();
    let s = gl.create_sampler().unwrap();
    gl.bind_sampler(3, own(&gl, s));
    gl.sampler_parameter(own(&gl, s).unwrap(), 0x2801, 9728.0, false);
    gl.sampler_parameter(own(&gl, s).unwrap(), 0x813B, 2.5, true);
    assert_eq!(error(&mut gl), 0);
    gl.active_texture(0x84C0 + 3);
    assert_eq!(
        gl.texture_parameter(0x8919),
        Some(super::context::Param::Object(
            super::context::ObjectKind::Sampler,
            s
        ))
    );
    gl.delete_sampler(own(&gl, s));
    assert_eq!(
        gl.texture_parameter(0x8919),
        Some(super::context::Param::Null)
    );
    let all = records(&recorder, before);
    assert!(all[0].starts_with("CreateSampler"));
    assert!(all[1].contains("BindSampler { unit: 3"));
    assert!(all[2].contains("SamplerParameter {") && all[2].contains("value: 9728"));
    assert!(all[3].contains("SamplerParameterFloat") && all[3].contains("value: 2.5"));
    assert!(all.last().unwrap().starts_with("DeleteSampler"));
    // A unit past the limit.
    gl.bind_sampler(64, None);
    assert_eq!(error(&mut gl), 0x0501);
}

/// An image of the same size again costs nothing, also when the page has
/// no bytes left; a larger one fails, a smaller one gives bytes back.
#[test]
fn a_new_image_charges_only_the_difference() {
    let (mut gl, _) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_image(spec([16, 16]), false, PixelSource::Null);
    assert_eq!(error(&mut gl), 0);
    let all = gl.page.available();
    assert!(gl.page.charge(&gl.shared, all, all));
    assert_eq!(gl.page.available(), 0);
    let start = gl.page.bytes();
    gl.tex_image(spec([16, 16]), false, PixelSource::Null);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.page.bytes(), start);
    gl.tex_image(spec([17, 16]), false, PixelSource::Null);
    assert_eq!(error(&mut gl), 0x0505);
    assert_eq!(gl.page.bytes(), start);
    gl.tex_image(spec([8, 8]), false, PixelSource::Null);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.page.bytes(), start - (1024 - 256));
}

/// `generateMipmap` charges the whole chain first: when it does not fit,
/// `OUT_OF_MEMORY` and no level is kept.
#[test]
fn generate_mipmap_is_all_or_nothing() {
    let (mut gl, recorder) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_image(spec([64, 64]), false, PixelSource::Null);
    // The chain needs 32 x 32 x 4 bytes and more; leave room for the first
    // levels only.
    let all = gl.page.available() - 4096 - 100;
    assert!(gl.page.charge(&gl.shared, all, all));
    let start = gl.page.bytes();
    let before = recorder.borrow().commands.len();
    gl.generate_mipmap(TEXTURE_2D);
    assert_eq!(error(&mut gl), 0x0505);
    assert_eq!(gl.page.bytes(), start);
    assert_eq!(records(&recorder, before).len(), 0);
    let texture = &gl.shadow.textures.textures[&t];
    assert!(texture.image(0, 1).is_none() && texture.image(0, 2).is_none());
    assert_eq!(texture.bytes, 64 * 64 * 4);
    // With room it works.
    gl.page.refund(&gl.shared, all, all);
    gl.generate_mipmap(TEXTURE_2D);
    assert_eq!(error(&mut gl), 0);
    assert!(gl.shadow.textures.textures[&t].image(0, 6).is_some());
}

/// An upload asks for the part of its source that it needs, before any of
/// the source is copied: 4 bytes of a view of 256 MiB, the one pixel of a
/// canvas of 5000 x 5000 (over 2^24 pixels), the rows of the flipped
/// image.
#[test]
fn an_upload_takes_only_its_region_of_the_source() {
    let (mut gl, _) = context();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(TEXTURE_2D, own(&gl, t));
    gl.tex_image(spec([4, 4]), false, PixelSource::Null);
    let region = Region {
        level: 0,
        offset: [0, 0, 0],
        size: [1, 1, 1],
    };
    let view = SourceInfo::View {
        available: 256 << 20,
        element: Some("Uint8"),
    };
    let need = gl.tex_sub_image_need((TEXTURE_2D, region), (RGBA, UNSIGNED_BYTE), false, view);
    assert_eq!(need, Some(Need::Bytes(4)));
    // A view that is too short is still `INVALID_OPERATION`.
    let short = SourceInfo::View {
        available: 3,
        element: Some("Uint8"),
    };
    let need = gl.tex_sub_image_need((TEXTURE_2D, region), (RGBA, UNSIGNED_BYTE), false, short);
    assert_eq!((need, error(&mut gl)), (None, 0x0502));
    let canvas = SourceInfo::Image {
        width: 5000,
        height: 5000,
    };
    let need = gl.tex_sub_image_need((TEXTURE_2D, region), (RGBA, UNSIGNED_BYTE), false, canvas);
    assert_eq!(need, Some(Need::Window([0, 0, 1, 1])));
    // The image of the size of the canvas: its whole window, no error.
    let big = spec([5000, 5000]);
    assert_eq!(
        gl.tex_image_need(big, false, canvas),
        Some(Need::Window([0, 0, 5000, 5000]))
    );
    assert_eq!(error(&mut gl), 0);
    // With skips the window is the region.
    gl.pixel_store(0x0CF4, 7); // UNPACK_SKIP_PIXELS
    gl.pixel_store(UNPACK_SKIP_ROWS, 9);
    let two = Region {
        size: [2, 3, 1],
        ..region
    };
    gl.tex_image(spec([4, 4]), false, PixelSource::Null);
    let need = gl.tex_sub_image_need((TEXTURE_2D, two), (RGBA, UNSIGNED_BYTE), false, canvas);
    assert_eq!(need, Some(Need::Window([7, 9, 9, 12])));
}
