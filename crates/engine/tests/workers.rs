//! Dedicated workers with their threads, in real time (M22 step 3.3, ADR 0057
//! sections 4 to 9) and in virtual time (step 3.4, section 10), against Chromium 148.
//!
//! The probe cases of `tools/probes/web-workers.json`, `workers-modules.json`,
//! `workers-hls.json`, `workers-thread.json` and `workers-network.json` run as they are, and each value
//! is compared with Chromium's (`tests/data/workers.json`, docs/testing.md,
//! "Workers on their threads"). The cases sleep in their page for a time that
//! is long enough in Chromium. On a machine under load it can be too short for
//! what they wait for, so a case whose value differs runs again with longer
//! sleeps ([`SLEEPS`]). Each other test waits for its condition.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a test program")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use swb_engine::{ClockMode, Evaluation, JsonForm, Page, PageClock, Size, Url};
use swb_net::{CookieJar, Fetcher, Headers, NetError, Request, Response, SlowRule, SlowRules};

mod common;
use common::{evaluate_json, json_differences, new_page, on_page_threads};

mod workers {
    pub(crate) mod limits;
    pub(crate) mod modules;
    pub(crate) mod network;
    pub(crate) mod threads;
    pub(crate) mod turns;
}

use workers::threads;

const PROBES: [&str; 6] = [
    include_str!("../../../tools/probes/web-workers.json"),
    include_str!("../../../tools/probes/workers-modules.json"),
    include_str!("../../../tools/probes/workers-hls.json"),
    include_str!("../../../tools/probes/workers-thread.json"),
    include_str!("../../../tools/probes/workers-network.json"),
    include_str!("../../../tools/probes/workers-graphs.json"),
];
const CHROMIUM: &str = include_str!("data/workers.json");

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
    (
        "import-scripts-string-code",
        ".other.rejection",
        r#"[["unhandledrejection","RangeError: rejection"]]"#,
        REJECTIONS,
    ),
    (
        "import-scripts-string-code",
        ".other.asyncFunction",
        r#"[["unhandledrejection","RangeError: async function"]]"#,
        REJECTIONS,
    ),
    (
        "module-worker-local-types",
        ".dynBlobPlain",
        r#"["TypeError"]"#,
        IMPORT_TYPE,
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
    (
        "import-scripts-order",
        ".run.blank[0]",
        r#""throws SyntaxError: Identifier 'T' has already been declared""#,
        DECLARED,
    ),
    (
        "import-scripts-order",
        ".run.scope[5]",
        r#""throws SyntaxError: Identifier 'fromLet' has already been declared""#,
        DECLARED,
    ),
    (
        "network-of-worker-kinds",
        ".data.own",
        r#"["throws TypeError: Failed to fetch","error","throws DOMException NetworkError: Failed to execute 'send' on 'XMLHttpRequest': Failed to load 'URL/text.txt'.",null,["a"]]"#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".data.sameOriginMode",
        r#"["throws TypeError: Failed to fetch","throws TypeError: Failed to fetch",[0,"opaque",""],[0,"opaque",""]]"#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".data.corsOwn",
        r#"["throws TypeError: Failed to fetch","error","throws DOMException NetworkError: Failed to execute 'send' on 'XMLHttpRequest': Failed to load 'URL/cors-own.txt'."]"#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".data.corsNull",
        r#"[[200,"cors","null"],[200,"null","cors-null.txt"]]"#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".data.pageBlob",
        r#"["throws TypeError: Failed to fetch","error","throws DOMException NetworkError: Failed to execute 'send' on 'XMLHttpRequest': Failed to load 'BLOB'."]"#,
        OPAQUE,
    ),
    // The origins of the requests that the worker of the `data:` URL sent.
    (
        "network-of-worker-kinds",
        ".sent[16][2]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".sent[17][2]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".sent[18][2]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".sent[19][2]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".sent[20][2]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "network-of-worker-kinds",
        ".sent[21][2]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "module-dynamic-import",
        ".module",
        r#"[{"dyn":7,"same":false},{"again":7}]"#,
        TWO_IMPORTS,
    ),
    (
        "module-worker-url-kinds",
        ".dataAbsolute",
        r#"[{"ctor":"Event","event":"error"}]"#,
        OPAQUE,
    ),
    (
        "module-worker-url-kinds",
        ".dataAbsoluteCors[0].origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "module-worker-url-kinds",
        ".dataNoImport[0].origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "module-worker-credentials",
        ".requests[4][2]",
        r"null",
        NO_ORIGIN,
    ),
    (
        "module-worker-credentials",
        ".requests[5][2]",
        r"null",
        NO_ORIGIN,
    ),
    (
        "module-worker-credentials",
        ".requests[6][2]",
        r"null",
        NO_ORIGIN,
    ),
    (
        "module-worker-credentials",
        ".requests[7][2]",
        r"null",
        NO_ORIGIN,
    ),
    (
        "module-worker-errors",
        ".json-ok",
        r#"[{"ctor":"Event","event":"error"}]"#,
        JSON_MODULES,
    ),
    (
        "import-call-in-workers",
        ".dataClassic",
        r#"["abs TypeError"]"#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".blob/data[1].child.origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".classic/data[1].child.origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/data[1].child.origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".module/data[1].child.origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/blobClassic[1].child.origin",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/absolute[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/badUrl[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/blobClassic[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/blobModule[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/data[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/missing[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/otherOrigin[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/relative[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/relativeModule[0].parent[1]",
        r#""null""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/absolute[1]",
        r#"{"throws":"SecurityError: Failed to construct 'Worker': Script at 'URL/child.js' cannot be accessed from origin 'null'."}"#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/blobClassic[1].child.loc",
        r#""blob:null/UUID""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/blobModule[1].child.mod",
        r#""blob:null/UUID""#,
        OPAQUE,
    ),
    (
        "nested-worker-kinds",
        ".data/otherOrigin[1].throws",
        r#""SecurityError: Failed to construct 'Worker': Script at 'HOST/x.js' cannot be accessed from origin 'null'.""#,
        OPAQUE,
    ),
    ("nested-worker-depth", ".done", r"[]", DEPTH),
    (
        "nested-worker-depth",
        ".others",
        r#"[{"childError":"error","depth":15}]"#,
        DEPTH,
    ),
];

