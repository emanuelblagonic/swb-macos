//! The subresources of a document: the requests of stylesheets, images
//! (also video posters) and web font files, their completions, the
//! selection of image sources, and the web fonts that layout asks for
//! (ADR 0022).
//!
//! Web fonts: after each layout the document takes the faces that the
//! text crate requested and loads their sources in order: a `url()`
//! through the loader (each URL once), a `local()` source loads at once
//! from the installed fonts. A face whose sources all fail is marked as
//! failed. Each arriving font invalidates the layout; the next layout uses
//! it and can request more faces. Loading waits for fonts like for images,
//! so headless rendering and `page.waitForLoad` see the final fonts.
//!
//! Image sources with `sizes="auto"`: a lazy-loaded `img` whose source
//! depends on the width of its own box is selected after each layout, and
//! again when the width (or the viewport or the scale) changes
//! (<https://html.spec.whatwg.org/multipage/images.html#parse-a-sizes-attribute>).
//! This does not loop: such an image has size containment (user-agent
//! style sheet), so its box does not depend on its source; and each image
//! selects at most [`MAX_AUTO_SELECTIONS`](crate::resources::MAX_AUTO_SELECTIONS)
//! times (an image with `sizes=" auto"` has no containment).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use encoding_rs::Encoding;
use swb_dom::{NodeId, QuirksMode};
use swb_layout::{FragmentRef, FragmentTree, ReplacedSizes as _};
use swb_net::{
    Destination, Integrity, NetError, Prepared, Request, Reservation, Response, ResponseKind, Url,
};
use swb_text::{FontContext, WebFaceId};

use super::DocumentState;
use super::changes::LoadPlan;
use crate::access::{Access, ImageKey};
use crate::image_decode::{self, DecodedFile};
use crate::image_source;
use crate::resources::{AutoSizes, ImageState, Images, Pending, Requests};
use crate::web_fonts::{FACE_COST, FontFile, LOCAL_FACE_COST, Source};

/// The image elements whose source a script wrote since the last selection.
#[derive(Clone, Copy)]
enum Rewritten<'a> {
    None,
    These(&'a HashSet<NodeId>),
    /// It can be any of them.
    All,
}

impl Rewritten<'_> {
    fn contains(self, node: NodeId) -> bool {
        match self {
            Rewritten::None => false,
            Rewritten::These(nodes) => nodes.contains(&node),
            Rewritten::All => true,
        }
    }
}

impl DocumentState {
    /// Handles the completion of a subresource request.
    pub(crate) fn handle_completion(
        &mut self,
        pending: Pending,
        result: Result<Response, NetError>,
        kind: ResponseKind,
        prepared: Option<Prepared>,
        fonts: &mut FontContext,
    ) {
        match pending {
            Pending::Stylesheet { owner, serial } => {
                self.stylesheet_arrived(owner, serial, result, kind);
            }
            Pending::Import { url } => self.import_arrived(&url, result, kind),
            Pending::Font { url } => self.font_file_arrived(&url, result, fonts),
            Pending::Script { target, mode } => self.script_arrived(target, mode, result),
            Pending::Preload { key, serial } => self.preload_arrived(&key, serial, &result),
            Pending::Prefetch { serial } => self.prefetch_arrived(serial, &result),
            Pending::Image { key: url } => {
                let (decoded, held) = DecodedFile::of(prepared)
                    .map_or((None, None), |file| (Some(file.image), file.held));
                self.images.note_origin(&url, &self.origin(), &result, kind);
                let no_room =
                    |images: &Images| matches!(&result, Ok(r) if images.exceeds_budget(&r.body));
                // An image that another thread decoded has its room.
                let full = held.is_none() && no_room(&self.images);
                self.sweep_blob_images(full);
                let too_big = full && no_room(&self.images);
                let source_bytes = result.as_ref().map_or(0, |r| r.body.len());
                // The file of an animated image (GIF, WebP, APNG) stays for its frames.
                let animation = (!too_big)
                    .then(|| result.as_ref().ok())
                    .flatten()
                    .filter(|r| r.is_success())
                    .and_then(|r| swb_paint::Animation::probe(&r.body));
                let state = if too_big {
                    log::warn!("image {url}: the images of frame documents have no room left");
                    ImageState::Failed
                } else if let Some(decoded) = decoded {
                    ImageState::from_decoded(&url.url, decoded)
                } else {
                    ImageState::from_fetch(&url.url, &result, &self.images.counting)
                };
                self.images.by_url.insert(url.clone(), state);
                let animated = animation.is_some();
                if let Some(animation) = animation {
                    let now = self.image_now();
                    self.images.start_animation(&url, animation, now);
                }
                let ok = self.images.admit_with(&url, source_bytes, held);
                self.images
                    .note_blob(&url, result.ok().filter(|_| !animated));
                self.images.load_ended(&url);
                self.image_done(&url, ok);
                self.image_arrived();
            }
        }
    }

