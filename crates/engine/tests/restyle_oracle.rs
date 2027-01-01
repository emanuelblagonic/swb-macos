//! The engine oracle of the targeted restyle (ADR 0041 section 6): with the
//! check mode on, every restyle after a state change that takes the
//! targeted path is compared with a full restyle (deep equality of all
//! styles, ordinals, `use` instances and the container log), and a
//! difference panics. The sessions play the `--bench` hover grid, presses,
//! Tab and Shift+Tab on the page fixtures, and on the JS fixtures when
//! `fixtures/js` exists (not committed), plus a page whose script moves the
//! focus and reads `getComputedStyle`. The check mode exists only with
//! debug assertions.
//!
//! The file also holds two tests of the restyle after DOM changes (ADR
//! 0042): `script_dom_changes_equal_full_restyles` runs scripts that change
//! the DOM in the same check mode, and `slot_changes_restyle_in_full` has
//! no oracle: it checks that slot changes restyle the document in full.

#![cfg(debug_assertions)]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Key, Modifiers, MouseButton, Page, RestylePaths, Size, Url};

mod common;
use common::{CASE_PAGE, OnePage, SHIFT, new_page, on_page_threads, value};

const VIEW: Size = Size::new(1280.0, 800.0);

fn render(page: &mut Page) {
    common::render_viewport(page);
}

/// The hover grid of `--bench` (8 x 6 points), two rounds, presses at some
/// points, then Tab and Shift+Tab; a render after each input. `ORACLE_GRID=CxR`
/// makes the grid finer.
fn session(page: &mut Page) {
    page.mouse_leave();
    render(page);
    let (columns, rows) = std::env::var("ORACLE_GRID")
        .ok()
        .and_then(|g| {
            let (c, r) = g.split_once('x')?;
            Some((c.parse().ok()?, r.parse().ok()?))
        })
        .unwrap_or((8, 6));
    for round in 0..2 {
        for row in 0..rows {
            for column in 0..columns {
                let x = VIEW.width * (column as f32 + 0.5) / columns as f32;
                let y = VIEW.height * (row as f32 + 0.5) / rows as f32;
                page.mouse_move(x, y);
                render(page);
                if (row * columns + column + round) % 7 == 0 {
                    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
                    render(page);
                    page.mouse_up(x, y, MouseButton::Primary);
                    render(page);
                }
            }
        }
    }
    for i in 0..12 {
        let modifiers = if i % 4 == 3 { SHIFT } else { Modifiers::NONE };
        page.key_down(&Key::Tab, modifiers);
        page.key_up(&Key::Tab, modifiers);
        render(page);
    }
}

/// Loads a fixture and plays the session; the paths of its restyles, or
/// `None` without the fixture.
fn run_fixture(name: &str, javascript: bool) -> Option<(String, RestylePaths)> {
    let mut page = common::load_fixture(name, javascript, VIEW, |_| {})?;
    render(&mut page);
    let before = page.flush_counters().state_restyles;
    session(&mut page);
    let paths = page.flush_counters().state_restyles.since(&before);
    Some((format!("{name} (js {javascript})"), paths))
}

/// Checks that each fixture that loaded took the targeted path. Without
/// any fixture (the JS fixtures are not in the repository, so CI has none)
/// there is nothing to check.
fn check(runs: Vec<Option<(String, RestylePaths)>>) {
    let mut loaded = 0;
    for (name, paths) in runs.into_iter().flatten() {
        eprintln!("{name}: {paths:?}");
        assert!(
            paths.targeted + paths.nothing > 0,
            "{name}: no targeted restyle"
        );
        loaded += 1;
    }
    if loaded == 0 {
        eprintln!("skipped: no fixture");
        return;
    }
    assert!(swb_engine::restyle_checks() > 0);
    eprintln!(
        "paint-only frames compared with a full layout: {}",
        swb_engine::paint_checks()
    );
}

