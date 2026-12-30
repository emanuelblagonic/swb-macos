//! `link rel=preload` and `rel=prefetch`, and the downloads that several
//! requests of a document share (ADR 0172 section 1).
//!
//! - A `link` in the document with `rel=preload`, an `as` that names a
//!   destination, a `type` that swb can use and a `media` that matches starts
//!   a request when it is inserted, or when one of these attributes, `href`,
//!   `imagesrcset` or `imagesizes` gets another value. The `link` gets `load`,
//!   or `error` for a network error, a status that is not 2xx, and an image
//!   file that is none. Everything else does nothing and fires nothing.
//! - The next request of the document with the same [`Key`] takes the
//!   response, also while the preload is in flight and also if no cache may
//!   store it: one download. The one after it asks the network again. All
//!   this is measured in Chromium, also that preloads do not delay the
//!   window's `load`.
//! - `integrity` counts for scripts and style sheets (ADR 0176): a request that
//!   wants other hashes than the preload loads the file again, and one that wants
//!   none gets those of the preload with its response. The links of other files
//!   are not checked; a `fetch()` that takes one checks its own hashes. All
//!   measured.
//! - Two requests for one script or style sheet that are in flight at the
//!   same time share the download if the page's fetcher has an HTTP cache. A
//!   document without one (headless runs, tests) keeps its number of
//!   requests.
//! - `rel=prefetch` needs the HTTP cache, which is all that it fills: the
//!   request starts after the `load` event of the top-level document (those
//!   of frames do not start).
//! - Limits: at most [`MAX_PRELOADS`] responses wait for their request, with
//!   at most [`MAX_HELD_BYTES`]; past them a preload starts nothing or its
//!   response is dropped.
//! - A document without scripting ignores these links, as `modulepreload`:
//!   without the events and scripts, the parser finds the same resources.
//!
//! <https://html.spec.whatwg.org/multipage/links.html#link-type-preload>

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Weak};

use swb_dom::{ElementData, NodeId, is_html_whitespace};
use swb_net::{
    Destination, Integrity, Method, NetError, RedirectMode, Request, Response, Share,
    SharedDownload, Url,
};

use super::DocumentState;
use crate::access::{Access, ImageKey};
use crate::image_source;
use crate::resources::{ImageState, Pending};

/// The most preloads of a document whose response no request took.
const MAX_PRELOADS: usize = 4096;

/// The most bytes that the responses of preloads hold until a request takes
/// them.
const MAX_HELD_BYTES: usize = 64 << 20;

/// The most prefetches of a document at once.
const MAX_PREFETCHES: usize = 2;

/// What two requests must have in common to share a download.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    /// Without the fragment.
    url: Url,
    destination: Destination,
    access: Access,
}

impl Key {
    fn new(url: &Url, destination: Destination, access: Access) -> Key {
        let mut url = url.clone();
        url.set_fragment(None);
        Key {
            url,
            destination,
            access,
        }
    }
}

/// A preload whose response no request took yet.
#[derive(Debug)]
struct Preload {
    download: Arc<SharedDownload>,
    serial: u64,
    /// Whether it loaded; `None` while it is in flight.
    ok: Option<bool>,
    /// The bytes that it adds to [`Preloads::held`].
    held: usize,
    /// The hashes that its `link` wants.
    integrity: Option<Arc<Integrity>>,
}

/// What a `link` asked for when it was processed last. Another value
/// processes it again; `crossorigin` alone does not (measured).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wish {
    prefetch: bool,
    attributes: [Option<String>; 6],
}

/// The attributes of [`Wish`].
const WISHES: [&str; 6] = ["href", "as", "type", "media", "imagesrcset", "imagesizes"];

#[derive(Debug)]
struct Link {
    wish: Wish,
    /// The request whose event the link gets.
    serial: Option<u64>,
}

