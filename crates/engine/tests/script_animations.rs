//! Animations of scripts (M28 steps 3a and 3b, ADR 0076): `Element.animate()`,
//! the rest of the Web Animations interface, the effect stack, the keyframes
//! and the timing of `KeyframeEffect`, the playback events and the removal
//! of animations that nothing can observe.
//!
//! Every case of the Chromium probe `tools/probes/web-animations.json` runs
//! here, with the answers of Chromium 148 in `tests/data/web-animations.json`
//! (three equal runs of `swbtools probe --json --compact`). A probe case is
//! one script of `tests/script_animations/` in `page.html` (the fork's 55
//! cases in `errors.js`, `keyframes.js`, `playback.js`, `stack.js` and
//! `transitions.js`, and the cases of steps 3a and 3b in `animate.js` and
//! `events.js`); a row is one `test()` of the script, its value the JSON
//! that the page keeps in `results`. The pages run in virtual time.
//!
//! [`DEPARTURES`] lists the rows where swb differs on purpose. A listed row
//! that swb gives as Chromium fails the test. The other tests check the
//! rendering updates that the animations need, the release of animations
//! and hostile pages.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::Fetcher;

mod common;
use common::probe_rows::load_cases;
use common::{
    TestSite, answer, cpu_time, differences, finish_loading, new_page, on_page_thread,
    on_page_threads, repo_root, value,
};

const URL: &str = "https://site.test/page.html";

/// Rows where swb differs from Chromium on purpose: (case, row, Chromium's
/// value, swb's value, why).
const DEPARTURES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "animate",
        "animate: names",
        r#"[[[null,1,"linear","auto",[["backgroundColor","red"]]]],[[null,1,"linear","auto",[["cssFloat","left"]]]],[[0.5,0.5,"linear","auto",[["cssOffset","10px center"]]]],[[null,0,"linear","auto",[["--My-x","1"]]],[null,1,"linear","auto",[["--My-x","2px"]]]],[],[],[]]"#,
        r#"[[[null,1,"linear","auto",[["backgroundColor","red"]]]],[[null,1,"linear","auto",[["cssFloat","left"]]]],[],[[null,0,"linear","auto",[["--My-x","1"]]],[null,1,"linear","auto",[["--My-x","2px"]]]],[],[],[]]"#,
        "swb has no `offset` shorthand (CSS Motion Path), so `cssOffset` names no property",
    ),
    (
        "animate",
        "animate: a CSS animation of the same style change",
        r#"["50px",["CSSAnimation","Animation"]]"#,
        r#"["35px",["CSSAnimation","Animation"]]"#,
        "Chromium 148 gives 50px when no style flush lies between `animate()` and the \
         creation of the CSS animation (it puts the CSS animation above the script's one) \
         and 35px when a flush lies between them. swb always gives 35px: it keeps the \
         composite order of Web Animations 1 §5.4.2 (CSS animations below the animations \
         of scripts), which does not depend on when a style flush happens",
    ),
    (
        "events",
        "events: a CSS effect that a script changed",
        r#"[[1000,5,0],[2000,5,0],[3000,3,100],[4000,3,200],2,"move","idle",false]"#,
        r#"[[1000,5,0],[2000,5,0],[3000,3,100],[3000,3,100],2,"move","idle",false]"#,
        "after `setKeyframes()` (or another change of more than the timing) of the effect of a \
         CSS animation, the `animation-*` properties no longer change its timing; Chromium \
         still applies those that no script set through `updateTiming()`",
    ),
    (
        "events",
        "events: a style change and getTiming() without a flush",
        "[2000,2000]",
        "[1000,1000]",
        "swb reads the timing of a CSS animation from the last style computation; Chromium \
         computes the style first (backlog item)",
    ),
    (
        "events",
        "events: the start time while a pause is pending",
        r#"[[true,"paused",true,true],[false,"paused",false],["paused",false,"resolved","pending"],["resolved","pending"]]"#,
        r#"[[true,"paused",false,true],[false,"paused",false],["paused",false,"resolved","pending"],["resolved","pending"]]"#,
        "`startTime` is null as soon as a pause is pending; Chromium keeps it until the \
         pause is done",
    ),
];

