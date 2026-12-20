//! SMIL animation of inline SVG (M17 step 3a, ADR 0049): the cases of the
//! Chromium probes `tools/probes/smil-clock.json` (44 cases: the clock page
//! of target 11 at fixed times) and `tools/probes/smil.json` (311 cases:
//! SMIL on its own), with the answers of Chromium 148
//! (`tests/data/smil-clock.json` and `smil.json`: `swbtools probe --json
//! --compact`, three runs that agree up to the noise below).
//!
//! Each case page runs in swb with scripts on, the case's fixed clock
//! (`now`, and virtual time for `now_frozen`, as `swb --now MS
//! --virtual-time` in the probe tool) and its files (the clock's
//! `earth-clock.js`). The rows run in order; a full-page screenshot after
//! the `js` rows before it gives an `ink` or `pixels` row, as in Chromium.
//! Rows:
//!
//! - `js`: the value of the expression; numbers within [`NUMBER_TOLERANCE`],
//!   also the numbers inside strings (`"rect=36.93,..."`, `"685.15px"`),
//!   whose other characters must be equal;
//! - `ink`: the sum of the darkness of the area within [`INK_TOLERANCE`]
//!   of Chromium's (Chromium's own runs differ by up to 0.01 %; swb's
//!   strokes of circles and its text have 2 % to 4 % more ink, and the ends
//!   of its dashes on circles differ by up to 0.2 px, ADR 0050), and each
//!   edge of the box of the ink within 1 px;
//! - `pixels`: each channel within [`PIXEL_TOLERANCE`] (anti-aliasing at
//!   edges).
//!
//! The clock's cases depend on the time zone for the offsets that
//! `new Date(string)` reads back. Each case names its zone (`time_zone`,
//! `Europe/Zagreb`), which Chromium had as the zone of its context; the
//! test gives swb the same zone through the page clock
//! (`PageClock::set_time_zone`), so the result does not depend on the
//! machine's zone. All cases run in virtual time.
//!
//! `smil.json` and `smil-3b.json` (96 cases that step 3b added: the value
//! types, `additive`, `accumulate`, conditional processing; Chromium's
//! answers in `tests/data/smil-3b.json`) run every case and fail for a case
//! that differs and is not in [`SMIL_DEPARTURES`] or [`SMIL_3B_DEPARTURES`]
//! (or that is in the list and is equal now: then the list is out of date).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, Pixmap, TimeZone, Url};

use common::probe_rows::{self, CaseSite, load_cases, viewport_of};
use common::{CASE_PAGE, answer, iso_utc_ms, new_page, on_page_threads};

/// The largest difference of a number of a `js` row: times, dash offsets
/// and matrix entries (6 significant digits).
const NUMBER_TOLERANCE: f64 = 0.01;

/// The largest difference of a number of a box (`getBoundingClientRect()`
/// of the clock's marker lines and labels, the `rect=` and `bbox=` of
/// `smil.json`): the box of a text differs by up to 1 px where Chromium
/// measures the font at the scaled size (the narrow window's `viewBox`
/// scale; ADR 0050).
const BOX_TOLERANCE: f64 = 1.05;

/// The largest relative difference of the ink of a row. The clock's ink in
/// swb is 1.0 % to 1.3 % above Chromium's: the strokes of its circles (the
/// rings of the month, year, hour, minute and second) have 2 % to 4 % more
/// ink each (tiny-skia's anti-aliasing; measured ring by ring on
/// `motion-t61`), the same with and without SMIL.
const INK_TOLERANCE: f64 = 0.015;

/// The smallest allowed difference of ink, in pixels of full ink.
const INK_FLOOR: f64 = 0.5;

/// The largest difference of one channel at a point.
const PIXEL_TOLERANCE: i32 = 64;

