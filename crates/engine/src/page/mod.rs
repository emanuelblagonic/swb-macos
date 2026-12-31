//! A page: one document in one viewport, with its loading state, session
//! history and input handling.
//!
//! The page owns the state of its current document in a box
//! ([`DocumentState`], ADR 0028 section 2): the DOM, the stylesheets, the
//! styles, the layout, the subresources, the form controls and the scroll
//! offsets. The page itself holds what outlives a document: the history,
//! the pending navigation, the loader, the font context, the viewport and
//! the state of the pointer. A script runtime can take the box for a task
//! ([`Page::take_document_state`]) and give it back.
//!
//! Navigation: [`Page::navigate`], [`Page::reload`] and history traversal
//! start a *pending navigation*. Starting one cancels all requests that
//! are still running. The old document stays visible until the new one
//! arrives; then the navigation commits: the history is updated and the
//! new document replaces the old one. A navigation that changes only the
//! fragment of the current document does not load anything; it scrolls.
//!
//! A navigation can send a request with a body (a form submitted with
//! `POST`). Its history entry keeps the body: a reload sends it again, but
//! going back or forward to the entry shows a page that asks for a reload
//! instead of sending it silently (ADR 0013).
//!
//! This file has the page state, navigation and the accessors. The other
//! parts of `Page` are in `loading.rs` (network completions, the document
//! of a navigation), `pipeline.rs` (rendering, the viewport and its
//! accepted limits, screenshots), `scroll.rs` (scrolling by the user and
//! the scroll queries), `input.rs` (pointer, keyboard, focus, selection),
//! `forms.rs` (form controls: editing, activation, submission),
//! `script.rs` (the script runtime of the document), `agents.rs` (the
//! runtimes of the other origins of a page), `rendering_update.rs` (the
//! rendering update and its timing), `frame_input.rs`,
//! `frame_focus.rs` and `frame_navigate.rs` (input and navigation by input in
//! frames; ADR 0031 section 8) and `frames.rs` (the
//! frames of `iframe` elements, their documents, load state and viewports;
//! ADR 0031).

mod agents;
mod choices;
mod completions;
mod downloads;
mod editing;
mod events;
mod fields;
mod files;
mod find;
mod forms;
mod frame_commit;
mod frame_focus;
mod frame_input;
mod frame_load;
mod frame_navigate;
mod frames;
mod fullscreen;
mod history_api;
mod idle;
mod input;
mod late;
mod loading;
mod mac_keys;
mod media;
mod new_window;
mod pickers;
mod pipeline;
mod pointer_lock;
mod popovers;
mod range;
mod reclaim;
mod rendering_update;
mod script;
mod scroll;
mod zoom;

use crate::referrer::Initiator;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use swb_dom::{Document, NodeId};
use swb_layout::{FragmentTree, Point, Size};
use swb_net::{
    CacheMode, CookieJar, Destination, DownloadSlot, Fetcher, HeadSeen, Loader, Method, Request,
    RequestId, SentReferrer, Url,
};
use swb_style::StyleMap;
use swb_text::FontContext;

use crate::document::{DocumentState, ScrollTarget, View};
use crate::frames::{FrameId, Frames};
use crate::history::{Commit, Entry, History, PostData};

pub use crate::document::ElementScroll;
pub use agents::{AgentLimits, MAX_AGENTS};
pub use choices::{ChoiceItem, ChoiceRequest};
pub use downloads::{Download, OpenDownload};
pub use editing::{ClipboardContents, SystemClipboard};
pub use find::{FindStep, Found};
pub(crate) use frames::clamp_viewport;
pub use new_window::NewWindow;
pub use pickers::{DatePicker, Picked, PickerKind, PickerRequest};
pub use pipeline::{
    MAX_SCALE, MAX_SCREENSHOT_PIXELS, MAX_VIEWPORT_SIDE, ScreenshotError, ViewportError,
    check_scale, check_viewport_size, device_size,
};
pub use pointer_lock::PointerLockHost;
pub use script::Pump;
pub use zoom::{MAX_ZOOM, MIN_ZOOM, WHEEL_NOTCH, ZOOM_STEPS, ZoomHosts, ZoomStep, zoom_key};

/// The loading state of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadState {
    /// Nothing loaded yet.
    #[default]
    Idle,
    /// The document is loading.
    LoadingDocument,
    /// The document is parsed; subresources are loading.
    LoadingResources,
    /// Everything is loaded (or loading was stopped).
    Complete,
    /// The navigation failed.
    Failed,
}

/// The duration of each pipeline stage, the last time it ran.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StageTimings {
    /// Parsing the HTML document.
    pub parse: Duration,
    /// Parsing the stylesheets and building the rule index.
    pub stylesheets: Duration,
    /// The cascade: the computed styles of all elements.
    pub style: Duration,
    /// Box tree construction and layout.
    pub layout: Duration,
    /// Building the display list.
    pub display_list: Duration,
    /// Rasterizing the viewport (in a frame with damage: the damage).
    pub raster: Duration,
    /// Finding the damage of a frame: the comparison of its display list
    /// with the last frame's (ADR 0044 section 18).
    pub damage: Duration,
}

/// The style and layout runs of a document since it was created, and their
/// time (ADR 0028 section 9). A full run is *forced* if a query of a
/// script caused it (`DocumentState::query_layout`: geometry and
/// layout-dependent `getComputedStyle` values), not the rendering of a
/// frame or the load pipeline. *Element* runs compute the style of one
/// element and its ancestors for a query while the styles of the document
/// are outdated (the focusability check of `focus()`); queries cause them
/// too, but they are counted apart, not as forced style runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlushCounters {
    /// Style runs of the document: full runs (all elements) and the
    /// restyles after a change of the element states or of the DOM, also
    /// those that restyle only the elements the change can affect (ADR
    /// 0041 and 0042; see [`FlushCounters::state_restyles`] and
    /// [`FlushCounters::dom_restyles`]).
    pub style_runs: u32,
    /// The time of the style runs.
    pub style_time: Duration,
    /// Layout runs.
    pub layout_runs: u32,
    /// The time of the layout runs.
    pub layout_time: Duration,
    /// The full style runs that a script query forced.
    pub forced_style_runs: u32,
    /// Their time.
    pub forced_style_time: Duration,
    /// The layout runs that a script query forced.
    pub forced_layout_runs: u32,
    /// Their time.
    pub forced_layout_time: Duration,
    /// Style runs of one element and its ancestors for a script query.
    pub element_style_runs: u32,
    /// Their time.
    pub element_style_time: Duration,
    /// Builds of the stylist (the rule index of all sheets), the first
    /// one and those after a change of a sheet.
    pub stylist_runs: u32,
    /// Their time.
    pub stylist_time: Duration,
    /// The changes of the document's sheets that the stylist took without a
    /// new build (ADR 0198); each is one of [`FlushCounters::stylist_runs`].
    pub sheet_updates: u32,
    /// Changes of style sheets by scripts (CSSOM: `insertRule`,
    /// `deleteRule`, `selectorText`, the declarations of a rule, `disabled`,
    /// `media`), each of which makes the stylist dirty.
    pub sheet_changes: u32,
    /// Builds of the display list.
    pub display_list_runs: u32,
    /// Restyles that changed paint properties only and kept the layout
    /// (ADR 0044 section 9): the fragments got the new styles.
    pub paint_refreshes: u32,
    /// The time of the refreshes of the fragments.
    pub paint_time: Duration,
    /// Restyles that changed paint properties only but whose refresh could
    /// not keep the layout.
    pub paint_fallbacks: u32,
    /// The extra style and layout runs of container queries: a layout gave
    /// query containers sizes that change a query result or a container
    /// unit (ADR 0038). Zero on a page without container rules and units.
    pub container_passes: u32,
    /// The layout flushes that stopped at the bound of the container
    /// passes (`MAX_CONTAINER_PASSES`).
    pub container_pass_limits: u32,
    /// The paths of the restyles after state changes (ADR 0041).
    pub state_restyles: RestylePaths,
    /// The paths of the restyles after DOM changes (ADR 0042; the state
    /// changes since the styles are part of them).
    pub dom_restyles: RestylePaths,
    /// The paths of the restyles of the container passes (ADR 0198).
    pub container_restyles: RestylePaths,
}

