//! Multi-column layout (M29 step 1, ADR 0079): the cases of two Chromium probes with the
//! answers of Chromium 148 (`swbtools probe --json --compact`, three equal runs).
//!
//! - `tools/probes/multi-column.json`: 406 pages of the fork swb-macos.
//! - `tools/probes/multi-column-swb.json`: the grammar and the computed values, the
//!   `-webkit-` names, page scales, containers that are flex items, table cells, floats or
//!   positioned, fixed heights, right-to-left, lists with markers, images, scripts, and
//!   Wikipedia's references at eight widths (the cases `multicol-refs-w*` of
//!   `tools/probes/wikipedia-widths.json`). The answers are in
//!   `crates/engine/tests/data/multi-column-swb.json`.
//!
//! Each row is a `js` expression that gives an object of texts. A text of rectangles
//! (`X Y WIDTH HEIGHT`, joined by ` | `) is compared number by number within
//! [`TOLERANCE`] px. [`DEPARTURES`] lists what differs, with swb's text and the reason; a
//! departure that is gone fails the test.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{load_cases, viewport_of};
use common::{CASE_PAGE, OnePage, answer, new_page_at_scale, on_page_threads};

/// Chromium's rectangles are multiples of 1/64 px, rounded to 0.01 px by the probe.
const TOLERANCE: f64 = 0.06;

