//! Canvas 2D shadows, `filter`, `toBlob` and the JPEG and WebP exports (M26
//! step 8a, ADR 0071 section 5 to 7): the cases of the Chromium probe
//! `tools/probes/canvas-2d-effects.json` with the answers of Chromium 148
//! (`tests/data/canvas-2d-effects.json`; three runs agree byte for byte).
//!
//! Each case page runs in swb with scripts on; its result object `R` (or the
//! promise of one) is compared key by key, and each key's value in its parts
//! (the items of an object or array, by path `key#item#...`): numbers within
//! [`NUMBER_TOLERANCE`], pixel lists (the probe's `D()`: `rrggbbaa` words,
//! runs as `word*count`) per premultiplied channel, other values exactly.
//!
//! - The pixel lists of a key may differ by the bound of the key in
//!   `tests/data/canvas-2d-effects-tolerances.tsv` (`case`, `key`, largest
//!   channel difference, number of pixels that differ; a key that is not
//!   listed is exact). The file is the measurement: `SWB_FX_REPORT=<file>`
//!   writes it (and the other differences) and checks nothing. Each key with
//!   a bound has its reason in [`tables::reason`].
//! - Other parts that differ are in [`tables::DEPARTURES`] with their reason.
//! - A case with `resources` runs against a fake server (see [`open`]).
//!
//! A bound that is larger than the measurement by more than the slack
//! ([`tables::TOLERANCE_SLACK`] levels, [`tables::pixel_slack`] pixels), and a
//! departure that is equal now, fail the test (the lists are out of date).
//! `SWB_FX_DUMP=<file>` writes swb's results in the form of the answers file.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, Url};

use common::probe_rows::{CaseSite, load_cases, viewport_of};
use common::{CASE_PAGE, answer, new_page, on_page_threads};

#[path = "canvas_effects/tables.rs"]
mod tables;

use tables::{DEPARTURES, TOLERANCE_SLACK};

/// The largest difference of a number.
const NUMBER_TOLERANCE: f64 = 1e-6;

/// The measured bounds: `case \t key \t largest difference` per line.
const TOLERANCES: &str = include_str!("data/canvas-2d-effects-tolerances.tsv");

/// The page of `case`, loaded in virtual time. A case with `resources` runs
/// at `http://a.test/page.html` against a fake server: `$ORIGIN` is
/// `http://a.test`, `$OTHER` is `http://b.test` (another origin), and the
/// resources are served by name at both (the probe tool's local server is
/// not used here).
fn open(case: &Value, results: &Value) -> Page {
    if let Some(resources) = case["resources"].as_object() {
        let html = case["html"]
            .as_str()
            .unwrap()
            .replace("/$FOLDER", "")
            .replace("$ORIGIN", "http://a.test")
            .replace("$OTHER", "http://b.test");
        let files: HashMap<String, (String, String)> = resources
            .iter()
            .map(|(name, r)| {
                let text = r["text"].as_str().unwrap().to_owned();
                let mime = r["content_type"]
                    .as_str()
                    .unwrap_or("text/plain")
                    .to_owned();
                (format!("/{name}"), (text, mime))
            })
            .collect();
        let (page, _site) = common::open_site(&html, move |request| {
            let (text, mime) = files.get(request.url.path())?;
            // swb does not taint a canvas by an SVG image of another origin
            // yet (M26 step 8b), so the SVG resources of the probe are a PNG
            // here (the probe's answers are Chromium's for the SVG, which it
            // taints like a PNG).
            if mime == "image/svg+xml" {
                return Some(common::png_response(&request.url, false));
            }
            let headers: swb_net::Headers = [("content-type", mime.as_str())].into_iter().collect();
            Some(swb_net::Response {
                url: request.url.clone(),
                status: 200,
                headers,
                body: text.clone().into_bytes(),
                redirected: false,
            })
        });
        return page;
    }
    let site = CaseSite::of_case(case).with_data_urls();
    let mut page = new_page(Arc::new(site), 2, viewport_of(results));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(60)));
    page
}

/// The premultiplied pixels of a pixel list (two or more pixels), or `None`
/// if `list` is none (a hash of 8 hex digits is one word, no list).
fn pixels(list: &str) -> Option<Vec<[i32; 4]>> {
    let mut out = Vec::new();
    for word in list.split(' ') {
        let (hex, count) = match word.split_once('*') {
            Some((hex, count)) => (hex, count.parse::<usize>().ok()?),
            None => (word, 1),
        };
        if hex.len() != 8 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let px = [0, 2, 4, 6].map(|i| i32::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0));
        let a = px[3];
        out.extend(std::iter::repeat_n(
            [px[0] * a / 255, px[1] * a / 255, px[2] * a / 255, a],
            count,
        ));
    }
    (out.len() >= 2).then_some(out)
}

