//! Copies, mipmaps, blits and framebuffers of WebGL in the engine with a
//! real GPU process (ADR 0181 section 6), against the answers of Chrome 159
//! on macOS (`tests/data/webgl-framebuffers-chrome-mac.json`, the probe
//! cases of `tools/probes/webgl-framebuffers.json`):
//!
//! - `copyTexImage2D` and `copyTexSubImage2D` with the floating-point
//!   formats (`copy-formats`, `copy-float-pixels`): which internal formats
//!   the call takes with each float color buffer extension, which source
//!   format copies into which destination format, the copied values, and
//!   the place of the read framebuffer in the order of the checks.
//! - `blitFramebuffer` (`blit-outside`, `blit-srgb`): the pixels that a
//!   blit writes when the source rectangle leaves the read buffer, with
//!   both filters, reversed rectangles and the scissor test; the values of
//!   blits between sRGB buffers and other buffers, with several draw
//!   buffers, the drawing buffer and a multisampled read buffer.
//! - Framebuffers and their images (`depth-stencil-points`,
//!   `renderbuffer-depth-stencil`, `deleted-attachments`): the queries of
//!   `DEPTH_STENCIL_ATTACHMENT` when the two points have other images,
//!   `renderbufferStorageMultisample` with `DEPTH_STENCIL`, and images
//!   that are deleted while a framebuffer that is not bound has them.
//! - The built-in constants of the shaders (`shader-limits`): each is the
//!   limit of the context.
//! - WebGL 1 (`webgl1-sources`, `webgl1-copies`): the canvases whose pixels
//!   `texSubImage2D` takes in any format, sources and calls of a lost
//!   context, the sides of compressed levels, and copies from
//!   floating-point framebuffers.
//! - A buffer that is deleted while transform feedback objects have it
//!   (`tf-deleted-buffer`).
//!
//! The cases run on macOS only: the extensions follow the driver. The
//! answers do not depend on the renderer: the cases read back what they
//! draw. The GPU process is the `swb` binary next to the test binary's
//! directory, as in `webgl.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]
#![cfg(target_os = "macos")]

mod common;

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;
use swb_engine::swb_gpu_ipc::{GpuHost, TEST_DEADLINE};
use swb_engine::{ClockMode, WebGlHost};

use common::media_site::{FOLDER, MediaSite, VIEW, open_page};
use common::on_page_thread;
use common::probe_rows::load_cases;

/// The probe file of the cases.
const PROBE: &str = "tools/probes/webgl-framebuffers.json";

/// Chrome's answers on macOS.
const ANSWERS: &str = include_str!("data/webgl-framebuffers-chrome-mac.json");

/// Where swb departs from Chrome: (case, path of the value, swb's value,
/// reason). A departure covers the values inside its path; one that equals
/// Chrome's answer fails the test.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "renderbuffer-depth-stencil",
        "[8][3][0]",
        "32854",
        FAILED_STORAGE,
    ),
    (
        "renderbuffer-depth-stencil",
        "[13][3][0]",
        "32854",
        FAILED_STORAGE,
    ),
    ("tf-deleted-buffer", ".capture[4]", "1282", DELETED_CAPTURE),
    ("tf-deleted-buffer", ".capture[5]", "false", DELETED_CAPTURE),
    ("tf-deleted-buffer", ".capture[9]", "0", DELETED_CAPTURE),
    ("tf-deleted-buffer", ".capture[11]", "1282", DELETED_CAPTURE),
    ("tf-deleted-buffer", ".query[1]", "0", DELETED_CAPTURE),
    (
        "webgl1-copies",
        ".floats.RGBA",
        "[1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282]",
        FLOAT_COMPONENTS,
    ),
    (
        "webgl1-copies",
        ".floats.RGB",
        "[1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282,1282]",
        FLOAT_COMPONENTS,
    ),
];

/// The reason of the departures of `renderbuffer-depth-stencil`.
const FAILED_STORAGE: &str = "a call that fails changes no state (Chrome: \
    `renderbufferStorageMultisample` with more samples than the format has \
    gives INVALID_OPERATION and still records the format, when the \
    renderbuffer has no storage)";