/// The restyles after a change of the element states (ADR 0041) or of the
/// DOM (ADR 0042), by path: targeted (only the elements the change can
/// affect), and the full restyles by the reason of the fallback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestylePaths {
    /// Targeted restyles that restyled at least one element.
    pub targeted: u32,
    /// Targeted restyles that found nothing to restyle.
    pub nothing: u32,
    /// The elements that the targeted restyles matched and cascaded.
    pub restyled_elements: u64,
    /// Full restyles: the styles were not current (outdated image sources,
    /// a stylist to rebuild), or a state that the targeted restyle does not
    /// handle changed.
    pub other_states: u32,
    /// Full restyles: a dependency that the analysis does not handle.
    pub everything: u32,
    /// Full restyles: the root's font size changed.
    pub root_font_size: u32,
    /// Full restyles: counters.
    pub counters: u32,
    /// Full restyles: too many DOM changes, or a marking larger than a full
    /// restyle (ADR 0042).
    pub too_large: u32,
    /// Full restyles: the document element or the body was inserted or
    /// removed (ADR 0042).
    pub structure: u32,
    /// Full restyles: the rules of the document's sheets changed in a way that
    /// can reach any element (ADR 0198).
    pub rules: u32,
}

impl RestylePaths {
    /// Records a fallback to a full restyle.
    pub(crate) fn fallback(&mut self, reason: swb_style::FullReason) {
        use swb_style::FullReason as R;
        let slot = match reason {
            R::OtherStates => &mut self.other_states,
            R::Everything => &mut self.everything,
            R::RootFontSize => &mut self.root_font_size,
            R::Counters => &mut self.counters,
            R::TooLarge => &mut self.too_large,
            R::Structure => &mut self.structure,
            R::Rules => &mut self.rules,
        };
        *slot = slot.saturating_add(1);
    }

    /// The counts since `before`.
    #[must_use]
    pub fn since(&self, before: &RestylePaths) -> RestylePaths {
        self.zip_with(before, u32::saturating_sub, u64::saturating_sub)
    }

    /// The sum of two counts.
    #[must_use]
    pub fn plus(&self, other: &RestylePaths) -> RestylePaths {
        self.zip_with(other, u32::saturating_add, u64::saturating_add)
    }

    /// Combines each field of `self` and `other` with `f` (the counts) or
    /// `g` (the element count). One list of the fields for `since` and
    /// `plus`.
    fn zip_with(
        &self,
        other: &RestylePaths,
        f: impl Fn(u32, u32) -> u32,
        g: impl Fn(u64, u64) -> u64,
    ) -> RestylePaths {
        RestylePaths {
            targeted: f(self.targeted, other.targeted),
            nothing: f(self.nothing, other.nothing),
            restyled_elements: g(self.restyled_elements, other.restyled_elements),
            other_states: f(self.other_states, other.other_states),
            everything: f(self.everything, other.everything),
            root_font_size: f(self.root_font_size, other.root_font_size),
            counters: f(self.counters, other.counters),
            too_large: f(self.too_large, other.too_large),
            structure: f(self.structure, other.structure),
            rules: f(self.rules, other.rules),
        }
    }
}

impl FlushCounters {
    /// Records a full style run of `time`.
    pub(crate) fn style(&mut self, time: Duration, forced: bool) {
        self.style_runs = self.style_runs.saturating_add(1);
        self.style_time += time;
        if forced {
            self.forced_style_runs = self.forced_style_runs.saturating_add(1);
            self.forced_style_time += time;
        }
    }

    /// Records a layout run of `time`.
    pub(crate) fn layout(&mut self, time: Duration, forced: bool) {
        self.layout_runs = self.layout_runs.saturating_add(1);
        self.layout_time += time;
        if forced {
            self.forced_layout_runs = self.forced_layout_runs.saturating_add(1);
            self.forced_layout_time += time;
        }
    }

    /// Records a paint-only refresh of the fragments of `time`.
    pub(crate) fn paint(&mut self, time: Duration) {
        self.paint_refreshes = self.paint_refreshes.saturating_add(1);
        self.paint_time += time;
    }

    /// Records a style run of one element and its ancestors.
    pub(crate) fn element_style(&mut self, time: Duration) {
        self.element_style_runs = self.element_style_runs.saturating_add(1);
        self.element_style_time += time;
    }

    /// Records a build of the stylist of `time`.
    pub(crate) fn stylist(&mut self, time: Duration) {
        self.stylist_runs = self.stylist_runs.saturating_add(1);
        self.stylist_time += time;
    }
}

/// Configuration of a page.
pub struct PageConfig {
    /// Fetches resources.
    pub fetcher: Arc<dyn Fetcher>,
    /// Called from a network thread when a response arrives. The GUI uses it
    /// to wake its event loop.
    pub notify: Arc<dyn Fn() + Send + Sync>,
    /// Number of network worker threads.
    pub network_threads: usize,
    /// True if the thread that runs the page has a stack large enough for
    /// scripts (ADR 0028 section 2): a page thread of 16 MiB, or a main
    /// thread whose stack limit is at least 8 MiB. Without it, the page
    /// keeps JavaScript off ([`Page::set_javascript`]), so no path runs a
    /// script on a small stack.
    pub scripts_allowed: bool,
}

impl PageConfig {
    /// The number of network worker threads that the browser uses.
    pub const DEFAULT_NETWORK_THREADS: usize = 6;
}

/// How a navigation changes the session history when it commits.
#[derive(Clone, Copy, Debug)]
enum HistoryHandling {
    /// Add an entry (or replace the current one if the URL is the same).
    Push,
    /// Replace the current entry with a new document (`location.replace()`,
    /// a navigation while the document loads): the entry's state goes.
    Replace,
    /// Replace the current entry with a new load of the same page
    /// (reload): the entry keeps its state.
    Reload,
    /// Make the entry at this index current (back and forward).
    Traverse(usize),
}

/// A navigation whose document is loading.
#[derive(Clone, Debug)]
struct PendingNavigation {
    handling: HistoryHandling,
    /// The scroll position to restore after the first layout (reload and
    /// history traversal). Without one, the page scrolls to the fragment
    /// of the document URL.
    restore_scroll: Option<Point>,
    /// The URL of the request.
    url: Url,
    /// The body of a `POST` request; the history entry keeps it.
    post: Option<PostData>,
    /// The document that started the navigation; the history entry
    /// keeps it.
    initiator: Option<Initiator>,
    /// True if the document arrived after a redirect.
    redirected: bool,
    /// The HTTP status and the body size of the response, once it arrived
    /// (the navigation entry of the performance timeline).
    response: Option<(u16, u64)>,
    /// Takes the response if it is a file.
    download: Option<Arc<DownloadSlot>>,
    /// The document that started the navigation is in a sandbox without
    /// `allow-downloads`: a file is not saved.
    no_file: bool,
    /// `Cross-Origin-Opener-Policy` of the response.
    opener_policy: crate::windows::Policy,
    /// The user typed the URL or chose it in the browser: a script of the document,
    /// which goes on meanwhile, does not replace it.
    by_user: bool,
    /// The user went there in the browser (the address field, a bookmark), and not back,
    /// forward or to the same page again.
    from_browser: bool,
    /// How the new document and its subresources use the HTTP cache.
    cache: CacheMode,
    /// The head of the response, noted by the network fetcher before the
    /// body arrives (the zoom during the load, ADR 0063 section 3). `None`
    /// for a navigation without a request.
    head_seen: Option<Arc<HeadSeen>>,
    /// The `Referer` that the last hop of the request sent, for `document.referrer`.
    /// `None` for a navigation without a request.
    sent_referrer: Option<Arc<SentReferrer>>,
}

