//! Files to save (`page/downloads.rs`): responses that are no document, and links with
//! `download`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::io::Read as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{Download, Modifiers, MouseButton, Page, Size};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{center, new_page, node, on_page_thread, pump_for, value};

const PAGE: &str = "<!DOCTYPE html><title>page</title><style>a,iframe{display:block;height:20px}</style>\
<a id=attached href='/attached'>1</a><a id=zip href='/archive.zip'>2</a>\
<a id=named href='/text' download='../notes.txt'>3</a>\
<a id=other href='http://other.test/text' download>4</a>\
<a id=data href='data:text/csv,a,b' download=table>5</a>\
<a id=empty href='/empty'>6</a><a id=missing href='/missing' download>7</a>\
<iframe id=box></iframe>";

/// A site with files.
struct Site;

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let (status, kind, disposition, body) = match request.url.path() {
            "/" => (200, "text/html", "", PAGE),
            "/attached" => (
                200,
                "text/html",
                "attachment; filename=\"a b.html\"",
                "<p>a",
            ),
            "/archive.zip" => (200, "application/zip", "", "zip"),
            "/text" => (200, "text/plain", "", "text"),
            "/feed" => (200, "application/rss+xml", "", "<rss>feed</rss>"),
            "/stall" => {
                std::thread::sleep(Duration::from_secs(3));
                (200, "text/plain", "", "late")
            }
            "/empty" => (204, "text/html", "", ""),
            "/slow.js" => {
                std::thread::sleep(Duration::from_millis(300));
                (200, "text/javascript", "", "window.slow = 'ran'")
            }
            "/top" => (
                200,
                "text/html",
                "",
                "<script>top.location = '/archive.zip'</script>",
            ),
            _ => (404, "application/zip", "", "no"),
        };
        let headers = [("content-type", kind), ("content-disposition", disposition)];
        Ok(Response {
            url: request.url.clone(),
            status,
            headers: headers
                .into_iter()
                .filter(|h| !h.1.is_empty())
                .map(|(name, value)| (name, value.to_owned()))
                .collect(),
            body: body.as_bytes().to_vec(),
            redirected: false,
        })
    }
}

