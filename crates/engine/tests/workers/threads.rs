//! The life of the workers' threads: the start, the messages, the ends, the
//! collection of `Worker` objects, and the page's loop.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use swb_engine::{FontContext, JsonForm, Page, PageConfig, Size, Url, WorkerThreads};
use swb_net::{Fetcher, Headers, NetError, ReplayFetcher, Request, Response};

use super::super::{evaluate_json, open};
use crate::common::on_page_thread;

/// Long enough for a machine under any load: a test that waits so long has failed.
pub(crate) const LONG: Duration = Duration::from_secs(120);

/// The page of the tests.
pub(crate) const PAGE: &str = "http://a.test/page.html";

/// A site of scripts and pages; a path that starts with `/silent` gets no answer until
/// [`Site::release`].
#[derive(Default)]
pub(crate) struct Site {
    pub(crate) files: HashMap<&'static str, String>,
    pub(crate) requests: Mutex<Vec<Request>>,
    /// The silent requests that wait, the most at one time, and whether they may go.
    silent: Mutex<(usize, usize, bool)>,
    changed: Condvar,
}

impl Site {
    /// A site with a page that has nothing but `body`.
    pub(crate) fn new(body: &str) -> Site {
        let mut site = Site::default();
        site.files
            .insert("/page.html", format!("<!DOCTYPE html><body>{body}</body>"));
        site
    }

    pub(crate) fn with(mut self, path: &'static str, text: &str) -> Site {
        self.files.insert(path, text.to_owned());
        self
    }

    /// Waits until `n` silent requests wait.
    pub(crate) fn wait_for_silent(&self, n: usize) {
        let silent = self.silent.lock().unwrap();
        let (silent, timeout) = self
            .changed
            .wait_timeout_while(silent, LONG, |s| s.0 < n)
            .unwrap();
        assert!(!timeout.timed_out(), "{} requests wait", silent.0);
    }

    /// The most silent requests that waited at one time.
    pub(crate) fn most_silent(&self) -> usize {
        self.silent.lock().unwrap().1
    }

    /// The silent requests get their answers, also later ones.
    pub(crate) fn release(&self) {
        self.silent.lock().unwrap().2 = true;
        self.changed.notify_all();
    }
}

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.requests.lock().unwrap().push(request.clone());
        let path = request.url.path();
        if path.starts_with("/silent") {
            let mut silent = self.silent.lock().unwrap();
            silent.0 += 1;
            silent.1 = silent.1.max(silent.0);
            self.changed.notify_all();
            let mut silent = self.changed.wait_while(silent, |s| !s.2).unwrap();
            silent.0 -= 1;
        }
        let text = self.files.get(path).cloned();
        let kind = if path.contains(".html") {
            "text/html"
        } else {
            "text/javascript"
        };
        Ok(Response {
            url: request.url.clone(),
            status: if text.is_some() { 200 } else { 404 },
            headers: [("content-type", kind)].into_iter().collect::<Headers>(),
            body: text.unwrap_or_default().into_bytes(),
            redirected: false,
        })
    }
}

/// What the pages of the tests have: `mk` makes a worker of a source text, and `log` keeps
/// what it sends.
const SETUP: &str = "
    var log = [];
    var urls = [];
    var mk = (source, options) => {
        const url = URL.createObjectURL(new Blob([source]));
        urls.push(url);
        const w = new Worker(url, options);
        w.onmessage = (e) => log.push(e.data);
        w.onerror = (e) => { log.push(e.type + ' ' + (e.message ?? '(plain)')); e.preventDefault(); };
        return w;
    };
    0";

/// Runs `test` with a page of the site on a page thread.
pub(crate) fn with_page(site: Site, test: impl FnOnce(&mut Page, &Site) + Send + 'static) {
    on_page_thread(move || {
        let site = Arc::new(site);
        let mut page = open(Arc::clone(&site) as Arc<dyn Fetcher>, PAGE);
        evaluate_json(&mut page, SETUP);
        test(&mut page, &site);
    });
}

/// [`with_page`] with an empty page.
pub(crate) fn with_empty_page(test: impl FnOnce(&mut Page) + Send + 'static) {
    with_page(Site::new(""), |page, _| test(page));
}

