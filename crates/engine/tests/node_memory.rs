//! The nodes that left the document and that nothing reaches give their memory back
//! (ADR 0196); everything that a script or the engine can still reach stays whole.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, Page, PageClock, Size, Url};

mod common;
use common::{CASE_PAGE, OnePage, answer, new_page, on_page_thread, render_viewport, value};

const HTML: &str = r#"<!doctype html><title>t</title>
<style>.red { color: rgb(255, 0, 0) } .red::before { content: "x" }</style>
<div id=home></div>
<div id=host contenteditable>one <b>two</b> three</div>
<script>
// A tree with a text in each of its three leaves.
function tree(label) {
  const root = document.createElement('section');
  root.className = 'root ' + label;
  root.innerHTML = '<div class=mid title=tip><span>a</span><span>b</span></div><p>c</p>';
  return root;
}
// Makes `count` elements with a text and drops them.
function churn(count) {
  const home = document.getElementById('home');
  for (let i = 0; i < count; i++) {
    const e = document.createElement('i');
    e.textContent = i;
    home.replaceChildren(e);
  }
  home.replaceChildren();
}
// What a script sees of the tree that `node` is in.
function whole(node) {
  if (!node) return 'nothing';
  let root = node;
  while (root.parentNode) root = root.parentNode;
  return root.nodeName + ' ' + root.textContent;
}
var keep, hits = 0;
</script>"#;

