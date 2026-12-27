//! `border-radius` clips the content of an `<img>` (M25 step 4): the cases of
//! `tools/probes/img-radius-clip.json` (17 images of 100 x 60 px with a
//! marked corner each: plain, circular, one radius for each corner, with
//! border and padding, with `object-fit`, scaled, rotated and translucent)
//! with the colors of a point every 6 px of each box, answers of Chromium
//! 148 in `tests/data/img-radius-clip.json` (three equal runs).
//!
//! A channel may differ by [`TOLERANCE`] levels; a few points at the curve
//! may differ more (anti-aliasing), at most [`CURVE_POINTS`] in a row.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use serde_json::Value;

use common::probe_rows::{case_screenshot, load_cases, pixels_row_count};
use common::{OnePage, on_page_threads};

/// The largest difference of a channel that counts as equal.
const TOLERANCE: i32 = 3;

/// The most points of a row that may differ by more: the pixels on the curve
/// have another coverage in swb than in Chromium.
const CURVE_POINTS: usize = 12;

fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let html = case["html"].as_str().unwrap();
    let shot = case_screenshot(OnePage::with_data_urls(html), answers);
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let Some((count, failure)) =
            pixels_row_count(name, row, &shot, result, |_, _| Some(TOLERANCE))
        else {
            continue;
        };
        if count > CURVE_POINTS {
            failures.push(format!("{} {failure}", result["label"]));
        }
    }
    failures
}

#[test]
fn rounded_corners_clip_the_content_of_an_image() {
    let cases = load_cases(
        "tools/probes/img-radius-clip.json",
        include_str!("data/img-radius-clip.json"),
    );
    assert_eq!(cases.len(), 1);
    let failures: Vec<String> = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answers)| move || run_case(case, answers)),
    )
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
