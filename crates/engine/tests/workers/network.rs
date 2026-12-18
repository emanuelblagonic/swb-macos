//! The network in workers (ADR 0057 section 5): the limits that all workers of a page share,
//! the ends of requests in each state, the order of the answers in virtual time, late answers.
//! What a script sees of the calls is in the probe cases (`tools/probes/workers-network.json`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swb_engine::{ClockMode, Page, Url, WorkerLimits, WorkerThreads};
use swb_net::{Fetcher, NetError, Origin, Request, RequestMode, Response, SlowRule, SlowRules};

use super::super::{evaluate_json, open_in};
use super::threads::{LONG, PAGE, SETUP, Site, wait_for};
use super::turns::under_load;
use crate::common::{on_page_thread, on_page_threads};

pub(super) const BOTH: [ClockMode; 2] = [ClockMode::Real, ClockMode::Virtual];

/// What the workers of the tests have: a synchronous request, and the text of an exception.
const HELPERS: &str = "
    var sync = (url) => { const x = new XMLHttpRequest(); x.open('GET', url, false); x.send(); return x.responseText; };
    var text = (url) => fetch(url).then((r) => r.text());
    var T = (f) => { try { return f(); } catch (e) { return e.name; } };
    var silent = (n) => 'http://a.test/silent.txt?' + n;
";

/// A page of `site` with the helpers of the tests; `mk` gives each worker [`HELPERS`].
pub(super) fn page_in(mode: ClockMode, site: &Arc<Site>) -> Page {
    let mut page = open_in(mode, Arc::clone(site) as Arc<dyn Fetcher>, PAGE);
    evaluate_json(&mut page, SETUP);
    let helpers = serde_json::to_string(HELPERS).unwrap();
    evaluate_json(
        &mut page,
        &format!(
            "var plain = mk; var net = (source, options) => plain({helpers} + source, options); 0"
        ),
    );
    page
}

/// Runs `test` with a page of `site` on a page thread, in real and in virtual time.
pub(super) fn in_both_modes(
    site: impl Fn() -> Site + Clone + Send + 'static,
    test: impl Fn(&mut Page, &Site) + Clone + Send + 'static,
) {
    let run = |mode| {
        let (site, test) = (site.clone(), test.clone());
        move || {
            let site = Arc::new(site());
            test(&mut page_in(mode, &site), &site);
        }
    };
    on_page_threads(Vec::from(BOTH.map(run)));
}

/// Runs the page until the value of `source` is true. The clock of a page in virtual time
/// stands still beside a silent server, so each run has a short real time.
pub(super) fn until(page: &mut Page, source: &str) {
    let end = Instant::now() + LONG;
    while evaluate_json(page, source) != json!(true) {
        assert!(
            Instant::now() < end,
            "{source}: {} {:?}",
            evaluate_json(page, "log"),
            page.console_messages()
        );
        turn(page);
    }
}

pub(super) fn turn(page: &mut Page) {
    page.run_event_loop(Duration::from_millis(5), Duration::from_millis(20));
}

/// Runs the page until `n` requests wait at the silent server.
pub(super) fn until_silent(page: &mut Page, site: &Site, n: usize) {
    wait_for("the silent requests", || {
        turn(page);
        site.silent_now() >= n
    });
}

/// Runs the page until `n` requests of workers wait for a place.
fn until_waiting(page: &mut Page, n: usize) {
    wait_for("the requests that wait for a place", || {
        turn(page);
        page.worker_threads().requests().1 == n
    });
}

pub(super) fn log(page: &mut Page) -> Value {
    evaluate_json(page, "log")
}

/// No request has a place or waits; after the answers of the server nothing holds a byte.
pub(super) fn wait_for_no_request(threads: &WorkerThreads, site: &Site) {
    wait_for("the places of the requests", || {
        let (running, waiting, _) = threads.requests();
        (running, waiting) == (0, 0)
    });
    site.release();
    wait_for("the bytes of the requests", || threads.requests().2 == 0);
}

fn silent_site() -> Site {
    Site::new("")
        .with("/silent.txt", "late")
        .with("/silent.js", "log.push('late')")
        .with("/data.txt", "data")
        .with("/next.html", "<!DOCTYPE html><title>next</title>")
}

