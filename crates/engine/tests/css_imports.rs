//! The style sheets of `@import` rules (ADR 0193). The expected values are those of
//! Chromium 159, measured with pages of the same shape.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use common::{new_page, on_page_thread, pump_for, value};
use swb_engine::{Page, Size};
use swb_net::{
    Fetcher, Headers, Method, NetError, ReferrerSource, Request, Response, referrer_for,
};

const PAGE: &str = "https://a.test/dir/page.html";

/// Serves files by the last part of their path; a file that is held waits.
#[derive(Default)]
struct Site {
    files: Vec<(&'static str, &'static str, &'static str)>,
    held: Mutex<HashSet<&'static str>>,
    wake: Condvar,
    /// `path` or `path from referrer` of each request.
    log: Mutex<Vec<String>>,
}

impl Site {
    fn release(&self, name: &str) {
        self.held.lock().unwrap().remove(name);
        self.wake.notify_all();
    }

    fn take_log(&self) -> String {
        std::mem::take(&mut *self.log.lock().unwrap()).join(" ")
    }
}

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        assert_eq!(request.method, Method::Get);
        let path = request.url.path().to_owned();
        let name = path.rsplit('/').next().unwrap_or_default();
        let referrer = match &request.referrer {
            ReferrerSource::Url(source) => {
                let policy = request.referrer_policy.unwrap_or_default();
                referrer_for(source, policy, &request.url).unwrap_or_default()
            }
            _ => String::new(),
        };
        let referrer = referrer.rsplit('/').next().unwrap_or_default().to_owned();
        self.log.lock().unwrap().push(format!("{name}<{referrer}"));
        let mut held = self.held.lock().unwrap();
        while held.contains(name) {
            let (next, timeout) = self
                .wake
                .wait_timeout(held, Duration::from_secs(30))
                .unwrap();
            assert!(!timeout.timed_out(), "{name} was never released");
            held = next;
        }
        drop(held);
        let file = self.files.iter().find(|(n, ..)| *n == name);
        // `chain-N.css` imports the next one, `tree-N.css` the next one twice.
        let endless = name.strip_suffix(".css").and_then(|n| n.split_once('-'));
        let endless = endless.and_then(|(kind, n)| {
            let next = n.parse::<u32>().ok()? + 1;
            let import = format!("@import '{kind}-{next}.css';");
            Some(import.repeat(if kind == "tree" { 2 } else { 1 }))
        });
        let (status, kind, body) = match (file, endless) {
            (Some((_, kind, body)), _) => (200, *kind, (*body).to_owned()),
            (None, Some(css)) => (200, "text/css", css),
            _ => (404, "text/css", "p { color: rgb(9, 9, 9) }".to_owned()),
        };
        let headers: Headers = [("content-type", kind)].into_iter().collect();
        let mut body = body.into_bytes();
        if name == "latin.css" {
            body = b"#p::before { content: '\xe9' }".to_vec();
        }
        Ok(Response {
            url: request.url.clone(),
            status,
            headers,
            body,
            redirected: false,
        })
    }
}

