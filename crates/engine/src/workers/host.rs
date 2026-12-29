//! What a worker's script runtime asks its engine (ADR 0057 section 3): the
//! URL of the script, the origin and the network. The document is empty, and
//! nothing in the realm can reach it, because the interfaces of the DOM are
//! not exposed in a worker. The other questions of [`EngineHost`] have the
//! answers of a host without an engine.
//!
//! Two calls block the thread of the worker: [`EngineHost::fetch_and_wait`]
//! (a synchronous `XMLHttpRequest`) and [`EngineHost::import_script`]. Only
//! the end of the worker or the answer ends them (`network.rs`).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::{Document, NodeId};
use swb_net::{CredentialsMode, Destination, Origin, Request, RequestMode, Url};
use swb_web::{
    EngineHost, ImportedScript, ModuleFetch, PageClock, ScriptImport, WaitedFetch, WorkerHandle,
    WorkerScript, WorkerStart,
};

use crate::document::canvas_hooks;

use super::network::{LocalModule, Network, Source, Waited};
use super::script::{self, Kind, NoScript};
use super::{Held, StorageOwner, WorkerOrigin, WorkerPool};

/// The network of a worker, which its loop and its natives use.
pub(super) struct HostNetwork {
    pub(super) network: Rc<RefCell<Network>>,
    pub(super) clock: PageClock,
    pub(super) pool: Arc<WorkerPool>,
    /// 1 for a worker of a document; its nested workers have one more.
    pub(super) depth: u32,
    /// The credentials mode of the worker's modules: that of the constructor for a module
    /// worker (its descendants inherit it), else `same-origin`.
    pub(super) credentials: CredentialsMode,
    /// The wake-up of the worker's loop for the bodies of its `fetch()` calls (M22 step 6);
    /// `None` in virtual time.
    pub(super) body_wake: Option<Arc<swb_net::BodyWake>>,
}

/// The engine's side of a dedicated worker: lent to the runtime
/// ([`swb_web::ScriptRuntime::lend`]) for its tasks.
pub struct WorkerHost {
    /// The document that the bindings' state needs; it has no nodes.
    document: Document,
    /// The URL of the script, also the base URL of the worker (HTML "set up a
    /// worker environment settings object"). A `blob:` or `data:` URL is no
    /// base for a relative URL, as in Chromium.
    url: Url,
    /// The worker: the origin of its owner, or an opaque one for a `data:` URL.
    origin: WorkerOrigin,
    /// `None` for a worker without a thread: each request fails.
    network: Option<HostNetwork>,
    /// The budgets of the worker's canvases (`OffscreenCanvas`, bitmaps and patterns): its
    /// own, and the cap that the workers of the page share (ADR 0071 section 8).
    canvas_budget: swb_canvas::DocumentCanvasState,
    /// The system's fonts for canvas text, loaded at the first use.
    canvas_fonts: Option<swb_text::FontContext>,
}

impl WorkerHost {
    /// The host of a worker with the script `url` and the origin `origin`, without a network
    /// (tests).
    pub fn new(url: Url, origin: Origin) -> WorkerHost {
        let origin = WorkerOrigin {
            storage: StorageOwner::first_party(&url),
            source: crate::referrer::Initiator {
                origin,
                url: url.clone(),
                policy: swb_net::ReferrerPolicy::default(),
                partition: None,
            },
            site_for_cookies: None,
        };
        WorkerHost {
            document: Document::new(),
            url,
            origin,
            network: None,
            canvas_budget: swb_canvas::DocumentCanvasState::default(),
            canvas_fonts: None,
        }
    }

    /// The host of a worker on its thread.
    pub(super) fn with_network(url: Url, origin: WorkerOrigin, network: HostNetwork) -> WorkerHost {
        WorkerHost {
            document: Document::new(),
            url,
            origin,
            canvas_budget: swb_canvas::DocumentCanvasState::for_worker(&network.pool.canvas_bytes),
            network: Some(network),
            canvas_fonts: None,
        }
    }

    /// The network and `request` as one of the worker; `None` if the worker may not make it
    /// (a `file:` URL: ADR 0057 section 4).
    fn ask(&self, mut request: Request) -> Option<(&HostNetwork, Request)> {
        if !matches!(request.url.scheme(), "http" | "https" | "data") {
            log::warn!("not allowed to load {} from a worker", request.url);
            return None;
        }
        self.origin.sign(&mut request);
        Some((self.network.as_ref()?, request))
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
        self.origin.source.origin.ascii_serialization()
    }

    fn storage_url(&self) -> String {
        self.origin.storage.url.clone()
    }

    fn storage_partition(&self) -> swb_web::StoragePartition {
        self.origin.storage.partition.clone()
    }

