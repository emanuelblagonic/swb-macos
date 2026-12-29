//! The resource timing records of a document's subresources (Resource
//! Timing, <https://w3c.github.io/resource-timing/>): the start of each load
//! with its `initiatorType`, and at its completion the record that the
//! document's script runtime makes an entry of (`swb_web::ResourceLoad`; the
//! calls of scripts make their own in `swb-web`).

use swb_dom::NodeId;
use swb_net::{Request, RequestId, Timing};
use swb_web::ResourceLoad;

use super::DocumentState;

impl DocumentState {
    /// Notes the start of the load `id` of `request`. Only `http` and
    /// `https` requests have entries.
    pub(crate) fn note_resource_start(
        &mut self,
        id: RequestId,
        url: &swb_net::Url,
        initiator: &'static str,
        render_blocking: bool,
    ) {
        if !matches!(url.scheme(), "http" | "https") {
            return;
        }
        // What a style sheet loads that the page may not read is not for the
        // page either (Chrome 159 makes no entry). The document does not know
        // which of its sheets asks, so one such sheet hides them all.
        if initiator == "css" && self.resource_timings.has_unreadable_sheet {
            return;
        }
        let load = ResourceLoad {
            name: url.to_string(),
            initiator,
            start: self.clock.now(),
            render_blocking,
            timing: None,
        };
        self.resource_timings.started.insert(id, load);
    }

    /// The load `id` completed: with `timing` for a response, without for an
    /// error. `followed`: it was the response of another request (a preload).
    pub(crate) fn note_resource_end(
        &mut self,
        id: RequestId,
        timing: Option<Box<Timing>>,
        followed: bool,
    ) {
        if let Some(load) = self.resource_timings.started.remove(&id)
            && !followed
        {
            self.resource_timings
                .ready
                .push(ResourceLoad { timing, ..load });
        }
    }

    /// A cancelled load has no entry.
    pub(crate) fn forget_resource(&mut self, id: RequestId) {
        self.resource_timings.started.remove(&id);
    }

    /// The records that the runtime does not have yet.
    pub(crate) fn take_resource_entries(&mut self) -> Vec<ResourceLoad> {
        std::mem::take(&mut self.resource_timings.ready)
    }

    /// The `initiatorType` of the image that `node` shows (`None`: a CSS
    /// image).
    pub(super) fn image_initiator(&self, node: Option<NodeId>) -> &'static str {
        let Some(element) = node.and_then(|node| self.dom.element(node)) else {
            return "css";
        };
        match element.name.local.as_ref() {
            "input" => "input",
            "video" => "video",
            "image" => "image",
            "object" => "object",
            "embed" => "embed",
            _ => "img",
        }
    }

    /// The `initiatorType` of the document of the frame whose container is
    /// `node`.
    pub(crate) fn frame_initiator(&self, node: NodeId) -> &'static str {
        match self.dom.element(node).map(|e| &*e.name.local) {
            Some("frame") => "frame",
            Some("object") => "object",
            Some("embed") => "embed",
            _ => "iframe",
        }
    }

    /// True if `node` is in the `head` (a render-blocking sheet or script
    /// of the parser).
    pub(super) fn is_in_head(&self, node: NodeId) -> bool {
        self.dom.ancestors(node).any(|a| {
            self.dom
                .element(a)
                .is_some_and(|e| &*e.name.local == "head")
        })
    }

    /// Starts a subresource request and notes it for Resource Timing.
    pub(super) fn start_recorded(
        &mut self,
        request: Request,
        initiator: &'static str,
        render_blocking: bool,
    ) -> RequestId {
        let url = request.url.clone();
        let id = self.start_subresource(request);
        self.note_resource_start(id, &url, initiator, render_blocking);
        id
    }
}

impl ResourceTimings {
    /// A style sheet arrived that the page may not read (another origin,
    /// without CORS). This holds for the rest of the document's life: the
    /// loads of a sheet can start after its element left.
    pub(super) fn note_unreadable_sheet(&mut self) {
        self.has_unreadable_sheet = true;
    }
}

/// The loads that have no entry yet.
#[derive(Default)]
pub(crate) struct ResourceTimings {
    started: std::collections::HashMap<RequestId, ResourceLoad>,
    ready: Vec<ResourceLoad>,
    has_unreadable_sheet: bool,
}