/// Runs the page's loop until the value of `source` is true.
pub(crate) fn until(page: &mut Page, source: &str) {
    let end = Instant::now() + LONG;
    while evaluate_json(page, source) != json!(true) {
        assert!(
            Instant::now() < end,
            "{source}: {} {:?}",
            evaluate_json(page, "globalThis.log ?? null"),
            page.console_messages()
        );
        page.run_event_loop(Duration::from_millis(5), LONG);
    }
}

/// Waits until `test` holds.
pub(crate) fn wait_for(what: &str, mut test: impl FnMut() -> bool) {
    let end = Instant::now() + LONG;
    while !test() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Waits until no thread of the page's workers is left.
pub(crate) fn wait_for_no_thread(threads: &WorkerThreads) {
    wait_for("the threads of the workers do not end", || {
        threads.count() == 0
    });
    assert_eq!(threads.queued(), 0);
}

/// A worker in an endless loop does not stop the page, which gets what the worker posted in
/// the middle of its task. `terminate()` returns at once and ends the thread; nothing is in
/// the console.
#[test]
fn an_endless_worker_ends_with_terminate() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "var w = mk('let n = 0; for (;;) if (++n % 100000 === 0 && n < 1e6) postMessage(n)'); 0",
        );
        until(page, "log.length === 9");
        assert_eq!(page.worker_threads().count(), 1);
        assert!(!page.is_idle(Duration::ZERO));
        evaluate_json(
            page,
            "w.terminate(); w.terminate(); log = []; w.postMessage(1); 0",
        );
        wait_for_no_thread(&page.worker_threads());
        assert!(page.wait_until_idle(Duration::from_millis(1), LONG));
        assert_eq!(evaluate_json(page, "log"), json!([]));
        assert!(
            page.console_messages().is_empty(),
            "{:?}",
            page.console_messages()
        );
    });
}

/// The end does not depend on what the script does with it: a `catch`, a `finally`, an
/// endless chain of microtasks, listeners of `error`, nested timers.
#[test]
fn no_script_survives_terminate() {
    with_empty_page(|page| {
        let scripts = [
            "for (;;) { try { for (;;); } catch (e) {} finally { for (;;); } }",
            "const again = () => Promise.resolve().then(again); again(); postMessage('up');",
            "onerror = () => { for (;;); }; postMessage('up'); throw 1;",
            "onunhandledrejection = () => { for (;;) Promise.reject(1); }; Promise.reject(2);",
            "const f = () => { setTimeout(f); setTimeout(f); for (let i = 0; i < 1e5; i++); }; f();",
            "const c = new MessageChannel(); c.port1.onmessage = () => c.port2.postMessage(1); \
             c.port2.onmessage = () => c.port1.postMessage(1); c.port1.postMessage(1);",
            "const o = { get message() { for (;;); } }; for (;;) { try { throw o } catch {} reportError(o); }",
            "[1].sort.call({length: 4294967295});",
            "/(a*)*b/.test('a'.repeat(50000));",
            "for (;;) atob(btoa('x'.repeat(4194304)));",
        ];
        for script in scripts {
            let source = serde_json::to_string(script).unwrap();
            evaluate_json(page, &format!("var w = mk({source}); 0"));
            page.run_event_loop(Duration::from_millis(20), LONG);
            evaluate_json(page, "w.terminate()");
            let start = Instant::now();
            wait_for_no_thread(&page.worker_threads());
            eprintln!("{:?}: {script}", start.elapsed());
        }
    });
}

/// A task of a worker has no time limit: it runs for longer than the 5 s of a page.
#[test]
fn a_task_of_a_worker_has_no_time_limit() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "mk('const end = performance.now() + 5500; while (performance.now() < end); postMessage(\"done\")'); 0",
        );
        until(page, "log.length === 1");
        assert_eq!(evaluate_json(page, "log"), json!(["done"]));
        assert!(
            page.console_messages().is_empty(),
            "{:?}",
            page.console_messages()
        );
    });
}

