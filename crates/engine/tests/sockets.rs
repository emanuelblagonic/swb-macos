//! `WebSocket`, `EventSource` and `BroadcastChannel` in pages and workers (ADR 0065): in
//! real time and in virtual time against a server on 127.0.0.1, and in pages without a
//! network. The values are those of Chromium 159 (ADR 0065 section 7), measured by hand
//! with a local server; the probe tool has none.

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use swb_engine::{BroadcastGroup, ClockMode, Page, PageClock, Size};
use swb_net::NetworkFetcher;

mod common;
#[path = "sockets/server.rs"]
mod server;
use common::{evaluate_json, finish_loading, new_page, on_page_thread, open_site};
use server::Server;

const PATIENCE: Duration = Duration::from_secs(60);

fn page_at(server: &Server, mode: ClockMode, group: Option<&BroadcastGroup>) -> Page {
    let fetcher = Arc::new(NetworkFetcher::new());
    let mut page = new_page(fetcher, 4, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(mode, None));
    if let Some(group) = group {
        page.set_broadcast_group(group);
    }
    page.navigate(server.url("/page.html"));
    finish_loading(&mut page, PATIENCE);
    page
}

fn load(server: &Server) -> Page {
    page_at(server, ClockMode::Real, None)
}

/// Lets the pages run until `source` is true in the first one.
fn until_all(pages: &mut [&mut Page], source: &str) {
    let end = Instant::now() + PATIENCE;
    loop {
        for page in &mut *pages {
            page.process_network();
            page.pump();
        }
        if evaluate_json(pages[0], source) == json!(true) {
            return;
        }
        assert!(
            Instant::now() < end,
            "{source}: {} {:?}",
            evaluate_json(pages[0], "globalThis.log ?? null"),
            pages[0].console_messages()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn until(page: &mut Page, source: &str) {
    until_all(&mut [page], source);
}

fn wait_for(what: &str, test: impl FnMut() -> bool) {
    common::wait_for(what, PATIENCE, test);
}

/// The value of `log` in the page.
fn log(page: &mut Page) -> Json {
    evaluate_json(page, "log")
}

/// Runs `source`, whose value does not matter.
fn run(page: &mut Page, source: &str) {
    let value = evaluate_json(page, &format!("{source}; 0"));
    assert_eq!(value, json!(0), "{source}");
}

/// Script: notes the events of the socket `ws` in `log`.
const NOTE: &str = "function note(ws) { \
    ws.onopen = (e) => log.push(['open', ws.readyState, ws.protocol, e.constructor.name]); \
    ws.onmessage = (e) => log.push(['message', e.data, e.origin, e.lastEventId, e.source, e.ports.length]); \
    ws.onerror = (e) => log.push(['error', ws.readyState, e.constructor.name]); \
    ws.onclose = (e) => log.push(['close', ws.readyState, e.code, e.reason, e.wasClean, e.constructor.name]); \
    return ws; } var log = []";

// ----- WebSocket -----

#[test]
fn a_page_talks_with_a_server() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(&mut page, NOTE);
        run(
            &mut page,
            "var ws = note(new WebSocket('/echo', ['one', 'two'])); log.push([ws.url.replace(/\\d+/g, 'N'), ws.readyState, ws.binaryType, ws.extensions, ws.protocol])",
        );
        until(&mut page, "ws.readyState === 1 && log.length === 2");
        run(
            &mut page,
            "ws.send('ž'); log.push(ws.bufferedAmount); ws.send(new Uint8Array([1, 2]).subarray(1)); ws.send(new Blob(['blob']))",
        );
        until(&mut page, "log.length === 6");
        run(
            &mut page,
            "Promise.all([4, 5].map(async (i) => log[i][1] = [log[i][1].type, ...new Uint8Array(await log[i][1].arrayBuffer())]))",
        );
        let host = server.host();
        let origin = format!("ws://{host}");
        assert_eq!(
            log(&mut page),
            json!([
                ["ws://N.N.N.N:N/echo", 0, "blob", "", ""],
                ["open", 1, "two", "Event"],
                2,
                ["message", "ž", origin, "", null, 0],
                ["message", ["", 2], origin, "", null, 0],
                ["message", ["", 98, 108, 111, 98], origin, "", null, 0],
            ])
        );
        run(
            &mut page,
            "log = []; ws.binaryType = 'arraybuffer'; ws.binaryType = 'text'; ws.send(new ArrayBuffer(3))",
        );
        until(&mut page, "log.length === 1");
        assert_eq!(
            evaluate_json(
                &mut page,
                "[ws.binaryType, log[0][1] instanceof ArrayBuffer, log[0][1].byteLength, ws.bufferedAmount]"
            ),
            json!(["arraybuffer", true, 3, 0])
        );
        // The server closes.
        run(&mut page, "log = []; ws.send('end')");
        until(&mut page, "log.length === 1");
        assert_eq!(
            log(&mut page),
            json!([["close", 3, 4001, "done", true, "CloseEvent"]])
        );
        // The page closes: nothing is sent after it, and the bytes count.
        run(
            &mut page,
            "log = []; ws = note(new WebSocket('ws://' + location.host + '/echo'))",
        );
        until(&mut page, "ws.readyState === 1");
        run(
            &mut page,
            "log = []; ws.close(3000, 'bye'); ws.send('late'); log.push([ws.readyState, ws.bufferedAmount])",
        );
        until(&mut page, "ws.readyState === 3");
        assert_eq!(
            log(&mut page),
            json!([[2, 4], ["close", 3, 3000, "bye", true, "CloseEvent"]])
        );
        assert_eq!(server.count("closed 3000 bye"), 1);
        // The handshake has the origin and the cookies; its own cookie stays.
        assert!(
            server.log()[1].contains(&format!("origin=http://{host} cookie=page=1")),
            "{:?}",
            server.log()
        );
        assert!(
            server.log()[3].contains("cookie=page=1; socket=1"),
            "{:?}",
            server.log()
        );
    });
}

