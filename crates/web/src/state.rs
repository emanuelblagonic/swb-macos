//! The binding state of a runtime (ADR 0028 sections 2 and 4, ADR 0031
//! section 5): the runtime's host data. It has two parts.
//!
//! - [`WebState`] holds what belongs to the agent, the whole runtime: the
//!   glue, the event loop, the console, the registry of the message ports,
//!   the table of the `WindowProxy` objects.
//! - [`DocState`] holds what belongs to one document and its `Window`: the
//!   document while the engine lends it for a task, the wrapper vector (one
//!   wrapper per node, indexed by `NodeId`), the side table of the
//!   `[SameObject]` objects of nodes, the event listeners of nodes and of the
//!   window, the window's current event, the clock, the timers and the
//!   objects of the window.
//!
//! The collector traces both, so wrappers, their expandos, `WeakMap` entries
//! keyed by them and listeners live as long as the runtime.
//!
//! One document is the current one (`state.doc`), and the bindings read it
//! as they read a field. A native switches at its entry when its `this`, or
//! without a `this` its realm, belongs to another document, and back at its
//! exit ([`enter_call`], [`leave`]; the glue calls them). While a runtime has
//! one document, that is one comparison. The switch holds across re-entry:
//! each native that switched restores what it found.
//!
//! Access from the bindings follows the rule of ADR 0028 section 2: a
//! function copies what it needs out of the DOM ([`dom`]), releases the
//! borrow, and only then allocates or calls script.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::{Document, NodeData, NodeId, ns};
use swb_js::{ClassId, Gc, HostData, HostState, Object, Runtime, Tracer, Value, VmError, VmResult};

use crate::bindings::{self as b, Cx, GlueState};
use crate::clock::DocumentClock;
use crate::event_loop::EventLoop;
use crate::events::{Handlers, Listeners};
use crate::generated as g;
use crate::host::EngineHost;
use crate::runtime::ConsoleBuffer;
use crate::timers::Timers;

mod documents;
mod moved;

pub(crate) use documents::*;
pub(crate) use moved::*;

/// The `[SameObject]` objects that belong to a node (the side table's
/// second key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Slot {
    /// `Node.childNodes`.
    ChildNodes,
    /// `ParentNode.children`.
    Children,
    /// `Element.classList`.
    ClassList,
    /// `Element.attributes`.
    Attributes,
    /// `HTMLElement.dataset`.
    Dataset,
    /// A `DOMTokenList` of the attribute with this name (`relList`,
    /// `sizes`, `blocking`, `sandbox`, `htmlFor`).
    TokenList(&'static str),
    /// `table.rows`, `tBodies`, `tr.cells`, `select.options` and the
    /// other lists of an element (feature 6c).
    ElementList(crate::dom::ElementList),
    /// `SVGElement.className`.
    ClassName,
    /// `Document.implementation`.
    Implementation,
    /// `ElementCSSInlineStyle.style`.
    Style,
    /// `document.forms` and the other collections of a document.
    Collection(crate::dom::DocCollection),
    /// `validity` of a form control (`ValidityState`).
    Validity,
    /// `ElementInternals` and its `CustomStateSet`.
    Internals,
    CustomStates,
    /// `error` of a media element (`MediaError`).
    MediaError,
    /// `document.styleSheets` (`StyleSheetList`).
    StyleSheets,
    /// `textTracks` of a media element (`TextTrackList`).
    TextTracks,
    /// The 2D context of a `canvas` element (`getContext('2d')`, ADR 0051).
    Canvas2d,
    /// The WebGL 2 context of a `canvas` element (`getContext('webgl2')`,
    /// ADR 0060).
    #[cfg(feature = "webgl")]
    WebGl,
    /// `input.files` (`FileList`), replaced when the files change.
    Files,
    /// `document.fonts` (`FontFaceSet`, ADR 0051 section 13).
    Fonts,
    /// The `FontFace` object of the face with this number, on the document
    /// node.
    FontFace(u32),
}

/// The parsed tokens of token lists by element and attribute name.
pub(crate) type TokenCache = HashMap<(NodeId, swb_dom::LocalName), Rc<Vec<String>>>;

/// The elements of the window's named properties by `name`: the first one
/// and how many there are (up to 2).
pub(crate) type WindowNames = HashMap<String, (NodeId, u8)>;

/// The key of a document in a runtime: its index in [`WebState::docs`]. The
/// first document has the key 0.
pub(crate) type DocKey = u32;

/// A node and the document of the runtime whose arena holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Place {
    pub(crate) key: DocKey,
    pub(crate) node: NodeId,
}

impl Place {
    /// The node `node` of the document `key`.
    pub(crate) fn new(key: DocKey, node: NodeId) -> Place {
        Place { key, node }
    }
}

