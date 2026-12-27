//! The `Referer` header, Fetch Metadata and the refresh of pages against Chromium 148 (M25
//! step 1, ADR 0064): the cases of `tools/probes/referrer.json` run here with their steps
//! (`swb_automation::run_steps`) against a simulated probe server, and the values of their
//! queries are the ones that Chromium gave (`engine/tests/data/referrer.json`: `uv run
//! --project tools swbtools probe --json tools/probes/referrer.json`, three runs equal
//! apart from ports).
//!
//! The simulated server answers as `tools/swbtools/probe_server.py` does: the resources of a
//! case under `/case/`, on the main origin (`127.0.0.1:8000`), a second port
//! (`127.0.0.1:8001`) and the same two ports of `localhost` (another site), with a delay, a
//! status and headers per resource, the answers to `OPTIONS`, and `__log`: the requests since
//! the page loaded, with the `Referer`, the `Sec-Fetch-*` headers and
//! `Upgrade-Insecure-Requests` that the network fetcher would send
//! (`swb_net::Request::computed_headers`). The wire is the subject of the tests in `swb-net`.
//!
//! `ENTRY_DEPARTURES`, `IGNORED_ENTRIES` and `SKIPPED` list where swb differs on purpose,
//! with the reason. No query value differs.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::probe_site::{Probe, every_case_has_chromium_values, family, normalize, open, query};
use serde_json::Value;
use swb_automation::run_steps;

const PROBE: Probe = Probe {
    file: "tools/probes/referrer.json",
    chromium: "crates/engine/tests/data/referrer.json",
};

const CROSSORIGIN: &str = "swb does not make the request of an `img`, `link` or classic `script` with `crossorigin` a CORS request: the mode is `no-cors` (backlog)";
const NO_PLUGINS: &str = "swb loads no `object` or `embed` resource (backlog)";
const NO_TRACK: &str =
    "swb does not request the track of a `video` with `preload=none` (not looked into; backlog)";
const IMPORTER: &str = "the referrer of a static import is the importing module in Chromium; swb names the document or the worker script (backlog)";

/// A difference of one entry of a log: (case, Chromium's entry, swb's entry (`""`: swb has
/// none), why). The test compares swb's log with Chromium's after it applies the rows.
type EntryDeparture = (&'static str, &'static str, &'static str, &'static str);

const ENTRY_DEPARTURES: &[EntryDeparture] = &[
    (
        "fetchmeta-subresources",
        "GET cssc-c@X | style | cors | cross-site | - | -",
        "GET cssc-c@X | style | no-cors | cross-site | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET cssc-s | style | cors | same-origin | - | -",
        "GET cssc-s | style | no-cors | same-origin | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET cssc-x@X | style | cors | same-site | - | -",
        "GET cssc-x@X | style | no-cors | same-site | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET imgc-c@X | image | cors | cross-site | - | -",
        "GET imgc-c@X | image | no-cors | cross-site | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET imgc-s | image | cors | same-origin | - | -",
        "GET imgc-s | image | no-cors | same-origin | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET imgc-x@X | image | cors | same-site | - | -",
        "GET imgc-x@X | image | no-cors | same-site | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET jsc-c@X | script | cors | cross-site | - | -",
        "GET jsc-c@X | script | no-cors | cross-site | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET jsc-s | script | cors | same-origin | - | -",
        "GET jsc-s | script | no-cors | same-origin | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET jsc-x@X | script | cors | same-site | - | -",
        "GET jsc-x@X | script | no-cors | same-site | - | -",
        CROSSORIGIN,
    ),
    (
        "fetchmeta-subresources",
        "GET emb-c@X | embed | navigate | cross-site | - | 1",
        "",
        NO_PLUGINS,
    ),
    (
        "fetchmeta-subresources",
        "GET emb-s | embed | navigate | same-origin | - | 1",
        "",
        NO_PLUGINS,
    ),
    (
        "fetchmeta-subresources",
        "GET emb-x@X | embed | navigate | same-site | - | 1",
        "",
        NO_PLUGINS,
    ),
    (
        "fetchmeta-subresources",
        "GET obj-c@X | object | navigate | cross-site | - | 1",
        "",
        NO_PLUGINS,
    ),
    (
        "fetchmeta-subresources",
        "GET obj-s | object | navigate | same-origin | - | 1",
        "",
        NO_PLUGINS,
    ),
    (
        "fetchmeta-subresources",
        "GET obj-x@X | object | navigate | same-site | - | 1",
        "",
        NO_PLUGINS,
    ),
    (
        "fetchmeta-subresources",
        "GET trk-s | track | same-origin | same-origin | - | -",
        "",
        NO_TRACK,
    ),
    (
        "referrer-worker-module",
        "GET wmj.js | O/case/wmi.js",
        "GET wmj.js | O/case/wm.js",
        IMPORTER,
    ),
    (
        "referrer-module-script-imports",
        "GET ms3.js | O/case/ms2.js",
        "GET ms3.js | O/case/case.html?q=1",
        IMPORTER,
    ),
    (
        "referrer-meta-order",
        "GET after1.png@X | -",
        "GET after1.png@X | O/",
        "swb starts the requests of a parsed document after the parse step, so the last meta \
         element of the step counts for all of them; Chromium applies a policy to the \
         requests that start after the element",
    ),
];

