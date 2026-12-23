//! Canvas 2D (M18, ADR 0051): the cases of the Chromium probe
//! `tools/probes/canvas-2d.json` (108 cases) with the answers of Chromium 148
//! (`tests/data/canvas-2d.json`; three runs agree byte for byte).
//!
//! Each case page runs in swb with scripts on in its viewport; the rows run
//! in order:
//!
//! - `js`: the case's result object `R`, compared key by key; numbers
//!   within [`NUMBER_TOLERANCE`]; the pixel lists of the probe's `D()`
//!   (`ff0000ff*3 00000000`) exactly, or per channel within the tolerance of
//!   [`LIST_TOLERANCES`] for the keys of fills under a rotation and of curves
//!   (the rasterizer of Chromium: ADR 0051 section 10);
//! - `boxes`: the border box of the canvas within [`BOX_TOLERANCE`];
//! - `pixels`: the screenshot under the canvas, each channel within
//!   [`PIXEL_TOLERANCE`].
//!
//! The keys that differ from Chromium are in [`DEPARTURES`] with their
//! reason (strokes, `measureText` and the other members that M18 does not
//! have; text in the system fonts, which Chromium hints). A departure that
//! is equal to Chromium now fails the test (the list is out of date).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, Pixmap, Url};

use common::probe_rows::{self, CaseSite, load_cases, viewport_of};
use common::{CASE_PAGE, answer, new_page, on_page_threads};

/// The largest difference of a number of a `js` row.
const NUMBER_TOLERANCE: f64 = 1e-6;

/// The largest difference of an edge of a `boxes` row.
const BOX_TOLERANCE: f64 = 0.5;

/// The largest difference of a channel of a `pixels` row: the CSS scaling of
/// a canvas with `image-rendering: auto` is bilinear in both browsers, with
/// their own rounding.
const PIXEL_TOLERANCE: i32 = 2;

