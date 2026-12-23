//! The `Referer` header of requests and `document.referrer` of pages. swb sends the
//! header on macOS only.
#![cfg(target_os = "macos")]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{center, new_page, node, on_page_thread, pump_for, value};
use swb_engine::{Modifiers, MouseButton, Page, Size};
use swb_net::{
    Fetcher, Headers, NetError, ReferrerPolicy, ReferrerSource, Request, Response, referrer_for,
};

const PAGE: &str = "https://a.test/dir/page?q=1";

/// Notes the referrer of each request by its URL.
#[derive(Default)]
struct Site {
    pages: BTreeMap<&'static str, (&'static str, &'static str)>,
    seen: Mutex<BTreeMap<String, String>>,
}

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let referrer = match &request.referrer {
            ReferrerSource::Url(source) => {
                let policy = request.referrer_policy.unwrap_or_default();
                referrer_for(source, policy, &request.url).unwrap_or_default()
            }
            ReferrerSource::Nothing => String::new(),
            ReferrerSource::Client => "unsigned".to_owned(),
        };
        let url = request.url.to_string();
        let (body, policy) = self.pages.get(url.as_str()).copied().unwrap_or(("", ""));
        self.seen.lock().unwrap().insert(url, referrer);
        let mut headers = Headers::default();
        headers.append("content-type", "text/html");
        headers.append("access-control-allow-origin", "*");
        headers.append("referrer-policy", policy);
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: body.as_bytes().to_vec(),
            redirected: false,
        })
    }
}

fn open(
    html: &'static str,
    policy: &'static str,
    more: &[(&'static str, &'static str)],
) -> (Page, Arc<Site>) {
    open_with(html, policy, more, true)
}

