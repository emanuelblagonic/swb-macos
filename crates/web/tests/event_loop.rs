//! The event loop of feature 5b (HTML §8.1.7, §8.7, §8.8; ADR 0028
//! section 7): the cases of the Chromium probe
//! `tools/probes/web-event-loop.json` (the order of tasks, microtasks and
//! timers, the nesting clamp, timer arguments and ids, `error` and
//! `unhandledrejection` events, the checkpoint after callbacks, the clock),
//! each with and without the GC stress mode, in virtual time; the console
//! lines of canceled and not canceled reports; the limits (the budget of a
//! document, the heap limit, the timer limit); finalization cleanups.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

#[path = "event_loop/cases.rs"]
mod cases;
mod common;

use std::time::{Duration, Instant};

use common::{Departure, answer, expected, load_in, on_big_stack, probe_failures_in};
use swb_web::{ClockMode, ConsoleLevel, ScriptRuntime};

/// The values where swb departs from Chromium on purpose.
const SWB_VALUES: &[Departure] = &[(
    "errors",
    6,
    r#"[["Uncaught SyntaxError: reported", "SyntaxError", false, 1, 42], ["Uncaught 5", "number", false, 0, 0]]"#,
    "reportError of a value that is not an error object has no position in swb (Chromium: the call)",
)];

#[test]
fn probe_cases() {
    let failures = probe_failures_in(cases::CASES, SWB_VALUES, ClockMode::Virtual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The error lines of the console.
fn errors(rt: &ScriptRuntime) -> Vec<String> {
    rt.console_messages()
        .into_iter()
        .filter(|m| m.level == ConsoleLevel::Error)
        .map(|m| m.text)
        .collect()
}

/// Runs the event loop in virtual time until no task waits (at most
/// `steps` tasks).
fn settle(rt: &mut ScriptRuntime, steps: usize) {
    let mut ran = 0;
    while ran < steps {
        let n = rt.run_due_tasks(Duration::from_secs(5));
        ran += n;
        match rt.next_task_time() {
            Some(time) if n == 0 => rt.clock().advance_to(time),
            Some(_) => {}
            None => break,
        }
    }
}

#[test]
fn reports_go_to_the_console_unless_a_listener_cancels_them() {
    on_big_stack(|| {
        for stress in [false, true] {
            let page = "<!DOCTYPE html><script>window.addEventListener('error', (e) => { if (e.message.includes('quiet')) e.preventDefault(); }); window.addEventListener('unhandledrejection', (e) => { if (String(e.reason).includes('quiet')) e.preventDefault(); });</script>\
                <script>throw new Error('loud');</script><script>throw new Error('quiet');</script>\
                <script>Promise.reject('loud rejection'); Promise.reject('quiet rejection'); setTimeout(() => null.x, 5); setTimeout(() => { throw 'quiet timer'; }, 5);</script>";
            let mut rt = load_in(page, stress, ClockMode::Virtual);
            settle(&mut rt, 10);
            assert_eq!(
                errors(&rt),
                [
                    "Uncaught Error: loud",
                    "Uncaught (in promise) loud rejection",
                    "Uncaught TypeError: Cannot read properties of null (reading 'x')",
                ],
                "stress {stress}"
            );
        }
    });
}

#[test]
fn an_error_in_an_error_listener_goes_to_the_console_only() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>window.n = 0; window.addEventListener('error', () => { n++; throw new Error('in the listener'); });</script><script>throw new Error('first');</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        assert_eq!(answer(&mut rt, "n"), expected("1"));
        assert_eq!(
            errors(&rt),
            ["Uncaught Error: in the listener", "Uncaught Error: first"]
        );
    });
}

#[test]
fn compile_errors_fire_error_events_with_a_syntax_error() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>window.E = []; window.addEventListener('error', (e) => E.push([e.message.startsWith('Uncaught SyntaxError'), e.error instanceof SyntaxError, e.filename, e.lineno, e.colno]));</script><script>\n  let x = ;</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        assert_eq!(
            answer(&mut rt, "E"),
            expected(r#"[[true, true, "file:///probe/page.html", 2, 11]]"#)
        );
    });
}

#[test]
fn interval_zero_and_timer_chains_stay_responsive() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>window.n = 0; setInterval(() => n++, 0); window.c = 0; (function f() { c++; setTimeout(f, 0); })();</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        // One turn runs the due tasks within its budget and returns.
        let started = Instant::now();
        rt.run_due_tasks(Duration::from_millis(20));
        assert!(started.elapsed() < Duration::from_secs(1));
        // 100 ms of virtual time: both clamp to 4 ms after level 5.
        for _ in 0..200 {
            if rt.run_due_tasks(Duration::from_secs(1)) == 0 {
                let next = rt.next_task_time().unwrap();
                if next > 100.0 {
                    break;
                }
                rt.clock().advance_to(next);
            }
        }
        assert_eq!(
            answer(&mut rt, "[n > 20 && n < 40, c > 20 && c < 40]"),
            expected("[true, true]")
        );
        assert_eq!(rt.active_timers(), 2);
    });
}

