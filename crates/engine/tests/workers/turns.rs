//! Workers in virtual time (ADR 0057 section 10): they take turns with the page in the order
//! of the page time, so each run gives the same result.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swb_engine::{ClockMode, Page, Url, WorkerLimits};
use swb_net::{Fetcher, NetError, ReplayFetcher, Request, Response};

use super::super::{evaluate_json, open_in};
use super::threads::{LONG, PAGE, SETUP, Site, until, wait_for};
use crate::common::{click, on_page_thread, on_page_threads};

/// A page of `site` in virtual time, with the helpers of the tests.
fn page_of(site: Arc<dyn Fetcher>) -> Page {
    let mut page = open_in(ClockMode::Virtual, site, PAGE);
    evaluate_json(&mut page, SETUP);
    page
}

/// Runs `test` with an empty page in virtual time.
fn with_page(test: impl FnOnce(&mut Page) + Send + 'static) {
    on_page_thread(move || test(&mut page_of(Arc::new(Site::new("")))));
}

/// Runs the page for `ms` of page time.
fn run(page: &mut Page, ms: u64) {
    let start = Instant::now();
    page.run_event_loop(Duration::from_millis(ms), LONG);
    assert!(start.elapsed() < LONG, "the loop did not end");
}

fn log(page: &mut Page) -> Value {
    evaluate_json(page, "log")
}

/// Busy threads beside `test`, twice as many as the machine has cores.
pub(crate) fn under_load<R>(test: impl FnOnce() -> R) -> R {
    let stop = AtomicBool::new(false);
    let cores = std::thread::available_parallelism().map_or(8, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..cores * 2 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        let result = test();
        stop.store(true, Ordering::Relaxed);
        result
    })
}

// ----- The order -----

/// Four workers that post, sleep and work for different times, with ports to each other, and
/// a page with timers, frames and long tasks. Everything that a script can see of the order
/// and of the time is in the log.
const FOUR_WORKERS: &str = r#"
    const source = `
        const log = []; let peer = null, left = 40;
        const work = (n) => { let x = 0; for (let i = 0; i < n; i++) x += i; return x; };
        const say = (what) => { log.push([what, performance.now()]); postMessage([name, what, performance.now(), Date.now()]); };
        const step = () => {
            work(997 * (name.charCodeAt(0) - 96) * (left % 7));
            say('step ' + left);
            if (peer) peer.postMessage(left);
            if (--left > 0) setTimeout(step, left % 3); else postMessage({log});
        };
        onmessage = (e) => {
            if (e.ports.length) { peer = e.ports[0]; peer.onmessage = (m) => { work(5000 * m.data % 60000); say('peer ' + m.data); }; return; }
            say('page ' + e.data); Promise.resolve().then(() => say('microtask'));
        };
        step();
        work(150000);
        say('script');`;
    const all = ['a', 'b', 'c', 'd'].map((name) => {
        const w = mk(source, {name});
        w.onmessage = (e) => { log.push(e.data, performance.now()); if (log.length % 10 === 0) w.postMessage(log.length); };
        return w;
    });
    for (const [i, j] of [[0, 1], [2, 3]]) {
        const c = new MessageChannel();
        all[i].postMessage(0, [c.port1]); all[j].postMessage(0, [c.port2]);
    }
    let frames = 0;
    const frame = () => { log.push(['frame', performance.now()]); all[frames % 4].postMessage('frame'); if (++frames < 10) requestAnimationFrame(frame); };
    requestAnimationFrame(frame);
    let ticks = 0;
    const timer = setInterval(() => { let x = 0; for (let i = 0; i < 400000; i++) x += i; log.push(['tick', performance.now()]); if (++ticks === 12) clearInterval(timer); }, 11);
    setTimeout(() => { all[3].terminate(); log.push('terminated'); mk('postMessage("new")'); }, 60);
    0"#;

fn four_workers() -> String {
    let mut page = page_of(Arc::new(Site::new("")));
    evaluate_json(&mut page, FOUR_WORKERS);
    run(&mut page, 400);
    log(&mut page).to_string()
}

