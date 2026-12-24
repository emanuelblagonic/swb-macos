//! WebGL 2 in the engine with a real GPU process (ADR 0181), against the
//! answers of Chrome 159 on macOS (`tests/data/webgl-chrome-mac.json`, the
//! probe cases of `tools/probes/webgl-design.json`):
//!
//! - `ImageBitmap` and `OffscreenCanvas` as texture sources
//!   (`bitmap-sources`): the bitmap's own orientation and alpha state, the
//!   options of `createImageBitmap` that loaders use, the sized forms, the
//!   formats, `texImage3D`, a closed bitmap, a canvas without a context;
//! - the order of the checks of a source without pixels
//!   (`source-check-order`);
//! - `HTMLVideoElement` as a texture source (`video-sources`, with the
//!   feature `media`): a video without data, the first frame of a video with
//!   and without a box, the unpack flags, the sizes, the formats, and
//!   `drawImage` of Canvas 2D;
//! - the extensions (`extension-list`, `ext-float`, `ext-misc`,
//!   `ext-compressed`, `ext-compressed-2`; macOS only, because the list
//!   follows the driver): the names and the objects, what each changes
//!   before and after `getExtension`, the compressed texture calls with
//!   their checks, `WEBGL_lose_context`;
//! - pixel buffer objects (`pbo`): the bindings, `readPixels` into a
//!   buffer with the pack parameters and with rectangles that are partly
//!   outside, `getBufferSubData` after a `fenceSync`, uploads and
//!   compressed uploads from a buffer, and the order of the errors; the
//!   forms that a bound unpack buffer refuses and the constraints of the
//!   pixel store parameters (`pbo-2`); the formats and types that
//!   `readPixels` takes (`read-formats`);
//! - the storage of the drawing buffer (`storage`): `drawingBufferStorage`,
//!   `drawingBufferFormat`, `drawingBufferColorSpace`, `unpackColorSpace`;
//! - transform feedback with the uniform buffers of ADR 0180
//!   (`tf-uniform-buffers`): a capture that reads a uniform block, a
//!   buffer at binding points of both kinds, and the calls of the indexed
//!   binding points;
//! - a WebGL 1 context (`webgl1-newer`): it has no member, name or target
//!   of transform feedback and of the pixel buffers, it has
//!   `drawingBufferStorage` with the formats of WebGL 1, and it takes an
//!   `ImageBitmap` and an `OffscreenCanvas` as texture sources.
//!
//! The answers do not depend on the renderer: the cases read back what they
//! upload. The pages are served from `http://main.test/` (a video of a
//! `file:` page is cross-origin). The GPU process is the `swb` binary next
//! to the test binary's directory, as in `webgl.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::swb_gpu_ipc::{GpuHost, TEST_DEADLINE};
use swb_engine::{ClockMode, Page, WebGlHost};

use common::media_site::{FOLDER, MediaSite, VIEW, open_page};
use common::on_page_thread;
use common::probe_rows::load_cases;

/// The probe file of the cases.
const PROBE: &str = "tools/probes/webgl-design.json";

/// Chrome's answers on macOS.
const ANSWERS: &str = include_str!("data/webgl-chrome-mac.json");