/// The points of `pixels` rows where swb departs from Chromium: (case,
/// point, why). The point is not compared; a point that is equal now fails
/// the test.
const PIXEL_DEPARTURES: &[(&str, [i64; 2], &str)] = &[
    (
        "first-view-capture-time",
        [328, 114],
        "the edge of a glyph of a label: swb's unhinted outlines (ADR 0050)",
    ),
    (
        "motion-at-full-minute-t3599_5",
        [381, 337],
        "the edge of the K of the label TK: swb's unhinted outlines (ADR 0050)",
    ),
    (
        "motion-at-full-minute-t3599_5",
        [109, 319],
        "the edge of the S of the label SF: swb's unhinted outlines (ADR 0050)",
    ),
    (
        "motion-at-full-minute-t3601",
        [381, 337],
        "the edge of the K of the label TK: swb's unhinted outlines (ADR 0050)",
    ),
    (
        "motion-at-full-minute-t3601",
        [109, 319],
        "the edge of the S of the label SF: swb's unhinted outlines (ADR 0050)",
    ),
];
/// The cases of `smil.json` that differ from Chromium in swb, by reason
/// (M17 step 3b; `docs/milestone-records.md`, M17 "Step 3b results"). Reasons marked "not
/// in M17" are outside the plan's works item 7.
const SMIL_DEPARTURES: &[&str] = &[
    // Not in M17: `calcMode` `paced` and `spline`, syncbase `begin`, `min`
    // and `max`.
    "animate-calcmode-paced",
    "animate-calcmode-spline",
    "begin-syncbase",
    "begin-syncbase-offset",
    "max",
    "min-max",
    // Not in M17: `animateMotion`.
    "animate-motion-exists",
    // Not in M17: the members of `SVGAnimationElement` (`beginElement()`,
    // `getStartTime()`, `targetElement`, ...), `animVal` of the length
    // interfaces, `getScreenCTM()` and `getCTM()`.
    "api-element-getters",
    "api-pause-seek-unpause",
    "mutation-animate-in-non-svg-parent-and-detached-target",
    "mutation-remove-target-during",
    "observe-circle-r",
    "observe-rect-width-values",
    "transform-counter-rotation-text",
    "type-viewbox-root",
    // The computed value of a mix of `currentColor` and a color is
    // serialized as `color(srgb ...)` (swb's `color-mix()`), Chromium's is
    // `rgb(...)`; the painted colors are equal.
    "type-color-fill-currentcolor",
    // No paint servers in inline SVG (the backlog of M13): `stop-color`,
    // `offset` and `gradientTransform` of a gradient, a mask and a
    // pattern.
    "structure-animate-in-mask-and-pattern",
    "transform-gradient-transform",
    "type-color-stop-color",
    "type-offset-gradient",
    // Geometry as CSS properties (the backlog of M17): an author rule or an
    // `!important` declaration of `width` on an SVG shape (swb's layout
    // reads the attribute only).
    "css-important-rule-vs-animate",
    "css-inline-important-vs-animate",
    // Not in M17: an animated `class` and an animated `href` (the target of
    // a `use`), and the position list `x` of a `text`.
    "css-attribute-name-xlink-href",
    "set-class",
    "type-x-list",
    // Not SMIL: `transform-box: fill-box` for SVG elements, the box of an
    // element under a `display: none` ancestor, and a shape in a `switch`.
    "observe-getComputedStyle-of-hidden-ancestor",
    "structure-animate-switch-and-hidden",
    "transform-css-transform-property-and-origin",
    // No rendering update runs between two evaluations of the test, which
    // drops the animations of a removed `svg` (Playwright's evaluations in
    // Chromium have frames between them).
    "mutation-remove-svg-and-reinsert",
];

/// The cases of `smil-3b.json` (cases that step 3b added to the probes of
/// step 1) that differ from Chromium in swb, by reason.
const SMIL_3B_DEPARTURES: &[&str] = &[
    // The value of a color at an exact half of an 8-bit step (8.5 at
    // 3.9 s): Chromium gives 8, swb 9. Chromium's rounding of an exact
    // .5 is not known (one case measured; review of step 3b).
    "color-keytimes",
    // `currentColor` mix: see `type-color-fill-currentcolor`.
    "color-to-currentcolor",
    // `inherit` as a color value (the parent's fill) and `flood-color` (no
    // filter primitives with their own properties).
    "color-inherit",
    "color-flood",
    // The value under a `to` animation from an author style rule (the
    // cascaded value; swb reads the `style` attribute, the attribute, the
    // ancestors and the initial value).
    "to-underlying-css-rule",
];

