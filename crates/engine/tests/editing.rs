//! Editable content (ADR 0073): the caret, typing, `execCommand`, the order
//! of the events and undo, in pages with JavaScript on.
//!
//! `editing/cases.json`, `commands.json`, `hosts.json` and `events.json` hold the
//! cases of the probe files `tools/probes/editing-typing.json`,
//! `editing-commands.json`, `editing-hosts.json` and `editing-events.json` with the values that Chromium 148 gave: the markup
//! with the selection, the keys and commands, the markup afterwards, the
//! events. `editing/departures.json` has swb's markup where it differs on
//! purpose, with the reason. `editing/page.html` is the page of the probe
//! files: the helpers that both browsers ran.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use swb_engine::{Evaluation, JsonForm, Key, Modifiers, Page, Size};
use swb_net::NetworkFetcher;

mod common;
use common::{Site, finish_loading, new_page, on_page_thread, render_viewport, rgb, settle};

const PAGE: &str = include_str!("editing/page.html");

/// A page with JavaScript on, the helpers and a host with the attributes
/// `attrs` (the probe files' `html_replace`), then `body`.
fn open_host(site: &Site, attrs: &str, body: &str) -> Page {
    // A body that has its own host replaces the page's.
    let content = if body.contains("id=h") {
        body.to_owned()
    } else {
        format!("<div id=h {attrs}></div>{body}")
    };
    let html = PAGE.replace("<div id=h contenteditable></div>", &content);
    let url = site.page("page.html", &html);
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    // The scripts of the tests are not actions of the user.
    page.set_evaluation_activation(false);
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(30));
    page
}

/// [`open_host`] with an ordinary host.
fn open(site: &Site, body: &str) -> Page {
    open_host(site, "contenteditable", body)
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
/// character. The cases of the probe files name `Control` for Ctrl.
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
            "Control" | "Ctrl" => modifiers.ctrl = true,
            "Alt" => modifiers.alt = true,
            other => panic!("{other}"),
        }
    }
    let key = match name {
        "Enter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Tab" => Key::Tab,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        character => Key::Character(character.to_owned()),
    };
    page.key_down(&key, modifiers);
    page.key_up(&key, modifiers);
}

/// A step of a case: a key (`Control+Backspace`), text to type, or a command.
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
        // A script of the case (a listener).
        script if script.get("eval").is_some() => {
            run(page, &format!("{};0", script["eval"].as_str().unwrap()));
        }
        command if command.get("key").is_some() => {
            let shift = if command["cmd"] == "redo" {
                "Shift+"
            } else {
                ""
            };
            press(
                page,
                &format!("Control+{shift}{}", command["key"].as_str().unwrap()),
            );
        }
        command => {
            let empty = Value::from("");
            // `js` is the value as script (`null`).
            let value = match command.get("js") {
                Some(js) => js.as_str().unwrap().to_owned(),
                None => command
                    .get("v")
                    .filter(|v| !v.is_null())
                    .unwrap_or(&empty)
                    .to_string(),
            };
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
    let mut cases: Vec<(String, Vec<Value>, String)> =
        serde_json::from_str(include_str!("editing/cases.json")).unwrap();
    // The commands of step 5 (`tools/probes/editing-commands.json`).
    cases.extend(
        serde_json::from_str::<Vec<(String, Vec<Value>, String)>>(include_str!(
            "editing/commands.json"
        ))
        .unwrap(),
    );
    let departures: Vec<(String, Vec<Value>, String, String)> =
        serde_json::from_str(include_str!("editing/departures.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-cases");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        let mut failures = Vec::new();
        let mut used = vec![false; departures.len()];
        for (html, steps, chromium) in &cases {
            let found = departures
                .iter()
                .position(|d| d.0 == *html && d.1 == *steps);
            if let Some(at) = found {
                used[at] = true;
            }
            let departure = found.map(|at| &departures[at]);
            // A departure that equals Chromium's value is stale.
            if departure.is_some_and(|d| d.2 == *chromium) {
                failures.push(format!("{html}\t{steps:?}\n  stale departure"));
            }
            let want = departure.map_or(chromium, |d| &d.2);
            // The probes ran each case in a page of its own: the history of
            // the page and the settings of the commands start empty.
            if steps.iter().any(|s| {
                let text = s.to_string();
                text.contains("\"undo\"") || text.contains("\"redo\"") || text.contains("Control+z")
            }) {
                page = open(&site, "<div id=h contenteditable></div>");
            }
            run(
                &mut page,
                "document.execCommand('styleWithCSS',false,false);\
                 document.execCommand('defaultParagraphSeparator',false,'div');0",
            );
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
        unused_departures(&mut failures, &departures, &used, |d| {
            format!("{}\t{:?}", d.0, d.1)
        });
        assert!(
            failures.is_empty(),
            "{} of {} cases:\n{}",
            failures.len(),
            cases.len(),
            failures.join("\n")
        );
    });
}

