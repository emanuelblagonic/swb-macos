//! Subresources of a page: stylesheets and images (also video posters),
//! the scripts of script elements, and the requests that load them. The
//! natural size of an `<img>` is corrected by the pixel density of its
//! chosen source (`crate::image_source`). After a viewport or scale change, an image
//! keeps its source until the newly selected one has loaded
//! ([`Images::reselect`]).

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use encoding_rs::Encoding;
use swb_css::MediaQueryList;
use swb_dom::NodeId;
use swb_layout::{MissingImage, NaturalSize};
use swb_net::{ByteBudget, NetError, Origin, RequestId, Reservation, Response, ResponseKind, Url};
use swb_paint::{
    CountBudget, DecodedImage, ImageError, ImageRef, ImageSizes, ImageSource, RasterCache,
    VectorCache,
};
use swb_style::Length;
use swb_style::cssom::sheet::{SheetRef, StyleMemory, StyleSheet};

use crate::access::ImageKey;
use crate::blob_images::BlobImages;
use crate::image_animations::ImageAnimations;
use crate::image_source::SelectedImage;
use crate::media::controls::ControlsKey;

/// What an in-flight request of a document's subresource is for. (The
/// page tracks the request of a navigation's document itself.)
#[derive(Clone, Debug)]
pub(crate) enum Pending {
    /// The stylesheet of a `link` element, from its load number `serial`:
    /// a response for an older load of the element is ignored.
    Stylesheet { owner: NodeId, serial: u64 },
    /// The style sheet of `@import` rules (`document/imports.rs`).
    Import { url: Url },
    /// An image.
    Image { key: ImageKey },
    /// A web font file.
    Font { url: Url },
    /// The script of a script element, classic or module, or a module of
    /// the module map.
    Script {
        target: ScriptTarget,
        mode: swb_web::ScriptFetchMode,
    },
    /// A preload, with its number (`document/preload.rs`).
    Preload {
        key: Box<crate::document::preload::Key>,
        serial: u64,
    },
    /// A prefetch, with its number.
    Prefetch { serial: u64 },
}

/// What a script fetch is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScriptTarget {
    /// The script of a script element (`EngineHost::fetch_script`).
    Element(NodeId),
    /// A module of the module map (`EngineHost::fetch_module`): the
    /// runtime's fetch id, and whether the fetch delays the `load` event (a
    /// fetch of `import()` does not; ADR 0034 section 10).
    Module { id: u64, delays_load: bool },
}

impl ScriptTarget {
    /// True for a fetch that does not delay the `load` event.
    pub(crate) fn is_quiet(self) -> bool {
        matches!(
            self,
            ScriptTarget::Module {
                delays_load: false,
                ..
            }
        )
    }
}

/// Where the text of an author stylesheet comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SheetSource {
    /// The text of a `<style>` element.
    Inline,
    /// The URL of a `<link rel=stylesheet>`.
    Link(Url),
}

/// The imports of a slot's sheet, the nested ones too (`document/imports.rs`).
#[derive(Debug, Default)]
pub(crate) struct SlotImports {
    /// The sheets that have not arrived.
    pub(crate) on_the_way: usize,
    /// True if an import of the sheet itself failed.
    pub(crate) failed: bool,
    /// True if the element gets an event when all have ended.
    pub(crate) due: bool,
    /// What the sheet itself holds of a budget because it has imports.
    pub(crate) own: Option<Arc<Reservation>>,
}

impl SlotImports {
    /// Whether all imports loaded, if the event is due now.
    pub(crate) fn take_end(&mut self) -> Option<bool> {
        if self.on_the_way > 0 || !std::mem::take(&mut self.due) {
            return None;
        }
        Some(!std::mem::take(&mut self.failed))
    }
}

/// An author stylesheet: inline `<style>` text or a `<link>` load. The
/// parsed sheet is kept, so that a rebuild of the stylist after a change
/// does not parse the CSS again (ADR 0028 section 9); it is also the
/// script's `CSSStyleSheet` (section 10), shared with the bindings. When
/// the slot loses its sheet (a new text, the element left the document or
/// loads another URL), the sheet loses its owner.
#[derive(Debug)]
pub(crate) struct SheetSlot {
    /// The `style` or `link` element.
    pub(crate) owner: NodeId,
    /// The tree scope of the sheet: the document node, or the shadow root
    /// whose tree holds `owner` (ADR 0036 section 5). The sheets of a
    /// shadow root apply to its tree only (`document/shadow_styles.rs`).
    pub(crate) scope: NodeId,
    pub(crate) source: SheetSource,
    /// The load number of a `link` (see [`Pending::Stylesheet`]).
    pub(crate) serial: u64,
    /// The CSS text, once available. `None` while loading or after an
    /// error (`failed` tells which).
    css: Option<String>,
    /// [`SheetSlot::text_key`] of `css`, once it was asked for.
    text_key: OnceCell<u128>,
    /// [`SheetSlot::may_scope`] of `css`, once it was asked for.
    may_scope: OnceCell<bool>,
    /// The CSSOM sheet of `css` (an empty one after a failed load), made at
    /// its first use: a stylist build or a script.
    sheet: Option<SheetRef>,
    /// The URL relative `url()` values resolve against.
    pub(crate) base_url: Url,
    /// The `media` attribute.
    pub(crate) media: Option<String>,
    /// The `title` attribute.
    pub(crate) title: Option<String>,
    /// True if the load failed, was not allowed, or was stopped.
    pub(crate) failed: bool,
    /// True if the parser inserted the element: until the sheet and its imports load, it
    /// blocks scripts (HTML "a style sheet that is blocking scripts").
    pub(crate) blocks_scripts: bool,
    /// True if nothing has looked at the imports of the text yet.
    new_text: bool,
    pub(crate) imports: SlotImports,
    /// The encoding of the text; for a `style` element that of its document. An imported
    /// sheet that does not tell its own has this one.
    pub(crate) encoding: &'static Encoding,
    /// True if the next use parses the text again ([`SheetSlot::parse_again`]).
    parse_pending: bool,
    /// True if a script made the text (or changed it): its parsed form counts
    /// against the style data that scripts may make
    /// (`swb_style::cssom::sheet::MAX_SCRIPT_STYLE_BYTES`).
    pub(crate) script_made: bool,
    /// What the loaded text holds of the page's budget for the style sheets
    /// of frame documents (ADR 0031 section 11); returns with the slot.
    pub(crate) held: Option<Arc<Reservation>>,
    /// How the text of a `link` arrived: scripts may read the rules of a sheet
    /// of another origin only after a CORS request (`document/cssom.rs`).
    pub(crate) kind: ResponseKind,
}

impl SheetSlot {
    /// The sheet of a `<style>` element.
    pub(crate) fn inline(
        owner: NodeId,
        css: String,
        base_url: Url,
        media: Option<String>,
        encoding: &'static Encoding,
    ) -> Self {
        SheetSlot {
            owner,
            scope: NodeId::DOCUMENT,
            source: SheetSource::Inline,
            serial: 0,
            css: Some(css),
            text_key: OnceCell::new(),
            may_scope: OnceCell::new(),
            sheet: None,
            base_url,
            media,
            title: None,
            failed: false,
            blocks_scripts: false,
            new_text: true,
            imports: SlotImports::default(),
            encoding,
            parse_pending: false,
            script_made: false,
            held: None,
            kind: ResponseKind::Basic,
        }
    }

    /// The sheet of a `<link>` whose load `serial` is about to start.
    pub(crate) fn link(owner: NodeId, url: Url, serial: u64, media: Option<String>) -> Self {
        SheetSlot {
            owner,
            scope: NodeId::DOCUMENT,
            source: SheetSource::Link(url.clone()),
            serial,
            css: None,
            text_key: OnceCell::new(),
            may_scope: OnceCell::new(),
            sheet: None,
            base_url: url,
            media,
            title: None,
            failed: false,
            blocks_scripts: false,
            new_text: true,
            imports: SlotImports::default(),
            encoding: encoding_rs::UTF_8,
            parse_pending: false,
            script_made: false,
            held: None,
            kind: ResponseKind::Basic,
        }
    }

    /// True if the sheet applies: that of a `link` arrived with all its imports, or
    /// failed. The rules of a `style` do not wait for its imports (measured in Chromium).
    pub(crate) fn is_settled(&self) -> bool {
        match self.source {
            SheetSource::Inline => true,
            SheetSource::Link(_) => !self.is_loading(),
        }
    }

    /// True if the sheet or one of its imports has neither arrived nor failed.
    pub(crate) fn is_loading(&self) -> bool {
        self.css.is_none() && !self.failed || self.imports.on_the_way > 0
    }

    /// Stops the loads: what did not arrive is missing. True if there was some.
    pub(crate) fn stop_loading(&mut self) -> bool {
        let loading = self.is_loading();
        self.failed |= self.css.is_none();
        self.imports.on_the_way = 0;
        loading
    }

    /// True once for each text; the event for it is due then.
    pub(crate) fn take_new_text(&mut self) -> bool {
        let new = self.css.is_some() && std::mem::take(&mut self.new_text);
        self.imports.due |= new;
        new
    }

    /// The CSS text, once available.
    pub(crate) fn css(&self) -> Option<&str> {
        self.css.as_deref()
    }

    /// A number for the CSS text, the same for equal texts ([`text_key`]).
    pub(crate) fn text_key(&self) -> u128 {
        *self
            .text_key
            .get_or_init(|| text_key(self.css().unwrap_or("")))
    }

    /// True if the rules of the sheet can depend on the place of the element: the CSS
    /// text has an `@scope` rule, or it imports others.
    pub(crate) fn may_scope(&self) -> bool {
        *self.may_scope.get_or_init(|| {
            let mut at_rules = self.css().unwrap_or("").split('@').skip(1);
            // An escape (`@sc\6fpe`) is the same name.
            at_rules.any(|rest| {
                let is = |name: &str| {
                    let start = rest.get(..name.len());
                    start.is_some_and(|start| start.eq_ignore_ascii_case(name))
                };
                let mut name = rest.bytes().take_while(|b| !b" \t\r\n\x0c({;".contains(b));
                is("scope") || is("import") || name.any(|b| b == b'\\')
            })
        })
    }

