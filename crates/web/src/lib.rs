//! The Web API bindings of swb (ADR 0028 sections 1, 2, 4 and 5).
//!
//! - `bindings`: the binding context ([`bindings::Cx`]), the host trait
//!   that the glue needs ([`bindings::Host`]: node wrappers, content
//!   attributes for `[Reflect]`, the glue state), the conversions of Web
//!   IDL §3.2 in both directions, exceptions with Chromium's messages and
//!   `DOMException`, overload resolution, `[Reflect]`, legacy platform
//!   objects and iterables.
//! - `generated`: the glue that `swb-webidl` writes from the IDL files in
//!   `crates/web/idl/` (`just bindings`); checked in. Each interface has a
//!   trait with one function per member, which the hand-written behaviour
//!   implements; the glue does the brand checks, the argument conversions,
//!   the calls and the result conversions.
//! - The runtime of a document: [`ScriptRuntime`] creates a
//!   `js::Runtime` with the bindings and the `Window` global, runs classic
//!   scripts as tasks, evaluates expressions and keeps the console. The
//!   engine lends its document state through [`EngineHost`] for each task.
//!   `state` holds the binding state (what the agent shares, and for each
//!   document the wrapper vector, the side table, the listeners of nodes and
//!   the window; ADR 0031 section 5); `dom`, `window` and
//!   `events` the behaviour of the interfaces; `window_proxy` the cross-origin
//!   `Window` and `Location`.
//! - Events: `EventTarget`, `Event` and its subclasses, the
//!   dispatch algorithm, and [`ScriptRuntime::dispatch_event`], the entry
//!   for events that the engine fires ([`DispatchTarget`],
//!   [`TrustedEvent`]).
//! - The event loop: `event_loop` (the task queue, the
//!   microtask checkpoint, the notification of rejected promises),
//!   `timers` (`setTimeout`, `setInterval`, `queueMicrotask`,
//!   `reportError`), `errors` (`error` and `unhandledrejection` events at
//!   the window), the page clock with real and virtual time
//!   ([`PageClock`]), and [`ScriptRuntime::run_due_tasks`], which the
//!   engine calls from its loop.
//! - Scripts in the document: `scripts` (script elements:
//!   prepare, execute, `HTMLScriptElement`; module scripts with the module
//!   map and the module hooks of the engine) and `document_load` (the
//!   parser with its pauses, "the end" of the parse, `DOMContentLoaded`,
//!   `load`, `pageshow`, the unload). The engine lends the parser and
//!   fetches the scripts and modules ([`EngineHost::parse_step`],
//!   [`EngineHost::fetch_script`], [`ScriptRuntime::script_fetched`],
//!   [`EngineHost::fetch_module`], [`ScriptRuntime::module_fetched`]).
//! - The rendering update: `animation_frames`
//!   (`requestAnimationFrame`) and `media_queries` (`matchMedia` and the
//!   change events); the engine runs the steps of a frame through
//!   [`ScriptRuntime::evaluate_media_queries`] and
//!   [`ScriptRuntime::run_animation_frame_callbacks`].
//! - Browser services: `navigator`, `performance` (the entry
//!   buffer, marks, measures, the navigation entry) with
//!   `performance_observer`, `crypto`, `base64` (`atob`, `btoa`),
//!   `text_codec` (`TextEncoder`, `TextDecoder`) and `idle_callbacks`
//!   (`requestIdleCallback`; the engine runs the idle periods through
//!   [`ScriptRuntime::run_idle_callbacks`]).
//! - Cookies and Web Storage: `cookie` (`document.cookie`
//!   over the page's jar, through [`EngineHost::cookie_string`] and
//!   [`EngineHost::set_cookie`]) and `storage` (`localStorage` and
//!   `sessionStorage` over a [`StorageStore`] that the page owns and lends
//!   through [`EngineHost::storage`]).
//! - The DOM and HTML interfaces: `dom` (nodes, lists,
//!   `dataset`, attributes), `html` (the HTML element interfaces and their
//!   activation behaviour), `custom_elements` (definitions, the element
//!   constructors, upgrades and reactions, ADR 0035), `svg` (the SVG
//!   element interfaces),
//!   `mutation_observer` with `mutation_registry`, `intersection_observer`
//!   and `resize_observer`, and `image_events` (the `load` and
//!   `error` events of images and style sheets). Inside `html`: `popover`
//!   and `dialog` (the popover and dialog algorithms for scripts, the top
//!   layer: ADR 0037), `text_selection` (the selection of text controls)
//!   and `selection_events` (the `selectionchange` event).
//! - CSS for scripts: `cssom` (`element.style`, `CSS`), `cssom_view`
//!   (geometry, scrolling, `screen`), and `dom_matrix` over `matrix`
//!   (`DOMMatrix`, `DOMPoint`).
//! - Navigation and data: `location` (`Location`, `History`), `structured`
//!   (`structuredClone`, the state of `pushState`), `url_api` (`URL`,
//!   `URLSearchParams`), `abort` (`AbortController`, `AbortSignal`).
//! - Network APIs: `fetch` (`fetch()`, `Headers`, `Request`,
//!   `Response`), `xhr` (`XMLHttpRequest`) and `file_api` (`Blob`, `File`,
//!   `FormData`, `FileReader`, Blob URLs).
//! - Connections that stay (ADR 0165): `web_socket` (`WebSocket`) and
//!   `event_source` (`EventSource`), with `live_table` (the objects by id, and
//!   which of them the collector keeps); `broadcast_channel`
//!   (`BroadcastChannel`, over the hub of the message ports).
//! - Databases (ADR 0169): `indexed_db` (the objects of `IndexedDB` and their
//!   events, `navigator.storage`; the databases are in `swb-idb`), with
//!   `structured/stored` (records as bytes, key paths).
//! - Streams (ADR 0058): `streams` (`ReadableStream` with its default reader
//!   and controller, `tee`, async iteration, the queuing strategies).
//! - Other services: `clipboard` (`navigator.clipboard`) and
//!   `dialogs` (`alert`, `confirm`, `prompt`, `print`); `mime` (the essence
//!   of a MIME type string).
//! - `host`: the [`EngineHost`] and [`FrameHost`] traits and the data types
//!   that cross them.
//! - `frames`: frames for scripts (ADR 0031 section 5): the realm of a frame
//!   document at its first need, the members of `Window` and `iframe` that name
//!   frames, making and destroying frames inside a task.
//! - Documents and messages: `document_write` (`document.write`, `open`, `close`
//!   and the budget of the text that waits), `domain` (`document.domain`,
//!   `originAgentCluster`), `cssom_sheets` (`document.styleSheets` and the
//!   rules of a sheet), `node_iterator` (`NodeIterator`, `NodeFilter`),
//!   `tree_walker` (`TreeWalker`), `range` (`AbstractRange`, `StaticRange`,
//!   `Range`), `selection` (`Selection`, `getSelection`), `adopted`
//!   (`adoptedStyleSheets` of documents and shadow roots),
//!   `message_port` and `messaging` (`MessageChannel`, `MessagePort`,
//!   `postMessage` across runtimes), `storage_events` (the `storage` event)
//!   and `page_budget` (the budgets that the runtimes of a page share).
//! - Workers (ADR 0057): `workers` (the `Worker` object, and the plain data
//!   [`WorkerStart`] with which the engine starts a thread) and `worker_global`
//!   (the global object of a dedicated worker, for
//!   [`ScriptRuntime::for_worker_of_page`]). The two talk through a pair of
//!   message ports.