/// The page of `case`, loaded with the case's clock and files (scripts).
fn open(case: &Value, results: &Value) -> Page {
    let site = CaseSite::of_case(case).typed("text/javascript");
    let mut page = new_page(Arc::new(site), 2, viewport_of(results));
    page.set_javascript(true);
    let now = case["now"].as_str().map(|now| {
        let parsed = iso_utc_ms(now);
        assert!(parsed.is_some(), "the case's `now` is an ISO time: {now}");
        parsed.unwrap_or_default()
    });
    // Virtual time for every case: the samples seek with `setCurrentTime`,
    // so the test does not depend on the speed of the machine (review of
    // step 3a).
    let clock = PageClock::new(ClockMode::Virtual, now);
    // The case's zone, as Chromium had it (`time_zone`), not the machine's.
    if let Some(zone) = case["time_zone"].as_str() {
        let zone = TimeZone::from_spec(zone);
        assert!(zone.is_ok(), "the case's time zone is known: {zone:?}");
        if let Ok(zone) = zone {
            clock.set_time_zone(zone);
        }
    }
    page.set_clock(clock);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// The numbers and the other text of `s`: numbers become `#` in the text.
/// Not the same as `split_numbers` of `css_small_features.rs` and
/// `common/media_probe.rs`: a number here starts with a digit, a digit after
/// `-` or a digit after `.`, and has an exponent of `e` or `E` with digits or
/// a `-` after it (no `+`); the others differ in these rules, so the three
/// stay apart.
fn split_numbers(s: &str) -> (String, Vec<f64>) {
    let mut text = String::new();
    let mut numbers = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts = c.is_ascii_digit()
            || (c == '-' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit));
        if !starts {
            text.push(c);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < chars.len()
            && (chars[i].is_ascii_digit()
                || chars[i] == '.'
                || ((chars[i] == 'e' || chars[i] == 'E')
                    && chars
                        .get(i + 1)
                        .is_some_and(|d| d.is_ascii_digit() || *d == '-')))
        {
            if chars[i] == 'e' || chars[i] == 'E' {
                i += 1;
            }
            i += 1;
        }
        let token: String = chars[start..i].iter().collect();
        match token.parse::<f64>() {
            Ok(n) => {
                numbers.push(n);
                text.push('#');
            }
            Err(_) => text.push_str(&token),
        }
    }
    (text, numbers)
}

/// True if `a` and `b` are equal; numbers within [`NUMBER_TOLERANCE`], also
/// inside strings, and within [`BOX_TOLERANCE`] under the keys `lines` and
/// `labels` and in the parts `rect=` and `bbox=` of a string (`boxes`); a
/// string that is JSON counts as the value that it holds.
fn same(a: &Value, b: &Value, boxes: bool) -> bool {
    let tolerance = if boxes {
        BOX_TOLERANCE
    } else {
        NUMBER_TOLERANCE
    };
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= tolerance
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b, boxes))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, a)| {
                    let boxes = boxes || k == "lines" || k == "labels";
                    y.get(k).is_some_and(|b| same(a, b, boxes))
                })
        }
        (Value::String(x), Value::String(y)) => {
            if let (Ok(x), Ok(y)) = (
                serde_json::from_str::<Value>(x),
                serde_json::from_str::<Value>(y),
            ) && (x.is_array() || x.is_object())
            {
                return same(&x, &y, boxes);
            }
            same_text(x, y, boxes)
        }
        _ => a == b,
    }
}

/// True if the strings `x` and `y` are equal but for their numbers, which
/// agree within the tolerances of [`same`]; the numbers after `rect=` or
/// `bbox=` up to the next ` | ` or line are boxes.
fn same_text(x: &str, y: &str, boxes: bool) -> bool {
    let parts = |s: &str| -> Vec<(String, bool)> {
        s.split('\n')
            .flat_map(|line| line.split(" | "))
            .map(|part| {
                let is_box = boxes || part.starts_with("rect=") || part.starts_with("bbox=");
                (part.to_owned(), is_box)
            })
            .collect()
    };
    let (px, py) = (parts(x), parts(y));
    px.len() == py.len()
        && px.iter().zip(&py).all(|((a, is_box), (b, _))| {
            let tolerance = if *is_box {
                BOX_TOLERANCE
            } else {
                NUMBER_TOLERANCE
            };
            let ((ta, na), (tb, nb)) = (split_numbers(a), split_numbers(b));
            ta == tb
                && na.len() == nb.len()
                && na.iter().zip(&nb).all(|(a, b)| (a - b).abs() <= tolerance)
        })
}