#[test]
fn targeted_restyles_equal_full_restyles_on_page_fixtures() {
    swb_engine::set_restyle_check(true);
    let runs = on_page_threads(
        [
            "ars-technica",
            "bbc",
            "craigslist-posting",
            "github-swb",
            "hacker-news",
            "senko-net",
            "videojs",
            "wikipedia-web-browser",
        ]
        .map(|name| move || run_fixture(name, false)),
    );
    // The page fixtures are in the repository: none may be missing.
    assert!(
        runs.iter().all(Option::is_some),
        "a page fixture is missing"
    );
    check(runs);
    // Hovers that change colors take the paint-only path (ADR 0044
    // section 9); the check mode compared each of them with a full layout.
    assert!(swb_engine::paint_checks() > 0, "no paint-only frame");
}

#[test]
fn targeted_restyles_equal_full_restyles_on_js_fixtures() {
    swb_engine::set_restyle_check(true);
    let runs = on_page_threads(
        [
            "github-swb",
            "ars-technica",
            "wikipedia-web-browser",
            "videojs",
        ]
        .map(|name| move || run_fixture(name, true)),
    );
    check(runs);
}

/// A script that moves the focus in a loop and reads `getComputedStyle`
/// between the moves: the values are those of the current focus, and the
/// flush after the task restyles from the states of the last styles.
#[test]
fn script_focus_and_computed_style() {
    swb_engine::set_restyle_check(true);
    common::on_page_thread(|| {
        let html = "<!doctype html><style>\
            button:focus { color: rgb(255, 0, 0) }\
            .row:focus-within > .label { color: rgb(0, 128, 0) }\
            .row:has(:focus-visible) { outline: 1px solid blue }\
            </style>\
            <div class=row><span class=label>a</span><button id=a>a</button></div>\
            <div class=row><span class=label>b</span><button id=b>b</button></div>";
        let fetcher = Arc::new(OnePage::new(html));
        let mut page = new_page(fetcher, 1, VIEW);
        page.set_javascript(true);
        page.navigate(Url::parse(CASE_PAGE).unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(10)));
        render(&mut page);
        let colors = value(
            &mut page,
            "const out = []; const a = document.getElementById('a'), \
             b = document.getElementById('b'); \
             for (let i = 0; i < 50; i++) { (i % 2 ? a : b).focus(); } \
             out.push(getComputedStyle(a).color, getComputedStyle(b).color); \
             a.focus(); \
             out.push(getComputedStyle(a).color, \
               getComputedStyle(document.querySelector('.label')).color); \
             a.blur(); out.push(getComputedStyle(a).color); JSON.stringify(out)",
        );
        assert_eq!(
            colors,
            "\"[\\\"rgb(255, 0, 0)\\\",\\\"rgb(0, 0, 0)\\\",\\\"rgb(255, 0, 0)\\\",\\\"rgb(0, 128, 0)\\\",\\\"rgb(0, 0, 0)\\\"]\""
        );
        let before = page.flush_counters().state_restyles;
        value(&mut page, "document.getElementById('b').focus(); 1");
        render(&mut page);
        let paths = page.flush_counters().state_restyles.since(&before);
        assert_eq!(paths.targeted, 1, "{paths:?}");
    });
    assert!(swb_engine::restyle_checks() > 0);
}

/// Loads `html` (with scripts) at 1280 x 800.
fn scripted_page(html: &'static str) -> Page {
    let fetcher = Arc::new(OnePage::new(html));
    let mut page = new_page(fetcher, 1, VIEW);
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(10)));
    render(&mut page);
    page
}

