//! A page with the HTTP cache (ADR 0172): which loads reach the server. The
//! expected requests are Chromium 159's for the same steps. The rules of the
//! cache itself have their tests in `swb-net`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use swb_engine::{FrameId, Page, Size, Url};
use swb_net::{CacheLimits, HttpCache, NetworkFetcher};

mod common;
use common::{new_page, on_page_thread, settle, until, value};

/// A site on 127.0.0.1. The query of a URL is its `Cache-Control`; the file
/// name decides the body.
struct Site {
    address: SocketAddr,
    /// The path without the query, and the `Cache-Control` of the request.
    seen: Arc<Mutex<Vec<String>>>,
}

const PAGE: &str = "<!DOCTYPE html><link rel=stylesheet href='a.css?max-age=1000'>\
    <link rel=stylesheet href='n.css'><script src='b.js?max-age=1000'></script><p>x</p>";

fn body(path: &str) -> (&'static str, String) {
    let name = path.split('?').next().unwrap();
    match name.rsplit('.').next().unwrap() {
        "css" => ("text/css", "p { color: rgb(1, 2, 3) }".to_owned()),
        "js" => (
            "text/javascript",
            "globalThis.n=(globalThis.n||0)+1".to_owned(),
        ),
        "svg" => (
            "image/svg+xml",
            "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>".to_owned(),
        ),
        "html" => ("text/html", PAGE.to_owned()),
        "frames" => (
            "text/html",
            format!(
                "<!DOCTYPE html><style>*{{margin:0;border:0}}</style><iframe src='link'></iframe>{}",
                if name == "/slow.frames" {
                    "<img src='slow.png?no-store'>"
                } else {
                    ""
                }
            ),
        ),
        _ if name.starts_with("/frame-") => (
            "text/html",
            format!(
                "<!DOCTYPE html><iframe id=f name=g></iframe><script>{};f.onload=()=>{{\
                 const l=document.createElement('link');l.rel='stylesheet';\
                 l.href='late.css?max-age=1000';document.head.append(l)}}</script>",
                match name {
                    "/frame-src" => "f.src='other'",
                    "/frame-location" => "f.contentWindow.location='other'",
                    "/frame-link" =>
                        "const a=document.createElement('a');a.target='g';a.href='other';\
                         document.body.append(a);a.click()",
                    _ =>
                        "const m=document.createElement('form');m.target='g';m.action='other';\
                         document.body.append(m);m.submit()",
                }
            ),
        ),
        _ if name == "/link" => (
            "text/html",
            "<!DOCTYPE html><a href='other' style='display:block;height:140px'>x</a>".to_owned(),
        ),
        _ => ("text/html", "<!DOCTYPE html><p>empty</p>".to_owned()),
    }
}

fn answer(head: &str) -> (String, String) {
    let path = head.split(' ').nth(1).unwrap_or("/").to_owned();
    let header = |name: &str| {
        head.lines()
            .filter_map(|line| line.split_once(": "))
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.to_owned())
    };
    let control = header("cache-control").unwrap_or_default();
    let line = format!("{} {control}", path.split('?').next().unwrap());
    let (kind, body) = body(&path);
    let policy = path.split_once('?').map(|(_, policy)| policy);
    let policy = policy.map_or(String::new(), |p| format!("Cache-Control: {p}\r\n"));
    let policy = if path.contains("open") {
        format!("{policy}Access-Control-Allow-Origin: *\r\n")
    } else {
        policy
    };
    let response = if header("if-none-match").is_some() {
        format!("HTTP/1.1 304 Not Modified\r\nConnection: close\r\n{policy}\r\n")
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             ETag: \"t\"\r\nConnection: close\r\n{policy}\r\n{body}",
            body.len()
        )
    };
    (line.trim_end().to_owned(), response)
}

impl Site {
    fn start() -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let log = Arc::clone(&log);
                std::thread::spawn(move || {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n")
                        && stream.read(&mut byte).is_ok_and(|n| n > 0)
                    {
                        head.push(byte[0]);
                    }
                    let (line, response) = answer(&String::from_utf8_lossy(&head));
                    let slow = response.contains("no-store") && line.contains("slow");
                    log.lock().unwrap().push(line);
                    // Long enough that two requests at once overlap.
                    std::thread::sleep(Duration::from_millis(if slow { 1500 } else { 50 }));
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });
        Site { address, seen }
    }

    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}/{path}", self.address)).unwrap()
    }

    /// The requests since the last call, sorted.
    fn requests(&self) -> Vec<String> {
        let mut seen = std::mem::take(&mut *self.seen.lock().unwrap());
        seen.sort();
        seen
    }
}

