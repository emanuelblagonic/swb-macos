//! What scripts need from the engine (ADR 0028 section 1): the trait
//! [`EngineHost`], which the engine implements for its document state.
//!
//! `web` does not depend on `engine`. The engine lends its boxed document
//! state to the runtime for each task ([`crate::ScriptRuntime::lend`]) as a
//! `Box<dyn EngineHost>` and takes it back afterwards
//! ([`crate::ScriptRuntime::take_back`]); [`EngineHost::into_any`] turns the
//! box back into the engine's type. The style and layout queries of scripts
//! (`getComputedStyle`) are here too.

use crate::editing::{EditKind, EditOutcome, EditSettings, EditState, EditTarget, SelectionStep};
use std::any::Any;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::{Document, HtmlParser, NodeId, ParseStep, TextPosition, WrittenStep};
use swb_style::cssom::resolved::PseudoElement;
use swb_style::cssom::sheet::{SheetRef, StyleMemory};
use swb_style::{ComputedStyle, ElementStates};

use crate::storage::{SharedStorage, StorageKind};

/// Why an `input` has no steps ([`EngineHost::control_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepError {
    /// The type has no steps.
    NotSteppable,
    /// `step=any`.
    NoStep,
}

/// The result of a script write to the value of a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlWrite {
    /// The value is stored.
    Done,
    /// The element is not a text field or text area.
    NotControl,
    /// The values that scripts wrote reached the budget of the document;
    /// the caller ends the task.
    OverLimit,
}

/// The selection of a text control as a key: byte offsets of the start and
/// the end, and whether it is backward ([`EngineHost::control_selection_key`]).
pub type SelectionKey = (usize, usize, bool);

/// The validity states of a form control (`ValidityState`) and whether it
/// is a candidate for constraint validation (`willValidate`).
/// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#validity-states>
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_field_names)]
pub struct ControlValidity {
    /// `willValidate`.
    pub will_validate: bool,
    /// `valueMissing`.
    pub value_missing: bool,
    /// `typeMismatch`.
    pub type_mismatch: bool,
    /// `patternMismatch`.
    pub pattern_mismatch: bool,
    /// `tooLong`.
    pub too_long: bool,
    /// `tooShort`.
    pub too_short: bool,
    /// `rangeUnderflow`.
    pub range_underflow: bool,
    /// `rangeOverflow`.
    pub range_overflow: bool,
    /// `stepMismatch`.
    pub step_mismatch: bool,
    /// `badInput`.
    pub bad_input: bool,
    /// `customError`.
    pub custom_error: bool,
}

impl ControlValidity {
    /// The states of a form-associated custom element: bit `i` of `flags`
    /// is the member `i` of `ValidityStateFlags` (`ElementInternals`).
    pub fn from_flags(flags: u16, will_validate: bool) -> ControlValidity {
        let has = |bit: u32| flags & (1 << bit) != 0;
        ControlValidity {
            will_validate,
            value_missing: has(0),
            type_mismatch: has(1),
            pattern_mismatch: has(2),
            too_long: has(3),
            too_short: has(4),
            range_underflow: has(5),
            range_overflow: has(6),
            step_mismatch: has(7),
            bad_input: has(8),
            custom_error: has(9),
        }
    }

    /// `valid`: no state is set.
    pub fn is_valid(&self) -> bool {
        !(self.value_missing
            || self.type_mismatch
            || self.pattern_mismatch
            || self.too_long
            || self.too_short
            || self.range_underflow
            || self.range_overflow
            || self.step_mismatch
            || self.bad_input
            || self.custom_error)
    }
}

/// What a control or an option holds besides its attributes, on its way to
/// another document of the runtime (ADR 0031 "Done (feature 12b2)").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlSnapshot {
    /// The value, if the dirty value flag is set.
    pub value: Option<String>,
    /// The selection in the value (UTF-16 offsets, backward).
    pub selection: Option<(u32, u32, bool)>,
    /// The checkedness, if the dirty checkedness flag is set.
    pub checked: Option<bool>,
    /// The selectedness of an option and its dirtiness flag.
    pub selected: Option<(bool, bool)>,
    /// The message of `setCustomValidity`.
    pub custom_validity: Option<String>,
    /// The submission value of a form-associated custom element that moves (a
    /// copy has none).
    pub submission: Option<SubmissionValue>,
}

/// The selection of a text field or text area, in UTF-16 code units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRange {
    /// The start of the selection.
    pub start: u32,
    /// The end of the selection.
    pub end: u32,
    /// True if the selection direction is "backward".
    pub backward: bool,
}

/// A simple dialog (HTML "simple dialogs").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind<'a> {
    /// `alert()`.
    Alert,
    /// `confirm()`.
    Confirm,
    /// `prompt()`.
    Prompt {
        /// The text that the field starts with.
        default: &'a str,
    },
}

/// The `selectionMode` of `setRangeText`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeTextMode {
    /// Select the new text.
    Select,
    /// Put the caret before the new text.
    Start,
    /// Put the caret after the new text.
    End,
    /// Keep the selection where it was, adjusted to the change.
    Preserve,
}

/// A rectangle in CSS px, as `DOMRect` has it (CSSOM View geometry).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DomRect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// `offsetParent` and the `offset*` values of an element (CSSOM View §7,
/// <https://drafts.csswg.org/cssom-view/#extensions-to-the-htmlelement-interface>),
/// in whole CSS px as Chromium rounds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OffsetMetrics {
    /// `offsetParent`.
    pub parent: Option<NodeId>,
    /// `offsetLeft`.
    pub left: i32,
    /// `offsetTop`.
    pub top: i32,
    /// `offsetWidth`.
    pub width: i32,
    /// `offsetHeight`.
    pub height: i32,
}

/// The `scroll*` values of an element (CSSOM View §6).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMetrics {
    /// `scrollLeft`.
    pub left: f64,
    /// `scrollTop`.
    pub top: f64,
    /// `scrollWidth`.
    pub width: i32,
    /// `scrollHeight`.
    pub height: i32,
}

/// The alignment of `scrollIntoView` on one axis (`ScrollLogicalPosition`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAlign {
    /// `"start"`.
    Start,
    /// `"center"`.
    Center,
    /// `"end"`.
    End,
    /// `"nearest"`.
    Nearest,
    /// `scrollIntoViewIfNeeded()`: no scroll for a visible box, the nearest
    /// edge for a box that is partly visible, else the center.
    CenterIfNeeded,
}

/// What `checkVisibility()` asks about an element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementVisibility {
    /// It has a box (neither it nor an ancestor has `display: none`, and no
    /// `content-visibility: hidden` ancestor or closed `details` hides it).
    pub rendered: bool,
    /// Its `visibility` is `visible`.
    pub visible: bool,
    /// Neither it nor an ancestor has `opacity: 0`.
    pub opaque: bool,
}

/// The caret position nearest to a point (`caretPositionFromPoint()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaretHit {
    /// The position in the text; for a text control its place in its parent.
    pub boundary: swb_dom::Boundary,
    /// The text control at the point with the UTF-16 offset in its value.
    pub control: Option<(NodeId, u32)>,
}

/// How a script scroll moves (`ScrollBehavior`, CSSOM View 1 §10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollMotion {
    /// `"auto"`: as `scroll-behavior` of the scroll container says.
    #[default]
    Auto,
    /// `"instant"`: at once.
    Instant,
    /// `"smooth"`: over some frames.
    Smooth,
}

/// A script scroll: each coordinate is a position or, with `by`, a delta;
/// `None` keeps the axis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollRequest {
    /// The horizontal position or delta.
    pub x: Option<f64>,
    /// The vertical position or delta.
    pub y: Option<f64>,
    /// True for `scrollBy`: the values are deltas.
    pub by: bool,
    /// `behavior`.
    pub motion: ScrollMotion,
}

/// The viewport of the document (no flush needed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The width in CSS px.
    pub width: f64,
    /// The height in CSS px.
    pub height: f64,
    /// Device pixels per CSS px.
    pub scale: f64,
    /// The page zoom (1 is 100 %): `outerWidth`, `outerHeight` and
    /// `screen` do not change with it, so they are the viewport times it.
    pub zoom: f64,
}

/// The `position` of an element, as the observers need it to find the
/// containing block chain (CSS Positioned Layout).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObservedPosition {
    /// `static`.
    #[default]
    Static,
    /// `relative` or `sticky`.
    Relative,
    /// `absolute`.
    Absolute,
    /// `fixed`.
    Fixed,
}

/// The layout box of an element for the intersection and resize observers
/// (feature 9a): the first box fragment as layout placed it (no transforms),
/// in CSS px, with the sizes in layout units (multiples of 1/64 px).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObservedBox {
    /// The width and height of the border box.
    pub border_size: (f64, f64),
    /// The width and height of the content box.
    pub content_size: (f64, f64),
    /// The padding on the left and on the top (`contentRect.x` and `.y`).
    pub padding_origin: (f64, f64),
    /// The border widths: top, right, bottom, left.
    pub border_widths: [f64; 4],
    /// True if the box is a part of an inline box: it has no size.
    pub inline: bool,
    /// The `position`.
    pub position: ObservedPosition,
    /// True if the element has a transform (it is the containing block of
    /// absolutely and fixed positioned boxes).
    pub transformed: bool,
    /// True if `overflow` clips the content on either axis.
    pub clips: bool,
}

/// The points that a dispatched mouse event is relative to (`offsetX` and
/// `layerX`), in document coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EventOrigins {
    /// The padding edge of the target's first box, with the scroll offsets
    /// of its scroll containers (`offsetX` and `offsetY`).
    pub padding: (f64, f64),
    /// The border edge of the nearest positioned inclusive ancestor of the
    /// target (`layerX` and `layerY`); the origin if there is none.
    pub layer: (f64, f64),
}

/// How the document was reached (`performance.navigation.type`, the
/// `type` of the navigation entry; HTML "navigate", reload, traversal).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavigationKind {
    /// A new navigation (a link, the address bar, `location`).
    #[default]
    Navigate,
    /// A reload.
    Reload,
    /// A traversal of the session history (back, forward, `go`).
    BackForward,
}

/// What the engine knows of the navigation that made the document (the
/// navigation entry of the performance timeline, feature 8a2): swb's loader
/// gives no times for the phases of the request, only the result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavigationInfo {
    /// How the document was reached.
    pub kind: NavigationKind,
    /// The HTTP status of the response (0 for a document that did not
    /// come from the network).
    pub status: u16,
    /// The size of the response body in bytes.
    pub body_bytes: u64,
}

/// An entry of a form's entry list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormDataEntry {
    /// The name.
    pub name: String,
    /// The value.
    pub value: FormDataValue,
}

/// The value of a [`FormDataEntry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormDataValue {
    /// A string.
    Text(String),
    /// A file: an empty one without a name for a file input without a file.
    File(Arc<ChosenFile>),
}

/// The submission value of a form-associated custom element
/// (`ElementInternals.setFormValue()`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmissionValue {
    /// A string or a file, sent under the name of the element.
    Value(FormDataValue),
    /// The entries of a `FormData`.
    Entries(Vec<FormDataEntry>),
}

impl SubmissionValue {
    /// The bytes of the texts, for the limit (the bytes of files are shared
    /// with their objects).
    pub fn bytes(&self) -> usize {
        let of = |value: &FormDataValue| match value {
            FormDataValue::Text(text) => text.len(),
            FormDataValue::File(file) => file.name.len(),
        };
        match self {
            SubmissionValue::Value(value) => of(value),
            SubmissionValue::Entries(list) => {
                list.iter().map(|e| e.name.len() + of(&e.value) + 32).sum()
            }
        }
    }
}

/// The files of a file input.
pub type ChosenFiles = Rc<[Arc<ChosenFile>]>;

/// The most bytes that the files of one input have, with their names and types, and that the
/// different files of all inputs of a document have.
pub const MAX_FILE_BYTES: usize = 256 << 20;

/// A file of a file input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChosenFile {
    /// The name, without the folder.
    pub name: String,
    /// The MIME type; empty if it is not known.
    pub content_type: String,
    /// `lastModified`: milliseconds since 1970.
    pub last_modified: i64,
    /// The bytes.
    pub data: Arc<Vec<u8>>,
}

impl ChosenFile {
    /// The bytes of the names and the data.
    pub fn size(&self) -> usize {
        self.name.len() + self.content_type.len() + self.data.len()
    }
}

/// The decoded raster of the image that an `img` element shows, for
/// `drawImage` of Canvas 2D (ADR 0051 section 9).
#[derive(Clone, Debug)]
pub struct ImagePixels {
    /// The pixels, premultiplied RGBA, shared with the engine's image.
    pub pixels: Arc<swb_canvas::Pixmap>,
    /// The natural size in CSS pixels (the raster's size divided by the
    /// pixel density of the chosen `srcset` candidate).
    pub width: u32,
    /// See [`ImagePixels::width`].
    pub height: u32,
    /// True if drawing the image leaves a canvas origin-clean: decided when
    /// the load completed, from the URL of the response after the
    /// redirects.
    pub origin_clean: bool,
}

/// The frame that a `video` element shows ([`EngineHost::video_pixels`]).
#[derive(Clone, Debug)]
pub struct VideoPixels {
    /// The pixels, and the natural size of the video as their `width` and
    /// `height`: the size in `drawImage` and of an `ImageBitmap`.
    pub image: ImagePixels,
    /// The width and height of the decoded frame: the size of a texture. The
    /// pixels can have fewer (a reduced frame).
    pub decoded: (u32, u32),
}

/// An SVG image that an `img` element shows, for the canvas APIs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorDraw {
    /// The size in CSS pixels at which the caller draws it by default.
    pub width: f32,
    /// See [`VectorDraw::width`].
    pub height: f32,
    /// True if the image itself says its width and its height.
    pub has_width_and_height: bool,
    /// True if it says both, or one of them and an aspect ratio.
    pub has_size: bool,
}

/// What `drawImage` finds in an `img` element.
#[derive(Clone, Debug)]
pub enum ImageDraw {
    /// A decoded raster image.
    Pixels(ImagePixels),
    /// An SVG image: [`EngineHost::vector_pixels`] draws it at the size that the script needs.
    Vector(VectorDraw),
    /// Nothing to draw and no error: the image is not complete or has no
    /// `src`.
    Nothing,
    /// The image is complete but failed to load or decode (HTML: the
    /// "broken" state): `drawImage` throws an `InvalidStateError`.
    Broken,
}