/// The binding state of a runtime: what belongs to the agent.
#[derive(Default)]
pub(crate) struct WebState {
    glue: GlueState,
    /// The method of `WritableStreamDefaultWriter` that is running
    /// (`"write"` or `"close"`): a compression stream names it in the
    /// message of an error that its algorithm makes synchronously inside
    /// the call, as Chromium does.
    pub(crate) writer_call: Option<&'static str>,
    /// The current document.
    pub(crate) doc: Box<DocState>,
    /// The other documents of the runtime by key; the entry of the current
    /// document is empty.
    pub(crate) docs: Vec<Option<Box<DocState>>>,
    /// The key of the document of each realm, by realm.
    realm_docs: Vec<DocKey>,
    /// The functions of the cross-origin objects by (realm, name), made at
    /// their first read (`window_proxy.rs`): at most 16 per realm.
    pub(crate) cross_origin_functions: HashMap<(u32, &'static str), Gc<Object>>,
    /// The `WindowProxy` of each live frame that the runtime has seen (HTML
    /// gives a browsing context one `WindowProxy`; ADR 0031 section 5). The
    /// entry of a destroyed frame goes: nothing can ask for its proxy again,
    /// and scripts that hold it keep it alive.
    pub(crate) window_proxies: HashMap<u32, Gc<Object>>,
    /// The frame registry of the page (`frames.rs`); `None` in a runtime
    /// without a page.
    pub(crate) frame_host: Option<Rc<RefCell<dyn crate::host::FrameHost>>>,
    /// The number of frames of the page besides the top-level one, which
    /// the page keeps current: the paths of a page without frames read one
    /// number.
    pub(crate) frame_count: Rc<Cell<usize>>,
    /// The documents besides the first that the task borrowed so far: the
    /// page takes them back after the task.
    pub(crate) lent: Vec<DocKey>,
    /// The frame of the current document, for the console's messages.
    pub(crate) console_frame: Rc<Cell<u32>>,
    /// True after a warning about the budget of realms (ADR 0031 section 11).
    pub(crate) realm_budget_warned: bool,
    /// True after a warning about a member of a window of another tab (ADR 0171).
    pub(crate) other_page_warned: bool,
    /// The realm of the objects that the running native makes, if `this` lives
    /// in another realm than its document's: a node that moved keeps its realm
    /// (measured, ADR 0031 "Done (feature 12b2)"). [`NO_RECEIVER`] otherwise.
    receiver: u32,
    /// The mutation observers of the agent (`mutation_observer.rs`).
    pub(crate) mutation: crate::mutation_observer::MutationState,
    /// The callback of every handler listener (`events/handlers.rs`): a node
    /// that moves to another document keeps its listeners.
    pub(crate) handler_marker: Option<Gc<Object>>,
    /// True when a document besides the first reached its load event: the
    /// runtime stops running tasks, and the page fires the event.
    pub(crate) frame_load_due: bool,
    /// Values that the host holds across runs (the result of an
    /// evaluation while it is serialized, the serializer).
    pub(crate) pinned: Vec<Value>,
    /// The class of the named properties object of the global object
    /// (`WindowProperties`, registered after the generated classes).
    pub(crate) window_properties: Option<ClassId>,
    /// The class of the handlers of the `adoptedStyleSheets` arrays, and
    /// their traps by realm (`adopted.rs`).
    pub(crate) adopted_handler: Option<ClassId>,
    pub(crate) adopted_traps: HashMap<u32, crate::adopted::Traps>,
    /// The parsed selector lists of `querySelector*`, `matches` and
    /// `closest`, by text (the page that calls them in a loop parses each
    /// string once).
    pub(crate) selectors: HashMap<String, Rc<swb_css::SelectorList>>,
    /// The console buffer of the page (also written by the reports of
    /// exceptions in event listeners).
    pub(crate) console: Arc<ConsoleBuffer>,
    /// The task queue and the state of the microtask checkpoint and the
    /// error reports. A task remembers its document.
    pub(crate) event_loop: EventLoop,
    /// The store of the runtime when the engine lends none (`storage.rs`).
    pub(crate) own_storage: Option<crate::storage::SharedStorage>,
    /// The Blob URLs of the agent (`file_api/urls.rs`; same-origin documents
    /// and their workers resolve each other's).
    pub(crate) blob_urls: crate::file_api::BlobUrlStore,
    /// The blob vectors that Blob URL requests and `FileReader` reads hold
    /// until their task runs (`file_api/mod.rs`).
    pub(crate) held_blobs: crate::file_api::HeldBlobs,
    /// True after the warning about a failed `FileReader` read.
    pub(crate) reader_warned: bool,
    /// The message ports of the runtime and the budget of the messages that it sent
    /// (`message_port.rs`).
    pub(crate) ports: Rc<crate::message_port::Ports>,
    /// What large messages cost this runtime (`messaging.rs`).
    pub(crate) message_cost: crate::messaging::MessageCost,
    /// The `NodeIterator` objects of the runtime (`node_iterator.rs`).
    pub(crate) iterators: crate::node_iterator::IteratorTable,
    /// The live ranges of the runtime (`range.rs`).
    pub(crate) ranges: crate::range::RangeTable,
    /// The base URLs of classic scripts by number, for the referrer of
    /// `import()`; shared by the documents of the runtime
    /// (`scripts/module_map.rs`).
    pub(crate) script_bases: crate::scripts::module_map::ScriptBases,
    /// The custom element definitions and reactions of the agent
    /// (`custom_elements/`).
    pub(crate) custom: crate::custom_elements::Agent,
    /// The event types for which a listener or handler was ever added
    /// (`events/listened.rs`).
    pub(crate) listened: crate::events::Listened,
    /// What the runtimes of the page share, for the workers that this one makes.
    pub(crate) page: crate::runtime::PageShared,
    /// The workers that the documents of the runtime made (`workers.rs`).
    pub(crate) workers: crate::workers::OwnedWorkers,
    /// The URL of the worker, for the lines of the console; `None` in the runtime of a
    /// page.
    pub(crate) console_worker: Option<Arc<str>>,
    /// What the runtime of a worker has besides; `None` in the runtime of a
    /// page (`worker_global.rs`).
    pub(crate) worker: Option<Box<crate::worker_global::WorkerScope>>,
    /// The state of the streams (`streams/`).
    pub(crate) streams: crate::streams::StreamsState,
    /// The bodies of `fetch()` responses that arrive in parts
    /// (`fetch/network.rs`).
    pub(crate) bodies: crate::fetch::network::Bodies,
    /// The store of WebAssembly and the modules that wait (`wasm/`).
    pub(crate) wasm: crate::wasm::WasmState,
    /// The `WebSocket` objects that have not ended (`web_socket.rs`).
    pub(crate) sockets: Rc<crate::live_table::LiveTable>,
    /// The connections and transactions of `IndexedDB` (`indexed_db.rs`).
    pub(crate) idb: crate::indexed_db::Agent,
    /// The `EventSource` objects that are not closed (`event_source.rs`).
    pub(crate) event_sources: Rc<crate::live_table::LiveTable>,
    /// The WebGL contexts of the runtime and their GPU process (`webgl/`);
    /// `None` without a GPU host.
    #[cfg(feature = "webgl")]
    pub(crate) webgl: Option<Rc<crate::webgl::PageGl>>,
}

/// The binding state of one document and its `Window`.
#[derive(Default)]
pub(crate) struct DocState {
    /// The key of the document.
    pub(crate) key: DocKey,
    /// The realm of the document's `Window`.
    pub(crate) realm: u32,
    /// The number of the document's frame in the page's frame registry.
    pub(crate) frame: u32,
    /// True when the document's frame was destroyed or has another document
    /// (ADR 0031 section 5): the runtime keeps the document, so that its
    /// nodes stay readable; its tasks do not run and no script starts in it.
    pub(crate) retired: bool,
    /// The document that took over this document's `Window` (HTML "initial
    /// about:blank" reuse): the tasks of the window run there.
    pub(crate) forward: Option<DocKey>,
    /// True when a sandbox without `allow-scripts` stops the document's
    /// scripts; other documents can still reach its nodes.
    pub(crate) scripts_off: bool,
    /// `window.name` in a runtime without a page (the page's frame registry
    /// keeps the name otherwise), or the name of the worker.
    pub(crate) own_name: String,
    /// The document while the engine lends it for a task; for a retired
    /// document, for the rest of the runtime's life.
    pub(crate) host: Option<Box<dyn EngineHost>>,
    /// The nodes that went to another document, by the id that they had here:
    /// the document and the id there. A list or a mutation record that holds
    /// the old id finds the node through it. A taken node stays an empty comment in the arena
    /// while something names it.
    pub(crate) moved: HashMap<NodeId, (DocKey, NodeId)>,
    /// True once the dispatcher (`mutation_registry::Sink`) is the document's sink.
    pub(crate) mutation_sink: bool,
    /// True once a mutation observer observes a node of the document (the sink
    /// is installed for the custom element reactions as well).
    pub(crate) observing: bool,
    /// The wrapper of each node that a script has seen, by node index.
    wrappers: Vec<Option<(NodeId, Gc<Object>)>>,
    /// The `[SameObject]` objects of nodes.
    pub(crate) side: HashMap<(NodeId, Slot), Gc<Object>>,
    /// The cache of the `name` attributes of the window's named
    /// properties (`window[name]`): the DOM generation it was built for and
    /// the first element of each name.
    pub(crate) window_names: Option<(u64, WindowNames)>,
    /// The `Attr` objects that scripts have seen, by element and attribute
    /// name. An attribute that is removed keeps its object, which then has
    /// no owner (the entry is dropped).
    pub(crate) attr_objects: HashMap<(NodeId, swb_dom::Namespace, swb_dom::LocalName), Gc<Object>>,
    /// The `childNodes` and `children` lists that hold a cache, and the DOM
    /// generation of the caches (`dom/lists.rs` drops the stale ones).
    pub(crate) list_registry: Vec<Gc<swb_js::Generic>>,
    pub(crate) list_registry_generation: u64,
    /// The parsed tokens of the token lists that were read in one DOM
    /// generation (`dom/token_list.rs`), by element and attribute name.
    pub(crate) token_cache: (u64, TokenCache),
    /// The documents that `DOMParser` made (they have the URL of the
    /// window's document).
    pub(crate) parsed_documents: std::collections::HashSet<NodeId>,
    /// The `input` elements whose `indeterminate` is true.
    pub(crate) indeterminate: std::collections::HashSet<NodeId>,
    /// The `output` elements whose value mode flag is "value" (a script
    /// wrote `value`), with their default value override
    /// (<https://html.spec.whatwg.org/multipage/form-elements.html#the-output-element>).
    pub(crate) output_defaults: HashMap<NodeId, String>,
    /// The `select` and `selectionchange` events that wait for their task
    /// (feature 9b2 of M8; the document's since M10 sub-feature 9b-2).
    pub(crate) selection_events: crate::html::selection_events::SelectionEvents,
    /// True while a command of `execCommand` runs (`editing/commands.rs`).
    pub(crate) in_command: bool,
    /// The editing host of the composition in progress (`editing/user.rs`).
    pub(crate) composition: Option<NodeId>,
    /// The document's `Selection` object, made at the first access
    /// (`selection.rs`).
    pub(crate) selection: Option<Gc<Object>>,
    /// The `Range` object of the selection's range entry, by entry id
    /// (`getRangeAt(0)` returns the same object until the range changes).
    pub(crate) selection_range: Option<(u32, Gc<Object>)>,
    /// The event listener lists of nodes (a node with listeners has a
    /// wrapper; both live as long as the node).
    pub(crate) listeners: HashMap<NodeId, Listeners>,
    /// The event listener list of the window.
    pub(crate) window_listeners: Listeners,
    /// The event handlers (`onclick`, ...) of nodes and of the window.
    pub(crate) handlers: Handlers,
    /// The elements that are busy with a click, a focus, a submission or
    /// a reset (the flags of the HTML algorithms).
    pub(crate) busy: crate::html::activation::Busy,
    /// The listeners in `listeners` and `window_listeners`.
    pub(crate) listener_count: usize,
    /// The window's current event (HTML `window.event`).
    pub(crate) current_event: Option<Gc<Object>>,
    /// The page clock and the time origin of the window
    /// (`performance.now()`, `Event.timeStamp`, timers).
    pub(crate) clock: DocumentClock,
    /// The timers of the window (HTML "map of active timers").
    pub(crate) timers: Timers,
    /// HTML "in error reporting mode" of the window.
    pub(crate) error_reporting: bool,
    /// The window's `Performance` object, made at the first access.
    pub(crate) performance: Option<Gc<Object>>,
    /// The entry buffer, the observers and the load times (`performance/`).
    pub(crate) perf: crate::performance::PerfState,
    /// The window's map of idle callbacks (`idle_callbacks.rs`).
    pub(crate) idle: crate::idle_callbacks::IdleCallbacks,
    /// The window's `Navigator` and `Crypto` objects, made at the first
    /// access.
    pub(crate) navigator: Option<Gc<Object>>,
    pub(crate) crypto: Option<Gc<Object>>,
    /// The `crypto.subtle` object, made at the first access (`subtle.rs`).
    pub(crate) subtle: Option<Gc<Object>>,
    /// The `navigator.clipboard` object, made at the first access
    /// (`clipboard.rs`).
    pub(crate) clipboard: Option<Gc<Object>>,
    /// `indexedDB` and `navigator.storage`, made at the first access (`indexed_db.rs`).
    pub(crate) indexed_db: Option<Gc<Object>>,
    pub(crate) storage_manager: Option<Gc<Object>>,
    /// The `navigator.connection` object, made at the first access
    /// (`navigator.rs`).
    pub(crate) network_information: Option<Gc<Object>>,
    /// The `navigator.userActivation` object, made at the first access.
    pub(crate) user_activation: Option<Gc<Object>>,
    /// The print-when-loaded flag and the flag of the printing steps
    /// (`dialogs.rs`).
    pub(crate) print_when_loaded: bool,
    pub(crate) printing: bool,
    /// The dialogs counted for the log (`dialogs.rs`).
    pub(crate) dialogs_logged: u32,
    /// The window's `Location` and `History` objects, made at the first
    /// access, and the deserialized `history.state` (`location.rs`).
    pub(crate) location: Option<Gc<Object>>,
    pub(crate) history: Option<Gc<Object>>,
    pub(crate) history_state: Option<crate::location::StateCache>,
    /// The window's `Screen` object and its `ScreenOrientation`, made at
    /// the first access.
    pub(crate) screen: Option<Gc<Object>>,
    pub(crate) screen_orientation: Option<Gc<Object>>,
    /// The window's `localStorage` and `sessionStorage` objects (in the
    /// order of `StorageKind`), made at the first access (`storage.rs`).
    pub(crate) storage_objects: [Option<Gc<Object>>; 2],
    /// The key of the document's storage areas, or the text of the `SecurityError` of a
    /// document without storage. Computed when the document's host first arrives, so
    /// that the writer of an area can find the other documents of its key
    /// (`storage_events.rs`).
    pub(crate) storage_key: Option<Result<Rc<crate::storage::StorageKey>, &'static str>>,
    /// The key of the document's `BroadcastChannel`s, made at the first use
    /// (`broadcast_channel.rs`).
    pub(crate) broadcast_key: Option<Arc<str>>,
    /// The `storage` events that wait for the document (`storage_events.rs`).
    pub(crate) storage_events: crate::storage_events::StorageEvents,
    /// The script elements and the script lists of the window's document.
    pub(crate) scripts: crate::scripts::Scripts,
    /// The declaration blocks of the `style` attributes that scripts read
    /// or changed (`element.style`).
    pub(crate) style_blocks: crate::cssom::StyleBlocks,
    /// The wrappers of the style sheets and rules that scripts have seen
    /// (`cssom_sheets.rs`).
    pub(crate) cssom: crate::cssom_sheets::CssomObjects,
    /// The wrappers of the animations that scripts have seen
    /// (`animations.rs`).
    pub(crate) animations: crate::animations::AnimationObjects,
    /// The search for unreachable trees while its collection runs
    /// (`reach.rs`).
    pub(crate) search: Option<crate::reach::Search>,
    /// The `adoptedStyleSheets` arrays of the document and its shadow roots
    /// (`adopted.rs`).
    pub(crate) adopted: crate::adopted::AdoptedArrays,
    /// The window's map of animation frame callbacks.
    pub(crate) animation_frames: crate::animation_frames::AnimationFrames,
    /// The canvases of the document that have a placeholder canvas element
    /// or are one (`canvas_offscreen.rs`).
    pub(crate) placeholders: crate::canvas_offscreen::Placeholders,
    /// The calls of `WebAssembly.compile()` and the like that wait (`wasm/`).
    pub(crate) wasm_jobs: crate::wasm::Jobs,
    /// The `MediaQueryList` objects with listeners by their order of
    /// creation: the handles of their data (`media_queries.rs`).
    pub(crate) media_queries: std::collections::BTreeMap<u64, Gc<swb_js::Generic>>,
    /// The `MediaQueryList` objects made so far.
    pub(crate) media_query_count: u64,
    /// The intersection observers (`intersection_observer.rs`).
    pub(crate) io: crate::intersection_observer::IoState,
    /// The resize observers (`resize_observer.rs`).
    pub(crate) ro: crate::resize_observer::RoState,
    /// The `AbortSignal.timeout()` signals that wait for their timer task,
    /// by id (`abort.rs`), and the last id given.
    pub(crate) signal_timeouts: HashMap<u64, Gc<Object>>,
    pub(crate) next_timeout_signal: u64,
    /// The `fetch()` calls in flight (`fetch/`).
    pub(crate) fetches: crate::fetch::Fetches,
    /// The forms whose entry list is being constructed (`file_api/form_data.rs`).
    pub(crate) constructing_forms: std::collections::HashSet<NodeId>,
    /// The `FileReader` objects that read, by id (`file_api/reader.rs`).
    pub(crate) readers: HashMap<u64, Gc<Object>>,
    pub(crate) next_reader: u64,
    /// The bytes of the beacons that have not been sent (`navigator.rs`).
    pub(crate) beacon_bytes: usize,
    /// The messages of `window.postMessage()` that wait for their task
    /// (`messaging.rs`).
    pub(crate) messages: crate::messaging::Messages,
    /// The objects of `navigator.plugins` and `navigator.mimeTypes`, made
    /// at the first access (`navigator.rs`).
    pub(crate) plugins: Option<Gc<Object>>,
    pub(crate) mime_types: Option<Gc<Object>>,
    /// The `img.decode()` promises that wait for their image
    /// (`image_events.rs`).
    pub(crate) decodes: HashMap<NodeId, Vec<Gc<Object>>>,
    /// The `play()` promises of media elements that the engine has not
    /// settled: by element, the engine's number of the promise, the promise
    /// and its realm, in the order of the calls (`media_element.rs`).
    pub(crate) plays: HashMap<NodeId, VecDeque<(u64, Gc<Object>, u32)>>,
    /// The `requestFullscreen()` and `exitFullscreen()` promises that the
    /// engine has not settled: by the engine's number, the promise and its
    /// realm (`fullscreen.rs`).
    pub(crate) fullscreen: HashMap<u64, (Gc<Object>, u32)>,
    /// The `requestPointerLock()` promises that the engine has not settled:
    /// by the engine's number, the promise and its realm (`pointer_lock.rs`).
    pub(crate) pointer_lock: HashMap<u64, (Gc<Object>, u32)>,
    /// The `document.fonts.load()` calls that wait for their faces, and the
    /// `ready` promise (`font_loading.rs`).
    pub(crate) fonts: crate::font_loading::FontsState,
    /// The wrappers of the Media Source Extensions objects of the document
    /// (`media_source.rs`).
    pub(crate) mse: crate::media_source::MseObjects,
    /// The text tracks of the document's media elements (`text_tracks.rs`).
    pub(crate) text_tracks: crate::text_tracks::TextTracks,
    /// The window's `CustomElementRegistry` (`custom_elements/`).
    pub(crate) custom: crate::custom_elements::Registry,
    /// The elements that scripts set as `popoverTargetElement` or
    /// `commandForElement`, by invoker and attribute (`html/popover.rs`).
    /// They hold neither the invoker nor the target.
    pub(crate) explicit_targets: HashMap<(NodeId, crate::html::popover::Association), NodeId>,
    /// The queued `toggle` task of each popover that has one
    /// (`html/popover.rs`): a new task replaces it.
    pub(crate) toggle_tasks: HashMap<NodeId, crate::event_loop::TaskKey>,
    /// The queued dialog `toggle` task of each dialog that has one
    /// (`html/dialog.rs`): a new task replaces it.
    pub(crate) dialog_toggle_tasks: HashMap<NodeId, crate::event_loop::TaskKey>,
}

impl WebState {
    /// The documents of the runtime besides the current one.
    pub(crate) fn docs_iter(&self) -> impl Iterator<Item = &DocState> {
        self.docs.iter().flatten().map(|doc| &**doc)
    }