/// Pixel lists of `js` rows compared per premultiplied channel: (case, key,
/// largest difference). The values are the largest differences that the
/// run measured (`SWB_TOL0=1`, which sets every tolerance to 0 and prints
/// every key that differs); a key that is not listed is exact. Key `*`:
/// every key of the case.
///
/// - Curves: Chromium's arcs are polygons whose pixels differ from the
///   regular polygon of swb's flattening (`swb_canvas` `path.rs`, ADR 0051
///   section 10): its circles of radius 3.5 are squarer (up to 81 levels of
///   alpha at an edge pixel), and its polygon is not symmetric between the
///   top and the bottom of a circle.
/// - Sloped edges of fills: 16 sub-scanlines against Chromium's
///   supersampling (up to 15 levels).
/// - Fills and images under a rotation or a shear: swb's coverage is the
///   exact area, Chromium's is supersampled (`swb_canvas` `coverage.rs`,
///   `image.rs`).
const LIST_TOLERANCES: &[(&str, &str, i32)] = &[
    ("path-arc", "circle_frac_center", 57),
    ("path-arc", "circle_r0_5", 9),
    ("path-arc", "circle_r1", 4),
    ("path-arc", "circle_r3_5", 81),
    ("path-arc", "circle_r5", 27),
    ("path-arc", "half", 22),
    ("path-arc", "half_ccw", 27),
    ("path-arc", "line_from_previous", 32),
    ("path-arc", "quarter", 36),
    ("path-arc", "quarter_with_center", 36),
    ("path-arc", "start_gt_end_cw", 27),
    ("path-arc", "sweep_over_2pi", 27),
    ("path-arc", "sweep_over_2pi_ccw", 27),
    ("path-arc", "three_quarters", 28),
    ("path-arc", "translucent_circle", 14),
    ("path-arc", "two_circles_evenodd", 51),
    ("path-arc", "two_circles_nonzero", 51),
    ("path-arc", "two_circles_opposite", 51),
    ("path-ellipse", "e_1x1", 4),
    ("path-ellipse", "e_3x5", 20),
    ("path-ellipse", "e_6x3", 20),
    ("path-ellipse", "e_circle", 52),
    ("path-ellipse", "e_frac", 10),
    ("path-ellipse", "e_game_shadow", 54),
    ("path-ellipse", "e_half", 22),
    ("path-ellipse", "e_half_ccw", 35),
    ("path-ellipse", "e_over_2pi", 20),
    ("path-ellipse", "e_rot45", 18),
    ("path-ellipse", "e_rot90", 25),
    ("path-ellipse", "e_rot_neg", 39),
    ("path-ellipse", "e_translucent", 8),
    ("path-clip", "arc", 27),
    ("path-clip", "rotated_clip", 4),
    ("transform-fill-rect", "path_rotated", 27),
    ("drawimage-transforms", "clip_arc", 13),
    ("path-lines-and-close", "star_evenodd", 15),
    ("path-lines-and-close", "star_nonzero", 8),
    ("path-lines-and-close", "triangle_frac", 6),
    // A circle of radius 6 on which a gradient is drawn: the 60 is the
    // circle's polygon (pixel (4, 12): alpha 188 against Chromium's 248),
    // not the gradient.
    ("gradient-linear-directions-and-transform", "on_path", 60),
    (
        "gradient-linear-directions-and-transform",
        "rotate_game_form",
        21,
    ),
    ("transform-fill-rect", "rotate45", 25),
    ("transform-fill-rect", "rotate_neg30", 28),
    ("transform-fill-rect", "setTransform_skew_y", 4),
    ("transform-fill-rect", "translucent_rotated", 1),
    ("transform-fill-rect", "order_translate_rotate", 29),
    ("drawimage-transforms", "rot45_nosmooth", 22),
    ("drawimage-transforms", "rot45_smooth", 22),
    ("drawimage-transforms", "rot30_scale", 29),
    ("drawimage-transforms", "skew", 2),
    // Text (step 4): the coverage of a glyph at a fractional position, under
    // a compression by `maxWidth` and under a gradient is one level off in
    // some pixels (swb's glyph rasterizer and Chromium's FreeType round the
    // half coverage the other way: 127 and 128; the gradient is dithered).
    ("text-fill-state-and-edge-cases", "maxwidth_narrow", 1),
    ("text-fill-state-and-edge-cases", "translate_frac", 1),
];

/// The points of `pixels` rows where swb departs from Chromium: (case,
/// point, why). A device pixel whose center falls exactly on the edge
/// between two source pixels shows the upper or left one in Chromium at most
/// such points (scale 2.5: device pixel 2 shows source pixel 0), and swb
/// always takes that one; at these points Chromium's float rounding takes
/// the other (scale 3.5 at row 262, the 481 x 301 sizes).
const PIXEL_DEPARTURES: &[(&str, [i64; 2], &str)] = &[
    (
        "canvas-css-fit-1920x1080",
        [420, 262],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-fit-1920x1080",
        [840, 262],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-fit-1920x1080",
        [1678, 262],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-fit-481x301",
        [240, 75],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-fit-481x301",
        [240, 150],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-fit-481x301",
        [240, 298],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-scale-480x300-to-481x301",
        [0, 150],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-scale-480x300-to-481x301",
        [120, 150],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-scale-480x300-to-481x301",
        [240, 150],
        "a sample on a source pixel edge",
    ),
    (
        "canvas-css-scale-480x300-to-481x301",
        [479, 150],
        "a sample on a source pixel edge",
    ),
];

/// The reason of the keys of text in the system fonts.
const SYSTEM_FONT_TEXT: &str = "system fonts: hinted glyphs and the `top` baseline of Chromium";

/// The reason of the hash keys of text at a fractional x.
const TEXT_COVERAGE: &str = "glyph coverage at a fractional x: one level off in some pixels";

/// The reason of the keys of `drawImage` with a `globalAlpha` below 1 that
/// are a level off in some cells.
const ALPHA_IMAGE: &str = "globalAlpha on an image (one level off)";

