//! `aspect-ratio` on form controls and on flex and grid containers (M28 step 4, ADR 0077):
//! every case of the Chromium probe `tools/probes/aspect-ratio-controls.json` (the 23 cases of
//! the fork, all control types with a width, a height, both, `box-sizing`, `min-height` and
//! `max-height`, in flex and grid containers and positioned; buttons in detail; flex and grid
//! containers with a ratio that grow to their content or do not; ratio items that are
//! buttons; extreme ratios; nesting; the 9 cases of the review, `rv-*`), with the answers of
//! Chromium 148 in `tests/data/aspect-ratio-controls.json` (`swbtools probe --json
//! --compact`, three equal runs). Each row is the border box of an element, within 0.5 px.
//!
//! [`DEPARTURES`] lists the rows where swb differs on purpose or for a known gap: the
//! Chromium and swb sizes and the reason. The test checks that swb gives the listed size, so
//! that a fix shows up as a row to remove.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Size, Url};

use common::probe_rows::{box_row, load_cases, number, viewport_of};
use common::{CASE_PAGE, OnePage, answer, new_page, on_page_threads};

/// Rows where swb differs from Chromium 148: (case, row, Chromium's size, swb's size, why).
/// A box is `X,Y WIDTHxHEIGHT`.
const DEPARTURES: &[(&str, usize, &str, &str, &str)] = &[
    (
        "ctl-range-height",
        0,
        "0,0 129x50",
        "0,0 207x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-range-auto",
        0,
        "0,0 129x64.5",
        "0,0 207x103.5",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-range-min-max",
        1,
        "100,70 100x10",
        "100,35 100x10",
        "the baseline of an inline control that is smaller than its line box (the line is 20 px high, the control 10 or 50 px): Chromium and swb give the same size, only y differs (35 px against 70 px for range and color, 30 px against 0 for file)",
    ),
    (
        "ctl-range-min-max",
        2,
        "200,30 40x50",
        "200,15 40x50",
        "the baseline of an inline control that is smaller than its line box (the line is 20 px high, the control 10 or 50 px): Chromium and swb give the same size, only y differs (35 px against 70 px for range and color, 30 px against 0 for file)",
    ),
    (
        "ctl-range-flex-stretch",
        0,
        "0,0 160x80",
        "0,0 207x80",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-range-inline",
        0,
        "13.34,0 129x40",
        "13.34,0 207x40",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-range-abs",
        0,
        "0,0 129x50",
        "0,0 100x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-width",
        0,
        "0,0 100x27",
        "0,0 100x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-height",
        0,
        "0,0 50x50",
        "0,0 207x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-auto",
        0,
        "0,0 50x27",
        "0,0 207x103.5",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-border-box",
        0,
        "0,0 100x27",
        "0,0 100x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-default-edges",
        0,
        "0,0 100x27",
        "0,0 100x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-min-max",
        1,
        "100,70 100x10",
        "100,35 100x10",
        "the baseline of an inline control that is smaller than its line box (the line is 20 px high, the control 10 or 50 px): Chromium and swb give the same size, only y differs (35 px against 70 px for range and color, 30 px against 0 for file)",
    ),
    (
        "ctl-color-min-max",
        2,
        "200,30 40x50",
        "200,15 40x50",
        "the baseline of an inline control that is smaller than its line box (the line is 20 px high, the control 10 or 50 px): Chromium and swb give the same size, only y differs (35 px against 70 px for range and color, 30 px against 0 for file)",
    ),
    (
        "ctl-color-flex",
        0,
        "0,0 100x27",
        "0,0 100x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-flex-stretch",
        0,
        "0,0 50x27",
        "0,0 207x80",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-flex-column",
        0,
        "0,0 50x27",
        "0,0 120x60",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-grid",
        0,
        "0,0 50x27",
        "0,0 150x75",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-inline",
        0,
        "13.34,0 50x40",
        "13.34,0 207x40",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-color-abs",
        0,
        "0,0 50x50",
        "0,0 100x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-file-height",
        0,
        "0,0 303x50",
        "0,0 100x50",
        "swb lays out a file input as a button (\"Choose File\") with the button rules and follows the ratio in both axes; Chromium uses the intrinsic width of 303 px and ignores the ratio for the width (backlog)",
    ),
    (
        "ctl-file-auto",
        0,
        "0,0 303x151.5",
        "0,0 85.38x42.69",
        "swb lays out a file input as a button (\"Choose File\") with the button rules and follows the ratio in both axes; Chromium uses the intrinsic width of 303 px and ignores the ratio for the width (backlog)",
    ),
    (
        "ctl-file-min-max",
        1,
        "100,0 100x10",
        "100,30 100x10",
        "the baseline of an inline control that is smaller than its line box (the line is 20 px high, the control 10 or 50 px): Chromium and swb give the same size, only y differs (35 px against 70 px for range and color, 30 px against 0 for file)",
    ),
    (
        "ctl-file-min-max",
        2,
        "200,0 40x50",
        "200,15 40x50",
        "the baseline of an inline control that is smaller than its line box (the line is 20 px high, the control 10 or 50 px): Chromium and swb give the same size, only y differs (35 px against 70 px for range and color, 30 px against 0 for file)",
    ),
    (
        "ctl-file-flex-stretch",
        0,
        "0,0 303x80",
        "0,0 160x80",
        "swb lays out a file input as a button (\"Choose File\") with the button rules and follows the ratio in both axes; Chromium uses the intrinsic width of 303 px and ignores the ratio for the width (backlog)",
    ),
    (
        "ctl-file-inline",
        0,
        "13.34,0 303x40",
        "13.34,0 80x40",
        "swb lays out a file input as a button (\"Choose File\") with the button rules and follows the ratio in both axes; Chromium uses the intrinsic width of 303 px and ignores the ratio for the width (backlog)",
    ),
    (
        "ctl-date-height",
        0,
        "0,0 133x50",
        "0,0 207x50",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-date-auto",
        0,
        "0,0 133x66.5",
        "0,0 207x103.5",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-date-default-edges",
        0,
        "0,0 105x54",
        "0,0 108x56",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-date-flex-stretch",
        0,
        "0,0 160x80",
        "0,0 207x80",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-date-inline",
        0,
        "13.34,0 133x40",
        "13.34,0 207x40",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "ctl-select-auto",
        0,
        "0,0 29x19",
        "0,0 29x22",
        "the select's height ignores `line-height` in Chromium (19 px, swb 22 px) and its baseline of a clipped select differs (backlog)",
    ),
    (
        "ctl-select-min-max",
        1,
        "100,30.5 100x10",
        "100,35 100x10",
        "the select's height ignores `line-height` in Chromium (19 px, swb 22 px) and its baseline of a clipped select differs (backlog)",
    ),
    (
        "ctl-select-multiple-auto",
        0,
        "0,11.55 12.91x6.45",
        "0,0 29x22",
        "the intrinsic size of a list box (`multiple`, `size`) differs: Chromium 12.91 px wide, swb 29 px (backlog)",
    ),
    (
        "ctl-select-multiple-min-max",
        1,
        "100,70 100x10",
        "100,35 100x10",
        "the intrinsic size of a list box (`multiple`, `size`) differs: Chromium 12.91 px wide, swb 29 px (backlog)",
    ),
    (
        "ctl-select-multiple-min-max",
        2,
        "200,30 40x50",
        "200,15 40x50",
        "the intrinsic size of a list box (`multiple`, `size`) differs: Chromium 12.91 px wide, swb 29 px (backlog)",
    ),
    (
        "ctl-select-size-auto",
        0,
        "0,11.55 12.91x6.45",
        "0,0 29x22",
        "the intrinsic size of a list box (`multiple`, `size`) differs: Chromium 12.91 px wide, swb 29 px (backlog)",
    ),
    (
        "ctl-select-size-min-max",
        1,
        "100,70 100x10",
        "100,35 100x10",
        "the intrinsic size of a list box (`multiple`, `size`) differs: Chromium 12.91 px wide, swb 29 px (backlog)",
    ),
    (
        "ctl-select-size-min-max",
        2,
        "200,30 40x50",
        "200,15 40x50",
        "the intrinsic size of a list box (`multiple`, `size`) differs: Chromium 12.91 px wide, swb 29 px (backlog)",
    ),
    (
        "ctl-image-input-auto",
        0,
        "0,0 28.45x20",
        "0,0 12.45x20",
        "`input type=image` without an image: the alt text width and the baseline differ (backlog)",
    ),
    (
        "ctl-image-input-default-edges",
        0,
        "0,3 100x50",
        "0,0 100x50",
        "`input type=image` without an image: the alt text width and the baseline differ (backlog)",
    ),
    (
        "ctl-image-input-min-max",
        1,
        "100,0 100x10",
        "100,30 100x10",
        "`input type=image` without an image: the alt text width and the baseline differ (backlog)",
    ),
    (
        "ctl-image-input-min-max",
        2,
        "200,0 40x50",
        "200,15 40x50",
        "`input type=image` without an image: the alt text width and the baseline differ (backlog)",
    ),
    (
        "btn-in-grid-fr",
        0,
        "0,0 200x100",
        "0,0 100x50",
        "a grid item with a ratio that stretches in the block axis does not pass the height as a width contribution to `1fr 2fr` columns (old backlog item)",
    ),
    (
        "btn-in-grid-fr",
        1,
        "200,0 200x100",
        "100,0 200x100",
        "a grid item with a ratio that stretches in the block axis does not pass the height as a width contribution to `1fr 2fr` columns (old backlog item)",
    ),
    (
        "btn-extreme-small",
        0,
        "0,0 10x20",
        "0,0 10x33554432",
        "a ratio of 1e-9 gives a height beyond the maximum length: Chromium gives 0 or the content height, swb clamps to 33,554,432 px",
    ),
    (
        "color-width-only",
        0,
        "0,0 200x27",
        "0,0 200x100",
        "swb lays out range, color and date fields as text fields: their intrinsic size differs (range 129 px, date 133 px, color 50x27 without a ratio) (backlog)",
    ),
    (
        "block-extreme-small",
        0,
        "0,0 10x0",
        "0,0 10x33554432",
        "a ratio of 1e-9 gives a height beyond the maximum length: Chromium gives 0 or the content height, swb clamps to 33,554,432 px",
    ),
    (
        "flex-extreme-small",
        0,
        "0,0 10x5",
        "0,0 10x33554432",
        "a ratio of 1e-9 gives a height beyond the maximum length: Chromium gives 0 or the content height, swb clamps to 33,554,432 px",
    ),
    (
        "grid-extreme-small",
        0,
        "0,0 10x5",
        "0,0 10x33554432",
        "a ratio of 1e-9 gives a height beyond the maximum length: Chromium gives 0 or the content height, swb clamps to 33,554,432 px",
    ),
    (
        "btn-extreme-small-both",
        0,
        "0,0 8x10",
        "0,0 0x10",
        "a ratio of 1e-9 with a height gives a width of 0: Chromium keeps the min-content width of 8 px (`min-width: auto` of a box with a ratio and a definite height, CSS Sizing 4 5.1.1), swb does not (backlog, as `minw-block-wide`)",
    ),
    (
        "minw-block-wide",
        0,
        "0,0 100x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-block-wide-text",
        0,
        "0,0 160x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-flex-wide",
        0,
        "0,0 100x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-grid-wide",
        0,
        "0,0 100x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-button-text",
        0,
        "0,0 160x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-button-wide-child",
        0,
        "0,0 100x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-select",
        0,
        "0,0 163x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-checkbox",
        0,
        "0,0 13x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-block-abs",
        0,
        "0,0 160x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
    (
        "minw-block-float",
        0,
        "0,0 160x50",
        "0,0 5x50",
        "`min-width: auto` of a box with a ratio and a definite height (CSS Sizing 4 5.1.1): Chromium grows the width to the min-content width, swb does not (backlog)",
    ),
];

const PROBE: &str = "tools/probes/aspect-ratio-controls.json";

fn open(html: &str, size: Size) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 2, size);
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