    /// The documents of the runtime besides the current one, to change.
    pub(crate) fn docs_iter_mut(&mut self) -> impl Iterator<Item = &mut DocState> {
        self.docs.iter_mut().filter_map(|doc| doc.as_deref_mut())
    }
}

impl HostState for WebState {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if self.doc.search.is_some() {
            tracer.collect_words();
        }
        self.glue.trace(tracer);
        for value in &self.pinned {
            tracer.value(*value);
        }
        self.event_loop.trace(tracer);
        self.ports.trace(tracer);
        for proxy in self.window_proxies.values() {
            tracer.object(*proxy);
        }
        for function in self.cross_origin_functions.values() {
            tracer.object(*function);
        }
        for function in self.adopted_traps.values().flatten() {
            tracer.object(*function);
        }
        self.mutation.trace(tracer, self.doc.search.as_ref());
        self.custom.trace(tracer);
        self.streams.trace(tracer);
        self.bodies.trace(tracer);
        self.wasm.trace(tracer);
        self.sockets.trace(tracer, crate::web_socket::is_root);
        self.event_sources
            .trace(tracer, crate::event_source::is_root);
        self.idb.trace(tracer);
        if let Some(worker) = &self.worker {
            worker.import_errors.trace(tracer);
        }
        if let Some(marker) = self.handler_marker {
            tracer.object(marker);
        }
        self.doc.trace(tracer);
        for doc in self.docs.iter().flatten() {
            doc.trace(tracer);
        }
    }