/// How a part of a value differs from Chromium's.
#[derive(Clone, Debug, PartialEq)]
enum Difference {
    /// Two pixel lists of one length: the largest channel difference and
    /// the pixels that differ.
    Pixels(i32, usize),
    /// Anything else that is not equal.
    Other(String),
}

/// The parts of `got` that differ from `want`, by path.
fn compare(case: &str, path: &str, got: &Value, want: &Value, out: &mut Vec<(String, Difference)>) {
    let other = |out: &mut Vec<(String, Difference)>| {
        out.push((
            path.to_owned(),
            Difference::Other(format!("swb {got:.200}, Chromium {want:.200}")),
        ));
    };
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let tolerance = tables::number_tolerance(case, key_of(path));
            if !close(a.as_f64().unwrap(), b.as_f64().unwrap(), tolerance) {
                other(out);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                compare(case, &format!("{path}#{i}"), x, y, out);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for (k, y) in b {
                let x = a.get(k).unwrap_or(&Value::Null);
                compare(case, &format!("{path}#{k}"), x, y, out);
            }
        }
        (Value::String(a), Value::String(b)) if a != b => match (pixels(a), pixels(b)) {
            (Some(ours), Some(theirs)) if ours.len() == theirs.len() => {
                let mut max = 0;
                let mut count = 0;
                for (p, q) in ours.iter().zip(&theirs) {
                    let d = p
                        .iter()
                        .zip(q)
                        .map(|(u, v)| (u - v).abs())
                        .max()
                        .unwrap_or(0);
                    if d > 0 {
                        count += 1;
                        max = max.max(d);
                    }
                }
                if max > 0 {
                    out.push((path.to_owned(), Difference::Pixels(max, count)));
                }
            }
            _ => {
                // Numbers in text (the metrics) within the tolerance of the key.
                let tolerance = tables::number_tolerance(case, key_of(path));
                if !(tolerance != (0.0, 0.0) && close_text(a, b, tolerance)) {
                    other(out);
                }
            }
        },
        _ if got != want => other(out),
        _ => {}
    }
}

/// True if `a` and `b` are within `(absolute, relative)` of each other.
fn close(a: f64, b: f64, (absolute, relative): (f64, f64)) -> bool {
    let d = (a - b).abs();
    d <= NUMBER_TOLERANCE || d <= absolute || d <= relative * a.abs().max(b.abs())
}

/// True if two texts are equal but for numbers within the tolerance.
fn close_text(got: &str, want: &str, tolerance: (f64, f64)) -> bool {
    let split = |text: &str| -> Vec<String> {
        text.split([' ', ';', '|', '/'])
            .map(str::to_owned)
            .collect()
    };
    let (ours, theirs) = (split(got), split(want));
    ours.len() == theirs.len()
        && ours
            .iter()
            .zip(&theirs)
            .all(|(p, q)| match (p.parse::<f64>(), q.parse::<f64>()) {
                (Ok(m), Ok(n)) => close(m, n, tolerance),
                _ => p == q,
            })
}

/// The parts of one case that differ: (key path, difference), and swb's
/// results.
fn run_case(case: &Value, results: &Value) -> (Vec<(String, Difference)>, Vec<Value>) {
    let mut page = open(case, results);
    let mut out = Vec::new();
    let mut values = Vec::new();
    for result in results["results"].as_array().unwrap() {
        let expression = result["label"].as_str().unwrap();
        let got = answer(&mut page, expression);
        let want = &result["value"];
        match want.as_object() {
            Some(keys) => {
                for (key, value) in keys {
                    compare(
                        case["name"].as_str().unwrap(),
                        key,
                        got.get(key).unwrap_or(&Value::Null),
                        value,
                        &mut out,
                    );
                }
            }
            None => compare(case["name"].as_str().unwrap(), "R", &got, want, &mut out),
        }
        values.push(got);
    }
    (out, values)
}

/// The key of a part's path (its first component; the components are
/// joined by `#`, which no key of the probe has).
fn key_of(path: &str) -> &str {
    path.split('#').next().unwrap_or(path)
}

/// The departure of a part, if listed (by its path or its key).
fn departure(case: &str, path: &str) -> Option<usize> {
    DEPARTURES
        .iter()
        .position(|(c, k, _)| *c == case && (*k == path || *k == key_of(path)))
}

