//! Readable streams and the collector (M22 step 5.1, ADR 0058): the cases of the Chromium
//! probe `tools/probes/streams-readable.json` give the same answers in the GC stress mode
//! (the engine test `crates/engine/tests/streams.rs` compares them with Chromium), streams that
//! a page drops are collected, and a pending read keeps what it needs alive.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use common::{answer, load_in, on_big_stack};
use swb_web::ClockMode;

const PROBE: &str = include_str!("../../../tools/probes/streams-readable.json");

/// The cases that need more than a document: a worker.
const NEEDS_THE_ENGINE: &[&str] = &["worker-reader"];

#[test]
fn the_probe_cases_give_the_same_answers_in_the_gc_stress_mode() {
    let failures = on_big_stack(|| {
        let probe: serde_json::Value = serde_json::from_str(PROBE).unwrap();
        let mut failures = Vec::new();
        for case in probe["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            if NEEDS_THE_ENGINE.contains(&name) {
                continue;
            }
            let html = case["html"].as_str().unwrap();
            let answers = |stress: bool| {
                let mut rt = load_in(html, stress, ClockMode::Virtual);
                case["measure"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| answer(&mut rt, m["js"].as_str().unwrap()))
                    .collect::<Vec<_>>()
            };
            let (plain, stressed) = (answers(false), answers(true));
            if plain != stressed {
                failures.push(format!(
                    "{name}:\n  normal: {plain:?}\n  stress: {stressed:?}"
                ));
            }
            if plain
                .iter()
                .any(|a| a.as_str().is_some_and(|s| s.starts_with("error: ")))
            {
                failures.push(format!("{name}: {plain:?}"));
            }
        }
        failures
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Streams, readers, controllers, tees and iterators that the page drops leave the heap at
/// the next collection, also those with pending reads and pulls.
#[test]
fn dropped_streams_are_collected() {
    on_big_stack(|| {
        let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
        let make = "(async () => { for (let i = 0; i < 2000; i++) { \
            const s = new ReadableStream({pull() {}, start(c) { c.enqueue(new Uint8Array(256)); }}); \
            const [a, b] = s.tee(); a.getReader().read(); const it = b.values(); it.next(); it.next(); \
            new ReadableStream().getReader().read(); \
            new CountQueuingStrategy({highWaterMark: i}); } \
            await new Promise((f) => setTimeout(f, 0)); return 1; })()";
        // Once for the interfaces, the size functions and the code.
        assert_eq!(answer(&mut rt, make), serde_json::json!(1));
        rt.collect();
        let before = rt.heap_size();
        for _ in 0..3 {
            assert_eq!(answer(&mut rt, make), serde_json::json!(1));
        }
        rt.collect();
        let after = rt.heap_size();
        assert!(
            after < before + 200_000,
            "the heap grew from {before} to {after} bytes"
        );
    });
}

/// A pending read keeps its reader, stream and controller alive when the page holds only the
/// controller or only the promise; so do a tee and an iterator. Runs with and without the GC
/// stress mode, with full collections between the steps.
#[test]
fn a_pending_read_keeps_what_it_needs() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let setup = "window.log = []; \
                new ReadableStream({start(c) { window.c1 = c; }}).getReader().read() \
                    .then((r) => log.push('read ' + r.value)); \
                const [a, b] = new ReadableStream({start(c) { window.c2 = c; }}).tee(); \
                b.getReader().read().then((r) => log.push('tee ' + r.value)); \
                new ReadableStream({start(c) { window.c3 = c; }}).values().next() \
                    .then((r) => log.push('next ' + r.value)); \
                let c4; window.p4 = new ReadableStream({start(c) { c4 = c; }}).getReader().read(); \
                window.later = () => c4.enqueue('d'); 1";
            assert_eq!(answer(&mut rt, setup), serde_json::json!(1));
            rt.collect();
            let enqueue = "c1.enqueue('a'); c2.enqueue('b'); c3.enqueue('c'); later(); \
                p4.then((r) => log.push('kept ' + r.value)); \
                new Promise((f) => setTimeout(f, 0)).then(() => log.sort().join())";
            rt.collect();
            assert_eq!(
                answer(&mut rt, enqueue),
                serde_json::json!("kept d,next c,read a,tee b"),
                "stress {stress}"
            );
        }
    });
}