/// The reason of the departures of `tf-deleted-buffer`.
const DELETED_CAPTURE: &str = "no capture begins with a deleted buffer that a \
    transform feedback object kept: the GPU process has forgotten the \
    buffer (Chrome: the capture runs and writes into it; ADR 0181 section 4)";

/// The reason of the departures of `webgl1-copies`.
const FLOAT_COMPONENTS: &str = "no copy into a floating-point image of \
    `RGB`, `ALPHA`, `LUMINANCE` or `LUMINANCE_ALPHA`: the driver has it as \
    `RGBA` (Chrome copies the components of the format; ADR 0181 section 6)";

/// The cases whose numbers can be 1 off Chrome's: the values of filtered
/// and converted pixels. Chrome's GPU rounds the weights of its filter and
/// its sRGB conversion in its own way (the conformance tests allow more).
/// A pixel that a blit of these cases does not write differs by more: its
/// alpha is 0, that of a written one at least 64.
const TOLERANT: &[&str] = &["blit-srgb"];

/// The probe cases with Chrome's answers, by name.
fn cases() -> HashMap<String, (&'static Value, &'static Value)> {
    load_cases(PROBE, ANSWERS)
        .into_iter()
        .map(|(case, answer)| (case["name"].as_str().unwrap().to_owned(), (case, answer)))
        .collect()
}

/// The differences of two JSON values, by path: (path, swb's value,
/// Chrome's value). Two numbers at most `tolerance` apart are equal.
fn differences(
    path: &str,
    swb: &Value,
    chrome: &Value,
    tolerance: f64,
    out: &mut Vec<(String, String, String)>,
) {
    let near = |a: &Value, b: &Value| match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= tolerance,
        _ => false,
    };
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
        _ if swb == chrome || near(swb, chrome) => {}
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
fn compare(case: &str, swb: &Value, chrome: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let tolerance = if TOLERANT.contains(&case) { 1.0 } else { 0.0 };
    differences("", swb, chrome, tolerance, &mut found);
    let covers = |departure: &str, path: &str| {
        path == departure
            || path
                .strip_prefix(departure)
                .is_some_and(|rest| rest.starts_with(['[', '.']))
    };
    let departures = || DEPARTURES.iter().filter(|d| d.0 == case);
    let mut failures: Vec<String> = found
        .iter()
        .filter(|(path, _, _)| !departures().any(|d| covers(d.1, path)))
        .map(|(path, swb, chrome)| format!("{case}{path}: swb {swb}, Chrome {chrome}"))
        .collect();
    for (_, path, value, _) in departures() {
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

/// Runs the `js` rows of the case `name` on a page with its own GPU
/// process and compares them with Chrome's answers.
fn run_case(name: &str) -> Vec<String> {
    let cases = cases();
    let (case, chrome) = cases[name];
    let host = WebGlHost::new(GpuHost::for_tests(None, TEST_DEADLINE));
    let mut site = MediaSite::new(FOLDER, case["html"].as_str().unwrap());
    site.data_urls = true;
    let page_host = host.clone();
    let (mut page, _site) = open_page(site, VIEW, ClockMode::Virtual, move |page| {
        page.set_javascript(true);
        page.set_webgl_host(Some(page_host));
    });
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
        let found = compare(name, &swb, &result["value"]);
        if !found.is_empty() {
            failures.extend(found);
            failures.push(format!("{name} #{row}: swb {swb}"));
        }
    }
    // The page's GPU work ends before the host goes.
    page.run_event_loop(Duration::from_millis(1), Duration::from_secs(10));
    failures
}

/// Runs the cases `names` and fails with their differences from Chrome.
fn check(names: &'static [&'static str]) {
    on_page_thread(move || {
        let failures: Vec<String> = names.iter().flat_map(|name| run_case(name)).collect();
        assert!(failures.is_empty(), "{failures:#?}");
    });
}

