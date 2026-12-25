//! Windows that know each other (ADR 0171): `window.opener`, the result of
//! `window.open()`, messages between the pages of two tabs, names, `close()` and
//! `Cross-Origin-Opener-Policy`. The front end is a small one of this file. The values are
//! those of Chrome 159, measured by hand with two servers on 127.0.0.1 and localhost; the
//! probe tool has one page.

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use swb_engine::{Evaluation, FrameId, JsonForm, Page, Size, Url, WindowGroup};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{evaluate_json, new_page, on_page_thread};

/// A sandbox that opens windows.
const OPENS: &str = "allow-scripts allow-popups allow-popups-to-escape-sandbox";

const PATIENCE: Duration = Duration::from_secs(60);
const A: &str = "http://127.0.0.1:1";
const B: &str = "http://localhost:2";
/// A third origin, of another site.
const C: &str = "http://ads.test:3";

/// Both sites. The script of the page is the parameter `js` of its URL; `coop` is its
/// `Cross-Origin-Opener-Policy`.
struct Sites;

impl Fetcher for Sites {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if request.url.scheme() == "about" {
            return Ok(common::html_response(request, 200, Vec::new()));
        }
        let query = |name: &str| {
            let mut pairs = request.url.query_pairs();
            pairs.find(|(key, _)| key == name).map(|(_, v)| v)
        };
        if request.url.path() == "/slow" {
            std::thread::sleep(Duration::from_millis(300));
        }
        let html = format!(
            "<!DOCTYPE html><title>t</title><a id=link></a><form id=form></form><script>\
             const A = '{A}', B = '{B}', C = '{C}'; var log = []; \
             const T = f => {{ try {{ return f() }} catch (e) {{ return e.name }} }}; \
             addEventListener('message', e => log.push(e.data)); {}</script>",
            query("js").unwrap_or_default()
        );
        let mut response = common::html_response(request, 200, html.into_bytes());
        if let Some(policy) = query("coop") {
            response.headers = [
                ("content-type", "text/html"),
                ("cross-origin-opener-policy", &*policy),
            ]
            .into_iter()
            .collect();
        }
        Ok(response)
    }
}

/// `document.referrer` of a page that a page of `site` opened: only macOS
/// sends the header.
fn referrer(site: &str) -> String {
    if swb_net::SENDS_REFERRER {
        format!("{site}/")
    } else {
        String::new()
    }
}

fn url(site: &str, path: &str, js: &str) -> String {
    let mut url = Url::parse(&format!("{site}{path}")).unwrap();
    if !js.is_empty() {
        url.query_pairs_mut().append_pair("js", js);
    }
    url.into()
}

/// A front end with tabs: a page that is `None` closed.
struct Browser {
    group: WindowGroup,
    tabs: Vec<Option<Page>>,
    /// The tabs that a page asked to show.
    shown: Vec<usize>,
}

impl Browser {
    fn new(address: &str) -> Browser {
        let mut browser = Browser {
            group: WindowGroup::default(),
            tabs: Vec::new(),
            shown: Vec::new(),
        };
        browser.open(address);
        browser
    }

    fn make(&self) -> Page {
        let mut page = new_page(Arc::new(Sites), 2, Size::new(400.0, 300.0));
        page.set_javascript(true);
        page.set_opens_windows(true);
        page.set_window_group(&self.group);
        page
    }

    /// The user opens a tab.
    fn open(&mut self, address: &str) {
        let mut page = self.make();
        page.navigate(address.parse().unwrap());
        self.tabs.push(Some(page));
        let last = self.tabs.len() - 1;
        self.until(last, "document.readyState === 'complete'");
    }