/// A page in virtual time that serves `pages` (URL, text) and shows the
/// first one.
fn load_pages(pages: &[(&str, String)]) -> Page {
    let mut site = TestSite::default();
    for (url, text) in pages {
        site.pages.insert((*url).to_owned(), text.clone());
    }
    let mut page = new_page(
        Arc::new(site) as Arc<dyn Fetcher>,
        2,
        Size::new(800.0, 600.0),
    );
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(pages[0].0).unwrap());
    finish_loading(&mut page, Duration::from_secs(60));
    page
}

/// A page in virtual time that shows `html`.
fn load(html: &str) -> Page {
    load_pages(&[(URL, html.to_owned())])
}

/// Runs the page for `ms` milliseconds of its time.
fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(60));
}

/// The name of the `test()` that the query of a row reads:
/// `done().then(() => results["NAME"])`.
fn row_name(query: &str) -> String {
    let quoted = query
        .strip_prefix("done().then(() => results[")
        .and_then(|rest| rest.strip_suffix("])"))
        .unwrap_or_else(|| panic!("not a query of the harness: {query}"));
    serde_json::from_str(quoted).unwrap()
}

/// Runs the probe case `case` and compares its rows with `results`.
fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let read = |key: &str| std::fs::read_to_string(repo_root().join(key)).unwrap();
    let html = read(case["html_file"].as_str().unwrap());
    let script = read(case["files"]["cases.js"].as_str().unwrap());
    let mut page = load_pages(&[(URL, html), ("https://site.test/cases.js", script)]);
    run(&mut page, 60_000);
    if answer(&mut page, "results.done") != Value::Bool(true) {
        return vec![format!("{name}: the cases did not end")];
    }
    let mut failures = Vec::new();
    for result in results["results"].as_array().unwrap() {
        let row = row_name(result["label"].as_str().unwrap());
        let want = &result["value"];
        let got = answer(
            &mut page,
            &format!("results[{}]", Value::from(row.as_str())),
        );
        let departure = DEPARTURES.iter().find(|(c, r, ..)| *c == name && *r == row);
        let listed = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        match (want == &got, departure) {
            (true, None) => {}
            (true, Some(_)) => failures.push(format!(
                "{name}: {row} matches Chromium now: remove it from DEPARTURES"
            )),
            (false, Some((_, _, chromium, swb, _))) => {
                if *want != listed(chromium) || got != listed(swb) {
                    failures.push(format!(
                        "{name}: {row}: the departure changed\n{}",
                        differences(want, &got)
                    ));
                }
            }
            (false, None) => {
                failures.push(format!("{name}: {row}\n{}", differences(want, &got)));
            }
        }
    }
    failures
}

