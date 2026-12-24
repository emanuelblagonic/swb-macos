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
//!   `drawImage` of Canvas 2D.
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
];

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
    let departures = || DEPARTURES.iter().filter(|d| d.0 == case);
    let mut failures: Vec<String> = found
        .iter()
        .filter(|(path, _, _)| !departures().any(|d| covers(d.1, path)))
        .map(|(path, swb, chrome)| format!("{case}{path}: swb {swb}, Chrome {chrome}"))
        .collect();
    for departure in departures() {
        if !found.iter().any(|(path, _, _)| covers(departure.1, path)) {
            failures.push(format!(
                "{case}{}: equals Chrome now; remove the departure",
                departure.1
            ));
        } else if path_value(swb, departure.1) != departure.2 {
            failures.push(format!(
                "{case}{}: swb gives {}, the departure says {}",
                departure.1,
                path_value(swb, departure.1),
                departure.2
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
/// video has data. The video has a box, so that its first frame is
/// converted before the resource fails (see `media_origin.rs`).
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
/// and the server sends the next one to another origin, or the reverse:
/// the video is not origin-clean, whatever the URL of its first response
/// is. Every upload of it, and of a bitmap or canvas made of it, throws a
/// `SecurityError` and sets no WebGL error. (`media_origin.rs` has the same
/// videos with Canvas 2D.)
#[cfg(feature = "media")]
#[test]
fn a_video_with_ranges_of_two_origins_is_not_uploaded() {
    use common::media_site::Detour;
    use std::sync::atomic::Ordering;
    const OTHER: &str = "http://other.test/case-1/video.webm";
    const OWN: &str = "http://main.test/case-1/video.webm";
    // One block of the byte source: the header and the first frames.
    const CUT: usize = 65_536;
    on_page_thread(|| {
        let cases = cases();
        let (case, _) = cases["video-sources"];
        let host = host();
        let files = [("video.webm", "fixtures/media/webm-vp8-vorbis.webm")];
        let s = "SecurityError";
        let refused = serde_json::json!([s, s, s, s, s, s, s, 0]);
        let orders: [(&str, Vec<Detour>); 2] = [
            (
                "video.webm",
                vec![Detour::new(("main.test", "video.webm"), 1, CUT, OTHER)],
            ),
            (
                "hop.webm",
                vec![
                    Detour::new(("other.test", "video.webm"), 1, CUT, OWN),
                    Detour::new(("main.test", "hop.webm"), 0, 0, OTHER),
                ],
            ),
        ];
        for (src, detours) in orders {
            let mut site = site_of(case, &files);
            site.detours = detours;
            let (mut page, site) = open_site(site, &host);
            let loaded = common::media_probe::evaluate(&mut page, &load_video_js(src));
            assert_eq!(loaded, serde_json::json!(true), "{src}");
            // The range after the cut was asked for, and redirected.
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while site.detours[0].seen.load(Ordering::Relaxed) < 2 {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{src}: no later range"
                );
                page.run_event_loop(Duration::from_millis(1), Duration::from_secs(1));
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(
                eventually(&mut page, UPLOADS_OF_V, &refused),
                refused,
                "{src}"
            );
            page.run_event_loop(Duration::from_millis(200), Duration::from_secs(10));
            let later = common::media_probe::evaluate(&mut page, UPLOADS_OF_V);
            assert_eq!(later, refused, "{src}");
        }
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