/// Where swb departs from Chrome: (case, path of the value, swb's value,
/// reason). A departure covers the values inside its path; one that equals
/// Chrome's answer fails the test.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "bitmap-sources",
        ".types[2]",
        "\"undefined\"",
        "swb has no WebCodecs, so no `VideoFrame` (Chrome: \"function\")",
    ),
    (
        "bitmap-sources",
        ".threeD[3][1]",
        "1281",
        "a `texSubImage3D` region that is outside the texture and larger than the source: swb checks the texture first (`INVALID_VALUE`), Chrome the source (`INVALID_OPERATION`)",
    ),
    (
        "bitmap-sources",
        ".fromImage.none[2]",
        IMAGE_NONE,
        NO_STRAIGHT_IMAGE,
    ),
    (
        "bitmap-sources",
        ".fromImage.loader[2]",
        IMAGE_LOADER,
        NO_STRAIGHT_IMAGE,
    ),
    (
        "bitmap-sources",
        ".cropped[1][3][1]",
        RESIZED_NONE,
        "a resized bitmap with `premultiplyAlpha: 'none'` is made from the premultiplied pixels (the resize runs on them), so its transparent pixels are black",
    ),
    (
        "pbo",
        ".unpack[49][1]",
        "1282",
        "`texImage3D` with `null` while a buffer is bound to `PIXEL_UNPACK_BUFFER`: `INVALID_OPERATION` as the specification says and as `texImage2D` gives in Chrome too (Chrome: no error)",
    ),
    (
        "tf",
        ".objects[11][0]",
        "64",
        "`MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS` is the limit of Apple's OpenGL 4.1 (Chrome: 128)",
    ),
    (
        "tf",
        ".buffers[44][0]",
        "false",
        "a deleted buffer leaves the binding points of every transform feedback object (Chrome: of the bound one only; ADR 0181 section 4)",
    ),
    (
        "tf-3",
        ".r[16][1]",
        "0",
        "the vertex ranges of a draw are checked in the GPU process (ADR 0179): `INVALID_OPERATION` comes after the flush, not with the call",
    ),
    (
        "webgl1-newer",
        ".webgl1[46][1]",
        "\"false,false\"",
        HALF_FLOAT_OF_WEBGL1,
    ),
    (
        "webgl1-newer",
        ".webgl1[47][1]",
        "\"1280,35907\"",
        HALF_FLOAT_OF_WEBGL1,
    ),
    (
        "extension-list",
        ".count",
        "14",
        "the extensions that the Apple renderers have and swb implements (Chrome: 37)",
    ),
    ("extension-list", ".names", EXTENSIONS, "see `NOT_IN_SWB`"),
    (
        "extension-list",
        ".order",
        EXTENSIONS,
        "see `NOT_IN_SWB`; Chrome's order is not that of the names",
    ),
    (
        "ext-float",
        ".norm16Before",
        "1280",
        "a 16-bit normalized format needs `EXT_texture_norm16`, as the extension says (Chrome's `texStorage2D` takes the formats without it)",
    ),
    (
        "ext-float",
        ".linear[0][1][1]",
        "[128,128,128,128]",
        "a 32-bit float texture with a `LINEAR` filter and without `OES_texture_float_linear` is filtered: OpenGL 4.1 filters every float format (Chrome: incomplete, opaque black)",
    ),
    (
        "ext-float",
        ".linear[0][5][1]",
        "[128,0,0,255]",
        "as the row above, for R32F",
    ),
    (
        "ext-misc",
        ".renderer[5]",
        "\"WebGL 2.0 (OpenGL ES 3.0 swb)\"",
        "the version names swb (ADR 0060 section 10)",
    ),
    (
        "ext-misc",
        ".renderer[6]",
        "\"WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 swb)\"",
        "the version names swb (ADR 0060 section 10)",
    ),
    (
        "storage",
        ".half[5][0]",
        "16",
        "the red bits of an `RGBA16F` drawing buffer are 16 (Chrome answers 8, the bits of its default buffer)",
    ),
    (
        "storage",
        ".spaces[6]",
        "\"ok\"",
        "`drawingBufferColorSpace = 'rec2020'` is ignored as every value outside the enumeration (Web IDL); Chrome throws a TypeError",
    ),
    (
        "storage",
        ".spaces[8]",
        "\"ok\"",
        "as the row above, for `unpackColorSpace`",
    ),
    (
        "storage",
        ".spaces[14]",
        "\"InvalidStateError\"",
        "`makeXRCompatible()` is rejected: swb has no XR device (ADR 0060 section 10); Chrome's promise stays pending without one",
    ),
    ("ext-misc", ".mirror", "null", NOT_OFFERED),
    ("ext-misc", ".polygon", "null", NOT_OFFERED),
    ("ext-misc", ".provoking", "null", NOT_OFFERED),
    (
        "ext-compressed",
        ".family[4]",
        "[\"EXT_texture_compression_bptc\",36492,null]",
        NO_FORMATS,
    ),
    (
        "ext-compressed",
        ".family[5]",
        "[\"WEBGL_compressed_texture_etc\",37496,null]",
        NO_FORMATS,
    ),
    (
        "ext-compressed",
        ".family[6]",
        "[\"WEBGL_compressed_texture_etc\",37488,null]",
        NO_FORMATS,
    ),
    (
        "ext-compressed",
        ".family[7]",
        "[\"WEBGL_compressed_texture_astc\",37808,null]",
        NO_FORMATS,
    ),
    (
        "ext-compressed",
        ".family[8]",
        "[\"WEBGL_compressed_texture_astc\",37813,null]",
        NO_FORMATS,
    ),
    (
        "ext-compressed",
        ".family[9]",
        "[\"WEBGL_compressed_texture_astc\",37853,null]",
        NO_FORMATS,
    ),
    ("ext-compressed", ".lists[4][1]", "null", NO_FORMATS),
    ("ext-compressed", ".lists[4][2]", "0", NO_FORMATS),
    ("ext-compressed", ".lists[4][3]", COMPRESSED, NO_FORMATS),
    ("ext-compressed", ".lists[5][1]", "null", NO_FORMATS),
    ("ext-compressed", ".lists[5][2]", "0", NO_FORMATS),
    ("ext-compressed", ".lists[5][3]", COMPRESSED, NO_FORMATS),
    ("ext-compressed", ".lists[6]", "[]", NO_FORMATS),
    ("ext-compressed", ".lists[7][1]", "null", NO_FORMATS),
    ("ext-compressed", ".lists[7][2]", "0", NO_FORMATS),
    ("ext-compressed", ".lists[7][3]", COMPRESSED, NO_FORMATS),
    ("ext-compressed", ".lists[8]", "null", NO_FORMATS),
    ("ext-compressed", ".lists[9]", "[]", NO_FORMATS),
];

