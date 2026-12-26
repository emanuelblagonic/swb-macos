//! A zoom while a document loads (M24 step 6a fix, ADR 0063 section 3).
//!
//! Chromium commits a navigation when the response head arrives: a zoom key
//! during the wait for the rest of the body zooms the new host (case
//! `load-parts` of `tools/probes/zoom-chromium.json`), and a zoom during the
//! wait for the head zooms the page that is shown (`load-late-headers`).
//! The answers of Chromium 148 (three equal runs each) are in
//! `tests/data/zoom-loading.json`. The fetcher here notes the head of the
//! navigation to the second host as the network fetcher does (`HeadSeen`)
//! and then holds the body, or holds the head, until the test releases it.
//!
//! Measured in Chromium: `zoom_during_the_body_goes_to_the_new_host` (`load-parts`) and
//! `zoom_during_the_wait_for_the_head_goes_to_the_shown_host` (`load-late-headers`).
//! swb's own choice, not measured: the shown page keeps its zoom and layout
//! while the head is in; the tests of the same host, of Stop and of a new
//! navigation after the head.

#![allow(clippy::unwrap_used)]

mod common;
use common::{answer, on_page_thread};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swb_engine::{FontContext, Key, LoadState, Modifiers, Page, PageConfig, Size, Url, ZoomHosts};
use swb_net::{Fetcher, NetError, Request, Response};

/// The hold of `b.html`: true when the test has released it.
type Hold = Arc<(Mutex<bool>, Condvar)>;

const A: &str = "http://127.0.0.1:8001/a.html";
const B: &str = "http://localhost:8001/b.html";

/// Serves `a.html` at once and `b.html` held until [`Gate::release`], with
/// or without its head noted first.
struct Gate {
    /// True: the head of `b.html` is noted before the hold.
    head_first: bool,
    /// Set when the hold of the first request of `b.html` starts.
    holding: Arc<AtomicBool>,
    open: Hold,
}

impl Gate {
    fn release(open: &(Mutex<bool>, Condvar)) {
        *open.0.lock().unwrap() = true;
        open.1.notify_all();
    }
}

impl Fetcher for Gate {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let held = request.url.path() == "/b.html" && request.head_seen.is_some();
        if held {
            let seen = request.head_seen.as_ref().unwrap();
            if self.head_first {
                seen.note_url(&request.url);
            }
            self.holding.store(true, Ordering::SeqCst);
            let (lock, cv) = &*self.open;
            let (opened, _) = cv
                .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(30), |open| !*open)
                .unwrap();
            drop(opened);
            seen.note_url(&request.url);
        }
        Ok(common::html_response(request, 200, b"<p>page</p>".to_vec()))
    }
}

fn open(head_first: bool) -> (Page, Arc<AtomicBool>, Hold) {
    let holding = Arc::new(AtomicBool::new(false));
    let open = Arc::new((Mutex::new(false), Condvar::new()));
    let gate = Gate {
        head_first,
        holding: Arc::clone(&holding),
        open: Arc::clone(&open),
    };
    let config = PageConfig {
        fetcher: Arc::new(gate),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let mut page = Page::new(
        config,
        FontContext::for_tests(),
        Size::new(1280.0, 800.0),
        1.0,
    );
    page.set_javascript(true);
    page.navigate(Url::parse(A).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    (page, holding, open)
}

fn zoom_in(page: &mut Page, times: usize) {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let key = Key::Character("=".to_owned());
    for _ in 0..times {
        page.browser_key_down(&key, ctrl, false);
        page.key_up(&key, ctrl);
    }
}

fn wait_for(flag: &AtomicBool) {
    let start = Instant::now();
    while !flag.load(Ordering::SeqCst) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the request did not start"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn data(case: &str) -> Value {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zoom-loading.json"),
    )
    .unwrap();
    serde_json::from_str::<Value>(&text).unwrap()[case].clone()
}

fn want(case: &Value, key: &str) -> f64 {
    case[key].as_f64().unwrap()
}

/// The zoom after the load of `B`, after its reload and after Back to `A`.
fn load_reload_back(page: &mut Page) -> [f64; 3] {
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    let loaded = page.zoom();
    page.reload();
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    let reloaded = page.zoom();
    assert!(page.go_back());
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    [loaded, reloaded, page.zoom()]
}

