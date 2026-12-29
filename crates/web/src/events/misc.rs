//! The other event interfaces that `createEvent` names or that forms
//! fire: `SubmitEvent` (HTML §4.10.21.3), `HashChangeEvent`,
//! `MessageEvent`, `StorageEvent`, `BeforeUnloadEvent`,
//! `CloseEvent` (`WebSocket`), `TransitionEvent`, `AnimationEvent` (CSS Animations 1 §5.1, ADR 0044
//! section 6), `DeviceMotionEvent`, `DeviceOrientationEvent` and
//! `ToggleEvent` (HTML §6.5.1, ADR 0037).
//! <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#submitevent>
//! <https://html.spec.whatwg.org/multipage/interaction.html#the-toggleevent-interface>
//! <https://www.w3.org/TR/css-animations-1/#interface-animationevent>
//!
//! swb fires `submit`, `beforetoggle`, `toggle` and the animation events of
//! them (and the events of the modules that name them); scripts can
//! construct them and dispatch them. The state of each is a variant of
//! [`Other`].

use swb_js::{Gc, Object, Runtime, Tracer, Value, VmError};

use super::{Extra, base, construct, this_data, this_data_mut};
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{
    AnimationEventInit, AnimationPlaybackEventInit, CloseEventInit, CommandEventInit,
    DeviceMotionEventInit, DeviceOrientationEventInit, FormDataEventInit, HashChangeEventInit,
    IDBVersionChangeEventInit, MessageEventInit, PopStateEventInit, ProgressEventInit,
    StorageEventInit, SubmitEventInit, ToggleEventInit, TrackEventInit, TransitionEventInit,
};
use crate::state::WebState;

/// The state of an event of one of the interfaces of this module.
#[derive(Debug)]
pub(crate) enum Other {
    Submit {
        submitter: Option<Gc<Object>>,
    },
    HashChange {
        old_url: String,
        new_url: String,
    },
    PopState {
        state: Value,
        has_ua_visual_transition: bool,
    },
    Message {
        data: Value,
        origin: String,
        last_event_id: String,
        source: Option<Gc<Object>>,
        ports: Vec<Gc<Object>>,
        /// The frozen array that `ports` returns, made at the first read
        /// (the same array at each read, measured).
        frozen: Option<Gc<Object>>,
    },
    Storage {
        key: Option<String>,
        old_value: Option<String>,
        new_value: Option<String>,
        url: String,
        storage_area: Option<Gc<Object>>,
    },
    BeforeUnload {
        return_value: String,
    },
    Transition {
        property_name: String,
        elapsed_time: f64,
        pseudo_element: String,
    },
    /// `AnimationEvent` (ADR 0044 section 6).
    Animation {
        animation_name: String,
        elapsed_time: f64,
        pseudo_element: String,
    },
    /// `AnimationPlaybackEvent` (ADR 0044 section 24).
    AnimationPlayback {
        current_time: Option<f64>,
        timeline_time: Option<f64>,
    },
    DeviceMotion {
        interval: f64,
    },
    DeviceOrientation {
        alpha: Option<f64>,
        beta: Option<f64>,
        gamma: Option<f64>,
        absolute: bool,
    },
    /// `ProgressEvent` (`xhr.rs`, `file_api/reader.rs`).
    Progress {
        length_computable: bool,
        loaded: u64,
        total: u64,
    },
    /// `CloseEvent` (`web_socket.rs`).
    Close {
        was_clean: bool,
        code: u16,
        reason: String,
    },
    /// `IDBVersionChangeEvent` (`indexed_db.rs`).
    VersionChange {
        old_version: u64,
        new_version: Option<u64>,
    },
    /// `ClipboardEvent` (`editing/data_transfer.rs`).
    Clipboard {
        data: Option<Gc<Object>>,
    },
    /// `FormDataEvent`.
    FormData {
        form_data: Gc<Object>,
    },
    /// `ToggleEvent`.
    Toggle {
        old_state: String,
        new_state: String,
        source: Option<Gc<Object>>,
    },
    /// `CommandEvent` (HTML `command`; `html/command.rs`).
    Command {
        command: String,
        source: Option<Gc<Object>>,
    },
    /// `FontFaceSetLoadEvent` (`font_loading/event.rs`): the faces. Each
    /// read of `fontfaces` makes a new frozen array (measured in Chromium
    /// 148).
    FontFaces {
        faces: Vec<Gc<Object>>,
    },
    /// `TrackEvent` (`text_tracks.rs`): the track that the event is about.
    Track {
        track: Option<Gc<Object>>,
    },
    /// `WebGLContextEvent` (WebGL 1 §5.15.1, `webgl/`).
    #[cfg(feature = "webgl")]
    WebGlContext {
        status_message: String,
    },
}