fn open_with(
    html: &'static str,
    policy: &'static str,
    more: &[(&'static str, &'static str)],
    javascript: bool,
) -> (Page, Arc<Site>) {
    let mut site = Site::default();
    site.pages.insert(PAGE, (html, policy));
    for (url, html) in more {
        site.pages.insert(url, (html, ""));
    }
    let site = Arc::new(site);
    let fetcher = Arc::clone(&site) as Arc<dyn Fetcher>;
    let mut page = new_page(fetcher, 2, Size::new(400.0, 300.0));
    page.set_javascript(javascript);
    page.navigate(PAGE.parse().unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    pump_for(&mut page, Duration::from_millis(60));
    (page, site)
}

impl Site {
    fn of(&self, url: &str) -> String {
        let seen = self.seen.lock().unwrap();
        seen.get(url)
            .cloned()
            .unwrap_or_else(|| panic!("no request for {url}"))
    }
}

fn click(page: &mut Page, id: &str) {
    let element = node(page, id);
    let (x, y) = center(page.element_box(element).unwrap());
    page.mouse_move(x, y);
    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
    page.mouse_up(x, y, MouseButton::Primary);
    pump_for(page, Duration::from_millis(60));
}

#[test]
fn subresources_name_the_document() {
    on_page_thread(|| {
        let html = "<head><link rel=stylesheet href=/s.css></head>\
            <img src=/own.png><img src=https://b.test/other.png>\
            <img src=https://b.test/none.png referrerpolicy=no-referrer>\
            <img src=https://b.test/all.png referrerpolicy=unsafe-url>\
            <script src=https://b.test/s.js></script>\
            <iframe src=https://b.test/frame></iframe>\
            <iframe src=https://b.test/quiet referrerpolicy=no-referrer></iframe>\
            <script>fetch('/api'); fetch('/hidden', {referrerPolicy: 'no-referrer'}); \
            fetch('/empty', {referrer: ''}); fetch('/as', {referrer: '/other'}); \
            fetch('/forged', {referrer: 'https://bank.test/account'}); \
            const x = new XMLHttpRequest(); x.open('GET', 'https://b.test/xhr'); x.send();</script>";
        let frame =
            "<img src=/in-frame.png><script>parent.postMessage(document.referrer, '*')</script>";
        let (_, site) = open(html, "", &[("https://b.test/frame", frame)]);
        let origin = "https://a.test/";
        for (url, expected) in [
            (PAGE, "unsigned"),
            ("https://a.test/s.css", PAGE),
            ("https://a.test/own.png", PAGE),
            ("https://b.test/other.png", origin),
            ("https://b.test/none.png", ""),
            ("https://b.test/all.png", PAGE),
            ("https://b.test/s.js", origin),
            ("https://b.test/frame", origin),
            ("https://b.test/quiet", ""),
            ("https://b.test/in-frame.png", "https://b.test/frame"),
            ("https://a.test/api", PAGE),
            ("https://a.test/hidden", ""),
            ("https://a.test/empty", ""),
            ("https://a.test/as", "https://a.test/other"),
            ("https://a.test/forged", PAGE),
            ("https://b.test/xhr", origin),
        ] {
            assert_eq!(site.of(url), expected, "{url}");
        }
    });
}

#[test]
fn the_policy_of_the_document_rules_its_requests() {
    on_page_thread(|| {
        let img = "<img src=https://b.test/i.png><iframe srcdoc='<img src=https://b.test/j.png>'></iframe>";
        let meta = "<head><meta name=referrer content=never></head><img src=https://b.test/i.png>";
        let body = "<p>text</p><meta name=referrer content=origin><img src=https://b.test/i.png>";
        for (html, policy, expected) in [
            (body, "unsafe-url", "https://a.test/"),
            (img, "no-referrer", ""),
            (img, "unsafe-url", PAGE),
            (meta, "unsafe-url", ""),
        ] {
            // Without scripts, the constructor of the document starts the loads.
            for javascript in [true, false] {
                let (_, site) = open_with(html, policy, &[], javascript);
                let case = format!("{policy}, scripts: {javascript}");
                assert_eq!(site.of("https://b.test/i.png"), expected, "{case}");
                if html == img {
                    assert_eq!(site.of("https://b.test/j.png"), expected, "{case}, srcdoc");
                }
            }
        }
    });
}

#[test]
fn a_page_knows_where_the_user_came_from() {
    on_page_thread(|| {
        let html = "<a id=own href=/next>next page</a><br>\
            <a id=other href=https://b.test/next>other site</a><br>\
            <a id=quiet href=https://b.test/next rel='x noreferrer'>quiet</a>\
            <form action=/search><input name=q></form>";
        for (step, url, expected) in [
            ("own", "https://a.test/next", PAGE),
            ("other", "https://b.test/next", "https://a.test/"),
            ("quiet", "https://b.test/next", ""),
            (
                "document.forms[0].submit()",
                "https://a.test/search?q=",
                PAGE,
            ),
            ("location = '/next'", "https://a.test/next", PAGE),
            (
                "document.getElementById('quiet').click()",
                "https://b.test/next",
                "",
            ),
        ] {
            let (mut page, site) = open(html, "", &[]);
            assert_eq!(value(&mut page, "document.referrer"), "\"\"");
            if step.contains(['(', '=']) {
                value(&mut page, &format!("{step}; 1"));
            } else {
                click(&mut page, step);
            }
            assert!(page.wait_until_loaded(Duration::from_secs(20)));
            pump_for(&mut page, Duration::from_millis(60));
            assert_eq!(page.url().unwrap().as_str(), url, "{step}");
            assert_eq!(site.of(url), expected, "{step}");
            assert_eq!(
                value(&mut page, "document.referrer"),
                format!("{expected:?}"),
                "{step}"
            );
            // The same again for a reload.
            page.reload();
            assert!(page.wait_until_loaded(Duration::from_secs(20)));
            assert_eq!(site.of(url), expected, "{step}, reload");
        }
    });
}

#[test]
fn a_typed_address_names_nobody() {
    on_page_thread(|| {
        let (mut page, site) = open("", "unsafe-url", &[]);
        page.navigate("https://b.test/typed".parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        assert_eq!(site.of("https://b.test/typed"), "unsigned");
        assert_eq!(value(&mut page, "document.referrer"), "\"\"");
        assert_eq!(
            ReferrerPolicy::default(),
            ReferrerPolicy::StrictOriginWhenCrossOrigin
        );
    });
}