/// The same log in 50 runs: one at a time, many at once, and beside busy threads.
#[test]
fn fifty_runs_of_four_workers_give_the_same_log() {
    let first = on_page_thread(four_workers);
    for part in ["frame", "peer ", "microtask", "terminated", "\"new\""] {
        assert!(first.contains(part), "no {part} in {first}");
    }
    let check = |runs: Vec<String>| {
        for (n, run) in runs.into_iter().enumerate() {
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
    for _ in 0..4 {
        check(vec![on_page_thread(four_workers)]);
    }
    check(on_page_threads(vec![four_workers; 20]));
    under_load(|| check(on_page_threads(vec![four_workers; 25])));
}

/// With equal times the page goes first, then the workers in the order of their
/// constructors, also those that waited for a thread; a worker of the queue starts at the
/// time at which the thread got free.
#[test]
fn the_order_of_the_constructors_decides() {
    let order = || {
        let mut page = page_of(Arc::new(Site::new("")));
        page.set_worker_limits(WorkerLimits {
            threads: 3,
            ..WorkerLimits::default()
        });
        evaluate_json(
            &mut page,
            "for (let i = 0; i < 12; i++) { \
               mk(`postMessage('${i} up'); setTimeout(() => { postMessage('${i} ' + performance.now()); \
                  if (${i} !== 1) close(); }, 10)`); } 0",
        );
        run(&mut page, 200);
        assert_eq!(page.worker_threads().count(), 1);
        log(&mut page)
    };
    let log = on_page_thread(order);
    let ups: Vec<_> = log
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l.as_str()?.strip_suffix(" up"))
        .collect();
    let numbers: Vec<_> = (0..12).map(|n| n.to_string()).collect();
    assert_eq!(ups, numbers);
    assert_eq!(log.as_array().unwrap().len(), 24);
    for run in on_page_threads(vec![order; 8]) {
        assert_eq!(run, log);
    }
}

/// A worker of the queue starts at the time at which the thread got free, not at the time of
/// its constructor. Its own `performance.now()` counts from its start.
#[test]
fn a_worker_of_the_queue_starts_when_the_thread_is_free() {
    with_page(|page| {
        page.set_worker_limits(WorkerLimits {
            threads: 1,
            ..WorkerLimits::default()
        });
        evaluate_json(
            page,
            "const start = performance.now(); \
             const make = (source) => mk(source).onmessage = (e) => log.push([e.data, Math.round(performance.now() - start)]); \
             make('setTimeout(() => { postMessage(\"first\"); close(); }, 10)'); \
             make('postMessage(Math.round(performance.now())); setTimeout(() => { postMessage(1); close(); }, 5)'); \
             make('postMessage(2)'); 0",
        );
        run(page, 100);
        assert_eq!(log(page), json!([["first", 10], [0, 10], [1, 15], [2, 15]]));
    });
}

/// A message to another worker ends the turn of its sender: the receiver, which has nothing
/// to do before, handles it before what the sender does later in the same task. A timer of
/// the sender starts the task, so that nothing of the page ends the turn.
#[test]
fn a_message_between_workers_comes_before_the_rest_of_the_task() {
    with_page(|page| {
        evaluate_json(
            page,
            "const a = mk('onmessage = (e) => setTimeout(() => { e.ports[0].postMessage(0); \
                             let x = 0; for (let i = 0; i < 2e6; i++) x += i; console.log(\"sender\"); }, 20)'); \
             const b = mk('onmessage = (e) => { e.ports[0].onmessage = () => console.log(\"receiver\"); }'); \
             const c = new MessageChannel(); a.postMessage(0, [c.port1]); b.postMessage(0, [c.port2]); 0",
        );
        run(page, 100);
        let lines: Vec<_> = page
            .console_messages()
            .iter()
            .map(|message| message.text.clone())
            .collect();
        assert_eq!(lines, ["receiver", "sender"]);
    });
}

/// A message that a worker posts while the page is in a long task comes to its place among
/// the timers of the page, and the page does not jump past a message on its way.
#[test]
fn messages_and_timers_come_in_the_order_of_the_page_time() {
    with_page(|page| {
        evaluate_json(
            page,
            "var w = mk('onmessage = (e) => { setTimeout(() => postMessage(e.data), e.data); }'); \
             for (const ms of [30, 10, 50, 20, 40]) w.postMessage(ms); \
             for (const ms of [5, 15, 25, 35, 45, 55]) setTimeout(() => log.push('page ' + ms), ms); 0",
        );
        run(page, 100);
        assert_eq!(
            log(page),
            json!([
                "page 5", 10, "page 15", 20, "page 25", 30, "page 35", 40, "page 45", 50, "page 55"
            ])
        );
        // An answer takes page time, not the next timer.
        evaluate_json(
            page,
            "log = []; w.postMessage(0); setTimeout(() => log.push('timer'), 1000); 0",
        );
        run(page, 1100);
        assert_eq!(log(page), json!([0, "timer"]));
    });
}

/// A promise that only a timer of a worker settles: the page has nothing to do itself and
/// goes on with its worker. It is idle when the workers only wait.
#[test]
fn the_page_follows_its_workers() {
    with_page(|page| {
        let value = evaluate_json(
            page,
            "new Promise((done) => { mk('setTimeout(() => postMessage(\"timer\"), 5000)').onmessage = \
               (e) => done([e.data, performance.now() >= 5000, performance.now() < 5020]); })",
        );
        assert_eq!(value, json!(["timer", true, true]));
        evaluate_json(
            page,
            "mk('onmessage = (e) => { let x = 0; for (let i = 0; i < 3e6; i++) x += i; postMessage(e.data); }').postMessage(7); \
             mk('setInterval(() => {}, 100)'); 0",
        );
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        assert_eq!(log(page), json!([7]));
        assert!(page.is_idle(Duration::ZERO));
    });
}

// ----- Endless workers -----

/// Endless workers do not stop the page: its timers come at their times, and what the workers
/// post comes between.
#[test]
fn the_page_goes_on_beside_endless_workers() {
    with_page(|page| {
        evaluate_json(
            page,
            "for (let i = 0; i < 3; i++) \
               mk(`let n = 0; for (;;) if (++n % 200000 === 0) postMessage(${i});`); \
             var times = []; const t = setInterval(() => times.push(Math.round(performance.now())), 5); 0",
        );
        let start = evaluate_json(page, "performance.now()").as_f64().unwrap();
        run(page, 30);
        let end = evaluate_json(page, "performance.now()").as_f64().unwrap();
        assert!((30.0..31.5).contains(&(end - start)), "{start} {end}");
        let count = |page: &mut Page, i: u32| {
            evaluate_json(page, &format!("log.filter((n) => n === {i}).length"))
                .as_u64()
                .unwrap()
        };
        let counts: Vec<u64> = (0..3).map(|i| count(page, i)).collect();
        assert!(counts.iter().all(|&n| (15..=40).contains(&n)), "{counts:?}");
        let times = evaluate_json(page, "times.length").as_u64().unwrap();
        assert!((5..=7).contains(&times), "{times}");
        assert!(!page.is_idle(Duration::ZERO));
        let before = log(page).as_array().unwrap().len();
        run(page, 5);
        assert!(log(page).as_array().unwrap().len() > before);
    });
}

/// The real time of a run ends it beside an endless worker, in each kind of loop, and the
/// page answers after it.
#[test]
fn the_timeout_of_a_run_holds() {
    with_page(|page| {
        evaluate_json(page, "var clicks = 0; mk('for (;;);'); mk('for (;;);'); 0");
        let short = Duration::from_millis(50);
        let start = Instant::now();
        page.run_event_loop(Duration::from_secs(100_000), short);
        assert!(!page.wait_until_idle(Duration::ZERO, short));
        let never = page.evaluate_with_timeout(
            "new Promise(() => {})",
            swb_engine::JsonForm::Strict,
            short,
        );
        assert!(matches!(never, Some(swb_engine::Evaluation::Error(_))));
        // Not a measurement: each would take for ever.
        assert!(start.elapsed() < LONG);
        assert_eq!(evaluate_json(page, "clicks + 1"), json!(1));
        // The workers go on in the next loop.
        evaluate_json(page, "mk('postMessage(1)'); 0");
        run(page, 2);
        assert_eq!(log(page), json!([1]));
    });
}

/// 130 endless workers and a limit of 128 threads: those of the queue do not hold the clock,
/// and the page answers input.
#[test]
fn the_queue_does_not_stop_the_clock() {
    on_page_thread(|| {
        let mut page = page_of(Arc::new(Site::new("<button id=b>b</button>")));
        evaluate_json(
            &mut page,
            "var clicks = 0; document.getElementById('b').onclick = () => clicks++; \
             for (let i = 0; i < 130; i++) mk('postMessage(1); for (;;);'); 0",
        );
        let threads = page.worker_threads();
        assert_eq!((threads.count(), threads.queued()), (128, 2));
        run(&mut page, 3);
        click(&mut page, "b");
        assert_eq!(
            evaluate_json(&mut page, "[clicks, log.length]"),
            json!([1, 128])
        );
        drop(page);
        wait_for("the threads", || threads.count() == 0);
    });
}

// ----- The ends -----

/// The states of a worker, with the page time after which it is in it.
const STATES: [(&str, &str, u64); 8] = [
    ("starts", "for (;;);", 0),
    ("in a loop", "for (;;);", 2),
    ("in a loop that posts", "for (;;) postMessage(1);", 1),
    ("waits for mail", "onmessage = () => postMessage(2);", 2),
    (
        "waits for a timer",
        "setInterval(() => postMessage(3), 1);",
        3,
    ),
    (
        "in endless microtasks",
        "const f = () => Promise.resolve().then(f); f();",
        2,
    ),
    (
        "catches everything",
        "for (;;) { try { for (;;); } catch {} finally { for (;;); } }",
        2,
    ),
    ("closes", "postMessage(4); close(); for (;;);", 2),
];

/// `terminate()` in each state of a worker: nothing of it comes afterwards, the thread ends
/// in its turn, and the other worker and the page go on.
#[test]
fn terminate_in_each_state() {
    with_page(|page| {
        evaluate_json(
            page,
            "var echo = mk('onmessage = (e) => postMessage(e.data)'); 0",
        );
        run(page, 1);
        for (state, script, ms) in STATES {
            let source = serde_json::to_string(script).unwrap();
            evaluate_json(page, &format!("var w = mk({source}); 0"));
            if ms > 0 {
                run(page, ms);
            }
            evaluate_json(
                page,
                "w.terminate(); w.postMessage(0); w.terminate(); log = []; echo.postMessage('on'); 0",
            );
            // What was posted before the end is thousands of tasks without an object.
            until(page, "log.length === 1");
            run(page, 5);
            assert_eq!(log(page), json!(["on"]), "{state}");
            assert_eq!(page.worker_threads().count(), 1, "{state}");
        }
        // In the queue, and while the script loads.
        page.set_worker_limits(WorkerLimits {
            threads: 2,
            ..WorkerLimits::default()
        });
        evaluate_json(
            page,
            "log = []; var first = mk('for (;;);'); var second = mk('postMessage(1)'), third = mk('postMessage(2)'); \
             second.terminate(); 0",
        );
        run(page, 2);
        assert_eq!(log(page), json!([]));
        evaluate_json(page, "first.terminate()");
        run(page, 2);
        assert_eq!(log(page), json!([2]));
    });
}

/// The end of the document, and of the page, in each state, also during a turn that the page
/// does not wait for any more. No thread is left.
#[test]
fn the_end_of_a_document_and_of_the_page_in_each_state() {
    let make = |page: &mut Page| {
        for (_, script, _) in STATES {
            let source = serde_json::to_string(script).unwrap();
            evaluate_json(page, &format!("mk({source}); 0"));
        }
        evaluate_json(page, "new Worker('/silent.js'); 0");
    };
    on_page_threads(
        (0..6)
            .map(|way| {
                move || {
                    let site = Arc::new(
                        Site::new("").with("/next.html", "<!DOCTYPE html><title>next</title>"),
                    );
                    let mut page = page_of(Arc::clone(&site) as Arc<dyn Fetcher>);
                    if way % 2 == 0 {
                        page.set_worker_limits(WorkerLimits {
                            threads: 5,
                            ..WorkerLimits::default()
                        });
                    }
                    make(&mut page);
                    let threads = page.worker_threads();
                    // The silent server stops the clock, so the loop ends with its timeout.
                    if way >= 2 {
                        page.run_event_loop(Duration::from_millis(3), Duration::from_millis(100));
                    }
                    if way < 4 {
                        page.navigate(Url::parse("http://a.test/next.html").unwrap());
                        assert!(page.wait_until_loaded(LONG));
                        assert_eq!(page.title(), "next");
                        // The first loop can end before the workers had their last turns.
                        page.run_event_loop(Duration::from_millis(5), LONG);
                        assert_eq!((threads.count(), threads.queued()), (0, 0), "{way}");
                    }
                    drop(page);
                    wait_for("the threads", || threads.count() == 0);
                    assert_eq!(threads.queued(), 0);
                    site.release();
                }
            })
            .collect::<Vec<_>>(),
    );
}

/// The limit of the heap, and the limits of the page's own scripts, end workers in their
/// turns.
#[test]
fn the_limits_end_workers() {
    with_page(|page| {
        page.set_worker_limits(WorkerLimits {
            heap: 48 << 20,
            ..WorkerLimits::default()
        });
        evaluate_json(
            page,
            "var echo = mk('onmessage = (e) => postMessage(e.data)'); \
             var full = mk('postMessage(\"filling\"); const keep = []; for (;;) keep.push(new Array(1000).fill(1.5))'); 0",
        );
        run(page, 200);
        assert_eq!(log(page), json!(["filling", "error (plain)"]));
        evaluate_json(page, "full.postMessage(1); echo.postMessage('on'); 0");
        run(page, 5);
        assert_eq!(log(page)[2], json!("on"));
        assert_eq!(page.worker_threads().count(), 1);
        // The end of the page's runtime.
        page.script_runtime_mut().unwrap().set_heap_limit(20 << 20);
        let _ = page.evaluate(
            "mk('for (;;);'); for (const keep = []; ;) keep.push(new Array(1000).fill(1.5))",
            swb_engine::JsonForm::Strict,
        );
        assert!(!page.has_script_runtime());
        run(page, 5);
        assert_eq!(page.worker_threads().count(), 0);
    });
}

/// A `Worker` that no script can reach: its worker ends when it has nothing to do, after its
/// quiet time (in page time) if it has a port.
#[test]
fn a_released_worker_ends_in_its_turn() {
    with_page(|page| {
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var c = new MessageChannel(); c.port1.onmessage = (e) => log.push(e.data); \
             { const url = URL.createObjectURL(new Blob([`onmessage = (e) => { \
                 const port = e.ports[0]; globalThis.own = new MessageChannel(); \
                 port.onmessage = () => { port.postMessage('forgets'); port.close(); own = null; }; \
                 port.postMessage('up'); }`])); \
               new Worker(url).postMessage(0, [c.port2]); \
               const idle = URL.createObjectURL(new Blob(['onmessage = () => {}'])); \
               for (let i = 0; i < 3; i++) new Worker(idle); } 0",
        );
        run(page, 10);
        assert_eq!(log(page), json!(["up"]));
        assert_eq!(threads.count(), 4);
        page.collect_all_runtimes();
        run(page, 1500);
        assert_eq!(threads.count(), 1, "the ports keep the worker");
        evaluate_json(page, "c.port1.postMessage(0)");
        run(page, 1500);
        assert_eq!(log(page), json!(["up", "forgets"]));
        assert_eq!(threads.count(), 0);
    });
}