/// The state of a trusted `ProgressEvent`.
pub(crate) fn progress(length_computable: bool, loaded: u64, total: u64) -> Other {
    Other::Progress {
        length_computable,
        loaded,
        total,
    }
}

/// Fires the trusted `ProgressEvent` `kind` at `target` (File API, XHR).
pub(crate) fn fire_progress(
    rt: &mut Runtime,
    target: Gc<Object>,
    kind: &str,
    computable: bool,
    loaded: u64,
    total: u64,
) -> swb_js::VmResult<()> {
    let extra = Extra::Other(Box::new(progress(computable, loaded, total)));
    super::fire_at_object(rt, target, g::PROGRESS_EVENT, kind, false, extra).map(|_| ())
}

/// Fires the trusted `WebGLContextEvent` `kind` at `target` (WebGL 1
/// §5.15); true if it was not canceled.
#[cfg(feature = "webgl")]
pub(crate) fn fire_webgl_context_event(
    rt: &mut Runtime,
    target: Gc<Object>,
    kind: &str,
    cancelable: bool,
    status_message: &str,
) -> swb_js::VmResult<bool> {
    let extra = Extra::Other(Box::new(Other::WebGlContext {
        status_message: status_message.to_owned(),
    }));
    super::fire_at_object(rt, target, g::WEB_GL_CONTEXT_EVENT, kind, cancelable, extra)
}

/// The state of a trusted `FormDataEvent`.
pub(crate) fn form_data(form_data: Gc<Object>) -> Other {
    Other::FormData { form_data }
}

impl Other {
    /// The objects that the collector must see.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            Other::Submit {
                submitter: Some(object),
            }
            | Other::Storage {
                storage_area: Some(object),
                ..
            }
            | Other::Toggle {
                source: Some(object),
                ..
            }
            | Other::Command {
                source: Some(object),
                ..
            }
            | Other::Track {
                track: Some(object),
            }
            | Other::Clipboard { data: Some(object) } => tracer.object(*object),
            Other::FormData { form_data } => tracer.object(*form_data),
            Other::FontFaces { faces } => {
                for face in faces {
                    tracer.object(*face);
                }
            }
            Other::PopState { state, .. } => tracer.value(*state),
            Other::Message {
                data,
                source,
                ports,
                frozen,
                ..
            } => {
                tracer.value(*data);
                for object in source.iter().chain(ports).chain(frozen) {
                    tracer.object(*object);
                }
            }
            _ => {}
        }
    }

    /// The bytes of the strings.
    pub(crate) fn heap_size(&self) -> usize {
        match self {
            Other::HashChange { old_url, new_url } => old_url.capacity() + new_url.capacity(),
            Other::Message {
                origin,
                last_event_id,
                ports,
                ..
            } => origin.capacity() + last_event_id.capacity() + ports.capacity() * 8,
            Other::Storage { url, .. } => url.capacity(),
            Other::BeforeUnload { return_value } => return_value.capacity(),
            Other::Close { reason, .. } => reason.capacity(),
            Other::Transition {
                property_name,
                pseudo_element,
                ..
            } => property_name.capacity() + pseudo_element.capacity(),
            Other::Toggle {
                old_state,
                new_state,
                ..
            } => old_state.capacity() + new_state.capacity(),
            Other::Command { command, .. } => command.capacity(),
            Other::FontFaces { faces } => faces.capacity() * size_of::<Gc<Object>>(),
            _ => 0,
        }
    }
}

/// The state of the event `this`, or `Illegal invocation`.
pub(crate) fn other<'a>(cx: &'a Cx<'_>, this: Platform) -> b::Result<&'a Other> {
    match &this_data(cx, this)?.extra {
        Extra::Other(other) => Ok(other),
        _ => Err(VmError::type_error("Illegal invocation").into()),
    }
}

/// The state of the event `this`, for changes.
fn other_mut<'a>(cx: &'a mut Cx<'_>, this: Platform) -> b::Result<&'a mut Other> {
    match &mut this_data_mut(cx, this)?.extra {
        Extra::Other(other) => Ok(other),
        _ => Err(VmError::type_error("Illegal invocation").into()),
    }
}

