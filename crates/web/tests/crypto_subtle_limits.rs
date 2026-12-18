//! The limits of `crypto.subtle` (M22 step 4, ADR 0059): the work of a call is cut into slices
//! with a check of the time limit after each, a result that cannot fit the heap fails before the
//! work, and a loop of calls does not pile up.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::time::{Duration, Instant};

use common::{answer, expected, load_in, on_big_stack};
use swb_web::{ClockMode, ConsoleLevel, ScriptRuntime};

fn errors(rt: &ScriptRuntime) -> Vec<String> {
    rt.console_messages()
        .into_iter()
        .filter(|m| m.level == ConsoleLevel::Error)
        .map(|m| m.text)
        .collect()
}

fn settle(rt: &mut ScriptRuntime) {
    for _ in 0..20 {
        let n = rt.run_due_tasks(Duration::from_secs(5));
        match rt.next_task_time() {
            Some(time) if n == 0 => rt.clock().advance_to(time),
            Some(_) => {}
            None => break,
        }
    }
}

/// A loop of calls that never yields reaches the time limit inside one call of a big buffer: the
/// task ends, the next task runs, and the page goes on (the loop cannot be cut anywhere else:
/// the work of a call has no steps of the interpreter).
#[test]
fn a_loop_of_digests_of_big_buffers_ends_at_the_time_limit() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>const big = new Uint8Array(64 << 20); \
            setTimeout(() => { for (;;) crypto.subtle.digest('SHA-512', big); }, 1); \
            setTimeout(() => { window.last = 1; }, 2);</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        rt.set_time_limit(Duration::from_millis(300));
        let start = Instant::now();
        settle(&mut rt);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the loop took {:?}",
            start.elapsed()
        );
        assert_eq!(answer(&mut rt, "window.last"), expected("1"));
        let errors = errors(&rt);
        assert_eq!(
            errors.iter().filter(|e| e.contains("time limit")).count(),
            1,
            "{errors:?}"
        );
    });
}

/// An encryption whose result cannot fit the heap fails with a `RangeError` and does not copy the
/// input: the call returns at once, and the heap has the buffer only.
#[test]
fn a_result_that_cannot_fit_the_heap_fails_before_the_work() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>window.big = new Uint8Array(400 << 20); \
            window.result = []; \
            crypto.subtle.importKey('raw', new Uint8Array(16), 'AES-GCM', false, ['encrypt']).then((k) => { \
              const t = performance.now(); \
              return crypto.subtle.encrypt({name: 'AES-GCM', iv: new Uint8Array(12)}, k, big).then(\
                () => result.push('done'), (e) => result.push(e.constructor.name + ' ' + (performance.now() - t < 200))); });</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        settle(&mut rt);
        assert_eq!(
            answer(&mut rt, "window.result"),
            expected(r#"["RangeError true"]"#)
        );
    });
}

/// Calls whose promises nobody keeps leave nothing behind: 20,000 keys and 20,000 digests, and a
/// collection after them.
#[test]
fn calls_that_nobody_keeps_are_collected() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>window.done = 0; (async () => { \
            for (let i = 0; i < 20000; i++) { \
              await crypto.subtle.importKey('raw', new Uint8Array(32), {name: 'HMAC', hash: 'SHA-256'}, false, ['sign']); \
              crypto.subtle.digest('SHA-1', new Uint8Array(1000)); } \
            window.done = 1; })();</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        settle(&mut rt);
        assert_eq!(answer(&mut rt, "window.done"), expected("1"));
        let before = rt.heap_size();
        rt.collect();
        assert!(
            rt.heap_size() < before.max(1 << 20) / 2 + (4 << 20),
            "{before} bytes before a collection, {} after",
            rt.heap_size()
        );
    });
}
