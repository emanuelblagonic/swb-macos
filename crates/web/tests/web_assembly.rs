//! The JavaScript API of WebAssembly (ADR 0070) against Chrome 159: each
//! script of `web_assembly/` records expressions with their values and errors
//! (`lib.js` has the record and a writer of modules), and the text file with
//! the same name is what Chrome records. Each runs with and without the GC
//! stress mode, in virtual time.
//!
//! To make a text file again, load a page with `lib.js` and the script in an
//! async function, and take `out.join('\n')`.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::time::Duration;

use common::{answer, load_in, on_big_stack};
use swb_web::ClockMode;

const LIB: &str = include_str!("web_assembly/lib.js");

/// Where swb differs on purpose: the start of the recorded line and swb's
/// value.
const DEPARTURES: &[(&str, &str)] = &[
    // The stack switching of JSPI is not there.
    (
        "Object.getOwnPropertyNames(WebAssembly).join()",
        r#""compile,validate,instantiate,Module,Instance,Table,Memory,Global,Tag,JSTag,Exception,CompileError,LinkError,RuntimeError,compileStreaming,instantiateStreaming""#,
    ),
    // `toFixedLengthBuffer()` and `toResizableBuffer()` are not there.
    (
        "W.Memory.length+",
        r#""1 length,name,prototype|constructor,grow,buffer|[object WebAssembly.Memory]""#,
    ),
    (
        "typeof m.toResizableBuffer",
        r#""undefinedundefinedundefined""#,
    ),
    // Chrome names the largest number, not the limit.
    (
        r#"new W.Instance(new W.Module(M({types:[[[],[]]],imports:[["a","b",[2,1,2,3]]]})),{a:{b:new W.Memory({initial:2})"#,
        r#"! LinkError WebAssembly.Instance(): Import #0 "a" "b": memory import has no maximum limit, expected at most 3"#,
    ),
    // The types of the garbage collection proposal are not there.
    ("new W.Table({element:\"i31ref\"", NO_TABLE_TYPE),
    ("new W.Table({element:\"anyref\"", NO_TABLE_TYPE),
    ("new W.Table({element:\"eqref\"", NO_TABLE_TYPE),
    (
        "new W.Global({value:\"anyref\"",
        "! TypeError WebAssembly.Global(): Descriptor property 'value' must be a WebAssembly type",
    ),
    // A `DataView` is a `BufferSource` (Web IDL); Chrome refuses it.
    ("W.validate(new DataView(", "true"),
    (
        "new W.Module(new DataView(",
        "[object WebAssembly.Module] {}",
    ),
    (
        "await W.compile(new DataView(",
        "[object WebAssembly.Module] {}",
    ),
    // The specification has sequences; Chrome reads `length`.
    (
        r#"new W.Exception(new W.Tag({parameters:["i32"]}),{})"#,
        NOT_ITERABLE,
    ),
    ("new W.Tag({parameters:{}})", NOT_ITERABLE),
    ("new W.Tag({parameters:{length:1", NOT_ITERABLE),
];

const NO_TABLE_TYPE: &str = "! TypeError WebAssembly.Table(): Descriptor property 'element' must \
                             be a WebAssembly reference type";

const NOT_ITERABLE: &str =
    "! TypeError object is not iterable (cannot read property Symbol(Symbol.iterator))";

/// The record of a script.
fn record(script: &str, stress: bool) -> String {
    let page = format!(
        "<!doctype html><script>{LIB}</script><script>(async () => {{{script}}})()\
         .catch(e => out.push('FAILED ' + e)).then(() => {{ window.done = true }})</script>"
    );
    let mut rt = load_in(&page, stress, ClockMode::Virtual);
    for _ in 0..1000 {
        if answer(&mut rt, "window.done === true") == true {
            break;
        }
        rt.run_due_tasks(Duration::from_secs(5));
    }
    let text = answer(&mut rt, "out.join('\\n')");
    text.as_str().unwrap_or("no text").to_owned()
}

/// Compares the record with Chrome's; `name` for the messages.
fn compare(name: &'static str, script: &'static str, chrome: &'static str) {
    let failures = on_big_stack(move || {
        let mut failures = Vec::new();
        for stress in [false, true] {
            let got = record(script, stress);
            let (got, want): (Vec<_>, Vec<_>) = (got.lines().collect(), chrome.lines().collect());
            if got.len() != want.len() {
                failures.push(format!("{} lines, not {}", got.len(), want.len()));
            }
            for (got, want) in got.into_iter().zip(want) {
                let departure = DEPARTURES.iter().find(|(start, _)| want.starts_with(start));
                let want = match (departure, want.split_once("  =>  ")) {
                    (Some((_, value)), Some((expression, _))) => {
                        format!("{expression}  =>  {value}")
                    }
                    _ => want.to_owned(),
                };
                if got != want {
                    failures.push(format!(
                        "{name} (stress {stress})\n  expected: {want}\n  actual:   {got}"
                    ));
                }
            }
        }
        failures
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn interfaces_and_arguments() {
    compare(
        "interfaces",
        include_str!("web_assembly/interfaces.js"),
        include_str!("web_assembly/interfaces.txt"),
    );
}

#[test]
fn compilation_calls_and_identity() {
    compare(
        "behaviour",
        include_str!("web_assembly/behaviour.js"),
        include_str!("web_assembly/behaviour.txt"),
    );
}

#[test]
fn buffer_sources_and_responses() {
    compare(
        "sources",
        include_str!("web_assembly/sources.js"),
        include_str!("web_assembly/sources.txt"),
    );
}

#[test]
fn memories_and_calls_that_nest() {
    compare(
        "memory",
        include_str!("web_assembly/memory.js"),
        include_str!("web_assembly/memory.txt"),
    );
}

#[test]
fn imports_and_what_they_make() {
    compare(
        "imports",
        include_str!("web_assembly/imports.js"),
        include_str!("web_assembly/imports.txt"),
    );
}