/// A new event of a constructor.
pub(crate) fn make(
    cx: &mut Cx<'_>,
    kind: String,
    flags: (bool, bool, bool),
    other: Other,
) -> b::Result<Gc<Object>> {
    construct(
        cx,
        kind,
        &base(flags.0, flags.1, flags.2),
        Extra::Other(Box::new(other)),
    )
}

/// Applies DOM "initialize" for an `init*` method; false while the event
/// is dispatched.
fn init(
    cx: &mut Cx<'_>,
    this: Platform,
    kind: String,
    bubbles: bool,
    cancelable: bool,
) -> b::Result<bool> {
    super::ui::init_event(cx, this, kind, bubbles, cancelable)
}

#[cfg(feature = "webgl")]
impl g::web_gl_context_event::WebGLContextEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: crate::generated::types::WebGLContextEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::WebGlContext {
            status_message: init.status_message,
        };
        make(cx, kind, flags, other)
    }

    fn status_message(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::WebGlContext { status_message } => Ok(status_message.clone()),
            _ => Ok(String::new()),
        }
    }
}

impl g::submit_event::SubmitEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: SubmitEventInit) -> b::Result<Gc<Object>> {
        let submitter = init.submitter.map(|node| node.object);
        let flags = (init.bubbles, init.cancelable, init.composed);
        make(cx, kind, flags, Other::Submit { submitter })
    }

    fn submitter(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        match other(cx, this)? {
            Other::Submit { submitter } => Ok(*submitter),
            _ => Ok(None),
        }
    }
}

impl g::hash_change_event::HashChangeEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: HashChangeEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::HashChange {
            old_url: init.old_url,
            new_url: init.new_url,
        };
        make(cx, kind, flags, other)
    }

    fn old_url(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::HashChange { old_url, .. } => Ok(old_url.clone()),
            _ => Ok(String::new()),
        }
    }

    fn new_url(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::HashChange { new_url, .. } => Ok(new_url.clone()),
            _ => Ok(String::new()),
        }
    }
}

impl g::pop_state_event::PopStateEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: PopStateEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::PopState {
            state: init.state,
            has_ua_visual_transition: init.has_ua_visual_transition,
        };
        make(cx, kind, flags, other)
    }

    fn state(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        match other(cx, this)? {
            Other::PopState { state, .. } => Ok(*state),
            _ => Ok(Value::Null),
        }
    }

    fn has_ua_visual_transition(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        match other(cx, this)? {
            Other::PopState {
                has_ua_visual_transition,
                ..
            } => Ok(*has_ua_visual_transition),
            _ => Ok(false),
        }
    }
}

/// True if `source` can be the `source` of a `MessageEvent`: a window or a
/// `MessagePort` (HTML `MessageEventSource`; Chromium checks it in the
/// constructor, measured).
fn is_message_source(cx: &Cx<'_>, source: Gc<Object>) -> bool {
    let value = Value::Object(source);
    cx.rt.implements(value, g::WINDOW)
        || cx.rt.implements(value, g::MESSAGE_PORT)
        || crate::window_proxy::is_cross_origin_of(cx.rt, source, g::WINDOW)
}

impl g::message_event::MessageEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: MessageEventInit) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        if let Some(source) = init.source
            && !is_message_source(cx, source.object)
        {
            return Err(Exception::type_error(
                "The optional 'source' property is neither a Window nor MessagePort.",
            ));
        }
        let other = Other::Message {
            data: init.data,
            origin: init.origin,
            last_event_id: init.last_event_id,
            source: init.source.map(|p| p.object),
            ports: init.ports.into_iter().map(|p| p.object).collect(),
            frozen: None,
        };
        make(cx, kind, flags, other)
    }

    fn data(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        match other(cx, this)? {
            Other::Message { data, .. } => Ok(*data),
            _ => Ok(Value::Null),
        }
    }

    fn origin(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Message { origin, .. } => Ok(origin.clone()),
            _ => Ok(String::new()),
        }
    }

    fn last_event_id(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Message { last_event_id, .. } => Ok(last_event_id.clone()),
            _ => Ok(String::new()),
        }
    }

    fn source(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        match other(cx, this)? {
            Other::Message { source, .. } => Ok(*source),
            _ => Ok(None),
        }
    }

    /// `ports`: a frozen array of the ports, made at the first read and
    /// returned at each read after it (`FrozenArray` as a cached
    /// attribute).
    fn ports(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let (frozen, ports) = match other(cx, this)? {
            Other::Message { frozen, ports, .. } => (*frozen, ports.clone()),
            _ => (None, Vec::new()),
        };
        if let Some(array) = frozen {
            return Ok(array);
        }
        let realm = cx.realm();
        let values: Vec<Value> = ports.into_iter().map(Value::Object).collect();
        let array = cx.rt.new_array_of(realm, &values)?;
        cx.rt.freeze(array)?;
        if let Other::Message { frozen, .. } = other_mut(cx, this)? {
            *frozen = Some(array);
        }
        Ok(array)
    }

    fn init_message_event(
        cx: &mut Cx<'_>,
        this: Platform,
        kind: String,
        bubbles: bool,
        cancelable: bool,
        data: Value,
        origin: String,
        last_event_id: String,
        source: Option<Platform>,
        ports: Vec<Platform>,
    ) -> b::Result<()> {
        if init(cx, this, kind, bubbles, cancelable)? {
            *other_mut(cx, this)? = Other::Message {
                data,
                origin,
                last_event_id,
                source: source.map(|p| p.object),
                ports: ports.into_iter().map(|p| p.object).collect(),
                frozen: None,
            };
        }
        Ok(())
    }
}

