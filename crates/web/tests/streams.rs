//! Streams and the collector (M22 steps 5.1 to 5.3, ADR 0058): the cases of the Chromium
//! probes `tools/probes/streams-readable.json`, `streams-writable.json` and
//! `streams-bodies.json` give the same
//! answers in the GC stress mode (the engine test `crates/engine/tests/streams.rs` compares
//! them with Chromium), streams, writers, transforms and pipes that a page drops are collected,
//! a pending read or pipe keeps what it needs alive, the queues count in the heap as they grow,
//! and chains of tees and pipes do not grow the native stack.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use common::{answer, load_in, on_big_stack};
use swb_web::ClockMode;

const PROBES: &[&str] = &[
    include_str!("../../../tools/probes/streams-readable.json"),
    include_str!("../../../tools/probes/streams-writable.json"),
    include_str!("../../../tools/probes/streams-bodies.json"),
    include_str!("../../../tools/probes/streams-compression.json"),
];

/// The cases that need more than a document: a worker, or the network (`fetch()` of the
/// resources of a case).
const NEEDS_THE_ENGINE: &[&str] = &[
    "worker-reader",
    "worker-pipe",
    "worker-bodies",
    "response-body-chunks",
    "null-bodies",
    "request-stream-body",
    "fetch-bodies",
    // Megabytes of data: the collector runs at each allocation in the stress mode.
    "decompression-chunks",
    "compression-worker",
];