    /// Sets the CSS text. The CSSOM sheet of the old text (if any) loses its
    /// owner; a new one is made from the text at its next use. `script` is
    /// true if a script made the text.
    pub(crate) fn set_css(&mut self, css: Option<String>, script: bool) {
        self.detach();
        self.css = css;
        self.text_key = OnceCell::new();
        self.may_scope = OnceCell::new();
        self.script_made = script;
        self.new_text = true;
        self.imports = SlotImports::default();
    }

    /// True if `sheet` is the sheet of this slot.
    pub(crate) fn owns(&self, sheet: &SheetRef) -> bool {
        let own = self.existing_sheet();
        own.is_some_and(|own| Rc::ptr_eq(own, sheet))
    }

    /// True if the CSSOM sheet was made.
    pub(crate) fn has_sheet(&self) -> bool {
        self.sheet.is_some()
    }

    /// The CSSOM sheet, made now if it was not yet: from the text, or empty
    /// after a failed load (Chromium gives a `link` whose response is an
    /// error an empty sheet). `None` while a `link` loads. `quirks` is the
    /// quirks mode of the document, `origin_clean` whether scripts may read
    /// the rules (a sheet of the document's origin), `memory` the style data
    /// that the document's scripts made.
    pub(crate) fn sheet(
        &mut self,
        quirks: bool,
        origin_clean: bool,
        memory: &StyleMemory,
    ) -> Option<SheetRef> {
        if let Some(sheet) = &self.sheet {
            if std::mem::take(&mut self.parse_pending)
                && !StyleSheet::reparse(sheet, self.css.as_deref().unwrap_or(""))
            {
                sheet.borrow().clear_cascade_blocks();
            }
            return Some(Rc::clone(sheet));
        }
        let css = match (&self.css, self.failed) {
            (Some(css), _) => css.as_str(),
            (None, true) => "",
            (None, false) => return None,
        };
        // The sheets of shadow trees count in the document's style memory
        // like those that scripts made (ADR 0036 section 12): a page can
        // make one per shadow root.
        let counted = self.script_made || self.scope != NodeId::DOCUMENT;
        let sheet = StyleSheet::parse_in(css, quirks, memory, counted);
        {
            let mut s = sheet.borrow_mut();
            s.owner = Some(self.owner);
            s.media = self
                .media
                .as_deref()
                .map(MediaQueryList::parse_str)
                .unwrap_or_default();
            s.title = self.title.clone().filter(|t| !t.is_empty());
            if let SheetSource::Link(url) = &self.source {
                s.href = Some(url.to_string());
                s.origin_clean = origin_clean;
            }
        }
        self.sheet = Some(Rc::clone(&sheet));
        Some(sheet)
    }

    /// The CSSOM sheet if it was made.
    pub(crate) fn existing_sheet(&self) -> Option<&SheetRef> {
        self.sheet.as_ref()
    }

    /// Benchmarks only (`DocumentState::restart_pipeline`). Makes the next
    /// use parse the text again: the rules of a sheet that no script changed
    /// are parsed again (in the same sheet object); a changed sheet keeps
    /// its rules and parses their declaration blocks again. The slot keeps
    /// the `parse_pending` flag for this, because the timed stylist build
    /// must include the parse, and the sheet cannot be made again instead:
    /// it may hold rules that scripts inserted.
    pub(crate) fn parse_again(&mut self) {
        self.parse_pending = self.sheet.is_some();
    }

    /// Sets the `media` attribute; the sheet takes its media from it.
    pub(crate) fn set_media(&mut self, media: Option<String>) {
        if let Some(sheet) = &self.sheet {
            // No script runs while the engine holds a borrow of a sheet, and
            // the engine's own borrows end before it calls here.
            debug_assert!(sheet.try_borrow_mut().is_ok(), "the sheet is borrowed");
            if let Ok(mut sheet) = sheet.try_borrow_mut() {
                sheet.media = media
                    .as_deref()
                    .map(MediaQueryList::parse_str)
                    .unwrap_or_default();
            }
        }
        self.media = media;
    }

    /// Sets the `title` attribute; the sheet takes its title from it.
    pub(crate) fn set_title(&mut self, title: Option<String>) {
        if let Some(sheet) = &self.sheet {
            debug_assert!(sheet.try_borrow_mut().is_ok(), "the sheet is borrowed");
            if let Ok(mut sheet) = sheet.try_borrow_mut() {
                sheet.title = title.clone().filter(|t| !t.is_empty());
            }
        }
        self.title = title;
    }

    /// The sheet loses its owner (CSSOM "remove a CSS style sheet").
    fn detach(&mut self) {
        if let Some(sheet) = self.sheet.take() {
            debug_assert!(sheet.try_borrow_mut().is_ok(), "the sheet is borrowed");
            if let Ok(mut sheet) = sheet.try_borrow_mut() {
                sheet.owner = None;
            }
        }
    }
}

/// A number for `text` that takes the place of the text in a comparison: 128
/// bits of a hash (`SipHash` with fixed keys). Only a page that looks for two
/// texts with the same number can find them, and it gets the wrong one of its
/// own sheets.
pub(crate) fn text_key(text: &str) -> u128 {
    let half = |seed: u8| {
        let mut hasher = DefaultHasher::new();
        hasher.write_u8(seed);
        hasher.write(text.as_bytes());
        u128::from(hasher.finish())
    };
    half(0) << 64 | half(1)
}

impl Drop for SheetSlot {
    fn drop(&mut self) {
        self.detach();
    }
}

/// The author stylesheets of a document, in tree order of their owner
/// elements, with the set of owners (a lookup by an element that has no
/// sheet costs no scan: a parse in steps looks up every inserted `style`
/// and `link` element).
#[derive(Debug, Default)]
pub(crate) struct Sheets {
    list: Vec<SheetSlot>,
    owners: HashSet<NodeId>,
    /// The indexes of the settled slots (those that have a CSSOM sheet), for
    /// `document.styleSheets`; `None` after any change through `&mut self`
    /// other than [`Sheets::cssom_slot`]. A script that reads every sheet of
    /// the list builds it once.
    settled: Option<Vec<usize>>,
    /// The index of the sheet of each owner, from [`Sheets::index_owners`] to the next
    /// change of the order.
    places: Option<HashMap<NodeId, usize>>,
}

impl Sheets {
    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    pub(crate) fn iter(&self) -> std::slice::Iter<'_, SheetSlot> {
        self.list.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> std::slice::IterMut<'_, SheetSlot> {
        self.settled = None;
        self.list.iter_mut()
    }

    pub(crate) fn get(&self, index: usize) -> Option<&SheetSlot> {
        self.list.get(index)
    }

    /// The slot at `index`, to make its CSSOM sheet ([`SheetSlot::sheet`]),
    /// which changes neither the order nor the settled state.
    pub(crate) fn cssom_slot(&mut self, index: usize) -> Option<&mut SheetSlot> {
        self.list.get_mut(index)
    }

    /// The indexes of the settled slots of the document's scope, in tree
    /// order (`document.styleSheets`).
    pub(crate) fn settled(&mut self) -> &[usize] {
        let list = &self.list;
        self.settled.get_or_insert_with(|| {
            list.iter()
                .enumerate()
                .filter(|(_, s)| s.is_settled() && s.scope == NodeId::DOCUMENT)
                .map(|(i, _)| i)
                .collect()
        })
    }

    /// The indexes of the settled slots of the shadow root `scope`, in tree
    /// order (`ShadowRoot.styleSheets`).
    pub(crate) fn settled_in(&self, scope: NodeId) -> Vec<usize> {
        self.list
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_settled() && s.scope == scope)
            .map(|(i, _)| i)
            .collect()
    }

    /// The index of the sheet of `owner`. Sheets added last are found
    /// first.
    pub(crate) fn position(&self, owner: NodeId) -> Option<usize> {
        if !self.owners.contains(&owner) {
            return None;
        }
        if let Some(places) = &self.places {
            return places.get(&owner).copied();
        }
        self.list.iter().rposition(|s| s.owner == owner)
    }

    /// Makes [`Sheets::position`] cheap for many lookups in a row.
    pub(crate) fn index_owners(&mut self) {
        let owners = self.list.iter().enumerate().map(|(i, s)| (s.owner, i));
        self.places = Some(owners.collect());
    }

    /// The order or the settled state changes.
    fn changed(&mut self) {
        self.settled = None;
        self.places = None;
    }

    /// The sheet of `owner`.
    pub(crate) fn of(&mut self, owner: NodeId) -> Option<&mut SheetSlot> {
        let index = self.position(owner)?;
        self.settled = None;
        self.list.get_mut(index)
    }

    /// Inserts `slot` at `index` (at most the length).
    pub(crate) fn insert(&mut self, index: usize, slot: SheetSlot) {
        self.changed();
        self.owners.insert(slot.owner);
        self.list.insert(index.min(self.list.len()), slot);
    }

    pub(crate) fn push(&mut self, slot: SheetSlot) {
        self.changed();
        self.owners.insert(slot.owner);
        self.list.push(slot);
    }

    pub(crate) fn remove(&mut self, index: usize) -> SheetSlot {
        self.changed();
        let slot = self.list.remove(index);
        self.owners.remove(&slot.owner);
        slot
    }

    /// Keeps the sheets for which `keep` is true.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&SheetSlot) -> bool) {
        self.changed();
        let owners = &mut self.owners;
        self.list.retain(|s| {
            let kept = keep(s);
            if !kept {
                owners.remove(&s.owner);
            }
            kept
        });
    }

    /// Takes all sheets out.
    pub(crate) fn take(&mut self) -> Vec<SheetSlot> {
        self.changed();
        self.owners.clear();
        std::mem::take(&mut self.list)
    }

    pub(crate) fn sort_by(
        &mut self,
        compare: impl FnMut(&SheetSlot, &SheetSlot) -> std::cmp::Ordering,
    ) {
        self.changed();
        self.list.sort_by(compare);
    }
}