fn load() -> Page {
    let mut page = new_page(Arc::new(OnePage::new(HTML)), 1, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_animations(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.set_paints_frames(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(10)));
    render_viewport(&mut page);
    page
}

fn run(page: &mut Page, ms: u64) {
    page.run_event_loop(Duration::from_millis(ms), Duration::from_secs(60));
}

fn nodes(page: &Page) -> usize {
    page.document().unwrap().node_count()
}

/// Makes enough nodes for a search and lets the page do it.
fn churn(page: &mut Page) {
    for _ in 0..2 {
        value(page, "churn(12000), 0");
        run(page, 50);
    }
    let left = nodes(page);
    assert!(left < 12_000, "{left} nodes are left");
}

#[test]
fn a_page_makes_more_nodes_than_the_arena_holds() {
    on_page_thread(|| {
        let mut page = load();
        let before = nodes(&page);
        for _ in 0..30 {
            value(&mut page, "churn(20000), 0");
            run(&mut page, 20);
        }
        let after = nodes(&page);
        assert!(after < before + 45_000, "{before} nodes became {after}");
        assert!(
            page.document().unwrap().len() < 100_000,
            "the slots come back"
        );
        assert_eq!(
            value(&mut page, "home.append(tree('x')), home.textContent"),
            "\"abc\""
        );
    });
}

/// A way to reach a tree outside the document: the script that makes it, and an
/// expression with its value after the search.
const HELD: &[(&str, &str, &str)] = &[
    ("keep = tree('v')", "whole(keep)", "SECTION abc"),
    (
        "keep = tree('leaf').querySelector('span').firstChild",
        "whole(keep)",
        "SECTION abc",
    ),
    (
        "(t => { keep = () => t })(tree('closure').lastChild)",
        "whole(keep())",
        "SECTION abc",
    ),
    (
        "keep = [{}, new WeakMap()], keep[1].set(keep[0], tree('map').lastChild)",
        "whole(keep[1].get(keep[0]))",
        "SECTION abc",
    ),
    (
        "keep = tree('list').querySelectorAll('span')",
        "keep.length + whole(keep[1])",
        "2SECTION abc",
    ),
    (
        "keep = tree('children').firstChild.children",
        "keep.length + whole(keep[1])",
        "2SECTION abc",
    ),
    (
        "keep = tree('nodes').childNodes",
        "keep.length + whole(keep[1])",
        "2SECTION abc",
    ),
    (
        "keep = tree('tags').getElementsByTagName('span')",
        "keep.length + whole(keep[1])",
        "2SECTION abc",
    ),
    (
        "keep = tree('class').firstChild.classList",
        "keep.value",
        "mid",
    ),
    (
        "keep = tree('attr').firstChild.getAttributeNode('title')",
        "keep.value + whole(keep.ownerElement)",
        "tipSECTION abc",
    ),
    (
        "keep = tree('attrs').firstChild.attributes",
        "keep.title.value + whole(keep.title.ownerElement)",
        "tipSECTION abc",
    ),
    (
        "keep = document.createRange(), keep.selectNodeContents(tree('range'))",
        "keep.toString() + whole(keep.startContainer)",
        "abcSECTION abc",
    ),
    (
        "keep = new StaticRange((t => ({ startContainer: t, startOffset: 0, endContainer: t, \
         endOffset: 1 }))(tree('static')))",
        "whole(keep.startContainer)",
        "SECTION abc",
    ),
    (
        "keep = document.createNodeIterator(tree('iterator'), NodeFilter.SHOW_TEXT)",
        "keep.nextNode().data + keep.nextNode().data + whole(keep.root)",
        "abSECTION abc",
    ),
    (
        "keep = document.createTreeWalker(tree('walker')), keep.lastChild()",
        "keep.currentNode.nodeName + whole(keep.currentNode)",
        "PSECTION abc",
    ),
    (
        "keep = document.evaluate('.//span', tree('xpath'), null, \
         XPathResult.ORDERED_NODE_SNAPSHOT_TYPE)",
        "keep.snapshotLength + whole(keep.snapshotItem(1))",
        "2SECTION abc",
    ),
    (
        "keep = new Event('x', { bubbles: true }), tree('event').lastChild.dispatchEvent(keep)",
        "whole(keep.target)",
        "SECTION abc",
    ),
    (
        "(t => { const o = new MutationObserver(() => {}); o.observe(t, { childList: true }); \
         t.lastChild.remove(); t.firstChild.remove(); keep = o.takeRecords() })(tree('record'))",
        "keep[0].removedNodes[0].textContent + keep[1].removedNodes[0].textContent + \
         keep[0].target.className + keep[0].previousSibling.textContent",
        "cabroot recordab",
    ),
    (
        "home.append(tree('undone')), keep = home.firstChild.attachShadow({ mode: 'open' }), \
         keep.innerHTML = '<u>s</u>', home.replaceChildren()",
        "keep.textContent + whole(keep.host)",
        "sSECTION abc",
    ),
    (
        "(t => { t.innerHTML = '<u>in</u>'; keep = t.content.firstChild })\
         (document.createElement('template'))",
        "keep.textContent + keep.parentNode.nodeName + keep.ownerDocument.nodeName",
        "in#document-fragment#document",
    ),
    (
        "keep = new DOMParser().parseFromString('<title>T</title><p>par', 'text/html').body",
        "keep.textContent + keep.ownerDocument.title + keep.ownerDocument.body.nodeName",
        "parTBODY",
    ),
    (
        "keep = document.implementation.createHTMLDocument('made').createElement('p')",
        "keep.nodeName + keep.ownerDocument.title",
        "Pmade",
    ),
    (
        "keep = document.createElement('canvas').getContext('2d'), keep.fillRect(0, 0, 9, 9)",
        "keep.canvas.nodeName + keep.canvas.width + keep.getImageData(1, 1, 1, 1).data[3]",
        "CANVAS300255",
    ),
    (
        "(f => { f.innerHTML = '<input name=a value=1><input name=b value=2>'; \
         keep = f.elements })(document.createElement('form'))",
        "keep.b.value + keep.length + keep.a.form.nodeName",
        "22FORM",
    ),
    (
        "keep = document.createElement('div').style, keep.color = 'red'",
        "keep.color",
        "red",
    ),
    (
        "keep = document.createElement('div').dataset, keep.some = 'thing'",
        "keep.some",
        "thing",
    ),
    (
        "home.append(document.createElement('style')), home.firstChild.textContent = 'b { top: 0 }', \
         keep = home.firstChild.sheet, home.replaceChildren()",
        "keep.cssRules.length + String(keep.ownerNode)",
        "1null",
    ),
    (
        "keep = new Promise(done => setTimeout(t => done(t), 5000, tree('timer')))\
         .then(t => { keep = t })",
        "whole(keep)",
        "SECTION abc",
    ),
    (
        "(t => home.addEventListener('go', () => { keep = t }))(tree('listener'))",
        "home.dispatchEvent(new Event('go')) && whole(keep)",
        "SECTION abc",
    ),
    (
        "keep = tree('own'), keep.self = keep.firstChild, keep.self.tag = 7, \
         keep.self.onclick = () => { hits = 5 }",
        "(keep.self.click(), hits) + keep.self.tag + whole(keep)",
        "12SECTION abc",
    ),
];

#[test]
fn what_a_script_reaches_stays_whole() {
    on_page_thread(|| {
        for (make, read, expected) in HELD {
            let mut page = load();
            value(&mut page, &format!("{make}, 0"));
            churn(&mut page);
            churn(&mut page);
            run(&mut page, 6000);
            let got = value(&mut page, &format!("String({read})"));
            assert_eq!(got, format!("{expected:?}"), "{make}");
        }
    });
}

#[test]
fn what_nothing_reaches_goes() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "keep = [tree('a'), tree('b'), document.createElement('canvas'), \
             new DOMParser().parseFromString('<p>x', 'text/html')].map(n => new WeakRef(n)), 0",
        );
        churn(&mut page);
        assert_eq!(
            value(&mut page, "keep.map(r => String(r.deref())).join()"),
            "\"undefined,undefined,undefined,undefined\""
        );
    });
}