#[test]
fn zoom_during_the_body_goes_to_the_new_host() {
    on_page_thread(|| {
        let case = data("load-parts");
        let (mut page, holding, hold) = open(true);
        page.navigate(Url::parse(B).unwrap());
        wait_for(&holding);
        assert_eq!(page.load_state(), LoadState::LoadingDocument);
        zoom_in(&mut page, 3);
        assert_eq!(page.zoom(), want(&case, "during_wait"));
        // The shown page (still A) keeps its own zoom, layout and scale: input
        // maps with `shown_zoom` (swb's choice; Chromium has committed B).
        assert_eq!(page.shown_zoom(), 1.0);
        assert_eq!(
            answer(&mut page, "[innerWidth, devicePixelRatio]"),
            json!([1280, 1])
        );
        Gate::release(&hold);
        let got = load_reload_back(&mut page);
        assert_eq!(
            got,
            [
                want(&case, "after_load"),
                want(&case, "after_reload"),
                want(&case, "after_back_to_a")
            ]
        );
    });
}

#[test]
fn zoom_during_the_wait_for_the_head_goes_to_the_shown_host() {
    on_page_thread(|| {
        let case = data("load-late-headers");
        let (mut page, holding, hold) = open(false);
        page.navigate(Url::parse(B).unwrap());
        wait_for(&holding);
        zoom_in(&mut page, 3);
        assert_eq!(page.zoom(), 1.5);
        Gate::release(&hold);
        let got = load_reload_back(&mut page);
        assert_eq!(
            got,
            [
                want(&case, "after_load"),
                want(&case, "after_reload"),
                want(&case, "after_back_to_a")
            ]
        );
    });
}

/// Pages that share their zooms (the tabs of the macOS window): what another
/// page made of the shown host's zoom goes to the shown page, also while the
/// head of a navigation to another host is in.
#[test]
fn the_zoom_from_another_page_goes_to_the_shown_page() {
    on_page_thread(|| {
        let (mut page, holding, hold) = open(true);
        let hosts = ZoomHosts::default();
        page.share_zooms(hosts.clone());
        page.navigate(Url::parse(B).unwrap());
        wait_for(&holding);
        zoom_in(&mut page, 2);
        assert_eq!((page.zoom(), page.shown_zoom()), (1.25, 1.0));
        let mut zooms = hosts.to_map();
        zooms.insert("127.0.0.1".to_owned(), 1.5);
        hosts.replace(zooms);
        page.refresh_zoom();
        assert_eq!((page.zoom(), page.shown_zoom()), (1.25, 1.5));
        Gate::release(&hold);
        assert!(page.wait_until_loaded(Duration::from_secs(30)));
        assert_eq!((page.zoom(), page.shown_zoom()), (1.25, 1.25));
    });
}

const C: &str = "http://example.org:8001/c.html";

/// Swb's choice (not measured): a navigation to the shown host takes the old
/// path, the zoom stays on the host and the shown page.
#[test]
fn zoom_during_a_navigation_to_the_same_host_zooms_the_shown_page() {
    on_page_thread(|| {
        let (mut page, holding, hold) = open(true);
        page.navigate(Url::parse("http://127.0.0.1:8001/b.html").unwrap());
        wait_for(&holding);
        zoom_in(&mut page, 1);
        assert_eq!((page.zoom(), page.shown_zoom()), (1.1, 1.1));
        Gate::release(&hold);
        assert!(page.wait_until_loaded(Duration::from_secs(30)));
        assert_eq!(page.zoom(), 1.1);
    });
}

/// Swb's choice (not measured): after Stop, or a new navigation to a third
/// host C, after B's head, B keeps the zoom of the head window, C starts at
/// its own zoom and A is unchanged.
#[test]
fn the_zoom_of_the_head_window_stays_with_the_new_host() {
    on_page_thread(|| {
        for stop in [true, false] {
            let (mut page, holding, hold) = open(true);
            page.navigate(Url::parse(B).unwrap());
            wait_for(&holding);
            zoom_in(&mut page, 2);
            assert_eq!((page.zoom(), page.shown_zoom()), (1.25, 1.0));
            if stop {
                page.stop();
                assert_eq!((page.zoom(), page.shown_zoom()), (1.0, 1.0));
            } else {
                page.navigate(Url::parse(C).unwrap());
                assert!(page.wait_until_loaded(Duration::from_secs(30)));
                assert_eq!(page.zoom(), 1.0, "C starts at its own zoom");
            }
            Gate::release(&hold);
            page.navigate(Url::parse(B).unwrap());
            assert!(page.wait_until_loaded(Duration::from_secs(30)));
            assert_eq!(page.zoom(), 1.25, "B keeps the zoom (stop: {stop})");
            assert!(page.go_back());
            assert!(page.wait_until_loaded(Duration::from_secs(30)));
            assert_eq!(
                page.zoom(),
                1.0,
                "the host before B is unchanged (stop: {stop})"
            );
        }
    });
}
