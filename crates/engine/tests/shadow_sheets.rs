//! Changes of the style sheets of shadow trees keep the rules of the document
//! and of the other trees, and so do changes of the slots and of custom
//! elements (ADR 0197). A script makes random changes: trees that come, go and
//! move, `<style>` elements and their text, rules, media and disabled flags
//! through the CSSOM, constructed sheets that trees and the document adopt,
//! slots and the nodes in them, by name and by hand, elements that become
//! defined, their custom states and validity, the focus. After some changes
//! the styles are computed, and with the check mode on (debug builds) the
//! targeted restyle must equal a full one with a new stylist.

#![cfg(debug_assertions)]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, Page, PageClock, Size, Url};

mod common;
use common::{CASE_PAGE, OnePage, answer, new_page, on_page_thread};

const HTML: &str = "<!DOCTYPE html><style>
  @property --size { syntax: '<length>'; inherits: true; initial-value: 1px } .b { --size: 2em }
  .a { color: rgb(1, 0, 0) } .b .a { color: rgb(2, 0, 0) } x-h::part(p) { left: 1px }
  x-h.b { font-size: 20px } :defined + .a { right: 2px } y-0:defined, y-1:defined { color: rgb(3, 0, 0) }
  x-h:has(y-0:state(on)) { right: 3px } :not(:defined) { left: 3px } :invalid { left: 4px } div:has(:invalid) { left: 5px }
  :focus-within { outline-width: 7px } li { display: list-item }
  </style><style id=light></style>
  <div id=one></div><div id=two class=b></div><div id=three><p class=a></p></div>";