/// Opens a page with `body`, `files` (name and text of style sheets) and some of them held.
fn open(
    body: &str,
    files: &[(&'static str, &'static str)],
    held: &[&'static str],
) -> (Page, Arc<Site>) {
    let html = format!(
        "<!DOCTYPE html><script>window.log = []; \
         const color = () => getComputedStyle(document.getElementById('p')).color; \
         const add = (tag, set) => {{ const e = document.createElement(tag); \
           e.onload = () => log.push(e.id + ' load'); e.onerror = () => log.push(e.id + ' error'); \
           set(e); document.head.append(e); return e }}; \
         const style = (id, css) => add('style', (e) => {{ e.id = id; e.textContent = css }}); \
         const link = (id, href) => add('link', (e) => {{ e.id = id; e.rel = 'stylesheet'; e.href = href }});\
         </script>{body}<p id=p>p</p>"
    );
    let mut all = vec![("page.html", "text/html", &*String::leak(html))];
    all.extend(files.iter().map(|(name, css)| (*name, "text/css", *css)));
    let site = Arc::new(Site {
        files: all,
        held: Mutex::new(held.iter().copied().collect()),
        ..Site::default()
    });
    let mut page = new_page(site.clone(), 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.navigate(PAGE.parse().unwrap());
    if held.is_empty() {
        settle(&mut page);
    } else {
        pump_for(&mut page, Duration::from_millis(150));
    }
    (page, site)
}

fn settle(page: &mut Page) {
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    pump_for(page, Duration::from_millis(60));
}

/// Releases a file and lets the page take it.
fn release(page: &mut Page, site: &Site, name: &str) {
    site.release(name);
    pump_for(page, Duration::from_millis(150));
}

/// Runs a test on a thread with the stack of a page.
fn run(test: impl FnOnce() + Send + 'static) {
    on_page_thread(test);
}

#[test]
fn the_sheet_of_a_link_applies_with_all_its_imports() {
    run(|| {
        let files = [
            ("a.css", "@import 'b.css'; p { margin-left: 1px }"),
            (
                "b.css",
                "@import 'c.css'; p { margin-left: 2px; margin-right: 2px }",
            ),
            ("c.css", "p { color: rgb(1, 2, 3) }"),
        ];
        let (mut page, site) = open("", &files, &["c.css"]);
        value(&mut page, "link('l', 'a.css'); 1");
        pump_for(&mut page, Duration::from_millis(150));
        let state = "const s = getComputedStyle(p); \
             [document.styleSheets.length, l.sheet && l.sheet.cssRules.length, s.color, \
              s.marginLeft, s.marginRight, log.join()].join('|')";
        let state = format!("(() => {{ {} }})()", state.replace("[doc", "return [doc"));
        assert_eq!(value(&mut page, &state), r#""0|2|rgb(0, 0, 0)|0px|0px|""#);
        release(&mut page, &site, "c.css");
        assert_eq!(
            value(&mut page, &state),
            r#""1|2|rgb(1, 2, 3)|1px|2px|l load""#
        );
        assert_eq!(
            site.take_log(),
            "page.html< a.css<page.html b.css<a.css c.css<b.css"
        );
    });
}

#[test]
fn the_rules_of_a_style_element_do_not_wait_for_its_imports() {
    run(|| {
        let files = [
            ("a.css", "@import 'b.css'; p { color: rgb(1, 1, 1) }"),
            ("b.css", "p { margin-right: 2px }"),
        ];
        let (mut page, site) = open("", &files, &["a.css", "b.css"]);
        value(
            &mut page,
            "style('s', '@import \"a.css\"; p { margin-left: 1px }'); 1",
        );
        let state = "(() => { const s = getComputedStyle(p); return [document.styleSheets.length, \
             s.marginLeft, s.color, s.marginRight, log.join()].join('|') })()";
        assert_eq!(value(&mut page, state), r#""1|1px|rgb(0, 0, 0)|0px|""#);
        release(&mut page, &site, "a.css");
        assert_eq!(value(&mut page, state), r#""1|1px|rgb(1, 1, 1)|0px|""#);
        release(&mut page, &site, "b.css");
        assert_eq!(
            value(&mut page, state),
            r#""1|1px|rgb(1, 1, 1)|2px|s load""#
        );
    });
}

#[test]
fn the_imports_of_the_parsers_sheets_block_scripts_and_the_load() {
    run(|| {
        let files = [("a.css", "p { color: rgb(1, 1, 1) }")];
        let body = "<style>@import url(a.css);</style><p id=q>q</p>\
             <script>log.push('script ' + getComputedStyle(q).color)</script>\
             <script>onload = () => log.push('window')</script>";
        let (mut page, site) = open(body, &files, &["a.css"]);
        assert!(!page.wait_until_loaded(Duration::from_millis(50)));
        release(&mut page, &site, "a.css");
        settle(&mut page);
        assert_eq!(
            value(&mut page, "log.join()"),
            r#""script rgb(1, 1, 1),window""#
        );
        // Media that do not match do not block, but the sheet loads.
        let body = "<style media=print>@import url(b.css);</style>\
             <script>log.push('script ' + document.styleSheets.length)</script>";
        let (mut page, site) = open(body, &[("b.css", "")], &["b.css"]);
        assert_eq!(value(&mut page, "log.join()"), r#""script 1""#);
        assert_eq!(site.take_log(), "page.html< b.css<page.html");
        site.release("b.css");
    });
}

#[test]
fn a_failed_import_of_the_sheet_itself_is_an_error() {
    run(|| {
        let files = [(
            "nested.css",
            "@import 'none.css'; p { color: rgb(1, 1, 1) }",
        )];
        let (mut page, _) = open("", &files, &[]);
        value(
            &mut page,
            "style('direct', '@import \"none.css\"; p { margin-left: 1px }'); \
             style('nested', '@import \"nested.css\";'); \
             style('plain', 'p {}'); style('empty', ''); \
             style('unsupported', '@import \"none.css\" supports(foo: 1);'); \
             link('link', 'nested.css'); link('gone', 'none.css'); 1",
        );
        pump_for(&mut page, Duration::from_millis(200));
        assert_eq!(
            value(&mut page, "log.sort().join()"),
            r#""direct error,empty load,gone error,link error,nested load,plain load,unsupported load""#
        );
        // The other rules apply; the sheet of the failed import is empty.
        let state = "(() => { const r = direct.sheet.cssRules[0].styleSheet; \
             return [color(), getComputedStyle(p).marginLeft, r.cssRules.length, r.href, \
             unsupported.sheet.cssRules[0].styleSheet].join('|') })()";
        assert_eq!(
            value(&mut page, state),
            r#""rgb(1, 1, 1)|1px|0|https://a.test/dir/none.css|""#
        );
    });
}

#[test]
fn a_sheet_inside_itself_is_not_loaded_again() {
    run(|| {
        let files = [
            ("a.css", "@import 'b.css'; p { margin-left: 1px }"),
            (
                "b.css",
                "@import 'a.css'; @import 'b.css#x'; @import ''; p { margin-right: 1px }",
            ),
            ("c.css", "p { color: rgb(1, 1, 1) }"),
        ];
        let (mut page, site) = open("", &files, &[]);
        site.take_log();
        value(
            &mut page,
            "link('a', 'a.css'); style('page', '@import \"\"; @import \"#x\"; @import \"page.html\";'); 1",
        );
        pump_for(&mut page, Duration::from_millis(150));
        assert_eq!(site.take_log(), "a.css<page.html b.css<a.css");
        assert_eq!(
            value(&mut page, "log.sort().join()"),
            r#""a load,page load""#
        );
        // The same URL again while it loads is one request, but another sheet.
        value(
            &mut page,
            "style('t', '@import \"c.css\"; @import \"c.css\"; @import \"c.css#y\";'); 1",
        );
        pump_for(&mut page, Duration::from_millis(150));
        assert_eq!(site.take_log(), "c.css<page.html");
        let state = "(() => { const s = [...t.sheet.cssRules].map((r) => r.styleSheet); \
             return [s[0] === s[1], s.map((s) => s.href.slice(19)).join(), color()].join('|') })()";
        assert_eq!(
            value(&mut page, state),
            r#""false|c.css,c.css,c.css#y|rgb(1, 1, 1)""#
        );
    });
}

#[test]
fn imports_without_end_stop() {
    run(|| {
        let (mut page, site) = open("", &[], &[]);
        site.take_log();
        value(&mut page, "style('chain', '@import \"chain-1.css\";'); 1");
        pump_for(&mut page, Duration::from_millis(500));
        assert_eq!(site.take_log().split(' ').count(), 32);
        assert_eq!(value(&mut page, "log.join()"), r#""chain load""#);
        // Each of these imports the next one twice: 2^32 sheets of 32 files.
        value(&mut page, "style('tree', '@import \"tree-1.css\";'); 1");
        let start = std::time::Instant::now();
        while value(&mut page, "log.length") != "2" {
            assert!(start.elapsed() < Duration::from_secs(60));
            pump_for(&mut page, Duration::from_millis(100));
        }
        assert!(site.take_log().split(' ').count() < 32);
    });
}

#[test]
fn layers_media_and_the_order_of_imported_rules() {
    run(|| {
        let files = [
            ("r.css", "p { color: rgb(255, 0, 0) }"),
            ("g.css", "p { color: rgb(0, 255, 0) }"),
            ("b.css", "p { color: rgb(0, 0, 255) }"),
            ("sub.css", "@layer sub { p { color: rgb(9, 0, 0) } }"),
        ];
        let (mut page, _) = open("", &files, &[]);
        for (css, want) in [
            // Imported rules come before those of the sheet, in the order of the rules.
            ("@import 'r.css'; p { color: rgb(1, 1, 1) }", "rgb(1, 1, 1)"),
            ("@import 'r.css'; @import 'g.css';", "rgb(0, 255, 0)"),
            // A layer loses to rules without one, and an earlier layer to a later one.
            (
                "@import 'r.css'; @import 'g.css' layer(a);",
                "rgb(255, 0, 0)",
            ),
            (
                "@import 'r.css' layer; @import 'g.css' layer(a);",
                "rgb(0, 255, 0)",
            ),
            (
                "@layer b, a; @import 'r.css' layer(a); @import 'g.css' layer(b);",
                "rgb(255, 0, 0)",
            ),
            // A missing sheet declares its layer too.
            (
                "@import 'none.css' layer(b); @import 'r.css' layer(a); @import 'g.css' layer(b);",
                "rgb(255, 0, 0)",
            ),
            // The layers of the sheet are inside that of the rule.
            (
                "@import 'sub.css' layer(a); @layer b { p { color: rgb(1, 1, 1) } } \
                 @layer a.sub { p { color: rgb(2, 2, 2) } }",
                "rgb(1, 1, 1)",
            ),
            (
                "@import 'sub.css' layer(a); @layer a.sub { p { color: rgb(2, 2, 2) } }",
                "rgb(2, 2, 2)",
            ),
            // Media and supports.
            (
                "@import 'r.css' print; @import 'g.css' (width > 9px);",
                "rgb(0, 255, 0)",
            ),
            (
                "@import 'b.css'; @import 'r.css' (width < 9px);",
                "rgb(0, 0, 255)",
            ),
            (
                "@import 'b.css' supports(color: red); @import 'r.css' supports(x: y);",
                "rgb(0, 0, 255)",
            ),
            // Imports that come too late, and those after rules that do not count.
            ("p { color: rgb(1, 1, 1) } @import 'r.css';", "rgb(1, 1, 1)"),
            (
                "@media screen; @foo; @layer x; @import 'g.css';",
                "rgb(0, 255, 0)",
            ),
            ("@media screen {} @import 'g.css';", "rgb(0, 0, 0)"),
        ] {
            value(&mut page, &format!("window.one = style('one', {css:?}); 1"));
            pump_for(&mut page, Duration::from_millis(80));
            let got = value(
                &mut page,
                "(() => { const c = color(); one.remove(); return c })()",
            );
            assert_eq!(got, format!("{want:?}"), "{css}");
        }
    });
}

#[test]
fn the_objects_of_an_imported_sheet() {
    run(|| {
        let files = [
            ("a.css", "@import 'b.css' screen; p { color: rgb(1, 1, 1) }"),
            ("b.css", "p { margin-left: 3px }"),
        ];
        let (mut page, _) = open("", &files, &[]);
        value(&mut page, "link('l', 'a.css'); 1");
        pump_for(&mut page, Duration::from_millis(150));
        let state = "(() => { const r = l.sheet.cssRules[0], s = r.styleSheet; return [ \
             s === r.styleSheet, s.ownerRule === r, s.parentStyleSheet === l.sheet, s.ownerNode, \
             s.href, s.title, s.media === r.media, s.media.mediaText, s.cssRules.length, \
             l.sheet.ownerRule, l.sheet.parentStyleSheet].join('|') })()";
        assert_eq!(
            value(&mut page, state),
            r#""true|true|true||https://a.test/dir/b.css||true|screen|1||""#
        );
        // Changes of its rules apply; `disabled` does nothing.
        let changes = "(() => { const s = l.sheet.cssRules[0].styleSheet, out = []; \
             const left = () => out.push(getComputedStyle(p).marginLeft); \
             s.cssRules[0].style.marginLeft = '4px'; left(); \
             s.insertRule('p { margin-left: 5px }', 1); left(); \
             s.disabled = true; left(); \
             s.media.mediaText = 'print'; left(); s.media.mediaText = 'all'; left(); \
             try { s.replaceSync('') } catch (e) { out.push(e.name) } \
             l.sheet.deleteRule(0); left(); out.push(s.ownerRule, s.parentStyleSheet); \
             return out.join('|') })()";
        assert_eq!(
            value(&mut page, changes),
            r#""4px|5px|5px|0px|5px|NotAllowedError|0px||""#
        );
    });
}

#[test]
fn a_script_inserts_and_deletes_imports() {
    run(|| {
        let files = [
            ("a.css", "p { margin-left: 1px }"),
            ("b.css", "p { color: rgb(1, 1, 1) }"),
            ("c.css", "p { color: rgb(2, 2, 2) }"),
        ];
        let (mut page, site) = open("", &files, &["b.css", "c.css"]);
        value(
            &mut page,
            "link('l', 'a.css'); style('s', 'p { margin-right: 2px }'); 1",
        );
        pump_for(&mut page, Duration::from_millis(100));
        value(
            &mut page,
            "log.length = 0; l.sheet.insertRule('@import \"b.css\"', 0); \
             s.sheet.insertRule('@import \"c.css\"', 0); 1",
        );
        let state = "(() => { const s = getComputedStyle(p); return [document.styleSheets.length, \
             s.marginLeft, s.marginRight, s.color, log.join()].join('|') })()";
        // The sheet of the link does not apply until its new import is there.
        assert_eq!(value(&mut page, state), r#""1|0px|2px|rgb(0, 0, 0)|""#);
        release(&mut page, &site, "b.css");
        assert_eq!(
            value(&mut page, state),
            r#""2|1px|2px|rgb(1, 1, 1)|l load""#
        );
        // A rule that goes while its sheet loads: no event, and the sheet does not apply.
        value(&mut page, "s.sheet.deleteRule(0); 1");
        release(&mut page, &site, "c.css");
        assert_eq!(
            value(&mut page, state),
            r#""2|1px|2px|rgb(1, 1, 1)|l load""#
        );
    });
}

/// A script takes the rule of a sheet around away, and keeps it, while a sheet deeper
/// inside loads.
#[test]
fn a_rule_that_goes_with_its_imports_on_the_way() {
    run(|| {
        let files = [
            ("a.css", "@import 'b.css'; p { margin-left: 1px }"),
            ("b.css", "@import 'c.css';"),
            ("c.css", "@import 'd.css';"),
            ("d.css", "p { color: rgb(4, 4, 4) }"),
        ];
        let (mut page, site) = open("", &files, &["c.css"]);
        value(
            &mut page,
            "link('l', 'a.css'); style('s', '@import \"a.css\"; p { margin-right: 2px }'); 1",
        );
        pump_for(&mut page, Duration::from_millis(100));
        assert_eq!(
            value(
                &mut page,
                "window.kept = [s.sheet.cssRules[0], l.sheet.cssRules[0]]; \
                 s.sheet.deleteRule(0); l.sheet.deleteRule(0); \
                 kept.map((r) => !!r.styleSheet).join()"
            ),
            r#""true,true""#
        );
        site.take_log();
        release(&mut page, &site, "c.css");
        let state = "(() => { const s = getComputedStyle(p); return [document.styleSheets.length, \
             s.marginLeft, s.marginRight, s.color, log.join()].join('|') })()";
        // Without events, as in Chromium, and nothing waits for ever.
        assert_eq!(value(&mut page, state), r#""2|1px|2px|rgb(0, 0, 0)|""#);
        assert_eq!(site.take_log(), "");
    });
}

#[test]
fn a_new_text_forgets_the_old_imports() {
    run(|| {
        let files = [
            ("a.css", "p { color: rgb(1, 1, 1) }"),
            ("b.css", "p { color: rgb(2, 2, 2) }"),
        ];
        let (mut page, site) = open("", &files, &["a.css"]);
        value(
            &mut page,
            "style('s', '@import \"a.css\";'); document.head.offsetTop; \
             s.textContent = '@import \"b.css\";'; 1",
        );
        pump_for(&mut page, Duration::from_millis(100));
        let state = "[color(), log.join()].join('|')";
        assert_eq!(value(&mut page, state), r#""rgb(2, 2, 2)|s load""#);
        release(&mut page, &site, "a.css");
        assert_eq!(value(&mut page, state), r#""rgb(2, 2, 2)|s load""#);
        // An element that goes gets no event.
        value(&mut page, "style('t', '@import \"a.css\";').remove(); 1");
        pump_for(&mut page, Duration::from_millis(100));
        assert_eq!(value(&mut page, state), r#""rgb(2, 2, 2)|s load""#);
    });
}

#[test]
fn imports_in_shadow_trees() {
    run(|| {
        let files = [
            (
                "a.css",
                "b { color: rgb(1, 1, 1) } :host { margin-left: 3px }",
            ),
            ("c.css", "b { color: rgb(3, 3, 3) }"),
        ];
        let (mut page, site) = open("", &files, &["c.css"]);
        site.take_log();
        value(
            &mut page,
            "const root = (css) => { const d = document.createElement('div'); \
               d.attachShadow({mode: 'open'}).innerHTML = '<style>' + css + '</style><b>b</b>'; \
               document.body.append(d); return d }; \
             const inner = (d) => getComputedStyle(d.shadowRoot.querySelector('b')).color; \
             window.d = [root('@import \"a.css\";'), root('@import \"a.css\";'), root('@import \"c.css\";')]; 1",
        );
        pump_for(&mut page, Duration::from_millis(150));
        let state = "[...d.map(inner), getComputedStyle(d[0]).marginLeft, color()].join('|')";
        assert_eq!(
            value(&mut page, state),
            r#""rgb(1, 1, 1)|rgb(1, 1, 1)|rgb(0, 0, 0)|3px|rgb(0, 0, 0)""#
        );
        release(&mut page, &site, "c.css");
        // A change in one tree does not reach the other with the same text.
        value(
            &mut page,
            "d[1].shadowRoot.styleSheets[0].cssRules[0].styleSheet.cssRules[0].style.color = 'rgb(4, 4, 4)'; 1",
        );
        assert_eq!(
            value(&mut page, state),
            r#""rgb(1, 1, 1)|rgb(4, 4, 4)|rgb(3, 3, 3)|3px|rgb(0, 0, 0)""#
        );
        assert_eq!(site.take_log(), "a.css<page.html c.css<page.html");
    });
}

/// The limit on imported sheets counts those that are there, not those that a script took
/// away.
#[test]
fn deleted_imports_make_room_for_others() {
    run(|| {
        let big: &'static str =
            String::leak("i { left: 1px }".repeat(20_000) + "p { color: rgb(1, 1, 1) }");
        let (mut page, _site) = open("", &[("big.css", big)], &[]);
        value(&mut page, "style('s', ''); 1");
        pump_for(&mut page, Duration::from_millis(50));
        for turn in 0..40 {
            value(
                &mut page,
                "s.sheet.insertRule('@import \"big.css\"', 0); log.length = 0",
            );
            for _ in 0..200 {
                if value(&mut page, "log.length") != "0" {
                    break;
                }
                pump_for(&mut page, Duration::from_millis(5));
            }
            let state = "[log.join(), color()].join('|')";
            let want = r#""s load|rgb(1, 1, 1)""#;
            assert_eq!(value(&mut page, state), want, "turn {turn}");
            value(&mut page, "s.sheet.deleteRule(0); 1");
        }
    });
}

/// Shadow trees with imports parse their sheets themselves. What does not fit into the
/// limit goes without the imports, not without its own rules.
#[test]
fn many_shadow_trees_with_imports_keep_their_own_rules() {
    run(|| {
        let (mut page, _site) = open("", &[("a.css", "b { color: rgb(1, 1, 1) }")], &[]);
        value(
            &mut page,
            "window.hosts = []; \
             const big = 'i { left: 1px; top: 2px }'.repeat(1000) + 'b { margin-left: 3px }'; \
             for (let i = 0; i < 1500; i++) { \
               const host = document.createElement('div'); \
               const root = host.attachShadow({ mode: 'open' }); \
               const css = i % 3 ? '@import \"a.css\";' : '/* @import */'; \
               root.innerHTML = `<style>${css}${big}</style><b>x</b>`; \
               document.body.append(host); hosts.push(root.querySelector('b')); \
             } 1",
        );
        pump_for(&mut page, Duration::from_millis(500));
        let state = "(() => { const all = hosts.map((b) => getComputedStyle(b)); \
             const own = all.filter((s) => s.marginLeft === '3px').length; \
             const imported = all.map((s, i) => s.color === 'rgb(1, 1, 1)' ? i : -1) \
                .filter((i) => i >= 0); \
             return [own, imported.length > 10, imported.length < 1000, \
                imported.every((i) => i % 3)].join() })()";
        assert_eq!(value(&mut page, state), r#""1500,true,true,true""#);
    });
}

#[test]
fn urls_types_and_encodings() {
    run(|| {
        let mut site = Site {
            files: vec![
                (
                    "page.html",
                    "text/html",
                    "<!DOCTYPE html><meta charset=windows-1252><style>@import 'other/i.css'; \
                     @import 'latin.css'; @import 'plain.css';</style><p id=p>p</p>",
                ),
                ("i.css", "text/css", "p { background-image: url(i.png) }"),
                ("latin.css", "text/css", ""),
                ("plain.css", "text/plain", "p { color: rgb(1, 1, 1) }"),
            ],
            ..Site::default()
        };
        let state = "[getComputedStyle(p).backgroundImage, getComputedStyle(p, '::before').content, \
             getComputedStyle(p).color].join('|')";
        let load = |site: Site| {
            let site = Arc::new(site);
            let mut page = new_page(site.clone(), 2, Size::new(400.0, 300.0));
            page.set_javascript(true);
            page.navigate(PAGE.parse().unwrap());
            settle(&mut page);
            (value(&mut page, state), site.take_log())
        };
        let files = site.files.clone();
        let (got, log) = load(site);
        assert_eq!(
            got,
            r#""url(\"https://a.test/dir/other/i.png\")|\"é\"|rgb(0, 0, 0)""#
        );
        assert!(log.contains("i.png<i.css"), "{log}");
        // Quirks mode takes sheets of other types from the document's origin.
        site = Site {
            files,
            ..Site::default()
        };
        if let Some(page) = site.files.first_mut() {
            page.2 = page.2.trim_start_matches("<!DOCTYPE html>");
        }
        let (got, _) = load(site);
        assert!(got.ends_with("rgb(1, 1, 1)\""), "{got}");
    });
}