    fn stylesheet_arrived(
        &mut self,
        owner: NodeId,
        serial: u64,
        result: Result<Response, NetError>,
        kind: ResponseKind,
    ) {
        let Some(sheet) = self.sheets.of(owner).filter(|s| s.serial == serial) else {
            // The element left the document or loads another sheet now.
            return;
        };
        match result {
            Ok(response) if response.is_success() => {
                if let Some(budget) = self.style_budget.clone() {
                    // The style sheets of frame documents share a budget.
                    if let Some(held) = Reservation::new(&budget, response.body.len()) {
                        sheet.held = Some(held);
                    } else {
                        log::warn!(
                            "stylesheet {}: the style sheets of frame documents hold {} of {} bytes, one of {} bytes does not fit",
                            response.url,
                            budget.used(),
                            budget.limit(),
                            response.body.len()
                        );
                        sheet.failed = true;
                        self.sheet_event(owner, false);
                        self.invalidate_sheet_of(owner);
                        return;
                    }
                }
                let text = self.sheet_text(&response, kind, self.encoding);
                let Some(index) = self.sheets.position(owner) else {
                    return;
                };
                if let Some(sheet) = self.sheets.of(owner) {
                    sheet.set_css(Some(text.css.to_string()), false);
                    sheet.encoding = text.encoding;
                    sheet.base_url = response.url;
                    sheet.kind = kind;
                }
                self.start_sheet_imports(index);
            }
            Ok(response) => {
                log::warn!(
                    "stylesheet {} failed: HTTP {}",
                    response.url,
                    response.status
                );
                sheet.failed = true;
                self.sheet_event(owner, false);
            }
            Err(e) => {
                log::warn!("stylesheet failed: {e}");
                sheet.failed = true;
                self.sheet_event(owner, false);
            }
        }
        self.invalidate_sheet_of(owner);
    }

    /// The text of the style sheet in `response`, and its encoding: `fallback` if nothing
    /// tells it. A response of another type is an empty sheet, but without an error
    /// (measured in Chromium 159); a document in quirks mode takes any type from its own
    /// origin.
    pub(super) fn sheet_text(
        &mut self,
        response: &Response,
        kind: ResponseKind,
        fallback: &'static Encoding,
    ) -> SheetText {
        let content_type = response.content_type();
        let readable = super::cssom::is_readable(&self.url, &response.url, kind);
        if !readable {
            self.resource_timings.note_unreadable_sheet();
        }
        let quirks = self.dom.quirks_mode == QuirksMode::Quirks;
        if let Some(other) = content_type.as_ref().filter(|t| t.essence != "text/css")
            && !(quirks && super::cssom::origin_clean(&self.url, &response.url))
        {
            log::warn!(
                "{} is no style sheet: its type is {}",
                response.url,
                other.essence
            );
            return SheetText {
                css: Arc::from(""),
                encoding: fallback,
            };
        }
        let charset = content_type.and_then(|c| c.charset);
        let text = decode_css(&response.body, charset.as_deref(), fallback);
        let policy = swb_net::ReferrerPolicy::of_response(&response.headers);
        self.css_sources.note(&text.css, &response.url, policy);
        text
    }

    /// Starts the loads that a drain of the journal found. `full` selects
    /// the sources of all images of the document (a walk of the whole
    /// document), else those of `plan.images`.
    pub(super) fn start_plan(&mut self, plan: LoadPlan, full: bool) {
        self.start_stylesheets(plan.sheets);
        for url in plan.posters {
            self.start_poster(url);
        }
        if full {
            // The journal does not say which sources a script wrote.
            self.images.sources_outdated = false;
            self.select_images(None, Rewritten::All);
        } else if !plan.images.is_empty() {
            self.select_images(Some(&plan.images), Rewritten::These(&plan.changed_images));
        }
    }