// ----- The ends -----

/// The states of a request: a script that brings a worker there, and the number of the
/// requests at the silent server then.
const STATES: [(&str, &str, usize); 8] = [
    (
        "fetch() runs",
        "fetch(silent(1)).then(() => postMessage('late'));",
        1,
    ),
    (
        "some run and some wait for a place",
        "for (let i = 0; i < 50; i++) fetch(silent(i)).then(() => postMessage('late'));",
        4,
    ),
    (
        "an asynchronous XMLHttpRequest runs",
        "const x = new XMLHttpRequest(); x.open('GET', silent(1)); x.onloadend = () => postMessage('late'); x.send();",
        1,
    ),
    (
        "a synchronous XMLHttpRequest waits",
        "T(() => sync(silent(1))); postMessage('late');",
        1,
    ),
    (
        "importScripts() waits",
        "T(() => importScripts('http://a.test/silent.js')); postMessage('late');",
        1,
    ),
    (
        "a synchronous call waits for a place",
        "for (let i = 0; i < 4; i++) fetch(silent(i)); sync('http://a.test/data.txt'); postMessage('late');",
        4,
    ),
    (
        "an answer is there, and the script does not end",
        "fetch('http://a.test/data.txt').then(() => postMessage('late')); fetch(silent(1)); for (;;);",
        1,
    ),
    (
        "a listener waits in a synchronous call",
        "const x = new XMLHttpRequest(); x.open('GET', 'http://a.test/data.txt'); \
         x.onload = () => { T(() => sync(silent(1))); postMessage('late'); }; x.send();",
        1,
    ),
];

/// `terminate()` in each state of a request: the thread ends although the server is silent,
/// nothing comes afterwards, and the places and the bytes are free.
#[test]
fn terminate_in_each_state_of_a_request() {
    for (state, script, requests) in STATES {
        in_both_modes(silent_site, move |page, site| {
            let source = serde_json::to_string(script).unwrap();
            evaluate_json(page, &format!("var w = net({source}); 0"));
            until_silent(page, site, requests);
            let threads = page.worker_threads();
            assert_eq!(threads.count(), 1, "{state}");
            evaluate_json(page, "w.terminate()");
            wait_for("the thread", || {
                turn(page);
                threads.count() == 0
            });
            wait_for_no_request(&threads, site);
            for _ in 0..5 {
                turn(page);
            }
            assert_eq!(log(page), json!([]), "{state}");
            assert!(page.wait_until_idle(Duration::ZERO, LONG), "{state}");
            assert!(
                page.console_messages().is_empty(),
                "{state}: {:?}",
                page.console_messages()
            );
        });
    }
}

/// The same for the end of the document and of the page, with all states at once. More
/// workers than places, so that also their own scripts wait.
#[test]
fn the_end_of_a_document_and_of_the_page_with_requests_in_each_state() {
    for navigate in [true, false] {
        on_page_threads(Vec::from(BOTH.map(|mode| {
            move || {
                let site = Arc::new(silent_site());
                let mut page = page_in(mode, &site);
                for (_, script, _) in STATES {
                    let source = serde_json::to_string(script).unwrap();
                    evaluate_json(&mut page, &format!("net({source}); 0"));
                }
                evaluate_json(
                    &mut page,
                    "for (let i = 0; i < 3; i++) new Worker('/silent.js?own' + i); 0",
                );
                let threads = page.worker_threads();
                until_silent(&mut page, &site, 4);
                assert_eq!(threads.requests().0, 4);
                if navigate {
                    page.navigate(Url::parse("http://a.test/next.html").unwrap());
                    assert!(page.wait_until_loaded(LONG));
                    assert_eq!(page.title(), "next");
                    wait_for("the threads", || {
                        turn(&mut page);
                        threads.count() == 0
                    });
                } else {
                    drop(page);
                    wait_for("the threads", || threads.count() == 0);
                }
                wait_for_no_request(&threads, &site);
            }
        })));
    }
}

