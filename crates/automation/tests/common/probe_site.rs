//! The simulated probe server and the page runner that the probe tests of the automation crate
//! share (`referrer_probe.rs`, `resource_timing_probe.rs`, `blob_sync_probe.rs`): the server,
//! `open` and `query`, the cases of a probe file ([`Probe`]), and the way that these tests run
//! the cases of a family on page threads ([`run_family`], [`family!`](crate::common::probe_site::family),
//! `every_case_has_chromium_values!`).
//!
//! The server answers as `tools/swbtools/probe_server.py` does: the resources of a case under
//! `/case/`, on the main origin (`127.0.0.1:8000`), a second port (`127.0.0.1:8001`) and the
//! same two ports of `localhost` (another site), with a delay, a status and headers per
//! resource, the answers to `OPTIONS`, and `__log`: the requests since the page loaded, with
//! the `Referer`, the `Sec-Fetch-*` headers and `Upgrade-Insecure-Requests` that the network
//! fetcher would send (`swb_net::Request::computed_headers`). `data:`, `about:` and `blob:`
//! requests go to the real fetcher; port 1 of the main host refuses connections.

use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use swb_engine::{Evaluation, FontContext, FrameId, JsonForm, Page, PageConfig, Size, Url};
use swb_net::{
    CookieJar, Fetcher, Headers, Method, NetError, Request, Response, SocketDialer, StreamResponse,
};

use super::probe_socket::{self, Log, SocketServer};

const MAIN: &str = "http://127.0.0.1:8000";
const OTHER: &str = "http://127.0.0.1:8001";
const LOCAL: &str = "http://localhost:8000";
const LOCAL_OTHER: &str = "http://localhost:8001";

/// The answer of a resource to `OPTIONS`.
#[derive(Clone)]
enum Options {
    /// 404 without headers.
    None,
    /// A status and headers.
    Fixed(u16, Vec<(String, String)>),
    /// 204 that allows the origin of the request, with credentials, and the method and the
    /// headers that it asks for (`"options": "permissive"` of the probe server).
    Permissive,
}

/// A resource of a case.
struct Resource {
    text: String,
    status: u16,
    headers: Vec<(String, String)>,
    content_type: Option<String>,
    delay_ms: u64,
    /// The answer to `OPTIONS`.
    options: Options,
    /// The parts after `text`, each after its delay in milliseconds (`parts`).
    parts: Vec<(u64, String)>,
    /// The body ends with a broken connection (`cut`).
    cut: bool,
    /// The body stays open this long after its last part (`hold_ms`).
    hold_ms: u64,
    /// The answers by request: the first request gets the first, the last repeats (M27 step 3,
    /// `answers`). An answer takes the type and the headers of its resource unless it has its
    /// own.
    answers: Vec<Resource>,
}

/// The simulated server of one case.
struct Sim {
    html: String,
    resources: HashMap<String, Resource>,
    log: Log,
    /// The server of the WebSocket resources, and the dialer that goes to it (M27 step 2).
    sockets: Option<(SocketServer, SocketDialer)>,
    /// The cookies of a case with sockets or answers (the handshake sends them and stores
    /// those of its answer; so do the requests of a case with `answers`); the other cases
    /// have no jar, as before.
    cookies: Option<CookieJar>,
    /// A case with `answers` (M27 step 3, `EventSource`): its log has `origin`, `cookie` and
    /// `answer`, as the probe server's.
    rich_log: bool,
    /// The requests that each resource with `answers` has had since the page loaded.
    counts: Mutex<HashMap<String, usize>>,
    /// Set when the page of the case goes: the held bodies end.
    stopped: Arc<AtomicBool>,
}

impl Drop for Sim {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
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
        let options = match value.get("options") {
            Some(Value::String(_)) => Options::Permissive,
            Some(o @ Value::Object(object)) => match object.get("status").and_then(Value::as_u64) {
                Some(status) => Options::Fixed(status as u16, header_list(&o["headers"])),
                None => Options::Permissive,
            },
            _ => Options::None,
        };
        Resource {
            text: expand(value["text"].as_str().unwrap_or("")),
            status: value["status"].as_u64().map_or(200, |s| s as u16),
            headers: header_list(&value["headers"]),
            content_type: value["content_type"].as_str().map(str::to_owned),
            delay_ms: value["delay_ms"].as_u64().unwrap_or(0),
            options,
            parts: value["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|part| (part[0].as_u64().unwrap(), expand(part[1].as_str().unwrap())))
                .collect(),
            cut: value["cut"].as_bool().unwrap_or(false),
            hold_ms: value["hold_ms"].as_u64().unwrap_or(0),
            answers: Vec::new(),
        }
    }