fn open(javascript: bool, downloads: bool) -> Page {
    let mut page = new_page(Arc::new(Site), 2, Size::new(800.0, 600.0));
    page.set_javascript(javascript);
    page.set_takes_downloads(downloads);
    page.navigate("http://a.test/".parse().unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

fn click(page: &mut Page, id: &str) {
    let element = node(page, id);
    let (x, y) = center(page.element_box(element).unwrap());
    page.mouse_move(x, y);
    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
    page.mouse_up(x, y, MouseButton::Primary);
    pump_for(page, Duration::from_millis(60));
}

/// The names and contents of the files.
fn files(page: &mut Page) -> Vec<(String, String)> {
    let read = |download: Download| {
        let Ok(mut file) = download.open() else {
            return ("failed".to_owned(), String::new());
        };
        let mut content = String::new();
        file.body.read_to_string(&mut content).unwrap();
        (file.name, content)
    };
    page.take_downloads().into_iter().map(read).collect()
}

fn file(name: &str, content: &str) -> Vec<(String, String)> {
    vec![(name.to_owned(), content.to_owned())]
}

#[test]
fn responses_that_are_no_document_and_download_links_are_files() {
    on_page_thread(|| {
        for javascript in [false, true] {
            let mut page = open(javascript, true);
            for (id, want) in [
                ("attached", file("a b.html", "<p>a")),
                ("zip", file("archive.zip", "zip")),
                ("named", file("notes.txt", "text")),
                ("data", file("table.csv", "a,b")),
                ("missing", file("failed", "")),
                ("empty", Vec::new()),
            ] {
                click(&mut page, id);
                assert_eq!(files(&mut page), want, "{id}, scripts: {javascript}");
                assert_eq!(page.title(), "page", "{id}: the document stays");
                assert_eq!(page.url().unwrap().path(), "/", "{id}");
                assert!(!page.is_loading() && !page.can_go_back(), "{id}");
            }
            page.navigate("http://a.test/feed".parse().unwrap());
            assert!(page.wait_until_loaded(Duration::from_secs(20)));
            assert!(page.error().is_none(), "XML shows as text");
            page.navigate("http://a.test/".parse().unwrap());
            assert!(page.wait_until_loaded(Duration::from_secs(20)));
            // `download` means nothing for another origin.
            click(&mut page, "other");
            assert_eq!(files(&mut page), Vec::new());
            assert_eq!(page.url().unwrap().as_str(), "http://other.test/text");
        }
    });
}

#[test]
fn a_front_end_without_downloads_gets_none() {
    on_page_thread(|| {
        let mut page = open(true, false);
        click(&mut page, "named");
        assert_eq!(page.url().unwrap().path(), "/text");
        page.navigate("http://a.test/feed".parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        assert!(page.error().is_some(), "as before");
        page.navigate("http://a.test/archive.zip".parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        assert_eq!(page.take_downloads().len(), 0);
    });
}

#[test]
fn scripts_save_blobs_and_a_few_files_without_a_click() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(
            &mut page,
            "window.save = text => { const a = document.createElement('a'); \
             a.href = URL.createObjectURL(new Blob([text], {type: 'text/plain'})); \
             a.download = 'made'; a.click(); URL.revokeObjectURL(a.href); }; \
             save('one'); save('two'); 1",
        );
        pump_for(&mut page, Duration::from_millis(20));
        let made = files(&mut page);
        assert_eq!(
            made,
            [file("made.txt", "one"), file("made.txt", "two")].concat()
        );
        for _ in 0..4 {
            value(&mut page, "for (let k = 0; k < 9; k++) save('x'); 1");
        }
        assert_eq!(files(&mut page).len(), 8, "ten files without a click");
        click(&mut page, "zip");
        assert_eq!(files(&mut page).len(), 1);
    });
}

#[test]
fn frames_save_files_unless_their_sandbox_forbids_it() {
    on_page_thread(|| {
        let mut page = open(true, true);
        for (sandbox, count) in [("null", 1), ("''", 0), ("'allow-downloads'", 1)] {
            value(
                &mut page,
                &format!(
                    "document.querySelector('iframe').remove(); \
                     const f{count}{len} = document.createElement('iframe'); \
                     if ({sandbox} !== null) f{count}{len}.sandbox = {sandbox}; \
                     f{count}{len}.src = '/archive.zip'; document.body.append(f{count}{len}); 1",
                    len = sandbox.len()
                ),
            );
            pump_for(&mut page, Duration::from_millis(100));
            assert_eq!(files(&mut page).len(), count, "{sandbox}");
            assert!(!page.is_loading(), "{sandbox}");
        }
    });
}

#[test]
fn a_page_that_still_loads_goes_on_after_a_download() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(
            &mut page,
            "const s = document.createElement('script'); s.src = '/slow.js'; \
             window.got = fetch('/slow.js').then(r => r.text()); document.body.append(s); \
             location = '/archive.zip'; 1",
        );
        pump_for(&mut page, Duration::from_millis(100));
        assert_eq!(files(&mut page), file("archive.zip", "zip"));
        assert_eq!(page.url().unwrap().path(), "/");
        pump_for(&mut page, Duration::from_millis(700));
        assert_eq!(value(&mut page, "window.slow"), "\"ran\"");
        assert_eq!(value(&mut page, "got"), "\"window.slow = 'ran'\"");
        assert!(!page.is_loading());
    });
}

#[test]
fn a_sandboxed_frame_does_not_save_through_the_page() {
    on_page_thread(|| {
        for (more, count) in [("", 0), (" allow-downloads", 1)] {
            let mut page = open(true, true);
            value(
                &mut page,
                &format!(
                    "const f = document.createElement('iframe'); f.sandbox = \
                     'allow-scripts allow-top-navigation{more}'; f.src = '/top'; \
                     document.body.append(f); 1"
                ),
            );
            pump_for(&mut page, Duration::from_millis(200));
            assert_eq!(files(&mut page).len(), count, "{more}");
            assert_eq!(page.title(), "page");
        }
    });
}

#[test]
fn the_last_navigation_of_a_task_counts() {
    on_page_thread(|| {
        for (script, saves, path) in [
            ("location = '/text'; named.click()", true, "/text"),
            ("location = '/text'; other.click()", false, "/other"),
            ("other.click(); location = '/feed'", false, "/feed"),
        ] {
            let mut page = open(true, true);
            let script = script.replace("other.click", "far.click");
            value(
                &mut page,
                &format!(
                    "window.far = document.getElementById('other'); \
                     far.href = 'http://other.test/other'; {script}; 1"
                ),
            );
            pump_for(&mut page, Duration::from_millis(200));
            assert_eq!(files(&mut page).len(), usize::from(saves), "{script}");
            assert_eq!(page.url().unwrap().path(), path, "{script}");
        }
    });
}

#[test]
fn neither_stalled_calls_nor_scripts_hold_up_the_user() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(
            &mut page,
            "for (let i = 0; i < 12; i++) fetch('/stall?' + i).catch(() => {}); 1",
        );
        pump_for(&mut page, Duration::from_millis(50));
        let started = Instant::now();
        page.navigate("http://a.test/text".parse().unwrap());
        value(&mut page, "location = '/other'; 1");
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(page.url().unwrap().path(), "/text");
    });
}