const TWO_IMPORTS: &str = "two import() calls of one URL that is still loading end in either order in Chromium (seen in both, also on pages)";
const NO_ORIGIN: &str =
    "a request of mode cors to the same origin has no Origin header in swb, as on pages";
const JSON_MODULES: &str = "no JSON modules, as on pages (ADR 0034 section 4)";
const DEPTH: &str =
    "swb ends the depth of nested workers at 16 (ADR 0057 section 9); Chromium has no limit";
const DECLARED: &str = "the message has no prefix if the error is not one of the compiler";
const OPAQUE: &str =
    "a worker of a data: URL has an opaque origin (HTML; ADR 0057); Chromium gives it the page's";
const NO_API: &str = "the API is missing";
const IMPORT_TYPE: &str = "an import() of a module that is not JavaScript rejects with TypeError (HTML); \
     Chromium fires an `error` event at the Worker of a module worker (measured, a classic worker rejects)";
const REJECTIONS: &str =
    "the rejections of a script of another origin are not muted (backlog, as the errors on pages)";
const GEOMETRY: &str = "the geometry interfaces are not serializable (backlog)";

const NO_MATRIX: &str = r#""throws DataCloneError: Failed to execute 'postMessage' on 'Worker': DOMMatrix object could not be clone""#;
const NO_RECT: &str = r#""throws DataCloneError: Failed to execute 'postMessage' on 'Worker': DOMRect object could not be cloned.""#;
const SIX_OBJECTS: &str = r#"["{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}","{\"got\":\"object\"}"]"#;

/// The cases whose page or worker waits in a loop that reads the clock: a minute of real time
/// in virtual time, because each step counts as 5 ns. `SWB_WORKER_CASES` runs them.
const BUSY_WAITS: [&str; 5] = [
    "first-message-timing",
    "transfer-large-buffers",
    "errors-and-messages-in-order",
    "terminate-drops-what-waits",
    "each-message-is-a-task",
];

/// Where virtual time differs from Chromium: the case, the path, and why.
const VIRTUAL_DEPARTURES: &[(&str, &str, &str)] = &[(
    "worker-time-origin",
    ".pageNow",
    "less than 0.1 ms of page time has passed, which performance.now() rounds to 0",
)];

/// The factors of the sleeps of a case, one for each run.
const SLEEPS: [u32; 3] = [1, 4, 12];

