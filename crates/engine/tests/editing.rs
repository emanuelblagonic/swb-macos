//! Editable content (ADR 0168): the caret, typing, `execCommand`, the order
//! of the events, undo and compositions, in pages with JavaScript on.
//!
//! `editing/cases.json` has cases measured in Chromium 159: the markup with
//! the selection, the keys and commands, the markup afterwards.
//! `editing/departures.json` has swb's markup where it differs on purpose,
//! with the reason. `editing/helpers.js` has the functions of the page that
//! both browsers ran.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use swb_engine::{CompositionStep, Evaluation, JsonForm, Key, Modifiers, MouseButton, Page, Size};
use swb_net::NetworkFetcher;

mod common;
use common::{Site, finish_loading, new_page, on_page_thread, render_viewport, rgb, settle};

const HELPERS: &str = include_str!("editing/helpers.js");

/// A page with JavaScript on and `body`, with the helpers.
fn open(site: &Site, body: &str) -> Page {
    let html = format!(
        "<!DOCTYPE html><meta charset=utf-8><style>body{{margin:0;font:16px/20px \
         sans-serif}}p{{margin:0}}</style>{body}"
    );
    let url = site.page("page.html", &html);
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    // The scripts of the tests are not actions of the user.
    page.set_evaluation_activation(false);
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(30));
    run(&mut page, &format!("{HELPERS};0"));
    page
}

/// The value of a script.
fn run(page: &mut Page, source: &str) -> Value {
    match page.evaluate(source, JsonForm::Strict) {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap_or(Value::String(text)),
        other => panic!("{source}: {other:?}"),
    }
}

fn text(page: &mut Page, source: &str) -> String {
    match run(page, source) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// Presses a key: a name (`Enter`), with modifiers (`Shift+Enter`), or a
/// character.
fn press(page: &mut Page, spec: &str) {
    let mut parts: Vec<&str> = if spec.chars().count() > 1 {
        spec.split('+').collect()
    } else {
        vec![spec]
    };
    let name = parts.pop().unwrap();
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        match part {
            "Shift" => modifiers.shift = true,
            "Alt" => modifiers.alt = true,
            "Ctrl" => modifiers.ctrl = true,
            "Meta" => modifiers.meta = true,
            other => panic!("{other}"),
        }
    }
    if !cfg!(target_os = "macos") {
        // The same steps with the keys of the other systems.
        modifiers.ctrl |= modifiers.alt | modifiers.meta;
        modifiers.alt = false;
        modifiers.meta = false;
    }
    let key = match name {
        "Enter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Tab" => Key::Tab,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "Home" => Key::Home,
        "End" => Key::End,
        character => Key::Character(character.to_owned()),
    };
    page.key_down(&key, modifiers);
    page.key_up(&key, modifiers);
}

/// A step of a case: a key, text to type, or a command.
fn step(page: &mut Page, step: &Value) {
    match step {
        Value::String(s) if s.len() > 1 && s.starts_with(|c: char| c.is_ascii_uppercase()) => {
            press(page, s);
        }
        Value::String(s) => {
            for c in s.chars() {
                press(
                    page,
                    &if c == '\n' {
                        "Enter".to_owned()
                    } else {
                        c.to_string()
                    },
                );
            }
        }
        command => {
            let empty = Value::from("");
            let value = command.get("v").unwrap_or(&empty);
            let source = format!("document.execCommand({}, false, {value})", command["c"]);
            run(page, &source);
        }
    }
}

/// The text that a step inserts in place of the selection, if `steps` is one
/// deletion of the selection.
fn deletion(steps: &[Value]) -> Option<&str> {
    let [step] = steps else {
        return None;
    };
    match (step.as_str(), step["c"].as_str()) {
        (Some("Backspace" | "Delete" | "Enter"), _) | (_, Some("delete" | "forwardDelete")) => {
            Some("")
        }
        (Some(text), _) if text.chars().count() == 1 => Some(text),
        (_, Some("insertText")) => step["v"].as_str(),
        _ => None,
    }
}

fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The measured cases, in one page each hundred (so that a broken case does
/// not stop the others).
#[test]
fn measured_cases() {
    let cases: Vec<(String, Vec<Value>, String)> =
        serde_json::from_str(include_str!("editing/cases.json")).unwrap();
    let departures: Vec<(String, Vec<Value>, String, String)> =
        serde_json::from_str(include_str!("editing/departures.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-cases");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        let mut failures = Vec::new();
        for (html, steps, chromium) in &cases {
            // Only macOS has a key that deletes to the start of the line.
            let line_key = steps.iter().any(|s| s == "Meta+Backspace");
            if line_key && !cfg!(target_os = "macos") {
                continue;
            }
            let departure = departures.iter().find(|d| d.0 == *html && d.1 == *steps);
            let want = departure.map_or(chromium, |d| &d.2);
            run(&mut page, &format!("put({});0", Value::from(html.as_str())));
            // What a deletion must not touch needs no measurement. A selection
            // of collapsed white space is a caret (as in Chromium).
            let keep = "!!(KEEP=outside())&&!!plain(''+getSelection().getRangeAt(0))";
            let deletes =
                html.contains('[') && deletion(steps).is_some() && text(&mut page, keep) == "true";
            for s in steps {
                step(&mut page, s);
            }
            let got = text(&mut page, "show()");
            if deletes {
                let new = Value::from(plain(deletion(steps).unwrap_or_default()));
                let same = format!("''+outside()==''+[KEEP[0]+{new},KEEP[1]]");
                if text(&mut page, &same) != "true" {
                    failures.push(format!("{html}\t{steps:?}\n  loses text: {got}"));
                }
            }
            if got != *want {
                let steps = Value::Array(steps.clone());
                failures.push(format!(
                    "{html}\t{steps}\n  expected {want}\n  got      {got}"
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {} cases:\n{}",
            failures.len(),
            cases.len(),
            failures.join("\n")
        );
    });
}

/// Cases measured in hosts for plain text, as chat inputs have them: the host
/// has `white-space: pre-wrap` itself, or is `plaintext-only`. Chromium
/// makes a text node for each typed line break; adjacent text nodes compare
/// as one.
#[test]
fn hosts_of_plain_text() {
    let cases: Vec<(String, String, Vec<Value>, String)> =
        serde_json::from_str(include_str!("editing/hosts.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-hosts");
        let mut failures = Vec::new();
        for host in cases.chunk_by(|a, b| a.0 == b.0) {
            let mut page = open(&site, &format!("<div id=h {}></div>", host[0].0));
            for (attr, html, steps, chromium) in host {
                run(&mut page, &format!("put({});0", Value::from(html.as_str())));
                for s in steps {
                    step(&mut page, s);
                }
                let got = text(&mut page, "show()").replace("\"\"", "");
                let want = chromium.replace("\"\"", "");
                if got != want {
                    failures.push(format!(
                        "{attr}\n{html}\t{steps:?}\n  expected {want}\n  got      {got}"
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// The command and the names of the checks of a failure of `fuzz`.
fn kind_of_failure(failure: &str) -> String {
    let words = failure.lines().enumerate().filter_map(|(i, line)| match i {
        0 => line.split(' ').nth(1),
        1 | 2 => None,
        _ => line.trim().split(':').next(),
    });
    words.collect::<Vec<_>>().join(", ")
}

/// Edits of random selections in random content: only the selected content
/// goes, the next letter is in its place, undo and redo give the same
/// markup. `SWB_EDIT_SEEDS` sets the number of the contents.
#[test]
fn deletions_keep_the_other_content() {
    on_page_thread(|| {
        let site = Site::new("editing-random");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        // The number and the shortest of each kind.
        let mut failures: BTreeMap<String, (usize, String)> = BTreeMap::new();
        let seeds = std::env::var("SWB_EDIT_SEEDS").map_or(1500, |n| n.parse().unwrap());
        for seed in 1..=seeds {
            if seed % 500 == 0 {
                // The scripts of one page have a limit.
                page = open(&site, "<div id=h contenteditable></div>");
            }
            let failure = text(&mut page, &format!("fuzz({seed})"));
            if !failure.is_empty() {
                let (count, shortest) = failures.entry(kind_of_failure(&failure)).or_default();
                *count += 1;
                if shortest.is_empty() || failure.len() < shortest.len() {
                    *shortest = failure;
                }
            }
        }
        let report: Vec<String> = failures
            .iter()
            .map(|(kind, (count, failure))| format!("{count} x {kind}\n{failure}"))
            .collect();
        assert!(report.is_empty(), "of {seeds}:\n{}", report.join("\n"));
    });
}

/// The log of `logev`: the kinds of the records of mutations are not
/// compared (another way to the same document), nor is `keyup`.
fn log(page: &mut Page, selection: bool) -> Vec<String> {
    let Value::Array(lines) = run(page, "LOG.splice(0)") else {
        panic!("no log");
    };
    lines
        .iter()
        .filter_map(Value::as_str)
        .filter(|l| !l.starts_with("keyup") && (selection || !l.starts_with("selectionchange")))
        .map(|l| if l.starts_with("MO") { "MO" } else { l }.to_owned())
        .collect()
}

/// The events of an edit, with their data, their ranges and the selection
/// when they fire, in the order of Chromium 159. `ins`: text that is not
/// typed; `ime`: a step of a composition.
#[test]
fn the_order_of_events() {
    // The attribute's value, the markup, the steps, the markup afterwards,
    // the events.
    type Case = (String, String, Vec<Value>, String, Vec<String>);
    let cases: Vec<Case> = serde_json::from_str(include_str!("editing/events.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-events");
        let mut failures = Vec::new();
        for attr in ["", "=plaintext-only"] {
            let mut page = open(&site, &format!("<div id=h contenteditable{attr}></div>"));
            run(&mut page, "logev(document);0");
            for (_, html, steps, show, events) in cases.iter().filter(|c| c.0 == attr) {
                run(&mut page, &format!("put({});0", Value::from(html.as_str())));
                settle(&mut page);
                run(&mut page, "LOG.length=0;0");
                let mut composing = false;
                for s in steps {
                    if let Some(text) = s["ime"].as_str() {
                        composing = true;
                        page.compose(&CompositionStep::Update(text.to_owned()));
                    } else if let Some(text) = s["ins"].as_str() {
                        if composing {
                            page.compose(&CompositionStep::Commit(text.to_owned()));
                        } else {
                            page.insert_text(text);
                        }
                    } else if let Some(key) = s["key"].as_str() {
                        let shift = if s["cmd"] == "redo" { "Shift+" } else { "" };
                        press(&mut page, &format!("Meta+{shift}{key}"));
                    } else {
                        step(&mut page, s);
                    }
                    if steps.len() > 1 {
                        settle(&mut page);
                    }
                }
                settle(&mut page);
                let got = text(&mut page, "show()");
                let got_events = log(&mut page, steps.len() == 1);
                if got != *show || got_events != *events {
                    let steps = Value::Array(steps.clone());
                    failures.push(format!(
                        "{html}\t{steps}\n  expected {show}\n    {}\n  got {got}\n    {}",
                        events.join("\n    "),
                        got_events.join("\n    ")
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "cases:\n{}", failures.join("\n"));
    });
}

/// `Selection.modify()`: each place on the way through the content, measured
/// in Chromium 159. Rows: the markup, the granularity, the direction, the
/// places (relative to the host). Three rows have swb's places: End goes before
/// the space where a line wraps, after a rule there is one place, and there
/// is none after a table at the end.
#[test]
fn selection_modify() {
    let cases: Vec<(String, String, String, Vec<String>)> =
        serde_json::from_str(include_str!("editing/motion.json")).unwrap();
    // Extending and collapsing: the markup, the steps, the selection.
    let steps: Vec<(&str, &[&str], &str)> = vec![
        (
            "<p>ab|cd</p>",
            &["extend forward character", "extend forward character"],
            "#h/0/0:2 #h/0/0:4",
        ),
        (
            "<p>ab|cd</p>",
            &["extend backward word"],
            "#h/0/0:2 #h/0/0:0",
        ),
        ("<p>a[b]cd</p>", &["move forward character"], "#h/0/0:2"),
        ("<p>a[b]cd</p>", &["move backward character"], "#h/0/0:1"),
        (
            "<p>a[b]cd</p>",
            &["extend backward character", "extend backward character"],
            "#h/0/0:1 #h/0/0:0",
        ),
        ("<p>a[b]cd</p>", &["move forward word"], "#h/0/0:4"),
        ("<p>a[bc]d ef</p>", &["move backward word"], "#h/0/0:0"),
        ("<p>a[bc]d ef</p>", &["move left word"], "#h/0/0:0"),
        (
            "<p>a[bc]d ef</p>",
            &["extend forward line"],
            "#h/0/0:1 #h/0/0:7",
        ),
        ("<p>a[bc]d ef</p>", &["move forward line"], "#h/0/0:7"),
        ("<p>a[bc]d ef</p>", &["move left lineboundary"], "#h/0/0:0"),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-modify");
        let mut page = open(
            &site,
            "<div id=h contenteditable style='width:100px'></div>",
        );
        let mut failures = Vec::new();
        for (html, unit, direction, places) in &cases {
            let source = format!(
                "put({}); (() => {{ const out = [sel()]; for (let i = 0; i < 40; i++) {{ \
                 getSelection().modify('move', '{direction}', '{unit}'); \
                 if (sel() === out.at(-1)) break; out.push(sel()); }} \
                 return out.map((s) => s.replaceAll('#h', '')).join(' '); }})()",
                Value::from(html.as_str())
            );
            let got = text(&mut page, &source);
            let want = places.join(" ");
            if got != want {
                failures.push(format!(
                    "{html} {unit} {direction}\n  expected {want}\n  got      {got}"
                ));
            }
        }
        for (html, moves, want) in &steps {
            run(&mut page, &format!("put({});0", Value::from(*html)));
            for m in *moves {
                run(
                    &mut page,
                    &format!("getSelection().modify(...'{m}'.split(' '));0"),
                );
            }
            let got = text(&mut page, "sel()");
            if got != *want {
                failures.push(format!(
                    "{html} {moves:?}\n  expected {want}\n  got      {got}"
                ));
            }
        }
        assert!(failures.is_empty(), "cases:\n{}", failures.join("\n"));
    });
}

/// The keys that move the caret; up and down keep the column.
#[test]
fn keys_move_the_caret() {
    on_page_thread(|| {
        let site = Site::new("editing-keys");
        let mut page = open(
            &site,
            "<div id=h contenteditable style='width:100px'></div>",
        );
        let mut check = |html: &str, keys: &[(&str, &str)]| {
            run(&mut page, &format!("put({});0", Value::from(html)));
            for (key, want) in keys {
                press(&mut page, key);
                assert_eq!(text(&mut page, "sel()"), *want, "{html} {key}");
            }
        };
        check(
            "<p>a|bcd ef</p><p>gh</p>",
            &[
                ("ArrowRight", "#h/0/0:2"),
                ("ArrowRight", "#h/0/0:3"),
                ("ArrowDown", "#h/1/0:2"),
                ("ArrowUp", "#h/0/0:3"),
                ("ArrowLeft", "#h/0/0:2"),
                ("Shift+ArrowRight", "#h/0/0:2 #h/0/0:3"),
                ("Shift+ArrowDown", "#h/0/0:2 #h/1/0:2"),
                ("Home", "#h/0/0:0"),
                ("End", "#h/0/0:7"),
                ("Alt+ArrowLeft", "#h/0/0:5"),
                ("Alt+ArrowRight", "#h/0/0:7"),
            ],
        );
        check(
            "<p>abcd|</p><p>a</p><p>abcd</p>",
            &[
                ("ArrowDown", "#h/1/0:1"),
                ("ArrowDown", "#h/2/0:4"),
                ("ArrowUp", "#h/1/0:1"),
                ("ArrowUp", "#h/0/0:4"),
                ("ArrowUp", "#h/0/0:0"),
                ("ArrowDown", "#h/1/0:1"),
                ("ArrowDown", "#h/2/0:4"),
                ("ArrowDown", "#h/2/0:4"),
            ],
        );
        if cfg!(target_os = "macos") {
            check(
                "<p>ab c|d</p><p>gh</p>",
                &[
                    ("Meta+ArrowLeft", "#h/0/0:0"),
                    ("Meta+ArrowRight", "#h/0/0:5"),
                    ("Meta+Shift+ArrowLeft", "#h/0/0:5 #h/0/0:0"),
                    ("Meta+ArrowDown", "#h/1/0:2"),
                    ("Meta+ArrowUp", "#h/0/0:0"),
                    ("Alt+ArrowDown", "#h/0/0:5"),
                    ("Alt+ArrowDown", "#h/1/0:2"),
                ],
            );
        }
    });
}

/// Presses at a point: the caret, words, paragraphs, Shift.
#[test]
#[allow(clippy::too_many_lines, reason = "one entry per press")]
fn presses_put_the_caret() {
    // The markup, the point, the clicks, Shift, the selection, the element
    // with the focus.
    type Press<'a> = (&'a str, (f32, f32), u32, bool, &'a str, &'a str);
    let cases: Vec<Press<'_>> = vec![
        (
            "<p>abc def</p><p>ghi</p>",
            (20.0, 10.0),
            2,
            false,
            "#h/0/0:0 #h/0/0:3",
            "div",
        ),
        (
            "<p>abc def</p><p>ghi</p>",
            (20.0, 10.0),
            3,
            false,
            "#h/0/0:0 #h/1:0",
            "div",
        ),
        (
            "<p>abc def</p><p>ghi</p>",
            (90.0, 30.0),
            1,
            false,
            "#h/1/0:3",
            "div",
        ),
        (
            "<p>abc</p><p><br></p><p>ghi</p>",
            (50.0, 30.0),
            1,
            false,
            "#h/1:0",
            "div",
        ),
        (
            "<p>abc<br><br>ghi</p>",
            (50.0, 30.0),
            1,
            false,
            "#h/0:2",
            "div",
        ),
        (
            "<div style='height:100px'>abc</div>",
            (50.0, 80.0),
            1,
            false,
            "#h/0/0:3",
            "div",
        ),
        ("", (50.0, 5.0), 1, false, "#h:0", "div"),
        (
            "<p>abc</p><p>def</p>",
            (5.0, 150.0),
            1,
            false,
            "#h/1/0:3",
            "div",
        ),
        ("", (50.0, 150.0), 1, false, "#h:0", "div"),
        (
            "<p>abc</p><ul></ul>",
            (5.0, 150.0),
            1,
            false,
            "#h/0/0:3",
            "div",
        ),
        (
            "<p>abc</p><p><br></p>",
            (50.0, 150.0),
            1,
            false,
            "#h/1:0",
            "div",
        ),
        ("<p>abc</p>", (400.0, 10.0), 1, false, "", "body"),
        (
            "<p>abc</p><p style='margin-top:40px'>ghi</p>",
            (50.0, 45.0),
            1,
            false,
            "#h/1/0:0",
            "div",
        ),
        (
            "<p>abc</p><p style='margin-top:40px'>ghi</p>",
            (50.0, 30.0),
            1,
            false,
            "#h/1/0:0",
            "div",
        ),
        (
            "<p>abc def</p><p>ghi</p>",
            (20.0, 10.0),
            1,
            false,
            "#h/0/0:2",
            "div",
        ),
        (
            "<p>|abc def</p>",
            (20.0, 10.0),
            1,
            true,
            "#h/0/0:0 #h/0/0:2",
            "div",
        ),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-press");
        let mut page = open(
            &site,
            "<div id=h contenteditable style='width:100px;height:200px'></div>",
        );
        for (html, at, clicks, shift, want, focus) in cases {
            run(
                &mut page,
                &format!("put({});document.activeElement.blur();0", Value::from(html)),
            );
            let modifiers = Modifiers {
                shift,
                ..Modifiers::NONE
            };
            for click in 1..=clicks {
                page.mouse_down(at.0, at.1, MouseButton::Primary, modifiers, click);
                page.mouse_up(at.0, at.1, MouseButton::Primary);
            }
            if !want.is_empty() {
                assert_eq!(text(&mut page, "sel()"), want, "{html} {at:?} {clicks}");
            }
            assert_eq!(
                text(&mut page, "document.activeElement.localName"),
                focus,
                "{html}"
            );
        }
    });
}

/// Focus and the selection (measured in Chromium 159): each script gives
/// the focused element and the selection.
#[test]
fn focus_and_the_selection() {
    let cases = [
        ("h.tabIndex", "-1"),
        ("h.focus()", "h #h/0/0:0"),
        (
            "getSelection().collapse(h.firstChild.firstChild,1),h.blur()",
            " #h/0/0:1",
        ),
        (
            "i.focus(),getSelection().collapse(h.firstChild.firstChild,1)",
            "h #h/0/0:1",
        ),
        (
            "h.focus(),getSelection().collapse(o.firstChild,1)",
            "h #o/0:1",
        ),
        ("h.focus(),getSelection().removeAllRanges()", "h none"),
        (
            "h.focus(),getSelection().removeAllRanges(),h.blur(),h.focus()",
            "h #h/0/0:0",
        ),
        ("h.innerHTML='',h.focus()", "h #h:0"),
        (
            "getSelection().collapse(h.firstChild.firstChild,1),h.blur(),i.focus(),h.focus()",
            "h #h/0/0:0",
        ),
        (
            "h.innerHTML='<p contenteditable=false>ab</p><p>c</p>',getSelection().removeAllRanges(),h.focus()",
            "h none",
        ),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-focus");
        let mut page = open(
            &site,
            "<div id=h contenteditable></div><input id=i value=abc><p id=o>out</p>",
        );
        for (source, want) in cases {
            let source = format!(
                "document.activeElement.blur(),getSelection().removeAllRanges(),\
                 h.innerHTML='<p>ab</p>',window.r=({source}),\
                 typeof r === 'number' ? r : document.activeElement.id + ' ' + sel()"
            );
            assert_eq!(text(&mut page, &source), want, "{source}");
        }
        // Tab goes to the host and out of it again.
        run(
            &mut page,
            "h.innerHTML='<p>ab</p>';getSelection().removeAllRanges();i.blur();h.blur();0",
        );
        press(&mut page, "Tab");
        let state = "document.activeElement.id+' '+sel()";
        assert_eq!(text(&mut page, state), "h #h/0/0:0");
        press(&mut page, "Tab");
        assert_eq!(text(&mut page, "document.activeElement.id"), "i");
        // The style sheet of the browser.
        let style = "h.contentEditable='plaintext-only',\
                     [getComputedStyle(h).whiteSpace,getComputedStyle(h).overflowWrap].join()";
        assert_eq!(text(&mut page, style), "pre-wrap,break-word");
    });
}

/// `queryCommandState`, `queryCommandValue`, `queryCommandIndeterm` and
/// `queryCommandEnabled` (measured in Chromium 159).
#[test]
#[allow(clippy::too_many_lines, reason = "one entry per query")]
fn query_commands() {
    let body = "<div id=h contenteditable></div><div id=q contenteditable=plaintext-only>x</div>\
                <input id=i value=abc><p id=o>out</p>";
    let edits = "bold italic underline strikeThrough foreColor backColor hiliteColor fontName \
                 fontSize createLink formatBlock insertOrderedList insertUnorderedList indent \
                 outdent justifyLeft justifyCenter justifyRight justifyFull insertHorizontalRule \
                 insertImage insertHTML insertText insertParagraph insertLineBreak delete \
                 forwardDelete selectAll styleWithCSS defaultParagraphSeparator subscript \
                 superscript unselect useCSS BOLD";
    let edits: Vec<&str> = edits.split(' ').collect();
    // The markup, the command, `[state, value, indeterminate, enabled]`.
    let queries = [
        ("<p>a[b]c</p>", "bold", r#"[false,"false",false,true]"#),
        (
            "<p>a[b]c</p>",
            "foreColor",
            r#"[false,"rgb(0, 0, 0)",false,true]"#,
        ),
        (
            "<p>a[b]c</p>",
            "backColor",
            r#"[false,"rgba(0, 0, 0, 0)",false,true]"#,
        ),
        ("<p>a[b]c</p>", "hiliteColor", r#"[false,"",false,true]"#),
        ("<p>a[b]c</p>", "fontSize", r#"[false,"3",false,true]"#),
        ("<p>a[b]c</p>", "formatBlock", r#"[false,"p",false,true]"#),
        ("<p>a[b]c</p>", "justifyLeft", r#"[true,"left",false,true]"#),
        (
            "<p>a[b]c</p>",
            "justifyCenter",
            r#"[false,"left",false,true]"#,
        ),
        (
            "<p>a[b]c</p>",
            "insertOrderedList",
            r#"[false,"false",false,true]"#,
        ),
        ("<p>a[b]c</p>", "createLink", r#"[false,"",false,true]"#),
        (
            "<p>a[b]c</p>",
            "defaultParagraphSeparator",
            r#"[false,"div",false,true]"#,
        ),
        ("<p>a[b]c</p>", "styleWithCSS", r#"[false,"",false,true]"#),
        ("<p>a[b]c</p>", "undo", r#"[false,"",false,false]"#),
        ("<p>a[b]c</p>", "selectAll", r#"[false,"",false,true]"#),
        ("<p>a<b>[b]</b>c</p>", "bold", r#"[true,"true",false,true]"#),
        (
            "<p>a[b<b>c]d</b></p>",
            "bold",
            r#"[false,"false",false,true]"#,
        ),
        ("<p>a<b>c|d</b></p>", "bold", r#"[true,"true",false,true]"#),
        (
            "<p>a<b>|cd</b></p>",
            "bold",
            r#"[false,"false",false,true]"#,
        ),
        (
            "<p>a|<b>cd</b></p>",
            "bold",
            r#"[false,"false",false,true]"#,
        ),
        ("<p><b>[a</b>c]</p>", "bold", r#"[true,"true",false,true]"#),
        (
            "<ol><li>a|</li></ol>",
            "insertOrderedList",
            r#"[true,"true",false,true]"#,
        ),
        (
            "<ol><li>a|</li></ol>",
            "insertUnorderedList",
            r#"[false,"false",false,true]"#,
        ),
        (
            "<ol><li>a|</li></ol>",
            "formatBlock",
            r#"[false,"",false,true]"#,
        ),
        (
            "<ol><li>[a</li></ol><p>b]</p>",
            "insertOrderedList",
            r#"[false,"false",false,true]"#,
        ),
        (
            "<ol><li>[a</li></ol><p>b]</p>",
            "formatBlock",
            r#"[false,"",false,true]"#,
        ),
        ("<h1>a|</h1>", "bold", r#"[true,"true",false,true]"#),
        ("<h1>a|</h1>", "formatBlock", r#"[false,"h1",false,true]"#),
        ("<h1>a|</h1>", "fontSize", r#"[false,"6",false,true]"#),
        (
            "<font size=5 color=red face=\"X, Y\">a|</font>",
            "fontSize",
            r#"[false,"5",false,true]"#,
        ),
        (
            "<font size=5 color=red face=\"X, Y\">a|</font>",
            "foreColor",
            r#"[false,"rgb(255, 0, 0)",false,true]"#,
        ),
        (
            "<font size=5 color=red face=\"X, Y\">a|</font>",
            "fontName",
            r#"[false,"X, Y",false,true]"#,
        ),
        (
            "<p style=\"font-size:20px;text-align:center;font-family:'A B'\">a|</p>",
            "fontSize",
            r#"[false,"4",false,true]"#,
        ),
        (
            "<p style=\"font-size:20px;text-align:center;font-family:'A B'\">a|</p>",
            "justifyCenter",
            r#"[true,"center",false,true]"#,
        ),
        (
            "<p style=\"font-size:20px;text-align:center;font-family:'A B'\">a|</p>",
            "fontName",
            r#"[false,"\"A B\"",false,true]"#,
        ),
        (
            "<pre>a|</pre>",
            "formatBlock",
            r#"[false,"pre",false,true]"#,
        ),
        (
            "<pre>a|</pre>",
            "fontName",
            r#"[false,"monospace",false,true]"#,
        ),
        (
            "<blockquote><p>a|</p></blockquote>",
            "formatBlock",
            r#"[false,"p",false,true]"#,
        ),
        ("a|", "formatBlock", r#"[false,"",false,true]"#),
        ("<a href=x>a|</a>", "unlink", r#"[false,"",false,false]"#),
        ("<a href=x>[a]</a>", "unlink", r#"[false,"",false,true]"#),
        (
            "<h1>[a</h1><h2>b]</h2>",
            "formatBlock",
            r#"[false,"",false,true]"#,
        ),
        (
            "<p style=\"text-align:center\">[a</p><p>b]</p>",
            "justifyCenter",
            r#"[true,"center",false,true]"#,
        ),
        (
            "<p style=\"text-align:center\">[a</p><p>b]</p>",
            "justifyLeft",
            r#"[false,"center",false,true]"#,
        ),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-queries");
        let mut page = open(&site, body);
        for (html, command, want) in queries {
            let source = format!(
                "put({}); JSON.stringify([document.queryCommandState('{command}'), \
                 document.queryCommandValue('{command}'), document.queryCommandIndeterm('{command}'), \
                 document.queryCommandEnabled('{command}')])",
                Value::from(html)
            );
            assert_eq!(text(&mut page, &source), want, "{html} {command}");
        }
        let names = serde_json::to_string(&edits).unwrap();
        let enabled = |page: &mut Page, place: &str| {
            text(
                page,
                &format!(
                    "{place};{names}.filter((c) => !document.queryCommandEnabled(c)).join(' ')"
                ),
            )
        };
        assert_eq!(enabled(&mut page, "put('<p>a[b]c</p>')"), "");
        assert_eq!(enabled(&mut page, "put('<p>a|c</p>')"), "");
        let outside = "selectAll styleWithCSS defaultParagraphSeparator unselect useCSS";
        let source = format!(
            "put('');getSelection().collapse(o.firstChild,1);h.blur();\
             {names}.filter((c) => document.queryCommandEnabled(c)).join(' ')"
        );
        assert_eq!(text(&mut page, &source), outside);
        let source =
            format!("i.focus();{names}.filter((c) => document.queryCommandEnabled(c)).join(' ')");
        assert_eq!(
            text(&mut page, &source),
            "insertHTML insertText insertParagraph insertLineBreak delete forwardDelete \
             selectAll styleWithCSS defaultParagraphSeparator unselect useCSS"
        );
        assert_eq!(
            text(
                &mut page,
                "['bold','COPY','undo','paste','nope','heading']\
                             .map((c) => document.queryCommandSupported(c)).join()"
            ),
            "true,true,true,false,false,false"
        );
    });
}

/// `execCommand` in text controls, and where nothing is editable (measured
/// in Chromium 159).
#[test]
fn commands_in_text_controls() {
    on_page_thread(|| {
        let site = Site::new("editing-controls");
        let mut page = open(
            &site,
            "<div id=h contenteditable><p>ab</p></div><input id=i value=abc>\
             <textarea id=t>abc</textarea><p id=o>out</p>",
        );
        run(
            &mut page,
            "logev(document);i.focus();i.setSelectionRange(1,2);0",
        );
        let state = "i.value,i.selectionStart,i.selectionEnd,LOG.filter(l=>l.startsWith('input'))\
                     .map(l=>l.split(' [')[0]).join()";
        for (command, value, want) in [
            (
                "insertText",
                "xy",
                r#"[true,"axyc",3,3,"input insertText \"xy\""]"#,
            ),
            (
                "delete",
                "",
                r#"[true,"axc",2,2,"input deleteContentBackward null"]"#,
            ),
            (
                "forwardDelete",
                "",
                r#"[true,"ax",2,2,"input deleteContentForward null"]"#,
            ),
            ("undo", "", r#"[true,"axyc",2,4,"input historyUndo null"]"#),
            ("undo", "", r#"[true,"abc",1,2,"input historyUndo null"]"#),
            ("redo", "", r#"[true,"axyc",3,3,"input historyRedo null"]"#),
            ("bold", "", r#"[false,"axyc",3,3,""]"#),
            (
                "insertHTML",
                "<b>q</b>",
                r#"[true,"axyqc",4,4,"input insertText \"q\""]"#,
            ),
            ("selectAll", "", r#"[true,"axyqc",0,5,""]"#),
            ("insertParagraph", "", r#"[true,"axyqc",0,5,""]"#),
            ("insertLineBreak", "", r#"[true,"axyqc",0,5,""]"#),
        ] {
            let source = format!(
                "LOG.length=0;JSON.stringify([document.execCommand('{command}',false,'{value}'),{state}])"
            );
            assert_eq!(text(&mut page, &source), want, "{command}");
        }
        let source = "t.focus(),t.setSelectionRange(1,2),JSON.stringify([\
                      document.execCommand('insertText',false,'x\\ny'),t.value,\
                      document.execCommand('insertParagraph'),t.value])";
        assert_eq!(
            text(&mut page, source),
            r#"[true,"ax\nyc",true,"ax\ny\nc"]"#
        );
        let source = "i.readOnly=true,i.focus(),JSON.stringify([\
                      document.execCommand('insertText',false,'x'),i.value])";
        assert_eq!(text(&mut page, source), r#"[false,"axyqc"]"#);
        let source = "i.blur(),getSelection().removeAllRanges(),JSON.stringify([\
                      document.execCommand('insertText',false,'x'),document.execCommand('nope'),\
                      document.execCommand('undo')])";
        assert_eq!(text(&mut page, source), "[false,false,true]");
    });
}

/// `designMode` makes the body the editing host.
#[test]
fn design_mode() {
    on_page_thread(|| {
        let site = Site::new("editing-design");
        let mut page = open(&site, "<p id=o>out</p>");
        let source = "document.designMode='ON',[document.designMode,document.body.isContentEditable,\
                      o.isContentEditable].join()";
        assert_eq!(text(&mut page, source), "on,true,true");
        run(&mut page, "getSelection().collapse(o.firstChild,1);0");
        press(&mut page, "x");
        assert_eq!(
            text(&mut page, "o.outerHTML+' '+sel()"),
            "<p id=\"o\">oxut</p> #o/0:2"
        );
        press(&mut page, "Enter");
        assert_eq!(text(&mut page, "document.body.children.length"), "2");
        assert_eq!(
            text(&mut page, "document.execCommand('undo'),o.outerHTML"),
            "<p id=\"o\">oxut</p>"
        );
        let source = "document.designMode='foo',document.designMode";
        assert_eq!(text(&mut page, source), "on");
        let source = "document.designMode='off',\
                      [document.designMode,o.isContentEditable].join()";
        assert_eq!(text(&mut page, source), "off,false");
        press(&mut page, "y");
        assert_eq!(text(&mut page, "o.textContent"), "oxut");
    });
}

/// The `input` events of the commands: the type and the data.
#[test]
fn input_types_of_commands() {
    let cases = [
        ("bold", "", "formatBold null"),
        ("italic", "", "formatItalic null"),
        ("underline", "", "formatUnderline null"),
        ("strikeThrough", "", "formatStrikeThrough null"),
        ("foreColor", "red", " null"),
        ("createLink", "x:", "insertLink \"x:\""),
        ("insertOrderedList", "", "insertOrderedList null"),
        ("insertUnorderedList", "", "insertUnorderedList null"),
        ("indent", "", "formatIndent null"),
        ("formatBlock", "h1", " null"),
        ("justifyCenter", "", "formatJustifyCenter null"),
        ("insertHorizontalRule", "", " null"),
        ("insertParagraph", "", "insertParagraph null"),
        ("insertLineBreak", "", "insertLineBreak null"),
        ("insertImage", "x", " null"),
        ("insertText", "x", "insertText \"x\""),
        ("insertHTML", "<i>x</i>", " null"),
        ("delete", "", "deleteContentBackward null"),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-types");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        run(&mut page, "logev(document);0");
        for (command, value, want) in cases {
            let source = format!(
                "put('<p>a[b]c</p>');LOG.length=0;document.execCommand('{command}',false,'{value}');\
                 LOG.map((l) => l.split(' [')[0]).join()"
            );
            assert_eq!(
                text(&mut page, &source),
                format!("input {want}"),
                "{command}"
            );
        }
        // A caret without text: only the style of the next text changes.
        let source = "put('<p>a|c</p>');LOG.length=0;\
                      [document.execCommand('bold'),LOG.length,document.queryCommandState('bold')].join()";
        assert_eq!(text(&mut page, source), "true,0,true");
    });
}

/// The clipboard: the events, their targets, the data (measured in Chromium
/// 159).
#[test]
fn clipboard() {
    on_page_thread(|| {
        let site = Site::new("editing-clipboard");
        let mut page = open(
            &site,
            "<div id=h contenteditable></div><div id=q contenteditable=plaintext-only>x</div>\
             <input id=i value=abc>",
        );
        run(
            &mut page,
            "window.L=[];for (const k of ['beforecopy','copy','beforecut','cut','paste',\
             'beforeinput','textInput','input']) document.addEventListener(k, (e) => {\
             const d = e.clipboardData || e.dataTransfer;\
             L.push([k, path(e.target), e.inputType || '', e.data ?? '', \
             d ? d.types.map((t) => t + '=' + d.getData(t)).join() : ''].join(' ').trim())});0",
        );
        let log = "L.splice(0).join('\\n')";
        // Copy and cut.
        run(&mut page, "put('<p>a[b]c</p>');0");
        assert_eq!(page.copy_selection(), "b");
        assert_eq!(text(&mut page, log), "beforecopy #h/0\ncopy #h/0");
        assert_eq!(page.cut_selection(), "b");
        assert_eq!(
            text(&mut page, log),
            "beforecut #h/0\ncut #h/0\nbeforeinput #h/0 deleteByCut\ninput #h deleteByCut"
        );
        assert_eq!(text(&mut page, "show()"), "<p>\"a|c\"</p>");
        // Paste of markup, without its scripts and handlers.
        let html = "<b onclick='x()'>b</b><script>x()</script>";
        assert!(page.paste("b", Some(html)));
        assert_eq!(text(&mut page, "show()"), "<p>\"a\"<b>\"b|\"</b>\"c\"</p>");
        let data = format!("text/plain=b,text/html={html}");
        assert_eq!(
            text(&mut page, log),
            format!(
                "paste #h/0   {data}\nbeforeinput #h/0 insertFromPaste  {data}\ntextInput #h/0\n\
                 input #h insertFromPaste  {data}"
            )
        );
        // Into plain text and a text control: the text.
        run(
            &mut page,
            "q.focus();getSelection().collapse(q.firstChild,1);0",
        );
        assert!(page.paste("b", Some("<b>b</b>")));
        assert_eq!(text(&mut page, "q.innerHTML"), "xb");
        assert_eq!(
            text(&mut page, "L.splice(0).slice(1).join('\\n')"),
            "beforeinput #q insertFromPaste b\ntextInput #q  b\ninput #q insertFromPaste b"
        );
        run(&mut page, "i.focus();i.setSelectionRange(1,2);0");
        assert!(page.paste("xy", None));
        assert_eq!(text(&mut page, "i.value"), "axyc");
        assert_eq!(
            text(&mut page, "L.splice(0).slice(1).join('\\n')"),
            // Chromium fires `textInput` here too (backlog).
            "beforeinput #i insertFromPaste xy\ninput #i insertFromPaste xy"
        );
        // A listener that takes the event over.
        run(
            &mut page,
            "put('<p>a[b]c</p>');document.addEventListener('copy', (e) => {\
             e.clipboardData.setData('text/plain', 'Q'); e.preventDefault()}, {once: true});\
             document.addEventListener('paste', (e) => {window.got = e.clipboardData.getData('Text');\
             e.preventDefault()}, {once: true});0",
        );
        assert_eq!(page.copy_selection(), "Q");
        assert!(page.paste("pasted", None));
        assert_eq!(text(&mut page, "got+show()"), "pasted<p>\"a[b]c\"</p>");
        // A command writes the clipboard only after an action of the user.
        let mut page = open(&site, "<div id=h contenteditable></div>");
        assert_eq!(
            text(
                &mut page,
                "put('<p>a[b]c</p>'),document.execCommand('copy')"
            ),
            "false"
        );
        assert_eq!(page.take_clipboard_text(), None);
        run(
            &mut page,
            "h.addEventListener('keydown', () => document.execCommand('copy'));0",
        );
        press(&mut page, "Shift+ArrowRight");
        assert_eq!(page.take_clipboard_text().as_deref(), Some("b"));
    });
}

/// Hostile markup in a paste: nothing of it runs, loads a document or lies
/// over the page, and the text `ok` stays where there is one.
#[test]
#[allow(clippy::too_many_lines, reason = "a table of fragments")]
fn hostile_pastes() {
    let fragments = [
        // Scripts and handlers.
        "ok<script>hit=1</script><script src='javascript:hit=1'></script>",
        "ok<svg><script>hit=1</script><script href='data:text/javascript,hit=1'/></svg>",
        "ok<img src=x onerror='hit=1' ONLOAD='hit=1'>",
        "<b onclick=hit=1 onMouseOver=hit=1 onfocus=hit=1 tabindex=0 autofocus>ok</b>",
        "<svg onload='hit=1'><g onclick='hit=1'><text>ok</text></g></svg>",
        "<math onclick='hit=1'><mi onclick='hit=1'>ok</mi></math>",
        "<details open ontoggle='hit=1'><summary>ok</summary></details>",
        "ok<video src=x onerror='hit=1' autoplay><source onerror='hit=1' src=y></video>",
        // Links that run.
        "<a href='javascript:hit=1'>ok</a>",
        "<a href=' \u{1}\tJaVa\nScr\tipt\r:hit=1'>ok</a>",
        "<a href='java&#0;script&colon;hit=1'>ok</a>",
        "<a href='&#1;&#x20;javascript&#58;hit=1'>ok</a>",
        "<a href='vb\tscript:hit=1'>ok</a>",
        "<a href='data:text/html,<script>top.hit=1</script>'>ok</a>",
        "<a href='https://a.test/' ping='https://a.test/p' name=h>ok</a>",
        "<svg><a href='javascript:hit=1'><text>ok</text></a></svg>",
        "<svg><a xlink:href='javascript:hit=1'><text>ok</text></a></svg>",
        "<math href='javascript:hit=1'><mtext href='javascript:hit=1'>ok</mtext></math>",
        "<math><maction actiontype='statusline#x' xlink:href='javascript:hit=1'>no</maction></math>ok",
        // Animations that set a link.
        "<svg><a><animate attributeName='href' values='javascript:hit=1'/><text>ok</text></a></svg>",
        "<svg><a><set attributeName='href' to='javascript:hit=1'/><text>ok</text></a></svg>",
        "<svg><a><ANIMATE ATTRIBUTENAME='xlink:href' to='javascript:hit=1'/><text>ok</text></a></svg>",
        "<svg><rect id=r /><animateTransform href='#r' attributeName='transform' onbegin='hit=1' \
         dur=1s /><animateMotion path='M0 0' onend='hit=1' dur=.01s /><text>ok</text></svg>",
        // Elements that load.
        "ok<svg><use href='data:image/svg+xml,<svg id=x onload=hit=1>#x'/><image \
         href='javascript:hit=1'/><filter id=f><feImage href='javascript:hit=1'/></filter></svg>",
        "ok<iframe srcdoc='<script>top.hit=1</script>'></iframe><iframe src='javascript:top.hit=1'>\
         </iframe>",
        "ok<object data='javascript:hit=1'></object><embed src='javascript:hit=1'><applet code=x>\
         </applet>",
        "ok<img src='javascript:hit=1'><img src='data:text/html,x'><img srcset='javascript:hit=1 1x'>\
         <img lowsrc='javascript:hit=1' dynsrc='javascript:hit=1'>",
        "ok<video poster='javascript:hit=1' src='java\nscript:hit=1'></video>",
        // The document.
        "ok<link rel=stylesheet href='data:text/css,*{display:none}'><style>*{display:none}</style>",
        "ok<meta http-equiv=refresh content='0;url=javascript:hit=1'><base href='https://a.test/'>\
         <title>x</title>",
        // Forms.
        "<form action='javascript:hit=1' id=f><button formaction='javascript:hit=1'>ok</button>\
         <input type=image formaction='javascript:hit=1' src=x><input type=password name=p></form>",
        "ok<isindex action='javascript:hit=1' type=submit><input type=checkbox form=f \
         formaction='javascript:hit=1' onclick='hit=1'><select onchange='hit=1'><option>x</select>",
        // Style sheets of an element.
        "<p style='background:url(https://a.test/x);color:red'>ok</p>",
        "<p style='background-image:u\\72l(https://a.test/x);--a:url(//a.test/);\
         behavior:url(x);-moz-binding:url(x)'>ok</p>",
        "<a href='https://a.test/' style='position:fixed;inset:0;z-index:9;opacity:0'>ok</a>",
        "<svg fill='url(https://a.test/#x)' style='filter:url(//a.test/)'><text \
         mask='u\\72l(//a.test/)'>ok</text></svg>",
        // Markup that a second parser reads as something else.
        "ok<template><img src=x onerror='hit=1'><template><script>hit=1</script></template></template>",
        "ok<div><template shadowrootmode=open><img src=x onerror='hit=1'></template></div>",
        "ok<noscript><p title='</noscript><img src=x onerror=hit=1>'></noscript>",
        "ok<math><mtext><table><mglyph><style><!--</style><img title='--&gt;&lt;img src=x \
         onerror=hit=1&gt;'></table></mtext></math>",
        "ok<svg><desc><img src=x onerror='hit=1'></desc><foreignObject><img src=x onerror='hit=1'>\
         <iframe srcdoc=x></iframe></foreignObject><title><style><img src=x onerror='hit=1'>",
        "ok<math><annotation-xml encoding='text/html'><img src=x onerror='hit=1'></annotation-xml>\
         </math>",
        "ok<!--><img src=x onerror='hit=1'>--><?x hit=1?><![CDATA[<script>hit=1</script>]]>",
        "<x-gadget is=x-gadget slot=s part=p nonce=n>ok</x-gadget><p is=x-gadget popover \
         accesskey=x>ok</p>",
        "<p is=x-para>ok</p><P IS=x-para><b is=x-para>ok</b></P>",
    ];
    assert!(fragments.len() >= 25);
    on_page_thread(move || {
        let site = Site::new("editing-hostile-paste");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        run(
            &mut page,
            r"const ELEMENTS = new Set(`script style link meta base title iframe frame object embed
              applet template noscript form button select use image filter feimage animate set
              animatemotion animatetransform foreignobject desc mglyph maction annotation-xml
              isindex x-gadget`.split(/\s+/));
            const ATTRIBUTES = new Set(`srcdoc ping name form formaction action attributename is slot
              part nonce popover autofocus tabindex accesskey autoplay lowsrc dynsrc
              `.split(/\s+/));
            window.made = 0;
            customElements.define('x-gadget', class extends HTMLElement {
              constructor() { super(); window.made++; } });
            customElements.define('x-para', class extends HTMLParagraphElement {
              constructor() { super(); window.made++; } }, {extends: 'p'});
            window.faults = (root) => {
              const out = [];
              if (window.hit !== undefined) out.push('it ran');
              if (window.made) out.push('a custom element');
              for (const e of root.querySelectorAll('*')) {
                const name = e.localName.toLowerCase();
                if (ELEMENTS.has(name)) out.push(name);
                if (e.shadowRoot) out.push('shadow root');
                if (name === 'input' && e.type !== 'checkbox') out.push('input ' + e.type);
                for (const a of e.attributes) {
                  const n = a.name.toLowerCase();
                  const v = a.value.replace(/[\s\0-\x20]/g, '').toLowerCase();
                  if (/^on|^xlink/.test(n) || ATTRIBUTES.has(n)
                    || /(java|vb)script:|data:text|url\(|\\|position|-binding/.test(v))
                    out.push(name + ' ' + a.name + '=' + a.value);
                }
              }
              return out.join('; ');
            };0",
        );
        let mut failures = Vec::new();
        for html in fragments {
            run(&mut page, "put('<p>|</p>');0");
            assert!(page.paste("plain", Some(html)));
            settle(&mut page);
            let mut faults = text(&mut page, "faults(h)");
            // A gesture on everything, and the markup in a second parser.
            faults += &text(
                &mut page,
                "for (const e of h.querySelectorAll('*')) for (const t of ['click', 'mouseover', \
                 'focus', 'error', 'load', 'toggle']) e.dispatchEvent(new Event(t, \
                 {bubbles: true, cancelable: true}));\
                 for (const a of h.querySelectorAll('a:not([href])')) a.click();\
                 window.copy = document.createElement('div'); document.body.append(copy);\
                 copy.innerHTML = h.innerHTML; ''",
            );
            settle(&mut page);
            faults += &text(&mut page, "faults(copy)");
            let shown = text(&mut page, "copy.remove(); h.textContent");
            if !faults.is_empty() || !shown.contains("ok") {
                let markup = text(&mut page, "h.innerHTML");
                failures.push(format!("{html}\n  {faults}\n  {markup}"));
            }
        }
        assert!(failures.is_empty(), "pastes:\n{}", failures.join("\n"));
    });
}

/// What a paste keeps: the text, its formatting, links, pictures, tables.
#[test]
fn harmless_pastes() {
    let kept = [
        "<b style=\"font-weight: normal;\" id=\"docs-1\"><p dir=\"ltr\" style=\"line-height: 1.38; \
         margin-top: 0pt;\"><span style=\"font-size: 11pt; color: rgb(0, 0, 0);\">a</span></p></b>",
        "<p class=\"c\" data-id=\"1\" aria-label=\"l\">a <a href=\"https://a.test/?q=a:b#c\" \
         target=\"_blank\" rel=\"noopener\">b</a> <a href=\"mailto:a@a.test\">c</a></p>",
        "<ul><li>a<ol start=\"3\"><li>b</li></ol></li></ul>",
        "<table border=\"1\"><tbody><tr><td colspan=\"2\" width=\"40\">a</td></tr></tbody></table>",
        "<p><img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"p\" width=\"4\"></p>",
        "<p><svg viewBox=\"0 0 9 9\"><defs><linearGradient id=\"g\"><stop offset=\"0\" \
         stop-color=\"red\"></stop></linearGradient></defs><path d=\"M0 0h9\" fill=\"url(#g)\">\
         </path></svg></p>",
        "<p><math display=\"inline\"><mfrac><mi>a</mi><mn>2</mn></mfrac></math></p>",
        "<pre><code class=\"language-rust\">fn a()</code></pre>",
        "<p><input type=\"checkbox\" checked=\"\"> a<span contenteditable=\"false\" \
         data-mention=\"x\">@x</span></p>",
    ];
    let changed = [
        // Content without its element; a block stays a paragraph.
        (
            "<form action=x><label>a</label> <button>b</button></form><fieldset>c</fieldset>",
            "<div>a b</div><div>c</div>",
        ),
        ("<p>a<x-y><i>b</i></x-y>c</p>", "<p>a<i>b</i>c</p>"),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-harmless-paste");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        let mut failures = Vec::new();
        for (html, expected) in kept.iter().map(|k| (*k, *k)).chain(changed) {
            run(&mut page, "h.innerHTML='';h.focus();0");
            assert!(page.paste("plain", Some(html)));
            let got = text(&mut page, "h.innerHTML");
            if got != expected {
                failures.push(format!("{html}\n  expected {expected}\n  got      {got}"));
            }
        }
        assert!(failures.is_empty(), "pastes:\n{}", failures.join("\n"));
    });
}

/// A step of a composition replaces the text of the step before, also when
/// a space in it became a no-break space, or a character has more bytes than
/// UTF-16 units.
#[test]
fn compositions_replace_their_text() {
    let cases: [(&str, &[&str], &str, &str); 9] = [
        ("<p>|</p>", &["ni ", "ni h", "ni hao"], "ni hao", "ni hao"),
        ("<p>|</p>", &["ni ", "ni", "ni "], "你", "你"),
        ("<p>|</p>", &["你", "你 ", "你 好"], "你好", "你好"),
        ("<p>a&nbsp;|</p>", &[" ", "  ", " b"], "b", "a b"),
        ("<p>a| c</p>", &["b", "b ", " b "], "b", "ab c"),
        ("<p>a<b>|b</b></p>", &["x ", "x y "], "x y", "ax yb"),
        ("<pre>|</pre>", &["a ", "a  ", "a b"], "a b", "a b"),
        ("<p>|</p>", &["😀", "😀 ", ""], "é ", "é "),
        ("<p>x[yz]</p>", &["に", "にほ ", "日本 "], "日本", "x日本"),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-compositions");
        let html = "<div id=h contenteditable></div>";
        let mut page = open(&site, html);
        for (start, steps, commit, expected) in cases {
            run(&mut page, &format!("put({});0", Value::from(start)));
            let shown = |page: &mut Page| {
                text(
                    page,
                    "h.textContent.replace(/\\xa0/g,' ')+'|'+getSelection().isCollapsed",
                )
            };
            let whole = shown(&mut page);
            for step in steps {
                page.compose(&CompositionStep::Update((*step).to_owned()));
            }
            page.compose(&CompositionStep::Commit(commit.to_owned()));
            assert_eq!(
                shown(&mut page),
                format!("{expected}|true"),
                "{start} {steps:?}"
            );
            // The composition is one step of the history.
            press(&mut page, "Meta+z");
            assert_eq!(
                shown(&mut page).split('|').next(),
                whole.split('|').next(),
                "undo of {start} {steps:?}"
            );
        }
        // A composition in bold: the text is in a new element.
        run(&mut page, "put('<p>a|</p>');document.execCommand('bold');0");
        for step in ["ni ", "ni h", "你好 "] {
            page.compose(&CompositionStep::Update(step.to_owned()));
        }
        page.compose(&CompositionStep::Commit("你好".to_owned()));
        assert_eq!(text(&mut page, "h.innerHTML"), "<p>a<b>你好</b></p>");
    });
}

/// Commands on a large selection: their time grows with its size, not with
/// the square of it (at 20,000 parts, that took more than 10 s for some of
/// these). The limit is wide, for a loaded machine.
#[test]
fn commands_on_large_selections() {
    on_page_thread(|| {
        let site = Site::new("editing-large-commands");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        let commands = [
            "bold",
            "insertUnorderedList",
            "insertOrderedList",
            "insertOrderedList",
            "indent",
            "outdent",
            "justifyCenter",
            "removeFormat",
            "undo",
            "redo",
            "delete",
            "undo",
        ];
        let island = "<div contenteditable=false>a</div>";
        for part in ["<span>a </span>", "a<br>", "<p>a</p>", "<li>a</li>", island] {
            run(
                &mut page,
                &format!("h.innerHTML='{part}'.repeat(20000);h.focus();0"),
            );
            for command in commands {
                run(&mut page, "document.execCommand('selectAll');0");
                let start = Instant::now();
                run(&mut page, &format!("document.execCommand('{command}');0"));
                let took = start.elapsed();
                assert!(
                    took < Duration::from_secs(4),
                    "{command} on {part}: {took:?}"
                );
            }
        }
    });
}

/// Undo and redo: typing is one step, a script's change does not break the
/// history, another host has its own.
#[test]
fn undo_and_redo() {
    on_page_thread(|| {
        let site = Site::new("editing-undo");
        let mut page = open(
            &site,
            "<div id=h contenteditable></div><div id=k contenteditable><p>k</p></div>",
        );
        run(&mut page, "put('<p>ab|</p>');0");
        for key in ["x", "y", "Enter", "z"] {
            press(&mut page, key);
        }
        let undo = |page: &mut Page| {
            press(page, "Meta+z");
            text(page, "show()")
        };
        assert_eq!(text(&mut page, "show()"), "<p>\"abxy\"</p><p>\"z|\"</p>");
        assert_eq!(undo(&mut page), "<p>\"abxy\"</p><p>|<br></p>");
        assert_eq!(undo(&mut page), "<p>\"abxy|\"</p>");
        assert_eq!(undo(&mut page), "<p>\"ab|\"</p>");
        assert_eq!(undo(&mut page), "<p>\"ab|\"</p>");
        for _ in 0..3 {
            press(&mut page, "Meta+Shift+z");
        }
        assert_eq!(text(&mut page, "show()"), "<p>\"abxy\"</p><p>\"z|\"</p>");
        // The script removes what a step made.
        run(&mut page, "h.lastChild.remove();0");
        undo(&mut page);
        undo(&mut page);
        undo(&mut page);
        assert_eq!(text(&mut page, "h.textContent.slice(0,2)"), "ab");
        // Another host.
        run(&mut page, "put('<p>ab|</p>');0");
        press(&mut page, "x");
        run(&mut page, "k.focus();0");
        press(&mut page, "y");
        press(&mut page, "Meta+z");
        assert_eq!(text(&mut page, "h.textContent+k.textContent"), "abxk");
        press(&mut page, "Meta+z");
        assert_eq!(text(&mut page, "h.textContent+k.textContent"), "abxk");
    });
}

/// Listeners that cancel, and editors that repair the document in a mutation
/// observer.
#[test]
fn listeners_take_over() {
    on_page_thread(|| {
        let site = Site::new("editing-listeners");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        // Canceled: nothing happens, the key is used.
        run(
            &mut page,
            "h.onbeforeinput=(e)=>e.preventDefault();put('<p>ab|</p>');0",
        );
        for key in ["x", "Enter", "Backspace"] {
            press(&mut page, key);
        }
        assert_eq!(text(&mut page, "show()"), "<p>\"ab|\"</p>");
        // The editor makes its own change in the event.
        run(
            &mut page,
            "h.onbeforeinput=(e)=>{e.preventDefault();const t=h.firstChild.firstChild;\
             t.data+=e.data.toUpperCase();getSelection().collapse(t,t.data.length)};0",
        );
        press(&mut page, "x");
        press(&mut page, "y");
        assert_eq!(text(&mut page, "show()"), "<p>\"abXY|\"</p>");
        // The observer replaces what the browser made.
        run(
            &mut page,
            "h.onbeforeinput=null;put('<p>ab|</p>');new MutationObserver((l,o)=>{\
             o.disconnect();h.innerHTML='<p>'+h.textContent+'!</p>';\
             getSelection().collapse(h.firstChild.firstChild,1)}).observe(h,\
             {subtree:true,childList:true,characterData:true});0",
        );
        press(&mut page, "x");
        assert_eq!(text(&mut page, "show()"), "<p>\"a|bx!\"</p>");
        // The listener moves the selection: the text goes there.
        run(
            &mut page,
            "put('<p>ab|</p>');h.onbeforeinput=()=>getSelection().collapse(h.firstChild.firstChild,0);0",
        );
        press(&mut page, "x");
        assert_eq!(text(&mut page, "show()"), "<p>\"x|ab\"</p>");
    });
}

/// Pages that do harm: nothing panics, and the page still works.
#[test]
fn hostile_listeners() {
    let bodies = [
        "h.remove()",
        "h.innerHTML=''",
        "h.contentEditable='false'",
        "document.body.innerHTML=''",
        "getSelection().removeAllRanges()",
        "getSelection().collapse(document.body,0)",
        "document.designMode='on'",
        "document.execCommand('undo')",
        "document.execCommand('insertHTML',false,'<table><td><p>x')",
        "h.replaceChildren(document.createComment('c'))",
        "h.firstChild&&h.firstChild.remove()",
        "h.normalize(),h.append('\\u0301')",
        "h.style.display='none'",
        "document.open(),document.write('<p>new'),document.close()",
    ];
    on_page_thread(move || {
        let site = Site::new("editing-hostile");
        for event in [
            "beforeinput",
            "textInput",
            "input",
            "keydown",
            "selectionchange",
        ] {
            for body in bodies {
                let mut page = open(&site, "<div id=h contenteditable></div><p id=o>out</p>");
                run(
                    &mut page,
                    &format!(
                        "put('<p>a[b</p><ul><li>c]d</li></ul>');let n=0;\
                         document.addEventListener('{event}',()=>{{if(n++<20){{{body}}}}});0"
                    ),
                );
                for key in [
                    "x",
                    "Enter",
                    "Backspace",
                    "Delete",
                    "ArrowUp",
                    "Meta+z",
                    "Meta+b",
                ] {
                    press(&mut page, key);
                }
                page.compose(&CompositionStep::Update("e".to_owned()));
                page.compose(&CompositionStep::Commit("f".to_owned()));
                page.paste("p", Some("<p>q</p>"));
                page.cut_selection();
                settle(&mut page);
                assert_eq!(text(&mut page, "1+1"), "2", "{event} {body}");
            }
        }
    });
}

/// Every command on odd documents: no panic, and each is undone.
#[test]
fn commands_on_odd_documents() {
    let documents = [
        "''",
        "'<!--c-->'",
        "'<ul>[a<li>b</ul>c]'",
        "'<table><tr><td>[a<td>b<tr><td>c]</table>'",
        "'<p>[a<svg><text>t</text></svg>b]</p>'",
        "'<b><p>[a</p>b<i><div>c]</div></i></b>'",
        "'<span contenteditable=false>[a</span>b]'",
        "'<p>a[</p><select><option>x</select><p>]b</p>'",
        "'[' + '<div>'.repeat(300) + 'a|b' + '<b>'.repeat(200) + 'c]'",
        "'<ul><li>'.repeat(200) + '[a]'",
        "'<blockquote>'.repeat(300) + '[a]'",
        "'<p>[' + '<b>x</b>y '.repeat(400) + ']</p>'",
        "'<p style=\"display:none\">[a</p>b]'",
        "'<pre>[a\\nb\\n]</pre>'",
    ];
    let commands = "bold italic foreColor:red fontSize:5 createLink:x unlink removeFormat \
                    formatBlock:h1 insertOrderedList insertUnorderedList indent outdent \
                    justifyCenter insertHorizontalRule insertImage:x insertHTML:<p>q</p>r \
                    insertText:x insertParagraph insertLineBreak delete forwardDelete";
    on_page_thread(move || {
        let site = Site::new("editing-odd");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        for document in documents {
            for command in commands.split_whitespace() {
                let (name, value) = command.split_once(':').unwrap_or((command, ""));
                for css in [false, true] {
                    let source = format!(
                        "put({document});document.execCommand('styleWithCSS',false,{css});\
                         var before=h.innerHTML;document.execCommand('{name}',false,'{value}');\
                         var changed=h.innerHTML!==before;if(changed)document.execCommand('undo');\
                         h.innerHTML===before"
                    );
                    assert_eq!(
                        text(&mut page, &source),
                        "true",
                        "{document} {command} {css}"
                    );
                }
            }
        }
    });
}

/// The columns with the color of the caret (red) in each row of 20 px.
fn caret_places(page: &mut Page) -> Vec<(u32, u32)> {
    let pixmap = render_viewport(page);
    let mut found = Vec::new();
    for y in (0..pixmap.height()).step_by(5) {
        for x in 0..pixmap.width().min(200) {
            if rgb(&pixmap, x, y) == (255, 0, 0) && found.last() != Some(&(x, y / 20)) {
                found.push((x, y / 20));
            }
        }
    }
    found
}

/// The caret shows at a collapsed selection in the focused host: in text, in
/// an empty block, after a `<br>`, in an empty host.
#[test]
fn the_caret_is_painted() {
    on_page_thread(|| {
        let site = Site::new("editing-caret");
        let mut page = open(
            &site,
            "<style>#h{outline:none;color:red}p,div{-webkit-text-fill-color:transparent}</style>\
             <div id=h contenteditable style='font-size:16px'></div>",
        );
        let mut places = |html: &str| {
            run(&mut page, &format!("put({});0", Value::from(html)));
            caret_places(&mut page)
        };
        assert_eq!(places("<p>|ab</p>"), [(0, 0)]);
        assert_eq!(places("<p>ab</p><p>|<br></p>"), [(0, 1)]);
        assert_eq!(places("<p>ab<br>|<br></p>"), [(0, 1)]);
        assert_eq!(
            places("<p>ab</p><p style='padding-left:7px'>|cd</p>"),
            [(7, 1)]
        );
        assert_eq!(places("<p>[ab]</p>"), []);
        assert_eq!(places("|").len(), 1);
        run(&mut page, "put('<p>|ab</p>');h.blur();0");
        assert_eq!(caret_places(&mut page), []);
        run(&mut page, "h.focus();h.style.color='blue';0");
        assert_eq!(caret_places(&mut page), []);
        run(&mut page, "h.style.caretColor='red';0");
        assert_eq!(caret_places(&mut page), [(0, 0)]);
    });
}

/// Typing below the fold scrolls the caret into view.
#[test]
fn the_caret_scrolls_into_view() {
    on_page_thread(|| {
        let site = Site::new("editing-scroll");
        let mut page = open(
            &site,
            "<div style='height:2000px'></div><div id=h contenteditable></div>\
             <div style='height:2000px'></div>",
        );
        run(&mut page, "put('<p>ab|</p>');scrollTo(0,0);0");
        press(&mut page, "x");
        let source = "(()=>{const r=h.getBoundingClientRect();\
                      return r.top>=0&&r.top+16<=innerHeight&&scrollY>0})()";
        assert_eq!(text(&mut page, source), "true");
        // In a box that scrolls.
        run(
            &mut page,
            "h.style='height:60px;overflow:auto';put('<p>a</p>'.repeat(20)+'<p>b|</p>');\
             h.scrollTop=0;0",
        );
        press(&mut page, "x");
        assert_eq!(text(&mut page, "h.scrollTop>=300"), "true");
    });
}

/// Editing works without JavaScript.
#[test]
fn without_scripts() {
    on_page_thread(|| {
        let site = Site::new("editing-no-script");
        let html = "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}p{margin:0}\
                    </style><div contenteditable><p id=p>ab</p></div>";
        let url = site.page("page.html", html);
        let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
        page.navigate(url);
        finish_loading(&mut page, Duration::from_secs(30));
        page.mouse_down(100.0, 10.0, MouseButton::Primary, Modifiers::NONE, 1);
        page.mouse_up(100.0, 10.0, MouseButton::Primary);
        for key in ["x", "Enter", "y", "z", "Backspace", "Shift+ArrowLeft"] {
            press(&mut page, key);
        }
        assert_eq!(page.copy_selection(), "y");
        press(&mut page, "ArrowRight");
        assert!(page.paste("p", Some("<b>q</b><script>x</script>")));
        page.compose(&CompositionStep::Update("´".to_owned()));
        page.compose(&CompositionStep::Commit("é".to_owned()));
        page.select_all();
        assert_eq!(page.copy_selection(), "abx\n\nyqé");
        for step in ["ni ", "ni h"] {
            press(&mut page, "End");
            page.compose(&CompositionStep::Update(step.to_owned()));
        }
        page.compose(&CompositionStep::Commit("ni h".to_owned()));
        page.select_all();
        assert_eq!(page.copy_selection(), "abx\n\nyqéni h");
        for _ in 0..9 {
            press(&mut page, "Meta+z");
        }
        page.select_all();
        assert_eq!(page.copy_selection(), "ab");
    });
}

/// The time of a key in a large document and in a long paragraph. The limits
/// of the feature (16 ms in release) are measured by hand; here they are
/// wide, for debug builds on a loaded machine.
#[test]
fn keys_in_large_documents() {
    on_page_thread(|| {
        let site = Site::new("editing-large");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        for (name, source) in [
            (
                "nodes",
                "put('<p>ab <b>c</b></p>'.repeat(20000)+'<p>x|</p>');0",
            ),
            ("text", "put('<p>'+'word '.repeat(4000)+'x|</p>');0"),
            (
                "lines",
                "h.style.whiteSpace='pre-wrap';put('some words\\n'.repeat(4000)+'x|');0",
            ),
        ] {
            run(&mut page, source);
            page.update_layout();
            press(&mut page, "a");
            page.update_layout();
            // The same change by a script, to compare.
            run(
                &mut page,
                "window.last=h.lastChild.lastChild||h.lastChild;0",
            );
            let start = Instant::now();
            run(&mut page, "last.data='z'+last.data;0");
            let change = start.elapsed();
            page.update_layout();
            println!(
                "{name} script: {change:?}, with the layout {:?}",
                start.elapsed()
            );
            run(&mut page, "last.data=last.data.slice(1);0");
            page.update_layout();
            for key in ["b", "Backspace", "ArrowUp", "ArrowDown", "Enter", "Meta+z"] {
                let start = Instant::now();
                press(&mut page, key);
                let edit = start.elapsed();
                page.update_layout();
                let all = start.elapsed();
                println!("{name} {key}: {edit:?}, with the layout {all:?}");
                assert!(all < Duration::from_secs(5), "{name} {key}: {all:?}");
            }
            assert_eq!(
                text(&mut page, "h.textContent.trimEnd().endsWith('xa')"),
                "true",
                "{name}"
            );
        }
    });
}

/// The first and last column of the underline of a composed text: the longest
/// black line of at least 20 px.
fn underline(page: &mut Page) -> Option<(u32, u32)> {
    let pixels = render_viewport(page);
    let mut longest = None;
    for y in 0..60 {
        let mut start = 0;
        for x in 0..200 {
            if rgb(&pixels, x, y) != (0, 0, 0) {
                start = x + 1;
            } else if x - start >= longest.map_or(19, |(a, b)| b - a + 1) {
                longest = Some((start, x));
            }
        }
    }
    longest
}

/// A text field shows the text that an input method composes with an
/// underline; its value changes at the end only.
#[test]
fn a_text_field_shows_a_composition() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><style>body { margin: 0 } input { display: block; margin: 0; border: 0; \
                    padding: 0; appearance: none; outline: 0; font: 20px monospace }</style><input id=a value=abcd><input id=b type=password value=x>";
        let site = Site::new("editing-field-composition");
        let url = site.page("page.html", html);
        let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
        page.navigate(url);
        finish_loading(&mut page, Duration::from_secs(30));
        assert_eq!(page.caret_area(), None);
        press(&mut page, "Tab");
        press(&mut page, "Home");
        press(&mut page, "ArrowRight");
        press(&mut page, "Shift+ArrowRight");
        // 12 px per character: `b` is selected.
        assert!(page.compose(&CompositionStep::Update("nih".to_owned())));
        // The caret touches its end.
        let (start, end) = underline(&mut page).expect("an underline");
        assert!(start == 12 && (47..=48).contains(&end), "{start} to {end}");
        let caret = page.caret_area().expect("a caret");
        assert!((caret.x - 48.0).abs() < 0.2, "{caret:?}");
        assert!(caret.bottom() < 30.0, "{caret:?}");

        assert!(page.compose(&CompositionStep::Cancel));
        assert_eq!(underline(&mut page), None);
        assert!(page.compose(&CompositionStep::Update("ni".to_owned())));
        assert!(page.compose(&CompositionStep::Commit("你".to_owned())));
        assert_eq!(underline(&mut page), None);
        press(&mut page, "Home");
        press(&mut page, "Shift+End");
        assert_eq!(page.copy_selection(), "a你cd");

        // The text of a field that loses the focus stays. A password shows as
        // bullets.
        assert!(!page.is_password_focused());
        page.compose(&CompositionStep::Update("ni".to_owned()));
        assert!(page.is_composing());
        press(&mut page, "Tab");
        assert!(!page.is_composing());
        assert_eq!(underline(&mut page), None);
        assert!(page.is_password_focused());
        press(&mut page, "End");
        page.compose(&CompositionStep::Update("ab".to_owned()));
        assert_eq!(underline(&mut page).map(|u| u.0), Some(12));
        page.finish_composition();
        assert_eq!(underline(&mut page), None);
        press(&mut page, "Shift+Tab");
        press(&mut page, "End");
        press(&mut page, "Shift+Home");
        assert_eq!(page.copy_selection(), "ni");
    });
}

/// The end of a composition by a click, by the focus and by a script. The
/// values are those of Chrome 159, where the composed text is in the value from
/// the start (`Input.imeSetComposition`); a click ends the composition there by
/// the window of macOS.
#[test]
fn a_composition_ends_with_its_text() {
    on_page_thread(|| {
        let site = Site::new("editing-composition-ends");
        let body = "<style>input,div{display:block;margin:0;border:0;padding:0;outline:0;\
                    font:20px/24px monospace;height:24px}</style><input id=a value=abcd>\
                    <input id=b type=password value=x><div id=e contenteditable>abcd</div><script>var L=[];\
                    for(const t of ['compositionend','input','blur','change'])\
                    addEventListener(t,x=>L.push(t+(x.data!=null?':'+x.data:'')),true)</script>";
        let state = "[a.value,a.selectionStart,b.value,e.textContent,L.join(' ')].join('|')";
        let field = "a.focus();a.setSelectionRange(1,1);0";
        let host = "e.focus();getSelection().collapse(e.firstChild,1);0";
        let cases = [
            // Shown: "anihbcd"; between "b" and "c", and on the composed text.
            (field, "click 60.5 12", "anihbcd|5|x|abcd|input:nih"),
            (field, "click 24.5 12", "anihbcd|2|x|abcd|input:nih"),
            (
                field,
                "click 500 36",
                "anihbcd|4|x|abcd|input:nih change blur",
            ),
            (field, "Tab", "anihbcd|4|x|abcd|input:nih change blur"),
            (field, "a.blur();0", "anihbcd|4|x|abcd|change blur"),
            (field, "window", "anihbcd|4|x|abcd|input:nih blur"),
            (field, "a.readOnly=true;0", "anihbcd|4|x|abcd|"),
            (host, "window", "abcd|0|x|anihbcd|compositionend:nih blur"),
            (
                host,
                "click 500 36",
                "abcd|0|x|anihbcd|compositionend:nih blur",
            ),
            (
                host,
                "e.blur();0",
                "abcd|0|x|anihbcd|blur compositionend:nih",
            ),
        ];
        for (focus, act, expected) in cases {
            let mut page = open(&site, body);
            run(&mut page, focus);
            assert!(page.compose(&CompositionStep::Update("nih".to_owned())));
            assert!(page.is_composing(), "{act}");
            run(&mut page, "L=[];0");
            match act.split(' ').collect::<Vec<_>>()[..] {
                ["Tab"] => press(&mut page, "Tab"),
                ["window"] => page.set_window_focus(false),
                ["click", x, y] => {
                    let (x, y) = (x.parse().unwrap(), y.parse().unwrap());
                    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
                    page.mouse_up(x, y, MouseButton::Primary);
                }
                _ => {
                    run(&mut page, act);
                }
            }
            assert!(!page.is_composing(), "{act}");
            if act.starts_with("a.read") {
                // The rest of the composition does not reach the field.
                assert!(!page.compose(&CompositionStep::Update("ho".to_owned())));
                assert!(!page.compose(&CompositionStep::Commit("X".to_owned())));
            }
            page.finish_composition();
            assert_eq!(text(&mut page, state), expected, "{act}");
            // A new composition starts clean.
            run(
                &mut page,
                "a.readOnly=false;b.focus();b.setSelectionRange(1,1);0",
            );
            assert!(page.compose(&CompositionStep::Update("ho".to_owned())));
            assert!(page.compose(&CompositionStep::Commit("y".to_owned())));
            assert_eq!(text(&mut page, "b.value"), "xy", "{act}");
        }
    });
}

/// The caret for the window of an input method: in editable content, in the
/// viewport of the page.
#[test]
fn the_caret_area_follows_the_scroll_offset() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body style='margin: 0; height: 3000px'>\
                    <div contenteditable style='font: 20px monospace'>abc</div>";
        let site = Site::new("editing-caret-area");
        let url = site.page("page.html", html);
        let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
        page.navigate(url);
        finish_loading(&mut page, Duration::from_secs(30));
        page.mouse_down(100.0, 10.0, MouseButton::Primary, Modifiers::NONE, 1);
        page.mouse_up(100.0, 10.0, MouseButton::Primary);
        let caret = page.caret_area().expect("a caret");
        assert!((caret.x - 36.0).abs() < 0.2, "{caret:?}");
        page.wheel_page(0.0, 10.0);
        let moved = page.caret_area().expect("a caret");
        assert!(moved.y < caret.y, "{moved:?} after {caret:?}");
    });
}
