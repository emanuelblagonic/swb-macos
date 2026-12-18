//! Module workers, `import()` and nested workers (M22 step 3.6, ADR 0057 sections 4, 7 to 10): the
//! order in virtual time, the end of a tree of workers in each state of its loads, and the
//! limits of the depth and of the threads. What a script sees of the calls is in the probe
//! cases (`tools/probes/workers-graphs.json`).

use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use serde_json::json;
use swb_engine::{ClockMode, Url, WorkerLimits};
use swb_net::Fetcher;

use super::super::{evaluate_json, open_in};
use super::network::{
    BOTH, Uneven, in_both_modes, log, page_in, turn, until, until_silent, wait_for_no_request,
};
use super::threads::{LONG, PAGE, SETUP, Site, wait_for};
use super::turns::under_load;
use crate::common::{on_page_thread, on_page_threads};

/// A site with a graph of modules, a classic script with a library, children of each kind, and
/// the silent server of the tests.
fn site() -> Site {
    Site::new("")
        .with("/silent.txt", "late")
        .with("/silent-mod.js", "export const late = 1;")
        .with("/silent.js", "var late = 1;")
        .with("/data.txt", "data")
        .with("/next.html", "<!DOCTYPE html><title>next</title>")
        .with(
            "/root.js",
            "import {a} from './a.js'; import {b} from './b.js';
             const say = (what) => postMessage([name, what, performance.now()]);
             say('root ' + a + b);
             const k1 = new Worker('/kid.js', {type: 'module', name: name + '1'});
             k1.onmessage = (e) => say(['from kid', e.data]);
             const k2 = new Worker('/kid-classic.js', {name: name + '2'});
             k2.onmessage = (e) => say(['from kid2', e.data]);
             const late = await import('./late.js');
             say('late ' + late.x);
             onmessage = (e) => { say('page ' + e.data); k1.postMessage(e.data); };
             let t = 0;
             const timer = setInterval(() => { say('timer ' + t); if (++t === 5) clearInterval(timer); }, 2);",
        )
        .with("/a.js", "import {c} from './c.js'; export const a = 'a' + c;")
        .with(
            "/b.js",
            "import {c} from './c.js'; import {d} from './d.js'; export const b = 'b' + c + d;",
        )
        .with("/c.js", "export const c = 'c';")
        .with("/d.js", "export const d = 'd';")
        .with("/late.js", "import {d} from './d.js'; export const x = 'late' + d;")
        .with(
            "/kid.js",
            "import {d} from './d.js'; postMessage('kid ' + d);
             onmessage = (e) => postMessage('kid got ' + e.data);
             const g = new Worker('/grandkid.js'); g.onmessage = (e) => postMessage('grand ' + e.data);",
        )
        .with(
            "/kid-classic.js",
            "importScripts('/lib.js'); postMessage('kid2 ' + lib);
             const x = new XMLHttpRequest(); x.open('GET', '/data.txt', false); x.send();
             postMessage(x.responseText);
             import('/d.js').then((m) => postMessage('dyn ' + m.d));",
        )
        .with("/lib.js", "var lib = 'lib';")
        .with(
            "/grandkid.js",
            "postMessage('g'); fetch('/data.txt').then((r) => r.text()).then((t) => postMessage('g ' + t));",
        )
        .with(
            "/child-sync.js",
            "var x = new XMLHttpRequest(); x.open('GET', 'http://a.test/silent.txt?child', false); x.send(); postMessage('late');",
        )
        .with(
            "/mid.js",
            "new Worker('http://a.test/child-sync.js');",
        )
        .with("/idle.js", "onmessage = () => {};")
}

/// Three roots of module graphs, each with a module child, a classic child and a grandchild,
/// timers and messages with the page. The log has everything that a script can see of the order
/// and of the time.
const THREE_ROOTS: &str = r"
    for (const name of ['a', 'b', 'c']) {
        const w = new Worker('/root.js', {type: 'module', name});
        w.onmessage = (e) => { log.push(e.data, performance.now()); if (log.length % 12 === 0) w.postMessage(log.length); };
    }
    let ticks = 0;
    const timer = setInterval(() => { log.push(['tick', performance.now()]); if (++ticks === 10) clearInterval(timer); }, 3);
    0";