#[test]
fn the_probe_cases_match_chromium() {
    let cases = load_cases(
        "tools/probes/web-animations.json",
        include_str!("data/web-animations.json"),
    );
    assert_eq!(cases.len(), 7);
    let rows: usize = cases
        .iter()
        .map(|(_, r)| r["results"].as_array().unwrap().len())
        .sum();
    assert_eq!(rows, 95, "the rows of the probe");
    // A typo or a renamed row in `DEPARTURES` must fail, not pass silently.
    let exists = |case: &str, row: &str| {
        cases.iter().any(|(c, r)| {
            c["name"] == case
                && r["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|result| row_name(result["label"].as_str().unwrap()) == row)
        })
    };
    for (case, row, ..) in DEPARTURES {
        assert!(
            exists(case, row),
            "DEPARTURES names no probe row: {case}: {row}"
        );
    }
    let failures: Vec<String> = on_page_threads(
        cases
            .into_iter()
            .map(|(case, results)| move || run_case(case, results)),
    )
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A box and the script `script`.
fn page_with(script: &str) -> String {
    format!(
        "<!DOCTYPE html><style>#a {{ width: 50px; height: 50px; background: red }}\
         @keyframes k {{ from {{ opacity: 0 }} to {{ opacity: 1 }} }}</style>\
         <div id=a></div><script>const a = document.getElementById('a');{script}</script>"
    )
}

#[test]
fn finished_animations_need_no_updates() {
    on_page_thread(|| {
        for script in [
            "a.animate({opacity: [0, 1]}, 100)",
            "a.animate({opacity: [0, .5]}, {duration: 100, fill: 'forwards'})",
            "a.animate({opacity: [0, .5]}, 1000).pause()",
            "a.animate({opacity: [0, .5]}, {duration: 1, iterations: Infinity}).cancel()",
            "new Animation(new KeyframeEffect(a, {opacity: [0, .5]}, 100))",
            "a.animate({opacity: [0, .5]}, {duration: 1000, timeline: null}).currentTime = 5",
        ] {
            let mut page = load(&page_with(script));
            run(&mut page, 1000);
            let before = page.animation_updates();
            run(&mut page, 60_000);
            assert_eq!(page.animation_updates() - before, 0, "{script}");
        }
    });
}

#[test]
fn a_script_animation_costs_the_updates_of_a_css_animation() {
    on_page_thread(|| {
        let updates = |script: &str| {
            let mut page = load(&page_with(script));
            let before = page.animation_updates();
            run(&mut page, 10_000);
            page.animation_updates() - before
        };
        let css = updates("a.style.animation = 'k 1s linear infinite'");
        let script =
            updates("a.animate({opacity: [0, 1]}, {duration: 1000, iterations: Infinity})");
        // The end of an iteration of a CSS animation has an event.
        assert!(script <= css, "script {script}, CSS {css}");
    });
}

#[test]
fn a_script_sees_every_frame_of_its_animation() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const seen = []; a.animate({opacity: [0, 1]}, 500);\
             function f() { seen.push(+getComputedStyle(a).opacity);\
               if (seen.length < 31) requestAnimationFrame(f) } requestAnimationFrame(f)",
        ));
        run(&mut page, 2000);
        let steps = value(
            &mut page,
            "seen.slice(1, 30).every((v, i) => Math.abs(v - seen[i] - 1 / 30) < 1e-3)",
        );
        assert_eq!(steps, "true", "{}", value(&mut page, "seen"));
    });
}

#[test]
fn the_most_animations_of_a_page() {
    on_page_thread(|| {
        let started = cpu_time();
        let mut page = load(&page_with(
            "const all = []; let error = ''; try {\
             for (let i = 0; i < 100010; i++) all.push(a.animate({opacity: [0, 1]}, 50));\
             } catch (e) { error = String(e) }",
        ));
        assert_eq!(value(&mut page, "[all.length, error]"), "[100010,\"\"]");
        assert_eq!(value(&mut page, "a.getAnimations().length"), "100000");
        // The animations over the limit are idle and do nothing.
        assert_eq!(
            value(
                &mut page,
                "(x => (x.play(), x.finish(), x.playState))(all[100009])"
            ),
            "\"idle\""
        );
        run(&mut page, 500);
        assert_eq!(
            value(
                &mut page,
                "[a.getAnimations().length, all[0].playState, getComputedStyle(a).opacity]"
            ),
            "[0,\"finished\",\"1\"]"
        );
        assert!(cpu_time().saturating_sub(started) < Duration::from_secs(60));
    });
}