impl g::storage_event::StorageEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: StorageEventInit) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Storage {
            key: init.key,
            old_value: init.old_value,
            new_value: init.new_value,
            url: init.url,
            storage_area: init.storage_area.map(|area| area.object),
        };
        make(cx, kind, flags, other)
    }

    fn key(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<String>> {
        match other(cx, this)? {
            Other::Storage { key, .. } => Ok(key.clone()),
            _ => Ok(None),
        }
    }

    fn old_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<String>> {
        match other(cx, this)? {
            Other::Storage { old_value, .. } => Ok(old_value.clone()),
            _ => Ok(None),
        }
    }

    fn new_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<String>> {
        match other(cx, this)? {
            Other::Storage { new_value, .. } => Ok(new_value.clone()),
            _ => Ok(None),
        }
    }

    fn url(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Storage { url, .. } => Ok(url.clone()),
            _ => Ok(String::new()),
        }
    }

    fn storage_area(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        match other(cx, this)? {
            Other::Storage { storage_area, .. } => Ok(*storage_area),
            _ => Ok(None),
        }
    }

    fn init_storage_event(
        cx: &mut Cx<'_>,
        this: Platform,
        kind: String,
        bubbles: bool,
        cancelable: bool,
        key: Option<String>,
        old_value: Option<String>,
        new_value: Option<String>,
        url: String,
        storage_area: Option<Platform>,
    ) -> b::Result<()> {
        if init(cx, this, kind, bubbles, cancelable)? {
            *other_mut(cx, this)? = Other::Storage {
                key,
                old_value,
                new_value,
                url,
                storage_area: storage_area.map(|area| area.object),
            };
        }
        Ok(())
    }
}

impl g::before_unload_event::BeforeUnloadEventImpl for WebState {
    fn return_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::BeforeUnload { return_value } => Ok(return_value.clone()),
            _ => Ok(String::new()),
        }
    }

    fn set_return_value(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Other::BeforeUnload { return_value } = other_mut(cx, this)? {
            *return_value = value;
        }
        Ok(())
    }
}

/// `ClipboardEvent.clipboardData`.
pub(crate) fn clipboard_data(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
    match other(cx, this)? {
        Other::Clipboard { data } => Ok(*data),
        _ => Ok(None),
    }
}

impl g::progress_event::ProgressEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: ProgressEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Progress {
            length_computable: init.length_computable,
            loaded: init.loaded,
            total: init.total,
        };
        make(cx, kind, flags, other)
    }

    fn length_computable(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        match other(cx, this)? {
            Other::Progress {
                length_computable, ..
            } => Ok(*length_computable),
            _ => Ok(false),
        }
    }

    fn loaded(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        match other(cx, this)? {
            Other::Progress { loaded, .. } => Ok(*loaded),
            _ => Ok(0),
        }
    }

    fn total(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        match other(cx, this)? {
            Other::Progress { total, .. } => Ok(*total),
            _ => Ok(0),
        }
    }
}

/// <https://websockets.spec.whatwg.org/#the-closeevent-interface>
impl g::close_event::CloseEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: CloseEventInit) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Close {
            was_clean: init.was_clean,
            code: init.code,
            reason: init.reason,
        };
        make(cx, kind, flags, other)
    }

    fn was_clean(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        match other(cx, this)? {
            Other::Close { was_clean, .. } => Ok(*was_clean),
            _ => Ok(false),
        }
    }

    fn code(cx: &mut Cx<'_>, this: Platform) -> b::Result<u16> {
        match other(cx, this)? {
            Other::Close { code, .. } => Ok(*code),
            _ => Ok(0),
        }
    }

    fn reason(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Close { reason, .. } => Ok(reason.clone()),
            _ => Ok(String::new()),
        }
    }
}