#[test]
fn a_connection_that_fails_or_breaks() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(&mut page, NOTE);
        for (path, first) in [
            ("/refused", json!(["error", 3, "Event"])),
            ("/drop", json!(["open", 1, "", "Event"])),
        ] {
            run(
                &mut page,
                &format!("log = []; ws = note(new WebSocket('{path}'))"),
            );
            until(&mut page, "ws.readyState === 3 && log.length === 2");
            assert_eq!(
                log(&mut page),
                json!([first, ["close", 3, 1006, "", false, "CloseEvent"]]),
                "{path}"
            );
        }
        // A blocked port, and `close()` before the answer.
        run(
            &mut page,
            "log = []; note(new WebSocket('ws://127.0.0.1:25/'))",
        );
        until(&mut page, "log.length === 2");
        run(
            &mut page,
            "log.push('-'); ws = note(new WebSocket('/echo')); ws.close(); log.push(ws.readyState)",
        );
        until(&mut page, "log.length === 6");
        // The server has accepted, but the page has not heard of it.
        run(
            &mut page,
            "log.push('-'); ws = note(new WebSocket('/echo')); \
             for (const end = Date.now() + 300; Date.now() < end;); ws.close(); log.push(ws.readyState)",
        );
        until(&mut page, "log.length === 10");
        let failed = [
            json!(["error", 3, "Event"]),
            json!(["close", 3, 1006, "", false, "CloseEvent"]),
        ];
        assert_eq!(
            log(&mut page),
            json!([
                failed[0], failed[1], "-", 2, failed[0], failed[1], "-", 2, failed[0], failed[1]
            ])
        );
    });
}