    /// One turn of all pages.
    fn turn(&mut self) {
        for index in 0..self.tabs.len() {
            let Some(page) = &mut self.tabs[index] else {
                continue;
            };
            page.pump();
            let windows = page.take_new_windows();
            for window in windows {
                let mut page = self.make();
                page.load_new_window(window);
                self.tabs.push(Some(page));
            }
        }
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if tab.as_ref().is_some_and(Page::take_focus_request) {
                self.shown.push(index);
            }
            if tab.as_ref().is_some_and(Page::wants_close) {
                *tab = None;
            }
        }
    }

    fn turns(&mut self, count: usize) {
        for _ in 0..count {
            self.turn();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Runs the pages until `source` is true in the tab `index`.
    fn until(&mut self, index: usize, source: &str) {
        let end = Instant::now() + PATIENCE;
        loop {
            self.turn();
            if self.tabs.get(index).is_some_and(Option::is_some)
                && self.get(index, source) == json!(true)
            {
                return;
            }
            if Instant::now() > end {
                let state = self.get(0, "[location.href, log]");
                let tab = self.tabs.get(index).and_then(Option::as_ref);
                let address = tab.and_then(Page::url).map(ToString::to_string);
                panic!("tab {index} at {address:?}: {source}; tab 0: {state}");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The value of `source` in the tab `index`. A script has the activation of the user.
    fn get(&mut self, index: usize, source: &str) -> Json {
        evaluate_json(self.tabs[index].as_mut().unwrap(), source)
    }

    /// Adds a frame to the page of the tab `index`: the last one of the page.
    fn frame(&mut self, index: usize, address: &str, sandbox: Option<&str>) -> FrameId {
        let source = format!(
            "{{ const f = document.createElement('iframe'); f.src = {}; const s = {}; \
             if (s !== null) f.sandbox = s; document.body.append(f) }} 1",
            json!(address),
            json!(sandbox)
        );
        self.get(index, &source);
        let ids = self.tabs[index].as_ref().unwrap().frame_ids();
        let id = *ids.last().unwrap();
        let end = Instant::now() + PATIENCE;
        while self.in_frame(
            index,
            id,
            "location.href !== 'about:blank' && log.length === 0",
        ) != json!(true)
        {
            assert!(Instant::now() < end, "{address}");
            self.turns(1);
        }
        id
    }

    /// The value of `source` in a frame of the tab `index`, with the activation of the user.
    fn in_frame(&mut self, index: usize, frame: FrameId, source: &str) -> Json {
        let page = self.tabs[index].as_mut().unwrap();
        match page.evaluate_in_frame(frame, source, JsonForm::Strict, PATIENCE) {
            Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("{source}: {other:?}"),
        }
    }

    /// The path of the document of the tab `index`, or `null` for a closed one.
    fn path(&mut self, index: usize) -> Json {
        self.turns(30);
        if self.tabs[index].is_none() {
            return Json::Null;
        }
        self.get(index, "location.pathname")
    }

    /// `window.w = open(address, name, features)` in the first tab, until the page is there.
    fn popup(&mut self, address: &str, name: &str) -> Json {
        let index = self.tabs.len();
        let source = format!(
            "(window.w = open({}, {})) !== null",
            json!(address),
            json!(name)
        );
        let opened = self.get(0, &source);
        self.until(
            index,
            "location.href !== 'about:blank' && document.readyState === 'complete'",
        );
        opened
    }
}

fn run(test: impl FnOnce(&mut Browser) + Send + 'static) {
    on_page_thread(|| test(&mut Browser::new(&url(A, "/main", ""))));
}

/// The sign-in of Google, Apple and others: a window of another origin tells its opener
/// that it is there, gets an answer, sends the result and closes.
#[test]
fn a_sign_in_ends() {
    run(|b| {
        let popup = url(
            B,
            "/sign-in",
            "onmessage = e => { log.push([e.origin, e.source === opener]); \
             opener.postMessage({token: e.data}, A); close(); log.push(closed) }; \
             opener.postMessage('ready', '*'); opener.postMessage('not for A', B)",
        );
        b.get(
            0,
            "window.seen = []; addEventListener('message', e => { \
               seen.push([e.data, e.origin, e.source === w, e.ports.length, e.source.closed]); \
               if (e.data === 'ready') e.source.postMessage('secret', e.origin) }); 1",
        );
        let now = format!(
            "window.w = open({}, 'pop', 'width=300,height=200'); [typeof w, w.closed, w.length, \
             w.opener === window, w.location.href, w.name, w.top === w, w.parent === w, w.self === w, \
             w === frames.w]",
            json!(popup)
        );
        assert_eq!(
            b.get(0, &now),
            json!([
                "object",
                false,
                0,
                true,
                "about:blank",
                "pop",
                true,
                true,
                true,
                true
            ])
        );
        b.until(0, "seen.length === 2");
        assert_eq!(
            b.get(0, "seen"),
            json!([
                ["ready", B, true, 0, false],
                [{"token": "secret"}, B, true, 0, true]
            ])
        );
        b.turns(5);
        assert!(b.tabs[1].is_none(), "the tab closed");
        assert_eq!(b.group.len(), 1, "nothing of the page stays");
        assert_eq!(
            b.get(
                0,
                "[w.closed, w.opener, w.window, w.self, w.top, w.parent, w.length, \
                  w.postMessage('x', '*') === undefined, T(() => { w.location = A }) === undefined, \
                  T(() => String(w.location)), w.close() === undefined, w.focus() === undefined]"
            ),
            json!([true, null, null, null, null, null, 0, true, true, "SecurityError", true, true])
        );
    });
}

/// What the page of a window sees of its opener, and the opener of the page.
#[test]
fn the_two_windows_are_cross_origin_objects() {
    run(|b| {
        assert_eq!(b.popup(&url(B, "/p", ""), "pop"), json!(true));
        assert_eq!(
            b.get(
                1,
                "[opener !== null, opener.closed, opener === opener.top, opener.opener, name, \
                  opener.length, T(() => opener.location.href), T(() => opener.document), \
                  Object.keys(opener), document.referrer, Object.getOwnPropertyNames(window).includes('opener')]"
            ),
            json!([true, false, true, null, "pop", 0, "SecurityError", "SecurityError", [],
                   referrer(A), true])
        );
        assert_eq!(
            b.get(
                0,
                "[w.closed, w.opener === window, T(() => w.location.href), T(() => w.name), \
                  T(() => { w.opener = null }), T(() => w.postMessage('x', 'nonsense')), \
                  T(() => w.postMessage('x', '*', [new MessageChannel().port1])), \
                  T(() => { w.location = 'javascript:1' }), T(() => { w.location = 'http://' })]"
            ),
            json!([
                false,
                true,
                "SecurityError",
                "SecurityError",
                "SecurityError",
                "SyntaxError",
                "DataCloneError",
                "SecurityError",
                "SyntaxError"
            ])
        );
        // The receiver checks the target origin.
        b.get(
            0,
            &format!("w.postMessage('wrong', A); w.postMessage('own', '/'); w.postMessage({{n: [1]}}, '{B}/x'); 1"),
        );
        b.until(1, "log.length > 0");
        assert_eq!(b.get(1, "log"), json!([{"n": [1]}]));
    });
}

/// A page can poll the address of a window until it comes back to its origin.
#[test]
fn a_window_of_the_same_origin_tells_its_address() {
    run(|b| {
        b.popup(&url(B, "/far", ""), "w");
        assert_eq!(b.get(0, "T(() => w.location.href)"), json!("SecurityError"));
        b.get(1, "location.href = A + '/back?code=7#h'; 1");
        b.until(0, "T(() => w.location.pathname) === '/back'");
        assert_eq!(
            b.get(
                0,
                "const l = w.location; [l.href, String(l), l + '', l.origin, l.protocol, l.host, \
                 l.hostname, l.port, l.search, l.hash, l.toString.name, w.name, 'name' in w, \
                 T(() => w.document), T(() => w.foo), l === w.location]"
            ),
            json!([
                format!("{A}/back?code=7#h"),
                format!("{A}/back?code=7#h"),
                format!("{A}/back?code=7#h"),
                A,
                "http:",
                "127.0.0.1:1",
                "127.0.0.1",
                "1",
                "?code=7",
                "#h",
                "toString",
                "w",
                true,
                "SecurityError",
                "SecurityError",
                true
            ])
        );
        b.get(1, "history.pushState(null, '', '/pushed'); 1");
        b.until(0, "w.location.pathname === '/pushed'");
        // The window reloads its opener, or sends it to another page.
        b.get(0, "window.old = 1; 1");
        b.get(1, "opener.location.reload(); 1");
        b.until(0, "!window.old && document.readyState === 'complete'");
        b.get(1, "opener.location.assign('/after'); 1");
        b.until(0, "location.pathname === '/after'");
        // A guard of the opener.
        b.get(0, "window.w = open('', 'w'); w.opener = null; 1");
        assert_eq!(b.get(1, "opener"), json!(null));
        // A reader of another origin gets nothing.
        b.get(1, "location.href = B + '/far'; 1");
        b.until(0, "T(() => w.location.href) === 'SecurityError'");
    });
}

/// The initial document: a script can send the window to an address later, and that one
/// takes the place of `about:blank` in the history.
#[test]
fn a_blank_window_gets_its_address_later() {
    run(|b| {
        assert_eq!(
            b.get(
                0,
                "window.w = open(); w.opener = null; w.postMessage('early', '*'); w.opener"
            ),
            json!(null)
        );
        b.turns(20);
        assert_eq!(b.get(0, "w.location.href"), json!("about:blank"));
        let there = url(B, "/there", "");
        b.get(0, &format!("w.location = {}; 1", json!(there)));
        b.until(1, "location.pathname === '/there'");
        assert_eq!(
            b.get(1, "[history.length, opener, log, document.referrer]"),
            json!([1, null, [], referrer(A)])
        );
        // Without an opener the two do not know each other.
        assert_eq!(
            b.get(0, "[w.closed, T(() => w.location.replace(B + '/third'))]"),
            json!([false, "SecurityError"])
        );
    });
}

#[test]
fn close_is_for_windows_that_a_page_opened() {
    run(|b| {
        b.popup(&url(B, "/p", ""), "");
        // The first tab is the user's. (Chrome closes it too while its history has one entry.)
        assert_eq!(b.get(1, "opener.close(); opener.closed"), json!(false));
        assert_eq!(b.get(0, "close(); closed"), json!(false));
        b.turns(5);
        assert!(b.tabs[0].is_some());
        // `closed` reads true at once; the window goes later.
        assert_eq!(
            b.get(
                0,
                "w.close(); [w.closed, w.opener === window, w.window === w]"
            ),
            json!([true, true, true])
        );
        b.turns(5);
        assert!(b.tabs[1].is_none());
        assert_eq!(b.get(0, "[w.closed, w.window]"), json!([true, null]));
    });
}

/// The user closes the tab of the opener.
#[test]
fn an_opener_that_goes_away() {
    run(|b| {
        b.popup(&url(B, "/p", "var o = opener"), "");
        b.get(0, "w.postMessage('last', '*'); 1");
        b.tabs[0] = None;
        b.until(1, "log.length > 0");
        assert_eq!(
            b.get(
                1,
                "[opener, o.closed, o.postMessage('x', '*') === undefined, log]"
            ),
            json!([null, true, true, ["last"]])
        );
        assert_eq!(b.group.len(), 1);
    });
}

/// The documents of the opener change, the window stays the same: the messages go to the
/// document that is there.
#[test]
fn an_opener_that_navigates() {
    run(|b| {
        b.popup(
            &url(B, "/p", "setInterval(() => opener.postMessage(1, '*'), 5)"),
            "n",
        );
        b.until(0, "log.length > 1");
        b.get(0, "window.old = 1; location.reload(); 1");
        b.until(
            0,
            "!window.old && document.readyState === 'complete' && log.length > 1",
        );
        assert_eq!(
            b.get(0, "open('', 'n').closed"),
            json!(false),
            "found by its name"
        );
        assert_eq!(b.tabs.len(), 2);
        b.get(0, "location.href = B + '/other'; 1");
        b.until(0, "location.pathname === '/other' && log.length > 1");
        assert_eq!(b.get(1, "opener.closed"), json!(false));
        // The window navigates its opener, also one of another origin.
        b.get(1, "opener.location = A + '/landed'; 1");
        b.until(0, "location.pathname === '/landed'");
        assert_eq!(
            b.get(0, "document.referrer"),
            json!(referrer(B)),
            "the document of the window started it"
        );
    });
}

#[test]
fn a_name_finds_the_window_again() {
    run(|b| {
        b.popup(&url(B, "/one", ""), "n");
        assert_eq!(b.get(0, "[open('', 'n') === w, name]"), json!([true, ""]));
        b.get(
            0,
            &format!("window.v = open({}, 'n'); 1", json!(url(B, "/two", ""))),
        );
        b.until(1, "location.pathname === '/two'");
        assert_eq!(b.get(0, "v === w"), json!(true));
        assert_eq!(b.get(1, "[name, opener !== null]"), json!(["n", true]));
        assert_eq!(b.tabs.len(), 2);
        // With `noopener` the window navigates and keeps its opener.
        let three = url(B, "/three", "");
        assert_eq!(
            b.get(0, &format!("open({}, 'n', 'noopener')", json!(three))),
            json!(null)
        );
        b.until(1, "location.pathname === '/three'");
        assert_eq!(b.get(1, "opener !== null"), json!(true));
        // The page gives its window another name.
        b.get(1, "name = 'other'; 1");
        assert_eq!(b.get(0, "open('', 'other') === w"), json!(true));
        // The window finds its opener, which then has it as its opener.
        b.get(0, "name = 'main'; 1");
        assert_eq!(b.get(1, "open('', 'main') === opener"), json!(true));
        assert_eq!(b.get(0, "opener === w"), json!(true));
        assert_eq!(b.tabs.len(), 2);
        // A tab of the user is in another group.
        b.open(&url(A, "/main", ""));
        assert_eq!(b.get(2, "open('', 'other') === null"), json!(false));
        b.turns(5);
        assert_eq!(b.tabs.len(), 4);
    });
}

/// Links and forms: a name gives an opener, `_blank` only with `rel=opener`.
#[test]
fn links_and_forms_have_openers() {
    run(|b| {
        for (tag, target, rel, opener, name) in [
            ("a", "_blank", "", false, ""),
            ("a", "_blank", "opener", true, ""),
            ("a", "_blank", "opener noopener", false, ""),
            ("a", "n1", "", true, "n1"),
            ("a", "n2", "noopener", false, "n2"),
            ("a", "n3", "noreferrer", false, "n3"),
            ("form", "_blank", "", false, ""),
            ("form", "_blank", "opener", true, ""),
            ("form", "n4", "", true, "n4"),
        ] {
            let index = b.tabs.len();
            let act = if tag == "a" {
                "l.href = B + '/p'; l.click()"
            } else {
                "l.action = B + '/p'; l.submit()"
            };
            b.get(
                0,
                &format!(
                    "{{ const l = document.querySelector('{tag}'); l.target = '{target}'; \
                     l.rel = '{rel}'; {act} }} 1"
                ),
            );
            b.until(index, "location.pathname === '/p'");
            assert_eq!(
                b.get(index, "[opener !== null, name]"),
                json!([opener, name]),
                "{tag} {target} {rel}"
            );
        }
        // A link goes to the window that has the name.
        let count = b.tabs.len();
        b.get(
            0,
            "{ const l = document.querySelector('a'); l.target = 'n1'; l.rel = ''; \
             l.href = B + '/again'; l.click() } 1",
        );
        b.until(4, "location.pathname === '/again'");
        assert_eq!(b.tabs.len(), count);
    });
}

/// `Cross-Origin-Opener-Policy` of either page cuts the pair: the opener sees a closed
/// window, and the page there has no opener and no name.
#[test]
fn a_policy_cuts_the_pair() {
    const SO: &str = "same-origin";
    const SOAP: &str = "same-origin-allow-popups";
    const NAP: &str = "noopener-allow-popups";
    on_page_thread(|| {
        for (opener, popup, site, cut) in [
            ("", SO, B, true),
            ("", SOAP, B, true),
            (SOAP, "", B, false),
            (SO, "", B, true),
            (SO, SO, A, false),
            (SO, SO, B, true),
            (SOAP, SOAP, A, false),
            (SOAP, SO, A, true),
            (SO, "", A, true),
            ("", NAP, B, true),
            (NAP, "", B, false),
            ("", "unsafe-none", B, false),
        ] {
            let what = format!("{opener:?} {popup:?} {site}");
            let mut b = Browser::new(&format!("{A}/main?coop={opener}"));
            b.popup(
                &format!("{site}/p?coop={popup}&js=opener?.postMessage('hello','*')"),
                "n",
            );
            assert_eq!(b.get(0, "w.closed"), json!(cut), "{what}");
            assert_eq!(
                b.get(1, "[opener === null, name]"),
                json!([cut, if cut { "" } else { "n" }]),
                "{what}"
            );
            b.turns(3);
            let log = if cut { json!([]) } else { json!(["hello"]) };
            assert_eq!(b.get(0, "log"), log, "{what}");
            assert_eq!(b.get(0, "open('', 'n') === w"), json!(!cut), "{what}");
            // A script opened it, so it can close itself.
            b.get(1, "close(); 1");
            b.turns(3);
            assert!(b.tabs[1].is_none(), "{what}");
        }
    });
}

/// An opener that goes to a page with a policy.
#[test]
fn a_policy_of_a_later_page_cuts_the_pair() {
    run(|b| {
        b.popup(&url(B, "/p", "var o = opener"), "");
        b.get(0, "location.href = A + '/x?coop=same-origin'; 1");
        b.until(0, "location.pathname === '/x'");
        assert_eq!(b.get(1, "[opener, o.closed]"), json!([null, true]));
        b.get(0, "history.back(); 1");
        b.until(0, "location.pathname === '/main'");
        assert_eq!(b.get(1, "opener"), json!(null), "the pair stays cut");
    });
}

/// A frame opens the window: it is the opener, not its page.
#[test]
fn a_frame_opens_a_window() {
    run(|b| {
        let popup = url(B, "/p", "var o = opener");
        let frame = url(
            A,
            "/frame",
            &format!(
                "window.go = () => {{ window.w = open({}, 'z') }}",
                json!(popup)
            ),
        );
        b.get(
            0,
            &format!(
                "{{ const f = document.createElement('iframe'); f.src = {}; document.body.append(f) }} 1",
                json!(frame)
            ),
        );
        b.until(0, "!!frames[0]?.go");
        b.get(0, "frames[0].go(); 1");
        b.until(1, "location.pathname === '/p'");
        assert_eq!(
            b.get(
                1,
                "[opener === opener.top, opener.parent === opener.top, opener.closed, \
                  T(() => { opener.top.location = B + '/no' })]"
            ),
            json!([false, true, false, "SecurityError"])
        );
        b.get(1, "opener.postMessage('to the frame', '*'); 1");
        b.until(0, "frames[0].log.length > 0");
        assert_eq!(b.get(0, "log"), json!([]), "not to its page");
        // A frame of the window has no opener, and sees that of its page.
        b.get(
            1,
            "document.body.append(document.createElement('iframe')); 1",
        );
        assert_eq!(
            b.get(1, "[frames[0].opener, frames[0].top.opener === opener]"),
            json!([null, true])
        );
        // The frame goes, and its page stays.
        b.get(0, "document.querySelector('iframe').remove(); 1");
        assert_eq!(
            b.get(
                1,
                "[opener, o.closed, o.top, o.postMessage('x', '*') === undefined]"
            ),
            json!([null, true, null, true])
        );
    });
}

/// A window opens a window: each knows its own opener.
#[test]
fn windows_open_windows() {
    run(|b| {
        b.popup(&url(B, "/one", ""), "one");
        b.get(1, "open(B + '/two', 'two'); 1");
        b.until(2, "location.pathname === '/two'");
        b.get(2, "opener.opener.postMessage('from two', '*'); 1");
        b.until(0, "log.length > 0");
        assert_eq!(
            b.get(
                2,
                "[T(() => { opener.opener.location = B + '/no' }), open('', 'one') === opener]"
            ),
            json!(["SecurityError", true])
        );
        b.tabs[1] = None;
        assert_eq!(b.get(2, "opener"), json!(null));
        assert_eq!(b.group.len(), 2);
    });
}

/// `opener = null` holds for the later documents too.
#[test]
fn a_page_cuts_its_opener() {
    run(|b| {
        b.popup(&url(A, "/p", ""), "n");
        assert_eq!(b.get(1, "opener = null; opener"), json!(null));
        assert_eq!(
            b.get(0, "[w.opener, open('', 'n') === w]"),
            json!([null, true])
        );
        assert_eq!(
            b.get(1, "opener !== null"),
            json!(true),
            "open() is the opener again"
        );
        b.get(1, "opener = null; location.href = '/q'; 1");
        b.until(1, "location.pathname === '/q'");
        assert_eq!(b.get(1, "opener"), json!(null));
        assert_eq!(b.get(1, "opener = 7; opener"), json!(7));
    });
}

/// `focus()` shows the tab if the user acts in the page that asks.
#[test]
fn focus_shows_the_tab() {
    run(|b| {
        b.popup(&url(B, "/p", ""), "");
        b.shown.clear();
        b.get(1, "opener.focus(); opener.blur(); 1");
        b.turns(2);
        assert_eq!(b.shown, [0]);
        let popup = b.tabs[1].as_mut().unwrap();
        popup.set_evaluation_activation(false);
        b.get(1, "location.href = A + '/new-site'; 1");
        b.until(1, "location.pathname === '/new-site'");
        b.get(1, "opener.focus(); 1");
        b.turns(2);
        assert_eq!(b.shown, [0], "no activation");
    });
}

/// The front end drops a window that a page asked for: it is closed.
#[test]
fn a_window_that_never_opens_is_closed() {
    run(|b| {
        let page = b.tabs[0].as_mut().unwrap();
        assert_eq!(
            evaluate_json(
                page,
                "window.w = open(B, 'n'); w.postMessage('x', '*'); w.closed"
            ),
            json!(false)
        );
        drop(page.take_new_windows());
        assert_eq!(evaluate_json(page, "w.closed"), json!(true));
        // A URL that a page may not open.
        assert_eq!(
            evaluate_json(
                page,
                "window.w = open('file:///etc/hosts'); w?.closed ?? 'null'"
            ),
            json!(false)
        );
        assert_eq!(page.take_new_windows().len(), 0);
        assert_eq!(evaluate_json(page, "w.closed"), json!(true));
        assert_eq!(b.group.len(), 1);
    });
}

/// A sandbox without `allow-popups-to-escape-sandbox` gets `null`.
#[test]
fn a_sandbox_opens_no_window() {
    run(|b| {
        for (tokens, want) in [
            ("allow-scripts allow-popups", "null"),
            (
                "allow-scripts allow-popups allow-popups-to-escape-sandbox",
                "window",
            ),
        ] {
            let count = b.tabs.len();
            let frame = url(A, "/box", "window.go = () => open(B + '/p', '')");
            b.get(
                0,
                &format!(
                    "document.querySelector('iframe')?.remove(); \
                     {{ const f = document.createElement('iframe'); \
                     f.sandbox = 'allow-same-origin {tokens}'; f.src = {}; \
                     document.body.append(f) }} 1",
                    json!(frame)
                ),
            );
            b.until(0, "!!frames[0]?.go");
            assert_eq!(
                b.get(0, "frames[0].go() === null ? 'null' : 'window'"),
                json!(want),
                "{tokens}"
            );
            b.turns(3);
            assert_eq!(
                b.tabs.len() - count,
                usize::from(want == "window"),
                "{tokens}"
            );
        }
    });
}

/// A window sends messages to a page that does not run: they stop at the bound, and what
/// waits goes with the page.
#[test]
fn a_flood_of_messages_stops_at_the_bound() {
    run(|b| {
        b.popup(&url(B, "/p", ""), "");
        for _ in 0..4 {
            let page = b.tabs[1].as_mut().unwrap();
            assert_eq!(
                evaluate_json(
                    page,
                    "for (let i = 0; i < 50000; i++) opener.postMessage(i, '*'); 1"
                ),
                json!(1)
            );
            // A new document has a new budget of its own, and the room stays full.
            page.reload();
            assert!(page.wait_until_loaded(PATIENCE));
        }
        assert!(b.tabs[0].as_ref().unwrap().has_window_messages());
        b.until(0, "log.length >= 65536");
        b.turns(50);
        assert_eq!(b.get(0, "log.length"), json!(65536));
        assert!(!b.tabs[0].as_ref().unwrap().has_window_messages());
        // The room is free again.
        b.get(1, "opener.postMessage('again', '*'); 1");
        b.until(0, "log.at(-1) === 'again'");
        b.get(1, "opener.postMessage('waits', '*'); 1");
        b.tabs[0] = None;
        assert_eq!(b.group.len(), 1);
    });
}

/// A window with thousands of frames that each send a message: the numbers of the frames
/// that are gone go too.
#[test]
fn many_frames_send_messages() {
    run(|b| {
        b.popup(&url(B, "/p", ""), "");
        let mut sent = 0;
        for _ in 0..12 {
            // A runtime has a limit of realms, so each round has a new document.
            let count = b.get(
                1,
                "{ window.n = 0; for (let i = 0; i < 200; i++) { \
                 const f = document.createElement('iframe'); document.body.append(f); \
                 T(() => { f.contentWindow.eval('top.opener.postMessage(1, \"*\")'); n++ }); \
                 f.remove() } } n",
            );
            sent += count.as_u64().unwrap();
            b.get(1, "window.old = 1; location.reload(); 1");
            b.until(1, "!window.old && document.readyState === 'complete'");
        }
        assert!(sent > 2000, "{sent}");
        b.until(0, &format!("log.length === {sent}"));
    });
}

/// Without a front end with tabs everything is as before.
#[test]
fn without_tabs_there_is_no_window() {
    on_page_thread(|| {
        let mut page = new_page(Arc::new(Sites), 2, Size::new(400.0, 300.0));
        page.set_javascript(true);
        page.navigate(format!("{A}/main").parse().unwrap());
        assert!(page.wait_until_loaded(PATIENCE));
        assert_eq!(
            evaluate_json(
                &mut page,
                "[open(B), opener, closed, close() === undefined, closed, open('', 'x')]"
            ),
            json!([null, null, false, true, false, null])
        );
        assert!(!page.wants_close());
        assert_eq!(page.take_new_windows().len(), 0);
    });
}

/// The page opened the window `pay`; a frame of the page asks for that name. It reaches the
/// window only with the origin of the window or of the page. Else it gets a window of its
/// own, and `pay` keeps its page and its opener.
#[test]
fn a_frame_does_not_reach_the_windows_of_its_page() {
    on_page_thread(|| {
        let same_origin = format!("{OPENS} allow-same-origin");
        for (window, frame, sandbox, reaches) in [
            (A, B, None, false),
            (A, A, None, true),
            (B, B, None, true),
            (B, A, None, true),
            (B, C, None, false),
            (A, C, Some(&*same_origin), false),
            (A, A, Some(OPENS), false),
            (B, B, Some(OPENS), false),
            // Chrome lets this one: a departure, HTML does not.
            (A, A, Some(&*same_origin), false),
        ] {
            let what = format!("{window} {frame} {sandbox:?}");
            let mut b = Browser::new(&url(A, "/main", ""));
            b.popup(&url(window, "/pay", ""), "pay");
            let id = b.frame(0, &url(frame, "/child", ""), sandbox);
            b.in_frame(0, id, "window.v = open('', 'pay'); 1");
            assert_eq!(b.path(1), json!("/pay"), "{what}");
            assert_eq!(b.tabs.len(), if reaches { 2 } else { 3 }, "{what}");
            assert_eq!(b.get(0, "w.opener === window"), json!(!reaches), "{what}");
            b.in_frame(0, id, &format!("open('{frame}/evil', 'pay'); 1"));
            let want = if reaches { "/evil" } else { "/pay" };
            assert_eq!(b.path(1), json!(want), "{what}");
            assert_eq!(b.get(0, "w.opener === window"), json!(!reaches), "{what}");
            // A link of the frame has the same rule.
            b.in_frame(
                0,
                id,
                &format!(
                    "{{ const l = document.querySelector('a'); l.href = '{frame}/link'; \
                     l.target = 'pay'; l.click() }} 1"
                ),
            );
            let want = if reaches { "/link" } else { "/pay" };
            assert_eq!(b.path(1), json!(want), "{what}");
        }
    });
}

/// The page around a frame reaches the window that the frame opened, and the window goes to
/// the frame that opened it, also in a sandbox.
#[test]
fn a_frame_and_its_window() {
    on_page_thread(|| {
        for (frame, sandbox) in [(A, None), (B, None), (A, Some(OPENS))] {
            let what = format!("{frame} {sandbox:?}");
            let mut b = Browser::new(&url(A, "/main", ""));
            let id = b.frame(0, &url(frame, "/child", ""), sandbox);
            b.in_frame(0, id, &format!("window.w = open('{C}/pop', 'z'); 1"));
            assert_eq!(b.path(1), json!("/pop"), "{what}");
            b.in_frame(0, id, &format!("w.location = '{C}/again'; 1"));
            assert_eq!(b.path(1), json!("/again"), "{what}");
            assert_eq!(
                b.get(1, "T(() => { opener.top.location = C + '/no' })"),
                json!("SecurityError"),
                "{what}"
            );
            b.get(1, "opener.location = C + '/taken'; 1");
            b.turns(30);
            assert_eq!(
                b.in_frame(0, id, "location.pathname"),
                json!("/taken"),
                "{what}"
            );
            assert_eq!(b.path(0), json!("/main"), "{what}");
            // The page takes the window over.
            assert_eq!(b.get(0, "open('', 'z').opener === window"), json!(true));
            assert_eq!(b.tabs.len(), 2, "{what}");
        }
    });
}

/// A frame of another origin in a page with a policy opens a window without an opener and
/// without a name, and gets `null` (HTML "window open steps", 7).
#[test]
fn a_frame_in_a_page_with_a_policy() {
    run(|b| {
        b.open(&format!("{A}/x?coop=same-origin-allow-popups"));
        for (site, cut) in [(B, true), (A, false)] {
            let id = b.frame(1, &url(site, "/child", ""), None);
            let index = b.tabs.len();
            let opened = b.in_frame(1, id, &format!("open('{B}/pop', 'z{index}') !== null"));
            assert_eq!(opened, json!(!cut), "{site}");
            assert_eq!(b.path(index), json!("/pop"));
            assert_eq!(
                b.get(index, "[opener === null, name === '']"),
                json!([cut, cut]),
                "{site}"
            );
        }
    });
}

/// Only the top level of a window, or a document of the opener's origin, navigates the
/// opener: an advertisement in the window does not.
#[test]
fn a_frame_in_a_window_does_not_navigate_the_opener() {
    on_page_thread(|| {
        let same_origin = format!("{OPENS} allow-same-origin");
        for (frame, sandbox, may) in [
            (C, None, false),
            (B, None, false),
            (A, None, true),
            (A, Some(OPENS), false),
            (B, Some(OPENS), false),
            // Chrome lets this one: a departure, HTML does not.
            (A, Some(&*same_origin), false),
        ] {
            let what = format!("{frame} {sandbox:?}");
            let mut b = Browser::new(&url(A, "/main", "name = 'main'"));
            b.popup(&url(B, "/pop", ""), "pop");
            let id = b.frame(1, &url(frame, "/ad", ""), sandbox);
            let answer = b.in_frame(
                1,
                id,
                "T(() => { top.opener.location = C + '/taken' }) ?? 'ok'",
            );
            assert_eq!(
                answer,
                json!(if may { "ok" } else { "SecurityError" }),
                "{what}"
            );
            let want = if may { "/taken" } else { "/main" };
            assert_eq!(b.path(0), json!(want), "{what}");
            // Nor by its name.
            if !may {
                assert_eq!(
                    b.in_frame(1, id, "const m = open('', 'main'); m === top.opener"),
                    json!(false),
                    "{what}"
                );
            }
        }
    });
}

/// `close()` has the rule of the navigation.
#[test]
fn a_frame_closes_windows_of_its_origin() {
    on_page_thread(|| {
        // The first tab (A) opened the second (B), and that one the third (B).
        for (frame, call, closed) in [
            (C, "top.opener.close()", None),
            (B, "top.opener.close()", Some(1)),
            (A, "top.opener.close()", Some(1)),
            (C, "top.close()", None),
            (B, "top.close()", Some(2)),
            (A, "top.close()", None),
        ] {
            let mut b = Browser::new(&url(A, "/main", ""));
            b.popup(&url(B, "/one", ""), "one");
            b.get(1, "open(B + '/two', 'two'); 1");
            b.until(2, "location.pathname === '/two'");
            let id = b.frame(2, &url(frame, "/ad", ""), None);
            b.in_frame(2, id, &format!("{call}; 1"));
            b.turns(5);
            for index in 1..3 {
                assert_eq!(
                    b.tabs[index].is_none(),
                    closed == Some(index),
                    "{frame} {call} {index}"
                );
            }
        }
    });
}

/// The user goes to another site in a window that a page opened: that page does not know the
/// window any more. (In Chrome 159 `closed` stays false, and nothing else works.)
#[test]
fn the_user_leaves_the_pair() {
    run(|b| {
        b.popup(&url(B, "/attacker", "var o = opener"), "n");
        // The same site, and back: the pair stays.
        let same_site = "http://localhost:9/other".parse().unwrap();
        b.tabs[1].as_mut().unwrap().navigate(same_site);
        b.until(1, "location.pathname === '/other'");
        assert_eq!(b.get(1, "opener !== null"), json!(true));
        b.get(1, "location.href = C + '/link'; 1");
        b.until(1, "location.pathname === '/link'");
        assert!(b.tabs[1].as_mut().unwrap().go_back());
        b.until(1, "location.pathname === '/other'");
        assert_eq!(b.get(1, "[opener !== null, name]"), json!([true, "n"]));
        // A navigation of the opener does not take the place of the user's.
        let bank = "http://bank.test/login".parse().unwrap();
        b.tabs[1].as_mut().unwrap().navigate(bank);
        b.get(0, "w.location = B + '/phish'; 1");
        b.until(1, "location.host === 'bank.test'");
        assert_eq!(b.get(1, "[opener, name]"), json!([null, ""]));
        assert_eq!(b.get(0, "w.closed"), json!(true));
        b.get(0, "w.location = B + '/phish'; w.postMessage('x', '*'); 1");
        assert_eq!(b.path(1), json!("/login"));
        assert_eq!(b.get(1, "log"), json!([]));
        // Back does not join them again.
        assert!(b.tabs[1].as_mut().unwrap().go_back());
        b.until(1, "location.pathname === '/other'");
        assert_eq!(b.get(1, "opener"), json!(null));
    });
}

/// The other window restarts the navigation of the user with `reload()`: the pair is cut
/// all the same, for the window and for its opener.
#[test]
fn a_reload_does_not_keep_the_pair() {
    for (user, attacker, window) in [(1, 0, "w"), (0, 1, "o")] {
        run(move |b| {
            b.popup(&url(A, "/attacker", "var o = opener"), "n");
            let bank = "http://bank.test/slow".parse().unwrap();
            b.tabs[user].as_mut().unwrap().navigate(bank);
            for _ in 0..3 {
                b.get(attacker, &format!("{window}.location.reload(); 1"));
                b.turn();
            }
            b.until(user, "location.host === 'bank.test'");
            assert_eq!(b.get(user, "[opener, name]"), json!([null, ""]));
            b.get(
                attacker,
                &format!("T(() => {{ {window}.location = B + '/phish' }}); 1"),
            );
            assert_eq!(b.path(user), json!("/slow"));
        });
    }
}

/// The user leaves the page of the opener.
#[test]
fn the_user_leaves_the_opener() {
    run(|b| {
        b.popup(&url(B, "/p", "var o = opener"), "");
        let bank = "http://bank.test/login".parse().unwrap();
        b.tabs[0].as_mut().unwrap().navigate(bank);
        b.until(0, "location.host === 'bank.test'");
        b.get(1, "o.location = B + '/phish'; o.postMessage('x', '*'); 1");
        assert_eq!(b.path(0), json!("/login"));
        assert_eq!(b.get(0, "log"), json!([]));
    });
}

/// The `about:blank` of a new window has the origin of the page that opened it.
#[test]
fn a_blank_window_has_the_origin_of_its_opener() {
    run(|b| {
        b.get(0, "window.w = open('', 'x'); 1");
        b.turns(20);
        assert_eq!(
            b.get(
                1,
                "localStorage.k = 'v'; [location.href, origin, document.baseURI, localStorage.k]"
            ),
            json!(["about:blank", A, format!("{A}/main"), "v"])
        );
        b.get(
            1,
            "window.log = []; onmessage = e => log.push([e.data, e.origin]); 1",
        );
        b.get(0, "w.postMessage('to A', A); w.postMessage('to B', B); 1");
        b.until(1, "log.length > 0");
        b.turns(5);
        assert_eq!(b.get(1, "log"), json!([["to A", A]]));
        // Without an opener too.
        b.get(0, "open('about:blank', '', 'noopener'); 1");
        b.turns(20);
        assert_eq!(b.get(2, "[origin, opener]"), json!([A, null]));
    });
}

/// One activation shows another tab once, and stays for the rest.
#[test]
fn an_activation_shows_one_tab() {
    run(|b| {
        b.popup(&url(B, "/p", ""), "n");
        b.shown.clear();
        b.get(
            0,
            "w.focus(); setTimeout(() => { w.focus(); open('', 'n'); window.done = 1 }, 20); 1",
        );
        for tab in &mut b.tabs {
            tab.as_mut().unwrap().set_evaluation_activation(false);
        }
        b.until(0, "window.done === 1");
        b.turns(3);
        assert_eq!(b.shown, [1]);
        assert_eq!(b.get(0, "navigator.userActivation.isActive"), json!(true));
        b.tabs[0].as_mut().unwrap().set_evaluation_activation(true);
        b.get(0, "w.focus(); 1");
        b.turns(3);
        assert_eq!(b.shown, [1, 1], "a new activation");
    });
}

/// A page behind the active one gets its messages while its timers wait.
#[test]
fn messages_do_not_run_the_timers() {
    run(|b| {
        b.popup(
            &url(B, "/p", "onmessage = () => opener.postMessage(1, '*')"),
            "",
        );
        let popup = b.tabs[1].as_mut().unwrap();
        popup.set_evaluation_activation(false);
        evaluate_json(popup, "window.n = 0; setInterval(() => n++, 1); 1");
        for round in 1..=20 {
            b.get(0, "w.postMessage('x', '*'); 1");
            std::thread::sleep(Duration::from_millis(2));
            let popup = b.tabs[1].as_mut().unwrap();
            popup.pump_without_timers();
            assert_eq!(evaluate_json(popup, "[log.length, n]"), json!([round, 0]));
        }
        b.tabs[1].as_mut().unwrap().pump();
        assert_ne!(b.get(1, "n"), json!(0));
    });
}
