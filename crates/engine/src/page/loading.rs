//! Loading: network completions, and the document of a navigation (or an
//! error page). The subresources of a document are in
//! `crate::document`.
//!
//! With JavaScript off, a document is parsed to the end at once
//! (`parse_html*`, no journal); the document state then walks it once. With
//! JavaScript on, the parser runs in steps (`HtmlParser`), which stop at
//! each script end tag; the document state processes the journal after
//! each step, so the loads of the elements start as they are inserted.
//! The script runtime drives the steps and runs the scripts at their place
//! (`script.rs`, feature 5c).
//!
//! A document with a script runtime is loaded when its `load` event has
//! fired ([`Page::is_fully_loaded`]); requests that scripts start after it
//! do not count. Without a runtime, it is loaded when no request runs
//! after a layout.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use encoding_rs::Encoding;
use swb_dom::{Document, HtmlParser};
use swb_net::{Origin, Response, Url, escape_html};

use super::late::LateWait;
use super::{LoadState, Page, about_blank};
use crate::access::ImageKey;
use crate::document::{DocumentInit, DocumentState, indicated};
use crate::referrer::Initiator;
use crate::resources::{ImageState, Images, Pending};

/// A parsed or new document and its parser.
pub(super) struct Parsed {
    pub(super) dom: Document,
    pub(super) parser: Option<HtmlParser>,
    pub(super) encoding: &'static Encoding,
    /// The content type of the document.
    pub(super) content_type: String,
    /// The time of a parse to the end (a parse in steps measures itself).
    pub(super) parse: Duration,
    /// The policy of the response's `Referrer-Policy` header.
    pub(super) referrer_policy: Option<swb_net::ReferrerPolicy>,
    /// The value of the response's `Refresh` header.
    pub(super) refresh: Option<String>,
}

impl Parsed {
    /// A generated document (text, an image, an error message) of
    /// `content_type`, parsed to the end, in UTF-8.
    pub(super) fn complete(dom: Document, content_type: &str) -> Parsed {
        Parsed {
            dom,
            parser: None,
            encoding: encoding_rs::UTF_8,
            content_type: content_type.to_owned(),
            parse: Duration::ZERO,
            referrer_policy: None,
            refresh: None,
        }
    }
}

/// The most real time that one turn of a page with painted frames spends on the responses
/// that are there, but for the last one. The script of a page can ask for a layout in the
/// `load` event of each image: without a limit, 200 images that arrived during a layout
/// stopped a scroll for 5 s (ADR 0188 section 6).
const NETWORK_BUDGET: Duration = Duration::from_millis(8);

/// How the current turn stands with the responses ([`Page::accept_completions`]).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct NetworkTurn {
    /// The turn has used its time. The window looks at the network before
    /// [`Page::pump`] too, once for each response.
    pub(super) spent: bool,
    /// Responses may be left in the loader, which wakes the window once for each.
    behind: bool,
}

impl Page {
    /// Processes completed network requests without blocking. Returns true
    /// if anything changed that needs a repaint.
    pub fn process_network(&mut self) -> bool {
        // The documents of frames without a request (`about:srcdoc`,
        // `about:blank`) commit as if they arrived first.
        let mut changed = self.run_frame_navigations();
        // While a script runtime holds the state, the completions wait in
        // the loader. In virtual time they also wait while the pipeline of a
        // `MediaSource` decodes an append (M15 step 3b1): its events come
        // before the page's next fetch completes, whatever the speed of the
        // threads (`accept_completion` keeps them in order).
        if !self.lent {
            changed |= self.release_media_held();
        }
        changed |= self.accept_completions();
        // The completions that a slow replay made late come at their time.
        changed |= self.release_due_late();
        changed |= self.release_held_if_no_updates();
        if changed {
            // A loaded image or style sheet can move the content.
            self.note_hover_stale();
        }
        changed
    }