/// `abort()` and the end of an `XMLHttpRequest` give the places to the requests that wait,
/// although the server is silent.
#[test]
fn an_aborted_request_gives_its_place_back() {
    in_both_modes(silent_site, |page, site| {
        evaluate_json(
            page,
            "var w = net(`const c = new AbortController(); \
               for (let i = 0; i < 3; i++) fetch(silent(i), {signal: c.signal}).catch((e) => postMessage(e.name)); \
               const x = new XMLHttpRequest(); x.open('GET', silent(3)); x.onabort = () => postMessage('abort'); x.send(); \
               text('http://a.test/data.txt').then(postMessage); \
               onmessage = () => { c.abort(); x.abort(); };`); 0",
        );
        until_silent(page, site, 4);
        until_waiting(page, 1);
        assert_eq!(log(page), json!([]));
        evaluate_json(page, "w.postMessage(0)");
        until(page, "log.length === 5");
        assert_eq!(
            log(page),
            json!(["abort", "AbortError", "AbortError", "AbortError", "data"])
        );
        wait_for_no_request(&page.worker_threads(), site);
    });
}

/// A worker whose `Worker` no script can reach stays while it has a request, also one that
/// waits for a place, and does what follows from the answer. The page is not idle meanwhile.
#[test]
fn a_released_worker_waits_for_its_answers() {
    in_both_modes(silent_site, |page, site| {
        evaluate_json(
            page,
            "{ const url = URL.createObjectURL(new Blob([`(async () => { \
                 await Promise.all([1, 2, 3, 4, 5].map((i) => fetch('http://a.test/silent.txt?' + i))); \
                 await fetch('http://a.test/data.txt?last'); })();`])); \
               new Worker(url); } 0",
        );
        until_silent(page, site, 4);
        until_waiting(page, 1);
        page.collect_all_runtimes();
        for _ in 0..5 {
            turn(page);
        }
        let threads = page.worker_threads();
        assert_eq!((threads.count(), threads.requests().1), (1, 1));
        assert!(!page.is_idle(Duration::ZERO));
        assert!(!page.wait_until_idle(Duration::ZERO, Duration::from_millis(20)));
        site.release();
        wait_for("the thread", || {
            turn(page);
            threads.count() == 0
        });
        let requests = site.requests.lock().unwrap();
        assert!(requests.iter().any(|r| r.url.query() == Some("last")));
        drop(requests);
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
    });
}

// ----- The limits -----

/// 128 workers, the limit, wait in synchronous requests for a silent server, and more of
/// their requests wait for a place: the page's own `fetch()` gets its answer.
#[test]
fn synchronous_requests_of_128_workers_do_not_stop_the_page() {
    in_both_modes(silent_site, |page, site| {
        evaluate_json(
            page,
            "var all = []; for (let i = 0; i < 128; i++) all.push(net(`T(() => sync(silent(${i}))); postMessage('late')`)); 0",
        );
        until_silent(page, site, 4);
        let threads = page.worker_threads();
        // The others start when they have their turn.
        until_waiting(page, 124);
        evaluate_json(
            page,
            "fetch('data.txt').then((r) => r.text()).then((t) => log.push(t)); 0",
        );
        until(page, "log.length === 1");
        assert_eq!(log(page), json!(["data"]));
        assert_eq!(site.most_silent(), 4);
        evaluate_json(page, "for (const w of all) w.terminate(); 0");
        wait_for("the threads", || {
            turn(page);
            threads.count() == 0
        });
        wait_for_no_request(&threads, site);
    });
}

/// A site whose answers for `?many` wait until somebody asks for `/w.js`.
struct Crowded {
    site: Site,
    script_came: (Mutex<bool>, Condvar),
}

impl Fetcher for Crowded {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let (came, changed) = &self.script_came;
        if request.url.path() == "/w.js" {
            *came.lock().unwrap() = true;
            changed.notify_all();
        } else if request.url.query() == Some("many") {
            let came = came.lock().unwrap();
            drop(changed.wait_timeout_while(came, LONG, |came| !*came));
        }
        self.site.fetch(request)
    }
}