/// The preloads of a document.
#[derive(Debug, Default)]
pub(crate) struct Preloads {
    last_serial: u64,
    links: HashMap<NodeId, Link>,
    /// The requests in flight and the links that wait for them.
    waiting: HashMap<u64, Vec<NodeId>>,
    /// The responses, arrived or not, that the next request takes.
    unused: HashMap<Key, Preload>,
    /// The bytes that `unused` holds.
    held: usize,
    /// The downloads of scripts and style sheets in flight.
    in_flight: HashMap<Key, Weak<SharedDownload>>,
    /// The length of `in_flight` at which its dead entries go.
    sweep_at: usize,
    /// The prefetches that wait for the document's `load` event.
    prefetches: VecDeque<(u64, Url, NodeId)>,
    /// The prefetches in flight.
    prefetching: usize,
    /// The document has loaded: prefetches start.
    idle: bool,
}

impl Preloads {
    /// Adds the links whose event is to come.
    pub(super) fn add_waiting(&self, nodes: &mut HashSet<NodeId>) {
        nodes.extend(self.waiting.values().flatten().copied());
        nodes.extend(self.prefetches.iter().map(|(.., node)| *node));
    }

    /// Forgets the links that left the arena `dom`.
    pub(super) fn drop_gone(&mut self, dom: &swb_dom::Document) {
        self.links.retain(|node, _| dom.has(*node));
    }

    /// The requests in flight. They are in the document's requests too and do
    /// not delay the `load` event.
    pub(crate) fn in_flight(&self) -> usize {
        self.waiting.len() - self.prefetches.len()
    }

    /// True if a preload is in flight: its event is to come.
    pub(crate) fn is_active(&self) -> bool {
        self.in_flight() > 0
    }

    /// A new number for a request that `node` waits for.
    fn new_request(&mut self, node: NodeId) -> u64 {
        self.last_serial += 1;
        self.waiting.insert(self.last_serial, vec![node]);
        self.last_serial
    }

    /// Takes the preload for `key` out of the table, if a request that wants
    /// `integrity` may have it.
    fn take_for(&mut self, key: &Key, integrity: Option<&Arc<Integrity>>) -> Option<Preload> {
        let preload = self.unused.get(key)?;
        if has_integrity(key.destination)
            && integrity.is_some()
            && integrity != preload.integrity.as_ref()
        {
            log::warn!(
                "the preload of {} is not used: the integrity does not match",
                key.url
            );
            return None;
        }
        self.take(key)
    }

    /// Takes the preload for `key` out of the table.
    fn take(&mut self, key: &Key) -> Option<Preload> {
        let preload = self.unused.remove(key)?;
        self.held = self.held.saturating_sub(preload.held);
        Some(preload)
    }

    /// Notes `download` as one that others can join while it runs.
    fn note_in_flight(&mut self, key: Key, download: &Arc<SharedDownload>) {
        if self.in_flight.len() >= self.sweep_at {
            self.in_flight
                .retain(|_, d| d.upgrade().is_some_and(|d| d.is_loading()));
            self.sweep_at = (self.in_flight.len() * 2).max(64);
        }
        self.in_flight.insert(key, Arc::downgrade(download));
    }

    fn running(&self, key: &Key) -> Option<Arc<SharedDownload>> {
        self.in_flight
            .get(key)
            .and_then(Weak::upgrade)
            .filter(|download| download.is_loading())
    }
}

/// The destination that the `as` of a preload names; `None` for one that
/// starts nothing (measured: `document`, `video`, `worker` and unknown names).
/// <https://html.spec.whatwg.org/multipage/links.html#translate-a-preload-destination>
fn destination(name: &str) -> Option<Destination> {
    const NAMES: [(&str, Destination); 6] = [
        ("style", Destination::Style),
        ("script", Destination::Script),
        ("font", Destination::Font),
        ("image", Destination::Image),
        ("fetch", Destination::Other),
        ("track", Destination::Track),
    ];
    NAMES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, destination)| destination)
}

/// True if the `integrity` of a preload with this destination counts.
fn has_integrity(destination: Destination) -> bool {
    matches!(destination, Destination::Script | Destination::Style)
}

