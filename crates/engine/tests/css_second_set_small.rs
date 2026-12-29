//! The small CSS properties of the second set (M28 step 5, ADR 0077 section 2 to 8): every
//! case of the Chromium probe `tools/probes/css-second-set-small.json`, with the answers of
//! Chromium 148 in `tests/data/css-second-set-small.json` (`swbtools probe --json --compact`,
//! three equal runs).
//!
//! - `g-*` cases: for each of `caret-color`, `scrollbar-color`, `text-align-last`, `quotes`,
//!   `paint-order`, `background-blend-mode`, `scrollbar-gutter`, `break-*` with the
//!   `page-break-*` names, `orphans`, `widows`, `print-color-adjust`, `text-rendering`,
//!   `font-optical-sizing` and `forced-color-adjust`: the grammar (`CSS.supports`,
//!   `element.style`, `cssText`, `getComputedStyle`) of about 900 values, the inheritance,
//!   `inherit`, `initial` and `unset`, the shorthands that reset them, and `@supports`.
//! - `caret-*`: the color of the caret in text fields and in editable content (`pixels` rows
//!   after a focus).
//! - `tal-*`: the line boxes with `text-align-last`.
//! - `quotes-*`: the width of nested quotation marks, `quotes: auto` for 60 languages.
//! - `paint-order-*` and `blend-*`: the ink and the colors at points of text with a stroke and of
//!   background layers with each blend mode.
//! - `scrollbar-*`: the layout that `scrollbar-gutter` changes in Chromium, and the colors of a
//!   scroll bar (Chromium's headless shell draws none).
//!
//! [`DEPARTURES`] lists the answers of the `js` rows where swb differs (case, key in the answer,
//! Chromium's value, swb's value, reason); [`OTHER_DEPARTURES`] the other rows.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{box_row, ink_row, load_cases, number, pixels_row, viewport_of};
use common::{OnePage, answer, new_page, on_page_threads, settle};

/// The answers of the `js` rows where swb differs from Chromium 148: (case, key of the answer
/// object or the row number, Chromium's value, swb's value, why). The values are JSON text.
const DEPARTURES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "g-caret-color",
        "caret-color: AccentColor",
        "[false,\"\",\"\",\"rgb(1, 2, 3)\"]",
        "[true,\"accentcolor\",\"caret-color: accentcolor;\",\"rgb(0, 117, 255)\"]",
        "swb accepts the system color `AccentColor` in `caret-color`; Chromium 148 rejects it there",
    ),
    (
        "g-page-break",
        "page-break-after: var(--x)",
        "[true,\"var(--x)\",\"break-after: ;\",\"auto\"]",
        "[true,\"\",\"break-after: var(--x);\",\"auto\"]",
        "a legacy `page-break-*` name with `var()`: Chromium keeps the text of the value as specified and writes `break-*: ;` in `cssText`; swb stores the `var()` value of the longhand",
    ),
    (
        "g-page-break",
        "page-break-before: var(--x)",
        "[true,\"var(--x)\",\"break-before: ;\",\"auto\"]",
        "[true,\"\",\"break-before: var(--x);\",\"auto\"]",
        "a legacy `page-break-*` name with `var()`: Chromium keeps the text of the value as specified and writes `break-*: ;` in `cssText`; swb stores the `var()` value of the longhand",
    ),
    (
        "g-page-break",
        "page-break-inside: var(--x)",
        "[true,\"var(--x)\",\"break-inside: ;\",\"auto\"]",
        "[true,\"\",\"break-inside: var(--x);\",\"auto\"]",
        "a legacy `page-break-*` name with `var()`: Chromium keeps the text of the value as specified and writes `break-*: ;` in `cssText`; swb stores the `var()` value of the longhand",
    ),
    (
        "g-orphans",
        "orphans: calc(0.4 + 0.2)",
        "[true,\"calc(0.6)\",\"orphans: calc(0.6);\",\"1\"]",
        "[true,\"1\",\"orphans: 1;\",\"1\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "orphans: calc(1 + 1)",
        "[true,\"calc(2)\",\"orphans: calc(2);\",\"2\"]",
        "[true,\"2\",\"orphans: 2;\",\"2\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "orphans: calc(1.5)",
        "[true,\"calc(1.5)\",\"orphans: calc(1.5);\",\"2\"]",
        "[true,\"2\",\"orphans: 2;\",\"2\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "orphans: calc(2 * 2)",
        "[true,\"calc(4)\",\"orphans: calc(4);\",\"4\"]",
        "[true,\"4\",\"orphans: 4;\",\"4\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "widows: calc(0.4 + 0.2)",
        "[true,\"calc(0.6)\",\"widows: calc(0.6);\",\"1\"]",
        "[true,\"1\",\"widows: 1;\",\"1\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "widows: calc(1 + 1)",
        "[true,\"calc(2)\",\"widows: calc(2);\",\"2\"]",
        "[true,\"2\",\"widows: 2;\",\"2\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "widows: calc(1.5)",
        "[true,\"calc(1.5)\",\"widows: calc(1.5);\",\"2\"]",
        "[true,\"2\",\"widows: 2;\",\"2\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "g-orphans",
        "widows: calc(2 * 2)",
        "[true,\"calc(4)\",\"widows: calc(4);\",\"4\"]",
        "[true,\"4\",\"widows: 4;\",\"4\"]",
        "`calc()` in an integer: Chromium keeps the expression in `element.style` (simplified), swb writes the rounded integer; the computed value is the same",
    ),
    (
        "scrollbar-gutter-layout",
        "0",
        "[[100,100,100,100],[85,100,100,85],[70,100,100,70],[85,100,100,85],[85,100,100,85],[100,100,100,100],[100,100,100,100],[90,100,100,90],[100,100,100,100],[85,30,100,85]]",
        "[[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,100,100,100],[100,30,100,100]]",
        "Chromium reserves 15 px for the gutter of a scroll container (also in its headless shell, which draws no scroll bar); swb's scroll indicators are overlays that take no space, so the gutter has no effect (ADR 0077 section 6)",
    ),
    (
        "scrollbar-gutter-root",
        "0",
        "[800,800,785]",
        "[800,800,800]",
        "as `scrollbar-gutter-layout`, for the viewport: the width of the body is that of the viewport",
    ),
    (
        "line-clamp-ellipsis-right",
        "0",
        "[24.39,75.61,4]",
        "[4.39,95.61,3]",
        "`-webkit-line-clamp` with `text-align: right`: Chromium aligns the text and puts the ellipsis after it, outside the box (its own client rectangle); swb aligns the text and the ellipsis as one line (ADR 0077 section 5)",
    ),
    (
        "tal-justify-fill",
        "3",
        "[33.4,128.3,133.9,148.3,159.5,254.4,260,271.1,277.7,288.9]",
        "[33.4,38.9,44.5,58.9,70,75.6,81.2,92.3,99,110.1]",
        "swb does not justify text: `text-align: justify` aligns to the start (the positions of the characters of a justified line in Chromium; all lines but the last are justified)",
    ),
];

