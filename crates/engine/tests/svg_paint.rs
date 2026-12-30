//! Gradients, patterns and masks of inline SVG, and `clip-path` and `mask` that
//! refer to SVG elements from the boxes of HTML (ADR 0194), against Chrome 159
//! (800 x 600, device scale 1):
//!
//! - `tools/probes/svg-paint-servers.json`: every kind of paint server, what uses
//!   one, and percentages in definitions of other `<svg>` elements;
//! - `tools/probes/svg-masks.json`: masks on shapes, on groups and on boxes, clip
//!   paths on boxes, and the stacking contexts that they make.
//!
//! The data (`tests/data/`) has the color of a point every 7 px of each cell,
//! without the points next to an edge (a neighbor differs by more than 24
//! levels): they would compare the anti-aliasing. A channel may differ by
//! [`TOLERANCE`] levels.
//!
//! A page whose scripts change the definitions must look like a page that is
//! loaded with the result.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{case_screenshot, load_cases, pixels_row_count};
use common::{CASE_PAGE, OnePage, answer, new_page, on_page_thread, on_page_threads, value};

/// The largest difference of a channel that counts as equal.
const TOLERANCE: i32 = 3;

/// Cells where swb differs from Chrome: (case, label, the points that differ,
/// why).
const DEPARTURES: &[(&str, &str, usize, &str)] = &[];

fn run_case(case: &'static Value, answers: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let shot = case_screenshot(OnePage::new(case["html"].as_str().unwrap()), answers);
    let mut failures = Vec::new();
    for (row, result) in answers["results"].as_array().unwrap().iter().enumerate() {
        let label = result["label"].as_str().unwrap();
        let listed = DEPARTURES.iter().find(|d| d.0 == name && d.1 == label);
        let found = pixels_row_count(name, row, &shot, result, |_, _| Some(TOLERANCE));
        let count = found.as_ref().map_or(0, |(count, _)| *count);
        if count != listed.map_or(0, |d| d.2) {
            let text = found.map_or_else(|| "equal".to_string(), |(_, text)| text);
            failures.push(format!("{label} {text} (listed: {listed:?})"));
        }
    }
    failures
}

fn compare(probe: &str, answers: &'static str, cases: usize) {
    let loaded = load_cases(probe, answers);
    assert_eq!(loaded.len(), cases);
    let runs = loaded
        .into_iter()
        .map(|(case, answers)| move || run_case(case, answers));
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn gradients_and_patterns_match_chrome() {
    compare(
        "tools/probes/svg-paint-servers.json",
        include_str!("data/svg-paint-servers.json"),
        3,
    );
}

#[test]
fn masks_and_references_of_boxes_match_chrome() {
    compare(
        "tools/probes/svg-masks.json",
        include_str!("data/svg-masks.json"),
        3,
    );
}

const DEFINITIONS: &str = "<!DOCTYPE html><style>
  body { margin: 0 } svg { position: absolute } .box { position: absolute; top: 80px;
  width: 80px; height: 50px; background: green } #c1, .own { clip-path: url(#clip) }
  .blue stop:first-child { stop-color: blue } .blue #tile rect { fill: blue }
  .blue #mask rect { fill-opacity: .3 } .blue #c1 { clip-path: url(#other) }
  .blue #m1 { mask-image: url(#clip) } .blue #clip text { display: none }
  </style><svg width=0 height=0><defs>
  <linearGradient id=line><stop stop-color=red /><stop offset=1 stop-color=lime /></linearGradient>
  <radialGradient id=ring href=#line />
  <pattern id=tile width=20 height=20 patternUnits=userSpaceOnUse><rect width=10 height=10 /></pattern>
  <mask id=mask><rect id=in width=60 height=60 fill=url(#line) /></mask>
  <clipPath id=clip><circle cx=30 cy=25 r=20 /><text x=40 y=40 font-size=40>x</text></clipPath>
  </defs></svg>
  <svg width=400 height=80><rect width=70 height=60 fill=url(#line) />
  <rect x=80 width=70 height=60 fill=url(#ring) /><rect x=160 width=70 height=60 fill=url(#tile) />
  <g mask=url(#mask)><rect width=390 height=70 y=60 /></g>
  <rect id=masked x=10 y=10 width=50 height=70 fill=navy mask=url(#mask) /></svg>
  <div id=c1 class=box></div>
  <div id=m1 class=box style='left:100px;mask:url(#mask)'></div>
  <div class=box style='left:200px;clip-path:url(#later)'></div>";

/// What scripts change: attributes, elements and styles of the definitions, and
/// the references.
const CHANGES: [&str; 21] = [
    "document.querySelector('stop').setAttribute('stop-color', 'yellow')",
    "line.lastElementChild.setAttribute('offset', '.4')",
    "line.setAttribute('gradientTransform', 'rotate(30)')",
    "line.lastElementChild.style.stopOpacity = '.2'",
    "ring.setAttribute('r', '.3')",
    "ring.setAttribute('spreadMethod', 'reflect')",
    "tile.setAttribute('width', '15')",
    "tile.firstElementChild.setAttribute('height', '5')",
    "tile.appendChild(tile.firstElementChild.cloneNode()).setAttribute('x', '9')",
    "document.getElementById('in').setAttribute('width', '45')",
    "mask.style.maskType = 'alpha'",
    "mask.setAttribute('x', '.2')",
    "clip.firstElementChild.setAttribute('r', '12')",
    "clip.lastElementChild.textContent = 'o'",
    "document.body.className = 'blue'",
    "document.body.className = ''",
    "clip.id = 'later'",
    "document.getElementById('later').id = 'clip'",
    "m1.style.mask = 'url(#mask) luminance'; c1.className = 'box own'",
    "line.remove()",
    "document.querySelector('defs').remove()",
];

fn loaded(html: String) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 1, Size::new(400.0, 150.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(10)));
    page
}

#[test]
fn changes_of_definitions_show_like_in_a_new_page() {
    on_page_thread(|| {
        swb_engine::set_restyle_check(true);
        let mut page = loaded(DEFINITIONS.to_string());
        let mut last = page.screenshot(false).unwrap();
        for change in CHANGES {
            value(&mut page, &format!("{change}; 0"));
            let shot = page.screenshot(false).unwrap();
            let html = answer(&mut page, "document.documentElement.outerHTML");
            let html = html.as_str().unwrap();
            let html = format!("<!DOCTYPE html>{html}");
            let new = loaded(html).screenshot(false).unwrap();
            assert!(shot.data() == new.data(), "after `{change}`");
            assert!(shot.data() != last.data(), "nothing new after `{change}`");
            last = shot;
        }
    });
}