    /// Starts the requests of the external stylesheets `loads` (owner,
    /// load number, URL); a stylesheet that the document may not load
    /// fails.
    fn start_stylesheets(&mut self, loads: Vec<(NodeId, u64, Url)>) {
        for (owner, serial, url) in loads {
            if !self.may_load_resource(&url) {
                if let Some(sheet) = self.sheets.of(owner) {
                    sheet.failed = true;
                }
                self.sheet_event(owner, false);
                continue;
            }
            #[cfg(test)]
            self.load_log.push(format!("style {url}"));
            let mut request = Request::get(url, Destination::Style);
            request.referrer_policy = crate::referrer::element_policy(&self.dom, owner);
            if let Some(link) = self.dom.element(owner) {
                Access::of_element(link).apply(&mut request);
                request.integrity = link.attr("integrity").and_then(Integrity::of_element);
            }
            self.share_request_download(&mut request);
            let blocking =
                self.sheets.of(owner).is_some_and(|s| s.blocks_scripts) && self.is_in_head(owner);
            let id = self.start_recorded(request, "link", blocking);
            self.requests
                .pending
                .insert(id, Pending::Stylesheet { owner, serial });
        }
    }

    /// Selects the source of each image of the document for the current
    /// viewport and scale (`crate::image_source`) and starts loading the
    /// new ones: when the subresources of a document start to load, and at
    /// the next style computation after a viewport or scale change
    /// (`Images::sources_outdated`), so that a series of resize events
    /// selects once. An image whose source changes keeps its current image
    /// until the new one has loaded (`Images::reselect`); the dimension
    /// sources change at once.
    pub(super) fn select_image_sources(&mut self) {
        self.images.sources_outdated = false;
        self.select_images(None, Rewritten::None);
    }

    /// Selects the sources of the images `only` (in tree order), or of all
    /// images of the document, and starts loading the new ones. A script wrote the source
    /// of the elements `changed`: if they have none any more, or it does not load, the old
    /// image goes.
    fn select_images(&mut self, only: Option<&[NodeId]>, changed: Rewritten<'_>) {
        if only.is_none() {
            // `stop` cancels requests but leaves their images `Loading`
            // (`stop_loading` forgets them); this is a safety net for a
            // full selection, which walks the document anyway.
            let in_flight: HashSet<&ImageKey> = self
                .requests
                .pending
                .values()
                .filter_map(|p| match p {
                    Pending::Image { key } => Some(key),
                    _ => None,
                })
                .collect();
            self.images.forget_cancelled(&in_flight);
        }
        let env = self.media_environment();
        let doc = &self.dom;
        let base = self.base_url.value();
        let selections = match only {
            Some(nodes) => image_source::select_images(doc, base, &env, nodes.iter().copied()),
            None => image_source::select_images(
                doc,
                base,
                &env,
                doc.shadow_including_descendants(NodeId::DOCUMENT),
            ),
        };
        // The dimension sources change only for the nodes of `only` that
        // had one or get one; `Arc::make_mut` clones only a shared map.
        match only {
            Some(nodes) => {
                for node in nodes {
                    if self.states.dimension_sources.contains_key(node) {
                        Arc::make_mut(&mut self.states.dimension_sources).remove(node);
                    }
                }
            }
            None => self.states.dimension_sources = Arc::default(),
        }
        let mut loads = Vec::new();
        let mut auto_nodes = Vec::new();
        for (node, selection) in selections {
            if let Some(source) = selection.dimension_source {
                Arc::make_mut(&mut self.states.dimension_sources).insert(node, source);
            }
            // The width of the box decides: selected after layout.
            if selection.auto {
                auto_nodes.push(node);
                continue;
            }
            // Without a candidate, the image stays as it is (the
            // specification returns early), but it loads nothing more.
            let changed = changed.contains(node);
            let missing = self.images.missing(node);
            if let Some(image) = selection.image {
                let url = image.key.clone();
                if self.images.reselect(node, image, changed) {
                    loads.push((node, url));
                } else if self.images.by_url.contains_key(&url) {
                    self.lazy_known(node, &url);
                }
            } else {
                self.lazy_cancel(node);
                if changed {
                    self.images.drop_selected(node);
                }
            }
            if changed && missing != self.images.missing(node) {
                self.image_arrived();
            }
        }
        self.update_auto_images(only, auto_nodes);
        for (node, url) in loads {
            self.start_node_image(node, url);
        }
    }