    fn sandboxed_origin(&self) -> bool {
        self.origin.storage.sandboxed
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

    fn svg_path(&mut self, data: &str) -> Vec<swb_canvas::PathCommand> {
        canvas_hooks::svg_path(data)
    }

    fn canvas_budget(&mut self) -> Option<swb_canvas::DocumentCanvasState> {
        Some(self.canvas_budget.clone())
    }

    fn begin_task(&mut self) {
        self.canvas_budget.begin_task();
    }

    fn with_canvas_fonts(&mut self, f: &mut dyn FnMut(&mut swb_text::FontContext)) -> bool {
        f(self
            .canvas_fonts
            .get_or_insert_with(swb_text::FontContext::system));
        true
    }

    fn canvas_filter(
        &mut self,
        value: &str,
        _element: Option<NodeId>,
        font_size: f32,
    ) -> Option<swb_canvas::FilterState> {
        canvas_hooks::filter_state(value, &swb_style::ComputedStyle::initial(), font_size)
    }

    fn decode_image(&mut self, data: &[u8]) -> Option<Arc<swb_canvas::Pixmap>> {
        canvas_hooks::decode_image(data)
    }

    fn decode_image_straight(&mut self, data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        swb_paint::decode_straight(data)
    }

    fn encode_image(
        &mut self,
        pixels: &swb_canvas::Pixmap,
        mime: &str,
        quality: Option<f64>,
    ) -> Option<Vec<u8>> {
        canvas_hooks::encode_image(pixels, mime, quality)
    }

    fn blank_canvas_png(&mut self, (width, height): (u32, u32)) -> Option<Vec<u8>> {
        swb_canvas::Canvas::blank_png(width, height, &self.canvas_budget)
    }

    fn content_type(&self) -> &'static str {
        "text/javascript"
    }

    fn start_api_fetch(&mut self, request: Request) -> Option<u64> {
        let (host, request) = self.ask(request)?;
        host.network.borrow_mut().start(request, host.clock.now())
    }

    fn body_wake(&mut self) -> Option<Arc<swb_net::BodyWake>> {
        self.network.as_ref()?.body_wake.clone()
    }

    fn open_socket(&mut self, mut request: swb_net::SocketRequest) -> Option<swb_net::Socket> {
        let host = self.network.as_ref()?;
        let wake = host.body_wake.as_ref()?;
        self.origin.sign(&mut request.http);
        host.network.borrow().open_socket(request, wake)
    }

    fn is_live(&self) -> bool {
        self.network
            .as_ref()
            .is_some_and(|host| host.network.borrow().is_live())
    }

    fn cancel_api_fetch(&mut self, id: u64) {
        if let Some(host) = &self.network {
            host.network.borrow_mut().cancel(id);
        }
    }

    fn fetch_and_wait(&mut self, request: Request, wait: Option<swb_web::Wait>) -> WaitedFetch {
        let timeout = match wait {
            Some(swb_web::Wait::PageMillis(ms)) => Some(ms),
            _ => None,
        };
        let Some((host, request)) = self.ask(request) else {
            return WaitedFetch::Refused;
        };
        let waited = host
            .network
            .borrow_mut()
            .fetch_and_wait(&host.clock, request, timeout);
        match waited {
            Waited::Answer(completion) => WaitedFetch::Answer(completion),
            Waited::TimedOut => WaitedFetch::TimedOut,
            Waited::Refused => WaitedFetch::Refused,
            Waited::Ended => WaitedFetch::Ended,
        }
    }

    fn import_script(&mut self, url: &str, script: WorkerScript) -> ScriptImport {
        let (Some(host), Ok(url)) = (&self.network, Url::parse(url)) else {
            return ScriptImport::Failed;
        };
        let loaded = script::load(
            Kind::Imported,
            url,
            &script,
            &self.origin,
            &mut host.network.borrow_mut(),
            &host.clock,
            Held::new(&host.pool),
        );
        match loaded {
            Ok(script) => ScriptImport::Script(ImportedScript {
                muted: script::has_muted_errors(&script.url, &self.origin.source.origin),
                source: script.source,
                timing: script.timing,
                held: Box::new(script.held),
            }),
            Err(NoScript::Failed) => ScriptImport::Failed,
            Err(NoScript::Ended) => ScriptImport::Ended,
        }
    }

    fn start_worker(&mut self, start: WorkerStart) -> Arc<dyn WorkerHandle> {
        let Some(host) = &self.network else {
            let now = start.clock.page_time();
            start.port.fail(now);
            return Arc::new(swb_web::NoWorker);
        };
        // Without the borrow: the new worker makes its own network.
        let parent = host.network.borrow().handle();
        host.pool.start(
            start,
            self.origin.clone(),
            Source::Worker(&parent),
            host.depth + 1,
        )
    }

    fn fetch_module_script(
        &mut self,
        id: u64,
        url: &str,
        script: WorkerScript,
        options: ModuleFetch,
    ) -> bool {
        let (Some(host), Ok(url)) = (&self.network, Url::parse(url)) else {
            return false;
        };
        let mut network = host.network.borrow_mut();
        if matches!(url.scheme(), "blob" | "data") {
            // No request: the loop gets the text as the answer of a fetch.
            let mut held = Held::new(&host.pool);
            let script = script::local_module(&url, &script, &mut held);
            network.add_local(LocalModule { id, script, held });
            return true;
        }
        if !matches!(url.scheme(), "http" | "https") {
            log::warn!("not allowed to load the module {url} in a worker");
            return false;
        }
        let mut request = Request::get(url, Destination::Script);
        request.mode = RequestMode::Cors;
        request.integrity = options.integrity;
        request.credentials = match host.credentials {
            CredentialsMode::SameOrigin if options.credentials => CredentialsMode::Include,
            credentials => credentials,
        };
        self.origin.sign(&mut request);
        network.start_module(request, host.clock.now(), id)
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