/// The origin of the page of a case, and the other origin of the probe's server.
const ORIGIN: &str = "http://127.0.0.1:8000";
const OTHER: &str = "http://127.0.0.1:8001";

/// The page and the resources of a case.
struct CaseSite {
    html: String,
    resources: Value,
    /// The requests, as the probe's server logs them.
    log: Mutex<Vec<Value>>,
    /// The delays of the resources.
    slow: SlowRules,
    cookies: CookieJar,
}

impl CaseSite {
    /// The site of `case` with the page `html`.
    fn new(case: &Value, html: &str) -> CaseSite {
        let resources = case["resources"].clone();
        let slow = resources.as_object().unwrap().iter();
        let slow = slow.filter_map(|(name, resource)| {
            let delay = resource["delay_ms"].as_u64()?;
            let rule = format!("delay={delay},match=/{}$", name.replace('.', "[.]"));
            Some(SlowRule::parse(&rule).unwrap())
        });
        CaseSite {
            html: at_origins(html),
            slow: SlowRules::new(slow.collect()).unwrap(),
            resources,
            log: Mutex::default(),
            cookies: CookieJar::new(),
        }
    }
}

/// `text` with the variables of the probe's server.
fn at_origins(text: &str) -> String {
    text.replace("$OTHER", OTHER)
        .replace("$ORIGIN", ORIGIN)
        .replace("$FOLDER", "case-1")
}