#[test]
fn a_cycle_with_a_removed_tree_goes() {
    on_page_thread(|| {
        // Each of these reaches the tree, and only the tree leads to it.
        for part in [
            "t.me = { t }",
            "t.addEventListener('x', () => t)",
            "t.onclick = () => t",
            "new MutationObserver(() => t).observe(t, { childList: true })",
            "new ResizeObserver(() => t).observe(t)",
            "new IntersectionObserver(() => t).observe(t)",
        ] {
            let mut page = load();
            let source = format!("(t => {{ {part}; keep = new WeakRef(t) }})(tree('c')), 0");
            value(&mut page, &source);
            run(&mut page, 200);
            churn(&mut page);
            churn(&mut page);
            let left = value(&mut page, "String(keep.deref())");
            assert_eq!(left, "\"undefined\"", "{part}");
        }
    });
}

#[test]
fn an_observer_lives_as_long_as_what_it_observes() {
    on_page_thread(|| {
        let mut page = load();
        // One of the two targets is held; the observer itself is not.
        value(
            &mut page,
            "keep = tree('a'), (o => { o.observe(keep, { childList: true }); \
             o.observe(tree('b'), { childList: true }) })\
             (new MutationObserver(list => { hits += list.length })), 0",
        );
        churn(&mut page);
        churn(&mut page);
        value(&mut page, "keep.append('x'), 0");
        run(&mut page, 20);
        assert_eq!(value(&mut page, "hits"), "1");
    });
}

