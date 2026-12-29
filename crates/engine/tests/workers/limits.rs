//! The limits of the workers of a page (ADR 0057 section 9).

use std::time::Duration;

use serde_json::json;
use swb_engine::WorkerLimits;

use super::threads::{LONG, Site, until, wait_for, wait_for_no_thread, with_empty_page, with_page};
use crate::evaluate_json;

/// Past the limit of threads the workers wait, in their order; past the limit of the queue a
/// worker gets an `error` event. A terminated worker leaves the queue, and one that waits
/// starts only when a thread has ended.
#[test]
fn the_threads_and_the_queue_have_limits() {
    with_empty_page(|page| {
        page.set_worker_limits(WorkerLimits {
            threads: 2,
            queued: 3,
            ..WorkerLimits::default()
        });
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var all = []; for (let i = 0; i < 7; i++) all.push(mk(`postMessage('up ${i}'); for (;;);`)); 0",
        );
        assert_eq!((threads.count(), threads.queued()), (2, 3));
        until(page, "log.length === 4");
        assert_eq!(
            evaluate_json(page, "log.sort()"),
            json!(["error (plain)", "error (plain)", "up 0", "up 1"])
        );
        evaluate_json(page, "log = []; all[2].terminate()");
        assert_eq!((threads.count(), threads.queued()), (2, 2));
        evaluate_json(page, "all[0].terminate()");
        until(page, "log.length === 1");
        assert_eq!(evaluate_json(page, "log"), json!(["up 3"]));
        assert_eq!((threads.count(), threads.queued()), (2, 1));
        // There is a place in the queue again.
        evaluate_json(
            page,
            "all.push(mk('postMessage(\"up 7\"); close()')); all[1].terminate()",
        );
        until(page, "log.length === 2");
        evaluate_json(page, "all[3].terminate()");
        until(page, "log.length === 3");
        assert_eq!(evaluate_json(page, "log"), json!(["up 3", "up 4", "up 7"]));
        evaluate_json(page, "all[4].terminate()");
        wait_for_no_thread(&threads);
    });
}

/// The page answers input while 128 workers, the limit, run endless loops.
#[test]
fn the_page_answers_input_while_128_workers_run() {
    with_page(Site::new("<button id=b>b</button>"), |page, _| {
        evaluate_json(
            page,
            "var clicks = 0; document.getElementById('b').onclick = () => clicks++; \
             const url = URL.createObjectURL(new Blob(['for (;;);'])); \
             for (let i = 0; i < 130; i++) new Worker(url); 0",
        );
        let threads = page.worker_threads();
        assert_eq!((threads.count(), threads.queued()), (128, 2));
        for n in 1..=20 {
            page.run_event_loop(Duration::from_millis(5), LONG);
            crate::common::click(page, "b");
            assert_eq!(evaluate_json(page, "clicks"), json!(n));
        }
    });
}

/// A loop of `new Worker` and `terminate()` does not pile up threads: each counts until it
/// has ended.
#[test]
fn a_loop_of_start_and_terminate_stays_within_the_limit() {
    with_empty_page(|page| {
        page.set_worker_limits(WorkerLimits {
            threads: 4,
            queued: 16,
            ..WorkerLimits::default()
        });
        let threads = page.worker_threads();
        for _ in 0..50 {
            evaluate_json(
                page,
                "for (let i = 0; i < 10; i++) { const w = mk('for (;;);'); w.terminate(); } 0",
            );
            assert!(threads.count() <= 4, "{}", threads.count());
            assert_eq!(threads.queued(), 0);
        }
        wait_for_no_thread(&threads);
    });
}

/// The worker that fills the heap of the workers ends alone, with an `error` event and a
/// warning; the page and the other workers go on.
#[test]
fn a_worker_at_the_heap_limit_ends_alone() {
    with_empty_page(|page| {
        page.set_worker_limits(WorkerLimits {
            heap: 48 << 20,
            ..WorkerLimits::default()
        });
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var echo = mk('onmessage = (e) => postMessage(e.data); postMessage(\"up\")'); 0",
        );
        until(page, "log.length === 1");
        evaluate_json(
            page,
            "var full = mk('postMessage(\"filling\"); const keep = []; for (;;) keep.push(new Array(1000).fill(1.5))'); 0",
        );
        until(page, "log.length === 3");
        assert_eq!(
            evaluate_json(page, "log"),
            json!(["up", "filling", "error (plain)"])
        );
        wait_for("the thread of the full worker", || threads.count() == 1);
        evaluate_json(page, "full.postMessage(1); echo.postMessage('still here')");
        until(page, "log.length === 4");
        assert_eq!(evaluate_json(page, "log.at(-1)"), json!("still here"));
        // The memory of the first one is free again.
        evaluate_json(
            page,
            "mk('const keep = []; for (let i = 0; i < 900; i++) keep.push(new Array(1000).fill(1.5)); postMessage(keep.length)'); 0",
        );
        until(page, "log.length === 5");
        assert_eq!(evaluate_json(page, "log.at(-1)"), json!(900));
    });
}