/// The departures of `case`: (path of the value, swb's value). Those of
/// [`DEPARTURES`], and for each extension of [`NOT_IN_SWB`] the rows of
/// `extension-list` (`chrome` is the answer of the row).
fn departures_of(case: &str, chrome: &Value) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = DEPARTURES
        .iter()
        .filter(|d| d.0 == case)
        .map(|d| (d.1.to_owned(), d.2.to_owned()))
        .collect();
    if case != "extension-list" {
        return all;
    }
    for (name, _) in NOT_IN_SWB {
        // No object, and `getExtension` of the name is null.
        all.push((format!(".objects.{name}"), "null".to_owned()));
        let unknown = chrome["unknown"].as_array().unwrap();
        if let Some(row) = unknown.iter().position(|row| row[0] == *name) {
            all.push((format!(".unknown[{row}][1]"), "null".to_owned()));
        }
    }
    all
}

/// The extensions that Chrome 159 offers on this Mac and swb does not, with
/// the reason (ADR 0181 section 2).
const NOT_IN_SWB: &[(&str, &str)] = &[
    (
        "EXT_clip_control",
        "not asked for; needs `glClipControl` (OpenGL 4.5)",
    ),
    (
        "EXT_conservative_depth",
        "a shader extension: the checker does not know it",
    ),
    (
        "EXT_disjoint_timer_query_webgl2",
        "a timer for timing attacks",
    ),
    (
        "EXT_polygon_offset_clamp",
        "not asked for; needs OpenGL 4.6",
    ),
    ("EXT_render_snorm", "not asked for"),
    (
        "EXT_texture_compression_bptc",
        "neither Apple renderer has the formats",
    ),
    (
        "EXT_texture_mirror_clamp_to_edge",
        "only the software renderer has it",
    ),
    (
        "NV_shader_noperspective_interpolation",
        "a shader extension",
    ),
    (
        "OES_draw_buffers_indexed",
        "needs the blend state for each draw buffer",
    ),
    ("OES_sample_variables", "a shader extension"),
    ("OES_shader_multisample_interpolation", "a shader extension"),
    (
        "WEBGL_blend_func_extended",
        "a shader extension with blend factors",
    ),
    ("WEBGL_clip_cull_distance", "a shader extension"),
    (
        "WEBGL_compressed_texture_astc",
        "neither Apple renderer has the formats",
    ),
    (
        "WEBGL_compressed_texture_etc",
        "neither Apple renderer has the formats",
    ),
    (
        "WEBGL_compressed_texture_etc1",
        "not asked for (a format of WebGL 1 pages)",
    ),
    (
        "WEBGL_compressed_texture_pvrtc",
        "not asked for (formats of old iPhones)",
    ),
    (
        "WEBGL_multi_draw",
        "needs `gl_DrawID` in the shader checker",
    ),
    (
        "WEBGL_polygon_mode",
        "not done: OpenGL 4.1 has `glPolygonMode` (roadmap, WebGL)",
    ),
    (
        "WEBGL_provoking_vertex",
        "not done: OpenGL 4.1 has `glProvokingVertex` (roadmap, WebGL)",
    ),
    ("WEBGL_render_shared_exponent", "not asked for"),
    ("WEBGL_shader_pixel_local_storage", "a draft"),
    ("WEBGL_stencil_texturing", "needs OpenGL 4.3"),
];

/// swb's extensions on both Apple renderers (`getSupportedExtensions`
/// gives them in the order of their names).
const EXTENSIONS: &str = "[\"EXT_color_buffer_float\",\"EXT_color_buffer_half_float\",\"EXT_depth_clamp\",\"EXT_float_blend\",\"EXT_texture_compression_rgtc\",\"EXT_texture_filter_anisotropic\",\"EXT_texture_norm16\",\"KHR_parallel_shader_compile\",\"OES_texture_float_linear\",\"WEBGL_compressed_texture_s3tc\",\"WEBGL_compressed_texture_s3tc_srgb\",\"WEBGL_debug_renderer_info\",\"WEBGL_debug_shaders\",\"WEBGL_lose_context\"]";

/// The compressed formats of the extensions that swb has on macOS (S3TC,
/// S3TC sRGB, RGTC).
const COMPRESSED: &str =
    "[33776,33777,33778,33779,35916,35917,35918,35919,36283,36284,36285,36286]";