#[test]
fn the_errors_of_the_calls() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(
            &mut page,
            "function E(f) { try { return String(f()); } catch (e) { return e.name + ': ' + e.message; } } \
             var ws = new WebSocket('/silent')",
        );
        let construct = "Failed to construct 'WebSocket': ";
        for (call, expected) in [
            (
                "new WebSocket('ws://[bad')",
                "SyntaxError: ~The URL 'ws://[bad' is invalid.",
            ),
            (
                "new WebSocket('ftp://a/')",
                "SyntaxError: ~The URL's scheme must be either 'http', 'https', 'ws', or 'wss'. 'ftp' is not allowed.",
            ),
            (
                "new WebSocket('/#x')",
                "SyntaxError: ~The URL contains a fragment identifier ('x'). Fragment identifiers are not allowed in WebSocket URLs.",
            ),
            (
                "new WebSocket('/', ['a', 'a'])",
                "SyntaxError: ~The subprotocol 'a' is duplicated.",
            ),
            (
                "new WebSocket('/', 'a b')",
                "SyntaxError: ~The subprotocol 'a b' is invalid.",
            ),
            (
                "WebSocket('/')",
                "TypeError: ~Please use the 'new' operator, this DOM object constructor cannot be called as a function.",
            ),
            (
                "ws.send('x')",
                "InvalidStateError: Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.",
            ),
            (
                "ws.close(1001)",
                "InvalidAccessError: Failed to execute 'close' on 'WebSocket': The close code must be either 1000, or between 3000 and 4999. 1001 is neither.",
            ),
            (
                "ws.close(undefined, 'x')",
                "InvalidAccessError: Failed to execute 'close' on 'WebSocket': The close code must be either 1000, or between 3000 and 4999. 0 is neither.",
            ),
            (
                "ws.close(1000, 'x'.repeat(124))",
                "SyntaxError: Failed to execute 'close' on 'WebSocket': The close reason must not be greater than 123 UTF-8 bytes.",
            ),
            (
                "new EventSource('http://[bad')",
                "SyntaxError: Failed to construct 'EventSource': Cannot open an EventSource to 'http://[bad'. The URL is invalid.",
            ),
            (
                "{ const c = new BroadcastChannel('a'); c.close(); c.close(); c.postMessage(() => 1); }",
                "InvalidStateError: Failed to execute 'postMessage' on 'BroadcastChannel': Channel is closed",
            ),
            (
                "new BroadcastChannel('a').postMessage(() => 1)",
                "DataCloneError: Failed to execute 'postMessage' on 'BroadcastChannel': () => 1 could not be cloned.",
            ),
            ("new BroadcastChannel(null).name", "null"),
        ] {
            let body = if call.starts_with('{') {
                call.to_owned()
            } else {
                format!("{{ return {call} }}")
            };
            assert_eq!(
                evaluate_json(&mut page, &format!("E(() => {body})")),
                json!(expected.replace('~', construct)),
                "{call}"
            );
        }
    });
}

#[test]
fn a_worker_has_the_same_interfaces() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        let source = format!(
            "var ws = new WebSocket('ws://{host}/echo'); ws.binaryType = 'arraybuffer'; \
             ws.onopen = () => {{ ws.send('a'); ws.send(new Uint8Array(3)); }}; \
             ws.onmessage = (e) => postMessage(typeof e.data === 'string' ? e.data : e.data.byteLength); \
             ws.onclose = (e) => postMessage([e.code]); \
             onmessage = () => {{ ws.close(); \
               var es = new EventSource('http://{host}/events'); es.addEventListener('add', (e) => {{ postMessage(e.data); es.close(); }}); }};",
            host = server.host()
        );
        run(
            &mut page,
            &format!(
                "var log = []; var w = new Worker(URL.createObjectURL(new Blob([{}]))); w.onmessage = (e) => log.push(e.data)",
                json!(source)
            ),
        );
        until(&mut page, "log.length === 2");
        run(&mut page, "w.postMessage(0)");
        until(&mut page, "log.length === 4");
        run(
            &mut page,
            "log.sort((a, b) => String(a).localeCompare(String(b)))",
        );
        assert_eq!(log(&mut page), json!([[1005], 3, "a", "two\nlines"]));
        // `terminate()` ends the connection.
        run(
            &mut page,
            &format!(
                "log = []; w = new Worker(URL.createObjectURL(new Blob([\"var ws = new WebSocket('ws://{}/silent'); ws.onopen = () => postMessage(1)\"]))); w.onmessage = (e) => log.push(e.data)",
                server.host()
            ),
        );
        until(&mut page, "log.length === 1");
        run(&mut page, "w.terminate()");
        wait_for("the close of the worker", || {
            server.count("closed 1001") == 1
        });
    });
}