/// One worker with more calls than may wait: the calls past the limit fail at once, and the
/// others still get their requests. The script of a new worker does not wait for the thousands
/// that came before: if it did, they would take all places and wait for it.
#[test]
fn one_worker_does_not_keep_the_others_from_the_network() {
    let run = |mode| {
        move || {
            let site = Arc::new(Crowded {
                site: silent_site().with(
                    "/w.js",
                    "fetch('/data.txt?other').then(() => postMessage('up'));",
                ),
                script_came: Default::default(),
            });
            let page = &mut open_in(mode, Arc::clone(&site) as Arc<dyn Fetcher>, PAGE);
            evaluate_json(page, SETUP);
            let source = serde_json::to_string(&format!(
                "{HELPERS} let failed = 0; \
                   for (let i = 0; i < 17000; i++) fetch(i < 4 ? silent(i) : 'http://a.test/data.txt?many').catch(() => failed++); \
                   Promise.resolve().then(() => {{}}).then(() => postMessage(failed));"
            ))
            .unwrap();
            evaluate_json(page, &format!("var w = mk({source}); 0"));
            until_silent(page, &site.site, 4);
            until(page, "log.length === 1");
            // Four run and 16,384 wait.
            assert_eq!(log(page), json!([17000 - 4 - 16384]));
            let threads = page.worker_threads();
            assert_eq!(threads.requests().1, 16384);
            evaluate_json(
                page,
                "log = []; new Worker('/w.js').onmessage = (e) => log.push(e.data); 0",
            );
            until_waiting(page, 16385);
            let start = Instant::now();
            site.site.release();
            until(page, "log.length === 1");
            assert!(start.elapsed() < LONG, "the script waited for the others");
            assert_eq!(log(page), json!(["up"]));
            evaluate_json(page, "w.terminate()");
            wait_for("the thread", || {
                turn(page);
                threads.count() <= 1
            });
            wait_for("the queue", || threads.requests().1 == 0);
        }
    };
    on_page_threads(Vec::from(BOTH.map(run)));
}

/// A site whose `/huge` answers are larger than the budget of the requests.
struct Huge(Site);

impl Fetcher for Huge {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut response = self.0.fetch(request)?;
        if request.url.path().starts_with("/huge") {
            response.status = 200;
            response.body = vec![b' '; 300 << 20];
        }
        Ok(response)
    }
}

/// An answer of 300 MiB fails in each call, and leaves nothing behind.
#[test]
fn a_huge_answer_fails() {
    for mode in BOTH {
        on_page_thread(move || {
            let site = Arc::new(Huge(silent_site()));
            let mut page = open_in(mode, site as Arc<dyn Fetcher>, PAGE);
            evaluate_json(&mut page, SETUP);
            let source = format!(
                "{HELPERS} (async () => {{ const u = 'http://a.test/huge.js'; \
                   postMessage([T(() => sync(u)), T(() => importScripts(u)), await text(u).catch((e) => e.name), T(() => sync('http://a.test/data.txt'))]); }})()"
            );
            let source = serde_json::to_string(&source).unwrap();
            evaluate_json(&mut page, &format!("mk({source}); 0"));
            until(&mut page, "log.length === 1");
            assert_eq!(
                log(&mut page),
                json!([["NetworkError", "NetworkError", "TypeError", "data"]])
            );
            assert_eq!(page.worker_threads().requests(), (0, 0, 0));
        });
    }
}

/// The text of an imported script counts in the share of the heaps while it runs: one that
/// does not fit is a `NetworkError`, and the worker goes on. A script that imports itself
/// without end is a `RangeError`, as any recursion.
#[test]
fn imported_scripts_have_limits() {
    let site = || {
        let big = format!("log.push('big');{}", " ".repeat(30 << 20));
        silent_site().with("/big.js", &big).with(
            "/self.js",
            "depth++; importScripts('http://a.test/self.js');",
        )
    };
    in_both_modes(site, |page, _| {
        page.set_worker_limits(WorkerLimits {
            heap: 50 << 20,
            ..WorkerLimits::default()
        });
        evaluate_json(
            page,
            "net(`var log = [], depth = 0; \
               const r = [T(() => importScripts('http://a.test/big.js')), T(() => importScripts('http://a.test/self.js'))]; \
               postMessage([...r, depth > 10, log]);`); 0",
        );
        until(page, "log.length === 1");
        assert_eq!(log(page), json!([["NetworkError", "RangeError", true, []]]));
        page.set_worker_limits(WorkerLimits::default());
        evaluate_json(
            page,
            "log = []; net(`var log = []; importScripts('http://a.test/big.js'); postMessage(log);`); 0",
        );
        until(page, "log.length === 1");
        assert_eq!(log(page), json!([["big"]]));
    });
}

