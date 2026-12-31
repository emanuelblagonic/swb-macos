//! Multi-column layout (M29 steps 1 and 3, ADR 0079): the cases of three Chromium probes with
//! the answers of Chromium 148 (`swbtools probe --json --compact`, three equal runs).
//!
//! - `tools/probes/multi-column.json`: 406 pages of the fork swb-macos.
//! - `tools/probes/multi-column-swb.json`: the grammar and the computed values, the
//!   `-webkit-` names, page scales, containers that are flex items, table cells, floats or
//!   positioned, fixed heights, right-to-left, lists with markers, images, scripts,
//!   Wikipedia's references at eight widths (the cases `multicol-refs-w*` of
//!   `tools/probes/wikipedia-widths.json`). The answers are in
//!   `crates/engine/tests/data/multi-column-swb.json`.
//!   Step 3 added small pages for one rule each: rows of tables (`row-*`, `cell-*`),
//!   positioned boxes (`abs-*`), floats (`float-*`), rows of items (`items-*`), boxes that do
//!   not fit (`tall*`, `height-*`), bottom edges (`edge-*`) and inner containers (`inner-*`).
//! - `tools/probes/multi-column-pages.json`: 260 pages of step 3. 130 are as columns on real
//!   sites (`real-references-*`, `-footer-*`, `-article-*`, `-gallery-*`, `-floats-*`,
//!   `-tables-*`), 130 mix everything that can be in columns (`hard-*`).
//!
//! Each row is a `js` expression that gives an object of texts. A text of rectangles
//! (`X Y WIDTH HEIGHT`, joined by ` | `) is compared number by number within
//! [`TOLERANCE`] px. [`DEPARTURES`] lists what differs, with swb's text and the reason; a
//! departure that is gone fails the test. For the 260 pages [`PAGE_DEPARTURES`] has only the
//! number of the rows that differ and the cause.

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
        "stretched-fl-row",
        "div2",
        "0 30 110 70 | 110 0 110 100 | 220 0 110 10",
        "in a row flex container that is an item, Chromium's middle piece is 10 px higher than the column",
    ),
    (
        "stretched-fl-row",
        "div3",
        "0 30 14.23 70 | 110 0 14.23 100 | 220 0 14.23 10",
        "in a row flex container that is an item, Chromium's middle piece is 10 px higher than the column",
    ),
    (
        "stretched-fl-row",
        "div5",
        "9.78 30 4.45 70 | 119.78 0 4.45 100 | 229.78 0 4.45 10",
        "in a row flex container that is an item, Chromium's middle piece is 10 px higher than the column",
    ),
    (
        "stretched-fl-colj",
        "div2",
        "0 30 110 70 | 110 0 110 100 | 220 0 110 10",
        "an item below free space of a column flex container is not cut in it: it moves to the next column",
    ),
    (
        "stretched-fl-colj",
        "div3",
        "0 30 9.78 70 | 110 0 9.78 100 | 220 0 9.78 10",
        "an item below free space of a column flex container is not cut in it: it moves to the next column",
    ),
    (
        "stretched-fl-colj",
        "div5",
        "110 0 9.78 20",
        "an item below free space of a column flex container is not cut in it: it moves to the next column",
    ),
    (
        "stretched-fl-colg",
        "div2",
        "0 30 110 70 | 110 0 110 100 | 220 0 110 20",
        "an item below a `flex: 1` item moves with the growth of the container",
    ),
    (
        "stretched-fl-colg",
        "div3",
        "0 30 9.78 70 | 110 0 9.78 100 | 220 0 9.78 20",
        "an item below a `flex: 1` item moves with the growth of the container",
    ),
    (
        "float-top-bal",
        "svg5",
        "100 36 30 50",
        "two floats that a break brings beside each other keep the left edge of the strip",
    ),
];

