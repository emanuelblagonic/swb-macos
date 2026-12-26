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

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::on_page_thread;
use serde_json::{Map, Value, json};
use swb_automation::run_steps;
use swb_engine::{Evaluation, FontContext, FrameId, JsonForm, Page, PageConfig, Size, Url};
use swb_net::{Fetcher, Headers, Method, NetError, Request, Response};

const MAIN: &str = "http://127.0.0.1:8000";
const OTHER: &str = "http://127.0.0.1:8001";
const LOCAL: &str = "http://localhost:8000";
const LOCAL_OTHER: &str = "http://localhost:8001";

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

/// A resource of a case.
struct Resource {
    text: String,
    status: u16,
    headers: Vec<(String, String)>,
    content_type: Option<String>,
    delay_ms: u64,
    /// The answer to `OPTIONS`: status and headers; `None`: 404.
    options: Option<(u16, Vec<(String, String)>)>,
}

/// The simulated server of one case.
struct Sim {
    html: String,
    resources: HashMap<String, Resource>,
    log: Mutex<Vec<Value>>,
}

fn expand(text: &str) -> String {
    text.replace("$LOCALHOST_OTHER", LOCAL_OTHER)
        .replace("$LOCALHOST", LOCAL)
        .replace("$ORIGIN", MAIN)
        .replace("$OTHER", OTHER)
        .replace("$FOLDER", "case")
}

fn header_list(value: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (name, value) in value.as_object().into_iter().flatten() {
        match value {
            Value::Array(items) => {
                for item in items {
                    out.push((name.clone(), expand(item.as_str().unwrap())));
                }
            }
            other => out.push((name.clone(), expand(other.as_str().unwrap()))),
        }
    }
    out
}

impl Resource {
    fn of(value: &Value) -> Resource {
        let options = value.get("options").and_then(|o| {
            let object = o.as_object()?;
            let status = object.get("status")?.as_u64()? as u16;
            Some((status, header_list(&o["headers"])))
        });
        Resource {
            text: expand(value["text"].as_str().unwrap()),
            status: value["status"].as_u64().map_or(200, |s| s as u16),
            headers: header_list(&value["headers"]),
            content_type: value["content_type"].as_str().map(str::to_owned),
            delay_ms: value["delay_ms"].as_u64().unwrap_or(0),
            options,
        }
    }
}

/// The type that `mimetypes.guess_type` gives to the extension.
fn type_of(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("txt") => "text/plain",
        Some("json") => "application/json",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("js") => "text/javascript",
        Some("png") => "image/png",
        Some("woff") => "font/woff",
        Some("vtt") => "text/vtt",
        Some("mp3") => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

fn reply(
    request: &Request,
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> Response {
    Response {
        url: request.url.clone(),
        status,
        headers: headers.into_iter().collect::<Headers>(),
        body,
        redirected: false,
    }
}

/// The request headers that `__log` keeps (`_LOGGED_HEADERS` of the probe server).
fn logged_headers(request: &Request) -> Map<String, Value> {
    let mut out = Map::new();
    for (name, value) in request.computed_headers() {
        out.insert(name.to_owned(), Value::String(value));
    }
    out
}

impl Fetcher for Sim {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if matches!(request.url.scheme(), "data" | "about") {
            return swb_net::NetworkFetcher::new().fetch(request);
        }
        let port = request.url.port_or_known_default().unwrap_or(0);
        let server = if port == 8001 { "other" } else { "main" };
        let path = request.url.path();
        let Some(name) = path.strip_prefix("/case/") else {
            return Ok(reply(request, 404, Vec::new(), b"not found".to_vec()));
        };
        let html = |body: Vec<u8>| {
            let headers = vec![("content-type".to_owned(), "text/html".to_owned())];
            reply(request, 200, headers, body)
        };
        if name == "__log" || name.ends_with("/__log") {
            let text = Value::Array(self.log.lock().unwrap().clone()).to_string();
            let headers = vec![("content-type".to_owned(), "application/json".to_owned())];
            return Ok(reply(request, 200, headers, text.into_bytes()));
        }
        // The page of the case (like the probe server, whose rule is the extension).
        if request.method == Method::Get && name.contains(".html") {
            self.log.lock().unwrap().clear();
            return Ok(html(self.html.clone().into_bytes()));
        }
        let body = request
            .body
            .as_deref()
            .map(|b| String::from_utf8_lossy(&b[..b.len().min(200)]).into_owned());
        self.log.lock().unwrap().push(json!({
            "method": request.method.to_string(),
            "path": name,
            "server": server,
            "headers": logged_headers(request),
            "body": body,
        }));
        let resource = self.resources.get(name);
        if request.method == Method::Options {
            return Ok(match resource.and_then(|r| r.options.clone()) {
                Some((status, headers)) => reply(request, status, headers, Vec::new()),
                None => reply(request, 404, Vec::new(), Vec::new()),
            });
        }
        let Some(resource) = resource else {
            return Ok(reply(request, 404, Vec::new(), b"not found".to_vec()));
        };
        std::thread::sleep(Duration::from_millis(resource.delay_ms.max(20)));
        let mut headers = resource.headers.clone();
        if !headers
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("content-type"))
        {
            let kind = resource
                .content_type
                .clone()
                .unwrap_or_else(|| type_of(name).to_owned());
            headers.push(("content-type".to_owned(), kind));
        }
        headers.push(("cache-control".to_owned(), "no-store".to_owned()));
        let body = if request.method == Method::Head {
            Vec::new()
        } else {
            resource.text.clone().into_bytes()
        };
        Ok(reply(request, resource.status, headers, body))
    }
}

