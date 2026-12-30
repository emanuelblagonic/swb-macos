//! Page lifecycle: loading, the rendering pipeline, input, form controls,
//! navigation and history.
//!
//! The engine has no windowing code. The GUI shell and the headless runner
//! both drive a [`Page`].

mod access;
mod blob_images;
mod boxes;
mod dialogs;
mod document;
mod edit;
mod editing;
mod focus;
mod forms;
mod frames;
mod history;
mod hit_test;
mod image_animations;
mod image_decode;
mod image_source;
mod input;
mod media;
mod page;
mod referrer;
mod request_queue;
mod resources;
mod scroll_animation;
mod scrollers;
mod selection;
mod snap;
mod web_fonts;
#[cfg(feature = "webgl")]
mod webgl;
mod windows;
mod workers;

pub use boxes::{ElementBox, element_boxes};
pub use dialogs::{Dialog, DialogAnswer, DialogHandler, DialogKind};
#[cfg(debug_assertions)]
#[doc(hidden)]
pub use document::restyle_check::{layout_checks, paint_checks, restyle_checks, set_restyle_check};
pub use document::{DocumentState, FrameDamage, MovingPage, PageLayers};
pub use edit::{ShownText, TextEdit};
pub use forms::dates::{DateFormat, set_date_format};
pub use forms::files::{FileRequest, read_files};
pub use frames::{
    DEFAULT_FRAME_VIEWPORT, FrameId, MAX_DEPTH, MAX_FONT_BYTES, MAX_FRAMES, MAX_IMAGE_BYTES,
    MAX_NAVIGATIONS, MAX_NODES, MAX_SOURCE_BYTES, MAX_STYLE_BYTES, NAVIGATION_WINDOW_MS, Sandbox,
};
pub use hit_test::HitResult;
pub use input::{Key, KeypadButton, Modifiers, MouseButton, Side};
pub use media::{MediaCounters, MediaSync};
pub use page::{
    AgentLimits, ChoiceItem, ChoiceRequest, ClipboardContents, DatePicker, Download, ElementScroll,
    FindStep, FlushCounters, Found, LoadState, MAX_AGENTS, MAX_SCALE, MAX_SCREENSHOT_PIXELS,
    MAX_VIEWPORT_SIDE, MAX_ZOOM, MIN_ZOOM, NewWindow, OpenDownload, Page, PageConfig, Picked,
    PickerKind, PickerRequest, PointerLockHost, Pump, RestylePaths, ScreenshotError, StageTimings,
    SystemClipboard, ViewportError, WHEEL_NOTCH, ZOOM_STEPS, ZoomHosts, ZoomStep, check_scale,
    check_viewport_size, device_size, zoom_key,
};
pub use scroll_animation::WheelGlide;
pub use selection::{Selection, TextPosition};
pub use swb_dom::NodeId;
#[cfg(feature = "webgl")]
pub use swb_gpu_ipc;
pub use swb_layout::{Point, Rect, Size};
pub use swb_net::Url;
pub use swb_paint::{CacheStats, Pixmap};
pub use swb_style::Cursor;
pub use swb_text::FontContext;
pub use swb_web::ChosenFile;
pub use swb_web::{
    BroadcastGroup, ClockMode, ClockSeed, CompositionStep, ConsoleLevel, ConsoleMessage, Databases,
    DispatchTarget, Evaluation, EvaluationId, EvaluationStart, EventInterface, JsonForm, PageClock,
    ScriptRuntime, SharedStorage, StorageKey, StorageKind, StorageStore, TimeZone, TrustedEvent,
    databases_in_folder, databases_in_memory,
};
#[cfg(feature = "webgl")]
pub use webgl::WebGlHost;
pub use windows::WindowGroup;
pub use workers::{WorkerHost, WorkerLimits, WorkerThreads};
