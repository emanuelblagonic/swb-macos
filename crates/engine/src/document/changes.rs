//! The drain of the change journal (ADR 0028 sections 3 and 9): resource
//! discovery, the removal of the sheets and images of removed elements,
//! invalidation, and the derived data that the page reads without `&mut`
//! (the title and the base URL).
//!
//! A complete journal lists each change since the last drain. The drain
//! collects the elements that matter for loads (`style`, `link`, `img`,
//! `video`, the `img` elements of a `picture` whose sources changed,
//! `base`, `title`) from the inserted subtrees, from attribute changes and
//! from changes of their children, and *reconciles* each one in tree
//! order: an element gets the sheet or image that its attributes ask for,
//! and keeps what it has if nothing changed (a moved `link` does not load
//! again). An incomplete journal (the parse without scripts, or an
//! overflow) reconciles every element of the document in one walk; for a
//! new document this is the walk that the engine did before JavaScript
//! support.
//!
//! The loads of one drain start in this order: stylesheets, video posters,
//! images (as the walk does). Across drains, each kind starts in the order
//! of insertion.
//!
//! Invalidation: a change in the document marks the styles dirty and is
//! recorded for the targeted restyle of ADR 0042 (also a popover that shows
//! or hides, `Change::TopLayer`, ADR 0037); a change of a stylesheet
//! (added, removed, moved, its text, `media` or URL) or of the base URL
//! marks the stylist dirty (a full restyle).
//!
//! Shadow trees (ADR 0036 section 3): "in the document" means connected, so
//! the walks are shadow-including: the images, frames and form controls of a
//! connected shadow tree work, and the sheets of its `style` and `link`
//! elements are collected with the shadow root as their scope
//! (`shadow_styles.rs` builds their scoped stylists).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use swb_dom::{
    Change, Document, ElementData, Journal, NodeId, QualName, is_html_whitespace, local_name, ns,
};
use swb_layout::ReplacedSizes as _;
use swb_net::Url;

use super::DocumentState;
use super::derived::{base_url, document_title};
use super::frames::{FrameAttributeSet, FrameChanges};
use crate::access::{Access, ImageKey};
use crate::frames::Sandbox;
use crate::image_source::SelectedImage;
use crate::resources::{SheetSlot, SheetSource};

/// What an element is, for resource discovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// An HTML or SVG `style` element: an inline stylesheet.
    Style,
    /// An HTML `link`: maybe an external stylesheet.
    Link,
    /// An HTML `video`: its poster, and a media element.
    Video,
    /// An HTML `audio`: a media element.
    Audio,
    /// An HTML `img`, an image button or an SVG `image`.
    Img,
    /// An HTML `picture`: a change of its children selects its images
    /// again.
    Picture,
    /// An HTML `source`: a change of its attributes selects the images of
    /// its `picture` again.
    Source,
    /// An HTML `base`: the base URL.
    Base,
    /// An HTML `title`.
    Title,
    /// An HTML `meta`: the referrer policy.
    Meta,
    /// An HTML `iframe`: the page makes, navigates or destroys its frame.
    IFrame,
}

impl Kind {
    fn of(e: &ElementData) -> Option<Kind> {
        if e.name.ns == ns!(svg) {
            // `<style>` elements of the SVG namespace are document style
            // sheets like the HTML ones (SVG 2 §6.4: they apply to the
            // whole document, also to HTML elements).
            return match *e.local_name() {
                local_name!("style") => Some(Kind::Style),
                local_name!("image") => Some(Kind::Img),
                _ => None,
            };
        }
        if !e.is_html() {
            return None;
        }
        Some(match *e.local_name() {
            local_name!("style") => Kind::Style,
            local_name!("link") => Kind::Link,
            local_name!("video") => Kind::Video,
            local_name!("audio") => Kind::Audio,
            local_name!("img") => Kind::Img,
            local_name!("input") if e.is_image_button() => Kind::Img,
            local_name!("picture") => Kind::Picture,
            local_name!("source") => Kind::Source,
            local_name!("base") => Kind::Base,
            local_name!("title") => Kind::Title,
            local_name!("meta") => Kind::Meta,
            local_name!("iframe") => Kind::IFrame,
            _ => return None,
        })
    }
}

/// The loads that one drain starts, in this order.
#[derive(Default)]
pub(super) struct LoadPlan {
    /// External stylesheets: owner, load serial, URL.
    pub(super) sheets: Vec<(NodeId, u64, Url)>,
    /// Video posters.
    pub(super) posters: Vec<ImageKey>,
    /// The `img` and SVG `image` elements whose sources are selected, in tree order.
    pub(super) images: Vec<NodeId>,
    /// Those of `images` whose source a script wrote.
    pub(super) changed_images: HashSet<NodeId>,
}

/// Whose style sheets a drain changed (ADR 0197).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SheetChanges {
    /// The base URL of the document changed, which the `url()` values of inline
    /// sheets and of `style` attributes resolve against.
    pub(super) base_url: bool,
    /// The document's own sheets.
    pub(super) document: bool,
    /// The sheets of shadow trees.
    pub(super) shadow: bool,
}

impl SheetChanges {
    /// A sheet of the tree scope `scope` changed (`None`: no sheet).
    fn note(&mut self, scope: Option<NodeId>) {
        match scope {
            Some(NodeId::DOCUMENT) => self.document = true,
            Some(_) => self.shadow = true,
            None => {}
        }
    }
}