/// Cases that swb cannot run, with the reason.
const SKIPPED: &[(&str, &str)] = &[
    (
        "referrer-nav-area",
        "swb has no image maps: a click on an `area` does nothing (backlog)",
    ),
    ("referrer-nav-area-noreferrer", "as referrer-nav-area"),
];

/// The entries of a log that swb cannot have, with the reason: no case differs on them.
const IGNORED_ENTRIES: &[(&str, &str)] = &[
    ("GET imps.css", "swb loads no `@import` sheets (backlog)"),
    ("GET impx.css", "as imps.css"),
    ("GET impi.css", "as imps.css"),
    ("GET impq.css", "as imps.css"),
];

/// The entries of a log without those that swb cannot have; Chromium's with the rows of
/// `ENTRY_DEPARTURES` applied (`expected`).
fn comparable(case: &str, value: &Value, expected: bool) -> Value {
    let Value::Array(items) = value else {
        return value.clone();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            out.push(item.clone());
            continue;
        };
        if IGNORED_ENTRIES
            .iter()
            .any(|(prefix, _)| text.starts_with(prefix))
        {
            continue;
        }
        let row = ENTRY_DEPARTURES
            .iter()
            .find(|row| row.0 == case && expected && row.1 == text);
        match row {
            Some(row) if row.2.is_empty() => {}
            Some(row) => out.push(Value::String(row.2.to_owned())),
            None => out.push(item.clone()),
        }
    }
    if ENTRY_DEPARTURES.iter().any(|row| row.0 == case) {
        // A replaced entry may sort elsewhere.
        out.sort_by_key(ToString::to_string);
    }
    Value::Array(out)
}

/// Runs the case and compares each query with Chromium's value.
fn check(probe: Probe, name: &str) -> Vec<String> {
    if SKIPPED.iter().any(|(skipped, _)| *skipped == name) {
        return Vec::new();
    }
    let case = probe.case(name);
    let mut page = open(&case);
    let steps: Vec<Value> = case["steps"].as_array().cloned().unwrap_or_default();
    if let Err(error) = run_steps(&mut page, &steps) {
        return vec![format!("{name}: {error}")];
    }
    let want = probe.expected(name);
    let mut failures = Vec::new();
    for (index, q) in case["measure"].as_array().unwrap().iter().enumerate() {
        let source = q["js"].as_str().unwrap();
        let got = comparable(
            name,
            &normalize(&query(&mut page, source, q["frame"].as_str())),
            false,
        );
        let want_value = comparable(name, &normalize(&want[index]), true);
        if got != want_value {
            failures.push(format!(
                "{name} #{index}: {source}\n  expected: {want_value}\n  actual:   {got}"
            ));
        }
    }
    failures
}

family!(the_eight_policies_by_meta, PROBE, check, "referrer-meta-");
family!(the_default_policy, PROBE, check, "referrer-default");
family!(the_header_of_a_document, PROBE, check, "referrer-header-");
family!(attributes_set_the_policy, PROBE, check, "referrer-attr-");
family!(
    style_sheets_and_their_requests,
    PROBE,
    check,
    "referrer-sheet-",
    "referrer-style-"
);
family!(
    navigations_carry_the_referrer,
    PROBE,
    check,
    "referrer-nav-"
);
family!(
    redirects_keep_the_first_reduction,
    PROBE,
    check,
    "referrer-redirect-"
);
family!(
    fetch_options,
    PROBE,
    check,
    "referrer-fetch-",
    "referrer-xhr-"
);
family!(
    workers_and_modules,
    PROBE,
    check,
    "referrer-worker-",
    "referrer-module-"
);
family!(frames, PROBE, check, "referrer-frame-");
family!(
    fetch_metadata_of_subresources,
    PROBE,
    check,
    "fetchmeta-subresources",
    "fetchmeta-redirects"
);
family!(
    fetch_metadata_of_navigations,
    PROBE,
    check,
    "fetchmeta-nav-",
    "fetchmeta-frame-"
);
family!(refresh_by_meta, PROBE, check, "refresh-meta-");
family!(
    refresh_by_header_and_in_frames,
    PROBE,
    check,
    "refresh-header-",
    "refresh-frame-"
);

every_case_has_chromium_values!(PROBE);