fn caching_page() -> Page {
    let cache = Arc::new(HttpCache::new(CacheLimits::default()));
    let fetcher = NetworkFetcher::new().with_cache(cache);
    let mut page = new_page(Arc::new(fetcher), 4, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page
}

fn load(page: &mut Page) {
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    settle(page);
    assert_eq!(page.error(), None);
}

/// Runs the async function body `script` in the page and gives its value.
fn run(page: &mut Page, script: &str) -> String {
    value(
        page,
        &format!(
            "globalThis.out=null;(async()=>{{{script}}})()\
             .then(x=>{{out=String(x)}},e=>{{out=e.name}});0"
        ),
    );
    until(page, "out!==null", Duration::from_secs(20), |page| {
        page.run_event_loop(Duration::from_millis(20), Duration::from_secs(1));
    });
    value(page, "out").trim_matches('"').to_owned()
}

/// A stored image that came without CORS does not pass for a request with CORS
/// unless its own headers allow it (ADR 0176).
#[test]
fn a_stored_image_and_crossorigin() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("empty"));
        load(&mut page);
        site.requests();
        let steps = |file: &str| {
            format!(
                "const u='http://localhost:'+location.port+'/{file}?max-age=1000';const out=[];\
                 for(const c of [null,'',null])out.push(await new Promise(r=>{{const i=new Image();\
                 i.crossOrigin=c;i.onload=()=>r('load');i.onerror=()=>r('error');i.src=u}}));\
                 return out.join(' ')"
            )
        };
        assert_eq!(run(&mut page, &steps("closed.svg")), "load error load");
        assert_eq!(site.requests(), ["/closed.svg"]);
        assert_eq!(run(&mut page, &steps("open.svg")), "load load load");
        assert_eq!(site.requests(), ["/open.svg"]);
    });
}

#[test]
fn navigation_reload_and_history() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("page.html?max-age=1000"));
        load(&mut page);
        assert_eq!(site.requests(), ["/a.css", "/b.js", "/n.css", "/page.html"]);
        // The same URL: what is fresh stays, the rest is validated.
        page.navigate(site.url("page.html?max-age=1000"));
        load(&mut page);
        assert_eq!(site.requests(), ["/n.css"]);
        // A reload validates the document only.
        page.reload();
        load(&mut page);
        assert_eq!(site.requests(), ["/n.css", "/page.html max-age=0"]);
        value(&mut page, "location.reload();0");
        until(
            &mut page,
            "document.readyState=='complete'",
            Duration::from_secs(20),
            |page| {
                page.run_event_loop(Duration::from_millis(20), Duration::from_secs(1));
            },
        );
        load(&mut page);
        assert_eq!(site.requests(), ["/n.css", "/page.html max-age=0"]);
        page.reload_around_cache();
        load(&mut page);
        assert_eq!(
            site.requests(),
            [
                "/a.css no-cache",
                "/b.js no-cache",
                "/n.css no-cache",
                "/page.html no-cache"
            ]
        );
        // The next reload is a normal one.
        page.reload();
        load(&mut page);
        assert_eq!(site.requests(), ["/n.css", "/page.html max-age=0"]);
        // Back asks for nothing.
        page.navigate(site.url("other"));
        load(&mut page);
        assert_eq!(site.requests(), ["/other"]);
        assert!(page.go_back());
        load(&mut page);
        assert_eq!(site.requests(), [] as [String; 0]);
        assert_eq!(
            value(
                &mut page,
                "getComputedStyle(document.querySelector('p')).color"
            ),
            "\"rgb(1, 2, 3)\""
        );
        // After `load` the normal rules are back.
        assert_eq!(
            run(&mut page, "return (await fetch('n.css')).status"),
            "200"
        );
        assert_eq!(site.requests(), ["/n.css"]);
    });
}