/// `new Worker` in a worker does nothing yet (step 3.6 of M22), and the worker goes on.
#[test]
fn a_worker_of_a_worker_does_nothing_yet() {
    with_page(|page| {
        evaluate_json(
            page,
            "mk(`const w = new Worker(URL.createObjectURL(new Blob(['postMessage(1)']))); \
                 w.onmessage = w.onerror = () => postMessage('inner'); w.postMessage(1); w.terminate(); \
                 setTimeout(() => postMessage('outer'), 50);`); 0",
        );
        run(page, 100);
        assert_eq!(log(page), json!(["outer"]));
    });
}

// ----- The network -----

/// A server whose answers take a different real time in each run.
struct Uneven {
    site: Site,
    next: AtomicU64,
}

impl Fetcher for Uneven {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let n = self
            .next
            .fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed);
        if request.url.path().starts_with("/w") {
            std::thread::sleep(Duration::from_micros((n >> 32) % 5000));
        }
        self.site.fetch(request)
    }
}

/// Workers whose scripts come from the network: the clock stands still meanwhile, and the
/// order does not depend on the order of the answers.
#[test]
fn the_order_of_the_answers_does_not_matter() {
    let run_with = |seed: u64| {
        move || {
            let script = "postMessage([name, performance.now()]); \
                          setTimeout(() => postMessage([name, 'later', performance.now()]), 3); \
                          onmessage = (e) => postMessage([name, e.data]);";
            let site = Uneven {
                site: Site::new("").with("/w1.js", script).with(
                    "/w2.js",
                    &format!("let x = 0; for (let i = 0; i < 1e5; i++) x++; {script}"),
                ),
                next: AtomicU64::new(seed.wrapping_mul(0x2545_f491_4f6c_dd1d)),
            };
            let mut page = page_of(Arc::new(site));
            evaluate_json(
                &mut page,
                "for (let i = 0; i < 12; i++) { \
                   const w = new Worker(i % 5 === 4 ? '/w-missing.js' : '/w' + (1 + i % 2) + '.js?' + i, {name: 'n' + i}); \
                   w.onmessage = (e) => log.push(e.data, performance.now()); \
                   w.onerror = () => log.push('error ' + i, performance.now()); w.postMessage('hi ' + i); } \
                 let n = 0; const t = setInterval(() => { log.push('tick', performance.now()); if (++n === 5) clearInterval(t); }, 1); 0",
            );
            run(&mut page, 30);
            assert_eq!(page.worker_threads().count(), 10);
            log(&mut page).to_string()
        }
    };
    let first = on_page_thread(run_with(0));
    assert!(
        first.contains("\"later\"") && first.contains("error 4"),
        "{first}"
    );
    for run in on_page_threads((1..17).map(run_with).collect::<Vec<_>>()) {
        assert_eq!(run, first);
    }
}