/// What the entries of one drain touched.
#[derive(Default)]
struct Batch {
    /// Elements to reconcile, each once.
    candidates: Vec<NodeId>,
    seen: HashSet<NodeId>,
    /// Elements of interest in removed subtrees.
    removed: Vec<NodeId>,
    /// `style` elements whose text may have changed.
    sheet_text: HashSet<NodeId>,
    /// True if a `base` element was inserted, removed or changed.
    base: bool,
    /// True if a `title` element or its text changed.
    title: bool,
    /// True if a `meta` element was inserted, removed or changed.
    meta: bool,
    /// True if any node was removed.
    removal: bool,
    /// The removed elements that are scrolled.
    scrolled_removed: Vec<NodeId>,
    /// The removed elements that have a style.
    styled_removed: Vec<NodeId>,
    /// True if a removed subtree has a `style` or `link` element.
    sheet_removed: bool,
    /// True if a change was in the document (not in a detached subtree or
    /// in template contents): only those can change the styles.
    in_document: bool,
    /// The `img` elements whose `src`, `srcset` or `sizes` changed: they
    /// make a new request for their `load` and `error` events (an `img`
    /// that was only inserted does so only if it has none yet).
    attr_images: HashSet<NodeId>,
    /// An attribute changed that decides what an image without a picture shows (ADR 0224).
    missing_images: bool,
    /// The `input` elements that have a new type and are no image buttons.
    retyped_inputs: Vec<NodeId>,
    /// The `img` elements whose `loading` changed: a deferred lazy load of
    /// one that is not lazy any more starts.
    loading_images: HashSet<NodeId>,
    /// The `iframe` elements that were inserted, removed or changed.
    frames: FrameChanges,
    /// The sets of `src` or `srcdoc` of each `iframe` whose flags are not known
    /// yet: their indexes in `frames.attributes`. Any of them can be the one
    /// that commits, because the page can drop the later ones.
    open_frame_sets: HashMap<NodeId, Vec<usize>>,
    /// What the batch changed in the media elements (M14 feature 6a).
    media: MediaBatch,
    /// The `svg` and SMIL animation elements that were inserted, and the
    /// animation elements whose attributes changed (ADR 0049).
    smil: Vec<NodeId>,
    /// True if SVG content was removed or an `id` or `href` of an SVG
    /// element changed: the animation elements are read again.
    smil_removed: bool,
}

/// The changes of media elements in one drain.
#[derive(Default)]
struct MediaBatch {
    /// The elements whose `src` was set, in order of the first set: each
    /// runs the load algorithm once.
    src: Vec<NodeId>,
    src_seen: HashSet<NodeId>,
    /// The elements whose `preload` changed.
    preload: Vec<NodeId>,
    /// The elements that got a `source` child.
    sources: Vec<NodeId>,
    /// The elements whose `track` children changed (M15 step 4a): the
    /// script runtime brings their lists of text tracks up to date.
    tracks: Vec<NodeId>,
    /// The elements that were inserted, in tree order of the walk.
    inserted: Vec<NodeId>,
    /// Children removed from media elements, in the order of the journal:
    /// the parent, the removed children and the child before them.
    removals: Vec<(NodeId, Vec<NodeId>, Option<NodeId>)>,
}

impl MediaBatch {
    /// Notes a set of the `src` of the media element `node`.
    fn note_src(&mut self, node: NodeId) {
        if self.src_seen.insert(node) {
            self.src.push(node);
        }
    }
}

impl Batch {
    /// A set of `src` or `srcdoc` of `node`.
    fn note_frame_set(&mut self, node: NodeId) {
        self.open_frame_sets
            .entry(node)
            .or_default()
            .push(self.frames.attributes.len());
        self.frames.attributes.push(FrameAttributeSet {
            node,
            sandbox: Sandbox::default(),
        });
    }

    /// The open sets of `node` had `sandbox` with this value: the old value of
    /// a later change, or the value at the end of the drain. One parse for all
    /// of them, so the cost follows the changes of the attribute.
    fn close_frame_sets(&mut self, node: NodeId, value: Option<&str>) {
        let Some(sets) = self.open_frame_sets.remove(&node) else {
            return;
        };
        let flags = Sandbox::parse(value);
        for index in sets {
            if let Some(set) = self.frames.attributes.get_mut(index) {
                set.sandbox = flags;
            }
        }
    }

    fn add(&mut self, node: NodeId) {
        if self.seen.insert(node) {
            self.candidates.push(node);
        }
    }

    fn note(&mut self, node: NodeId, kind: Kind, removed: bool) {
        match kind {
            Kind::Base => self.base = true,
            Kind::Title => self.title = true,
            Kind::Meta => {
                self.meta = true;
                return;
            }
            Kind::IFrame => {
                // The frames are the page's: it gets the lists, not the
                // candidates.
                if removed {
                    self.frames.removed.push(node);
                } else {
                    self.frames.inserted.push(node);
                }
                return;
            }
            _ => {}
        }
        if removed {
            self.sheet_removed |= matches!(kind, Kind::Style | Kind::Link);
            self.removed.push(node);
        } else {
            self.add(node);
        }
    }
}

impl DocumentState {
    /// Drains the journal: starts the loads of inserted and changed
    /// elements, drops the sheets and images of removed ones, marks the
    /// styles (and for stylesheet changes the stylist) dirty, and keeps the
    /// title and the base URL current. Does nothing if the DOM did not
    /// change since the last drain.
    pub fn process_changes(&mut self) {
        let generation = self.dom.generation();
        if self.drained == Some(generation) && self.dom.journal().is_empty() {
            return;
        }
        if self.dom.has_popover_attribute_hides() {
            self.run_popover_attribute_steps();
        }
        let journal = self.dom.take_journal();
        let defined_changed = self.dom.take_defined_changed();
        let flat_changed = self.dom.take_flat_changes();
        self.drained = Some(generation);
        if self.retired {
            // A document that left its frame starts nothing.
            return;
        }
        if journal.incomplete() {
            self.rediscover();
        } else if !journal.is_empty() {
            self.apply_journal(&journal);
        }
        // Connected elements became defined or undefined (ADR 0035 section 1),
        // a connected element got a shadow root, or the assigned nodes of a
        // slot changed: the journal does not have these (ADR 0197).
        if !defined_changed.is_empty() || !flat_changed.is_empty() {
            if self.styles.is_some() || self.stale_styles.is_some() {
                self.dom_changes.record_states(&defined_changed);
                self.dom_changes.record_flat(&flat_changed);
            }
            self.invalidate_styles_for_dom();
        }
    }