/// A page that goes away before its `load` leaves its cache mode behind.
#[test]
fn a_navigation_during_a_reload_follows_the_normal_rules() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("other?max-age=1000"));
        load(&mut page);
        page.navigate(site.url("page.html"));
        load(&mut page);
        for stop in [false, true] {
            site.requests();
            page.reload_around_cache();
            // The document is there, and its sheets are not.
            until(
                &mut page,
                "document.readyState=='loading'",
                Duration::from_secs(20),
                |page| {
                    page.run_event_loop(Duration::from_millis(1), Duration::from_millis(5));
                },
            );
            if stop {
                page.stop();
            }
            site.requests();
            page.navigate(site.url("other?max-age=1000"));
            load(&mut page);
            assert!(!site.requests().iter().any(|r| r.starts_with("/other")));
            page.navigate(site.url("page.html"));
            load(&mut page);
        }
    });
}

/// One turn of the window: the network, then a layout.
fn turn(page: &mut Page) {
    page.process_network();
    page.run_event_loop(Duration::from_millis(1), Duration::from_millis(5));
    page.update_layout();
}

/// Turns until `done`.
fn turns(page: &mut Page, done: impl Fn(&Page) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        turn(page);
        if done(page) {
            return;
        }
        assert!(Instant::now() < end);
    }
}

/// Clicks the link that fills the frame of the page.
fn click_in_frame(page: &mut Page) {
    turns(page, |page| {
        let frames = page.frame_children(FrameId::TOP);
        let doc = frames.first().and_then(|&f| page.frame_document(f));
        doc.is_some_and(|doc| doc.url().path() == "/link" && doc.fragments().is_some())
    });
    page.click(50.0, 50.0);
}

/// Without scripts there is no `load` event: the end of the loads ends the
/// special rules of a reload or a traversal.
#[test]
fn a_page_without_scripts_goes_back_to_the_normal_rules() {
    let site = Site::start();
    let mut page = caching_page();
    page.set_javascript(false);
    let finish = |page: &mut Page| turns(page, |page| !page.is_loading());
    page.navigate(site.url("x.frames"));
    finish(&mut page);
    click_in_frame(&mut page);
    finish(&mut page);
    assert_eq!(site.requests(), ["/link", "/other", "/x.frames"]);
    page.navigate(site.url("empty"));
    finish(&mut page);
    site.requests();
    assert!(page.go_back());
    finish(&mut page);
    assert_eq!(site.requests(), [] as [String; 0]);
    // `/other` says nothing about its freshness: the server is asked.
    click_in_frame(&mut page);
    finish(&mut page);
    assert_eq!(site.requests(), ["/other"]);
    page.reload_around_cache();
    finish(&mut page);
    assert_eq!(site.requests(), ["/link no-cache", "/x.frames no-cache"]);
    click_in_frame(&mut page);
    finish(&mut page);
    assert_eq!(site.requests(), ["/other"]);
}

/// The `load` of the page waits for an image; a link in a frame does not wait.
#[test]
fn a_link_in_a_frame_before_the_load_of_the_page() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("slow.frames"));
        load(&mut page);
        click_in_frame(&mut page);
        load(&mut page);
        page.navigate(site.url("empty"));
        load(&mut page);
        site.requests();
        assert!(page.go_back());
        click_in_frame(&mut page);
        turns(&mut page, |_| {
            site.seen.lock().unwrap().contains(&"/other".to_owned())
        });
        assert!(page.is_loading(), "the image is slow");
    });
}

/// A script that navigates a frame during the load is a part of that load, also
/// for what the page loads after the frame.
#[test]
fn a_script_in_a_frame_does_not_end_a_reload() {
    on_page_thread(|| {
        for path in ["frame-src", "frame-location", "frame-link", "frame-form"] {
            let site = Site::start();
            let mut page = caching_page();
            page.navigate(site.url(path));
            load(&mut page);
            assert!(site.requests().contains(&"/late.css".to_owned()), "{path}");
            page.reload_around_cache();
            load(&mut page);
            let requests = site.requests();
            for name in ["/other no-cache", "/late.css no-cache"] {
                assert!(requests.contains(&name.to_owned()), "{path} {requests:?}");
            }
        }
    });
}