/// The failures of one case.
fn run_case(case: &Value, results: &Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let mut page = open(case, results);
    let rows = results["results"].as_array().unwrap();
    let mut failures = Vec::new();
    let mut shot: Option<Pixmap> = None;
    // For each of `PIXEL_DEPARTURES`: whether a row of this case differs at it.
    let mut departing = vec![false; PIXEL_DEPARTURES.len()];
    for (row, result) in rows.iter().enumerate() {
        let failure = match result["kind"].as_str().unwrap() {
            "js" => {
                // A later `ink` or `pixels` row sees the page after this row,
                // as Chromium's screenshot does.
                shot = None;
                let expression = result["label"].as_str().unwrap();
                let got = answer(&mut page, expression);
                (!same(&got, &result["value"], false)).then(|| {
                    format!(
                        "{name} #{row} js {expression}: swb {got}, Chromium {}",
                        result["value"]
                    )
                })
            }
            kind @ ("ink" | "pixels") => {
                let pixmap = shot.get_or_insert_with(|| page.screenshot(true).unwrap());
                if kind == "ink" {
                    probe_rows::ink_row(name, row, pixmap, result, INK_TOLERANCE, INK_FLOOR)
                } else {
                    for (i, d) in PIXEL_DEPARTURES.iter().enumerate() {
                        // The departure still differs in this row.
                        let differs = d.0 == name
                            && probe_rows::pixels_row(name, row, pixmap, result, |point, _| {
                                (point == d.1).then_some(PIXEL_TOLERANCE)
                            })
                            .is_some();
                        departing[i] |= differs;
                    }
                    probe_rows::pixels_row(name, row, pixmap, result, |point, _| {
                        let departs = PIXEL_DEPARTURES.iter().any(|d| d.0 == name && d.1 == point);
                        (!departs).then_some(PIXEL_TOLERANCE)
                    })
                }
            }
            other => Some(format!("{name} #{row}: unknown kind {other}")),
        };
        failures.extend(failure);
    }
    // A point of the list that no row of the case has, or that is equal to
    // Chromium's in every row that has it: the list is out of date.
    for (d, _) in PIXEL_DEPARTURES
        .iter()
        .zip(&departing)
        .filter(|(d, departing)| d.0 == name && !**departing)
    {
        failures.push(format!(
            "{name}: the pixel departure {:?} is equal to Chromium's now or is not a point of the case; remove it from PIXEL_DEPARTURES ({})",
            d.1, d.2
        ));
    }
    failures
}

/// Runs the cases of `probe` against `answers`, a few pages at a time; the
/// failures of each case by name.
fn run_file(probe: &str, answers: &'static str) -> Vec<(String, Vec<String>)> {
    let cases = load_cases(probe, answers);
    let mut out = Vec::new();
    for chunk in cases.chunks(24) {
        let runs = on_page_threads(chunk.iter().map(|&(case, results)| {
            move || {
                let name = case["name"].as_str().unwrap().to_owned();
                (name, run_case(case, results))
            }
        }));
        out.extend(runs);
    }
    out
}

#[test]
fn smil_clock_probe_cases_match_chromium() {
    let runs = run_file(
        "tools/probes/smil-clock.json",
        include_str!("data/smil-clock.json"),
    );
    let failures: Vec<String> = runs.into_iter().flat_map(|(_, f)| f).collect();
    assert!(
        failures.is_empty(),
        "{} rows differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Runs the cases of `probe` against `answers` and checks that exactly the
/// cases of `departures` differ from Chromium; the failures of a departure
/// print with `SMIL_SHOW_DEPARTURES=1`.
fn check_with_departures(probe: &str, answers: &'static str, departures: &[&str]) {
    let runs = run_file(probe, answers);
    let mut unexpected = Vec::new();
    let mut fixed = Vec::new();
    let mut equal = 0;
    for (name, failures) in &runs {
        let departs = departures.contains(&name.as_str());
        match (failures.is_empty(), departs) {
            (true, false) => equal += 1,
            (true, true) => fixed.push(name.clone()),
            (false, false) => unexpected.extend(failures.iter().cloned()),
            (false, true) => {
                if std::env::var_os("SMIL_SHOW_DEPARTURES").is_some() {
                    eprintln!("DEPARTURE {name}:\n  {}", failures.join("\n  "));
                }
            }
        }
    }
    eprintln!("{probe}: {equal} of {} cases equal to Chromium", runs.len());
    assert!(
        unexpected.is_empty() && fixed.is_empty(),
        "cases that differ ({}):\n{}\ncases in the departure list that are equal now: {fixed:?}",
        unexpected.len(),
        unexpected.join("\n")
    );
}

#[test]
fn smil_probe_cases_match_chromium_but_the_departures() {
    check_with_departures(
        "tools/probes/smil.json",
        include_str!("data/smil.json"),
        SMIL_DEPARTURES,
    );
}

#[test]
fn smil_3b_probe_cases_match_chromium_but_the_departures() {
    check_with_departures(
        "tools/probes/smil-3b.json",
        include_str!("data/smil-3b.json"),
        SMIL_3B_DEPARTURES,
    );
}