/// Why a row of `ext-compressed` has no answer.
const NO_FORMATS: &str =
    "neither Apple renderer has the formats of the extension, so swb does not offer it";

/// Why a row of `ext-misc` has no answer.
const NOT_OFFERED: &str = "swb does not offer the extension (see `NOT_IN_SWB`)";

const HALF_FLOAT_OF_WEBGL1: &str = "a WebGL 1 context has the extensions of ADR 0180 section 6 only: `EXT_color_buffer_half_float` and `OES_texture_half_float` of ADR 0181 come with ADR 0183, so `drawingBufferStorage(RGBA16F)` stays `INVALID_ENUM` and the format stays `SRGB8_ALPHA8`";

/// Why the colors of the transparent pixels of an `img` element are lost.
const NO_STRAIGHT_IMAGE: &str = "`createImageBitmap` of an `img` element with `premultiplyAlpha: 'none'` takes the engine's decoded image, which is premultiplied: a pixel of alpha 0 is black (Chrome keeps its color; a `Blob` and an `ImageData` keep it in swb too)";

/// swb's value of `.fromImage.none[2]`: the uploads with the four
/// combinations of the unpack flags, each with the transparent pixel black.
const IMAGE_NONE: &str = "[[[\"undefined\",0],[36053,[255,0,0,128,0,255,0,64,0,0,255,255,0,0,0,0],0]],[[\"undefined\",0],[36053,[255,0,0,128,0,255,0,64,0,0,255,255,0,0,0,0],0]],[[\"undefined\",0],[36053,[255,0,0,128,0,255,0,64,0,0,255,255,0,0,0,0],0]],[[\"undefined\",0],[36053,[255,0,0,128,0,255,0,64,0,0,255,255,0,0,0,0],0]]]";

/// swb's value of `.fromImage.loader[2]` (`imageOrientation: 'flipY'`).
const IMAGE_LOADER: &str = "[[[\"undefined\",0],[36053,[0,0,255,255,0,0,0,0,255,0,0,128,0,255,0,64],0]],[[\"undefined\",0],[36053,[0,0,255,255,0,0,0,0,255,0,0,128,0,255,0,64],0]],[[\"undefined\",0],[36053,[0,0,255,255,0,0,0,0,255,0,0,128,0,255,0,64],0]],[[\"undefined\",0],[36053,[0,0,255,255,0,0,0,0,255,0,0,128,0,255,0,64],0]]]";

/// swb's value of `.cropped[1][3][1]`: the 4 x 4 pixels of the resized
/// bitmap.
const RESIZED_NONE: &str = "[255,0,0,128,255,0,0,128,0,255,0,64,0,255,0,64,255,0,0,128,255,0,0,128,0,255,0,64,0,255,0,64,0,0,255,255,0,0,255,255,0,0,0,0,0,0,0,0,0,0,255,255,0,0,255,255,0,0,0,0,0,0,0,0]";

/// The largest difference of a color channel of a video frame: the frame is
/// the decoder's, and its conversion to RGB rounds as it likes.
#[cfg(feature = "media")]
const VIDEO_TOLERANCE: i64 = 4;

/// A page host of its own GPU process.
fn host() -> WebGlHost {
    WebGlHost::new(GpuHost::for_tests(None, TEST_DEADLINE))
}

/// The probe cases with Chrome's answers, by name.
fn cases() -> HashMap<String, (&'static Value, &'static Value)> {
    load_cases(PROBE, ANSWERS)
        .into_iter()
        .map(|(case, answer)| (case["name"].as_str().unwrap().to_owned(), (case, answer)))
        .collect()
}

/// The differences of two JSON values, by path: (path, swb's value,
/// Chrome's value). Numbers that differ by at most `tolerance` are equal.
fn differences(
    path: &str,
    swb: &Value,
    chrome: &Value,
    tolerance: i64,
    out: &mut Vec<(String, String, String)>,
) {
    match (swb, chrome) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (x, y)) in a.iter().zip(b).enumerate() {
                differences(&format!("{path}[{index}]"), x, y, tolerance, out);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let (x, y) = (
                    a.get(key).unwrap_or(&Value::Null),
                    b.get(key).unwrap_or(&Value::Null),
                );
                differences(&format!("{path}.{key}"), x, y, tolerance, out);
            }
        }
        (Value::Number(a), Value::Number(b))
            if a.as_i64()
                .zip(b.as_i64())
                .is_some_and(|(x, y)| (x - y).abs() <= tolerance) => {}
        _ if swb == chrome => {}
        _ => out.push((path.to_owned(), swb.to_string(), chrome.to_string())),
    }
}

