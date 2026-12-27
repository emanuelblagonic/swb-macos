//! The Exif orientation of images (M25 step 4): every case of
//! `tools/probes/exif-orientation.json` (the eight orientations of JPEG and
//! PNG files, WebP and animated files, damaged and unusual Exif data,
//! backgrounds, `object-fit`, `image-orientation` and
//! `drawImage()`), with the answers of Chromium 148
//! (`tests/data/exif-orientation.json`: `swbtools probe --json --compact`,
//! three equal runs). The files are made by `tools/make_exif_cases.py`.
//!
//! A `pixels` row compares the center of each cell of 8 x 8 px of an image:
//! a JPEG decodes with a small difference (4:4:4, quality 95), a PNG exactly.
//! The rows of [`DEPARTURES`] differ from Chromium for a reason that the
//! list gives; a row of the list that is equal now fails the test.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Url};

use common::probe_rows::{CaseSite, load_cases, pixels_row, style_row_at_once, viewport_of};
use common::{CASE_PAGE, answer, new_page, on_page_threads};

/// The largest difference of a channel at the center of a cell of a JPEG
/// (two decoders round differently).
const JPEG_TOLERANCE: i32 = 12;

/// Rows where swb differs from Chromium: (case, label, why). The row is not
/// compared.
const DEPARTURES: &[(&str, &str, &str)] = &[
    (
        "exif-jpeg-two-segments",
        "#i0[1]",
        "a JPEG with two Exif segments: Chromium takes the orientation of the first, swb's \
         decoder that of the last (no real file has two)",
    ),
    (
        "exif-jpeg-two-segments",
        "[...document.images]",
        "the same file: the size of the image",
    ),
    (
        "exif-css",
        "img[3]",
        "`image-orientation: none` has no effect in Chromium 148 (measured), and swb has no \
         such property: its computed value is `from-image`",
    ),
];

/// The failures of one case.
fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let site = CaseSite::of_case(case);
    let mut page: Page = new_page(Arc::new(site), 2, viewport_of(answers));
    // The js rows need the runtime; only the script case has a script.
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    common::settle(&mut page);
    let shot = page.screenshot(true).unwrap();
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let label = result["label"].as_str().unwrap();
        let listed = DEPARTURES
            .iter()
            .find(|(c, l, _)| *c == name && label.starts_with(*l));
        let failure = match result["kind"].as_str().unwrap() {
            "pixels" => {
                let tolerance = if case["html"].as_str().unwrap().contains(".jpg") {
                    JPEG_TOLERANCE
                } else {
                    2
                };
                pixels_row(name, row, &shot, result, |_, _| Some(tolerance))
            }
            "js" => {
                let got = answer(&mut page, label);
                (got != result["value"])
                    .then(|| format!("{name} #{row} js: swb {got}, Chromium {}", result["value"]))
            }
            "style" => style_row_at_once(name, row, &mut page, result),
            other => Some(format!("{name}: unknown row kind {other}")),
        };
        match (failure, listed) {
            (Some(failure), None) => failures.push(failure),
            (None, Some((_, _, why))) => failures.push(format!(
                "{name} {label} matches Chromium now: remove it from DEPARTURES ({why})"
            )),
            _ => {}
        }
    }
    failures
}

#[test]
fn exif_orientation_probe_cases_match_chromium() {
    let cases = load_cases(
        "tools/probes/exif-orientation.json",
        include_str!("data/exif-orientation.json"),
    );
    assert_eq!(cases.len(), 7);
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answers)| move || run_case(case, answers)),
    );
    let failures: Vec<String> = runs.into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