/// The bound of a key: the largest channel difference of its pixel lists
/// and the number of pixels that differ (over all of its lists).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bound {
    levels: i32,
    pixels: usize,
}

impl Bound {
    /// Adds the difference of one pixel list.
    fn add(&mut self, levels: i32, pixels: usize) {
        self.levels = self.levels.max(levels);
        self.pixels += pixels;
    }

    /// True if `self` (a bound) is larger than the measured `got` by more
    /// than the slack ([`TOLERANCE_SLACK`], [`tables::pixel_slack`]).
    fn stale(&self, got: Bound) -> bool {
        got.levels + TOLERANCE_SLACK < self.levels
            || got.pixels + tables::pixel_slack(self.pixels) < self.pixels
    }
}

/// The bounds of the data file by (case, key).
fn bounds() -> HashMap<(String, String), Bound> {
    TOLERANCES
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let mut parts = line.split('\t');
            let case = parts.next().unwrap().to_owned();
            let key = parts.next().unwrap().to_owned();
            let levels = parts.next().unwrap().parse().unwrap();
            let pixels = parts.next().unwrap().parse().unwrap();
            ((case, key), Bound { levels, pixels })
        })
        .collect()
}

/// Every case and the differences of its parts.
fn run_all() -> Vec<(String, String, Difference)> {
    let cases = load_cases(
        "tools/probes/canvas-2d-effects.json",
        include_str!("data/canvas-2d-effects.json"),
    );
    let mut all = Vec::new();
    let mut swb = serde_json::Map::new();
    for chunk in cases.chunks(10) {
        let runs = on_page_threads(chunk.iter().map(|&(case, results)| {
            let name = case["name"].as_str().unwrap().to_owned();
            move || (name, run_case(case, results))
        }));
        for (name, (parts, values)) in runs {
            all.extend(parts.into_iter().map(|(p, d)| (name.clone(), p, d)));
            swb.insert(name, Value::Array(values));
        }
    }
    if let Some(file) = std::env::var_os("SWB_FX_DUMP") {
        std::fs::write(file, Value::Object(swb).to_string()).unwrap();
    }
    all
}

/// Writes the report of `SWB_FX_REPORT`: the bounds (the largest
/// difference of each key's pixel lists and the pixels that differ, sorted)
/// and then the other differences, each line marked `other`; the listed
/// departures are left out.
fn report(file: &std::ffi::OsStr, all: &[(String, String, Difference)]) {
    let mut max: HashMap<(&str, &str), Bound> = HashMap::new();
    let mut others = Vec::new();
    for (case, path, difference) in all {
        if departure(case, path).is_some() {
            continue;
        }
        match difference {
            Difference::Pixels(m, n) => {
                max.entry((case, key_of(path))).or_default().add(*m, *n);
            }
            Difference::Other(text) => others.push(format!("{case}\t{path}\tother\t{text}")),
        }
    }
    let mut lines: Vec<String> = max
        .iter()
        .map(|((c, k), b)| format!("{c}\t{k}\t{}\t{}", b.levels, b.pixels))
        .collect();
    lines.sort();
    lines.extend(others);
    std::fs::write(file, lines.join("\n") + "\n").unwrap();
}

#[test]
fn canvas_text_and_path_probe_cases_match_chromium_within_the_bounds() {
    let all = run_all();
    if let Some(file) = std::env::var_os("SWB_FX_REPORT") {
        report(&file, &all);
        return;
    }
    let bounds = bounds();
    let mut failures = Vec::new();
    let mut used_departures = vec![false; DEPARTURES.len()];
    let mut measured: HashMap<(String, String), Bound> = HashMap::new();
    for (case, path, difference) in &all {
        if let Some(d) = departure(case, path) {
            used_departures[d] = true;
            continue;
        }
        match difference {
            Difference::Pixels(max, count) => {
                let key = (case.clone(), key_of(path).to_owned());
                measured.entry(key).or_default().add(*max, *count);
            }
            Difference::Other(text) => failures.push(format!("{case} {path}: {text}")),
        }
    }
    for (key, got) in &measured {
        match bounds.get(key) {
            Some(b) if got.levels <= b.levels && got.pixels <= b.pixels => {}
            b => failures.push(format!(
                "{} {}: differs by up to {} levels at {} pixels (bound {b:?})",
                key.0, key.1, got.levels, got.pixels
            )),
        }
    }
    let stale: Vec<String> = DEPARTURES
        .iter()
        .zip(&used_departures)
        .filter(|(_, used)| !**used)
        .map(|((c, k, _), _)| format!("departure {c} {k} is equal now"))
        .chain(bounds.iter().filter_map(|((c, k), b)| {
            let got = measured
                .get(&(c.clone(), k.clone()))
                .copied()
                .unwrap_or_default();
            b.stale(got)
                .then(|| format!("bound {c} {k} {b:?}: measured {got:?}"))
        }))
        .chain(
            bounds
                .keys()
                .filter(|(c, k)| tables::reason(c, k).is_none())
                .map(|(c, k)| format!("key {c} {k} has a bound and no reason")),
        )
        .collect();
    assert!(
        failures.is_empty() && stale.is_empty(),
        "parts that differ ({}):\n{}\nout of date: {stale:#?}",
        failures.len(),
        failures.join("\n")
    );
}

