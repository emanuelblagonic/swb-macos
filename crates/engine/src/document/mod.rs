//! The state of one document (ADR 0028 section 2): the DOM and its parser,
//! the stylesheets and the stylist, the styles, the layout and the display
//! list, the subresources (images, web fonts), the form controls, the
//! scroll offsets, the selection and the element states.
//!
//! [`crate::Page`] owns it in a box. A script runtime will hold the box for
//! the length of a task (feature 4c), so `DocumentState` is `'static` and
//! does not borrow from the page: it shares the page's loader through an
//! `Rc`, keeps a copy of the viewport, and the methods that lay out or
//! paint take the font context as an argument.
//!
//! Changes of the DOM go through the change functions of `swb_dom`, which
//! record them in the document's journal. [`DocumentState::process_changes`]
//! drains the journal (`changes.rs`): it starts the loads of inserted
//! elements, drops the sheets of removed `style` and `link` elements, and
//! marks the style or the stylist dirty. Style and layout run on demand,
//! when a frame or a query needs them (`pipeline.rs`). Data derived from the
//! DOM records the DOM generation it was built for (`derived.rs`).
//!
//! Files: `changes.rs` (the journal drain and resource discovery),
//! `derived.rs` (generation-keyed caches), `loads.rs` (subresource loads
//! and their completions, image sources, web fonts), `scripts.rs` (the
//! fetches of the scripts of script elements, the style sheets that block
//! scripts), `pipeline.rs` (style, layout, display list, raster),
//! `queries.rs` (geometry, scrolling, hit testing, rendered text),
//! `resolved.rs` (`getComputedStyle` and the layout flush of a script
//! task), `cssom.rs` (the style sheets of scripts: `document.styleSheets`,
//! `sheet`), `frames.rs` (the `iframe` changes for the page's frame tree,
//! the frame viewports, the declarative refresh, the requests of
//! subresources with the document's loader client), `top_layer.rs` (the
//! host of the popover algorithms for documents without scripts).

mod adopted_sheets;
mod animations;
mod api_fetches;
mod blobs;
pub(crate) mod canvas_hooks;
mod canvases;
mod changes;
mod cssom;
mod derived;
mod document_styles;
mod element_events;
mod find;
mod fonts_api;
mod frame_damage;
pub(crate) mod frames;
mod geometry;
mod history_api;
mod image_animations;
mod imports;
mod inner_text;
mod layers;
mod lazy;
mod loads;
mod media;
mod media_controls;
mod moving;
pub use frame_damage::FrameDamage;
pub use layers::PageLayers;
pub use moving::MovingPage;
pub(crate) mod fullscreen;
#[cfg(debug_assertions)]
mod paint_check;
mod paint_stamp;
mod pipeline;
pub(crate) mod pointer_capture;
pub(crate) mod pointer_lock;
pub(crate) mod preload;
mod queries;
pub(crate) mod reclaim;
mod resolved;
mod resource_entries;
#[cfg(debug_assertions)]
pub(crate) mod restyle_check;
mod script_actions;
mod script_fonts;
mod script_forms;
mod script_validity;
mod script_view;
mod scripts;
mod scroll_timelines;
mod scrolling;
mod shadow_styles;
mod smil;
#[cfg(test)]
mod tests;
pub(crate) mod top_layer;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use encoding_rs::Encoding;
use swb_dom::{Document, HtmlParser, NodeId, ParseStep, TextPosition, WrittenStep};
use swb_layout::{FragmentTree, Point, Size};
use swb_net::{ByteBudget, ClientId, Loader, Origin, Url};
use swb_paint::DisplayList;
use swb_style::{ElementStates, StyleMap, Stylist};

use api_fetches::ApiFetches;

use crate::forms::Forms;
use crate::page::{FlushCounters, StageTimings};
use crate::resources::{Images, Requests, ScriptFetches, Sheets};
use crate::scrollers::Scrollers;
use crate::selection::{Selection, TreeOrder};
use crate::web_fonts::WebFonts;
use swb_dom::LiveRange;

pub(crate) use blobs::Blobs;
pub(crate) use derived::Derived;
pub(crate) use history_api::{HistoryInfo, StateChange};
pub(crate) use media::MediaGeometry;
pub(crate) use paint_stamp::PaintStamp;
pub(crate) use pipeline::Rendering;
pub use queries::ElementScroll;
pub(crate) use queries::{indicated, rendered_test};
pub(crate) use script_actions::{
    LinkDownload, MAX_DOWNLOADS, MAX_PENDING_TRAVERSALS, ScriptNavigation, ScriptRequests,
};
pub(crate) use script_fonts::ScriptFaces;
pub(crate) use scripts::{decode_script, script_type_is_refused};

/// What the document knows of its viewport: the page sets it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// The viewport size in CSS px.
    pub(crate) viewport: Size,
    /// The device pixel ratio (the desktop's scale times the zoom).
    pub(crate) scale: f32,
    /// The page zoom (1 is 100 %): the window's size in CSS px at zoom 1
    /// is the viewport times this.
    pub(crate) zoom: f32,
    /// True to draw overlay scroll indicators (the GUI).
    pub(crate) indicators: bool,
    /// `prefers-color-scheme` (light unless an embedder sets it).
    pub(crate) color_scheme: swb_css::ColorScheme,
}

impl View {
    /// The view of a window at zoom 1, with no scroll indicators and the light
    /// color scheme.
    pub(crate) fn new(viewport: Size, scale: f32) -> View {
        View {
            viewport,
            scale,
            zoom: 1.0,
            indicators: false,
            color_scheme: swb_css::ColorScheme::Light,
        }
    }
}

/// The layout products that a pending targeted restyle may put back
/// (ADR 0042 section 6).
pub(crate) struct KeptLayout {
    pub(crate) fragments: Option<FragmentTree>,
    pub(crate) display_list: Option<Arc<DisplayList>>,
    pub(crate) used_boxes: Option<(u64, resolved::BoxIndex)>,
    pub(crate) geometry: Option<(u64, geometry::GeometryIndex)>,
    pub(crate) client_rects: Option<geometry::RectIndex>,
    pub(crate) svg_geometry: Option<(u64, NodeId, geometry::SvgGeometry)>,
}

/// Where to scroll after each layout until the document is loaded.
#[derive(Clone, Debug)]
pub(crate) enum ScrollTarget {
    Fragment(String),
    Position(Point),
}

/// What a new document starts with.
pub(crate) struct DocumentInit {
    /// The policy of the requests; the constructor already starts some.
    pub(crate) referrer_policy: swb_net::ReferrerPolicy,
    /// The DOM: complete (parsed without pauses), or new and empty with
    /// `parser` set.
    pub(crate) dom: Document,
    /// The parser of a parse in steps (JavaScript on).
    pub(crate) parser: Option<HtmlParser>,
    /// The document URL.
    pub(crate) url: Url,
    /// The character encoding (forms submit in it).
    pub(crate) encoding: &'static Encoding,
    /// The content type (`text/html`; `text/plain` and `image/png` for the
    /// generated documents of other types).
    pub(crate) content_type: String,
    /// Images that are already loaded (an image document).
    pub(crate) images: Images,
    /// The page's loader.
    pub(crate) loader: Rc<Loader>,
    /// The page clock.
    pub(crate) clock: swb_web::PageClock,
    /// The page's Web Storage.
    pub(crate) storage: swb_web::PageStorage,
    /// The viewport.
    pub(crate) view: View,
    /// Where to scroll after the first layout.
    pub(crate) scroll_target: Option<ScrollTarget>,
    /// The time of the parse of a complete DOM (a parse in steps measures
    /// itself).
    pub(crate) parse: Duration,
    /// The loader client of the document (ADR 0031 section 3).
    pub(crate) client: ClientId,
    /// The origin when it is not the URL's: the parent's for `about:blank`
    /// and `about:srcdoc` frame documents, an opaque one in a sandbox.
    pub(crate) origin: Option<Origin>,
    /// The site for cookies of a frame document's requests; `None` for the
    /// top-level document.
    pub(crate) site_for_cookies: Option<Origin>,
    /// True for a frame document (not the top-level document).
    pub(crate) frame: bool,
    /// The fallback base URL of an `about:blank` or `about:srcdoc` frame
    /// document: the base URL of its creator (HTML "fallback base URL").
    /// `None`: the document URL.
    pub(crate) fallback_base: Option<Url>,
    /// The URL of the cookies and the storage of an `about:blank` or
    /// `about:srcdoc` frame document with its creator's origin: its creator's
    /// (measured, case `scripted-about-frame-state`). `None`: the document URL.
    pub(crate) creator_url: Option<Url>,
    /// The page's budget for the style sheets of frame documents; `None`
    /// for the top-level document.
    pub(crate) style_budget: Option<Arc<ByteBudget>>,
    /// The page's budget for the response bodies that the workers read for
    /// frame documents and the page has not taken yet; `None` for the
    /// top-level document.
    pub(crate) body_budget: Option<Arc<ByteBudget>>,
    /// The Blob URLs that the document can load.
    pub(crate) blobs: Blobs,
    /// The page's budget for the fonts of frame documents; `None` for the
    /// top-level document.
    pub(crate) font_budget: Option<Arc<ByteBudget>>,
    /// The page's font context while a task runs.
    pub(crate) fonts: Rc<crate::frames::registry::LentFonts>,
    /// The nodes that the budget for frame documents has room for; `None`
    /// for the top-level document.
    pub(crate) node_room: Option<Rc<Cell<usize>>>,
    /// The page's animation setting (`--animations`, ADR 0044 section 10)
    /// and the page time of the document's time origin.
    pub(crate) animations: AnimationSetting,
    /// What the media elements of the page share (the bound on open
    /// pipelines).
    pub(crate) media: crate::media::MediaContext,
}

/// The animation setting of a new document: on or off, the page time of
/// its time origin (the document timeline's zero) and the page's room for
/// animation records.
#[derive(Clone, Debug)]
pub(crate) struct AnimationSetting {
    /// False for `--animations off`.
    pub(crate) enabled: bool,
    /// The page time of the time origin.
    pub(crate) origin: f64,
    /// The animation records that the page's documents have room for
    /// (`None`: the document has the limit alone).
    pub(crate) room: Option<swb_style::animation::RecordRoom>,
}

impl AnimationSetting {
    /// The animations of a new document: none, with its time origin.
    fn records(&self) -> swb_style::animation::DocumentAnimations {
        match &self.room {
            Some(room) => {
                swb_style::animation::DocumentAnimations::with_room(self.origin, Rc::clone(room))
            }
            None => swb_style::animation::DocumentAnimations::new(self.origin),
        }
    }
}

impl Default for AnimationSetting {
    fn default() -> Self {
        AnimationSetting {
            enabled: true,
            origin: 0.0,
            room: None,
        }
    }
}

/// The states of form controls that selectors see.
type ControlStates = Arc<std::collections::HashMap<NodeId, swb_css::ElementState>>;

