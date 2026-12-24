//! The rest of WebGL in the engine with a real GPU process (ADR 0183),
//! against the answers of Chrome 159 on macOS
//! (`tests/data/webgl-complete-chrome-mac.json`, the probe cases of
//! `tools/probes/webgl-complete.json`):
//!
//! - the extensions of a WebGL 1 context (`webgl1-extension-list`,
//!   `webgl1-float`, `webgl1-float-pixels`, `webgl1-ext-misc`): one list
//!   in Chrome's order, the objects with Chrome's class names, the
//!   floating-point textures with their stored values (above 1, below 0),
//!   what each extension turns on; the members of the extension objects
//!   on a lost and on a restored context (`webgl1-lost-extensions`);
//! - `IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` by the state of the
//!   read framebuffer, and the component type of an attachment
//!   (`read-format-parameters`);
//! - `texSubImage2D` from a canvas and from other sources with another
//!   format or type than the image's (`tex-sub-image-sources`);
//! - the unpack flags with views of the packed 16-bit types and of floats
//!   (`unpack-16bit`);
//! - cube maps as framebuffer attachments and the feedback loop check
//!   with textures that are not complete (`fbo-rules`); the levels of a
//!   texture that a framebuffer can use, and `generateMipmap` of a base
//!   level without pixels (`mip-level-ranges`);
//! - a WebGL canvas drawn into a 2D canvas (`premultiplied-canvas`);
//! - WebGL on an `OffscreenCanvas` in a window (`offscreen-webgl-basics`,
//!   `-reads`, `-sources`, `-loss`, `-limit`): the context and its
//!   canvas, the size, the reads of the drawing buffer,
//!   `transferToImageBitmap`, the context events, the context limit;
//! - an `ImageBitmap` in a message (`bitmap-messages`): clone and transfer
//!   in `structuredClone()`, a window, a `MessagePort` and a worker;
//! - `transferControlToOffscreen()` and an `OffscreenCanvas` in a message
//!   (`offscreen-transfer`): the placeholder element, its frames and its
//!   size, the detached canvas, the errors;
//! - a 2D canvas in a dedicated worker (`offscreen-worker-2d`): the
//!   transfer, `requestAnimationFrame`, the frames of the placeholder;
//! - WebGL in a dedicated worker (`offscreen-worker-webgl`): the
//!   interfaces, a context on a transferred canvas and its frames, the
//!   drawing buffer after a frame, the context events, the reads, the
//!   context limit of a worker (`webgl_workers.rs` has what does not
//!   depend on the driver).
//!
//! The cases run on macOS only: the lists and the formats follow the
//! driver. The GPU process is the `swb` binary next to the test binary's
//! directory, as in `webgl.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
#![cfg(target_os = "macos")]

mod common;

use std::collections::HashMap;

use serde_json::Value;

use common::on_page_thread;
use common::probe_rows::load_cases;
use common::webgl_cases::{self, host, open};

/// The probe file of the cases.
const PROBE: &str = "tools/probes/webgl-complete.json";

/// Chrome's answers on macOS.
const ANSWERS: &str = include_str!("data/webgl-complete-chrome-mac.json");

const COPY: &str = "`copyTexImage2D` and `copyTexSubImage2D` between a floating-point image and a normalized one: swb has the rule of OpenGL ES 3.0.6 §3.8.5 for both versions (`INVALID_OPERATION`), Chrome copies";

const BPTC: &str = "neither Apple renderer has the BPTC formats";

const TABLE: &str = "a WebGL 2 image of an unsized format takes the pairs of OpenGL ES 3.0.6 Table 3.3, as Chromium 148 on Linux does (probe case `tex-image-calls`); Chrome 159 on macOS takes only the pairs of the effective format";

const ABOVE_ALPHA: &str = "a premultiplied drawing buffer whose color is above its alpha: swb cuts the color to the alpha when it reads the buffer (Chrome adds it)";

const EMPTY_RANGE: &str = "`TEXTURE_MAX_LEVEL` below `TEXTURE_BASE_LEVEL`: no level is in the range (OpenGL ES 3.0.6 §4.4.4.1; the Khronos page `immutable-tex-render-feedback` expects this); Chrome takes the base level";