/// True if a response from `response` (the final URL after redirects) to
/// a request of the document with the origin `document` leaves a canvas
/// origin-clean (HTML "origin-clean"): a `data:` URL, a `blob:` URL that loaded (a document
/// finds only the blobs of its own origin, also if that is opaque), or the same origin.
/// `document` is the document's origin (`DocumentState::origin`: opaque for
/// a sandboxed frame without `allow-same-origin`, the creator's for
/// `about:blank` and `srcdoc`), not its URL. An opaque origin is never the
/// same, so a `file:` URL in a `file:` page taints. This is the rule for a
/// request without CORS; [`Images::note_origin`] adds what the fetch found.
/// A `blob:` URL that loaded is one of the document's origin (`document/blobs.rs`),
/// also if that is opaque.
pub(crate) fn response_origin_clean(document: &Origin, response: &Url) -> bool {
    if matches!(response.scheme(), "data" | "blob") {
        return true;
    }
    let origin = response.origin();
    origin.is_tuple() && origin == *document
}

/// The state of an image URL.
#[derive(Debug)]
pub(crate) enum ImageState {
    Loading,
    Loaded(Arc<DecodedImage>),
    /// Loaded, but only the file is there now ([`crate::blob_images`]): the image has this
    /// size, and [`Images::unpack`] brings its pixels back.
    Packed(NaturalSize),
    Failed,
}

impl ImageState {
    /// True for an image that came and could be decoded.
    pub(crate) fn is_loaded(&self) -> bool {
        matches!(self, ImageState::Loaded(_) | ImageState::Packed(_))
    }

    /// The state after a fetch of the image at `url` completed.
    pub(crate) fn from_fetch(
        url: &Url,
        result: &Result<Response, NetError>,
        counting: &CountBudget,
    ) -> Self {
        match result {
            Ok(response) if response.is_success() => Self::decode(url, response, counting),
            Ok(response) => {
                log::warn!("image {url}: HTTP {}", response.status);
                ImageState::Failed
            }
            Err(e) => {
                log::warn!("image {url}: {e}");
                ImageState::Failed
            }
        }
    }

    /// Decodes the image in `response`, which was loaded for `url`, on this thread
    /// (`crate::image_decode`).
    pub(crate) fn decode(url: &Url, response: &Response, counting: &CountBudget) -> Self {
        Self::from_decoded(url, crate::image_decode::decode(url, response, counting))
    }

    /// The state for the decoded image at `url`.
    pub(crate) fn from_decoded(url: &Url, decoded: Result<DecodedImage, ImageError>) -> Self {
        match decoded {
            Ok(image) => ImageState::Loaded(Arc::new(image)),
            Err(e) => {
                log::warn!("image {url}: {e}");
                ImageState::Failed
            }
        }
    }
}

/// The most times that the source of one image with `sizes="auto"` is
/// selected again after a layout. An image whose size depends on its source
/// (no size containment: `sizes=" auto"`) could otherwise change its width
/// with each source, and select again for ever.
pub(crate) const MAX_AUTO_SELECTIONS: u8 = 8;

/// The state of an `img` that allows auto-sizes: the width that its last
/// source selection used, and the environment of that selection.
/// <https://html.spec.whatwg.org/multipage/images.html#last-auto-sizes-width>
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AutoSizes {
    /// The "last auto-sizes width": the content width of the box at the
    /// last selection.
    width: Option<f32>,
    /// The viewport width and height and the scale of the last selection,
    /// as bits; `None` before the first selection.
    env: Option<[u32; 3]>,
    /// How many times a source was selected.
    selections: u8,
}

impl AutoSizes {
    /// Decides whether the source of the image is selected (again) after a
    /// layout. `rendered` is the content width of its box, or `None` if
    /// it has none; then the last width stands in for it (the
    /// specification's "not being rendered" case). `env` is the viewport
    /// and scale. Returns true if the source is to be selected for
    /// [`AutoSizes::width`]; false if the selection stands: nothing
    /// changed, or the limit [`MAX_AUTO_SELECTIONS`] is reached.
    pub(crate) fn update(&mut self, rendered: Option<f32>, env: [u32; 3]) -> bool {
        let width = rendered.or(self.width);
        if self.env == Some(env) && self.width == width {
            return false;
        }
        if self.selections >= MAX_AUTO_SELECTIONS {
            return false;
        }
        self.selections += 1;
        self.env = Some(env);
        self.width = width;
        true
    }

    /// The width of the last selection (`None`: the image never had a box).
    pub(crate) fn width(&self) -> Option<f32> {
        self.width
    }
}

/// What a decoded SVG image holds in memory per byte of its source: an image
/// of 100,000 shapes (7.4 MB) took about 50 MiB (measured in the hostile case
/// `frames-big-svg-images`). The budget for the images of frame documents
/// counts it, as the source of an SVG image can be 8 MiB.
const SVG_MEMORY_FACTOR: usize = 8;

/// An image that an element shows when it has loaded.
#[derive(Clone, Debug, PartialEq)]
struct PendingImage {
    image: SelectedImage,
    /// True if a script wrote this source: then a load that fails takes the old image away.
    changed: bool,
}

/// Images of a page, by URL, and which elements use them.
#[derive(Default)]
pub(crate) struct Images {
    /// The state of each image that the page uses.
    pub(crate) by_url: HashMap<ImageKey, ImageState>,
    addresses: Addresses,
    /// The images in `by_url` whose pixels the page may read: the others
    /// taint a canvas that they are drawn into (see [`Images::note_origin`]).
    pub(crate) clean: HashSet<ImageKey>,
    /// The images of `blob:` URLs among them.
    pub(crate) blobs: BlobImages,
    /// The image of each `<img>` element (its URL and pixel density) and
    /// the poster of each `<video>` element (density 1).
    pub(crate) by_node: HashMap<NodeId, SelectedImage>,
    /// Images selected again after a change of the viewport, the scale or the source that
    /// are still loading, by element. Until they arrive, the elements keep
    /// their images in `by_node`.
    pending: HashMap<NodeId, PendingImage>,
    /// The elements that wait in `pending`, by URL. An entry can be stale
    /// (the element waits for another URL now); `load_ended` skips those.
    /// A set, so that an element is in it at most once per URL.
    waiting: HashMap<ImageKey, HashSet<NodeId>>,
    /// True if a viewport or scale change happened after the last
    /// selection of image sources.
    pub(crate) sources_outdated: bool,
    /// The `img` elements that allow auto-sizes and whose source depends on
    /// their width, each with its state. They are selected after layout
    /// (`DocumentState::select_auto_sized_images`).
    pub(crate) auto: Vec<(NodeId, AutoSizes)>,
    /// The elements of `auto`, for a quick test.
    pub(crate) auto_set: HashSet<NodeId>,
    /// The number of calls of [`Images::forget_cancelled`], to test that a
    /// partial selection does not make them.
    #[cfg(test)]
    pub(crate) forget_calls: usize,
    /// Renderings of the document's SVG images. The frame documents of a page
    /// share one cache (ADR 0031 section 11).
    vector_cache: Arc<VectorCache>,
    /// Pixels of the document's rasters kept for the next one (the coverage
    /// of clips, composited layers; ADR 0044 section 19). The frame
    /// documents of a page share one cache.
    raster_cache: Arc<RasterCache>,
    /// What counting spans may still take for the page's SVG images.
    pub(crate) counting: CountBudget,
    /// The page-wide budget for the decoded pixels of frame documents'
    /// images (ADR 0031 section 11); `None` for the top-level document.
    budget: Option<Arc<ByteBudget>>,
    /// What the loaded images hold of `budget`; the bytes return when the images go.
    pub(crate) held: HashMap<ImageKey, Arc<Reservation>>,
    /// The content generation of each image whose pixels changed without a
    /// new decode ([`Images::bump_generation`]; the frames of a video in
    /// M14). The damage of a frame covers an image whose generation changed
    /// (ADR 0044 section 18).
    generations: HashMap<ImageRef, u64>,
    /// The number of generation bumps in the document: the paint stamp
    /// holds it, so that a bump makes the frame outdated.
    pub(crate) media_generation: u64,
    /// What each `<video>` with a media state shows besides its poster: the
    /// natural size of its stream and its current frame (M14 feature 7a;
    /// [`Images::set_video`]).
    videos: HashMap<NodeId, VideoImage>,
    /// The views of the default controls of the media elements whose state
    /// differs from the one before any playback, with the key that each was
    /// made for (M14 feature 9). The display list builder reads them; a
    /// change drops the list, not the layout.
    controls: HashMap<NodeId, (ControlsKey, Arc<swb_layout::MediaControlsView>)>,
    /// The bitmap of each `<canvas>` with a context, as the last frame took
    /// it (ADR 0051 section 6; [`Images::set_canvas`]).
    canvases: HashMap<NodeId, Arc<DecodedImage>>,
    /// The animated images (GIF, WebP, APNG) among `by_url`: the image of such a URL shows the
    /// frame of the current time (ADR 0056).
    pub(crate) animated: ImageAnimations,
}

/// What a `<video>` element shows (ADR 0047 section 9).
struct VideoImage {
    /// The natural size of the stream (`videoWidth`, `videoHeight`), after
    /// the metadata.
    natural: Option<(u32, u32)>,
    /// The element represents its poster: it has a `poster` attribute and
    /// HTML's show poster flag is set. The poster shows if it is loaded;
    /// otherwise nothing shows (a poster that fails shows the background).
    poster_mode: bool,
    /// The current frame: the pixels of the pipeline and the image that
    /// shares them (the pool takes the pixels back when this goes).
    frame: Option<(Arc<swb_paint::Pixmap>, Arc<DecodedImage>)>,
}

impl Images {
    /// The natural size of an image whose pixels went ([`ImageState::Packed`]).
    fn packed_size(&self, image: &ImageRef) -> Option<NaturalSize> {
        let state = match image {
            ImageRef::Node(node) => self.by_url.get(&self.by_node.get(node)?.key)?,
            ImageRef::Url(url) => self.by_url.get(&*self.addresses.key(url)?)?,
        };
        match state {
            ImageState::Packed(size) => Some(*size),
            _ => None,
        }
    }

    /// The images that elements of the document show or wait for.
    pub(crate) fn selected(&self) -> impl Iterator<Item = &ImageKey> {
        let pending = self.pending.values().map(|p| &p.image);
        let selections = self.by_node.values().chain(pending);
        selections
            .map(|image| &image.key)
            .chain(self.waiting.keys())
    }