/// The cases (key `*`) and keys of `R` that differ from Chromium in swb, with
/// the reason.
const DEPARTURES: &[(&str, &str, &str)] = &[
    // `globalAlpha` on an image: Chromium's arithmetic differs by operation
    // and is not one formula (`swb_canvas` `image.rs`, `alpha_plan`): the
    // `f32` family and `source-over` are close (a coverage of
    // `round(ga * 255)`), 14 operations are equal at 0.5, and the rest are off
    // by one level in some cells.
    ("composite-source-over", "image_alpha50", ALPHA_IMAGE),
    ("composite-source-in", "image_alpha50", ALPHA_IMAGE),
    ("composite-source-out", "image_alpha50", ALPHA_IMAGE),
    ("composite-destination-in", "image_alpha50", ALPHA_IMAGE),
    ("composite-destination-atop", "image_alpha50", ALPHA_IMAGE),
    (
        "composite-color-dodge",
        "image_alpha50",
        "one cell: Chromium's approximate reciprocal",
    ),
    (
        "drawimage-alpha-and-composite",
        "0.1 destination-out",
        ALPHA_IMAGE,
    ),
    ("drawimage-alpha-and-composite", "0.1 lighter", ALPHA_IMAGE),
    ("drawimage-alpha-and-composite", "0.1 multiply", ALPHA_IMAGE),
    ("drawimage-alpha-and-composite", "0.1 screen", ALPHA_IMAGE),
    (
        "drawimage-alpha-and-composite",
        "0.1 source-over",
        ALPHA_IMAGE,
    ),
    ("drawimage-alpha-and-composite", "0.25 lighter", ALPHA_IMAGE),
    (
        "drawimage-alpha-and-composite",
        "0.25 multiply",
        ALPHA_IMAGE,
    ),
    ("drawimage-alpha-and-composite", "0.25 screen", ALPHA_IMAGE),
    (
        "drawimage-alpha-and-composite",
        "0.25 source-over",
        ALPHA_IMAGE,
    ),
    (
        "drawimage-alpha-and-composite",
        "0.5 source-over",
        ALPHA_IMAGE,
    ),
    ("drawimage-self-and-overlap", "self_alpha", ALPHA_IMAGE),
    // `medium`: 5 pixels of 370 one level off (the `f32` arithmetic of the
    // filter is not exactly Chromium's).
    (
        "drawimage-smoothing-quality",
        "medium scale=2",
        "medium filter: one pixel one level off",
    ),
    (
        "drawimage-smoothing-quality",
        "medium scale=4",
        "medium filter: four pixels one level off",
    ),
    // Patterns are not in M18.
    (
        "gradient-radial-errors",
        "pattern_canvas",
        "createPattern (patterns are not in M18)",
    ),
    // Text in the system fonts (`Liberation Sans`, `Serif` and `Mono` in the
    // tests): Chromium hints the glyphs, swb does not (the total ink differs
    // by up to 2.5 %, the bottom row by one), and its `top` baseline of the
    // sans and serif families is 1 or 2 px higher than the em box rule of
    // swb's (`text.rs`, `TextBaseline::offset`: the rule fits the 8 px pixel
    // font and the monospace family, whose bounding boxes are equal).
    // Every key of the case differs now (the probe draws before the web
    // font arrives, so even the Press Start keys use a system font); the
    // keys are listed so that a key that a later probe adds is checked.
    ("text-fallback-fonts", "16px monospace", SYSTEM_FONT_TEXT),
    (
        "text-fallback-fonts",
        "16px \"No Such Font\", monospace",
        SYSTEM_FONT_TEXT,
    ),
    (
        "text-fallback-fonts",
        "8px \"Press Start 2P\"",
        SYSTEM_FONT_TEXT,
    ),
    (
        "text-fallback-fonts",
        "8px \"Press Start 2P\", monospace",
        SYSTEM_FONT_TEXT,
    ),
    ("text-fallback-fonts", "16px sans-serif", SYSTEM_FONT_TEXT),
    ("text-fallback-fonts", "16px serif", SYSTEM_FONT_TEXT),
    ("text-fallback-fonts", "16px system-ui", SYSTEM_FONT_TEXT),
    (
        "text-fallback-fonts",
        "16px \"No Such Font\"",
        SYSTEM_FONT_TEXT,
    ),
    ("text-fallback-fonts", "16px Arial", SYSTEM_FONT_TEXT),
    ("text-fallback-fonts", "16px Georgia", SYSTEM_FONT_TEXT),
    (
        "text-fallback-fonts",
        "16px \"Courier New\"",
        SYSTEM_FONT_TEXT,
    ),
    (
        "text-fallback-fonts",
        "bold 16px sans-serif",
        SYSTEM_FONT_TEXT,
    ),
    ("text-fallback-fonts", "italic 16px serif", SYSTEM_FONT_TEXT),
    ("text-fallback-fonts", "12px cursive", SYSTEM_FONT_TEXT),
    ("text-fallback-fonts", "12px fantasy", SYSTEM_FONT_TEXT),
    ("font-loading-states", "drawn_before_load", SYSTEM_FONT_TEXT),
    // `measureText` is not in M18.
    (
        "text-fill-state-and-edge-cases",
        "measure",
        "measureText (not in M18)",
    ),
    // The hash of a text at a fractional x: the bounding box is equal; the
    // glyph coverage is one level off in some pixels (the half coverage
    // rounds 127 against FreeType's 128).
    ("text-align-baseline-positions", "x 10.25", TEXT_COVERAGE),
    ("text-align-baseline-positions", "x 10.4", TEXT_COVERAGE),
    ("text-align-baseline-positions", "x 10.5", TEXT_COVERAGE),
    ("text-align-baseline-positions", "x 10.6", TEXT_COVERAGE),
    ("text-align-baseline-positions", "x 10.75", TEXT_COVERAGE),
    (
        "text-align-baseline-positions",
        "center_frac",
        TEXT_COVERAGE,
    ),
    // The defaults of the shadow members (not in M18 or M19; the stroke
    // members exist since M19 step 2).
    (
        "fillstyle-keeps-old-on-invalid-and-default",
        "default",
        "shadowBlur, shadowColor and shadowOffsetX (no shadows)",
    ),
    // One cell of 64: Chromium divides with an approximate reciprocal in
    // `color-dodge` (224.49 becomes 225 there); swb divides exactly
    // (`swb_canvas::composite`, unit test `fills_composite_as_in_chromium`).
    (
        "composite-color-dodge",
        "fill",
        "one cell: Chromium's approximate reciprocal",
    ),
    (
        "composite-color-dodge",
        "put_dst",
        "one cell: Chromium's approximate reciprocal",
    ),
    // The system color `Highlight`: swb's table (`swb_style`, the CSS
    // value) has #b5d5ff; Chromium's canvas parser gives rgba(0, 65, 198,
    // 0.8).
    (
        "fillstyle-parse-and-serialize",
        "Highlight",
        "the system color Highlight",
    ),
    // Chromium scales a canvas up with `image-rendering: auto` by a filter
    // other than bilinear (2 x 2 to 6 x 6: 175 where bilinear gives 170);
    // swb draws it bilinear, as images.
    (
        "canvas-css-render-2x2-to-6x6-auto",
        "pixels",
        "Chromium's filter for scaling up",
    ),
    // No WebGL and no `bitmaprenderer` (not in M18), so a canvas that asked
    // for WebGL gets a 2D context; and the members of later steps are not on
    // the prototype yet.
    (
        "canvas-getcontext",
        "unknown webgl",
        "no WebGL (not in M18)",
    ),
    (
        "canvas-getcontext",
        "unknown webgl2",
        "no WebGL (not in M18)",
    ),
    (
        "canvas-getcontext",
        "unknown bitmaprenderer",
        "no ImageBitmapRenderingContext (not in M18)",
    ),
    (
        "canvas-getcontext",
        "unknown experimental-webgl",
        "no WebGL (not in M18)",
    ),
    (
        "canvas-getcontext",
        "after_webgl_2d",
        "no WebGL (not in M18)",
    ),
    (
        "canvas-getcontext",
        "proto",
        "`measureText`, `createPattern`, `roundRect`, shadows, filters and the text styles besides the four of M18 step 4",
    ),
    ("canvas-getcontext", "toBlob_exists", "toBlob (not in M18)"),
    (
        "canvas-getcontext",
        "transferControl",
        "OffscreenCanvas (not in M18)",
    ),
    (
        "canvas-getcontext",
        "captureStream",
        "captureStream (not in M18)",
    ),
];

