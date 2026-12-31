//! Changes of the document's sheets keep the rules of the others (ADR 0198). A
//! script makes random changes: `<style>` elements that come, go and move,
//! their text and media, rules through the CSSOM, constructed sheets that the
//! document adopts, the classes and the elements that the rules match. With
//! the check mode on (debug builds), the targeted restyle must equal a full one
//! with a new stylist.

#![cfg(debug_assertions)]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, Page, PageClock, Size, Url};

mod common;
use common::{CASE_PAGE, OnePage, answer, new_page, on_page_thread};

const HTML: &str = "<!DOCTYPE html><style>
  .a { color: rgb(1, 0, 0) } .b .a { color: rgb(2, 0, 0) } #box { container-type: inline-size }
  div { transition: top 1s } </style><link rel=icon href=data:,>
  <div id=box><div id=one></div><div id=two class=b></div><div id=three><p class=a>x</p></div></div>
  <svg width=9 height=9><g id=g class=a><rect width=5 height=5 /></g><use href=#g class=b /></svg>";

/// The random changes: `step()` makes one, reads a style after most of them,
/// and returns what it did.
const SCRIPT: &str = "
  let state = SEED;
  const random = n => { state = Math.imul(state ^ state >>> 15, 0x2c1b3c6d) + 0x9e3779b9 | 0;
    return ((state ^ state >>> 13) >>> 0) % n; };
  const pick = list => list[random(list.length)];
  const compound = () => pick(['.a', '.b', 'p', 'div', '#two', '.c', '*', 'rect', ':first-child', ':has(> .a)', ':not(.b)']);
  const selector = () => compound() + pick(['', '', ' ' + compound(), ' > ' + compound(), ' + ' + compound(), '::before']);
  const declaration = () => pick(['color: rgb(' + random(9) + ', 1, 0)', 'left: ' + random(9) + 'px', 'top: ' + random(9) + 'px !important',
    'content: \"x\"', 'display: ' + pick(['none', 'block', 'contents']), 'font-size: ' + (10 + random(9)) + 'px', '--v: ' + random(3) + 'em',
    'right: var(--v)', 'animation: ' + pick(['k', 'j']) + ' 9s', 'width: 10cqw', 'background: url(i' + random(3) + ')']);
  const simple = () => selector() + ' { ' + declaration() + '; ' + declaration() + ' }';
  const scope = inner => '@scope' + pick(['', ' (' + selector() + ')', ' (.b)', ' (div, #two)']) + pick(['', ' to (' + selector() + ')', ' to (> .a)', ' to (:scope .c)']) +
    ' { ' + inner + ' }';
  const rule = () => { switch (random(19)) {
    case 0: return '@media ' + pick(['(min-width: 1px)', 'print', '(max-width: 9999px)']) + ' { ' + simple() + ' }';
    case 1: return '@layer ' + pick(['l', 'm', 'l.n']) + ' { ' + simple() + ' }';
    case 2: return '@layer ' + pick(['m, l', 'l', 'l.n, l.o']) + ';';
    case 3: return '@container (min-width: ' + pick([1, 200, 9000]) + 'px) { ' + simple() + ' }';
    case 4: return '@keyframes ' + pick(['k', 'j']) + ' { from { left: ' + random(9) + 'px } to { left: ' + random(9) + 'px } }';
    case 5: return random(3) ? simple() : '@property --v { syntax: \"<length>\"; inherits: ' + pick(['true', 'false']) + '; initial-value: 1px }';
    case 6: return '@font-face { font-family: f' + random(3) + '; src: local(none) }';
    case 7: return compound() + ' { ' + declaration() + '; & ' + compound() + ' { ' + declaration() + ' } }';
    case 8: return scope(pick(['', '> ', ':scope ', '& ']) + simple());
    case 9: return scope(declaration() + '; ' + scope(simple()));
    case 10: return compound() + ' { ' + scope(simple()) + ' }';
    default: return simple(); } };
  const text = () => Array.from({ length: random(5) }, rule).join('\\n');
  const adopted = [0, 1, 2].map(() => { const s = new CSSStyleSheet(); s.replaceSync(text()); return s; });
  const elements = () => [...box.querySelectorAll('*'), g];
  const styles = () => [...document.querySelectorAll('style')];
  const places = () => [...document.head.children, ...elements().slice(0, 9)];
  const sheet = () => pick([...styles().map(s => s.sheet), ...adopted]);
  const changes = {
    add() { if (styles().length > 12) return; const s = document.createElement('style'); s.textContent = text(); pick(places()).before(s); },
    append() { if (styles().length > 12) return; const s = document.createElement('style'); s.textContent = text(); document.head.append(s); },
    remove() { const s = pick(styles()); if (s) s.remove(); },
    move() { const s = pick(styles()); if (s) pick(places()).after(s); },
    text() { const s = pick(styles()); if (s) s.textContent = random(2) ? text() : s.textContent + rule(); },
    media() { const s = pick(styles()); if (s) s.media = pick(['', 'print', '(min-width: 5px)']); },
    disabled() { const s = sheet(); s.disabled = !s.disabled; },
    insertRule() { const s = sheet(); for (let i = random(3); i >= 0; i--) try { s.insertRule(rule(), random(s.cssRules.length + 1)); } catch {} },
    deleteRule() { const s = sheet(); if (s.cssRules.length) s.deleteRule(random(s.cssRules.length)); },
    change() { const r = pick([null, ...sheet().cssRules]); if (!r) return;
      if (r.style) { if (random(2)) r.style.cssText = declaration(); else r.selectorText = selector(); }
      else if (r.insertRule) { if (r.cssRules.length && random(2)) r.deleteRule(0); else r.insertRule(simple(), 0); }
      else if (r.appendRule) r.appendRule('50% { left: ' + random(99) + 'px }'); },
    adopt() { document.adoptedStyleSheets = adopted.filter(() => random(2)).sort(() => random(3) - 1); },
    replace() { pick(adopted).replaceSync(text()); },
    base() { if (random(4)) return; let b = document.querySelector('base');
      if (b) b.remove(); else { b = document.createElement('base'); b.href = 'https://example.org/' + random(3) + '/'; document.head.append(b); } },
    className() { pick(elements()).setAttribute('class', pick(['a', 'b', 'a b', 'c', ''])); },
    className2() { changes.className(); changes.className(); },
    content() { const e = pick(elements().filter(e => e.tagName == 'P')); if (e && random(2)) e.remove();
      else { const p = document.createElement('p'); p.className = pick(['a', 'b']); pick([one, two, three]).append(p); } },
  };
  const names = Object.keys(changes);
  const step = () => { const name = pick(names); changes[name]();
    if (!random(3)) return name;
    const e = pick(elements());
    return getComputedStyle(e).color + getComputedStyle(e, '::before').content + ' after ' + name; };