/// A page.
pub struct Page {
    /// Shared with the document state, which starts the loads of its
    /// subresources.
    loader: Rc<Loader>,
    /// The Web Storage of the page (ADR 0028 section 12): `localStorage`
    /// and `sessionStorage` by origin, lent to each document. They outlive
    /// the documents.
    storage: swb_web::PageStorage,
    fonts: FontContext,
    history: History,
    pending: Option<PendingNavigation>,
    /// The request of the pending navigation's document.
    document_request: Option<RequestId>,
    /// The next navigation is a reload around the HTTP cache.
    around_cache: bool,
    /// The loading state; `Complete` stands for both `LoadingResources`
    /// and `Complete`, which the document's requests tell apart
    /// ([`Page::load_state`]).
    state: LoadState,
    error: Option<String>,

    /// The URL shown to the user: the pending navigation's URL while it
    /// loads, otherwise the document URL.
    url: Option<Url>,
    /// The current document; `None` before the first one, and while a
    /// script runtime holds it.
    doc: Option<Box<DocumentState>>,
    /// The script runtime of the current document (JavaScript on); it is
    /// dropped with the document.
    script: Option<swb_web::ScriptRuntime>,
    /// The other script runtimes of the page, one per origin (ADR 0031
    /// section 5).
    agents: agents::Agents,
    /// The workers of the page's documents (ADR 0057). Its drop is their end.
    workers: crate::workers::PageWorkers,
    /// The page may run scripts ([`PageConfig::scripts_allowed`]).
    scripts_allowed: bool,
    /// True if the current document's runtime was dropped after it reached
    /// the heap limit.
    scripts_dropped: bool,
    /// An evaluation ([`Page::evaluate`]) gives the document a user
    /// activation first, as Playwright's `evaluate` does
    /// ([`Page::set_evaluation_activation`]).
    evaluation_activation: bool,
    /// The page clock: timers, `Date`, `performance` (ADR 0028 section 7).
    clock: swb_web::PageClock,
    /// True between [`Page::take_document_state`] and the return of the
    /// state. Completions stay queued in the loader meanwhile (the
    /// requests map is in the state).
    lent: bool,
    /// What [`Page::update_frames_shown`] last saw: it runs again when this
    /// changes (`media.rs`).
    frames_shown: Option<media::FramesShownKey>,
    /// The JavaScript setting. A new document takes the value it has when
    /// the document is created; the current document keeps its own
    /// ([`Document::scripting`]), so a change applies to the next
    /// document (ADR 0028 section 15).
    javascript: bool,
    /// The animation setting (`--animations`, ADR 0044 section 10): like
    /// the JavaScript setting, it applies to the next document.
    animations: bool,
    /// True if the page's frames are painted (the GUI): running animations
    /// then need a rendering update at each frame (or step), not only at
    /// their event times (ADR 0044 section 8).
    paints_frames: bool,
    /// The length of a frame in milliseconds of page time.
    frame_ms: f64,
    /// True if the wheel and the keys scroll over some frames, as in a
    /// browser window (ADR 0077); false for an instant scroll, which the
    /// tests of the automation API rely on. The GUI turns it on.
    smooth_user_scroll: bool,
    /// The number of the current document: it grows with every committed
    /// document. History entries of the same document can be traversed
    /// without loading.
    document_number: u64,
    /// The viewport, the scale and the scroll indicator setting; the
    /// document has a copy. The viewport and scale are those that the zoom
    /// gives (`zoom.rs`).
    view: View,
    /// The zoom of the document and of the hosts.
    zoom: zoom::ZoomState,
    input: input::InputState,
    /// What the last [`Page::render`] drew with (ADR 0040 section 2).
    drawn: Option<pipeline::FrameRecord>,
    /// The traversals of the session history that scripts asked for
    /// (`history.back()`, `go()`): each is a task that runs after the tasks
    /// that are due (`pump`). The deltas are relative to the entry that is
    /// current when the traversal runs.
    traversals: std::collections::VecDeque<isize>,
    /// The clipboard that the shortcuts of the keyboard and
    /// `execCommand("copy")` use (`page/editing.rs`).
    system_clipboard: Box<dyn SystemClipboard>,
    /// The frame tree (ADR 0031 section 2): the frames of the `iframe`
    /// elements, each with its document. The top-level frame's document is
    /// `doc`. During a script task the registry holds it, and this is an empty
    /// tree.
    frames: Box<Frames>,
    /// The registry that the page shares with its script runtime
    /// (`crate::frames::registry`).
    registry: Rc<RefCell<crate::frames::registry::FrameRegistry>>,
    /// What a new frame document needs from the page.
    maker: Rc<crate::frames::registry::DocumentMaker>,
    /// The page's font context while a task runs.
    lent_fonts: Rc<crate::frames::registry::LentFonts>,
    /// The frames that the last task made, until the page has processed
    /// their attributes.
    made_in_task: std::collections::HashSet<FrameId>,
    /// Frames whose navigation commits without a request (`about:blank`,
    /// `about:srcdoc`), in the order of the navigations; stale ids are
    /// skipped.
    frame_navigations: Vec<FrameId>,
    /// True after a frame was destroyed: it may have been the last one that
    /// delayed the `load` event, which the next turn then checks.
    frame_destroyed: bool,
    /// The time that this turn has for the network.
    network_turn: loading::NetworkTurn,
    /// Completions that wait for a rendering update in virtual time
    /// (`completions.rs`).
    held: completions::HeldCompletions,
    /// Completions that a slow replay rule made late (`late.rs`).
    late: late::LateCompletions,
    /// The frame whose document `doc` holds: [`FrameId::TOP`], except while
    /// [`Page::in_frame`] runs the input code of a frame (ADR 0031 section
    /// 8).
    active_frame: FrameId,
    /// The pointer and keyboard state of each frame document, by frame
    /// (`frame_input.rs`).
    frame_inputs: std::collections::HashMap<FrameId, input::InputState>,
    /// The navigations that the input in a frame document asked for; the
    /// page acts on them when the frame's document is back in its place.
    deferred_navigations: Vec<frame_navigate::FrameNavigation>,
    /// The match that [`Page::find`] went to last, and its index.
    found: Option<(crate::selection::Selection, usize)>,
    /// The windows that the page asked for (`new_window.rs`).
    new_windows: new_window::NewWindows,
    /// The place of the page among the windows of the front end (ADR 0171); the registry
    /// has it too.
    seat: Option<Rc<crate::windows::Seat>>,
    downloads: downloads::Downloads,
    file_chooser: files::FileChooser,
    choices: choices::Choices,
    /// The panels for dates and colors (`pickers.rs`).
    pickers: pickers::Pickers,
    /// The press on an arrow of a number field (`fields.rs`).
    spin: Option<fields::SpinPress>,
    /// A listener canceled the `contextmenu` event of the last press of the
    /// secondary button, in any document.
    menu_canceled: bool,
    /// The next navigation of a frame is a user's (`Sec-Fetch-User`); `navigate_frame_with`
    /// takes it.
    frame_user_activated: bool,
    /// While [`Page::in_frame`] runs: what the frame's document replaced.
    exchange: Option<frame_input::Exchange>,
    /// The bodies of frame documents that the workers have read and the page
    /// has not taken yet (ADR 0031 section 11): requests of frame documents
    /// hold a reservation, so that 1,000 frames cannot make the workers
    /// outrun the page by gigabytes.
    frame_bodies: Arc<swb_net::ByteBudget>,
    /// The decoded fonts of frame documents (ADR 0031 section 11).
    frame_fonts: Arc<swb_net::ByteBudget>,
    /// The GPU host of the page and the channel of its document (ADR 0060
    /// section 1).
    #[cfg(feature = "webgl")]
    webgl: crate::webgl::PageWebGl,
}