/// The page of `case`, loaded in virtual time. The image of
/// `drawimage-image-element` is a `data:` URL.
fn open(case: &Value, results: &Value) -> Page {
    let site = CaseSite::of_case(case).with_data_urls();
    let mut page = new_page(Arc::new(site), 2, viewport_of(results));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// The pixels of a list of the probe's `D()`: `rrggbbaa` words, runs as
/// `word*count`.
fn expand(list: &str) -> Option<Vec<[i32; 4]>> {
    let mut out = Vec::new();
    for word in list.split(' ') {
        let (hex, count) = match word.split_once('*') {
            Some((hex, count)) => (hex, count.parse::<usize>().ok()?),
            None => (word, 1),
        };
        if hex.len() != 8 {
            return None;
        }
        let px = [0, 2, 4, 6].map(|i| i32::from_str_radix(&hex[i..i + 2], 16).unwrap_or(-999));
        out.extend(std::iter::repeat_n(px, count));
    }
    Some(out)
}

/// True if `got` equals `want`: numbers within [`NUMBER_TOLERANCE`], pixel
/// lists within `list_tolerance` per channel.
fn same(got: &Value, want: &Value, list_tolerance: i32) -> bool {
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() <= NUMBER_TOLERANCE
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y, list_tolerance))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && b.iter()
                    .all(|(k, v)| a.get(k).is_some_and(|g| same(g, v, list_tolerance)))
        }
        (Value::String(swb), Value::String(chromium)) if swb != chromium && list_tolerance > 0 => {
            // Compared premultiplied: the straight color of a pixel of
            // alpha 1 is coarse.
            let premultiplied = |px: &[i32; 4]| {
                [
                    px[0] * px[3] / 255,
                    px[1] * px[3] / 255,
                    px[2] * px[3] / 255,
                    px[3],
                ]
            };
            match (expand(swb), expand(chromium)) {
                (Some(ours), Some(theirs)) => {
                    ours.len() == theirs.len()
                        && ours.iter().zip(&theirs).all(|(one, other)| {
                            let (one, other) = (premultiplied(one), premultiplied(other));
                            one.iter()
                                .zip(&other)
                                .all(|(u, v)| (u - v).abs() <= list_tolerance)
                        })
                }
                _ => false,
            }
        }
        _ => got == want,
    }
}