/// ADR 0042: a script that changes classes, attributes, text and the tree
/// in loops, with `getComputedStyle` and `getBoundingClientRect` between
/// the changes (forced flushes in the middle of a task). In check mode each
/// targeted restyle after DOM changes equals a full restyle.
#[test]
fn script_dom_changes_equal_full_restyles() {
    swb_engine::set_restyle_check(true);
    common::on_page_thread(|| {
        let mut page = scripted_page(
            "<!doctype html><style>\
             .open > .menu { display: block } .menu { display: none }\
             li:nth-child(odd) { color: rgb(1, 2, 3) } li + li { margin-top: 1px }\
             .list:has(.hot) { outline: 1px solid red } p:empty { height: 4px }\
             [aria-expanded=true] ~ .tip { color: rgb(0, 128, 0) }\
             ol > li { display: list-item }\
             </style>\
             <div id=nav><button id=b aria-expanded=false>m</button><span class=tip>t</span>\
             <div class=menu><a href=#>x</a></div></div>\
             <ul class=list id=l><li>a</li><li>b</li></ul><p id=p>t</p><ol id=o><li>1</li></ol>",
        );
        let before = page.flush_counters().dom_restyles;
        let out = value(
            &mut page,
            "const nav = document.getElementById('nav'), b = document.getElementById('b'), \
             l = document.getElementById('l'), p = document.getElementById('p'), \
             o = document.getElementById('o'); const out = []; \
             for (let i = 0; i < 20; i++) { \
               nav.classList.toggle('open'); b.setAttribute('aria-expanded', String(i % 2 == 0)); \
               out.push(getComputedStyle(nav.querySelector('.menu')).display); \
               const li = document.createElement('li'); li.textContent = 'n' + i; \
               if (i % 3 == 0) li.className = 'hot'; l.insertBefore(li, l.firstChild); \
               out.push(getComputedStyle(l).outlineStyle, getComputedStyle(li).color); \
               if (i % 4 == 3) { l.lastChild.remove(); o.append(document.createElement('li')); } \
               p.textContent = i % 2 ? '' : 'x'; \
               out.push(String(p.getBoundingClientRect().height > 0)); \
               if (i % 5 == 4) l.querySelector('.hot')?.remove(); \
             } \
             out.push(getComputedStyle(document.querySelector('.tip')).color); \
             JSON.stringify(out.slice(-6))",
        );
        assert!(out.contains("rgb"), "{out}");
        render(&mut page);
        let paths = page.flush_counters().dom_restyles.since(&before);
        eprintln!("script: {paths:?}");
        assert!(paths.targeted > 10, "{paths:?}");
    });
    assert!(swb_engine::restyle_checks() > 0);
}

/// Changes of classes, text and the tree inside multi-column containers
/// (ADR 0079): each targeted restyle equals a full one.
#[test]
fn script_changes_in_columns_equal_full_restyles() {
    swb_engine::set_restyle_check(true);
    common::on_page_thread(|| {
        let mut page = scripted_page(
            "<!doctype html><style>\
             #m{columns:3;width:300px;column-rule:2px solid} .hot{column-rule-color:red}\
             .hot p{background:#eee;box-shadow:0 0 2px} p:nth-child(odd){color:rgb(1, 2, 3)}\
             .wide{column-span:all}</style>\
             <div id=m><p>one</p><p>two</p><p>three</p><p>four</p></div>",
        );
        let out = value(
            &mut page,
            "const m = document.getElementById('m'); const out = []; \
             for (let i = 0; i < 12; i++) { \
               m.classList.toggle('hot'); \
               const p = document.createElement('p'); p.textContent = 'n' + i; \
               if (i % 4 == 2) p.className = 'wide'; m.insertBefore(p, m.children[i % 3]); \
               out.push(getComputedStyle(p).color, p.getClientRects().length); \
               if (i % 5 == 4) m.lastChild.remove(); \
             } JSON.stringify(out.slice(-4))",
        );
        assert!(out.contains("rgb"), "{out}");
        render(&mut page);
    });
    assert!(swb_engine::restyle_checks() > 0);
}