    /// Sets the images that wait for their width, with the state of their
    /// last selection. With `only`, the other images keep their place, and
    /// the list is not touched when no node of `only` is or becomes auto.
    fn update_auto_images(&mut self, only: Option<&[NodeId]>, auto_nodes: Vec<NodeId>) {
        if let Some(nodes) = only
            && auto_nodes.is_empty()
            && !nodes.iter().any(|n| self.images.auto_set.contains(n))
        {
            return;
        }
        let mut old: HashMap<NodeId, AutoSizes> = HashMap::new();
        let mut kept = Vec::new();
        let selected: HashSet<NodeId> = only.unwrap_or_default().iter().copied().collect();
        for (node, state) in std::mem::take(&mut self.images.auto) {
            if only.is_some() && !selected.contains(&node) {
                kept.push((node, state));
            } else {
                old.insert(node, state);
            }
        }
        kept.extend(
            auto_nodes
                .into_iter()
                .map(|node| (node, old.remove(&node).unwrap_or_default())),
        );
        self.images.auto_set = kept.iter().map(|(n, _)| *n).collect();
        self.images.auto = kept;
    }

    /// Forgets the image of an element that left the document.
    pub(super) fn forget_image(&mut self, node: NodeId) {
        self.lazy_forget(node);
        self.images.by_node.remove(&node);
        if self.images.auto_set.remove(&node) {
            self.images.auto.retain(|(n, _)| *n != node);
        }
        if self.states.dimension_sources.contains_key(&node) {
            Arc::make_mut(&mut self.states.dimension_sources).remove(&node);
        }
    }

    /// Starts loading the image of `key`, unless it is known already or
    /// the document may not load it (then it fails).
    /// `node` is the element that shows it, if one does.
    pub(crate) fn start_image(&mut self, key: ImageKey, node: Option<NodeId>) {
        let initiator = self.image_initiator(node);
        self.start_image_request(key, node, initiator, |state, request| {
            if let Some(node) = node {
                request.referrer_policy = crate::referrer::element_policy(&state.dom, node);
            }
        });
    }

    /// Starts loading the image at `url` that a style names (`background-image` and the
    /// like). Its referrer is the style sheet that names it, under the policy of the sheet's
    /// response, or the document and the default policy for a style of the document itself.
    pub(crate) fn start_css_image(&mut self, url: Url) {
        let key = ImageKey::no_cors(url);
        self.images.blobs.note_style(&key);
        self.start_image_request(key, None, "css", |state, request| {
            state.css_sources.apply(request);
        });
    }

    /// The poster of a `video` (the `initiatorType` is `video`).
    fn start_poster(&mut self, key: ImageKey) {
        self.start_image_request(key, None, "video", |_, _| {});
    }

    fn start_image_request(
        &mut self,
        key: ImageKey,
        node: Option<NodeId>,
        initiator: &'static str,
        setup: impl FnOnce(&mut DocumentState, &mut Request),
    ) {
        if self.images.by_url.contains_key(&key) {
            self.images.unpack(&key);
            return;
        }
        if !self.may_load_resource(&key.url) {
            self.images.by_url.insert(key.clone(), ImageState::Failed);
            self.images.load_ended(&key);
            return;
        }
        log::debug!("image request: {key}");
        #[cfg(test)]
        self.load_log.push(format!("image {key}"));
        self.images.by_url.insert(key.clone(), ImageState::Loading);
        let mut request = Request::get(key.url.clone(), Destination::Image);
        key.access.apply(&mut request);
        setup(self, &mut request);
        self.share_request_download(&mut request);
        if self.paints_frames() && !self.clock.is_virtual() {
            let budget = self.images.budget().cloned();
            let place = node.and_then(|node| self.image_place(node));
            request.prepare = Some(image_decode::work(key.url.clone(), budget, place));
        }
        let id = self.start_recorded(request, initiator, false);
        self.requests.pending.insert(id, Pending::Image { key });
    }