    /// True if the changes that the drain processes come from scripts: the
    /// document runs scripts, and the parser did not make them. The text of
    /// a style sheet that a script made counts against the style data that
    /// scripts may make (ADR 0028 section 16); the parser's does not.
    fn script_change(&self) -> bool {
        self.dom.scripting() && !self.parser_drain
    }

    /// Reconciles every element of the document (an incomplete journal).
    fn rediscover(&mut self) {
        #[cfg(test)]
        {
            self.walks += 1;
        }
        let generation = self.dom.generation();
        let (dom, url) = (&self.dom, &self.base_fallback);
        self.base_url.rebuild(generation, |_| base_url(dom, url));
        self.title.rebuild(generation, |_| document_title(dom));
        if let Some(policy) = crate::referrer::meta_policy(dom) {
            self.referrer_policy = policy;
        }
        self.frame_changes.rescan = true;
        let mut owners = Vec::new();
        let mut videos = Vec::new();
        let mut media = Vec::new();
        let mut images = Vec::new();
        let mut smil = Vec::new();
        for node in dom.shadow_including_descendants(NodeId::DOCUMENT) {
            if dom
                .element(node)
                .is_some_and(swb_style::smil::is_smil_element)
            {
                smil.push(node);
            }
            match dom.element(node).and_then(Kind::of) {
                Some(Kind::Style | Kind::Link) => owners.push(node),
                Some(Kind::Video) => {
                    videos.push(node);
                    media.push(node);
                }
                Some(Kind::Audio) => media.push(node),
                Some(Kind::Img) => images.push(node),
                _ => {}
            }
        }
        self.note_smil_changes(&smil, true);
        let mut plan = LoadPlan::default();
        let mut old: HashMap<NodeId, SheetSlot> = self
            .sheets
            .take()
            .into_iter()
            .map(|s| (s.owner, s))
            .collect();
        let links: Vec<NodeId> = owners
            .iter()
            .copied()
            .filter(|&n| matches!(self.dom.element(n).and_then(Kind::of), Some(Kind::Link)))
            .collect();
        for owner in owners {
            let (slot, _) = self.wanted_sheet(owner, old.remove(&owner), &mut plan);
            if let Some(mut slot) = slot {
                slot.scope = sheet_scope(&self.dom, owner);
                self.sheets.push(slot);
            }
        }
        for node in videos {
            self.reconcile_poster(node, &mut plan);
        }
        let dom = &self.dom;
        self.images.by_node.retain(|&n, _| in_document(dom, n));
        // Before the plan: a sheet of the same link takes the preload.
        for node in links {
            self.reconcile_preload(node, false);
        }
        self.retain_preloads();
        self.start_all_imports();
        self.start_plan(plan, true);
        // After the plan: the loads it starts keep their order.
        let renamed = self.images_with_other_names(&images);
        for node in images {
            if renamed.contains(&node) || !self.image_is_watched(node) {
                self.watch_image(node);
            }
        }
        // Media elements that were not found before load now.
        for node in media {
            self.media_discovered(node);
        }
        self.clean_up_states();
        self.invalidate_style();
    }

    /// Notes a change of the children of the media element `parent`: the
    /// pointer of the resource selection moves with the removals, in the
    /// order of the journal; a `source` that was inserted selects a resource;
    /// a `track` that was inserted or removed changes the text tracks (M15
    /// step 4a).
    fn note_media_children(
        &self,
        media: &mut MediaBatch,
        parent: NodeId,
        added: &[NodeId],
        removed: &[NodeId],
        prev_sibling: Option<NodeId>,
    ) {
        if !removed.is_empty() {
            media
                .removals
                .push((parent, removed.to_vec(), prev_sibling));
        }
        let is_track = |&n: &NodeId| self.dom.is_html_element(n, &local_name!("track"));
        let is_source = |&n: &NodeId| self.dom.is_html_element(n, &local_name!("source"));
        if added.iter().chain(removed).any(is_track) && !media.tracks.contains(&parent) {
            media.tracks.push(parent);
        }
        if added.iter().any(is_source) {
            media.sources.push(parent);
        }
    }