/// The workers of a page share one canvas budget of 512 MiB (ADR 0071 section 8): 6 workers
/// that each fill two canvases of 64 MiB get 8 canvases in all, and the bytes of a worker
/// that ends are free again.
#[test]
fn the_workers_share_one_canvas_budget() {
    with_empty_page(|page| {
        let source = "let held = 0; for (let i = 0; i < 2; i++) { const o = new OffscreenCanvas(4096, 4096); \
            const k = o.getContext('2d'); k.fillStyle = '#123'; k.fillRect(0, 0, 4096, 4096); \
            if (k.getImageData(0, 0, 1, 1).data[3] === 255) { held++; (self.keep ??= []).push(o); } } \
            postMessage(held); onmessage = () => close()";
        evaluate_json(
            page,
            &format!("var ws = []; for (let i = 0; i < 6; i++) ws.push(mk(`{source}`)); 0"),
        );
        until(page, "log.length === 6");
        assert_eq!(
            evaluate_json(page, "log.reduce((a, b) => a + b, 0)"),
            json!(8)
        );
        let threads = page.worker_threads();
        evaluate_json(page, "log = []; ws.forEach((w) => w.postMessage(1)); 0");
        wait_for_no_thread(&threads);
        evaluate_json(page, &format!("var after = mk(`{source}`); 0"));
        until(page, "log.length === 1");
        assert_eq!(evaluate_json(page, "log[0]"), json!(2));
    });
}

/// The code of the timers of all workers counts together: the second worker reaches the
/// limit of 32 MiB, which ends its task.
#[test]
fn the_timers_of_all_workers_share_a_limit() {
    with_empty_page(|page| {
        let timer = "setTimeout(' '.repeat(20 << 20), 1e9); postMessage('set'); onmessage = (e) => postMessage(e.data);";
        evaluate_json(
            page,
            &format!("var source = `{timer}`; var a = mk(source); 0"),
        );
        until(page, "log.length === 1");
        evaluate_json(page, "log = []; var b = mk(source); b.postMessage('b'); 0");
        assert!(page.wait_until_idle(Duration::ZERO, LONG));
        // The script ended before its message and its listener.
        assert_eq!(evaluate_json(page, "log"), json!([]));
        evaluate_json(page, "a.terminate()");
        wait_for("the first worker", || page.worker_threads().count() == 1);
        evaluate_json(page, "mk(source); 0");
        until(page, "log.length === 1");
    });
}

/// The scripts of 20 workers come from a server that does not answer: at most 4 requests
/// run, and the page's own `fetch()` gets its answer. The end of workers gives their places
/// to the next ones.
#[test]
fn workers_do_not_take_the_places_of_the_page_at_the_network() {
    let site = Site::new("")
        .with("/silent.js", "postMessage('up'); close();")
        .with("/data.txt", "data");
    with_page(site, |page, site| {
        evaluate_json(
            page,
            "var all = []; for (let i = 0; i < 20; i++) { const w = new Worker('silent.js?' + i); \
               w.onmessage = (e) => log.push(e.data); w.onerror = () => log.push('error'); all.push(w); } 0",
        );
        site.wait_for_silent(4);
        let text = "fetch('data.txt').then((r) => r.text())";
        assert_eq!(evaluate_json(page, text), json!("data"));
        assert_eq!(site.most_silent(), 4);
        // The first requests belong to these workers or to others: all but 5 workers go.
        // A request that was cut off still reads, on a thread that another one replaced.
        evaluate_json(page, "for (const w of all.splice(0, 15)) w.terminate(); 0");
        wait_for("the terminated workers", || {
            page.worker_threads().count() == 5
        });
        assert_eq!(evaluate_json(page, text), json!("data"));
        site.release();
        until(page, "log.length === 5");
        assert_eq!(evaluate_json(page, "log.join()"), json!("up,up,up,up,up"));
        wait_for_no_thread(&page.worker_threads());
    });
}