/// The random changes: `step()` makes one, reads a style after most of them,
/// and returns what it did.
const SCRIPT: &str = "
  let state = SEED;
  const random = n => { state = Math.imul(state ^ state >>> 15, 0x2c1b3c6d) + 0x9e3779b9 | 0;
    return ((state ^ state >>> 13) >>> 0) % n; };
  const pick = list => list[random(list.length)];
  const texts = ['', '.a { top: 1px }', ':host { color: rgb(0, 1, 0) }', ':host(.b) { color: rgb(0, 2, 0) }',
    '::slotted(.a) { color: rgb(0, 3, 0) }', '.a { color: rgb(0, 4, 0) } :host .b { top: 4px }',
    'p:last-child { color: rgb(0, 5, 0) } .b + .a { top: 5px }', 'x-h::part(p) { color: rgb(0, 6, 0) }',
    '@media (min-width: 1px) { .a { left: 7px } } @media print { .a { left: 8px } }',
    '@layer x { .a { left: 9px } } .a::before { content: \"b\" }', ':has(.b) { right: 1px }',
    'slot { color: rgb(0, 8, 0) } div:focus-within { left: 11px } ::slotted(:focus) { top: 11px }',
    '::slotted(:defined) { left: 12px } :host(:state(on)) { top: 12px } ::slotted(*)::after { content: counter(list-item) }',
    '::slotted(:is(.a, .b)) { left: 13px } :host:has(.b) { top: 13px } :host(:is(.a, .b)) .a { left: 14px }',
    ':host-context(.b) .a { left: 15px } :host-context(:is(#two, .a)) p { top: 15px } :is(.a, slot):not(.b) { right: 15px }',
    '@scope (:host) to (.b) { p { left: 16px } :scope { top: 16px } }', '@scope { .a { left: 17px } > p { top: 17px } }',
    '@scope (.b) { .a { left: 18px } ::slotted(.a) { top: 18px } @scope to (p:last-child) { * { right: 18px } } }',
    '@scope (:host(.b)) to (:has(.b)) { .a { color: rgb(0, 9, 0) } } :host { @scope (p) { :scope { left: 19px } } }'];
  const inner = () => pick(['<p class=a>x</p>', '<p class=b>x</p><p class=a part=p>y</p>',
    '<slot></slot><p part=p>z</p>', '<x-h class=a><p class=a>s</p></x-h><slot></slot>',
    '<div class=b><slot name=s><p class=a>fallback</p></slot></div><div><slot><y-0>f</y-0></slot></div>',
    '<x-h><slot name=s slot=s></slot><slot></slot></x-h><slot name=t><li>g</li></slot>']);
  const sheets = texts.slice(1, 6).map(t => { const s = new CSSStyleSheet(); s.replaceSync(t); return s; });
  const all = root => { const found = [];
    for (const e of root.querySelectorAll('*')) {
      found.push(e); if (e.shadowRoot) found.push(...all(e.shadowRoot)); }
    return found; };
  const elements = () => all(document.body);
  const roots = () => elements().filter(e => e.shadowRoot).map(e => e.shadowRoot);
  const styles = () => roots().flatMap(r => [...r.querySelectorAll('style')]);
  const holders = () => elements().filter(e => ['DIV', 'X-H'].includes(e.tagName));
  const attach = host => { const root = host.attachShadow({ mode: 'open', slotAssignment: pick(['named', 'named', 'manual']) });
    root.innerHTML = '<style>' + pick(texts) + '</style>' + inner() + (random(3) ? '' : '<style>' + pick(texts) + '</style>'); };
  let away = null;
  const changes = {
    host() { if (roots().length > 25) return; const host = document.createElement('x-h');
      host.className = pick(['a', 'b', '']);
      host.innerHTML = pick(['', '<p class=a>l</p>', '<p slot=s tabindex=0>l</p>t<y-1></y-1><li slot=t>i</li>']);
      if (random(2)) attach(host); pick(holders()).append(host); if (!host.shadowRoot) attach(host); },
    inner() { const host = pick(elements().filter(e => e.tagName == 'X-H' && !e.shadowRoot)); if (host) attach(host); },
    remove() { const root = pick(roots()); if (root) { away = root.host; away.remove(); } },
    back() { if (away) { pick(holders().filter(e => !away.contains(e))).append(away); away = null; } },
    move() { const a = pick(roots()); const b = pick(roots()); if (a && !b.host.isConnected) return;
      if (a && a.host != b.host && !all(a.host).includes(b.host) && !all(a).includes(b.host)) b.append(a.host); },
    text() { const s = pick(styles()); if (s) s.textContent = pick(texts); },
    styleElement() { const r = pick(roots()); if (!r) return; const s = pick([...r.querySelectorAll('style')]);
      if (s && random(2)) s.remove(); else { const n = document.createElement('style'); n.textContent = pick(texts);
        r.insertBefore(n, pick([null, ...r.children])); } },
    media() { const s = pick(styles()); if (s) s.media = pick(['', 'print', '(min-width: 5px)']); },
    disabled() { const s = pick(styles()); if (s) s.sheet.disabled = !s.sheet.disabled; },
    insertRule() { const s = pick([...styles().map(s => s.sheet), ...sheets]); if (s) s.insertRule(pick([...texts.slice(1, 8), ...texts.slice(-4)]).split('} ')[0], 0); },
    deleteRule() { const s = pick([...styles().map(s => s.sheet), ...sheets]); if (s && s.cssRules.length) s.deleteRule(0); },
    rule() { const s = pick([...styles().map(s => s.sheet), ...sheets]); const r = s && s.cssRules[0];
      if (r && r.style) { if (random(2)) r.style.bottom = random(9) + 'px'; else r.selectorText = pick(['.a', '.b', 'p']); } },
    adopt() { const r = pick(roots()); if (r) r.adoptedStyleSheets = sheets.filter(() => !random(3)); },
    pushSheet() { const r = pick(roots()); if (r) r.adoptedStyleSheets.push(pick(sheets)); },
    replace() { pick(sheets).replaceSync(pick(texts)); },
    disableSheet() { const s = pick(sheets); s.disabled = !s.disabled; },
    adoptInDocument() { if (!random(3)) document.adoptedStyleSheets = random(2) ? [] : [pick(sheets)]; },
    light() { if (!random(3)) document.getElementById('light').textContent = pick(texts); },
    className() { const e = pick(elements()); e.className = pick(['a', 'b', 'a b', '']); },
    content() { const e = pick(elements().filter(e => e.tagName == 'P')); if (e) random(2) ? e.remove() : e.after(e.cloneNode(true)); },
    slotName() { const e = pick(elements().filter(e => e.tagName == 'SLOT')); if (e) e.name = pick(['', 's', 't']); },
    slotOf() { const e = pick(elements().filter(e => e.parentNode.shadowRoot)); if (e) e.slot = pick(['', 's', 't', 'u']); },
    slotElement() { const e = pick(elements().filter(e => e.tagName == 'SLOT')); if (!e) return;
      if (random(2)) e.remove(); else pick(holders()).append(e); },
    assign() { const e = pick(elements().filter(e => e.tagName == 'SLOT')); const host = e && e.getRootNode().host;
      if (host) e.assign(...[...host.childNodes].filter(() => random(2)).sort(() => random(3) - 1)); },
    lightChild() { const r = pick(roots()); if (!r) return; const n = pick([document.createElement('p'),
        document.createElement('y-' + random(4)), document.createElement('li'), document.createTextNode('t')]);
      if (n.tagName) { n.slot = pick(['', '', 's', 't']); n.className = pick(['a', 'b']); }
      r.host.insertBefore(n, pick([null, ...r.host.childNodes])); },
    lightGone() { const r = pick(roots()); const n = r && pick([null, ...r.host.childNodes]); if (n) n.remove(); },
    define() { const name = 'y-' + random(4); if (random(4) || customElements.get(name)) return;
      customElements.define(name, class extends HTMLElement { static formAssociated = name == 'y-1' || name == 'y-2';
        constructor() { super(); this.inside = this.attachInternals(); } }); },
    customState() { const e = pick(elements().filter(e => e.inside)); if (!e) return;
      if (e.inside.states.has('on')) e.inside.states.delete('on'); else e.inside.states.add('on'); },
    validity() { const e = pick(elements().filter(e => e.inside && e.constructor.formAssociated)); if (!e) return;
      if (random(2)) e.inside.setValidity({ customError: true }, 'x'); else e.inside.setValidity({}); },
    focus() { const e = pick(elements()); if (random(2)) e.tabIndex = 0; e.focus(); },
  };
  const names = Object.keys(changes);
  let made = 0;
  const step = () => { const name = pick(names); changes[name](); made++;
    if (!random(3)) return name;
    const e = pick(elements());
    return getComputedStyle(e).color + getComputedStyle(e, '::before').content + ' after ' + name; };