impl Page {
    /// Creates an empty page.
    pub fn new(config: PageConfig, fonts: FontContext, viewport: Size, scale: f32) -> Self {
        let loader = Rc::new(Loader::new(
            config.fetcher,
            config.network_threads,
            config.notify,
        ));
        // A new document: the color table logs again when it is full.
        swb_style::reset_color_table_warnings();
        let storage = swb_web::PageStorage::new();
        let frame_bodies = swb_net::ByteBudget::new(crate::frames::MAX_SOURCE_BYTES);
        let frame_fonts = swb_net::ByteBudget::new(crate::frames::MAX_FONT_BYTES);
        let frame_vectors: Arc<swb_paint::VectorCache> = Arc::default();
        let lent_fonts: Rc<crate::frames::registry::LentFonts> = Rc::default();
        // The page's user activations: one log for both frame trees (the
        // page's and the registry's, which swap during a task) and every
        // document.
        let activations: Rc<crate::frames::ActivationLog> = Rc::default();
        let workers = crate::workers::PageWorkers::new(loader.waker());
        let maker = Rc::new(crate::frames::registry::DocumentMaker {
            activations: Rc::clone(&activations),
            dialogs: Rc::default(),
            loader: Rc::clone(&loader),
            storage: RefCell::new(storage.clone()),
            fonts: Rc::clone(&lent_fonts),
            images: swb_net::ByteBudget::new(crate::frames::MAX_IMAGE_BYTES),
            vectors: Arc::clone(&frame_vectors),
            raster: Arc::default(),
            styles: swb_net::ByteBudget::new(crate::frames::MAX_STYLE_BYTES),
            bodies: Arc::clone(&frame_bodies),
            blobs: crate::document::Blobs::default(),
            font_files: Arc::clone(&frame_fonts),
            animations: std::cell::Cell::new(true),
            clock: RefCell::new(swb_web::PageClock::real()),
            animation_room: swb_style::animation::DocumentAnimations::page_room(),
            media: crate::media::MediaContext::new(),
            workers: Arc::clone(workers.pool()),
        });
        let view = View::new(viewport, scale);
        let registry = Rc::new(RefCell::new(crate::frames::registry::FrameRegistry::new(
            new_frames(&activations),
            Rc::clone(&maker),
            view,
        )));
        Page {
            loader,
            storage,
            fonts,
            history: History::default(),
            pending: None,
            document_request: None,
            around_cache: false,
            state: LoadState::Idle,
            error: None,
            url: None,
            doc: None,
            script: None,
            agents: agents::Agents::default(),
            workers,
            scripts_allowed: config.scripts_allowed,
            scripts_dropped: false,
            evaluation_activation: true,
            clock: swb_web::PageClock::real(),
            lent: false,
            frames_shown: None,
            javascript: false,
            animations: true,
            paints_frames: false,
            frame_ms: rendering_update::FRAME_MS,
            smooth_user_scroll: false,
            document_number: 0,
            view,
            zoom: zoom::ZoomState::new(viewport, scale),
            input: input::InputState::default(),
            drawn: None,
            traversals: std::collections::VecDeque::new(),
            system_clipboard: Box::<editing::MemoryClipboard>::default(),
            frames: new_frames(&activations),
            registry,
            maker,
            lent_fonts,
            made_in_task: std::collections::HashSet::new(),
            frame_navigations: Vec::new(),
            frame_destroyed: false,
            network_turn: loading::NetworkTurn::default(),
            held: completions::HeldCompletions::default(),
            late: late::LateCompletions::default(),
            active_frame: FrameId::TOP,
            frame_inputs: std::collections::HashMap::new(),
            deferred_navigations: Vec::new(),
            found: None,
            new_windows: new_window::NewWindows::default(),
            seat: None,
            downloads: downloads::Downloads::default(),
            file_chooser: files::FileChooser::default(),
            choices: choices::Choices::default(),
            pickers: pickers::Pickers::default(),
            spin: None,
            menu_canceled: false,
            frame_user_activated: false,
            exchange: None,
            frame_bodies,
            frame_fonts,
            #[cfg(feature = "webgl")]
            webgl: crate::webgl::PageWebGl::default(),
        }
    }

    // ----- WebGL -----

    /// Gives the page the GPU host of the browser (ADR 0060 section 1):
    /// from the next document on, `getContext('webgl2')` makes contexts in
    /// its GPU process, which starts at the first one. Without a host (the
    /// default) the page has no WebGL.
    #[cfg(feature = "webgl")]
    pub fn set_webgl_host(&mut self, host: Option<crate::WebGlHost>) {
        self.webgl.set_host(host);
    }

    /// Loses every WebGL context of the page as a killed GPU process would
    /// (ADR 0060 section 5): `webglcontextlost` fires in a task, and a page
    /// that cancels it gets its contexts back. For tests.
    #[cfg(feature = "webgl")]
    pub fn lose_webgl_contexts(&mut self) {
        for runtime in self.all_runtimes_mut() {
            runtime.lose_webgl_contexts();
        }
    }

    // ----- Storage -----

    /// The `localStorage` of the page.
    pub fn local_storage(&self) -> &swb_web::SharedStorage {
        &self.storage.local
    }

    /// Uses `store` for `localStorage`, so that the pages of all tabs see the
    /// same data. Call it before the first navigation. (No `storage` events go
    /// from one page to another.)
    pub fn set_local_storage(&mut self, store: &swb_web::SharedStorage) {
        self.storage.local = store.clone();
        self.maker.storage.replace(self.storage.clone());
    }

    /// The pages in `group` hear each other's `BroadcastChannel`s (ADR 0165). Call it before
    /// the first navigation. A page without a group is alone.
    pub fn set_broadcast_group(&mut self, group: &swb_web::BroadcastGroup) {
        self.agents.broadcasts = Some(group.clone());
    }

    /// Uses `databases` for `IndexedDB`, so that the pages of all tabs have the same (ADR
    /// 0169). Call it before the first navigation. A page without them has its own, in
    /// memory.
    pub fn set_databases(&mut self, databases: &swb_web::Databases) {
        self.agents.databases = Some(databases.clone());
    }

    // ----- Animation setting -----

    /// The animation setting (on by default).
    pub fn animations(&self) -> bool {
        self.animations
    }

    /// Gives the page what shows the dialogs of its scripts (`alert()`, `confirm()`,
    /// `prompt()`). Without it (the default) they are dismissed at once.
    pub fn set_dialogs(&mut self, handler: Option<crate::DialogHandler>) {
        self.maker.dialogs.set_handler(handler);
    }

