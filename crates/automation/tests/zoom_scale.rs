//! Layout at a device scale (M24 step 4a, ADR 0063 section 5): the `z4-*`
//! cases of the Chromium probe `tools/probes/zoom-scale.json` run here in
//! swb headless, each at its `scale` (the device scale that the window's
//! zoom makes; the case's viewport is the window in device px), and the `js`
//! answers are compared with the ones that Chromium 148 gave
//! (`tests/data/zoom-scale.json`: the rows of
//! `uv run --project tools swbtools probe --json --compact --case z4-... tools/probes/zoom-scale.json`
//! with every `z4-*` case, one of three equal runs; of the rows only the `js`
//! ones are kept, without `label`: the `boxes` queries are compared by
//! `swbtools probe --with-swb`, not here).
//!
//! The numbers are compared within [`tolerance`]: 1/64 device px (one layout
//! unit) and a relative 1e-5. Chromium adds up layout units (each size cut
//! to 1/64 device px); swb adds up `f32` CSS px and snaps only the sizes that
//! ADR 0063 section 5 names, so sums can be one unit apart. Each other
//! difference is a row of [`DEPARTURES`], with the largest difference that
//! the test accepts (measured, in device px) and the reason. The test fails
//! when a row accepts nothing (the departure is gone: remove the row) and
//! when a difference is larger than its row.
//!
//! `ZOOM_SCALE_CASE=NAME` runs one case, `ZOOM_SCALE_DUMP=1` prints swb's
//! answers.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;
use common::{DataUrls, OnePage, answer, on_page_thread, repo_root};

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{FontContext, Page, PageConfig, Size, Url};

/// Where swb departs from Chromium on purpose or not yet.
struct Departure {
    /// The cases: a name, or a prefix that ends with `-`.
    cases: &'static str,
    /// The largest difference of a number in device px.
    device_px: f64,
    /// A text that swb gives where Chromium gives another (`""`: none).
    text: &'static str,
    reason: &'static str,
}

/// The rows of the departures; the first row that fits is the case's.
const DEPARTURES: &[Departure] = &[
    Departure {
        cases: "z4-lines-09",
        device_px: 1.02,
        text: "",
        reason: "`vertical-align: super` at 0.9 is 1 device px off (`vs`; the other \
                 scales are equal), and the line heights drift as in the other \
                 `z4-lines-*`",
    },
    Departure {
        cases: "z4-lines-",
        device_px: 0.15,
        text: "",
        reason: "swb does not cut `line-height` lengths to layout units: the y of the \
                 divs drifts by up to 0.14 device px after 70 lines",
    },
    Departure {
        cases: "z4-flex-",
        device_px: 0.04,
        text: "",
        reason: "item positions within 2/64 device px (swb truncates the item sizes, \
                 Chromium also the sums)",
    },
    Departure {
        cases: "z4-leading-067",
        device_px: 1.1,
        text: "",
        reason: "half-leading of `line-height: 1.5` at 14 px at 0.667: the line of \
                 `14_1_5` is 1 device px lower in swb (leading that is not whole \
                 layout units)",
    },
    Departure {
        cases: "z4-leading-",
        device_px: 0.15,
        text: "",
        reason: "line heights are not cut to layout units: up to 0.14 device px of drift",
    },
    Departure {
        cases: "z4-controls-11",
        device_px: 9.1,
        text: "",
        reason: "`input size=20` is 8.2 CSS px wider in swb at 1.1 (Chromium 179.43, swb \
                 187.64, also in `--with-swb`; cause not found); the other rows as in \
                 `z4-controls-*`",
    },
    Departure {
        cases: "z4-controls-1",
        device_px: 1.05,
        text: "",
        reason: "the `select` is 1 px narrower at scale 1 (143, Chromium 144; not caused \
                 by the scale)",
    },
    Departure {
        cases: "z4-controls-",
        device_px: 2.05,
        text: "",
        reason: "the `select` is 1 to 2 device px higher, the text area and the select \
                 0.5 to 2 device px off in width (the text area's scroll bar is 15 CSS \
                 px; backlog of step 4a); the rows below move with them",
    },
    Departure {
        cases: "z4-borders-",
        device_px: 0.0,
        text: "3px",
        reason: "`outline-width: medium` (outline-style none) computes to 3 device px in \
                 Chromium (`3.33333px` at 0.9, `4.5px` at 0.667); swb gives 3px",
    },
    Departure {
        cases: "z4-scroll-08",
        device_px: 0.85,
        text: "",
        reason: "the document's `scrollHeight` is 5203 in swb, 5202 in Chromium: the \
                 heights of 5001.3 px and of the box are sums of layout units",
    },
];

/// True if the row `cases` applies to the case `name`.
fn applies(cases: &str, name: &str) -> bool {
    if cases.ends_with('-') {
        name.starts_with(cases)
    } else {
        name == cases
    }
}