";

fn load(html: &'static str) -> Page {
    swb_engine::set_restyle_check(true);
    let mut page = new_page(Arc::new(OnePage::new(html)), 1, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(10)));
    page.update_layout();
    page
}

/// The number in the environment variable `name`: more seeds for a long run.
fn number(name: &str, default: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

#[test]
fn random_changes_equal_a_new_stylist() {
    on_page_thread(|| {
        let checks = swb_engine::restyle_checks();
        let (mut steps, mut updates) = (0, 0);
        for seed in number("SHEET_START", 1)..=number("SHEET_SEEDS", 8) {
            let mut page = load(HTML);
            let script = SCRIPT.replace("SEED", &seed.to_string());
            let script = format!("(0, eval)({script:?} + ';globalThis.step = step'); 'ok'");
            assert_eq!(answer(&mut page, &script), "ok");
            for i in 0..120 {
                let said = answer(&mut page, "String(step())").to_string();
                assert!(!said.contains("Error"), "seed {seed}, step {i}: {said}");
                steps += 1;
                // Shown if the page's thread panics.
                eprintln!("seed {seed}, step {i}: {said}");
                if said.contains("after") || i % 10 == 9 {
                    page.update_layout();
                }
            }
            updates += page.flush_counters().sheet_updates;
        }
        let checks = swb_engine::restyle_checks() - checks;
        assert!(checks > steps / 8, "{checks} checks in {steps} steps");
        assert!(
            u64::from(updates) > steps / 4,
            "{updates} updates in {steps} steps"
        );
    });
}

/// What `script` costs on `page`: it takes the changes of the sheets without a
/// new stylist, and restyles at most `most` elements.
fn restyles(page: &mut Page, script: &str, most: u64) {
    let before = page.flush_counters();
    answer(page, &format!("{script}; 1"));
    page.update_layout();
    let after = page.flush_counters();
    let paths = after.dom_restyles.since(&before.dom_restyles);
    assert_eq!(
        after.sheet_updates - before.sheet_updates,
        1,
        "{script}: updates"
    );
    assert_eq!(
        paths.targeted + paths.nothing,
        1,
        "{script}: a targeted restyle: {paths:?}"
    );
    assert_eq!(after.style_runs - before.style_runs, 1, "{script}: runs");
    assert!(paths.restyled_elements <= most, "{script}: {paths:?}");
}

/// Sheets and rules that come, change and go restyle what they match.
#[test]
fn a_sheet_restyles_what_it_matches() {
    on_page_thread(|| {
        let mut page = load(HTML);
        answer(
            &mut page,
            "one.innerHTML = '<p>x</p>'.repeat(300) + '<i class=i>i</i><i class=j>j</i>'; globalThis.top = e => getComputedStyle(e).top; 1",
        );
        page.update_layout();
        let made = "globalThis.s = document.createElement('style'); s.textContent = \
                    '.i { top: 1px } .none { top: 2px } @media print { p { top: 3px } }'; document.head.append(s)";
        // (With the `style` element.)
        restyles(&mut page, made, 2);
        // Before the others in the document, and between rules.
        restyles(&mut page, "document.head.prepend(s)", 2);
        restyles(&mut page, "s.sheet.insertRule('.j { top: 4px }', 1)", 1);
        restyles(&mut page, "s.sheet.cssRules[0].style.top = '5px'", 1);
        restyles(&mut page, "s.sheet.deleteRule(0)", 1);
        restyles(
            &mut page,
            "s.sheet.insertRule('@font-face { font-family: x; src: local(y) }')",
            0,
        );
        restyles(
            &mut page,
            "s.sheet.insertRule('.j { animation: k 9s linear }')",
            1,
        );
        // The element that names the keyframes.
        restyles(
            &mut page,
            "s.sheet.insertRule('@keyframes k { from { left: 6px } to { left: 6px } }')",
            1,
        );
        assert_eq!(
            answer(
                &mut page,
                "getComputedStyle(document.querySelector('.j')).left"
            ),
            "6px"
        );
        restyles(
            &mut page,
            "s.sheet.insertRule('@keyframes other { from { left: 7px } }')",
            1,
        );
        // (The running animation restyles its element in each frame.)
        restyles(&mut page, "s.sheet.deleteRule(2)", 1);
        restyles(&mut page, "s.disabled = false; s.sheet.disabled = true", 1);
        restyles(&mut page, "s.sheet.disabled = false", 1);
        restyles(&mut page, "s.remove()", 2);
        let adopted = "globalThis.a = new CSSStyleSheet(); a.replaceSync('.i { left: 8px }'); document.adoptedStyleSheets = [a]";
        restyles(&mut page, adopted, 1);
        restyles(&mut page, "a.replaceSync('.j { left: 8px }')", 2);
        restyles(&mut page, "document.adoptedStyleSheets = []", 1);
    });
}

/// What can reach any element restyles the document: the order of the cascade
/// layers, registered properties, the base URL.
#[test]
fn some_rules_restyle_the_document() {
    on_page_thread(|| {
        let mut page = load(HTML);
        let color = "getComputedStyle(three.firstChild).color";
        let layers = "globalThis.s = document.createElement('style'); s.textContent = \
            '@layer l { p.a.a { color: rgb(0, 0, 1) } } @layer m { p.a.a { color: rgb(0, 0, 2) } } #three .a { color: revert-layer }'; \
            document.head.append(s)";
        answer(&mut page, &format!("{layers}; 1"));
        assert_eq!(answer(&mut page, color), "rgb(0, 0, 2)");
        page.update_layout();
        for (script, expected) in [
            ("s.sheet.insertRule('@layer m, l;', 0)", "rgb(0, 0, 1)"),
            (
                "s.sheet.insertRule(\"@property --c { syntax: '<color>'; inherits: true; initial-value: rgb(0, 0, 3) }\", 0); \
              s.sheet.insertRule('#three .a.a { color: var(--c) }', s.sheet.cssRules.length)",
                "rgb(0, 0, 3)",
            ),
        ] {
            let before = page.flush_counters();
            answer(&mut page, &format!("{script}; 1"));
            page.update_layout();
            let after = page.flush_counters();
            assert_eq!(answer(&mut page, color), expected);
            let paths = after.dom_restyles.since(&before.dom_restyles);
            assert_eq!(paths.rules, 1, "{script}: {paths:?}");
        }
        answer(
            &mut page,
            "s.sheet.insertRule('.a { background-image: url(x.png) }'); 1",
        );
        page.update_layout();
        let image = "getComputedStyle(three.firstChild).backgroundImage";
        let moved = "{ const b = document.createElement('base'); b.href = 'https://example.org/dir/'; document.head.append(b); } 1";
        answer(&mut page, moved);
        assert_eq!(
            answer(&mut page, image),
            "url(\"https://example.org/dir/x.png\")"
        );
    });
}

/// A container that no element reads any more gets another size: what was read of it is out of
/// date, also for elements that read it later.
#[test]
fn a_container_whose_readers_went_and_come_back() {
    on_page_thread(|| {
        let mut page = load(
            "<!DOCTYPE html><style>#box { container-type: inline-size; width: 400px; height: 100px }
             p { color: rgb(1, 0, 0) } @container (min-width: 300px) { p { color: rgb(0, 128, 0) } }
             </style><div id=box><p>x</p></div>",
        );
        let color = "{ const p = box.querySelector('p'); p ? getComputedStyle(p).color : '' }";
        for (step, expected) in [
            ("1", "rgb(0, 128, 0)"),
            ("box.querySelector('p').remove(); 1", ""),
            ("box.style.width = '200px'; 1", ""),
            ("box.append(document.createElement('p')); 1", "rgb(1, 0, 0)"),
            ("box.style.width = '400px'; 1", "rgb(0, 128, 0)"),
            ("box.style.width = '200px'; 1", "rgb(1, 0, 0)"),
        ] {
            answer(&mut page, step);
            page.update_layout();
            assert_eq!(answer(&mut page, color), expected, "{step}");
        }
    });
}

/// A running transition goes on when no rule gives its element a transition any
/// more, also if other elements have the same rules (measured in Chrome 159).
#[test]
fn a_transition_outlives_its_rule() {
    on_page_thread(|| {
        let mut page = load(
            "<!DOCTYPE html><style>div { position: relative; top: 0 } .x { top: 100px }</style>
             <style id=t>div { transition: top 1s linear }</style>
             <div class=x>1</div><div id=a>2</div><div class=x>3</div><div class=x>4</div>",
        );
        let tops = "[...document.querySelectorAll('div')].map(e => parseInt(getComputedStyle(e).top)).join()";
        assert_eq!(answer(&mut page, tops), "100,0,100,100");
        let start =
            "a.className = 'x'; getComputedStyle(a).top; a.getAnimations()[0].currentTime = 400; 1";
        answer(&mut page, start);
        page.update_layout();
        assert_eq!(answer(&mut page, tops), "100,40,100,100");
        answer(&mut page, "document.getElementById('t').remove(); 1");
        assert_eq!(answer(&mut page, tops), "100,40,100,100");
        page.update_layout();
        assert_eq!(answer(&mut page, tops), "100,40,100,100");
        // `transition: none` ends it.
        let none = "{ const s = document.createElement('style'); s.textContent = 'div { transition: none }'; document.head.append(s); } 1";
        answer(&mut page, none);
        assert_eq!(answer(&mut page, tops), "100,100,100,100");
    });
}