/// ADR 0042, amendment of M20 step 7b: rules whose compounds are attribute
/// selectors only (the subject, an ancestor, a sibling, the relative selector
/// and the anchor of `:has()`, `:is()` and `:not()` arguments, `[DIALOG]` on
/// HTML and SVG elements), and a script that adds, changes and removes the
/// attributes, inserts and removes subtrees with and without them, with
/// `getComputedStyle` between the changes. In check mode each targeted
/// restyle equals a full restyle.
#[test]
fn script_attribute_only_compounds_equal_full_restyles() {
    swb_engine::set_restyle_check(true);
    common::on_page_thread(|| {
        let mut page = scripted_page(
            "<!doctype html><style>\
             :has(> [role=dialog]:not([aria-hidden=true]) .h) [dialog]:not(:has(.h)) \
             { color: rgb(1, 2, 3) }\
             [data-a] [data-b] { margin-left: 2px } [data-s] ~ [data-t] { color: rgb(0, 9, 0) }\
             [open]:has([data-b]) > [data-c] { padding-top: 3px }\
             :is([data-c], [data-d]) > span { color: rgb(9, 0, 0) }\
             :not([data-e]) > [data-f] { margin-top: 1px }\
             [DIALOG] { text-indent: 4px } [DIALOG] > [data-a] { color: rgb(0, 0, 7) }\
             </style><div id=w><p id=t dialog>t</p><p id=s>s</p><p id=u data-t>u</p>\
             <div id=x><span>x</span></div><svg id=g><g id=gg></g></svg></div>",
        );
        let before = page.flush_counters().dom_restyles;
        let out = value(
            &mut page,
            "const w = document.getElementById('w'), t = document.getElementById('t'), \
             s = document.getElementById('s'), x = document.getElementById('x'), \
             gg = document.getElementById('gg'); const out = []; \
             for (let i = 0; i < 24; i++) { \
               const d = document.createElement('div'); \
               if (i % 2 == 0) d.setAttribute('role', 'dialog'); \
               const h = document.createElement('span'); if (i % 3 != 1) h.className = 'h'; \
               d.append(h); w.append(d); out.push(getComputedStyle(t).color); \
               w.getBoundingClientRect(); \
               if (i % 4 == 1) d.setAttribute('aria-hidden', 'true'); \
               if (i % 4 == 2) d.removeAttribute('role'); \
               out.push(getComputedStyle(t).color); w.getBoundingClientRect(); \
               s.toggleAttribute('data-s'); out.push(getComputedStyle(document.getElementById('u')).color); \
               w.getBoundingClientRect(); \
               w.toggleAttribute(i % 2 ? 'data-a' : 'open'); x.toggleAttribute('data-b'); \
               x.toggleAttribute(i % 3 ? 'data-c' : 'data-e'); \
               out.push(getComputedStyle(x).marginLeft, getComputedStyle(x.firstChild).color); \
               gg.toggleAttribute(i % 2 ? 'DIALOG' : 'dialog'); t.toggleAttribute('DIALOG'); \
               const c = document.createElementNS('http://www.w3.org/2000/svg', 'g'); \
               c.setAttribute('data-a', ''); gg.append(c); \
               out.push(getComputedStyle(gg).textIndent, getComputedStyle(c).color); \
               w.getBoundingClientRect(); \
               if (i % 5 == 4) { d.remove(); t.toggleAttribute('dialog'); } \
             } \
             JSON.stringify(out.slice(-8))",
        );
        assert!(out.contains("rgb"), "{out}");
        render(&mut page);
        let paths = page.flush_counters().dom_restyles.since(&before);
        eprintln!("attribute compounds: {paths:?}");
        assert!(paths.targeted > 60, "{paths:?}");
    });
    assert!(swb_engine::restyle_checks() > 0);
}