    /// Starts the animation of the image at `url` (already loaded) at the page time `now`
    /// (ms): the image becomes its first frame (ADR 0056).
    pub(crate) fn start_animation(
        &mut self,
        url: &ImageKey,
        animation: swb_paint::Animation,
        now: f64,
    ) {
        let Some(ImageState::Loaded(current)) = self.by_url.get(url) else {
            return;
        };
        let (width, height) = animation.size();
        if current.natural_size() != NaturalSize::fixed(width as f32, height as f32) {
            return;
        }
        if let Some(first) = self.animated.start(url, animation, now) {
            let image = Arc::new(DecodedImage::from_shared_pixmap(first));
            self.by_url.insert(url.clone(), ImageState::Loaded(image));
        }
    }

    /// Brings the animated images in `in_view` to the page time `now` (ms), with at most `work`
    /// units of decoding ([`ImageAnimations::advance`]). Returns whether the frame of one
    /// changed (the next frame must draw it, and the generation of the document's images goes
    /// up so that it does), and the number of animations that are still behind.
    pub(crate) fn advance_animations(
        &mut self,
        now: f64,
        in_view: &HashSet<ImageKey>,
        work: u64,
    ) -> (bool, usize) {
        let (changed, behind) = self.animated.advance(now, in_view, work);
        let mut any = false;
        for (url, pixmap) in changed {
            if let Some(state @ ImageState::Loaded(_)) = self.by_url.get_mut(&url) {
                *state = ImageState::Loaded(Arc::new(DecodedImage::from_shared_pixmap(pixmap)));
                any = true;
            }
        }
        if any {
            self.media_generation = self.media_generation.wrapping_add(1);
        }
        (any, behind)
    }

    /// The URLs of the animated images that the elements and backgrounds in `refs` show.
    pub(crate) fn animated_urls(&self, refs: &[ImageRef]) -> HashSet<ImageKey> {
        let mut urls = HashSet::new();
        for image in refs {
            match image {
                ImageRef::Node(node) => {
                    if let Some(selected) = self.by_node.get(node)
                        && self.animated.has(&selected.key)
                    {
                        urls.insert(selected.key.clone());
                    }
                }
                ImageRef::Url(url) => {
                    if let Ok(url) = Url::parse(url).map(ImageKey::no_cors)
                        && self.animated.has(&url)
                    {
                        urls.insert(url);
                    }
                }
            }
        }
        urls
    }

    /// Drops the pixels kept for the next raster (a new viewport or scale:
    /// none of them can be used again).
    pub(crate) fn clear_raster_cache(&self) {
        self.raster_cache.clear();
    }

    /// Switches the raster cache on or off (see
    /// [`swb_paint::RasterCache::set_enabled`]).
    pub(crate) fn enable_raster_cache(&self, enabled: bool) {
        self.raster_cache.set_enabled(enabled);
    }

    /// The counts of the raster cache (for `--bench` and tests).
    pub(crate) fn raster_cache_stats(&self) -> swb_paint::CacheStats {
        self.raster_cache.stats()
    }

    /// Notes that the pixels of `image` changed without a new decode: its
    /// content generation goes up.
    pub(crate) fn bump_generation(&mut self, image: ImageRef) {
        let generation = self.generations.entry(image).or_insert(0);
        *generation = generation.wrapping_add(1);
        self.media_generation = self.media_generation.wrapping_add(1);
    }

    /// Puts the images under the page's `budget` for the decoded pixels of
    /// frame documents, and their renderings of SVG images into the page's
    /// `vectors`; the images that are loaded already take their share (those
    /// that do not fit fail).
    pub(crate) fn attach_budget(
        &mut self,
        budget: Arc<ByteBudget>,
        vectors: Arc<VectorCache>,
        raster: Arc<RasterCache>,
    ) {
        self.budget = Some(budget);
        self.vector_cache = vectors;
        self.raster_cache = raster;
        let loaded: Vec<ImageKey> = self
            .by_url
            .iter()
            .filter(|(_, state)| matches!(state, ImageState::Loaded(_)))
            .map(|(url, _)| url.clone())
            .collect();
        for url in loaded {
            self.admit(&url, 0);
        }
    }

    /// The page's budget for the images of frame documents, for the images of one.
    pub(crate) fn budget(&self) -> Option<&Arc<ByteBudget>> {
        self.budget.as_ref()
    }

    /// True if the page's budget for the images of frame documents cannot
    /// take the raster image that `data` declares (by its header), or the
    /// SVG image that `data` would be, so that the decode can be skipped.
    pub(crate) fn exceeds_budget(&self, data: &[u8]) -> bool {
        let Some(budget) = &self.budget else {
            return false;
        };
        let bytes = match swb_paint::raster_size(data) {
            Some((width, height)) => {
                let bytes = u64::from(width) * u64::from(height) * 4;
                usize::try_from(bytes).unwrap_or(usize::MAX)
            }
            None => data.len().saturating_mul(SVG_MEMORY_FACTOR),
        };
        budget.used().saturating_add(bytes) > budget.limit()
    }

    /// Charges the image of `url`, which was just inserted, to the page's
    /// budget; an image that does not fit fails (and its animation stops). A raster image
    /// costs its pixels and the file that it keeps, an animated one what its animation holds
    /// ([`swb_paint::Animation::memory`]), an SVG image [`SVG_MEMORY_FACTOR`] times its `source_bytes`.
    /// Returns true if the image is loaded.
    pub(crate) fn admit(&mut self, url: &ImageKey, source_bytes: usize) -> bool {
        self.admit_with(url, source_bytes, None)
    }

    /// [`Images::admit`] for an image whose decode took `held` of the budget for its pixels
    /// already (`crate::image_decode`).
    pub(crate) fn admit_with(
        &mut self,
        url: &ImageKey,
        source_bytes: usize,
        held: Option<Arc<Reservation>>,
    ) -> bool {
        let Some(ImageState::Loaded(image)) = self.by_url.get(url) else {
            return false;
        };
        let Some(budget) = &self.budget else {
            return true;
        };
        let bytes = match image.raster() {
            Some(pixels) => {
                let bytes = u64::from(pixels.width()) * u64::from(pixels.height()) * 4;
                let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
                let bytes = bytes.saturating_add(image.kept_file_bytes());
                // An animation holds the buffers of its decoder besides the frame.
                self.animated.memory_of(url).map_or(bytes, |m| m.max(bytes))
            }
            None => source_bytes.saturating_mul(SVG_MEMORY_FACTOR),
        };
        let reservation = match held {
            Some(held) => {
                let more = bytes.saturating_sub(held.bytes());
                held.set_response(more).then_some(held)
            }
            None => Reservation::new(budget, bytes),
        };
        if let Some(reservation) = reservation {
            self.held.insert(url.clone(), reservation);
            return true;
        }
        log::warn!(
            "image {url}: the images of frame documents hold {} of {} bytes, an image of {bytes} bytes does not fit",
            budget.used(),
            budget.limit()
        );
        self.by_url.insert(url.clone(), ImageState::Failed);
        self.animated.forget(url);
        false
    }

    /// Uses `image` for `node` after a selection: at once if it is loaded
    /// or the element has no image yet, else when its load succeeds
    /// ([`Images::load_ended`]). If the load failed before, the element
    /// keeps its image, unless `changed`: then a script wrote another source,
    /// and the image is broken. Returns true if the URL is not known (new, or
    /// forgotten by [`Images::forget_cancelled`]), so that the caller
    /// starts loading it.
    ///
    /// <https://html.spec.whatwg.org/multipage/images.html#update-the-image-data> and
    /// <https://html.spec.whatwg.org/multipage/images.html#img-environment-changes>.
    /// Deviation: the specification ignores a change while a load is
    /// pending; here a newer selection replaces the pending one, so that a
    /// change and its reversal (1x, 2x, 1x) end at the right image.
    pub(crate) fn reselect(&mut self, node: NodeId, image: SelectedImage, changed: bool) -> bool {
        // A change of the viewport while the new source of a script loads stays one.
        let changed = match self.pending.remove(&node) {
            Some(pending) if pending.image == image => {
                let changed = changed || pending.changed;
                self.pending.insert(node, PendingImage { image, changed });
                return false;
            }
            pending => changed || pending.is_some_and(|p| p.changed),
        };
        self.unpack(&image.key);
        if self.by_node.get(&node) == Some(&image) {
            return !self.by_url.contains_key(&image.key);
        }
        let state = self.by_url.get(&image.key);
        let unknown = state.is_none();
        let has_image = self.by_node.contains_key(&node);
        match state {
            None | Some(ImageState::Loading) if has_image => {
                self.waiting
                    .entry(image.key.clone())
                    .or_default()
                    .insert(node);
                self.pending.insert(node, PendingImage { image, changed });
            }
            Some(ImageState::Failed) if has_image && !changed => {}
            _ => {
                self.by_node.insert(node, image);
            }
        }
        unknown
    }

    /// The element `node` has no source any more: it has no picture.
    pub(crate) fn drop_selected(&mut self, node: NodeId) {
        self.pending.remove(&node);
        self.by_node.remove(&node);
    }

    /// Forgets the image URLs that are `Loading` but not in `in_flight`
    /// (their requests were cancelled by `Page::stop` or a navigation),
    /// and the selections that wait for them, so that a new selection or
    /// style computation requests them again.
    pub(crate) fn forget_cancelled(&mut self, in_flight: &HashSet<&ImageKey>) {
        #[cfg(test)]
        {
            self.forget_calls += 1;
        }
        self.by_url
            .retain(|url, state| !matches!(state, ImageState::Loading) || in_flight.contains(url));
        let by_url = &self.by_url;
        self.clean.retain(|url| by_url.contains_key(url));
        self.waiting.retain(|url, _| by_url.contains_key(url));
        self.pending
            .retain(|_, pending| by_url.contains_key(&pending.image.key));
    }

    /// Gives the elements that wait for `url` their new image, after its
    /// load ended. If the load failed, they keep their current image, or show a broken
    /// one if a script changed their source.
    pub(crate) fn load_ended(&mut self, url: &ImageKey) {
        let Some(nodes) = self.waiting.remove(url) else {
            return;
        };
        let loaded = self.by_url.get(url).is_some_and(ImageState::is_loaded);
        for node in nodes {
            if self.pending.get(&node).is_some_and(|p| &p.image.key == url)
                && let Some(pending) = self.pending.remove(&node)
                && (loaded || pending.changed)
            {
                self.by_node.insert(node, pending.image);
            }
        }
    }

