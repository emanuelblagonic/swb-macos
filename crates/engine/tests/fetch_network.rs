//! The bodies of `fetch()` that arrive in parts (M22 step 6, ADR 0058 section 5), in real
//! time against a local server that sends in steps, stalls, breaks the connection and sends
//! for ever (`swb_net::test_server`). The tests wait for states (the server's counters, the
//! answers of the page), never for a fixed time.
//!
//! The values of Chromium 148 that the tests check are those of
//! `tools/probes/fetch-bodies.json` (three equal runs).

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{Evaluation, JsonForm, Page, Size};
use swb_net::NetworkFetcher;
use swb_net::test_server::{Body, Route, TestServer, pattern};

mod common;
use common::{finish_loading, new_page, on_page_thread};

/// The page of each test.
const PAGE: &str = "<!DOCTYPE html><p>fetch</p>";

/// A server with the page at `/page.html` and `routes`.
fn server(routes: Vec<(&str, Route)>) -> TestServer {
    let mut page = Route::bytes(PAGE.as_bytes().to_vec()).without_ranges();
    "text/html".clone_into(&mut page.content_type);
    let mut all = vec![("/page.html", page)];
    all.extend(routes);
    TestServer::start(all)
}

/// A page in real time that has loaded `/page.html` of `server`.
fn load(server: &TestServer) -> Page {
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.navigate(server.url("/page.html"));
    finish_loading(&mut page, Duration::from_secs(30));
    page
}

/// The JSON answer of `source`, a promise; an error is `error: ...`.
fn answer(page: &mut Page, source: &str) -> String {
    answer_within(page, source, Duration::from_secs(60))
}

/// [`answer`] with a time limit of `limit`.
fn answer_within(page: &mut Page, source: &str, limit: Duration) -> String {
    match page.evaluate_with_timeout(source, JsonForm::Strict, limit) {
        Some(Evaluation::Value(text)) => text,
        Some(Evaluation::Error(text)) => format!("error: {text}"),
        None => "no runtime".to_owned(),
    }
}

/// Waits until `done` holds, at most 60 s (a state of another thread).
fn wait_for(what: &str, done: impl FnMut() -> bool) {
    common::wait_for(&format!("no {what}"), Duration::from_secs(60), done);
}

/// The helpers of the scripts: `E(e)` is the name and message of an error; `readAll(reader)`
/// reads to the end and gives the sizes of the chunks, then `done` or the error.
const HELPERS: &str = "window.E = (e) => e.name + ': ' + e.message; \
    window.readAll = async (reader) => { const log = []; for (;;) { let x; try { x = await reader.read(); } \
    catch (e) { log.push(E(e)); return log; } if (x.done) { log.push('done'); return log; } log.push(x.value.length); } }; 1";

#[test]
fn the_first_part_is_read_before_the_end() {
    on_page_thread(|| {
        let stalls = || Route::bytes(pattern(256 << 10)).stalling_after(64 << 10);
        let server = server(vec![("/stall", stalls()), ("/stall-worker", stalls())]);
        let mut page = load(&server);
        // The server sends 64 KiB of 256 KiB and stalls: the page gets them.
        let first = answer(
            &mut page,
            "(async () => { const r = await fetch('/stall'); const reader = r.body.getReader(); let n = 0; \
             while (n < 65536) n += (await reader.read()).value.length; return [r.status, n]; })()",
        );
        assert_eq!(first, "[200,65536]");
        // The same in a dedicated worker.
        let worker = answer(
            &mut page,
            "new Promise((resolve) => { const source = `(async () => { const r = await fetch('${location.origin}/stall-worker'); \
             const reader = r.body.getReader(); let n = 0; while (n < 65536) n += (await reader.read()).value.length; postMessage(n); })()`; \
             const w = new Worker(URL.createObjectURL(new Blob([source]))); w.onmessage = (e) => resolve(e.data); })",
        );
        assert_eq!(worker, "65536");
    });
}

