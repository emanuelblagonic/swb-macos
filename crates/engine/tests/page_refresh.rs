//! The declarative refresh of the top-level document (M25 step 1, ADR 0064) where no probe
//! can look: the bounds. A page that refreshes itself without a delay, and two pages that
//! refresh each other, load 64 times in 10 s of page time and then stay, on the virtual clock
//! too, where the page time stands still; the headless wait for the load does not wait for a
//! refresh; the `Referer` of the refreshed request is the refreshing page, and it has no
//! `Sec-Fetch-User`, also after a click. The values of
//! Chromium 148 are in `crates/automation/tests/referrer_probe.rs` (cases `refresh-*`).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swb_engine::{ClockMode, MAX_NAVIGATIONS, Page, PageClock, Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

use common::{new_page, on_page_thread};

/// A request that the server got: (path, `Referer`, `Sec-Fetch-User`).
type Logged = (String, Option<String>, Option<String>);

/// A server whose pages come from `answer`: (body, `Refresh` header); it logs the requests.
struct Site {
    answer: fn(&str) -> (String, Option<String>),
    requests: Mutex<Vec<Logged>>,
}

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let path = request.url.path().to_owned();
        let headers = request.computed_headers();
        let header = |wanted: &str| {
            headers
                .iter()
                .find_map(|(name, value)| (*name == wanted).then(|| value.clone()))
        };
        let (referrer, user) = (header("referer"), header("sec-fetch-user"));
        self.requests
            .lock()
            .unwrap()
            .push((path.clone(), referrer, user));
        let (body, refresh) = (self.answer)(&path);
        let mut headers = Headers::new();
        headers.append("content-type", "text/html");
        if let Some(refresh) = refresh {
            headers.append("refresh", &refresh);
        }
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: body.into_bytes(),
            redirected: false,
        })
    }
}

fn open(answer: fn(&str) -> (String, Option<String>), virtual_time: bool) -> (Page, Arc<Site>) {
    let site = Arc::new(Site {
        answer,
        requests: Mutex::new(Vec::new()),
    });
    let mut page = new_page(
        Arc::clone(&site) as Arc<dyn Fetcher>,
        2,
        Size::new(400.0, 300.0),
    );
    page.set_javascript(true);
    if virtual_time {
        page.set_clock(PageClock::new(ClockMode::Virtual, None));
    }
    page.navigate(Url::parse("http://a.test/start").unwrap());
    // The wait for the load of the first page does not wait for a refresh.
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    (page, site)
}

fn count(site: &Site) -> usize {
    site.requests.lock().unwrap().len()
}

fn loop_pages(path: &str) -> (String, Option<String>) {
    match path {
        "/start" => ("<p>start</p>".to_owned(), Some("0;url=/self".to_owned())),
        "/self" => ("<p>self</p>".to_owned(), Some("0;url=/self".to_owned())),
        _ => ("<p>x</p>".to_owned(), None),
    }
}

fn ping_pong_pages(path: &str) -> (String, Option<String>) {
    let to = |url: &str| {
        (
            format!("<meta http-equiv=refresh content='0;url={url}'><p>{path}</p>"),
            None,
        )
    };
    match path {
        "/ping" => to("/pong"),
        _ => to("/ping"),
    }
}

#[test]
fn a_page_that_refreshes_itself_without_a_delay_stops_after_the_limit() {
    for virtual_time in [false, true] {
        on_page_thread(move || {
            let (mut page, site) = open(loop_pages, virtual_time);
            page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
            // The start page, the first refresh to /self, then the limit of the top frame.
            let n = count(&site);
            assert!(
                (MAX_NAVIGATIONS..=MAX_NAVIGATIONS + 3).contains(&n),
                "{n} requests (virtual time {virtual_time})"
            );
            // Nothing runs on: the page is at rest, and more time brings no request.
            page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
            assert_eq!(count(&site), n);
        });
    }
}

#[test]
fn two_pages_that_refresh_each_other_stop_after_the_limit() {
    for virtual_time in [false, true] {
        on_page_thread(move || {
            let site = Arc::new(Site {
                answer: ping_pong_pages,
                requests: Mutex::new(Vec::new()),
            });
            let mut page = new_page(
                Arc::clone(&site) as Arc<dyn Fetcher>,
                2,
                Size::new(400.0, 300.0),
            );
            if virtual_time {
                page.set_clock(PageClock::new(ClockMode::Virtual, None));
            }
            page.navigate(Url::parse("http://a.test/ping").unwrap());
            assert!(page.wait_until_loaded(Duration::from_secs(20)));
            page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
            let n = count(&site);
            assert!(
                (MAX_NAVIGATIONS..=MAX_NAVIGATIONS + 3).contains(&n),
                "{n} requests (virtual time {virtual_time})"
            );
            page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
            assert_eq!(count(&site), n);
        });
    }
}

fn once_pages(path: &str) -> (String, Option<String>) {
    match path {
        "/start" => ("<p>start</p>".to_owned(), Some("1;url=/next".to_owned())),
        _ => ("<p>next</p>".to_owned(), None),
    }
}

#[test]
fn a_refresh_carries_the_referrer_of_the_page_and_the_wait_for_load_does_not_wait() {
    on_page_thread(|| {
        let (mut page, site) = open(once_pages, true);
        // The load of the start page ended; its refresh is a second away.
        assert_eq!(count(&site), 1);
        page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
        let requests = site.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].0, "/next");
        assert_eq!(requests[1].1.as_deref(), Some("http://a.test/start"));
        assert_eq!(
            page.url().map(ToString::to_string).as_deref(),
            Some("http://a.test/next")
        );
    });
}

/// Fetch Metadata: a timer starts the refresh, so its request has no `Sec-Fetch-User`, also
/// within the transient activation of a click (the spec; the probe tool's `evaluate` gives
/// every page an activation, so Chromium could not be measured).
#[test]
fn a_refresh_after_a_click_is_not_a_user_navigation() {
    on_page_thread(|| {
        let site = Arc::new(Site {
            answer: once_pages,
            requests: Mutex::new(Vec::new()),
        });
        let mut page = new_page(
            Arc::clone(&site) as Arc<dyn Fetcher>,
            2,
            Size::new(400.0, 300.0),
        );
        page.set_clock(PageClock::new(ClockMode::Virtual, None));
        // Fetch Metadata goes to potentially trustworthy URLs only.
        page.navigate(Url::parse("http://localhost/start").unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        page.click(10.0, 10.0);
        page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
        let requests = site.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        // The user's navigation to the start page.
        assert_eq!(requests[0].2.as_deref(), Some("?1"));
        assert_eq!(requests[1].0, "/next");
        assert_eq!(requests[1].2, None);
    });
}

#[test]
fn a_user_navigation_ends_the_refresh() {
    on_page_thread(|| {
        let (mut page, site) = open(once_pages, true);
        page.navigate(Url::parse("http://a.test/other").unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        page.run_event_loop(Duration::from_secs(3), Duration::from_secs(20));
        let paths: Vec<String> = site
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.0.clone())
            .collect();
        assert_eq!(paths, ["/start", "/other"]);
    });
}