#[test]
fn an_endless_timer_and_microtask_chain_end_at_the_time_limit() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>setTimeout(() => { for (;;) {} }, 1); setTimeout(() => { window.after = 1; }, 2); setTimeout(() => { (function f() { queueMicrotask(f); })(); }, 3); setTimeout(() => { window.last = 1; }, 4);</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        rt.set_time_limit(Duration::from_millis(100));
        settle(&mut rt, 10);
        assert!(!rt.stopped());
        assert_eq!(
            answer(&mut rt, "[window.after, window.last]"),
            expected("[1, 1]")
        );
        let errors = errors(&rt);
        assert_eq!(
            errors.iter().filter(|e| e.contains("time limit")).count(),
            2,
            "{errors:?}"
        );
    });
}

/// The getters of a thrown object run until the limit for the text of its report. The report
/// goes on without them, and the script that made it ends: before, such a loop never did.
#[test]
fn a_loop_of_reports_with_endless_getters_ends_at_the_time_limit() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>setTimeout(() => { const o = { get message() { for (;;); } }; for (;;) { try { reportError(o); } catch {} } }, 1); setTimeout(() => { window.last = 1; }, 2);</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        rt.set_time_limit(Duration::from_millis(100));
        settle(&mut rt, 10);
        assert_eq!(answer(&mut rt, "window.last"), expected("1"));
    });
}

/// One call of `atob()` or `btoa()` with a long text takes longer than the limit, and the
/// script ends after it: a loop of such calls has too few steps for the countdown.
#[test]
fn long_base64_calls_reach_the_time_limit() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>const text = 'A'.repeat(1 << 22); setTimeout(() => { atob(text); window.decoded = 1; }, 1); setTimeout(() => { btoa(text); window.encoded = 1; }, 2); setTimeout(() => { window.last = [window.decoded, window.encoded]; }, 3);</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        rt.set_time_limit(Duration::from_millis(1));
        settle(&mut rt, 10);
        rt.set_time_limit(Duration::from_secs(5));
        assert_eq!(
            answer(&mut rt, "window.last.map((v) => v ?? null)"),
            expected("[null, null]")
        );
    });
}

#[test]
fn long_tasks_use_the_budget_of_the_document() {
    on_big_stack(|| {
        // The timers are a second apart: the work of a task (2e7 steps, 100 ms of virtual page
        // time) moves the clock, so timers 1 ms apart would all be due when the first ends,
        // and `load_in` would run them before the test sets the budget.
        let page = "<!DOCTYPE html><script>window.ran = 0; for (let i = 0; i < 20; i++) setTimeout(() => { ran++; const t = Date.now(); const end = performance.now() + 1e9; let k = 0; while (k < 2e7) k++; }, 1000 * i);</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        // Each task takes well over 50 ms; the budget stops the document
        // after a few, before the time limit acts.
        rt.set_script_budget(Duration::from_millis(150));
        rt.set_time_limit(Duration::from_secs(10));
        settle(&mut rt, 30);
        assert!(rt.stopped());
        assert!(!rt.failed());
        assert_eq!(rt.next_task_time(), None);
    });
}

/// The busy loop of a long task of 80 ms of real time (the speed of the build does not matter).
const BUSY: &str = "function busy() { const t = Date.now(); while (Date.now() - t < 80) {} }";

/// Animation frame callbacks of 80 ms each (long tasks), one per frame, for more than the
/// budget: the page yields to the rendering update after each, so the budget does not count
/// them (ADR 0028 section 16, amendment of 2026-12-09).
#[test]
fn slow_animation_frames_do_not_use_the_budget() {
    on_big_stack(|| {
        let page = format!(
            "<!DOCTYPE html><script>{BUSY} window.frames = 0; function f() {{ frames++; busy(); requestAnimationFrame(f); }} requestAnimationFrame(f);</script>"
        );
        let mut rt = load_in(&page, false, ClockMode::Real);
        rt.set_script_budget(Duration::from_millis(150));
        rt.set_time_limit(Duration::from_secs(10));
        for i in 0..8 {
            rt.run_animation_frame_callbacks(f64::from(i) * 16.7);
        }
        assert!(!rt.stopped());
        assert_eq!(rt.long_task_time(), Duration::ZERO);
        assert_eq!(answer(&mut rt, "window.frames"), expected("8"));
    });
}

/// Many slow callbacks that wait for one frame run without input or rendering between them:
/// they are exempt only while their summed time in the frame is below the time limit of a
/// task, and the budget stops the document after that.
#[test]
fn many_slow_callbacks_in_one_frame_use_the_budget() {
    on_big_stack(|| {
        let page = format!(
            "<!DOCTYPE html><script>{BUSY} window.ran = 0; for (let i = 0; i < 30; i++) requestAnimationFrame(() => {{ ran++; busy(); }});</script>"
        );
        let mut rt = load_in(&page, false, ClockMode::Real);
        rt.set_script_budget(Duration::from_millis(150));
        rt.set_time_limit(Duration::from_millis(100));
        rt.run_animation_frame_callbacks(0.0);
        assert!(rt.stopped());
        assert!(!rt.failed());
    });
}