/// The state of one document. See the module documentation.
pub struct DocumentState {
    pub(crate) dom: Document,
    /// The parser while a parse in steps goes on.
    pub(crate) parser: Option<HtmlParser>,
    pub(crate) loader: Rc<Loader>,
    /// The page clock, for the start times of the loads.
    clock: swb_web::PageClock,
    /// The loads that have no resource timing entry yet.
    resource_timings: resource_entries::ResourceTimings,
    /// The loader client of the document: its requests carry it, and the
    /// page hands their completions to this document.
    pub(crate) client: ClientId,
    /// The origin of the document if it is not the origin of its URL
    /// ([`DocumentInit::origin`]).
    origin_override: Option<Origin>,
    /// [`DocumentInit::creator_url`].
    creator_url: Option<Url>,
    /// The site for cookies of the document's requests (frames).
    pub(crate) site_for_cookies: Option<Origin>,
    /// True for a frame document. Its `@font-face` faces are its own
    /// ([`DocumentState::with_own_fonts`]).
    pub(crate) frame: bool,
    /// True for a frame document whose sandbox has no `allow-same-origin`: its
    /// origin is opaque because of the sandbox, not because of its URL (`file:`,
    /// `data:`).
    pub(crate) sandboxed_origin: bool,
    /// The partition of the document's storage key (`FirstParty` for the top-level
    /// document).
    pub(crate) storage_partition: swb_web::StoragePartition,
    /// `document.referrer`: empty for the top-level document.
    pub(crate) referrer: String,
    /// The frame of the document ([`crate::FrameId::TOP`] for the top-level
    /// document).
    pub(crate) frame_id: crate::frames::FrameId,
    /// True when the document left its frame and stays only for the scripts
    /// that hold its nodes (ADR 0031 section 5): it starts nothing and has no
    /// layout.
    pub(crate) retired: bool,
    /// See [`DocumentInit::node_room`].
    node_room: Option<Rc<Cell<usize>>>,
    /// The content box of each `iframe` element at a layout serial.
    frame_box_cache: Option<(u64, std::collections::HashMap<NodeId, Size>)>,
    /// The `iframe` elements that the drain saw change, for the page.
    pub(crate) frame_changes: frames::FrameChanges,
    /// The page's Web Storage (`localStorage`, `sessionStorage`).
    storage: swb_web::PageStorage,
    /// The running requests of the document's subresources.
    pub(crate) requests: Requests,
    /// The fetches of the scripts of script elements: the queue beyond the
    /// limit and the arrived scripts that wait for the runtime.
    pub(crate) script_fetches: ScriptFetches,
    /// The preloads, and the downloads that requests share.
    pub(crate) preloads: preload::Preloads,
    /// The `fetch()` calls of scripts (they do not delay the load event).
    pub(crate) api_fetches: ApiFetches,
    /// What starts the workers of the page; `None` for a document without a page.
    pub(crate) workers: Option<Arc<crate::workers::WorkerPool>>,
    /// The `load` and `error` events of images and style sheets that wait
    /// for the script runtime.
    pub(crate) element_events: element_events::ElementEvents,
    /// The `video` and `audio` elements that load or have loaded (M14
    /// feature 6a).
    pub(crate) media: crate::media::Media,
    /// The `<canvas>` elements with a 2D context (ADR 0051).
    pub(crate) canvases: canvases::Canvases,
    /// True while the journal drain processes a step of the parser: the
    /// style sheets that it finds block scripts.
    parser_drain: bool,
    /// The `link rel=modulepreload` elements that the parser inserted and
    /// that the page has not taken yet (`take_parser_links`).
    parser_links: Vec<NodeId>,
    /// The document URL.
    pub(crate) url: Url,
    /// The URL that a `base` element and the base URL resolve against: the
    /// document URL, or the creator's base URL for `about:` documents.
    pub(crate) base_fallback: Url,
    /// See [`DocumentInit::style_budget`].
    pub(crate) style_budget: Option<Arc<ByteBudget>>,
    /// The policy of the response, or of the creator of a document without one.
    pub(crate) referrer_policy: swb_net::ReferrerPolicy,
    /// The URLs of the external style sheets, for the referrer of their requests.
    pub(crate) css_sources: crate::referrer::CssSources,
    pub(super) imports: imports::ImportLoads,
    /// The declarative refresh that the document had when its refresh was armed, or at the
    /// last change of a `meta` element.
    pub(crate) refresh_seen: Option<frames::Refresh>,
    /// A refresh that a script made by inserting or changing a `meta` element; the page takes
    /// it and arms its timer.
    pub(crate) refresh_update: Option<frames::Refresh>,
    /// The value of the `Refresh` header of the response, if it has one.
    pub(crate) refresh_header: Option<String>,
    /// The dialogs of the page; `None` if a sandbox forbids them.
    pub(crate) dialogs: Option<Rc<crate::dialogs::Dialogs>>,
    /// See [`DocumentInit::body_budget`].
    pub(crate) body_budget: Option<Arc<ByteBudget>>,
    /// The Blob URLs that the document can load ([`blobs`]).
    pub(crate) blobs: Blobs,
    pub(crate) encoding: &'static Encoding,
    /// The content type of the response (`document.contentType`).
    content_type: String,
    /// The document base URL; [`DocumentState::process_changes`] keeps it
    /// current.
    pub(crate) base_url: Derived<Url>,
    /// The document title; kept current as the base URL.
    title: Derived<String>,
    /// The state of the form controls; rebuilt by generation
    /// ([`DocumentState::refresh_forms`]).
    pub(crate) forms: Derived<Forms>,
    /// What scripts wrote to controls that have no state in `forms`.
    pub(crate) seeds: crate::forms::Seeds,
    /// The work of the task for groups of radio buttons (see `MAX_RADIO_WORK`).
    pub(crate) radio_work: usize,
    /// The custom validity messages of the controls and the cache of
    /// `pattern` matches (constraint validation).
    pub(crate) validity: crate::forms::ValidityCx,
    /// True if a script changed the state of a control: the element
    /// states of the controls (`:checked`, `:valid`, ...) are outdated.
    pub(crate) controls_stale: bool,
    /// The states of the controls of the last tree outside the window's document that a
    /// selector asked for: the generation of the DOM, the root and the states.
    detached_states: Option<(u64, NodeId, ControlStates)>,
    /// The bytes of the values that scripts wrote to text fields and text
    /// areas (in the states and in the seeds); a budget of the document.
    pub(crate) control_bytes: usize,
    /// The inputs whose `indeterminate` property a script set to true.
    pub(crate) indeterminate: std::collections::HashSet<NodeId>,
    /// The tree order of the nodes, for the selection; built when needed.
    tree_order: Derived<TreeOrder>,
    /// The author stylesheets, in tree order of their owner elements.
    pub(crate) sheets: Sheets,
    /// The estimated size of the style data that scripts made (the sheets of
    /// their `style` elements, their rules); bounded (ADR 0028 section 16).
    pub(crate) style_memory: swb_style::cssom::sheet::StyleMemory,
    /// The adopted style sheets of the document and its shadow roots
    /// (`adoptedStyleSheets`, ADR 0036 section 6).
    pub(crate) adopted: adopted_sheets::AdoptedSheets,
    /// The number of the last stylesheet load (each load has its own, so
    /// that a stale response is ignored).
    pub(crate) sheet_serial: u64,
    pub(crate) images: Images,
    /// The images whose load waits for the viewport (`loading=lazy`).
    pub(crate) lazy: lazy::LazyImages,
    /// The web fonts of the document (`@font-face`) and their files.
    pub(crate) web_fonts: WebFonts,
    pub(crate) view: View,
    /// The scroll position of the viewport in CSS px.
    pub(crate) scroll: Point,
    pub(crate) pending_scroll: Option<ScrollTarget>,
    /// The scroll containers and their scroll offsets.
    pub(crate) scrollers: Scrollers,
    /// The element states that selectors see (hover, focus, form control
    /// states, ...).
    pub(crate) states: ElementStates,
    /// True while the last input that moved the focus or pressed a key was
    /// the keyboard, or there was none: a script's `focus()` then matches
    /// `:focus-visible`. A mouse press that moves the focus to an element
    /// clears it, a key sets it (Chromium 148, measured in
    /// `tools/probes/web-small-gaps.json`, cases `fv-*`).
    pub(crate) keyboard_modality: bool,
    /// The `iframe` element that holds the focus through its frame
    /// (`document.activeElement`); the page sets it (ADR 0031 section 8).
    pub(crate) frame_focus: Option<NodeId>,
    /// True while the window does not have the focus: Tab left the page,
    /// or the frame that held the focus is gone; the page keeps it
    /// (`document.hasFocus()`).
    pub(crate) window_blurred: bool,
    /// When the document's window last got a user's activation
    /// (`navigator.userActivation`; the page sets it, see
    /// [`Page::note_activation`](crate::Page)).
    pub(crate) user_activation: Option<f64>,
    /// The number of that activation in the page's log
    /// (`crate::frames::ActivationLog`).
    pub(crate) activation_seq: u64,
    /// The page's activation log, shared with the other documents: a
    /// consumption (a fullscreen request) takes the transient activation
    /// of every window at once; the sticky activation stays. A document made
    /// outside a page has a log of its own.
    pub(crate) activations: Rc<crate::frames::ActivationLog>,
    /// The Fullscreen API work of the document: the queued requests and exits
    /// (`fullscreen.rs`).
    pub(crate) fullscreen: fullscreen::FullscreenWork,
    /// The Pointer Lock API state of the document: the locked element and
    /// the queued requests and exits (`pointer_lock.rs`).
    pub(crate) pointer_lock: pointer_lock::PointerLockWork,
    /// The document may use the Fullscreen API (`document.fullscreenEnabled`;
    /// the page sets it: true for the top-level document, the permissions
    /// policy for a frame).
    pub(crate) fullscreen_allowed: bool,
    /// The document is displayed fullscreen (`display-mode: fullscreen`);
    /// the page sets it from the top-level document's fullscreen stack.
    pub(crate) display_fullscreen: bool,
    /// The DOM's selection generation and the visible page selection that
    /// `display_list` shows (ADR 0039 section 3: a script's change of the
    /// selection rebuilds the list).
    pub(crate) display_selection: (u64, Option<LiveRange>),
    /// The caret of editable content that [`DocumentState::display_list`]
    /// shows.
    pub(crate) display_caret: Option<crate::editing::CaretPoint>,
    /// The arrow of a number field that the display list shows as hovered or pressed.
    pub(crate) shown_arrow: Option<(NodeId, swb_paint::SpinState)>,
    /// The editor of editable content (ADR 0073).
    pub(crate) editor: crate::editing::Editor,
    pub(crate) stylist: Option<Stylist>,
    /// The scoped stylists inside `stylist`, by the sheets that they are of.
    shadow_scopes: shadow_styles::ShadowScopes,
    /// The document's sheets whose rules are in `stylist`, in its order.
    styled_sheets: Vec<document_styles::StyledSheet>,
    /// True if the document's sheets changed since `stylist` was made or
    /// brought up to date ([`DocumentState::invalidate_document_sheets`]).
    sheets_dirty: bool,
    /// The registered custom properties of the last stylist.
    last_registry: swb_style::LastRegistry,
    /// True if the sheets of shadow trees changed since `stylist` was made or
    /// brought up to date ([`DocumentState::invalidate_shadow_sheets`]).
    scopes_dirty: bool,
    /// The CSS animations of the document and its timeline (ADR 0044
    /// section 1). A cell: the style passes update the records while they
    /// read the stylist and the DOM.
    pub(crate) animations: RefCell<swb_style::animation::DocumentAnimations>,
    /// False for `--animations off` (ADR 0044 section 10): the stylist
    /// resets the `animation-*` and `transition-*` longhands.
    pub(crate) animations_enabled: bool,
    /// What the visibility test of the animations last saw (the display
    /// list serial, the viewport scroll offset and size; ADR 0044 section
    /// 8): it runs again when one of them changes.
    pub(crate) animation_visibility: Option<(u64, Point, Size)>,
    /// What the painted flag of the videos last saw (`media.rs`): it runs
    /// again when one of these changes.
    media_visibility: Option<media::VisibilityKey>,
    /// False for a frame document that its parent does not show (its frame
    /// lies outside the parent's viewport or the parent is not shown):
    /// its videos convert no frames. The page sets it (ADR 0047 "Implementation
    /// notes (M14 feature 7b)").
    media_shown: bool,
    /// The walks of the fragment tree for the window test of the videos
    /// (`media.rs`; tests).
    media_window_walks: Cell<u64>,
    /// The owners of the composited groups of the display list (ADR 0044
    /// section 19): the running animations of `transform` and `opacity`
    /// when the list was built. A change drops the list.
    pub(crate) list_composited: std::collections::HashSet<swb_style::animation::AnimationOwner>,
    pub(crate) styles: Option<StyleMap>,
    /// The styles before the DOM changes in `dom_changes`, kept from the
    /// drain that made `styles` dirty until the next style computation
    /// (ADR 0042 section 3).
    pub(crate) stale_styles: Option<StyleMap>,
    /// The owners of animations whose values changed since `stale_styles`
    /// and that a read of a single style took from the animations: the next
    /// targeted restyle restyles them.
    pub(crate) owed_marks: std::collections::BTreeSet<NodeId>,
    /// The DOM changes since `stale_styles` were computed.
    pub(crate) dom_changes: swb_style::DomChanges,
    /// True if something other than a recorded DOM change made the styles
    /// dirty since `stale_styles` (a sheet, `:defined`, a shadow tree, the
    /// view): the next computation is a full restyle.
    pub(crate) styles_full: bool,
    /// The layout and the display list of `stale_styles`, set aside while
    /// only attributes that the style system alone reads changed (ADR 0042
    /// section 6): the targeted restyle puts them back if no style changed.
    pub(crate) kept_layout: Option<Box<KeptLayout>>,
    /// The content boxes of the query containers in the last layout, for
    /// the next style pass (ADR 0038).
    pub(crate) container_sizes: swb_style::ContainerSizes,
    /// True if a script changed the focus and the styles that depend on
    /// `:focus` are outdated: the next style flush computes them again.
    pub(crate) styles_stale: bool,
    /// The pending capture target of scripts' `setPointerCapture()` and the buttons that
    /// decide whether a request counts (`pointer_capture.rs`).
    pub(crate) pointer_capture: pointer_capture::PointerCapture,
    /// The element states that `styles` were computed with: a restyle after
    /// state changes starts from them (ADR 0041 section 5).
    pub(crate) style_states: ElementStates,
    /// What scripts asked for during the task (navigation, scrolling).
    pub(crate) script_requests: ScriptRequests,
    /// The session history as scripts see it; the page keeps it current.
    pub(crate) history: HistoryInfo,
    /// How the document was reached and what the response was, for the
    /// navigation entry of the performance timeline (feature 8a2).
    pub(crate) navigation: swb_web::NavigationInfo,
    /// The text control that the user edited since its last `change` event
    /// (or since it got the focus), with its value before the first edit.
    /// `change` fires when the control commits, if the value differs.
    pub(crate) commit_baseline: Option<(NodeId, String)>,
    pub(crate) fragments: Option<FragmentTree>,
    /// What the last layout kept for the next one (ADR 0190).
    pub(crate) layout_memory: swb_layout::LayoutMemory,
    /// True if `fragments` went through a paint-only refresh since its
    /// layout and the check mode (debug builds) has not compared it with a
    /// full layout yet (`paint_check.rs`).
    pub(crate) paint_refreshed: bool,
    /// True if images arrived since the last layout flush: the layout may be
    /// outdated (`DocumentState::check_arrived_images`).
    pub(crate) images_arrived: bool,
    /// Counts the layouts: a cache of data derived from the fragments is
    /// valid while this stays the same.
    pub(crate) layout_serial: u64,
    /// Grows with each computation of the styles, also of some elements.
    pub(super) styles_serial: u64,
    /// A script read the layout since a task last took this flag
    /// (`DocumentState::script_focus_fixup_due`): the focus fixup rule
    /// follows such a read.
    pub(crate) script_layout: bool,
    pub(crate) display_list: Option<Arc<DisplayList>>,
    /// The serial of `display_list` (`paint_stamp.rs`).
    list_serial: u64,
    /// What the last frame of the document drew, for the damage of the next
    /// one (`frame_damage.rs`).
    last_frame: Option<Box<frame_damage::LastFrame>>,
    /// The number of the document for the layers of a window (`layers.rs`); 0
    /// until it is drawn there.
    layers_id: u64,
    /// [`swb_paint::transform_ends`] of `display_list`, for a frame document
    /// (the rasterizer of its parent uses it; the top-level document's list
    /// gets it in each rasterization).
    pub(crate) list_ends: Vec<usize>,
    /// The page's supported color schemes (the `color-scheme` meta element)
    /// at a DOM generation, for a frame document.
    page_color_schemes: Option<(u64, Option<Arc<str>>)>,
    pub(crate) timings: StageTimings,
    /// The style and layout runs of the document.
    pub(crate) flushes: FlushCounters,
    /// True while a query of a script flushes style or layout (the runs
    /// count as forced).
    pub(crate) in_query: bool,
    /// The styles of single elements and their ancestors, computed for
    /// queries while `styles` is `None` (ADR 0028 section 9); dropped with
    /// the styles and at each change of the element states.
    pub(crate) element_styles: std::collections::HashMap<NodeId, Arc<swb_style::ComputedStyle>>,
    /// The styles of elements that the queries of scripts computed since
    /// the last style pass (their chains, without the part below a
    /// `display: none` element): the before-change styles of the next style
    /// change event for CSS transitions (ADR 0044 section 3). Unlike
    /// `element_styles`, they stay across DOM changes until a style pass
    /// takes them.
    pub(crate) queried_styles: std::collections::HashMap<NodeId, Arc<swb_style::ComputedStyle>>,
    /// The styles of pseudo-elements that `getComputedStyle` asked for
    /// (also those without a box); dropped with `element_styles`.
    pub(crate) pseudo_styles:
        std::collections::HashMap<(NodeId, swb_style::PseudoKind), Arc<swb_style::ComputedStyle>>,
    /// The used boxes of the layout with the serial, built at the first
    /// query of a resolved value that needs them (`resolved.rs`).
    pub(crate) used_boxes: Option<(u64, resolved::BoxIndex)>,
    /// The boxes of the elements of the layout with the serial, for the
    /// geometry of scripts (`geometry.rs`), built at the first query.
    pub(crate) geometry: Option<(u64, geometry::GeometryIndex)>,
    /// The client rectangles of the elements at a scroll state, built at
    /// the first query (`geometry.rs`).
    pub(crate) client_rects: Option<geometry::RectIndex>,
    /// `getBBox` and `getTotalLength` of the elements of one outer `<svg>`
    /// in the layout with the serial, built at the first query
    /// (`geometry.rs`).
    pub(crate) svg_geometry: Option<(u64, NodeId, geometry::SvgGeometry)>,
    /// The timelines of the animations that follow a scroll offset
    /// (`scroll_timelines.rs`).
    scroll_timelines: scroll_timelines::ScrollTimelines,
    /// The elements (the document for the viewport) that scrolled since
    /// the page last fired `scroll` events, in the order they scrolled.
    pub(crate) scrolled: Vec<NodeId>,
    /// The scrolls that move over some frames, and the `scrollend` events
    /// that wait (`scroll_animation.rs`, `scrolling.rs`).
    pub(crate) scroll_animations: crate::scroll_animation::ScrollAnimations,
    /// When the document last looked for nodes that nothing reaches (`reclaim.rs`).
    pub(crate) reclaim: reclaim::ReclaimState,
    /// The time of the rendering update that runs now (set by the page
    /// while it runs the steps of an update): a smooth scroll that a script
    /// starts in an animation frame callback starts at this time.
    pub(crate) frame_time: Option<f64>,
    /// The page's font context while a script task runs (ADR 0028 section 2):
    /// the layout flushes of queries use it. All documents of the page share
    /// this cell.
    pub(crate) lent_fonts: Rc<crate::frames::registry::LentFonts>,
    /// The DOM generation at the last drain of the journal.
    drained: Option<u64>,
    /// The loads that the document started, for the tests of resource
    /// discovery.
    #[cfg(test)]
    pub(crate) load_log: Vec<String>,
    /// The number of walks of the whole document (incomplete journals).
    #[cfg(test)]
    pub(crate) walks: usize,
}