    fn has_late_roots(&self) -> bool {
        self.doc.search.is_some()
    }

    fn trace_late(&self, tracer: &mut Tracer<'_>) -> bool {
        let search = self.doc.search.as_ref();
        search.is_some_and(|search| search.trace_late(&self.doc, tracer))
    }
}

impl DocState {
    /// Computes the storage key from the host, once (`storage.rs`).
    pub(crate) fn note_storage_key(&mut self) {
        if self.storage_key.is_none()
            && let Some(host) = self.host.as_deref()
        {
            self.storage_key = Some(crate::storage::document_key(host));
        }
    }

    /// True if the document has an animation frame callback.
    pub(crate) fn has_animation_frames(&self) -> bool {
        !self.animation_frames.is_empty()
    }

    /// True if an intersection or resize observer of the document has a target.
    pub(crate) fn has_observations(&self) -> bool {
        self.io.is_observing() || self.ro.is_observing()
    }

    /// The wrapper of `node`, if a script has seen the node.
    #[inline]
    pub(crate) fn wrapper(&self, node: NodeId) -> Option<Gc<Object>> {
        // A slot of the arena can hold another node after its node was freed.
        let (of, wrapper) = (*self.wrappers.get(node.index())?)?;
        (of == node).then_some(wrapper)
    }