#[test]
fn the_probe_cases_give_the_same_answers_in_the_gc_stress_mode() {
    let failures = on_big_stack(|| {
        let mut failures = Vec::new();
        let cases: Vec<serde_json::Value> = PROBES
            .iter()
            .flat_map(|probe| {
                let probe: serde_json::Value = serde_json::from_str(probe).unwrap();
                probe["cases"].as_array().unwrap().clone()
            })
            .collect();
        for case in &cases {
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

/// Writers, transforms, text streams and pipes that the page drops leave the heap at the next
/// collection, also pipes that wait for a read, a write, the writer's `ready` or a signal.
#[test]
fn dropped_writables_transforms_and_pipes_are_collected() {
    on_big_stack(|| {
        let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
        let make = "(async () => { for (let i = 0; i < 1000; i++) { \
            const never = () => new Promise(() => {}); \
            const w = new WritableStream({write: never}).getWriter(); w.write(new Uint8Array(256)); \
            w.write(2); \
            new TransformStream().writable.getWriter().write(1); \
            new ReadableStream({start(c) { c.enqueue(1); c.enqueue(2); }}) \
                .pipeThrough(new TransformStream()).pipeTo(new WritableStream({write: never})); \
            const ac = new AbortController(); \
            new ReadableStream().pipeTo(new WritableStream(), {signal: ac.signal}); \
            new ReadableStream().pipeTo(new WritableStream({}, {highWaterMark: 0})); \
            new TextDecoderStream().writable.getWriter().write(new Uint8Array([0xe2])); \
            new TextEncoderStream().writable.getWriter().write('\\ud83d'); } \
            await new Promise((f) => setTimeout(f, 0)); return 1; })()";
        // Once for the interfaces and the code.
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

/// A pipe in progress keeps both streams alive when the page holds only the source's
/// controller, only the resolve function of the sink's pending write, or only the controller
/// of the pipe's signal. Runs with and without the GC stress mode, with full collections
/// between the steps.
#[test]
fn a_pending_pipe_keeps_both_streams() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let setup = "window.log = []; \
                let c; new ReadableStream({start(x) { c = x; }}).pipeThrough(new TransformStream()) \
                    .pipeTo(new WritableStream({write(ch) { log.push('w ' + ch); }, \
                        close() { log.push('closed'); }})).then(() => log.push('done')); \
                window.enqueue = () => { c.enqueue('a'); c.close(); }; \
                let resolveW = null; \
                new ReadableStream({start(x) { x.enqueue('b'); x.enqueue('c'); x.close(); }}) \
                    .pipeTo(new WritableStream({write(ch) { log.push('w ' + ch); \
                        return new Promise((f) => { resolveW = f; }); }})) \
                    .then(() => log.push('done 2')); \
                window.resolve = () => { const f = resolveW; resolveW = null; if (f) f(); return !!f; }; \
                window.ac = new AbortController(); \
                new ReadableStream({cancel(r) { log.push('cancel ' + r); }}) \
                    .pipeTo(new WritableStream({abort(r) { log.push('abort ' + r); }}), \
                        {signal: ac.signal}).catch((e) => log.push('rejected ' + e)); 1";
            assert_eq!(answer(&mut rt, setup), serde_json::json!(1));
            rt.collect();
            assert_eq!(answer(&mut rt, "enqueue(); 1"), serde_json::json!(1));
            rt.collect();
            for _ in 0..3 {
                answer(
                    &mut rt,
                    "(async () => { resolve(); await new Promise((f) => setTimeout(f, 0)); \
                     return 1; })()",
                );
                rt.collect();
            }
            assert_eq!(answer(&mut rt, "ac.abort('x'); 1"), serde_json::json!(1));
            rt.collect();
            let log = "new Promise((f) => setTimeout(f, 0)).then(() => log.sort().join())";
            assert_eq!(
                answer(&mut rt, log),
                serde_json::json!("abort x,cancel x,closed,done,done 2,rejected x,w a,w b,w c"),
                "stress {stress}"
            );
        }
    });
}

/// A shutdown that begins while a chunk that was read waits for its write, with a destination
/// that is no longer writable, performs its action at once. The pipe finalizes only after the
/// action settles: here the source's `cancel` takes 20 ms. Before the fix the chunk's microtask
/// finalized the pipe a second time, at once, so `pipeTo` rejected before the cancel ended
/// (M22 step 5.2 review). The control: the same pipe whose destination stays writable.
#[test]
fn a_pipe_finalizes_after_its_action_when_a_chunk_waits() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let script = |error_the_sink: bool| {
                format!(
                    "(async () => {{ const log = []; const ac = new AbortController(); \
                     let ctl; let n = 0; \
                     const ws = new WritableStream({{start(c) {{ ctl = c; }}, write() {{ \
                         if (n++ === 0) {{ if ({error_the_sink}) Promise.resolve().then(() => ctl.error('z')); \
                             ac.abort('A'); }} }}, abort(r) {{ log.push('sink abort ' + r); }}}}, \
                         {{highWaterMark: 3}}); \
                     const rs = new ReadableStream({{start(c) {{ c.enqueue(1); c.enqueue(2); c.enqueue(3); }}, \
                         cancel(r) {{ log.push('cancel start ' + r); \
                             return new Promise((f) => setTimeout(() => {{ log.push('cancel end'); f(); }}, 20)); }}}}); \
                     rs.pipeTo(ws, {{signal: ac.signal}}).then(() => log.push('ok'), (e) => log.push('rejected ' + e)); \
                     setTimeout(() => log.push('t10'), 10); \
                     await new Promise((f) => setTimeout(f, 50)); return log.join(' | '); }})()"
                )
            };
            assert_eq!(
                answer(&mut rt, &script(true)),
                serde_json::json!("cancel start A | t10 | cancel end | rejected A"),
                "stress {stress}"
            );
            assert_eq!(
                answer(&mut rt, &script(false)),
                serde_json::json!("sink abort A | cancel start A | t10 | cancel end | rejected A"),
                "stress {stress}"
            );
        }
    });
}

/// The readable queue of a transform counts in the heap as it grows: `enqueue(1)` in a loop
/// allocates nothing that would start a collection (as `a_queue_counts_in_the_heap_as_it_grows`
/// for a readable stream).
#[test]
fn a_transform_queue_counts_in_the_heap_as_it_grows() {
    on_big_stack(|| {
        let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
        let setup = "new TransformStream({start(c) { window.c = c; }}); 1";
        assert_eq!(answer(&mut rt, setup), serde_json::json!(1));
        rt.collect();
        let before = rt.heap_size();
        let fill = "for (let i = 0; i < 1000000; i++) c.enqueue(1); 1";
        assert_eq!(answer(&mut rt, fill), serde_json::json!(1));
        let grown = rt.heap_size().saturating_sub(before);
        assert!(grown >= 24_000_000, "the heap grew by {grown} bytes");
    });
}