impl g::idb_version_change_event::IDBVersionChangeEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: IDBVersionChangeEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::VersionChange {
            old_version: init.old_version,
            new_version: init.new_version,
        };
        make(cx, kind, flags, other)
    }

    fn old_version(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        match other(cx, this)? {
            Other::VersionChange { old_version, .. } => Ok(*old_version),
            _ => Ok(0),
        }
    }

    fn new_version(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<u64>> {
        match other(cx, this)? {
            Other::VersionChange { new_version, .. } => Ok(*new_version),
            _ => Ok(None),
        }
    }

    /// Chrome reports the loss of a damaged database; swb gives a new database then without
    /// a report.
    fn data_loss(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok("none".to_owned())
    }

    fn data_loss_message(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok(String::new())
    }
}

impl g::form_data_event::FormDataEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: FormDataEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        make(
            cx,
            kind,
            flags,
            Other::FormData {
                form_data: init.form_data.object,
            },
        )
    }

    fn form_data(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        match other(cx, this)? {
            Other::FormData { form_data } => Ok(*form_data),
            _ => Err(VmError::type_error("Illegal invocation").into()),
        }
    }
}

impl g::toggle_event::ToggleEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: ToggleEventInit) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Toggle {
            old_state: init.old_state,
            new_state: init.new_state,
            source: init.source.map(|node| node.object),
        };
        make(cx, kind, flags, other)
    }

    fn old_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Toggle { old_state, .. } => Ok(old_state.clone()),
            _ => Ok(String::new()),
        }
    }

    fn new_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Toggle { new_state, .. } => Ok(new_state.clone()),
            _ => Ok(String::new()),
        }
    }

    /// `source`: the source retargeted against the current target (HTML:
    /// "retargeting source against this's currentTarget"); outside a
    /// dispatch, against the document.
    fn source(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let source = match other(cx, this)? {
            Other::Toggle { source, .. } => *source,
            _ => None,
        };
        let Some(source) = source else {
            return Ok(None);
        };
        let current = this_data(cx, this)?.current_target;
        Ok(Some(super::retarget_object(cx.rt, source, current)?))
    }
}

/// <https://html.spec.whatwg.org/multipage/interaction.html#the-commandevent-interface>
impl g::command_event::CommandEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: CommandEventInit) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Command {
            command: init.command,
            source: init.source.map(|node| node.object),
        };
        make(cx, kind, flags, other)
    }

    fn command(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Command { command, .. } => Ok(command.clone()),
            _ => Ok(String::new()),
        }
    }

    /// `source`: the source retargeted against the current target (HTML:
    /// "retargeting source against this's currentTarget"), as
    /// `ToggleEvent.source`.
    fn source(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let source = match other(cx, this)? {
            Other::Command { source, .. } => *source,
            _ => None,
        };
        let Some(source) = source else {
            return Ok(None);
        };
        let current = this_data(cx, this)?.current_target;
        Ok(Some(super::retarget_object(cx.rt, source, current)?))
    }
}

impl g::track_event::TrackEventImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, kind: String, init: TrackEventInit) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        make(cx, kind, flags, Other::Track { track: init.track })
    }

    fn track(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        match other(cx, this)? {
            Other::Track { track } => Ok(*track),
            _ => Ok(None),
        }
    }
}

impl g::transition_event::TransitionEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: TransitionEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Transition {
            property_name: init.property_name,
            elapsed_time: init.elapsed_time,
            pseudo_element: init.pseudo_element,
        };
        make(cx, kind, flags, other)
    }

    fn property_name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Transition { property_name, .. } => Ok(property_name.clone()),
            _ => Ok(String::new()),
        }
    }

    fn elapsed_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        match other(cx, this)? {
            Other::Transition { elapsed_time, .. } => Ok(*elapsed_time),
            _ => Ok(0.0),
        }
    }

    fn pseudo_element(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Transition { pseudo_element, .. } => Ok(pseudo_element.clone()),
            _ => Ok(String::new()),
        }
    }
}

