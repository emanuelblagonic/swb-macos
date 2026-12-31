//! `@scope` in pages (ADR 0201): the rule in the CSSOM, the errors in it, and the implicit
//! scoping root of a sheet, which is the parent of its `<style>` or `<link>` element, also
//! when a script moves it. The expected texts are those of Chromium 159 (`~` stands for a
//! newline). The cascade tests of `swb-style` have the matching.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Page, Size, Url};

use common::{CASE_PAGE, OnePage, answer, new_page, on_page_thread};

/// A page that shows `html`, loaded.
fn open(html: &str) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 4, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// Reads and changes `CSSScopeRule` objects.
const OBJECTS: &str = r#"{ const out = [];
{ const st = document.createElement('style'); st.textContent = '@scope (.a, .b) to (> .e){p{z-index:1} z-index:2} @scope{} @scope to (.x){} .q{@scope (.r) to (.s){}} @scope(.a){.x{}}'; document.head.append(st);
 const R = st.sheet.cssRules, d = f => { try { return String(f()); } catch (e) { return e.name + ': ' + e.message; } };
 for (const r of [R[0], R[1], R[2], R[3].cssRules[0]]) out.push('' + [r.constructor.name, Object.prototype.toString.call(r), r.type, JSON.stringify(r.start), JSON.stringify(r.end), r.cssRules.length, r.cssText.replace(/\n/g, '~')].join(' | '));
 const r = R[0];
 out.push('proto ' + Object.getPrototypeOf(CSSScopeRule).name + ' ' + Object.getOwnPropertyNames(CSSScopeRule.prototype).join());
 out.push('condition ' + ('conditionText' in r) + ' ' + ('name' in r) + ' style ' + ('style' in r) + ' sel ' + ('selectorText' in r));
 out.push('child ' + [...r.cssRules].map(x => x.constructor.name + ':' + x.cssText).join(' ; '));
 out.push('set ' + d(() => { r.start = '.zz'; return r.start; }));
 for (const t of ['b{top:0}', '>i{top:0}', '&{top:0}', 'top:0', 'top:0;left:0', '@scope (.k){}', '@media all{b{top:0}}', '@layer a;', '@layer a{}', '@import "a";', '@font-face{}', '@keyframes k{}', '@property --z{syntax:"*";inherits:false}', '%{}', '', ':scope{}', '@supports (top:0){}', '@container (width>1px){}'])
  out.push('insert ' + t + ' => ' + d(() => { const i = r.insertRule(t, 0), s = r.cssRules[0]; const x = s.constructor.name + ' ' + (s.selectorText || '') + ' ' + s.cssText.replace(/\n/g, '~'); r.deleteRule(0); return i + ' ' + x; }));
 const q = R[3];
 for (const t of ['@scope (.k){}', '@scope (> .k) to (.l){top:0}', '@scope {b{top:0}}'])
  out.push('insert style ' + t + ' => ' + d(() => { q.insertRule(t, 0); const x = q.cssRules[0].constructor.name + ' ' + q.cssRules[0].cssText.replace(/\n/g, '~'); q.deleteRule(0); return x; }));
 out.push('inner sel ' + d(() => { const s = R[4].cssRules[0]; s.selectorText = '> .y'; const a = s.selectorText; s.selectorText = '& .z'; const b = s.selectorText; s.selectorText = ':scope'; return a + ' ; ' + b + ' ; ' + s.selectorText + ' ; ' + R[4].cssText.replace(/\n/g, '~'); }));
 out.push('supports ' + CSS.supports('at-rule(@scope)') + ' ' + CSS.supports('selector(:scope)'));
 st.remove(); }
out.join('\n'); }"#;

