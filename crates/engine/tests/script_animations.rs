//! Animations of scripts in the page (Web Animations, ADR 0044 section 24):
//! the cases of `script_animations/*.js` give the values that Chrome 159
//! gave (`script_animations/chrome159.json`; the cases ran there in
//! `script_animations/page.html`, two equal runs), the rendering updates that
//! the animations need, and hostile pages. The pages run in virtual time and
//! on a thread with a 16 MiB stack.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{ClockMode, Page, PageClock, Size, Url};
use swb_net::Fetcher;

mod common;
use common::{TestSite, answer, finish_loading, new_page, on_page_thread, value};

const URL: &str = "https://site.test/page.html";

/// A page in virtual time that shows `html`.
fn load(html: &str) -> Page {
    let mut site = TestSite::default();
    site.pages.insert(URL.to_owned(), html.to_owned());
    let mut page = new_page(
        Arc::new(site) as Arc<dyn Fetcher>,
        2,
        Size::new(800.0, 600.0),
    );
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(URL).unwrap());
    finish_loading(&mut page, Duration::from_secs(60));
    page
}

/// Runs the page for `ms` milliseconds of its time.
fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(60));
}

/// Runs the cases `source` of the file `name` and compares them with the
/// values of Chrome.
fn check_cases(name: &'static str, source: &'static str) {
    on_page_thread(move || {
        let html = include_str!("script_animations/page.html").replace("/*CASES*/", source);
        let mut page = load(&html);
        run(&mut page, 30_000);
        let expected: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(include_str!("script_animations/chrome159.json")).unwrap();
        let results = answer(&mut page, "results");
        assert_eq!(results["done"], true, "{name}: not all cases ran");
        let mut wrong = Vec::new();
        let mut count = 0;
        for (case, value) in results.as_object().unwrap() {
            if case == "done" {
                continue;
            }
            count += 1;
            let chrome = expected.get(&format!("{name}: {case}"));
            if chrome != Some(value) {
                wrong.push(format!("{case}\n  swb    {value}\n  Chrome {chrome:?}"));
            }
        }
        let known = expected.keys().filter(|k| k.starts_with(name)).count();
        assert_eq!(count, known, "{name}: the number of cases");
        assert!(wrong.is_empty(), "{name}:\n{}", wrong.join("\n"));
    });
}

#[test]
fn errors_as_in_chrome() {
    check_cases("errors", include_str!("script_animations/errors.js"));
}

#[test]
fn keyframes_as_in_chrome() {
    check_cases("keyframes", include_str!("script_animations/keyframes.js"));
}

#[test]
fn playback_as_in_chrome() {
    check_cases("playback", include_str!("script_animations/playback.js"));
}

#[test]
fn effect_stacks_as_in_chrome() {
    check_cases("stack", include_str!("script_animations/stack.js"));
}

#[test]
fn transitions_under_effects_as_in_chrome() {
    check_cases(
        "transitions",
        include_str!("script_animations/transitions.js"),
    );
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
        // Departure: Chrome keeps the animation of an element that a script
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
