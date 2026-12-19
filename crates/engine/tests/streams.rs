//! Streams (M22 steps 5.1 to 5.3, ADR 0058 section 7): the cases of the Chromium probes
//! `tools/probes/streams-readable.json` (the shape of the interfaces, the errors and their
//! messages, the order of the settlements of reads, `cancel`, `tee` and async iteration against
//! microtasks, timers and messages, the reads of `then`, the strategies, and a reader in a
//! dedicated worker) and `tools/probes/streams-writable.json` (the same for writers, transforms,
//! pipes with their shutdowns and signals, the text streams, a subclass of `TransformStream`
//! and a pipe in a worker) and `tools/probes/streams-bodies.json` (`body` of requests and
//! responses, `new Response(stream)`, `Blob.stream()`, the states of a body after each kind of
//! read, `clone()`, the order of the settlements of `text()` against microtasks, messages and
//! timers, and a body in a worker) compared with Chromium 148's values in `data/` (three equal runs of
//! `swbtools probe --json --compact` each). Each case runs twice in virtual time; the runs must
//! be equal. `DEPARTURES` lists the values where swb differs on purpose.

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Evaluation, JsonForm, Page, PageClock, Size, Url};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{html_response, json_differences, new_page, on_page_threads};

/// The probe files and Chromium's answers: (file name, probe, answers).
const PROBES: &[(&str, &str, &str)] = &[
    (
        "readable",
        include_str!("../../../tools/probes/streams-readable.json"),
        include_str!("data/streams-readable.json"),
    ),
    (
        "writable",
        include_str!("../../../tools/probes/streams-writable.json"),
        include_str!("data/streams-writable.json"),
    ),
    (
        "bodies",
        include_str!("../../../tools/probes/streams-bodies.json"),
        include_str!("data/streams-bodies.json"),
    ),
];

/// The values where swb differs from Chromium on purpose: the probe file, the case, the path
/// in the array of the answers of the case, swb's value (JSON), and why.
const DEPARTURES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "readable",
        "shapes",
        "[0].iterLens[1]",
        "1",
        "`return` of an asynchronous iterator has the length 1 (Web IDL §3.7.10.2; the web platform test checks it)",
    ),
    (
        "readable",
        "errors",
        "[0][1]",
        r#""TypeError: Failed to construct 'ReadableStream': Failed to read the 'type' property from 'UnderlyingSource': The provided value 'x' is not a valid enum value of type ReadableStreamType.""#,
        "`type` is an enumeration (Streams §4.2.3): a TypeError, as the web platform test wants",
    ),
    (
        "readable",
        "thenables",
        "[0][2]",
        r#""iterate 2""#,
        "Chromium reads `then` once more in a `for await` of one chunk; swb reads it on the two results of `next()`, and the order of the jobs is the same (case `iterate-order`)",
    ),
    (
        "writable",
        "member-order",
        "[0][0]",
        r#""abort,close,start,type,write,|,flush,readableType,start,transform,writableType,|""#,
        MEMBER_ORDER,
    ),
    (
        "writable",
        "member-order",
        "[0][1]",
        r#""w.highWaterMark,w.size,r.highWaterMark,r.size,flush,readableType,start,transform,writableType""#,
        MEMBER_ORDER,
    ),
    (
        "writable",
        "member-order",
        "[0][2]",
        r#""s.highWaterMark,s.size,abort,close,start,type,write""#,
        MEMBER_ORDER,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].CompressionStream[0]",
        r#""undefined""#,
        NO_COMPRESSION,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].CompressionStream[1]",
        "null",
        NO_COMPRESSION,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].CompressionStream[2]",
        "null",
        NO_COMPRESSION,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].DecompressionStream[0]",
        r#""undefined""#,
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].DecompressionStream[1]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].DecompressionStream[2]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableByteStreamController[0]",
        r#""undefined""#,
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableByteStreamController[1]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableByteStreamController[2]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableStreamBYOBReader[0]",
        r#""undefined""#,
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableStreamBYOBReader[1]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableStreamBYOBReader[2]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableStreamBYOBRequest[0]",
        r#""undefined""#,
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableStreamBYOBRequest[1]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[0].ReadableStreamBYOBRequest[2]",
        "null",
        NO_BYTE_STREAMS,
    ),
    (
        "bodies",
        "stream-globals",
        "[1][1]",
        r#""TypeError: Failed to construct 'ReadableStream': Failed to read the 'type' property from 'UnderlyingSource': The provided value 'x' is not a valid enum value of type ReadableStreamType.""#,
        "`type` is an enumeration (Streams §4.2.3): a TypeError, as the web platform test wants (the same departure as in `readable`, case `errors`)",
    ),
    (
        "bodies",
        "request-stream-body",
        "[0].keepalive",
        r#""TypeError: Failed to construct 'Request': A ReadableStream as the body of a request is not supported""#,
        NO_REQUEST_STREAMS,
    ),
    (
        "bodies",
        "request-stream-body",
        "[0].noCors",
        r#""TypeError: Failed to construct 'Request': A ReadableStream as the body of a request is not supported""#,
        NO_REQUEST_STREAMS,
    ),
    (
        "bodies",
        "request-stream-body",
        "[0].ok",
        r#""TypeError: Failed to construct 'Request': A ReadableStream as the body of a request is not supported""#,
        NO_REQUEST_STREAMS,
    ),
    (
        "bodies",
        "request-stream-body",
        "[0].ownBody",
        r#""TypeError: Failed to construct 'Request': A ReadableStream as the body of a request is not supported""#,
        NO_REQUEST_STREAMS,
    ),
    (
        "bodies",
        "request-stream-body",
        "[0].fetchIt",
        r#""TypeError: Failed to execute 'fetch' on 'Window': A ReadableStream as the body of a request is not supported""#,
        NO_REQUEST_STREAMS,
    ),
];

