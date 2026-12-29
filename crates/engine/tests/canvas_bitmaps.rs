//! `ImageBitmap`, `createImageBitmap`, `OffscreenCanvas` and SVG images on canvases (M26 step 8b,
//! ADR 0071 sections 8 to 10): the cases of the Chromium probe
//! `tools/probes/canvas-2d-bitmaps.json` with the answers of Chromium 148
//! (`tests/data/canvas-2d-bitmaps.json`; three runs agree byte for byte).
//!
//! Each case page runs in swb with scripts on, at `http://a.test/page.html` against a fake server
//! that serves the resources of the case (`$ORIGIN` is `http://a.test`, `$OTHER` is
//! `http://b.test`); its result object `R` (a promise) is compared key by key, and each key's
//! value in its parts (the items of an object or array, by path `key#item#...`): numbers within
//! [`NUMBER_TOLERANCE`], pixel lists (the probe's `D()`: `rrggbbaa` words, runs as `word*count`)
//! per premultiplied channel, other values exactly.
//!
//! - A pixel list may differ by the levels of its key in [`tables::BOUNDS`] (resampling and
//!   anti-aliasing differ from Chromium's).
//! - Other parts that differ are in [`tables::DEPARTURES`] with their reason.
//!
//! A departure that is equal now, and a bound that the measurement stays under by more than the
//! slack, fail the test (the tables are out of date). `SWB_BM_REPORT=<file>` writes every
//! difference and checks nothing; `SWB_BM_DUMP=<file>` writes swb's results in the form of the
//! answers file.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use swb_engine::Page;

use common::probe_rows::load_cases;
use common::{answer, on_page_threads};

#[path = "canvas_bitmaps/tables.rs"]
mod tables;

use tables::{BOUNDS, DEPARTURES, LEVEL_SLACK};

/// The largest difference of a number.
const NUMBER_TOLERANCE: f64 = 1e-6;

/// The resources of a case by path: text, content type, status and headers.
struct Resource {
    text: String,
    content_type: String,
    status: u16,
    headers: Vec<(String, String)>,
}