/// (case, key, swb's text, why).
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "grammar-columns",
        "column-count:99999999999",
        "true ; column-count: 1e+11; ; 1e+11 ; column-count=65535 ; columns=65535 ; -webkit-column-count=65535 ; -webkit-columns=65535",
        "an integer above the limit keeps its number in the declared text",
    ),
    (
        "grammar-columns",
        "columns:100px 2 / 10px",
        "true ; columns: 100px 2 / 10px; ; 100px 2 / 10px ; column-count=2 ; column-width=100px ; columns=100px 2 ; -webkit-column-count=2 ; -webkit-column-width=100px ; -webkit-columns=100px 2",
        "`column-height` is not supported: the height is dropped",
    ),
    (
        "grammar-columns",
        "columns:2 / 0",
        "true ; columns: 2 / 0px; ; 2 / 0px ; column-count=2 ; columns=2 ; -webkit-column-count=2 ; -webkit-columns=2",
        "`column-height` is not supported: the height is dropped",
    ),
    (
        "grammar-columns",
        "columns:2 / 10px",
        "true ; columns: 2 / 10px; ; 2 / 10px ; column-count=2 ; columns=2 ; -webkit-column-count=2 ; -webkit-columns=2",
        "`column-height` is not supported: the height is dropped",
    ),
    (
        "grammar-columns",
        "columns:2 / auto",
        "true ; columns: 2 / auto; ; 2 / auto ; column-count=2 ; columns=2 ; -webkit-column-count=2 ; -webkit-columns=2",
        "the declared text keeps `/ auto`",
    ),
    (
        "grammar-columns",
        "columns:auto / 10px",
        "true ; columns: auto / 10px; ; auto / 10px",
        "`column-height` is not supported: the height is dropped",
    ),
    (
        "declared-shorthands",
        "column-rule-width:initial;column-rule-style:solid;column-rule-color:red",
        "column-rule-width: initial; column-rule-style: solid; column-rule-color: red; ;  ; initial ; solid ; red ;  ;  ;  ; ",
        "a shorthand with parts of which one is `initial` is not put together (not only for this shorthand)",
    ),
    (
        "nested-containers",
        "c1",
        "220 40 200 20",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "m",
        "0 0 420 70",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n",
        "0 40 200 30 | 220 0 200 40",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n2",
        "0 60 95 10 | 105 40 95 10",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n3",
        "105 50 95 20",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n4",
        "220 0 95 20",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n5",
        "220 20 95 20",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n6",
        "325 0 95 20",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "nested-containers",
        "n7",
        "325 20 95 20",
        "the outer balancing ends at another height: 5 px more in the first column",
    ),
    (
        "gap-too-large",
        "=scroll",
        "320 27",
        "a column without width is not scrollable overflow",
    ),
    (
        "rtl-overflow",
        "=scroll",
        "320 20",
        "the columns to the left of a right-to-left container are not scrollable overflow",
    ),
    (
        "transform-rotate",
        "x",
        "40 -10 20 100 | 150 -40 20 100",
        "each piece turns about its own origin, as swb and Chromium paint it; Chromium's rectangles use one origin for all pieces",
    ),
    (
        "transform-scale",
        "x",
        "-50 20 200 40 | 60 -10 200 40",
        "as `transform-rotate`",
    ),
    (
        "cell-strut",
        "c2",
        "40 0 40 50 | 150 0 40 50 | 260 0 40 30",
        "an empty cell is as long as its row, also when `break-inside: avoid` makes the row longer",
    ),
    (
        "abs-beyond",
        "=scroll",
        "320 110",
        "a positioned box goes on in the next column only within its containing block",
    ),
    (
        "abs-beyond",
        "a",
        "0 100 10 10",
        "a positioned box goes on in the next column only within its containing block",
    ),
    (
        "abs-beyond",
        "d",
        "40 35 10 40",
        "a positioned box goes on in the next column only within its containing block",
    ),
    (
        "abs-beyond",
        "e",
        "20 35 10 40",
        "a positioned box goes on in the next column only within its containing block",
    ),
    ("abs-tall-lines", "=scroll", "320 80", "as `abs-beyond`"),
    ("abs-tall-lines", "a", "0 0 10 80", "as `abs-beyond`"),
    ("abs-tall-lines", "a_3", "0 40 10 20", "as `abs-beyond`"),
    ("abs-tall-lines", "a_4", "0 60 10 20", "as `abs-beyond`"),
    ("abs-static-moves", "=scroll", "320 70", "as `abs-beyond`"),
    ("abs-static-moves", "a", "0 40 10 30", "as `abs-beyond`"),
    (
        "span-relative-parent",
        "x",
        "95 -30 5 5",
        "the insets do not reach a row of columns before a spanner",
    ),
    (
        "span-inline-parent",
        "a",
        "0 0 100 20 | 110 0 100 20 | 220 0 100 20 | 0 30 100 20 | 110 30 100 20 | 220 30 100 20",
        "an inline box around blocks has no empty pieces at its ends",
    ),
    (
        "float-in-lines",
        "c1",
        "30 40 10 20",
        "the lines keep the place for a float that moved to the next column",
    ),
    (
        "float-in-lines",
        "c3",
        "110 20 10 20",
        "the lines keep the place for a float that moved to the next column",
    ),
    (
        "abs-static-end",
        "=scroll",
        "320 60",
        "a static position at the end of a column stays there",
    ),
    (
        "abs-static-end",
        "a",
        "0 50 10 10",
        "a static position at the end of a column stays there",
    ),
    (
        "abs-balance",
        "a",
        "220 0 5 100",
        "the balanced height ignores a positioned box whose containing block is in the columns (ADR 0079; M29 step 3)",
    ),
    (
        "abs-balance",
        "c",
        "0 0 320 10",
        "the balanced height ignores a positioned box whose containing block is in the columns (ADR 0079; M29 step 3)",
    ),
    (
        "abs-balance",
        "w",
        "0 0 100 10 | 110 0 100 10 | 220 0 100 10",
        "the balanced height ignores a positioned box whose containing block is in the columns (ADR 0079; M29 step 3)",
    ),
    (
        "abs-balance",
        "z",
        "0 10 800 20",
        "the balanced height ignores a positioned box whose containing block is in the columns (ADR 0079; M29 step 3)",
    ),
    ("abs-badge", "b1", "95 15 5 30", "as `abs-balance`"),
    ("abs-badge", "b2", "205 -5 5 30", "as `abs-balance`"),
    ("abs-badge", "b3", "205 15 5 30", "as `abs-balance`"),
    ("abs-badge", "b4", "315 -5 5 30", "as `abs-balance`"),
    ("abs-badge", "b5", "315 15 5 30", "as `abs-balance`"),
    ("abs-badge", "c", "0 0 320 40", "as `abs-balance`"),
    ("abs-badge", "z", "0 40 800 20", "as `abs-balance`"),
];

fn open(html: &str, size: Size, scale: f32) -> Page {
    let mut page = new_page_at_scale(Arc::new(OnePage::new(html)), 2, size, scale);
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// True if both texts are equal, or are rectangles that are equal within [`TOLERANCE`].
fn same(got: &str, want: &str) -> bool {
    let numbers = |s: &str| -> Option<Vec<Option<f64>>> {
        s.split(' ')
            .map(|word| match word {
                "|" => Some(None),
                _ => word.parse().ok().map(Some),
            })
            .collect()
    };
    if got == want {
        return true;
    }
    let (Some(a), Some(b)) = (numbers(got), numbers(want)) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(&b).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < TOLERANCE,
            (None, None) => true,
            _ => false,
        })
}

fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let scale = case["scale"].as_f64().unwrap_or(1.0) as f32;
    let mut page = open(case["html"].as_str().unwrap(), viewport_of(results), scale);
    let mut failures = Vec::new();
    for (measure, result) in case["measure"]
        .as_array()
        .unwrap()
        .iter()
        .zip(results["results"].as_array().unwrap())
    {
        let got = answer(&mut page, measure["js"].as_str().unwrap());
        for (key, want) in result["value"].as_object().unwrap() {
            let want = want.as_str().unwrap();
            let got = got[key].as_str().unwrap_or("nothing");
            let known = DEPARTURES.iter().find(|d| d.0 == name && d.1 == key);
            match known {
                Some(_) if same(got, want) => {
                    failures.push(format!("{name} {key}: as in Chromium now"));
                }
                Some(d) if same(got, d.2) => {}
                Some(_) => failures.push(format!(
                    "{name} {key}: not the listed departure\n    swb      {got}\n    Chromium {want}"
                )),
                None if same(got, want) => {}
                None => failures.push(format!(
                    "{name} {key}:\n    swb      {got}\n    Chromium {want}"
                )),
            }
        }
    }
    failures
}

fn check(probe: &str, answers: &'static str) {
    let filter = std::env::var("MULTICOL_CASE").unwrap_or_default();
    let cases = load_cases(probe, answers);
    let mut failures = Vec::new();
    for chunk in cases.chunks(24) {
        let chunk = chunk
            .iter()
            .copied()
            .filter(|(case, _)| case["name"].as_str().unwrap().contains(&filter));
        let runs = on_page_threads(chunk.map(|(case, answer)| move || run_case(case, answer)));
        failures.extend(runs.into_iter().flatten());
    }
    let mut text = String::new();
    for failure in &failures {
        let _ = writeln!(text, "{failure}");
    }
    assert!(failures.is_empty(), "{} rows:\n{text}", failures.len());
}

#[test]
fn the_pages_of_the_fork_match_chromium() {
    check(
        "tools/probes/multi-column.json",
        include_str!("data/multi-column.json"),
    );
}

#[test]
fn the_pages_of_swb_match_chromium() {
    check(
        "tools/probes/multi-column-swb.json",
        include_str!("data/multi-column-swb.json"),
    );
}

#[test]
fn each_departure_names_a_row() {
    let fork = include_str!("data/multi-column.json");
    let swb = include_str!("data/multi-column-swb.json");
    let mut cases = load_cases("tools/probes/multi-column.json", fork);
    cases.extend(load_cases("tools/probes/multi-column-swb.json", swb));
    for (name, key, _, why) in DEPARTURES {
        let row = cases
            .iter()
            .filter(|(case, _)| case["name"] == *name)
            .flat_map(|(_, answer)| answer["results"].as_array().unwrap())
            .any(|result| result["value"].get(*key).is_some());
        assert!(row && !why.is_empty(), "{name} {key}");
    }
}

/// The probe of swb has the references of Wikipedia as M24 measured them (`m24_exit.rs`).
#[test]
fn wikipedias_references_are_cases() {
    let cases_of = |name: &str| -> Vec<Value> {
        let path = format!("{}/../../tools/probes/{name}", env!("CARGO_MANIFEST_DIR"));
        let probe: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        probe["cases"].as_array().unwrap().clone()
    };
    let (m24, own) = (
        cases_of("wikipedia-widths.json"),
        cases_of("multi-column-swb.json"),
    );
    for name in [
        "multicol-refs-w700",
        "multicol-refs-w860",
        "multicol-refs-w870",
        "multicol-refs-w880",
        "multicol-refs-w900",
        "multicol-refs-w948",
        "multicol-refs-w1300",
        "multicol-refs-w1500",
    ] {
        let html = |cases: &[Value]| {
            let case = cases.iter().find(|case| case["name"] == name);
            case.map(|case| case["html"].clone())
        };
        assert!(html(&m24).is_some() && html(&m24) == html(&own), "{name}");
    }
}
