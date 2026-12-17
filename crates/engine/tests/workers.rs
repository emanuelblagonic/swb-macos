//! Dedicated workers with their threads, in real time (M22 step 3.3, ADR 0057
//! sections 4 to 9), against Chromium 148.
//!
//! The probe cases of `tools/probes/web-workers.json`, `workers-modules.json`,
//! `workers-hls.json` and `workers-thread.json` run as they are, and each value
//! is compared with Chromium's (`tests/data/workers.json`, docs/testing.md,
//! "Workers on their threads"). The cases sleep in their page for a time that
//! is long enough in Chromium. On a machine under load it can be too short for
//! what they wait for, so a case whose value differs runs again with longer
//! sleeps ([`SLEEPS`]). Each other test waits for its condition.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a test program")]

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use swb_engine::{Evaluation, JsonForm, Page, Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

mod common;
use common::{evaluate_json, json_differences, new_page, on_page_threads};

mod workers {
    pub(crate) mod limits;
    pub(crate) mod threads;
}

use workers::threads;

const PROBES: [&str; 4] = [
    include_str!("../../../tools/probes/web-workers.json"),
    include_str!("../../../tools/probes/workers-modules.json"),
    include_str!("../../../tools/probes/workers-hls.json"),
    include_str!("../../../tools/probes/workers-thread.json"),
];
const CHROMIUM: &str = include_str!("data/workers.json");

/// The cases that need what step 3.5 of M22 brings.
const STEP_3_5: &[(&str, &str)] = &[
    ("import-scripts", "importScripts"),
    ("fetch-and-xhr-in-worker", "the network in workers"),
    (
        "messages-from-the-main-thread-wait-for-the-script",
        "importScripts",
    ),
    ("module-static-import", "module workers"),
    ("module-top-level-await-and-order", "module workers"),
    ("module-dynamic-import", "import() in workers"),
    ("nested-workers", "workers of workers"),
];

/// The cases about the global object, which `tests/worker_global.rs` compares.
const OF_THE_GLOBAL: [&str; 4] = [
    // Its order depends on the speed of eight timers of 0 ms.
    "worker-timers-and-microtasks",
    "worker-global-scope",
    "worker-global-members",
    "worker-own-property-names",
];

/// Where swb departs from Chromium: the case, the path, swb's value, and why.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "timers-in-worker",
        "[0]",
        "\"undefinedfunctionfunctionnumber\"",
        "no requestAnimationFrame in workers (ADR 0057 section 1)",
    ),
    (
        "terminate-drops-what-waits",
        ".inListener",
        "[0]",
        "terminate() also drops the errors that wait (ADR 0057 section 8)",
    ),
    ("module-errors", ".credentialsOmit", PLAIN_ERROR, MODULES),
    (
        "module-errors",
        ".importScriptsInModule",
        PLAIN_ERROR,
        MODULES,
    ),
    ("module-errors", ".throwAtTop", PLAIN_ERROR, MODULES),
    (
        "worker-url-kinds",
        ".blobModule",
        r#"[{"error":""}]"#,
        MODULES,
    ),
    ("message-error-event", ".domMatrix", NO_MATRIX, GEOMETRY),
    ("message-error-event", ".domRect", NO_RECT, GEOMETRY),
    (
        "message-error-event",
        ".log",
        SIX_OBJECTS,
        "three values less: the two of the geometry interfaces and the WebAssembly.Module",
    ),
    (
        "message-error-event",
        ".offscreenCanvas",
        r#""throws ReferenceError: OffscreenCanvas is not defined""#,
        NO_API,
    ),
    (
        "message-error-event",
        ".readableStream",
        r#""throws ReferenceError: ReadableStream is not defined""#,
        "step 5 of M22",
    ),
    (
        "message-error-event",
        ".webAssemblyModule",
        r#""throws ReferenceError: WebAssembly is not defined""#,
        NO_API,
    ),
];

const MODULES: &str = "module workers: step 3.5 of M22";
const NO_API: &str = "the API is missing";
const GEOMETRY: &str = "the geometry interfaces are not serializable (backlog)";

/// What the page of `module-errors` logs for an `error` event without details.
const PLAIN_ERROR: &str =
    r#"[{"col":null,"error":"undefined","file":"undefined","line":null,"type":"Event"}]"#;
const NO_MATRIX: &str = r#""throws DataCloneError: Failed to execute 'postMessage' on 'Worker': DOMMatrix object could not be clone""#;
const NO_RECT: &str = r#""throws DataCloneError: Failed to execute 'postMessage' on 'Worker': DOMRect object could not be cloned.""#;
const SIX_OBJECTS: &str = r#"["{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}"]"#;

/// The factors of the sleeps of a case, one for each run.
const SLEEPS: [u32; 3] = [1, 4, 12];

/// The origin of the page of a case, and the other origin of the probe's server.
const ORIGIN: &str = "http://127.0.0.1:8000";
const OTHER: &str = "http://127.0.0.1:8001";

/// The page and the resources of a case.
struct CaseSite {
    html: String,
    resources: Value,
}

impl Fetcher for CaseSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let name = request.url.path().rsplit('/').next().unwrap();
        let resource = &self.resources[name];
        let mut headers = Headers::default();
        let (status, body) = if name == "page.html" {
            headers.append("content-type", "text/html; charset=utf-8");
            (200, self.html.clone())
        } else if let Some(text) = resource["text"].as_str() {
            let kind = resource["content_type"].as_str().unwrap();
            headers.append("content-type", kind);
            for (name, value) in resource["headers"].as_object().into_iter().flatten() {
                let value = value.as_str().unwrap().replace("$OTHER", OTHER);
                headers.append(name, &value);
            }
            let status = resource["status"].as_u64().unwrap_or(200);
            (status as u16, text.to_owned())
        } else {
            headers.append("content-type", "text/plain");
            (404, "not found".to_owned())
        };
        Ok(Response {
            url: request.url.clone(),
            status,
            headers,
            body: body.into_bytes(),
            redirected: false,
        })
    }
}

