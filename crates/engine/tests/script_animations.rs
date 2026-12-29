//! Animations of scripts (M28 step 3a, ADR 0076): `Element.animate()`, the
//! effect stack, the keyframes and the timing of `KeyframeEffect`.
//!
//! Every case of the Chromium probe `tools/probes/web-animations.json` runs
//! here, with the answers of Chromium 148 in `tests/data/web-animations.json`
//! (three equal runs of `swbtools probe --json --compact`). A probe case is
//! one script of `tests/script_animations/` in `page.html` (the fork's 55
//! cases in `errors.js`, `keyframes.js`, `playback.js`, `stack.js` and
//! `transitions.js`, and the 19 cases of step 3a in `animate.js`); a row is
//! one `test()` of the script, its value the JSON that the page keeps in
//! `results`. The pages run in virtual time.
//!
//! [`DEPARTURES`] lists the rows where swb differs on purpose, [`STEP_3B`]
//! the rows that need a member of step 3b (the constructors, the setters,
//! the playback events, `reverse()`, `commitStyles()` and the removal of
//! replaced animations). A listed row that swb gives as Chromium fails the
//! test. The other tests check the rendering updates that the animations
//! need and hostile pages.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::Fetcher;

mod common;
use common::probe_rows::load_cases;
use common::{
    TestSite, answer, differences, finish_loading, new_page, on_page_thread, on_page_threads,
    repo_root, value,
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
];

/// The rows that need a member of M28 step 3b: (case, rows). Step 3b
/// empties the list.
const STEP_3B: &[(&str, &[&str])] = &[
    // The constructors, `AnimationPlaybackEvent`, `reverse()`,
    // `updatePlaybackRate()`, `commitStyles()`, `updateTiming()`,
    // `setKeyframes()` and the setters of `effect`, `timeline`, `target`
    // and `pseudoElement`.
    ("errors", &["constructors", "members", "interfaces"]),
    // `new KeyframeEffect()` reads the keyframes (`animate.js` has the
    // same through `animate()`).
    (
        "keyframes",
        &[
            "list of keyframes",
            "lists of property values",
            "names",
            "values",
            "easings",
            "timing",
            "progress at times",
            "getters that change the page",
        ],
    ),
    // The `finish`, `cancel` and `remove` events, `onfinish`, the
    // constructors, `updatePlaybackRate()`, `reverse()`, the `timeline`
    // setter, `persist()` and the removal of replaced animations.
    (
        "playback",
        &[
            "finish()",
            "a seek past the end",
            "cancel()",
            "the end",
            "finish events in composite order",
            "play in onfinish",
            "playback rates",
            "timelines",
            "new Animation()",
            "replaced animations",
            "subclasses",
        ],
    ),
    // `setKeyframes()`, `updateTiming()`, the setters of the effect,
    // `commitStyles()` and the constructors.
    (
        "stack",
        &[
            "changes of an effect",
            "pseudo-elements",
            "commitStyles()",
            "a CSS animation changed by a script",
            "a transition changed by a script",
            "getAnimations()",
        ],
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
        let later = STEP_3B
            .iter()
            .any(|(c, rows)| *c == name && rows.contains(&row.as_str()));
        let listed = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        match (want == &got, departure, later) {
            // As Chromium, or a row of step 3b that differs.
            (true, None, false) | (false, None, true) => {}
            (true, ..) => failures.push(format!(
                "{name}: {row} matches Chromium now: remove it from DEPARTURES or STEP_3B"
            )),
            (false, Some((_, _, chromium, swb, _)), _) => {
                if *want != listed(chromium) || got != listed(swb) {
                    failures.push(format!(
                        "{name}: {row}: the departure changed\n{}",
                        differences(want, &got)
                    ));
                }
            }
            (false, None, false) => {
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
    assert_eq!(cases.len(), 6);
    let rows: usize = cases
        .iter()
        .map(|(_, r)| r["results"].as_array().unwrap().len())
        .sum();
    assert_eq!(rows, 74, "the rows of the probe");
    // A typo or a renamed row in the two lists must fail, not pass silently.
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
    for (case, names) in STEP_3B {
        for row in *names {
            assert!(
                exists(case, row),
                "STEP_3B names no probe row: {case}: {row}"
            );
        }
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
        let started = Instant::now();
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
        assert!(started.elapsed() < Duration::from_secs(60));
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

#[test]
fn hostile_times() {
    on_page_thread(|| {
        let mut page = load(&page_with(
            "const all = []; const times = [0, 1e-300, 1e300, 1.7e308, Infinity, 5];\
             for (const duration of times) for (const iterations of times)\
             for (const delay of [0, -1.7e308, 1.7e308]) for (const rate of [1, -1e300, 1e-300]) {\
               try { const x = a.animate({opacity: [0, 1]}, {duration, iterations, delay,\
                 endDelay: -delay, iterationStart: 1e300, fill: 'both', direction: 'alternate'});\
                 all.push(x); x.playbackRate = rate; x.currentTime = 1.7e308;\
                 x.currentTime = -1.7e308; x.startTime = -1.7e308; x.startTime = 1.7e308;\
                 x.play(); getComputedStyle(a).opacity; x.effect.getComputedTiming();\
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
             frame.remove(); y.pause(); y.currentTime = 5; x.cancel();\
             const kept = inner.createElement('p').animate({opacity: 0}, 5); kept.finish();\
             inner.body.append(document.createElement('i'));",
        ));
        run(&mut page, 1000);
        // Departure: Chromium keeps the animation of an element that a script
        // moves to another document; swb's effects have no target there.
        assert_eq!(
            value(&mut page, "log"),
            r#"["0.5","1",0,"running",true,"0.25",false,true]"#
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
        let started = Instant::now();
        let mut page = load(&page_with(
            "const frames = Array.from({length: 100000}, (_, i) => ({opacity: i / 1e5}));\
             const x = a.animate(frames, 1000); x.pause(); x.currentTime = 500;\
             const values = {}; for (let i = 0; i < 20000; i++) values['--p' + i] = ['1', '2'];\
             const y = a.animate(values, 1000); y.pause(); y.currentTime = 999;\
             const log = [x.effect.getKeyframes().length, getComputedStyle(a).opacity,\
               getComputedStyle(a).getPropertyValue('--p19999')]",
        ));
        assert_eq!(value(&mut page, "log"), r#"[100000,"0.499995","2"]"#);
        assert!(started.elapsed() < Duration::from_secs(60));
    });
}