/// A worker that waits for a silent server: the clock does not jump, the due tasks of the
/// page run, the timeout of the run ends it, and the page is not idle. `terminate()` ends
/// the worker, and the time goes on.
#[test]
fn a_silent_server_stops_the_clock_and_not_the_page() {
    on_page_thread(|| {
        let site = Arc::new(Site::new("").with("/silent.js", "postMessage('late')"));
        let mut page = page_of(Arc::clone(&site) as Arc<dyn Fetcher>);
        evaluate_json(
            &mut page,
            "var w = new Worker('silent.js'); w.onmessage = (e) => log.push(e.data); \
             const c = new MessageChannel(); c.port1.onmessage = () => log.push('due'); c.port2.postMessage(0); \
             setTimeout(() => log.push('timer'), 50); 0",
        );
        let short = Duration::from_millis(50);
        // On a machine under load the thread of the worker can start after the first loops.
        wait_for("no request", || {
            page.run_event_loop(Duration::from_millis(100), short);
            site.silent_now() == 1
        });
        assert_eq!(log(&mut page), json!(["due"]));
        assert!(!page.wait_until_idle(Duration::ZERO, short));
        evaluate_json(&mut page, "w.terminate()");
        run(&mut page, 100);
        assert_eq!(log(&mut page), json!(["due", "timer"]));
        assert_eq!(page.worker_threads().count(), 0);
        // The same with an answer.
        evaluate_json(
            &mut page,
            "w = new Worker('silent.js?2'); w.onmessage = (e) => log.push(e.data); 0",
        );
        site.release();
        run(&mut page, 100);
        assert_eq!(log(&mut page), json!(["due", "timer", "late"]));
    });
}