    /// The decoded raster pixels that the `<img>` element `node` shows now,
    /// shared (`None`: no image loaded for it, or an SVG image). An element
    /// that is not in the document shows nothing yet (the paint does not know
    /// it), so the image of its current request `key` is the answer then.
    ///
    /// The flag is true if the image leaves a canvas origin-clean
    /// ([`Images::note_origin`]). It is that of the request that brought these
    /// pixels, whatever `crossorigin` says now: a lookup in a set, decided when
    /// the load completed.
    pub(crate) fn draw_raster(
        &self,
        node: NodeId,
        key: Option<&ImageKey>,
    ) -> Option<(Arc<swb_paint::Pixmap>, bool)> {
        let (image, clean) = self.drawn_image(node, key)?;
        Some((image.shared_raster()?, clean))
    }

    /// The image that a script draws for the `img` element `node`, and whether it leaves a
    /// canvas origin-clean: see [`Images::draw_raster`].
    pub(crate) fn drawn_image(
        &self,
        node: NodeId,
        key: Option<&ImageKey>,
    ) -> Option<(&Arc<DecodedImage>, bool)> {
        if let Some(image) = self.get(&ImageRef::Node(node)) {
            // Fail closed: a node without a selection (a canvas or a video
            // frame, not an `<img>`) is not clean.
            let clean = self
                .by_node
                .get(&node)
                .is_some_and(|selected| self.clean.contains(&selected.key));
            return Some((image, clean));
        }
        let key = key?;
        match self.by_url.get(key)? {
            ImageState::Loaded(image) => Some((image, self.clean.contains(key))),
            _ => None,
        }
    }

    /// Records whether scripts of the document with the origin `document` may
    /// read the image of `key`, by the `kind` of its response (the fetch's
    /// response tainting) and the URL after the redirects. HTML "origin-clean":
    ///
    /// - a CORS request whose checks passed on every hop is clean, whatever its
    ///   origin (one that did not pass is an error and has no image);
    /// - without CORS, a chain of redirects that left the document's origin
    ///   taints, also when it returns.
    ///
    /// An image that nothing is recorded for taints. Call it when the load
    /// completes.
    pub(crate) fn note_origin(
        &mut self,
        key: &ImageKey,
        document: &Origin,
        result: &Result<Response, NetError>,
        kind: ResponseKind,
    ) {
        let clean = match (result, kind) {
            // Only the request of this key may say so.
            (Ok(_), ResponseKind::Cors) => key.access.cors,
            (Ok(response), ResponseKind::Basic) => response_origin_clean(document, &response.url),
            _ => false,
        };
        if clean {
            self.clean.insert(key.clone());
        } else {
            self.clean.remove(key);
        }
    }

    /// Records the image of an image document: the document has the origin of
    /// the image's final URL, so scripts of that origin may read it.
    pub(crate) fn note_own_image(&mut self, key: &ImageKey) {
        if response_origin_clean(&key.url.origin(), &key.url) {
            self.clean.insert(key.clone());
        }
    }

    /// True if an image (raster or SVG) is loaded for the `<img>` element
    /// `node` or, for an element that is not in the document, for its request
    /// `key`.
    pub(crate) fn is_loaded(&self, node: NodeId, key: Option<&ImageKey>) -> bool {
        self.get(&ImageRef::Node(node)).is_some()
            || key.is_some_and(|key| self.by_url.get(key).is_some_and(ImageState::is_loaded))
    }

    /// The natural size of the image of `key`, if it is loaded.
    pub(crate) fn natural_size_of(&self, key: &ImageKey) -> Option<NaturalSize> {
        match self.by_url.get(key)? {
            ImageState::Loaded(image) => Some(image.natural_size()),
            ImageState::Packed(size) => Some(*size),
            _ => None,
        }
    }

    fn get(&self, image: &ImageRef) -> Option<&Arc<DecodedImage>> {
        self.pictures().get(image)
    }

    /// The renderings of the SVG images.
    pub(crate) fn vector_cache(&self) -> &VectorCache {
        &self.vector_cache
    }

    /// What the rasterizer reads of the images.
    pub(crate) fn pictures(&self) -> Pictures<'_> {
        Pictures {
            by_url: &self.by_url,
            addresses: &self.addresses,
            by_node: &self.by_node,
            canvases: &self.canvases,
            videos: &self.videos,
            generations: &self.generations,
            vector_cache: &self.vector_cache,
            raster_cache: &self.raster_cache,
        }
    }

    /// What the `<video>` element `node` shows: `natural` is the size of its
    /// stream, `poster_mode` whether it represents its poster, `frame` the
    /// pixels of its current frame. A new frame bumps the content generation
    /// of the node's image; a change of the natural size (also by a change
    /// of what shows) returns true: the layout is outdated. The display list
    /// does not change when only the frame does (ADR 0047 section 9).
    pub(crate) fn set_video(
        &mut self,
        node: NodeId,
        natural: Option<(u32, u32)>,
        poster_mode: bool,
        frame: Option<Arc<swb_paint::Pixmap>>,
    ) -> bool {
        let image = ImageRef::Node(node);
        let shown = |images: &Images| images.get(&image).map(Arc::as_ptr);
        let (size_before, shown_before) = (self.size(&image), shown(self));
        let frame_before = self.shows_frame(node);
        let entry = self.videos.entry(node).or_insert(VideoImage {
            natural: None,
            poster_mode: true,
            frame: None,
        });
        entry.natural = natural;
        entry.poster_mode = poster_mode;
        let unchanged = match (&entry.frame, &frame) {
            (Some((old, _)), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !unchanged {
            entry.frame = frame.map(|pixels| {
                let image = Arc::new(DecodedImage::from_shared_pixmap(Arc::clone(&pixels)));
                (pixels, image)
            });
        }
        let (size_after, shown_after) = (self.size(&image), shown(self));
        if shown_before != shown_after {
            self.bump_generation(image);
        }
        // The layout reads the size and whether a frame shows (the default
        // poster).
        size_before != size_after || frame_before != self.shows_frame(node)
    }

    /// Shows `pixels` as the bitmap of the `<canvas>` element `node` (`None`:
    /// transparent, a canvas without a bitmap). The content generation of
    /// the node's image goes up, so the damage of the next frame covers the
    /// canvas; the display list and the layout stay (ADR 0051 section 6).
    pub(crate) fn set_canvas(&mut self, node: NodeId, pixels: Option<Arc<swb_paint::Pixmap>>) {
        match pixels {
            Some(pixels) => {
                let image = Arc::new(DecodedImage::from_shared_pixmap(pixels));
                self.canvases.insert(node, image);
            }
            None => {
                self.canvases.remove(&node);
            }
        }
        self.bump_generation(ImageRef::Node(node));
    }

    /// Forgets the bitmap of the `<canvas>` element `node`, which is outside
    /// the document for good.
    pub(crate) fn forget_canvas(&mut self, node: NodeId) {
        self.canvases.remove(&node);
    }

    /// Forgets the video `node` (its media state is gone). True if the layout
    /// is outdated.
    pub(crate) fn forget_video(&mut self, node: NodeId) -> bool {
        if !self.videos.contains_key(&node) {
            return false;
        }
        self.retain_videos(|n| n != node)
    }

    /// Whether the `<video>` element `node` shows a frame of its video now.
    pub(crate) fn shows_frame(&self, node: NodeId) -> bool {
        self.videos
            .get(&node)
            .is_some_and(|v| !v.poster_mode && v.frame.is_some())
    }

    /// The pixel size of the frame that the `<video>` element `node` shows
    /// now (a retained frame may be a reduced copy; tests).
    pub(crate) fn frame_size(&self, node: NodeId) -> Option<(u32, u32)> {
        let video = self.videos.get(&node).filter(|v| !v.poster_mode)?;
        let (pixels, _) = video.frame.as_ref()?;
        Some((pixels.width(), pixels.height()))
    }

    /// Forgets the elements that left the arena `dom`.
    pub(crate) fn drop_gone(&mut self, dom: &swb_dom::Document) {
        self.by_node.retain(|node, _| dom.has(*node));
        self.pending.retain(|node, _| dom.has(*node));
        self.auto.retain(|(node, _)| dom.has(*node));
        self.auto_set.retain(|node| dom.has(*node));
        self.videos.retain(|node, _| dom.has(*node));
        self.controls.retain(|node, _| dom.has(*node));
        self.canvases.retain(|node, _| dom.has(*node));
        self.waiting.retain(|_, nodes| {
            nodes.retain(|node| dom.has(*node));
            !nodes.is_empty()
        });
        self.generations.retain(|image, _| match image {
            ImageRef::Node(node) => dom.has(*node),
            ImageRef::Url(_) => true,
        });
    }

    /// Forgets the videos whose node `keep` does not accept (their media
    /// state is gone). Returns true if one that had a size went.
    pub(crate) fn retain_videos(&mut self, mut keep: impl FnMut(NodeId) -> bool) -> bool {
        let gone: Vec<NodeId> = self
            .videos
            .keys()
            .copied()
            .filter(|&node| !keep(node))
            .collect();
        let mut changed = false;
        for node in gone {
            let before = (self.size(&ImageRef::Node(node)), self.shows_frame(node));
            self.videos.remove(&node);
            changed |= before != (self.size(&ImageRef::Node(node)), self.shows_frame(node));
            self.bump_generation(ImageRef::Node(node));
        }
        changed
    }

    /// True if no `<video>` has a media image.
    pub(crate) fn no_videos(&self) -> bool {
        self.videos.is_empty()
    }

    /// True if no media element has a view of its controls.
    pub(crate) fn no_controls(&self) -> bool {
        self.controls.is_empty()
    }

    /// The key of the view that the controls of `node` have (the key of the
    /// state before any playback if there is none).
    pub(crate) fn controls_key(&self, node: NodeId) -> ControlsKey {
        self.controls
            .get(&node)
            .map_or_else(ControlsKey::default, |(key, _)| *key)
    }

    /// Gives the controls of `node` the view made for `key` (`None`: the
    /// default look). A key that differs from the old one means the look
    /// changed.
    pub(crate) fn set_controls(
        &mut self,
        node: NodeId,
        key: ControlsKey,
        view: Option<Arc<swb_layout::MediaControlsView>>,
    ) {
        match view {
            Some(view) => {
                self.controls.insert(node, (key, view));
            }
            None => {
                self.controls.remove(&node);
            }
        }
    }

    /// Forgets the views of the nodes that `keep` does not accept (their
    /// media state is gone). True if one went.
    pub(crate) fn retain_controls(&mut self, mut keep: impl FnMut(NodeId) -> bool) -> bool {
        let before = self.controls.len();
        self.controls.retain(|&node, _| keep(node));
        self.controls.len() != before
    }
}

impl ImageSizes for Images {
    fn media_controls(&self, node: NodeId) -> Option<Arc<swb_layout::MediaControlsView>> {
        self.controls.get(&node).map(|(_, view)| Arc::clone(view))
    }

    /// The natural size of an image. For the image of an element, it is
    /// the density-corrected natural size
    /// (<https://html.spec.whatwg.org/multipage/images.html#density-corrected-natural-width-and-height>),
    /// which layout and `object-fit` use.
    ///
    /// For a `<video>` with a media state (ADR 0047 section 9; HTML "the
    /// natural size"): the poster's while the element represents its poster
    /// and the poster is loaded, else the size of the stream (the display
    /// size, `videoWidth` by `videoHeight`), else none.
    fn size(&self, image: &ImageRef) -> Option<NaturalSize> {
        if let ImageRef::Node(node) = image
            && let Some(canvas) = self.canvases.get(node)
        {
            return Some(canvas.natural_size());
        }
        if let ImageRef::Node(node) = image
            && let Some(video) = self.videos.get(node)
        {
            let poster = || {
                let size = self.get(image)?.natural_size();
                Some(density_corrected(size, self.by_node.get(node)?.density))
            };
            let stream = || {
                video
                    .natural
                    .map(|(w, h)| NaturalSize::fixed(w as f32, h as f32))
            };
            return if video.poster_mode {
                poster().or_else(stream)
            } else {
                stream()
            };
        }
        let size = match self.get(image) {
            Some(image) => image.natural_size(),
            None => self.packed_size(image)?,
        };
        match image {
            ImageRef::Node(node) => Some(density_corrected(size, self.by_node.get(node)?.density)),
            ImageRef::Url(_) => Some(size),
        }
    }
}

/// The keys of the images that styles name. A display list and each frame ask for
/// an image many times, and its address can be a `data:` URL of some 100 KB, which
/// takes a millisecond to parse.
#[derive(Default)]
struct Addresses(Mutex<KnownAddresses>);

#[derive(Default)]
struct KnownAddresses {
    by_place: HashMap<usize, Address>,
    /// The length of all addresses.
    bytes: usize,
}

/// The address (which keeps its place in memory, the name of the entry, from being
/// used again) and its key, `None` for one that is not a URL.
type Address = (Arc<str>, Option<Arc<ImageKey>>);

/// The entries, and the bytes of their addresses, that [`Addresses`] keeps before it
/// starts again. A key holds the address once more.
const MAX_ADDRESSES: (usize, usize) = (1024, 16 << 20);

impl Addresses {
    fn key(&self, url: &Arc<str>) -> Option<Arc<ImageKey>> {
        let name = Arc::as_ptr(url).cast::<u8>() as usize;
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((known, key)) = entries.by_place.get(&name)
            && known.len() == url.len()
        {
            return key.clone();
        }
        let key = Url::parse(url).ok().map(ImageKey::no_cors).map(Arc::new);
        let (count, bytes) = (entries.by_place.len(), entries.bytes + url.len());
        if count >= MAX_ADDRESSES.0 || bytes > MAX_ADDRESSES.1 {
            *entries = KnownAddresses::default();
        }
        entries.bytes += url.len();
        entries
            .by_place
            .insert(name, (Arc::clone(url), key.clone()));
        key
    }
}

/// The images of a document as the rasterizer reads them. The threads of a
/// raster share it: it has none of the state that one thread at a time uses
/// (the decoders of animated images).
#[derive(Clone, Copy)]
pub(crate) struct Pictures<'a> {
    by_url: &'a HashMap<ImageKey, ImageState>,
    addresses: &'a Addresses,
    by_node: &'a HashMap<NodeId, SelectedImage>,
    canvases: &'a HashMap<NodeId, Arc<DecodedImage>>,
    videos: &'a HashMap<NodeId, VideoImage>,
    generations: &'a HashMap<ImageRef, u64>,
    vector_cache: &'a VectorCache,
    raster_cache: &'a RasterCache,
}