mod abort;
mod adopted;
mod animation_frames;
mod animations;
mod base64;
pub mod bindings;
mod broadcast_channel;
mod canvas_2d;
mod canvas_bitmap;
mod canvas_blob;
mod canvas_offscreen;
mod canvas_path2d;
mod canvas_source;
mod caret;
mod clipboard;
mod clock;
mod cookie;
mod crypto;
mod cssom;
mod cssom_sheets;
mod cssom_view;
mod cue_timeline;
mod custom_elements;
mod dialogs;
mod document_load;
mod document_write;
mod dom;
mod dom_matrix;
mod domain;
mod editing;
mod errors;
mod event_loop;
mod event_source;
mod events;
mod fetch;
mod file_api;
mod font_loading;
#[rustfmt::skip]
pub mod generated;
mod frames;
mod fullscreen;
mod host;
mod html;
mod idle_callbacks;
mod image_data;
mod image_events;
mod import_scripts;
mod indexed_db;
mod intersection_observer;
mod live_table;
mod location;
mod long_tasks;
mod matrix;
mod media_element;
mod media_queries;
mod media_source;
mod message_port;
mod messaging;
mod mime;
mod mutation_observer;
mod mutation_registry;
mod navigator;
mod node_iterator;
mod page_budget;
mod performance;
mod performance_observer;
mod pointer_capture;
mod pointer_lock;
mod range;
mod reach;
mod resize_observer;
mod runtime;
mod scripts;
mod secure_context;
mod selection;
mod state;
mod storage;
mod storage_events;
mod streams;
mod structured;
mod subtle;
mod svg;
mod text_codec;
mod text_tracks;
mod timers;
mod tree_walker;
mod url_api;
mod wasm;
mod web_socket;
#[cfg(feature = "webgl")]
mod webgl;
mod webvtt;
mod window;
mod window_open;
mod window_proxy;
mod worker_global;
mod workers;
mod xhr;
mod xpath;

