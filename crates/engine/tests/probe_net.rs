//! The Chromium probes of feature 10b that need a network, run in the
//! engine against a simulated server (M8 feature 10b, ADR 0028 section 12):
//! `tools/probes/web-xhr.json` (`XMLHttpRequest`: states, event order,
//! `upload`, `abort`, `timeout`, response types, header lists, CORS),
//! `web-image-events.json` (`load` and `error` of images and style sheets,
//! `complete`, natural sizes, `decode()`) and `web-blob-formdata.json`
//! (`FormData` and multipart bodies, `FileReader`, Blob URLs, `sendBeacon`);
//! and the module probes `web-module-scripts.json` (M9 feature 7) and
//! `web-module-graph.json` (ADR 0034 sub-feature 3b-1: module graphs,
//! their errors, top-level `await`, `import()`, `import.meta`); and the
//! custom element probe `web-custom-elements.json` (ADR 0035), the shadow DOM probe
//! `web-shadow-dom.json` (ADR 0036) and the top layer probe
//! `web-top-layer.json` (ADR 0037; `TOP_LAYER_LATER` lists the cases of the
//! sub-features after 6a).
//!
//! `Sim` answers as the probe server does (`swbtools/probe.py`): the
//! `resources` of a case under `/case-N/`, the headers `Cache-Control:
//! no-store` and `Content-Length`, the `OPTIONS` answers, a delay per
//! resource, both origins serving the same files, and `__log` (the requests
//! since the page loaded). The values are Chromium's; `DEPARTURES` lists
//! the queries where swb differs on purpose, with the reason.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swb_engine::{Evaluation, JsonForm, Page, Size, Url};
use swb_net::{Fetcher, Headers, Method, NetError, Request, Response};

mod common;
use common::{finish_loading, new_page, on_page_thread};

#[path = "probe_net/blob.rs"]
mod blob_cases;
#[path = "probe_net/custom_elements.rs"]
mod custom_element_cases;
#[path = "probe_net/images.rs"]
mod image_cases;
#[path = "probe_net/modules.rs"]
mod module_cases;
#[path = "probe_net/module_graph.rs"]
mod module_graph_cases;
#[path = "probe_net/shadow_dom.rs"]
mod shadow_cases;
#[path = "probe_net/top_layer.rs"]
mod top_layer_cases;
#[path = "probe_net/xhr.rs"]
mod xhr_cases;

const MAIN: &str = "http://main.test";
const OTHER: &str = "http://other.test";

/// The answer to `OPTIONS` (`options` of a resource of the probe).
#[derive(Clone, Copy)]
pub(crate) enum Options {
    None,
    Permissive,
}

/// A resource of a case.
pub(crate) struct Res {
    pub(crate) path: &'static str,
    pub(crate) text: &'static str,
    pub(crate) status: u16,
    pub(crate) delay_ms: u64,
    pub(crate) content_type: Option<&'static str>,
    pub(crate) headers: &'static [(&'static str, &'static str)],
    pub(crate) options: Options,
}

/// A case of a probe file with the values of Chromium.
pub(crate) struct Case {
    pub(crate) name: &'static str,
    pub(crate) html: &'static str,
    pub(crate) resources: &'static [Res],
    pub(crate) queries: &'static [(&'static str, &'static str)],
}