/// The strip has the lines and the widths beside a float at the place of the float in the
/// strip. When a break moves the float or the lines, Chromium lays the lines out again beside
/// the float's new place; swb keeps them (ADR 0079: the cut comes after the layout).
const FLOAT_MOVES: &str = "the lines beside a float do not change when a break moves one of them";
/// swb places the boxes of `direction: rtl` as left-to-right, also in one column.
const RTL: &str = "the place of blocks, items, tables and positioned boxes with `direction: rtl`";
/// Chromium lets the bottom margin of the last child go through the end of a box with
/// `min-height`, also in one column.
const MIN_HEIGHT: &str = "the bottom margin of the last child of a box with `min-height`";
/// Forced breaks inside the items of a grid or of a column flex container: Chromium's columns
/// are much higher than the parts between the breaks.
const ITEM_RUNS: &str = "the balanced height with forced breaks inside grid and flex items";
/// Containers in containers, spanners in boxes with borders, and boxes that a column cannot
/// hold: Chromium's search for the height ends at another height.
const BALANCE: &str = "the balanced height of nested containers and of boxes that do not fit";
/// Flex rows, grid rows and table rows on both sides of a break: which row takes the space
/// that a break adds, and which items stretch into it. Many different small cases.
const ROWS: &str = "how the rows of a grid, flex container or table grow and stretch at a break";

/// The pages of `tools/probes/multi-column-pages.json` that differ: (page, how many of its
/// rows differ, the cause of the first difference; the other rows mostly follow from it).
const PAGE_DEPARTURES: &[(&str, usize, &str)] = &[
    ("real-floats-28", 1, FLOAT_MOVES),
    ("real-floats-46", 4, FLOAT_MOVES),
    ("real-floats-112", 4, FLOAT_MOVES),
    ("hard-1", 19, ROWS),
    ("hard-2", 1, BALANCE),
    ("hard-4", 2, ROWS),
    ("hard-5", 19, FLOAT_MOVES),
    ("hard-6", 1, MIN_HEIGHT),
    ("hard-8", 4, ITEM_RUNS),
    ("hard-9", 24, BALANCE),
    ("hard-11", 29, BALANCE),
    ("hard-16", 16, BALANCE),
    ("hard-19", 11, RTL),
    ("hard-20", 8, ROWS),
    ("hard-23", 27, FLOAT_MOVES),
    ("hard-24", 21, BALANCE),
    ("hard-25", 17, FLOAT_MOVES),
    ("hard-28", 6, ROWS),
    ("hard-29", 20, BALANCE),
    ("hard-30", 10, BALANCE),
    ("hard-31", 22, BALANCE),
    ("hard-34", 6, BALANCE),
    ("hard-44", 40, ROWS),
    ("hard-45", 1, MIN_HEIGHT),
    ("hard-47", 4, FLOAT_MOVES),
    ("hard-49", 7, RTL),
    ("hard-50", 38, ROWS),
    ("hard-51", 5, BALANCE),
    ("hard-52", 42, ROWS),
    ("hard-53", 16, RTL),
    ("hard-57", 6, ROWS),
    ("hard-58", 5, ITEM_RUNS),
    ("hard-59", 8, BALANCE),
    ("hard-61", 9, BALANCE),
    ("hard-65", 5, RTL),
    ("hard-69", 7, RTL),
    ("hard-70", 36, ROWS),
    ("hard-74", 21, BALANCE),
    ("hard-75", 1, MIN_HEIGHT),
    ("hard-78", 34, ROWS),
    ("hard-85", 3, BALANCE),
    ("hard-87", 35, ROWS),
    ("hard-88", 8, RTL),
    ("hard-90", 5, ITEM_RUNS),
    ("hard-91", 22, ROWS),
    ("hard-93", 25, ROWS),
    ("hard-94", 12, ROWS),
    ("hard-97", 23, ROWS),
    ("hard-99", 1, MIN_HEIGHT),
    ("hard-100", 10, RTL),
    ("hard-101", 29, ROWS),
    ("hard-103", 21, ROWS),
    ("hard-105", 36, ROWS),
    ("hard-109", 4, ROWS),
    ("hard-112", 10, ROWS),
    ("hard-113", 23, RTL),
    ("hard-116", 29, BALANCE),
    ("hard-119", 19, ROWS),
    ("hard-121", 10, ROWS),
    ("hard-125", 16, ROWS),
    ("hard-127", 1, RTL),
    ("hard-131", 2, BALANCE),
    ("hard-132", 23, ROWS),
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

/// A row that differs from Chromium.
struct Difference {
    case: &'static str,
    key: &'static str,
    got: String,
    want: &'static str,
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            case,
            key,
            got,
            want,
        } = self;
        write!(f, "{case} {key}:\n    swb      {got}\n    Chromium {want}")
    }
}