    /// True if every stylesheet that blocks rendering arrived or failed:
    /// rendering can start. Only the `link` elements of the parser block
    /// (HTML "render-blocking": a script's `link` does not, unless it has
    /// `blocking=render`, which swb ignores). A page that adds a style sheet
    /// later (a lazy chunk with its CSS) keeps its styles and its layout
    /// while the sheet loads: the pending sheet is not in the stylist yet and
    /// joins when it arrives. Without this, every rectangle of the page was
    /// empty for the time of the load (found in M10 9c: a focus order that
    /// ran into an empty layout).
    pub(crate) fn stylesheets_settled(&self) -> bool {
        self.sheets
            .iter()
            .all(|sheet| !sheet.blocks_scripts || !sheet.is_loading())
    }

    /// Cancels the running requests (the page stopped loading): sheets
    /// that did not arrive are skipped, fonts that are loading fail.
    pub(crate) fn stop_loading(&mut self, fonts: &mut FontContext) {
        self.requests = Requests::default();
        // The parse ends here (HTML "abort a parser"), and so do the
        // fetches of scripts.
        self.parser = None;
        self.script_fetches = crate::resources::ScriptFetches::default();
        self.preloads = super::preload::Preloads::default();
        self.abandon_api_fetches();
        // The images of the cancelled requests are requested again by the
        // next selection or style computation.
        self.images.forget_cancelled(&HashSet::new());
        let mut sheets_dropped = false;
        self.imports.cancel();
        for sheet in self.sheets.iter_mut() {
            sheets_dropped |= sheet.stop_loading();
        }
        if sheets_dropped {
            self.invalidate_document_sheets();
            self.invalidate_shadow_sheets();
        }
        self.cancel_font_loads(fonts);
        self.invalidate_layout();
    }

    // ----- Images with `sizes="auto"` -----

    /// Selects the sources of the images that wait for the width of their
    /// box, after a layout, and starts loading the new ones. An image that
    /// has no box uses the width of its last selection, else `100vw`.
    pub(super) fn select_auto_sized_images(&mut self) {
        if self.images.auto.is_empty() {
            return;
        }
        let Some(tree) = &self.fragments else {
            return;
        };
        let env = self.media_environment();
        let env_key = [
            env.viewport_width.to_bits(),
            env.viewport_height.to_bits(),
            env.device_pixel_ratio.to_bits(),
        ];
        let nodes: Vec<NodeId> = self.images.auto.iter().map(|(node, _)| *node).collect();
        let widths = content_widths(tree, &nodes);
        let (doc, base) = (&self.dom, self.base_url.value());
        let mut loads: Vec<(NodeId, ImageKey)> = Vec::new();
        let mut known: Vec<(NodeId, ImageKey)> = Vec::new();
        for (index, node) in nodes.into_iter().enumerate() {
            let Some((_, state)) = self.images.auto.get_mut(index) else {
                continue;
            };
            if !state.update(widths.get(&node).copied(), env_key) {
                continue;
            }
            let width = state.width();
            let Some(image) = image_source::select_auto_image(doc, base, node, &env, width) else {
                continue;
            };
            let url = image.key.clone();
            if self.images.reselect(node, image, false) {
                loads.push((node, url));
            } else if self.images.by_url.contains_key(&url) {
                known.push((node, url));
            }
        }
        for (node, url) in known {
            self.lazy_known(node, &url);
        }
        for (node, url) in loads {
            self.start_node_image(node, url);
        }
    }

    // ----- Web fonts -----

    /// Gives the font context the `@font-face` rules of the stylist that
    /// apply in the current media environment, when the stylist or the
    /// environment changed.
    pub(super) fn update_web_font_faces(&mut self, fonts: &mut FontContext) {
        let env = self.media_environment();
        if self.web_fonts.env.as_ref() == Some(&env) {
            return;
        }
        let Some(stylist) = &self.stylist else {
            return;
        };
        let faces = stylist
            .font_faces(&env)
            .into_iter()
            .map(swb_layout::web_font_face)
            .collect();
        fonts.set_web_fonts(faces);
        self.web_fonts
            .release_faces(|id| fonts.web_font_sources(id).is_some());
        self.web_fonts.env = Some(env);
        self.font_faces_changed();
    }

    /// Starts loading the faces that the last layout requested.
    pub(super) fn start_font_loads(&mut self, fonts: &mut FontContext) {
        for id in fonts.take_web_font_requests() {
            // `document.fonts.status` is `loading` until the page has told
            // the script that the faces are done. A face of a script that
            // is not in `document.fonts` loads on its own (measured).
            if fonts.web_face_in_set(id) {
                self.web_fonts.face_starts(id);
            }
            self.load_font_source(id, 0, fonts);
        }
    }