    /// Handles the completions that are there. A page that paints frames stops after
    /// [`NETWORK_BUDGET`]: it draws, and the next turn goes on.
    fn accept_completions(&mut self) -> bool {
        if self.network_turn.spent {
            return false;
        }
        let limited = self.paints_frames && !self.clock.is_virtual();
        let end = limited.then(|| Instant::now() + NETWORK_BUDGET);
        let mut changed = false;
        while !self.lent {
            let Some(completion) = self.loader.try_recv() else {
                self.network_turn.behind = false;
                break;
            };
            changed |= self.accept_completion(completion);
            if end.is_some_and(|end| Instant::now() >= end) {
                self.network_turn = NetworkTurn {
                    spent: true,
                    behind: true,
                };
                break;
            }
        }
        changed
    }

    /// True if responses wait for the next turn ([`Page::pump`]), which is due now then.
    pub fn network_behind(&self) -> bool {
        self.network_turn.behind
    }

    /// True if the page and all its subresources are loaded. Layout can
    /// discover more resources (background images), so the page is laid
    /// out first. With a script runtime: the `load` event has fired (it
    /// waited for the same resources; requests that scripts start later do
    /// not count).
    pub fn is_fully_loaded(&mut self) -> bool {
        if self.state == LoadState::LoadingDocument || self.has_media_held() {
            return false;
        }
        if let Some(script) = &self.script {
            return script.document_loaded();
        }
        if self.is_loading() {
            return false;
        }
        self.update_layout();
        if self.is_loading() {
            return false;
        }
        // Frames that start loading later do not make the page load again.
        self.check_frame_loads();
        self.frames.top_mut().load_fired = true;
        true
    }

    /// After a layout, which can start loads: a page without scripts has no `load`
    /// event, so the end of its loads ends the cache mode of its navigation.
    pub(super) fn check_loaded_without_script(&mut self) {
        if self.script.is_none() && !self.is_loading() {
            self.loader.set_cache_mode(swb_net::CacheMode::Default);
        }
    }

    /// True if the load that [`Page::wait_until_loaded`] waits for is over,
    /// without a layout.
    fn load_done(&self) -> bool {
        if self.state == LoadState::LoadingDocument {
            return false;
        }
        match &self.script {
            Some(script) => script.document_loaded(),
            None => !self.is_loading(),
        }
    }

    /// Blocks until the page and all subresources are loaded, or until
    /// `timeout` passes. Returns true if loading completed.
    pub fn wait_until_loaded(&mut self, timeout: Duration) -> bool {
        if self.lent {
            // The completions wait for the state; waiting here would not end.
            return false;
        }
        // A timeout too large to represent means "no deadline".
        let deadline = Instant::now().checked_add(timeout);
        let before = self.workers.enter_loop(deadline);
        let loaded = self.wait_until_loaded_until(deadline);
        self.workers.leave_loop(before);
        loaded
    }

    fn wait_until_loaded_until(&mut self, deadline: Option<Instant>) -> bool {
        loop {
            // A removed frame no longer delays the `load` event.
            self.check_load_after_frame_removal();
            if self.load_done() {
                // Layout can discover more resources (web fonts, background
                // images), also after a frame navigation, which takes no
                // completion. With a runtime, the check of the load event
                // lays out.
                if self.script.is_none() {
                    self.update_layout();
                }
                if self.load_done() {
                    break;
                }
                continue;
            }
            if self.run_frame_navigations() {
                continue;
            }
            let now = Instant::now();
            let mut remaining = match deadline {
                Some(d) if now >= d => return false,
                Some(d) => d - now,
                None => Duration::from_secs(3600),
            };
            // Timers of the document run while it loads (JavaScript on).
            if let Some(next) = self.next_task_instant() {
                remaining = remaining.min(next.saturating_duration_since(now));
            }
            match self.late_wait() {
                LateWait::Arrived => continue,
                // Virtual time: the clock jumps to what is due next, a late
                // completion or a task of a script. Not to a frame or an
                // idle period: this loop runs none, so one that is due would
                // hold the clock for ever.
                LateWait::Only => {
                    let due = self.late_next_due().unwrap_or(f64::INFINITY);
                    let target = self.next_task_of_all().map_or(due, |time| time.min(due));
                    if target.is_finite() && !self.workers.wait_for_network() {
                        if self.workers.pass(target, false) {
                            self.clock.advance_to(target);
                            self.release_due_late();
                        }
                        self.run_due_tasks();
                        continue;
                    }
                }
                LateWait::No => {}
            }
            // The question for the next task walks the frames: only with such workers.
            if self.workers.take_turns()
                && self.next_task_instant().is_none()
                && self.settle_workers(None)
            {
                self.run_due_tasks();
                continue;
            }
            if let Some(completion) = self.loader.recv_timeout(remaining) {
                match completion.late {
                    Some(late) => self.hold_late(completion, late),
                    None => {
                        self.handle_completion(completion);
                    }
                }
            }
            self.release_due_late();
            self.run_due_tasks();
        }
        true
    }