const BASE_MIPMAP: &str = "`generateMipmap` of a texture whose base level is above 0 and whose lower levels have no image: Apple's driver leaves the texture incomplete (roadmap backlog, WebGL)";

const TRANSFERRED: &str = "`drawImage` of an `OffscreenCanvas` in the task of its `transferToImageBitmap()`: the canvas has its new, cleared drawing buffer (HTML; `readPixels` gives the same in both); Chrome still draws the image that it gave away";

const FRAME_MICROTASKS: &str = "the animation frame callbacks of a worker: swb has a microtask checkpoint after each callback, as in a window (HTML \"run the animation frame callbacks\" invokes each callback); Chrome runs the microtasks of a worker after all callbacks of the frame";

/// `FRAMEBUFFER_INCOMPLETE_ATTACHMENT`.
const INCOMPLETE: &str = "36054";

/// Where swb departs from Chrome: (case, row, path of the value, swb's
/// value, reason).
const DEPARTURES: &[(&str, usize, &str, &str, &str)] = &[
    ("webgl1-float", 0, "[62][1][1]", "1282", COPY),
    ("webgl1-float", 0, "[63][1][1]", "1282", COPY),
    ("webgl1-float", 0, "[64][1][1]", "1282", COPY),
    ("webgl1-float", 0, "[65][1][1]", "1282", COPY),
    ("webgl1-float", 1, "[43][1][1]", "1282", COPY),
    ("webgl1-ext-misc", 0, "[53][1]", "null", BPTC),
    (
        "webgl1-ext-misc",
        0,
        "[54][1]",
        "[33776,33777,33778,33779,35916,35917,35918,35919,36283,36284,36285,36286]",
        BPTC,
    ),
    (
        "tex-sub-image-sources",
        3,
        "[22][1]",
        "[0,[255,136,0,136]]",
        TABLE,
    ),
    (
        "tex-sub-image-sources",
        3,
        "[23][1]",
        "[0,[255,132,0,255]]",
        TABLE,
    ),
    (
        "tex-sub-image-sources",
        3,
        "[27][1]",
        "[0,[255,130,0,255]]",
        TABLE,
    ),
    ("tex-sub-image-sources", 5, "[1][1]", WHITE, TABLE),
    ("tex-sub-image-sources", 5, "[2][1]", WHITE, TABLE),
    ("tex-sub-image-sources", 5, "[6][1]", WHITE, TABLE),
    ("tex-sub-image-sources", 5, "[8][1]", WHITE, TABLE),
    ("tex-sub-image-sources", 5, "[11][1]", WHITE, TABLE),
    ("mip-level-ranges", 0, "[5][1][1]", INCOMPLETE, EMPTY_RANGE),
    ("mip-level-ranges", 0, "[7][1][2]", INCOMPLETE, EMPTY_RANGE),
    ("mip-level-ranges", 0, "[15][1][1]", INCOMPLETE, EMPTY_RANGE),
    ("mip-level-ranges", 0, "[32][1][0]", "0", BASE_MIPMAP),
    ("mip-level-ranges", 0, "[33][1][0]", "0", BASE_MIPMAP),
    (
        "premultiplied-canvas",
        0,
        "[5][6]",
        "[128,128,127,255]",
        ABOVE_ALPHA,
    ),
    (
        "premultiplied-canvas",
        0,
        "[6][6]",
        "[0,0,255,255]",
        ABOVE_ALPHA,
    ),
    (
        "premultiplied-canvas",
        0,
        "[9][6]",
        "[26,26,255,255]",
        ABOVE_ALPHA,
    ),
    (
        "premultiplied-canvas",
        0,
        "[15][6]",
        "[128,128,127,255]",
        ABOVE_ALPHA,
    ),
    (
        "premultiplied-canvas",
        0,
        "[16][6]",
        "[0,0,255,255]",
        ABOVE_ALPHA,
    ),
    (
        "premultiplied-canvas",
        0,
        "[19][6]",
        "[26,26,255,255]",
        ABOVE_ALPHA,
    ),
    ("offscreen-webgl-reads", 0, "[8][1][1]", CLEAR, TRANSFERRED),
    ("offscreen-webgl-reads", 1, "[8][1][1]", CLEAR, TRANSFERRED),
    ("offscreen-webgl-reads", 2, "[8][1][1]", CLEAR, TRANSFERRED),
    ("offscreen-webgl-reads", 3, "[8][1][1]", CLEAR, TRANSFERRED),
    ("offscreen-webgl-reads", 4, "[8][1][1]", BLACK, TRANSFERRED),
    ("offscreen-webgl-reads", 5, "[8][1][1]", BLACK, TRANSFERRED),
    ("offscreen-webgl-reads", 6, "[8][1][1]", CLEAR, TRANSFERRED),
    ("offscreen-webgl-reads", 7, "[8][1][1]", CLEAR, TRANSFERRED),
    (
        "offscreen-worker-2d",
        0,
        "[9][1][0]",
        r#"["one","micro","two","next"]"#,
        FRAME_MICROTASKS,
    ),
];