    /// Turns CSS animations and transitions on or off (`--animations`,
    /// `page.setAnimations`; ADR 0044 section 10). Like the JavaScript
    /// setting, it applies to the next document (and to the frame
    /// documents created from then on). Off, the `animation-*` and
    /// `transition-*` longhands compute to their initial values, so no
    /// animation runs and `getAnimations()` is empty.
    pub fn set_animations(&mut self, enabled: bool) {
        self.animations = enabled;
        self.maker.animations.set(enabled);
    }

    /// Says whether the page's frames are painted (the GUI does; headless
    /// runs do not). With frames, a running animation needs a rendering
    /// update at each frame of the grid ([`Page::set_frame_rate`]; or at its
    /// next step for `steps()`); without, only at its event times (ADR 0044 section 8).
    pub fn set_paints_frames(&mut self, paints: bool) {
        self.paints_frames = paints;
        // Only a video near the viewport converts frames (ADR 0047 notes
        // of feature 7b); the documents see it at their next layout, list or
        // scroll.
        self.maker.media.set_viewport_rule(paints);
    }

    /// Says whether the wheel and the keys scroll over some frames (as
    /// Chromium's windows do, measured in Chromium 148: a key in 150 ms, a
    /// wheel notch in about 195 ms) or at once (the default). ADR 0077.
    pub fn set_smooth_user_scroll(&mut self, smooth: bool) {
        self.smooth_user_scroll = smooth;
    }

    /// True if the wheel and the keys scroll over some frames.
    pub fn smooth_user_scroll(&self) -> bool {
        self.smooth_user_scroll
    }

    // ----- JavaScript setting -----

    /// The JavaScript setting (off by default).
    pub fn javascript(&self) -> bool {
        self.javascript
    }

    /// Sets the JavaScript setting. It applies to the next document: the
    /// current document keeps the value it was created with, and a reload
    /// applies the change. The setting is the document's scripting flag
    /// (the parser's scripting flag, the `scripting` media feature, media
    /// controls and `<canvas>`) and gives the document a script runtime.
    /// A page that may not run scripts ([`PageConfig::scripts_allowed`])
    /// keeps it off and logs a warning.
    pub fn set_javascript(&mut self, enabled: bool) {
        if enabled && !self.scripts_allowed {
            log::warn!(
                "JavaScript is not available: the thread that runs the page has too small a stack (see `ulimit -s`)"
            );
        }
        self.javascript = enabled && self.scripts_allowed;
    }