impl g::animation_playback_event::AnimationPlaybackEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: AnimationPlaybackEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::AnimationPlayback {
            current_time: init.current_time,
            timeline_time: init.timeline_time,
        };
        make(cx, kind, flags, other)
    }

    fn current_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        match other(cx, this)? {
            Other::AnimationPlayback { current_time, .. } => Ok(*current_time),
            _ => Ok(None),
        }
    }

    fn timeline_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        match other(cx, this)? {
            Other::AnimationPlayback { timeline_time, .. } => Ok(*timeline_time),
            _ => Ok(None),
        }
    }
}

impl g::animation_event::AnimationEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: AnimationEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::Animation {
            animation_name: init.animation_name,
            elapsed_time: init.elapsed_time,
            pseudo_element: init.pseudo_element,
        };
        make(cx, kind, flags, other)
    }

    fn animation_name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Animation { animation_name, .. } => Ok(animation_name.clone()),
            _ => Ok(String::new()),
        }
    }

    fn elapsed_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        match other(cx, this)? {
            Other::Animation { elapsed_time, .. } => Ok(*elapsed_time),
            _ => Ok(0.0),
        }
    }

    fn pseudo_element(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match other(cx, this)? {
            Other::Animation { pseudo_element, .. } => Ok(pseudo_element.clone()),
            _ => Ok(String::new()),
        }
    }
}

impl g::device_motion_event::DeviceMotionEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: DeviceMotionEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        make(
            cx,
            kind,
            flags,
            Other::DeviceMotion {
                interval: init.interval,
            },
        )
    }

    fn acceleration(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn acceleration_including_gravity(
        _cx: &mut Cx<'_>,
        _this: Platform,
    ) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn rotation_rate(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Option<Gc<Object>>> {
        Ok(None)
    }

    fn interval(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        match other(cx, this)? {
            Other::DeviceMotion { interval } => Ok(*interval),
            _ => Ok(0.0),
        }
    }
}

impl g::device_orientation_event::DeviceOrientationEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: DeviceOrientationEventInit,
    ) -> b::Result<Gc<Object>> {
        let flags = (init.bubbles, init.cancelable, init.composed);
        let other = Other::DeviceOrientation {
            alpha: init.alpha,
            beta: init.beta,
            gamma: init.gamma,
            absolute: init.absolute,
        };
        make(cx, kind, flags, other)
    }

    fn alpha(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        match other(cx, this)? {
            Other::DeviceOrientation { alpha, .. } => Ok(*alpha),
            _ => Ok(None),
        }
    }

    fn beta(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        match other(cx, this)? {
            Other::DeviceOrientation { beta, .. } => Ok(*beta),
            _ => Ok(None),
        }
    }

    fn gamma(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        match other(cx, this)? {
            Other::DeviceOrientation { gamma, .. } => Ok(*gamma),
            _ => Ok(None),
        }
    }

    fn absolute(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        match other(cx, this)? {
            Other::DeviceOrientation { absolute, .. } => Ok(*absolute),
            _ => Ok(false),
        }
    }
}

/// The blank state of a `createEvent` interface of this module.
pub(crate) fn blank(name: &str) -> Option<(swb_js::ClassId, Other)> {
    Some(match name {
        "hashchangeevent" => (
            g::HASH_CHANGE_EVENT,
            Other::HashChange {
                old_url: String::new(),
                new_url: String::new(),
            },
        ),
        "messageevent" => (
            g::MESSAGE_EVENT,
            Other::Message {
                data: Value::Null,
                origin: String::new(),
                last_event_id: String::new(),
                source: None,
                ports: Vec::new(),
                frozen: None,
            },
        ),
        "storageevent" => (
            g::STORAGE_EVENT,
            Other::Storage {
                key: None,
                old_value: None,
                new_value: None,
                url: String::new(),
                storage_area: None,
            },
        ),
        "beforeunloadevent" => (
            g::BEFORE_UNLOAD_EVENT,
            Other::BeforeUnload {
                return_value: String::new(),
            },
        ),
        "transitionevent" => (
            g::TRANSITION_EVENT,
            Other::Transition {
                property_name: String::new(),
                elapsed_time: 0.0,
                pseudo_element: String::new(),
            },
        ),
        "devicemotionevent" => (
            g::DEVICE_MOTION_EVENT,
            Other::DeviceMotion { interval: 0.0 },
        ),
        "deviceorientationevent" => (
            g::DEVICE_ORIENTATION_EVENT,
            Other::DeviceOrientation {
                alpha: None,
                beta: None,
                gamma: None,
                absolute: false,
            },
        ),
        _ => return None,
    })
}