/// A timer task that takes as long as the frames above still counts: the exemption is for the
/// animation frame callbacks, which a rendering update follows.
#[test]
fn slow_timer_tasks_between_animation_frames_still_use_the_budget() {
    on_big_stack(|| {
        let page = format!(
            "<!DOCTYPE html><script>{BUSY} function g() {{ requestAnimationFrame(g); }} requestAnimationFrame(g); function f() {{ busy(); setTimeout(f, 0); }} setTimeout(f, 0);</script>"
        );
        let mut rt = load_in(&page, false, ClockMode::Real);
        rt.set_script_budget(Duration::from_millis(150));
        rt.set_time_limit(Duration::from_secs(10));
        // The timers wait in real time (the chain's delay grows to 4 ms), so loop on the clock.
        let started = Instant::now();
        while !rt.stopped() && started.elapsed() < Duration::from_secs(20) {
            rt.run_animation_frame_callbacks(0.0);
            rt.run_due_tasks(Duration::from_secs(5));
        }
        assert!(rt.stopped());
    });
}

#[test]
fn the_heap_limit_marks_the_runtime_as_failed() {
    on_big_stack(|| {
        let mut rt = load_in("<!DOCTYPE html>", false, ClockMode::Virtual);
        rt.set_heap_limit(8 << 20);
        let result = rt.run_classic_script(
            "const a = []; for (;;) a.push({ x: [1, 2, 3] });",
            "file:///hog.js",
        );
        assert!(result.is_err());
        assert!(rt.stopped());
        assert!(rt.failed());
    });
}

#[test]
fn the_timer_limit_ends_the_task() {
    on_big_stack(|| {
        let mut rt = load_in("<!DOCTYPE html>", false, ClockMode::Virtual);
        let result = rt.run_classic_script(
            "for (;;) setTimeout(() => {}, 1e9, 1, 2, 3);",
            "file:///timers.js",
        );
        assert!(result.is_err());
        assert!(rt.active_timers() <= (1 << 20) / 4);
        // String handlers count their bytes (32 MiB).
        let mut rt = load_in("<!DOCTYPE html>", false, ClockMode::Virtual);
        let result = rt.run_classic_script(
            "const s = ' '.repeat(4 << 20); for (;;) setTimeout(s, 1e9);",
            "file:///code.js",
        );
        assert!(result.is_err());
        assert_eq!(rt.active_timers(), 8);
        // Cleared timers do not count.
        let mut rt = load_in("<!DOCTYPE html>", false, ClockMode::Virtual);
        rt.run_classic_script(
            "for (let i = 0; i < 300000; i++) clearTimeout(setTimeout(() => {}, 1e9));",
            "file:///cleared.js",
        )
        .unwrap();
        rt.run_classic_script(
            "const s = ' '.repeat(4 << 20); for (let i = 0; i < 100; i++) clearTimeout(setTimeout(s, 1e9));",
            "file:///cleared-code.js",
        )
        .unwrap();
    });
}

#[test]
fn finalization_cleanups_run_as_tasks() {
    on_big_stack(|| {
        let page = "<!DOCTYPE html><script>window.held = []; window.registry = new FinalizationRegistry((h) => held.push(h)); (function () { for (let i = 0; i < 3; i++) registry.register({}, 'v' + i); })();</script>";
        let mut rt = load_in(page, false, ClockMode::Virtual);
        rt.collect();
        settle(&mut rt, 10);
        assert_eq!(
            answer(&mut rt, "held.sort().join()"),
            expected(r#""v0,v1,v2""#)
        );
    });
}

#[test]
fn evaluations_wait_for_timers_in_virtual_time() {
    on_big_stack(|| {
        let mut rt = load_in("<!DOCTYPE html>", false, ClockMode::Virtual);
        let started = Instant::now();
        assert_eq!(
            answer(
                &mut rt,
                "new Promise((r) => setTimeout(() => r([performance.now() >= 10000, Date.now() - performance.timeOrigin >= 9999]), 10000))"
            ),
            expected("[true, true]")
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        // A promise that never settles is an error once no task is left.
        assert_eq!(
            answer(&mut rt, "new Promise(() => {})"),
            expected(r#""error: Error: the promise did not settle in time""#)
        );
    });
}

#[test]
fn the_clock_starts_at_a_fixed_time() {
    on_big_stack(|| {
        let clock = swb_web::PageClock::new(ClockMode::Virtual, Some(1_700_000_000_000.0));
        let mut rt = ScriptRuntime::new(clock.clone()).unwrap();
        clock.advance_to(1234.5);
        let date = rt.evaluate("[Date.now(), new Date().getTime(), performance.timeOrigin, performance.now(), new Event('x').timeStamp]", swb_web::JsonForm::Strict);
        assert_eq!(
            date,
            swb_web::Evaluation::Value(
                "[1700000001234,1700000001234,1700000000000,1234.5,1234.5]".to_owned()
            )
        );
    });
}