#[test]
fn sockets_end_with_their_document_and_with_the_collector() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(&mut page, NOTE);
        // A frame that goes: no event, and the state is CLOSED.
        run(
            &mut page,
            "var f = document.body.appendChild(document.createElement('iframe')); \
             var ws = note(new f.contentWindow.WebSocket('/silent'))",
        );
        until(&mut page, "ws.readyState === 1");
        run(&mut page, "log = []; f.remove()");
        wait_for("the close of the frame", || {
            server.count("closed 1001") == 1
        });
        until(&mut page, "ws.readyState === 3");
        assert_eq!(log(&mut page), json!([]));
        // Without a listener nothing keeps the socket; with one it stays.
        run(
            &mut page,
            "log = []; (() => { const a = new WebSocket('/silent'); a.onopen = () => { a.onopen = null; log.push(1); }; \
             const b = new WebSocket('/silent'); b.onopen = () => log.push(1); b.onmessage = () => {}; })()",
        );
        until(&mut page, "log.length === 2");
        page.collect_all_runtimes();
        wait_for("the close of a collected socket", || {
            server.count("closed") == 2
        });
        assert_eq!(server.count("closed 1001"), 1);
        // A navigation, then the drop of the page.
        page.navigate(server.url("/frame.html"));
        finish_loading(&mut page, PATIENCE);
        wait_for("the close at the navigation", || {
            server.count("closed 1001") == 2
        });
        run(&mut page, "var ws = new WebSocket('/silent')");
        until(&mut page, "ws.readyState === 1");
        drop(page);
        wait_for("the close of the page", || server.count("closed 1001") == 3);
    });
}

#[test]
fn a_page_that_does_not_read_holds_the_server_back() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(
            &mut page,
            "var bytes = 0; var ws = new WebSocket('/flood'); ws.binaryType = 'arraybuffer'; ws.onmessage = (e) => bytes += e.data.byteLength",
        );
        until(&mut page, "bytes > 0");
        // The page does nothing: the queue fills to 4 MiB, then the buffers of the sockets.
        let mut last = server.flooded();
        let mut same = 0;
        while same < 20 {
            std::thread::sleep(Duration::from_millis(20));
            let now = server.flooded();
            same = if now == last { same + 1 } else { 0 };
            last = now;
            assert!(now < 64 << 20, "the server sent {now} bytes");
        }
        until(&mut page, "bytes > 32 * 1024 * 1024");
        // The page keeps its turns for other tasks.
        run(
            &mut page,
            "var timer = false; setTimeout(() => timer = true, 0)",
        );
        until(&mut page, "timer");
    });
}

#[test]
fn a_replay_gets_a_failed_connection_at_once() {
    on_page_thread(|| {
        let html = format!(
            "<!DOCTYPE html><script>{NOTE}; note(new WebSocket('/live')); log.push('sync'); setTimeout(() => log.push('timer'), 0); \
             var es = new EventSource('/recorded'); es.onopen = () => log.push('es open'); \
             es.onmessage = (e) => log.push(e.data); es.onerror = () => {{ log.push('es error', es.readyState); es.close(); }}; \
             var w = new Worker(URL.createObjectURL(new Blob([`try {{ var ws = new WebSocket('ws://a.test/'); \
             ws.onerror = () => postMessage('error'); ws.onclose = (e) => postMessage(e.code) }} catch (e) {{ postMessage(e.message) }}`]))); \
             var worker = []; w.onmessage = (e) => worker.push(e.data);</script>"
        );
        let run = || {
            let (mut page, site) = open_site(&html, |request| {
                (request.url.path() == "/recorded").then(|| {
                    let mut response =
                        common::html_response(request, 200, b"data: a\n\ndata: b\n\n".to_vec());
                    response.headers = [("content-type", "text/event-stream")]
                        .into_iter()
                        .collect();
                    response
                })
            });
            page.run_event_loop(Duration::from_secs(10), PATIENCE);
            assert!(page.wait_until_idle(Duration::from_millis(100), PATIENCE));
            let requests = site.requests.lock().unwrap().clone();
            assert!(
                !requests.iter().any(|url| url.contains("live")),
                "{requests:?}"
            );
            (log(&mut page), evaluate_json(&mut page, "worker"))
        };
        let first = run();
        let list = first.0.as_array().unwrap().clone();
        assert_eq!(list[0], json!("sync"));
        let failed = list.iter().position(|e| e[0] == json!("error")).unwrap();
        assert_eq!(
            list[failed + 1],
            json!(["close", 3, 1006, "", false, "CloseEvent"])
        );
        let events: Vec<&Json> = list
            .iter()
            .skip_while(|e| **e != json!("es open"))
            .collect();
        assert_eq!(json!(events[..3]), json!(["es open", "a", "b"]), "{list:?}");
        assert_eq!(json!(list[list.len() - 2..]), json!(["es error", 0]));
        assert_eq!(first.1, json!(["error", 1006]));
        for _ in 0..3 {
            assert_eq!(run(), first);
        }
    });
}