/// The loading state of a face of `document.fonts` (CSS Font Loading,
/// `FontFaceLoadStatus`): the state that the text crate keeps.
pub use swb_text::WebFaceStatus as FontFaceStatus;

/// A face of `document.fonts`: an `@font-face` rule of the document, with
/// the descriptors as `FontFace` reports them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFaceInfo {
    /// The face's number in the page (stable while the rule stays).
    pub id: u32,
    /// `family`.
    pub family: String,
    /// `style`.
    pub style: String,
    /// `weight`.
    pub weight: String,
    /// `stretch`.
    pub stretch: String,
    /// `unicodeRange`.
    pub unicode_range: String,
    /// `featureSettings`.
    pub feature_settings: String,
    /// `display`.
    pub display: &'static str,
    /// `ascentOverride`, `descentOverride` and `lineGapOverride`.
    pub overrides: [String; 3],
    /// `sizeAdjust`.
    pub size_adjust: String,
    /// `variationSettings`.
    pub variation_settings: String,
    /// `status`.
    pub status: FontFaceStatus,
}

/// A face that a script made (`new FontFace()`, ADR 0051 section 13).
#[derive(Debug)]
pub struct ScriptFontFace {
    /// The face's number in the page.
    pub id: u32,
    /// The object of the face holds it: the engine drops a face that is not
    /// in `document.fonts` when nothing else holds its token.
    pub token: Arc<()>,
}

/// Why the engine did not make a face for a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontFaceError {
    /// The buffer holds no usable font.
    InvalidData,
    /// The document has too many faces or bytes of fonts.
    TooMany,
}

/// What an `img` element reports of its image (`complete`, `naturalWidth`,
/// `naturalHeight`, `currentSrc`; feature 10b).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageInfo {
    /// `complete`.
    pub complete: bool,
    /// `naturalWidth`.
    pub natural_width: u32,
    /// `naturalHeight`.
    pub natural_height: u32,
    /// `currentSrc`.
    pub current_src: String,
}

/// `MediaError` of a media element: its code, its message and the number of
/// the error (a new error has a new serial, so `element.error` is the same
/// object until the error changes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaErrorInfo {
    /// `MediaError.code`: 1 aborted, 2 network, 3 decode, 4 source not
    /// supported.
    pub code: u16,
    /// `MediaError.message` (Chromium's strings, ADR 0047 section 10).
    pub message: String,
    /// Grows with each new error of the engine.
    pub serial: u64,
}

/// What a `video` or `audio` element reports to the bindings (M14 feature
/// 6a, ADR 0047 section 10). Times are in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaInfo {
    /// `networkState`: 0 empty, 1 idle, 2 loading, 3 no source.
    pub network_state: u16,
    /// `readyState`: 0 nothing to 4 enough data.
    pub ready_state: u16,
    /// `currentSrc`: the absolute URL of the chosen resource, or "".
    pub current_src: String,
    /// `error`.
    pub error: Option<MediaErrorInfo>,
    /// `duration`: NaN before the metadata, infinity for a stream without
    /// a known duration.
    pub duration: f64,
    /// `currentTime`: the official playback position.
    pub current_time: f64,
    /// `paused`.
    pub paused: bool,
    /// `seeking`.
    pub seeking: bool,
    /// `videoWidth`.
    pub video_width: u32,
    /// `videoHeight`.
    pub video_height: u32,
    /// `buffered`, as (start, end) pairs.
    pub buffered: Vec<(f64, f64)>,
    /// `seekable`, as (start, end) pairs.
    pub seekable: Vec<(f64, f64)>,
    /// `played`, as (start, end) pairs (feature 6b).
    pub played: Vec<(f64, f64)>,
    /// `ended`.
    pub ended: bool,
    /// `volume`.
    pub volume: f64,
    /// `muted`.
    pub muted: bool,
    /// `playbackRate` (a value only: the playback runs at 1).
    pub playback_rate: f64,
    /// `defaultPlaybackRate`.
    pub default_playback_rate: f64,
}

impl Default for MediaInfo {
    /// An element that has not started to load: `NETWORK_EMPTY`,
    /// `HAVE_NOTHING`, no duration.
    fn default() -> MediaInfo {
        MediaInfo {
            network_state: 0,
            ready_state: 0,
            current_src: String::new(),
            error: None,
            duration: f64::NAN,
            current_time: 0.0,
            paused: true,
            seeking: false,
            video_width: 0,
            video_height: 0,
            buffered: Vec::new(),
            seekable: Vec::new(),
            played: Vec::new(),
            ended: false,
            volume: 1.0,
            muted: false,
            playback_rate: 1.0,
            default_playback_rate: 1.0,
        }
    }
}

/// What a script asks a media element to do (features 6a and 6b).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
    /// `load()`: HTML "media element load algorithm".
    Load,
    /// `pause()`: HTML "internal pause steps".
    Pause,
    /// `currentTime = seconds` (a finite number): HTML "seek".
    Seek(f64),
    /// `volume = value` (checked to be in 0 to 1).
    SetVolume(f64),
    /// `muted = value`.
    SetMuted(bool),
    /// `playbackRate = value`.
    SetPlaybackRate(f64),
    /// `defaultPlaybackRate = value`.
    SetDefaultPlaybackRate(f64),
}

/// What the engine says to `play()` (feature 6b, HTML `play()` steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayStart {
    /// The call made the promise with this number (the numbers of an
    /// element grow); the engine settles it with a [`MediaTask`].
    Pending(u64),
    /// Not allowed to play: `NotAllowedError` (the autoplay policy).
    NotAllowed,
    /// The element has no supported sources: `NotSupportedError`.
    NotSupported,
    /// Too many promises wait: `AbortError`.
    TooMany,
}

/// Why the engine rejects the pending `play()` promises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayRejection {
    /// `pause()`, the end of playback and the like: "interrupted by a call
    /// to `pause()`".
    Pause,
    /// A new load: "interrupted by a new load request".
    Load,
    /// The resource failed: `NotSupportedError`.
    NotSupported,
}

/// A task of the media element task source with the media element it
/// belongs to and the epoch of that element when it was queued (a load of the
/// element drops the tasks of older epochs, also those that were handed over
/// but not run yet: [`EngineHost::media_task_begin`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaDelivery {
    /// The node that the task is for: the media element, or one of its
    /// `source` children (their `error`).
    pub target: NodeId,
    /// The media element.
    pub owner: NodeId,
    /// The epoch of the media element.
    pub epoch: u32,
    /// What to do.
    pub task: MediaTask,
}

/// What the engine delivers to a media element, in order: an event, or the
/// settling of `play()` promises (all promises of the element with a
/// number up to `upto`, HTML "media element event task source").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaTask {
    /// A simple event (`loadstart`, `play`, ...).
    Event(&'static str),
    /// Resolve the pending `play()` promises up to the number.
    ResolvePlay(u64),
    /// Reject the pending `play()` promises up to the number.
    RejectPlay(u64, PlayRejection),
    /// A simple event at a Media Source Extensions object (ADR 0048
    /// section 4): `sourceopen` at a `MediaSource`, `updateend` at a
    /// `SourceBuffer`, `addsourcebuffer` at a list. A load of the element
    /// does not drop it.
    Mse(MseTarget, &'static str),
    /// The `track` children of the media element changed: its list of text
    /// tracks is brought up to date (`text_tracks.rs`). A load of the
    /// element does not drop it.
    SyncTracks,
    /// The active cues of the element's text tracks are to be brought up
    /// to date (HTML "time marches on", `text_tracks.rs`); the cause says
    /// how. A load of the element does not drop it.
    Cues(CueCause),
}

/// Why the engine asks the bindings to bring the active cues up to date
/// ([`MediaTask::Cues`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueCause {
    /// The playback position passed the next cue boundary that the
    /// bindings gave the engine.
    Boundary,
    /// A seek ended: the position was set, not reached by playback (no cue
    /// is "missed"). The first seek or start of playback makes the
    /// element's cues live ([`CueClock::started`]).
    Jump,
    /// Playback started: the cues become live if they were not, and the
    /// position moves by playback from here (HTML "time marches on" step 6:
    /// a cue that starts at the position and ends before it is missed at
    /// the next update).
    Play,
    /// The element loaded a new resource: the active cues are forgotten
    /// until the next jump.
    Load,
    /// Fire the events of cues that the bindings noted
    /// ([`EngineHost::media_queue_cue_events`]): the task comes after the
    /// events that the engine queued before it (`pause` of a cue's
    /// `pauseOnExit`).
    Fire,
}

/// What the bindings read of the media clock to bring the active cues up
/// to date ([`EngineHost::media_cue_clock`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CueClock {
    /// The playback position in whole microseconds.
    pub position_us: i64,
    /// A seek is in progress (`seeking`): the position is its target.
    pub seeking: bool,
    /// A seek ended or playback started since the element's last load: the
    /// element's cues are live. Before that its tracks have no active cues
    /// (Chromium computes none, measured).
    pub started: bool,
}

// ----- Media Source Extensions (M15 step 3a, ADR 0048) -----

/// The id of a `MediaSource` or `SourceBuffer` record of the engine.
pub type MseId = u64;

/// The target of an event of Media Source Extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MseTarget {
    /// A `MediaSource`.
    Source(MseId),
    /// The `sourceBuffers` list of a `MediaSource`.
    Buffers(MseId),
    /// The `activeSourceBuffers` list of a `MediaSource`.
    ActiveBuffers(MseId),
    /// A `SourceBuffer`.
    Buffer(MseId),
}

/// `MediaSource.readyState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceState {
    /// `"closed"`.
    Closed,
    /// `"open"`.
    Open,
    /// `"ended"`.
    Ended,
}

/// What a `MediaSource` reports to the bindings.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceInfo {
    /// `readyState`.
    pub state: SourceState,
    /// `duration` in seconds.
    pub duration: f64,
    /// The ids of `sourceBuffers`, in order.
    pub buffers: Vec<MseId>,
    /// The ids of `activeSourceBuffers`, in order.
    pub active: Vec<MseId>,
}

/// The argument of `endOfStream()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndOfStreamKind {
    /// `"network"`.
    Network,
    /// `"decode"`.
    Decode,
}

/// What a script asks a `MediaSource` to do.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceCommand {
    /// `addSourceBuffer(type)`: the id of the new buffer.
    AddSourceBuffer(String),
    /// `removeSourceBuffer(buffer)`.
    RemoveSourceBuffer(MseId),
    /// `endOfStream(error)`.
    EndOfStream(Option<EndOfStreamKind>),
    /// `duration = seconds` (any value; the engine checks it).
    SetDuration(f64),
    /// `setLiveSeekableRange(start, end)`.
    SetLiveSeekableRange(f64, f64),
    /// `clearLiveSeekableRange()`.
    ClearLiveSeekableRange,
}

/// What a `SourceBuffer` reports to the bindings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceBufferInfo {
    /// The buffer was removed from its `MediaSource`.
    pub removed: bool,
    /// `updating`.
    pub updating: bool,
    /// `mode` is `"sequence"`.
    pub sequence: bool,
    /// `timestampOffset`, `appendWindowStart`, `appendWindowEnd`.
    pub timestamp_offset: f64,
    pub window_start: f64,
    pub window_end: f64,
    /// The quota of the buffer in bytes: an append of more bytes is refused
    /// before its copy.
    pub quota: usize,
}

/// What a script asks a `SourceBuffer` to do.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceBufferCommand {
    /// `appendBuffer(data)` with a copy of the bytes.
    Append(Vec<u8>),
    /// `abort()`.
    Abort,
    /// `remove(start, end)`.
    Remove(f64, f64),
    /// `mode = "sequence"` (true) or `"segments"`.
    SetSequence(bool),
    /// `timestampOffset = seconds`.
    SetTimestampOffset(f64),
    /// `appendWindowStart = seconds`.
    SetWindowStart(f64),
    /// `appendWindowEnd = seconds`.
    SetWindowEnd(f64),
    /// `changeType(type)`.
    ChangeType(String),
}

/// The exception of a Media Source Extensions call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MseError {
    /// `InvalidStateError` with its message.
    InvalidState(String),
    /// `NotSupportedError`.
    NotSupported(String),
    /// `QuotaExceededError`.
    QuotaExceeded(String),
    /// `NotFoundError`.
    NotFound(String),
    /// `TypeError`.
    Type(String),
}

/// The state of an animation for the bindings (ADR 0044 section 7, ADR 0076).
#[derive(Clone, Debug)]
pub struct AnimationInfo {
    /// `animationName`, or the `transitionProperty` of a transition.
    pub name: String,
    /// True for a CSS transition (`CSSTransition`).
    pub transition: bool,
    /// The owning element of a CSS animation or transition.
    pub target: NodeId,
    /// The pseudo-element of the target (`"::before"`), if any.
    pub pseudo: Option<&'static str>,
    /// `playState`.
    pub play_state: swb_style::animation::AnimationPlayState,
    /// `pending`.
    pub pending: bool,
    /// `currentTime` in ms, or in percent of a scroll timeline (`on_scroll`).
    pub current_time: Option<f64>,
    /// True if the animation follows a scroll offset (ADR 0210).
    pub on_scroll: bool,
    /// True if the animation has no timeline (`animation-timeline: none`, or an unknown name).
    pub no_timeline: bool,
    /// True if `current_time` is a hold time (paused or seeked): scripts
    /// read it unchanged, a running one without float noise.
    pub held: bool,
    /// `startTime` in ms.
    pub start_time: Option<f64>,
    /// The timing of the effect as specified (`getTiming()`).
    pub specified: swb_style::animation::Timing,
    /// True if its duration is `auto`.
    pub auto_duration: bool,
    /// The timing that applies: that of a scroll timeline is in percent.
    pub timing: swb_style::animation::Timing,
    /// The effect's `animation-timing-function` (the default keyframe
    /// easing), as text.
    pub keyframe_easing: String,
    /// The timing at the current time (`getComputedTiming()`).
    pub computed: swb_style::animation::ComputedTiming,
    /// `replaceState`.
    pub replace_state: swb_style::animation::ReplaceState,
    /// `playbackRate`.
    pub playback_rate: f64,
}

/// What decides the `ready` and `finished` promises of an animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimationState {
    /// The play state.
    pub play_state: swb_style::animation::AnimationPlayState,
    /// True while a play or pause is pending.
    pub pending: bool,
    /// True if the finish notification ran: the animation is finished, and
    /// not only since a change of the current task.
    pub notified: bool,
}