    /// Handles one completed request. Completions of requests that were
    /// cancelled (by a navigation or by [`Page::stop`]) are not pending and
    /// are ignored.
    pub(super) fn handle_completion(&mut self, completion: swb_net::Completion) -> bool {
        if self.document_request == Some(completion.id) {
            self.document_request = None;
            self.document_loaded(completion.result);
            return true;
        }
        if let Some(frame) = self.frames.take_request(completion.id) {
            // The parent's entry, before the events of the frame.
            if let Some(parent) = self.frames.get(frame).and_then(|f| f.parent) {
                if let Some(doc) = self.doc_of_mut(parent) {
                    doc.note_resource_end(completion.id, completion.timing, completion.followed);
                }
                self.deliver_resource_entries(parent);
            }
            self.frame_document_arrived(frame, completion.result);
            // The frame may be the last load that the page waits for.
            self.check_load_event();
            return true;
        }
        if let Some(frame) = self.frames.by_client(completion.client) {
            let handled = self.frame_completion(frame, completion);
            self.check_frame_loads();
            self.check_load_event();
            return handled;
        }
        let Some((doc, fonts)) = self.parts() else {
            return false;
        };
        if doc.is_api_fetch(completion.id) {
            doc.api_fetch_completed(
                completion.id,
                completion.result,
                completion.kind,
                completion.reservation,
                completion.timing,
                completion.followed,
            );
            self.deliver_api_fetches();
            return true;
        }
        let Some(pending) = doc.requests.pending.remove(&completion.id) else {
            return false;
        };
        let sheet = matches!(pending, Pending::Stylesheet { .. } | Pending::Import { .. });
        doc.note_resource_end(completion.id, completion.timing, completion.followed);
        doc.handle_completion(
            pending,
            completion.result,
            completion.kind,
            completion.prepared,
            fonts,
        );
        if !doc.is_loading() && self.state == LoadState::Complete {
            log::info!("loaded {}", self.url.as_ref().map_or("", Url::as_str));
        }
        // The entry is there before the events of the load.
        self.deliver_resource_entries(crate::frames::FrameId::TOP);
        // The events of images and style sheets fire before the `load`
        // event that this completion may allow.
        self.deliver_element_events();
        self.deliver_font_events();
        self.deliver_scripts(sheet);
        true
    }