    /// Applies the entries of a complete journal.
    fn apply_journal(&mut self, journal: &Journal) {
        let mut batch = Batch::default();
        let mut visited = HashSet::new();
        let mut removed_visited = HashSet::new();
        let mut connected = Connected::new(&self.dom);
        // The changes that a targeted restyle needs (ADR 0042 section 3),
        // while there are styles to keep.
        let record = self.styles.is_some() || self.stale_styles.is_some();
        let mut dom_changes = std::mem::take(&mut self.dom_changes);
        for change in journal.iter() {
            if !batch.in_document || record {
                let in_document = connected.check(change.target());
                batch.in_document |= in_document;
                if record {
                    dom_changes.record(&self.dom, &change, in_document);
                }
            }
            match change {
                Change::Children {
                    parent,
                    added,
                    removed,
                    prev_sibling,
                    ..
                } => {
                    for &root in added {
                        self.collect_subtree(root, &mut visited, &mut batch, false);
                    }
                    batch.removal |= !removed.is_empty();
                    for &root in removed {
                        self.collect_subtree(root, &mut removed_visited, &mut batch, true);
                    }
                    if matches!(
                        self.dom.element(parent).and_then(Kind::of),
                        Some(Kind::Video | Kind::Audio)
                    ) {
                        self.note_media_children(
                            &mut batch.media,
                            parent,
                            added,
                            removed,
                            prev_sibling,
                        );
                    }
                    self.children_changed(parent, &mut batch);
                }
                Change::Attribute {
                    element,
                    name,
                    old_value,
                } => {
                    if let Some(e) = self.dom.element(element) {
                        note_smil_attribute(e, element, &name.local, &mut batch);
                    }
                    if let Some(kind) = self.dom.element(element).and_then(Kind::of) {
                        if kind == Kind::IFrame {
                            // Each set of `src` or `srcdoc` navigates, also
                            // to the same value (HTML "process the iframe
                            // attributes").
                            match &*name.local {
                                "src" | "srcdoc" => batch.note_frame_set(element),
                                "sandbox" => batch.close_frame_sets(element, old_value),
                                _ => {}
                            }
                            continue;
                        }
                        if kind == Kind::Source {
                            self.picture_images(element, &mut batch);
                        }
                        if matches!(kind, Kind::Video | Kind::Audio) {
                            match &*name.local {
                                // Removing `src` loads nothing (measured).
                                "src"
                                    if self
                                        .dom
                                        .element(element)
                                        .is_some_and(|e| e.attr("src").is_some()) =>
                                {
                                    batch.media.note_src(element);
                                }
                                "preload" => batch.media.preload.push(element),
                                _ => {}
                            }
                        }
                        if kind == Kind::Img {
                            self.note_image_attribute(element, name, &mut batch);
                        }
                        batch.note(element, kind, false);
                    } else if &*name.local == "type"
                        && self.dom.is_html_element(element, &local_name!("input"))
                    {
                        batch.retyped_inputs.push(element);
                    }
                }
                Change::Text { node, .. } => {
                    if let Some(parent) = self.dom.parent(node) {
                        self.children_changed(parent, &mut batch);
                    }
                }
                // `:popover-open` and the top layer: the styles are dirty
                // (`in_document` above).
                Change::TopLayer { .. } => {}
            }
        }
        self.dom_changes = dom_changes;
        self.finish_batch(batch);
    }