#[test]
fn an_open_connection_does_not_stop_the_virtual_clock() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = page_at(&server, ClockMode::Virtual, None);
        run(&mut page, NOTE);
        run(
            &mut page,
            "var ws = note(new WebSocket('/hello')); var es = new EventSource('/events'); \
             es.onopen = () => log.push('es'); es.addEventListener('add', () => es.close())",
        );
        // The clock stands while the connections open, and goes on after that.
        page.run_event_loop(Duration::from_millis(50), PATIENCE);
        assert!(page.wait_until_idle(Duration::from_millis(50), PATIENCE));
        assert_eq!(evaluate_json(&mut page, "ws.readyState"), json!(1));
        assert_eq!(evaluate_json(&mut page, "log.includes('es')"), json!(true));
        // An hour of page time passes with the open socket.
        let started = Instant::now();
        run(
            &mut page,
            "var hour = false; setTimeout(() => hour = true, 3600000)",
        );
        page.run_event_loop(Duration::from_secs(3601), PATIENCE);
        assert_eq!(evaluate_json(&mut page, "hour"), json!(true));
        assert!(started.elapsed() < Duration::from_secs(20));
        // The message still comes.
        until(&mut page, "log.some((e) => e[1] === 'hello')");
    });
}

// ----- EventSource -----

#[test]
fn an_event_source_reads_and_connects_again() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(
            &mut page,
            "var log = []; var es = new EventSource('/events#f'); \
             log.push([es.url.split('/').pop(), es.readyState, es.withCredentials]); \
             es.onopen = (e) => log.push(['open', es.readyState, e.constructor.name]); \
             es.onerror = () => log.push(['error', es.readyState]); \
             es.onmessage = (e) => log.push([e.type, e.data, e.lastEventId, e.origin === location.origin, e.constructor.name]); \
             es.addEventListener('add', (e) => log.push([e.type, e.data, e.lastEventId]))",
        );
        until(&mut page, "log.length === 7");
        assert_eq!(
            log(&mut page),
            json!([
                ["events#f", 0, false],
                ["open", 1, "Event"],
                ["message", "one", "7", true, "MessageEvent"],
                ["add", "two\nlines", "7"],
                ["error", 0],
                ["open", 1, "Event"],
                ["message", "again", "7", true, "MessageEvent"],
            ])
        );
        assert_eq!(server.count("/events origin=- cookie=page=1 id=-"), 1);
        assert_eq!(server.count("/events origin=- cookie=page=1 id=7"), 1);
        run(&mut page, "es.close(); log = [es.readyState]");
        // An open stream with a listener stays, one that failed or closed does not come back.
        common::pump_for(&mut page, Duration::from_millis(300));
        assert_eq!(log(&mut page), json!([2]));
        assert_eq!(server.count("/events"), 2);
    });
}

#[test]
fn an_event_source_that_fails_stays_closed() {
    on_page_thread(|| {
        let (server, other) = (Server::start(), Server::start());
        let mut page = load(&server);
        run(
            &mut page,
            "var log = []; function source(name, url, init) { const es = new EventSource(url, init); \
             es.onopen = () => log.push(name + ' open'); es.onmessage = (e) => { log.push(name + ' ' + e.data); es.close(); }; \
             es.onerror = () => log.push(name + ' error ' + es.readyState); }",
        );
        run(
            &mut page,
            &format!(
                "source('404', '/none'); source('type', '/not-events'); source('scheme', 'ftp://a/'); \
                 source('cors', 'http://{0}/no-cors'); source('plain', 'http://{0}/shared-events'); \
                 source('credentials', 'http://{0}/shared-events', {{withCredentials: true}})",
                other.host()
            ),
        );
        until(&mut page, "log.length === 8");
        run(&mut page, "log.sort()");
        assert_eq!(
            log(&mut page),
            json!([
                "404 error 2",
                "cors error 2",
                "credentials one",
                "credentials open",
                "plain one",
                "plain open",
                "scheme error 2",
                "type error 2"
            ])
        );
        let origin = format!("http://{}", server.host());
        // The jar has one entry per host, whatever the port is.
        assert_eq!(
            other.count(&format!("/shared-events origin={origin} cookie=page=1")),
            1,
            "{:?}",
            other.log()
        );
        assert_eq!(
            other.count(&format!("/shared-events origin={origin} cookie=-")),
            1
        );
        assert_eq!(other.count("/no-cors"), 1);
    });
}