/// Two `next()` calls at once, then a `close()` and a `next()` or `return()` in the same run:
/// Web IDL has set the ongoing promise to null when the first `next` settled, so the last call
/// runs at once, after the close released the reader of the iterator. The standard asserts and
/// Chromium 148 hangs; swb ends the iteration (M22 step 5.1 review).
#[test]
fn a_call_after_a_close_with_a_pending_next_ends_the_iteration() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let script = |last: &str| {
                format!(
                    "(async () => {{ let c; const it = new ReadableStream({{start(x) {{ c = x; }}}}).values(); \
                     const first = it.next(); const second = it.next(); c.enqueue(1); \
                     for (let i = 0; i < 10; i++) await null; c.close(); const last = it.{last}; \
                     const results = [await first, await second, await last]; \
                     return JSON.stringify(results); }})()"
                )
            };
            assert_eq!(
                answer(&mut rt, &script("next()")),
                serde_json::json!(r#"[{"done":false,"value":1},{"done":true},{"done":true}]"#),
                "stress {stress}"
            );
            assert_eq!(
                answer(&mut rt, &script("return(5)")),
                serde_json::json!(
                    r#"[{"done":false,"value":1},{"done":true},{"done":true,"value":5}]"#
                ),
                "stress {stress}"
            );
        }
    });
}

/// The queue of a stream counts in the heap as it grows, not only at the next sweep: a loop
/// that enqueues numbers allocates nothing that would start a collection, so before the fix
/// `for (;;) c.enqueue(1)` grew the queue past the heap limit (M22 step 5.1 review).
#[test]
fn a_queue_counts_in_the_heap_as_it_grows() {
    on_big_stack(|| {
        let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
        let setup = "new ReadableStream({start(c) { window.c = c; }}, {highWaterMark: 0}); 1";
        assert_eq!(answer(&mut rt, setup), serde_json::json!(1));
        rt.collect();
        let before = rt.heap_size();
        let fill = "for (let i = 0; i < 1000000; i++) c.enqueue(1); 1";
        assert_eq!(answer(&mut rt, fill), serde_json::json!(1));
        // 1,000,000 entries of 24 bytes; the capacity is at least that.
        let grown = rt.heap_size().saturating_sub(before);
        assert!(grown >= 24_000_000, "the heap grew by {grown} bytes");
    });
}

/// 10,000 nested tees on a thread with a stack of 4 MiB (a quarter of swb's page thread), in
/// a debug build: the pull of the innermost branch, the close of the source and the cancel from the
/// innermost branch up to the source go through every level without growing the native stack
/// (the steps past a depth of 32 wait, `streams/mod.rs`).
#[test]
fn nested_tees_do_not_grow_the_stack() {
    let answers = std::thread::Builder::new()
        .stack_size(4 << 20)
        .spawn(|| {
            let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
            let read = answer(
                &mut rt,
                "(async () => { let c; let s = new ReadableStream({start(x) { c = x; }}); \
                 for (let i = 0; i < 10000; i++) s = s.tee()[0]; \
                 const r = s.getReader(); const p = r.read(); c.enqueue('a'); c.close(); \
                 return [(await p).value, (await r.read()).done].join(); })()",
            );
            let cancel = answer(
                &mut rt,
                "(async () => { let reason; let s = new ReadableStream({cancel(r) { reason = r; }}); \
                 const seconds = []; for (let i = 0; i < 10000; i++) { const [a, b] = s.tee(); \
                 seconds.push(b); s = a; } for (const b of seconds) b.cancel('b'); \
                 await s.cancel('a'); let depth = 0; while (Array.isArray(reason)) { depth++; \
                 reason = reason[0]; } return depth + ' ' + reason; })()",
            );
            (read, cancel)
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(answers.0, serde_json::json!("a,true"));
    assert_eq!(answers.1, serde_json::json!("10000 a"));
}