impl DocumentState {
    /// Creates the state of a new document and processes its DOM: a
    /// complete DOM is walked once (its journal is incomplete). A parse in
    /// steps has not started: the script runtime drives it
    /// ([`swb_web::EngineHost::parse_step`]), or, without one, the page
    /// runs it to the end ([`DocumentState::run_parser`]). The
    /// subresources start to load.
    #[allow(clippy::too_many_lines)] // One line per field of the state.
    pub(crate) fn new(init: DocumentInit) -> DocumentState {
        let url = init.url;
        let base_fallback = init.fallback_base.unwrap_or_else(|| url.clone());
        let mut doc = DocumentState {
            dom: init.dom,
            parser: init.parser,
            loader: init.loader,
            clock: init.clock,
            resource_timings: resource_entries::ResourceTimings::default(),
            workers: None,
            client: init.client,
            origin_override: init.origin,
            creator_url: init.creator_url,
            site_for_cookies: init.site_for_cookies,
            frame: init.frame,
            sandboxed_origin: false,
            storage_partition: swb_web::StoragePartition::FirstParty,
            referrer: String::new(),
            frame_id: crate::frames::FrameId::TOP,
            retired: false,
            node_room: init.node_room,
            frame_box_cache: None,
            frame_changes: frames::FrameChanges::default(),
            storage: init.storage,
            requests: Requests::default(),
            script_fetches: ScriptFetches::default(),
            preloads: preload::Preloads::default(),
            api_fetches: ApiFetches::default(),
            element_events: element_events::ElementEvents::default(),
            media: crate::media::Media::new(init.media),
            canvases: canvases::Canvases::default(),
            parser_drain: false,
            parser_links: Vec::new(),
            base_url: Derived::new(base_fallback.clone()),
            base_fallback,
            style_budget: init.style_budget,
            dialogs: None,
            referrer_policy: init.referrer_policy,
            css_sources: crate::referrer::CssSources::default(),
            imports: imports::ImportLoads::default(),
            refresh_seen: None,
            refresh_update: None,
            refresh_header: None,
            body_budget: init.body_budget,
            blobs: init.blobs,
            url,
            encoding: init.encoding,
            content_type: init.content_type,
            title: Derived::new(String::new()),
            forms: Derived::new(Forms::default()),
            seeds: crate::forms::Seeds::default(),
            radio_work: 0,
            validity: crate::forms::ValidityCx::default(),
            controls_stale: false,
            detached_states: None,
            control_bytes: 0,
            indeterminate: std::collections::HashSet::new(),
            tree_order: Derived::new(TreeOrder::default()),
            sheets: Sheets::default(),
            style_memory: swb_style::cssom::sheet::StyleMemory::default(),
            adopted: adopted_sheets::AdoptedSheets::default(),
            sheet_serial: 0,
            images: init.images,
            lazy: lazy::LazyImages::default(),
            web_fonts: WebFonts::with_budget(init.font_budget),
            view: init.view,
            scroll: Point::default(),
            pending_scroll: init.scroll_target,
            scrollers: Scrollers::default(),
            states: ElementStates::default(),
            keyboard_modality: true,
            frame_focus: None,
            window_blurred: false,
            user_activation: None,
            activation_seq: 0,
            activations: Rc::default(),
            fullscreen: fullscreen::FullscreenWork::default(),
            pointer_lock: pointer_lock::PointerLockWork::default(),
            fullscreen_allowed: !init.frame,
            display_fullscreen: false,
            display_selection: (0, None),
            display_caret: None,
            shown_arrow: None,
            editor: crate::editing::Editor::default(),
            stylist: None,
            shadow_scopes: shadow_styles::ShadowScopes::default(),
            styled_sheets: Vec::new(),
            sheets_dirty: false,
            last_registry: swb_style::LastRegistry::default(),
            scopes_dirty: false,
            animations: RefCell::new(init.animations.records()),
            animations_enabled: init.animations.enabled,
            animation_visibility: None,
            media_visibility: None,
            media_shown: true,
            media_window_walks: Cell::new(0),
            list_composited: std::collections::HashSet::new(),
            styles: None,
            stale_styles: None,
            owed_marks: std::collections::BTreeSet::new(),
            dom_changes: swb_style::DomChanges::default(),
            styles_full: false,
            kept_layout: None,
            container_sizes: swb_style::ContainerSizes::new(),
            styles_stale: false,
            pointer_capture: pointer_capture::PointerCapture::default(),
            style_states: ElementStates::default(),
            script_requests: ScriptRequests::default(),
            history: HistoryInfo::default(),
            navigation: swb_web::NavigationInfo::default(),
            commit_baseline: None,
            fragments: None,
            layout_memory: swb_layout::LayoutMemory::default(),
            paint_refreshed: false,
            images_arrived: false,
            layout_serial: 0,
            styles_serial: 0,
            script_layout: false,
            display_list: None,
            list_serial: 0,
            last_frame: None,
            layers_id: 0,
            list_ends: Vec::new(),
            page_color_schemes: None,
            timings: StageTimings {
                parse: init.parse,
                ..StageTimings::default()
            },
            flushes: FlushCounters::default(),
            in_query: false,
            element_styles: std::collections::HashMap::new(),
            queried_styles: std::collections::HashMap::new(),
            pseudo_styles: std::collections::HashMap::new(),
            used_boxes: None,
            geometry: None,
            client_rects: None,
            svg_geometry: None,
            scroll_timelines: scroll_timelines::ScrollTimelines::default(),
            scrolled: Vec::new(),
            scroll_animations: crate::scroll_animation::ScrollAnimations::default(),
            reclaim: reclaim::ReclaimState::default(),
            frame_time: None,
            lent_fonts: init.fonts,
            drained: None,
            #[cfg(test)]
            load_log: Vec::new(),
            #[cfg(test)]
            walks: 0,
        };
        doc.sync();
        doc
    }
}