/// The page goes while its workers run, wait, sleep, load a script and are in the queue: all
/// threads end, those of the queue never start, and the page's thread waits for none.
#[test]
fn no_thread_is_left_after_the_end_of_a_page() {
    on_page_thread(|| {
        let site = Arc::new(Site::new("").with("/silent.js", "postMessage('late')"));
        let mut page = open(Arc::clone(&site) as Arc<dyn Fetcher>, PAGE);
        evaluate_json(&mut page, SETUP);
        page.set_worker_limits(swb_engine::WorkerLimits {
            threads: 12,
            ..swb_engine::WorkerLimits::default()
        });
        evaluate_json(
            &mut page,
            "for (let i = 0; i < 3; i++) { \
               mk('postMessage(1); for (;;);'); \
               mk('postMessage(1); onmessage = () => {}'); \
               mk('postMessage(1); setInterval(() => {}, 1)'); \
               new Worker('silent.js'); } \
             for (let i = 0; i < 100; i++) mk('for (;;);'); 0",
        );
        until(&mut page, "log.length === 9");
        site.wait_for_silent(3);
        let threads = page.worker_threads();
        assert_eq!((threads.count(), threads.queued()), (12, 100));
        let start = Instant::now();
        drop(page);
        // Not a measurement of speed: a join would wait for the silent server for ever.
        assert!(start.elapsed() < LONG);
        assert_eq!(threads.queued(), 0);
        wait_for_no_thread(&threads);
        site.release();
    });
}

/// A navigation, a reload and the removal of a frame end the workers of their documents, and
/// no others.
#[test]
fn the_end_of_a_document_ends_its_workers() {
    let frame = "<script>new Worker(URL.createObjectURL(new Blob(['for (;;);'])));</script>";
    let site = Site::new("<iframe src=frame.html></iframe><iframe src=frame.html></iframe>")
        .with("/frame.html", frame)
        .with("/next.html", "<!DOCTYPE html><title>next</title>");
    with_page(site, |page, _| {
        let threads = page.worker_threads();
        assert_eq!(threads.count(), 2);
        evaluate_json(page, "mk('for (;;);'); 0");
        assert_eq!(threads.count(), 3);
        evaluate_json(page, "document.querySelector('iframe').remove()");
        wait_for("the worker of the frame", || threads.count() == 2);
        evaluate_json(
            page,
            "document.querySelector('iframe').src = 'about:blank'; 0",
        );
        until(page, "frames[0].location.href === 'about:blank'");
        wait_for("the worker of the frame that navigated", || {
            threads.count() == 1
        });
        page.navigate(Url::parse("http://a.test/next.html").unwrap());
        assert!(page.wait_until_loaded(LONG));
        assert_eq!(page.title(), "next");
        wait_for_no_thread(&threads);
    });
}

/// The end of the owner's runtime at the heap limit, and the stop of its scripts after three
/// time limits, end its workers.
#[test]
fn the_end_of_the_scripts_of_a_page_ends_its_workers() {
    with_empty_page(|page| {
        evaluate_json(page, "mk('for (;;);'); 0");
        let runtime = page.script_runtime_mut().unwrap();
        runtime.set_time_limit(Duration::from_millis(50));
        for _ in 0..3 {
            let _ = page.evaluate("for (;;);", JsonForm::Strict);
        }
        wait_for_no_thread(&page.worker_threads());
    });
    with_empty_page(|page| {
        evaluate_json(page, "mk('for (;;);'); 0");
        page.script_runtime_mut().unwrap().set_heap_limit(20 << 20);
        let _ = page.evaluate(
            "for (const keep = []; ;) keep.push(new Array(1000).fill(1.5))",
            JsonForm::Strict,
        );
        assert!(!page.has_script_runtime());
        wait_for_no_thread(&page.worker_threads());
    });
}

/// `close()`: the running task goes to its end and its messages arrive, then the thread
/// ends, also if messages wait and timers are due.
#[test]
fn close_ends_the_thread_after_the_task() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "var w = mk('onmessage = (e) => { setTimeout(() => postMessage(\"timer\")); close(); \
               postMessage(e.data); Promise.resolve().then(() => postMessage(\"microtask\")); }; \
               postMessage(\"up\")'); \
             w.postMessage('first'); w.postMessage('second'); 0",
        );
        until(page, "log.length === 3");
        wait_for_no_thread(&page.worker_threads());
        assert!(page.wait_until_idle(Duration::from_millis(1), LONG));
        assert_eq!(
            evaluate_json(page, "log"),
            json!(["up", "first", "microtask"])
        );
        assert_eq!(
            evaluate_json(page, "w.postMessage(1), w.terminate(), 1"),
            json!(1)
        );
    });
}

