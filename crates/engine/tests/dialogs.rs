//! `alert()`, `confirm()` and `prompt()` with a front end that asks the user.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use common::{new_page, on_page_thread, pump_for, value};
use swb_engine::{AgentLimits, DialogAnswer, DialogKind, Page, Size};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

struct Site;

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut headers = Headers::default();
        headers.append("content-type", "text/html");
        let body = match request.url.path() {
            "/frame" => "<script>parent.postMessage(String(confirm('frame')), '*')</script>",
            _ => {
                "<title>page</title><script>window.LOG = []; onmessage = e => LOG.push(e.data)</script>"
            }
        };
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: body.as_bytes().to_vec(),
            redirected: false,
        })
    }
}

type Asked = Rc<RefCell<Vec<String>>>;

/// A page whose user agrees to everything, and blocks further dialogs at "block".
fn open() -> (Page, Asked) {
    let mut page = new_page(
        Arc::new(Site) as Arc<dyn Fetcher>,
        2,
        Size::new(400.0, 300.0),
    );
    page.set_javascript(true);
    let asked = Asked::default();
    let log = Rc::clone(&asked);
    page.set_dialogs(Some(Rc::new(move |dialog| {
        let origin = dialog.origin.unwrap_or("-");
        log.borrow_mut()
            .push(format!("{origin} {} {}", dialog.message, dialog.may_block));
        if dialog.message == "slow" {
            std::thread::sleep(Duration::from_millis(600));
        }
        DialogAnswer {
            accepted: (dialog.message != "no").then(|| match dialog.kind {
                DialogKind::Prompt { default } => format!("{default}!"),
                _ => String::new(),
            }),
            block: dialog.message == "block",
        }
    })));
    load(&mut page, "http://a.test/");
    (page, asked)
}

fn load(page: &mut Page, url: &str) {
    page.navigate(url.parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
}

#[test]
fn the_script_gets_the_answer_of_the_user() {
    on_page_thread(|| {
        let (mut page, asked) = open();
        let script = "JSON.stringify([typeof alert('a'), confirm('b'), confirm('no'), \
                      prompt('c', 'd'), prompt('no')])";
        let got = value(&mut page, script);
        assert!(
            got.contains("undefined") && got.contains("true,false") && got.contains("d!"),
            "{got}"
        );
        assert!(got.contains("null]"), "{got}");
        assert_eq!(
            asked.take(),
            [
                "http://a.test a false",
                "http://a.test b true",
                "http://a.test no true",
                "http://a.test c true",
                "http://a.test no true"
            ]
        );
        // Without a handler: dismissed, as before.
        page.set_dialogs(None);
        assert_eq!(value(&mut page, "confirm('b')"), "false");
    });
}

#[test]
fn the_user_blocks_the_dialogs_until_the_next_page() {
    on_page_thread(|| {
        let (mut page, asked) = open();
        assert_eq!(value(&mut page, "confirm('block')"), "true");
        assert_eq!(value(&mut page, "confirm('again')"), "false");
        assert_eq!(asked.borrow().len(), 1);
        // The page cannot end the block by itself.
        value(&mut page, "location = '/other'; 1");
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        pump_for(&mut page, Duration::from_millis(60));
        assert_eq!(value(&mut page, "location.pathname"), "\"/other\"");
        assert_eq!(value(&mut page, "confirm('again')"), "false");
        load(&mut page, "http://a.test/next");
        assert_eq!(value(&mut page, "confirm('again')"), "true");
    });
}

#[test]
fn a_page_without_an_origin_asks_too() {
    on_page_thread(|| {
        let (mut page, asked) = open();
        load(&mut page, "data:text/html,<p>text</p>");
        assert_eq!(value(&mut page, "confirm('b')"), "true");
        assert_eq!(asked.take(), ["- b false"]);
    });
}

#[test]
fn only_frames_of_the_page_ask() {
    on_page_thread(|| {
        for (html, expected) in [
            ("<iframe src=/frame></iframe>", "true"),
            ("<iframe src=http://b.test/frame></iframe>", "false"),
            (
                "<iframe src=/frame sandbox=\"allow-scripts allow-same-origin\"></iframe>",
                "false",
            ),
            (
                "<iframe src=/frame sandbox=\"allow-scripts allow-same-origin allow-modals\"></iframe>",
                "true",
            ),
        ] {
            let (mut page, _) = open();
            value(&mut page, &format!("document.body.innerHTML = {html:?}; 1"));
            pump_for(&mut page, Duration::from_millis(200));
            assert!(value(&mut page, "LOG[0]").contains(expected), "{html}");
        }
    });
}

#[test]
fn the_time_of_the_user_is_not_the_time_of_the_script() {
    on_page_thread(|| {
        let (mut page, _) = open();
        page.set_agent_limits(AgentLimits {
            top_task_time: Some(Duration::from_millis(400)),
            ..AgentLimits::default()
        });
        load(&mut page, "http://a.test/next");
        assert_eq!(
            value(
                &mut page,
                "confirm('slow'); let n = 0; for (let i = 0; i < 1e6; i++) n++; n"
            ),
            "1000000"
        );
    });
}