/// The departure of `key` of `case` (or of the whole case), if listed.
fn departure(case: &str, key: &str) -> Option<usize> {
    DEPARTURES
        .iter()
        .position(|(c, k, _)| *c == case && (*k == "*" || *k == key))
}

/// The outcome of one case: failures, and the departures that still differ.
struct Outcome {
    failures: Vec<String>,
    departing: Vec<usize>,
    /// The indices of the points of [`PIXEL_DEPARTURES`] that still differ.
    departing_points: Vec<usize>,
}

/// Notes a value that differs from Chromium's (`differs`): the departure
/// that it is, or a failure.
fn note(
    out: &mut Outcome,
    departure: Option<usize>,
    differs: bool,
    failure: impl FnOnce() -> String,
) {
    if !differs {
        return;
    }
    match departure {
        Some(d) => out.departing.push(d),
        None => out.failures.push(failure()),
    }
}

/// Compares the result object of a `js` row key by key.
fn js_row(name: &str, row: usize, got: &Value, want: &Value, out: &mut Outcome) {
    let Some(want_keys) = want.as_object() else {
        let differs = !same(got, want, 0);
        note(out, departure(name, "R"), differs, || {
            format!("{name} #{row} js R: swb {got}, Chromium {want}")
        });
        return;
    };
    for (key, value) in want_keys {
        let tolerance = LIST_TOLERANCES
            .iter()
            .find(|(c, k, _)| *c == name && (*k == key.as_str() || *k == "*"))
            .map_or(0, |t| t.2);
        // `SWB_TOL0=1`: every tolerance is 0, so that the failures list every
        // key that differs (the measurement of the table above).
        let tolerance = if std::env::var_os("SWB_TOL0").is_some() {
            0
        } else {
            tolerance
        };
        let g = got.get(key).unwrap_or(&Value::Null);
        let differs = !same(g, value, tolerance);
        note(out, departure(name, key), differs, || {
            format!("{name} #{row} js R.{key}: swb {g}, Chromium {value}")
        });
    }
}