/// Probe cases `copy-formats` and `copy-float-pixels`: `copyTexImage2D`
/// takes the 16-bit floating-point formats with
/// `EXT_color_buffer_half_float` and all of them with
/// `EXT_color_buffer_float`; a copy needs the destination's components in
/// the source with the same bits; the values are copied as they are; a
/// read framebuffer that is not complete comes before every check against
/// the texture.
#[test]
fn copies_between_float_formats() {
    check(&["copy-formats", "copy-float-pixels"]);
}

/// Probe case `blit-outside`: a blit writes the destination pixels whose
/// source point is inside the read buffer, and no other pixel, with
/// `LINEAR` and with `NEAREST`, with reversed rectangles, other sizes of
/// the two buffers, the drawing buffer on either side and the scissor
/// test; a pixel whose centre is the image of an edge of the read buffer
/// is written at the high edge only (`edges`); the scissor box and the
/// scissor test are the page's afterwards.
#[test]
fn blits_leave_the_pixels_outside_the_read_buffer() {
    check(&["blit-outside"]);
}

/// Probe case `blit-srgb`: a blit decodes an sRGB read buffer, filters
/// linear values and encodes them for each sRGB draw buffer (`RGBA8`,
/// `SRGB8_ALPHA8`, `RGBA16F` and `RGB10_A2` on either side; three draw
/// buffers of two encodings; the drawing buffer); a multisampled sRGB
/// read buffer is resolved into an sRGB buffer without a change.
#[test]
fn blits_convert_between_srgb_and_linear_buffers() {
    check(&["blit-srgb"]);
}

/// Probe case `depth-stencil-points`: the queries of
/// `DEPTH_STENCIL_ATTACHMENT` answer when both points have the same image;
/// two objects are `INVALID_OPERATION`; two images of one texture (another
/// level, layer or face) give the texture as type and name, and
/// `INVALID_OPERATION` with 0 for every other name; the framebuffer is
/// `FRAMEBUFFER_UNSUPPORTED` then.
#[test]
fn depth_stencil_queries_need_one_image() {
    check(&["depth-stencil-points"]);
}

/// Probe case `renderbuffer-depth-stencil`: `renderbufferStorageMultisample`
/// takes `DEPTH_STENCIL` without samples only; too many samples are
/// `INVALID_OPERATION`, a negative count `INVALID_VALUE`; a call that
/// fails keeps the storage.
#[test]
fn multisample_storage_with_depth_stencil() {
    check(&["renderbuffer-depth-stencil"]);
}

/// Probe case `shader-limits`: each built-in constant of a GLSL ES 3.00
/// shader is the limit that `getParameter` gives, in both stages.
#[test]
fn built_in_constants_are_the_limits_of_the_context() {
    check(&["shader-limits"]);
}

/// Probe case `tf-deleted-buffer`: a deleted buffer leaves the binding
/// points of the bound transform feedback object and the generic point;
/// an object that is not bound keeps it with its range; it binds nowhere
/// again.
#[test]
fn a_deleted_buffer_stays_at_the_points_of_unbound_objects() {
    check(&["tf-deleted-buffer"]);
}

/// Probe case `deleted-attachments`: a renderbuffer, a texture and a layer
/// that are deleted stay with a framebuffer that is not bound; clears and
/// draws reach them; the deleted object attaches nowhere again.
#[test]
fn deleted_images_stay_with_their_framebuffer() {
    check(&["deleted-attachments"]);
}

/// Probe cases `webgl1-sources` and `webgl1-copies`: `texSubImage2D` takes other formats than
/// the image's only from a canvas that was drawn on, without
/// `willReadFrequently`; a canvas with a lost context is
/// `INVALID_OPERATION`; the calls of a lost context make no error and
/// `COMPLETION_STATUS_KHR` is true there; a compressed level above 0 needs
/// sides that are powers of two; a copy needs only the components in the
/// source, and a normalized image clamps the values.
#[test]
fn webgl_1_sources_levels_and_copies() {
    check(&["webgl1-sources", "webgl1-copies"]);
}