/// The page of `case`, loaded in virtual time against the fake server of its resources.
fn open(case: &Value) -> Page {
    let replace = |text: &str| {
        text.replace("/$FOLDER", "")
            .replace("$ORIGIN", "http://a.test")
            .replace("$OTHER", "http://b.test")
    };
    let html = replace(case["html"].as_str().unwrap());
    let mut files: HashMap<String, Resource> = HashMap::new();
    if let Some(resources) = case["resources"].as_object() {
        for (name, r) in resources {
            let headers = r["headers"]
                .as_object()
                .map(|h| {
                    h.iter()
                        .map(|(k, v)| (k.to_ascii_lowercase(), replace(v.as_str().unwrap())))
                        .collect()
                })
                .unwrap_or_default();
            files.insert(
                format!("/{name}"),
                Resource {
                    text: replace(r["text"].as_str().unwrap()),
                    content_type: r["content_type"]
                        .as_str()
                        .unwrap_or("text/plain")
                        .to_owned(),
                    status: r["status"].as_u64().unwrap_or(200) as u16,
                    headers,
                },
            );
        }
    }
    let files = Arc::new(files);
    let (page, _site) = common::open_site(&html, move |request| {
        let resource = files.get(request.url.path())?;
        let mut headers: swb_net::Headers = [("content-type", resource.content_type.as_str())]
            .into_iter()
            .collect();
        for (name, value) in &resource.headers {
            headers.append(name, value.as_str());
        }
        // A redirect: the response of its target, as the loader gives it.
        if resource.status == 302 {
            let target = resource.headers.iter().find(|(k, _)| k == "location")?;
            let target = swb_net::Url::parse(&target.1).ok()?;
            let target_resource = files.get(target.path())?;
            let headers: swb_net::Headers =
                [("content-type", target_resource.content_type.as_str())]
                    .into_iter()
                    .collect();
            return Some(swb_net::Response {
                url: target,
                status: 200,
                headers,
                body: target_resource.text.clone().into_bytes(),
                redirected: true,
            });
        }
        Some(swb_net::Response {
            url: request.url.clone(),
            status: resource.status,
            headers,
            body: resource.text.clone().into_bytes(),
            redirected: false,
        })
    });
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

/// The header (sizes and names) and the pixels of a text "w h Class list" (the list needs two or
/// more pixels).
fn list_in(text: &str) -> Option<(String, Vec<[i32; 4]>)> {
    let words: Vec<&str> = text.split(' ').collect();
    let first = words.iter().position(|w| is_pixel_word(w))?;
    let list = words[first..].join(" ");
    let head = words[..first].join(" ");
    pixels(&list).map(|p| (head, p))
}

fn is_pixel_word(word: &str) -> bool {
    let hex = word.split('*').next().unwrap_or("");
    hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// How a part of a value differs from Chromium's.
#[derive(Clone, Debug, PartialEq)]
enum Difference {
    /// Two pixel lists of one length: the largest channel difference and the pixels that differ.
    Pixels(i32, usize),
    /// Anything else that is not equal.
    Other(String),
}

/// The parts of `got` that differ from `want`, by path.
fn compare(path: &str, got: &Value, want: &Value, out: &mut Vec<(String, Difference)>) {
    let other = |out: &mut Vec<(String, Difference)>| {
        out.push((
            path.to_owned(),
            Difference::Other(format!("swb {got:.300}, Chromium {want:.300}")),
        ));
    };
    match (got, want) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if (a - b).abs() > NUMBER_TOLERANCE {
                other(out);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                compare(&format!("{path}#{i}"), x, y, out);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for (k, y) in b {
                let x = a.get(k).unwrap_or(&Value::Null);
                compare(&format!("{path}#{k}"), x, y, out);
            }
        }
        (Value::String(a), Value::String(b)) if a != b => compare_text(path, a, b, got, want, out),
        _ if got != want => other(out),
        _ => {}
    }
}

/// Two texts that differ: pixel lists, possibly after a header of sizes.
fn compare_text(
    path: &str,
    a: &str,
    b: &str,
    got: &Value,
    want: &Value,
    out: &mut Vec<(String, Difference)>,
) {
    if let (Some((head_a, ours)), Some((head_b, theirs))) = (list_in(a), list_in(b))
        && head_a == head_b
        && ours.len() == theirs.len()
    {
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
        return;
    }
    out.push((
        path.to_owned(),
        Difference::Other(format!("swb {got:.300}, Chromium {want:.300}")),
    ));
}

/// The parts of one case that differ: (key path, difference), and swb's results.
fn run_case(case: &Value, results: &Value) -> (Vec<(String, Difference)>, Vec<Value>) {
    let mut page = open(case);
    let mut out = Vec::new();
    let mut values = Vec::new();
    for result in results["results"].as_array().unwrap() {
        let expression = result["label"].as_str().unwrap();
        let got = answer(&mut page, expression);
        let want = &result["value"];
        match want.as_object() {
            Some(keys) => {
                for (key, value) in keys {
                    compare(key, got.get(key).unwrap_or(&Value::Null), value, &mut out);
                }
            }
            None => compare("R", &got, want, &mut out),
        }
        values.push(got);
    }
    (out, values)
}

/// The key of a part's path (its first component).
fn key_of(path: &str) -> &str {
    path.split('#').next().unwrap_or(path)
}

/// Every case and the differences of its parts.
fn run_all() -> Vec<(String, String, Difference)> {
    let cases = load_cases(
        "tools/probes/canvas-2d-bitmaps.json",
        include_str!("data/canvas-2d-bitmaps.json"),
    );
    let mut all = Vec::new();
    let mut swb = serde_json::Map::new();
    for chunk in cases.chunks(4) {
        let runs = on_page_threads(chunk.iter().map(|&(case, results)| {
            let name = case["name"].as_str().unwrap().to_owned();
            move || (name, run_case(case, results))
        }));
        for (name, (parts, values)) in runs {
            all.extend(parts.into_iter().map(|(p, d)| (name.clone(), p, d)));
            swb.insert(name, Value::Array(values));
        }
    }
    if let Some(file) = std::env::var_os("SWB_BM_DUMP") {
        std::fs::write(file, Value::Object(swb).to_string()).unwrap();
    }
    all
}

/// The position of the departure of a part, if listed (by its path or its key).
fn departure(case: &str, path: &str) -> Option<usize> {
    DEPARTURES
        .iter()
        .position(|(c, k, _)| *c == case && (*k == path || *k == key_of(path)))
}

/// The bound of the pixel lists of a part, if listed (by its path or its key).
fn bound(case: &str, path: &str) -> Option<i32> {
    BOUNDS
        .iter()
        .find(|(c, k, _, _)| *c == case && (*k == path || *k == key_of(path)))
        .map(|(_, _, levels, _)| *levels)
}

#[test]
fn bitmap_and_svg_probe_cases_match_chromium() {
    let all = run_all();
    if let Some(file) = std::env::var_os("SWB_BM_REPORT") {
        let lines: Vec<String> = all
            .iter()
            .map(|(case, path, d)| match d {
                Difference::Pixels(m, n) => format!("{case}\t{path}\tpixels\t{m}\t{n}"),
                Difference::Other(text) => format!("{case}\t{path}\tother\t{text}"),
            })
            .collect();
        std::fs::write(file, lines.join("\n") + "\n").unwrap();
        return;
    }
    let mut failures = Vec::new();
    let mut used_departures = vec![false; DEPARTURES.len()];
    let mut measured: HashMap<(String, String), i32> = HashMap::new();
    for (case, path, difference) in &all {
        if let Some(d) = departure(case, path) {
            used_departures[d] = true;
            continue;
        }
        match difference {
            Difference::Pixels(levels, count) => match bound(case, path) {
                Some(allowed) => {
                    let entry = measured
                        .entry((case.clone(), key_of(path).to_owned()))
                        .or_default();
                    *entry = (*entry).max(*levels);
                    if *levels > allowed {
                        failures.push(format!(
                            "{case} {path}: differs by up to {levels} levels at {count} pixels (bound {allowed})"
                        ));
                    }
                }
                None => failures.push(format!(
                    "{case} {path}: differs by up to {levels} levels at {count} pixels"
                )),
            },
            Difference::Other(text) => failures.push(format!("{case} {path}: {text}")),
        }
    }
    let mut stale: Vec<String> = DEPARTURES
        .iter()
        .zip(&used_departures)
        .filter(|(_, used)| !**used)
        .map(|((c, k, _), _)| format!("departure {c} {k} is equal now"))
        .collect();
    for (case, key, levels, _) in BOUNDS {
        let got = measured
            .get(&((*case).to_owned(), (*key).to_owned()))
            .copied()
            .unwrap_or(0);
        if got + LEVEL_SLACK < *levels {
            stale.push(format!("bound {case} {key} {levels}: measured {got}"));
        }
    }
    assert!(
        failures.is_empty() && stale.is_empty(),
        "parts that differ ({}):\n{}\nout of date: {stale:#?}",
        failures.len(),
        failures.join("\n")
    );
}