/// What the bindings read from the document (ADR 0028 section 2): the box
/// goes to the script runtime for a task.
impl swb_web::EngineHost for DocumentState {
    fn dom(&self) -> &Document {
        &self.dom
    }

    fn dom_mut(&mut self) -> &mut Document {
        &mut self.dom
    }

    fn url(&self) -> String {
        self.url.to_string()
    }

    fn origin_text(&self) -> String {
        self.origin_string()
    }

    fn base_url(&mut self) -> String {
        // A script may have changed a `base` element in this task.
        self.process_changes();
        self.base_url.value().to_string()
    }

    fn parse_url(&mut self, value: &str) -> Option<String> {
        self.process_changes();
        let url = self.base_url.value().join(value).ok()?;
        Some(url.to_string())
    }

    fn character_set(&self) -> &'static str {
        self.encoding.name()
    }

    fn content_type(&self) -> &str {
        &self.content_type
    }

    fn navigation_info(&self) -> swb_web::NavigationInfo {
        self.navigation
    }

    /// `document.cookie`: the jar of the page's fetcher, without the
    /// `HttpOnly` cookies. A page without a jar (a test fetcher) has none.
    fn cookie_string(&self) -> String {
        let Some(jar) = self.loader.cookie_jar() else {
            return String::new();
        };
        match &self.site_for_cookies {
            Some(site) => jar.script_cookie_string_in(self.cookie_url(), site),
            None => jar.script_cookie_string(self.cookie_url()),
        }
    }

    fn set_cookie(&mut self, line: &str) {
        let Some(jar) = self.loader.cookie_jar() else {
            return;
        };
        match &self.site_for_cookies {
            Some(site) => jar.set_script_cookie_in(self.cookie_url(), line, site),
            None => jar.set_script_cookie(self.cookie_url(), line),
        }
    }

    fn sandboxed_origin(&self) -> bool {
        self.sandboxed_origin
    }

    fn storage_url(&self) -> String {
        self.cookie_url().to_string()
    }

    fn storage_partition(&self) -> swb_web::StoragePartition {
        self.storage_partition.clone()
    }

    fn referrer(&self) -> String {
        self.referrer.clone()
    }

    fn storage(&self, kind: swb_web::StorageKind) -> Option<swb_web::SharedStorage> {
        Some(self.storage.store(kind).clone())
    }

    fn parse_step(&mut self) -> Option<(ParseStep, Option<TextPosition>)> {
        self.parse_step()
    }

    fn parser(&mut self) -> Option<&mut HtmlParser> {
        self.parser.as_mut()
    }

    fn parse_written_step(&mut self) -> Option<WrittenStep> {
        self.parse_written_step()
    }

    fn finish_custom_element(&mut self, placeholder: NodeId, element: Option<NodeId>) {
        self.finish_custom_element(placeholder, element);
    }

    fn style_sheets_block_scripts(&mut self) -> bool {
        self.style_sheets_block_scripts()
    }

    fn fetch_script(&mut self, node: NodeId, url: &str, mode: swb_web::ScriptFetchMode) -> bool {
        self.fetch_script(node, url, mode)
    }

    fn use_blob_urls(&mut self, urls: &swb_web::BlobUrlStore) {
        self.use_blob_urls(urls);
    }

    fn fetch_module(&mut self, id: u64, url: &str, options: swb_web::ModuleFetch) -> bool {
        self.fetch_module(id, url, options)
    }

    fn delay_load_for_module(&mut self, id: u64) {
        self.delay_load_for_module(id);
    }

    fn start_api_fetch(&mut self, request: swb_net::Request) -> Option<u64> {
        self.start_api_fetch(request)
    }

    fn fetch_and_wait(
        &mut self,
        request: swb_net::Request,
        wait: Option<swb_web::Wait>,
    ) -> swb_web::WaitedFetch {
        // Without a deadline the script has no time limit: wait for a bounded time anyway.
        let limit = match wait {
            Some(swb_web::Wait::Task(limit)) => limit,
            _ => Duration::from_secs(5),
        };
        self.api_fetch_and_wait(request, limit)
    }

    fn body_wake(&mut self) -> Option<Arc<swb_net::BodyWake>> {
        Some(Arc::clone(self.loader.body_wake()))
    }

    fn open_socket(&mut self, mut request: swb_net::SocketRequest) -> Option<swb_net::Socket> {
        if self.retired {
            return None;
        }
        self.request_initiator().sign(&mut request.http);
        request
            .http
            .site_for_cookies
            .clone_from(&self.site_for_cookies);
        self.loader.open_socket(request)
    }

    fn is_live(&self) -> bool {
        self.loader.is_live()
    }

    fn cancel_api_fetch(&mut self, id: u64) {
        self.cancel_api_fetch(id);
    }

    fn start_worker(&mut self, start: swb_web::WorkerStart) -> Arc<dyn swb_web::WorkerHandle> {
        let Some(pool) = self.workers.as_ref().filter(|_| !self.retired) else {
            let now = start.clock.page_time();
            start.port.fail(now);
            return Arc::new(swb_web::NoWorker);
        };
        let origin = crate::workers::WorkerOrigin {
            source: self.request_initiator(),
            site_for_cookies: self.site_for_cookies.clone(),
            storage: crate::workers::StorageOwner {
                url: swb_web::EngineHost::storage_url(self),
                partition: self.storage_partition.clone(),
                sandboxed: self.sandboxed_origin,
            },
        };
        pool.start(start, origin, crate::workers::Source::Page(&self.loader), 1)
    }

    fn element_states(&mut self, controls_of: Option<NodeId>) -> ElementStates {
        let Some(node) = controls_of else {
            return self.states.clone();
        };
        self.process_changes();
        self.refresh_forms();
        let mut states = self.states.clone();
        let root = self.dom.shadow_including_root(node);
        if root != NodeId::DOCUMENT {
            states.controls = self.detached_states(root);
        }
        states
    }

    fn control_value(&mut self, node: NodeId) -> Option<String> {
        self.script_control_value(node)
    }

    fn set_control_value(&mut self, node: NodeId, value: &str) -> swb_web::ControlWrite {
        self.script_set_control_value(node, value)
    }

    fn control_validity(&mut self, node: NodeId) -> swb_web::ControlValidity {
        self.script_validity(node)
    }

    fn control_validation_message(&mut self, node: NodeId) -> String {
        self.script_validation_message(node)
    }

    fn set_custom_validity(&mut self, node: NodeId, message: &str) -> swb_web::ControlWrite {
        self.script_set_custom_validity(node, message)
    }

    fn set_submission_value(
        &mut self,
        node: NodeId,
        value: Option<swb_web::SubmissionValue>,
    ) -> swb_web::ControlWrite {
        self.script_set_submission_value(node, value)
    }

    fn control_is_invalid(&mut self, node: NodeId) -> bool {
        self.script_is_invalid(node)
    }

    fn form_validation_reported(&mut self, form: NodeId) {
        if self.forms.value_mut().note_failed_submission(form) {
            self.controls_stale = true;
        }
    }

    fn control_number(&mut self, node: NodeId) -> Option<f64> {
        self.script_control_number(node)
    }

    fn control_date(&mut self, node: NodeId) -> Option<f64> {
        self.script_control_date(node)
    }

    fn control_number_text(&mut self, node: NodeId, x: f64) -> Option<String> {
        self.script_number_text(node, x)
    }

    fn control_date_text(&mut self, node: NodeId, ms: f64) -> Option<String> {
        self.script_date_text(node, ms)
    }

    fn control_step(
        &mut self,
        node: NodeId,
        count: f64,
    ) -> Result<Option<String>, swb_web::StepError> {
        self.script_control_step(node, count)
    }

    fn set_control_indeterminate(&mut self, node: NodeId, value: bool) {
        self.script_set_indeterminate(node, value);
    }

    fn copy_control_state(&mut self, from: NodeId, to: NodeId) -> swb_web::ControlWrite {
        self.script_copy_control_state(from, to)
    }

    fn take_control_snapshots(&mut self, root: NodeId) -> Vec<(NodeId, swb_web::ControlSnapshot)> {
        let mut snapshots = self.script_control_snapshots(root, true);
        let values = self
            .forms
            .value_mut()
            .take_custom_values_below(&self.dom, root);
        snapshots.extend(values.into_iter().map(|(node, value)| {
            let snapshot = swb_web::ControlSnapshot {
                submission: Some(value),
                ..swb_web::ControlSnapshot::default()
            };
            (node, snapshot)
        }));
        snapshots
    }

    fn copy_control_snapshots(
        &mut self,
        root: NodeId,
        deep: bool,
    ) -> Vec<(NodeId, swb_web::ControlSnapshot)> {
        self.script_control_snapshots(root, deep)
    }

    fn put_control_snapshot(
        &mut self,
        node: NodeId,
        snapshot: swb_web::ControlSnapshot,
    ) -> swb_web::ControlWrite {
        self.script_put_control_snapshot(node, &snapshot)
    }

    fn control_selection(&mut self, node: NodeId) -> Option<swb_web::SelectionRange> {
        self.script_selection(node)
    }

    fn control_selection_key(&mut self, node: NodeId, sync: bool) -> Option<swb_web::SelectionKey> {
        self.script_selection_key(node, sync)
    }

    fn set_control_selection(
        &mut self,
        node: NodeId,
        start: u32,
        end: u32,
        backward: bool,
    ) -> bool {
        self.script_set_selection(node, start, end, backward)
    }

    fn select_control_text(&mut self, node: NodeId) -> bool {
        self.script_select_text(node)
    }

    fn set_control_range_text(
        &mut self,
        node: NodeId,
        replacement: &str,
        start: u32,
        end: u32,
        mode: swb_web::RangeTextMode,
    ) -> swb_web::ControlWrite {
        self.script_set_range_text(node, replacement, start, end, mode)
    }

    fn input_type_changed(&mut self, node: NodeId, old_value: Option<String>) {
        self.script_input_type_changed(node, old_value);
    }

    fn control_files(&mut self, node: NodeId) -> Option<swb_web::ChosenFiles> {
        let files = || self.forms.value().files(node);
        self.is_file_input(node).then(files)
    }

    fn set_control_files(&mut self, node: NodeId, files: swb_web::ChosenFiles) {
        self.script_set_files(node, files);
    }

    fn request_picker(&mut self, node: NodeId) {
        self.script_requests.picker = Some(node);
    }

    fn control_checked(&mut self, node: NodeId) -> Option<bool> {
        self.script_control_checked(node)
    }

    fn set_control_checked(&mut self, node: NodeId, checked: bool) -> bool {
        self.script_set_control_checked(node, checked)
    }

    fn selected_index(&mut self, select: NodeId) -> i32 {
        self.script_selected_index(select)
    }

    fn set_selected_index(&mut self, select: NodeId, index: i32) {
        self.script_set_selected_index(select, index);
    }

    fn option_selected(&mut self, option: NodeId) -> bool {
        self.script_option_selected(option)
    }

    fn set_option_selected(&mut self, option: NodeId, selected: bool) {
        self.script_set_option_selected(option, selected);
    }

    fn set_option_initial_selected(&mut self, option: NodeId, selected: bool) {
        self.script_set_option_initial_selected(option, selected);
    }

    fn radio_attribute_changed(&mut self, node: NodeId, name: &str) {
        self.script_radio_attribute_changed(node, name);
    }

    fn option_selected_attribute_changed(&mut self, option: NodeId) {
        self.script_option_selected_attribute_changed(option);
    }

    fn parse_url_against_document_url(&mut self, value: &str) -> Option<String> {
        self.url.join(value).ok().map(|u| u.to_string())
    }

    fn scroll_offset(&self) -> (f64, f64) {
        self.script_scroll_offset()
    }

    fn focused_element(&self) -> Option<NodeId> {
        self.states.focus
    }

    fn frame_focus_element(&self) -> Option<NodeId> {
        self.frame_focus
    }

    fn window_has_focus(&self) -> bool {
        !self.window_blurred && !self.retired
    }

    fn user_activation(&self, now: f64) -> (bool, bool) {
        self.activation_state(now)
    }

    fn may_open_window(&mut self, now: f64) -> bool {
        self.script_may_open_window(now)
    }

    fn may_focus_window(&mut self, now: f64) -> bool {
        self.activation_state(now).1 && self.activations.take_focus(self.activation_seq)
    }

    fn page_hidden(&self) -> bool {
        self.media.window_hidden()
    }

    fn fullscreen_enabled(&self) -> bool {
        self.fullscreen_allowed && !self.retired
    }

    fn fullscreen_request(&mut self, element: NodeId, webkit: bool, now: f64) -> Option<u64> {
        self.queue_fullscreen_request(element, webkit, now)
    }

    fn fullscreen_exit(&mut self, webkit: bool) -> Option<u64> {
        self.queue_fullscreen_exit(webkit)
    }

    fn pointer_lock_request(
        &mut self,
        element: NodeId,
        unadjusted: bool,
        now: f64,
    ) -> Result<swb_web::PointerLockCall, swb_web::PointerLockRejection> {
        self.queue_pointer_lock_request(element, unadjusted, now)
    }

    fn pointer_lock_exit(&mut self) {
        self.queue_pointer_lock_exit();
    }

    fn pointer_lock_element(&self) -> Option<NodeId> {
        self.pointer_lock.element()
    }

    fn set_pointer_capture(
        &mut self,
        node: NodeId,
        pointer_id: i32,
    ) -> Result<(), swb_web::PointerCaptureError> {
        self.script_set_pointer_capture(node, pointer_id)
    }

    fn release_pointer_capture(
        &mut self,
        node: NodeId,
        pointer_id: i32,
    ) -> Result<(), swb_web::PointerCaptureError> {
        self.script_release_pointer_capture(node, pointer_id)
    }

    fn has_pointer_capture(&mut self, node: NodeId, pointer_id: i32) -> bool {
        self.script_has_pointer_capture(node, pointer_id)
    }

    fn can_focus(&mut self, node: NodeId) -> bool {
        self.script_can_focus(node)
    }

    fn is_rendered_for_focus(&mut self, node: NodeId) -> bool {
        self.script_is_rendered(node)
    }

    fn focus_delegate(&mut self, host: NodeId) -> Option<NodeId> {
        self.script_focus_delegate(host)
    }

    fn set_focus(&mut self, node: Option<NodeId>, visible: bool) {
        self.script_set_focus(node, visible);
    }

    fn keyboard_modality(&self) -> bool {
        self.keyboard_modality
    }

    fn set_keyboard_modality(&mut self, keyboard: bool) {
        self.keyboard_modality = keyboard;
    }

    fn take_pending_change(&mut self, node: NodeId) -> bool {
        self.script_take_pending_change(node)
    }

    fn request_scroll_into_view(&mut self, node: NodeId) {
        self.script_request_scroll(node);
    }

    fn request_hyperlink(&mut self, node: NodeId) -> bool {
        self.script_request_hyperlink(node)
    }

    fn blob_download(&self, node: NodeId) -> Option<String> {
        self.script_blob_download(node)
    }

    fn show_dialog(&mut self, kind: swb_web::DialogKind<'_>, message: &str) -> Option<String> {
        let top = self.frame_id == crate::frames::FrameId::TOP;
        self.dialogs
            .as_ref()?
            .ask(top, &self.origin(), kind, message)
    }

    fn save_blob(&mut self, node: NodeId, content: (Vec<u8>, String)) {
        self.script_save_blob(node, content);
    }

    fn invalid_controls(&mut self, form: NodeId) -> Vec<NodeId> {
        self.script_invalid_controls(form)
    }

    fn request_form_submission(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
        coordinate: (i32, i32),
        entries: Option<Vec<swb_web::FormDataEntry>>,
    ) -> bool {
        self.script_request_form_submission(form, submitter, coordinate, entries)
    }

    fn image_info(&mut self, node: NodeId) -> swb_web::ImageInfo {
        DocumentState::image_info(self, node)
    }

    fn media_state(&mut self, node: NodeId) -> swb_web::MediaInfo {
        self.media_info(node)
    }

    fn image_pixels(&mut self, node: NodeId, default_size: (f32, f32)) -> swb_web::ImageDraw {
        DocumentState::image_pixels(self, node, default_size)
    }

    fn image_straight(&mut self, node: NodeId) -> Option<Arc<Vec<u8>>> {
        DocumentState::image_straight(self, node)
    }

    fn vector_pixels(
        &mut self,
        node: NodeId,
        image: swb_web::VectorDraw,
        size: (u32, u32),
    ) -> Option<swb_web::ImagePixels> {
        DocumentState::vector_pixels(self, node, image, size)
    }

    fn video_pixels(&mut self, node: NodeId) -> Option<swb_web::VideoPixels> {
        DocumentState::video_pixels(self, node)
    }

    fn new_canvas(
        &mut self,
        node: NodeId,
        size: (u32, u32),
        opaque: bool,
    ) -> Option<Rc<RefCell<swb_canvas::Canvas>>> {
        self.media_canvas_made();
        Some(self.canvases.create(node, size, opaque))
    }

    fn forget_canvas(&mut self, node: NodeId) {
        self.canvases.forget(node);
        self.images.forget_canvas(node);
    }

    fn canvas_budget(&mut self) -> Option<swb_canvas::DocumentCanvasState> {
        self.media_canvas_made();
        Some(self.canvases.budget())
    }

    fn placeholder_frames(&mut self) -> Arc<swb_canvas::PlaceholderFrames> {
        DocumentState::placeholder_frames(self)
    }

    fn canvas_filter(
        &mut self,
        value: &str,
        element: Option<NodeId>,
        font_size: f32,
    ) -> Option<swb_canvas::FilterState> {
        DocumentState::canvas_filter(self, value, element, font_size)
    }

    fn svg_path(&mut self, data: &str) -> Vec<swb_canvas::PathCommand> {
        canvas_hooks::svg_path(data)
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
        self.canvases.blank_png(width, height)
    }

    fn begin_task(&mut self) {
        self.canvases.begin_task();
    }

    fn focus_fixup_due(&mut self) -> bool {
        self.script_focus_fixup_due()
    }

    fn focus_lost_now(&mut self) -> bool {
        self.states.focus.is_some() && self.unnoted_layout_flush() && self.focus_lost_in_layout()
    }

    fn with_canvas_fonts(&mut self, f: &mut dyn FnMut(&mut swb_text::FontContext)) -> bool {
        self.canvas_fonts(f)
    }

    fn font_face_info(&mut self, id: u32) -> Option<swb_web::FontFaceInfo> {
        DocumentState::font_face_info(self, id)
    }

    fn font_face_count(&mut self) -> usize {
        DocumentState::font_face_count(self)
    }

    fn font_face_ids(&mut self) -> Vec<u32> {
        DocumentState::font_face_ids(self)
    }

    fn font_faces_for(&mut self, font: &swb_canvas::FontSpec, text: &str) -> Vec<u32> {
        DocumentState::font_faces_for(self, font, text)
    }

    fn font_faces_load(&mut self, ids: &[u32]) {
        DocumentState::font_faces_load(self, ids);
    }

    fn font_face_statuses(&mut self, ids: &[u32]) -> Vec<Option<swb_web::FontFaceStatus>> {
        DocumentState::font_face_statuses(self, ids)
    }

    fn script_font_face(
        &mut self,
        face: &swb_style::FontFace,
        data: Option<&[u8]>,
    ) -> Result<swb_web::ScriptFontFace, swb_web::FontFaceError> {
        DocumentState::script_font_face(self, face, data)
    }

    fn update_script_font_face(&mut self, id: u32, face: &swb_style::FontFace) {
        DocumentState::update_script_font_face(self, id, face);
    }

    fn attach_script_font_face(&mut self, id: u32, attach: bool) {
        DocumentState::attach_script_font_face(self, id, attach);
    }

    fn font_set_loading(&mut self) -> bool {
        self.web_fonts.loading
    }

    fn media_command(&mut self, node: NodeId, command: swb_web::MediaCommand) {
        self.media_run(node, command);
    }

    fn media_play(&mut self, node: NodeId) -> swb_web::PlayStart {
        DocumentState::media_play(self, node)
    }

    fn media_task_begin(&mut self, owner: NodeId, epoch: u32, task: swb_web::MediaTask) -> bool {
        DocumentState::media_task_begin(self, owner, epoch, task)
    }

    fn can_play_type(&mut self, mime_type: &str) -> &'static str {
        swb_media::can_play_type(mime_type).as_str()
    }

    // The cheap reads (ADR 0048 section 4) build no `MediaInfo`. They
    // process the DOM changes first, as `media_state` does: without changes
    // that is a check of the journal's generation; with them the work is the
    // page's own and comes once per change (measured: a scan of the journal
    // per read instead cost 45 to 106 µs a read when the page changes the
    // DOM between reads, against 1.6 µs).

    fn media_current_time(&mut self, node: NodeId) -> f64 {
        self.process_changes();
        self.media.current_time(node)
    }

    fn media_paused(&mut self, node: NodeId) -> bool {
        self.process_changes();
        self.media.paused(node)
    }

    fn media_buffered(&mut self, node: NodeId) -> Vec<(f64, f64)> {
        self.process_changes();
        self.media.buffered(node)
    }

    fn media_cue_clock(&mut self, node: NodeId) -> swb_web::CueClock {
        self.process_changes();
        self.media.cue_clock(node)
    }

    fn media_set_cues(&mut self, node: NodeId, watching: bool, boundary: Option<i64>) {
        self.media.set_cues(node, watching, boundary);
    }

    fn media_queue_cue_events(&mut self, node: NodeId) {
        self.media.push_task(
            node,
            node,
            swb_web::MediaTask::Cues(swb_web::CueCause::Fire),
        );
    }

    fn media_source_type_supported(&mut self, type_: &str) -> bool {
        crate::media::source::type_supported(type_)
    }

    fn media_source_new(&mut self) -> swb_web::MseId {
        self.media.mse_new()
    }

    fn media_source_info(&mut self, id: swb_web::MseId) -> swb_web::SourceInfo {
        self.process_changes();
        self.media.mse_source_info(id)
    }

    fn media_source_command(
        &mut self,
        id: swb_web::MseId,
        command: swb_web::SourceCommand,
    ) -> Result<Option<swb_web::MseId>, swb_web::MseError> {
        self.mse_source_command(id, command)
    }

    fn media_source_url(&mut self, id: swb_web::MseId, url: &str) {
        self.media.mse_url(id, url);
    }

    fn media_source_url_revoked(&mut self, url: &str) {
        self.media.mse_url_revoked(url);
    }

    fn mse_released(&mut self, ids: &[swb_web::MseId]) {
        self.media.mse_released(ids);
    }

    fn source_buffer_info(&mut self, id: swb_web::MseId) -> swb_web::SourceBufferInfo {
        self.process_changes();
        self.media.mse_buffer_info(id)
    }

    fn source_buffer_buffered(
        &mut self,
        id: swb_web::MseId,
    ) -> Result<Vec<(f64, f64)>, swb_web::MseError> {
        self.process_changes();
        self.media.mse_buffered(id)
    }

    fn source_buffer_command(
        &mut self,
        id: swb_web::MseId,
        command: swb_web::SourceBufferCommand,
    ) -> Result<(), swb_web::MseError> {
        self.process_changes();
        self.media.mse_buffer_command(id, command)
    }

    fn form_entries(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
        coordinate: (i32, i32),
    ) -> Vec<swb_web::FormDataEntry> {
        self.script_form_entries(form, submitter, coordinate)
    }

    fn reset_form(&mut self, form: NodeId) {
        self.script_reset_form(form);
    }

    fn checked_radio_in_group(&mut self, radio: NodeId) -> Option<NodeId> {
        self.script_checked_radio(radio)
    }

    fn computed_style(
        &mut self,
        element: NodeId,
        pseudo: Option<swb_style::cssom::resolved::PseudoElement>,
    ) -> Option<Arc<swb_style::ComputedStyle>> {
        if self.retired {
            return None;
        }
        self.query_computed_style(element, pseudo)
    }

    fn style_sheet_count(&mut self) -> usize {
        self.script_sheet_count()
    }

    fn style_sheet(&mut self, index: usize) -> Option<swb_style::cssom::sheet::SheetRef> {
        self.script_sheet(index)
    }

    fn shadow_style_sheet_count(&mut self, root: NodeId) -> usize {
        self.script_sheet_count_in(root)
    }

    fn shadow_style_sheet(
        &mut self,
        root: NodeId,
        index: usize,
    ) -> Option<swb_style::cssom::sheet::SheetRef> {
        self.script_sheet_in(root, index)
    }

    fn style_sheet_of(&mut self, owner: NodeId) -> Option<swb_style::cssom::sheet::SheetRef> {
        self.script_sheet_of(owner)
    }

    fn settle_style_sheets(&mut self) {
        self.process_changes();
    }

    fn style_sheet_changed(&mut self, sheet: &swb_style::cssom::sheet::SheetRef) {
        self.flushes.sheet_changes = self.flushes.sheet_changes.saturating_add(1);
        let owner = sheet.borrow().owner;
        match owner {
            Some(owner) => self.invalidate_sheet_of(owner),
            None => match self.adopted.use_of(sheet) {
                adopted_sheets::AdoptedBy::Document => self.invalidate_document_sheets(),
                adopted_sheets::AdoptedBy::Roots => self.invalidate_shadow_sheets(),
                adopted_sheets::AdoptedBy::Nobody => {}
            },
        }
    }

    fn adopted_sheets_changed(&mut self, scope: NodeId) {
        self.flushes.sheet_changes = self.flushes.sheet_changes.saturating_add(1);
        if scope == NodeId::DOCUMENT {
            self.invalidate_document_sheets();
        } else {
            self.invalidate_shadow_sheets();
        }
    }

    fn import_rule_inserted(&mut self, sheet: &swb_style::cssom::sheet::SheetRef) {
        self.import_inserted(sheet);
    }

    fn style_memory(&mut self) -> Option<swb_style::cssom::sheet::StyleMemory> {
        Some(self.style_memory.clone())
    }

    fn adopted_sheets(
        &mut self,
        scope: NodeId,
    ) -> Option<&mut Vec<swb_style::cssom::sheet::SheetRef>> {
        self.adopted.list_mut(&self.dom, scope)
    }

    fn resolved_value(
        &mut self,
        element: NodeId,
        pseudo: Option<swb_style::cssom::resolved::PseudoElement>,
        property: &str,
    ) -> String {
        if self.retired {
            return String::new();
        }
        self.resolved_value(element, pseudo, property)
    }

    fn client_rects(&mut self, element: NodeId) -> Vec<swb_web::DomRect> {
        self.script_client_rects(element)
    }

    fn column_box_rect(&mut self, element: NodeId) -> Option<swb_web::DomRect> {
        self.script_column_box_rect(element)
    }

    fn animations(&mut self, element: Option<NodeId>, subtree: bool) -> Vec<u64> {
        if self.retired {
            return Vec::new();
        }
        self.animation_list(element, subtree)
    }

    fn animation(&mut self, id: u64) -> Option<swb_web::AnimationInfo> {
        // An element that was just removed has no CSS animations any more.
        self.process_changes();
        self.animation_info(id)
    }

    fn update_css_animation(&mut self, id: u64) {
        self.flush_css_animation(id);
    }

    fn create_animation(
        &mut self,
        effect: Option<swb_style::animation::ScriptEffect>,
        timeline: bool,
    ) -> Option<u64> {
        DocumentState::create_animation(self, effect, timeline)
    }

    fn animation_command(
        &mut self,
        id: u64,
        command: swb_web::AnimationCommand,
    ) -> Result<(), swb_style::animation::AnimationError> {
        self.process_changes();
        DocumentState::animation_command(self, id, command)
    }

    fn animation_states(&mut self, ids: &[u64]) -> Vec<Option<swb_web::AnimationState>> {
        self.process_changes();
        DocumentState::animation_states(self, ids)
    }

    fn parse_keyframes(
        &mut self,
        keyframes: &[swb_style::animation::ScriptKeyframe],
    ) -> swb_style::animation::ParsedKeyframes {
        DocumentState::parse_keyframes(self, keyframes)
    }

    fn css_effect(&mut self, id: u64) -> Option<swb_web::CssEffect> {
        DocumentState::css_effect(self, id)
    }

    fn committed_styles(&mut self, id: u64) -> Option<Vec<(String, String)>> {
        DocumentState::committed_styles(self, id)
    }

    fn rested_animations(&mut self) -> Vec<u64> {
        self.animations.get_mut().take_rested()
    }

    fn animation_search_due(&self) -> bool {
        self.animations.borrow().search_due()
    }

    fn unobserved_candidates(&mut self) -> Vec<(u64, NodeId)> {
        let mut found = self.animations.get_mut().unobserved_candidates();
        found.retain(|&(_, node)| !self.dom.is_connected(node));
        found
    }

    fn animations_searched(&mut self) {
        self.animations.get_mut().searched();
    }

    fn animation_targets(&mut self) -> Vec<(u64, NodeId)> {
        self.animations.get_mut().targets_of_scripts()
    }

    fn nodes_in_use(&mut self, nodes: &mut std::collections::HashSet<NodeId>) {
        self.add_nodes_in_use(nodes);
    }

    fn node_links(&mut self, links: &mut Vec<(NodeId, NodeId)>) {
        self.add_node_links(links);
    }

    fn free_nodes(&mut self, trees: &[swb_dom::DetachedTree]) {
        self.free_detached(trees);
    }

    fn forget_animation_targets(&mut self, root: NodeId) {
        DocumentState::forget_animation_targets(self, root);
    }

    fn animation_timeline(&mut self) -> Option<(f64, f64)> {
        Some(self.timeline_time())
    }

    fn animation_keyframes(&mut self, id: u64) -> Vec<swb_web::KeyframeInfo> {
        DocumentState::animation_keyframes(self, id)
    }

    fn released_animations(&mut self) -> Vec<(u64, Option<f64>)> {
        DocumentState::released_animations(self)
    }

    fn offset_metrics(&mut self, element: NodeId) -> swb_web::OffsetMetrics {
        self.script_offset_metrics(element)
    }

    fn client_metrics(&mut self, element: NodeId) -> [i32; 4] {
        self.script_client_metrics(element)
    }

    fn scroll_metrics(&mut self, element: NodeId) -> swb_web::ScrollMetrics {
        self.script_scroll_metrics(element)
    }

    fn scroll_element(&mut self, element: NodeId, request: swb_web::ScrollRequest) {
        self.script_scroll_element(element, request);
    }

    fn scroll_position(&mut self) -> (f64, f64) {
        self.script_scroll_position()
    }

    fn scroll_viewport(&mut self, request: swb_web::ScrollRequest) {
        self.script_scroll_viewport(request);
    }

    fn scroll_into_view(
        &mut self,
        element: NodeId,
        block: swb_web::ScrollAlign,
        inline: swb_web::ScrollAlign,
        motion: swb_web::ScrollMotion,
    ) {
        self.script_scroll_into_view(element, block, inline, motion);
    }

    fn scrolling_element(&mut self) -> Option<NodeId> {
        self.script_scrolling_element()
    }

    fn visibility(&mut self, element: NodeId) -> swb_web::ElementVisibility {
        self.script_visibility(element)
    }

    fn caret_at(&mut self, x: f64, y: f64) -> Option<swb_web::CaretHit> {
        self.script_caret_at(x, y)
    }

    fn control_caret_rect(&mut self, control: NodeId, offset: u32) -> Option<swb_web::DomRect> {
        self.script_control_caret_rect(control, offset)
    }

    fn layout_origin(&mut self, element: NodeId) -> Option<(i32, i32)> {
        self.script_layout_origin(element)
    }

    fn viewport(&self) -> swb_web::Viewport {
        if self.retired {
            // Measured, case `scripted-retired`.
            return swb_web::Viewport {
                width: 0.0,
                height: 0.0,
                scale: f64::from(self.view.scale),
                zoom: f64::from(self.view.zoom),
            };
        }
        swb_web::Viewport {
            width: f64::from(self.view.viewport.width),
            height: f64::from(self.view.viewport.height),
            scale: f64::from(self.view.scale),
            zoom: f64::from(self.view.zoom),
        }
    }

    fn elements_from_point(&mut self, x: f64, y: f64, all: bool) -> Vec<NodeId> {
        self.script_elements_from_point(x, y, all)
    }

    fn content_size(&mut self, element: NodeId) -> Option<(f64, f64)> {
        self.script_content_size(element)
    }

    fn observed_box(&mut self, element: NodeId) -> Option<swb_web::ObservedBox> {
        self.script_observed_box(element)
    }

    fn event_origins(&mut self, target: NodeId) -> Option<swb_web::EventOrigins> {
        self.script_event_origins(target)
    }

    fn inner_text(&mut self, element: NodeId) -> Option<String> {
        self.script_inner_text(element)
    }

    fn selection_text(&mut self) -> String {
        self.script_selection_text()
    }

    fn edit_target(&mut self) -> Option<swb_web::EditTarget> {
        self.editing_target()
    }

    fn edit_ranges(&mut self, kind: swb_web::EditKind) -> Vec<LiveRange> {
        self.target_ranges(kind)
    }

    fn run_edit(&mut self, kind: swb_web::EditKind, value: &str) -> swb_web::EditOutcome {
        self.edit(kind, value)
    }

    fn edit_enabled(&mut self, kind: swb_web::EditKind) -> bool {
        self.edit_is_enabled(kind)
    }

    fn edit_state(&mut self, kind: swb_web::EditKind) -> swb_web::EditState {
        self.state_of_edit(kind)
    }

    fn edit_settings(&self) -> swb_web::EditSettings {
        self.editing_settings()
    }

    fn set_edit_settings(&mut self, settings: swb_web::EditSettings) {
        self.set_editing_settings(settings);
    }

    fn select_everything(&mut self) {
        self.process_changes();
        if self.select_all_in_control() {
            return;
        }
        self.with_lent_fonts(DocumentState::select_all);
    }

    fn unselect_everything(&mut self) {
        self.unselect();
    }

    fn move_selection(&mut self, extend: bool, forward: bool, step: swb_web::SelectionStep) {
        self.step_selection(extend, forward, step);
    }

    fn enter_editing_host(&mut self, node: NodeId) {
        self.enter_host(node);
    }

    fn write_clipboard(&mut self, text: String, html: Option<String>) {
        self.script_requests.clipboard = Some((text, html));
    }

    fn select_composition(&mut self) {
        self.select_composed_text();
    }

    fn note_composition(&mut self, running: bool) {
        self.note_composed_text(running);
    }

    fn visual_range(&mut self, range: LiveRange) -> LiveRange {
        self.script_visual_range(range)
    }

    fn range_rects(&mut self, range: LiveRange) -> Vec<swb_web::DomRect> {
        self.script_range_rects(range)
    }

    fn svg_geometry(&mut self, element: NodeId) -> Option<(swb_web::DomRect, f64)> {
        self.script_svg_geometry(element)
    }

    fn svg_text_count(&mut self, element: NodeId) -> usize {
        self.script_svg_text(element)
            .map_or(0, swb_layout::svg::TextChars::len)
    }

    fn svg_text_length(&mut self, element: NodeId, part: Option<(usize, usize)>) -> f32 {
        let text = self.script_svg_text(element);
        text.map_or(0.0, |text| match part {
            Some((first, count)) => text.part_length(first, count),
            None => text.length(),
        })
    }

    fn svg_char(&mut self, element: NodeId, index: usize) -> Option<swb_web::SvgChar> {
        let text = self.script_svg_text(element)?;
        let (start, end) = (text.start(index)?, text.end(index)?);
        let extent = text.extent(index)?;
        Some(swb_web::SvgChar {
            start: (start.x, start.y),
            end: (end.x, end.y),
            extent: [extent.x, extent.y, extent.width, extent.height],
            angle: text.angle(index)?,
        })
    }

    fn svg_char_at(&mut self, element: NodeId, (x, y): (f32, f32)) -> Option<usize> {
        self.script_svg_text(element)?.at(Point::new(x, y))
    }

    fn svg_timeline(&mut self, svg: NodeId, command: swb_web::SvgTimelineCommand) -> (f32, bool) {
        self.script_svg_timeline(svg, command)
    }

    fn media_environment(&self) -> swb_css::MediaEnvironment {
        let mut environment = DocumentState::media_environment(self);
        if self.retired {
            environment.viewport_width = 0.0;
            environment.viewport_height = 0.0;
        }
        environment
    }

    fn history_length(&self) -> usize {
        self.history.length.max(1)
    }

    fn history_state(&self) -> Option<Rc<swb_web::Serialized>> {
        self.history.state.clone()
    }

    fn scroll_restoration_manual(&self) -> bool {
        self.history.manual_scroll
    }

    fn set_scroll_restoration(&mut self, manual: bool) {
        self.history.manual_scroll = manual;
    }

    fn push_state(&mut self, state: Rc<swb_web::Serialized>, url: Option<&str>, replace: bool) {
        self.script_push_state(state, url, replace);
    }

    fn request_navigation(&mut self, url: &str, replace: bool, caller: u32) -> bool {
        if self.retired {
            return false;
        }
        self.script_request_navigation(url, replace, caller)
    }

    fn request_reload(&mut self) {
        if !self.retired {
            self.script_requests.navigation = Some(ScriptNavigation::Reload);
        }
    }

    fn request_traversal(&mut self, delta: i32) {
        // Chromium drops a call whose target is out of range of the history
        // as it is at the call (`back()` after `forward()` is not undone).
        let target = i64::try_from(self.history.index).unwrap_or(i64::MAX) + i64::from(delta);
        let list = &mut self.script_requests.traversals;
        if list.len() >= MAX_PENDING_TRAVERSALS || (delta == 0 && list.contains(&0)) {
            return;
        }
        if delta == 0 || (0..i64::try_from(self.history.length).unwrap_or(0)).contains(&target) {
            list.push(delta);
        }
    }

    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }

    fn take_inserted_frames(&mut self) -> Vec<NodeId> {
        if self.frame_changes.rescan {
            return frames::iframes_in(&self.dom);
        }
        std::mem::take(&mut self.frame_changes.inserted)
    }

    fn take_parser_links(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.parser_links)
    }

    fn retire(&mut self) {
        self.retire_document();
    }
}