#[test]
fn animations_without_references_make_room() {
    on_page_thread(|| {
        // Three times the limit, in 60 tasks; none of them is referenced
        // after its end.
        let mut page = load(&page_with(
            "let n = 0, last; function f() { for (let i = 0; i < 5000; i++) {\
               last = a.animate({opacity: [0, 1]}, 1); if (i % 2) last.cancel() }\
             if (++n < 60) setTimeout(f, 50) } f()",
        ));
        run(&mut page, 10_000);
        assert_eq!(value(&mut page, "n"), "60");
        assert_eq!(
            value(
                &mut page,
                "(x => [x.playState, a.getAnimations().length])(a.animate({opacity: .5}, 1000))"
            ),
            "[\"running\",1]"
        );
        // The records of the last tasks wait for the next collection of
        // their objects, which the heap decides.
        assert!(page.animation_records() < 100_000);
    });
}

#[test]
fn promises_of_an_animation_without_references_settle() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const log = []; (() => {\
               a.animate({opacity: [0, 1]}, 300).finished.then(() => log.push('finished'));\
               a.animate({opacity: [0, 1]}, 300).ready.then(() => log.push('ready'));\
             })(); let junk;\
             const t = setInterval(() => { junk = Array.from({length: 50000}, () => ({})) }, 10);\
             setTimeout(() => clearInterval(t), 1000)",
        ));
        run(&mut page, 2000);
        assert_eq!(value(&mut page, "log.sort()"), r#"["finished","ready"]"#);
    });
}

/// `lost(options)` animates an element and removes it.
const LOST: &str = "const forever = {duration: 100, iterations: Infinity};\
    const lost = options => { const d = document.createElement('div');\
      document.body.append(d); const x = d.animate({opacity: [.25, .25]}, options);\
      d.remove(); return [d, x] };";

#[test]
fn animations_of_lost_elements_go() {
    on_page_thread(|| {
        // All that the page has room for, in one task.
        let mut page = load(&page_with(&format!(
            "{LOST} for (let i = 0; i < 100000; i++)\
               lost({{duration: 1, fill: 'forwards'}})[1].finish()"
        )));
        run(&mut page, 200);
        assert_eq!(page.animation_records(), 0);
        let state = value(
            &mut page,
            "(x => [x.playState, getComputedStyle(a).opacity])(a.animate({opacity: [.5, .5]}, 1e4))",
        );
        assert_eq!(state, "[\"running\",\"0.5\"]");
        // Without an end, with a promise that never settles, and with
        // handlers and objects that lead back to the element.
        let mut page = load(&page_with(&format!(
            "{LOST} let n = 0; (function f() {{ for (let i = 0; i < 3000; i++) {{\
               const [d, x] = lost(forever); d.style.color = 'red'; d.classList.add('x');\
               d.onclick = () => d.remove(); d.addEventListener('x', () => x.cancel());\
               if (i % 3 == 0) x.finished.then(() => d);\
               if (i % 3 == 1) x.onfinish = () => d.remove() }}\
             if (++n < 10) setTimeout(f, 50) }})()"
        )));
        run(&mut page, 2000);
        assert_eq!(value(&mut page, "n"), "10");
        // The rest is below the size from which on the search runs.
        assert!(
            page.animation_records() < 1000,
            "{} left",
            page.animation_records()
        );
    });
}

