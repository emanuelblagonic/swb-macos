//! SVG `<text>` and stroke dashes in inline SVG (M17 step 2, ADR 0050): every
//! case of the Chromium probes `tools/probes/svg-text.json` (55 cases) and
//! `tools/probes/svg-dash.json` (96 cases), with the answers of Chromium 148
//! (`tests/data/svg-text.json` and `svg-dash.json`: `swbtools probe --json
//! --compact`, three equal runs).
//!
//! Each case page runs in swb with scripts on (the pages have none) and the
//! test checks its rows:
//!
//! - `ink`: the sum of the darkness of the pixels of the area of a
//!   full-page screenshot within 1.5 % (dashes) or 4 % (text; at least 2
//!   units), and each edge of the box of the pixels that are not white
//!   within 1 px;
//! - `pixels`: the colors at the points; a channel differs by at most
//!   [`PIXEL_TOLERANCE`] (anti-aliasing: tiny-skia resolves coverage in
//!   quarters of a pixel along an edge) at a point that Chromium paints
//!   partly, and by at most 20 at a point with a solid color;
//! - `js`: the value of the expression (`getBBox()` lists, the length of a
//!   circle); numbers within [`NUMBER_TOLERANCE`];
//! - `style` and `boxes`: the computed value, and the border box within 0.5
//!   px.
//!
//! The departures, each with its reason, are in [`DEPARTURES`] (rows that
//! differ from Chromium's: a row of the list that is equal now fails the
//! test) and in the notes of the case list of `docs/milestone-records.md` (M17
//! "Step 2 results").
//!
//! The pages are served from memory; the test fonts are bundled.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Pixmap, Size, Url};

use common::probe_rows::{self, box_row, load_cases, style_row_at_once, viewport_of};
use common::{OnePage, answer, new_page, on_page_threads};

/// The largest difference of one channel at a point that Chromium paints
/// partly (an edge), out of 255: a quarter of the coverage. The end of a dash
/// or of a glyph that falls inside a pixel gets a different coverage.
const PIXEL_TOLERANCE: i32 = 56;

/// The largest difference of a number of a `js` row (a length).
const NUMBER_TOLERANCE: f64 = 0.06;

/// The largest difference of a number of a box (`getBBox()`,
/// `getBoundingClientRect()`): the height of a text box differs by up to 1
/// from Chromium's where a glyph reaches below the descent, and widths by
/// up to 1 where the last glyph overhangs.
const BOX_TOLERANCE: f64 = 1.05;

/// The largest relative difference of the ink of a row, for the dashes
/// (exact shapes) and for text (glyph rasterization: swb's text has about 2
/// % more ink than Chromium's, in HTML too).
const DASH_INK_TOLERANCE: f64 = 0.015;
const TEXT_INK_TOLERANCE: f64 = 0.04;
/// The smallest allowed difference of ink, in pixels of full ink.
const INK_FLOOR: f64 = 0.5;

