//! `WebSocket` in pages and workers (ADR 0072) on the real network path: in real time and in
//! virtual time against a server on 127.0.0.1, and in pages without a network. The probe
//! cases of `tools/probes/websocket.json` (values of Chromium 148, `swb-automation`'s
//! `websocket_probe.rs`) cover the protocol, the errors of the calls and the events; this file
//! covers what a probe cannot: the life of a socket (documents, the collector, workers), the
//! limits, a page that does not read, replays and virtual time.

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use swb_engine::{ClockMode, Page, PageClock, Size};
use swb_net::NetworkFetcher;

mod common;
#[path = "sockets/server.rs"]
mod server;
use common::{evaluate_json, finish_loading, new_page, on_page_thread, open_site};
use server::Server;

const PATIENCE: Duration = Duration::from_secs(60);

fn page_at(server: &Server, mode: ClockMode) -> Page {
    let fetcher = Arc::new(NetworkFetcher::new());
    let mut page = new_page(fetcher, 4, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(mode, None));
    page.navigate(server.url("/page.html"));
    finish_loading(&mut page, PATIENCE);
    page
}

fn load(server: &Server) -> Page {
    page_at(server, ClockMode::Real)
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
fn a_worker_has_the_same_interfaces() {
    on_page_thread(|| {
        let server = Server::start();
        let mut page = load(&server);
        let source = format!(
            "var ws = new WebSocket('ws://{host}/echo'); ws.binaryType = 'arraybuffer'; \
             ws.onopen = () => {{ ws.send('a'); ws.send(new Uint8Array(3)); }}; \
             ws.onmessage = (e) => postMessage(typeof e.data === 'string' ? e.data : e.data.byteLength); \
             ws.onclose = (e) => postMessage([e.code]); \
             onmessage = () => ws.close();",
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
        until(&mut page, "log.length === 3");
        run(
            &mut page,
            "log.sort((a, b) => String(a).localeCompare(String(b)))",
        );
        assert_eq!(log(&mut page), json!([[1005], 3, "a"]));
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
             var w = new Worker(URL.createObjectURL(new Blob([`try {{ var ws = new WebSocket('ws://a.test/'); \
             ws.onerror = () => postMessage('error'); ws.onclose = (e) => postMessage(e.code) }} catch (e) {{ postMessage(e.message) }}`]))); \
             var worker = []; w.onmessage = (e) => worker.push(e.data);</script>"
        );
        let run = || {
            let (mut page, site) = open_site(&html, |_| None);
            page.run_event_loop(Duration::from_secs(10), PATIENCE);
            assert!(page.wait_until_idle(Duration::from_millis(100), PATIENCE));
            let requests = site.requests.lock().unwrap().clone();
            assert!(
                !requests.iter().any(|url| url.contains("live")),
                "{requests:?}"
            );
            (log(&mut page), evaluate_json(&mut page, "worker"))
        };
        // The same order of events every time, whatever the speed of the machine: the script
        // first, then the events of the failed socket in tasks (also in the worker).
        let first = run();
        let list = first.0.as_array().unwrap().clone();
        assert_eq!(list[0], json!("sync"));
        let failed = list.iter().position(|e| e[0] == json!("error")).unwrap();
        assert_eq!(
            list[failed + 1],
            json!(["close", 3, 1006, "", false, "CloseEvent"])
        );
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
        let mut page = page_at(&server, ClockMode::Virtual);
        run(&mut page, NOTE);
        run(&mut page, "var ws = note(new WebSocket('/hello'))");
        // The clock stands while the connection opens, and goes on after that.
        page.run_event_loop(Duration::from_millis(50), PATIENCE);
        assert!(page.wait_until_idle(Duration::from_millis(50), PATIENCE));
        assert_eq!(evaluate_json(&mut page, "ws.readyState"), json!(1));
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
