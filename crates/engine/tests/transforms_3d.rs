//! 3D transforms (M28 step 7, ADR 0077 section 10): every case of the Chromium probe
//! `tools/probes/transforms-3d.json`, with the answers of Chromium 148 in
//! `tests/data/transforms-3d.json` (`swbtools probe --json --compact`, three equal runs).
//!
//! - `g-*` cases: the grammar, `element.style`, `getComputedStyle` (`matrix3d()`) and
//!   `CSS.supports` of the 3D transform functions, `translate`, `rotate` and `scale` in 3D,
//!   `perspective`, `perspective-origin`, `transform-style`, `backface-visibility` and the z
//!   part of `transform-origin`, with the `-webkit-` names.
//! - `geo-*`: `getBoundingClientRect()`, `getClientRects()`, `elementFromPoint()`, the
//!   containing blocks and the scrollable overflow of boxes in 3D (the cases of the fork,
//!   measured again).
//! - `px-*`: the colors at points of planes in the order of their depth, flipped cards with and
//!   without `backface-visibility`, cubes (also at the scales 1.25 and 2), nested 3D contexts,
//!   `perspective-origin`, a plane partly behind the eye, and the properties that flatten.
//! - `i-*`: values between 3D transforms (Web Animations that seek), a CSS transition and a
//!   registered `<transform-list>`; `d-*`: `DOMMatrix` with 3D strings.
//!
//! A point of Chromium's whose color is not one of the colors of the cases (an edge that the
//! browsers smooth in other ways) is not compared.
//!
//! [`DEPARTURES`] lists the answers of the `js` rows where swb differs (case, key in the answer,
//! Chromium's value, swb's value, reason); [`OTHER_DEPARTURES`] the `pixels` rows (case, row,
//! the number of points that differ, reason).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Pixmap, Size, Url};

use common::probe_rows::{self, CaseSite, load_cases, viewport_of};
use common::{new_page_at_scale, on_page_thread, on_page_threads, settle};

/// The answers of the `js` rows where swb differs from Chromium 148: (case, key of the answer
/// object, Chromium's value, swb's value, why). The values are JSON text.
const DEPARTURES: &[(&str, &str, &str, &str, &str)] = &[(
    "geo-boxes-and-hits",
    "card transform:rotateY(180deg);contain:paint",
    "\"f2 f2 300,300,100,100 / 300,300,100,100 preserve-3d\"",
    "\"f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d\"",
    "paint containment flattens the 3D space in swb, as the specification says (it clips); \
     Chromium 148 keeps the space, and the turned card shows its back",
)];

/// The `pixels` rows where swb differs: (case, row, points that differ, why).
const OTHER_DEPARTURES: &[(&str, usize, usize, &str)] = &[
    (
        "px-card-contain-paint",
        0,
        256,
        "paint containment flattens the card in swb (as `card ...;contain:paint` of \
         `geo-boxes-and-hits`): the front shows where Chromium shows the back",
    ),
    (
        "px-cube-scale-1.25",
        0,
        2,
        "2 of 316 points differ, both on the anti-aliased edge of a face at the scale 1.25: \
         swb's edge pixel has a coverage that differs from Chromium's, by up to 96 levels of \
         a channel ([212, 255, 159] for white; [226, 4, 33] for red)",
    ),
    (
        "px-partly-behind",
        0,
        3,
        "3 of 900 points differ, all on the anti-aliased edge of the part of the plane near \
         the eye, where a CSS px of the plane is many device px wide: swb's edge pixel has a \
         coverage that differs from Chromium's, by up to 36 levels of a channel",
    ),
];

/// The largest difference of a channel at a point.
const PIXEL_TOLERANCE: i32 = 8;

