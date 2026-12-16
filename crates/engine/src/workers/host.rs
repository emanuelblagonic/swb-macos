//! What a worker's script runtime asks its engine (ADR 0057 section 3): the
//! URL of the script and the origin. The document is empty, and nothing in
//! the realm can reach it, because the interfaces of the DOM are not exposed
//! in a worker. The other questions of [`EngineHost`] have the answers of a
//! host without an engine; so every request fails until the steps of M22 that
//! give workers the network.

use std::any::Any;

use swb_dom::{Document, NodeId};
use swb_net::{Origin, Url};
use swb_web::EngineHost;

/// The engine's side of a dedicated worker: lent to the runtime
/// ([`swb_web::ScriptRuntime::lend`]) for its tasks.
pub struct WorkerHost {
    /// The document that the bindings' state needs; it has no nodes.
    document: Document,
    /// The URL of the script, also the base URL of the worker (HTML "set up a
    /// worker environment settings object"). A `blob:` or `data:` URL is no
    /// base for a relative URL, as in Chromium.
    url: Url,
    /// The origin: the owner's, or an opaque one for a `data:` URL.
    origin: Origin,
}

impl WorkerHost {
    /// The host of a worker with the script `url` and the origin `origin`.
    pub fn new(url: Url, origin: Origin) -> WorkerHost {
        WorkerHost {
            document: Document::new(),
            url,
            origin,
        }
    }
}

impl EngineHost for WorkerHost {
    fn dom(&self) -> &Document {
        &self.document
    }

    fn dom_mut(&mut self) -> &mut Document {
        &mut self.document
    }

    fn url(&self) -> String {
        self.url.to_string()
    }

    fn origin_text(&self) -> String {
        self.origin.ascii_serialization()
    }

    fn base_url(&mut self) -> String {
        self.url.to_string()
    }

    fn parse_url(&mut self, value: &str) -> Option<String> {
        self.url.join(value).ok().map(String::from)
    }

    /// Workers are always UTF-8 (HTML "fetch a classic worker script").
    fn character_set(&self) -> &'static str {
        "UTF-8"
    }

    fn content_type(&self) -> &'static str {
        "text/javascript"
    }

    /// Never asked: a worker has no element.
    fn client_metrics(&mut self, _element: NodeId) -> [i32; 4] {
        [0; 4]
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(url: &str) -> WorkerHost {
        let url = Url::parse(url).unwrap();
        let origin = url.origin();
        WorkerHost::new(url, origin)
    }

    #[test]
    fn urls_resolve_against_the_script() {
        let mut http = host("http://a.test/js/w.js?x");
        assert_eq!(
            http.parse_url("lib.js").as_deref(),
            Some("http://a.test/js/lib.js")
        );
        assert_eq!(http.parse_url("http://[bad"), None);
        assert_eq!(http.origin_text(), "http://a.test");
        let mut blob = host("blob:http://a.test/8d8e6d2e");
        assert_eq!(blob.parse_url("lib.js"), None);
        assert_eq!(blob.origin_text(), "http://a.test");
        let mut data = host("data:text/javascript,1");
        assert_eq!(data.parse_url("lib.js"), None);
        assert_eq!(data.origin_text(), "null");
    }
}