/// ADR 0042, amendment of M20 step 7b: a script removes an element, changes
/// its `class`, `id` or an attribute while it is detached and inserts it
/// again, or removes a parent and moves the element out of it, all in one
/// task. The removal keeps the keys of the time of the styles. In check
/// mode each targeted restyle equals a full restyle.
#[test]
fn script_moves_after_removals_equal_full_restyles() {
    swb_engine::set_restyle_check(true);
    common::on_page_thread(|| {
        let mut page = scripted_page(
            "<!doctype html><style>\
             .o:has(.x) > .c { margin-top: 2px } .o:has(#e) > .c { margin-left: 2px }\
             .o:has([data-b]) > .c { padding-top: 3px } #p:has(.x) + .c { color: rgb(1, 2, 3) }\
             </style><div class=o id=o><div id=p></div><div class=c id=c>c</div></div>\
             <div id=q></div>",
        );
        let before = page.flush_counters().dom_restyles;
        let out = value(
            &mut page,
            "const o = document.getElementById('o'), c = document.getElementById('c'), \
             q = document.getElementById('q'); const out = []; \
             for (let i = 0; i < 12; i++) { \
               let p = document.getElementById('p'); \
               if (!p) { p = document.createElement('div'); p.id = 'p'; o.prepend(p); } \
               const e = document.createElement('span'); e.id = 'e'; e.className = 'x'; \
               e.setAttribute('data-b', ''); p.append(e); o.getBoundingClientRect(); \
               if (i % 2 == 0) { e.remove(); } else { p.remove(); e.remove(); } \
               if (i % 3 != 2) { e.className = ''; e.id = 'f' + i; e.removeAttribute('data-b'); } \
               q.append(e); \
               out.push(getComputedStyle(c).marginTop, getComputedStyle(c).paddingTop); \
               q.replaceChildren(); o.getBoundingClientRect(); \
             } \
             JSON.stringify(out.slice(-4))",
        );
        assert!(out.contains("px"), "{out}");
        render(&mut page);
        let paths = page.flush_counters().dom_restyles.since(&before);
        eprintln!("moves after removals: {paths:?}");
        assert!(paths.targeted > 12, "{paths:?}");
    });
    assert!(swb_engine::restyle_checks() > 0);
}

/// ADR 0042 section 4: a change of the `slot` attribute of a host's child,
/// or of the `name` of a slot, changes the assigned nodes; the DOM notes the
/// nodes that moved in the flat tree, and they are restyled (with
/// `::slotted()` rules that see the new assignment; ADR 0197).
#[test]
fn slot_changes_restyle_the_moved_nodes() {
    common::on_page_thread(|| {
        let mut page = scripted_page(
            "<!doctype html><div id=h><span id=c slot=a>c</span></div>\
             <script>const r = document.getElementById('h').attachShadow({mode: 'open'}); \
             r.innerHTML = '<style>::slotted(*) { color: rgb(0, 0, 255) } \
             slot[name=b]::slotted(*) { color: rgb(255, 0, 0) }</style>\
             <slot name=a></slot><slot name=b></slot>';</script>",
        );
        let color =
            |page: &mut Page| value(page, "getComputedStyle(document.getElementById('c')).color");
        assert_eq!(color(&mut page), "\"rgb(0, 0, 255)\"");
        let before = page.flush_counters();
        value(&mut page, "document.getElementById('c').slot = 'b'; 1");
        render(&mut page);
        assert_eq!(color(&mut page), "\"rgb(255, 0, 0)\"");
        value(
            &mut page,
            "document.getElementById('h').shadowRoot.querySelector('slot[name=b]').name = 'x'; 1",
        );
        render(&mut page);
        assert_eq!(color(&mut page), "\"rgb(0, 0, 0)\"");
        let after = page.flush_counters();
        let dom = after.dom_restyles.since(&before.dom_restyles);
        assert_eq!(
            dom.targeted,
            after.style_runs - before.style_runs,
            "{dom:?}"
        );
        assert!(dom.targeted >= 2, "{dom:?}");
    });
}
