//! Resource Timing, the `stack` of a `DOMException` and the observers of elements of other
//! documents against Chromium 148 (M25 step 3b, ADR 0066): the cases of
//! `tools/probes/resource-timing.json` run here against the simulated probe server of
//! `common/probe_site.rs`, and each query is compared with the value that Chromium gave
//! (`crates/engine/tests/data/resource-timing.json`: `uv run --project tools swbtools probe
//! --json tools/probes/resource-timing.json`, three runs equal apart from ports and the number
//! of the case folder).
//!
//! The queries compare what the specification fixes and what a page may rely on: the names, the
//! `initiatorType`, the sizes, the status, which times are 0, and the order of the times. Times
//! that depend on the speed of a machine are compared by their relations (`ALL` in the probe
//! file).
//!
//! `DEPARTURES` lists the queries where swb differs on purpose: the value that swb gives and the
//! reason. A query that is not in the list must be equal.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::on_page_thread;
use common::probe_site::{Probe, normalize, open, query};
use serde_json::Value;

const PROBE: Probe = Probe {
    file: "tools/probes/resource-timing.json",
    chromium: "crates/engine/tests/data/resource-timing.json",
};

/// A query where swb's value differs on purpose: (case, query index, the part of Chromium's value
/// as JSON that swb gives otherwise (`""`: the whole value), what swb gives, why).
type Departure = (
    &'static str,
    usize,
    &'static str,
    &'static str,
    &'static str,
);

const NO_ACCESSOR: &str = "swb gives the `stack` of a `DOMException` as a writable data property \
     (configurable, not enumerable); Chromium has an accessor with the same attributes and the \
     same text (ADR 0066 section 5)";

const NO_OWNER_ENTRY: &str = "swb makes no entry for the script of a worker in the timeline of \
     its owner (Chromium: `initiatorType` `other`); the worker thread loads it (ADR 0066 \
     section 4)";

const SUPPORTED: &str = "swb supports the entry types that it makes: `mark`, `measure`, \
     `navigation` and `resource`; Chromium lists nine more";

const NO_IO_FRAME: &str = "swb accepts an element of another document in an intersection observer \
     and gives no entry for it (Chromium gives its intersection with the frame's clip and the \
     observer's viewport; ADR 0066 section 6)";

const NO_FRAME_ROOT: &str = "swb does not accept a `Document` of a frame as the `root` of an \
     intersection observer (TypeError); the option is converted for the window's document only";

const HIDDEN_FRAME: &str = "swb keeps the layout of a frame whose `iframe` is `display: none`: \
     the observed element keeps its size and gets no entry of size 0 (Chromium: 0, then the \
     size again)";

const FONT_TYPE: &str = "swb gives the content type of a web font (`font/woff`); Chromium gives \
     an empty text for it";

const NO_PRELOAD: &str = "swb loads no `input` of type `image`, no `object` and no `link` with \
     `rel` `preload` or `prefetch`; it fetches a `modulepreload` as a module script (the \
     `initiatorType` is `script`, Chromium: `other`)";

const DEPARTURES: &[Departure] = &[
    (
        "exception-stack-1",
        0,
        "\"configurable,enumerable,get,set\"",
        "\"configurable,enumerable,value,writable\"",
        NO_ACCESSOR,
    ),
    (
        "exception-stack-1",
        0,
        "\"accessor\"",
        "\"data\"",
        NO_ACCESSOR,
    ),
    ("workers-1", 0, "[\"w.js|other\"]", "[]", NO_OWNER_ENTRY),
    ("workers-2", 0, "[\"w2.js|other\"]", "[]", NO_OWNER_ENTRY),
    (
        "observer-1",
        0,
        "",
        "[\"mark\",\"measure\",\"navigation\",\"resource\"]",
        SUPPORTED,
    ),
    (
        "observers-other-documents-2",
        0,
        "[[\"d\",true,1,50,30,400,300]]",
        "[]",
        NO_IO_FRAME,
    ),
    (
        "observers-other-documents-3",
        0,
        "",
        "\"error: TypeError: a node of another document\"",
        NO_FRAME_ROOT,
    ),
    (
        "observers-other-documents-6",
        0,
        "[50,80,0,80]",
        "[50,80]",
        HIDDEN_FRAME,
    ),
    (
        "elements",
        0,
        "non-blocking||",
        "non-blocking|font/woff|",
        FONT_TYPE,
    ),
    (
        "elements-other",
        0,
        "",
        "[\"mp.js|script|resource|200|T|19|19|http/1.x||non-blocking|text/javascript| 000+++++0+0+++ ok\"]",
        NO_PRELOAD,
    ),
];

/// The value that swb must give: Chromium's with the departure rows applied.
fn wanted(case: &str, index: usize, chromium: &Value) -> Value {
    let mut text = normalize(chromium).to_string();
    for row in DEPARTURES.iter().filter(|r| r.0 == case && r.1 == index) {
        text = if row.2.is_empty() {
            row.3.to_owned()
        } else {
            assert!(
                text.contains(row.2),
                "{case} #{index}: no {} in {text}",
                row.2
            );
            text.replacen(row.2, row.3, 1)
        };
    }
    serde_json::from_str(&text).unwrap()
}

/// Runs the case and compares each query with the wanted value.
fn check(name: &str) -> Vec<String> {
    let case = PROBE.case(name);
    let mut page = open(&case);
    let want = PROBE.expected(name);
    let mut failures = Vec::new();
    for (index, q) in case["measure"].as_array().unwrap().iter().enumerate() {
        let source = q["js"].as_str().unwrap();
        let got = normalize(&query(&mut page, source, None));
        let expected = wanted(name, index, &want[index]);
        if got != expected {
            failures.push(format!(
                "{name} #{index}: {source}\n  expected: {expected}\n  actual:   {got}"
            ));
        }
    }
    failures
}

/// Runs the cases whose names start with one of `prefixes`, each on a page thread of its own.
fn run_family(prefixes: &[&str]) {
    let names: Vec<String> = PROBE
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
                .spawn(move || check(&name))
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
    ($test:ident, $($prefix:literal),+) => {
        #[test]
        fn $test() {
            on_page_thread(|| run_family(&[$($prefix),+]));
        }
    };
}

family!(entries_of_elements, "elements");
family!(entries_of_scripts, "script-requests");
family!(which_requests_make_entries, "which-requests");
family!(cross_origin_entries, "cross-origin");
family!(entry_attributes, "attributes");
family!(the_buffer, "buffer");
family!(performance_observer, "observer-");
family!(frame_entries, "frames");
family!(worker_entries, "workers");
family!(server_timing, "server-timing");
family!(exception_stacks, "exception-stack");
family!(observers_of_other_documents, "observers-other-documents");

/// Every case has Chromium's values.
#[test]
fn every_case_has_chromium_values() {
    let have = PROBE.chromium_names();
    for name in PROBE.case_names() {
        assert!(have.contains(&name), "no Chromium values for {name}");
    }
}