    fn document_loaded(&mut self, result: Result<Response, swb_net::NetError>) {
        let response = match result {
            Ok(r) => r,
            Err(e) => {
                self.show_error(&format!("Cannot load page: {e}"));
                return;
            }
        };
        // "No Content" and "Reset Content": the page keeps its document (HTML
        // "navigate", the steps for a null document).
        if self.downloads.is_enabled() && matches!(response.status, 204 | 205) {
            self.end_without_document();
            return;
        }
        if !response.is_success() {
            log::warn!("{}: HTTP {}", response.url, response.status);
        }
        if response.redirected {
            self.set_redirected();
        }
        if self.downloads.takes(&response) {
            let pending = self.pending.as_mut();
            let (slot, no_file) = pending.map_or((None, false), |p| (p.download.take(), p.no_file));
            if no_file {
                log::info!("not saving a file from a sandbox");
            } else {
                self.keep_response(slot, response);
            }
            self.end_without_document();
            return;
        }
        self.set_response(response.status, response.body.len() as u64);
        if let Some(pending) = &mut self.pending {
            pending.opener_policy =
                crate::windows::Policy::of_response(&response.url, &response.headers);
        }
        if let Some(parsed) = self.media_document(&response) {
            self.set_document(parsed, response.url, Images::default());
            return;
        }
        match self.parse_response(&response, self.javascript, swb_dom::MAX_NODES) {
            Ok((parsed, images)) => self.set_document(parsed, response.url, images),
            Err(essence) => self.show_error(&format!("Cannot display content of type {essence}")),
        }
    }

    /// The document of `response`: HTML (parsed in steps if `steps`, the
    /// parse of a document with a script runtime), text in a `pre`, or an
    /// image in an `img`, with the page's scripting flag. An image is
    /// already in the returned images. The error is the MIME type essence
    /// of a type that swb cannot show.
    pub(super) fn parse_response(
        &self,
        response: &Response,
        steps: bool,
        max_nodes: usize,
    ) -> Result<(Parsed, Images), String> {
        let content_type = response.content_type();
        let essence = content_type
            .as_ref()
            .map_or("text/html", |c| c.essence.as_str());
        let mut images = Images::default();
        let mut parsed = if essence == "text/html" || essence == "application/xhtml+xml" {
            let charset = content_type.as_ref().and_then(|c| c.charset.as_deref());
            let mut parsed = self.parse_document(&response.body, charset, steps, max_nodes);
            essence.clone_into(&mut parsed.content_type);
            parsed
        } else if self.downloads.shows_as_text(essence) {
            let text = String::from_utf8_lossy(&response.body);
            Parsed::complete(
                swb_dom::parse_html_with(
                    &format!("<pre>{}</pre>", escape_html(&text)),
                    self.javascript,
                ),
                essence,
            )
        } else if essence.starts_with("image/") {
            // The image is already here; the generated <img> uses it
            // without fetching it again.
            let state = ImageState::decode(&response.url, response, &images.counting);
            let key = ImageKey::no_cors(response.url.clone());
            images.by_url.insert(key.clone(), state);
            images.note_own_image(&key);
            if let Some(animation) = swb_paint::Animation::probe(&response.body) {
                images.start_animation(&key, animation, 0.0);
            }
            Parsed::complete(
                swb_dom::parse_html_with(
                    &format!(
                        "<body style=\"margin:0\"><img src=\"{}\">",
                        escape_html(response.url.as_str())
                    ),
                    self.javascript,
                ),
                essence,
            )
        } else {
            return Err(essence.to_owned());
        };
        parsed.referrer_policy = swb_net::ReferrerPolicy::of_response(&response.headers);
        let values: Vec<&str> = response.headers.get_all("refresh").collect();
        parsed.refresh = (!values.is_empty()).then(|| values.join(", "));
        Ok((parsed, images))
    }

    /// Parses an HTML document from its bytes with the page's scripting
    /// flag: in steps if `steps` (a document with a script runtime), else
    /// to the end at once, with at most `max_nodes` nodes.
    fn parse_document(
        &self,
        bytes: &[u8],
        charset: Option<&str>,
        steps: bool,
        max_nodes: usize,
    ) -> Parsed {
        if steps {
            let (text, name) = swb_dom::decode_html_bytes(bytes, charset);
            let mut dom = Document::new();
            dom.set_max_nodes(max_nodes);
            let parser = HtmlParser::new(&mut dom, &text, true);
            return Parsed {
                dom,
                parser: Some(parser),
                encoding: encoding_for(name),
                content_type: "text/html".to_owned(),
                parse: Duration::ZERO,
                referrer_policy: None,
                refresh: None,
            };
        }
        let started = Instant::now();
        let (dom, name) =
            swb_dom::parse_html_bytes_limited(bytes, charset, self.javascript, max_nodes);
        Parsed {
            dom,
            parser: None,
            encoding: encoding_for(name),
            content_type: "text/html".to_owned(),
            parse: started.elapsed(),
            referrer_policy: None,
            refresh: None,
        }
    }