/// Where a character of an SVG text is, in the user space of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SvgChar {
    /// The start of the character on its line.
    pub start: (f32, f32),
    /// Its end.
    pub end: (f32, f32),
    /// The bounding box: x, y, width and height.
    pub extent: [f32; 4],
    /// The angle in degrees.
    pub angle: f32,
}

/// What a script does with the SMIL timeline of an `svg` element (SVG 2
/// §19.1, the time control of `SVGSVGElement`; ADR 0049).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgTimelineCommand {
    /// `getCurrentTime()`, `animationsPaused()`: only read.
    Read,
    /// `pauseAnimations()`.
    Pause,
    /// `unpauseAnimations()`.
    Unpause,
    /// `setCurrentTime(seconds)`.
    Seek(f32),
}

/// A change of an animation by a script (ADR 0044 section 7, ADR 0076).
#[derive(Clone, Debug)]
pub enum AnimationCommand {
    /// `play()`.
    Play,
    /// `pause()`.
    Pause,
    /// `reverse()`.
    Reverse,
    /// `currentTime = ms` (`None`: `null`).
    SetCurrentTime(Option<f64>),
    /// `startTime = ms` (`None`: `null`).
    SetStartTime(Option<f64>),
    /// `playbackRate = rate`.
    SetPlaybackRate(f64),
    /// `updatePlaybackRate(rate)`.
    UpdatePlaybackRate(f64),
    /// `timeline = ...`.
    SetTimeline {
        /// False for `null`.
        active: bool,
        /// What a start time gains on the document timeline (a timeline
        /// with another origin).
        shift: f64,
    },
    /// `effect = ...`, and each change of an effect that a script made.
    SetEffect(Option<swb_style::animation::ScriptEffect>),
    /// `updateTiming()` of the effect of a CSS animation or transition.
    UpdateTiming(swb_style::animation::TimingUpdate),
    /// `cancel()`.
    Cancel,
    /// `cancel()` of an animation that has no listener or handler for
    /// `cancel`: queues no event at the animation (Chromium decides at the
    /// call).
    CancelUnheard,
    /// `finish()`.
    Finish,
    /// `finish()` of an animation that has no listener or handler for
    /// `finish`: queues no event for this finish.
    FinishUnheard,
    /// `persist()`.
    Persist,
    /// The microtask of a finish notification.
    NotifyFinished,
    /// A script has the object of the animation now.
    Track,
    /// The object of the animation of a script is gone.
    Forget,
}

/// One keyframe of `getKeyframes()`.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframeInfo {
    /// `offset`; `None` for `null`.
    pub offset: Option<f64>,
    /// `computedOffset`.
    pub computed_offset: f64,
    /// `easing`.
    pub easing: String,
    /// `composite`.
    pub composite: &'static str,
    /// The property values: (IDL attribute name, value).
    pub values: Vec<(String, String)>,
}

/// The effect of a CSS animation or transition as a script changes it.
#[derive(Clone, Debug)]
pub struct CssEffect {
    /// The keyframes, each with its easing.
    pub keyframes: Arc<swb_style::animation::KeyframeSet>,
    /// The timing as specified, also on a scroll timeline.
    pub timing: swb_style::animation::Timing,
    /// True if its duration is `auto`.
    pub auto_duration: bool,
}

/// Why `setPointerCapture()` or `releasePointerCapture()` throws (Chromium 148, measured with
/// `tools/probes/pointer-capture.json`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCaptureError {
    /// No active pointer has the id: `NotFoundError`.
    NoPointer,
    /// The element is not connected: `InvalidStateError`.
    NotConnected,
}

/// Why a `requestFullscreen()` or `exitFullscreen()` promise rejects
/// (Chromium 148: a `TypeError` with these messages, measured with
/// `tools/probes/fullscreen-api.json`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullscreenRejection {
    /// The element is not connected.
    NotConnected,
    /// No transient activation, or the permissions policy does not allow
    /// fullscreen.
    Permissions,
    /// `exitFullscreen()` of a document without a fullscreen element.
    NotActive,
    /// The fullscreen stack or the queue of requests is full.
    TooMany,
}

/// A fullscreen promise that the engine settles: the number that
/// [`EngineHost::fullscreen_request`] gave, and how it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FullscreenSettle {
    /// The engine's number of the promise.
    pub id: u64,
    /// `None`: resolve with `undefined`.
    pub rejection: Option<FullscreenRejection>,
}

/// A `fullscreenchange` or `fullscreenerror` event that the engine asks
/// the runtime to fire (Fullscreen "run the fullscreen steps": the event
/// bubbles and is composed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FullscreenFire {
    /// The target: an element, or the document node.
    pub target: NodeId,
    /// `fullscreenerror` (else `fullscreenchange`).
    pub error: bool,
    /// The `webkit` event name.
    pub webkit: bool,
}

/// Why a `requestPointerLock()` promise rejects (Chromium 148, measured
/// with `tools/probes/pointer-lock.json`, except where the variant says
/// otherwise).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerLockRejection {
    /// The element is not in the document: `WrongDocumentError`.
    NotConnected,
    /// Another request waits for its answer: `InUseAttributeError`.
    Pending,
    /// `unadjustedMovement: true`: `NotSupportedError` (the platform has no
    /// unadjusted motion).
    Unsupported,
    /// The request came from a frame document: `NotSupportedError`. A
    /// departure (the engine locks the pointer for the top-level document
    /// only; ADR 0062).
    InFrame,
    /// The call has no transient activation, after the user ended the last
    /// lock (any request with the host policy "ask", unless the document's
    /// own `exitPointerLock()` ended the last lock): `NotAllowedError` (not
    /// measured: headless Chromium has no user exit and no host that asks).
    NeedsGesture,
    /// The window does not have the focus (the host asks): `WrongDocumentError`
    /// (not measured).
    NotFocused,
    /// The lock ended before the host answered the request:
    /// `SecurityError` (not measured).
    EndedBeforeGrant,
    /// The host refused the lock: `SecurityError` (not measured).
    Refused,
}

/// What `requestPointerLock()` did in its task (see
/// [`EngineHost::pointer_lock_request`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerLockCall {
    /// The request waits: the number of the promise that the engine settles.
    Pending(u64),
    /// The element is locked already: the promise resolves at once (measured:
    /// before the listeners that follow in the same event), and the event
    /// follows in a task.
    Resolved,
}

/// A pointer lock promise that the engine settles: the number that
/// [`EngineHost::pointer_lock_request`] gave, and how it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerLockSettle {
    /// The engine's number of the promise.
    pub id: u64,
    /// `None`: resolve with `undefined`.
    pub rejection: Option<PointerLockRejection>,
}

/// A `pointerlockchange` (`error` false) or `pointerlockerror` event for the
/// engine to fire at the document (Pointer Lock 2.0 "pointerlockchange":
/// not bubbling, not cancelable, not composed; measured).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerLockFire {
    /// `pointerlockerror` (else `pointerlockchange`).
    pub error: bool,
}