";

fn page(seed: u32) -> Page {
    swb_engine::set_restyle_check(true);
    let mut page = new_page(Arc::new(OnePage::new(HTML)), 1, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(10)));
    page.update_layout();
    let script = SCRIPT.replace("SEED", &seed.to_string());
    let script = format!("(0, eval)({script:?} + ';globalThis.step = step'); 'ok'");
    assert_eq!(answer(&mut page, &script), "ok");
    page
}

/// The number in the environment variable `name`: more seeds for a long run.
fn number(name: &str, default: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

/// The document's own sheets change in some steps, so not every restyle is a
/// targeted one; most are.
#[test]
fn random_changes_equal_a_new_stylist() {
    on_page_thread(|| {
        let seeds = number("SHADOW_SEEDS", 6);
        let checks = swb_engine::restyle_checks();
        let mut steps = 0;
        for seed in number("SHADOW_START", 1)..=seeds {
            let mut page = page(seed);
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
        }
        let checks = swb_engine::restyle_checks() - checks;
        assert!(checks > steps / 8, "{checks} checks in {steps} steps");
    });
}

/// A new sheet in one tree restyles that tree only, and builds nothing of the
/// others: the counters of a page with many trees.
#[test]
fn a_new_tree_restyles_only_itself() {
    on_page_thread(|| {
        let mut page = page(1);
        let script = "for (let i = 0; i < 200; i++) { const h = document.createElement('x-h');
            one.append(h); h.attachShadow({ mode: 'open' }).innerHTML =
              '<style>.c' + (i % 20) + ' { top: 1px }</style>' + '<p class=a>x</p>'.repeat(10); }
            getComputedStyle(one).color";
        answer(&mut page, script);
        page.update_layout();
        let before = page.flush_counters();
        let script = "{ const h = document.createElement('x-h'); two.append(h);
            h.attachShadow({ mode: 'open' }).innerHTML = '<style>p { color: rgb(9, 9, 9) }</style><p>x</p>';
            getComputedStyle(h.shadowRoot.querySelector('p')).color }";
        assert_eq!(answer(&mut page, script), "rgb(9, 9, 9)");
        page.update_layout();
        // A constructed sheet that nothing adopted concerns no style.
        answer(
            &mut page,
            "globalThis.sheet = new CSSStyleSheet(); sheet.replaceSync('p { top: 3px }'); getComputedStyle(two).top",
        );
        let after = page.flush_counters();
        let paths = after.dom_restyles.since(&before.dom_restyles);
        assert_eq!(after.style_runs - before.style_runs, 1);
        assert_eq!((paths.targeted, paths.other_states), (1, 0), "{paths:?}");
        assert!(paths.restyled_elements <= 4, "{paths:?}");
        // Adopted in one tree: that tree only.
        let script = "two.lastChild.shadowRoot.adoptedStyleSheets = [sheet];
            getComputedStyle(two.lastChild.shadowRoot.querySelector('p')).top";
        assert_eq!(answer(&mut page, script), "3px");
        page.update_layout();
        let last = page.flush_counters();
        let paths = last.dom_restyles.since(&after.dom_restyles);
        assert_eq!((paths.targeted, paths.other_states), (1, 0), "{paths:?}");
        assert!(paths.restyled_elements <= 4, "{paths:?}");
    });
}