/// A page that always has something to do does not keep the answer from its worker.
#[test]
fn a_busy_page_does_not_starve_a_worker_that_loads() {
    on_page_thread(|| {
        let site = Arc::new(Site::new("").with("/w.js", "postMessage('up')"));
        let mut page = page_of(site);
        let value = evaluate_json(
            &mut page,
            "new Promise((done) => { let up = false; const c = new MessageChannel(); \
               new Worker('w.js').onmessage = () => { up = true; done(performance.now() < 1000); }; \
               c.port1.onmessage = () => { let x = 0; for (let i = 0; i < 20000; i++) x += i; if (!up) c.port2.postMessage(0); }; \
               c.port2.postMessage(0); })",
        );
        assert_eq!(value, json!(true));
    });
}

// ----- Frames, and the real page -----

/// The workers of a page that loads, of a frame of the same origin and of one of another
/// origin (a runtime of its own) are in one table.
#[test]
fn the_workers_of_all_frames_take_turns() {
    let make = |name: &str| {
        format!(
            "<script>const w = new Worker('data:text/javascript,' + encodeURIComponent(`let n = 0; const t = setInterval(() => {{ \
               postMessage('{name} ' + performance.now()); if (++n === 5) clearInterval(t); }}, 2)`)); \
             w.onmessage = (e) => top.postMessage(e.data, '*');</script>"
        )
    };
    let run_once = move || {
        let body = format!(
            "<script>var seen = []; onmessage = (e) => seen.push([e.data, performance.now()]);</script>\
             <iframe src=same.html></iframe><iframe sandbox=allow-scripts src=other.html></iframe>{}",
            make("top")
        );
        let site = Site::new(&body)
            .with("/same.html", &make("same"))
            .with("/other.html", &make("other"));
        let mut page = page_of(Arc::new(site));
        assert_eq!(page.runtime_count(), 2);
        run(&mut page, 50);
        let seen = evaluate_json(&mut page, "seen");
        assert_eq!(seen.as_array().unwrap().len(), 15, "{seen}");
        seen.to_string()
    };
    let first = on_page_thread(run_once);
    for name in ["top ", "same ", "other "] {
        assert_eq!(first.matches(name).count(), 5);
    }
    // The documents come from the network, so only the parts of each worker are the same.
    drop(on_page_threads(vec![run_once; 4]));
}