/// True if swb can use a resource of the MIME type `value` (the `type`
/// attribute, which may be empty) for `destination`.
/// <https://mimesniff.spec.whatwg.org/#supported-by-the-user-agent>
fn is_usable_type(value: &str, destination: Destination) -> bool {
    let essence = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim_matches(is_html_whitespace);
    let is_one_of = |types: &[&str]| types.iter().any(|t| t.eq_ignore_ascii_case(essence));
    if essence.is_empty() {
        return true;
    }
    match destination {
        Destination::Style => is_one_of(&["text/css"]),
        Destination::Script => swb_web::is_javascript_mime_type(essence),
        Destination::Font => is_one_of(&[
            "font/woff2",
            "font/woff",
            "font/ttf",
            "font/otf",
            "font/sfnt",
            "font/collection",
        ]),
        Destination::Image => swb_paint::is_supported_image_type(essence),
        Destination::Track => is_one_of(&["text/vtt"]),
        _ => true,
    }
}

/// True if `response`, whose body may be only the start of the file, can be
/// an image: by its first bytes, or SVG by its type.
fn looks_like_image(response: &Response) -> bool {
    const STARTS: [&[u8]; 7] = [
        b"\x89PNG\r\n",
        b"\xff\xd8\xff",
        b"GIF8",
        b"RIFF",
        b"BM",
        b"\0\0\x01\0",
        b"\xff\x0a",
    ];
    let body = &response.body;
    STARTS.iter().any(|start| body.starts_with(start))
        || body.get(4..8) == Some(b"ftyp")
        || body.get(4..8) == Some(b"JXL ")
        || response
            .content_type()
            .is_some_and(|c| c.essence == "image/svg+xml")
}

/// Whether the tokens of `rel` have `word` (ASCII case-insensitive).
fn has_token(rel: &str, word: &str) -> bool {
    rel.split_ascii_whitespace()
        .any(|token| token.eq_ignore_ascii_case(word))
}

/// What `element` asks for, if it is a link of this module.
fn wish(element: &ElementData) -> Option<Wish> {
    let rel = element.attr("rel")?;
    let preload = has_token(rel, "preload");
    if !preload && !has_token(rel, "prefetch") {
        return None;
    }
    Some(Wish {
        prefetch: !preload,
        attributes: WISHES.map(|name| element.attr(name).map(str::to_owned)),
    })
}

impl DocumentState {
    /// Processes the `link` element `node`, which was inserted into the
    /// document (`again`: it was in it before) or changed.
    pub(super) fn reconcile_preload(&mut self, node: NodeId, again: bool) {
        if !self.dom.scripting() || self.retired {
            return;
        }
        let Some(wish) = self.dom.element(node).and_then(wish) else {
            self.preloads.links.remove(&node);
            return;
        };
        if !again
            && self
                .preloads
                .links
                .get(&node)
                .is_some_and(|link| link.wish == wish)
        {
            return;
        }
        let prefetch = wish.prefetch;
        self.preloads
            .links
            .insert(node, Link { wish, serial: None });
        if prefetch {
            self.queue_prefetch(node);
        } else {
            self.preload(node);
        }
    }

    /// Forgets the `link` element `node`, which left the document: it gets no
    /// event any more, and its request goes on.
    pub(super) fn forget_preload(&mut self, node: NodeId) {
        self.preloads.links.remove(&node);
    }

    /// Forgets the links that are not in the document.
    pub(super) fn retain_preloads(&mut self) {
        let dom = &self.dom;
        self.preloads
            .links
            .retain(|&node, _| super::changes::in_document(dom, node));
    }

    /// The URL and the request parameters of the preload of `node`; `None` if
    /// it asks for nothing.
    fn preload_target(&self, node: NodeId) -> Option<(Url, Destination, Access)> {
        let element = self.dom.element(node)?;
        let destination = destination(element.attr("as")?)?;
        if !is_usable_type(element.attr("type").unwrap_or_default(), destination)
            || !self.media_matches(element)
        {
            return None;
        }
        let base = self.base_url.value();
        let candidate = (destination == Destination::Image)
            .then(|| image_source::select_preload(element, base, &self.media_environment()))
            .flatten();
        let url = match candidate {
            Some(url) => url,
            None => link_url(element, base)?,
        };
        let access = Access::of_element(element);
        Some((url, destination, access))
    }

    fn media_matches(&self, element: &ElementData) -> bool {
        element.attr("media").is_none_or(|media| {
            swb_css::MediaQueryList::parse_str(media).matches(&self.media_environment())
        })
    }