/// 10,000 chained `pipeThrough`, a cancel that goes back through all of them, and 10,000
/// pipes whose signals are the signals of the controllers of the destinations of the pipes
/// before them, on a thread with a stack of 4 MiB in a debug build: the pipes go on in
/// microtasks, so nothing nests (`streams/pipe.rs`).
#[test]
fn pipe_chains_do_not_grow_the_stack() {
    let answers = std::thread::Builder::new()
        .stack_size(4 << 20)
        .spawn(|| {
            let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
            let through = answer(
                &mut rt,
                "(async () => { let c; let reason; let s = new ReadableStream({start(x) { c = x; }, \
                 cancel(r) { reason = r; }}); const first = s; \
                 for (let i = 0; i < 10000; i++) s = s.pipeThrough(new TransformStream()); \
                 const r = s.getReader(); const p = r.read(); c.enqueue('a'); \
                 const value = (await p).value; await r.cancel('x'); \
                 for (let i = 0; i < 100 && reason === undefined; i++) \
                     await new Promise((f) => setTimeout(f, 0)); \
                 return [value, reason, first.locked].join(); })()",
            );
            let signals = answer(
                &mut rt,
                "(async () => { let first; const head = new WritableStream({start(c) { first = c; }}); \
                 let signal = first.signal; let last; let aborted = 0; \
                 for (let i = 0; i < 10000; i++) { let ctl; \
                     const ws = new WritableStream({start(c) { ctl = c; }, abort() { aborted++; }}); \
                     new ReadableStream().pipeTo(ws, {signal}).catch(() => {}); \
                     signal = ctl.signal; last = ctl; } \
                 await new Promise((f) => setTimeout(f, 0)); head.abort('x'); \
                 for (let i = 0; i < 100 && !last.signal.aborted; i++) \
                     await new Promise((f) => setTimeout(f, 0)); \
                 return aborted + ' ' + last.signal.reason; })()",
            );
            (through, signals)
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(answers.0, serde_json::json!("a,x,false"));
    assert_eq!(answers.1, serde_json::json!("10000 x"));
}

/// A `text()` whose response, stream and reader the page dropped still settles across
/// collections, also with a pending read of a stream that a timer fills (the timer's closure
/// holds the controller), and a body without a stream (the task holds the read).
#[test]
fn a_text_read_keeps_what_it_needs() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let setup = "window.log = []; \
                const enc = (s) => new TextEncoder().encode(s); \
                new Response('plain').text().then((t) => log.push('bytes ' + t)); \
                const r = new Response('viaBody'); r.body; r.text().then((t) => log.push('body ' + t)); \
                new Response(new ReadableStream({start(c) { \
                    setTimeout(() => { c.enqueue(enc('ti')); c.enqueue(enc('mer')); c.close(); }, 5); }})) \
                    .text().then((t) => log.push('stream ' + t)); \
                let ctl; new Response(new ReadableStream({start(c) { ctl = c; }})).json() \
                    .then((t) => log.push('json ' + t.a)); \
                window.finish = () => { ctl.enqueue(enc('{\"a\"')); ctl.enqueue(enc(':7}')); ctl.close(); }; \
                const c1 = new Response('cloned'); c1.clone().text().then((t) => log.push('clone ' + t)); 1";
            assert_eq!(answer(&mut rt, setup), serde_json::json!(1));
            rt.collect();
            let wait =
                "finish(); new Promise((f) => setTimeout(f, 20)).then(() => log.sort().join())";
            rt.collect();
            assert_eq!(
                answer(&mut rt, wait),
                serde_json::json!("body viaBody,bytes plain,clone cloned,json 7,stream timer"),
                "stress {stress}"
            );
        }
    });
}