const OBJECTS_RESULT: &[&str] = &[
    r#"CSSScopeRule | [object CSSScopeRule] | 0 | ".a, .b" | "> .e" | 2 | @scope (.a, .b) to (> .e) {~  p { z-index: 1; }~  z-index: 2;~}"#,
    "CSSScopeRule | [object CSSScopeRule] | 0 | null | null | 0 | @scope {~}",
    r#"CSSScopeRule | [object CSSScopeRule] | 0 | null | ".x" | 0 | @scope to (.x) {~}"#,
    r#"CSSScopeRule | [object CSSScopeRule] | 0 | "& .r" | ".s" | 0 | @scope (& .r) to (.s) {~}"#,
    "proto CSSGroupingRule start,end,constructor",
    "condition false false style false sel false",
    "child CSSStyleRule:p { z-index: 1; } ; CSSNestedDeclarations:z-index: 2;",
    "set .a, .b",
    "insert b{top:0} => 0 CSSStyleRule b b { top: 0px; }",
    "insert >i{top:0} => 0 CSSStyleRule > i > i { top: 0px; }",
    "insert &{top:0} => 0 CSSStyleRule & & { top: 0px; }",
    "insert top:0 => 0 CSSNestedDeclarations  top: 0px;",
    "insert top:0;left:0 => 0 CSSNestedDeclarations  top: 0px; left: 0px;",
    "insert @scope (.k){} => 0 CSSScopeRule  @scope (.k) {~}",
    "insert @media all{b{top:0}} => 0 CSSMediaRule  @media all {~  b { top: 0px; }~}",
    "insert @layer a; => 0 CSSLayerStatementRule  @layer a;",
    "insert @layer a{} => 0 CSSLayerBlockRule  @layer a {~}",
    r#"insert @import "a"; => HierarchyRequestError: Failed to execute 'insertRule' on 'CSSGroupingRule': '@import' rules cannot be inserted inside a group rule."#,
    "insert @font-face{} => 0 CSSFontFaceRule  @font-face { }",
    "insert @keyframes k{} => 0 CSSKeyframesRule  @keyframes k { ~}",
    r#"insert @property --z{syntax:"*";inherits:false} => 0 CSSPropertyRule  @property --z { syntax: "*"; inherits: false; }"#,
    "insert %{} => SyntaxError: Failed to execute 'insertRule' on 'CSSGroupingRule': the rule '%{}' is invalid and cannot be parsed.",
    "insert  => SyntaxError: Failed to execute 'insertRule' on 'CSSGroupingRule': the rule '' is invalid and cannot be parsed.",
    "insert :scope{} => 0 CSSStyleRule :scope :scope { }",
    "insert @supports (top:0){} => 0 CSSSupportsRule  @supports (top:0) {~}",
    "insert @container (width>1px){} => 0 CSSContainerRule  @container (width > 1px) {~}",
    "insert style @scope (.k){} => CSSScopeRule @scope (& .k) {~}",
    "insert style @scope (> .k) to (.l){top:0} => CSSScopeRule @scope (& > .k) to (.l) {~  top: 0px;~}",
    "insert style @scope {b{top:0}} => CSSScopeRule @scope {~  b { top: 0px; }~}",
    "inner sel > .y ; & .z ; :scope ; @scope (.a) {~  :scope { }~}",
    "supports true true",
];

/// The rules that are left of a text with an error.
const ERRORS: &[(&str, &str)] = &[
    (
        "@media all{color:red;p{top:0} b{top:0}}",
        "@media all {~  b { top: 0px; }~}",
    ),
    (
        "@layer x{color:red;p{top:0} b{top:0}}",
        "@layer x {~  b { top: 0px; }~}",
    ),
    ("@media all{color:red; p{top:0}}", "@media all {~}"),
    ("@media all{x;p{top:0} b{}}", "@media all {~  b { }~}"),
    (
        "@scope (.a){@media all{color:red;p{top:0} b{top:0}}}",
        "@scope (.a) {~  @media all {~  b { top: 0px; }~}~}",
    ),
    (
        "@scope (.a){@media all{%;p{top:0} b{top:0}}}",
        "@scope (.a) {~  @media all {~  b { top: 0px; }~}~}",
    ),
    (
        "@scope (.a){color:;p{top:0} b{top:0}}",
        "@scope (.a) {~  p { top: 0px; }~  b { top: 0px; }~}",
    ),
    (
        "@scope (.a){%;p{top:0} b{top:0}}",
        "@scope (.a) {~  p { top: 0px; }~  b { top: 0px; }~}",
    ),
    (
        "@scope (.a){%} p{top:0}",
        "@scope (.a) {~} ## p { top: 0px; }",
    ),
    (
        "@media all{%} p{top:0}",
        "@media all {~} ## p { top: 0px; }",
    ),
    (
        "a{%;p{top:0} b{top:0}}",
        "a {~  & p { top: 0px; }~  & b { top: 0px; }~}",
    ),
    (
        "a{@media all{%;p{top:0} b{top:0}}}",
        "a {~  @media all {~  & p { top: 0px; }~  & b { top: 0px; }~}~}",
    ),
    (
        ".x{@scope (.a){@media all{color:red;p{top:0} b{top:0}}}}",
        ".x {~  @scope (& .a) {~  @media all {~  b { top: 0px; }~}~}~}",
    ),
    (
        ".x{@scope (.a){@media all{%;p{top:0} b{top:0}}}}",
        ".x {~  @scope (& .a) {~  @media all {~  b { top: 0px; }~}~}~}",
    ),
    (
        "@media all{a:b;c:d;p{top:0} b{top:0}}",
        "@media all {~  b { top: 0px; }~}",
    ),
    (
        "@media all{--x:{};p{top:0} b{top:0}}",
        "@media all {~  b { top: 0px; }~}",
    ),
    ("@media all{x};p{top:0}", "@media all {~}"),
    (
        "@media all{p{top:0};b{top:0}}",
        "@media all {~  p { top: 0px; }~}",
    ),
    (
        "@scope (.a){@media all{p{top:0};b{top:0}}}",
        "@scope (.a) {~  @media all {~  p { top: 0px; }~}~}",
    ),
];