/// Why swb has no byte streams.
const NO_BYTE_STREAMS: &str = "no byte streams (ADR 0058 section 1): the BYOB reader, the byte stream controller and the BYOB request do not exist";

/// Why swb has no compression streams.
const NO_COMPRESSION: &str =
    "`CompressionStream` and `DecompressionStream` are not in swb (ADR 0058 section 1)";

/// Why a request with a stream as its body is refused.
const NO_REQUEST_STREAMS: &str = "a `ReadableStream` as the body of a `Request` or of `fetch()` is a `TypeError` in swb (ADR 0058 section 1: no request streams; axios tests for them inside `try`). Chromium sends it with `duplex: 'half'` (and `fetch()` fails over HTTP/1.1); its messages for `keepalive` and `no-cors` differ too";

/// Why swb reads the members of the dictionaries in another order.
const MEMBER_ORDER: &str = "the members of `QueuingStrategy`, `UnderlyingSink` and `Transformer` are read in the \
    lexicographic order of Web IDL §3.2.17 (Chromium reads `size` before `highWaterMark`, `type` and \
    `writableType`, `readableType` first, and `start` last), as for `UnderlyingSource` (M22 step 5.1)";

/// The site of a case: its page at `http://a.test/page.html`, and its `resources` (text files).
struct CaseSite {
    html: String,
    resources: Vec<(String, String)>,
}

impl Fetcher for CaseSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let path = request.url.path();
        if path == "/page.html" {
            return Ok(html_response(request, 200, self.html.as_bytes().to_vec()));
        }
        let name = path.trim_start_matches('/');
        Ok(match self.resources.iter().find(|(n, _)| n == name) {
            Some((_, text)) => html_response(request, 200, text.as_bytes().to_vec()),
            None => html_response(request, 404, b"not found".to_vec()),
        })
    }
}

/// The answers of the queries of `case` in swb, in virtual time.
fn run(case: &Value) -> Value {
    let resources = case["resources"].as_object().map_or_else(Vec::new, |map| {
        map.iter()
            .map(|(name, file)| (name.clone(), file["text"].as_str().unwrap().to_owned()))
            .collect()
    });
    let site = CaseSite {
        html: case["html"].as_str().unwrap().to_owned(),
        resources,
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

/// The differences of a case of the probe file `file` from Chromium that no departure
/// explains.
fn failures(file: &str, name: &str, value: &Value, chromium: &Value) -> Vec<String> {
    let mut found = Vec::new();
    json_differences("", value, chromium, &mut found);
    let mut failures = Vec::new();
    for (_, _, path, want, _) in DEPARTURES.iter().filter(|d| d.0 == file && d.1 == name) {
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
    let only = std::env::var("SWB_STREAM_CASES").unwrap_or_default();
    let mut runs = Vec::new();
    for (file, probe, chromium) in PROBES {
        let probe: Value = serde_json::from_str(probe).unwrap();
        let chromium: Value = serde_json::from_str(chromium).unwrap();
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
            let file = *file;
            runs.push(move || {
                let first = run(&case);
                let second = run(&case);
                // `SWB_STREAM_DUMP=dir` writes swb's answers there, for a comparison by hand.
                if let Ok(dir) = std::env::var("SWB_STREAM_DUMP") {
                    let path = std::path::Path::new(&dir).join(format!("{file}-{name}.json"));
                    std::fs::write(path, first.to_string()).unwrap();
                }
                let mut out = failures(file, &name, &first, &want);
                if first != second {
                    out.push(format!("{name}: two runs differ:\n{first}\n{second}"));
                }
                out
            });
        }
    }
    let failures: Vec<String> = on_page_threads(runs).into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Each departure names a case of its probe file.
#[test]
fn the_departures_name_cases() {
    for (file, name, ..) in DEPARTURES {
        let (_, probe, _) = PROBES.iter().find(|p| p.0 == *file).unwrap();
        let probe: Value = serde_json::from_str(probe).unwrap();
        assert!(
            probe["cases"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == *name),
            "{file} {name}"
        );
    }
}