/// The compact JSON text of the value at `path` (`.key` and `[index]`
/// steps) of `value`.
fn path_value(value: &Value, path: &str) -> String {
    let mut at = value;
    let steps = path.replace('[', ".").replace(']', "");
    for key in steps.split('.').filter(|k| !k.is_empty()) {
        at = match (at, key.parse::<usize>()) {
            (Value::Array(items), Ok(i)) => &items[i],
            _ => &at[key],
        };
    }
    at.to_string()
}

/// The differences of swb's value of `case` from Chrome's that no departure
/// lists, and the departures that no longer hold.
fn compare(case: &str, swb: &Value, chrome: &Value, tolerance: i64) -> Vec<String> {
    let mut found = Vec::new();
    differences("", swb, chrome, tolerance, &mut found);
    let covers = |departure: &str, path: &str| {
        path == departure
            || path
                .strip_prefix(departure)
                .is_some_and(|rest| rest.starts_with(['[', '.']))
    };
    let all = departures_of(case, chrome);
    let departures = || all.iter();
    let mut failures: Vec<String> = found
        .iter()
        .filter(|(path, _, _)| !departures().any(|d| covers(&d.0, path)))
        .map(|(path, swb, chrome)| format!("{case}{path}: swb {swb}, Chrome {chrome}"))
        .collect();
    for departure in departures() {
        let (path, value) = departure;
        if !found.iter().any(|(at, _, _)| covers(path, at)) {
            failures.push(format!(
                "{case}{path}: equals Chrome now; remove the departure"
            ));
        } else if path_value(swb, path) != *value {
            failures.push(format!(
                "{case}{path}: swb gives {}, the departure says {value}",
                path_value(swb, path),
            ));
        }
    }
    failures
}

/// The page of `case` on `http://main.test/` with the files
/// `files` (name, path from the repository root) next to it, loaded in
/// virtual time.
fn open(case: &Value, files: &[(&str, &str)], host: &WebGlHost) -> Page {
    open_site(site_of(case, files), host).0
}

/// The server of the page of `case` with `files`.
fn site_of(case: &Value, files: &[(&str, &str)]) -> MediaSite {
    let mut site = MediaSite::new(FOLDER, case["html"].as_str().unwrap());
    site.data_urls = true;
    for (name, path) in files {
        site.add_file(name, path);
    }
    site
}

/// The page of `site`, loaded in virtual time, with WebGL on `host`.
fn open_site(site: MediaSite, host: &WebGlHost) -> (Page, Arc<MediaSite>) {
    let host = host.clone();
    open_page(site, VIEW, ClockMode::Virtual, move |page| {
        page.set_javascript(true);
        page.set_webgl_host(Some(host));
    })
}

/// Runs the `js` rows of the case `name` (each can be a promise) and
/// compares them with Chrome's answers.
fn run_case(name: &str, files: &[(&str, &str)], tolerance: i64) -> Vec<String> {
    let cases = cases();
    let (case, chrome) = cases[name];
    let host = host();
    let mut page = open(case, files, &host);
    let mut failures = Vec::new();
    for (row, (measure, result)) in case["measure"]
        .as_array()
        .unwrap()
        .iter()
        .zip(chrome["results"].as_array().unwrap())
        .enumerate()
    {
        let Some(js) = measure["js"].as_str() else {
            continue;
        };
        let swb = common::media_probe::evaluate(&mut page, js);
        let found = compare(name, &swb, &result["value"], tolerance);
        if !found.is_empty() {
            failures.extend(found);
            failures.push(format!("{name} #{row}: swb {swb}"));
        }
    }
    // The page's GPU work ends before the host goes.
    page.run_event_loop(Duration::from_millis(1), Duration::from_secs(10));
    failures
}