    /// Keeps `wrapper` as the wrapper of `node`.
    pub(crate) fn set_wrapper(&mut self, node: NodeId, wrapper: Gc<Object>) {
        if self.wrappers.len() <= node.index() {
            self.wrappers.resize(node.index() + 1, None);
        }
        if let Some(slot) = self.wrappers.get_mut(node.index()) {
            *slot = Some((node, wrapper));
        }
    }

    /// Takes the wrapper of `node`, which leaves the arena.
    pub(crate) fn take_wrapper(&mut self, node: NodeId) -> Option<Gc<Object>> {
        let slot = self.wrappers.get_mut(node.index())?;
        slot.take_if(|(of, _)| *of == node)
            .map(|(_, wrapper)| wrapper)
    }

    /// The objects that stay for a node: its wrapper, its `[SameObject]`
    /// objects and its attributes.
    pub(crate) fn node_objects(&self) -> impl Iterator<Item = (NodeId, Gc<Object>)> {
        let wrappers = self.wrappers.iter().copied().flatten();
        wrappers
            .chain(self.side.iter().map(|((node, _), object)| (*node, *object)))
            .chain(self.attr_objects.iter().map(|(key, o)| (key.0, *o)))
            .chain(self.adopted.objects())
    }

    /// The functions that stay for a node: its listeners and handlers.
    pub(crate) fn node_callbacks(&self) -> impl Iterator<Item = (NodeId, Gc<Object>)> {
        self.listeners
            .iter()
            .flat_map(|(node, list)| list.callbacks().map(|callback| (*node, callback)))
            .chain(self.handlers.node_functions())
    }