#[test]
fn animations_that_a_script_can_reach_stay() {
    on_page_thread(|| {
        // Each case keeps something that leads to a removed element, and
        // gives the element back.
        let cases = [
            ("element", "const [d] = lost(forever); return () => d"),
            (
                "fill",
                "const [d, x] = lost({duration: 1, fill: 'forwards'}); x.finish(); return () => d",
            ),
            (
                "animation",
                "const [, x] = lost(forever); return () => x.effect.target",
            ),
            (
                "effect",
                "const e = lost(forever)[1].effect; return () => e.target",
            ),
            (
                "parent",
                "const p = document.createElement('p'); p.append(lost(forever)[0]);\
                 return () => p.firstChild",
            ),
            (
                "sibling",
                "const s = document.createElement('i'); document.createElement('p')\
                 .append(lost(forever)[0], s); return () => s.previousSibling",
            ),
            (
                "shadow tree",
                "const h = document.createElement('p');\
                 h.attachShadow({mode: 'open'}).append(lost(forever)[0]);\
                 return () => h.shadowRoot.firstChild",
            ),
            (
                "static list",
                "const p = document.createElement('p'); p.append(lost(forever)[0]);\
                 const l = p.querySelectorAll('div'); return () => l[0]",
            ),
            (
                "attribute",
                "const [d] = lost(forever); d.setAttribute('q', 1);\
                 const q = d.getAttributeNode('q'); return () => q.ownerElement",
            ),
            (
                "range",
                "const r = document.createRange(); r.selectNodeContents(lost(forever)[0]);\
                 return () => r.startContainer",
            ),
            (
                "tree walker",
                "const w = document.createTreeWalker(lost(forever)[0]); return () => w.root",
            ),
            (
                "event",
                "const e = new Event('x'); lost(forever)[0].dispatchEvent(e);\
                 return () => e.target",
            ),
            (
                "weak map",
                "const m = new WeakMap(), k = {}; m.set(k, lost(forever)[0]);\
                 return () => m.get(k)",
            ),
            (
                "another animation",
                "const [d] = lost(forever); const x = lost(forever)[1]; x.other = d;\
                 return () => x.other",
            ),
            (
                "listener of a lost element",
                "const [d] = lost(forever), [e] = lost(forever);\
                 e.addEventListener('x', event => event.detail.push(d));\
                 return () => { const detail = []; e.dispatchEvent(\
                   new CustomEvent('x', {detail})); return detail[0] }",
            ),
        ];
        let list: Vec<String> = cases
            .iter()
            .map(|(name, body)| format!("[{name:?}, (() => {{{body}}})()]"))
            .collect();
        let mut page = load(&page_with(&format!(
            "{LOST} const kept = [{}]; let n = 0; (function f() {{\
               for (let i = 0; i < 2000; i++) lost(forever);\
               if (++n < 5) setTimeout(f, 50) }})()",
            list.join(",")
        )));
        run(&mut page, 1000);
        assert!(page.animation_records() < 1000);
        let wrong = value(
            &mut page,
            "kept.filter(([, get]) => { const d = get(); document.body.append(d);\
               const good = d.getAnimations().length == 1\
                 && getComputedStyle(d).opacity == '0.25';\
               d.remove(); return !good }).map(([name]) => name)",
        );
        assert_eq!(wrong, "[]");
    });
}

#[test]
fn events_of_an_animation_without_references_arrive() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const log = []; (() => {\
               a.animate({opacity: [0, 1]}, 300).onfinish = () => log.push('finish');\
               a.animate({opacity: [0, 1]}, 300).finished.then(() => log.push('finished'));\
             })(); let junk;\
             const t = setInterval(() => { junk = Array.from({length: 50000}, () => ({})) }, 10);\
             setTimeout(() => clearInterval(t), 1000)",
        ));
        run(&mut page, 2000);
        assert_eq!(value(&mut page, "log"), r#"["finished","finish"]"#);
    });
}

#[test]
fn hostile_times() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const all = []; const times = [0, 1e-300, 1e300, 1.7e308, Infinity, 5];\
             for (const duration of times) for (const iterations of times)\
             for (const delay of [0, -1.7e308, 1.7e308]) for (const rate of [1, -1e300, 1e-300]) {\
               try { const x = a.animate({opacity: [0, 1]}, {duration, iterations, delay,\
                 endDelay: -delay, iterationStart: 1e300, fill: 'both', direction: 'alternate'});\
                 all.push(x); x.updatePlaybackRate(rate); x.currentTime = 1.7e308;\
                 x.currentTime = -1.7e308; x.startTime = -1.7e308; x.startTime = 1.7e308;\
                 x.reverse(); getComputedStyle(a).opacity; x.effect.getComputedTiming();\
                 if (all.length % 3) x.finish(); } catch (e) { if (e.name != 'InvalidStateError'\
                 && !(e instanceof TypeError)) throw e } }",
        ));
        run(&mut page, 2000);
        assert_eq!(value(&mut page, "all.length"), "324");
        let texts = value(
            &mut page,
            "all.every(x => !Number.isNaN(x.currentTime) && !Number.isNaN(x.startTime))",
        );
        assert_eq!(texts, "true");
    });
}