/// The errors of a script of another origin stay hidden when the table of the script URLs is
/// full: `data:` URLs fill its 32 MiB (it counts each one twice), down to less than the URL of
/// the last script needs.
#[test]
fn a_full_table_of_script_urls_does_not_show_the_errors_of_another_origin() {
    let site = || {
        silent_site().with(
            "/secret.js",
            "setTimeout(() => { throw new Error('secret'); }, 0);",
        )
    };
    in_both_modes(site, |page, _| {
        for fill in [
            "",
            "for (let size = 4 << 20; size; size >>= 1) fill(size, 5); fill(0, 40);",
        ] {
            evaluate_json(
                page,
                &format!(
                    "log = []; net(`let n = 0; \
                       const fill = (size, times) => {{ for (let i = 0; i < times; i++) importScripts('data:,//' + n++ + 'x'.repeat(size)); }}; \
                       {fill} \
                       onerror = (...a) => {{ postMessage(a.map(String)); return true; }}; \
                       importScripts('http://b.test/secret.js');`); 0"
                ),
            );
            until(page, "log.length === 1");
            assert_eq!(
                log(page),
                json!([["Script error.", "", "0", "0", "null"]]),
                "{fill}"
            );
        }
    });
}

/// The copy of a Blob that a synchronous request makes counts in the 256 MiB of the Blobs that
/// requests hold, and only until the request has it.
#[test]
fn a_synchronous_request_of_a_blob_url_counts_its_bytes() {
    in_both_modes(silent_site, |page, _| {
        evaluate_json(
            page,
            "net(`const make = (mib) => URL.createObjectURL(new Blob([new Uint8Array(mib << 20)])); \
               const size = (url) => T(() => { const x = new XMLHttpRequest(); x.open('GET', url, false); \
                 x.responseType = 'arraybuffer'; x.send(); return x.response.byteLength >> 20; }); \
               const urls = [63, 63, 63, 63].map(make); \
               const r = urls.map(size); \
               URL.revokeObjectURL(urls.pop()); \
               urls.push(make(63)); \
               r.push(size(urls[3])); \
               for (const url of urls) { fetch(url); URL.revokeObjectURL(url); } \
               r.push(size(make(8))); \
               postMessage(r); close();`); 0",
        );
        until(page, "log.length === 1");
        assert_eq!(log(page), json!([[63, 63, 63, 63, 63, "NetworkError"]]));
    });
}

// ----- What the requests say -----

/// The origin, the mode and the site for cookies of each kind of request. The worker of a
/// `data:` URL is cross-site.
#[test]
fn the_requests_say_who_asks() {
    on_page_thread(|| {
        let site = Arc::new(silent_site().with("/w.js", "log.push(1)"));
        let mut page = page_in(ClockMode::Virtual, &site);
        let source = "T(() => importScripts('http://a.test/w.js')); \
                      T(() => sync('http://a.test/data.txt')); \
                      text('http://b.test/data.txt').catch(() => {}).then(() => postMessage('done'))";
        let all = serde_json::to_string(&format!("var log = []; {HELPERS} {source}")).unwrap();
        for make in [
            format!("plain({all})"),
            format!(
                "Object.assign(new Worker('data:text/javascript,' + encodeURIComponent({all})), {{onmessage: (e) => log.push(e.data)}})"
            ),
        ] {
            evaluate_json(&mut page, &format!("log = []; {make}; 0"));
            until(&mut page, "log.length === 1");
        }
        let requests = site.requests.lock().unwrap();
        let page_origin = Url::parse(PAGE).unwrap().origin();
        let seen: Vec<_> = requests[1..]
            .iter()
            .map(|r| {
                let origin = r.initiator.as_ref().unwrap();
                assert!(r.site_for_cookies.is_none());
                assert!(*origin == page_origin || matches!(origin, Origin::Opaque(_)));
                (r.url.path(), r.mode, *origin == page_origin)
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("/w.js", RequestMode::NoCors, true),
                ("/data.txt", RequestMode::Cors, true),
                ("/data.txt", RequestMode::Cors, true),
                ("/w.js", RequestMode::NoCors, false),
                ("/data.txt", RequestMode::Cors, false),
                ("/data.txt", RequestMode::Cors, false),
            ]
        );
    });
}