/// Compares two serializations of a document, with the caret that follows an
/// element (`<br>|"b"`) taken as the start of the next text (`<br>"|b"`): the
/// same place, and Chromium and swb differ in which they name.
fn same_caret(a: &str, b: &str) -> bool {
    // The value of a case is JSON, so the quotes of the text nodes are
    // escaped in it.
    let norm = |s: &str| s.replace(">|\\\"", ">\\\"|").replace(">|\"", ">\"|");
    norm(a) == norm(b)
}

/// Adds a failure for each departure row that no case used (a renamed case
/// leaves a dead row that nothing would report).
fn unused_departures<T>(
    failures: &mut Vec<String>,
    departures: &[T],
    used: &[bool],
    name: impl Fn(&T) -> String,
) {
    for (row, _) in departures.iter().zip(used).filter(|(_, used)| !**used) {
        failures.push(format!("{}\n  unused departure", name(row)));
    }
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
            let mut page = open_host(&site, &host[0].0, "");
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

/// True for the `keydown` of a modifier key: Chromium sends it before the key
/// that it modifies, and a page of swb gets the modified key only.
fn is_modifier(line: &str) -> bool {
    ["Control", "Shift", "Alt", "Meta"]
        .iter()
        .any(|m| line.starts_with(&format!("keydown {m} ")))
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
        .filter(|l| !is_modifier(l))
        .map(|l| if l.starts_with("MO") { "MO" } else { l }.to_owned())
        .collect()
}

/// The events of an edit, with their data, their ranges and the selection
/// when they fire, in the order of Chromium 148.
#[test]
fn the_order_of_events() {
    // The attribute's value, the markup, the steps, the markup afterwards,
    // the events.
    type Case = (String, String, Vec<Value>, String, Vec<String>);
    let mut cases: Vec<Case> = serde_json::from_str(include_str!("editing/events.json")).unwrap();
    // The formatting keys and commands (`tools/probes/editing-format-events.json`).
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("editing/format_events.json")).unwrap(),
    );
    on_page_thread(move || {
        let site = Site::new("editing-events");
        let mut failures = Vec::new();
        for attr in ["", "=plaintext-only"] {
            let open_logging = || {
                let mut page = open_host(&site, &format!("contenteditable{attr}"), "");
                run(&mut page, "logev(document);0");
                page
            };
            let mut page = open_logging();
            for (_, html, steps, show, events) in cases.iter().filter(|c| c.0 == attr) {
                // The listeners that a case adds stay in the page.
                if steps.iter().any(|s| s.get("eval").is_some()) {
                    page = open_logging();
                }
                run(&mut page, &format!("put({});0", Value::from(html.as_str())));
                settle(&mut page);
                run(&mut page, "LOG.length=0;0");
                for s in steps {
                    step(&mut page, s);
                    if steps.len() > 1 {
                        settle(&mut page);
                    }
                }
                settle(&mut page);
                let got = text(&mut page, "show()");
                let got_events = log(&mut page, steps.len() == 1);
                let events: Vec<String> =
                    events.iter().filter(|l| !is_modifier(l)).cloned().collect();
                // Departure: Chromium makes a text node for each line break
                // in plain text; swb keeps one node, so its paths differ
                // (`hosts_of_plain_text` compares the text).
                let same = if attr.is_empty() {
                    got == *show && got_events == events
                } else {
                    let cut = |lines: &[String]| -> Vec<String> {
                        lines
                            .iter()
                            .map(|l| l.split(" @").next().unwrap_or_default())
                            .map(|l| {
                                if l.starts_with("selectionchange") {
                                    "selectionchange"
                                } else {
                                    l
                                }
                            })
                            .map(str::to_owned)
                            .collect()
                    };
                    got.replace("\"\"", "") == show.replace("\"\"", "")
                        && cut(&got_events) == cut(&events)
                };
                if !same {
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

/// Focus and the selection (measured in Chromium 148): each script gives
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

/// `:read-write`, `:read-only`, `isContentEditable` and the style of every
/// element, before and after `designMode` turns on and off: the cases of
/// `tools/probes/editing-design.json` against Chromium 148's values in
/// `editing/design.json`. In design mode every element is editable, also
/// under `contenteditable=false`.
#[test]
fn design_mode_states() {
    let probe: Value =
        serde_json::from_str(include_str!("../../../tools/probes/editing-design.json")).unwrap();
    let want: BTreeMap<String, String> =
        serde_json::from_str(include_str!("editing/design.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-design-states");
        let cases = probe["cases"].as_array().unwrap();
        assert_eq!(cases.len(), want.len());
        for case in cases {
            let mut html = PAGE.to_owned();
            for pair in case["html_replace"].as_array().unwrap() {
                html = html.replace(pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
            }
            let url = site.page("design.html", &html);
            let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
            page.set_javascript(true);
            page.set_evaluation_activation(false);
            page.navigate(url);
            finish_loading(&mut page, Duration::from_secs(30));
            let name = case["name"].as_str().unwrap();
            let got = text(&mut page, case["measure"][0]["js"].as_str().unwrap());
            assert_eq!(got, want[name], "{name}");
        }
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
        let count = text(&mut page, "document.body.children.length")
            .parse::<usize>()
            .unwrap();
        press(&mut page, "Enter");
        assert_eq!(
            text(&mut page, "document.body.children.length"),
            (count + 1).to_string()
        );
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
            press(page, "Control+z");
            text(page, "show()")
        };
        assert_eq!(text(&mut page, "show()"), "<p>\"abxy\"</p><p>\"z|\"</p>");
        assert_eq!(undo(&mut page), "<p>\"abxy\"</p><p>|<br></p>");
        assert_eq!(undo(&mut page), "<p>\"abxy|\"</p>");
        assert_eq!(undo(&mut page), "<p>\"ab|\"</p>");
        assert_eq!(undo(&mut page), "<p>\"ab|\"</p>");
        for _ in 0..3 {
            press(&mut page, "Control+Shift+z");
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
        press(&mut page, "Control+z");
        assert_eq!(text(&mut page, "h.textContent+k.textContent"), "abxk");
        press(&mut page, "Control+z");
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
        "document.execCommand('insertParagraph')",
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
                for key in ["x", "Enter", "Backspace", "Delete", "Control+z"] {
                    press(&mut page, key);
                }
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
    let commands = "insertText:x insertParagraph insertLineBreak delete forwardDelete";
    on_page_thread(move || {
        let site = Site::new("editing-odd");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        for document in documents {
            for command in commands.split_whitespace() {
                let (name, value) = command.split_once(':').unwrap_or((command, ""));
                let source = format!(
                    "put({document});\
                     var before=h.innerHTML;document.execCommand('{name}',false,'{value}');\
                     var changed=h.innerHTML!==before;if(changed)document.execCommand('undo');\
                     h.innerHTML===before"
                );
                assert_eq!(text(&mut page, &source), "true", "{document} {command}");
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
        run(&mut page, "h.focus();0");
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
            for key in ["b", "Backspace", "Enter", "Control+z"] {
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

/// A command on a large selection takes time in the size of the selection, not
/// in the square of it. The limit is wide, for a loaded machine. Each line is
/// a sequence on a new document of 20,000 parts, all selected.
#[test]
fn commands_on_large_selections() {
    on_page_thread(|| {
        let site = Site::new("editing-large-commands");
        let sequences = [
            "delete undo redo",
            "insertParagraph undo",
            "insertText:x",
            "bold bold",
            "italic underline strikeThrough subscript",
            "foreColor:red backColor:#00ff00 fontName:serif fontSize:5",
            "createLink:http://x/ unlink removeFormat",
            "justifyCenter justifyNone indent outdent",
            "insertOrderedList insertUnorderedList",
            "formatBlock:h1 formatBlock:p",
            "insertHTML:<b>x</b> undo",
            "styleWithCSS:true bold foreColor:blue styleWithCSS:false",
            "selectAll unselect",
        ];
        let island = "<div contenteditable=false>a</div>";
        for part in ["<span>a </span>", "a<br>", "<p>a</p>", "<li>a</li>", island] {
            for sequence in sequences {
                // A page for each sequence: the history keeps the nodes.
                let mut page = open(&site, "<div id=h contenteditable></div>");
                run(
                    &mut page,
                    &format!("h.innerHTML='{part}'.repeat(20000);h.focus();0"),
                );
                run(&mut page, "getSelection().selectAllChildren(h);0");
                for command in sequence.split(' ') {
                    let (name, value) = command.split_once(':').unwrap_or((command, ""));
                    let start = Instant::now();
                    run(
                        &mut page,
                        &format!("document.execCommand('{name}', false, '{value}');0"),
                    );
                    let took = start.elapsed();
                    println!("{command} on {part}: {took:?}");
                    assert!(
                        took < Duration::from_secs(4),
                        "{command} on {part}: {took:?}"
                    );
                }
            }
            // The queries of the same selection.
            let mut page = open(&site, "<div id=h contenteditable></div>");
            run(
                &mut page,
                &format!(
                    "h.innerHTML='{part}'.repeat(20000);getSelection().selectAllChildren(h);0"
                ),
            );
            let start = Instant::now();
            let queries = "['bold','italic','foreColor','fontSize','formatBlock','justifyLeft',\
                           'insertOrderedList'].map(query).join()";
            text(&mut page, queries);
            let took = start.elapsed();
            assert!(took < Duration::from_secs(4), "queries on {part}: {took:?}");
        }
    });
}

/// `insertHTML` with markup that does harm (`editing/html.json`, the cases of
/// `tools/probes/editing-html.json`): a script that it inserts does not run,
/// and `style`, `link`, `meta`, `title` and `base` are not kept; handlers of
/// events work as in any markup that a script inserts. The value is the result
/// of the command, whether a handler ran, the scripts and style sheets of
/// the document, the frames, a `base`, and the markup. `html_departures.json`
/// has swb's value where it differs, with the reason.
#[test]
fn insert_html_with_scripts() {
    // The markup, the steps, the script, Chromium's value.
    type Case = (String, Vec<String>, String, String);
    let cases: Vec<Case> = serde_json::from_str(include_str!("editing/html.json")).unwrap();
    let departures: Vec<(String, String, String)> =
        serde_json::from_str(include_str!("editing/html_departures.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-html");
        let mut failures = Vec::new();
        let mut used = vec![false; departures.len()];
        for (markup, steps, js, chromium) in &cases {
            let mut page = open(&site, "<div id=h contenteditable></div>");
            for s in steps {
                run(&mut page, &format!("{s};0"));
            }
            settle(&mut page);
            let got = text(&mut page, js);
            let found = departures.iter().position(|d| d.0 == *markup);
            if let Some(at) = found {
                used[at] = true;
                if same_caret(&departures[at].1, chromium) {
                    failures.push(format!("{markup}\n  stale departure"));
                }
            }
            let want = found.map_or(chromium, |at| &departures[at].1);
            if !same_caret(&got, want) {
                failures.push(format!("{markup}\n  expected {want}\n  got      {got}"));
            }
        }
        unused_departures(&mut failures, &departures, &used, |d| d.0.clone());
        assert!(
            failures.is_empty(),
            "{} of {} cases:\n{}",
            failures.len(),
            cases.len(),
            failures.join("\n")
        );
    });
}

/// The queries and the odd calls of `execCommand` (`editing/queries.json`,
/// the cases of `tools/probes/editing-queries.json`): each case opens a page
/// of its own, runs its steps and compares the script's value with
/// Chromium 148's. The cases `matrix-*` and `fires-*` give a line for each
/// command, and `query_departures.json` lists the lines where swb differs,
/// with the reason.
#[test]
fn query_commands() {
    // Commands that Chromium supports and no standard names: swb says they
    // are not supported (the line starts with `command false`).
    const UNSUPPORTED: [&str; 4] = ["findString", "pasteAndMatchStyle", "print", "transpose"];
    // The clipboard commands are step 6 of M27: until then they are supported
    // and not enabled (the departure rows have the single queries).
    const CLIPBOARD: [&str; 2] = ["copy", "cut"];
    // The name, the page, the steps, the script, Chromium's value.
    type Case = (String, String, Vec<String>, String, String);
    let cases: Vec<Case> = serde_json::from_str(include_str!("editing/queries.json")).unwrap();
    // The name of the case, the command (empty: the whole value), swb's value,
    // the reason.
    let departures: Vec<(String, String, String, String)> =
        serde_json::from_str(include_str!("editing/query_departures.json")).unwrap();
    on_page_thread(move || {
        let site = Site::new("editing-queries");
        let mut failures = Vec::new();
        let mut used = vec![false; departures.len()];
        for (name, body, steps, js, chromium) in &cases {
            let mut page = open(&site, body);
            for s in steps {
                run(&mut page, &format!("{s};0"));
            }
            let got = text(&mut page, js);
            // The cases `matrix-*` and `fires-*` have a line for each command.
            let by_line = name.starts_with("matrix-") || name.starts_with("fires-");
            let key = |line: &str| {
                let words = if name.starts_with("fires-") { 2 } else { 1 };
                line.splitn(words + 1, ' ')
                    .take(words)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let lines = |value: &str| -> Vec<(String, String)> {
                if by_line {
                    value.lines().map(|l| (key(l), l.to_owned())).collect()
                } else {
                    vec![(String::new(), value.to_owned())]
                }
            };
            let got_lines = lines(&got);
            let want_lines = lines(chromium);
            if got_lines.len() != want_lines.len() {
                failures.push(format!(
                    "{name}: {} lines for {}",
                    got_lines.len(),
                    want_lines.len()
                ));
                continue;
            }
            for ((command, got), (_, want)) in got_lines.iter().zip(&want_lines) {
                let unsupported = UNSUPPORTED.contains(&command.as_str())
                    && got.starts_with(&format!("{command} false "));
                let clipboard = CLIPBOARD.contains(&command.as_str())
                    && got.starts_with(&format!("{command} true "));
                if name.starts_with("matrix-") && (unsupported || clipboard) {
                    continue;
                }
                let found = departures
                    .iter()
                    .position(|d| d.0 == *name && d.1 == *command);
                if let Some(at) = found {
                    used[at] = true;
                    // A departure that equals Chromium's value is stale.
                    if departures[at].2 == *want {
                        failures.push(format!("{name} {command}\n  stale departure"));
                    }
                }
                let want = found.map_or(want.as_str(), |at| departures[at].2.as_str());
                if got != want {
                    failures.push(format!(
                        "{name} {command}\n  expected {want}\n  got      {got}"
                    ));
                }
            }
        }
        unused_departures(&mut failures, &departures, &used, |d| {
            format!("{} {}", d.0, d.1)
        });
        assert!(
            failures.is_empty(),
            "{} of {} cases:\n{}",
            failures.len(),
            cases.len(),
            failures.join("\n")
        );
    });
}

/// The fragment that a command parses for its markup goes back to the DOM:
/// the arena has no collection, so each call may add the nodes that it
/// inserts and no node more (the fragment node, the head elements of the
/// markup that it drops and the early returns used to leave one each).
#[test]
fn commands_give_back_their_fragments() {
    on_page_thread(|| {
        let site = Site::new("editing-recycle");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        // The nodes of the document after `calls` rounds of the script.
        let mut grow = |command: &str, calls: u32| -> usize {
            let script =
                format!("for (let i = 0; i < {calls}; i++) {{ put('<p>a|b</p>'); {command} }} 0");
            let before = page.document().map_or(0, swb_dom::Document::len);
            run(&mut page, &script);
            page.document().map_or(0, swb_dom::Document::len) - before
        };
        let calls = 200;
        let base = grow("", calls);
        // `hr` splits the paragraph: the rule and the second paragraph with
        // its text. The image splits the text: the image and the text.
        let rule = grow("document.execCommand('insertHorizontalRule')", calls);
        let image = grow("document.execCommand('insertImage', false, 'x')", calls);
        // `<style>` is dropped from the markup, and the text is inserted.
        let html = grow(
            "document.execCommand('insertHTML', false, '<style></style><b>x</b>')",
            calls,
        );
        // At most these nodes for each call (a few more for the script).
        let within = |total: usize, nodes: usize| total <= base + calls as usize * nodes + 10;
        assert!(within(rule, 3), "insertHorizontalRule: {rule} for {base}");
        assert!(within(image, 2), "insertImage: {image} for {base}");
        assert!(within(html, 4), "insertHTML: {html} for {base}");
    });
}