/// The other rows where swb differs: (case, row, why).
const OTHER_DEPARTURES: &[(&str, usize, &str)] = &[
    (
        "tal-justify-auto",
        1,
        "swb does not justify text: the lines of `text-align: justify` align to the start, where Chromium justifies them and aligns the last line to the start (the second span of the second line is at the end of the justified line)",
    ),
    ("tal-justify-right", 1, "as `tal-justify-auto`"),
    ("tal-justify-center", 1, "as `tal-justify-auto`"),
    ("tal-justify-justify", 1, "as `tal-justify-auto`"),
    (
        "tal-justify-justify",
        6,
        "swb does not justify text: `text-align-last: justify` aligns the last line to the start, where Chromium stretches it over the width (a line with one word is at the start in both; this one is the line before a forced break)",
    ),
    ("tal-left-justify", 6, "as `tal-justify-justify` row 6"),
    (
        "tal-ellipsis-and-nowrap",
        2,
        "Chromium splits the text of a line that an ellipsis cuts into two client rectangles (the text and the ellipsis); swb has one",
    ),
    ("tal-ellipsis-and-nowrap", 3, "as row 2"),
    (
        "quotes-lang-nested",
        2,
        "the marks of a quotation that has another language than its parent: Chromium gives the third level of `de`, `fr`, `en` the marks `\u{ab}` `\u{bb}` (of the `fr` parent), swb the second-level marks of the language of the element (`en`); the nesting of mixed languages is rare",
    ),
    (
        "paint-order-inherit-and-wide",
        2,
        "the stroke of 20 px is 1 px wider in swb at the corners (the join of the stem; ink 6 % more)",
    ),
    (
        "paint-order-decoration-shadow",
        0,
        "with an underline and a text shadow Chromium's ink reaches 3 px lower than swb's (also without `paint-order`, row 1): not a matter of the order",
    ),
    ("paint-order-decoration-shadow", 1, "as row 0"),
    ("paint-order-decoration-shadow", 2, "as row 0"),
    (
        "paint-order-svg",
        0,
        "swb ignores `paint-order` on SVG shapes: it paints the fill and then the stroke (backlog)",
    ),
];

/// The largest difference of a box coordinate from Chromium's, in px.
const TOLERANCE: f64 = 0.5;

/// The largest difference of a channel of a pixel that counts as equal.
const PIXEL_TOLERANCE: i32 = 2;

/// The largest difference of a channel for a point on the edge of a stroked glyph.
const STROKE_EDGE_TOLERANCE: i32 = 14;

const PAGE: &str = common::CASE_PAGE;