    /// The resource with its `answers` (each takes the type and the headers of the resource
    /// unless it names its own).
    fn with_answers(value: &Value) -> Resource {
        let mut resource = Resource::of(value);
        resource.answers = value["answers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|answer| {
                let mut one = Resource::of(answer);
                if answer.get("content_type").is_none() {
                    one.content_type.clone_from(&resource.content_type);
                }
                if answer.get("headers").is_none() {
                    one.headers.clone_from(&resource.headers);
                }
                one
            })
            .collect();
        resource
    }
}

/// The body of a resource that arrives in parts: the text, then each part after its delay, then
/// (`hold_ms`) silence until the time is over or the page of the case has gone, then the end
/// (`cut`: a broken connection).
struct PartsBody {
    queue: std::collections::VecDeque<(u64, Vec<u8>)>,
    current: std::io::Cursor<Vec<u8>>,
    hold_until: Option<Instant>,
    cut: bool,
    stopped: Arc<AtomicBool>,
}

impl Read for PartsBody {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.current.read(buffer)?;
            if n > 0 {
                return Ok(n);
            }
            if let Some((delay, bytes)) = self.queue.pop_front() {
                std::thread::sleep(Duration::from_millis(delay));
                self.current = std::io::Cursor::new(bytes);
                continue;
            }
            while let Some(end) = self.hold_until {
                if Instant::now() >= end || self.stopped.load(Ordering::Relaxed) {
                    self.hold_until = None;
                } else {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            if self.cut {
                return Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
            }
            return Ok(0);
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
    // The headers of the request itself that the probe server logs (`_LOGGED_HEADERS`).
    for (name, value) in request.headers.iter() {
        let name = name.to_ascii_lowercase();
        let logged = matches!(
            name.as_str(),
            "accept" | "authorization" | "content-type" | "range"
        ) || name == "last-event-id"
            || name.starts_with("x-")
            || name.starts_with("access-control-request-");
        if logged && !out.contains_key(&name) {
            out.insert(name, Value::String(value.to_owned()));
        }
    }
    out
}

impl Fetcher for Sim {
    fn socket_dialer(&self) -> Option<&SocketDialer> {
        self.sockets.as_ref().map(|(_, dialer)| dialer)
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        self.cookies.as_ref()
    }

    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let response = self.answer(request)?;
        if let Some(jar) = &self.cookies
            && request.sends_credentials()
            && response.headers.get("set-cookie").is_some()
        {
            jar.store_response_cookies(request, &response.headers);
        }
        Ok(response)
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        PARTS_APART.set(true);
        PLAN.with(|slot| slot.borrow_mut().take());
        let answered = self.fetch(request);
        PARTS_APART.set(false);
        let plan = PLAN.with(|slot| slot.borrow_mut().take());
        let mut head = answered?;
        let Some(plan) = plan else {
            return Ok(StreamResponse::buffered(head));
        };
        let body = PartsBody {
            queue: plan
                .parts
                .into_iter()
                .map(|(delay, text)| (delay, text.into_bytes()))
                .collect(),
            current: std::io::Cursor::new(std::mem::take(&mut head.body)),
            hold_until: (plan.hold_ms > 0)
                .then(|| Instant::now() + Duration::from_millis(plan.hold_ms)),
            cut: plan.cut,
            stopped: Arc::clone(&self.stopped),
        };
        Ok(StreamResponse {
            head,
            body: Box::new(body),
        })
    }
}

/// What a resource with `parts`, `cut` or `hold_ms` sends after its head, for a caller that
/// reads the body in parts ([`Fetcher::fetch_stream`]).
struct Plan {
    parts: Vec<(u64, String)>,
    cut: bool,
    hold_ms: u64,
}

thread_local! {
    /// True while `fetch_stream` runs `fetch` on this thread: the parts of a resource are not
    /// in the body then, but in a [`Plan`].
    static PARTS_APART: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The [`Plan`] that `answer` leaves for `fetch_stream` of this thread.
    static PLAN: std::cell::RefCell<Option<Plan>> = const { std::cell::RefCell::new(None) };
}

impl Sim {
    /// The answer of the case server to `request`, whole (a resource with parts has its parts
    /// in the body, unless [`PARTS_APART`] asks for them apart).
    fn answer(&self, request: &Request) -> Result<Response, NetError> {
        if matches!(request.url.scheme(), "data" | "about" | "blob") {
            return swb_net::NetworkFetcher::new().fetch(request);
        }
        let port = request.url.port_or_known_default().unwrap_or(0);
        if port == 1 {
            // Nothing listens on port 1: the connection is refused.
            return Err(NetError::ConnectionFailed("refused".to_owned()));
        }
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
            self.counts.lock().unwrap().clear();
            return Ok(html(self.html.clone().into_bytes()));
        }
        let body = request
            .body
            .as_deref()
            .map(|b| String::from_utf8_lossy(&b[..b.len().min(200)]).into_owned());
        let mut entry = json!({
            "method": request.method.to_string(),
            "path": name,
            "server": server,
            "headers": logged_headers(request),
            "body": body,
        });
        if self.rich_log {
            entry["origin"] = request.origin_header().map_or(Value::Null, Value::String);
            entry["cookie"] = self
                .cookies
                .as_ref()
                .filter(|_| request.sends_credentials())
                .and_then(|jar| jar.cookie_header(request))
                .map_or(Value::Null, Value::String);
        }
        let logged = {
            let mut log = self.log.lock().unwrap();
            log.push(entry);
            log.len() - 1
        };
        let resource = self.resources.get(name);
        if request.method == Method::Options {
            let options = resource.map_or(Options::None, |r| r.options.clone());
            return Ok(options_reply(request, options));
        }
        let Some(resource) = resource else {
            return Ok(reply(request, 404, Vec::new(), b"not found".to_vec()));
        };
        std::thread::sleep(Duration::from_millis(resource.delay_ms.max(20)));
        let resource = if resource.answers.is_empty() {
            resource
        } else {
            let index = {
                let mut counts = self.counts.lock().unwrap();
                let count = counts.entry(name.to_owned()).or_insert(0);
                let index = (*count).min(resource.answers.len() - 1);
                *count += 1;
                index
            };
            if let Some(entry) = self.log.lock().unwrap().get_mut(logged) {
                entry["answer"] = json!(index);
            }
            let answer = &resource.answers[index];
            std::thread::sleep(Duration::from_millis(answer.delay_ms));
            answer
        };
        Ok(resource_reply(request, name, resource))
    }
}

