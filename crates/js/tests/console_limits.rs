//! The bounds of the methods of `console` that keep state (the Console
//! Standard's count map, timer table and group stack): a page controls the
//! number and length of labels and the number of groups, and none of them
//! grows memory or the length of a line without a bound. Also objects that
//! are large or cyclic.

#![allow(clippy::unwrap_used, reason = "a test program")]

mod common;

use common::{Output, on_big_stack, runtime};

/// The lines that a script writes (with `print` and `console`).
fn lines(source: &str) -> Vec<String> {
    let source = source.to_owned();
    on_big_stack(move || {
        let mut rt = runtime(false);
        rt.eval(&source).unwrap();
        rt.host_data_mut::<Output>().unwrap().take()
    })
}

#[test]
fn counters_are_limited_in_number_and_length() {
    let out = lines(
        "for (let i = 0; i < 5000; i++) console.count('l' + i); \
         print('---'); console.count('l0'); console.count('l4999'); \
         console.count('z'.repeat(5000)); console.countReset('l1'); console.count('l1')",
    );
    let at = out.iter().position(|l| l == "---").unwrap();
    assert_eq!(at, 1000, "the first 1000 labels count");
    // A label over the limit is not counted; one under it goes on.
    assert_eq!(out[at + 1], "l0: 2");
    assert_eq!(out.len(), at + 3, "{:?}", &out[at..]);
    assert_eq!(out[at + 2], "l1: 1");
}

#[test]
fn timers_are_limited_in_number_and_length() {
    let out = lines(
        "for (let i = 0; i < 5000; i++) console.time('t' + i); \
         console.timeLog('t4999'); console.timeLog('t'.padEnd(5000, 'x')); \
         console.timeLog('t999'); console.timeEnd('t0'); console.timeEnd('t0')",
    );
    assert!(
        out[0].starts_with("Timer 't4999' does not exist"),
        "{out:?}"
    );
    // The label is cut to 1000 characters; no timer has that label.
    assert!(out[1].starts_with("Timer 'txxx"), "{:?}", &out[1][..20]);
    assert!(out[1].len() < 1100);
    assert!(out[2].starts_with("t999: "), "{out:?}");
    assert!(out[3].starts_with("t0: "), "{out:?}");
    assert_eq!(out[4], "Timer 't0' does not exist");
    assert_eq!(out.len(), 5);
}

#[test]
fn indentation_of_groups_is_limited() {
    let out = lines(
        "for (let i = 0; i < 100000; i++) console.group(); \
         console.log('deep'); \
         for (let i = 0; i < 100000; i++) console.groupEnd(); \
         console.log('end'); console.groupEnd(); console.groupEnd(); console.log('end2')",
    );
    assert_eq!(out.len(), 3);
    assert_eq!(out[0], format!("{}deep", "  ".repeat(20)));
    assert_eq!(out[1], "end");
    assert_eq!(out[2], "end2");
}

#[test]
fn large_and_cyclic_values_print_in_bounded_text() {
    let out = lines(
        "const c = {}; c.self = c; c.list = [c, c]; \
         const big = Array.from({length: 200000}, (_, i) => i); \
         const wide = {}; for (let i = 0; i < 5000; i++) wide['k' + i] = 'v'.repeat(100); \
         let deep = {}; for (let i = 0; i < 100000; i++) deep = {deep}; \
         console.group('g'); console.dir(c); console.table(big); console.dir(wide); \
         console.dirxml(deep); console.assert(false, deep, big); console.trace(c); \
         console.groupEnd();",
    );
    assert_eq!(out.len(), 7);
    assert!(out[1].contains("[Circular *1]"), "{}", out[1]);
    for line in &out {
        assert!(line.len() < 5 << 20, "{}", line.len());
    }
}