impl DocumentState {
    /// Runs the parser to the end without scripts, if a parse in steps
    /// goes on: the document has no script runtime (or lost it).
    pub(crate) fn run_parser(&mut self) {
        loop {
            match self.parse_step() {
                Some((ParseStep::Script(_) | ParseStep::Reactions, _)) => {}
                Some((ParseStep::CustomElement(placeholder), _)) => {
                    self.finish_custom_element(placeholder, None);
                }
                Some((ParseStep::Finished, _)) | None => break,
            }
        }
        self.sync();
    }

    /// See [`swb_web::EngineHost::finish_custom_element`].
    pub(crate) fn finish_custom_element(&mut self, placeholder: NodeId, element: Option<NodeId>) {
        if let Some(parser) = self.parser.as_mut() {
            parser.finish_custom_element(&mut self.dom, placeholder, element);
        }
    }

    /// The document stays as it is and runs no scripts: the rest of its parse
    /// goes to the end at once.
    pub(crate) fn finish_parse_without_scripts(&mut self) {
        if self.is_parsing() {
            self.run_parser();
        }
    }

    /// See [`swb_web::EngineHost::retire`].
    fn retire_document(&mut self) {
        self.retired = true;
        self.parser = None;
        self.loader.cancel_client(self.client);
        self.requests = Requests::default();
        self.script_fetches = ScriptFetches::default();
        self.preloads = preload::Preloads::default();
        self.api_fetches = ApiFetches::default();
        self.element_events = element_events::ElementEvents::default();
        // The pipelines close: a retired document loads nothing.
        self.media.clear();
        self.release_fonts_in_task();
        self.stylist = None;
        self.styles = None;
        self.stale_styles = None;
        self.owed_marks.clear();
        self.dom_changes.clear();
        self.kept_layout = None;
        self.fragments = None;
        self.display_list = None;
        self.list_ends = Vec::new();
        self.used_boxes = None;
        self.geometry = None;
        self.client_rects = None;
        self.svg_geometry = None;
        self.element_styles.clear();
        self.pseudo_styles.clear();
        self.images = Images::default();
        self.lazy = lazy::LazyImages::default();
        self.frame_changes = frames::FrameChanges::default();
        self.parser_links = Vec::new();
        self.script_requests = ScriptRequests::default();
        self.scrolled = Vec::new();
        self.scroll_animations = crate::scroll_animation::ScrollAnimations::default();
    }