/// The outcome of one case.
fn run_case(case: &Value, results: &Value) -> Outcome {
    let name = case["name"].as_str().unwrap();
    let mut page = open(case, results);
    let rows = results["results"].as_array().unwrap();
    let mut out = Outcome {
        failures: Vec::new(),
        departing: Vec::new(),
        departing_points: Vec::new(),
    };
    let mut shot: Option<Pixmap> = None;
    for (row, result) in rows.iter().enumerate() {
        match result["kind"].as_str().unwrap() {
            "js" => {
                shot = None;
                let expression = result["label"].as_str().unwrap();
                let got = answer(&mut page, expression);
                js_row(name, row, &got, &result["value"], &mut out);
            }
            "boxes" => {
                let failure = probe_rows::box_row(name, row, &mut page, result, BOX_TOLERANCE);
                record(name, "boxes", failure, &mut out);
            }
            "pixels" => {
                let pixmap = shot.get_or_insert_with(|| page.screenshot(true).unwrap());
                // The probe tool rounds the corner of the area half to even
                // (Python's `round`): a canvas at y = 0.5 has its area at 0.
                let mut result = result.clone();
                for i in 0..2 {
                    let v = result["area"][i].as_f64().unwrap().round_ties_even();
                    result["area"][i] = Value::from(v);
                }
                for (i, d) in PIXEL_DEPARTURES.iter().enumerate() {
                    let differs = d.0 == name
                        && probe_rows::pixels_row(name, row, pixmap, &result, |point, _| {
                            (point == d.1).then_some(PIXEL_TOLERANCE)
                        })
                        .is_some();
                    if differs {
                        out.departing_points.push(i);
                    }
                }
                let failure = probe_rows::pixels_row(name, row, pixmap, &result, |point, _| {
                    let departs = PIXEL_DEPARTURES.iter().any(|d| d.0 == name && d.1 == point);
                    (!departs).then_some(PIXEL_TOLERANCE)
                });
                record(name, "pixels", failure, &mut out);
            }
            other => out
                .failures
                .push(format!("{name} #{row}: unknown kind {other}")),
        }
    }
    out
}

/// Records the failure of a row of kind `kind`, or the departure that it is.
fn record(name: &str, kind: &str, failure: Option<String>, out: &mut Outcome) {
    match (departure(name, kind), failure) {
        (Some(d), Some(_)) => out.departing.push(d),
        (None, Some(f)) => out.failures.push(f),
        _ => {}
    }
}