/// Responses, clones and Blob streams that the page drops leave the heap at the next
/// collection, also those with a `text()` that waits for a stream that nobody fills.
#[test]
fn dropped_bodies_are_collected() {
    on_big_stack(|| {
        let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
        let make = "(async () => { const text = 'x'.repeat(500); for (let i = 0; i < 2000; i++) { \
            const r = new Response(text); if (i % 2) r.body; \
            const c = r.clone(); c.body; \
            new Response(new ReadableStream({pull() {}})).text(); \
            new Blob([new Uint8Array(1000)]).stream().getReader().read(); new Blob(['ab']).stream().tee(); } \
            await new Promise((f) => setTimeout(f, 0)); return 1; })()";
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

/// Page callbacks change the state at any point of a read: a `pull` that reads the same
/// response, one that clones it, a `cancel` of a stream that a read ended, and a body that the
/// page locks first.
#[test]
fn page_callbacks_during_a_read() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let script = "(async () => { const out = []; const enc = (s) => new TextEncoder().encode(s); \
                const e = (f) => { try { return f(); } catch (x) { return x.name; } }; \
                let res; \
                const s = new ReadableStream({pull(c) { out.push(e(() => res.clone()), e(() => res.body.getReader())); \
                    res.text().catch((x) => out.push('inner ' + x.message)); \
                    c.enqueue(enc('ab')); c.close(); }, cancel() { out.push('cancel'); }}); \
                res = new Response(s); out.push(await res.text()); \
                out.push(res.bodyUsed, res.body.locked); \
                const locked = new Response('x'); locked.body.getReader(); \
                out.push(await locked.text().catch((x) => x.message)); \
                const t = new Response('cc'); const reading = t.text(); const second = t.text().catch((x) => x.message); \
                out.push(await reading, await second); \
                let again; const loop = new ReadableStream({pull(c) { again = again || res; c.enqueue(enc('z')); c.close(); }}); \
                out.push(await new Response(loop).text()); \
                return out.join('|'); })()";
            assert_eq!(
                answer(&mut rt, script),
                serde_json::json!(
                    "TypeError|TypeError|inner Failed to execute 'text' on 'Response': body stream already read|ab|true|true|Failed to execute 'text' on 'Response': body stream is locked|cc|Failed to execute 'text' on 'Response': body stream already read|z"
                ),
                "stress {stress}"
            );
        }
    });
}

/// A `Uint8Array` chunk whose buffer the page detached before the read is a failed read:
/// `text()` rejects with `TypeError: Failed to fetch`, as in Chromium 148 (measured with the
/// probe tool); before the fix it read as no bytes (M22 step 5.3 review). A chunk with its
/// buffer in place still reads.
#[test]
fn a_detached_chunk_fails_the_read() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let script = |detach: bool| {
                format!(
                    "(async () => {{ const b = new Uint8Array([65, 66]); \
                     const r = new Response(new ReadableStream({{start(k) {{ k.enqueue(b); k.close(); }}}})); \
                     if ({detach}) structuredClone(b.buffer, {{transfer: [b.buffer]}}); \
                     return await r.text().catch((e) => e.name + ': ' + e.message); }})()"
                )
            };
            assert_eq!(
                answer(&mut rt, &script(true)),
                serde_json::json!("TypeError: Failed to fetch"),
                "stress {stress}"
            );
            assert_eq!(
                answer(&mut rt, &script(false)),
                serde_json::json!("AB"),
                "stress {stress}"
            );
        }
    });
}

/// A chunk that cannot be cloned (a function) errors both branches of the tee of `clone()`
/// (Streams `ReadableStreamDefaultTee`, `cloneForBranch2`): both reads reject, and the cancel of
/// the source stream follows. Chromium 148 hangs here; swb ends with an error.
#[test]
fn a_chunk_that_cannot_be_cloned_errors_both_branches_of_a_clone() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let script = "(async () => { let canceled = 'no'; \
                const bad = new Response(new ReadableStream({start(c) { c.enqueue(() => 1); }, \
                    cancel(r) { canceled = r && r.name; }})); \
                const copy = bad.clone(); \
                const a = await copy.text().catch((e) => e.name + ': ' + e.message); \
                const b = await bad.text().catch((e) => e.name + ': ' + e.message); \
                return [a, b, canceled].join('|'); })()";
            assert_eq!(
                answer(&mut rt, script),
                serde_json::json!(
                    "TypeError: Failed to fetch|TypeError: Failed to fetch|DataCloneError"
                ),
                "stress {stress}"
            );
        }
    });
}