#[test]
fn a_new_node_has_nothing_of_the_one_before_it() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "for (let i = 0; i < 12000; i++) { const e = document.createElement('div'); \
             e.className = 'red'; e.tag = i; e.textContent = 'old'; \
             e.addEventListener('ping', () => { hits++ }); home.append(e) } 0",
        );
        run(&mut page, 50);
        render_viewport(&mut page);
        let before = nodes(&page);
        value(&mut page, "home.replaceChildren(), 0");
        run(&mut page, 50);
        churn(&mut page);
        assert!(nodes(&page) < before, "the nodes went");
        assert_eq!(
            value(
                &mut page,
                "(() => { let bad = 0; for (let i = 0; i < 12000; i++) { \
                 const e = document.createElement('div'); if ('tag' in e) bad++; \
                 e.dispatchEvent(new Event('ping')); home.append(e) } return bad + hits })()"
            ),
            "0"
        );
        assert_eq!(
            value(
                &mut page,
                "[...home.children].filter(e => getComputedStyle(e).color != 'rgb(0, 0, 0)' || \
                 getComputedStyle(e, '::before').content != 'none').length"
            ),
            "0"
        );
        render_viewport(&mut page);
        assert_eq!(value(&mut page, "home.offsetHeight"), "0");
    });
}

#[test]
fn undo_brings_back_a_removed_node() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "host.focus(), getSelection().selectAllChildren(host), \
             document.execCommand('delete'), 0",
        );
        assert_eq!(value(&mut page, "host.textContent"), "\"\"");
        churn(&mut page);
        churn(&mut page);
        value(&mut page, "document.execCommand('undo'), 0");
        assert_eq!(
            value(
                &mut page,
                "host.textContent + host.querySelectorAll('b').length"
            ),
            "\"one two three1\""
        );
    });
}

#[test]
fn events_to_come_keep_their_target() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "(() => { const i = new Image(); i.onload = i.onerror = () => { hits += 1 }; \
             i.src = 'missing.png'; \
             const e = tree('animated'); \
             e.animate([{ opacity: 0 }, { opacity: 1 }], 3000).onfinish = () => { hits += 10 }; \
             churn(25000) })(), 0",
        );
        run(&mut page, 100);
        churn(&mut page);
        run(&mut page, 4000);
        assert_eq!(value(&mut page, "hits"), "11");
        churn(&mut page);
    });
}

#[test]
fn texts_count_too() {
    on_page_thread(|| {
        let mut page = load();
        for _ in 0..40 {
            value(&mut page, "home.textContent = 'x'.repeat(4 << 20), 0");
            run(&mut page, 20);
        }
        let bytes = page.document().unwrap().text_bytes();
        assert!(bytes < 60 << 20, "{bytes} bytes are left");
        assert_eq!(value(&mut page, "home.textContent.length"), "4194304");
    });
}

#[test]
fn a_removed_element_under_the_pointer_is_still_the_related_target() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "home.style.height = '50px', home.after(tree('t')), \
             document.querySelector('section').style.cssText = \
             'position: absolute; top: 0; left: 0; width: 90px; height: 90px', \
             home.addEventListener('mouseover', e => { keep = whole(e.relatedTarget) }), 0",
        );
        run(&mut page, 50);
        page.mouse_move(80.0, 40.0);
        run(&mut page, 50);
        value(
            &mut page,
            "document.querySelector('section').remove(), \
             (() => { for (let i = 0; i < 25000; i++) document.createElement('i') })(), 0",
        );
        run(&mut page, 100);
        assert_eq!(value(&mut page, "keep"), "\"SECTION abc\"");
        assert!(nodes(&page) < 12_000, "a search ran");
    });
}

#[test]
fn an_undo_in_a_removed_editor_waits_for_it() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "host.focus(), getSelection().selectAllChildren(host), \
             document.execCommand('delete'), keep = host, host.remove(), 0",
        );
        churn(&mut page);
        churn(&mut page);
        value(
            &mut page,
            "document.body.append(keep), keep.focus(), document.execCommand('undo'), 0",
        );
        assert_eq!(value(&mut page, "keep.textContent"), "\"one two three\"");
        // Without the variable the editor goes, with its history.
        value(
            &mut page,
            "getSelection().selectAllChildren(keep), document.execCommand('delete'), \
             keep.remove(), getSelection().removeAllRanges(), keep = new WeakRef(keep), 0",
        );
        churn(&mut page);
        churn(&mut page);
        assert_eq!(value(&mut page, "String(keep.deref())"), "\"undefined\"");
    });
}

