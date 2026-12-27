//! `XMLHttpRequest.send()` with a `Document` (M26 step 2, ADR 0069): the body is the
//! serialization of the document, `text/html` for an HTML document and `application/xml`
//! for an XML document, with `;charset=UTF-8` (XHR "send"). The values are Chromium
//! 148's, measured with the log of the probe server (`__log`, body and `content-type`) in
//! the case `send-document` of `tools/probes/web-xhr-send-document.json` (three equal
//! runs); the script of the test below is the script of that case.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swb_engine::{Page, Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

mod common;
use common::{finish_loading, new_page, on_page_thread, value};

const APP: &str = "https://app.test";

/// The requests of `sink.txt`: the type of the body and the body.
#[derive(Default)]
struct Server {
    posts: Mutex<Vec<(Option<String>, String)>>,
}

impl Fetcher for Server {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if matches!(request.url.scheme(), "data" | "about") {
            return swb_net::NetworkFetcher::new().fetch(request);
        }
        let (content_type, body) = if request.url.path() == "/page.html" {
            ("text/html", "<!DOCTYPE html><html><head><title>Main</title></head><body><p id=\"a\">x</p></body></html>".to_owned())
        } else {
            let sent =
                String::from_utf8_lossy(request.body.as_deref().unwrap_or_default()).into_owned();
            let kind = request.headers.get("content-type").map(str::to_owned);
            if request.method.to_string() == "POST" {
                self.posts.lock().unwrap().push((kind, sent));
            }
            ("text/plain", "ok".to_owned())
        };
        let headers: Headers = [("content-type".to_owned(), content_type.to_owned())]
            .into_iter()
            .collect();
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: body.into_bytes(),
            redirected: false,
        })
    }
}

fn load(server: Arc<Server>) -> Page {
    let mut page = new_page(server as Arc<dyn Fetcher>, 3, Size::new(600.0, 400.0));
    page.set_javascript(true);
    page.navigate(Url::parse(&format!("{APP}/page.html")).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

#[test]
fn a_document_is_sent_as_its_serialization() {
    on_page_thread(|| {
        let server = Arc::new(Server::default());
        let mut page = load(Arc::clone(&server));
        value(
            &mut page,
            "(async () => { const send = (doc, type) => new Promise((r) => { const x = new XMLHttpRequest(); x.open('POST', 'sink.txt'); if (type) x.setRequestHeader('Content-Type', type); x.onloadend = r; x.send(doc); }); \
             const P = (s, t) => new DOMParser().parseFromString(s, t); \
             await send(document); \
             await send(document.implementation.createHTMLDocument('T')); \
             await send(P('<a xmlns:p=\"urn:p\"><p:b>t</p:b><![CDATA[c]]></a>', 'application/xml')); \
             await send(P('<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><br/></body></html>', 'application/xhtml+xml')); \
             await send(P('<svg xmlns=\"http://www.w3.org/2000/svg\"/>', 'image/svg+xml')); \
             await send(P('<a/>', 'application/xml'), 'text/x-custom'); \
             await send(new Document()); \
             await send(P('<!DOCTYPE html><title>\\u00e9</title><p>\\u00e9&amp;</p>', 'text/html')); })()",
        );
        let posts = server.posts.lock().unwrap().clone();
        let want: [(Option<&str>, &str); 8] = [
            (
                Some("text/html;charset=UTF-8"),
                "<!DOCTYPE html><html><head><title>Main</title></head><body><p id=\"a\">x</p></body></html>",
            ),
            (
                Some("text/html;charset=UTF-8"),
                "<!DOCTYPE html><html><head><title>T</title></head><body></body></html>",
            ),
            (
                Some("application/xml;charset=UTF-8"),
                "<a xmlns:p=\"urn:p\"><p:b>t</p:b><![CDATA[c]]></a>",
            ),
            (
                Some("application/xml;charset=UTF-8"),
                "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><br /></body></html>",
            ),
            (
                Some("application/xml;charset=UTF-8"),
                "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            ),
            (Some("text/x-custom"), "<a/>"),
            // An empty serialization is no body (and so no type).
            (None, ""),
            (
                Some("text/html;charset=UTF-8"),
                "<!DOCTYPE html><html><head><title>\u{e9}</title></head><body><p>\u{e9}&amp;</p></body></html>",
            ),
        ];
        let got: Vec<(Option<&str>, &str)> = posts
            .iter()
            .map(|(kind, body)| (kind.as_deref(), body.as_str()))
            .collect();
        assert_eq!(got, want);
    });
}