/// `terminate()` while the script loads: the worker ends although the server is silent, and
/// nothing comes when the answer does.
#[test]
fn terminate_while_the_script_loads() {
    let site = Site::new("").with("/silent.js", "postMessage('late')");
    with_page(site, |page, site| {
        evaluate_json(
            page,
            "var w = new Worker('silent.js'); w.onmessage = w.onerror = (e) => log.push(e.type); 0",
        );
        site.wait_for_silent(1);
        assert!(
            !page.is_idle(Duration::ZERO),
            "a worker waits for the network"
        );
        evaluate_json(page, "w.terminate()");
        wait_for_no_thread(&page.worker_threads());
        site.release();
        assert!(page.wait_until_idle(Duration::from_millis(5), LONG));
        assert_eq!(evaluate_json(page, "log"), json!([]));
    });
}

/// What the request of a script says, and the URL of the worker.
#[test]
fn the_request_of_a_script() {
    let site = Site::new("").with("/w.js", "postMessage(location.href)");
    with_page(site, |page, site| {
        evaluate_json(
            page,
            "new Worker('w.js?a#b').onmessage = (e) => log.push(e.data); 0",
        );
        until(page, "log.length === 1");
        assert_eq!(
            evaluate_json(page, "log"),
            json!(["http://a.test/w.js?a#b"])
        );
        let requests = site.requests.lock().unwrap();
        let request = requests.last().unwrap();
        assert_eq!(request.destination, swb_net::Destination::Worker);
        assert_eq!(request.mode, swb_net::RequestMode::SameOrigin);
        assert_eq!(request.credentials, swb_net::CredentialsMode::SameOrigin);
        assert_eq!(request.initiator, Some(Url::parse(PAGE).unwrap().origin()));
    });
}

/// The loop of a window: it sleeps until its notify function is called or its next task is
/// due, and the messages of a worker wake it (`Page::hand_over_mail` of another thread's
/// mail, through the completion of the wake function).
#[test]
fn the_messages_of_a_worker_wake_the_loop_of_the_page() {
    on_page_thread(|| {
        let (sender, woken) = mpsc::channel();
        let config = PageConfig {
            fetcher: Arc::new(Site::new("")),
            notify: Arc::new(move || {
                let _ = sender.send(());
            }),
            network_threads: 2,
            scripts_allowed: true,
        };
        let size = Size::new(400.0, 300.0);
        let mut page = Page::new(config, FontContext::for_tests(), size, 1.0);
        page.set_javascript(true);
        page.navigate(Url::parse(PAGE).unwrap());
        assert!(page.wait_until_loaded(LONG));
        evaluate_json(&mut page, SETUP);
        evaluate_json(
            &mut page,
            "var w = mk('onmessage = (e) => postMessage(e.data + 1); postMessage(0)'); \
             w.onmessage = (e) => { document.title = e.data; if (e.data < 1000) w.postMessage(e.data); }; 0",
        );
        let end = Instant::now() + LONG;
        while page.title() != "1000" {
            assert!(Instant::now() < end, "{}", page.title());
            let pump = page.pump();
            if pump.changed {
                continue;
            }
            let wait = pump
                .next
                .map_or(LONG, |next| next.saturating_duration_since(Instant::now()));
            // Without a wake-up this waits for the full time, and the test fails.
            let _ = woken.recv_timeout(wait);
        }
    });
}

/// `wait_until_idle` waits for the work of the workers and for what they post, and not for a
/// worker that only waits.
#[test]
fn the_page_is_idle_when_its_workers_are() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "mk('onmessage = (e) => { let x = 0; for (let i = 0; i < 3e6; i++) x += i; postMessage(e.data); }'); \
             var a = mk('let n = 0; onmessage = (e) => { if (++n < 20) postMessage(\"again\"); else postMessage(\"last\"); }'); \
             a.onmessage = (e) => { log.push(e.data); if (e.data === 'again') a.postMessage(0); }; \
             a.postMessage(0); 0",
        );
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        assert_eq!(evaluate_json(page, "log.length"), json!(20));
        assert_eq!(evaluate_json(page, "log.at(-1)"), json!("last"));
        assert_eq!(page.worker_threads().count(), 2);
        // A promise that only a timer of a worker ends.
        let value = evaluate_json(
            page,
            "new Promise((done) => { mk('setTimeout(() => postMessage(\"timer\"), 50)').onmessage = (e) => done(e.data); })",
        );
        assert_eq!(value, json!("timer"));
    });
}