    /// Unloads the document's web font faces, while the page's font context
    /// is lent to a task. Outside a task the page does it with its context.
    pub(crate) fn release_fonts_in_task(&mut self) {
        let fonts = Rc::clone(&self.lent_fonts);
        if let Ok(mut fonts) = fonts.try_borrow_mut()
            && let Some(fonts) = fonts.as_mut()
        {
            self.release_own_fonts(fonts);
        }
    }

    /// The content box of the `iframe` element `node` in the current layout.
    pub(crate) fn frame_box(&mut self, node: NodeId) -> Option<Size> {
        let serial = self.layout_serial;
        if self
            .frame_box_cache
            .as_ref()
            .is_none_or(|(at, _)| *at != serial)
        {
            self.frame_box_cache = Some((serial, self.frame_boxes()));
        }
        self.frame_box_cache.as_ref()?.1.get(&node).copied()
    }

    /// The source of a retired document costs nothing more: the nodes that it
    /// holds, for the page's budget.
    pub(crate) fn node_count(&self) -> usize {
        self.dom.node_count()
    }

    /// One step of the parser (the script runtime calls it through
    /// [`swb_web::EngineHost::parse_step`]): the changes of the scripts
    /// before it are processed, then the parser runs to the next `script`
    /// end tag, pause for a custom element (ADR 0035 section 8) or to the
    /// end, and the changes of the step are processed
    /// (the style sheets that it finds block scripts). The parser goes away
    /// at the end. `None` without a parser.
    pub(crate) fn parse_step(&mut self) -> Option<(ParseStep, Option<TextPosition>)> {
        let mut parser = self.parser.take()?;
        self.process_changes();
        // A frame document's parser stops at the room that the page's budget
        // has left (ADR 0031 section 11).
        let nodes_before = self.dom.node_count();
        if let Some(room) = &self.node_room {
            self.dom
                .set_max_nodes(nodes_before.saturating_add(room.get()));
        }
        let started = Instant::now();
        let step = parser.resume(&mut self.dom);
        self.timings.parse += started.elapsed();
        if let Some(room) = &self.node_room {
            let added = self.dom.node_count().saturating_sub(nodes_before);
            room.set(room.get().saturating_sub(added));
            // An iframe srcdoc document is never in quirks mode (HTML "the
            // initial insertion mode").
            if self.url.as_str() == "about:srcdoc" {
                self.dom.quirks_mode = swb_dom::QuirksMode::NoQuirks;
            }
        }
        self.parser_drain = true;
        self.process_changes();
        self.parser_drain = false;
        match step {
            Ok(ParseStep::Script(node)) => {
                let position = (!parser.script_written()).then(|| parser.script_position());
                self.parser = Some(parser);
                Some((ParseStep::Script(node), position))
            }
            Ok(step @ (ParseStep::CustomElement(_) | ParseStep::Reactions)) => {
                self.parser = Some(parser);
                Some((step, None))
            }
            Ok(ParseStep::Finished) => Some((ParseStep::Finished, None)),
            Err(e) => {
                log::warn!("HTML parser: {e}");
                Some((ParseStep::Finished, None))
            }
        }
    }