/// The tolerance of a number: 1/64 device px (a layout unit) and `extra`
/// device px more, in CSS px at the case's scale, and a relative 1e-5 for
/// the `f32` noise (see the module comment).
fn tolerance(scale: f64, number: f64, extra: f64) -> f64 {
    (1.0 / 64.0 + extra) / scale + 1e-5 * number.abs().max(1.0)
}

/// True if `want` and `got` are equal, numbers within [`tolerance`] and
/// the text `text` in `got` where `want` has another.
fn same(scale: f64, extra: f64, text: &str, want: &Value, got: &Value) -> bool {
    match (want, got) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (a - b).abs() <= tolerance(scale, a.max(b), extra)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(scale, extra, text, x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, x)| b.get(k).is_some_and(|y| same(scale, extra, text, x, y)))
        }
        (Value::String(_), Value::String(b)) => want == got || (!text.is_empty() && b == text),
        _ => want == got,
    }
}

/// The page of a case at its window size and device scale.
fn open(case: &Value, viewport: (f32, f32)) -> Page {
    let url = "file:///case.html";
    // The `z4-webfont-*` cases load their fonts from `data:` URLs.
    let fetcher = DataUrls(OnePage {
        url,
        html: case["html"].as_str().unwrap().to_owned(),
    });
    let config = PageConfig {
        fetcher: Arc::new(fetcher),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let scale = case["scale"].as_f64().unwrap_or(1.0) as f32;
    let mut page = Page::new(
        config,
        FontContext::for_tests(),
        // The case file's viewport is the window in device px.
        Size::new(viewport.0 / scale, viewport.1 / scale),
        scale,
    );
    page.set_javascript(true);
    page.navigate(Url::parse(url).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
    page
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Chromium's `js` answers of each case, in the order of its `js` queries.
fn chromium_answers() -> Vec<(String, Vec<Value>)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zoom-scale.json");
    let data = read(&path);
    data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let rows = case["results"].as_array().unwrap();
            let values = rows.iter().map(|row| row["value"].clone()).collect();
            (case["name"].as_str().unwrap().to_owned(), values)
        })
        .collect()
}

/// Runs the `z4-*` cases (or `only`) and returns the failures.
fn run(only: Option<&str>) -> Vec<String> {
    let probe = read(&repo_root().join("tools/probes/zoom-scale.json"));
    let viewport = probe["viewport"].as_array().unwrap();
    let viewport = (
        viewport[0].as_f64().unwrap() as f32,
        viewport[1].as_f64().unwrap() as f32,
    );
    let dump = std::env::var_os("ZOOM_SCALE_DUMP").is_some();
    let expected = chromium_answers();
    let mut failures = Vec::new();
    // The rows that accepted a difference.
    let mut used = vec![false; DEPARTURES.len()];
    let mut seen = 0;
    for case in probe["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if !name.starts_with("z4-") || only.is_some_and(|o| o != name) {
            continue;
        }
        seen += 1;
        let Some((_, want)) = expected.iter().find(|(n, _)| n == name) else {
            failures.push(format!("{name}: no Chromium data"));
            continue;
        };
        let scale = case["scale"].as_f64().unwrap_or(1.0);
        let mut page = open(case, viewport);
        let steps = case["steps"].as_array().cloned().unwrap_or_default();
        if let Err(error) = swb_automation::run_steps(&mut page, &steps) {
            failures.push(format!("{name}: {error}"));
            continue;
        }
        let row = DEPARTURES.iter().position(|d| applies(d.cases, name));
        let (extra, text) =
            row.map_or((0.0, ""), |r| (DEPARTURES[r].device_px, DEPARTURES[r].text));
        let queries = case["measure"].as_array().unwrap();
        let sources = queries.iter().filter_map(|query| query["js"].as_str());
        for (index, source) in sources.enumerate() {
            let got = answer(&mut page, source);
            if dump {
                println!("{name} #{index}: {got}");
            }
            let want = &want[index];
            if !same(scale, extra, text, want, &got) {
                let reason = row.map_or("", |r| DEPARTURES[r].reason);
                failures.push(format!(
                    "{name} #{index}:\n  expected: {want}\n  actual:   {got}\n  accepted: {reason}"
                ));
            } else if let Some(r) = row
                && !same(scale, 0.0, "", want, &got)
            {
                used[r] = true;
            }
        }
    }
    assert!(seen > 0, "no case of the name {only:?}");
    if only.is_none() {
        for (row, used) in DEPARTURES.iter().zip(used) {
            if !used {
                failures.push(format!("{}: the departure is gone", row.cases));
            }
        }
    }
    failures
}

/// Every `z4-*` case against Chromium's answers.
#[test]
fn z4_cases_match_chromium() {
    on_page_thread(|| {
        let only = std::env::var("ZOOM_SCALE_CASE").ok();
        let failures = run(only.as_deref());
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
