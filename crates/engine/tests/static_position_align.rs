//! The static position of an absolutely positioned box that was inline-level
//! and has no content before it on its line (M25 step 4): `text-align`,
//! `text-indent` and floats move it, as they move the content that would
//! start the line. The cases of `tools/probes/static-position-align.json` (the
//! alignments, an indent, an inline box before, nested inline boxes, a block
//! before, a float, `top` and `left`, a flex container) with the border boxes of
//! Chromium 148 (`tests/data/static-position-align.json`, three equal runs).
//! The rows of [`DEPARTURES`] differ from Chromium for a reason that the list
//! gives; a row of the list that is equal now fails the test.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Url};

use common::probe_rows::{box_row, load_cases, viewport_of};
use common::{OnePage, new_page, on_page_threads};

/// The largest difference of a number of a box.
const TOLERANCE: f64 = 0.05;

/// Rows where swb differs from Chromium: (case, label, why).
const DEPARTURES: &[(&str, &str, &str)] = &[
    (
        "static-align-center-float-right",
        "#a[1]",
        "the line's free range does not take a float of the same inline formatting context \
         into account (swb centers in the whole width)",
    ),
    (
        "static-align-rtl",
        "#a[1]",
        "`text-align: start` in a `direction: rtl` container aligns to the left in swb \
         (its lines do too)",
    ),
];

fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let html = case["html"].as_str().unwrap();
    let mut page: Page = new_page(Arc::new(OnePage::new(html)), 2, viewport_of(answers));
    page.set_javascript(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    common::settle(&mut page);
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let label = result["label"].as_str().unwrap();
        let listed = DEPARTURES
            .iter()
            .find(|(c, l, _)| *c == name && *l == label);
        match (box_row(name, row, &mut page, result, TOLERANCE), listed) {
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
fn static_positions_follow_text_align_like_chromium() {
    let cases = load_cases(
        "tools/probes/static-position-align.json",
        include_str!("data/static-position-align.json"),
    );
    assert_eq!(cases.len(), 18);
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
