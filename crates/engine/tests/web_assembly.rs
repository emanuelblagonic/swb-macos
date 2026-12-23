//! WebAssembly in a page with a network and workers (ADR 0170): the streaming
//! functions with responses of a server, modules that go to workers, and a
//! worker that never ends. The API itself is tested in
//! `crates/web/tests/web_assembly.rs`.

#![allow(clippy::unwrap_used, reason = "the setup of test pages")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Page, Size, Url};
use swb_net::{Headers, Request, Response};

use common::{CASE_PAGE, OnePage, new_page, on_page_thread, open_site, pump_for, until, value};

/// A module with the function `add` of two `i32`, `loop`, which never ends,
/// and a memory `m`.
const MODULE: &[u8] = &[
    0, 97, 115, 109, 1, 0, 0, 0, // the header
    1, 10, 2, 96, 2, 127, 127, 1, 127, 96, 0, 0, // the types
    3, 3, 2, 0, 1, // the functions
    5, 3, 1, 0, 1, // the memory
    7, 18, 3, 3, b'a', b'd', b'd', 0, 0, 4, b'l', b'o', b'o', b'p', 0, 1, 1, b'm', 2,
    0, // the exports
    10, 17, 2, 7, 0, 32, 0, 32, 1, 106, 11, 7, 0, 3, 64, 12, 0, 11, 11, // the code
];

const LIMIT: Duration = Duration::from_secs(60);

fn serve(request: &Request) -> Option<Response> {
    let (kind, status) = match request.url.path() {
        "/m.wasm" => ("application/wasm", 200),
        "/m.txt" => ("text/plain", 200),
        "/missing.wasm" => ("application/wasm", 404),
        _ => return None,
    };
    let headers: Headers = [("content-type", kind)].into_iter().collect();
    Some(Response {
        url: request.url.clone(),
        status,
        headers,
        body: MODULE.to_vec(),
        redirected: false,
    })
}

#[test]
fn modules_from_the_network() {
    on_page_thread(|| {
        let html = "<!doctype html><script>
            var log = [];
            const show = (name, promise) => promise.then(
              v => log.push(name + ' ' + v), e => log.push(name + ' ' + e));
            show('compile', WebAssembly.compileStreaming(fetch('m.wasm')));
            show('add', WebAssembly.instantiateStreaming(fetch('m.wasm'), {})
              .then(r => r.instance.exports.add(40, 2)));
            show('type', WebAssembly.compileStreaming(fetch('m.txt')));
            show('status', WebAssembly.compileStreaming(fetch('missing.wasm')));
            show('fallback', fetch('m.txt').then(r => r.arrayBuffer())
              .then(b => WebAssembly.instantiate(b)).then(r => r.instance.exports.add(1, 2)));
            </script>";
        let (mut page, _) = open_site(html, serve);
        until(&mut page, "log.length === 5", LIMIT, |page| {
            pump_for(page, Duration::from_millis(5));
        });
        assert_eq!(
            value(&mut page, "log.sort().join('|')"),
            "\"add 42|compile [object WebAssembly.Module]|fallback 3|\
             status TypeError: Failed to execute 'compile' on 'WebAssembly': HTTP status code is \
             not ok|type TypeError: Failed to execute 'compile' on 'WebAssembly': Incorrect \
             response MIME type. Expected 'application/wasm'.\""
        );
    });
}

/// A page in real time: the virtual clock of a page that waits for a worker
/// moves only with the work of its scripts.
fn open_in_real_time(html: String) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(LIMIT));
    page
}

#[test]
fn workers_have_the_api_and_get_modules() {
    on_page_thread(|| {
        let html = format!(
            "<!doctype html><script>
            var log = [];
            const worker = new Worker(URL.createObjectURL(new Blob([`
              onmessage = async ({{ data }}) => {{
                const {{ exports }} = new WebAssembly.Instance(data.module);
                const other = await WebAssembly.instantiate(data.bytes);
                new Uint8Array(exports.m.buffer)[5] = 6;
                postMessage([exports.add(1, 2), other.instance.exports.add(3, 4),
                  data.module instanceof WebAssembly.Module, structuredClone(exports.m.buffer).byteLength,
                  Object.prototype.toString.call(WebAssembly)].join());
                postMessage(data.module);
              }}`])));
            worker.onmessage = e => log.push(typeof e.data === 'string' ? e.data
              : new WebAssembly.Instance(e.data).exports.add(5, 6));
            worker.onerror = e => log.push(e.message);
            const bytes = new Uint8Array({MODULE:?});
            worker.postMessage({{ bytes, module: new WebAssembly.Module(bytes) }});
            </script>"
        );
        let mut page = open_in_real_time(html);
        until(&mut page, "log.length === 2", LIMIT, |page| {
            pump_for(page, Duration::from_millis(5));
        });
        assert_eq!(
            value(&mut page, "log.join('|')"),
            "\"3,7,true,65536,[object WebAssembly]|11\""
        );
    });
}

#[test]
fn a_worker_in_an_endless_loop_can_be_terminated() {
    on_page_thread(|| {
        let html = format!(
            "<!doctype html><script>
            var log = [];
            const worker = new Worker(URL.createObjectURL(new Blob([`
              onmessage = ({{ data }}) => {{
                const {{ exports }} = new WebAssembly.Instance(data);
                postMessage('starts');
                exports.loop();
                postMessage('ends');
              }}`])));
            worker.onmessage = e => {{ log.push(e.data); setTimeout(() => {{
              worker.terminate(); log.push('terminated'); }}, 50); }};
            worker.postMessage(new WebAssembly.Module(new Uint8Array({MODULE:?})));
            </script>"
        );
        let mut page = open_in_real_time(html);
        until(&mut page, "log.length === 2", LIMIT, |page| {
            pump_for(page, Duration::from_millis(5));
        });
        assert_eq!(value(&mut page, "log.join()"), "\"starts,terminated\"");
        // The page goes, and with it the thread of the worker.
        drop(page);
    });
}

/// Chrome 159: a module can be cloned, but not stored.
#[test]
fn a_module_cannot_be_stored() {
    on_page_thread(|| {
        let html = "<!doctype html><script>
            var log = [];
            const m = new WebAssembly.Module(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
            const T = f => { try { return 'ok ' + f() } catch (e) { return e.name + ': ' + e.message } };
            const r = indexedDB.open('w', 1);
            r.onupgradeneeded = () => r.result.createObjectStore('s');
            r.onsuccess = () => {
              const s = r.result.transaction('s', 'readwrite').objectStore('s');
              log = [T(() => s.put({ a: [m] }, 2)), T(() => structuredClone(m)),
                T(() => history.pushState(m, ''))];
            };
            </script>";
        let (mut page, _) = open_site(html, serve);
        until(&mut page, "log.length === 3", LIMIT, |page| {
            pump_for(page, Duration::from_millis(5));
        });
        let storage = "A WebAssembly.Module can not be serialized for storage.";
        let expected = [
            format!("DataCloneError: Failed to execute 'put' on 'IDBObjectStore': {storage}"),
            "ok [object WebAssembly.Module]".to_owned(),
            format!("DataCloneError: Failed to execute 'pushState' on 'History': {storage}"),
        ];
        let got: Vec<String> = serde_json::from_str(&value(&mut page, "log")).unwrap();
        assert_eq!(got, expected);
    });
}