/// A `Worker` that no script can reach and that nothing listens to goes, and its worker ends
/// when it is idle. One with a listener stays, and its messages arrive.
#[test]
fn a_worker_without_an_object_ends_when_it_is_idle() {
    with_empty_page(|page| {
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var url = URL.createObjectURL(new Blob(['onmessage = () => {}'])); \
             for (let i = 0; i < 5; i++) new Worker(url); 0",
        );
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        assert_eq!(threads.count(), 5, "no collection yet");
        page.collect_all_runtimes();
        wait_for_no_thread(&threads);
        // With a listener: the object is a root while the worker runs.
        for listener in [
            "onmessage = f",
            "onerror = f",
            "addEventListener('messageerror', f)",
        ] {
            evaluate_json(
                page,
                &format!("{{ const f = () => {{}}; new Worker(url).{listener}; }} 0"),
            );
        }
        evaluate_json(
            page,
            "{ const w = mk('onmessage = (e) => postMessage(e.data)'); w.extra = 1; \
               setTimeout(() => new WeakRef(w), 0); \
               w.onmessage = (e) => { log.push(e.data, e.target.extra); e.target.onmessage = null; e.target.onerror = null; }; \
               setTimeout(() => w.postMessage('kept'), 30); } 0",
        );
        for _ in 0..4 {
            page.collect_all_runtimes();
            page.run_event_loop(Duration::from_millis(10), LONG);
        }
        until(page, "log.length === 2");
        assert_eq!(evaluate_json(page, "log"), json!(["kept", 1]));
        // The listener removed itself: the fourth one can go now, the others stay.
        wait_for("the worker whose listeners went", || {
            page.collect_all_runtimes();
            page.run_event_loop(Duration::from_millis(2), LONG);
            threads.count() == 3
        });
        page.collect_all_runtimes();
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        assert_eq!(threads.count(), 3);
    });
}

/// The last message of a worker that has ended arrives, although no script can reach the
/// `Worker` and the objects of the message make the collector run before its listener does.
#[test]
fn the_last_message_of_an_unreachable_worker_arrives() {
    with_empty_page(|page| {
        for round in 1..=3 {
            evaluate_json(
                page,
                "{ const url = URL.createObjectURL(new Blob([ \
                     'postMessage(Array.from({length: 300000}, (_, i) => ({i, a: [i]}))); close();'])); \
                   new Worker(url).onmessage = (e) => log.push([e.data.length, e.target instanceof Worker]); } 0",
            );
            wait_for_no_thread(&page.worker_threads());
            page.collect_all_runtimes();
            until(page, &format!("log.length === {round}"));
            assert_eq!(evaluate_json(page, "log.at(-1)"), json!([300_000, true]));
        }
    });
}

/// What keeps a worker whose object is gone: a timer, and a port that can still get a
/// message. Without them it ends.
#[test]
fn a_released_worker_finishes_its_work() {
    with_empty_page(|page| {
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var c = new MessageChannel(); c.port1.onmessage = (e) => log.push(e.data); \
             { const url = URL.createObjectURL(new Blob([`onmessage = (e) => { \
                 const port = e.ports[0]; let n = 0; \
                 const t = setInterval(() => { port.postMessage(++n); if (n === 3) clearInterval(t); }, 5); \
                 port.onmessage = (m) => { port.postMessage('echo ' + m.data); if (m.data === 'close') port.close(); }; }`])); \
               new Worker(url).postMessage(0, [c.port2]); } 0",
        );
        page.collect_all_runtimes();
        until(page, "log.length === 3");
        page.collect_all_runtimes();
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        assert_eq!(threads.count(), 1, "the port keeps the worker");
        evaluate_json(page, "c.port1.postMessage('a')");
        until(page, "log.length === 4");
        evaluate_json(page, "c.port1.postMessage('close')");
        until(page, "log.length === 5");
        wait_for_no_thread(&threads);
        assert_eq!(
            evaluate_json(page, "log"),
            json!([1, 2, 3, "echo a", "echo close"])
        );
    });
}