#[test]
fn a_cancel_and_an_abort_stop_the_download() {
    on_page_thread(|| {
        let endless = || Route::new(Body::Endless).paced(Duration::from_millis(2));
        let server = server(vec![
            ("/cancel", endless()),
            ("/abort-unread", endless()),
            ("/abort-reading", endless()),
            ("/dropped", endless()),
        ]);
        let mut page = load(&server);
        answer(&mut page, HELPERS);
        let open = |server: &TestServer| server.live_connections();
        // `cancel()` of the stream after a read.
        let cancelled = answer(
            &mut page,
            "(async () => { const r = await fetch('/cancel'); const reader = r.body.getReader(); \
             await reader.read(); await reader.cancel('enough'); return [r.bodyUsed, await reader.closed.then(() => 'closed')]; })()",
        );
        assert_eq!(cancelled, r#"[true,"closed"]"#);
        wait_for("close after the cancel", || open(&server) == 0);
        // An abort of a body that nobody reads (collect mode).
        let unread = answer(
            &mut page,
            "(async () => { const c = new AbortController(); window.unread = await fetch('/abort-unread', {signal: c.signal}); \
             c.abort(); try { await unread.text(); } catch (e) { return E(e); } })()",
        );
        assert_eq!(unread, r#""AbortError: The user aborted a request.""#);
        wait_for("close after the abort", || open(&server) == 0);
        // An abort while the stream is read: Chromium's error of the stream.
        let reading = answer(
            &mut page,
            "(async () => { const c = new AbortController(); window.reading = await fetch('/abort-reading', {signal: c.signal}); \
             const reader = reading.body.getReader(); await reader.read(); c.abort(new Error('mine')); \
             const log = await readAll(reader); return [log[log.length - 1], await reader.closed.catch(E)]; })()",
        );
        assert_eq!(
            reading,
            r#"["AbortError: BodyStreamBuffer was aborted","AbortError: BodyStreamBuffer was aborted"]"#
        );
        wait_for("close after the abort of a read", || open(&server) == 0);
        // A response that the page dropped is cancelled at the next collection.
        answer(
            &mut page,
            "(async () => { await fetch('/dropped'); return 1; })()",
        );
        wait_for("the download of /dropped", || open(&server) == 1);
        page.collect_all_runtimes();
        wait_for("close after the collection", || open(&server) == 0);
    });
}

#[test]
fn a_lost_connection_fails_the_body() {
    on_page_thread(|| {
        let cut = || Route::bytes(pattern(200 << 10)).closing_after(100 << 10, 1);
        let server = server(vec![("/cut-read", cut()), ("/cut-text", cut())]);
        let mut page = load(&server);
        answer(&mut page, HELPERS);
        // Chromium 148: the stream errors with `TypeError: network error`; `text()`
        // rejects with `TypeError: Failed to fetch` (case `broken-body`).
        let read = answer(
            &mut page,
            "(async () => { const r = await fetch('/cut-read'); const log = await readAll(r.body.getReader()); \
             const total = log.slice(0, -1).reduce((a, b) => a + b, 0); return [r.status, total, log[log.length - 1]]; })()",
        );
        assert_eq!(read, r#"[200,102400,"TypeError: network error"]"#);
        let text = answer(
            &mut page,
            "(async () => { const r = await fetch('/cut-text'); try { await r.text(); return 'read'; } catch (e) { return [E(e), r.bodyUsed]; } })()",
        );
        assert_eq!(text, r#"["TypeError: Failed to fetch",true]"#);
    });
}

/// The body bytes that the server sent, once they stop growing (sampled until ten looks
/// 20 ms apart see the same number).
fn settled_bytes(server: &TestServer) -> u64 {
    let mut last = server.bytes_sent();
    let mut same = 0;
    let deadline = Instant::now() + Duration::from_secs(60);
    while same < 10 {
        assert!(Instant::now() < deadline, "the server never stopped");
        std::thread::sleep(Duration::from_millis(20));
        let now = server.bytes_sent();
        if now == last {
            same += 1;
        } else {
            same = 0;
            last = now;
        }
    }
    last
}

#[test]
fn a_page_that_does_not_read_holds_the_sender_back() {
    on_page_thread(|| {
        let server = server(vec![("/endless", Route::new(Body::Endless))]);
        let mut page = load(&server);
        let read = answer(
            &mut page,
            "(async () => { const r = await fetch('/endless'); window.reader = r.body.getReader(); \
             return (await reader.read()).value.length > 0; })()",
        );
        assert_eq!(read, "true");
        // The thread waits above 1 MiB; the socket buffers hold some more. An endless body
        // without back pressure would fill the budget of 256 MiB.
        let held = settled_bytes(&server);
        assert!(held < 32 << 20, "the server sent {held} bytes");
        // Reads let it go on.
        let read = answer(
            &mut page,
            "(async () => { let n = 0; while (n < 64 << 20) n += (await reader.read()).value.length; return n >= 64 << 20; })()",
        );
        assert_eq!(read, "true");
        wait_for("more bytes after reads", || server.bytes_sent() > held);
        answer(&mut page, "reader.cancel()");
        wait_for("the close", || server.live_connections() == 0);
    });
}

#[test]
fn bodies_past_the_limits_do_not_hold_the_places() {
    on_page_thread(|| {
        let server = server(vec![
            ("/endless", Route::new(Body::Endless)),
            ("/small", Route::bytes(b"small".to_vec())),
        ]);
        let mut page = load(&server);
        // 40 endless bodies in stream mode, read once each: 32 threads wait for the page, the
        // other 8 stay in collect mode and fail at the budget. A small fetch then answers.
        let answered = answer(
            &mut page,
            "(async () => { window.readers = []; for (let i = 0; i < 40; i++) { const r = await fetch('/endless?' + i); \
             const reader = r.body.getReader(); readers.push(reader); await reader.read(); } \
             return await (await fetch('/small')).text(); })()",
        );
        assert_eq!(answered, r#""small""#);
        answer(
            &mut page,
            "Promise.all(readers.map((r) => r.cancel())).then(() => 1)",
        );
        drop(page);
        wait_for("the close of all connections", || {
            server.live_connections() == 0
        });
    });
}

#[test]
fn an_endless_body_read_by_text_stops_at_the_budget() {
    on_page_thread(|| {
        let server = server(vec![("/endless", Route::new(Body::Endless))]);
        let mut page = load(&server);
        let text = answer(
            &mut page,
            "(async () => { const r = await fetch('/endless'); try { await r.text(); return 'read'; } catch (e) { return e.name; } })()",
        );
        // The bytes move into the heap as they come; the budget or the heap limit stops them.
        assert!(
            text.contains("TypeError") || text.starts_with("error"),
            "{text}"
        );
        wait_for("the close", || server.live_connections() == 0);
    });
}

#[test]
fn a_full_budget_collects_the_bodies_that_no_script_reaches() {
    on_page_thread(|| {
        let server = server(vec![("/ten", Route::bytes(pattern(10 << 20)))]);
        let mut page = load(&server);
        // 30 bodies of 10 MiB that nobody reads and nothing keeps: their parts would fill the
        // budget of 256 MiB. A request or a part that does not fit collects, which cancels the
        // unreachable ones; one collection is enough (at most one a second).
        let last = answer(
            &mut page,
            "(async () => { for (let i = 0; i < 30; i++) await fetch('/ten?' + i); \
             return (await (await fetch('/ten?last')).arrayBuffer()).byteLength; })()",
        );
        assert_eq!(last, (10 << 20).to_string());
    });
}

#[test]
fn a_part_that_does_not_fit_asks_for_a_collection() {
    on_page_thread(|| {
        let server = server(vec![("/ten", Route::bytes(pattern(10 << 20)))]);
        let mut page = load(&server);
        // The 30 requests fit at once; their bodies do not. The thread whose part does not fit
        // asks the page for a collection, which cancels the bodies of the responses that no
        // script reaches; one is enough (at most one a second).
        let last = answer(
            &mut page,
            "(async () => { const all = []; for (let i = 0; i < 30; i++) all.push(fetch('/ten?' + i).then(() => 0)); \
             const last = fetch('/ten?last'); await Promise.all(all); \
             return (await (await last).arrayBuffer()).byteLength; })()",
        );
        assert_eq!(last, (10 << 20).to_string());
    });
}

/// A body that sends 16 bytes of 4096 and then waits until the server goes (a stream of
/// events, the normal use of a body's stream).
fn trickle() -> Route {
    Route::bytes(pattern(4096)).stalling_after(16)
}

/// Opens `n` streams of `/trickle` and reads their first chunk; their readers are in
/// `window.readers`.
fn open_trickles(page: &mut Page, n: usize, from: usize) -> String {
    answer(
        page,
        &format!(
            "(async () => {{ window.readers = []; for (let i = {from}; i < {from} + {n}; i++) {{ \
             const r = await fetch('/trickle?' + i); const reader = r.body.getReader(); readers.push(reader); \
             await reader.read(); }} return readers.length; }})()"
        ),
    )
}

/// M22 step 6 review (S1): a body leaves the pool of 8 at the page's first read of `body`,
/// also while its thread waits in a read for the next bytes, so 8 bodies that trickle do not
/// keep a 9th `fetch()` from its answer.
#[test]
fn trickling_streams_do_not_hold_the_places() {
    on_page_thread(|| {
        let server = server(vec![
            ("/trickle", trickle()),
            ("/ok", Route::bytes(b"ok".to_vec())),
        ]);
        let mut page = load(&server);
        assert_eq!(open_trickles(&mut page, 8, 0), "8");
        let ninth = answer_within(
            &mut page,
            "fetch('/ok').then((r) => r.text())",
            Duration::from_secs(10),
        );
        assert_eq!(ninth, r#""ok""#);
    });
}

/// M22 step 6 review (S1): a cancelled stream whose thread waits in a read gives back its
/// place among the 32 streaming bodies at once, so 32 such streams do not pin the next ones
/// to collect mode (where 8 of them would hold the pool's places).
#[test]
fn cancelled_trickling_streams_give_back_their_places() {
    on_page_thread(|| {
        let server = server(vec![
            ("/trickle", trickle()),
            ("/ok", Route::bytes(b"ok".to_vec())),
        ]);
        let mut page = load(&server);
        assert_eq!(open_trickles(&mut page, 32, 0), "32");
        let cancelled = answer(
            &mut page,
            "Promise.all(readers.map((r) => r.cancel())).then(() => readers.length)",
        );
        assert_eq!(cancelled, "32");
        assert_eq!(open_trickles(&mut page, 8, 32), "8");
        let ninth = answer_within(
            &mut page,
            "fetch('/ok').then((r) => r.text())",
            Duration::from_secs(10),
        );
        assert_eq!(ninth, r#""ok""#);
    });
}

/// The heap of the page's runtime after a collection.
fn heap_after_collection(page: &mut Page) -> usize {
    page.collect_all_runtimes();
    page.script_heap_size().unwrap()
}

/// M22 step 6 review (S2): one `AbortController` for 3,000 `fetch()` calls keeps none of
/// their responses alive, whether the page read their bodies or dropped them unread.
#[test]
fn a_shared_signal_keeps_no_response_alive() {
    on_page_thread(|| {
        let server = server(vec![("/ok", Route::bytes(vec![b'x'; 2000]))]);
        let mut page = load(&server);
        // Without the resource timing buffer: its 250 entries are in the heap too.
        answer(
            &mut page,
            "performance.setResourceTimingBufferSize(0); window.ac = new AbortController(); 1",
        );
        let before = heap_after_collection(&mut page);
        let read = answer(
            &mut page,
            "(async () => { for (let i = 0; i < 3000; i++) await (await fetch('/ok?' + i, {signal: ac.signal})).text(); \
             return 1; })()",
        );
        assert_eq!(read, "1");
        let after_read = heap_after_collection(&mut page);
        let dropped = answer(
            &mut page,
            "(async () => { for (let i = 0; i < 3000; i++) await fetch('/ok?d' + i, {signal: ac.signal}); return 1; })()",
        );
        assert_eq!(dropped, "1");
        let after_dropped = heap_after_collection(&mut page);
        // A response costs about 1.5 KB of heap: 3,000 of them would be 4.5 MB.
        assert!(
            after_read < before + (256 << 10) && after_dropped < before + (512 << 10),
            "heap {before}, after the reads {after_read}, after the dropped ones {after_dropped}"
        );
    });
}

/// M22 step 6 review (S2): with many bodies on one signal and a collection between, an abort
/// still errors a body that the page holds and has not read, the stream of another, and a
/// stream whose response the page dropped.
#[test]
fn an_abort_still_errors_the_bodies_that_the_page_holds() {
    on_page_thread(|| {
        let server = server(vec![
            ("/ok", Route::bytes(b"ok".to_vec())),
            ("/stall", Route::bytes(pattern(4096)).stalling_after(16)),
        ]);
        let mut page = load(&server);
        answer(&mut page, HELPERS);
        let held = answer(
            &mut page,
            "(async () => { window.ac = new AbortController(); const signal = ac.signal; \
             window.unread = await fetch('/ok', {signal}); \
             window.stream = (await fetch('/stall?1', {signal})).body; \
             window.orphan = (await fetch('/stall?2', {signal})).body; \
             for (let i = 0; i < 200; i++) await (await fetch('/ok?' + i, {signal})).text(); \
             return 1; })()",
        );
        assert_eq!(held, "1");
        // The response of `orphan` goes; its stream stays.
        page.collect_all_runtimes();
        answer(
            &mut page,
            "(async () => { for (let i = 0; i < 200; i++) await (await fetch('/ok?b' + i, {signal: ac.signal})).text(); return 1; })()",
        );
        let aborted = answer(
            &mut page,
            "(async () => { ac.abort(); \
             const read = async (s) => { const reader = s.getReader(); try { await reader.read(); return 'read'; } \
             catch (e) { return E(e) + ' / ' + await reader.closed.catch(E); } }; \
             return [await unread.text().catch(E), await read(stream), await read(orphan)]; })()",
        );
        assert_eq!(
            aborted,
            "[\"AbortError: The user aborted a request.\",\
             \"AbortError: BodyStreamBuffer was aborted / AbortError: BodyStreamBuffer was aborted\",\
             \"AbortError: BodyStreamBuffer was aborted / AbortError: BodyStreamBuffer was aborted\"]"
        );
    });
}
