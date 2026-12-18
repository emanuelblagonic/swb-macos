//! Readable streams (M22 step 5.1, ADR 0058 section 7): the cases of the Chromium probe
//! `tools/probes/streams-readable.json` (the shape of the interfaces, the errors and their
//! messages, the order of the settlements of reads, `cancel`, `tee` and async iteration against
//! microtasks, timers and messages, the reads of `then`, the strategies, and a reader in a
//! dedicated worker) compared with Chromium 148's values in `data/streams-readable.json` (three
//! equal runs of `swbtools probe --json --compact`). Each case runs twice in virtual time; the
//! runs must be equal. `DEPARTURES` lists the values where swb differs on purpose.

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Evaluation, JsonForm, Page, PageClock, Size, Url};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{html_response, json_differences, new_page, on_page_threads};

const PROBE: &str = include_str!("../../../tools/probes/streams-readable.json");
const CHROMIUM: &str = include_str!("data/streams-readable.json");

/// The values where swb differs from Chromium on purpose: the case, the path in the array of
/// the answers of the case, swb's value (JSON), and why.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "shapes",
        "[0].ReadableStream[1]",
        r#""locked,cancel,getReader,tee,values,constructor""#,
        PIPES,
    ),
    (
        "shapes",
        "[0].ReadableStream[2]",
        r#""locked:getec,cancel:0ecw,getReader:0ecw,tee:0ecw,values:0ecw,constructor:0cw""#,
        PIPES,
    ),
    (
        "shapes",
        "[0].iterLens[1]",
        "1",
        "`return` of an asynchronous iterator has the length 1 (Web IDL §3.7.10.2; the web platform test checks it)",
    ),
    (
        "errors",
        "[0][1]",
        r#""TypeError: Failed to construct 'ReadableStream': Failed to read the 'type' property from 'UnderlyingSource': The provided value 'x' is not a valid enum value of type ReadableStreamType.""#,
        "`type` is an enumeration (Streams §4.2.3): a TypeError, as the web platform test wants",
    ),
    (
        "thenables",
        "[0][2]",
        r#""iterate 2""#,
        "Chromium reads `then` once more in a `for await` of one chunk; swb reads it on the two results of `next()`, and the order of the jobs is the same (case `iterate-order`)",
    ),
];

/// Why `pipeTo` and `pipeThrough` are missing.
const PIPES: &str = "`pipeTo` and `pipeThrough` come with the writable side (M22 step 5.2)";

/// The site of a case: its page at `http://a.test/page.html`.
struct CaseSite {
    html: String,
}

impl Fetcher for CaseSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        Ok(if request.url.path() == "/page.html" {
            html_response(request, 200, self.html.as_bytes().to_vec())
        } else {
            html_response(request, 404, b"not found".to_vec())
        })
    }
}

/// The answers of the queries of `case` in swb, in virtual time.
fn run(case: &Value) -> Value {
    let site = CaseSite {
        html: case["html"].as_str().unwrap().to_owned(),
    };
    let mut page: Page = new_page(Arc::new(site), 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(
        ClockMode::Virtual,
        Some(1_700_000_000_000.0),
    ));
    page.navigate(Url::parse("http://a.test/page.html").unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(60)));
    let mut answers = Vec::new();
    for measure in case["measure"].as_array().unwrap() {
        let query = measure["js"].as_str().unwrap();
        // `undefined` is `null` in the answers of the probe tool.
        let source = format!("({query}).then((value) => value === undefined ? null : value)");
        let answer =
            match page.evaluate_with_timeout(&source, JsonForm::Strict, Duration::from_secs(60)) {
                Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap(),
                Some(Evaluation::Error(text)) => Value::String(format!("error: {text}")),
                None => Value::String("no evaluation".to_owned()),
            };
        answers.push(answer);
    }
    Value::Array(answers)
}

/// The value at a path of `json_differences` (`[0].key[1]`).
fn at_path<'a>(value: &'a Value, path: &str) -> &'a Value {
    let mut at = value;
    for part in path.split(['.', '[']).filter(|p| !p.is_empty()) {
        at = match part.strip_suffix(']') {
            Some(index) => &at[index.parse::<usize>().unwrap()],
            None => &at[part],
        };
    }
    at
}

/// The differences of a case from Chromium that no departure explains.
fn failures(name: &str, value: &Value, chromium: &Value) -> Vec<String> {
    let mut found = Vec::new();
    json_differences("", value, chromium, &mut found);
    let mut failures = Vec::new();
    for (_, path, want, _) in DEPARTURES.iter().filter(|d| d.0 == name) {
        let before = found.len();
        found.retain(|(at, _)| at != path);
        let now = at_path(value, path).to_string();
        if before == found.len() || now != *want {
            failures.push(format!("{name}{path}: the departure is now {now}"));
        }
    }
    failures.extend(found.iter().map(|(at, d)| format!("{name}{at}: {d}")));
    failures
}

#[test]
fn the_probe_cases_match_chromium() {
    let probe: Value = serde_json::from_str(PROBE).unwrap();
    let chromium: Value = serde_json::from_str(CHROMIUM).unwrap();
    let only = std::env::var("SWB_STREAM_CASES").unwrap_or_default();
    let mut runs = Vec::new();
    for case in probe["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap().to_owned();
        if !only.is_empty() && !only.split(',').any(|n| n == name) {
            continue;
        }
        let answers = chromium["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name.as_str())
            .unwrap_or_else(|| panic!("no answer of Chromium for {name}"));
        let want = Value::Array(
            answers["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["value"].clone())
                .collect(),
        );
        let case = case.clone();
        runs.push(move || {
            let first = run(&case);
            let second = run(&case);
            let mut out = failures(&name, &first, &want);
            if first != second {
                out.push(format!("{name}: two runs differ:\n{first}\n{second}"));
            }
            out
        });
    }
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Each departure names a case of the probe file.
#[test]
fn the_departures_name_cases() {
    let probe: Value = serde_json::from_str(PROBE).unwrap();
    for (name, ..) in DEPARTURES {
        assert!(
            probe["cases"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == *name),
            "{name}"
        );
    }
}