/// The page of a script that sets `window.R`, run as a probe case.
fn run_script(body: &str) -> Value {
    let html = format!(
        "<!DOCTYPE html><canvas id=c width=40 height=20 \
         style=\"color: rgb(0, 128, 0); font-size: 4px\"></canvas><script>\
         const x = document.getElementById('c').getContext('2d');\
         const px = (a, b) => Array.from(x.getImageData(a, b, 1, 1).data).join();\
         {body}</script>"
    );
    let case = serde_json::json!({"name": "extra", "html": html});
    let mut page = open(&case, &serde_json::json!({"viewport": [800, 600]}));
    answer(&mut page, "R")
}

/// Chromium 148 taints a canvas that drew a `drop-shadow()` with
/// `currentcolor` (a departure listed in the tables), so its color is not
/// in the probe: the color is the canvas element's `color` here.
#[test]
fn drop_shadow_currentcolor_is_the_color_of_the_canvas() {
    let r = run_script(
        "x.filter = 'drop-shadow(8px 0 0 currentcolor)'; x.fillStyle = '#f00';\
         x.fillRect(0, 5, 4, 4); const a = px(10, 6); x.reset();\
         x.filter = 'drop-shadow(8px 0 0)'; x.fillStyle = '#f00'; x.fillRect(0, 5, 4, 4);\
         window.R = [a, px(10, 6), px(2, 6)];",
    );
    assert_eq!(
        r,
        serde_json::json!(["0,128,0,255", "0,128,0,255", "255,0,0,255"])
    );
}

/// The `em` of a filter is the size in the context's `font` at the time of
/// the call (10 px at first), not the element's `font-size` (4 px here);
/// `rem` is the root's 16 px (Chromium 148, probe `fx-filter-details`).
#[test]
fn filter_lengths_use_the_font_of_the_context() {
    let r = run_script(
        "x.filter = 'drop-shadow(2em 0 0 #000)'; x.fillStyle = '#f00'; x.fillRect(0, 5, 4, 4);\
         const a = [px(2, 6), px(10, 6), px(22, 6)]; x.reset();\
         x.font = '5px serif'; x.filter = 'drop-shadow(2em 0 0 #000)'; x.font = '30px serif';\
         x.fillStyle = '#f00'; x.fillRect(0, 5, 4, 4); const b = [px(12, 6), px(8, 6)]; x.reset();\
         x.filter = 'drop-shadow(1rem 0 0 #000)'; x.fillStyle = '#f00'; x.fillRect(0, 5, 4, 4);\
         window.R = [a, b, [px(18, 6), px(22, 6)]];",
    );
    assert_eq!(
        r,
        serde_json::json!([
            ["255,0,0,255", "0,0,0,0", "0,0,0,255"],
            ["0,0,0,255", "0,0,0,0"],
            ["0,0,0,255", "0,0,0,0"]
        ])
    );
}

/// A canvas that is not in the document has no style: `currentcolor` is
/// black; `em` is the context's font size, as in the document.
#[test]
fn a_detached_canvas_filters_with_the_initial_style() {
    let r = run_script(
        "const k = document.createElement('canvas').getContext('2d');\
         k.canvas.width = 40; k.canvas.height = 20;\
         k.filter = 'drop-shadow(1em 0 0 currentcolor)'; k.fillRect(0, 5, 4, 4);\
         const q = (a, b) => Array.from(k.getImageData(a, b, 1, 1).data).join();\
         window.R = [q(2, 6), q(12, 6), q(18, 6)];",
    );
    assert_eq!(r, serde_json::json!(["0,0,0,255", "0,0,0,255", "0,0,0,0"]));
}