/// The data of a decompression bomb: one block of fixed Huffman codes, a zero byte and then
/// matches of length 258 at distance 1 (13 bytes give 2064), cut off after `size` bytes (the
/// same page as the hostile cases `streams-decompression-bomb-*`).
const BOMB: &str = "function bomb(size) { const w = []; let acc = 0, n = 0; \
    const put = (bit) => { acc |= bit << n; n++; if (n === 8) { w.push(acc); acc = 0; n = 0; } }; \
    const huff = (code, len) => { for (let i = len - 1; i >= 0; i--) put((code >> i) & 1); }; \
    put(1); put(1); put(0); huff(0x30, 8); \
    for (let i = 0; i < 17; i++) { huff(0xC5, 8); huff(0, 5); } \
    const out = new Uint8Array(size); out.set(w.slice(0, 28)); \
    let filled = 28; while (filled < size) { const n = Math.min(filled - 2, size - filled); \
    out.copyWithin(filled, 2, 2 + n); filled += n; } return out; }";

/// A decompression stream makes one chunk of its output and waits for its reader (the back
/// pressure of the transform stream) before it makes the next: a write of 20 KB that expand to
/// 3.2 MB stays pending without a reader, the output comes in chunks of 64 KiB as it is read,
/// and the write settles with the last chunk. Runs with and without the GC stress mode, with
/// full collections between the steps (the wait keeps the stream and the promise alive).
#[test]
fn a_decompression_stream_waits_for_its_reader() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let setup = format!(
                "{BOMB} window.s = new DecompressionStream('deflate-raw'); \
                 window.w = s.writable.getWriter(); window.r = s.readable.getReader(); \
                 window.settled = false; \
                 w.write(bomb(20000)).then(() => {{ settled = true; }}); 1"
            );
            assert_eq!(answer(&mut rt, &setup), serde_json::json!(1));
            rt.collect();
            let waiting = "(async () => { for (let i = 0; i < 50; i++) await null; \
                return settled; })()";
            assert_eq!(
                answer(&mut rt, waiting),
                serde_json::json!(false),
                "stress {stress}"
            );
            rt.collect();
            let read = "(async () => { let total = 0, chunks = 0, big = true; \
                for (;;) { const t = await Promise.race([r.read(), new Promise((f) => \
                    { let n = 0; const wait = () => (n++ < 200 ? Promise.resolve().then(wait) : f(null)); wait(); })]); \
                    if (t === null || t.done) break; \
                    total += t.value.byteLength; chunks++; big = big && t.value.byteLength <= 65536; \
                    if (chunks % 50 === 0) await null; } \
                return [total, chunks, big, settled].join(); })()";
            assert_eq!(
                answer(&mut rt, read),
                serde_json::json!("3174949,49,true,true"),
                "stress {stress}"
            );
        }
    });
}

/// A round trip through both streams (`pipeThrough`) with the collector at every allocation,
/// and the cancel of the reader of a decompression that waits: the write that was waiting
/// settles with the reason.
#[test]
fn compression_streams_survive_collections() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let round_trip = "(async () => { const data = new Uint8Array(30000); \
                for (let i = 0; i < data.length; i++) data[i] = (i * 7) % 251; \
                const stream = new Blob([data]).stream().pipeThrough(new CompressionStream('gzip')) \
                    .pipeThrough(new DecompressionStream('gzip')); \
                const back = new Uint8Array(await new Response(stream).arrayBuffer()); \
                return back.length === data.length && back.every((b, i) => b === data[i]); })()";
            assert_eq!(
                answer(&mut rt, round_trip),
                serde_json::json!(true),
                "stress {stress}"
            );
            let cancel = format!(
                "{BOMB} (async () => {{ const s = new DecompressionStream('deflate-raw'); \
                 const w = s.writable.getWriter(); const r = s.readable.getReader(); \
                 const write = w.write(bomb(20000)).then(() => 'ok', (e) => 'rejected ' + e); \
                 const first = await r.read(); await r.cancel('why'); \
                 return [first.value.byteLength, await write].join(); }})()"
            );
            assert_eq!(
                answer(&mut rt, &cancel),
                serde_json::json!("65536,rejected why"),
                "stress {stress}"
            );
        }
    });
}