/// Probe case `bitmap-sources`: an `ImageBitmap` uploads its own pixels
/// (the unpack flags do not apply), premultiplied or straight as it was
/// made, flipped if it was made so; an `OffscreenCanvas` uploads as a
/// canvas does, and nothing without a context.
#[test]
fn bitmaps_and_offscreen_canvases_upload_their_pixels() {
    on_page_thread(|| {
        let failures = run_case("bitmap-sources", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `source-check-order`: a source without pixels (a video
/// without data, a closed bitmap, a canvas of size 0, an image that is not
/// complete) is `INVALID_VALUE` before every other check of the call.
#[test]
fn a_source_without_pixels_is_the_first_error() {
    on_page_thread(|| {
        let failures = run_case("source-check-order", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `extension-list`: `getSupportedExtensions` names what the
/// driver has, `getExtension` gives one object for each name without regard
/// to ASCII case, with the class and the constants that Chrome's has, and
/// null for every other name and on a lost context.
#[cfg(target_os = "macos")]
#[test]
fn the_extensions_and_their_objects() {
    on_page_thread(|| {
        let failures = run_case("extension-list", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `ext-float`: which formats are textures, color-renderable,
/// filterable and renderbuffer formats with each of the float and 16-bit
/// extensions, the pairs of `readPixels`, a blended draw to a float
/// attachment, the anisotropy.
#[cfg(target_os = "macos")]
#[test]
fn the_float_extensions_change_the_formats() {
    on_page_thread(|| {
        let failures = run_case("ext-float", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `ext-misc`: the strings of `WEBGL_debug_renderer_info`,
/// `WEBGL_debug_shaders`, `KHR_parallel_shader_compile`, the states of
/// `WEBGL_lose_context` with its events, `EXT_depth_clamp`.
#[cfg(target_os = "macos")]
#[test]
fn the_extensions_of_the_browser() {
    on_page_thread(|| {
        let failures = run_case("ext-misc", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe cases `ext-compressed` and `ext-compressed-2`: the compressed
/// texture calls of each family, with the checks of sizes, blocks, data
/// lengths, offsets and targets, and the pixels that a draw samples.
#[cfg(target_os = "macos")]
#[test]
fn compressed_textures_follow_the_rules_of_their_family() {
    on_page_thread(|| {
        let mut failures = run_case("ext-compressed", &[], 0);
        failures.extend(run_case("ext-compressed-2", &[], 0));
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe cases `pbo`, `pbo-2` and `read-formats`: pixel buffer objects,
/// the constraints of the pixel store parameters, and the formats and
/// types of `readPixels` for each color format (ADR 0181 section 3).
#[cfg(target_os = "macos")]
#[test]
fn transfers_through_pixel_buffers() {
    on_page_thread(|| {
        let mut failures = run_case("pbo", &[], 0);
        failures.extend(run_case("pbo-2", &[], 0));
        failures.extend(run_case("read-formats", &[], 0));
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe cases `tf`, `tf-2` and `tf-3`: transform feedback objects and
/// their binding points, the outputs that a link captures, the rules of
/// a capture and of its draws, the captured values, and the rule that a
/// buffer is not at a binding point and elsewhere at once (ADR 0181
/// section 4).
#[cfg(target_os = "macos")]
#[test]
fn transform_feedback_follows_the_rules_of_a_capture() {
    on_page_thread(|| {
        let mut failures = run_case("tf", &[], 0);
        failures.extend(run_case("tf-2", &[], 0));
        failures.extend(run_case("tf-3", &[], 0));
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `tf-uniform-buffers`: a capture whose program reads a
/// uniform block; a buffer at a binding point of the bound transform
/// feedback object and at a binding of `UNIFORM_BUFFER` (no call uses it,
/// no block reads it, no capture writes it); `bindBufferBase`,
/// `bindBufferRange` and `getIndexedParameter` with both targets (ADR
/// 0180, ADR 0181 section 4).
#[cfg(target_os = "macos")]
#[test]
fn transform_feedback_meets_the_uniform_buffers() {
    on_page_thread(|| {
        let failures = run_case("tf-uniform-buffers", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `webgl1-newer`: what a WebGL 1 context has of the features
/// of ADR 0181. No member, name, target or capability of transform
/// feedback and of the pixel buffers (`INVALID_ENUM`);
/// `drawingBufferStorage` with `RGBA8`, and `SRGB8_ALPHA8` only with
/// `EXT_sRGB`; an `ImageBitmap` and an `OffscreenCanvas` upload as in
/// WebGL 2.
#[test]
fn a_webgl1_context_has_the_sources_and_no_newer_buffer_targets() {
    on_page_thread(|| {
        let failures = run_case("webgl1-newer", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `storage`: `drawingBufferStorage` with its checks in
/// Chromium's order, the formats and the sizes, the buffer of a canvas
/// whose size changes afterwards, an sRGB and a float drawing buffer, the
/// color space attributes, and a lost context (ADR 0181 section 5). macOS
/// only: the float buffer and the size limits follow the driver.
#[cfg(target_os = "macos")]
#[test]
fn the_drawing_buffer_takes_storage_and_a_color_space() {
    on_page_thread(|| {
        let failures = run_case("storage", &[], 0);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe case `video-sources`: a video without data is `INVALID_VALUE`; a
/// video with data uploads the frame that it shows at its natural size,
/// with or without a box.
#[cfg(feature = "media")]
#[test]
fn a_video_uploads_the_frame_that_it_shows() {
    on_page_thread(|| {
        let files = [("video.webm", "fixtures/media/webm-vp8-vorbis.webm")];
        let failures = run_case("video-sources", &files, VIDEO_TOLERANCE);
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// A video of another origin without CORS is not origin-clean (WebGL 1
/// section 5.14.8, HTML "CORS-cross-origin"): an upload throws a
/// `SecurityError` and leaves the texture, and `drawImage` taints the 2D
/// canvas. The same file from the page's origin uploads.
#[cfg(feature = "media")]
#[test]
fn a_cross_origin_video_is_not_uploaded() {
    on_page_thread(|| {
        let cases = cases();
        let (case, _) = cases["video-sources"];
        let host = host();
        let files = [("video.webm", "fixtures/media/webm-vp8-vorbis.webm")];
        let mut page = open(case, &files, &host);
        let js = "(async () => { const gl = __gl(); const T = gl.TEXTURE_2D; const t = gl.createTexture(); gl.bindTexture(T, t); \
            const load = src => new Promise(res => { const v = document.createElement('video'); v.muted = true; v.preload = 'auto'; \
              v.addEventListener('loadeddata', () => res(v), {once: true}); v.addEventListener('error', () => res(v), {once: true}); v.src = src; }); \
            const name = f => { try { f(); return 'ok'; } catch (e) { return e.name; } }; \
            const other = await load('http://other.test/case-1/video.webm'); const same = await load('video.webm'); \
            const up = v => name(() => gl.texImage2D(T, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, v)); \
            const sub = v => name(() => gl.texSubImage2D(T, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, v)); \
            const draw = v => { const x = document.createElement('canvas').getContext('2d'); x.drawImage(v, 0, 0); return name(() => x.getImageData(0, 0, 1, 1)); }; \
            return [other.readyState >= 2, up(other), gl.getError(), sub(other), draw(other), same.readyState >= 2, up(same), sub(same), gl.getError(), draw(same)]; })()";
        let swb = common::media_probe::evaluate(&mut page, js);
        assert_eq!(
            swb,
            serde_json::json!([
                true,
                "SecurityError",
                0,
                "SecurityError",
                "SecurityError",
                true,
                "ok",
                "ok",
                0,
                "ok"
            ])
        );
    });
}

/// The uploads of the video `v` and of what was made of it (an
/// `ImageBitmap`, an `OffscreenCanvas` and a canvas that drew it, the
/// bitmap of that `OffscreenCanvas`), as the names of their exceptions,
/// then `getError()`.
#[cfg(feature = "media")]
const UPLOADS_OF_V: &str = "(async () => { const gl = window.gl, T = gl.TEXTURE_2D; \
    const name = f => { try { f(); return 'ok'; } catch (e) { return e.name; } }; \
    const up = s => name(() => gl.texImage2D(T, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, s)); \
    const bitmap = await createImageBitmap(v); \
    const off = () => { const o = new OffscreenCanvas(8, 8); o.getContext('2d').drawImage(v, 0, 0); return o; }; \
    const canvas = document.createElement('canvas'); canvas.getContext('2d').drawImage(v, 0, 0); \
    return [up(v), name(() => gl.texSubImage2D(T, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, v)), \
      name(() => gl.texImage3D(gl.TEXTURE_3D, 0, gl.RGBA, 1, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, v)), \
      up(bitmap), up(off()), up(off().transferToImageBitmap()), up(canvas), gl.getError()]; })()";

/// Makes the context, binds textures and loads `src` into the video `v`
/// in the document (after `loadeddata` or `error`); gives whether the
/// video has data.
#[cfg(feature = "media")]
fn load_video_js(src: &str) -> String {
    format!(
        "(async () => {{ const gl = window.gl = __gl(); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture()); \
         gl.bindTexture(gl.TEXTURE_3D, gl.createTexture()); \
         const v = window.v = document.createElement('video'); v.muted = true; v.preload = 'auto'; document.body.append(v); \
         await new Promise(res => {{ v.addEventListener('loadeddata', res, {{once: true}}); v.addEventListener('error', res, {{once: true}}); v.src = '{src}'; }}); \
         return v.readyState >= 2; }})()"
    )
}

/// One upload of the video `window.v`: the name of its exception (or
/// `ok`) and the WebGL error.
#[cfg(feature = "media")]
const FIRST_UPLOAD_OF_V: &str = "(() => { const gl = window.gl; let name = 'ok'; \
    try { gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, v); } catch (e) { name = e.name; } \
    return [name, gl.getError()]; })()";

/// The state of the video `window.v`, for the message of a failure.
#[cfg(feature = "media")]
const STATE_OF_V: &str = "JSON.stringify({ready: v.readyState, network: v.networkState, \
    error: v.error && [v.error.code, v.error.message], time: v.currentTime, \
    size: [v.videoWidth, v.videoHeight], seeking: v.seeking})";

/// Evaluates `js` until it gives `expected` (a response arrives on a
/// network thread), at most 10 s, and returns the last value.
#[cfg(feature = "media")]
fn eventually(page: &mut Page, js: &str, expected: &Value) -> Value {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let value = common::media_probe::evaluate(page, js);
        if value == *expected || std::time::Instant::now() >= deadline {
            return value;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Each `Range` request of a video has its own redirects (ADR 0181 section
/// 1, HTML "verify a media response"). The first range is the page's own
/// and the server sends the next one to another origin: with the first
/// range only the video uploads; after the later range it is not
/// origin-clean, whatever the URL of its first response is. Every upload
/// of it, and of a bitmap or canvas made of it, throws a `SecurityError`
/// and sets no WebGL error. (`media_origin.rs` has the same videos with
/// Canvas 2D.)
#[cfg(feature = "media")]
#[test]
fn a_video_with_a_later_range_of_another_origin_is_not_uploaded() {
    use common::media_site::Detour;
    let detour = Detour::new(("main.test", "video.webm"), 1, CUT, OTHER_VIDEO);
    ranges_of_two_origins("video.webm", "ok", vec![detour.held()]);
}

/// The reverse of the test above: the first range comes from another
/// origin and the later one from the page's own. The video is not
/// origin-clean before and after.
#[cfg(feature = "media")]
#[test]
fn a_video_of_another_origin_with_a_later_range_of_the_pages_is_not_uploaded() {
    use common::media_site::Detour;
    let detours = vec![
        Detour::new(("other.test", "video.webm"), 1, CUT, OWN_VIDEO).held(),
        Detour::new(("main.test", "hop.webm"), 0, 0, OTHER_VIDEO),
    ];
    ranges_of_two_origins("hop.webm", "SecurityError", detours);
}

#[cfg(feature = "media")]
const OTHER_VIDEO: &str = "http://other.test/case-1/video.webm";
#[cfg(feature = "media")]
const OWN_VIDEO: &str = "http://main.test/case-1/video.webm";
/// One block of the byte source: the header and the first frames.
#[cfg(feature = "media")]
const CUT: usize = 65_536;

/// Loads the video `src` of a site with `detours` (the first one is held:
/// the later range waits at the server). `before` is the answer of an
/// upload with the first range only (`ok` or the name of the exception);
/// after the later range every upload is refused.
#[cfg(feature = "media")]
fn ranges_of_two_origins(
    src: &'static str,
    before: &'static str,
    detours: Vec<common::media_site::Detour>,
) {
    use std::sync::atomic::Ordering;
    on_page_thread(move || {
        let cases = cases();
        let (case, _) = cases["video-sources"];
        let host = host();
        let files = [("video.webm", "fixtures/media/webm-vp8-vorbis.webm")];
        let s = "SecurityError";
        let refused = serde_json::json!([s, s, s, s, s, s, s, 0]);
        let mut site = site_of(case, &files);
        site.detours = detours;
        let (mut page, site) = open_site(site, &host);
        // The load ends when the pipeline stops waiting for the later
        // range (see `Detour`): the frames of the first range are there.
        let loaded = common::media_probe::evaluate(&mut page, &load_video_js(src));
        assert_eq!(loaded, serde_json::json!(true), "{src}");
        let before = serde_json::json!([before, 0]);
        let first = eventually(&mut page, FIRST_UPLOAD_OF_V, &before);
        let state = common::media_probe::evaluate(&mut page, STATE_OF_V);
        assert_eq!(first, before, "{src}: the video is {state}");
        // The range after the cut was asked for; now it is redirected.
        site.detours[0].release();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while site.detours[0].seen.load(Ordering::Relaxed) < 2 {
            assert!(
                std::time::Instant::now() < deadline,
                "{src}: no later range"
            );
            page.run_event_loop(Duration::from_millis(1), Duration::from_secs(1));
            std::thread::sleep(Duration::from_millis(10));
        }
        let uploads = eventually(&mut page, UPLOADS_OF_V, &refused);
        let state = common::media_probe::evaluate(&mut page, STATE_OF_V);
        assert_eq!(uploads, refused, "{src}: the video is {state}");
        page.run_event_loop(Duration::from_millis(200), Duration::from_secs(10));
        let later = common::media_probe::evaluate(&mut page, UPLOADS_OF_V);
        assert_eq!(later, refused, "{src}");
    });
}

/// Without the feature `media` a video has no frame: every upload is
/// `INVALID_VALUE` and `drawImage` draws nothing.
#[cfg(not(feature = "media"))]
#[test]
fn a_video_without_media_support_uploads_nothing() {
    on_page_thread(|| {
        let cases = cases();
        let (case, _) = cases["bitmap-sources"];
        let host = host();
        let mut page = open(case, &[], &host);
        let js = "(() => { const gl = __gl(); const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); \
            const v = document.createElement('video'); v.src = 'none.webm'; \
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, v); const a = gl.getError(); \
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 2, 2, 0, gl.RGBA, gl.UNSIGNED_BYTE, v); \
            return [a, gl.getError()]; })()";
        let swb = common::media_probe::evaluate(&mut page, js);
        assert_eq!(swb, serde_json::json!([1281, 1281]));
    });
}