    fn show_error(&mut self, message: &str) {
        log::warn!("{message}");
        self.show_message("Cannot load page", message);
    }

    /// Says in this new page that the page of `url` ended with an error of the browser,
    /// which a front end that has a thread for each page can catch. A reload loads `url`.
    pub fn show_ended(&mut self, url: Url) {
        self.url = Some(url);
        self.show_message(
            "This page stopped working",
            "The browser had an error in it. Load the page again to go on.",
        );
    }

    /// Commits the pending navigation with a page that shows a heading and
    /// a message, and sets the error to the message (the load failed).
    pub(super) fn show_message(&mut self, heading: &str, message: &str) {
        self.error = Some(message.to_owned());
        let html = format!(
            "<!DOCTYPE html><title>Error</title><body style=\"font-family:sans-serif;margin:2em\"><h1>{}</h1><p>{}</p>",
            escape_html(heading),
            escape_html(message)
        );
        let url = self.url.clone().unwrap_or_else(about_blank);
        let parsed = Parsed::complete(
            swb_dom::parse_html_with(&html, self.javascript),
            "text/html",
        );
        self.set_document(parsed, url, Images::default());
        self.state = LoadState::Failed;
    }

    /// Drops the document with its script runtime and its frames: its web fonts leave the
    /// font context.
    fn drop_document(&mut self) {
        self.script = None;
        self.agents.reset();
        self.doc = None;
        self.reset_frames();
        self.lent = false;
        self.fonts.reset_web_fonts();
    }