    /// True if the current document was created with JavaScript on.
    pub fn document_has_scripting(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.scripting())
    }

    // ----- The document state -----

    /// The state of the current document.
    pub fn document_state(&self) -> Option<&DocumentState> {
        self.doc.as_deref()
    }

    /// Takes the state of the current document out of the page, for a
    /// script runtime that runs a task (ADR 0028 section 2). Until
    /// [`Page::return_document_state`], the page has no document: queries
    /// give empty values (`title()` is empty, `scroll_position()` is
    /// zero), and a navigation or reload in this time saves scroll 0 into
    /// the history entry, so a script task must end before a navigation
    /// commits. Network completions stay queued in the loader meanwhile
    /// ([`Page::process_network`] does nothing, [`Page::wait_until_loaded`]
    /// returns at once); they are handled after the return, in their
    /// order. Moving the box costs a pointer copy.
    ///
    /// The page's font context goes with the state (layout queries of the
    /// task use it, [`DocumentState::query_layout`]); the page keeps an
    /// empty one until the return.
    pub fn take_document_state(&mut self) -> Option<Box<DocumentState>> {
        // A task reads the animations at the time of the frame grid now.
        self.catch_up_animations();
        let mut state = self.doc.take()?;
        // The media elements know the page time of the task (`play()` and
        // `currentTime` in a task that a jump of virtual time started).
        state.set_media_time(self.clock.now());
        self.lent = true;
        let fonts = std::mem::replace(&mut self.fonts, FontContext::empty());
        *self.lent_fonts.borrow_mut() = Some(fonts);
        Some(state)
    }

    /// Gives back the state that [`Page::take_document_state`] took and
    /// processes the DOM changes of the task. A state that is not the
    /// current document's (the page navigated meanwhile) is dropped.
    pub fn return_document_state(&mut self, mut state: Box<DocumentState>) {
        self.lent = false;
        if let Some(fonts) = self.lent_fonts.borrow_mut().take() {
            self.fonts = fonts;
        }
        if self.doc.is_some() {
            log::debug!("a document came back after a navigation; dropped");
            return;
        }
        state.sync();
        self.doc = Some(state);
        // The task may have inserted, changed or removed `iframe` elements.
        self.update_frames(FrameId::TOP);
    }

    /// Changes the DOM of the current document with `change` (through the
    /// change functions of `swb_dom`), then processes the changes: loads
    /// of inserted elements start, removed stylesheets go away, the frames
    /// of `iframe` elements are made, navigated or destroyed, and the
    /// styles and the layout are computed again when needed. Returns
    /// `None` without a document.
    pub fn change_dom<R>(&mut self, change: impl FnOnce(&mut Document) -> R) -> Option<R> {
        let result = self.doc.as_deref_mut()?.change_dom(change);
        self.update_frames(FrameId::TOP);
        self.check_load_after_frame_removal();
        Some(result)
    }

    /// The document state and the font context, for the calls that lay
    /// out.
    fn parts(&mut self) -> Option<(&mut DocumentState, &mut FontContext)> {
        // What the caller computes sees the animations at the time of the
        // frame grid now (ADR 0044 section 2).
        self.catch_up_animations();
        Some((self.doc.as_deref_mut()?, &mut self.fonts))
    }

    // ----- Navigation -----

    /// Navigates to `url`, as if the user typed it (the request has no
    /// initiator). The new history entry is added when the document
    /// arrives. A URL with a fragment that equals the document's apart
    /// from the fragment scrolls to the fragment instead of loading (HTML
    /// "navigate to a fragment", as for links), unless a load is in
    /// progress or the page shows an error.
    pub fn navigate(&mut self, url: Url) {
        self.downloads.user_clicked();
        if self.navigate_to_fragment(&url) {
            return;
        }
        self.start_navigation(url, None, HistoryHandling::Push, None, None);
        self.note_user_navigation();
        if let Some(pending) = &mut self.pending {
            pending.from_browser = true;
        }
    }

    /// The pending navigation is the user's.
    fn note_user_navigation(&mut self) {
        self.maker.dialogs.allow();
        if let Some(pending) = &mut self.pending {
            // With new windows, other pages can navigate this one while the request runs.
            pending.by_user = self.downloads.is_enabled() || self.new_windows.are_enabled();
        }
    }

    /// Navigates with a request: a `GET`, or a `POST` with a body (form
    /// submission). The request's initiator decides the `SameSite` context
    /// (ADR 0012). Other headers of the request are not kept in the
    /// history; a reload sends the URL and the body again.
    pub fn navigate_with(&mut self, request: Request) {
        let post = post_data(&request);
        let initiator = request.initiator.clone().map(|origin| Initiator {
            origin,
            url: about_blank(),
            policy: swb_net::ReferrerPolicy::default(),
            partition: None,
        });
        self.start_navigation(request.url, post, HistoryHandling::Push, None, initiator);
    }

    /// Follows a link. A link to a fragment of the current document scrolls
    /// to it instead of loading. Links with a scheme that cannot be loaded
    /// (`javascript:`, `mailto:` and others) are ignored. Returns true if a
    /// navigation started or the page scrolled.
    pub fn follow_link(&mut self, link: Url) -> bool {
        let initiator = self.document_initiator();
        self.follow_link_as(link, initiator)
    }

    /// [`Page::follow_link`] for a link of the document `initiator`.
    pub(super) fn follow_link_as(&mut self, link: Url, initiator: Option<Initiator>) -> bool {
        if !is_loadable(&link) {
            log::info!("ignoring a link with the scheme {}:", link.scheme());
            return false;
        }
        if !self.may_load_subresource(&link) {
            log::warn!("not allowed to load local resource {link}");
            return false;
        }
        if self.navigate_to_fragment(&link) {
            return true;
        }
        self.start_navigation(link, None, HistoryHandling::Push, None, initiator);
        true
    }

    /// If `url` is the current document with a fragment (and nothing is
    /// loading), scrolls to the fragment, adds a history entry and returns
    /// true (HTML "navigate to a fragment",
    /// <https://html.spec.whatwg.org/multipage/browsing-the-web.html#scroll-to-fragid>).
    /// An error page is not the document of its URL: a navigation loads it
    /// again.
    fn navigate_to_fragment(&mut self, url: &Url) -> bool {
        let Some(fragment) = url.fragment() else {
            return false;
        };
        if self.pending.is_some() || self.state == LoadState::Failed || !self.is_same_document(url)
        {
            return false;
        }
        let fragment = fragment.to_owned();
        self.save_scroll();
        // The entry shows the same document: it keeps the POST body and the
        // initiator of the document's entry, because a reload of it
        // requests that document again.
        let current = self.history.current().map(|e| &e.commit);
        self.history.push(Commit {
            url: url.clone(),
            post: current.and_then(|c| c.post.clone()),
            initiator: current.and_then(|c| c.initiator.clone()),
            document: self.document_number,
        });
        let old_url = self.doc.as_ref().map(|d| d.url().to_string());
        let target = self.set_target(Some(&fragment));
        self.set_document_url(url.clone());
        self.scroll_to_fragment(&fragment);
        self.focus_fragment_target(target);
        self.sync_history_info();
        if let Some(old_url) = old_url {
            self.same_document_events(None, Some((old_url, url.to_string())));
        }
        true
    }

    /// Reloads the current page and keeps the scroll position. While a
    /// navigation is pending, restarts that navigation instead; a pending
    /// `POST` is dropped and the current entry is reloaded (as Chromium
    /// does), so that the reload does not send that form again. Limits: if
    /// the current entry is itself a `POST` result, the reload sends its
    /// body again; without a committed entry, a reload does nothing and
    /// the pending `POST` goes on. A reload requests the entry again with
    /// its `POST` body and its initiator (ADR 0012, ADR 0013).
    pub fn reload(&mut self) {
        self.reload_by(false);
        self.note_user_navigation();
    }

    /// [`Page::reload`] around the HTTP cache: neither the document nor what
    /// it loads until its `load` event comes from there.
    pub fn reload_around_cache(&mut self) {
        self.around_cache = true;
        self.reload();
        self.around_cache = false;
    }

    /// [`Page::reload`] for `location.reload()` and `history.go(0)`: a script's reload has the
    /// document itself as its source, so the request names it as the referrer (measured, case
    /// `referrer-nav-reload`); the reload of the user keeps the source of the entry.
    pub(super) fn reload_by_script(&mut self) {
        self.reload_by(true);
    }

    fn reload_by(&mut self, script: bool) {
        if let Some(pending) = self.pending.clone()
            && pending.post.is_none()
        {
            self.start_navigation(
                pending.url,
                pending.post,
                pending.handling,
                pending.restore_scroll,
                pending.initiator,
            );
            if pending.no_file {
                self.forbid_file();
            }
            // It is still the navigation of the user (`windows.rs`: it cuts the pair).
            if let Some(again) = &mut self.pending {
                again.by_user = pending.by_user;
                again.from_browser = pending.from_browser;
            }
            return;
        }
        if let Some(entry) = self.history.current().cloned() {
            let scroll = self.scroll_position();
            let initiator = if script {
                self.document_initiator()
            } else {
                entry.commit.initiator
            };
            self.start_navigation(
                entry.commit.url,
                entry.commit.post,
                HistoryHandling::Reload,
                Some(scroll),
                initiator,
            );
        }
    }

    /// Stops loading: cancels the pending navigation and the subresource
    /// requests. The current document stays; stylesheets that did not
    /// arrive are skipped.
    pub fn stop(&mut self) {
        if !self.is_loading() {
            return;
        }
        if self.script.is_some() {
            self.run_task(swb_web::ScriptRuntime::abort_document);
            self.abort_frame_documents();
        }
        if let Some(id) = self.document_request.take() {
            // Frees the thread of navigations.
            self.loader.cancel(id);
        }
        self.loader.cancel_all();
        self.loader.set_cache_mode(CacheMode::Default);
        self.pending = None;
        self.url = self.doc.as_ref().map(|d| d.url().clone());
        if let Some((doc, fonts)) = self.parts() {
            doc.stop_loading(fonts);
        }
        self.stop_frames();
        self.state = match self.downloads.take_document() {
            Some((LoadState::Failed, error)) if self.doc.is_some() => {
                self.error = error;
                LoadState::Failed
            }
            _ if self.doc.is_some() => LoadState::Complete,
            _ => LoadState::Idle,
        };
    }

    /// Goes back in the session history. Returns false if there is no
    /// previous entry.
    pub fn go_back(&mut self) -> bool {
        let went = self.traverse(-1);
        if went {
            self.note_user_navigation();
        }
        went
    }

    /// Goes forward in the session history. Returns false if there is no
    /// next entry.
    pub fn go_forward(&mut self) -> bool {
        let went = self.traverse(1);
        if went {
            self.note_user_navigation();
        }
        went
    }

    /// True if there is a previous history entry.
    pub fn can_go_back(&self) -> bool {
        self.history_index() > 0
    }

    /// True if there is a next history entry.
    pub fn can_go_forward(&self) -> bool {
        self.history_index() + 1 < self.history.len()
    }

    /// The history index that back and forward start from: the target of a
    /// pending traversal, otherwise the current entry.
    fn history_index(&self) -> usize {
        match self.pending {
            Some(PendingNavigation {
                handling: HistoryHandling::Traverse(index),
                ..
            }) => index,
            _ => self.history.index(),
        }
    }

    /// Goes to the history entry of a `POST` result without sending the
    /// request again: shows a page that asks for a reload (as Chromium's
    /// form resubmission page). The entry keeps its body, so a reload
    /// sends it.
    fn traverse_to_post(&mut self, target: usize, commit: Commit) {
        self.loader.cancel_all();
        self.abandon_frame_loads();
        if let Some(id) = self.document_request.take() {
            self.loader.cancel(id);
        }
        self.pending = Some(PendingNavigation {
            handling: HistoryHandling::Traverse(target),
            restore_scroll: None,
            url: commit.url.clone(),
            post: commit.post,
            initiator: commit.initiator,
            redirected: false,
            response: None,
            download: None,
            no_file: false,
            opener_policy: crate::windows::Policy::default(),
            by_user: false,
            from_browser: false,
            cache: CacheMode::Default,
            head_seen: None,
            sent_referrer: None,
        });
        self.url = Some(commit.url);
        self.show_message(
            "Confirm form resubmission",
            "This page was the result of a form submission. \
             Reload the page to send the form data again.",
        );
    }

    fn traverse(&mut self, delta: isize) -> bool {
        let Some(target) = self.history_index().checked_add_signed(delta) else {
            return false;
        };
        let Some(Entry {
            commit,
            scroll,
            state,
            manual_scroll,
        }) = self.history.get(target).cloned()
        else {
            return false;
        };
        let same_document =
            self.pending.is_none() && self.doc.is_some() && commit.document == self.document_number;
        if !same_document && commit.post.is_some() {
            self.traverse_to_post(target, commit);
            return true;
        }
        if same_document {
            // The entry shows the current document (its URL differs only
            // in the fragment): restore its scroll position without
            // loading.
            self.save_scroll();
            self.history.go_to(target);
            let old_url = self.doc.as_ref().map(|d| d.url().clone());
            let fragment_target = self.set_target(commit.url.fragment());
            self.set_document_url(commit.url.clone());
            if !manual_scroll {
                self.restore_scroll(scroll);
            }
            self.focus_fragment_target(fragment_target);
            self.sync_history_info();
            // `hashchange` only if the URLs differ in the fragment alone.
            let hash_change = old_url
                .filter(|old| {
                    old.fragment() != commit.url.fragment()
                        && strip_fragment(old) == strip_fragment(&commit.url)
                })
                .map(|old| (old.to_string(), commit.url.to_string()));
            self.same_document_events(state, hash_change);
            return true;
        }
        self.start_navigation(
            commit.url,
            None,
            HistoryHandling::Traverse(target),
            (!manual_scroll).then_some(scroll),
            commit.initiator,
        );
        true
    }

    /// Starts loading a document, with a `POST` request if `post` is
    /// given. Cancels all requests that are still running: those of a
    /// previous pending navigation and those of the current document's
    /// subresources.
    ///
    /// `initiator` is the origin of the document that started the
    /// navigation (a link or a form), or `None` if the user started it
    /// (address bar). Cookies use it for `SameSite`, and a `POST` sends it
    /// as `Origin` (ADR 0012). The history entry keeps it, so that a reload
    /// and back and forward use it again.
    fn start_navigation(
        &mut self,
        url: Url,
        post: Option<PostData>,
        handling: HistoryHandling,
        restore_scroll: Option<Point>,
        initiator: Option<Initiator>,
    ) {
        // `Sec-Fetch-User`: the user typed the URL, or clicked in the document.
        let user_activated = initiator.is_none()
            || self
                .frames
                .has_transient_activation(FrameId::TOP, self.clock.now());
        self.start_navigation_as(
            url,
            post,
            handling,
            restore_scroll,
            initiator,
            user_activated,
        );
    }

    /// [`Self::start_navigation`] with the value of `Sec-Fetch-User` given: false for a
    /// navigation that no user action started, such as a refresh, also within the
    /// transient activation of a click.
    fn start_navigation_as(
        &mut self,
        url: Url,
        post: Option<PostData>,
        handling: HistoryHandling,
        restore_scroll: Option<Point>,
        initiator: Option<Initiator>,
        user_activated: bool,
    ) {
        // The response may be a file, and then the document stays: it goes on until
        // another one takes its place.
        let keeps_document = self.downloads.is_enabled() && self.doc.is_some();
        if keeps_document {
            if let Some(id) = self.document_request.take() {
                self.loader.cancel(id);
            }
            if self.state != LoadState::LoadingDocument {
                self.downloads.note_document(self.state, self.error.take());
            }
        } else {
            self.loader.cancel_all();
            // The mode of the last page is not the one of this request.
            self.loader.set_cache_mode(CacheMode::Default);
            if let Some(doc) = self.doc.as_deref_mut() {
                doc.requests = crate::resources::Requests::default();
                doc.preloads = crate::document::preload::Preloads::default();
            }
            // The requests of the frames were cancelled too.
            self.abandon_frame_loads();
        }
        self.frames.top_mut().refresh = None;
        let slot = self.downloads.slot();
        let head_seen = Arc::new(HeadSeen::default());
        let sent_referrer = Arc::new(SentReferrer::default());
        let mut request = document_request(url.clone(), post.clone());
        let around = std::mem::take(&mut self.around_cache);
        // Measured in Chromium: a reload validates the document, and its
        // subresources follow the normal rules; back and forward take all from
        // the cache, also what is stale.
        let cache = match handling {
            _ if around => CacheMode::Reload,
            HistoryHandling::Traverse(_) => CacheMode::ForceCache,
            _ => CacheMode::Default,
        };
        request.cache = match handling {
            HistoryHandling::Reload if !around => CacheMode::NoCache,
            _ => cache,
        };
        if let Some(initiator) = &initiator {
            initiator.sign(&mut request);
        }
        request.user_activated = user_activated;
        self.pending = Some(PendingNavigation {
            handling,
            restore_scroll,
            url: url.clone(),
            post,
            initiator,
            redirected: false,
            response: None,
            download: slot.clone(),
            no_file: false,
            opener_policy: crate::windows::Policy::default(),
            by_user: false,
            from_browser: false,
            cache,
            head_seen: Some(Arc::clone(&head_seen)),
            sent_referrer: Some(Arc::clone(&sent_referrer)),
        });
        self.state = LoadState::LoadingDocument;
        self.error = None;
        request.head_seen = Some(head_seen);
        request.sent_referrer = Some(sent_referrer);
        request.download = slot;
        // The images and the API calls of the old document may fill their pools.
        let id = if keeps_document {
            self.loader.start_navigation(request)
        } else {
            self.loader.start(request)
        };
        self.document_request = Some(id);
        log::info!("navigating to {url}");
        // Keep showing the old page until the new document arrives, but
        // show the new URL in the address bar.
        self.url = Some(url);
    }

    /// Updates the session history for the document that just arrived.
    /// Returns where to scroll after the first layout.
    ///
    /// A `POST` that redirects is followed by a `GET`
    /// ("POST/redirect/GET"), so its history entry keeps no body and a
    /// reload does not send the form again. (A 307 or 308 redirect keeps
    /// the method; its entry has no body either, a deliberate
    /// simplification.) It still gets a new history entry when it
    /// redirects to the URL of the current entry. Deviation: the HTML
    /// standard turns every navigation to the current URL into a
    /// replacement; Chromium (measured) adds an entry for a `POST`, and so
    /// does swb.
    fn commit_navigation(&mut self, url: &Url) -> Option<ScrollTarget> {
        self.save_scroll();
        let pending = self.pending.take();
        self.document_number += 1;
        let redirected_post = pending
            .as_ref()
            .is_some_and(|p| p.redirected && p.post.is_some());
        let commit = Commit {
            url: url.clone(),
            post: pending
                .as_ref()
                .filter(|p| !p.redirected)
                .and_then(|p| p.post.clone()),
            initiator: pending.as_ref().and_then(|p| p.initiator.clone()),
            document: self.document_number,
        };
        match pending.as_ref().map(|p| p.handling) {
            Some(HistoryHandling::Push) if redirected_post => self.history.push_new(commit),
            Some(HistoryHandling::Push) | None => self.history.push(commit),
            Some(HistoryHandling::Replace) => self.history.replace_document(commit),
            Some(HistoryHandling::Reload) => self.history.replace_current(commit),
            Some(HistoryHandling::Traverse(index)) => {
                self.history.go_to(index);
                self.history.replace_current(commit);
            }
        }
        match pending.and_then(|p| p.restore_scroll) {
            Some(position) => Some(ScrollTarget::Position(position)),
            None => url.fragment().map(|f| ScrollTarget::Fragment(f.to_owned())),
        }
    }

    /// Records the status and the body size of the response of the pending
    /// navigation, for the navigation entry of the performance timeline.
    pub(super) fn set_response(&mut self, status: u16, body_bytes: u64) {
        if let Some(pending) = &mut self.pending {
            pending.response = Some((status, body_bytes));
        }
    }

    /// How the pending navigation reaches its document, for scripts
    /// (`performance.navigation`, the navigation entry).
    pub(super) fn navigation_info(&self) -> swb_web::NavigationInfo {
        let Some(pending) = &self.pending else {
            return swb_web::NavigationInfo::default();
        };
        let (status, body_bytes) = pending.response.unwrap_or_default();
        swb_web::NavigationInfo {
            kind: match pending.handling {
                HistoryHandling::Reload => swb_web::NavigationKind::Reload,
                HistoryHandling::Traverse(_) => swb_web::NavigationKind::BackForward,
                HistoryHandling::Push | HistoryHandling::Replace => {
                    swb_web::NavigationKind::Navigate
                }
            },
            status,
            body_bytes,
        }
    }

    /// Records that the document of the pending navigation arrived after a
    /// redirect (see [`Page::commit_navigation`]).
    pub(super) fn set_redirected(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.redirected = true;
        }
    }

    /// Stores the scroll position in the current history entry.
    fn save_scroll(&mut self) {
        let scroll = self.scroll_position();
        if let Some(entry) = self.history.current_mut() {
            entry.scroll = scroll;
        }
    }

    /// True if `url` is the URL of the current document, ignoring the
    /// fragment.
    fn is_same_document(&self, url: &Url) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|d| strip_fragment(d.url()) == strip_fragment(url))
    }

    fn set_document_url(&mut self, url: Url) {
        self.url = Some(url.clone());
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.set_url(url);
        }
    }

    /// The origin of the current document: the initiator of its
    /// subresource requests and of the navigations it starts.
    fn document_initiator(&self) -> Option<Initiator> {
        self.doc.as_ref().map(|d| d.navigation_initiator())
    }

    /// True if the current document may load `url` (see
    /// [`DocumentState::may_load`]). Without a document, only loadable
    /// schemes other than `file:`.
    pub(super) fn may_load_subresource(&self, url: &Url) -> bool {
        match &self.doc {
            Some(doc) => doc.may_load(url),
            None => is_loadable(url) && url.scheme() != "file",
        }
    }

    // ----- Accessors -----

    /// The URL to show to the user: the URL being loaded, or the document
    /// URL.
    pub fn url(&self) -> Option<&Url> {
        self.url.as_ref()
    }

    /// The document title.
    pub fn title(&self) -> &str {
        self.doc.as_ref().map_or("", |d| d.title())
    }

    /// The loading state. A document with a script runtime loads until its
    /// `load` event fired.
    pub fn load_state(&self) -> LoadState {
        match self.state {
            LoadState::Complete | LoadState::LoadingResources
                if self.doc.as_ref().is_some_and(|d| d.is_loading())
                    || self.load_event_pending()
                    || self.frames_loading() =>
            {
                LoadState::LoadingResources
            }
            LoadState::LoadingResources => LoadState::Complete,
            state => state,
        }
    }

    /// The error of a failed navigation.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The cookie jar of the page's fetcher, if it has one. The network
    /// fetcher and the fixture replay have one; `document.cookie` reads
    /// and writes it (ADR 0028 section 12).
    pub fn cookie_jar(&self) -> Option<&CookieJar> {
        self.loader.cookie_jar()
    }

    /// True while the document or subresources are loading.
    pub fn is_loading(&self) -> bool {
        matches!(
            self.load_state(),
            LoadState::LoadingDocument | LoadState::LoadingResources
        )
    }

    /// The document, if one is loaded.
    pub fn document(&self) -> Option<&Document> {
        self.doc.as_ref().map(|d| d.dom())
    }

    /// The computed styles (after [`Page::update_layout`]).
    pub fn styles(&self) -> Option<&StyleMap> {
        self.doc.as_ref()?.styles()
    }

    /// The fragment tree (after [`Page::update_layout`]).
    pub fn fragments(&self) -> Option<&FragmentTree> {
        self.doc.as_ref()?.fragments()
    }

    /// The elements that match a selector list, in tree order (as
    /// `querySelectorAll`). `None` if the selector list is invalid or there
    /// is no document.
    pub fn query_selector_all(&self, selectors: &str) -> Option<Vec<NodeId>> {
        self.doc.as_ref()?.query_selector_all(selectors)
    }

    /// The union of the border boxes of an element as painted, in document
    /// coordinates (CSS px), if it has a box: with the scroll offsets of
    /// scroll containers, and with transforms and fixed and sticky
    /// positioning at the current scroll position (as
    /// `getBoundingClientRect()` plus the scroll offset).
    pub fn element_box(&mut self, node: NodeId) -> Option<swb_layout::Rect> {
        let (doc, fonts) = self.parts()?;
        doc.element_box(node, fonts)
    }

    /// True if the element is visible as Playwright defines it: a box with
    /// a non-empty bounding box and `visibility` other than `hidden` (or
    /// `collapse`).
    pub fn is_visible(&mut self, node: NodeId) -> bool {
        let Some(rect) = self.element_box(node) else {
            return false;
        };
        rect.width > 0.0
            && rect.height > 0.0
            && self
                .styles()
                .and_then(|styles| styles.get(node))
                .is_some_and(|style| style.visibility == swb_style::Visibility::Visible)
    }

    /// The font context.
    pub fn fonts(&mut self) -> &mut FontContext {
        &mut self.fonts
    }

    /// The viewport size in CSS px.
    pub fn viewport(&self) -> Size {
        self.view.viewport
    }

    /// The device pixel ratio.
    pub fn scale(&self) -> f32 {
        self.view.scale
    }

    /// The scroll position in CSS px.
    pub fn scroll_position(&self) -> Point {
        self.doc.as_ref().map_or(Point::default(), |d| d.scroll)
    }
}