/// The same log in each of 30 runs, whatever the server and the machine do: the answers of
/// the modules of all workers and the children that they start have the order of the table.
#[test]
fn the_network_does_not_decide_the_order_of_modules() {
    let run_with = |seed: u64| {
        move || {
            let site = Uneven {
                site: site(),
                next: AtomicU64::new(seed.wrapping_mul(0x2545_f491_4f6c_dd1d)),
            };
            let mut page = open_in(ClockMode::Virtual, Arc::new(site), PAGE);
            evaluate_json(&mut page, SETUP);
            evaluate_json(&mut page, THREE_ROOTS);
            page.run_event_loop(Duration::from_millis(100), LONG);
            log(&mut page).to_string()
        }
    };
    let first = on_page_thread(run_with(0));
    for part in [
        "root acbcd",
        "kid d",
        "kid2 lib",
        "dyn d",
        "late lated",
        "grand g data",
        "kid got",
        "tick",
    ] {
        assert!(first.contains(part), "no {part} in {first}");
    }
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
    check(1..15);
    under_load(|| check(15..30));
}

/// Runs the page until no thread of its workers is left (in virtual time the threads end in
/// their turns).
fn no_thread(page: &mut swb_engine::Page, threads: &swb_engine::WorkerThreads) {
    wait_for("the threads of the workers do not end", || {
        turn(page);
        threads.count() == 0
    });
    assert_eq!(threads.queued(), 0);
}

// ----- The ends -----

/// The states of a tree of workers: its script (a module worker from a Blob URL unless the
/// state says another), the number of the requests at the silent server then, and the number of
/// the threads.
const STATES: [(&str, &str, usize, usize); 8] = [
    (
        "a module of the graph waits",
        "M import 'http://a.test/silent-mod.js?1'; postMessage('late');",
        1,
        1,
    ),
    (
        "more modules than places wait",
        "M import 'http://a.test/silent-mod.js?1'; import 'http://a.test/silent-mod.js?2';
         import 'http://a.test/silent-mod.js?3'; import 'http://a.test/silent-mod.js?4';
         import 'http://a.test/silent-mod.js?5'; import 'http://a.test/silent-mod.js?6';
         postMessage('late');",
        4,
        1,
    ),
    (
        "an import() waits",
        "import('http://a.test/silent-mod.js?1').then(() => postMessage('late'));",
        1,
        1,
    ),
    (
        "an import() waits in a module with a top-level await",
        "M await import('http://a.test/silent-mod.js?1'); postMessage('late');",
        1,
        1,
    ),
    (
        "the module of a child waits",
        "new Worker('http://a.test/silent-mod.js?1', {type: 'module'}).onmessage = () => postMessage('late');",
        1,
        2,
    ),
    (
        "a child waits in a synchronous request",
        "new Worker('http://a.test/child-sync.js').onmessage = (e) => postMessage(e.data);",
        1,
        2,
    ),
    (
        "a grandchild waits in a synchronous request, the others run",
        "new Worker('http://a.test/mid.js').onmessage = (e) => postMessage(e.data);",
        1,
        3,
    ),
    (
        "the parent has closed while its child waits",
        "new Worker('http://a.test/child-sync.js'); onmessage = () => close();",
        1,
        2,
    ),
];

/// The source and the options of the worker of a state.
fn of_state(script: &str) -> (String, &'static str) {
    match script.strip_prefix("M ") {
        Some(module) => (module.to_owned(), "{type: 'module'}"),
        None => (script.to_owned(), "{}"),
    }
}

/// The worker of each state with its tree.
fn make_states(page: &mut swb_engine::Page) {
    for (_, script, _, _) in STATES {
        let (source, options) = of_state(script);
        let source = serde_json::to_string(&source).unwrap();
        evaluate_json(page, &format!("mk({source}, {options}); 0"));
    }
}