// ----- Virtual time -----

/// A server whose answers take a different real time in each run, up to 3 ms.
pub(super) struct Uneven {
    pub(super) site: Site,
    pub(super) next: AtomicU64,
}

impl Fetcher for Uneven {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let n = self
            .next
            .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        std::thread::sleep(Duration::from_micros((n >> 32) % 3000));
        self.site.fetch(request)
    }
}

/// Five workers with all kinds of requests in parallel, timers between them and messages with
/// the page. The log has everything that a script can see of the order and of the time.
const FIVE_WORKERS: &str = r"
    const source = `
        const say = (what) => postMessage([name, what, performance.now()]);
        const work = (n) => { let x = 0; for (let i = 0; i < n; i++) x += i; return x; };
        const xhr = (url) => new Promise((res) => { const x = new XMLHttpRequest(); x.open('GET', url); x.onloadend = () => res(x.status); x.send(); });
        const n = name.charCodeAt(0) - 96;
        onmessage = (e) => { say('page ' + e.data); work(3000 * n); };
        let timers = 0;
        const t = setInterval(() => { say('timer ' + timers); if (++timers === 8) clearInterval(t); }, n);
        (async () => {
            for (let round = 0; round < 3; round++) {
                for (let i = 0; i < 4; i++) {
                    text('http://a.test/data.txt?' + i).then(() => say('fetch ' + round + i));
                    xhr('http://a.test/' + (i % 2 ? 'data' : 'missing') + '.txt?' + i).then((s) => say('xhr ' + round + i + ' ' + s));
                    work(2000 * (n + i));
                }
                if (n % 2) { sync('http://a.test/data.txt'); say('sync ' + round); }
                else { importScripts('http://a.test/lib.js'); say('imported ' + round); }
                await text('http://a.test/data.txt?await');
                say('round ' + round);
            }
            say('end');
        })();`;
    const all = ['a', 'b', 'c', 'd', 'e'].map((name) => {
        const w = net(source, {name});
        w.onmessage = (e) => { log.push(e.data, performance.now()); if (log.length % 14 === 0) w.postMessage(log.length); };
        return w;
    });
    let ticks = 0;
    const timer = setInterval(() => { log.push(['tick', performance.now()]); if (++ticks === 10) clearInterval(timer); }, 3);
    0";

/// The same log in each of 40 runs, whatever the server and the machine do.
#[test]
fn the_network_does_not_decide_the_order() {
    let run_with = |seed: u64| {
        move || {
            let site = Uneven {
                site: silent_site().with("/lib.js", "say('lib')"),
                next: AtomicU64::new(seed.wrapping_mul(0x2545_f491_4f6c_dd1d)),
            };
            let mut page = open_in(ClockMode::Virtual, Arc::new(site), PAGE);
            evaluate_json(&mut page, SETUP);
            let helpers = serde_json::to_string(HELPERS).unwrap();
            evaluate_json(
                &mut page,
                &format!("var net = (source, options) => mk({helpers} + source, options); 0"),
            );
            evaluate_json(&mut page, FIVE_WORKERS);
            page.run_event_loop(Duration::from_millis(100), LONG);
            log(&mut page).to_string()
        }
    };
    let first = on_page_thread(run_with(0));
    for part in [
        "fetch 23",
        "xhr 20 404",
        "sync 2",
        "imported 2",
        "lib",
        "page ",
        "tick",
    ] {
        assert!(first.contains(part), "no {part} in {first}");
    }
    assert_eq!(first.matches("\"end\"").count(), 5);
    let check = |seeds: std::ops::Range<u64>| {
        for (n, run) in on_page_threads(seeds.map(run_with).collect::<Vec<_>>())
            .into_iter()
            .enumerate()
        {
            let at = run.bytes().zip(first.bytes()).take_while(|(a, b)| a == b);
            let at = at.count().saturating_sub(100);
            assert!(
                run == first,
                "run {n}: {}\nfirst: {}",
                &run[at..run.len().min(at + 400)],
                &first[at..first.len().min(at + 400)]
            );
        }
    };
    check(1..20);
    under_load(|| check(20..40));
}