#[test]
fn a_file_input_without_a_variable_gets_its_files() {
    on_page_thread(|| {
        let mut page = load();
        page.set_chooses_files(true);
        value(
            &mut page,
            "(i => { i.type = 'file'; i.onchange = () => { hits = i.files.length }; i.click() })\
             (document.createElement('input')), 0",
        );
        assert!(page.take_file_request().is_some());
        churn(&mut page);
        churn(&mut page);
        page.give_files(Some(vec![swb_engine::ChosenFile {
            name: "a.txt".to_owned(),
            content_type: "text/plain".to_owned(),
            last_modified: 1,
            data: Arc::new(b"a".to_vec()),
        }]));
        run(&mut page, 20);
        assert_eq!(value(&mut page, "hits"), "1");
    });
}

#[test]
fn an_editor_in_the_slots_of_old_nodes_is_editable() {
    on_page_thread(|| {
        let mut page = load();
        for _ in 0..3 {
            churn(&mut page);
            value(
                &mut page,
                "home.innerHTML = '<div contenteditable><p>x</p></div><p>y</p>'.repeat(50), 0",
            );
            assert_eq!(
                value(
                    &mut page,
                    "home.querySelectorAll(':read-write').length + ' ' + \
                     home.querySelectorAll('p:read-only').length"
                ),
                "\"100 50\""
            );
        }
    });
}

#[test]
fn the_callbacks_of_forms_come_in_the_order_of_the_upgrades() {
    on_page_thread(|| {
        let mut page = load();
        value(
            &mut page,
            "log = [], customElements.define('x-in', class extends HTMLElement { \
             static formAssociated = true; formDisabledCallback() { log.push(this.n) } }), \
             box = document.createElement('fieldset'), home.after(box), n = 0, \
             more = count => { for (let i = 0; i < count; i++) { \
             const e = document.createElement('x-in'); e.n = n++; box.append(e) } }, more(3), 0",
        );
        for _ in 0..3 {
            churn(&mut page);
            // Between two searches the free slots have several generations.
            value(&mut page, "more(3), 0");
        }
        // More than the free slots.
        value(
            &mut page,
            "more(20000), log.length = 0, box.disabled = true, 0",
        );
        assert_eq!(
            value(&mut page, "log.length + ' ' + log.every((n, i) => n == i)"),
            "\"20012 true\""
        );
    });
}

#[test]
fn a_full_arena_has_room_again() {
    on_page_thread(|| {
        let mut page = load();
        // The limit ends the script that reaches it.
        let fill = "for (;;) { const d = document.createElement('div'); \
                    d.innerHTML = '<br>'.repeat(20000); keep.push(d) }";
        value(&mut page, "keep = [], 0");
        let error = answer(&mut page, fill);
        assert!(error.to_string().contains("the DOM node limit"), "{error}");
        let full = nodes(&page);
        run(&mut page, 20);
        // Only the last tree, which the script did not keep, can go.
        answer(&mut page, fill);
        run(&mut page, 20);
        assert!(
            nodes(&page) > full - 25_000,
            "{} of {full} nodes",
            nodes(&page)
        );
        value(&mut page, "keep = [], 0");
        // After a search in a full document the next one waits for 20 times its duration.
        for _ in 0..1200 {
            std::thread::sleep(Duration::from_millis(50));
            answer(&mut page, "churn(30000), 0");
            run(&mut page, 20);
            if nodes(&page) < full / 4 {
                break;
            }
        }
        assert!(nodes(&page) < full / 4, "{} of {full} nodes", nodes(&page));
        assert_eq!(
            value(
                &mut page,
                "home.replaceChildren(tree('x')), home.textContent"
            ),
            "\"abc\""
        );
    });
}