/// `terminate()` of the root ends all that is below it, although the server is silent: the
/// threads, the requests and the bytes are gone, and nothing comes afterwards.
#[test]
fn terminate_the_root_of_a_tree_in_each_state_of_its_loads() {
    for (state, script, requests, nthreads) in STATES {
        in_both_modes(site, move |page, site| {
            let (source, options) = of_state(script);
            let source = serde_json::to_string(&source).unwrap();
            evaluate_json(page, &format!("var w = mk({source}, {options}); 0"));
            until_silent(page, site, requests);
            let threads = page.worker_threads();
            wait_for("the threads of the tree", || {
                turn(page);
                threads.count() == nthreads
            });
            if state.starts_with("the parent has closed") {
                // The parent ends by itself: the child goes with it.
                evaluate_json(page, "w.postMessage(0)");
                no_thread(page, &threads);
            }
            evaluate_json(page, "w.terminate()");
            wait_for("the end of the tree", || {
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

/// The same for the end of the document and of the page, with all trees at once.
#[test]
fn the_end_of_a_document_and_of_the_page_with_all_trees() {
    for navigate in [true, false] {
        on_page_threads(Vec::from(BOTH.map(|mode| {
            move || {
                let site = Arc::new(site());
                let mut page = page_in(mode, &site);
                make_states(&mut page);
                let threads = page.worker_threads();
                until_silent(&mut page, &site, 4);
                wait_for("the trees", || {
                    turn(&mut page);
                    threads.count() >= STATES.len()
                });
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

/// A child that waits for a thread leaves the queue with its parent.
#[test]
fn a_child_in_the_queue_goes_with_its_parent() {
    in_both_modes(site, |page, _| {
        page.set_worker_limits(WorkerLimits {
            threads: 2,
            queued: 8,
            ..WorkerLimits::default()
        });
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var w = mk(`for (let i = 0; i < 5; i++) new Worker('http://a.test/idle.js'); postMessage('made');`); 0",
        );
        until(page, "log.length === 1");
        wait_for("the children", || {
            turn(page);
            (threads.count(), threads.queued()) == (2, 4)
        });
        evaluate_json(page, "w.terminate()");
        no_thread(page, &threads);
        assert_eq!(threads.queued(), 0);
    });
}

// ----- The limits -----

/// Workers go 16 levels deep; the one below gets an `error` event, in its parent.
#[test]
fn workers_in_workers_have_a_depth_limit() {
    in_both_modes(site, |page, _| {
        evaluate_json(
            page,
            "var w = mk(`const depth = Number(name); postMessage('up ' + depth);
               const c = new Worker(location.href, {name: String(depth + 1)});
               c.onmessage = (e) => postMessage(e.data);
               c.onerror = (e) => postMessage('error at ' + (depth + 1));`, {name: '1'}); 0",
        );
        until(page, "log.length === 17");
        let mut want: Vec<String> = (1..=16).map(|n| format!("up {n}")).collect();
        want.push("error at 17".to_owned());
        assert_eq!(evaluate_json(page, "log"), json!(want));
        let threads = page.worker_threads();
        assert_eq!(threads.count(), 16);
        evaluate_json(page, "w.terminate()");
        no_thread(page, &threads);
    });
}

/// A tree of 255 workers is more than the 128 threads: the others wait in the queue, and all end
/// with the root.
#[test]
fn a_tree_past_the_threads_waits_and_ends_with_its_root() {
    in_both_modes(site, |page, _| {
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var w = mk(`const depth = Number(name);
               onmessage = () => {};
               if (depth < 8) for (let i = 0; i < 2; i++) new Worker(location.href, {name: String(depth + 1)}).onmessage = () => {};`, {name: '1'}); 0",
        );
        let end = std::time::Instant::now() + LONG;
        // A worker that waits in the queue makes no children, so the tree has less than 255.
        while threads.count() != 128 || threads.queued() == 0 {
            assert!(
                std::time::Instant::now() < end,
                "{} {}",
                threads.count(),
                threads.queued()
            );
            turn(page);
        }
        evaluate_json(page, "w.terminate()");
        no_thread(page, &threads);
        assert_eq!(threads.queued(), 0);
    });
}

/// A worker that makes a new worker of itself for ever stops at the depth, a loop that makes
/// workers at the limit of the queue, and the page is not stopped.
#[test]
fn a_worker_that_starts_itself_without_end_stops() {
    in_both_modes(site, |page, _| {
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var errors = 0; var w = mk(`onmessage = () => {};
               const url = location.href;
               for (let i = 0; i < 2000; i++) new Worker(url, {name: 'x'}).onmessage = () => {};
               postMessage('done');`); 0",
        );
        until(page, "log.length >= 1");
        assert!(threads.count() <= 128);
        assert!(threads.queued() <= 1024);
        evaluate_json(page, "w.terminate()");
        no_thread(page, &threads);
    });
}

/// The requests of the modules of one worker take their turns with those of the others and
/// never pass the places of the workers.
#[test]
fn the_modules_of_many_workers_take_turns() {
    in_both_modes(site, |page, site| {
        evaluate_json(
            page,
            "var ws = []; for (let i = 0; i < 12; i++) ws.push(mk(`import 'http://a.test/silent-mod.js?${i}';`, {type: 'module'})); 0",
        );
        until_silent(page, site, 4);
        let threads = page.worker_threads();
        assert_eq!(threads.requests().0, 4);
        evaluate_json(page, "for (const w of ws) w.terminate(); 0");
        no_thread(page, &threads);
        wait_for_no_request(&threads, site);
    });
}

/// A module worker whose graph has a module that never answers, in the same page as another
/// that answers: the other is not held up.
#[test]
fn a_silent_module_does_not_stop_the_other_workers() {
    // In virtual time one silent server keeps the answers of all workers (ADR 0057 section 10).
    on_page_thread(|| {
        let site = Arc::new(site());
        let page = &mut page_in(ClockMode::Real, &site);
        let site = &*site;
        evaluate_json(
            page,
            "var s = mk(`import 'http://a.test/silent-mod.js?1';`, {type: 'module'});
             var ok = mk(`import {d} from 'http://a.test/d.js'; postMessage('ok ' + d);`, {type: 'module'}); 0",
        );
        until(page, "log.includes('ok d')");
        // The silent module is asked for, and nothing but it waits.
        until_silent(page, site, 1);
        assert_eq!(site.silent_now(), 1);
        evaluate_json(page, "s.terminate()");
        let threads = page.worker_threads();
        evaluate_json(page, "ok.terminate()");
        no_thread(page, &threads);
        wait_for_no_request(&threads, site);
    });
}

/// The fetches of modules are in the page's table: a worker graph does not make a request that
/// the page cannot see, and the requests carry the origin of the worker.
#[test]
fn the_requests_of_modules_say_who_asks() {
    on_page_thread(|| {
        let site = Arc::new(site());
        let mut page = open_in(ClockMode::Real, Arc::clone(&site) as Arc<dyn Fetcher>, PAGE);
        evaluate_json(&mut page, SETUP);
        evaluate_json(
            &mut page,
            "var w = new Worker('/root.js', {type: 'module', name: 'z', credentials: 'omit'});
             w.onmessage = (e) => log.push(e.data); 0",
        );
        until(&mut page, "log.length >= 3");
        let requests = site.requests.lock().unwrap();
        let page_origin = Url::parse(PAGE).unwrap().origin();
        let a = requests.iter().find(|r| r.url.path() == "/a.js").unwrap();
        assert_eq!(a.mode, swb_net::RequestMode::Cors);
        assert_eq!(a.credentials, swb_net::CredentialsMode::Omit);
        assert_eq!(a.initiator.as_ref(), Some(&page_origin));
        let root = requests
            .iter()
            .find(|r| r.url.path() == "/root.js")
            .unwrap();
        assert_eq!(root.mode, swb_net::RequestMode::SameOrigin);
        assert_eq!(root.credentials, swb_net::CredentialsMode::Omit);
    });
}