/// The document of a task, as the engine lends it to the bindings.
pub trait EngineHost: Any {
    /// The user agent string (`navigator.userAgent`, ADR 0030): the one
    /// that requests send.
    fn user_agent(&self) -> &'static str {
        swb_net::USER_AGENT
    }

    /// How the document was reached, and what the response was.
    fn navigation_info(&self) -> NavigationInfo {
        NavigationInfo::default()
    }

    /// The cookies that a script of the document sees (`document.cookie`,
    /// feature 8b): the page's jar without the `HttpOnly` cookies. The
    /// bindings call it only for a document with an `http:` or `https:`
    /// URL. The default has no jar.
    fn cookie_string(&self) -> String {
        String::new()
    }

    /// Stores the cookie of a string that a script wrote to
    /// `document.cookie`. Rejected cookies are ignored.
    fn set_cookie(&mut self, line: &str) {
        let _ = line;
    }

    /// The Web Storage of the page, shared by its documents (the engine
    /// creates one store for the page). The default has none; the
    /// runtime then uses a store of its own, which lasts as long as the
    /// runtime.
    fn storage(&self, kind: StorageKind) -> Option<SharedStorage> {
        let _ = kind;
        None
    }

    /// The DOM of the document.
    fn dom(&self) -> &Document;

    /// The DOM, for changes through the change functions of `swb_dom`. The
    /// engine processes the changes when the state comes back (the journal
    /// drain of ADR 0028 section 3).
    fn dom_mut(&mut self) -> &mut Document;

    /// The document URL, serialized (`document.URL`).
    fn url(&self) -> String;

    /// The serialized origin of the document (`self.origin`): not the URL's
    /// for `about:blank`, `about:srcdoc` and sandboxed documents.
    fn origin_text(&self) -> String {
        swb_net::Url::parse(&self.url()).map_or_else(
            |_| "null".to_owned(),
            |url| url.origin().ascii_serialization(),
        )
    }

    /// The URL that gives the document its cookies and storage, serialized:
    /// the creator's for `about:blank` and `about:srcdoc` documents with their
    /// creator's origin, else the document's own.
    fn storage_url(&self) -> String {
        self.url()
    }

    /// The partition of the document's storage key (ADR 0031 section 3): empty for a
    /// top-level document and for a frame whose ancestors are all of its site, else the
    /// top-level site. The default is the empty partition.
    fn storage_partition(&self) -> crate::storage::StoragePartition {
        crate::storage::StoragePartition::FirstParty
    }

    /// True if the document is a frame document whose sandbox has no
    /// `allow-same-origin`, whatever its URL.
    fn sandboxed_origin(&self) -> bool {
        false
    }

    /// The document base URL, serialized (`baseURI`). It reflects the
    /// `base` elements of the DOM as it is now, also after changes of this
    /// task.
    fn base_url(&mut self) -> String;

    /// `value` parsed as a URL relative to the document base URL and
    /// serialized, or `None` if it does not parse (`[ReflectURL]`).
    fn parse_url(&mut self, value: &str) -> Option<String>;

    /// The name of the document's character encoding (`characterSet`,
    /// for example `UTF-8` or `windows-1252`).
    fn character_set(&self) -> &'static str;

    /// The URL of the document that linked to this one
    /// (`document.referrer`), serialized, or empty.
    fn referrer(&self) -> String {
        String::new()
    }

    /// The content type of the document (`text/html`, `text/plain`,
    /// `image/png`).
    fn content_type(&self) -> &str;

    /// One step of the document's parser (feature 5c): it parses until the
    /// end tag of a `script` element (with the position of the script's
    /// text in the source, `None` for a script from `document.write`) or
    /// to the end of the input, and processes the changes. `None` if the
    /// document has no parser (it is complete; a [`ParseStep::Finished`]
    /// drops the parser).
    fn parse_step(&mut self) -> Option<(ParseStep, Option<TextPosition>)> {
        None
    }

    /// The document's parser, for the insertion point of `document.write`
    /// (M9 feature 2): the runtime marks the run of each script that the
    /// parser starts ([`HtmlParser::enter_script`]) and puts written text
    /// in ([`HtmlParser::write`]). `None` without a parser.
    fn parser(&mut self) -> Option<&mut HtmlParser> {
        None
    }

    /// Reads the text that `document.write` put into the parser, up to the
    /// insertion point or the end tag of a `script` element, and processes
    /// the changes ([`HtmlParser::resume_written`]). `None` without a
    /// parser.
    fn parse_written_step(&mut self) -> Option<WrittenStep> {
        None
    }

    /// Ends the pause of the parser for a custom element
    /// ([`ParseStep::CustomElement`], [`WrittenStep::CustomElement`]; ADR
    /// 0035 section 8): `element` takes the place of `placeholder` and is
    /// inserted where the tree builder asked ([`HtmlParser::finish_custom_element`];
    /// `None`: the placeholder is inserted with the token's attributes). The
    /// changes are processed with the next step.
    fn finish_custom_element(&mut self, placeholder: NodeId, element: Option<NodeId>) {
        let _ = (placeholder, element);
    }

    /// True if the document has a style sheet that is blocking scripts
    /// (HTML §4.2.4): a style sheet of the parser, for the current media,
    /// that has not loaded yet.
    fn style_sheets_block_scripts(&mut self) -> bool {
        false
    }

    /// Starts the fetch of the script at `url` (absolute, from
    /// [`EngineHost::parse_url`]) for the script element `node`, as a
    /// classic script or a module script (`mode`), with the element's
    /// `integrity`; the engine hands the
    /// result to [`crate::ScriptRuntime::script_fetched`]. False if the
    /// document may not load the URL (the fetch fails at once).
    fn fetch_script(&mut self, node: NodeId, url: &str, mode: crate::ScriptFetchMode) -> bool {
        let _ = (node, url, mode);
        false
    }

    /// The Blob URLs of the agent of the document, for its images, scripts, style sheets
    /// and fonts. The runtime calls it each time it gets the document. The default loads no
    /// `blob:` URL.
    fn use_blob_urls(&mut self, urls: &crate::BlobUrlStore) {
        let _ = urls;
    }

    /// Starts the fetch of a module of the module map (ADR 0034 section 8)
    /// at `url` (absolute, without a fragment), as a module script
    /// (`cors`, the JavaScript MIME type check, UTF-8): the engine hands
    /// the result to [`crate::ScriptRuntime::module_fetched`] with `id`.
    /// False if the document may not load the URL (the fetch fails at
    /// once).
    fn fetch_module(&mut self, id: u64, url: &str, options: crate::ModuleFetch) -> bool {
        let _ = (id, url, options);
        false
    }

    /// Makes the fetch `id` of [`EngineHost::fetch_module`] delay the `load`
    /// event, if it does not (a script element joined the fetch of an
    /// `import()`; ADR 0034 section 10). Nothing if the fetch is not there.
    fn delay_load_for_module(&mut self, id: u64) {
        let _ = id;
    }

    /// Starts the fetch of a script's `fetch()` call (feature 10a): the
    /// engine gives the request its initiator (the document's origin), runs
    /// it through its loader and queue (at most 64 at once per document)
    /// and later hands the result to
    /// [`crate::ScriptRuntime::api_fetch_completed`]. Returns the id of the
    /// call, or `None` if the document may not load the URL or its queue is
    /// full (the call fails at once).
    fn start_api_fetch(&mut self, request: swb_net::Request) -> Option<u64> {
        let _ = request;
        None
    }

    /// True if requests go to servers, whose answer can last for ever (the
    /// stream of an `EventSource`, ADR 0072). The default is a host without a
    /// network.
    fn is_live(&self) -> bool {
        false
    }

    /// Drops the call `id` of [`EngineHost::start_api_fetch`] (its signal
    /// aborted): a queued request is not sent, and the result of one in
    /// flight is ignored.
    fn cancel_api_fetch(&mut self, id: u64) {
        let _ = id;
    }

    /// The wake-up of the loop that runs this runtime, for the bodies of
    /// `fetch()` that arrive in parts (M22 step 6, ADR 0058 section 5): the
    /// engine then calls [`crate::ScriptRuntime::poll_bodies`] when
    /// [`swb_net::BodyWake::take`] says so. `None` (the default, and in
    /// virtual time) delivers each response when its body has ended, in
    /// parts of 64 KiB, one task each.
    fn body_wake(&mut self) -> Option<Arc<swb_net::BodyWake>> {
        None
    }

    /// Opens the connection of a `WebSocket` (ADR 0072): the engine signs the
    /// request as it signs that of a `fetch()`, and the events of the socket
    /// signal the wake-up of [`EngineHost::body_wake`]. `None` (the default)
    /// if the connection fails at once: a replay, a blocked port, too many
    /// sockets, a worker in virtual time.
    fn open_socket(&mut self, request: swb_net::SocketRequest) -> Option<swb_net::Socket> {
        let _ = request;
        None
    }

    /// Runs a request as [`EngineHost::start_api_fetch`] does and waits for
    /// its answer: a synchronous `XMLHttpRequest`. It blocks the thread. A
    /// worker waits for at most `wait` milliseconds of page time
    /// ([`crate::Wait::PageMillis`]); a document, whose requests have no
    /// timeout, for at most what is left of the time of the task
    /// ([`crate::Wait::Task`]). `None`: no bound of the script. Another host
    /// refuses.
    fn fetch_and_wait(
        &mut self,
        request: swb_net::Request,
        wait: Option<crate::Wait>,
    ) -> crate::WaitedFetch {
        let _ = (request, wait);
        crate::WaitedFetch::Refused
    }

    /// Gets the script at `url` for `importScripts()` and waits for it. A
    /// `blob:` URL comes with its bytes in `script`. Only a worker has it.
    fn import_script(&mut self, url: &str, script: crate::WorkerScript) -> crate::ScriptImport {
        let _ = (url, script);
        crate::ScriptImport::Failed
    }

    /// Starts a worker on a thread of its own (ADR 0057 section 4) and
    /// returns at once. A worker that cannot run gets its `error` event
    /// ([`crate::WorkerPort::fail`]). The default host starts no workers:
    /// every worker fails.
    fn start_worker(&mut self, start: crate::WorkerStart) -> Arc<dyn crate::WorkerHandle> {
        let now = start.clock.page_time();
        start.port.fail(now);
        Arc::new(crate::NoWorker)
    }

    /// [`EngineHost::fetch_module`] for a worker: a `blob:` URL comes with its bytes in
    /// `script`. The default has no network. The result goes to
    /// [`crate::ScriptRuntime::receive_module`] with `id`.
    fn fetch_module_script(
        &mut self,
        id: u64,
        url: &str,
        script: crate::WorkerScript,
        options: crate::ModuleFetch,
    ) -> bool {
        let _ = script;
        self.fetch_module(id, url, options)
    }

    /// The states that selectors see (`:hover`, `:focus`, ...), for
    /// `matches`, `closest` and `querySelector*`. With `controls_of`, the
    /// states of the form controls (`:checked`, `:valid`, ...) in the tree
    /// of that node are current for the DOM as it is now; the caller asks
    /// for them only when a selector reads them. The default has no state.
    fn element_states(&mut self, controls_of: Option<NodeId>) -> ElementStates {
        let _ = controls_of;
        ElementStates::default()
    }

    /// `value` parsed as a URL relative to the document URL (not the base
    /// URL) and serialized (`base.href`). The default uses
    /// [`EngineHost::parse_url`].
    fn parse_url_against_document_url(&mut self, value: &str) -> Option<String> {
        self.parse_url(value)
    }

    /// The `value` of a text field or text area as the page sees it (the
    /// value the user typed or a script wrote, else the default from the
    /// attributes); `None` for the other elements. The state of form
    /// controls is the engine's (feature 6c).
    fn control_value(&mut self, node: NodeId) -> Option<String> {
        let _ = node;
        None
    }

    /// Sets the value of a text field or text area (the dirty value flag
    /// becomes true). [`ControlWrite::NotControl`] for the other elements;
    /// [`ControlWrite::OverLimit`] if the values that scripts wrote reached
    /// the budget of the document (ADR 0028 section 16), and then the value
    /// is not stored.
    fn set_control_value(&mut self, node: NodeId, value: &str) -> ControlWrite {
        let _ = (node, value);
        ControlWrite::NotControl
    }

    /// `valueAsNumber` of an `input` (NaN for a value that is no number);
    /// `None` for a type without numbers.
    fn control_number(&mut self, node: NodeId) -> Option<f64> {
        let _ = node;
        None
    }

    /// `valueAsDate` of an `input` in milliseconds since 1970 (NaN for a
    /// value that is no date); `None` for a type without dates.
    fn control_date(&mut self, node: NodeId) -> Option<f64> {
        let _ = node;
        None
    }

    /// The value string for the number `x` that a script sets with
    /// `valueAsNumber`; `None` for a type without numbers.
    fn control_number_text(&mut self, node: NodeId, x: f64) -> Option<String> {
        let _ = (node, x);
        None
    }

    /// The value string for the date `ms` that a script sets with
    /// `valueAsDate`; `None` for a type without dates.
    fn control_date_text(&mut self, node: NodeId, ms: f64) -> Option<String> {
        let _ = (node, ms);
        None
    }

    /// The value after `stepUp(count)` (`stepDown` with a negative count);
    /// `None` if it stays.
    ///
    /// # Errors
    ///
    /// The type or the `step` attribute allows no steps.
    fn control_step(&mut self, node: NodeId, count: f64) -> Result<Option<String>, StepError> {
        let _ = (node, count);
        Err(StepError::NotSteppable)
    }

    /// The validity states of an element (`validity`, `willValidate`):
    /// those of a form control, or only `customError` for the other
    /// elements that have the constraint validation API (`fieldset`,
    /// `output`), which are never candidates.
    fn control_validity(&mut self, node: NodeId) -> ControlValidity {
        let _ = node;
        ControlValidity::default()
    }

    /// `validationMessage`: Chromium's English text of the first state
    /// that is set; empty for an element that is not a candidate.
    fn control_validation_message(&mut self, node: NodeId) -> String {
        let _ = node;
        String::new()
    }

    /// `setCustomValidity(message)`; an empty message clears the error.
    /// [`ControlWrite::OverLimit`] if the messages reached the budget of
    /// the document (ADR 0028 section 16), and then nothing is stored.
    fn set_custom_validity(&mut self, node: NodeId, message: &str) -> ControlWrite {
        let _ = (node, message);
        ControlWrite::Done
    }

    /// Stores the submission value of a form-associated custom element.
    /// [`ControlWrite::OverLimit`] if the values reached the budget of the
    /// document, and then nothing is stored.
    fn set_submission_value(
        &mut self,
        node: NodeId,
        value: Option<SubmissionValue>,
    ) -> ControlWrite {
        let _ = (node, value);
        ControlWrite::Done
    }

    /// A validation of `form` found an invalid control and reported it
    /// (`reportValidity()`, a submission): its controls count as interacted
    /// with, for `:user-valid` and `:user-invalid`.
    fn form_validation_reported(&mut self, form: NodeId) {
        let _ = form;
    }

    /// True if `node` is a candidate for constraint validation and fails
    /// it (an `invalid` event is due).
    fn control_is_invalid(&mut self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// The `indeterminate` property of a checkbox changed (the
    /// `:indeterminate` pseudo-class follows it).
    fn set_control_indeterminate(&mut self, node: NodeId, value: bool) {
        let _ = (node, value);
    }

    /// The cloning steps of `input` and `textarea`: copies the value and
    /// the checkedness of `from` to its copy `to` if `from` has the dirty
    /// value flag or the dirty checkedness flag.
    fn copy_control_state(&mut self, from: NodeId, to: NodeId) -> ControlWrite {
        let _ = (from, to);
        ControlWrite::Done
    }

    /// Takes what scripts and the user gave the controls and options below
    /// `root` (inclusive), which leave for another document of the runtime.
    fn take_control_snapshots(&mut self, root: NodeId) -> Vec<(NodeId, ControlSnapshot)> {
        let _ = root;
        Vec::new()
    }

    /// The same as [`EngineHost::take_control_snapshots`] for copies, of `root`
    /// and with `deep` of its descendants; nothing changes here.
    fn copy_control_snapshots(
        &mut self,
        root: NodeId,
        deep: bool,
    ) -> Vec<(NodeId, ControlSnapshot)> {
        let _ = (root, deep);
        Vec::new()
    }

    /// Gives the control `node` of this document what another document's
    /// control had.
    fn put_control_snapshot(&mut self, node: NodeId, snapshot: ControlSnapshot) -> ControlWrite {
        let _ = (node, snapshot);
        ControlWrite::Done
    }

    /// The selection of a text field or text area, or `None` if the
    /// element has no selection (an input of a type that the selection
    /// API does not apply to, another element).
    fn control_selection(&mut self, node: NodeId) -> Option<SelectionRange> {
        let _ = node;
        None
    }

    /// The selection of a text field or text area as a cheap key (byte
    /// offsets of the start and the end in the value, and the direction):
    /// two keys are equal if the selection is. `None` if the element has no
    /// selection or no state. The selection events compare keys, so a write
    /// of a large value does not scan it. With `sync` the state of a
    /// control in the document is made current first (a rebuild if the
    /// DOM changed); without it a control that has no current state gives
    /// `None`, so that a loop of value writes does not rebuild the states.
    fn control_selection_key(&mut self, node: NodeId, sync: bool) -> Option<SelectionKey> {
        let _ = (node, sync);
        None
    }

    /// Sets the selection of a text field or text area (HTML "set the
    /// selection range": offsets are clamped, `start` above `end`
    /// collapses to `end`). False if the element has no selection.
    fn set_control_selection(
        &mut self,
        node: NodeId,
        start: u32,
        end: u32,
        backward: bool,
    ) -> bool {
        let _ = (node, start, end, backward);
        false
    }

    /// Selects all the text of a text field or text area. False for the
    /// other elements.
    fn select_control_text(&mut self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// `setRangeText`: replaces the range between two offsets (UTF-16 code
    /// units, clamped) of a text field or text area, then sets the
    /// selection as `mode` says. The value counts as changed by a script.
    fn set_control_range_text(
        &mut self,
        node: NodeId,
        replacement: &str,
        start: u32,
        end: u32,
        mode: RangeTextMode,
    ) -> ControlWrite {
        let _ = (node, replacement, start, end, mode);
        ControlWrite::NotControl
    }

    /// The `type` attribute of an `input` changed; `old_value` is the
    /// value before it if the old type had the value mode `value`. The
    /// engine sanitizes the value for the new type (also for a control that
    /// has no state yet) and drops a value that a script wrote if the new
    /// type shows the `value` attribute instead.
    fn input_type_changed(&mut self, node: NodeId, old_value: Option<String>) {
        let _ = (node, old_value);
    }

    /// The files of an `input` of the type `file`; `None` for the other elements. The same
    /// `Rc` until they change, except for an input without files.
    fn control_files(&mut self, node: NodeId) -> Option<ChosenFiles> {
        let _ = node;
        None
    }

    /// Sets the files of an `input` of the type `file`.
    fn set_control_files(&mut self, node: NodeId, files: ChosenFiles) {
        let _ = (node, files);
    }

    /// Asks the user for the files or the option of the control `node` when the task
    /// ends ("show the picker, if applicable").
    fn request_picker(&mut self, node: NodeId) {
        let _ = node;
    }

    /// The checkedness of an `input`; `None` for the other elements.
    fn control_checked(&mut self, node: NodeId) -> Option<bool> {
        let _ = node;
        None
    }

    /// Sets the checkedness of an `input` (the dirty checkedness flag
    /// becomes true; checking a radio button unchecks the others of its
    /// group; an input of another type keeps it for later). False for the
    /// other elements.
    fn set_control_checked(&mut self, node: NodeId, checked: bool) -> bool {
        let _ = (node, checked);
        false
    }

    /// `select.selectedIndex`: the index of the first selected option in
    /// the list of options, or -1.
    fn selected_index(&mut self, select: NodeId) -> i32 {
        let _ = select;
        -1
    }

    /// `select.selectedIndex = index`.
    fn set_selected_index(&mut self, select: NodeId, index: i32) {
        let _ = (select, index);
    }

    /// `option.selected`.
    fn option_selected(&mut self, option: NodeId) -> bool {
        let _ = option;
        false
    }

    /// `option.selected = selected`.
    fn set_option_selected(&mut self, option: NodeId, selected: bool) {
        let _ = (option, selected);
    }

    /// The selectedness of a new option (`new Option()`) without the
    /// dirtiness flag: it stays until the `selected` attribute is added or
    /// removed, or a script writes `option.selected`.
    fn set_option_initial_selected(&mut self, option: NodeId, selected: bool) {
        let _ = (option, selected);
    }

    /// The attribute `name` (`checked`, `form`, `name` or `type`) of the `input` element
    /// `node` was set or removed. Called right after the change.
    fn radio_attribute_changed(&mut self, node: NodeId, name: &str) {
        let _ = (node, name);
    }

    /// The `selected` attribute of `option` was added or removed. Called
    /// right after the change, before any other change of the DOM.
    fn option_selected_attribute_changed(&mut self, option: NodeId) {
        let _ = option;
    }

    /// The scroll offset of the viewport in CSS px (the page coordinates
    /// of mouse events add it).
    fn scroll_offset(&self) -> (f64, f64) {
        (0.0, 0.0)
    }

    /// The focused element of the document, if any (the node in the
    /// engine's element states; `document.activeElement` falls back to the
    /// body).
    fn focused_element(&self) -> Option<NodeId> {
        None
    }

    /// True while the window has the focus (`document.hasFocus()`): not
    /// after Tab left the page, and not after the frame that held the focus
    /// was removed. A page whose focus is in a frame has it.
    fn window_has_focus(&self) -> bool {
        true
    }

    /// The window's user activation (`navigator.userActivation`): whether
    /// it has sticky activation (`hasBeenActive`) and transient activation
    /// (`isActive`) at the page time `now` (milliseconds). The engine notes
    /// the user's presses and keys (HTML "activation notification").
    fn user_activation(&self, now: f64) -> (bool, bool) {
        let _ = now;
        (false, false)
    }

    /// `window.open()` of a new window at the page time `now` (milliseconds): true if
    /// the window has a transient activation, which this consumes.
    fn may_open_window(&mut self, now: f64) -> bool {
        let _ = now;
        false
    }

    /// True if a script may bring another window to the front at the page time `now`
    /// (milliseconds): once for each activation of the user.
    fn may_focus_window(&mut self, now: f64) -> bool {
        let _ = now;
        false
    }

    /// `document.hidden`: the user does not see the page (its window is hidden,
    /// or it is in a tab behind another one).
    fn page_hidden(&self) -> bool {
        false
    }

    /// `document.fullscreenEnabled`: the document may use the Fullscreen
    /// API (the top-level document; a frame whose permissions policy allows
    /// it).
    fn fullscreen_enabled(&self) -> bool {
        false
    }

    /// `element.requestFullscreen()` (`webkit`: the `webkit` call, which has
    /// no promise): checks the request, takes the transient activation if
    /// the request passes, and queues it for the next rendering update.
    /// Returns the engine's number of the request, which
    /// [`FullscreenSettle`] names; `None` if too many requests wait. `now`
    /// is the page time in milliseconds (the transient activation expires in
    /// page time).
    fn fullscreen_request(&mut self, element: NodeId, webkit: bool, now: f64) -> Option<u64> {
        let _ = (element, webkit, now);
        None
    }

    /// `document.exitFullscreen()`: queues the exit; the number as for
    /// [`EngineHost::fullscreen_request`].
    fn fullscreen_exit(&mut self, webkit: bool) -> Option<u64> {
        let _ = webkit;
        None
    }

    /// `element.requestPointerLock()`: checks the request in the calling
    /// task and queues it. Returns the engine's number of the request, which
    /// [`PointerLockSettle`] names, or `Resolved`. A request that fails the checks returns
    /// its rejection: the promise rejects at once (measured: a rejection of
    /// the calling task comes before the settlement of earlier requests) and
    /// the `pointerlockerror` event is queued. A host without a pointer lock
    /// returns `Unsupported`. `now` is the page time in milliseconds.
    fn pointer_lock_request(
        &mut self,
        element: NodeId,
        unadjusted: bool,
        now: f64,
    ) -> Result<PointerLockCall, PointerLockRejection> {
        let _ = (element, unadjusted, now);
        Err(PointerLockRejection::Unsupported)
    }

    /// `document.exitPointerLock()`: the document has no locked element from
    /// now on, and a `pointerlockchange` event follows if it had one.
    fn pointer_lock_exit(&mut self) {}

    /// `document.pointerLockElement` before the retargeting: the element that
    /// the host locked the pointer to.
    fn pointer_lock_element(&self) -> Option<NodeId> {
        None
    }

    /// `element.setPointerCapture(pointerId)` (Pointer Events "Pointer capture", M15 step 6a):
    /// `node` becomes the pending capture target of the pointer, if a button is held; the
    /// capture takes effect before the next pointer event. `NoPointer` if no such pointer is
    /// active (only the mouse, id 1, is), `NotConnected` for a node outside the document.
    fn set_pointer_capture(
        &mut self,
        node: NodeId,
        pointer_id: i32,
    ) -> Result<(), PointerCaptureError> {
        let _ = (node, pointer_id);
        Err(PointerCaptureError::NoPointer)
    }

    /// `element.releasePointerCapture(pointerId)`: `node` is no longer the pending capture
    /// target; `NoPointer` if the pointer is not active.
    fn release_pointer_capture(
        &mut self,
        node: NodeId,
        pointer_id: i32,
    ) -> Result<(), PointerCaptureError> {
        let _ = (node, pointer_id);
        Err(PointerCaptureError::NoPointer)
    }

    /// `element.hasPointerCapture(pointerId)`: `node` is the pending capture target of the
    /// pointer.
    fn has_pointer_capture(&mut self, node: NodeId, pointer_id: i32) -> bool {
        let _ = (node, pointer_id);
        false
    }

    /// The `iframe` element of the document that holds the focus through
    /// its frame: `document.activeElement` is the element while no element
    /// of the document itself is focused. It is not the focused element
    /// for `:focus` or for the focusing steps (no `blur` event for it).
    fn frame_focus_element(&self) -> Option<NodeId> {
        None
    }

    /// True if a script can focus `node`: it is a focusable area (HTML
    /// "focusable area": a link, a control that is not disabled, an element
    /// with `tabindex`) and it is rendered (its style and its ancestors'
    /// are not `display: none` and it is not `visibility: hidden`; no
    /// layout is needed).
    fn can_focus(&mut self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// True if `node` is connected and rendered as `can_focus` says (no
    /// `display: none` on it or an ancestor, not `visibility: hidden`), also
    /// if it is no focusable area: a dialog takes the focus itself only
    /// if it is rendered.
    fn is_rendered_for_focus(&mut self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// The focus delegate of a shadow host whose root delegates focus (HTML
    /// "focus delegate"); `None` for other elements and for a tree without
    /// an element that can be focused.
    fn focus_delegate(&mut self, host: NodeId) -> Option<NodeId> {
        let _ = host;
        None
    }

    /// Moves the focus to `node` or removes it. `visible` sets
    /// `:focus-visible`. The engine does not restyle at once: a loop of
    /// `focus()` calls stays linear.
    fn set_focus(&mut self, node: Option<NodeId>, visible: bool) {
        let _ = (node, visible);
    }

    /// True while the last input that moved the focus or pressed a key was
    /// the keyboard, or there was none. `focus()` without the `focusVisible`
    /// option matches `:focus-visible` exactly then (Chromium's heuristic).
    fn keyboard_modality(&self) -> bool {
        true
    }

    /// Sets the modality: a label's activation focuses its control as a
    /// mouse press does.
    fn set_keyboard_modality(&mut self, keyboard: bool) {
        let _ = keyboard;
    }

    /// True if the user edited the value of the text control `node` since
    /// it got the focus or since its last `change` event, and the value
    /// differs from the one then (the user's edit was committed: `change`
    /// fires). Clears the state of the control either way.
    fn take_pending_change(&mut self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// Asks to scroll `node` into view as `focus()` without `preventScroll`
    /// does: at the next geometry query of the task or when the task ends,
    /// whichever comes first (Chromium's `scrollY` right after `focus()`
    /// shows the scroll; a loop of `focus()` calls must not lay out at each
    /// call).
    fn request_scroll_into_view(&mut self, node: NodeId) {
        let _ = node;
    }

    /// Asks the page to follow the hyperlink of the `a` or `area` element
    /// `node` when the task ends (HTML "follow the hyperlink"). False if
    /// the element has no `href` that resolves. A link to a fragment of the
    /// document scrolls; one to another document navigates.
    fn request_hyperlink(&mut self, node: NodeId) -> bool {
        let _ = node;
        false
    }

    /// The Blob URL that a click on the `a` or `area` element `node` saves as a file
    /// (HTML "download the hyperlink"): it has a `download` attribute.
    fn blob_download(&self, node: NodeId) -> Option<String> {
        let _ = node;
        None
    }

    /// Asks the page to save `content`, the blob of [`Host::blob_download`] with its
    /// MIME type, when the task ends.
    fn save_blob(&mut self, node: NodeId, content: (Vec<u8>, String)) {
        let _ = (node, content);
    }

    /// Asks the user (`alert()`, `confirm()`, `prompt()`) and waits for the answer: the
    /// text of a `prompt()`, else an empty one. `None`: the dialog was dismissed, or the
    /// document may not ask.
    fn show_dialog(&mut self, kind: DialogKind<'_>, message: &str) -> Option<String> {
        let _ = (kind, message);
        None
    }

    /// The controls of `form` that fail constraint validation, in tree
    /// order.
    fn invalid_controls(&mut self, form: NodeId) -> Vec<NodeId> {
        let _ = form;
        Vec::new()
    }

    /// Asks the page to submit `form` when the task ends (HTML "submit":
    /// the planned navigation), with the submit button `submitter` or
    /// without. False if the submission does not navigate (an action that
    /// cannot load, a `dialog` form). `coordinate` is the point of the
    /// click relative to the submitter, for an image button (0, 0 for
    /// `click()`).
    ///
    /// `entries` replaces the form's entry list when a `formdata` listener
    /// changed it (feature 10b).
    fn request_form_submission(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
        coordinate: (i32, i32),
        entries: Option<Vec<FormDataEntry>>,
    ) -> bool {
        let _ = (form, submitter, coordinate, entries);
        false
    }

    /// `complete`, the natural size and `currentSrc` of the `img` element
    /// `node` (feature 10b). The default knows no loads: an image is
    /// complete when it has neither `src` nor `srcset`.
    fn image_info(&mut self, node: NodeId) -> ImageInfo {
        let has = |name: &str| {
            self.dom()
                .element(node)
                .and_then(|e| e.attr(name))
                .is_some_and(|v| !v.is_empty())
        };
        ImageInfo {
            complete: !has("src") && !has("srcset"),
            ..ImageInfo::default()
        }
    }

    /// What the `img` element `node` gives `drawImage` (ADR 0051 section
    /// 9). `default_size` is the size in CSS pixels of an SVG image that has
    /// none: that of the canvas. The default has no images.
    fn image_pixels(&mut self, node: NodeId, default_size: (f32, f32)) -> ImageDraw {
        let _ = (node, default_size);
        ImageDraw::Nothing
    }

    /// The straight RGBA pixels of the raster image that
    /// [`EngineHost::image_pixels`] gives for `node`, in its size and rows top
    /// first, if the premultiplied pixels lost colors; else `None`. The
    /// default has no images.
    fn image_straight(&mut self, node: NodeId) -> Option<Arc<Vec<u8>>> {
        let _ = node;
        None
    }

    /// The SVG image that the `img` element `node` shows ([`ImageDraw::Vector`]), drawn at
    /// about `size` pixels (ADR 0071 section 9). `None` if there is nothing to draw. The
    /// default has no images.
    fn vector_pixels(
        &mut self,
        node: NodeId,
        image: VectorDraw,
        size: (u32, u32),
    ) -> Option<ImagePixels> {
        let _ = (node, image, size);
        None
    }

    /// The frame that the `video` element `node` shows now, for a script
    /// that reads it (a texture upload of WebGL, `drawImage`; ADR 0181).
    /// `None` for a video without a frame. The default has no videos.
    fn video_pixels(&mut self, node: NodeId) -> Option<VideoPixels> {
        let _ = node;
        None
    }

    /// The pixels of an image file (PNG, JPEG, GIF, WebP, BMP, ICO or AVIF; the orientation
    /// of its Exif data applied), for `createImageBitmap()` of a `Blob`; `None` if it does not
    /// decode. The default decodes nothing.
    fn decode_image(&mut self, data: &[u8]) -> Option<Arc<swb_canvas::Pixmap>> {
        let _ = data;
        None
    }

    /// A new link between a canvas element of this document and the
    /// `OffscreenCanvas` that `transferControlToOffscreen()` makes for it
    /// (`swb_canvas::PlaceholderFrames`). The engine's link tells the
    /// document about each frame, from the thread of the canvas, so that
    /// the element is painted again, and counts the frames that wait in a
    /// budget of the document. The default tells nobody.
    fn placeholder_frames(&mut self) -> Arc<swb_canvas::PlaceholderFrames> {
        swb_canvas::PlaceholderFrames::new(Arc::new(|| {}), Arc::default())
    }

    /// The canvas of the `<canvas>` element `node` for its 2D context, made
    /// with a bitmap of `size` (the element's `width` and `height`) and
    /// opaque for `{alpha: false}` (ADR 0051 section 6). The engine keeps it
    /// to paint the element. The default has no canvases: `getContext('2d')`
    /// returns `null`.
    fn new_canvas(
        &mut self,
        node: NodeId,
        size: (u32, u32),
        opaque: bool,
    ) -> Option<Rc<std::cell::RefCell<swb_canvas::Canvas>>> {
        let _ = (node, size, opaque);
        None
    }

    /// No script can reach the `<canvas>` element `node` any more, which is
    /// outside the document: its bitmap goes.
    fn forget_canvas(&mut self, node: NodeId) {
        let _ = node;
    }

    /// The budgets that the canvases of this document share (memory and the
    /// work of a task): a pattern charges the pixels that it holds to them.
    /// `None` in the default, which has no canvases.
    fn canvas_budget(&mut self) -> Option<swb_canvas::DocumentCanvasState> {
        None
    }

    /// The commands of SVG path data for `new Path2D(data)`: the segments up
    /// to the first error, at most [`swb_canvas::MAX_PATH_COMMANDS`]. The
    /// default has none.
    fn svg_path(&mut self, data: &str) -> Vec<swb_canvas::PathCommand> {
        let _ = data;
        Vec::new()
    }

    /// The filter of `ctx.filter = value` for the canvas element `element`:
    /// the string as a CSS `filter` list, its `currentcolor` computed
    /// against the element's style and its `em` against `font_size`, the
    /// size in px of the context's `font`. `None` if the string is no
    /// filter list. The default has none.
    fn canvas_filter(
        &mut self,
        value: &str,
        element: Option<NodeId>,
        font_size: f32,
    ) -> Option<swb_canvas::FilterState> {
        let _ = (value, element, font_size);
        None
    }

    /// The pixels as a JPEG (`image/jpeg`; transparent pixels are black;
    /// `quality` from 0 to 1) or a lossless WebP (`image/webp`), `None` for
    /// another type or if the encoder fails. The default has no encoders.
    fn encode_image(
        &mut self,
        pixels: &swb_canvas::Pixmap,
        mime: &str,
        quality: Option<f64>,
    ) -> Option<Vec<u8>> {
        let _ = (pixels, mime, quality);
        None
    }

    /// The PNG of a transparent image of `size`, for `toDataURL()` of a
    /// canvas without a context; its work is charged to the document's
    /// canvas budget. `None` past the budget or the size limits (and in the
    /// default, which has no canvases).
    fn blank_canvas_png(&mut self, size: (u32, u32)) -> Option<Vec<u8>> {
        let _ = size;
        None
    }

    /// The straight (not premultiplied) RGBA pixels of an encoded image with
    /// their width and height, rows top first, for `createImageBitmap(blob,
    /// {premultiplyAlpha: "none"})`; `None` if this host or the image's
    /// format has no such decode (the caller then takes
    /// [`EngineHost::decode_image`]).
    fn decode_image_straight(&mut self, data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        let _ = data;
        None
    }

    /// A task of the script runtime starts in this document: the work
    /// budget of its canvases is full again (ADR 0051 section 7). The
    /// default does nothing.
    fn begin_task(&mut self) {}

    /// A task of the script runtime ended: true if the focused element is
    /// no longer a focusable area that the page shows, after a layout that
    /// the task read (the HTML "focus fixup rule", measured in Chromium 148:
    /// it runs as a task of its own after such a layout). The runtime then
    /// removes the focus with its events. The default says no.
    fn focus_fixup_due(&mut self) -> bool {
        false
    }

    /// The test of the focus fixup task: true if the focused element is no
    /// longer a focusable area that the page shows, by the layout of now (a
    /// layout flush first). The default says no.
    fn focus_lost_now(&mut self) -> bool {
        false
    }

    /// Runs `f` with the page's font context and this document's web faces
    /// (ADR 0051 section 13): the text of a canvas is shaped with them, and
    /// the faces that it needs start to load afterwards. False (and `f`
    /// does not run) if no font context is lent. The default has no fonts.
    fn with_canvas_fonts(&mut self, f: &mut dyn FnMut(&mut swb_text::FontContext)) -> bool {
        let _ = f;
        false
    }

    /// The facts of the face `id` of `document.fonts` (CSS Font Loading
    /// §4), `None` if it is gone. The default has none.
    fn font_face_info(&mut self, id: u32) -> Option<FontFaceInfo> {
        let _ = id;
        None
    }

    /// Makes the face of `new FontFace()`; `data` are the bytes of a face
    /// that has a buffer as its source: it is loaded after the call. The
    /// default has no fonts.
    fn script_font_face(
        &mut self,
        face: &swb_style::FontFace,
        data: Option<&[u8]>,
    ) -> Result<ScriptFontFace, FontFaceError> {
        let _ = (face, data);
        Err(FontFaceError::TooMany)
    }

    /// A script changed the descriptors of the face `id` that it made.
    fn update_script_font_face(&mut self, id: u32, face: &swb_style::FontFace) {
        let _ = (id, face);
    }

    /// Adds the face `id` of a script to the faces that text can use
    /// (`document.fonts.add()`), after the others, or takes it out.
    fn attach_script_font_face(&mut self, id: u32, attach: bool) {
        let _ = (id, attach);
    }

    /// The number of the faces of `document.fonts` that are `@font-face`
    /// rules. The default has none.
    fn font_face_count(&mut self) -> usize {
        0
    }

    /// The numbers ([`FontFaceInfo::id`]) of the faces of the rules, in rule
    /// order. The default has none.
    fn font_face_ids(&mut self) -> Vec<u32> {
        Vec::new()
    }

    /// The faces that `document.fonts.load()` or `check()` find for `font`
    /// and `text` (the numbers of [`FontFaceInfo::id`]).
    fn font_faces_for(&mut self, font: &swb_canvas::FontSpec, text: &str) -> Vec<u32> {
        let _ = (font, text);
        Vec::new()
    }

    /// Starts the load of the faces among `ids` that are unloaded (CSS Font
    /// Loading §4.1.3, "load"); their state is `loading` after the call (or
    /// `loaded` or `error` if the source was local or unusable).
    fn font_faces_load(&mut self, ids: &[u32]) {
        let _ = ids;
    }

    /// The state of each face of `ids` (`None` for a face that is no longer
    /// in the document).
    fn font_face_statuses(&mut self, ids: &[u32]) -> Vec<Option<FontFaceStatus>> {
        ids.iter().map(|_| None).collect()
    }

    /// True while `document.fonts.status` is `loading`: a face loads, or its
    /// completion has not been delivered to the script yet.
    fn font_set_loading(&mut self) -> bool {
        false
    }

    /// The state of the `video` or `audio` element `node` (M14 feature 6a).
    /// The engine processes the DOM changes first, so an assignment to
    /// `src` shows at once. The default is an element that never loads.
    fn media_state(&mut self, node: NodeId) -> MediaInfo {
        let _ = node;
        MediaInfo::default()
    }

    /// Runs a command of a script on the media element `node`; the events
    /// that it causes come through [`crate::ScriptRuntime::media_events`].
    fn media_command(&mut self, node: NodeId, command: MediaCommand) {
        let _ = (node, command);
    }

    /// `play()` of the media element `node` (feature 6b): the engine runs
    /// the `play()` steps of HTML (the autoplay policy, the internal play
    /// steps) and says whether the call made a promise. The default has no
    /// media: nothing is supported.
    fn media_play(&mut self, node: NodeId) -> PlayStart {
        let _ = node;
        PlayStart::NotSupported
    }

    /// A media task is about to run: false if its element was loaded again
    /// since the engine queued it (HTML "media element load algorithm" drops
    /// the queued tasks; one that was handed over in a batch is dropped
    /// here). For a task that settles promises, the engine notes that the
    /// settling is delivered.
    fn media_task_begin(&mut self, owner: NodeId, epoch: u32, task: MediaTask) -> bool {
        let _ = (owner, epoch, task);
        true
    }

    /// `canPlayType(mime_type)`: `""`, `"maybe"` or `"probably"` (the
    /// default: nothing plays).
    fn can_play_type(&mut self, mime_type: &str) -> &'static str {
        let _ = mime_type;
        ""
    }

    /// `currentTime` of the media element `node`, without the rest of
    /// [`EngineHost::media_state`] (ADR 0048 section 4: the cheap reads).
    fn media_current_time(&mut self, node: NodeId) -> f64 {
        self.media_state(node).current_time
    }

    /// `paused` of the media element `node` (a cheap read).
    fn media_paused(&mut self, node: NodeId) -> bool {
        self.media_state(node).paused
    }

    /// `buffered` of the media element `node` (a cheap read).
    fn media_buffered(&mut self, node: NodeId) -> Vec<(f64, f64)> {
        self.media_state(node).buffered
    }

    /// The position and the `seeking` state of the media element `node`,
    /// for the active cues of its text tracks (M15 step 4b; a cheap read).
    fn media_cue_clock(&mut self, node: NodeId) -> CueClock {
        let _ = node;
        CueClock::default()
    }

    /// Tells the engine what the text tracks of the media element `node`
    /// need of its clock (M15 step 4b): `watching` is true while a track
    /// of the element is `hidden` or `showing` (a load or a seek then
    /// queues a [`MediaTask::Cues`]), and `boundary`, in whole
    /// microseconds, is the media time that the playback position must
    /// pass for the next change of the active cues; the engine queues a
    /// [`MediaTask::Cues`] when it does and makes the time one of the
    /// element's media due times. Replaces the earlier values.
    fn media_set_cues(&mut self, node: NodeId, watching: bool, boundary: Option<i64>) {
        let _ = (node, watching, boundary);
    }

    /// Queues a [`MediaTask::Cues`] with [`CueCause::Fire`] for `node`: it
    /// comes after the events that the engine queued already.
    fn media_queue_cue_events(&mut self, node: NodeId) {
        let _ = node;
    }

    // ----- Media Source Extensions (ADR 0048) -----

    /// `MediaSource.isTypeSupported(type)` (the default: nothing is).
    fn media_source_type_supported(&mut self, type_: &str) -> bool {
        let _ = type_;
        false
    }

    /// `new MediaSource()`: the id of its record. The default has no
    /// engine: every source stays closed.
    fn media_source_new(&mut self) -> MseId {
        0
    }

    /// What the `MediaSource` `id` reports.
    fn media_source_info(&mut self, id: MseId) -> SourceInfo {
        let _ = id;
        SourceInfo {
            state: SourceState::Closed,
            duration: f64::NAN,
            buffers: Vec::new(),
            active: Vec::new(),
        }
    }

    /// Runs a command of a script on the `MediaSource` `id`: the id of a new
    /// `SourceBuffer` for `addSourceBuffer`.
    fn media_source_command(
        &mut self,
        id: MseId,
        command: SourceCommand,
    ) -> Result<Option<MseId>, MseError> {
        let _ = (id, command);
        Err(MseError::InvalidState(
            "The MediaSource's readyState is not 'open'.".to_owned(),
        ))
    }

    /// `URL.createObjectURL(mediaSource)` made `url` for the source `id`.
    fn media_source_url(&mut self, id: MseId, url: &str) {
        let _ = (id, url);
    }

    /// `URL.revokeObjectURL(url)` of a `MediaSource`'s URL.
    fn media_source_url_revoked(&mut self, url: &str) {
        let _ = url;
    }

    /// The `MediaSource` or `SourceBuffer` objects `ids` were collected: the
    /// engine may drop their records.
    fn mse_released(&mut self, ids: &[MseId]) {
        let _ = ids;
    }

    /// What the `SourceBuffer` `id` reports.
    fn source_buffer_info(&mut self, id: MseId) -> SourceBufferInfo {
        let _ = id;
        SourceBufferInfo {
            removed: true,
            updating: false,
            sequence: false,
            timestamp_offset: 0.0,
            window_start: 0.0,
            window_end: f64::INFINITY,
            quota: usize::MAX,
        }
    }

    /// `buffered` of the `SourceBuffer` `id`, in seconds.
    fn source_buffer_buffered(&mut self, id: MseId) -> Result<Vec<(f64, f64)>, MseError> {
        let _ = id;
        Err(MseError::InvalidState(
            "This SourceBuffer has been removed from the parent media source.".to_owned(),
        ))
    }

    /// Runs a command of a script on the `SourceBuffer` `id`.
    fn source_buffer_command(
        &mut self,
        id: MseId,
        command: SourceBufferCommand,
    ) -> Result<(), MseError> {
        let _ = (id, command);
        Err(MseError::InvalidState(
            "This SourceBuffer has been removed from the parent media source.".to_owned(),
        ))
    }

    /// The entry list of `form` as a submission by `submitter` would send
    /// it (HTML "constructing the entry list" without the `formdata`
    /// event), for `new FormData(form)` (feature 10b).
    fn form_entries(
        &mut self,
        form: NodeId,
        submitter: Option<NodeId>,
        coordinate: (i32, i32),
    ) -> Vec<FormDataEntry> {
        let _ = (form, submitter, coordinate);
        Vec::new()
    }

    /// The reset algorithm of `form`: its controls return to their default
    /// values.
    fn reset_form(&mut self, form: NodeId) {
        let _ = form;
    }

    /// The checked radio button of the group of `radio`, if any.
    fn checked_radio_in_group(&mut self, radio: NodeId) -> Option<NodeId> {
        let _ = radio;
        None
    }

    /// The computed style of `element`, or of its pseudo-element `pseudo`
    /// (also one without a box), for `getComputedStyle` (CSSOM §9); `None`
    /// if the element is not in the document. The default has none.
    fn computed_style(
        &mut self,
        element: NodeId,
        pseudo: Option<PseudoElement>,
    ) -> Option<Arc<ComputedStyle>> {
        let _ = (element, pseudo);
        None
    }

    /// The resolved value of `property` of `element` (or of its
    /// pseudo-element), serialized as Chromium serializes it
    /// (`swb_style::cssom::resolved`); empty if the element has no style.
    /// A value that layout resolves flushes the layout (ADR 0028 section
    /// 9). The default is empty.
    fn resolved_value(
        &mut self,
        element: NodeId,
        pseudo: Option<PseudoElement>,
        property: &str,
    ) -> String {
        let _ = (element, pseudo, property);
        String::new()
    }

    // ----- Animations (ADR 0044 section 7) -----

    /// The relevant animations of the document (`element` `None`) or of
    /// `element` (with `subtree`, also of its descendants and
    /// pseudo-elements), in composite order (`getAnimations()`). The styles
    /// are brought up to date first. The default has none.
    fn animations(&mut self, element: Option<NodeId>, subtree: bool) -> Vec<u64> {
        let _ = (element, subtree);
        Vec::new()
    }

    /// Brings the styles up to date if `id` is a CSS animation or transition: its state follows
    /// them.
    fn update_css_animation(&mut self, id: u64) {
        let _ = id;
    }

    /// The state of the animation `id`; `None` once it is gone.
    fn animation(&mut self, id: u64) -> Option<AnimationInfo> {
        let _ = id;
        None
    }

    /// Makes an idle animation for a script with `effect`; `timeline` is
    /// false for one without a timeline. `None` if the page has no room for
    /// more animations.
    fn create_animation(
        &mut self,
        effect: Option<swb_style::animation::ScriptEffect>,
        timeline: bool,
    ) -> Option<u64> {
        let _ = (effect, timeline);
        None
    }

    /// Changes the animation `id`. The error is for the script; nothing
    /// changed then.
    fn animation_command(
        &mut self,
        id: u64,
        command: AnimationCommand,
    ) -> Result<(), swb_style::animation::AnimationError> {
        let _ = (id, command);
        Ok(())
    }

    /// The state of each animation of `ids` (`None` for one that is gone),
    /// for the `ready` and `finished` promises.
    fn animation_states(&mut self, ids: &[u64]) -> Vec<Option<AnimationState>> {
        vec![None; ids.len()]
    }

    /// The keyframes of a script with their values parsed as in a style
    /// sheet of the document.
    fn parse_keyframes(
        &mut self,
        keyframes: &[swb_style::animation::ScriptKeyframe],
    ) -> swb_style::animation::ParsedKeyframes {
        let _ = keyframes;
        swb_style::animation::ParsedKeyframes::default()
    }

    /// The effect of the CSS animation or transition `id`, for a script that
    /// changes it.
    fn css_effect(&mut self, id: u64) -> Option<CssEffect> {
        let _ = id;
        None
    }

    /// The computed values that `commitStyles()` of the animation `id`
    /// writes: (CSS property, text); `None` if the target is not rendered.
    fn committed_styles(&mut self, id: u64) -> Option<Vec<(String, String)>> {
        let _ = id;
        None
    }

    /// The animations of scripts that need no time and change no output
    /// since the last call: the bindings let go of their objects.
    fn rested_animations(&mut self) -> Vec<u64> {
        Vec::new()
    }

    /// True if a search for animations that nothing can observe is due
    /// ([`EngineHost::unobserved_candidates`]).
    fn animation_search_due(&self) -> bool {
        false
    }

    /// The animations of scripts with a target outside the document that
    /// change no more by themselves, with their targets: the bindings free
    /// those that no script can reach.
    fn unobserved_candidates(&mut self) -> Vec<(u64, NodeId)> {
        Vec::new()
    }

    /// The live animations of scripts that have a target, with their targets.
    fn animation_targets(&mut self) -> Vec<(u64, NodeId)> {
        Vec::new()
    }

    /// Adds the nodes that the engine names and needs again although they can be outside the
    /// document: an image that loads, a media element that plays.
    fn nodes_in_use(&mut self, nodes: &mut HashSet<NodeId>) {
        let _ = nodes;
    }

    /// Adds pairs of nodes: as long as the first one stays, the engine needs the second one
    /// (an editing host and what an undo in it puts back).
    fn node_links(&mut self, links: &mut Vec<(NodeId, NodeId)>) {
        let _ = links;
    }

    /// Frees the nodes of `trees`, which nothing reaches
    /// ([`swb_dom::Document::free_trees`]), with everything that the engine keeps for them.
    fn free_nodes(&mut self, trees: &[swb_dom::DetachedTree]) {
        self.dom_mut().free_trees(trees);
    }

    /// The search is over: the next one waits for new animations.
    fn animations_searched(&mut self) {}

    /// The subtree of `root` goes to another document: the effects of
    /// scripts lose their targets in it.
    fn forget_animation_targets(&mut self, root: NodeId) {
        let _ = root;
    }

    /// The document timeline: its current time in ms from its zero, and
    /// the page time of its zero (the times of the animations are on it);
    /// `None` without one.
    fn animation_timeline(&mut self) -> Option<(f64, f64)> {
        None
    }

    /// The keyframes of the animation `id` (`getKeyframes()`).
    fn animation_keyframes(&mut self, id: u64) -> Vec<KeyframeInfo> {
        let _ = id;
        Vec::new()
    }

    /// The ids of the animations that went since the last call: the
    /// bindings drop their wrappers. With each, the end time of a CSS
    /// transition that went after its end (a held wrapper reads it as
    /// `finished` there). The first call starts the bookkeeping (the
    /// engine keeps no ids before: no wrapper exists).
    fn released_animations(&mut self) -> Vec<(u64, Option<f64>)> {
        Vec::new()
    }

    // ----- Style sheets (CSSOM) -----
    //
    // Each of these processes the DOM changes first, so that a `style`
    // element that a script just inserted has its sheet.

    /// The number of the document's style sheets (`document.styleSheets`):
    /// the sheets of the `style` and `link` elements of the document that
    /// have one (a `link` has one once its load ended), in tree order.
    fn style_sheet_count(&mut self) -> usize {
        0
    }

    /// The style sheet at `index` of the list of
    /// [`EngineHost::style_sheet_count`].
    fn style_sheet(&mut self, index: usize) -> Option<SheetRef> {
        let _ = index;
        None
    }

    /// The number of style sheets of the shadow root `root`
    /// (`ShadowRoot.styleSheets`): the sheets of its `style` and `link`
    /// elements, in tree order (ADR 0036 section 5; not applied until
    /// sub-feature 5c).
    fn shadow_style_sheet_count(&mut self, root: NodeId) -> usize {
        let _ = root;
        0
    }

    /// The style sheet at `index` of the list of
    /// [`EngineHost::shadow_style_sheet_count`].
    fn shadow_style_sheet(&mut self, root: NodeId, index: usize) -> Option<SheetRef> {
        let _ = (root, index);
        None
    }

    /// The style sheet of the `style` or `link` element `owner` (`sheet`):
    /// `None` if it has none (not in the document, a `link` that loads, a
    /// `style` of another type).
    fn style_sheet_of(&mut self, owner: NodeId) -> Option<SheetRef> {
        let _ = owner;
        None
    }

    /// Processes the DOM changes, so that a sheet whose `style` element a
    /// script just removed or rewrote has lost its owner (`ownerNode`).
    fn settle_style_sheets(&mut self) {}

    /// A script changed `sheet` (its rules, a rule, its media or its disabled
    /// flag, or a sheet that it imports): a sheet of an element, or a
    /// constructed one. The rules of the scopes that it applies to are
    /// collected again at the next style flush.
    fn style_sheet_changed(&mut self, _sheet: &SheetRef) {}

    /// A script changed the adopted style sheets of `scope`: the document or a
    /// shadow root ([`EngineHost::adopted_sheets`]).
    fn adopted_sheets_changed(&mut self, _scope: NodeId) {}

    /// A script inserted an `@import` rule into `sheet`: a sheet of the document, one that
    /// it imports, or one that belongs to no document (any more).
    fn import_rule_inserted(&mut self, _sheet: &SheetRef) {}

    /// The style memory of the document (ADR 0028 section 16), which the
    /// sheets of `new CSSStyleSheet()` share with the sheets of the page;
    /// `None` for a host without one (the bindings then use their own).
    fn style_memory(&mut self) -> Option<StyleMemory> {
        None
    }

    /// The list of adopted style sheets that the engine applies for `scope`
    /// (`adoptedStyleSheets` of the document, `NodeId::DOCUMENT`, or of a
    /// shadow root whose node document it is; ADR 0036 section 6), in the
    /// order of the array; the bindings change it with each change of the
    /// array and then call [`EngineHost::adopted_sheets_changed`]. `None` for
    /// another scope or a host that applies no style (the default).
    fn adopted_sheets(&mut self, scope: NodeId) -> Option<&mut Vec<SheetRef>> {
        let _ = scope;
        None
    }

    // ----- Geometry and scrolling (CSSOM View) -----
    //
    // Each of these that needs layout flushes it first (a forced run in a
    // script task); the bindings check the task deadline afterwards.

    /// The client rectangles of `element` (`getClientRects`) in viewport
    /// coordinates: one per box fragment, transformed; empty if it has no
    /// box.
    fn client_rects(&mut self, element: NodeId) -> Vec<DomRect> {
        let _ = element;
        Vec::new()
    }

    /// The whole box of `element` in viewport coordinates, with its
    /// transforms, if it continues in several columns; `None` for other
    /// elements. Flushes style and layout.
    fn column_box_rect(&mut self, element: NodeId) -> Option<DomRect> {
        let _ = element;
        None
    }

    /// `offsetParent` and the `offset*` values of `element`.
    fn offset_metrics(&mut self, element: NodeId) -> OffsetMetrics {
        let _ = element;
        OffsetMetrics::default()
    }

    /// `clientLeft`, `clientTop`, `clientWidth` and `clientHeight` of
    /// `element`.
    fn client_metrics(&mut self, element: NodeId) -> [i32; 4] {
        let _ = element;
        [0; 4]
    }

    /// The `scroll*` values of `element`.
    fn scroll_metrics(&mut self, element: NodeId) -> ScrollMetrics {
        let _ = element;
        ScrollMetrics::default()
    }

    /// Scrolls `element` (`scrollTop = ...`, `element.scrollTo` and
    /// `scrollBy`): a scroll container, or the viewport for the element
    /// that scrolls it; other elements do not scroll. The values are
    /// finite.
    fn scroll_element(&mut self, element: NodeId, request: ScrollRequest) {
        let _ = (element, request);
    }

    /// `scrollX` and `scrollY`: [`EngineHost::scroll_offset`] after the
    /// scroll of a `focus()` that waits (see
    /// [`EngineHost::request_scroll_into_view`]).
    fn scroll_position(&mut self) -> (f64, f64) {
        self.scroll_offset()
    }

    /// Scrolls the viewport (`window.scrollTo` and `scrollBy`). The values
    /// are finite.
    fn scroll_viewport(&mut self, request: ScrollRequest) {
        let _ = request;
    }

    /// `element.scrollIntoView` with the alignments on the block and the
    /// inline axis, and the `behavior`.
    fn scroll_into_view(
        &mut self,
        element: NodeId,
        block: ScrollAlign,
        inline: ScrollAlign,
        motion: ScrollMotion,
    ) {
        let _ = (element, block, inline, motion);
    }

    /// `document.scrollingElement`.
    fn scrolling_element(&mut self) -> Option<NodeId> {
        None
    }

    /// What `checkVisibility()` asks about `element`, after a layout flush;
    /// nothing is true for an element that is not in the document.
    fn visibility(&mut self, element: NodeId) -> ElementVisibility {
        let _ = element;
        ElementVisibility::default()
    }

    /// The caret position nearest to the point (`x`, `y`) of the viewport,
    /// after a layout flush; `None` without layout or text.
    fn caret_at(&mut self, x: f64, y: f64) -> Option<CaretHit> {
        let _ = (x, y);
        None
    }

    /// The rectangle of the caret at the UTF-16 `offset` of the value of the
    /// text control `control`, in viewport coordinates, after a flush.
    fn control_caret_rect(&mut self, control: NodeId, offset: u32) -> Option<DomRect> {
        let _ = (control, offset);
        None
    }

    /// The place of the first border box of `element` in the viewport (the
    /// `x` and `y` of an image): its layout position with the scroll offsets
    /// and sticky offsets, without transforms, in whole px; `None` without a
    /// box.
    fn layout_origin(&mut self, element: NodeId) -> Option<(i32, i32)> {
        let _ = element;
        None
    }

    /// The viewport (`innerWidth`, `devicePixelRatio`).
    fn viewport(&self) -> Viewport {
        Viewport {
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            zoom: 1.0,
        }
    }

    /// The elements at the point (`x`, `y`) of the viewport, topmost first
    /// (`elementsFromPoint`; with `all` false at most the first,
    /// `elementFromPoint`). Empty outside the viewport.
    fn elements_from_point(&mut self, x: f64, y: f64, all: bool) -> Vec<NodeId> {
        let _ = (x, y, all);
        Vec::new()
    }

    /// The size of the content box of the first box of `element` in CSS px
    /// (`img.width` of a rendered image); `None` if it has no box.
    fn content_size(&mut self, element: NodeId) -> Option<(f64, f64)> {
        let _ = element;
        None
    }

    /// The layout box of `element` for the observers; `None` if it has no
    /// box (not rendered, detached, `display: none`) or there is no layout.
    /// Flushes style and layout.
    fn observed_box(&mut self, element: NodeId) -> Option<ObservedBox> {
        let _ = element;
        None
    }

    /// The points that a mouse event dispatched at `target` is relative to;
    /// `None` if the target has no box.
    fn event_origins(&mut self, target: NodeId) -> Option<EventOrigins> {
        let _ = target;
        None
    }

    // ----- Rendered text and media -----

    /// The rendered text of `element` (`innerText`, HTML "rendered text
    /// collection steps"), after a style flush; `None` if the element is
    /// not being rendered (the caller takes its text content).
    fn inner_text(&mut self, element: NodeId) -> Option<String> {
        let _ = element;
        None
    }

    /// `Selection.toString` (ADR 0039 section 3): the text that copy gives
    /// for the document's selection (the rendered text of its range, as
    /// `innerText`; the selected text of the text control that owns it),
    /// after a style flush. A host without rendering gives the data of the
    /// text nodes of the range.
    fn selection_text(&mut self) -> String {
        let dom = self.dom();
        dom.selection()
            .map(|s| dom.range_text(s.range))
            .unwrap_or_default()
    }

    /// What an edit would change now: the text control or the editing host
    /// that has the selection (ADR 0073). `None`: nothing there is editable.
    fn edit_target(&mut self) -> Option<EditTarget> {
        None
    }

    /// The ranges of the document that an edit of `kind` would change
    /// (`InputEvent.getTargetRanges`); none in a text control and in plain
    /// text.
    fn edit_ranges(&mut self, kind: EditKind) -> Vec<swb_dom::LiveRange> {
        let _ = kind;
        Vec::new()
    }

    /// Makes an edit at the selection, and sets the selection after it. The
    /// caller invokes the reactions of custom elements and fires `input`.
    fn run_edit(&mut self, kind: EditKind, value: &str) -> EditOutcome {
        let _ = (kind, value);
        EditOutcome::default()
    }

    /// `document.queryCommandEnabled` for a command that edits.
    fn edit_enabled(&mut self, kind: EditKind) -> bool {
        let _ = kind;
        false
    }

    /// `document.queryCommandState` and `queryCommandValue`.
    fn edit_state(&mut self, kind: EditKind) -> EditState {
        let _ = kind;
        EditState::default()
    }

    /// `styleWithCSS` and `defaultParagraphSeparator`.
    fn edit_settings(&self) -> EditSettings {
        EditSettings {
            css: false,
            separator: "div",
        }
    }

    /// Changes [`EngineHost::edit_settings`].
    fn set_edit_settings(&mut self, settings: EditSettings) {
        let _ = settings;
    }

    /// Selects everything: the text of the focused control, the content of
    /// the editing host that has the selection, or the page.
    fn select_everything(&mut self) {}

    /// Removes the selection (`unselect`); in a text control the caret goes
    /// to the start of the value.
    fn unselect_everything(&mut self) {}

    /// Moves the selection by one step, or with `extend` its focus
    /// (`Selection.modify`, ADR 0073 section 10).
    fn move_selection(&mut self, extend: bool, forward: bool, step: SelectionStep) {
        let _ = (extend, forward, step);
    }

    /// Puts `text` on the clipboard, for `execCommand("copy")` and
    /// `("cut")`. The window writes it to the system clipboard.
    fn write_clipboard(&mut self, text: String, html: Option<String>) {
        let _ = (text, html);
    }

    /// Selects the text that the last step of the composition inserted.
    fn select_composition(&mut self) {}

    /// Notes that the last edit was a step of the composition (`running`), or
    /// that the composition starts or ends.
    fn note_composition(&mut self, running: bool) {
        let _ = running;
    }

    /// The editing host `node` got the focus: the caret goes to its start,
    /// unless the selection is in it.
    fn enter_editing_host(&mut self, node: NodeId) {
        let _ = node;
    }

    /// `range` with its boundary points moved to the caret positions that
    /// show them (`swb_dom::Document::visual_range`), for
    /// `Selection.containsNode` (ADR 0039 section 3), after a layout flush.
    /// A host without rendering takes every element as inline and every
    /// text node with data as rendered.
    fn visual_range(&mut self, range: swb_dom::LiveRange) -> swb_dom::LiveRange {
        let dom = self.dom();
        dom.visual_range(range, &|node| swb_dom::Flow::of_dom(dom, node))
    }

    /// `Range.getClientRects` (CSSOM View §6.2; ADR 0039 section 2): the
    /// border boxes of the elements that `range` contains and whose parent it
    /// does not, then the rectangles of the selected parts of its text nodes,
    /// in tree order and viewport coordinates
    /// (`swb_dom::Document::range_pieces`), after a layout flush. A host
    /// without rendering gives none.
    fn range_rects(&mut self, range: swb_dom::LiveRange) -> Vec<DomRect> {
        let _ = range;
        Vec::new()
    }

    /// The SMIL timeline of the `svg` element `svg` (ADR 0049): runs
    /// `command` and returns the current time in seconds and whether the
    /// timeline is paused. A host without animations has a timeline that
    /// stays at 0.
    fn svg_timeline(&mut self, svg: NodeId, command: SvgTimelineCommand) -> (f32, bool) {
        let _ = (svg, command);
        (0.0, false)
    }

    /// `getBBox` and `getTotalLength` of an SVG element: its fill bounding
    /// box in its user space and the length of its path (0 for other
    /// elements), after a layout flush; `None` if layout drew nothing for
    /// it.
    fn svg_geometry(&mut self, element: NodeId) -> Option<(DomRect, f64)> {
        let _ = element;
        None
    }

    /// The number of characters of an SVG text element, after a layout flush; 0 if
    /// layout drew nothing for it.
    fn svg_text_count(&mut self, element: NodeId) -> usize {
        let _ = element;
        0
    }

    /// The length of the text of an SVG text element, or of the characters `part` (the
    /// first one and how many), after a layout flush.
    fn svg_text_length(&mut self, element: NodeId, part: Option<(usize, usize)>) -> f32 {
        let _ = (element, part);
        0.0
    }

    /// The character `index` of an SVG text element, after a layout flush.
    fn svg_char(&mut self, element: NodeId, index: usize) -> Option<SvgChar> {
        let _ = (element, index);
        None
    }

    /// The character of an SVG text element at a point of its user space, after a
    /// layout flush.
    fn svg_char_at(&mut self, element: NodeId, point: (f32, f32)) -> Option<usize> {
        let _ = (element, point);
        None
    }

    /// The media environment of the document (`matchMedia`; no flush).
    fn media_environment(&self) -> swb_css::MediaEnvironment {
        swb_css::MediaEnvironment::default()
    }

    // ----- Location and the session history -----

    /// The number of entries in the session history (`history.length`).
    fn history_length(&self) -> usize {
        1
    }

    /// The state of the current history entry (`history.state`), or `None`
    /// for the state `null`.
    fn history_state(&self) -> Option<Rc<crate::Serialized>> {
        None
    }

    /// True if `history.scrollRestoration` is `"manual"`.
    fn scroll_restoration_manual(&self) -> bool {
        false
    }

    /// Sets `history.scrollRestoration`.
    fn set_scroll_restoration(&mut self, manual: bool) {
        let _ = manual;
    }

    /// `pushState()` (`replace` false) or `replaceState()`: the document's
    /// URL becomes `url` (absolute, serialized; `None` keeps it) and the
    /// current entry's state `state`, at once; the page adds or replaces
    /// the history entry when the task ends. No load, no `hashchange`.
    fn push_state(&mut self, state: Rc<crate::Serialized>, url: Option<&str>, replace: bool) {
        let _ = (state, url, replace);
    }

    /// Asks the page to navigate to `url` (absolute, serialized) when the
    /// task ends: `location.href = url`, `assign` (`replace` false) and
    /// `replace`. The last request of a task wins. A URL that differs from
    /// the document's only in the fragment (and has one) is a navigation
    /// to a fragment: the document's URL and the history length change at
    /// once, the page adds the entry and scrolls when the task ends, and
    /// the call returns true; the caller fires `popstate` and
    /// `hashchange`. `caller` is the frame of the document whose script asked: it is the
    /// source of the new document's referrer.
    fn request_navigation(&mut self, url: &str, replace: bool, caller: u32) -> bool {
        let _ = (url, replace, caller);
        false
    }

    /// Asks the page to reload the document when the task ends.
    fn request_reload(&mut self) {}

    /// Asks the page to traverse the session history by `delta` entries
    /// when the task ends (`history.go(delta)`; 0 reloads).
    fn request_traversal(&mut self, delta: i32) {
        let _ = delta;
    }

    /// The box as `Any`, so that the engine gets its own type back.
    fn into_any(self: Box<Self>) -> Box<dyn Any>;

    /// The `iframe` elements that the changes processed so far inserted and
    /// that the bindings have not met through a node insertion (the parser's):
    /// the runtime makes their frames. The list goes.
    fn take_inserted_frames(&mut self) -> Vec<NodeId> {
        Vec::new()
    }

    /// The `link` elements with `rel=modulepreload` that the parser's last
    /// steps inserted (scripting on): the runtime starts their fetches. The
    /// list goes. Links that scripts insert go through the node insertion
    /// bindings, not through this list.
    fn take_parser_links(&mut self) -> Vec<NodeId> {
        Vec::new()
    }

    /// The document's frame was destroyed or got another document (ADR 0031
    /// section 5): its requests and its parser end, its derived data goes,
    /// and from now on it starts nothing. The nodes stay readable.
    fn retire(&mut self) {}
}

/// A frame that [`FrameHost::connect`] made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewFrame {
    /// The number of the frame.
    pub frame: u32,
    /// True if the frame keeps its initial `about:blank` document: its
    /// container's `load` fires inside the insertion (measured).
    pub loaded_at_once: bool,
}

/// A frame that [`FrameHost::disconnect`] destroyed.
pub struct RetiredFrame {
    /// The number of the frame.
    pub frame: u32,
    /// The document's key in the runtime, if it has a realm.
    pub key: Option<crate::runtime::DocumentKey>,
    /// The document if it has a realm and the registry held it; the runtime
    /// keeps it while the realm lives. `None` for a lent document.
    pub doc: Option<Box<dyn EngineHost>>,
}

/// The documents that the runtime holds, for [`FrameHost::update_viewports`].
pub trait LentDocuments {
    /// The document `key` if the runtime holds it.
    fn lent_host(&mut self, key: crate::runtime::DocumentKey) -> Option<&mut dyn EngineHost>;
}

/// The bit of the number of a window of another page, above those of
/// [`FrameHost`]'s frames. (Bit 30 marks a `Location`, and bit 31 is not free in a
/// `WindowProxy` of `swb-js`.)
pub const WINDOW_BIT: u32 = 1 << 29;

/// What `window.open()` asks for ([`FrameHost::open_window`]).
#[derive(Clone, Copy, Debug)]
pub struct OpenWindow<'a> {
    /// The frame of the caller's document.
    pub source: u32,
    /// The URL, absolute and serialized.
    pub url: &'a str,
    /// The name; empty for `_blank`.
    pub name: &'a str,
    /// The new window has no `opener`.
    pub no_opener: bool,
    /// The page there does not learn who opened it.
    pub no_referrer: bool,
}

/// The frame tree of the page as natives see it (ADR 0031 section 5). The page
/// shares its registry with the runtime; a native borrows it for one call and
/// never across a call into script. A frame has a number below 2^29 (the
/// binding state uses the next bit, `window_proxy.rs`); the top level has 0. A
/// number of a destroyed frame finds nothing.
pub trait FrameHost {
    /// True if the frame exists.
    fn is_alive(&self, frame: u32) -> bool;

    /// The parent of the frame; `None` for the top level and a stale number.
    fn parent(&self, frame: u32) -> Option<u32>;

    /// The number of child frames.
    fn child_count(&self, frame: u32) -> u32;

    /// The child frame at `index`, in the tree order of the containers.
    fn child_at(&self, frame: u32, index: u32) -> Option<u32>;

    /// The first child frame with the name `name`.
    fn child_named(&self, frame: u32, name: &str) -> Option<u32>;

    /// The child frame of the `iframe` element `container` of the document of
    /// `parent`, which has the origin of the running runtime.
    fn child_of_container(&self, parent: u32, container: NodeId) -> Option<u32>;

    /// The child frames with their containers, if the frame's document has the
    /// origin of the running runtime.
    fn child_containers(&self, frame: u32) -> Vec<(u32, NodeId)>;

    /// The `iframe` element of the frame, if its parent's document has the
    /// origin of the running runtime: a `NodeId` means nothing elsewhere.
    fn container(&self, frame: u32) -> Option<NodeId>;

    /// The name of the frame (`window.name`).
    fn name(&self, frame: u32) -> String;

    /// Sets the name of the frame.
    fn set_name(&mut self, frame: u32, name: &str);

    /// True if the document of the frame can have a realm in this runtime: it
    /// has the origin of the runtime. Each origin has a runtime of its own.
    fn in_this_agent(&self, frame: u32) -> bool;

    /// True if the document of the frame may run scripts (its sandbox).
    fn scripts_allowed(&self, frame: u32) -> bool;

    /// True if the document of the frame is a secure context (Secure Contexts "is settings
    /// object a secure context"): the URL of the document and those of its ancestors are
    /// potentially trustworthy ([`swb_net::is_potentially_trustworthy`]; the document of
    /// `about:blank` and `about:srcdoc` has the creator's, so only the ancestors count).
    fn secure_context(&self, frame: u32) -> bool;

    /// The key of the frame's document in the running runtime, if it has a
    /// realm there. A document of another runtime has no key here.
    fn document_key(&self, frame: u32) -> Option<crate::runtime::DocumentKey>;

    /// Records the key of the frame's document.
    fn set_document_key(&mut self, frame: u32, key: Option<crate::runtime::DocumentKey>);

    /// True if the frame's document still loads subresources (its `load` event
    /// is to come).
    fn document_loading(&self, frame: u32) -> bool;

    /// Takes the frame's document out of the registry for the rest of the
    /// task, if `key` is its key in the running runtime; the page takes it
    /// back after the task.
    fn take_document(
        &mut self,
        frame: u32,
        key: crate::runtime::DocumentKey,
    ) -> Option<Box<dyn EngineHost>>;

    /// An `iframe` element of the document of `parent` (`parent_doc`) was
    /// connected (HTML "the iframe post-connection steps"): makes the frame
    /// with its initial `about:blank` document. Its attributes navigate it
    /// after the task. `None` past the limits of frames and depth.
    fn connect(
        &mut self,
        parent: u32,
        container: NodeId,
        parent_doc: &mut dyn EngineHost,
    ) -> Option<NewFrame>;

    /// The frame and its descendants, children first.
    fn subtree(&self, frame: u32) -> Vec<u32>;

    /// Destroys the frame and its descendants (HTML "destroy a child
    /// navigable"). The page acts on the rest after the task.
    fn disconnect(&mut self, frame: u32) -> Vec<RetiredFrame>;

    /// The frame's document and its frames have loaded, and its container's
    /// `load` event fires: the frame no longer delays its parent's.
    fn frame_loaded(&mut self, frame: u32);

    /// True if the document of frame `source` may navigate frame `target`.
    fn may_navigate(&self, source: u32, target: u32) -> bool;

    /// A script writes to the `location` of frame `target`: the navigation, which
    /// starts after the task, has the sandboxing flags of this moment.
    fn note_location_flags(&mut self, target: u32, docs: &mut dyn LentDocuments);

    /// The page navigates frame `target` to `url` when the task ends, for the
    /// document of frame `source`: a write to the `Location` of a frame of
    /// another origin, whose document no task can borrow. With `replace` the
    /// navigation replaces the entry of the session history. A later request
    /// for the same frame replaces an earlier one.
    fn navigate_frame(&mut self, target: u32, url: &str, source: u32, replace: bool);

    /// The frame that the browsing context name `name` (`_parent`, `_top` or a
    /// frame's name) means for frame `source`, if `source` may navigate it. `None`
    /// for a name without a frame (a new context in other browsers) and for a
    /// frame that the rules refuse.
    fn choose_frame(&self, source: u32, name: &str) -> Option<u32>;

    // Windows of other pages (ADR 0171). The number of one has [`WINDOW_BIT`]; the
    // members above answer for it as for a frame of another origin without frames.

    /// True if the page knows the windows of other pages: the front end has tabs.
    fn knows_windows(&self) -> bool;

    /// `window.open()` makes a new window when the task ends. The number of its frame,
    /// or `None` if the caller does not know it: no opener was asked for, the rules
    /// refuse the window, or the front end has no tabs.
    fn open_window(&mut self, window: &OpenWindow<'_>) -> Option<u32>;

    /// The window of another page with the name `name` that the document of frame
    /// `source` reaches.
    fn find_window(&self, source: u32, name: &str) -> Option<u32>;

    /// The document of frame `source` is the opener of the window `number` now.
    fn adopt_window(&mut self, number: u32, source: u32);

    /// The frame that opened the page of the top level `frame`, if it is there: a
    /// frame of this page, or of another one.
    fn opener(&self, frame: u32) -> Option<u32>;

    /// `opener = null` of the top level `frame`.
    fn disown(&mut self, frame: u32);

    /// True after `close()` of the top level `frame`, until it goes.
    fn is_closing(&self, frame: u32) -> bool;

    /// `close()` of the top level `frame` by the document of frame `source`. Nothing
    /// happens if no page opened it, or if `source` may not.
    fn close_window(&mut self, frame: u32, source: u32);

    /// `focus()` of the window `number`: its tab comes to the front.
    fn focus_window(&mut self, number: u32);

    /// The URL and the name of the window `number`, if its document has the origin of
    /// the running runtime.
    fn same_origin_window(&self, number: u32) -> Option<(url::Url, String)>;

    /// `location.reload()` of the window `number`, for the document of `source`.
    fn reload_window(&mut self, number: u32);

    /// The document of `source` sends `message` to the window `number`.
    fn send_to_window(&mut self, number: u32, source: u32, message: crate::WindowMessage);

    /// The frame that holds the page's focus (the top level if none does).
    fn focused_frame(&self) -> u32;

    /// True if the frame holds the page's focus, or a frame inside it does.
    fn holds_focus(&self, frame: u32) -> bool;

    /// A script moved the page's focus to the frame: the documents above it are
    /// focused through their `iframe` elements, the others not.
    fn set_focused_frame(&mut self, frame: u32, docs: &mut dyn LentDocuments);

    /// The frame that held the page's focus is gone: the focus falls to its
    /// nearest ancestor, and a top level gets no focus (measured).
    fn focus_after_disconnect(&mut self, docs: &mut dyn LentDocuments);

    /// Brings the viewport of the frame up to date: the layout of the
    /// documents above it, top first, then each frame's viewport from its
    /// container's box.
    fn update_viewports(&mut self, frame: u32, docs: &mut dyn LentDocuments);
}