/// The rows where swb departs from Chromium on purpose: (case, row, why).
/// The row is not compared.
const DEPARTURES: &[(&str, usize, &str)] = &[
    // The text API of `SVGTextContentElement` is not implemented.
    ("text-anchor-start", 2, "getComputedTextLength() is missing"),
    (
        "text-anchor-middle",
        2,
        "getComputedTextLength() is missing",
    ),
    ("text-anchor-end", 2, "getComputedTextLength() is missing"),
    (
        "text-letter-word-spacing",
        2,
        "getComputedTextLength() is missing",
    ),
    ("text-whitespace", 2, "getComputedTextLength() is missing"),
    ("text-kerning", 1, "getComputedTextLength() is missing"),
    ("viewbox-scaling", 3, "getComputedTextLength() is missing"),
    ("text-x-y-lists", 2, "getStartPositionOfChar() is missing"),
    (
        "text-empty-and-entities",
        2,
        "getNumberOfChars() is missing",
    ),
    ("text-api", 0, "the text API is missing"),
    (
        "clock-ring-circumference-api",
        0,
        "getTotalLength() of a circle: swb measures 64 chords per curve (691.23 for r = 110), Chromium 690.46",
    ),
    (
        "clock-ring-circumference-api",
        1,
        "getPointAtLength() is missing",
    ),
    // Properties that swb does not have.
    (
        "text-anchor-rtl",
        0,
        "`direction: rtl` does not reverse the anchor",
    ),
    (
        "text-anchor-rtl",
        1,
        "`direction: rtl` does not reverse the anchor",
    ),
    ("text-kerning", 0, "`font-kerning: none` is not supported"),
    (
        "text-decoration",
        0,
        "text decoration is not drawn in SVG text",
    ),
    (
        "paint-fill-stroke-order",
        0,
        "`paint-order` is not supported",
    ),
    (
        "paint-fill-stroke-order",
        1,
        "`paint-order` is not supported",
    ),
    (
        "paint-gradient-fill",
        0,
        "paint servers (gradients) are not supported in inline SVG",
    ),
    (
        "text-rotate-attr",
        0,
        "the `rotate` attribute of text is not supported",
    ),
    (
        "text-rotate-attr",
        1,
        "the `rotate` attribute of text is not supported",
    ),
    (
        "text-computed-properties",
        0,
        "`alignment-baseline`, `baseline-shift`, `font-kerning`, `text-rendering` and `writing-mode` are not properties of swb",
    ),
    (
        "alignment-baseline-and-shift",
        0,
        "`alignment-baseline` and `baseline-shift` are not supported",
    ),
    (
        "alignment-baseline-and-shift",
        1,
        "`alignment-baseline` and `baseline-shift` are not supported; a `<tspan>` has no box",
    ),
    ("text-tspan-styles", 1, "a `<tspan>` has no box"),
    // The baseline of a text.
    (
        "dominant-baseline-inherited",
        0,
        "`dominant-baseline` of a `<tspan>` is not used: the first piece gives the baseline of the whole text",
    ),
    (
        "dominant-baseline-inherited",
        1,
        "`dominant-baseline` of a `<tspan>` is not used",
    ),
    (
        "dominant-baseline-multiline-tspan",
        0,
        "the baseline of a text with spans of several sizes is that of the first span",
    ),
    (
        "dominant-baseline-multiline-tspan",
        1,
        "the baseline of a text with spans of several sizes is that of the first span",
    ),
    // Rasterization and metrics.
    (
        "dominant-baseline-sizes",
        0,
        "text of 10 px: swb's unhinted outline has a row more of faint ink",
    ),
    (
        "dominant-baseline-sizes",
        1,
        "text of 13 px: swb's unhinted outline has a row more of faint ink (4.2 % more ink; hidden by the old floor of 2 units)",
    ),
    (
        "font-css",
        1,
        "the box of Chromium includes the overhang of the ink of an italic glyph (+1.4 px); swb's is the advance",
    ),
    (
        "viewbox-scaling",
        1,
        "Chromium measures the font at the scaled size (the metrics round at the device size)",
    ),
    // The end of a dash on a circle.
    (
        "clock-ring-r110-fraction-0_25",
        0,
        "Chromium's circle is 0.1 % shorter, so a dash ends up to 0.2 px later",
    ),
    (
        "clock-ring-r85-fraction-0_25",
        0,
        "Chromium's circle is 0.16 % shorter, so a dash ends up to 0.2 px later",
    ),
];