impl<'a> Pictures<'a> {
    fn get(&self, image: &ImageRef) -> Option<&'a Arc<DecodedImage>> {
        let parsed;
        let url = match image {
            ImageRef::Node(node) => {
                if !self.canvases.is_empty()
                    && let Some(canvas) = self.canvases.get(node)
                {
                    return Some(canvas);
                }
                if let Some(video) = self.videos.get(node)
                    && !video.poster_mode
                {
                    return video.frame.as_ref().map(|(_, image)| image);
                }
                &self.by_node.get(node)?.key
            }
            ImageRef::Url(url) => {
                parsed = self.addresses.key(url)?;
                &*parsed
            }
        };
        match self.by_url.get(url)? {
            ImageState::Loaded(image) => Some(image),
            _ => None,
        }
    }
}

impl ImageSource for Pictures<'_> {
    fn image(&self, image: &ImageRef) -> Option<&DecodedImage> {
        self.get(image).map(Arc::as_ref)
    }

    fn vector_cache(&self) -> Option<&VectorCache> {
        Some(self.vector_cache)
    }

    fn generation(&self, image: &ImageRef) -> u64 {
        self.generations.get(image).copied().unwrap_or(0)
    }

    fn is_live(&self, image: &ImageRef) -> bool {
        matches!(image, ImageRef::Node(node)
            if self.videos.contains_key(node) || self.canvases.contains_key(node))
    }

    /// A frame of a video snaps by size (the poster is an image).
    fn rounds_size(&self, image: &ImageRef) -> bool {
        matches!(image, ImageRef::Node(node)
            if self.videos.get(node).is_some_and(|v| !v.poster_mode))
    }

    fn raster_cache(&self) -> Option<&RasterCache> {
        Some(self.raster_cache)
    }
}

impl swb_layout::ReplacedSizes for Images {
    /// The density-corrected natural size of the image of `node`.
    fn natural_size(&self, node: NodeId) -> Option<NaturalSize> {
        self.size(&ImageRef::Node(node))
    }

    fn is_vector(&self, node: NodeId) -> bool {
        self.get(&ImageRef::Node(node))
            .is_some_and(|image| image.is_vector())
    }

    fn shows_video_frame(&self, node: NodeId) -> bool {
        self.shows_frame(node)
    }

    fn missing(&self, node: NodeId) -> Option<MissingImage> {
        // A new source loads, or the source waits for the width of the element.
        if self.pending.contains_key(&node) {
            return None;
        }
        match self.by_node.get(&node) {
            Some(image) => matches!(self.by_url.get(&image.key), Some(ImageState::Failed))
                .then_some(MissingImage::Failed),
            None => (!self.auto_set.contains(&node)).then_some(MissingImage::NoSource),
        }
    }
}

/// `size` divided by the pixel density of its image candidate. The aspect
/// ratio does not change. A density of 0 gives the largest length (as in
/// Chromium), an infinite density 0. The result is never negative.
pub(crate) fn density_corrected(size: NaturalSize, density: f32) -> NaturalSize {
    if density == 1.0 {
        return size;
    }
    // `Length::clamp_px` turns the NaN of 0 / 0 into 0.
    let correct = |v: f32| Length::clamp_px(v / density).max(0.0);
    NaturalSize {
        width: size.width.map(correct),
        height: size.height.map(correct),
        ratio: size.ratio,
    }
}

/// In-flight requests of a page.
#[derive(Default)]
pub(crate) struct Requests {
    /// What each running request is for.
    pub(crate) pending: HashMap<RequestId, Pending>,
}

/// The most script fetches of a document in flight at once (ADR 0028
/// section 16); the next ones wait in a queue.
pub(crate) const MAX_SCRIPT_FETCHES: usize = 64;

/// A fetch of a script that is to start.
#[derive(Clone, Debug)]
pub(crate) struct ScriptFetch {
    pub(crate) target: ScriptTarget,
    /// The request, with the hashes that the page wants of the script and the
    /// content of a `blob:` URL (the page can revoke the URL while it waits).
    pub(crate) request: Box<swb_net::Request>,
    pub(crate) mode: swb_web::ScriptFetchMode,
}

/// The fetches of the scripts of script elements and of the module map
/// beyond the requests.
#[derive(Debug, Default)]
pub(crate) struct ScriptFetches {
    /// The script requests in flight.
    pub(crate) in_flight: usize,
    /// The requests in flight that do not delay the `load` event
    /// ([`ScriptTarget::is_quiet`]); they are in the requests too.
    pub(crate) quiet_in_flight: usize,
    /// The fetches that wait for a free place, in order.
    pub(crate) queued: VecDeque<ScriptFetch>,
    /// The queued fetches that do not delay the `load` event.
    pub(crate) quiet_queued: usize,
    /// The scripts that arrived (`None`: the fetch failed) and wait for the
    /// script runtime, in order of arrival.
    pub(crate) arrived: Vec<(ScriptTarget, Option<swb_web::FetchedScript>)>,
}

impl ScriptFetches {
    /// True if no fetch that delays the `load` event waits in the queue and
    /// no result waits for the runtime.
    pub(crate) fn is_empty(&self) -> bool {
        self.queued.len() == self.quiet_queued && self.arrived.is_empty()
    }