#[test]
fn the_cache_modes_of_fetch() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("empty"));
        load(&mut page);
        site.requests();
        let mut get = |path: &str, mode: &str| {
            let status = run(
                &mut page,
                &format!(
                    "return (await fetch('{path}',{{cache:'{mode}',mode:'same-origin'}})).status"
                ),
            );
            (status, site.requests().join(","))
        };
        let expect = |status: &str, requests: &str| (status.to_owned(), requests.to_owned());
        let url = "x.js?max-age=1000";
        assert_eq!(get(url, "only-if-cached"), expect("TypeError", ""));
        assert_eq!(get(url, "no-store"), expect("200", "/x.js no-cache"));
        assert_eq!(get(url, "default"), expect("200", "/x.js"));
        assert_eq!(get(url, "default"), expect("200", ""));
        assert_eq!(get(url, "reload"), expect("200", "/x.js no-cache"));
        assert_eq!(get(url, "no-cache"), expect("200", "/x.js max-age=0"));
        assert_eq!(get(url, "only-if-cached"), expect("200", ""));
        assert_eq!(get("y.js", "default"), expect("200", "/y.js"));
        assert_eq!(get("y.js", "force-cache"), expect("200", ""));
    });
}

/// A module takes no download of another mode: nobody can read a script of
/// another origin without its header. Measured: the script with `crossorigin`
/// and the module share one request.
#[test]
fn modules_and_scripts_of_another_origin() {
    on_page_thread(|| {
        let (site, other) = (Site::start(), Site::start());
        let mut page = caching_page();
        page.navigate(site.url("empty"));
        load(&mut page);
        let mut both = |crossorigin: &str, name: &str| {
            let result = run(
                &mut page,
                &format!(
                    "const u='{}';const e=document.createElement('script');{crossorigin}\
                     const s=new Promise(r=>{{e.onload=()=>r('load');e.onerror=()=>r('error')}});\
                     e.src=u;document.head.append(e);\
                     const m=import(u).then(()=>'module',e=>e.name);return [await s,await m]",
                    other.url(name)
                ),
            );
            (result, other.requests().len())
        };
        let expect = |result: &str, count: usize| (result.to_owned(), count);
        let (cors, credentials) = ("e.crossOrigin='';", "e.crossOrigin='use-credentials';");
        assert_eq!(both(cors, "a.js"), expect("error,TypeError", 1));
        assert_eq!(both("", "b.js"), expect("load,TypeError", 2));
        assert_eq!(both(cors, "open-c.js"), expect("load,module", 1));
        assert_eq!(both("", "open-d.js"), expect("load,module", 2));
        // `*` is not enough for a request with credentials.
        assert_eq!(both(credentials, "open-e.js"), expect("error,module", 2));
    });
}

/// Two elements of a page that want one URL at the same time share the
/// download, also if it must not be stored; two calls of `fetch()` do not.
#[test]
fn downloads_in_flight() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("empty"));
        load(&mut page);
        site.requests();
        let two = |tag: &str, attribute: &str, url: &str| {
            format!(
                "const e=()=>new Promise((r,j)=>{{const e=document.createElement('{tag}');\
                 e.rel='stylesheet';e.onload=r;e.onerror=j;e.{attribute}='{url}';\
                 document.head.append(e)}});await Promise.all([e(),e()]);return globalThis.n"
            )
        };
        assert_eq!(run(&mut page, &two("script", "src", "s.js?no-store")), "2");
        assert_eq!(site.requests(), ["/s.js"]);
        run(&mut page, &two("link", "href", "s.css?no-store"));
        assert_eq!(site.requests(), ["/s.css"]);
        run(
            &mut page,
            "await Promise.all([fetch('f?max-age=9'),fetch('f?max-age=9')])",
        );
        assert_eq!(site.requests().len(), 2);
    });
}

/// `rel=prefetch` loads after the page, and the next page takes it.
#[test]
fn prefetch() {
    on_page_thread(|| {
        let site = Site::start();
        let mut page = caching_page();
        page.navigate(site.url("empty"));
        load(&mut page);
        site.requests();
        run(
            &mut page,
            "await new Promise((r,j)=>{const l=document.createElement('link');l.rel='prefetch';\
             l.onload=r;l.onerror=j;l.href='b.js?max-age=1000';document.head.append(l)})",
        );
        assert_eq!(site.requests(), ["/b.js"]);
        page.navigate(site.url("page.html"));
        load(&mut page);
        assert_eq!(site.requests(), ["/a.css", "/n.css", "/page.html"]);
        assert_eq!(value(&mut page, "n"), "1");
    });
}