/// A page that shows `html`, loaded, in a viewport of `size`.
fn open(html: &str, size: Size) -> Page {
    let mut page = new_page(Arc::new(OnePage::with_data_urls(html)), 2, size);
    page.set_javascript(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

/// The failure of an `ink` row. The floor of half a pixel of full ink lets an
/// area without ink (0 in both browsers) pass; it is too small to hide a
/// missing glyph.
fn ink_row(
    case: &str,
    row: usize,
    pixmap: &Pixmap,
    result: &Value,
    tolerance: f64,
) -> Option<String> {
    probe_rows::ink_row(case, row, pixmap, result, tolerance, INK_FLOOR)
}

/// The failure of a `pixels` row.
fn pixels_row(case: &str, row: usize, pixmap: &Pixmap, result: &Value) -> Option<String> {
    probe_rows::pixels_row(case, row, pixmap, result, |_, want| {
        let solid = want.iter().all(|&c| c == 0 || c == 255) && want[0] == want[1];
        // A point that Chromium leaves white or paints solid next to an edge
        // may get up to 1/16 of the coverage of the edge in swb.
        Some(if solid { 20 } else { PIXEL_TOLERANCE })
    })
}

/// True if `a` and `b` are equal; numbers within `tolerance`; a string that
/// is JSON counts as the value that it holds.
fn same(a: &Value, b: &Value, tolerance: f64) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= tolerance
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b, tolerance))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, a)| y.get(k).is_some_and(|b| same(a, b, tolerance)))
        }
        (Value::String(x), Value::String(y)) => {
            match (
                serde_json::from_str::<Value>(x),
                serde_json::from_str::<Value>(y),
            ) {
                (Ok(x), Ok(y)) if x.is_array() || x.is_number() || x.is_object() => {
                    same(&x, &y, tolerance)
                }
                _ => x == y,
            }
        }
        _ => a == b,
    }
}

/// The failure of a `js` row.
fn js_row(case: &str, row: usize, page: &mut Page, result: &Value) -> Option<String> {
    let expression = result["label"].as_str().unwrap();
    let got = answer(page, expression);
    let tolerance =
        if expression.contains("getBBox") || expression.contains("getBoundingClientRect") {
            BOX_TOLERANCE
        } else {
            NUMBER_TOLERANCE
        };
    (!same(&got, &result["value"], tolerance)).then(|| {
        format!(
            "{case} #{row} js {expression}: swb {got}, Chromium {}",
            result["value"]
        )
    })
}

fn run_case(case: &Value, results: &Value, ink_tolerance: f64) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let mut page = open(case["html"].as_str().unwrap(), viewport_of(results));
    let pixmap = page.screenshot(true).unwrap();
    let mut failures = Vec::new();
    for (row, result) in results["results"].as_array().unwrap().iter().enumerate() {
        let departure = DEPARTURES.iter().find(|d| d.0 == name && d.1 == row);
        let failure = match result["kind"].as_str().unwrap() {
            "ink" => ink_row(name, row, &pixmap, result, ink_tolerance),
            "pixels" => pixels_row(name, row, &pixmap, result),
            "js" => js_row(name, row, &mut page, result),
            "style" => style_row_at_once(name, row, &mut page, result),
            "boxes" => box_row(name, row, &mut page, result, 0.5),
            // The line fragments of `getClientRects()` of a `<text>` are
            // not measured.
            "rects" => None,
            other => Some(format!("{name} #{row}: unknown kind {other}")),
        };
        match (failure, departure) {
            (failure, None) => failures.extend(failure),
            // A row of the list differs from Chromium's: as expected.
            (Some(_), Some(_)) => {}
            (None, Some(d)) => failures.push(format!(
                "{name} #{row}: the row is equal to Chromium's now; remove it from DEPARTURES ({})",
                d.2
            )),
        }
    }
    failures
}

fn run_file(probe: &str, answers: &'static str, ink_tolerance: f64) {
    let cases = load_cases(probe, answers);
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, results)| move || run_case(case, results, ink_tolerance)),
    );
    let failures: Vec<String> = runs.into_iter().flatten().collect();
    assert!(
        failures.is_empty(),
        "{} rows differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn svg_text_probe_cases_match_chromium() {
    run_file(
        "tools/probes/svg-text.json",
        include_str!("data/svg-text.json"),
        TEXT_INK_TOLERANCE,
    );
}

#[test]
fn svg_dash_probe_cases_match_chromium() {
    run_file(
        "tools/probes/svg-dash.json",
        include_str!("data/svg-dash.json"),
        DASH_INK_TOLERANCE,
    );
}