fn departure(
    case: &str,
    row: usize,
) -> Option<&'static (
    &'static str,
    usize,
    &'static str,
    &'static str,
    &'static str,
)> {
    DEPARTURES.iter().find(|d| d.0 == case && d.1 == row)
}

/// A border box as `X,Y WxH` (document coordinates, rounded to 0.01 px).
fn rect_text(rect: &[Value]) -> String {
    let part = |i: usize| format!("{}", (number(&rect[i]) * 100.0).round() / 100.0);
    format!("{},{} {}x{}", part(0), part(1), part(2), part(3))
}

/// swb's border box of the `index`th element of the page in document order.
fn swb_rect(page: &mut Page, index: u64) -> String {
    let got = answer(
        page,
        &format!(
            "(() => {{ const r = document.querySelectorAll('*')[{index}].getBoundingClientRect(); return [r.x + scrollX, r.y + scrollY, r.width, r.height]; }})()"
        ),
    );
    rect_text(got.as_array().unwrap())
}

fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let mut page = open(case["html"].as_str().unwrap(), viewport_of(results));
    let mut failures = Vec::new();
    for (row, result) in results["results"].as_array().unwrap().iter().enumerate() {
        assert_eq!(result["kind"], "boxes", "{name} #{row}");
        match departure(name, row) {
            None => failures.extend(box_row(name, row, &mut page, result, 0.5)),
            Some(&(_, _, chromium, swb, _)) => {
                let index = result["index"].as_u64().unwrap();
                let got = swb_rect(&mut page, index);
                let want = rect_text(result["rect"].as_array().unwrap());
                if want != chromium {
                    failures.push(format!(
                        "{name} #{row}: Chromium gave {want}, not {chromium}"
                    ));
                }
                if got != swb {
                    failures.push(format!(
                        "{name} #{row}: swb gave {got}, the departure says {swb}"
                    ));
                }
            }
        }
    }
    failures
}