/// An empty frame tree with the log of the page's user activations.
fn new_frames(activations: &Rc<crate::frames::ActivationLog>) -> Box<Frames> {
    let mut frames = Box::new(Frames::new());
    frames.activations = Rc::clone(activations);
    frames
}

/// The request for a document: a `GET`, or a `POST` with `post` as the
/// body.
fn document_request(url: Url, post: Option<PostData>) -> Request {
    match post {
        Some(post) => Request::post(
            url,
            post.body.to_vec(),
            &post.content_type,
            Destination::Document,
        ),
        None => Request::get(url, Destination::Document),
    }
}

/// The body of a `POST` request with its content type.
fn post_data(request: &Request) -> Option<PostData> {
    (request.method == Method::Post).then(|| PostData {
        body: request.body.as_deref().unwrap_or_default().into(),
        content_type: request
            .headers
            .get("content-type")
            .unwrap_or("application/x-www-form-urlencoded")
            .to_owned(),
    })
}

/// True for URL schemes that the browser can load.
pub(crate) fn is_loadable(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "file" | "data" | "about")
}

pub(crate) fn about_blank() -> Url {
    Url::parse("about:blank").expect("about:blank is a valid URL")
}

fn strip_fragment(url: &Url) -> Url {
    let mut u = url.clone();
    u.set_fragment(None);
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loadable_schemes() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(is_loadable(&u("https://a.test/")));
        assert!(is_loadable(&u("data:text/html,x")));
        assert!(!is_loadable(&u("javascript:void(0)")));
        assert!(!is_loadable(&u("mailto:a@b.test")));
    }
}
