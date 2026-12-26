//! Synchronous `XMLHttpRequest` in a window and `blob:` URLs of subresources against Chromium
//! 148 (M25 step 2, ADR 0065): the cases of `tools/probes/sync-xhr.json` and
//! `tools/probes/blob-urls.json` run here against the simulated probe server of
//! `common/probe_site.rs`, and each query is compared with the value that Chromium gave
//! (`crates/engine/tests/data/sync-xhr.json` and `blob-urls.json`: `uv run --project tools
//! swbtools probe --json tools/probes/FILE.json`, three runs equal apart from ports, the number
//! of the case folder and the UUIDs of the Blob URLs).
//!
//! `DEPARTURES` lists the queries where swb differs on purpose: the value that swb gives and
//! the reason. A query that is not in the list must be equal.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::on_page_thread;
use common::probe_site::{Probe, normalize, open, query};
use serde_json::Value;

const SYNC: Probe = Probe {
    file: "tools/probes/sync-xhr.json",
    chromium: "crates/engine/tests/data/sync-xhr.json",
};

const BLOB: Probe = Probe {
    file: "tools/probes/blob-urls.json",
    chromium: "crates/engine/tests/data/blob-urls.json",
};

/// A query where swb's value differs on purpose: (probe file, case, query index, swb's value as
/// JSON, why).
type Departure = (
    &'static str,
    &'static str,
    usize,
    &'static str,
    &'static str,
);

const SWB_BLOB: &str = "tools/probes/blob-urls.json";

const SHEET_TYPE: &str = "swb applies a style sheet whatever its type, also for http: Chromium in \
     standards mode ignores one that is not `text/css` or empty (and fires `load`); quirks mode \
     applies all (case `sheet-types-quirks`, equal)";

const IMAGE_CAPTURE: &str = "swb takes the content of a blob image at the end of the task, after \
     the microtasks (Chromium: in the microtask after `src` is set, so a revoke in a microtask \
     that follows is too late), and shares the decoded image of a URL between the elements \
     (Chromium: an element that sets a revoked URL gets an error, also if another element \
     loaded it before)";

const DEPARTURES: &[Departure] = &[
    (
        SWB_BLOB,
        "img-revoke",
        0,
        r#"["error","error","load:1x1","load:1x1",["load:1x1",true]]"#,
        IMAGE_CAPTURE,
    ),
    (
        SWB_BLOB,
        "sheet-types",
        0,
        r#"["text/css:load:rgb(1, 2, 3)","text/plain:load:rgb(1, 2, 3)","null:load:rgb(1, 2, 3)","text/html:load:rgb(1, 2, 3)","application/octet-stream:load:rgb(1, 2, 3)","image/png:load:rgb(1, 2, 3)"]"#,
        SHEET_TYPE,
    ),
];

/// The value that swb must give: the departure row, else Chromium's value.
fn wanted(probe: Probe, case: &str, index: usize, chromium: &Value) -> Value {
    DEPARTURES
        .iter()
        .find(|row| row.0 == probe.file && row.1 == case && row.2 == index)
        .map_or_else(
            || normalize(chromium),
            |row| serde_json::from_str(row.3).unwrap(),
        )
}

/// Runs the case and compares each query with the wanted value.
fn check(probe: Probe, name: &str) -> Vec<String> {
    let case = probe.case(name);
    let mut page = open(&case);
    let want = probe.expected(name);
    let mut failures = Vec::new();
    for (index, q) in case["measure"].as_array().unwrap().iter().enumerate() {
        let source = q["js"].as_str().unwrap();
        let got = normalize(&query(&mut page, source, None));
        let expected = wanted(probe, name, index, &want[index]);
        if got != expected {
            failures.push(format!(
                "{name} #{index}: {source}\n  expected: {expected}\n  actual:   {got}"
            ));
        }
    }
    failures
}

/// Runs the cases whose names start with one of `prefixes`, each on a page thread of its own.
fn run_family(probe: Probe, prefixes: &[&str]) {
    let names: Vec<String> = probe
        .case_names()
        .into_iter()
        .filter(|n| prefixes.iter().any(|p| n.starts_with(p)))
        .collect();
    assert!(!names.is_empty(), "no case for {prefixes:?}");
    let runs: Vec<_> = names
        .into_iter()
        .map(|name| {
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn(move || check(probe, &name))
                .unwrap()
        })
        .collect();
    let failures: Vec<String> = runs
        .into_iter()
        .flat_map(|run| run.join().unwrap())
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

macro_rules! family {
    ($test:ident, $probe:ident, $($prefix:literal),+) => {
        #[test]
        fn $test() {
            on_page_thread(|| run_family($probe, &[$($prefix),+]));
        }
    };
}

family!(sync_events_and_states, SYNC, "events", "states");
family!(sync_errors_and_redirects, SYNC, "errors", "redirects");
family!(sync_restrictions, SYNC, "restrictions");
family!(sync_timing, SYNC, "timing");
family!(
    sync_requests_and_schemes,
    SYNC,
    "requests",
    "other-schemes",
    "xml-"
);
family!(blob_images, BLOB, "img-");
family!(blob_scripts, BLOB, "script-", "module-");
family!(blob_sheets_and_fonts, BLOB, "sheet-", "font");
family!(blob_frames, BLOB, "frame-");

/// Every case has Chromium's values.
#[test]
fn every_case_has_chromium_values() {
    for probe in [SYNC, BLOB] {
        let have = probe.chromium_names();
        for name in probe.case_names() {
            assert!(have.contains(&name), "no Chromium values for {name}");
        }
    }
}