/// The cases of the probe files, by name.
fn cases() -> BTreeMap<String, Value> {
    PROBES
        .iter()
        .flat_map(|text| {
            let file: Value = serde_json::from_str(text).unwrap();
            file["cases"].as_array().unwrap().clone()
        })
        .map(|case| (case["name"].as_str().unwrap().to_owned(), case))
        .collect()
}

/// The value of the query of `case` in swb, with the sleeps of its page `factor` times as
/// long.
fn swb(case: &Value, factor: u32) -> Value {
    let sleeps = format!(
        "<script>{{ const real = setTimeout; \
         window.setTimeout = (f, ms, ...args) => real(f, ms * {factor}, ...args); }}</script>"
    );
    let html = case["html"]
        .as_str()
        .unwrap()
        .replacen("<script>", &format!("{sleeps}<script>"), 1);
    let site = CaseSite {
        html,
        resources: case["resources"].clone(),
    };
    let mut page = open(Arc::new(site), &format!("{ORIGIN}/case-1/page.html"));
    let query = case["measure"][0]["js"].as_str().unwrap();
    // `undefined` is `null` in the answers of the probe tool.
    let source = format!("({query}).then((value) => value === undefined ? null : value)");
    let evaluation = page.evaluate_with_timeout(&source, JsonForm::Strict, threads::LONG * 5);
    match evaluation.unwrap() {
        Evaluation::Value(text) => serde_json::from_str(&text).unwrap(),
        Evaluation::Error(text) => Value::String(format!("error: {text}")),
    }
}

/// A page at `url` with scripts, in real time, loaded. Its own tasks have no short limits:
/// they can take long on a machine under load.
pub(crate) fn open(site: Arc<dyn Fetcher>, url: &str) -> Page {
    let mut page = new_page(site, 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.navigate(Url::parse(url).unwrap());
    assert!(page.wait_until_loaded(threads::LONG));
    let runtime = page.script_runtime_mut().unwrap();
    runtime.set_time_limit(threads::LONG);
    runtime.set_script_budget(threads::LONG);
    page
}

/// The differences of the case `name` from Chromium that no departure explains, in the run
/// that has the fewest.
fn failures(name: &str, case: &Value, chromium: &Value) -> Vec<String> {
    let mut best: Option<Vec<String>> = None;
    for factor in SLEEPS {
        let value = swb(case, factor);
        let mut found = Vec::new();
        json_differences("", &value, chromium, &mut found);
        let mut failures = Vec::new();
        for (_, path, want, _) in DEPARTURES.iter().filter(|d| d.0 == name) {
            let before = found.len();
            // The path, or a part of the value there.
            found.retain(|(at, _)| at.strip_prefix(path).is_none_or(|rest| !is_part(rest)));
            let now = at_path(&value, path).to_string();
            if before == found.len() || now != *want {
                failures.push(format!("{name}{path}: the departure is now {now}"));
            }
        }
        failures.extend(found.iter().map(|(at, d)| format!("{name}{at}: {d}")));
        if failures.is_empty() {
            return failures;
        }
        eprintln!("with sleeps x {factor}: {}", failures.join("\n  "));
        if best.as_ref().is_none_or(|b| failures.len() < b.len()) {
            best = Some(failures);
        }
    }
    best.unwrap()
}

/// True if `rest` follows a whole path: its end, or a key or an index below it.
fn is_part(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(['.', '['])
}

/// The value at a path of `json_differences` (`.key[index]`).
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

#[test]
fn the_probe_cases_match_chromium() {
    let cases = cases();
    let data: Value = serde_json::from_str(CHROMIUM).unwrap();
    let only = std::env::var("SWB_WORKER_CASES").unwrap_or_default();
    let mut runs = Vec::new();
    for answer in data["cases"].as_array().unwrap() {
        let name = answer["name"].as_str().unwrap().to_owned();
        let later = STEP_3_5.iter().any(|(case, _)| *case == name);
        let chosen = only.is_empty() || only.split(',').any(|n| n == name);
        if later || OF_THE_GLOBAL.contains(&name.as_str()) || !chosen {
            continue;
        }
        let case = cases[&name].clone();
        let chromium = answer["results"][0]["value"].clone();
        runs.push(move || failures(&name, &case, &chromium));
    }
    let count = runs.len();
    let mut failures = Vec::new();
    // A few at a time: some cases start 120 threads.
    while !runs.is_empty() {
        let rest = runs.split_off(runs.len().min(6));
        failures.extend(
            on_page_threads(std::mem::replace(&mut runs, rest))
                .into_iter()
                .flatten(),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(count >= 30 || !only.is_empty(), "{count} cases");
}

/// Each name in the lists is a case, so a case that was renamed does not hide.
#[test]
fn the_lists_name_cases() {
    let cases = cases();
    let names = STEP_3_5.iter().map(|(name, _)| *name);
    let departures = DEPARTURES.iter().map(|d| d.0);
    for name in names.chain(OF_THE_GLOBAL).chain(departures) {
        assert!(cases.contains_key(name), "{name}");
    }
    assert_eq!(at_path(&json!({"a": [1, {"b": 2}]}), ".a[1].b"), &json!(2));
}