/// A query where swb's value differs on purpose: (case, query index,
/// swb's value, why).
type Departure = (&'static str, usize, &'static str, &'static str);

/// Queries that a later sub-feature runs: (case, query index or `None` for
/// all, the sub-feature and what it needs).
type Later = (&'static str, Option<usize>, &'static str);

/// A request as `__log` lists it.
#[derive(Clone)]
struct Logged {
    method: String,
    path: String,
    server: &'static str,
    origin: Option<String>,
    headers: Vec<(String, String)>,
    body: String,
}

/// The simulated probe server of one case.
struct Sim {
    folder: String,
    html: String,
    resources: &'static [Res],
    log: Mutex<Vec<Logged>>,
    /// The URLs requested (with the query), for the tests of form submissions.
    urls: Mutex<Vec<String>>,
}

impl Sim {
    fn substitute(&self, text: &str) -> String {
        text.replace("$ORIGIN", MAIN)
            .replace("$OTHER", OTHER)
            .replace("$FOLDER", &self.folder)
    }

    fn log_json(&self) -> String {
        let entries: Vec<serde_json::Value> = self
            .log
            .lock()
            .unwrap()
            .iter()
            .map(|e| {
                let mut headers = serde_json::Map::new();
                let mut sorted = e.headers.clone();
                sorted.sort();
                for (name, value) in sorted {
                    headers.insert(name, serde_json::Value::String(value));
                }
                serde_json::json!({
                    "method": e.method,
                    "path": e.path,
                    "server": e.server,
                    "origin": e.origin.clone().unwrap_or_default(),
                    "cookie": "",
                    "headers": headers,
                    "body": e.body,
                })
            })
            .collect();
        serde_json::Value::Array(entries).to_string()
    }
}

/// The request headers that `__log` keeps.
fn logged_header(name: &str) -> bool {
    matches!(name, "accept" | "authorization" | "content-type" | "range")
        || name.starts_with("access-control-request-")
        || name.starts_with("x-")
}

fn reply(url: &Url, status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Response {
    Response {
        url: url.clone(),
        status,
        headers: headers.into_iter().collect::<Headers>(),
        body,
        redirected: false,
    }
}

impl Fetcher for Sim {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if matches!(request.url.scheme(), "data" | "about") {
            return swb_net::NetworkFetcher::new().fetch(request);
        }
        let host = request.url.host_str().unwrap_or("");
        let server = if host == "other.test" {
            "other"
        } else {
            "main"
        };
        let prefix = format!("/{}/", self.folder);
        let path = request.url.path().to_owned();
        let Some(name) = path.strip_prefix(&prefix) else {
            return Err(NetError::NotInFixture(request.url.clone()));
        };
        if name == format!("{}.html", self.folder) {
            let headers = vec![("content-type".to_owned(), "text/html".to_owned())];
            return Ok(reply(
                &request.url,
                200,
                headers,
                self.html.clone().into_bytes(),
            ));
        }
        // As the probe server: `__log` in any directory of the case (a
        // page with `<base href=sub/>` asks for `sub/__log`).
        if name == "__log" || name.ends_with("/__log") {
            let headers = vec![("content-type".to_owned(), "application/json".to_owned())];
            return Ok(reply(
                &request.url,
                200,
                headers,
                self.log_json().into_bytes(),
            ));
        }
        let mut headers: Vec<(String, String)> = request
            .headers
            .iter()
            .filter(|(n, _)| logged_header(&n.to_ascii_lowercase()))
            .map(|(n, v)| (n.to_ascii_lowercase(), v.to_owned()))
            .collect();
        if !headers.iter().any(|(n, _)| n == "accept") {
            headers.push(("accept".to_owned(), "*/*".to_owned()));
        }
        self.urls.lock().unwrap().push(request.url.to_string());
        self.log.lock().unwrap().push(Logged {
            method: request.method.to_string(),
            path: path.clone(),
            server,
            origin: request.origin_header(),
            headers,
            body: String::from_utf8_lossy(
                &request
                    .body
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .copied()
                    .take(200)
                    .collect::<Vec<u8>>(),
            )
            .into_owned(),
        });
        let resource = self.resources.iter().find(|r| r.path == name);
        if request.method == Method::Options {
            return Ok(Self::options_answer(request, resource));
        }
        let Some(resource) = resource else {
            // A real server needs some time for a 404 too: Chromium gets
            // the error of a missing module after the window's `load`
            // (measured, case `import-call-missing`).
            std::thread::sleep(Duration::from_millis(30));
            return Ok(reply(
                &request.url,
                404,
                vec![("content-type".to_owned(), "text/html".to_owned())],
                b"<!DOCTYPE HTML><title>Error response</title>".to_vec(),
            ));
        };
        // A real server needs some time even without a delay: a timer of
        // 0 ms runs before the response arrives (Chromium, measured).
        std::thread::sleep(Duration::from_millis(resource.delay_ms.max(30)));
        let mut out: Vec<(String, String)> = resource
            .headers
            .iter()
            .map(|(n, v)| ((*n).to_owned(), self.substitute(v)))
            .collect();
        let has = |out: &[(String, String)], name: &str| {
            out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
        };
        if !has(&out, "content-type") {
            let by_extension = match name.rsplit('.').next() {
                Some("txt") => "text/plain",
                Some("json") => "application/json",
                Some("html") => "text/html",
                Some("svg") => "image/svg+xml",
                Some("css") => "text/css",
                Some("png") => "image/png",
                Some("js") => "text/javascript",
                _ => "application/octet-stream",
            };
            out.push((
                "content-type".to_owned(),
                resource.content_type.unwrap_or(by_extension).to_owned(),
            ));
        }
        out.push(("cache-control".to_owned(), "no-store".to_owned()));
        let body = self.substitute(resource.text).into_bytes();
        out.push(("content-length".to_owned(), body.len().to_string()));
        let body = if request.method == Method::Head {
            Vec::new()
        } else {
            body
        };
        Ok(reply(&request.url, resource.status, out, body))
    }
}

impl Sim {
    fn options_answer(request: &Request, resource: Option<&Res>) -> Response {
        let mode = resource.map_or(Options::None, |r| r.options);
        match mode {
            Options::None => reply(&request.url, 404, Vec::new(), Vec::new()),
            Options::Permissive => {
                let mut headers = vec![
                    (
                        "access-control-allow-origin".to_owned(),
                        request.origin_header().unwrap_or_default(),
                    ),
                    (
                        "access-control-allow-credentials".to_owned(),
                        "true".to_owned(),
                    ),
                ];
                if let Some(method) = request.headers.get("access-control-request-method") {
                    headers.push(("access-control-allow-methods".to_owned(), method.to_owned()));
                }
                if let Some(names) = request.headers.get("access-control-request-headers") {
                    headers.push(("access-control-allow-headers".to_owned(), names.to_owned()));
                }
                reply(&request.url, 204, headers, Vec::new())
            }
        }
    }
}

/// `text` with the origin and folder of each URL of a case (`http://HOST/case-NAME/`:
/// Chromium's probe tool has a random port and a number, this test `MAIN` and the
/// case's name) replaced by `http://X/`, for messages that name a URL (such as
/// `Failed to fetch dynamically imported module: ...`).
fn scrub_origin(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("http://") {
        let (before, tail) = rest.split_at(start);
        out.push_str(before);
        let after = &tail["http://".len()..];
        let host_end = after.find(['/', ' ', '"', '\\']).unwrap_or(after.len());
        let folder = after[host_end..].strip_prefix("/case-");
        let folder_end = folder.and_then(|f| f.find('/'));
        if let Some(end) = folder_end {
            out.push_str("http://X/");
            let consumed = "http://".len() + host_end + "/case-".len() + end + 1;
            rest = &tail[consumed..];
        } else {
            out.push_str("http://");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The failures of the cases `cases`: a query whose value differs from
/// Chromium's and is not a departure. The page's loader has `workers`
/// threads (Chromium has six connections per host).
fn failures(
    cases: &'static [Case],
    departures: &'static [Departure],
    workers: usize,
) -> Vec<String> {
    failures_but_later(cases, departures, &[], workers)
}

/// [`failures`] without the queries that `later` names.
fn failures_but_later(
    cases: &'static [Case],
    departures: &'static [Departure],
    later: &'static [Later],
    workers: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for case in cases {
        if later.iter().any(|(c, i, _)| *c == case.name && i.is_none()) {
            continue;
        }
        let folder = format!("case-{}", case.name);
        let sim = Arc::new(Sim {
            folder: folder.clone(),
            html: case
                .html
                .replace("$ORIGIN", MAIN)
                .replace("$OTHER", OTHER)
                .replace("$FOLDER", &folder),
            resources: case.resources,
            log: Mutex::new(Vec::new()),
            urls: Mutex::new(Vec::new()),
        });
        let mut page = new_page(
            Arc::clone(&sim) as Arc<dyn Fetcher>,
            workers,
            Size::new(400.0, 300.0),
        );
        page.set_javascript(true);
        page.navigate(Url::parse(&format!("{MAIN}/{folder}/{folder}.html")).unwrap());
        finish_loading(&mut page, Duration::from_secs(20));
        for (index, (query, expected)) in case.queries.iter().enumerate() {
            if later
                .iter()
                .any(|(c, i, _)| *c == case.name && *i == Some(index))
            {
                // The page still runs the query: a later query may depend
                // on what it did.
                let _ = evaluate(&mut page, &sim, query);
                continue;
            }
            let want = departures
                .iter()
                .find(|(c, i, _, _)| *c == case.name && *i == index)
                .map_or(*expected, |d| d.2);
            let got = scrub_origin(&evaluate(&mut page, &sim, query));
            let want = scrub_origin(want);
            let want: serde_json::Value = serde_json::from_str(&want).unwrap();
            let got: serde_json::Value =
                serde_json::from_str(&got).unwrap_or(serde_json::Value::String(got));
            if got != want {
                out.push(format!(
                    "{} #{index}: {query}\n  expected: {want}\n  actual:   {got}",
                    case.name
                ));
            }
        }
    }
    out
}

fn evaluate(page: &mut Page, _sim: &Sim, query: &str) -> String {
    match page.evaluate(query, JsonForm::Strict) {
        Some(Evaluation::Value(text)) => text,
        Some(Evaluation::Error(text)) => format!("{:?}", format!("error: {text}")),
        None => "\"no runtime\"".to_owned(),
    }
}

/// The departures of the XHR probe.
const XHR_DEPARTURES: &[Departure] = &[
    (
        "response-types",
        5,
        r#"["readystatechange:1:0:undefined/undefined!Event","loadstart:1:0:0/0","readystatechange:2:200:undefined/undefined!Event","readystatechange:3:200:undefined/undefined!Event","progress:3:200:45/45c","readystatechange:4:200:undefined/undefined!Event","load:4:200:45/45c",["[object HTMLDocument]","t",true,"text/html","UTF-8","case-response-types.html"],"loadend:4:200:45/45c"]"#,
        "the document of `responseType` `document` has the URL of the page (swb's parser makes it without a URL)",
    ),
    (
        "response-types",
        6,
        r#"["readystatechange:1:0:undefined/undefined!Event","loadstart:1:0:0/0","readystatechange:2:200:undefined/undefined!Event","readystatechange:3:200:undefined/undefined!Event","progress:3:200:21/21c","readystatechange:4:200:undefined/undefined!Event","load:4:200:21/21c",["[object Null]",null,null],"loadend:4:200:21/21c"]"#,
        "swb has no XML parser: `responseXML` of an XML response is `null`",
    ),
    (
        "response-types",
        10,
        r#"["readystatechange:1:0:undefined/undefined!Event","loadstart:1:0:0/0","readystatechange:2:200:undefined/undefined!Event","readystatechange:3:200:undefined/undefined!Event","progress:3:200:5/5c","readystatechange:4:200:undefined/undefined!Event","load:4:200:5/5c",[3],"loadend:4:200:5/5c"]"#,
        "an odd trailing byte of a UTF-16 text is a replacement character in swb (`encoding_rs`); Chromium drops it",
    ),
    (
        "errors",
        0,
        r#"["InvalidStateError: Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.","TypeError: Failed to execute 'open' on 'XMLHttpRequest': 2 arguments required, but only 1 present.","SyntaxError: Failed to execute 'open' on 'XMLHttpRequest': 'GE T' is not a valid HTTP method.","SecurityError: Failed to execute 'open' on 'XMLHttpRequest': 'CONNECT' HTTP method is unsupported.","SecurityError: Failed to execute 'open' on 'XMLHttpRequest': 'TRACE' HTTP method is unsupported.","SyntaxError: Failed to execute 'open' on 'XMLHttpRequest': Invalid URL","InvalidAccessError: Failed to execute 'open' on 'XMLHttpRequest': Synchronous requests are not supported.","1","InvalidStateError: Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.","","undefined","undefined","InvalidStateError: Failed to set the 'withCredentials' property on 'XMLHttpRequest': The value may only be set if the object's state is UNSENT or OPENED.","ok","undefined","","0,0,,,,,,0,false,,true,0,4,1,2,3"]"#,
        "a synchronous `open` throws `InvalidAccessError` (ADR 0028 section 12)",
    ),
    (
        "errors",
        1,
        r#"["onreadystatechange,readyState,timeout,withCredentials,upload,responseURL,status,statusText,responseType,response,responseText,responseXML,UNSENT,OPENED,HEADERS_RECEIVED,LOADING,DONE,abort,getAllResponseHeaders,getResponseHeader,open,overrideMimeType,send,setRequestHeader,constructor","onloadstart,onprogress,onabort,onerror,onload,ontimeout,onloadend,constructor","constructor","lengthComputable,loaded,total,constructor",true,true,true,"[object XMLHttpRequest]","[object XMLHttpRequestUpload]",2,"undefined"]"#,
        "the generator writes the members in IDL order: `responseXML` comes after `responseText`; Chromium lists it last and has `setAttributionReporting` and `setPrivateToken`",
    ),
];

/// The departures of the image probe.
const IMAGE_DEPARTURES: &[Departure] = &[
    (
        "new-image",
        10,
        r#"["alt,src,srcset,sizes,crossOrigin,useMap,isMap,width,height,naturalWidth,naturalHeight,complete,currentSrc,referrerPolicy,decoding,loading,fetchPriority,name,lowsrc,align,hspace,vspace,longDesc,border,decode,constructor"]"#,
        "the generator sorts the members of the IDL and lacks the non-standard members of Chromium",
    ),
    (
        "stylesheets",
        7,
        r#"["x"]"#,
        "swb does not support `rel=preload`: no `load` event",
    ),
    (
        "parser-sheets",
        0,
        r#"["s.load","bad.error","script","dcl","window.load"]"#,
        "a style sheet that blocks a script fires `load` before the script that waited for it runs (Chromium: after)",
    ),
];

/// The departures of the `Blob` and `FormData` probe.
const BLOB_DEPARTURES: &[Departure] = &[
    (
        "blob",
        1,
        r#"["size,type,arrayBuffer,bytes,slice,stream,text,constructor","name,lastModified,webkitRelativePath,constructor",true,"readyState,result,error,onloadstart,onprogress,onload,onabort,onerror,onloadend,EMPTY,LOADING,DONE,abort,readAsArrayBuffer,readAsBinaryString,readAsDataURL,readAsText,constructor","append,delete,get,getAll,has,set,entries,forEach,keys,values,constructor","length,name,prototype,canParse,createObjectURL,parse,revokeObjectURL"]"#,
        "the generator sorts the operations; swb has no `File.lastModifiedDate`",
    ),
    (
        "blob-urls",
        0,
        r#"["blob:O/UUID",true,true,200,true,"text/x","8","url-body",null,"TypeError: Failed to fetch","TypeError: Failed to execute 'createObjectURL' on 'URL': parameter 1 is not of type 'Blob'.","TypeError: Failed to execute 'createObjectURL' on 'URL': parameter 1 is not of type 'Blob'."]"#,
        "Chromium's `createObjectURL` is an overload with `MediaSource`; swb's has only `Blob` and words the error of the conversion",
    ),
    (
        "blob-urls",
        2,
        r#"["error","error"]"#,
        "the image loader of the engine has no `blob:` scheme: an `img` with a Blob URL fails (backlog)",
    ),
];

const ORIGIN_HEADER: &str = "swb sends no `Origin` header with a same-origin GET (Fetch \"append a \
     request Origin header\"); Chromium sends it with a module script";
const NO_COOKIE_JAR: &str = "the simulated server has no cookie jar (the credentials of a module \
     fetch are checked in `crates/engine/src/document/tests.rs`)";

/// The departures of the module script probe (M9 feature 7, ADR 0028
/// section 8).
const MODULE_DEPARTURES: &[Departure] = &[
    (
        "module-map-requests",
        1,
        r#""a.js:main:-:- a.js:main:-:- a.js:main:-:-""#,
        ORIGIN_HEADER,
    ),
    (
        "nomodule",
        1,
        r#""m.js:main:-:- nm.js:main:-:-""#,
        ORIGIN_HEADER,
    ),
    (
        "module-map-failed",
        1,
        r#""bad-type.js:main:-:- missing.js:main:-:-""#,
        ORIGIN_HEADER,
    ),
    (
        "cors-same-origin",
        1,
        r#""a.js:main:-:- b.js:main:-:- c.js:main:-:- d.js:main:-:- e.js:main:-:- f.js:main:-:- g.js:main:-:- setc.js:main:-:-""#,
        ORIGIN_HEADER,
    ),
    ("cors-same-origin", 2, r#""""#, NO_COOKIE_JAR),
    ("cors-cross-origin", 2, r#""""#, NO_COOKIE_JAR),
];

const CYCLE: &str = "a cycle of re-exports fails to link with the message of a missing export at \
     another module (Chromium: `Detected cycle while resolving name ...`); roadmap backlog \
     \"Module link errors in cyclic graphs\"";
const SCHEDULING: &str = "Chromium's internal scheduling: the same page gives two orders there, \
     depending on timers and messages that are pending (`import-call-timing-joins-in-flight` and \
     `-quiet-then-element` differ only in them; swb takes the first order, where the `import()` is \
     answered before the element that joins its fetch runs); `javascript:` fails later than the \
     timers in Chromium, `blob:` before them (swb: both before)";
const DATA_LATER: &str = "the loader's worker thread delivers the `data:` response after the \
     timers and messages that were queued with the `import()` (they run in the same turn of the \
     page); Chromium decodes it in a task before them";

/// The departures of the module graph probe (ADR 0034 sub-feature 3b-1).
const MODULE_GRAPH_DEPARTURES: &[Departure] = &[
    // The case is about the base URL of `import()` in a muted script (both imports load, as in
    // Chromium). An `import()` does not delay the `load` event: the test's site answers at once,
    // so they end while the page loads; Chromium's server answered after the event.
    (
        "import-call-base-cors-absolute",
        0,
        r#""ca:O/dep.js:l # cn:O/dep.js:l # dcl:i # load-ca.js:l # load-cn.js:l # load:c # rsc:c # rsc:i""#,
        "the time of the answers of the test's site",
    ),
    (
        "msg-cycle-reexport",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './self.js' does not provide an export named 'a'@O/self.js:1:9 # stack:SyntaxError|SyntaxError: The requested module './self.js' does not provide an export named 'a' # load-x.js:i # err:Uncaught SyntaxError: The requested module './c1.js' does not provide an export named 'b'@O/c2.js:1:9 # stack:SyntaxError|SyntaxError: The requested module './c1.js' does not provide an export named 'b' # load-w.js:i # err:Uncaught SyntaxError: The requested module './st.js' does not provide an export named 's'@O/z.js:1:9 # stack:SyntaxError|SyntaxError: The requested module './st.js' does not provide an export named 's' # load-z.js:i # q 0:i # load-q.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-reexport-2",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './c1.js' does not provide an export named 'b'@O/c2.js:2:10 # stack:SyntaxError|SyntaxError: The requested module './c1.js' does not provide an export named 'b' # load-w.js:i # err:Uncaught SyntaxError: The requested module './d1.js' does not provide an export named 'b'@O/d3.js:1:11 # stack:SyntaxError|SyntaxError: The requested module './d1.js' does not provide an export named 'b' # load-w3.js:i # err:Uncaught SyntaxError: The requested module './e1.js' does not provide an export named 'b'@O/e2.js:1:9 # stack:SyntaxError|SyntaxError: The requested module './e1.js' does not provide an export named 'b' # load-w4.js:i # err:Uncaught SyntaxError: The requested module './f1.js' does not provide an export named 'b'@O/f2.js:1:9 # stack:SyntaxError|SyntaxError: The requested module './f1.js' does not provide an export named 'b' # load-w5.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-self",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './self.js' does not provide an export named 'a'@O/self.js:2:10 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-two",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './k1.js' does not provide an export named 'b'@O/k2.js:3:11 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-four",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './m1.js' does not provide an export named 'b'@O/m4.js:5:13 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-prechain",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './r1.js' does not provide an export named 'b'@O/r2.js:5:13 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-self-prechain",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './t2.js' does not provide an export named 'a'@O/t2.js:3:11 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-namespace",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './n1.js' does not provide an export named 'b'@O/n3.js:4:12 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-bare",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './u1.js' does not provide an export named 'b'@O/u3.js:4:12 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-bare-two-names",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './v1.js' does not provide an export named 'c'@O/v2.js:3:11 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-renamed",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './w2.js' does not provide an export named 'q'@O/w3.js:4:12 # load-x.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "msg-cycle-star",
        0,
        r#""rsc:i # err:Uncaught SyntaxError: The requested module './a2.js' does not provide an export named 'b'@O/a1.js:2:10 # load-x1.js:i # err:Uncaught SyntaxError: The requested module './g1.js' does not provide an export named 'b'@O/g3.js:4:12 # load-x2.js:i # err:Uncaught SyntaxError: The requested module './h2.js' does not provide an export named 'b'@O/h3.js:4:12 # load-x3.js:i # dcl:i # rsc:c # load:c""#,
        CYCLE,
    ),
    (
        "import-call-timing-javascript-after-load",
        0,
        r#""rsc:i # dcl:i # rsc:c # load:c # H-mic1 # H-mic2 # H-mic3 # H-mic4 # H-mic5 # H-rej Failed to fetch dynamically imported module: javascript:1 # H-t0 # H-mc""#,
        SCHEDULING,
    ),
    (
        "import-call-timing-data-after-load",
        0,
        r#""rsc:i # dcl:i # rsc:c # load:c # K-mic1 # K-mic2 # K-mic3 # K-mic4 # K-mic5 # K-t0 # K-mc # d-eval # K-imp""#,
        DATA_LATER,
    ),
    (
        "import-call-timing-joins-in-flight",
        0,
        r#""I-mic1 # I-mic2 # I-mic3 # I-mic4 # I-mic5 # I-t0 # I-mc # rsc:i # slow:i # I-imp # load-slow.js:i # dcl:i # rsc:c # load:c""#,
        SCHEDULING,
    ),
    (
        "import-call-timing-quiet-then-element",
        0,
        r#""rsc:i # slow:i # imp-done:i # load-slow.js:i # dcl:i # rsc:c # load:c""#,
        SCHEDULING,
    ),
];

const SCOPED_REGISTRIES: &str = "swb has no scoped custom element registries (no \
     `CustomElementRegistry` constructor, no `initialize`, no `customElementRegistry`), no \
     `ElementInternals`, `CustomStateSet` and `moveBefore` (ADR 0035 section 9; backlog)";

const STYLE_NOOP: &str = "Chromium calls `attributeChangedCallback('style', current, current)` for a \
     write to `style` that changes nothing (an invalid value, an empty value, `removeProperty` of \
     a property that is not set, the same value), with no `MutationObserver` record and no new \
     attribute; swb calls nothing (measured, ADR 0035 \"4b implementation notes\")";

/// The departures of the custom element probe (ADR 0035 sub-feature 4a).
const CE_DEPARTURES: &[Departure] = &[
    (
        "style-noop",
        0,
        r#""attr:x-a:style:null:color: red; red:style=null:\"color: red;\" bad::\"color: red;\" attr:x-a:style:color: red;:color: red; cssSame:style=color: red;:\"color: red;\" attr:x-a:style:color: red;: css0:style=color: red;:\"\" attr:x-a:style:: css0b:style=:\"\" empty::\"\" setEmpty::\"\" remove::\"\" setBad::\"\" attr:x-a:style::color: red; red2:style=:\"color: red;\" red3::\"color: red;\" set3::\"color: red;\" bg::\"color: red;\" float::\"color: red;\" custom::\"color: red;\"""#,
        STYLE_NOOP,
    ),
    (
        "style-noop-absent",
        0,
        r#""bad::null setEmpty::null remove::null attr:x-a:style:null: css0:style=null:\"\" attr:x-a:style:: css0b:style=:\"\" attr:x-a:style:: setAttr:style=:\"\" attr:x-a:style:: setAttrSame:style=:\"\"""#,
        STYLE_NOOP,
    ),
    (
        "api-surface",
        0,
        r#""constructor,define,get,getName,upgrade,whenDefined""#,
        SCOPED_REGISTRIES,
    ),
    (
        "api-surface",
        4,
        r#""TypeError: Failed to construct 'CustomElementRegistry': Illegal constructor""#,
        SCOPED_REGISTRIES,
    ),
    (
        "api-surface",
        5,
        r#""TypeError: Illegal constructor""#,
        SCOPED_REGISTRIES,
    ),
    (
        "api-surface",
        6,
        r#""undefined,false,undefined,undefined,undefined,undefined""#,
        SCOPED_REGISTRIES,
    ),
    (
        "define-errors",
        10,
        r#""DOMException NotSupportedError: Failed to execute 'define' on 'CustomElementRegistry': Customized built-in elements are not supported""#,
        "swb has no customized built-in elements: a valid `extends` throws (ADR 0035 section 9)",
    ),
    (
        "define-read-order",
        1,
        r#""C.prototype,connectedCallback,disconnectedCallback,connectedMoveCallback,adoptedCallback,attributeChangedCallback,C.observedAttributes,C.disabledFeatures,C.formAssociated,formAssociatedCallback,formResetCallback,formDisabledCallback,formStateRestoreCallback""#,
        "swb does not read Chromium's own `toolFillCallback` (ADR 0035 section 9)",
    ),
    (
        "parser-sync-adoption",
        0,
        r#""ctor:x-a:0:0:0 attr:x-a#m:id:null:m conn:x-a#m c-after:false:p mt:p disc:x-a#m d-after:false conn:x-a#m c-after:false:b mt:b disc:x-a#m d-after:false conn:x-a#m c-after:false:b mt:b end:b:p""#,
        PARSER_PAUSE,
    ),
];

const PARSER_PAUSE: &str = "the parser pauses for custom element reactions only between \
     tokens (html5ever's tree builder cannot stop inside a token): the reactions of the adoption \
     agency's moves at `</b>` run after the token, all of them before the next token. Chromium \
     runs those of the first move (the `p` into `body`) inside the token, before the next moves, \
     and those of the moves into the new `b` from the backup element queue, after the next \
     token (ADR 0035 \"4c implementation notes\")";

const STEPS: &str = "the case has input steps: it runs in `crates/automation/tests/real_input.rs`";
const DECLARATIVE: &str = "backlog (ADR 0036 section 10): declarative shadow roots and the \
     serialization of roots (`getHTML`, `setHTMLUnsafe`, `parseHTMLUnsafe`)";

const LAYER_HISTORY: &str = "Chromium keeps the cascade layer order of the previous style \
     update while no layer with style rules appears that the update before did not have, also \
     for `<style>` elements; swb orders the layers of each style update as CSS Cascade 5 says \
     (first declaration in the order of the sheets, the adopted ones last; ADR 0036 \"5c-2 \
     implementation notes\")";

/// The departures of the shadow DOM probe (ADR 0036 sub-feature 5a). The
/// members that later sub-features add change these values; those
/// sub-features update the rows.
const SHADOW_DEPARTURES: &[Departure] = &[
    (
        "api-surface",
        1,
        r#""activeElement,adoptedStyleSheets,clonable,constructor,delegatesFocus,elementFromPoint,elementsFromPoint,fullscreenElement,getAnimations,host,innerHTML,mode,onslotchange,serializable,slotAssignment,styleSheets""#,
        "`ShadowRoot` lacks the members that ADR \
         0036 section 9 leaves out of M10 \
         (`getHTML`, `setHTML`, `setHTMLUnsafe`, `getSelection`, \
         `pictureInPictureElement`, `pointerLockElement`, \
         `customElementRegistry`)",
    ),
    (
        "api-surface",
        3,
        r#""attachShadow:true,shadowRoot:true,slot:true,assignedSlot:true,part:false,getHTML:false,setHTMLUnsafe:false,customElementRegistry:false""#,
        "`Element.part`, `getHTML`, `setHTMLUnsafe` and scoped registries \
         (`customElementRegistry`) are backlog (roadmap; ADR 0036 sections 9 and 10)",
    ),
    (
        "api-surface",
        4,
        r#""true,true,undefined,function,0,true,true,1,0,0""#,
        "`Document.parseHTMLUnsafe` is backlog (ADR 0036 section 10)",
    ),
    (
        "root-properties",
        6,
        r#""null,0,true,0,function,undefined,string""#,
        "`ShadowRoot.getSelection` is not in M10 (ADR 0036 section 9)",
    ),
    (
        "constructable-sheets",
        9,
        r#""dashed | dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        3,
        r#""dashed dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        6,
        r#""dashed dotted none dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        9,
        r#""dashed dotted dashed""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        11,
        r#""dashed dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        13,
        r#""dashed dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        14,
        r#""dashed dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        15,
        r#""dashed dotted dashed dotted""#,
        LAYER_HISTORY,
    ),
    (
        "adopted-layer-order",
        16,
        r#""dashed dotted dashed dotted""#,
        LAYER_HISTORY,
    ),
    (
        "constructed-sheet-options",
        0,
        r#""ok | null | null | TypeError: Failed to construct 'CSSStyleSheet': Please use the 'new' operator, this DOM object constructor cannot be called as a function. | TypeError: Failed to construct 'CSSStyleSheet': The provided value is not of type 'CSSStyleSheetInit'. | not all | screen, bogus() | print | 0 | true""#,
        "a gap outside shadow DOM (roadmap backlog): swb's media query list closes the \
         unclosed function of a `<general-enclosed>` (`bogus(` serializes as `bogus()`); \
         Chromium keeps the text as written. The options themselves match",
    ),
    (
        "adopted-array",
        2,
        r#""rgb(0, 0, 255),true,rgb(0, 128, 0),rgb(0, 128, 0),rgb(0, 128, 0),rgb(0, 128, 0),rgb(0, 128, 0),rgb(255, 0, 0),rgb(0, 128, 0),rgb(0, 0, 255)""#,
        "Chromium keeps the old cascade order after a reorder of the same sheets by index \
         writes (`reverse()`, `a[0] = A; a[1] = B`) until an entry is removed or the setter \
         runs; swb applies the sheets in the order of the array (CSSOM, ADR 0036 \"5c-2 \
         implementation notes\")",
    ),
    (
        "attach-namespaces",
        1,
        r#""svg div=ok:true:SVGElement | svg x-a=DOMException NotSupportedError: Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow | mathml div=ok:true:Element | mathml math=DOMException NotSupportedError: Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow | urn div=ok:true:Element | urn x-a=DOMException NotSupportedError: Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow | urn a=DOMException NotSupportedError: Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow | urn foo=DOMException NotSupportedError: Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow | null div=ok:true:Element | null x-a=DOMException NotSupportedError: Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow | xlink span=ok:true:Element""#,
        "swb has no `MathMLElement` interface: a MathML element is an `Element` (the shadow \
         roots match)",
    ),
    (
        "style-scoping",
        2,
        r#""rgba(0, 0, 0, 0) | rgb(0, 128, 0) | rgb(0, 0, 255) | rgb(0, 0, 0) | rgb(0, 0, 0)""#,
        "`exportparts` is backlog (ADR 0036 section 11): the document's `::part(inner)` does \
         not reach the part of a nested host that its host's tree exports",
    ),
    (
        "revert-layer-contexts",
        2,
        r#""::part(x):not(:first-child)=false/!SyntaxError ; ::part(x):not(:hover)=true/::part(x):not(:hover) ; ::part(x):not(.a)=false/!SyntaxError ; ::part(x):is(:first-child)=true/::part(x):is() ; ::part(x):where(:first-child)=true/::part(x):where() ; ::part(x):is(.a)=true/::part(x):is() ; ::part(x):has(span)=false/!SyntaxError ; ::part(x):lang(en)=true/::part(x):lang(\"en\") ; ::part(x):dir(ltr)=true/::part(x):dir(ltr) ; ::part(x):empty=false/!SyntaxError ; ::part(x):root=false/!SyntaxError ; ::part(x):checked=true/::part(x):checked ; ::part(x):defined=true/::part(x):defined ; ::part(x):host=false/!SyntaxError""#,
        "two gaps outside shadow DOM (roadmap backlog): `selector()` of `CSS.supports` parses \
         `:is()` and `:where()` as forgiving lists, so a dropped argument still gives true \
         (CSS Conditional 4 makes them unforgiving there); `:lang(en)` serializes as \
         `:lang(\"en\")`. Validity and `selectorText` after `::part()` match",
    ),
    (
        "nesting-depth",
        1,
        r#""0,false,true,true""#,
        "boxes nest at most 256 levels deep (`MAX_BOX_DEPTH`, ADR 0036 section 12): the \
         content of 1,000 nested hosts below that depth is flattened into text without \
         element boxes, as for deep light trees",
    ),
];

/// The cases and queries of the shadow DOM probe that later sub-features of
/// ADR 0036 (or the backlog) run.
const SHADOW_LATER: &[Later] = &[
    // These cases have input steps: `crates/automation/tests/real_input.rs`
    // runs them (5b, 5d).
    ("tab-order", None, STEPS),
    ("tab-order-backward", None, STEPS),
    ("tab-delegating-tabindex-back", None, STEPS),
    ("ui-events-through-shadow", None, STEPS),
    ("root-properties", Some(10), DECLARATIVE),
    ("declarative-js-on", None, DECLARATIVE),
];

const STEPS_6C: &str = "the case has input steps: it runs in \
     `crates/automation/tests/popover_input.rs` (ADR 0037 sub-feature 6c)";
const STEPS_6D: &str = "the case has input steps: it runs in \
     `crates/automation/tests/popover_input.rs` (ADR 0037 sub-feature 6d, review fixes)";
const SUB_6D_STEPS: &str = "ADR 0037 sub-feature 6d (dialogs, close requests); the case has \
     input steps: it runs in `crates/automation/tests/real_input.rs` or, without scripts, in an \
     engine test";
const SUB_6E_STEPS: &str = "the case has input steps: it runs in \
     `crates/automation/tests/popover_input.rs` (ADR 0037 sub-feature 6e)";

/// The departures of the top layer probe (ADR 0037 section 11, "6a
/// implementation notes"). The members that later sub-features add change
/// these values; those sub-features update the rows.
const TOP_LAYER_DEPARTURES: &[Departure] = &[
    (
        "popover-target-arenas",
        10,
        r#""beforetoggle:true,toggle:false,beforetoggle:false""#,
        "the `source` option that is an element of another document reaches the `beforetoggle` \
         event but not the queued `toggle` event (the toggle task keeps a node of the popover's \
         arena only; a rare case, ADR 0037 \"6a implementation notes\", review fixes)",
    ),
    (
        "popover-target-arenas",
        2,
        r#""false,null,,false,false,false""#,
        "an invoker that leaves its target's document alone and comes back: Chromium keeps \
         the element that a script set, swb drops the entry when only one end moves (ADR 0037 \
         \"6a implementation notes\", review fixes)",
    ),
    (
        "api-surface",
        3,
        r#""HTMLButtonElement:popoverTargetElement/popoverTargetAction HTMLInputElement:popoverTargetElement/popoverTargetAction""#,
        "`command`, `commandForElement` and `interestForElement` are backlog (ADR 0037 \
         section 11: no target uses them)",
    ),
    (
        "api-surface",
        4,
        r#""function,undefined,undefined,constructor/newState/oldState/source,0,0,0,0,0,0,1""#,
        "`CommandEvent` and the `CloseWatcher` interface are backlog (ADR 0037 section 11: no \
         target uses them)",
    ),
    (
        "api-surface",
        5,
        r#"":popover-open=true :modal=true :open=true :closed=false ::backdrop=true :popover-open::backdrop=true dialog:modal::backdrop=true ::backdrop:hover=false :fullscreen=true | overlay=true transition-behavior=true interactivity=false position-anchor=false position-try=false display=true""#,
        "`interactivity` and CSS anchor positioning (`position-anchor`, `position-try`) are \
         backlog (ADR 0037 section 11)",
    ),
];

/// The cases and queries of the top layer probe that the later sub-features
/// of ADR 0037 run. The 6a fix round adds `invokers-in-link*`,
/// `popover-validity-6a` and `popover-target-arenas`.
const TOP_LAYER_LATER: &[Later] = &[
    // The 6a fix round: key presses on an invoker in a link.
    ("invokers-in-link-enter", None, STEPS),
    ("invokers-in-link-space", None, STEPS),
    ("invokers-in-link-enter-plain", None, STEPS),
    ("inert-click", None, SUB_6E_STEPS),
    ("inert-hover", None, SUB_6E_STEPS),
    ("inert-tab", None, SUB_6E_STEPS),
    ("inert-selection", None, SUB_6E_STEPS),
    ("inert-backdrop-click", None, SUB_6E_STEPS),
    ("inert-closedby-any", None, SUB_6D_STEPS),
    ("e-click-padding", None, SUB_6E_STEPS),
    ("e-click-text", None, SUB_6E_STEPS),
    ("e-click-backdrop", None, SUB_6E_STEPS),
    ("e-click-backdrop-blurred", None, SUB_6E_STEPS),
    ("e-click-padding-blurred", None, SUB_6E_STEPS),
    ("e-empty-click-backdrop", None, SUB_6E_STEPS),
    ("e-empty-click-text", None, SUB_6E_STEPS),
    ("e-tabindex-click-backdrop", None, SUB_6E_STEPS),
    ("e-tab-popover-in-dialog", None, SUB_6E_STEPS),
    ("e-tab-backward", None, SUB_6E_STEPS),
    ("e-nonmodal-click-text", None, SUB_6E_STEPS),
    ("e-nonmodal-click-padding", None, SUB_6E_STEPS),
    ("x-popover-dialog", None, SUB_6E_STEPS),
    ("x-wheel", None, SUB_6E_STEPS),
    ("x-wheel-doc", None, SUB_6E_STEPS),
    ("x-dialog-tab-ae", None, SUB_6E_STEPS),
    ("x-frame-keys", None, SUB_6E_STEPS),
    ("x-frame-modal", None, SUB_6E_STEPS),
    ("x-display-none-modal", None, SUB_6E_STEPS),
    ("x-click-disabled", None, SUB_6E_STEPS),
    ("x-shadow-slot", None, SUB_6E_STEPS),
    ("x-shadow-dialog-tab", None, SUB_6E_STEPS),
    ("x-dialog-iframe-tab", None, SUB_6E_STEPS),
    ("x-delegate-in-dialog", None, SUB_6E_STEPS),
    ("x-slotted-dialog-tab", None, SUB_6E_STEPS),
    ("x-two-modal", None, SUB_6E_STEPS),
    ("x-selectstart-nonmodal", None, SUB_6E_STEPS),
    ("x-selectstart-modal", None, SUB_6E_STEPS),
    ("x-selectstart-plain", None, SUB_6E_STEPS),
    ("x-close-restore", None, SUB_6E_STEPS),
    ("x-popover-inert-invoker-f", None, SUB_6E_STEPS),
    ("x-popover-inert-invoker-b", None, SUB_6E_STEPS),
    ("x-backdrop-none", None, SUB_6E_STEPS),
    ("x-backdrop-pe-none", None, SUB_6E_STEPS),
    ("x-dialog-pe-none", None, SUB_6E_STEPS),
    ("x-selectstart-backdrop-text", None, SUB_6E_STEPS),
    ("x-selectstart-backdrop-blank", None, SUB_6E_STEPS),
    ("x-click-start-point-modal", None, SUB_6E_STEPS),
    ("x-click-start-point-nonmodal", None, SUB_6E_STEPS),
    ("x-wheel-frame", None, SUB_6E_STEPS),
    ("x-wheel-frame-none", None, SUB_6E_STEPS),
    ("escape-modal", None, SUB_6D_STEPS),
    ("escape-cancel-prevented", None, SUB_6D_STEPS),
    ("escape-no-activation", None, SUB_6D_STEPS),
    ("escape-nested-dialogs", None, SUB_6D_STEPS),
    ("escape-popover-in-dialog", None, SUB_6D_STEPS),
    ("escape-popovers", None, STEPS_6C),
    ("escape-keydown-prevented", None, SUB_6D_STEPS),
    ("escape-nonmodal-and-closedby", None, SUB_6D_STEPS),
    ("escape-focus-return", None, STEPS_6C),
    ("popover-tab-order", None, STEPS_6C),
    ("xo-escape-no-activation", None, SUB_6D_STEPS),
    ("xo-escape-cancel-after-click", None, SUB_6D_STEPS),
    ("xo-escape-cancel-click-between", None, SUB_6D_STEPS),
    ("xo-groups-no-activation", None, SUB_6D_STEPS),
    ("xo-groups-after-click", None, SUB_6D_STEPS),
    ("xo-groups-two-before-click", None, SUB_6D_STEPS),
    ("xo-popovers-no-activation", None, STEPS_6C),
    ("light-dismiss-outside", None, STEPS_6C),
    ("light-dismiss-inside-child", None, STEPS_6C),
    ("light-dismiss-inside-parent", None, STEPS_6C),
    ("light-dismiss-down-out-up-in", None, STEPS_6C),
    ("light-dismiss-down-in-up-out", None, STEPS_6C),
    ("light-dismiss-invoker", None, STEPS_6C),
    ("light-dismiss-right-click", None, STEPS_6C),
    ("light-dismiss-manual", None, STEPS_6C),
    ("light-dismiss-prevented-pointerdown", None, STEPS_6C),
    ("noscript-invoker-toggle", None, STEPS_6C),
    ("noscript-invoker-twice", None, STEPS_6C),
    ("noscript-invoker-actions", None, STEPS_6C),
    ("noscript-nested", None, STEPS_6C),
    ("noscript-light-dismiss", None, STEPS_6C),
    ("noscript-escape", None, STEPS_6C),
    ("noscript-keyboard", None, STEPS_6C),
    ("noscript-dialog-form", None, SUB_6D_STEPS),
    ("noscript-dialog-escape", None, SUB_6D_STEPS),
    ("noscript-form-invoker-button", None, STEPS_6C),
    ("noscript-form-invoker-submit", None, STEPS_6C),
    ("light-dismiss-hint-click-hint", None, STEPS_6C),
    ("light-dismiss-hint-click-auto", None, STEPS_6C),
    ("light-dismiss-hint-click-outside", None, STEPS_6C),
    ("light-dismiss-hint-in-auto-click-hint", None, STEPS_6C),
    ("light-dismiss-hint-in-auto-click-auto", None, STEPS_6C),
    ("light-dismiss-hint-only", None, STEPS_6C),
    ("light-dismiss-invoker-manual", None, STEPS_6C),
    ("light-dismiss-invoker-manual-closed", None, STEPS_6C),
    ("light-dismiss-invoker-hint", None, STEPS_6C),
    ("light-dismiss-inner-button", None, STEPS_6C),
    ("light-dismiss-focus", None, STEPS_6C),
    ("light-dismiss-shadow", None, STEPS_6C),
    ("light-dismiss-iframe", None, STEPS_6C),
    ("light-dismiss-detach", None, STEPS_6C),
    ("light-dismiss-open-on-down", None, STEPS_6C),
    ("light-dismiss-open-on-click", None, STEPS_6C),
    ("invoker-inner-checkbox", None, STEPS_6C),
    ("invoker-inner-text", None, STEPS_6C),
    ("invoker-inner-file", None, STEPS_6C),
    ("invoker-inner-color", None, STEPS_6C),
    ("invoker-inner-select", None, STEPS_6C),
    ("invoker-inner-textarea", None, STEPS_6C),
    ("invoker-inner-link", None, STEPS_6C),
    ("invoker-inner-radio", None, STEPS_6C),
    ("invoker-inner-span", None, STEPS_6C),
    ("popover-tab-order-script", None, STEPS_6C),
    ("popover-tab-order-source", None, STEPS_6C),
    ("popover-tab-order-nested", None, STEPS_6C),
    ("popover-tab-order-two-invokers", None, STEPS_6C),
    ("popover-tab-order-from-inside", None, STEPS_6C),
    ("popover-tab-order-manual", None, STEPS_6C),
    ("noscript-in-link-button", None, STEPS_6C),
    ("noscript-in-link-span", None, STEPS_6C),
    ("noscript-in-link-disabled", None, STEPS_6C),
    ("noscript-in-link-plain", None, STEPS_6C),
    ("noscript-in-link-submit", None, STEPS_6C),
    ("noscript-in-link-show", None, STEPS_6C),
    ("noscript-in-link-input", None, STEPS_6C),
    ("noscript-in-link-enter", None, STEPS_6C),
    ("noscript-in-link-space", None, STEPS_6C),
    ("noscript-in-link-enter-plain", None, STEPS_6C),
    ("noscript-in-label", None, STEPS_6C),
    ("noscript-in-label-for", None, STEPS_6C),
    ("noscript-label-in-button", None, STEPS_6C),
    ("noscript-hint-light-dismiss", None, STEPS_6C),
    ("noscript-hint-nested-click-hint", None, STEPS_6C),
    ("noscript-hint-nested-click-auto", None, STEPS_6C),
    ("noscript-hint-nested-click-outside", None, STEPS_6C),
    ("noscript-light-dismiss-down-out-up-in", None, STEPS_6C),
    ("noscript-light-dismiss-down-in-up-out", None, STEPS_6C),
    ("noscript-light-dismiss-right-click", None, STEPS_6C),
    ("noscript-light-dismiss-inside", None, STEPS_6C),
    ("noscript-focus", None, STEPS_6C),
    ("noscript-focus-escape", None, STEPS_6C),
    ("light-dismiss-invoker-show", None, STEPS_6C),
    ("light-dismiss-invoker-hide", None, STEPS_6C),
    ("popover-tab-order-source-div", None, STEPS_6C),
    ("popover-tab-order-source-negative", None, STEPS_6C),
    ("popover-tab-order-source-disabled", None, STEPS_6C),
    ("popover-tab-order-source-other-tree", None, STEPS_6C),
    ("escape-popovers-by-clicks", None, STEPS_6C),
    ("escape-popovers-three-clicks", None, STEPS_6C),
    ("escape-popovers-escape-between", None, STEPS_6C),
    ("escape-popovers-same-click", None, STEPS_6C),
    ("escape-popovers-clicks-before", None, STEPS_6C),
    ("escape-popovers-same-click-3", None, STEPS_6C),
    ("escape-popovers-timer-after-clicks", None, STEPS_6C),
    ("escape-popovers-clicks-before-3", None, STEPS_6C),
    ("escape-popovers-key-activation", None, STEPS_6C),
    ("escape-popovers-groups-model", None, STEPS_6C),
    ("escape-popover-keydown-prevented", None, STEPS_6C),
    ("escape-hints", None, STEPS_6C),
    ("escape-hint-in-auto", None, STEPS_6C),
    ("escape-focus-inside", None, STEPS_6C),
    ("escape-removed-watcher", None, STEPS_6C),
    ("xo-act-key-letter", None, STEPS_6C),
    ("xo-act-key-space", None, STEPS_6C),
    ("xo-act-key-enter", None, STEPS_6C),
    ("xo-act-key-tab", None, STEPS_6C),
    ("xo-act-key-arrow", None, STEPS_6C),
    ("xo-act-key-shift", None, STEPS_6C),
    ("xo-act-key-control", None, STEPS_6C),
    ("xo-act-key-alt", None, STEPS_6C),
    ("xo-act-key-escape", None, STEPS_6C),
    ("xo-act-key-shift-letter", None, STEPS_6C),
    ("xo-act-key-control-letter", None, STEPS_6C),
    ("xo-act-mouse-move", None, STEPS_6C),
    ("xo-act-mouse-down-left", None, STEPS_6C),
    ("xo-act-mouse-click-left", None, STEPS_6C),
    ("xo-act-mouse-down-right", None, STEPS_6C),
    ("xo-act-mouse-click-right", None, STEPS_6C),
    ("xo-act-mouse-down-middle", None, STEPS_6C),
    ("xo-act-mouse-wheel", None, STEPS_6C),
    ("xo-act-after-same-origin-navigation", None, STEPS_6C),
    ("xo-act-after-reload", None, STEPS_6C),
    ("xo-act-after-document-open", None, STEPS_6C),
    ("xo-act-after-cross-site-navigation", None, STEPS_6C),
    ("xo-act-after-parent-origin-navigation", None, STEPS_6C),
    ("xo-act-after-same-site-navigation", None, STEPS_6C),
    ("q-close-other", None, STEPS_6D),
    ("q-show-in-cancel", None, STEPS_6D),
    ("q-reshow-in-cancel", None, STEPS_6D),
    ("q-popover-in-cancel", None, STEPS_6D),
    ("q-removeopen-in-cancel", None, STEPS_6D),
    ("q-remove-reinsert", None, STEPS_6D),
    ("n-noWatchers-first", None, STEPS_6D),
    ("n-noWatchers-two", None, STEPS_6D),
    ("n-after-popover", None, STEPS_6D),
    ("n-baseline", None, STEPS_6D),
];

#[test]
fn top_layer_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures_but_later(
            top_layer_cases::CASES,
            TOP_LAYER_DEPARTURES,
            TOP_LAYER_LATER,
            3,
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn shadow_dom_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures_but_later(shadow_cases::CASES, SHADOW_DEPARTURES, SHADOW_LATER, 3);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn custom_element_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures(custom_element_cases::CASES, CE_DEPARTURES, 3);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn module_graph_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures(module_graph_cases::CASES, MODULE_GRAPH_DEPARTURES, 8);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn module_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures(module_cases::CASES, MODULE_DEPARTURES, 8);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn xhr_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures(xhr_cases::CASES, XHR_DEPARTURES, 3);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn image_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures(image_cases::CASES, IMAGE_DEPARTURES, 3);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn blob_probe_cases_match_chromium() {
    on_page_thread(|| {
        let failures = failures(blob_cases::CASES, BLOB_DEPARTURES, 3);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// A page with a form and a `formdata` listener that adds an entry.
#[test]
fn a_formdata_listener_changes_the_submission() {
    on_page_thread(|| {
        let sim = Arc::new(Sim {
            folder: "case-form".to_owned(),
            html: concat!(
                "<!DOCTYPE html><form id=f action=echo.txt><input name=a value=1><input name=b value=2></form>",
                "<script>document.getElementById('f').addEventListener('formdata', e => { e.formData.append('added', 'yes'); e.formData.delete('b'); });",
                "document.getElementById('f').requestSubmit();</script>"
            )
            .to_owned(),
            resources: &[Res {
                path: "echo.txt",
                text: "<!DOCTYPE html><p>echo</p>",
                status: 200,
                delay_ms: 0,
                content_type: Some("text/html"),
                headers: &[],
                options: Options::None,
            }],
            log: Mutex::new(Vec::new()),
            urls: Mutex::new(Vec::new()),
        });
        let mut page = new_page(
            Arc::clone(&sim) as Arc<dyn Fetcher>,
            3,
            Size::new(400.0, 300.0),
        );
        page.set_javascript(true);
        page.navigate(Url::parse(&format!("{MAIN}/case-form/case-form.html")).unwrap());
        finish_loading(&mut page, Duration::from_secs(20));
        let urls = sim.urls.lock().unwrap().clone();
        assert_eq!(
            urls,
            vec![format!("{MAIN}/case-form/echo.txt?a=1&added=yes")]
        );
    });
}