fn run_case(case: &'static Value, results: &'static Value) -> Vec<Difference> {
    let name = case["name"].as_str().unwrap();
    let scale = case["scale"].as_f64().unwrap_or(1.0) as f32;
    let mut page = open(case["html"].as_str().unwrap(), viewport_of(results), scale);
    let mut differences = Vec::new();
    for (measure, result) in case["measure"]
        .as_array()
        .unwrap()
        .iter()
        .zip(results["results"].as_array().unwrap())
    {
        let rows = answer(&mut page, measure["js"].as_str().unwrap());
        for (key, want) in result["value"].as_object().unwrap() {
            let want = want.as_str().unwrap();
            let got = rows[key].as_str().unwrap_or("nothing");
            if !same(got, want) {
                differences.push(Difference {
                    case: name,
                    key,
                    got: got.to_owned(),
                    want,
                });
            }
        }
    }
    differences
}

/// The rows that differ, and the names of the cases that ran (`MULTICOL_CASE`).
fn run(probe: &str, answers: &'static str) -> (Vec<Difference>, Vec<&'static str>) {
    let filter = std::env::var("MULTICOL_CASE").unwrap_or_default();
    let cases: Vec<_> = load_cases(probe, answers)
        .into_iter()
        .filter(|(case, _)| case["name"].as_str().unwrap().contains(&filter))
        .collect();
    let mut differences = Vec::new();
    for chunk in cases.chunks(24) {
        let chunk = chunk.iter().copied();
        let runs = on_page_threads(chunk.map(|(case, answer)| move || run_case(case, answer)));
        differences.extend(runs.into_iter().flatten());
    }
    let names = cases
        .iter()
        .map(|(case, _)| case["name"].as_str().unwrap())
        .collect();
    (differences, names)
}

fn assert_none(failures: &[String]) {
    let mut text = String::new();
    for failure in failures {
        let _ = writeln!(text, "{failure}");
    }
    assert!(failures.is_empty(), "{} failures:\n{text}", failures.len());
}

/// Each row that differs is in [`DEPARTURES`] with swb's text, and each departure differs.
fn check(probe: &str, answers: &'static str) {
    let (differences, names) = run(probe, answers);
    let known = |d: &Difference| DEPARTURES.iter().find(|k| k.0 == d.case && k.1 == d.key);
    let mut failures = Vec::new();
    for difference in &differences {
        match known(difference) {
            Some(known) if same(&difference.got, known.2) => {}
            Some(_) => failures.push(format!("not the listed departure: {difference}")),
            None => failures.push(difference.to_string()),
        }
    }
    for (case, key, ..) in DEPARTURES.iter().filter(|k| names.contains(&k.0)) {
        if !differences.iter().any(|d| d.case == *case && d.key == *key) {
            failures.push(format!("{case} {key}: as in Chromium now"));
        }
    }
    assert_none(&failures);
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

/// Each page has as many rows that differ as [`PAGE_DEPARTURES`] says.
#[test]
fn the_new_pages_match_chromium() {
    let answers = include_str!("data/multi-column-pages.json");
    let (differences, names) = run("tools/probes/multi-column-pages.json", answers);
    let mut failures = Vec::new();
    for name in names {
        let rows: Vec<_> = differences.iter().filter(|d| d.case == name).collect();
        let known = PAGE_DEPARTURES
            .iter()
            .find(|(page, ..)| *page == name)
            .map_or(0, |(_, rows, _)| *rows);
        if rows.len() != known {
            let mut text = format!("{name}: {} rows differ, {known} are listed", rows.len());
            for row in rows {
                let _ = write!(text, "\n  {row}");
            }
            failures.push(text);
        }
    }
    assert_none(&failures);
}

#[test]
fn each_departure_names_a_row() {
    let fork = include_str!("data/multi-column.json");
    let swb = include_str!("data/multi-column-swb.json");
    let pages = include_str!("data/multi-column-pages.json");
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
    let pages = load_cases("tools/probes/multi-column-pages.json", pages);
    assert_eq!(pages.len(), 260);
    for (name, rows, _) in PAGE_DEPARTURES {
        let known = pages.iter().any(|(case, _)| case["name"] == *name);
        assert!(known && *rows > 0, "{name}");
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