    /// The nodes that went from this document to the document `key`, by
    /// their ids there.
    pub(crate) fn nodes_moved_to(&self, key: DocKey) -> impl Iterator<Item = NodeId> {
        let moved = self.moved.values();
        moved.filter_map(move |&(document, node)| (document == key).then_some(node))
    }

    /// Reports the objects of the nodes: during a search for unreachable
    /// trees without those that it holds back.
    fn trace_nodes(&self, tracer: &mut Tracer<'_>) {
        let search = self.search.as_ref();
        for (node, object) in self.node_objects().chain(self.node_callbacks()) {
            if search.is_none_or(|s| !s.holds_back(node)) {
                tracer.object(object);
            }
        }
        // A search asks which lists something else reaches, and reports them
        // at its end.
        if search.is_none() {
            for list in &self.list_registry {
                tracer.generic(*list);
            }
        }
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.trace_nodes(tracer);
        self.window_listeners.trace(tracer);
        self.handlers.trace(tracer);
        if let Some(event) = self.current_event {
            tracer.object(event);
        }
        self.timers.trace(tracer);
        self.perf.trace(tracer);
        self.idle.trace(tracer);
        if let Some((_, range)) = self.selection_range {
            tracer.object(range);
        }
        for object in [
            self.selection,
            self.performance,
            self.navigator,
            self.crypto,
            self.subtle,
            self.clipboard,
            self.indexed_db,
            self.storage_manager,
            self.network_information,
            self.user_activation,
            self.plugins,
            self.mime_types,
            self.screen,
            self.screen_orientation,
            self.location,
            self.history,
        ]
        .into_iter()
        .flatten()
        {
            tracer.object(object);
        }
        for object in self.storage_objects.iter().flatten() {
            tracer.object(*object);
        }
        if let Some(cache) = &self.history_state {
            cache.trace(tracer);
        }
        self.animation_frames.trace(tracer);
        self.wasm_jobs.trace(tracer);
        self.io.trace(tracer, self.search.as_ref());
        self.ro.trace(tracer, self.search.as_ref());
        for list in self.media_queries.values() {
            tracer.generic(*list);
        }
        for signal in self.signal_timeouts.values() {
            tracer.object(*signal);
        }
        self.fetches.trace(tracer);
        // The module records of the document (ADR 0034 section 5).
        self.scripts.trace(tracer);
        self.cssom.trace(tracer);
        self.animations.trace(tracer, self.search.as_ref());
        self.mse.trace(tracer);
        self.text_tracks.trace(tracer);
        self.adopted.trace(tracer, self.search.as_ref());
        self.messages.trace(tracer);
        for reader in self.readers.values() {
            tracer.object(*reader);
        }
        for promise in self.decodes.values().flatten() {
            tracer.object(*promise);
        }
        for (_, promise, _) in self.plays.values().flatten() {
            tracer.object(*promise);
        }
        for (promise, _) in self.fullscreen.values() {
            tracer.object(*promise);
        }
        for (promise, _) in self.pointer_lock.values() {
            tracer.object(*promise);
        }
        self.fonts.trace(tracer);
        self.custom.trace(tracer);
    }
}

/// The host data of the platform objects that carry no data of their own
/// (the global object, the named properties object): a word that is no
/// node index, so that [`b::node_of`] never takes them for a node (the
/// word 0 is the document node).
pub(crate) const NOT_A_NODE: HostData = HostData::Word(u64::MAX);

/// The message when a binding runs without a lent document (a bug of the
/// host: scripts run only while the engine lends it).
const NO_DOCUMENT: &str = "the document is not available";

/// The message when a document key names no document.
const NO_DOCUMENT_FOR_KEY: &str = "a document key without a document";