    /// Notes the elements of interest in the subtree of `root`, as it is
    /// now. A subtree that this drain walked before is skipped: the DOM is
    /// in its final state, so a walk of an ancestor saw it already.
    fn collect_subtree(
        &self,
        root: NodeId,
        visited: &mut HashSet<NodeId>,
        batch: &mut Batch,
        removed: bool,
    ) {
        if !visited.insert(root) {
            return;
        }
        let dom = &self.dom;
        // Pre-order, with an explicit stack. A node that an earlier walk
        // visited is skipped with its subtree: a chain that a script built
        // bottom-up has one entry per level, and walking the whole subtree
        // again at each level would be quadratic.
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if let Some(e) = dom.element(node) {
                if removed && self.scrollers.is_scrolled(node) {
                    batch.scrolled_removed.push(node);
                }
                if removed && self.has_style(node) {
                    batch.styled_removed.push(node);
                }
                if let Some(kind) = Kind::of(e) {
                    batch.note(node, kind, removed);
                    if !removed && matches!(kind, Kind::Video | Kind::Audio) {
                        batch.media.inserted.push(node);
                    }
                }
                note_smil(e, node, removed, batch);
            }
            let first = stack.len();
            for child in dom.children(node) {
                if visited.insert(child) {
                    stack.push(child);
                }
            }
            stack[first..].reverse();
            // A host's shadow tree comes before its children
            // (shadow-including tree order): it is popped first.
            if dom.has_shadow_state()
                && let Some(shadow) = dom.shadow_root(node)
                && visited.insert(shadow)
            {
                stack.push(shadow);
            }
        }
    }

    /// True if `node` had a style at the last computation of the styles or a read since.
    fn has_style(&self, node: NodeId) -> bool {
        let map = self.styles.as_ref().or(self.stale_styles.as_ref());
        map.is_some_and(|m| m.get(node).is_some()) || self.queried_styles.contains_key(&node)
    }

    /// Notes a change of the children (or of the text of a child) of
    /// `parent`: the text of a `style` or `title` element, the sources of a
    /// `picture`. The text of an element counts for its parent; inside SVG
    /// elements also for the SVG ancestors (an SVG `style` can have element
    /// children). The walk stops at the first other element, so that a
    /// change deep in a tree does not walk all its ancestors.
    fn children_changed(&self, parent: NodeId, batch: &mut Batch) {
        let dom = &self.dom;
        let mut node = parent;
        loop {
            let element = dom.element(node);
            match element.and_then(Kind::of) {
                Some(Kind::Style) => {
                    batch.sheet_text.insert(node);
                }
                Some(Kind::Title) => batch.title = true,
                Some(Kind::Picture) if node == parent => self.picture_images(node, batch),
                _ => {}
            }
            match dom.parent(node) {
                Some(next) if element.is_some_and(|e| e.name.ns == ns!(svg)) => node = next,
                _ => break,
            }
        }
    }

    /// Adds the `img` children of the `picture` that is `node` or the
    /// parent of `node` (a `source`).
    fn picture_images(&self, node: NodeId, batch: &mut Batch) {
        let dom = &self.dom;
        let is_picture = |n: NodeId| dom.is_html_element(n, &local_name!("picture"));
        let picture = if is_picture(node) {
            Some(node)
        } else {
            dom.parent(node).filter(|&p| is_picture(p))
        };
        let Some(picture) = picture else {
            return;
        };
        for child in dom.element_children(picture) {
            if dom.is_html_element(child, &local_name!("img")) {
                batch.add(child);
            }
        }
    }

    /// Ends what the elements that a drain removed had.
    fn forget_removed(&mut self, removed: Vec<NodeId>) {
        for node in removed {
            if !in_document(&self.dom, node) {
                self.forget_image(node);
                self.forget_preload(node);
                self.media_removed(node);
            }
        }
        self.clean_up_states();
    }

    /// True if the attribute `name` of the image element `node`, which changed, makes a new
    /// request ([`Batch::attr_images`]).
    fn names_image(&self, node: NodeId, name: &QualName) -> bool {
        let element = self.dom.element(node);
        let is_html = element.is_some_and(ElementData::is_html);
        if element.is_some_and(ElementData::is_image_button) {
            return match &*name.local {
                "src" => true,
                // A button without a place in the document does not load for its type alone.
                "type" => self.dom.is_connected(node),
                _ => false,
            };
        }
        match &*name.local {
            "src" | "srcset" | "sizes" => is_html,
            "href" => !is_html && (name.ns == ns!() || name.ns == ns!(xlink)),
            "crossorigin" => self.image_access_changed(node),
            _ => false,
        }
    }

    /// The `<img>` elements among `nodes`.
    fn images_among(&self, nodes: &[NodeId]) -> Vec<NodeId> {
        let kind = |n: NodeId| self.dom.element(n).and_then(Kind::of);
        nodes
            .iter()
            .copied()
            .filter(|&n| matches!(kind(n), Some(Kind::Img)))
            .collect()
    }

    /// The attribute `name` of the image element `node` changed.
    fn note_image_attribute(&self, node: NodeId, name: &QualName, batch: &mut Batch) {
        if self.names_image(node, name) {
            batch.attr_images.insert(node);
        }
        match &*name.local {
            "alt" | "title" | "value" | "src" | "srcset" => {
                batch.missing_images |=
                    in_document(&self.dom, node) && self.images.missing(node).is_some();
            }
            "loading" => {
                batch.loading_images.insert(node);
            }
            _ => {}
        }
    }

    /// Takes what changed of images without a picture and of image buttons out of `batch`.
    fn note_missing_images(&mut self, batch: &mut Batch) {
        if batch.missing_images {
            self.invalidate_layout();
        }
        for input in std::mem::take(&mut batch.retyped_inputs) {
            self.forget_image_button(input);
        }
    }

    /// Takes the changes of the `<iframe>` elements out of `batch`, for the page.
    fn note_frame_changes(&mut self, batch: &mut Batch) {
        let open: Vec<NodeId> = batch.open_frame_sets.keys().copied().collect();
        for node in open {
            let value = self.dom.element(node).and_then(|e| e.attr("sandbox"));
            batch.close_frame_sets(node, value);
        }
        let frames = std::mem::take(&mut batch.frames);
        self.frame_changes.inserted.extend(frames.inserted);
        self.frame_changes.removed.extend(frames.removed);
        self.frame_changes.attributes.extend(frames.attributes);
    }

    /// Drops the sheets whose elements left the document, and notes them in
    /// `changes`.
    fn drop_removed_sheets(&mut self, changes: &mut SheetChanges) {
        let dom = &self.dom;
        self.sheets.retain(|s| {
            let stays = in_document(dom, s.owner);
            if !stays {
                changes.note(Some(s.scope));
            }
            stays
        });
    }

    /// Reconciles the elements that a drain touched, in tree order, then
    /// starts their loads and invalidates.
    fn finish_batch(&mut self, mut batch: Batch) {
        self.note_smil_changes(&batch.smil, batch.smil_removed);
        self.note_missing_images(&mut batch);
        self.note_frame_changes(&mut batch);
        let mut sheet_changes = SheetChanges {
            base_url: self.refresh_base_and_title(&batch),
            ..SheetChanges::default()
        };
        // Images have events also outside the document (`new Image()`).
        let images = self.images_among(&batch.candidates);
        batch.candidates.retain(|&n| in_document(&self.dom, n));
        sort_in_tree_order(&self.dom, &mut batch.candidates);
        let mut plan = LoadPlan::default();
        // The owners of the sheets that were placed in the list (new, or
        // reconciled because they were inserted or changed).
        let mut placed = Vec::new();
        // The owners of the inline sheets that only got a new text.
        let mut placed_text = Vec::new();
        // The scopes of the placed sheets.
        let mut placed_scopes = SheetChanges::default();
        // A `style` element that left the document and came back in this
        // drain gets a new sheet object, as in Chromium (measured: the
        // rules that a script inserted are gone); a `link` keeps its sheet
        // and loads nothing again.
        let moved: HashSet<NodeId> = if batch.removed.is_empty() {
            HashSet::new()
        } else {
            batch.removed.iter().copied().collect()
        };
        let mut links = Vec::new();
        for &node in &batch.candidates {
            match self.dom.element(node).and_then(Kind::of) {
                Some(kind @ (Kind::Style | Kind::Link)) => {
                    let index = self.sheets.position(node);
                    let mut old = index.map(|i| self.sheets.remove(i));
                    // A `style` element whose children or text were written
                    // (also with the text it had) gets a new sheet, as in
                    // Chromium (measured, `style-text-writes`).
                    if kind == Kind::Style
                        && (moved.contains(&node) || batch.sheet_text.contains(&node))
                        && let Some(slot) = &mut old
                    {
                        slot.set_css(None, false);
                    }
                    // The parser's `modulepreload` links are the page's (it
                    // starts their module fetches); scripts' go through the
                    // node insertion bindings.
                    if kind == Kind::Link
                        && self.parser_drain
                        && self.dom.scripting()
                        && self
                            .dom
                            .element(node)
                            .is_some_and(swb_web::is_modulepreload)
                    {
                        self.parser_links.push(node);
                    }
                    if kind == Kind::Link {
                        links.push(node);
                    }
                    let old_scope = old.as_ref().map(|s| s.scope);
                    let (slot, changed) = self.wanted_sheet(node, old, &mut plan);
                    let scope = slot.as_ref().map(|_| sheet_scope(&self.dom, node));
                    if changed || (old_scope.is_some() && old_scope != scope) {
                        sheet_changes.note(old_scope);
                        sheet_changes.note(scope);
                    }
                    if let Some(mut slot) = slot {
                        slot.scope = scope.unwrap_or(NodeId::DOCUMENT);
                        placed_scopes.note(scope);
                        // A moved element is sorted below.
                        let at = index.unwrap_or(self.sheets.len());
                        self.sheets.insert(at, slot);
                        placed.push(node);
                    }
                    batch.sheet_text.remove(&node);
                }
                Some(Kind::Video) => self.reconcile_poster(node, &mut plan),
                Some(Kind::Img) => plan.images.push(node),
                _ => {}
            }
        }
        plan.changed_images.clone_from(&batch.attr_images);
        // The text of inline sheets that were not reconciled above.
        for owner in batch.sheet_text {
            sheet_changes.note(self.refresh_sheet_text(owner));
            placed_text.push(owner);
        }
        if batch.removal {
            if batch.sheet_removed {
                self.drop_removed_sheets(&mut sheet_changes);
            }
            self.forget_state_of(&batch.styled_removed, &batch.scrolled_removed);
            self.forget_removed(batch.removed);
        }
        if !self.placed_in_order(&placed) {
            let dom = &self.dom;
            self.sheets
                .sort_by(|a, b| tree_order_cmp(dom, a.owner, b.owner));
            // Only the placed sheets were out of order.
            sheet_changes.document |= placed_scopes.document;
            sheet_changes.shadow |= placed_scopes.shadow;
        }
        // Before the plan: a sheet of the same link takes the preload.
        for node in links {
            self.reconcile_preload(node, moved.contains(&node));
        }
        self.start_new_imports(&[placed, placed_text].concat());
        self.start_plan(plan, false);
        // After the plan: the loads it starts keep their order.
        for node in images {
            if batch.attr_images.contains(&node) || !self.image_is_watched(node) {
                self.watch_image(node);
            }
        }
        for node in batch.loading_images {
            self.lazy_loading_changed(node);
        }
        self.apply_media_batch(batch.media);
        self.invalidate_for_batch(sheet_changes, batch.in_document);
    }

    /// The elements `styled` and `scrolled` left the document, also if they are in it again: their
    /// styles before a change event, their animations and their scroll offsets are gone.
    fn forget_state_of(&mut self, styled: &[NodeId], scrolled: &[NodeId]) {
        for node in styled {
            self.queried_styles.remove(node);
            self.animations.get_mut().note_left(*node);
        }
        for node in scrolled {
            self.scrollers.forget_offset(*node);
        }
    }

    /// Tells the media state what a drain changed: a `src` that was set
    /// loads before the insertion of its element and of its `source`
    /// children (the order of the load algorithm).
    fn apply_media_batch(&mut self, batch: MediaBatch) {
        // The pointers of the selections move first: nothing between the
        // removals and here reads or sets them.
        for (parent, removed, before) in &batch.removals {
            self.media_children_removed(*parent, removed, *before);
        }
        for node in batch.src {
            self.media_src_changed(node);
        }
        for node in batch.inserted {
            self.media_discovered(node);
        }
        for node in batch.sources {
            self.media_source_inserted(node);
        }
        for node in batch.preload {
            self.media_preload_changed(node);
        }
        for node in batch.tracks {
            self.media.sync_tracks(node);
        }
    }

    /// Starts the imports of the sheets of `owners` that have a new text.
    fn start_new_imports(&mut self, owners: &[NodeId]) {
        // Many sheets in one drain: one walk over the list, not a scan for each.
        if owners.len() > super::imports::MANY_SHEETS {
            return self.start_all_imports();
        }
        for &owner in owners {
            if let Some(index) = self.sheets.position(owner) {
                self.start_sheet_imports(index);
            }
        }
    }

    /// True if the sheets of `placed` are in tree order with their
    /// neighbours in the list. The list was in tree order before the drain,
    /// and every sheet whose owner moved was placed again, so this is true
    /// if the whole list is in tree order. (A check of the neighbours only
    /// keeps a parse that adds one sheet per step linear.)
    fn placed_in_order(&self, placed: &[NodeId]) -> bool {
        let dom = &self.dom;
        let sheets = &self.sheets;
        // Many sheets placed in one drain (a script that fills many shadow
        // roots, each with a `<style>`): one map of the positions, not a scan
        // of the list per sheet (hostile case `shadow-styles-100000`).
        let positions: Option<HashMap<NodeId, usize>> = (placed.len() > 16).then(|| {
            sheets
                .iter()
                .enumerate()
                .map(|(i, s)| (s.owner, i))
                .collect()
        });
        placed.iter().all(|&owner| {
            let position = match &positions {
                Some(map) => map.get(&owner).copied(),
                None => sheets.position(owner),
            };
            let Some(i) = position else {
                return true;
            };
            let before = i.checked_sub(1).and_then(|j| sheets.get(j));
            before.is_none_or(|b| dom.shadow_including_precedes(b.owner, owner))
                && sheets
                    .get(i + 1)
                    .is_none_or(|a| dom.shadow_including_precedes(owner, a.owner))
        })
    }

    /// Brings the base URL and the title up to date after a drain. Returns
    /// true if the base URL changed (inline sheets resolve against it).
    fn refresh_base_and_title(&mut self, batch: &Batch) -> bool {
        let generation = self.dom.generation();
        let dom = &self.dom;
        let mut changed = false;
        // A policy stays when its element goes (HTML "standard metadata names", `referrer`).
        if batch.meta
            && let Some(policy) = crate::referrer::meta_policy(dom)
        {
            self.referrer_policy = policy;
        }
        // A refresh element that is inserted or changed starts a refresh of its own; a
        // removed one does not stop one that runs (measured, cases `refresh-meta-inserted`,
        // `-changed` and `-removed`).
        if batch.meta {
            let refresh = self.declarative_refresh();
            if refresh.is_some() && refresh != self.refresh_seen {
                self.refresh_update.clone_from(&refresh);
            }
            self.refresh_seen = refresh;
        }
        if batch.base || self.base_url.is_unbuilt() {
            let old = self.base_url.value().clone();
            let url = &self.base_fallback;
            self.base_url.rebuild(generation, |_| base_url(dom, url));
            if *self.base_url.value() != old {
                let base = self.base_url.value();
                for slot in self.sheets.iter_mut() {
                    if slot.source == SheetSource::Inline {
                        slot.base_url = base.clone();
                    }
                }
                changed = true;
            }
        } else {
            self.base_url.confirm(generation);
        }
        if batch.title || self.title.is_unbuilt() {
            self.title.rebuild(generation, |_| document_title(dom));
        } else {
            self.title.confirm(generation);
        }
        changed
    }

    /// The sheet that element `owner` (a `style` or `link`) asks for,
    /// given its current one `old`, and whether it differs from `old`: an
    /// unchanged sheet is `old` itself, a new external sheet is added to
    /// `plan`.
    fn wanted_sheet(
        &mut self,
        owner: NodeId,
        old: Option<SheetSlot>,
        plan: &mut LoadPlan,
    ) -> (Option<SheetSlot>, bool) {
        let script = self.script_change();
        let Some(element) = self.dom.element(owner) else {
            return (None, old.is_some());
        };
        let media = element.attr("media").map(str::to_owned);
        let title = element.attr("title").map(str::to_owned);
        match Kind::of(element) {
            Some(Kind::Style) => {
                // Chromium (measured, `tools/probes/inline-svg.json`, case
                // `style-element`) loads only those whose `type` is empty
                // or `text/css`, in both namespaces.
                if !element.attr("type").is_none_or(is_css_type) {
                    return (None, old.is_some());
                }
                let css = self.dom.text_content(owner);
                let base_url = self.base_url.value().clone();
                match old {
                    Some(mut slot) if slot.source == SheetSource::Inline => {
                        let mut changed = slot.media != media;
                        if slot.css() != Some(css.as_str()) {
                            slot.set_css(Some(css), script);
                            changed = true;
                        }
                        // A changed `media` or `title` keeps the sheet
                        // object (Chromium, measured).
                        if slot.media != media {
                            slot.set_media(media);
                        }
                        if slot.title != title {
                            slot.set_title(title);
                        }
                        slot.base_url = base_url;
                        (Some(slot), changed)
                    }
                    _ => {
                        let mut slot =
                            SheetSlot::inline(owner, css, base_url, media, self.encoding);
                        slot.script_made = script;
                        slot.blocks_scripts = self.parser_drain;
                        slot.title = title;
                        (Some(slot), true)
                    }
                }
            }
            Some(Kind::Link) => {
                let url = element
                    .attr("rel")
                    .filter(|rel| is_stylesheet_rel(rel))
                    .and_then(|_| element.attr("href"))
                    .and_then(|h| self.base_url.value().join(h.trim()).ok());
                let Some(url) = url else {
                    return (None, old.is_some());
                };
                if let Some(mut slot) = old
                    && slot.source == SheetSource::Link(url.clone())
                {
                    let changed = slot.media != media;
                    if changed {
                        slot.set_media(media);
                    }
                    if slot.title != title {
                        slot.set_title(title);
                    }
                    return (Some(slot), changed);
                }
                self.sheet_serial += 1;
                let serial = self.sheet_serial;
                plan.sheets.push((owner, serial, url.clone()));
                let mut slot = SheetSlot::link(owner, url, serial, media);
                slot.title = title;
                slot.blocks_scripts = self.parser_drain;
                (Some(slot), true)
            }
            _ => (None, old.is_some()),
        }
    }

    /// Reads the text of the inline sheet of `owner` again after a write of
    /// its children or text: the sheet is a new one, also when the text is
    /// the same (Chromium, measured). Returns true if there is a sheet.
    fn refresh_sheet_text(&mut self, owner: NodeId) -> Option<NodeId> {
        let script = self.script_change();
        let slot = self
            .sheets
            .of(owner)
            .filter(|s| s.source == SheetSource::Inline)?;
        let css = self.dom.text_content(owner);
        slot.set_css(Some(css), script);
        Some(slot.scope)
    }

    /// Gives a `video` the poster that its `poster` attribute names. The
    /// poster loads like an image; the media resource itself is never
    /// fetched (swb plays no media).
    fn reconcile_poster(&mut self, node: NodeId, plan: &mut LoadPlan) {
        // Whether the video shows its poster depends on the attribute.
        self.media_poster_changed(node);
        let element = self.dom.element(node);
        // Chromium asks for the poster as `crossorigin` says (measured; HTML has
        // no CORS here).
        let access = element.map_or(Access::NO_CORS, Access::of_element);
        let poster = element
            .and_then(|e| e.attr("poster"))
            .map(|s| s.trim_matches(is_html_whitespace))
            .filter(|s| !s.is_empty())
            .and_then(|src| self.base_url.value().join(src).ok());
        match poster {
            Some(url) => {
                let key = ImageKey { url, access };
                plan.posters.push(key.clone());
                self.images
                    .by_node
                    .insert(node, SelectedImage { key, density: 1.0 });
            }
            None => {
                self.images.by_node.remove(&node);
            }
        }
    }

    /// Clears the element states that refer to nodes that left the document
    /// (the HTML focus fixup rule). The selection is a live range of the DOM,
    /// whose steps move its boundary points (ADR 0039 section 3).
    fn clean_up_states(&mut self) {
        let dom = &self.dom;
        let states = &mut self.states;
        for state in [
            &mut states.hover,
            &mut states.active,
            &mut states.focus,
            &mut states.target,
        ] {
            if state.is_some_and(|n| !in_document(dom, n)) {
                *state = None;
            }
        }
    }
}