#[test]
fn scope_rules_in_the_cssom() {
    on_page_thread(|| {
        let mut page = open("<!DOCTYPE html>");
        let result = answer(&mut page, OBJECTS);
        let lines: Vec<&str> = result.as_str().unwrap().split('\n').collect();
        assert_eq!(lines, OBJECTS_RESULT);
        for (css, want) in ERRORS {
            let script = format!(
                "{{ const s = document.createElement('style'); s.textContent = {css:?};
                document.head.append(s);
                const t = [...s.sheet.cssRules].map(r => r.cssText).join(' ## ');
                s.remove(); t.replaceAll('\\n', '~') }}"
            );
            assert_eq!(answer(&mut page, &script), *want, "{css}");
        }
    });
}

#[test]
fn the_implicit_root_follows_the_style_element() {
    on_page_thread(|| {
        let mut page = open(
            "<!DOCTYPE html><style>p { order: 0 }</style><p id=a></p>
             <div id=e><p id=b></p><style id=s>@scope { p { order: 3 } }</style></div>
             <div id=f><p id=c></p><style>@scope { p { order: 3 } }</style></div>",
        );
        let orders = "[a, b, c].map(e => getComputedStyle(e).order).join()";
        for (change, want) in [
            ("0", "0,3,3"),
            ("document.body.append(s)", "3,3,3"),
            ("document.head.append(s)", "0,0,3"),
            ("f.append(s); f.querySelector('style').remove()", "0,0,3"),
            ("e.append(b, c)", "0,0,0"),
            ("f.append(b)", "0,3,0"),
            ("s.sheet.cssRules[0].cssRules[0].style.order = 4", "0,4,0"),
            (
                "s.sheet.insertRule('@scope to (p) { :scope { order: 9 } p { order: 8 } }', 1)",
                "0,4,0",
            ),
        ] {
            answer(&mut page, &format!("{{ {change}; 0 }}"));
            assert_eq!(answer(&mut page, orders), want, "{change}");
        }
        assert_eq!(answer(&mut page, "getComputedStyle(f).order"), "9");
    });
}

/// Trees with the same text of a sheet share its rules, not its implicit root.
#[test]
fn shadow_trees_have_their_own_implicit_roots() {
    on_page_thread(|| {
        let mut page = open("<!DOCTYPE html><div id=a></div><div id=b></div><div id=c></div>");
        let script = "const css = '<style>@scope { p { order: 5 } :scope { order: 6 } }</style>';
            a.attachShadow({ mode: 'open' }).innerHTML = css + '<p></p><div><p></p></div>';
            b.attachShadow({ mode: 'open' }).innerHTML = '<p></p><div>' + css + '<p></p></div>';
            c.attachShadow({ mode: 'open' }).innerHTML = '<p></p><div><p></p></div>';
            const sheet = new CSSStyleSheet();
            sheet.replaceSync('@scope { p { order: 5 } :scope { order: 6 } }');
            c.shadowRoot.adoptedStyleSheets = [sheet];
            globalThis.orders = h => [h, ...h.shadowRoot.querySelectorAll('p')]
                .map(e => getComputedStyle(e).order).join();
            0";
        answer(&mut page, script);
        let orders = "[a, b, c].map(orders).join(' ')";
        assert_eq!(answer(&mut page, orders), "6,5,5 0,0,5 6,5,5");
        // The document has no implicit root for a sheet that it adopts.
        let script = "document.adoptedStyleSheets = [sheet]; document.body.append(document.createElement('p'));
            getComputedStyle(document.body.lastChild).order";
        assert_eq!(answer(&mut page, script), "0");
    });
}
