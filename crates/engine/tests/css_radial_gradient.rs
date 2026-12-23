//! `radial-gradient()` and `repeating-radial-gradient()` against Chromium
//! 148 (M19 step 3a):
//!
//! - every case of `tools/probes/css-radial-gradient.json` (28 cases, about
//!   37,000 points: the shapes, the four size keywords, the positions, the
//!   stop lists with hints and hard stops, translucent stops, repeating
//!   gradients, `background-size`, `-repeat`, `-position`, layers, text over a
//!   gradient, the overlay form of the strategy game's interface, and the
//!   invalid forms) with the answers in `tests/data/css-radial-gradient.json`
//!   (`swbtools probe --json --compact`, three equal runs). A point is a
//!   `pixels` row's color at a point of the element's box. Chromium dithers
//!   CSS gradients and swb does not (backlog: the dither of ADR 0051 section
//!   14), so a channel may differ by [`TOLERANCE`] levels. The test prints how
//!   many points are equal, within 2, within [`TOLERANCE`] and beyond it
//!   (`--nocapture`); a point beyond it fails the test, except in the rows of
//!   [`DEPARTURES`].
//! - the case of `tools/probes/css-radial-gradient-style.json`: the computed
//!   `background-image` of 35 forms (`tests/data/css-radial-gradient-style.json`),
//!   which must be equal except for the forms of [`STYLE_DEPARTURES`].

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Pixmap, Size, Url};

use common::probe_rows::{load_cases, number, viewport_of};
use common::{OnePage, answer, new_page, on_page_threads};

/// The largest difference of a channel that counts as equal (the dither is
/// +-1 level, the rounding of the premultiplied interpolation another).
const TOLERANCE: i32 = 3;

/// Rows where swb differs from Chromium for a reason that is not the
/// gradient: (case, label, the number of points beyond [`TOLERANCE`] that
/// the row has, why). A row with fewer or more points fails.
const DEPARTURES: &[(&str, &str, usize, &str)] = &[
    (
        "rg-size-repeat-position",
        "#z5[1]",
        73,
        "`background-repeat: round` is painted as `repeat` (backlog: `space` and `round`)",
    ),
    (
        "rg-size-repeat-position",
        "#z14[1]",
        12,
        "the dashes of a dashed border start elsewhere: swb shows the layer in a gap where Chromium has a dash",
    ),
    (
        "rg-size-repeat-position",
        "#z18[1]",
        3,
        "anti-aliasing at the curve of a rounded corner (the layer is clipped by it)",
    ),
    (
        "rg-size-repeat-position",
        "#z19[1]",
        143,
        "`background-attachment: fixed` on a box below the first screen of a full-page capture: \
         Chromium paints nothing, swb the layer",
    ),
    (
        "rg-behind-text-and-over-background",
        "#f[1]",
        1,
        "anti-aliasing at a rounded corner of an `overflow: hidden` box",
    ),
    (
        "rg-behind-text-and-over-background",
        "#h[1]",
        6,
        "anti-aliasing at the curve of `border-radius: 50%`",
    ),
    (
        "rg-behind-text-and-over-background",
        "#i[1]",
        1,
        "anti-aliasing at the edge of a rotated box (its shadow was off until M19 step 3b)",
    ),
    (
        "rg-syntax-and-invalid",
        "#y0[1]",
        147,
        "the color interpolation method (`in oklab`) is not supported: swb drops the declaration",
    ),
    (
        "rg-syntax-and-invalid",
        "#y1[1]",
        147,
        "the color interpolation method (`in srgb`) is not supported: swb drops the declaration",
    ),
    (
        "rg-syntax-and-invalid",
        "#y2[1]",
        147,
        "the color interpolation method (`in hsl`) is not supported: swb drops the declaration",
    ),
    (
        "rg-syntax-and-invalid",
        "#y3[1]",
        147,
        "the color interpolation method (`in hsl longer hue`) is not supported: swb drops the declaration",
    ),
    (
        "rg-syntax-and-invalid",
        "#y4[1]",
        147,
        "the color interpolation method (`in oklch`) is not supported: swb drops the declaration",
    ),
];

/// The forms of the computed-style case where swb's `background-image`
/// differs from Chromium's: (the input, why).
const STYLE_DEPARTURES: &[(&str, &str)] = &[
    (
        "radial-gradient(circle, currentcolor, transparent)",
        "swb keeps `currentcolor` in a gradient's computed value (also for the linear gradient), \
         Chromium resolves it",
    ),
    (
        "repeating-linear-gradient(90deg, red)",
        "swb stores the angle of a linear gradient, so `90deg` comes back as `to right` \
         (Chromium keeps the form that the page wrote; not part of this step)",
    ),
];

/// The counts of the points of a run, by the largest difference of a
/// channel: equal, within 2, within [`TOLERANCE`], beyond.
#[derive(Clone, Copy, Default)]
struct Counts {
    equal: usize,
    within_2: usize,
    within_tolerance: usize,
    beyond: usize,
}

impl Counts {
    fn add(&mut self, difference: i32) {
        match difference {
            0 => self.equal += 1,
            1..=2 => self.within_2 += 1,
            d if d <= TOLERANCE => self.within_tolerance += 1,
            _ => self.beyond += 1,
        }
    }