// ----- BroadcastChannel -----

#[test]
fn a_channel_reaches_the_documents_and_workers_of_the_page() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(
            &mut page,
            "var log = []; var f = document.body.appendChild(document.createElement('iframe')); f.src = '/frame.html'; \
             var hear = (name, channel) => { channel.onmessage = (e) => log.push([name, e.data.a ?? e.data, e.origin === location.origin, e.source, e.ports.length, e.target === channel]); return channel; }",
        );
        until(
            &mut page,
            "f.contentDocument?.readyState === 'complete' && f.contentWindow.location.pathname === '/frame.html'",
        );
        run(
            &mut page,
            "var a = hear('a', new BroadcastChannel('x')), b = hear('b', new BroadcastChannel('x')), c = hear('c', new f.contentWindow.BroadcastChannel('x')), \
             d = hear('d', new BroadcastChannel('y')); \
             a.postMessage({a: 1}); var late = hear('late', new BroadcastChannel('x')); b.close(); c.postMessage('back'); log.push('sync')",
        );
        until(&mut page, "log.length === 4");
        let entry = |name: &str, data: Json| json!([name, data, true, null, 0, true]);
        assert_eq!(
            log(&mut page),
            json!([
                "sync",
                entry("c", json!(1)),
                entry("a", json!("back")),
                entry("late", json!("back")),
            ])
        );
        // A worker, in both directions; a frame that goes; a sandbox is alone.
        run(
            &mut page,
            "log = []; late.close(); c = null; f.remove(); \
             var g = document.body.appendChild(document.createElement('iframe')); g.sandbox = 'allow-scripts'; \
             g.srcdoc = `<script>const c = new BroadcastChannel('x'); c.onmessage = () => c.postMessage('sandbox'); c.postMessage('sandbox')</scr` + `ipt>`; \
             var w = new Worker(URL.createObjectURL(new Blob([`const c = new BroadcastChannel('x'); c.onmessage = (e) => c.postMessage('worker ' + e.data + e.origin); c.postMessage('ready')`])))",
        );
        until(&mut page, "log.length === 1");
        run(&mut page, "a.postMessage('q')");
        until(&mut page, "log.length === 2");
        common::pump_for(&mut page, Duration::from_millis(200));
        let origin = format!("worker qhttp://{}", server.host());
        assert_eq!(
            log(&mut page),
            json!([entry("a", json!("ready")), entry("a", json!(origin))])
        );
    });
}

#[test]
fn a_channel_reaches_the_other_tabs_of_a_group() {
    on_page_thread(|| {
        let server = Server::start();
        let group = BroadcastGroup::default();
        let mut one = page_at(&server, ClockMode::Real, Some(&group));
        let mut two = page_at(&server, ClockMode::Real, Some(&group));
        let mut alone = load(&server);
        let hear = "var log = []; var c = new BroadcastChannel('x'); c.onmessage = (e) => log.push(e.data)";
        for page in [&mut one, &mut two, &mut alone] {
            run(page, hear);
        }
        run(
            &mut two,
            "new Worker(URL.createObjectURL(new Blob([`const c = new BroadcastChannel('x'); c.onmessage = (e) => c.postMessage('worker')`])))",
        );
        // The worker starts at some time.
        run(&mut one, "setInterval(() => c.postMessage('hello'), 20)");
        until_all(&mut [&mut two, &mut one], "log.includes('hello')");
        until_all(&mut [&mut one, &mut two], "log.includes('worker')");
        common::pump_for(&mut alone, Duration::from_millis(50));
        assert_eq!(log(&mut alone), json!([]));
        // The next document of a tab is in the group too; the last one is not.
        two.navigate(server.url("/frame.html"));
        finish_loading(&mut two, PATIENCE);
        run(&mut two, hear);
        until_all(&mut [&mut two, &mut one], "log.includes('hello')");
        drop(two);
        run(&mut one, "c.postMessage('nobody')");
    });
}