/// The task that called `fetch()` goes on beside a silent server, and the page gets what it
/// posts; the timers wait.
#[test]
fn a_task_goes_on_beside_a_silent_server() {
    on_page_thread(|| {
        let site = Arc::new(silent_site());
        let mut page = page_in(ClockMode::Virtual, &site);
        evaluate_json(
            &mut page,
            "const work = 'let x = 0; for (let i = 0; i < 3e5; i++) x += i;'; \
             net(`fetch(silent(1)); ${work} postMessage('worked'); setTimeout(() => postMessage('timer'), 50);`); \
             mk(`${work} postMessage('beside');`); 0",
        );
        until(&mut page, "log.length === 2");
        // The order depends on the short loops of `until`.
        assert_eq!(
            evaluate_json(&mut page, "log.sort()"),
            json!(["beside", "worked"])
        );
        assert_eq!(page.worker_threads().requests().0, 1);
        site.release();
        until(&mut page, "log.length === 3");
    });
}

/// While a worker goes on beside a silent server, the page's clock does not pass the next timer
/// of the page.
#[test]
fn the_timers_of_the_page_keep_their_time_beside_a_worker_that_goes_on() {
    on_page_thread(|| {
        let site = Arc::new(silent_site());
        let mut page = page_in(ClockMode::Virtual, &site);
        evaluate_json(
            &mut page,
            "net(`fetch(silent(1)); for (;;);`).onmessage = null; \
             const start = performance.now(); \
             const tick = () => { log.push(performance.now() - start); if (log.length < 3) setTimeout(tick, 5); }; \
             setTimeout(tick, 5); 0",
        );
        until(&mut page, "log.length === 3");
        assert_eq!(log(&mut page), json!([5, 10, 15]));
        site.release();
    });
}

/// An endless worker does not keep the answers from another one, and their page time is the
/// same in each run.
#[test]
fn an_endless_worker_does_not_stop_the_answers() {
    let run_once = || {
        let mut page = page_in(ClockMode::Virtual, &Arc::new(silent_site()));
        evaluate_json(
            &mut page,
            "mk('for (;;);'); net(`(async () => { for (let i = 0; i < 3; i++) { \
               await text('http://a.test/data.txt'); postMessage([i, performance.now()]); } })()`); \
             mk('for (;;);'); 0",
        );
        page.run_event_loop(Duration::from_millis(80), LONG);
        log(&mut page).to_string()
    };
    let runs = on_page_threads(vec![run_once; 12]);
    assert!(
        runs[0].starts_with("[[0,") && runs[0].contains("[2,"),
        "{}",
        runs[0]
    );
    for run in &runs {
        assert_eq!(run, &runs[0]);
    }
}

/// The answers to the calls of one worker come in the order of the calls, although the server
/// answers the first one last, and the clock stands still meanwhile.
#[test]
fn the_answers_come_in_the_order_of_the_calls() {
    on_page_thread(|| {
        let site = Arc::new(silent_site());
        let mut page = page_in(ClockMode::Virtual, &site);
        evaluate_json(
            &mut page,
            "net(`setTimeout(() => { const start = performance.now(); \
                 for (const url of [silent(1), 'http://a.test/data.txt', 'http://a.test/data.txt']) \
                   text(url).then((t) => postMessage([t, Math.round(performance.now() - start)])); \
                 setTimeout(() => postMessage('timer'), 50); }, 5)`); 0",
        );
        until_silent(&mut page, &site, 1);
        wait_for("the other answers", || {
            page.worker_threads().requests().0 == 1
        });
        for _ in 0..5 {
            turn(&mut page);
        }
        assert_eq!(log(&mut page), json!([]));
        site.release();
        until(&mut page, "log.length === 4");
        assert_eq!(
            log(&mut page),
            json!([["late", 0], ["data", 0], ["data", 0], "timer"])
        );
    });
}