    /// The text that `document.write` put into the parser, read up to the
    /// insertion point or the next `script` end tag (the script runtime
    /// calls it through [`swb_web::EngineHost::parse_written_step`]). The
    /// changes of the scripts before it are processed first, and those of
    /// the step after it (the style sheets that it finds block scripts, as
    /// in [`DocumentState::parse_step`]).
    pub(crate) fn parse_written_step(&mut self) -> Option<WrittenStep> {
        let mut parser = self.parser.take()?;
        self.process_changes();
        let started = Instant::now();
        let step = parser.resume_written(&mut self.dom);
        self.timings.parse += started.elapsed();
        self.parser_drain = true;
        self.process_changes();
        self.parser_drain = false;
        self.parser = Some(parser);
        match step {
            Ok(step) => Some(step),
            Err(e) => {
                log::warn!("HTML parser: {e}");
                None
            }
        }
    }

    /// True if the parser waits or runs (a parse in steps).
    pub(crate) fn is_parsing(&self) -> bool {
        self.parser.is_some()
    }

    // ----- The DOM and its changes -----

    /// The document.
    pub fn dom(&self) -> &Document {
        &self.dom
    }

    /// The document, for changes through the change functions of
    /// `swb_dom`. The changes take effect at the next
    /// [`process_changes`](Self::process_changes): the engine calls it after
    /// each task, and every flush (style, layout, a query) calls it first.
    pub fn dom_mut(&mut self) -> &mut Document {
        &mut self.dom
    }