    fn total(&self) -> usize {
        self.equal + self.within_2 + self.within_tolerance + self.beyond
    }

    fn merge(&mut self, other: Counts) {
        self.equal += other.equal;
        self.within_2 += other.within_2;
        self.within_tolerance += other.within_tolerance;
        self.beyond += other.beyond;
    }
}

/// The color of the screenshot at (`x`, `y`); white outside it, as in the
/// probe.
fn rgb_at(shot: &Pixmap, x: i64, y: i64) -> [u8; 3] {
    match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) => shot.pixel(x, y).map_or([255; 3], |p| {
            let p = p.demultiply();
            [p.red(), p.green(), p.blue()]
        }),
        _ => [255; 3],
    }
}

/// The failure of a `pixels` row of the case `name`, and its counts.
fn pixel_row(name: &str, shot: &Pixmap, result: &Value) -> (Option<String>, Counts) {
    let label = result["label"].as_str().unwrap();
    let listed = DEPARTURES
        .iter()
        .find(|(c, l, ..)| *c == name && *l == label)
        .map(|&(_, _, count, _)| count);
    let area = result["area"].as_array().unwrap();
    let (left, top) = (
        number(&area[0]).round() as i64,
        number(&area[1]).round() as i64,
    );
    let mut counts = Counts::default();
    let mut beyond = Vec::new();
    let points = result["points"].as_array().unwrap();
    for (point, want) in points.iter().zip(result["pixels"].as_array().unwrap()) {
        let (px, py) = (point[0].as_i64().unwrap(), point[1].as_i64().unwrap());
        let got = rgb_at(shot, left + px, top + py);
        let want: Vec<i32> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let difference = got
            .iter()
            .zip(&want)
            .map(|(g, w)| (i32::from(*g) - w).abs())
            .max()
            .unwrap_or(0);
        counts.add(difference);
        if difference > TOLERANCE {
            beyond.push(format!("({px}, {py}): swb {got:?}, Chromium {want:?}"));
        }
    }
    let failure = (beyond.len() != listed.unwrap_or(0)).then(|| {
        format!(
            "{name} {label}: {} of {} points differ by more than {TOLERANCE} (listed: {}): {}",
            beyond.len(),
            points.len(),
            listed.unwrap_or(0),
            beyond
                .iter()
                .take(6)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        )
    });
    (failure, counts)
}

/// The failures of a `js` row of the computed-style case: the list of
/// `input => computed value` strings.
fn style_row(name: &str, page: &mut Page, result: &Value) -> Vec<String> {
    let got = answer(page, result["label"].as_str().unwrap());
    let (got, want) = (got.as_array().unwrap(), result["value"].as_array().unwrap());
    assert_eq!(got.len(), want.len(), "{name}: the number of forms");
    let mut failures = Vec::new();
    for (got, want) in got.iter().zip(want) {
        let (got, want) = (got.as_str().unwrap(), want.as_str().unwrap());
        let input = want.split(" => ").next().unwrap_or_default();
        let listed = STYLE_DEPARTURES.iter().any(|(form, _)| *form == input);
        match (got == want, listed) {
            (false, false) => failures.push(format!("{name}: swb `{got}`, Chromium `{want}`")),
            (true, true) => failures.push(format!(
                "{name}: `{input}` matches Chromium now: remove it from STYLE_DEPARTURES"
            )),
            _ => {}
        }
    }
    failures
}

/// The failures and the counts of one case.
fn run_case(case: &'static Value, answers: &'static Value) -> (Vec<String>, Counts) {
    let name = case["name"].as_str().unwrap();
    let html = case["html"].as_str().unwrap();
    let size: Size = viewport_of(answers);
    let mut page: Page = new_page(Arc::new(OnePage::with_data_urls(html)), 2, size);
    page.set_javascript(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    common::settle(&mut page);
    let shot = page.screenshot(true).unwrap();
    let mut failures = Vec::new();
    let mut counts = Counts::default();
    for result in answers["results"].as_array().unwrap() {
        match result["kind"].as_str().unwrap() {
            "pixels" => {
                let (failure, row_counts) = pixel_row(name, &shot, result);
                failures.extend(failure);
                counts.merge(row_counts);
            }
            "js" => failures.extend(style_row(name, &mut page, result)),
            other => failures.push(format!("{name}: unknown row kind {other}")),
        }
    }
    (failures, counts)
}

#[test]
fn radial_gradient_probe_cases_match_chromium() {
    let mut cases = load_cases(
        "tools/probes/css-radial-gradient.json",
        include_str!("data/css-radial-gradient.json"),
    );
    cases.extend(load_cases(
        "tools/probes/css-radial-gradient-style.json",
        include_str!("data/css-radial-gradient-style.json"),
    ));
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answers)| move || run_case(case, answers)),
    );
    let mut counts = Counts::default();
    let mut failures = Vec::new();
    for (f, c) in runs {
        failures.extend(f);
        counts.merge(c);
    }
    eprintln!(
        "{} points: {} equal, {} within 2, {} within {TOLERANCE}, {} beyond",
        counts.total(),
        counts.equal,
        counts.within_2,
        counts.within_tolerance,
        counts.beyond
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