    /// True if a fetch that does not delay the `load` event is queued or in
    /// flight (the page's loops wait for it).
    pub(crate) fn has_quiet(&self) -> bool {
        self.quiet_in_flight > 0 || self.quiet_queued > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_of_an_address_is_made_once() {
        let addresses = Addresses::default();
        let url: Arc<str> = Arc::from("https://a.test/x.png");
        let first = addresses.key(&url).expect("a URL");
        assert_eq!(first.url.as_str(), "https://a.test/x.png");
        assert!(Arc::ptr_eq(&first, &addresses.key(&url).expect("a URL")));
        let not_one: Arc<str> = Arc::from("no url");
        assert!(addresses.key(&not_one).is_none());
    }

    #[test]
    fn a_response_is_origin_clean_by_its_final_url() {
        let doc = Url::parse("https://a.test/p").unwrap().origin();
        let clean = |u: &str| response_origin_clean(&doc, &Url::parse(u).unwrap());
        assert!(clean("https://a.test/x.png"));
        assert!(clean("data:image/png;base64,AAAA"));
        assert!(!clean("https://b.test/x.png"));
        assert!(!clean("http://a.test/x.png"));
        assert!(!clean("https://a.test:8443/x.png"));
        // An opaque origin is never the same, also for a `file:` page.
        let file = Url::parse("file:///d/p.html").unwrap().origin();
        assert!(!response_origin_clean(
            &file,
            &Url::parse("file:///d/x.png").unwrap()
        ));
    }

    #[test]
    fn an_opaque_document_origin_taints_every_image_but_data() {
        // A sandboxed frame without `allow-same-origin`, whatever its URL.
        let opaque = Origin::new_opaque();
        let clean = |u: &str| response_origin_clean(&opaque, &Url::parse(u).unwrap());
        assert!(clean("data:image/png;base64,AAAA"));
        assert!(!clean("https://a.test/x.png"));
        // `about:blank` and `srcdoc` documents have the creator's origin.
        let creator = Url::parse("https://a.test/p").unwrap().origin();
        let inherited = |u: &str| response_origin_clean(&creator, &Url::parse(u).unwrap());
        assert!(inherited("https://a.test/x.png"));
        assert!(!inherited("https://b.test/x.png"));
    }

    #[test]
    fn a_fetch_that_made_the_response_opaque_taints_it() {
        let doc = Url::parse("https://a.test/p").unwrap().origin();
        let url = Url::parse("https://a.test/x.png").unwrap();
        let result = Ok(Response {
            url: url.clone(),
            status: 200,
            headers: swb_net::Headers::new(),
            body: Vec::new(),
            redirected: true,
        });
        let mut images = Images::default();
        // The chain a.test -> b.test -> a.test ends at the document's origin.
        let key = ImageKey::no_cors(url);
        images.note_origin(&key, &doc, &result, ResponseKind::Opaque);
        assert!(!images.clean.contains(&key));
        images.note_origin(&key, &doc, &result, ResponseKind::Basic);
        assert!(images.clean.contains(&key));
        // The kinds that no image request has.
        images.note_origin(&key, &doc, &result, ResponseKind::Cors);
        assert!(!images.clean.contains(&key));
    }

    /// The flag of an answer to a CORS request is that of its key alone, and an
    /// image that nothing is known of taints.
    #[test]
    fn the_flag_belongs_to_the_url_and_the_mode() {
        let (_, state) = raster();
        let (_, again) = raster();
        let doc = Url::parse("https://a.test/p").unwrap().origin();
        let url = Url::parse("https://b.test/x.png").unwrap();
        let result = Ok(Response {
            url: url.clone(),
            status: 200,
            headers: swb_net::Headers::new(),
            body: Vec::new(),
            redirected: false,
        });
        let plain = ImageKey::no_cors(url.clone());
        let cors = ImageKey {
            url,
            access: crate::access::Access::ANONYMOUS,
        };
        let mut images = Images::default();
        images.by_url.insert(plain.clone(), state);
        images.by_url.insert(cors.clone(), again);
        // An element that is not in the document.
        let node = NodeId::DOCUMENT;
        let clean = |images: &Images, key| images.draw_raster(node, Some(key)).unwrap().1;
        assert!(!clean(&images, &cors));
        images.note_origin(&cors, &doc, &result, ResponseKind::Cors);
        assert!(clean(&images, &cors));
        assert!(!clean(&images, &plain));
        images.note_origin(&plain, &doc, &result, ResponseKind::Opaque);
        assert!(clean(&images, &cors) && !clean(&images, &plain));
        // A new load of the image that fails takes the flag back.
        images.note_origin(
            &cors,
            &doc,
            &Err(NetError::Timeout(String::new())),
            ResponseKind::Cors,
        );
        assert!(!clean(&images, &cors));
        assert!(images.draw_raster(node, None).is_none());
    }

    #[test]
    fn auto_sizes_select_when_the_width_or_environment_changes() {
        let env = [800.0f32.to_bits(), 600.0f32.to_bits(), 1.0f32.to_bits()];
        let wide = [1000.0f32.to_bits(), 600.0f32.to_bits(), 1.0f32.to_bits()];
        let mut auto = AutoSizes::default();
        // The first selection happens also without a box.
        assert!(auto.update(None, env));
        assert_eq!(auto.width(), None);
        assert!(!auto.update(None, env));
        assert!(auto.update(Some(384.0), env));
        assert_eq!(auto.width(), Some(384.0));
        assert!(!auto.update(Some(384.0), env));
        // Not rendered: the last width stands in.
        assert!(!auto.update(None, env));
        assert!(auto.update(None, wide));
        assert_eq!(auto.width(), Some(384.0));
        assert!(auto.update(Some(100.0), wide));
        assert_eq!(auto.width(), Some(100.0));
    }

    #[test]
    fn auto_sizes_stop_after_the_limit() {
        let env = [0; 3];
        let mut auto = AutoSizes::default();
        let mut selections = 0;
        for i in 0..100 {
            if auto.update(Some(i as f32), env) {
                selections += 1;
            }
        }
        assert_eq!(selections, MAX_AUTO_SELECTIONS);
    }

    #[test]
    fn density_correction() {
        let size = NaturalSize::fixed(200.0, 100.0);
        assert_eq!(density_corrected(size, 1.0), size);
        assert_eq!(
            density_corrected(size, 2.0),
            NaturalSize {
                width: Some(100.0),
                height: Some(50.0),
                ratio: Some(2.0)
            }
        );
        assert_eq!(density_corrected(size, 0.5).width, Some(400.0));
        assert_eq!(density_corrected(size, 0.0).width, Some(Length::MAX_PX));
        assert_eq!(density_corrected(size, f32::INFINITY).width, Some(0.0));
        let empty = NaturalSize::fixed(0.0, 0.0);
        assert_eq!(density_corrected(empty, 0.0).width, Some(0.0));
        let ratio_only = NaturalSize {
            width: None,
            height: None,
            ratio: Some(2.0),
        };
        assert_eq!(density_corrected(ratio_only, 2.0), ratio_only);
        assert_eq!(density_corrected(size, -0.0).width, Some(0.0));
    }

    /// A frame of `width` x `height` pixels, as the media pipeline holds it.
    fn frame(width: u32, height: u32) -> Arc<swb_paint::Pixmap> {
        Arc::new(swb_paint::Pixmap::new(width, height).unwrap())
    }

    /// The images of a `<video>` (ADR 0047 section 9): the poster shows
    /// while the element represents it and it is loaded, else the frame; the
    /// natural size is the poster's then, else the stream's; a new frame
    /// bumps the content generation, and the layout is outdated only when the
    /// size or whether a frame shows changes.
    #[test]
    fn a_video_shows_its_poster_then_its_frames() {
        let node = NodeId::from_index(5).unwrap();
        let shown = ImageRef::Node(node);
        let mut images = Images::default();
        let poster = image("p.png", 1.0);
        images.by_url.insert(poster.key.clone(), loaded());
        images.by_node.insert(node, poster);
        // The poster is 4 x 2; the stream is 320 x 240.
        let size = |images: &Images| {
            images
                .size(&shown)
                .map(|s| (s.width.unwrap() as u32, s.height.unwrap() as u32))
        };
        assert_eq!(size(&images), Some((4, 2)));
        // The metadata and no frame yet, in poster mode: the poster's size
        // (nothing changes for the layout, the generation stays).
        assert!(!images.set_video(node, Some((320, 240)), true, None));
        assert_eq!(size(&images), Some((4, 2)));
        assert_eq!(images.pictures().generation(&shown), 0);
        assert!(!images.pictures().rounds_size(&shown));
        // `play()`: the frame, the stream's size: a new layout, a new image.
        let first = frame(320, 240);
        assert!(images.set_video(node, Some((320, 240)), false, Some(Arc::clone(&first))));
        assert_eq!(size(&images), Some((320, 240)));
        assert_eq!(images.pictures().generation(&shown), 1);
        assert!(images.pictures().rounds_size(&shown));
        assert!(images.shows_frame(node));
        assert_eq!(
            images
                .pictures()
                .image(&shown)
                .unwrap()
                .raster()
                .unwrap()
                .width(),
            320
        );
        // The same frame again: nothing changes. Another frame: the
        // generation goes up and the layout stays.
        assert!(!images.set_video(node, Some((320, 240)), false, Some(first)));
        assert_eq!(images.pictures().generation(&shown), 1);
        let id = images.pictures().image(&shown).unwrap().id();
        assert!(!images.set_video(node, Some((320, 240)), false, Some(frame(320, 240))));
        assert_eq!(images.pictures().generation(&shown), 2);
        assert_ne!(images.pictures().image(&shown).unwrap().id(), id);
        assert_eq!(images.media_generation, 2);
        // A frame without pixels (the video has no box): no image, and the
        // stream's size stays.
        assert!(images.set_video(node, Some((320, 240)), false, None));
        assert!(images.pictures().image(&shown).is_none());
        assert_eq!(size(&images), Some((320, 240)));
        // `load()`: the poster again, with its size.
        assert!(images.set_video(node, None, true, None));
        assert_eq!(size(&images), Some((4, 2)));
        assert!(images.pictures().image(&shown).is_some());
        assert!(!images.shows_frame(node));
        // The state is gone with the element: the poster's size, and the
        // layout is outdated only if something changed.
        assert!(!images.retain_videos(|_| false));
        assert!(images.no_videos());
    }

    /// A poster that did not load (`poster_mode` with no image) draws
    /// nothing, and the layout takes the stream's size when it has one.
    #[test]
    fn a_failed_poster_shows_nothing_and_the_stream_gives_the_size() {
        let node = NodeId::from_index(6).unwrap();
        let shown = ImageRef::Node(node);
        let mut images = Images::default();
        let poster = image("missing.png", 1.0);
        images.by_url.insert(poster.key.clone(), ImageState::Failed);
        images.by_node.insert(node, poster);
        assert!(images.set_video(node, Some((320, 240)), true, Some(frame(320, 240))));
        assert!(
            images.pictures().image(&shown).is_none(),
            "the frame stays hidden"
        );
        assert_eq!(images.size(&shown).unwrap().width, Some(320.0));
        assert!(!images.shows_frame(node));
    }

    fn image(name: &str, density: f32) -> SelectedImage {
        SelectedImage {
            key: ImageKey::no_cors(Url::parse(&format!("https://example.com/{name}")).unwrap()),
            density,
        }
    }

    fn loaded() -> ImageState {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"/>"#;
        let decoded = swb_paint::decode_with_type(svg, Some(swb_paint::SVG_MIME_TYPE)).unwrap();
        ImageState::Loaded(Arc::new(decoded))
    }

    fn current(images: &Images, node: NodeId) -> Option<&str> {
        images.by_node.get(&node).map(|i| i.key.url.path())
    }

    #[test]
    fn reselection_keeps_the_current_image_until_the_new_one_loads() {
        let node = NodeId::from_index(5).unwrap();
        let mut images = Images::default();
        let (a, b, c) = (image("a", 1.0), image("b", 2.0), image("c", 3.0));
        images.by_url.insert(a.key.clone(), loaded());
        images.by_node.insert(node, a.clone());
        // The same image: nothing to do.
        assert!(!images.reselect(node, a.clone(), false));
        // An unknown URL: load it; `a` stays until it arrives.
        assert!(images.reselect(node, b.clone(), false));
        assert!(!images.reselect(node, b.clone(), false));
        assert_eq!(current(&images, node), Some("/a"));
        images.by_url.insert(b.key.clone(), ImageState::Loading);
        images.load_ended(&a.key);
        assert_eq!(current(&images, node), Some("/a"));
        images.by_url.insert(b.key.clone(), loaded());
        images.load_ended(&b.key);
        assert_eq!(current(&images, node), Some("/b"));
        assert_eq!(images.by_node[&node].density, 2.0);
        // A failed load keeps the current image.
        assert!(images.reselect(node, c.clone(), false));
        images.by_url.insert(c.key.clone(), ImageState::Failed);
        images.load_ended(&c.key);
        assert_eq!(current(&images, node), Some("/b"));
        assert!(!images.reselect(node, c.clone(), false));
        assert_eq!(current(&images, node), Some("/b"));
        // A loaded image applies at once.
        assert!(!images.reselect(node, a.clone(), false));
        assert_eq!(current(&images, node), Some("/a"));
        assert!(images.pending.is_empty());
    }

    #[test]
    fn flipping_selections_do_not_grow_the_waiting_lists() {
        let node = NodeId::from_index(5).unwrap();
        let mut images = Images::default();
        let (a, b) = (image("a", 1.0), image("b", 2.0));
        images.by_url.insert(a.key.clone(), loaded());
        images.by_node.insert(node, a.clone());
        images.by_url.insert(b.key.clone(), ImageState::Loading);
        for _ in 0..100 {
            images.reselect(node, b.clone(), false);
            images.reselect(node, a.clone(), false);
        }
        assert_eq!(images.waiting.values().map(HashSet::len).sum::<usize>(), 1);
    }

    #[test]
    fn cancelled_loads_are_requested_again() {
        let node = NodeId::from_index(5).unwrap();
        let other = NodeId::from_index(6).unwrap();
        let mut images = Images::default();
        let (a, b) = (image("a", 1.0), image("b", 2.0));
        images.by_url.insert(a.key.clone(), loaded());
        images.by_node.insert(node, a.clone());
        // `other` shows `b`, which is loading; `node` waits for it.
        images.by_url.insert(b.key.clone(), ImageState::Loading);
        images.by_node.insert(other, b.clone());
        assert!(!images.reselect(node, b.clone(), false));
        // The request for `b` was cancelled.
        images.forget_cancelled(&HashSet::new());
        assert!(images.pending.is_empty() && images.waiting.is_empty());
        assert!(images.by_url.contains_key(&a.key));
        assert!(images.reselect(node, b.clone(), false));
        assert!(images.reselect(other, b.clone(), false));
        // A request that is in flight stays.
        images.by_url.insert(b.key.clone(), ImageState::Loading);
        images.forget_cancelled(&[&b.key].into_iter().collect());
        assert!(images.by_url.contains_key(&b.key));
        assert_eq!(current(&images, node), Some("/a"));
    }

    #[test]
    fn a_newer_selection_replaces_a_pending_one() {
        let node = NodeId::from_index(5).unwrap();
        let mut images = Images::default();
        let (a, b, c) = (image("a", 1.0), image("b", 2.0), image("c", 3.0));
        images.by_url.insert(a.key.clone(), loaded());
        images.by_node.insert(node, a.clone());
        assert!(images.reselect(node, b.clone(), false));
        images.by_url.insert(b.key.clone(), ImageState::Loading);
        assert!(images.reselect(node, c.clone(), false));
        images.by_url.insert(c.key.clone(), ImageState::Loading);
        // `b` arrives, but the element waits for `c` now.
        images.by_url.insert(b.key.clone(), loaded());
        images.load_ended(&b.key);
        assert_eq!(current(&images, node), Some("/a"));
        images.by_url.insert(c.key.clone(), loaded());
        images.load_ended(&c.key);
        assert_eq!(current(&images, node), Some("/c"));
        // An element without an image gets the new one at once.
        let other = NodeId::from_index(6).unwrap();
        assert!(images.reselect(other, image("d", 1.0), false));
        assert_eq!(current(&images, other), Some("/d"));
    }

    /// A raster image of 2 x 3 px (24 bytes decoded) in the state of a
    /// finished load.
    fn raster() -> (Vec<u8>, ImageState) {
        let png = swb_paint::Pixmap::new(2, 3).unwrap().encode_png().unwrap();
        let decoded = swb_paint::decode(&png).unwrap();
        (png, ImageState::Loaded(Arc::new(decoded)))
    }

    #[test]
    fn raster_images_of_frame_documents_share_a_budget() {
        let (png, _) = raster();
        let budget = ByteBudget::new(60);
        let mut first = Images::default();
        let mut second = Images::default();
        first.attach_budget(Arc::clone(&budget), Arc::default(), Arc::default());
        second.attach_budget(Arc::clone(&budget), Arc::default(), Arc::default());
        let urls: Vec<ImageKey> = ["a", "b", "c"]
            .iter()
            .map(|n| Url::parse(&format!("https://example.com/{n}.png")).unwrap())
            .map(ImageKey::no_cors)
            .collect();
        // Two images of 24 bytes fit in 60 bytes, a third does not (the
        // header check says so before the decode).
        assert!(!first.exceeds_budget(&png));
        first.by_url.insert(urls[0].clone(), raster().1);
        assert!(first.admit(&urls[0], 0));
        second.by_url.insert(urls[1].clone(), raster().1);
        assert!(second.admit(&urls[1], 0));
        assert_eq!(budget.used(), 48);
        assert!(second.exceeds_budget(&png));
        second.by_url.insert(urls[2].clone(), raster().1);
        assert!(!second.admit(&urls[2], 0));
        assert!(matches!(second.by_url[&urls[2]], ImageState::Failed));
        // The bytes return with the document's images.
        drop(first);
        assert_eq!(budget.used(), 24);
        assert!(!second.exceeds_budget(&png));
        // A document without a budget (the top-level one) is not limited.
        let mut top = Images::default();
        top.by_url.insert(urls[2].clone(), raster().1);
        assert!(top.admit(&urls[2], 0) && !top.exceeds_budget(&png));
    }

    /// An animated GIF of 4 x 2 px: a canvas of 32 bytes, an animation of 128 bytes.
    const ANIMATED: &[u8] = include_bytes!("../../paint/tests/data/animated/gif-timing.gif");

    fn animated_images(budget: &Arc<ByteBudget>) -> (Images, ImageKey) {
        let mut images = Images::default();
        images.attach_budget(Arc::clone(budget), Arc::default(), Arc::default());
        let url = ImageKey::no_cors(Url::parse("https://example.com/a.gif").unwrap());
        let decoded = swb_paint::decode(ANIMATED).unwrap();
        images
            .by_url
            .insert(url.clone(), ImageState::Loaded(Arc::new(decoded)));
        let animation = swb_paint::Animation::probe(ANIMATED).unwrap();
        images.start_animation(&url, animation, 0.0);
        (images, url)
    }

    #[test]
    fn an_animated_image_of_a_frame_document_costs_what_its_animation_holds() {
        let budget = ByteBudget::new(200);
        let (mut images, url) = animated_images(&budget);
        assert!(images.animated.has(&url));
        assert!(images.admit(&url, 0));
        assert_eq!(budget.used(), 128);
        assert!(images.animated.has(&url));
    }

    #[test]
    fn an_animated_image_that_does_not_fit_the_budget_fails_and_stops() {
        let budget = ByteBudget::new(100);
        let (mut images, url) = animated_images(&budget);
        assert!(images.animated.has(&url));
        // The canvas (32 bytes) fits, the animation (128 bytes) does not.
        assert!(!images.admit(&url, 0));
        assert!(matches!(images.by_url[&url], ImageState::Failed));
        assert!(!images.animated.has(&url));
        assert_eq!(images.animated.len(), 0);
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn svg_images_of_frame_documents_count_by_their_source() {
        let budget = ByteBudget::new(1000);
        let mut images = Images::default();
        images.attach_budget(Arc::clone(&budget), Arc::default(), Arc::default());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#;
        let decode = || {
            let image = swb_paint::decode_with_type(svg, Some("image/svg+xml")).unwrap();
            ImageState::Loaded(Arc::new(image))
        };
        let url = |n: &str| {
            ImageKey::no_cors(Url::parse(&format!("https://example.com/{n}.svg")).unwrap())
        };
        images.by_url.insert(url("a"), decode());
        assert!(images.admit(&url("a"), 100));
        assert_eq!(budget.used(), 100 * SVG_MEMORY_FACTOR);
        images.by_url.insert(url("b"), decode());
        assert!(!images.admit(&url("b"), 100));
        assert!(matches!(images.by_url[&url("b")], ImageState::Failed));
    }
}