/// Answers whether nodes are in the document, with the answers for the
/// ancestors that it walked kept for the next question. A drain of many
/// entries in one detached tree (a script that builds a deep chain before
/// it inserts it) walks each ancestor once.
struct Connected<'a> {
    dom: &'a Document,
    known: HashMap<NodeId, bool>,
    path: Vec<NodeId>,
}

impl<'a> Connected<'a> {
    fn new(dom: &'a Document) -> Self {
        Connected {
            dom,
            known: HashMap::new(),
            path: Vec::new(),
        }
    }

    /// True if `node` is in the document (its shadow-including root is the
    /// document node).
    fn check(&mut self, node: NodeId) -> bool {
        if self.dom.get(node).is_none() {
            return false;
        }
        self.path.clear();
        let mut current = node;
        let answer = loop {
            if let Some(&known) = self.known.get(&current) {
                break known;
            }
            self.path.push(current);
            match self.dom.shadow_including_parent(current) {
                Some(parent) => current = parent,
                None => break current == NodeId::DOCUMENT,
            }
        };
        for &n in &self.path {
            self.known.insert(n, answer);
        }
        answer
    }
}

/// Notes an `svg` or SMIL animation element met in an inserted subtree,
/// or that a removed subtree had SVG content (ADR 0049).
fn note_smil(e: &ElementData, node: NodeId, removed: bool, batch: &mut Batch) {
    if removed {
        batch.smil_removed |= e.name.ns == ns!(svg);
    } else if swb_style::smil::is_smil_element(e) {
        batch.smil.push(node);
    }
}