    /// Runs `f` with the web font faces of this frame document in the font
    /// context, and takes them out again (ADR 0031 section 4). A frame
    /// document's faces are its own: the same family name in another
    /// document gives another face.
    pub(crate) fn with_own_fonts<R>(
        &mut self,
        fonts: &mut FontContext,
        f: impl FnOnce(&mut DocumentState, &mut FontContext) -> R,
    ) -> R {
        let mut set = std::mem::take(&mut self.web_fonts.set);
        fonts.swap_web_fonts(&mut set);
        let result = f(self, fonts);
        fonts.swap_web_fonts(&mut set);
        self.web_fonts.set = set;
        result
    }

    /// Unloads the faces of this frame document, which goes away.
    pub(crate) fn release_own_fonts(&mut self, fonts: &mut FontContext) {
        fonts.drop_web_fonts(std::mem::take(&mut self.web_fonts.set));
    }

    /// Loads the first source of face `id` at index `from` or later that
    /// can work: a loaded file is used at once, a file that is loading
    /// gets the face as a waiter, a new URL is fetched. Without such a
    /// source the face fails.
    fn load_font_source(&mut self, id: WebFaceId, from: usize, fonts: &mut FontContext) {
        let Some(sources) = fonts.web_font_sources(id).map(<[String]>::to_vec) else {
            self.web_fonts.face_ends(id);
            return;
        };
        for (index, source) in sources.iter().enumerate().skip(from) {
            let url = match Source::parse(source) {
                Source::Url(url) => url,
                Source::Local(name) => {
                    if !self.web_fonts.admit_face(id, LOCAL_FACE_COST) {
                        continue;
                    }
                    // An installed font loads at once.
                    match fonts.web_font_local(id, &name) {
                        Ok(()) => {
                            self.web_fonts.face_ends(id);
                            self.font_faces_changed();
                            return;
                        }
                        Err(e) => log::debug!("font source local({name}): {e}"),
                    }
                    continue;
                }
                Source::Invalid => continue,
            };
            match self.web_fonts.files.get_mut(&url) {
                Some(FontFile::Loaded(data)) => {
                    let data = data.clone();
                    if !self.web_fonts.admit_face(id, FACE_COST) {
                        continue;
                    }
                    match fonts.web_font_loaded(id, url.as_str(), &data) {
                        Ok(()) => {
                            self.web_fonts.face_ends(id);
                            self.font_faces_changed();
                            return;
                        }
                        Err(e) => log::warn!("{e}"),
                    }
                }
                Some(FontFile::Loading(waiting)) => {
                    waiting.push((id, index));
                    return;
                }
                Some(FontFile::Failed) => {}
                None => {
                    if self.may_load_resource(&url) {
                        self.start_font_file(url, id, index);
                        return;
                    }
                    self.web_fonts.files.insert(url, FontFile::Failed);
                }
            }
        }
        fonts.web_font_failed(id);
        self.web_fonts.face_ends(id);
        self.font_faces_changed();
    }

    fn start_font_file(&mut self, url: Url, id: WebFaceId, index: usize) {
        log::debug!("font request: {url}");
        self.web_fonts
            .files
            .insert(url.clone(), FontFile::Loading(vec![(id, index)]));
        let mut request = Request::get(url.clone(), Destination::Font);
        if matches!(url.scheme(), "http" | "https") {
            // A font is a CORS request without credentials for other sites (CSS Fonts 4,
            // "font fetching requirements"; `Sec-Fetch-Mode: cors`).
            request.mode = swb_net::RequestMode::Cors;
            request.credentials = swb_net::CredentialsMode::SameOrigin;
        }
        self.css_sources.apply(&mut request);
        self.share_font_download(&mut request);
        let request_id = self.start_recorded(request, "css", false);
        self.requests
            .pending
            .insert(request_id, Pending::Font { url });
    }