/// A transparent pixel, and the pixel of a cleared buffer without alpha.
const CLEAR: &str = "[0,0,0,0]";
const BLACK: &str = "[0,0,0,255]";

/// A sub-image of white pixels without an error.
const WHITE: &str = "[0,[255,255,255,255]]";

/// The probe cases with Chrome's answers, by name.
fn cases() -> HashMap<String, (&'static Value, &'static Value)> {
    load_cases(PROBE, ANSWERS)
        .into_iter()
        .map(|(case, answer)| (case["name"].as_str().unwrap().to_owned(), (case, answer)))
        .collect()
}

/// Runs the rows of the case `name` and compares them with Chrome's
/// answers but for the departures.
fn run_case(name: &str) -> Vec<String> {
    let cases = cases();
    let (case, chrome) = cases[name];
    webgl_cases::run_case(case, chrome, &[], 0, &|row, _| {
        DEPARTURES
            .iter()
            .filter(|d| d.0 == name && d.1 == row)
            .map(|d| (d.2.to_owned(), d.3.to_owned()))
            .collect()
    })
}

fn check(name: &'static str) {
    on_page_thread(move || {
        let failures = run_case(name);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// The extensions of Chrome's WebGL 1 context on this Mac that swb does
/// not have (ADR 0183 section 1), besides those of `NOT_IN_SWB` of
/// `webgl_chrome_mac.rs` that a WebGL 1 context has too.
const NOT_IN_WEBGL1: [&str; 12] = [
    "EXT_clip_control",
    "EXT_disjoint_timer_query",
    "EXT_polygon_offset_clamp",
    "EXT_texture_compression_bptc",
    "EXT_texture_mirror_clamp_to_edge",
    "WEBGL_blend_func_extended",
    "WEBGL_compressed_texture_astc",
    "WEBGL_compressed_texture_etc",
    "WEBGL_compressed_texture_etc1",
    "WEBGL_compressed_texture_pvrtc",
    "WEBGL_multi_draw",
    "WEBGL_polygon_mode",
];

/// Probe case `webgl1-extension-list`: `getSupportedExtensions` of both
/// versions is Chrome's list without the names that swb does not have, in
/// Chrome's order; each object that swb has is Chrome's (its class string,
/// its constants and members, the same object for each call).
#[test]
fn one_list_of_extensions_in_chromes_order() {
    on_page_thread(|| {
        let cases = cases();
        let (case, chrome) = cases["webgl1-extension-list"];
        let host = host();
        let mut page = open(case, &[], &host);
        let js = case["measure"][0]["js"].as_str().unwrap();
        let swb = common::media_probe::evaluate(&mut page, js);
        let chrome = &chrome["results"][0]["value"];
        let names = |value: &Value, key: &str| -> Vec<String> {
            let list = value[key].as_array().unwrap();
            list.iter()
                .map(|n| n.as_str().unwrap().to_owned())
                .collect()
        };
        let all = names(chrome, "webgl");
        assert_eq!(all.len(), 39);
        let ours: Vec<String> = all
            .into_iter()
            .filter(|name| !NOT_IN_WEBGL1.contains(&name.as_str()))
            .collect();
        assert_eq!(names(&swb, "webgl"), ours);
        // The order of a WebGL 2 context is Chrome's too.
        let all = names(chrome, "webgl2");
        let ours = names(&swb, "webgl2");
        assert_eq!(ours.len(), 14);
        let kept: Vec<String> = all.into_iter().filter(|n| ours.contains(n)).collect();
        assert_eq!(ours, kept);
        for key in ["webgl_objects", "webgl2_objects"] {
            let objects = swb[key].as_array().unwrap();
            assert_eq!(
                objects.len(),
                names(&swb, key.trim_end_matches("_objects")).len()
            );
            for object in objects {
                let chromes = chrome[key].as_array().unwrap();
                let same = chromes.iter().find(|c| c[0] == object[0]);
                assert_eq!(Some(object), same, "{key}");
            }
        }
        page.run_event_loop(
            std::time::Duration::from_millis(1),
            std::time::Duration::from_secs(10),
        );
    });
}

/// Probe case `webgl1-float`: `OES_texture_float` and
/// `OES_texture_half_float` (its type is `HALF_FLOAT_OES`), what they
/// turn on at once (`WEBGL_color_buffer_float`, `EXT_float_blend`), the
/// renderbuffer formats, the queries, `readPixels`, `generateMipmap`.
#[test]
fn the_float_textures_of_webgl_1() {
    check("webgl1-float");
}

/// Probe case `webgl1-float-pixels`: the values that a floating-point
/// texture stores (3 and -2 come back through a float framebuffer and
/// through a shader), the formats with fewer channels, an image without
/// data, the filters with and without the `_linear` extensions.
#[test]
fn float_textures_store_values_outside_0_to_1() {
    check("webgl1-float-pixels");
}

/// Probe case `webgl1-ext-misc`: the extensions of the general table in a
/// WebGL 1 context (anisotropy, the compressed formats, the debug
/// extensions, `WEBGL_lose_context`, `EXT_depth_clamp`,
/// `KHR_parallel_shader_compile`), with the values of their enumerations
/// before and after `getExtension`.
#[test]
fn the_general_extensions_in_webgl_1() {
    check("webgl1-ext-misc");
}

/// Probe case `tex-sub-image-sources`: a canvas is copied into an image
/// whatever format and type the call names (but
/// `UNSIGNED_SHORT_5_5_5_1`); an `ImageData`, an image element, an
/// `ImageBitmap` and a view keep the rule of the image's format and type.
#[test]
fn a_canvas_is_copied_into_an_image_of_another_format() {
    check("tex-sub-image-sources");
}

/// Probe case `unpack-16bit`: `UNPACK_FLIP_Y_WEBGL` and
/// `UNPACK_PREMULTIPLY_ALPHA_WEBGL` with views of the packed 16-bit types
/// and of floats.
#[test]
fn the_unpack_flags_apply_to_packed_and_float_views() {
    check("unpack-16bit");
}

/// Probe case `fbo-rules`: an image of a cube map that is not cube
/// complete is `FRAMEBUFFER_INCOMPLETE_ATTACHMENT`; a texture that is not
/// complete for its filter is in no feedback loop.
#[test]
fn incomplete_textures_as_attachments_and_in_feedback_loops() {
    check("fbo-rules");
}

/// Probe case `mip-level-ranges`: the attached level of a texture that is
/// not immutable must be one that a mipmap filter reads, and the texture
/// mipmap complete if it is not the base level; every level of an
/// immutable texture can be attached. `generateMipmap` of a base level
/// with a width or a height of 0 is `INVALID_OPERATION`.
#[test]
fn the_levels_that_a_framebuffer_can_use() {
    check("mip-level-ranges");
}

/// Probe case `premultiplied-canvas`: a WebGL canvas with and without
/// `premultipliedAlpha` drawn into a 2D canvas, through `toDataURL`, and
/// as an `ImageBitmap`.
#[test]
fn a_webgl_canvas_drawn_into_a_2d_canvas() {
    check("premultiplied-canvas");
}

/// Probe case `offscreen-webgl-basics`: `getContext` of an
/// `OffscreenCanvas` gives a WebGL context of either version whose
/// `canvas` is the `OffscreenCanvas`; one context per canvas; a new size
/// gives a new, cleared drawing buffer and the same size changes nothing;
/// nothing clears the drawing buffer between tasks.
#[test]
fn webgl_on_an_offscreen_canvas() {
    check("offscreen-webgl-basics");
}

/// Probe case `offscreen-webgl-reads`: the drawing buffer through
/// `drawImage`, `createImageBitmap` and `convertToBlob`, with each alpha
/// mode, and `transferToImageBitmap`, which leaves a cleared buffer.
#[test]
fn an_offscreen_canvas_reads_as_its_drawing_buffer() {
    check("offscreen-webgl-reads");
}

/// Probe case `offscreen-webgl-sources`: an `OffscreenCanvas` with a WebGL
/// context as the source of a texture upload (of another context and of
/// its own), of `drawImage` and of a pattern.
#[test]
fn an_offscreen_canvas_with_webgl_is_an_image_source() {
    check("offscreen-webgl-sources");
}

/// Probe case `offscreen-webgl-loss`: `webglcontextlost` and
/// `webglcontextrestored` fire at the `OffscreenCanvas`; what a canvas
/// with a lost context gives.
#[test]
fn the_context_events_of_an_offscreen_canvas() {
    check("offscreen-webgl-loss");
}

/// Probe case `offscreen-webgl-limit`: the contexts of `OffscreenCanvas`
/// objects and of elements share the limit of 16 for a page; the oldest is
/// lost and its canvas gets the event.
#[test]
fn offscreen_canvases_count_in_the_context_limit() {
    check("offscreen-webgl-limit");
}

/// Probe case `bitmap-messages`: an `ImageBitmap` in `structuredClone()`
/// and in the messages of a window, of a `MessagePort` and of a worker, as a
/// clone and in the transfer list; the errors of a closed bitmap and of a
/// duplicate; a bitmap of straight pixels keeps them.
#[test]
fn an_image_bitmap_in_a_message() {
    check("bitmap-messages");
}

/// Probe case `offscreen-transfer`: `transferControlToOffscreen()` (the
/// element gets no context and no size from its IDL attributes), the
/// frames and the size that the placeholder takes at a rendering update,
/// an `OffscreenCanvas` in the transfer list of `structuredClone()`, of a
/// `MessagePort` and of a window, the detached canvas, the errors with
/// Chrome's words.
#[test]
fn a_canvas_transfers_its_control_and_an_offscreen_canvas_moves() {
    check("offscreen-transfer");
}

/// Probe case `offscreen-worker-2d`: a canvas whose control went to a
/// dedicated worker. The worker draws in a task and in animation frame
/// callbacks; the page reads the frames from the placeholder element;
/// `requestAnimationFrame` and `cancelAnimationFrame` of the worker; a new
/// size, `transferToImageBitmap()` and `convertToBlob()` in the worker;
/// the last frame stays after `terminate()`.
#[test]
fn a_2d_canvas_in_a_worker_feeds_its_placeholder() {
    check("offscreen-worker-2d");
}

/// Probe case `offscreen-worker-webgl`: a canvas whose control went to a
/// dedicated worker, with a WebGL context there. The worker has the WebGL
/// interfaces; it draws in a task and in an animation frame callback, and
/// the page reads the frames from the placeholder element (also as a
/// texture source); a frame clears the drawing buffer; a new size; a lost
/// and restored context still feeds the placeholder;
/// `transferToImageBitmap()` gives the placeholder a transparent frame;
/// contexts on canvases of the worker's own and their reads; a canvas with
/// a placeholder and WebGL in the window; a worker has 4 contexts; the last
/// frame stays after `terminate()`.
#[test]
fn webgl_in_a_worker_feeds_its_placeholder() {
    check("offscreen-worker-webgl");
}

/// The members of `OES_vertex_array_object`, `ANGLE_instanced_arrays` and
/// `WEBGL_draw_buffers` do nothing and make no error on a lost context
/// and, for the objects of before the loss, on a restored one.
#[test]
fn the_extension_members_of_a_lost_context_make_no_error() {
    check("webgl1-lost-extensions");
}

/// The read format parameters are `null` with `INVALID_OPERATION` when the
/// read framebuffer is not complete or its read buffer has no image, and
/// they name the format of a multisampled image; the combined depth and
/// stencil point has no component type.
#[test]
fn the_read_format_parameters_follow_the_read_framebuffer() {
    check("read-format-parameters");
}
