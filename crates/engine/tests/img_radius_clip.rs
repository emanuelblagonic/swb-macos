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

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Url};

use common::probe_rows::{load_cases, pixels_row, viewport_of};
use common::{OnePage, new_page, on_page_threads};

/// The largest difference of a channel that counts as equal.
const TOLERANCE: i32 = 3;

/// The most points of a row that may differ by more: the pixels on the curve
/// have another coverage in swb than in Chromium.
const CURVE_POINTS: usize = 12;

fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let html = case["html"].as_str().unwrap();
    let mut page: Page = new_page(
        Arc::new(OnePage::with_data_urls(html)),
        2,
        viewport_of(answers),
    );
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    common::settle(&mut page);
    let shot = page.screenshot(true).unwrap();
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let Some(failure) = pixels_row(name, row, &shot, result, |_, _| Some(TOLERANCE)) else {
            continue;
        };
        let count: usize = failure
            .split("pixels: ")
            .nth(1)
            .and_then(|s| s.split(' ').next())
            .and_then(|s| s.parse().ok())
            .unwrap_or(usize::MAX);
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