/// The answer to an `OPTIONS` request.
fn options_reply(request: &Request, options: Options) -> Response {
    match options {
        Options::Fixed(status, headers) => reply(request, status, headers, Vec::new()),
        Options::None => reply(request, 404, Vec::new(), Vec::new()),
        Options::Permissive => {
            let origin = request.origin_header().unwrap_or_else(|| "*".to_owned());
            let mut headers = vec![
                ("access-control-allow-origin".to_owned(), origin),
                (
                    "access-control-allow-credentials".to_owned(),
                    "true".to_owned(),
                ),
            ];
            for (asked, header) in [
                (
                    "access-control-request-method",
                    "access-control-allow-methods",
                ),
                (
                    "access-control-request-headers",
                    "access-control-allow-headers",
                ),
            ] {
                if let Some(value) = request.headers.get(asked) {
                    headers.push((header.to_owned(), value.to_owned()));
                }
            }
            reply(request, 204, headers, Vec::new())
        }
    }
}

/// The answer of `resource` (one of its `answers`, if it has them) to `request`. A resource
/// with `parts`, `cut` or `hold_ms` has its parts in the body, or in the [`Plan`] of the thread
/// when [`PARTS_APART`] is set.
fn resource_reply(request: &Request, name: &str, resource: &Resource) -> Response {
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
    let streams = !resource.parts.is_empty() || resource.cut || resource.hold_ms > 0;
    let apart = streams && PARTS_APART.get();
    let mut text = resource.text.clone();
    if streams && !apart {
        text.extend(resource.parts.iter().map(|(_, part)| part.as_str()));
    }
    if apart {
        let plan = Plan {
            parts: resource.parts.clone(),
            cut: resource.cut,
            hold_ms: resource.hold_ms,
        };
        PLAN.with(|slot| *slot.borrow_mut() = Some(plan));
    }
    let body = if request.method == Method::Head {
        Vec::new()
    } else {
        text.into_bytes()
    };
    reply(request, resource.status, headers, body)
}

/// A probe file and the values that Chromium gave for it.
#[derive(Clone, Copy)]
pub(crate) struct Probe {
    /// The probe file, relative to the repository root (`tools/probes/NAME.json`).
    pub(crate) file: &'static str,
    /// The output of `swbtools probe --json`, relative to the repository root.
    pub(crate) chromium: &'static str,
}