fn probe_file() -> Value {
    let path = common::repo_root().join("tools/probes/referrer.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn chromium_file() -> Value {
    let path = common::repo_root().join("crates/engine/tests/data/referrer.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn case(name: &str) -> Value {
    probe_file()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no case {name}"))
        .clone()
}

fn case_names() -> Vec<String> {
    probe_file()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The `js` values that Chromium gave for the case.
fn expected(name: &str) -> Vec<Value> {
    chromium_file()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no Chromium values for {name}"))["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == "js")
        .map(|r| r["value"].clone())
        .collect()
}

/// The page of a case, loaded (800x600, test fonts, JavaScript on).
fn open(case: &Value) -> Page {
    let resources = case["resources"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| (name.clone(), Resource::of(value)))
        .collect();
    let sim = Sim {
        html: expand(case["html"].as_str().unwrap()),
        resources,
        log: Mutex::new(Vec::new()),
    };
    let config = PageConfig {
        fetcher: Arc::new(sim),
        notify: Arc::new(|| {}),
        network_threads: 4,
        scripts_allowed: true,
    };
    let mut page = Page::new(
        config,
        FontContext::for_tests(),
        Size::new(400.0, 300.0),
        1.0,
    );
    page.set_javascript(true);
    let query = case["query"].as_str().unwrap_or("");
    page.navigate(Url::parse(&format!("{MAIN}/case/case.html{query}")).unwrap());
    assert!(page.wait_until_idle(Duration::from_millis(50), Duration::from_secs(30)));
    page.update_layout();
    page
}

/// The value of a query in swb, in the frame of `frame` (a selector `#id` of an `iframe` of
/// the top-level document) if the query has one.
fn query(page: &mut Page, source: &str, frame: Option<&str>) -> Value {
    // Playwright's new page has an entry for `about:blank` that the history of swb has not, so
    // Chromium's `history.length` is one more.
    let source = &source.replace("history.length", "(history.length + 1)");
    let evaluation = match frame {
        None => page.evaluate_with_timeout(source, JsonForm::Strict, Duration::from_secs(20)),
        Some(selector) => {
            let node = page
                .document()
                .and_then(|dom| dom.element_by_id(selector.trim_start_matches('#')))
                .unwrap_or_else(|| panic!("no {selector}"));
            let id = page
                .frame_of(FrameId::TOP, node)
                .unwrap_or_else(|| panic!("{selector} has no frame"));
            page.evaluate_in_frame(id, source, JsonForm::Strict, Duration::from_secs(20))
        }
    };
    match evaluation {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap(),
        Some(Evaluation::Error(text)) => Value::String(format!("error: {text}")),
        None => Value::String("no runtime".to_owned()),
    }
}

/// The ports and the number of the case folder differ between runs and tools.
fn normalize(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(normalize_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(normalize).collect()),
        other => other.clone(),
    }
}

fn normalize_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("127.0.0.1:") {
        out.push_str(&rest[..at]);
        out.push_str("127.0.0.1:P");
        rest = rest[at + "127.0.0.1:".len()..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out.push_str(rest);
    let mut clean = String::new();
    let mut rest = out.as_str();
    while let Some(at) = rest.find("case-") {
        clean.push_str(&rest[..at]);
        let digits = rest[at + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        if digits > 0 {
            clean.push_str("case");
            rest = &rest[at + 5 + digits..];
        } else {
            clean.push_str("case-");
            rest = &rest[at + 5..];
        }
    }
    clean.push_str(rest);
    clean
}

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
fn check(name: &str) -> Vec<String> {
    if SKIPPED.iter().any(|(skipped, _)| *skipped == name) {
        return Vec::new();
    }
    let case = case(name);
    let mut page = open(&case);
    let steps: Vec<Value> = case["steps"].as_array().cloned().unwrap_or_default();
    if let Err(error) = run_steps(&mut page, &steps) {
        return vec![format!("{name}: {error}")];
    }
    let want = expected(name);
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

/// Runs the cases whose names start with one of `prefixes`, each on a page thread of its own.
fn run_family(prefixes: &[&str]) {
    let names: Vec<String> = case_names()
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

family!(the_eight_policies_by_meta, "referrer-meta-");
family!(the_default_policy, "referrer-default");
family!(the_header_of_a_document, "referrer-header-");
family!(attributes_set_the_policy, "referrer-attr-");
family!(
    style_sheets_and_their_requests,
    "referrer-sheet-",
    "referrer-style-"
);
family!(navigations_carry_the_referrer, "referrer-nav-");
family!(redirects_keep_the_first_reduction, "referrer-redirect-");
family!(fetch_options, "referrer-fetch-", "referrer-xhr-");
family!(workers_and_modules, "referrer-worker-", "referrer-module-");
family!(frames, "referrer-frame-");
family!(
    fetch_metadata_of_subresources,
    "fetchmeta-subresources",
    "fetchmeta-redirects"
);
family!(
    fetch_metadata_of_navigations,
    "fetchmeta-nav-",
    "fetchmeta-frame-"
);
family!(refresh_by_meta, "refresh-meta-");
family!(
    refresh_by_header_and_in_frames,
    "refresh-header-",
    "refresh-frame-"
);

/// Every case has Chromium's values, and every value has a case.
#[test]
fn every_case_has_chromium_values() {
    let data = chromium_file();
    let have: Vec<&str> = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    for name in case_names() {
        assert!(
            have.contains(&name.as_str()),
            "no Chromium values for {name}"
        );
    }
}