/// A worker that only its ports keep ends also when no script can reach them any more after
/// a later message: each quiet time after a task has its collection.
#[test]
fn a_released_worker_ends_when_it_forgets_its_ports() {
    with_empty_page(|page| {
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var c = new MessageChannel(); c.port1.onmessage = (e) => log.push(e.data); \
             { const url = URL.createObjectURL(new Blob([`onmessage = (e) => { \
                 const port = e.ports[0]; globalThis.own = new MessageChannel(); \
                 port.onmessage = () => { port.postMessage('forgets'); port.close(); own = null; }; \
                 port.postMessage('up'); }`])); \
               new Worker(url).postMessage(0, [c.port2]); } 0",
        );
        until(page, "log.length === 1");
        page.collect_all_runtimes();
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        // Longer than the time after which the worker looks for its ports.
        page.run_event_loop(Duration::from_millis(1500), LONG);
        assert_eq!(threads.count(), 1, "the ports keep the worker");
        evaluate_json(page, "c.port1.postMessage(0)");
        until(page, "log.length === 2");
        wait_for_no_thread(&threads);
    });
}

/// The errors of a worker and its console lines in the page's console: each once, with the
/// frame and the URL.
#[test]
fn the_console_lines_of_a_worker() {
    let frame =
        "<script>const w = new Worker('/w.js'); w.onmessage = () => parent.seen = true;</script>";
    let site = Site::new("<iframe src=frame.html></iframe>")
        .with("/frame.html", frame)
        .with(
            "/w.js",
            "console.warn('from', 1); Promise.reject(2); \
             onunhandledrejection = () => setTimeout(() => postMessage(0)); throw new Error('x');",
        );
    with_page(site, |page, _| {
        until(page, "!!window.seen");
        let frame = page.frame_ids().last().unwrap().number();
        let mut lines: Vec<_> = page
            .console_messages()
            .iter()
            .map(|m| {
                (
                    m.text.clone(),
                    m.frame,
                    m.worker.as_deref().map(str::to_owned),
                )
            })
            .collect();
        lines.sort();
        let url = Some("http://a.test/w.js".to_owned());
        assert_eq!(
            lines,
            [
                ("Uncaught (in promise) 2".to_owned(), frame, url.clone()),
                // The owner reports it, because nothing canceled the event.
                ("Uncaught Error: x".to_owned(), frame, None),
                ("from 1".to_owned(), frame, url),
            ]
        );
    });
}

/// A worker that ends while messages wait for it, with ports in them: the ports close, and
/// nothing is left in the hub.
#[test]
fn the_ports_in_waiting_messages_close_with_the_worker() {
    with_empty_page(|page| {
        assert_eq!(page.live_message_ports(), 0);
        for end in ["terminate", "close", "endless"] {
            // The worker does not take its messages before it ends.
            let script = if end == "close" {
                "const t = performance.now() + 30; while (performance.now() < t); close();"
            } else {
                "for (;;);"
            };
            evaluate_json(
                page,
                &format!(
                    "var w = mk('{script}'); \
                     for (let i = 0; i < 50; i++) {{ const c = new MessageChannel(); w.postMessage(i, [c.port2]); \
                       c.port1.postMessage(0, [new MessageChannel().port1]); }} 0"
                ),
            );
            if end != "close" {
                evaluate_json(page, "w.terminate()");
            }
            wait_for_no_thread(&page.worker_threads());
            page.collect_all_runtimes();
            page.run_event_loop(Duration::from_millis(1), LONG);
            page.collect_all_runtimes();
            // The end of the worker's own port, if the object lives.
            evaluate_json(page, "w = null; 0");
            page.collect_all_runtimes();
            assert_eq!(page.live_message_ports(), 0, "{end}");
        }
        let waiting: usize = page.waiting_messages_by_runtime().iter().map(|w| w.0).sum();
        assert_eq!(waiting, 0);
    });
}

