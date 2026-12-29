//! `BroadcastChannel` in windows and workers against Chromium 148 (M27 step 3, ADR 0072
//! section 9): the cases of `tools/probes/broadcast-channel.json` run here against the
//! simulated probe server of `common/probe_site.rs`, and each query is compared with the
//! value that Chromium gave (`crates/engine/tests/data/broadcast-channel.json`: `uv run
//! --project tools swbtools probe --json tools/probes/broadcast-channel.json`, two runs
//! equal apart from ports and the number of the case folder).
//!
//! `DEPARTURES` lists the queries where swb differs on purpose: the value that swb gives and
//! the reason. A query that is not in the list must be equal.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::probe_site::{Probe, every_case_has_chromium_values, family, normalize, open, query};
use serde_json::Value;

const PROBE: Probe = Probe {
    file: "tools/probes/broadcast-channel.json",
    chromium: "crates/engine/tests/data/broadcast-channel.json",
};

/// A part of a query's value where swb differs on purpose: (case, query index, JSON pointer
/// into the value (RFC 6901; `""` is the whole value), swb's value as JSON, why).
type Departure = (
    &'static str,
    usize,
    &'static str,
    &'static str,
    &'static str,
);

const NO_GEOMETRY: &str = "swb's structured clone does not serialize the geometry interfaces \
     (`DOMRect`, `DOMPoint`, `DOMMatrix`): `DataCloneError`, as for `postMessage()` to a worker \
     (`crates/engine/tests/workers.rs`)";

const DEPARTURES: &[Departure] = &[
    (
        "bc-clone",
        0,
        "/domRect",
        r#""THROWS DataCloneError""#,
        NO_GEOMETRY,
    ),
    (
        "bc-clone",
        0,
        "/matrix",
        r#""THROWS DataCloneError""#,
        NO_GEOMETRY,
    ),
    (
        "bc-clone",
        0,
        "/point",
        r#""THROWS DataCloneError""#,
        NO_GEOMETRY,
    ),
    (
        "bc-names",
        0,
        "/lone",
        r#""\"\ufffd\"""#,
        "a lone surrogate in a `DOMString` becomes U+FFFD in swb's bindings (ADR 0028 section 3, \
         strings); Chromium keeps it",
    ),
];

/// Chromium's value with the ports and the case folder normalized.
fn adapted(chromium: &Value) -> Value {
    let text = normalize(chromium).to_string().replace("case-N", "case");
    serde_json::from_str(&text).unwrap()
}

/// The value that swb must give: Chromium's value with the departure rows of the query.
fn wanted(case: &str, index: usize, chromium: &Value) -> Value {
    let mut value = adapted(chromium);
    for row in DEPARTURES.iter().filter(|r| r.0 == case && r.1 == index) {
        let swb: Value = serde_json::from_str(row.3).unwrap();
        match value.pointer_mut(row.2) {
            Some(place) => *place = swb,
            None => panic!("{case} #{index}: no {} in {value}", row.2),
        }
    }
    value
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
        let expected = wanted(name, index, &want[index]);
        if got != expected {
            failures.push(format!(
                "{name} #{index}:\n  expected: {expected}\n  actual:   {got}"
            ));
        }
    }
    failures
}

family!(
    basics,
    PROBE,
    check,
    "bc-basic",
    "bc-names",
    "bc-delivery",
    "bc-message",
    "bc-many"
);
family!(closing, PROBE, check, "bc-close", "bc-late");
family!(
    clone,
    PROBE,
    check,
    "bc-clone",
    "bc-transfer",
    "bc-large",
    "bc-event"
);
family!(
    frames,
    PROBE,
    check,
    "bc-same-origin",
    "bc-cross-origin",
    "bc-sandboxed",
    "bc-removed"
);
family!(workers, PROBE, check, "bc-worker", "bc-two-workers");

every_case_has_chromium_values!(PROBE);