/// The binding state of the runtime.
pub(crate) fn state(rt: &Runtime) -> VmResult<&WebState> {
    rt.host_data::<WebState>()
        .ok_or(VmError::type_error("the runtime has no binding state"))
}

/// The binding state of the runtime, for changes.
pub(crate) fn state_mut(rt: &mut Runtime) -> VmResult<&mut WebState> {
    rt.host_data_mut::<WebState>()
        .ok_or(VmError::type_error("the runtime has no binding state"))
}

/// The host data of an object that carries nothing ([`NOT_A_NODE`]), for
/// [`window_object`].
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the data argument"
)]
pub(crate) fn no_data(_rt: &mut Runtime) -> VmResult<HostData> {
    Ok(NOT_A_NODE)
}

/// The host data of an `EventTarget` that is no node: its listeners, for
/// [`window_object`].
pub(crate) fn target_data(rt: &mut Runtime) -> VmResult<HostData> {
    rt.alloc_host_data(crate::events::TargetData::default())
}

/// The `[SameObject]` getter of a window attribute: the object in the
/// document's field that `slot` selects, made at the first access in the
/// document's realm as an instance of `class` with the host data that `data`
/// allocates.
pub(crate) fn window_object(
    cx: &mut Cx<'_>,
    slot: fn(&mut DocState) -> &mut Option<Gc<Object>>,
    class: ClassId,
    data: fn(&mut Runtime) -> VmResult<HostData>,
) -> b::Result<Gc<Object>> {
    if let Some(object) = *slot(&mut state_mut(cx.rt)?.doc) {
        return Ok(object);
    }
    let data = data(cx.rt)?;
    let realm = doc_realm(cx.rt)?;
    let object = cx.rt.new_host_object(realm, class, data)?;
    *slot(&mut state_mut(cx.rt)?.doc) = Some(object);
    Ok(object)
}

/// The lent document state.
pub(crate) fn engine(rt: &Runtime) -> VmResult<&dyn EngineHost> {
    state(rt)?
        .doc
        .host
        .as_deref()
        .ok_or(VmError::type_error(NO_DOCUMENT))
}

/// The lent document state, for changes.
pub(crate) fn engine_mut(rt: &mut Runtime) -> VmResult<&mut dyn EngineHost> {
    match state_mut(rt)?.doc.host.as_deref_mut() {
        Some(host) => Ok(host),
        None => Err(VmError::type_error(NO_DOCUMENT)),
    }
}

/// The DOM of the lent document.
pub(crate) fn dom(rt: &Runtime) -> VmResult<&Document> {
    Ok(engine(rt)?.dom())
}

/// The DOM of the lent document, for changes.
pub(crate) fn dom_mut(rt: &mut Runtime) -> VmResult<&mut Document> {
    Ok(engine_mut(rt)?.dom_mut())
}

/// The interface of a node's wrapper: its most derived interface among
/// those that swb has (HTML and SVG elements: a table by tag name,
/// `html::classes` and `svg`; elements of other namespaces `Element`; every
/// document `HTMLDocument`, but the XML documents: `XMLDocument`, and
/// `Document` for the document of `new Document()`).
fn class_of(dom: &Document, node: NodeId) -> ClassId {
    match &dom.node(node).data {
        NodeData::Document => match dom.xml_document(node) {
            Some(kind) if kind.plain => g::DOCUMENT,
            Some(_) => g::XML_DOCUMENT,
            None => g::HTML_DOCUMENT,
        },
        NodeData::DocumentFragment => g::DOCUMENT_FRAGMENT,
        NodeData::ShadowRoot(_) => g::SHADOW_ROOT,
        NodeData::Doctype { .. } => g::DOCUMENT_TYPE,
        NodeData::Element(e) if e.name.ns == ns!(html) => crate::html::class_of_html(&e.name.local),
        NodeData::Element(e) if e.name.ns == ns!(svg) => crate::svg::class_of_svg(&e.name.local),
        NodeData::Element(_) => g::ELEMENT,
        NodeData::Text(_) if dom.is_cdata_section(node) => g::CDATA_SECTION,
        NodeData::Text(_) => g::TEXT,
        NodeData::Comment(_) => g::COMMENT,
        NodeData::ProcessingInstruction { .. } => g::PROCESSING_INSTRUCTION,
    }
}

/// The `[SameObject]` object of `node` in `slot`, created by `create` at
/// the first access and kept in the side table.
pub(crate) fn same_object(
    rt: &mut Runtime,
    node: NodeId,
    slot: Slot,
    create: impl FnOnce(&mut Runtime) -> VmResult<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    if let Some(object) = state(rt)?.doc.side.get(&(node, slot)) {
        return Ok(*object);
    }
    let object = create(rt)?;
    state_mut(rt)?.doc.side.insert((node, slot), object);
    Ok(object)
}

/// The object in `slot` of `node`, if there is one (for a slot whose object
/// the caller replaces when its data changes).
pub(crate) fn side_object(rt: &Runtime, node: NodeId, slot: Slot) -> VmResult<Option<Gc<Object>>> {
    Ok(state(rt)?.doc.side.get(&(node, slot)).copied())
}

/// All objects in `slot` with their nodes.
pub(crate) fn side_objects(rt: &Runtime, slot: Slot) -> VmResult<Vec<(NodeId, Gc<Object>)>> {
    let side = state(rt)?.doc.side.iter();
    Ok(side
        .filter(|((_, s), _)| *s == slot)
        .map(|((node, _), object)| (*node, *object))
        .collect())
}

/// Takes the object out of `slot` of `node`.
pub(crate) fn remove_side_object(rt: &mut Runtime, node: NodeId, slot: Slot) -> VmResult<()> {
    state_mut(rt)?.doc.side.remove(&(node, slot));
    Ok(())
}