fn read_json(path: &str) -> Value {
    let path = super::repo_root().join(path);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

impl Probe {
    fn probe_file(self) -> Value {
        read_json(self.file)
    }

    fn chromium_file(self) -> Value {
        read_json(self.chromium)
    }

    /// The case `name` of the probe file.
    pub(crate) fn case(self, name: &str) -> Value {
        self.probe_file()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no case {name}"))
            .clone()
    }

    /// The names of the cases of the probe file.
    pub(crate) fn case_names(self) -> Vec<String> {
        self.probe_file()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The `js` values that Chromium gave for the case.
    pub(crate) fn expected(self, name: &str) -> Vec<Value> {
        self.chromium_file()["cases"]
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

    /// The names of the cases that Chromium has values for.
    pub(crate) fn chromium_names(self) -> Vec<String> {
        self.chromium_file()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// The page of a case, loaded (800x600, test fonts, JavaScript on).
pub(crate) fn open(case: &Value) -> Page {
    let resources = case["resources"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| (name.clone(), Resource::with_answers(value)))
        .collect();
    let log = Log::default();
    let specs = probe_socket::specs_of(
        case["resources"].as_object().unwrap_or(&Map::new()),
        &expand,
    );
    let sockets = (!specs.is_empty()).then(|| {
        let server = SocketServer::start(specs, Arc::clone(&log));
        let dialer = probe_socket::dialer(&server);
        (server, dialer)
    });
    let answers = case["resources"].as_object().is_some_and(|all| {
        all.values()
            .any(|resource| resource.get("answers").is_some())
    });
    let sim = Sim {
        html: expand(case["html"].as_str().unwrap()),
        resources,
        log,
        cookies: (sockets.is_some() || answers).then(CookieJar::new),
        sockets,
        rich_log: answers,
        counts: Mutex::default(),
        stopped: Arc::default(),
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

/// The real time that a query may take: only a fault reaches it.
const QUERY_TIME: Duration = Duration::from_secs(60);

/// The value of a query in swb, in the frame of `frame` (a selector `#id` of an `iframe` of
/// the top-level document) if the query has one.
pub(crate) fn query(page: &mut Page, source: &str, frame: Option<&str>) -> Value {
    // Playwright's new page has an entry for `about:blank` that the history of swb has not, so
    // Chromium's `history.length` is one more.
    let source = &source.replace("history.length", "(history.length + 1)");
    let evaluation = match frame {
        None => page.evaluate_with_timeout(source, JsonForm::Strict, QUERY_TIME),
        Some(selector) => {
            let node = page
                .document()
                .and_then(|dom| dom.element_by_id(selector.trim_start_matches('#')))
                .unwrap_or_else(|| panic!("no {selector}"));
            let id = page
                .frame_of(FrameId::TOP, node)
                .unwrap_or_else(|| panic!("{selector} has no frame"));
            page.evaluate_in_frame(id, source, JsonForm::Strict, QUERY_TIME)
        }
    };
    match evaluation {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap(),
        Some(Evaluation::Error(text)) => Value::String(format!("error: {text}")),
        None => Value::String("no runtime".to_owned()),
    }
}

/// The ports and the number of the case folder differ between runs and tools.
pub(crate) fn normalize(value: &Value) -> Value {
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
    let out = replace_uuids(&out);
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

/// `text` with each UUID (the name of a Blob URL) replaced by `UUID`.
fn replace_uuids(text: &str) -> String {
    const SHAPE: &[usize] = &[8, 4, 4, 4, 12];
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut at = 0;
    let mut copied = 0;
    while at < bytes.len() {
        let mut end = at;
        let mut shaped = true;
        for (i, len) in SHAPE.iter().enumerate() {
            if i > 0 {
                if bytes.get(end) != Some(&b'-') {
                    shaped = false;
                    break;
                }
                end += 1;
            }
            let group = bytes.get(end..end + len);
            if !group.is_some_and(|g| g.iter().all(u8::is_ascii_hexdigit)) {
                shaped = false;
                break;
            }
            end += len;
        }
        if shaped {
            out.push_str(&text[copied..at]);
            out.push_str("UUID");
            copied = end;
            at = end;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Runs the cases of `probe` whose names start with one of `prefixes`, each with `check` on a
/// page thread of its own, and asserts that no case fails. `check(probe, name)` returns the
/// failures of one case.
pub(crate) fn run_family(probe: Probe, prefixes: &[&str], check: fn(Probe, &str) -> Vec<String>) {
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

/// Asserts that Chromium's file of `probe` has the values of every case.
pub(crate) fn assert_chromium_values(probe: Probe) {
    let have = probe.chromium_names();
    for name in probe.case_names() {
        assert!(have.contains(&name), "no Chromium values for {name}");
    }
}

/// A test that runs the cases of `probe` whose names start with the prefixes: see
/// [`run_family`].
// Only some test files use the macros.
#[allow(unused_macros)]
macro_rules! family {
    ($test:ident, $probe:expr, $check:path, $($prefix:literal),+ $(,)?) => {
        #[test]
        fn $test() {
            $crate::common::on_page_thread(|| {
                $crate::common::probe_site::run_family($probe, &[$($prefix),+], $check)
            });
        }
    };
}
#[allow(unused_imports)]
pub(crate) use family;

/// The test `every_case_has_chromium_values`: every case of the probe files has Chromium's
/// values.
#[allow(unused_macros)]
macro_rules! every_case_has_chromium_values {
    ($($probe:expr),+) => {
        #[test]
        fn every_case_has_chromium_values() {
            $($crate::common::probe_site::assert_chromium_values($probe);)+
        }
    };
}
#[allow(unused_imports)]
pub(crate) use every_case_has_chromium_values;