/// Ports travel between two workers in a circle, through `postMessage`, while the page makes
/// and drops channels, which sweeps the hub again and again, and posts into the ports. No
/// port and no message is lost.
#[test]
fn ports_travel_between_workers_while_the_page_sweeps() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "var source = `let out; onmessage = (e) => { \
                 if (e.data === 'out') { out = e.ports[0]; e.ports[1].onmessage = pass; return; } \
                 pass(e); }; \
               const pass = (e) => { const p = e.ports[0]; let left = e.data; \
                 p.onmessage = (m) => { \
                   p.postMessage(m.data); \
                   if (m.data % 2) { p.onmessage = null; out.postMessage(left - 1, [p]); } }; };`; \
             var a = mk(source), b = mk(source); \
             var ab = new MessageChannel(), ba = new MessageChannel(); \
             a.postMessage('out', [ab.port1, ba.port2]); b.postMessage('out', [ba.port1, ab.port2]); \
             var got = []; var ports = []; \
             for (let i = 0; i < 8; i++) { const c = new MessageChannel(); got.push([]); ports.push(c.port1); \
               c.port1.onmessage = (e) => { got[i].push(e.data); if (e.data < 199) c.port1.postMessage(e.data + 1); }; \
               (i % 2 ? a : b).postMessage(1000, [c.port2]); c.port1.postMessage(0); } \
             var sweeps = 0; \
             var churn = setInterval(() => { for (let i = 0; i < 50; i++) { const c = new MessageChannel(); \
               c.port1.postMessage(0, [new MessageChannel().port1]); c.port1.close(); } sweeps++; }, 0); 0",
        );
        let end = Instant::now() + LONG;
        while evaluate_json(page, "got.every((g) => g.length === 200)") != json!(true) {
            assert!(
                Instant::now() < end,
                "{}",
                evaluate_json(page, "got.map((g) => g.length)")
            );
            page.run_event_loop(Duration::from_millis(5), LONG);
            page.collect_all_runtimes();
        }
        assert_eq!(
            evaluate_json(
                page,
                "clearInterval(churn), got.every((g) => g.every((v, i) => v === i)) && sweeps > 0"
            ),
            json!(true)
        );
        evaluate_json(
            page,
            "a.terminate(); b.terminate(); for (const p of ports) p.close(); a = b = null; 0",
        );
        wait_for_no_thread(&page.worker_threads());
        assert_eq!(evaluate_json(page, "log"), json!([]));
    });
}

/// The Blob URLs that a worker made go with it; those of the page stay, and both resolve the
/// other's.
#[test]
fn the_blob_urls_of_a_worker_go_with_it() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "var w = mk(`onmessage = async (e) => { \
                const text = await (await fetch(e.data)).text(); \
                postMessage([text, URL.createObjectURL(new Blob(['of the worker']))]); }`); \
             var mine = URL.createObjectURL(new Blob(['of the page'])); w.postMessage(mine); 0",
        );
        until(page, "log.length === 1");
        // The worker has the origin of the page, not that of its `blob:` script.
        assert_eq!(
            evaluate_json(page, "log[0][1].slice(0, 19)"),
            json!("blob:http://a.test/")
        );
        let read = "(async () => { const get = (url) => fetch(url).then((r) => r.text(), String); \
                    return [log[0][0], await get(log[0][1]), await get(mine)]; })()";
        assert_eq!(
            evaluate_json(page, read),
            json!(["of the page", "of the worker", "of the page"])
        );
        evaluate_json(page, "w.terminate()");
        wait_for_no_thread(&page.worker_threads());
        assert_eq!(
            evaluate_json(page, read),
            json!(["of the page", "TypeError: Failed to fetch", "of the page"])
        );
    });
}

/// The worker of a `data:` URL has an opaque origin of its own: it can neither read nor
/// revoke a Blob URL of its owner, and the owner cannot read the worker's. Also in a
/// sandbox, where the URLs of both start with `blob:null/`.
#[test]
fn a_data_url_worker_and_its_owner_cannot_use_the_blob_urls_of_the_other() {
    with_empty_page(|page| {
        evaluate_json(
            page,
            "var run = async () => { \
                const get = (url) => fetch(url).then((r) => r.text(), String); \
                const w = new Worker('data:text/javascript,' + encodeURIComponent(`const get = ${get}; \
                  onmessage = async (e) => { \
                    const own = URL.createObjectURL(new Blob(['of the worker'])); \
                    const read = [await get(own), await get(e.data)]; \
                    URL.revokeObjectURL(e.data); postMessage([own, read]); }`)); \
                const mine = URL.createObjectURL(new Blob(['of the owner'])); w.postMessage(mine); \
                const [own, read] = await new Promise((r) => { w.onmessage = (e) => r(e.data); }); \
                return [mine.slice(0, 10), own.slice(0, 10), ...read, await get(own), await get(mine)]; }; \
             run().then((out) => log.push(out)); \
             onmessage = (e) => log.push(e.data); \
             const f = document.createElement('iframe'); f.sandbox = 'allow-scripts'; \
             f.srcdoc = '<script>(' + run + ')().then((out) => parent.postMessage(out, \"*\"), (e) => parent.postMessage(String(e), \"*\"))</scr' + 'ipt>'; \
             document.body.append(f); 0",
        );
        until(page, "log.length === 2");
        let failed = "TypeError: Failed to fetch";
        let rest = [
            "blob:null/",
            "of the worker",
            failed,
            failed,
            "of the owner",
        ];
        let expected = |first: &'static str| [&[first], &rest[..]].concat();
        assert_eq!(
            evaluate_json(page, "log.sort((a, b) => (a[0] < b[0] ? -1 : 1))"),
            json!([expected("blob:http:"), expected("blob:null/")])
        );
    });
}