#[test]
fn a_window_without_a_document_gets_nothing() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(
            &mut page,
            "var log = []; var f = document.body.appendChild(document.createElement('iframe')); var W = f.contentWindow; \
             var {WebSocket: S, EventSource: E, BroadcastChannel: B} = W; f.remove(); \
             var s = new S('ws://' + location.host + '/hello'), e = new E(location.origin + '/events'), b = new B('x'); \
             var c = new BroadcastChannel('x'); \
             for (const o of [s, e, b, c]) for (const t of ['open', 'error', 'message', 'close']) o.addEventListener(t, () => log.push(t)); \
             b.postMessage(1); c.postMessage(1); b.close(); e.close(); s.close()",
        );
        common::pump_for(&mut page, Duration::from_millis(200));
        assert_eq!(log(&mut page), json!([]));
        assert_eq!(server.log().len(), 1, "{:?}", server.log());
    });
}

/// Loops of a hostile page: the limits hold, and the page goes on.
#[test]
fn many_connections_stop_at_the_limits() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        run(
            &mut page,
            "var log = []; var ended = 0, opened = 0; var all = Array.from({length: 1000}, () => { const s = new WebSocket('/silent'); \
             s.onopen = () => opened++; s.onclose = () => ended++; return s; })",
        );
        until(&mut page, "opened + ended === 1000");
        assert_eq!(evaluate_json(&mut page, "opened"), json!(64));
        run(&mut page, "all.forEach((s) => s.close())");
        until(&mut page, "ended === 1000");
        // A place is free again.
        run(&mut page, "var s = new WebSocket('/silent')");
        until(&mut page, "s.readyState === 1");
        // A message of 1 MiB until the queue is full: the connection ends.
        run(
            &mut page,
            "var late = 'x'.repeat(1 << 20), sent = 0; s.onclose = (e) => log.push(e.code); s.onerror = () => log.push('error'); \
             while (s.readyState === 1 && sent < 2000) { s.send(late); sent++; }",
        );
        until(&mut page, "log.length === 2");
        assert_eq!(log(&mut page), json!(["error", 1006]));
        run(
            &mut page,
            "log = []; for (let i = 0; i < 1000; i++) new EventSource('/none').onerror = () => log.push(1)",
        );
        until(&mut page, "log.length === 1000");
    });
}

/// A fetcher with a page at every `https:` URL and no network.
struct SecureSite;

impl swb_net::Fetcher for SecureSite {
    fn fetch(&self, request: &swb_net::Request) -> Result<swb_net::Response, swb_net::NetError> {
        Ok(common::html_response(request, 200, b"<p>page</p>".to_vec()))
    }
}

#[test]
fn a_secure_page_opens_no_insecure_socket() {
    on_page_thread(|| {
        let mut page = new_page(Arc::new(SecureSite), 2, Size::new(400.0, 300.0));
        page.set_javascript(true);
        page.navigate(swb_engine::Url::parse("https://a.test/page.html").unwrap());
        finish_loading(&mut page, PATIENCE);
        let refused = "SecurityError: Failed to construct 'WebSocket': An insecure WebSocket connection may not be initiated from a page loaded over HTTPS.";
        let make = "const make = (url, ...p) => { try { return new WebSocket(url, ...p).url; } catch (e) { return e.name + ': ' + e.message; } };";
        let urls = "[make('ws://b.test/'), make('http://b.test/'), make('ws://127.0.0.1:1/'), make('ws://x.localhost:1/'), make('wss://b.test/')]";
        let expected = json!([
            refused,
            refused,
            "ws://127.0.0.1:1/",
            "ws://x.localhost:1/",
            "wss://b.test/"
        ]);
        run(&mut page, make);
        assert_eq!(evaluate_json(&mut page, urls), expected);
        // The relative URL of a secure page; the subprotocol is checked first.
        assert_eq!(
            evaluate_json(&mut page, "[make('/x'), make('ws://b.test/', 'a b')]"),
            json!([
                "wss://a.test/x",
                "SyntaxError: Failed to construct 'WebSocket': The subprotocol 'a b' is invalid."
            ])
        );
        run(
            &mut page,
            &format!(
                "var log; new Worker(URL.createObjectURL(new Blob([{}]))).onmessage = (e) => log = e.data",
                json!(format!("{make} postMessage({urls})"))
            ),
        );
        until(&mut page, "log !== undefined");
        assert_eq!(log(&mut page), expected);
    });
}