#[test]
fn an_effect_that_callbacks_move_around() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const b = document.body.appendChild(document.createElement('div'));\
             const effect = new KeyframeEffect(a, {opacity: [.5, .5]}, {duration: 20});\
             const all = Array.from({length: 5}, () => new Animation()); let n = 0;\
             all.forEach((x, i) => { x.onfinish = () => { if (++n > 200) return;\
               const next = all[(i + 1) % 5]; next.effect = effect;\
               effect.target = n % 2 ? a : b; if (n % 7 == 0) a.remove();\
               if (n % 11 == 0) document.body.append(a); next.play(); } });\
             all[0].effect = effect; all[0].play();",
        ));
        run(&mut page, 20_000);
        // Each animation that lost the effect has none.
        assert_eq!(
            value(&mut page, "[n > 200, all.filter(x => x.effect).length]"),
            "[true,1]"
        );
    });
}

#[test]
fn elements_that_go_to_another_document() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const frame = document.body.appendChild(document.createElement('iframe'));\
             const inner = frame.contentDocument; const other = inner.createElement('p');\
             inner.body.append(other);\
             const x = a.animate({opacity: [.5, .5]}, 1e5); \
             const read = e => e.ownerDocument.defaultView.getComputedStyle(e).opacity;\
             const log = [read(a)]; inner.body.append(a);\
             log.push(read(a), a.getAnimations().length, x.playState, x.effect.target === a);\
             const y = other.animate({opacity: [.25, .25]}, 1e5);\
             log.push(read(other), y instanceof Animation,\
               y instanceof frame.contentWindow.Animation);\
             x.effect.target = other; log.push(read(other));\
             y.effect = x.effect; log.push(read(other), x.effect, y.playState);\
             frame.remove(); y.pause(); y.currentTime = 5; x.cancel();\
             const kept = inner.createElement('p').animate({opacity: 0}, 5); kept.finish();\
             inner.body.append(document.createElement('i'));",
        ));
        run(&mut page, 1000);
        // Departure: Chromium keeps the animation of an element that a script
        // moves to another document; swb's effects have no target there.
        assert_eq!(
            value(&mut page, "log"),
            r#"["0.5","1",0,"running",true,"0.25",false,true,"0.25","0.5",null,"running"]"#
        );
    });
}

#[test]
fn a_moving_getter_animates_the_element_where_it_is() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const frame = document.body.appendChild(document.createElement('iframe'));\
             const x = a.animate([{get opacity() { frame.contentDocument.body.append(a);\
               return '.5' }}], {duration: 1e5, get id() { a.remove(); return 'x' }});",
        ));
        run(&mut page, 100);
        assert_eq!(
            value(
                &mut page,
                "[x.id, x.playState, x.effect.target === a, a.getAnimations().length]"
            ),
            r#"["x","running",true,0]"#
        );
    });
}

#[test]
fn many_keyframes_and_properties() {
    on_page_thread(|| {
        let started = cpu_time();
        let mut page = load(&page_with(
            "const frames = Array.from({length: 100000}, (_, i) => ({opacity: i / 1e5}));\
             const x = a.animate(frames, 1000); x.pause(); x.currentTime = 500;\
             const values = {}; for (let i = 0; i < 20000; i++) values['--p' + i] = ['1', '2'];\
             const y = a.animate(values, 1000); y.pause(); y.currentTime = 999;\
             const log = [x.effect.getKeyframes().length, getComputedStyle(a).opacity,\
               getComputedStyle(a).getPropertyValue('--p19999')]",
        ));
        assert_eq!(value(&mut page, "log"), r#"[100000,"0.499995","2"]"#);
        assert!(cpu_time().saturating_sub(started) < Duration::from_secs(60));
    });
}