    /// Handles the response for the font file at `url`: decodes it, then
    /// gives it to the faces that wait for it (or lets them try their next
    /// source).
    fn font_file_arrived(
        &mut self,
        url: &Url,
        result: Result<Response, NetError>,
        fonts: &mut FontContext,
    ) {
        let file = match result {
            Ok(response) if response.is_success() => {
                match swb_text::decode_web_font(url.as_str(), &response.body) {
                    Ok(data) if self.web_fonts.admit(data.len()) => FontFile::Loaded(data),
                    Ok(_) => FontFile::Failed,
                    Err(e) => {
                        log::warn!("{e}");
                        FontFile::Failed
                    }
                }
            }
            Ok(response) => {
                log::warn!("font {url}: HTTP {}", response.status);
                FontFile::Failed
            }
            // One warning for the page's budget of response bodies of frame
            // documents: a page with many frames can pass it with thousands
            // of fonts.
            Err(NetError::OverBudget { .. })
                if self.body_budget.as_ref().is_some_and(|b| !b.warn_once()) =>
            {
                log::debug!("font {url}: over the budget of response bodies");
                FontFile::Failed
            }
            Err(e) => {
                log::warn!("font {url}: {e}");
                FontFile::Failed
            }
        };
        let waiting = match self.web_fonts.files.insert(url.clone(), file) {
            Some(FontFile::Loading(waiting)) => waiting,
            _ => Vec::new(),
        };
        for (id, index) in waiting {
            let data = match self.web_fonts.files.get(url) {
                Some(FontFile::Loaded(data)) => Some(data.clone()),
                _ => None,
            };
            let loaded = data.is_some_and(|data| {
                self.web_fonts.admit_face(id, FACE_COST)
                    && fonts
                        .web_font_loaded(id, url.as_str(), &data)
                        .map_err(|e| log::warn!("{e}"))
                        .is_ok()
            });
            if loaded {
                self.web_fonts.face_ends(id);
            } else {
                self.load_font_source(id, index + 1, fonts);
            }
        }
        self.font_faces_changed();
    }

    /// Fails the faces whose files were still loading when loading was
    /// stopped or a navigation started.
    pub(crate) fn cancel_font_loads(&mut self, fonts: &mut FontContext) {
        for id in self.web_fonts.forget_loading() {
            fonts.web_font_failed(id);
            self.web_fonts.face_ends(id);
        }
        fonts.fail_web_font_requests();
    }
}

/// The content-box width of the box of each of `nodes` that has one, in
/// CSS px: the "concrete object size" width of an image.
fn content_widths(tree: &FragmentTree, nodes: &[NodeId]) -> HashMap<NodeId, f32> {
    let wanted: HashSet<NodeId> = nodes.iter().copied().collect();
    let mut widths = HashMap::new();
    tree.walk(|fragment, _| {
        if let FragmentRef::Box(b) = fragment
            && b.pseudo.is_none()
            && let Some(node) = b.node
            && wanted.contains(&node)
        {
            let width = b.border_rect.width
                - (b.border.left + b.border.right + b.padding.left + b.padding.right);
            widths.entry(node).or_insert_with(|| width.max(0.0));
        }
    });
    widths
}

/// The text of a style sheet.
#[derive(Clone, Debug)]
pub(super) struct SheetText {
    pub(super) css: Arc<str>,
    pub(super) encoding: &'static Encoding,
}

fn decode_css(bytes: &[u8], charset: Option<&str>, fallback: &'static Encoding) -> SheetText {
    // CSS Syntax §3.2 (<https://www.w3.org/TR/css-syntax-3/#input-byte-stream>): BOM
    // (handled by `decode`), then the protocol charset, then `@charset`, then the encoding
    // of the sheet or the document that asks for this one.
    let label = charset.and_then(|c| Encoding::for_label(c.as_bytes()));
    let encoding = label.or_else(|| charset_rule(bytes)).unwrap_or(fallback);
    let (text, encoding, _) = encoding.decode(bytes);
    SheetText {
        css: Arc::from(text),
        encoding,
    }
}

/// The encoding that the `@charset` rule at the start of `bytes` names.
/// <https://www.w3.org/TR/css-syntax-3/#determine-the-fallback-encoding>
fn charset_rule(bytes: &[u8]) -> Option<&'static Encoding> {
    let rest = bytes.strip_prefix(b"@charset \"")?;
    let rest = rest.get(..1024 - 10).unwrap_or(rest);
    let end = rest.windows(2).position(|w| w == b"\";")?;
    let encoding = Encoding::for_label(rest.get(..end)?)?;
    // A sheet in UTF-16 could not have such a rule.
    let is_utf16 = encoding == encoding_rs::UTF_16LE || encoding == encoding_rs::UTF_16BE;
    Some(if is_utf16 {
        encoding_rs::UTF_8
    } else {
        encoding
    })
}