impl Fetcher for CaseSite {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if request.url.scheme() == "data" {
            let (kind, body) = swb_net::decode_data_url(&request.url).unwrap();
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: [("content-type", kind.essence.as_str())]
                    .into_iter()
                    .collect(),
                body,
                redirected: false,
            });
        }
        let name = request.url.path().rsplit('/').next().unwrap();
        let mut log = self.log.lock().unwrap();
        if name == "__log" {
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: [("content-type", "application/json")].into_iter().collect(),
                body: serde_json::to_vec(&*log).unwrap(),
                redirected: false,
            });
        }
        if name != "page.html" {
            let other = request.url.origin().ascii_serialization() == OTHER;
            log.push(json!({
                "path": request.url.path(),
                "server": if other { "other" } else { "main" },
                "origin": request.origin_header(),
                "cookie": request.sends_credentials().then(|| self.cookies.cookie_header(request)),
            }));
        }
        drop(log);
        let resource = &self.resources[name];
        let mut headers = Headers::default();
        let (status, body) = if name == "page.html" {
            headers.append("content-type", "text/html; charset=utf-8");
            (200, self.html.clone())
        } else if let Some(text) = resource["text"].as_str() {
            let kind = resource["content_type"].as_str().unwrap();
            headers.append("content-type", kind);
            for (name, value) in resource["headers"].as_object().into_iter().flatten() {
                headers.append(name, at_origins(value.as_str().unwrap()));
            }
            let status = resource["status"].as_u64().unwrap_or(200);
            (status as u16, at_origins(text))
        } else {
            headers.append("content-type", "text/plain");
            (404, "not found".to_owned())
        };
        headers.append("content-length", body.len().to_string());
        Ok(Response {
            url: request.url.clone(),
            status,
            headers,
            body: body.into_bytes(),
            redirected: false,
        })
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        Some(&self.cookies)
    }

    fn slow_rules(&self) -> Option<&SlowRules> {
        Some(&self.slow)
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
/// long and the page's `performance.now()` as much slower, for the limits of a case.
fn swb(case: &Value, factor: u32, mode: ClockMode) -> Value {
    let sleeps = format!(
        "<script>{{ const real = setTimeout; \
         window.setTimeout = (f, ms, ...args) => real(f, ms * {factor}, ...args); \
         const now = performance.now.bind(performance); \
         if ({factor} > 1) performance.now = () => now() / {factor}; }}</script>"
    );
    let html = case["html"]
        .as_str()
        .unwrap()
        .replacen("<script>", &format!("{sleeps}<script>"), 1);
    let site = CaseSite::new(case, &html);
    let mut page = open_in(mode, Arc::new(site), &format!("{ORIGIN}/case-1/page.html"));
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
    open_in(ClockMode::Real, site, url)
}

/// [`open`] with a clock of `mode`; a virtual one starts at a fixed time.
pub(crate) fn open_in(mode: ClockMode, site: Arc<dyn Fetcher>, url: &str) -> Page {
    let mut page = new_page(site, 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    if mode == ClockMode::Virtual {
        page.set_clock(PageClock::new(mode, Some(1_700_000_000_000.0)));
    }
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
        let value = swb(case, factor, ClockMode::Real);
        let failures = differences(name, &value, chromium);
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

/// The differences of `value` from Chromium's in the case `name` that no departure explains.
fn differences(name: &str, value: &Value, chromium: &Value) -> Vec<String> {
    let mut found = Vec::new();
    json_differences("", value, chromium, &mut found);
    let mut failures = Vec::new();
    for (_, path, want, _) in DEPARTURES.iter().filter(|d| d.0 == name) {
        let before = found.len();
        // The path, or a part of the value there.
        found.retain(|(at, _)| at.strip_prefix(path).is_none_or(|rest| !is_part(rest)));
        let now = at_path(value, path).to_string();
        if before == found.len() || now != *want {
            failures.push(format!("{name}{path}: the departure is now {now}"));
        }
    }
    failures.extend(found.iter().map(|(at, d)| format!("{name}{at}: {d}")));
    failures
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

/// Calls `run` for each case of the scope (or those of `SWB_WORKER_CASES`) with Chromium's
/// value, a few at a time: some cases start 120 threads. Returns the failures.
fn for_each_case(
    run: impl Fn(&str, &Value, &Value) -> Vec<String> + Clone + Send + 'static,
) -> String {
    let cases = cases();
    let data: Value = serde_json::from_str(CHROMIUM).unwrap();
    let only = std::env::var("SWB_WORKER_CASES").unwrap_or_default();
    let mut runs = Vec::new();
    for answer in data["cases"].as_array().unwrap() {
        let name = answer["name"].as_str().unwrap().to_owned();
        let chosen = only.is_empty() || only.split(',').any(|n| n == name);
        if OF_THE_GLOBAL.contains(&name.as_str()) || !chosen {
            continue;
        }
        let case = cases[&name].clone();
        let chromium = answer["results"][0]["value"].clone();
        let run = run.clone();
        runs.push(move || run(&name, &case, &chromium));
    }
    assert!(runs.len() >= 30 || !only.is_empty(), "{} cases", runs.len());
    let mut failures = Vec::new();
    while !runs.is_empty() {
        let rest = runs.split_off(runs.len().min(6));
        let some = on_page_threads(std::mem::replace(&mut runs, rest));
        failures.extend(some.into_iter().flatten());
    }
    failures.join("\n")
}

#[test]
fn the_probe_cases_match_chromium() {
    let failures = for_each_case(failures);
    assert!(failures.is_empty(), "{failures}");
}

/// In virtual time the cases give the same values, and two runs give equal ones.
#[test]
fn the_probe_cases_match_chromium_in_virtual_time() {
    let chosen = std::env::var_os("SWB_WORKER_CASES").is_some();
    let failures = for_each_case(move |name, case, chromium| {
        if BUSY_WAITS.contains(&name) && !chosen {
            return Vec::new();
        }
        let first = swb(case, 1, ClockMode::Virtual);
        let second = swb(case, 1, ClockMode::Virtual);
        let mut failures = differences(name, &first, chromium);
        for (_, path, why) in VIRTUAL_DEPARTURES.iter().filter(|d| d.0 == name) {
            let before = failures.len();
            failures.retain(|f| !f.starts_with(&format!("{name}{path}: ")));
            if before == failures.len() {
                failures.push(format!("{name}{path}: not a departure any more ({why})"));
            }
        }
        if first != second {
            failures.push(format!("{name}: two runs differ: {first}\n{second}"));
        }
        failures
    });
    assert!(failures.is_empty(), "{failures}");
}

/// Each name in the lists is a case, so a case that was renamed does not hide.
#[test]
fn the_lists_name_cases() {
    let cases = cases();
    let departures = DEPARTURES.iter().map(|d| d.0);
    let virtual_time = VIRTUAL_DEPARTURES.iter().map(|d| d.0);
    for name in OF_THE_GLOBAL
        .into_iter()
        .chain(departures)
        .chain(BUSY_WAITS)
        .chain(virtual_time)
    {
        assert!(cases.contains_key(name), "{name}");
    }
    assert_eq!(at_path(&json!({"a": [1, {"b": 2}]}), ".a[1].b"), &json!(2));
}