/// The challenge page of git.kernel.org (local fixture; skipped without it) in virtual time:
/// its two workers hash (with `crypto.subtle.digest` since M22 step 4) and end, the page goes
/// to the address of its answer, and two runs are equal: the same nonce after the same page
/// time.
#[test]
fn the_challenge_page_in_virtual_time() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/js/git-kernel-org-challenge");
    if !dir.join("fixture.json").exists() {
        eprintln!("skipped: no {}", dir.display());
        return;
    }
    let run_once = move || {
        let site = Arc::new(ReplayFetcher::load(&dir).unwrap());
        let mut page = open_in(ClockMode::Virtual, site, "https://git.kernel.org/");
        let threads = page.worker_threads();
        let answered = |page: &Page| page.url().is_some_and(|url| url.path().ends_with(PASS));
        // In steps of 1 ms of page time: about 6 ms until the answer (205,090 hashes).
        let mut most = 0;
        for _ in 0..1000 {
            most = most.max(threads.count());
            if answered(&page) && threads.count() == 0 {
                break;
            }
            run(&mut page, 1);
        }
        assert_eq!(most, 2, "both workers hash");
        assert!(answered(&page), "{:?}", page.url());
        assert_eq!(threads.count(), 0);
        page.url().unwrap().to_string()
    };
    let runs = on_page_threads(vec![run_once.clone(), run_once]);
    assert!(runs[0].contains("nonce="), "{}", runs[0]);
    assert_eq!(runs[0], runs[1]);
}

/// The path of the answer of the challenge page.
const PASS: &str = "/.within.website/x/cmd/anubis/api/pass-challenge";