/// `CompressionStream` and `DecompressionStream`: every format gives the data back, defects
/// reject with the messages of Chromium 148, and dropped streams are collected.
#[test]
fn compression_streams() {
    on_big_stack(|| {
        for stress in [false, true] {
            let mut rt = load_in("<p>x</p>", stress, ClockMode::Virtual);
            let setup = "window.run = async (stream, ...chunks) => { \
                const w = stream.writable.getWriter(); let error = ''; \
                const all = (async () => { for (const c of chunks) await w.write(c); await w.close(); })() \
                    .catch((e) => { error = e.name + ': ' + e.message; }); \
                const parts = []; const r = stream.readable.getReader(); \
                try { for (;;) { const {done, value} = await r.read(); if (done) break; parts.push(value); } } \
                catch (e) { parts.length = 0; } \
                await all; const bytes = new Uint8Array(await new Blob(parts).arrayBuffer()); \
                return {bytes, error}; }; \
                window.packed = async (f, text) => \
                    (await run(new CompressionStream(f), new TextEncoder().encode(text))).bytes; \
                window.unpack = async (f, ...chunks) => { \
                    const {bytes, error} = await run(new DecompressionStream(f), ...chunks); \
                    return error || new TextDecoder().decode(bytes); }; 1";
            assert_eq!(answer(&mut rt, setup), serde_json::json!(1));
            for format in ["deflate", "deflate-raw", "gzip"] {
                let script = format!(
                    "(async () => {{ const f = '{format}'; const z = await packed(f, 'hello '.repeat(20)); \
                     const text = await unpack(f, z.slice(0, 9), z.slice(9).buffer); \
                     return [text === 'hello '.repeat(20), z.length < 60, \
                         await unpack(f, z.slice(0, -1)), await unpack(f, z, new Uint8Array(1)), \
                         await unpack(f, 'text')].join('|'); }})()"
                );
                assert_eq!(
                    answer(&mut rt, &script),
                    serde_json::json!(
                        "true|true|TypeError: Failed to execute 'close' on \
                         'WritableStreamDefaultWriter': Compressed input was truncated.\
                         |TypeError: Failed to execute 'write' on \
                         'WritableStreamDefaultWriter': Junk found after end of compressed data.\
                         |TypeError: The provided value is not of type '(ArrayBuffer or ArrayBufferView)'."
                    ),
                    "{format}, stress {stress}"
                );
            }
            let constructors = "[() => new CompressionStream('x'), () => new DecompressionStream()] \
                .map((f) => { try { f(); } catch (e) { return e.name + ': ' + e.message; } }).join('|')";
            assert_eq!(
                answer(&mut rt, constructors),
                serde_json::json!(
                    "TypeError: Failed to construct 'CompressionStream': Unsupported compression \
                     format: 'x'|TypeError: Failed to construct 'DecompressionStream': 1 argument \
                     required, but only 0 present."
                )
            );
        }
        let mut rt = load_in("<p>x</p>", false, ClockMode::Virtual);
        let make = "for (let i = 0; i < 100; i++) { \
            new CompressionStream('gzip').writable.getWriter().write(new Uint8Array(10)); \
            new DecompressionStream('gzip'); } 1";
        answer(&mut rt, make);
        rt.collect();
        let before = rt.heap_size();
        answer(&mut rt, make);
        rt.collect();
        assert!(rt.heap_size() < before + 1_000_000);
    });
}