    /// Changes the document with `change`, then processes the changes
    /// (loads, invalidation, derived data).
    pub fn change_dom<R>(&mut self, change: impl FnOnce(&mut Document) -> R) -> R {
        let result = change(&mut self.dom);
        self.sync();
        result
    }

    /// Processes the journal and brings the derived data up to date: the
    /// drain point after a task, a DOM change by the engine, or a parse.
    pub fn sync(&mut self) {
        self.radio_work = 0;
        self.process_changes();
        self.refresh_forms();
    }

    /// The state of the form controls, rebuilt if the DOM changed since
    /// they were built. A rebuild keeps the values that the user changed
    /// (the dirty value and checkedness flags).
    pub(crate) fn refresh_forms(&mut self) {
        if !self.ensure_forms() && self.controls_stale {
            // A script changed a control without a change of the DOM.
            self.controls_stale = false;
            self.detached_states = None;
            let states = Arc::new(self.forms.value().element_states(
                &self.dom,
                &self.indeterminate,
                &self.validity,
            ));
            self.update_states(|s| s.controls = states);
            self.invalidate_layout();
        }
    }

    /// The states of the controls in the tree of `root`, which is not in the window's document,
    /// for selectors.
    fn detached_states(&mut self, root: NodeId) -> ControlStates {
        let generation = self.dom.generation();
        if let Some((time, tree, states)) = &self.detached_states
            && (*time, *tree) == (generation, root)
        {
            return Arc::clone(states);
        }
        let forms = Forms::of_tree(&self.dom, root, &self.seeds, self.forms.value());
        let states = forms.element_states(&self.dom, &self.indeterminate, &self.validity);
        let states = Arc::new(states);
        self.detached_states = Some((generation, root, Arc::clone(&states)));
        states
    }

    /// Rebuilds the state of the form controls if the DOM changed since
    /// they were built, and leaves the element states of script writes for
    /// [`DocumentState::refresh_forms`] (a loop of writes then does not
    /// compute them for each write). True if it rebuilt.
    pub(crate) fn ensure_forms(&mut self) -> bool {
        let generation = self.dom.generation();
        if self.forms.is_current(generation) {
            return false;
        }
        let dom = &self.dom;
        let seeds = &mut self.seeds;
        self.forms.rebuild(generation, |old| {
            let mut forms = Forms::rebuild(old, dom, seeds);
            forms.merge_seeds(old, dom, seeds);
            forms
        });
        self.controls_stale = false;
        self.control_bytes = self.forms.value().dirty_value_bytes() + self.seeds.value_bytes();
        self.states.controls = Arc::new(self.forms.value().element_states(
            dom,
            &self.indeterminate,
            &self.validity,
        ));
        true
    }

    /// The tree order of the document's nodes, rebuilt if the DOM changed.
    pub(crate) fn tree_order(&mut self) -> &TreeOrder {
        let dom = &self.dom;
        self.tree_order
            .get(dom.generation(), || TreeOrder::new(dom))
    }

    // ----- Accessors -----

    /// The document URL.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// The document base URL.
    pub fn base_url(&self) -> &Url {
        self.base_url.value()
    }

    /// The document title (HTML `document.title`).
    pub fn title(&self) -> &str {
        self.title.value()
    }

    /// The computed styles, if they are up to date.
    pub fn styles(&self) -> Option<&StyleMap> {
        self.styles.as_ref()
    }

    /// The fragment tree, if the layout is up to date.
    pub fn fragments(&self) -> Option<&FragmentTree> {
        self.fragments.as_ref()
    }

    /// The scroll position of the viewport in CSS px.
    pub fn scroll_position(&self) -> Point {
        self.scroll
    }

    /// True while the parse or subresource loads go on (not the module
    /// fetches of `import()` and the preloads, which do not delay the `load`
    /// event).
    pub fn is_loading(&self) -> bool {
        self.parser.is_some()
            || self.requests.pending.len()
                > self.script_fetches.quiet_in_flight + self.preloads.in_flight()
            || !self.script_fetches.is_empty()
    }

    /// True if the document was parsed with scripting on.
    pub fn scripting(&self) -> bool {
        self.dom.scripting()
    }

    /// The content type of the document.
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// Sets the viewport and the scale. Image sources and media queries
    /// may change, so the styles are computed again.
    pub(crate) fn set_view(&mut self, view: View) {
        if view == self.view {
            return;
        }
        let restyle = view.viewport != self.view.viewport
            || view.scale != self.view.scale
            || view.color_scheme != self.view.color_scheme;
        if view.viewport != self.view.viewport || view.scale != self.view.scale {
            self.images.clear_raster_cache();
        }
        self.view = view;
        if restyle {
            self.images.sources_outdated = true;
            self.invalidate_style();
        } else {
            self.display_list = None;
        }
    }

    /// The origin of the document: the initiator of its subresource
    /// requests and of the navigations it starts.
    pub(crate) fn origin(&self) -> Origin {
        match &self.origin_override {
            Some(origin) => origin.clone(),
            None => self.url.origin(),
        }
    }

    /// The URL of the document's cookies and storage (see
    /// [`DocumentInit::creator_url`]).
    pub(crate) fn cookie_url(&self) -> &Url {
        self.creator_url.as_ref().unwrap_or(&self.url)
    }

    /// The serialized origin of the document (`"null"` for an opaque one).
    pub fn origin_string(&self) -> String {
        self.origin().ascii_serialization()
    }

    /// The element under the pointer (`:hover`); the `iframe` for a
    /// document whose frame the pointer is in.
    pub fn hovered_element(&self) -> Option<NodeId> {
        self.states.hover
    }

    /// The element that is being pressed (`:active`).
    pub fn pressed_element(&self) -> Option<NodeId> {
        self.states.active
    }

    /// The focused element of the document (`:focus`).
    pub fn focus_element(&self) -> Option<NodeId> {
        self.states.focus
    }

    /// The `iframe` element that holds the page's focus through its frame
    /// (`document.activeElement` while no element of the document is
    /// focused; ADR 0031 section 8).
    pub fn focused_frame_element(&self) -> Option<NodeId> {
        self.frame_focus
    }

    /// True if the document may load `url`: only `file:` documents may
    /// load `file:` URLs, as in Chromium ("Not allowed to load local
    /// resource"). Addresses typed by the user are not restricted.
    pub(crate) fn may_load(&self, url: &Url) -> bool {
        crate::page::is_loadable(url) && (url.scheme() != "file" || self.url.scheme() == "file")
    }

    // ----- Element states -----

    /// Changes the element states with `change`. Restyles if a selector
    /// depends on a state that changed. Returns the old focus and whether
    /// a state changed that selectors depend on.
    pub(crate) fn update_states(
        &mut self,
        change: impl FnOnce(&mut ElementStates),
    ) -> (bool, Option<NodeId>) {
        let mut states = self.states.clone();
        change(&mut states);
        let changed = self.states.changes(&states);
        let old_focus = self.states.focus;
        self.states = states;
        if changed.is_empty() {
            return (false, old_focus);
        }
        self.clear_element_styles();
        let affected = self
            .stylist
            .as_ref()
            .is_none_or(|s| s.state_dependencies().intersects(changed));
        if affected {
            self.restyle();
        }
        (affected, old_focus)
    }

    /// Replaces the selection with the one of a user's gesture, in a new
    /// range entry of the DOM (ADR 0039 section 3). Anchor and focus in
    /// different trees (the document and a shadow tree) collapse at the
    /// focus (departure: Chromium keeps a composed selection). Returns true
    /// if the selection changed.
    pub(crate) fn set_selection(&mut self, selection: Option<Selection>) -> bool {
        let dom = &mut self.dom;
        let Some(s) = selection else {
            return dom.set_selection(None, false, true);
        };
        let (anchor, focus) = if dom.root(s.anchor.node) == dom.root(s.focus.node) {
            (s.anchor, s.focus)
        } else {
            (s.focus, s.focus)
        };
        let backward = dom.compare_boundaries(focus, anchor) == std::cmp::Ordering::Less;
        let range = if backward {
            LiveRange {
                start: focus,
                end: anchor,
            }
        } else {
            LiveRange {
                start: anchor,
                end: focus,
            }
        };
        dom.set_selection(Some(range), backward, true)
    }

    /// The selection of the user or a script.
    pub(crate) fn selection(&self) -> Option<swb_dom::SelectionState> {
        self.dom.selection()
    }

    /// The range of the page selection, if there is one and it is not empty
    /// (while a text control owns the selection, there is none on the
    /// page).
    pub(crate) fn visible_selection(&self) -> Option<LiveRange> {
        self.dom
            .selection()
            .filter(|s| s.control.is_none() && !s.range.is_collapsed())
            .map(|s| s.range)
    }

    /// The anchor and focus of the selection, as a gesture's selection.
    pub(crate) fn gesture_selection(&self) -> Option<Selection> {
        self.selection()
            .map(|s| Selection::new(s.anchor(), s.focus()))
    }
}