#[test]
fn canvas_2d_probe_cases_match_chromium_but_the_departures() {
    let cases = load_cases(
        "tools/probes/canvas-2d.json",
        include_str!("data/canvas-2d.json"),
    );
    let mut failures = Vec::new();
    let mut departing = vec![false; DEPARTURES.len()];
    let mut departing_points = vec![false; PIXEL_DEPARTURES.len()];
    let mut equal = 0;
    for chunk in cases.chunks(24) {
        let runs = on_page_threads(
            chunk
                .iter()
                .map(|&(case, results)| move || run_case(case, results)),
        );
        for outcome in runs {
            if outcome.failures.is_empty() && outcome.departing.is_empty() {
                equal += 1;
            }
            failures.extend(outcome.failures);
            for d in outcome.departing {
                departing[d] = true;
            }
            for d in outcome.departing_points {
                departing_points[d] = true;
            }
        }
    }
    eprintln!(
        "canvas-2d.json: {equal} of {} cases equal to Chromium",
        cases.len()
    );
    let fixed: Vec<String> = DEPARTURES
        .iter()
        .zip(&departing)
        .filter(|(_, d)| !**d)
        .map(|((c, k, _), _)| format!("{c} {k}"))
        .chain(
            PIXEL_DEPARTURES
                .iter()
                .zip(&departing_points)
                .filter(|(_, d)| !**d)
                .map(|((c, p, _), _)| format!("{c} {p:?}")),
        )
        .collect();
    assert!(
        failures.is_empty() && fixed.is_empty(),
        "rows that differ ({}):\n{}\ndepartures that are equal to Chromium now: {fixed:?}",
        failures.len(),
        failures.join("\n")
    );
}