/// Notes a change of the attribute `name` of the element `e`: an
/// attribute of an animation element changes the animation; an `id` or
/// `href` of an SVG element can change the target of one (ADR 0049).
fn note_smil_attribute(e: &ElementData, node: NodeId, name: &str, batch: &mut Batch) {
    if e.name.ns != ns!(svg) {
        return;
    }
    if swb_style::smil::is_smil_element(e) && *e.local_name() != local_name!("svg") {
        batch.smil.push(node);
    } else if matches!(name, "id" | "href") {
        batch.smil_removed = true;
    }
}

/// True if `node` is in the document of `dom` (not detached, not in another
/// document of the arena such as template contents or a
/// `createHTMLDocument` document; also in a shadow tree of the document).
pub(super) fn in_document(dom: &Document, node: NodeId) -> bool {
    dom.get(node).is_some() && dom.shadow_including_root(node) == NodeId::DOCUMENT
}

/// The tree scope of the sheet of the connected element `owner`: the shadow
/// root of its tree, or the document node.
fn sheet_scope(dom: &Document, owner: NodeId) -> NodeId {
    if !dom.has_shadow_state() {
        return NodeId::DOCUMENT;
    }
    let root = dom.root(owner);
    if dom.shadow_host(root).is_some() {
        root
    } else {
        NodeId::DOCUMENT
    }
}