    /// Commits the pending navigation with the document `parsed`. `images`
    /// contains images that are already loaded.
    fn set_document(&mut self, parsed: Parsed, url: Url, images: Images) {
        let navigation = self.navigation_info();
        let pending = self.pending.as_ref();
        let initiator = pending.and_then(|p| p.initiator.clone());
        let opener_policy = pending.map(|p| p.opener_policy).unwrap_or_default();
        let from_browser = pending.is_some_and(|p| p.from_browser);
        let (creator_origin, creator_url) = creator_of_blank(&url, initiator.as_ref());
        let cache = pending.map(|p| p.cache).unwrap_or_default();
        self.loader.set_cache_mode(cache);
        let sent = pending
            .and_then(|p| p.sent_referrer.as_ref())
            .map_or(swb_net::Sent::NoHop, |slot| slot.get());
        let scroll_target = self.commit_navigation(&url);
        // The old document and its frames see `pagehide` and `unload` first.
        self.unload_frames();
        self.unload_document();
        // Its `fetch()` calls end with it: a request that still runs gives
        // its place to the requests of the new document.
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.abandon_api_fetches();
        }
        // Requests that are still pending belong to the previous document
        // (for example images that a restyle of it started).
        self.loader.cancel_all();
        self.document_request = None;
        // Completions that waited for a rendering update belong to the old
        // document.
        self.held = super::completions::HeldCompletions::default();
        self.drop_document();
        self.url = Some(url.clone());
        // The pointer stays where it is; the next mouse movement updates the
        // hover state for the new document.
        self.input = self.input.for_new_document();
        // The document starts at the zoom of its host, with no `resize`.
        self.start_document_zoom(&url);
        self.state = LoadState::Complete;
        let mut doc = DocumentState::new(DocumentInit {
            referrer_policy: parsed.referrer_policy.unwrap_or_default(),
            dom: parsed.dom,
            parser: parsed.parser,
            url,
            encoding: parsed.encoding,
            content_type: parsed.content_type,
            images,
            loader: Rc::clone(&self.loader),
            clock: self.clock.clone(),
            storage: self.storage.clone(),
            view: self.view,
            scroll_target,
            parse: parsed.parse,
            client: self.loader.new_client(),
            origin: creator_origin,
            site_for_cookies: None,
            frame: false,
            fallback_base: creator_url.clone(),
            creator_url,
            style_budget: None,
            body_budget: None,
            blobs: crate::document::Blobs::default(),
            font_budget: None,
            fonts: Rc::clone(&self.lent_fonts),
            node_room: None,
            animations: crate::document::AnimationSetting {
                enabled: self.animations,
                origin: self.clock.now(),
                room: Some(Rc::clone(&self.maker.animation_room)),
            },
            media: self.maker.media.clone(),
        });
        set_target(&mut doc);
        doc.history = self.history_info();
        doc.navigation = navigation;
        if !doc.is_loading() {
            log::info!("loaded {}", self.url.as_ref().map_or("", Url::as_str));
        }
        let top = self.frames.top_mut();
        let site = crate::frames::storage_site_of(&doc.origin(), doc.cookie_url(), false);
        // As in a frame (`commit_frame`): the activation stays through a
        // commit of the same site, and the document reads the frame's.
        let stays =
            top.origin == Some(doc.origin()) || (site.is_some() && top.storage_site == site);
        if !stays {
            top.activation = None;
            top.activation_seq = 0;
        }
        doc.refresh_header = parsed.refresh;
        if let Some(seat) = &self.seat {
            let by_user = from_browser && !stays;
            if seat.commit(doc.url(), &doc.origin(), opener_policy, by_user) {
                top.name.clear();
            }
        }
        doc.user_activation = top.activation;
        doc.activation_seq = top.activation_seq;
        doc.activations = Rc::clone(&self.maker.activations);
        // `document.referrer` is the header of the last hop (Referrer Policy, "set the
        // referrer of the document"); a document that no request made computes it.
        doc.referrer = crate::referrer::document_referrer(sent)
            .unwrap_or_else(|| initiator.map_or_else(String::new, |i| i.referrer(doc.url())));
        doc.dialogs = Some(Rc::clone(&self.maker.dialogs));
        self.maker.dialogs.page_changed(&doc.origin());
        doc.workers = Some(Arc::clone(self.workers.pool()));
        doc.pointer_lock.set_host(self.input.lock_host);
        top.origin = Some(doc.origin());
        top.trustworthy = swb_net::is_potentially_trustworthy(doc.cookie_url());
        top.storage_site = site;
        self.doc = Some(Box::new(doc));
        self.start_scripts();
        if self.script.is_none() {
            // No `load` event will come.
            self.note_page_refresh();
        }
        self.update_frames(super::FrameId::TOP);
    }
}

/// Sets the target of the fragment of the URL of the new document `doc`, without a
/// restyle: its styles are not computed yet.
fn set_target(doc: &mut DocumentState) {
    doc.states.target = doc
        .url()
        .fragment()
        .and_then(|fragment| indicated(doc.dom(), fragment));
}

/// The origin of a top-level document at `url` that it does not get from its URL, and the
/// URL for its storage and its base URL: `about:blank` has those of the document that asked
/// for it (HTML "determining the origin").
fn creator_of_blank(url: &Url, initiator: Option<&Initiator>) -> (Option<Origin>, Option<Url>) {
    let Some(creator) = initiator.filter(|_| crate::windows::is_about_blank(url)) else {
        return (None, None);
    };
    let creator_url = if creator.url.scheme() == "about" {
        Url::parse(&creator.origin.ascii_serialization()).ok()
    } else {
        Some(creator.url.clone())
    };
    (Some(creator.origin.clone()), creator_url)
}

/// The encoding of an encoding name from the decoder.
fn encoding_for(name: &str) -> &'static Encoding {
    Encoding::for_label(name.as_bytes()).unwrap_or(encoding_rs::UTF_8)
}