/// Cases that the random changes found: each of `scripts` runs after the
/// styles were computed, and the check mode compares.
#[test]
fn changes_of_the_flat_tree() {
    let nested = "const outer = one.attachShadow({ mode: 'open' });
        outer.innerHTML = '<style>div:focus-within { left: 1px } .b + .a { left: 2px } :host { color: rgb(1, 1, 1) }</style>' +
          '<div class=c><p class=b></p><i></i><p class=a></p><x-h><slot></slot></x-h></div><p class=b></p><i></i><p class=a></p>';
        const inner = outer.querySelector('x-h'); const slot = outer.querySelector('slot');
        const light = document.createElement('p'); light.tabIndex = 0; light.append(document.createElement('b'));
        one.append(light); globalThis.made = { outer, inner, slot, light }; 1";
    let cases: &[&[&str]] = &[
        // The slot loses its place: so do the nodes in it, and the focus is
        // in no `div` any more.
        &[
            "made.light.focus()",
            "made.inner.attachShadow({ mode: 'open' }).innerHTML = '<i></i>'",
        ],
        &[
            "made.light.focus()",
            "made.inner.attachShadow({ mode: 'open' }).innerHTML = '<div><slot></slot></div>'",
            "made.inner.shadowRoot.querySelector('slot').name = 'x'",
            "made.slot.slot = 'x'",
            "made.slot.remove()",
        ],
        // The focused element leaves a shadow root.
        &[
            "made.outer.append(made.light)",
            "made.light.focus()",
            "made.light.remove()",
        ],
        // A child leaves a shadow root: those beside it are adjacent now.
        &["made.outer.lastChild.previousSibling.remove()"],
        &["made.outer.querySelector('i').remove()"],
        // Fallback content comes and goes.
        &[
            "made.slot.innerHTML = '<p class=a><b></b></p>'",
            "made.light.remove()",
            "one.append(made.light)",
            "made.light.slot = 'y'",
            "one.prepend('text')",
        ],
        // The host's children are in no slot, and get one by hand.
        &[
            "globalThis.root = two.attachShadow({ mode: 'open', slotAssignment: 'manual' })",
            "root.innerHTML = '<ol><slot></slot></ol>'",
            "root.querySelector('slot').assign(two.children[1], two.children[0])",
            "root.querySelector('slot').assign(two.children[0], two.children[1])",
            "root.querySelector('slot').assign()",
        ],
    ];
    on_page_thread(move || {
        for case in cases {
            let mut page = page(1);
            answer(
                &mut page,
                "two.innerHTML = '<li class=a>1</li><li>2</li>'; 1",
            );
            answer(&mut page, nested);
            page.update_layout();
            for script in *case {
                let checks = swb_engine::restyle_checks();
                answer(&mut page, &format!("{script}; 1"));
                page.update_layout();
                assert!(
                    swb_engine::restyle_checks() > checks,
                    "{script}: no targeted restyle"
                );
            }
        }
    });
}

/// Custom elements that become defined, their custom states and validity
/// restyle what the selectors reach, not the document.
#[test]
fn custom_elements_restyle_themselves() {
    on_page_thread(|| {
        let mut page = page(1);
        answer(
            &mut page,
            "one.innerHTML = '<p>x</p>'.repeat(300); two.innerHTML = '<y-0></y-0><i class=a></i><y-0></y-0>'; 1",
        );
        page.update_layout();
        let scripts = [
            "customElements.define('y-0', class extends HTMLElement { static formAssociated = true;
               constructor() { super(); this.inside = this.attachInternals(); } })",
            "document.querySelector('y-0').inside.states.add('on')",
            "document.querySelector('y-0').inside.setValidity({ customError: true }, 'x')",
        ];
        for script in scripts {
            let before = page.flush_counters();
            answer(&mut page, &format!("{script}; 1"));
            page.update_layout();
            let after = page.flush_counters();
            let paths = after.dom_restyles.since(&before.dom_restyles);
            assert_eq!(paths.targeted, 1, "{script}: {paths:?}");
            assert!(paths.restyled_elements <= 8, "{script}: {paths:?}");
        }
    });
}