    /// <https://html.spec.whatwg.org/multipage/links.html#preload>
    fn preload(&mut self, node: NodeId) {
        let Some((url, destination, access)) = self.preload_target(node) else {
            return;
        };
        if !self.may_load_resource(&url) {
            log::warn!("not allowed to preload {url}");
            self.sheet_event(node, false);
            return;
        }
        if destination == Destination::Image
            && self
                .images
                .by_url
                .get(&ImageKey {
                    url: url.clone(),
                    access,
                })
                .is_some_and(ImageState::is_loaded)
        {
            self.sheet_event(node, true);
            return;
        }
        let key = Key::new(&url, destination, access);
        let integrity = self
            .dom
            .element(node)
            .filter(|_| has_integrity(destination))
            .and_then(|element| element.attr("integrity"))
            .and_then(Integrity::of_element);
        if let Some(preload) = self
            .preloads
            .unused
            .get(&key)
            .filter(|preload| preload.integrity == integrity)
        {
            // The same preload again: one download, an event for each link.
            let (serial, ok) = (preload.serial, preload.ok);
            if let Some(ok) = ok {
                self.sheet_event(node, ok);
            } else {
                self.preloads.waiting.entry(serial).or_default().push(node);
                self.set_preload_serial(node, serial);
            }
            return;
        }
        let mut request = Request::get(url, destination);
        access.apply(&mut request);
        request.integrity.clone_from(&integrity);
        request.referrer_policy = crate::referrer::element_policy(&self.dom, node);
        if let Some(download) = self.preloads.running(&key) {
            // The document loads it already.
            request.share = Some(Share::follow(&download));
            self.start_preload(node, request, key);
            return;
        }
        if self.preloads.unused.len() >= MAX_PRELOADS {
            log::warn!("too many unused preloads, not preloading {}", request.url);
            return;
        }
        let download = SharedDownload::new(true);
        request.share = Some(Share::lead(&download));
        let serial = self.start_preload(node, request, key.clone());
        // One with other hashes goes.
        self.preloads.take(&key);
        self.preloads.unused.insert(
            key,
            Preload {
                download,
                serial,
                ok: None,
                held: 0,
                integrity,
            },
        );
    }

    fn set_preload_serial(&mut self, node: NodeId, serial: u64) {
        if let Some(link) = self.preloads.links.get_mut(&node) {
            link.serial = Some(serial);
        }
    }

    /// Starts the request of a preload for `node`; its number.
    fn start_preload(&mut self, node: NodeId, request: Request, key: Key) -> u64 {
        #[cfg(test)]
        self.load_log.push(format!("preload {}", request.url));
        let serial = self.preloads.new_request(node);
        self.set_preload_serial(node, serial);
        let id = self.start_recorded(request, "link", false);
        let key = Box::new(key);
        self.requests
            .pending
            .insert(id, Pending::Preload { key, serial });
        serial
    }

    /// The response of the preload `serial` arrived (its body is only the
    /// start of the file).
    pub(super) fn preload_arrived(
        &mut self,
        key: &Key,
        serial: u64,
        result: &Result<Response, NetError>,
    ) {
        let ok = match result {
            Ok(response) => {
                response.is_success()
                    && (key.destination != Destination::Image || looks_like_image(response))
            }
            Err(error) => {
                log::warn!("preload {} failed: {error}", key.url);
                false
            }
        };
        let preloads = &mut self.preloads;
        if let Some(preload) = preloads.unused.get_mut(key)
            && preload.serial == serial
        {
            preload.ok = Some(ok);
            preload.held = preload.download.kept_bytes();
            preloads.held += preload.held;
            if preloads.held > MAX_HELD_BYTES {
                log::warn!("the preloads hold too much memory, dropping {}", key.url);
                preloads.take(key);
            }
        }
        self.preload_events(serial, ok);
    }

    fn preload_events(&mut self, serial: u64, ok: bool) {
        for node in self.preloads.waiting.remove(&serial).unwrap_or_default() {
            let waits = self
                .preloads
                .links
                .get(&node)
                .is_some_and(|link| link.serial == Some(serial));
            if waits {
                self.sheet_event(node, ok);
            }
        }
    }

    // ----- The requests that take a response -----

    /// Lets the request of a web font share a download.
    pub(super) fn share_font_download(&mut self, request: &mut Request) {
        self.share_download(request, Access::ANONYMOUS);
    }