// ----- Late answers -----

/// A site with slow replay rules.
struct Slow(Site, SlowRules);

impl Fetcher for Slow {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.0.fetch(request)
    }

    fn slow_rules(&self) -> Option<&SlowRules> {
        Some(&self.1)
    }
}

fn slow_site() -> Arc<Slow> {
    let rules = ["delay=300,match=slow", "stall,match=never"];
    let rules = rules.map(|rule| SlowRule::parse(rule).unwrap());
    let site = silent_site()
        .with("/slow.txt", "slow")
        .with("/slow.js", "log.push('slow')")
        .with("/never.txt", "never");
    Arc::new(Slow(site, SlowRules::new(rules.to_vec()).unwrap()))
}

/// A late answer comes after its time on the clock of the worker, for each kind of call; the
/// timers of the worker go on beside an asynchronous one. The limits of time count in the same
/// time.
#[test]
fn late_answers_take_page_time() {
    on_page_thread(|| {
        let mut page = open_in(ClockMode::Virtual, slow_site(), PAGE);
        evaluate_json(&mut page, SETUP);
        let source = format!(
            "{HELPERS} var log = []; let last = performance.now(); \
             const took = () => {{ const now = performance.now(), ms = Math.round(now - last); last = now; return ms; }}; \
             (async () => {{ \
               const t = setInterval(() => log.push('timer'), 100); \
               log.push(await text('http://a.test/slow.txt'), took()); clearInterval(t); \
               log.push(sync('http://a.test/slow.txt'), took()); \
               importScripts('http://a.test/slow.js'); log.push(took()); \
               const x = new XMLHttpRequest(); x.timeout = 200; x.open('GET', 'http://a.test/slow.txt', false); \
               log.push(T(() => x.send()), took()); \
               log.push(await fetch('http://a.test/slow.txt', {{signal: AbortSignal.timeout(100)}}).catch((e) => e.name), took()); \
               postMessage(log); }})()"
        );
        let source = serde_json::to_string(&source).unwrap();
        evaluate_json(&mut page, &format!("mk({source}); 0"));
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        assert_eq!(
            log(&mut page),
            json!([[
                "timer",
                "timer",
                "timer",
                "slow",
                300,
                "slow",
                300,
                "slow",
                300,
                "TimeoutError",
                200,
                "TimeoutError",
                100
            ]])
        );
    });
}

/// The script of a worker can be late too, and the page goes on meanwhile. An answer that never
/// comes is no work: the page is idle, and the clock goes on, in both kinds of time.
#[test]
fn an_answer_that_never_comes_is_no_work() {
    for mode in BOTH {
        on_page_thread(move || {
            let mut page = open_in(mode, slow_site(), PAGE);
            evaluate_json(&mut page, SETUP);
            let source = serde_json::to_string(&format!(
                "{HELPERS} text('http://a.test/never.txt').then(postMessage); postMessage('asks');"
            ))
            .unwrap();
            let waits = serde_json::to_string(&format!(
                "{HELPERS} postMessage('waits'); sync('http://a.test/never.txt'); postMessage('late');"
            ))
            .unwrap();
            evaluate_json(
                &mut page,
                &format!(
                    "var all = [mk({source}), mk({waits})]; setTimeout(() => log.push('page'), 200); \
                          const start = performance.now(), w = new Worker('/slow.js'); w.onerror = () => log.push(performance.now() - start >= 300); 0"
                ),
            );
            until(&mut page, "log.length === 4");
            assert!(page.wait_until_idle(Duration::ZERO, LONG));
            assert_eq!(
                evaluate_json(&mut page, "log.map(String).sort()"),
                json!(["asks", "page", "true", "waits"])
            );
            evaluate_json(&mut page, "for (const w of all) w.terminate(); 0");
            wait_for("the threads", || {
                turn(&mut page);
                page.worker_threads().count() <= 1
            });
        });
    }
}