/// A page that shows `html`, loaded, in a viewport of `size`.
fn open(html: &str, size: Size) -> Page {
    let mut page = new_page(Arc::new(OnePage::with_data_urls(html)), 2, size);
    page.set_javascript(true);
    page.navigate(Url::parse(PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    settle(&mut page);
    page
}

/// True if the values are equal, numbers within 0.05.
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() <= 0.05
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b))
        }
        _ => a == b,
    }
}

/// The failures of a `js` row: the whole value, or each key of an object.
fn check_js(case: &str, row: usize, page: &mut Page, result: &Value) -> Vec<String> {
    let query = result["label"].as_str().unwrap();
    let want = &result["value"];
    let got = answer(page, query);
    let pairs: Vec<(String, &Value, Value)> = match want {
        Value::Object(map) => map
            .iter()
            .map(|(k, w)| (k.clone(), w, got.get(k).cloned().unwrap_or(Value::Null)))
            .collect(),
        _ => vec![(row.to_string(), want, got.clone())],
    };
    let mut failures = Vec::new();
    for (key, want, got) in pairs {
        let listed = DEPARTURES.iter().find(|d| d.0 == case && d.1 == key);
        let differs = !close(want, &got);
        let texts = (want.to_string(), got.to_string());
        match (differs, listed) {
            (true, None) => failures.push(format!("{case} [{key}]: swb {got}, Chromium {want}")),
            (true, Some(d)) if d.2 != texts.0 || d.3 != texts.1 => {
                failures.push(format!(
                    "{case} [{key}]: the departure says Chromium {} and swb {}, but they are {want} and {got}",
                    d.2, d.3
                ));
            }
            (false, Some(_)) => failures.push(format!(
                "{case} [{key}] matches Chromium now: remove it from DEPARTURES"
            )),
            _ => {}
        }
    }
    failures
}

/// The failure of a `rects` row: the client rectangle `k` of the `n`th match of the selector.
fn rects_row(case: &str, row: usize, page: &mut Page, result: &Value) -> Option<String> {
    let label = result["label"].as_str().unwrap();
    let (selector, rest) = label.rsplit_once('[').unwrap();
    let (n, k) = rest.split_once("]#").unwrap();
    let (n, k): (usize, usize) = (n.parse().unwrap(), k.parse().unwrap());
    let expression = format!(
        "(() => {{ const r = document.querySelectorAll({selector:?})[{}].getClientRects()[{}]; return r ? [r.x + scrollX, r.y + scrollY, r.width, r.height] : null; }})()",
        n - 1,
        k - 1
    );
    let got = answer(page, &expression);
    let want: Vec<f64> = result["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(number)
        .collect();
    let ok = got.as_array().is_some_and(|g| {
        g.iter()
            .zip(&want)
            .all(|(a, b)| (a.as_f64().unwrap_or(f64::NAN) - b).abs() <= TOLERANCE)
    });
    (!ok).then(|| format!("{case} #{row} {label}: swb {got}, Chromium {want:?}"))
}

fn listed(case: &str, row: usize) -> bool {
    OTHER_DEPARTURES
        .iter()
        .any(|&(c, r, _)| c == case && r == row)
}

/// Runs a case: its rows against Chromium's answers.
fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let mut page = open(case["html"].as_str().unwrap(), viewport_of(results));
    let rows = results["results"].as_array().unwrap();
    let mut failures = Vec::new();
    for (row, result) in rows.iter().enumerate() {
        let kind = result["kind"].as_str().unwrap();
        if kind == "js" {
            failures.extend(check_js(name, row, &mut page, result));
            continue;
        }
        let failure = match kind {
            "boxes" => box_row(name, row, &mut page, result, TOLERANCE),
            "rects" => rects_row(name, row, &mut page, result),
            "ink" => {
                let shot = page.screenshot(true).unwrap();
                ink_row(name, row, &shot, result, 0.05, 3.0)
            }
            "pixels" => {
                // After the steps of the earlier rows (a focus shows the caret). The edges of
                // a stroke are anti-aliased in another way than Chromium's.
                let shot = page.screenshot(true).unwrap();
                let limit = if name.starts_with("paint-order-") {
                    STROKE_EDGE_TOLERANCE
                } else {
                    PIXEL_TOLERANCE
                };
                pixels_row(name, row, &shot, result, |_, _| Some(limit))
            }
            other => Some(format!("{name} #{row}: unknown kind {other}")),
        };
        match (failure, listed(name, row)) {
            (Some(f), false) => failures.push(f),
            (None, true) => failures.push(format!(
                "{name} #{row} matches Chromium now: remove it from OTHER_DEPARTURES"
            )),
            _ => {}
        }
    }
    failures
}

#[test]
fn small_properties_match_chromium() {
    let cases = load_cases(
        "tools/probes/css-second-set-small.json",
        include_str!("data/css-second-set-small.json"),
    );
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answer)| move || run_case(case, answer)),
    );
    let failures: Vec<String> = runs.into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