    /// Lets `request`, whose mode tells what it is, share a download.
    pub(super) fn share_request_download(&mut self, request: &mut Request) {
        // Without CORS only redirects that are followed are possible: the
        // loader has the error for the others.
        if let Some(access) = Access::of_request(request)
            && (access.cors || request.redirect == RedirectMode::Follow)
        {
            self.share_download(request, access);
        }
    }

    /// Before a request of the document starts: it takes the response of a
    /// preload with `access`, or follows the same request in flight. What others
    /// may follow later is the request as it is sent, not `access`.
    fn share_download(&mut self, request: &mut Request, access: Access) {
        if request.method != Method::Get
            || request.body.is_some()
            || request.headers.contains("range")
            // The URL can name nothing any more when the other one starts.
            || request.url.scheme() == "blob"
        {
            return;
        }
        // Such a request leads a download, so that a preload link after it does
        // not load the file again.
        let joins = matches!(
            request.destination,
            Destination::Script | Destination::Style | Destination::Image | Destination::Font
        );
        let preloads = &mut self.preloads;
        if preloads.unused.is_empty() && !joins {
            return;
        }
        let key = Key::new(&request.url, request.destination, access);
        if let Some(preload) = preloads.take_for(&key, request.integrity.as_ref()) {
            access.apply(request);
            if request.integrity.is_none() {
                request.integrity = preload.integrity;
            }
            request.share = Some(Share::follow(&preload.download));
            if joins && preload.ok.is_none() {
                preloads.note_in_flight(key, &preload.download);
            }
            return;
        }
        let Some(sent) = Access::of_request(request).filter(|_| joins) else {
            return;
        };
        let key = Key {
            access: sent,
            ..key
        };
        if self.loader.caches()
            && let Some(download) = preloads.running(&key)
        {
            request.share = Some(Share::follow(&download));
            return;
        }
        let download = SharedDownload::new(false);
        request.share = Some(Share::lead(&download));
        preloads.note_in_flight(key, &download);
    }

    // ----- Prefetch -----

    /// <https://html.spec.whatwg.org/multipage/links.html#link-type-prefetch>
    fn queue_prefetch(&mut self, node: NodeId) {
        if !self.loader.caches() {
            return;
        }
        let Some(element) = self.dom.element(node) else {
            return;
        };
        let Some(url) = link_url(element, self.base_url.value()) else {
            return;
        };
        if !self.media_matches(element)
            || !self.may_load_resource(&url)
            || self.preloads.prefetches.len() >= MAX_PRELOADS
        {
            return;
        }
        let serial = self.preloads.new_request(node);
        self.set_preload_serial(node, serial);
        self.preloads.prefetches.push_back((serial, url, node));
        self.start_prefetches();
    }

    /// The document has loaded: its prefetches start.
    pub(crate) fn allow_prefetches(&mut self) {
        self.preloads.idle = true;
        self.start_prefetches();
    }

    fn start_prefetches(&mut self) {
        while self.preloads.idle && self.preloads.prefetching < MAX_PREFETCHES {
            let Some((serial, url, node)) = self.preloads.prefetches.pop_front() else {
                return;
            };
            #[cfg(test)]
            self.load_log.push(format!("prefetch {url}"));
            let mut request = Request::get(url, Destination::Other);
            request.referrer_policy = crate::referrer::element_policy(&self.dom, node);
            let id = self.start_recorded(request, "link", false);
            self.preloads.prefetching += 1;
            self.requests
                .pending
                .insert(id, Pending::Prefetch { serial });
        }
    }

    /// The response of the prefetch `serial` arrived; the HTTP cache has it.
    pub(super) fn prefetch_arrived(&mut self, serial: u64, result: &Result<Response, NetError>) {
        self.preloads.prefetching = self.preloads.prefetching.saturating_sub(1);
        let ok = result.as_ref().is_ok_and(Response::is_success);
        self.preload_events(serial, ok);
        self.start_prefetches();
    }
}

/// The URL of the `href` of a `link`, if it is not empty.
fn link_url(element: &ElementData, base: &Url) -> Option<Url> {
    let href = element.attr("href")?.trim_matches(is_html_whitespace);
    if href.is_empty() {
        return None;
    }
    base.join(href).ok()
}