#[test]
fn the_probe_cases_match_chromium() {
    let cases = load_cases(PROBE, include_str!("data/aspect-ratio-controls.json"));
    let mut failures = Vec::new();
    for chunk in cases.chunks(24) {
        let runs = on_page_threads(
            chunk
                .iter()
                .copied()
                .map(|(case, answer)| move || run_case(case, answer)),
        );
        failures.extend(runs.into_iter().flatten());
    }
    assert!(
        failures.is_empty(),
        "{} rows:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn departures_have_a_reason_and_name_a_case() {
    let cases = load_cases(PROBE, include_str!("data/aspect-ratio-controls.json"));
    for (name, row, chromium, swb, why) in DEPARTURES {
        assert!(!why.is_empty() && chromium != swb, "{name}");
        let (_, answer) = cases
            .iter()
            .find(|(case, _)| case["name"] == *name)
            .unwrap_or_else(|| panic!("no case {name}"));
        assert!(
            answer["results"].as_array().unwrap().len() > *row,
            "{name} #{row}"
        );
    }
}

/// A ratio on buttons inside buttons costs one layout each (the fork's test; the parser would
/// close a button inside a button, so the script builds them).
#[test]
fn nested_buttons_with_ratios_lay_out_in_time() {
    on_page_threads([|| {
        let mut page = open(
            "<!DOCTYPE html><style>body{margin:0}</style><div id=root></div>",
            Size::new(800.0, 600.0),
        );
        let started = std::time::Instant::now();
        let got = answer(
            &mut page,
            "let at = root;
             for (let i = 0; i < 60; i++) {
                 const b = document.createElement('button');
                 b.style.cssText = 'aspect-ratio: 2 / 1; display: ' + ['flex', 'block', 'grid'][i % 3];
                 at.append(b); at = b;
             }
             root.offsetHeight > 0",
        );
        assert_eq!(got, true);
        assert!(started.elapsed() < Duration::from_secs(20));
    }]);
}