/// The frames of two sandboxes have opaque origins, whose Blob URLs look alike: one cannot
/// make a worker of the other's.
#[test]
fn a_sandboxed_frame_cannot_use_the_blob_urls_of_another() {
    let site = Site::new("");
    with_page(site, |page, _| {
        evaluate_json(
            page,
            "var frames_ = []; onmessage = (e) => log.push(e.data); \
             const source = `onmessage = (e) => { let out; \
                 try { const w = new Worker(e.data); w.onmessage = () => parent.postMessage('runs', '*'); \
                       w.onerror = () => parent.postMessage('error', '*'); } \
                 catch (e) { parent.postMessage(e.name, '*'); } }; \
               parent.postMessage(URL.createObjectURL(new Blob(['postMessage(1)'])), '*');`; \
             for (let i = 0; i < 2; i++) { const f = document.createElement('iframe'); f.sandbox = 'allow-scripts'; \
               f.srcdoc = '<script>' + source + '</scr' + 'ipt>'; document.body.append(f); frames_.push(f); } 0",
        );
        until(page, "log.length === 2");
        // Each frame gets both URLs.
        evaluate_json(
            page,
            "var both = log; log = []; for (const url of both) for (const f of frames_) f.contentWindow.postMessage(url, '*'); 0",
        );
        until(page, "log.length === 4");
        assert_eq!(
            evaluate_json(
                page,
                "[both.every((u) => u.startsWith('blob:null/')), ...log.sort()]"
            ),
            json!([true, "SecurityError", "SecurityError", "runs", "runs"])
        );
    });
}

/// In virtual time a `Worker` is still the stand-in (until step 3.4): no thread starts.
#[test]
fn virtual_time_has_no_threads() {
    on_page_thread(|| {
        let mut page = crate::common::new_page(Arc::new(Site::new("")), 2, Size::new(400.0, 300.0));
        page.set_javascript(true);
        page.set_clock(swb_engine::PageClock::new(
            swb_engine::ClockMode::Virtual,
            None,
        ));
        page.navigate(Url::parse(PAGE).unwrap());
        assert!(page.wait_until_loaded(LONG));
        evaluate_json(&mut page, SETUP);
        let value = evaluate_json(
            &mut page,
            "(async () => { const w = mk('postMessage(1)'); const c = new MessageChannel(); const b = new ArrayBuffer(4); \
               w.postMessage(b, [b, c.port2]); await new Promise((r) => setTimeout(r, 1000)); \
               const d = new ArrayBuffer(4); c.port1.start(); \
               await new Promise((r) => setTimeout(r, 10)); c.port1.postMessage(d, [d]); \
               return [log, b.byteLength, d.byteLength]; })()",
        );
        // The port in the message stays open, as with a worker that does not use it.
        assert_eq!(value, json!([[], 0, 0]));
        assert_eq!(page.worker_threads().count(), 0);
    });
}

/// The challenge page of git.kernel.org (local fixture; skipped without it): its two workers
/// hash and post their progress, which the page shows. The test does not wait for the
/// solution.
#[test]
fn the_workers_of_the_challenge_page_post_their_progress() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/js/git-kernel-org-challenge");
    if !dir.join("fixture.json").exists() {
        eprintln!("skipped: no {}", dir.display());
        return;
    }
    on_page_thread(move || {
        let site = Arc::new(ReplayFetcher::load(&dir).unwrap());
        let mut page = open(site, "https://git.kernel.org/");
        until(
            &mut page,
            r"/Speed: [0-9.]*[1-9][0-9.]*kH\/s/.test(document.body.innerText)",
        );
        assert_eq!(page.worker_threads().count(), 2);
        let threads = page.worker_threads();
        drop(page);
        wait_for_no_thread(&threads);
    });
}