/// The Blobs of workers that wait are held once for each Blob, also after their URL is
/// revoked, and within a budget.
#[test]
fn the_scripts_of_waiting_workers_have_a_budget() {
    with_empty_page(|page| {
        page.set_worker_limits(WorkerLimits {
            threads: 1,
            ..WorkerLimits::default()
        });
        let made = evaluate_json(
            page,
            "var first = mk('for (;;);'); \
             var make = (count) => { const url = URL.createObjectURL(new Blob(['postMessage(1); close();', ' '.repeat(60 << 20)])); \
               for (let i = 0; i < count; i++) { const w = new Worker(url); w.onmessage = (e) => log.push(e.data); w.onerror = () => log.push('error'); } \
               URL.revokeObjectURL(url); }; \
             make(10); make(1); make(1); make(1); 0",
        );
        assert_eq!(made, json!(0));
        // 4 * 60 MiB fit into 256 MiB.
        assert_eq!(page.worker_threads().queued(), 13);
        evaluate_json(page, "make(1)");
        assert_eq!(page.worker_threads().queued(), 13);
        until(page, "log.length === 1");
        assert_eq!(evaluate_json(page, "log"), json!(["error"]));
        evaluate_json(page, "first.terminate()");
        until(page, "log.length === 14");
    });
}

/// A page has at most 32,768 `Worker` objects over all its runtimes, also of refused workers:
/// the next constructor throws, and a collected object gives its place back. One runtime has
/// at most half as many (its ports), so the page and a worker make them.
#[test]
fn a_page_has_at_most_32768_worker_objects() {
    with_empty_page(|page| {
        page.set_worker_limits(WorkerLimits {
            threads: 2,
            queued: 0,
            ..WorkerLimits::default()
        });
        evaluate_json(
            page,
            "var inner = mk(`onmessage = () => { \
               const url = URL.createObjectURL(new Blob([''], {type: 'text/javascript'})); \
               const kept = []; let error = 'none'; \
               for (let i = 0; i < 20000; i++) { try { kept.push(new Worker(url)); } catch (e) { error = e.name; break; } } \
               postMessage([kept.length, error]); };`); \
             var kept = []; \
             var make = () => { try { kept.push(new Worker(urls[0])); return 'made'; } catch (e) { return e.name; } }; \
             for (let i = 0; i < 20000; i++) make(); inner.postMessage('go'); 0",
        );
        until(page, "log.length === 1");
        // 32,768 less the 20,000 of the page and `inner`.
        assert_eq!(
            evaluate_json(page, "[log[0], make()]"),
            json!([[12_767, "QuotaExceededError"], "QuotaExceededError"])
        );
        // The `error` events of the refused workers keep their objects until they ran.
        evaluate_json(page, "kept = []; 0");
        page.run_event_loop(Duration::from_millis(50), LONG);
        page.collect_all_runtimes();
        assert_eq!(evaluate_json(page, "make()"), json!("made"));
        evaluate_json(page, "inner.terminate(); kept = []; 0");
    });
}

/// The script of a worker counts in the share of the heaps from its load to the end of its
/// first run, besides the copy in the heap: the third of three workers gets an `error` event
/// (it would fit without the two scripts that are held), and the place is free again after
/// the end of one of them.
#[test]
fn the_script_of_a_worker_counts_in_the_share_of_the_heaps() {
    with_empty_page(|page| {
        page.set_worker_limits(WorkerLimits {
            heap: 120 << 20,
            ..WorkerLimits::default()
        });
        let threads = page.worker_threads();
        evaluate_json(
            page,
            "var big = () => mk('postMessage(\"up\"); for (;;);' + ' '.repeat(20 << 20)); var first = big(); 0",
        );
        until(page, "log.length === 1");
        evaluate_json(page, "var second = big(); 0");
        until(page, "log.length === 2");
        evaluate_json(page, "big(); 0");
        until(page, "log.length === 3");
        assert_eq!(
            evaluate_json(page, "log"),
            json!(["up", "up", "error (plain)"])
        );
        wait_for("the third worker", || threads.count() == 2);
        evaluate_json(page, "first.terminate()");
        wait_for("the first worker", || threads.count() == 1);
        evaluate_json(page, "var last = big(); 0");
        until(page, "log.length === 4");
        assert_eq!(evaluate_json(page, "log.at(-1)"), json!("up"));
        evaluate_json(page, "second.terminate(); last.terminate()");
        wait_for_no_thread(&threads);
    });
}