pub use broadcast_channel::BroadcastGroup;
pub use clock::{ClockMode, ClockSeed, PageClock};
pub use cssom_view::inner_height;
pub use editing::data_transfer::TransferItems;
pub use editing::user::{ClipboardAction, CompositionStep, UserEdit};
pub use editing::{
    EditKind, EditOutcome, EditSettings, EditState, EditTarget, EditUnit, SelectionStep,
};
pub use events::{DispatchTarget, EventInterface, TrustedEvent, UserEvent, UserKind, modifiers};
pub use fetch::WaitedFetch;
pub use file_api::{BlobUrlStore, MAX_BLOB_BYTES};
pub use host::{
    AnimationCommand, AnimationInfo, AnimationState, CaretHit, ChosenFile, ControlSnapshot,
    ControlValidity, ControlWrite, CssEffect, CueCause, CueClock, DialogKind, DomRect,
    ElementVisibility, EndOfStreamKind, EngineHost, EventOrigins, FontFaceError, FontFaceInfo,
    FontFaceStatus, FormDataEntry, FormDataValue, FrameHost, FullscreenFire, FullscreenRejection,
    FullscreenSettle, ImageDraw, ImageInfo, ImagePixels, KeyframeInfo, LentDocuments, MediaCommand,
    MediaDelivery, MediaErrorInfo, MediaInfo, MediaTask, MseError, MseId, MseTarget,
    NavigationInfo, NavigationKind, NewFrame, ObservedBox, ObservedPosition, OffsetMetrics,
    OpenWindow, PlayRejection, PlayStart, PointerCaptureError, PointerLockCall, PointerLockFire,
    PointerLockRejection, PointerLockSettle, RangeTextMode, RetiredFrame, ScriptFontFace,
    ScrollAlign, ScrollMetrics, ScrollMotion, ScrollRequest, SelectionKey, SelectionRange,
    SourceBufferCommand, SourceBufferInfo, SourceCommand, SourceInfo, SourceState, StepError,
    SubmissionValue, SvgTimelineCommand, VectorDraw, VideoPixels, Viewport, WINDOW_BIT,
};
pub use idle_callbacks::IDLE_PERIOD_MS;
pub use import_scripts::{ImportedScript, ScriptImport};
pub use indexed_db::{databases_in_folder, databases_in_memory};
pub use long_tasks::LongTaskTime;
pub use message_port::{PortMail, PortMailbox, WorkerPort};
pub use messaging::{Mail, MailTarget, MessageRoom, WindowMessage};
pub use performance::resource::ResourceLoad;
pub use runtime::{
    AgentShared, ConsoleMessage, DocumentKey, EVALUATION_TIMEOUT, Evaluation, EvaluationId,
    EvaluationStart, HEAP_LIMIT, JsonForm, PageShared, SCRIPT_BUDGET, ScriptRuntime,
    TASK_TIME_LIMIT, WorkerShared,
};
pub use scripts::{FetchedScript, ModuleFetch, ScriptFetchMode, is_javascript_mime_type};
pub use storage::{
    AREA_COST_BYTES, AREA_QUOTA_UNITS, KEY_COST_BYTES, MAX_KEYS_PER_AREA, PageStorage,
    QuotaExceeded, SharedStorage, StorageKey, StorageKind, StoragePartition, StorageStore,
    TOTAL_LIMIT_BYTES,
};
pub use structured::Serialized;
pub use swb_idb::Databases;
pub use swb_js::{ConsoleLevel, ScriptError, TerminationHandle, TimeZone};
#[cfg(feature = "webgl")]
pub use webgl::{GpuSink, HostBudget, Recorder};
pub use workers::{
    HeldBlob, NoWorker, WorkerHandle, WorkerScript, WorkerStart, WorkerSurroundings,
};