/// Puts `object` in `slot` of `node`, replacing the one that was there.
pub(crate) fn set_side_object(
    rt: &mut Runtime,
    node: NodeId,
    slot: Slot,
    object: Gc<Object>,
) -> VmResult<()> {
    state_mut(rt)?.doc.side.insert((node, slot), object);
    Ok(())
}

/// The wrapper of `node` of the current document, made with `proto` as its
/// prototype if the node has none yet (a constructor that script called
/// through a subclass: `class A extends Image`); else the class's prototype
/// in the document's realm.
pub(crate) fn wrap_node_with_proto(
    rt: &mut Runtime,
    node: NodeId,
    proto: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    wrap_node_in(rt, node, proto, None)
}

/// The wrapper of `node` of the current document, made as an instance of
/// `class` if the node has none yet (the `HTMLUnknownElement` of a failed
/// synchronous construction of a custom element, which has a custom element
/// name).
pub(crate) fn wrap_node_as(rt: &mut Runtime, node: NodeId, class: ClassId) -> VmResult<Gc<Object>> {
    wrap_node_in(rt, node, None, Some(class))
}

/// True if a script moved the node of the current document to another
/// document (its wrapper stands for it: [`wrap_node`]).
pub(crate) fn node_moved(rt: &Runtime, node: NodeId) -> VmResult<bool> {
    let moved = &state(rt)?.doc.moved;
    Ok(!moved.is_empty() && moved.contains_key(&node))
}

/// The wrapper of `node` of the current document if a script has seen it.
pub(crate) fn existing_wrapper(rt: &Runtime, node: NodeId) -> VmResult<Option<Gc<Object>>> {
    Ok(state(rt)?.doc.wrapper(node))
}

#[allow(
    clippy::inline_always,
    reason = "each node wrapper: the class argument folds away (measured, ADR 0035 \"4a implementation notes\")"
)]
#[inline(always)]
fn wrap_node_in(
    rt: &mut Runtime,
    node: NodeId,
    proto: Option<Gc<Object>>,
    class: Option<ClassId>,
) -> VmResult<Gc<Object>> {
    let state = state(rt)?;
    if let Some(wrapper) = state.doc.wrapper(node) {
        return Ok(wrapper);
    }
    if !state.doc.moved.is_empty() && state.doc.moved.contains_key(&node) {
        return wrap_moved(rt, node);
    }
    let realm = objects_realm(rt)?;
    let key = state.doc.key;
    let dom = dom(rt)?;
    if !dom.has(node) {
        return Err(VmError::type_error(
            "a wrapper of a node that does not exist",
        ));
    }
    let class = class.unwrap_or_else(|| class_of(dom, node));
    let data = b::node_data_in(key, node);
    let wrapper = match proto {
        Some(proto) => rt.new_host_object_with_proto(realm, Some(proto), class, data)?,
        None => rt.new_host_object(realm, class, data)?,
    };
    b::glue::install_unforgeables::<WebState>(rt, realm, class, wrapper)?;
    state_mut(rt)?.doc.set_wrapper(node, wrapper);
    Ok(wrapper)
}

/// The wrapper of a node that an id of the current document names and that went
/// to another document. What still holds the id (a static list, a mutation
/// record) reads the node that moved (measured).
#[cold]
fn wrap_moved(rt: &mut Runtime, node: NodeId) -> VmResult<Gc<Object>> {
    let state = state_mut(rt)?;
    let current = state.doc.key;
    let (key, now) = settled(state, current, node);
    let entered = enter_document(rt, key, None)?;
    let wrapper = wrap_node_with_proto(rt, now, None);
    leave(rt, entered);
    wrapper
}

impl b::Host for WebState {
    fn glue_state(&mut self) -> &mut GlueState {
        &mut self.glue
    }

    /// The wrapper is made in the realm of the node's document; `realm` is
    /// the realm of the function that asks.
    fn wrap_node(rt: &mut Runtime, _realm: u32, node: NodeId) -> VmResult<Gc<Object>> {
        wrap_node_with_proto(rt, node, None)
    }

    fn reflect_get(cx: &mut Cx<'_>, element: NodeId, name: &str) -> b::Result<Option<String>> {
        Ok(dom(cx.rt)?
            .element(element)
            .and_then(|e| e.attr(name))
            .map(str::to_owned))
    }

    fn reflect_set(cx: &mut Cx<'_>, element: NodeId, name: &str, value: &str) -> b::Result<()> {
        let name = swb_dom::QualName::new(None, ns!(), swb_dom::LocalName::from(name));
        crate::dom::set_attribute(cx.rt, element, &name, value)
    }

    fn reflect_remove(cx: &mut Cx<'_>, element: NodeId, name: &str) -> b::Result<()> {
        let name = swb_dom::QualName::new(None, ns!(), swb_dom::LocalName::from(name));
        crate::dom::remove_attribute(cx.rt, element, &name)?;
        Ok(())
    }

    fn reflect_url(cx: &mut Cx<'_>, _element: NodeId, value: &str) -> Option<String> {
        engine_mut(cx.rt).ok()?.parse_url(value)
    }

    fn event_handler(rt: &mut Runtime, target: b::HandlerTarget, name: &str) -> VmResult<Value> {
        crate::events::handlers::get(rt, target, name)
    }

    fn set_event_handler(
        rt: &mut Runtime,
        target: b::HandlerTarget,
        name: &str,
        value: Value,
    ) -> VmResult<()> {
        crate::events::handlers::set(rt, target, name, value)
    }

    fn html_constructor(
        rt: &mut Runtime,
        call: &swb_js::NativeCall,
        class: ClassId,
    ) -> b::Result<Value> {
        crate::custom_elements::constructor::construct(rt, call, class)
    }
}