/// The colors of the cases and the white page.
const PALETTE: [[i32; 3]; 10] = [
    [255, 255, 255],
    [255, 0, 0],
    [0, 128, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
    [204, 204, 204],
    [128, 128, 128],
];

fn open(case: &Value, size: Size, scale: f32) -> Page {
    let site = CaseSite::of_case(case);
    let mut page = new_page_at_scale(Arc::new(site), 2, size, scale);
    page.set_javascript(case["javascript"].as_bool().unwrap_or(false));
    page.set_animations(case["animations"].as_bool().unwrap_or(false));
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    settle(&mut page);
    page
}

/// True if the values are equal, numbers within 0.02, also the numbers in texts (the matrices
/// of `getComputedStyle` and the rectangles of the geometry cases).
fn close(a: &Value, b: &Value) -> bool {
    probe_rows::close(a, b, 0.02, true)
}

/// The failures of a `js` row: the whole value, or each key of an object.
fn check_js(case: &str, row: usize, page: &mut Page, result: &Value) -> Vec<String> {
    probe_rows::check_js(case, row, page, result, DEPARTURES, close)
}

/// The number of points of a `pixels` row that differ, with a description of the first ones.
fn pixels_row(
    case: &str,
    row: usize,
    shot: &Pixmap,
    result: &Value,
    scale: f64,
) -> (usize, String) {
    probe_rows::pixels_row_scaled(case, row, shot, result, scale, |want| {
        PALETTE
            .iter()
            .any(|c| c[..] == want[..])
            .then_some(PIXEL_TOLERANCE)
    })
}

/// Checks the points that differ against the list of departures.
fn departure_check(
    case: &str,
    row: usize,
    differing: usize,
    text: impl FnOnce() -> String,
) -> Option<String> {
    probe_rows::departure_check(case, row, differing, text, OTHER_DEPARTURES)
}

fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let scale = case["scale"].as_f64().unwrap_or(1.0);
    let device = viewport_of(results);
    let size = Size::new(device.width / scale as f32, device.height / scale as f32);
    let mut page = open(case, size, scale as f32);
    let mut failures = Vec::new();
    for (row, result) in results["results"].as_array().unwrap().iter().enumerate() {
        match result["kind"].as_str().unwrap() {
            "js" => failures.extend(check_js(name, row, &mut page, result)),
            "pixels" => {
                let shot = page.screenshot(true).unwrap();
                let (differing, text) = pixels_row(name, row, &shot, result, scale);
                failures.extend(departure_check(name, row, differing, || text));
            }
            other => failures.push(format!("{name} #{row}: unknown kind {other}")),
        }
    }
    failures
}

#[test]
fn transforms_3d_match_chromium() {
    let cases = load_cases(
        "tools/probes/transforms-3d.json",
        include_str!("data/transforms-3d.json"),
    );
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answer)| move || run_case(case, answer)),
    );
    let failures: Vec<String> = runs.into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Hostile values: huge numbers, a plane through the eye, deep spaces, many planes in one
/// context (the fork's case; `tools/swbtools/hostile_cases/transforms_3d.py` has the larger
/// ones).
#[test]
fn hostile_3d_transforms_render_in_time() {
    on_page_thread(|| {
        let deep = "<div style='transform:rotateY(3deg) translateZ(1e9px)'>".repeat(300);
        let flat = (0..3000)
            .map(|i| format!("<b style='transform:rotateX({i}deg) translateZ({i}px)'>x</b>"))
            .collect::<Vec<_>>()
            .concat();
        let html = format!(
            "<!DOCTYPE html><style>div {{ transform-style: preserve-3d; perspective: 1px; \
             width: 99px; height: 9px; background: red }} b {{ position: absolute; \
             background: blue; backface-visibility: hidden }}</style>{deep}{flat}</div>\
             <p style='transform:matrix3d({});background:red'>x</p>\
             <p style='perspective:0;transform:perspective(1e-30px) rotateX(1e38deg)'>x</p>",
            ["1e38"; 16].join(",")
        );
        let site = CaseSite::new(html, std::collections::HashMap::new());
        let mut page = new_page_at_scale(Arc::new(site), 2, Size::new(800.0, 600.0), 1.0);
        page.navigate(Url::parse(common::CASE_PAGE).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        let started = std::time::Instant::now();
        settle(&mut page);
        page.screenshot(true).unwrap();
        assert!(started.elapsed() < Duration::from_secs(20));
    });
}