/// Compares two connected nodes in shadow-including tree order.
fn tree_order_cmp(dom: &Document, a: NodeId, b: NodeId) -> Ordering {
    if a == b {
        Ordering::Equal
    } else if dom.shadow_including_precedes(a, b) {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

/// Sorts connected nodes in shadow-including tree order. The parser inserts
/// in tree order, so the list is usually sorted already.
fn sort_in_tree_order(dom: &Document, nodes: &mut [NodeId]) {
    if !nodes.is_sorted_by(|&a, &b| !dom.shadow_including_precedes(b, a)) {
        nodes.sort_by(|&a, &b| tree_order_cmp(dom, a, b));
    }
}

/// True for a `type` of a `<style>` element that Chromium loads: empty or
/// `text/css`, ASCII case-insensitive (HTML Standard §4.2.6).
fn is_css_type(value: &str) -> bool {
    value.is_empty() || value.eq_ignore_ascii_case("text/css")
}

/// True for a `rel` value that makes a `link` a primary stylesheet:
/// `stylesheet` without `alternate`.
/// <https://html.spec.whatwg.org/multipage/links.html#link-type-stylesheet>
fn is_stylesheet_rel(rel: &str) -> bool {
    let has = |word: &str| {
        rel.split_ascii_whitespace()
            .any(|r| r.eq_ignore_ascii_case(word))
    };
    has("stylesheet") && !has("alternate")
}