/// The frame of the voxel game without WebGL (M23 step 8c): an opaque
/// canvas over the whole viewport (the WebGL canvas `#world`, drawn 1:1 at
/// scale 1 and scaled 1.6 times with bilinear filtering at scale 2), a
/// transparent one over it drawn 1:1 with `image-rendering: pixelated`
/// (`#fx`), and a small HUD with `drop-shadow` filters, as
/// `fixtures/js/sunvale` has them.
const VOXEL_FRAME_PAGE: &str = "<!doctype html><style>
body{margin:0;overflow:hidden;background:#85ceff;font:20px/1.2 monospace;color:white}
canvas{image-rendering:pixelated}
#world,#fx,#hud{position:fixed;inset:0;width:100%;height:100%}
#world{image-rendering:auto}
#hud{text-shadow:0 3px #142033,1px 1px #142033}
#hearts{position:absolute;left:20px;top:20px;display:flex;gap:3px;filter:drop-shadow(0 2px 0 #11192f70)}
#hearts i{width:24px;height:22px;background:#e0334a;border-radius:6px}
#reticle{position:absolute;left:50%;top:50%;width:21px;height:21px;transform:translate(-50%,-50%);
 filter:drop-shadow(0 1px 1px #0e162a) drop-shadow(0 0 1px #142135)}
#reticle:before,#reticle:after{content:'';position:absolute;background:white}
#reticle:before{width:100%;height:3px;top:9px}
#reticle:after{width:3px;height:100%;left:9px}
#bar{position:absolute;bottom:20px;left:50%;transform:translateX(-50%);display:flex;gap:4px;padding:5px;
 background:#111b2cbb;border-radius:12px;box-shadow:0 4px #0d142888}
.slot{width:56px;height:56px;border:2px solid #b5cbe35e;border-radius:6px;display:grid;place-items:center;
 background:linear-gradient(#263346a6,#41536d88)}
.slot b{width:70%;height:70%;background:#7a5;filter:drop-shadow(1px 3px 0 #0d162580)}
</style>
<canvas id=world></canvas><canvas id=fx></canvas>
<div id=hud><div id=hearts><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i><i></i></div>
<div id=reticle></div><div id=bar><div class=slot><b></b></div><div class=slot><b></b></div>
<div class=slot><b></b></div><div class=slot><b></b></div><div class=slot><b></b></div>
<div class=slot><b></b></div><div class=slot><b></b></div><div class=slot><b></b></div>
<div class=slot>9</div></div></div>
<script>
const W = innerWidth, H = innerHeight, dpr = Math.min(devicePixelRatio, 2);
const q = Math.min(dpr, 1600 / W, 1200 / H);
world.width = Math.round(W * q); world.height = Math.round(H * q);
fx.width = Math.round(W * dpr); fx.height = Math.round(H * dpr);
const w = world.getContext('2d', {alpha: false}), f = fx.getContext('2d');
const tile = w.createImageData(64, 64);
let seed = 7;
for (let i = 0; i < tile.data.length; i += 4) {
  seed = (seed * 1103515245 + 12345) % 2147483648;
  tile.data[i] = seed & 255; tile.data[i + 1] = (seed >> 8) & 255;
  tile.data[i + 2] = (seed >> 16) & 255; tile.data[i + 3] = 255;
}
for (let y = 0; y < world.height; y += 64) {
  for (let x = 0; x < world.width; x += 64) w.putImageData(tile, x, y);
}
function frame(n) {
  w.putImageData(tile, (n * 64) % world.width, 64);
  f.setTransform(1, 0, 0, 1, 0, 0);
  f.clearRect(0, 0, fx.width, fx.height);
  f.setTransform(dpr, 0, 0, dpr, 0, 0);
  f.fillStyle = 'rgba(230, 190, 140, 0.9)';
  f.fillRect(W * 0.7 + n, H * 0.62, W * 0.16, H * 0.4);
  f.fillStyle = 'rgba(255, 255, 255, 0.25)';
  f.fillRect(0, 0, W, H * 0.05);
}
frame(0);
</script>";

/// Renders `SWB_VOXEL_FRAMES` frames (3 by default) of [`VOXEL_FRAME_PAGE`]
/// at 1280 x 720 CSS px and the scale `SWB_VOXEL_SCALE` (1 by default), as
/// the window does in the game: each frame redraws both canvases, and the
/// window rasters the whole page; `SWB_VOXEL_PNG` names a file for the last
/// frame. A reproduction for callgrind (M23 step 8c), not a check: `valgrind
/// --tool=callgrind --collect-atstart=no --toggle-collect='*Page*render_update*'
/// <the release test binary> --ignored voxel_frame` (`cargo test --release -p
/// swb-engine --test canvas_2d --no-run` prints the binary's path). The page
/// sets itself up with little script, so that the script limits do not cut it
/// short under valgrind.
#[test]
#[ignore = "a reproduction for profiles"]
fn voxel_frame_reproduction() {
    use common::{Site, finish_loading, new_page_at_scale};
    let scale: f32 = std::env::var("SWB_VOXEL_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    let frames: u32 = std::env::var("SWB_VOXEL_FRAMES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    let site = Site::new("voxel-frame");
    let view = swb_engine::Size::new(1280.0, 720.0);
    let mut page = new_page_at_scale(Arc::new(swb_net::NetworkFetcher::new()), 2, view, scale);
    page.set_javascript(true);
    page.set_paints_frames(true);
    page.navigate(site.page("page.html", VOXEL_FRAME_PAGE));
    finish_loading(&mut page, Duration::from_secs(20));
    let (width, height) = swb_engine::device_size(page.viewport(), page.scale()).unwrap();
    let mut target = Pixmap::new(width, height).unwrap();
    page.render(&mut target);
    for n in 1..=frames {
        answer(&mut page, &format!("frame({n}), 1"));
        let damage = page.render_update(&mut target);
        assert!(damage.full, "frame {n} rasters the whole page");
    }
    // The opaque canvas covers the page's background (#85ceff).
    let corner = target.pixel(1, height - 2).unwrap();
    assert_ne!(
        (corner.red(), corner.green(), corner.blue()),
        (0x85, 0xce, 0xff)
    );
    if let Ok(path) = std::env::var("SWB_VOXEL_PNG") {
        target.save_png(path).unwrap();
    }
}
