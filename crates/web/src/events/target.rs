//! `EventTarget` (DOM §2.7, <https://dom.spec.whatwg.org/#interface-eventtarget>):
//! `addEventListener`, `removeEventListener`, `dispatchEvent` and the
//! constructor.
//!
//! Where the listener list of a target lives depends on its kind: a node's
//! list is in the binding state by `NodeId` (a node with listeners has a
//! wrapper, and both live as long as the document); the window's list is
//! in the binding state too; a target made by `new EventTarget()` (or a
//! subclass, and the other targets that are not nodes: `XMLHttpRequest`,
//! `FileReader`, `AbortSignal`, `MediaQueryList`) keeps its list and its
//! event handlers in its generic data ([`TargetData`]) and dies with the
//! object. The kinds are told apart by class, not by host data.

use std::cell::Cell;

use swb_dom::local_name;
use swb_js::{Gc, Generic, GenericData, Object, Runtime, Tracer, VmError, VmResult};

use super::listeners::{Listener, Listeners};
use crate::bindings::{self as b, Cx, NodeId, Platform};
use crate::generated as g;
use crate::generated::types::{
    AddEventListenerOptionsOrBoolean, EventListener, EventListenerOptionsOrBoolean,
};
use crate::state::{WebState, dom, state, state_mut};

/// The most listeners on the nodes and the window of a document; one more
/// ends the task (the lists live outside the JavaScript heap, so the heap
/// limit does not bound them; a listener of its own type costs about
/// 400 bytes). The lists of constructed targets count against the heap.
pub(super) const MAX_DOCUMENT_LISTENERS: usize = 1 << 18;

/// The data of an `EventTarget` made by its constructor, or of another
/// event target that is not a node or the window: its listeners, its event
/// handlers, and the state of a `MediaQueryList`.
#[derive(Debug, Default)]
pub(crate) struct TargetData {
    listeners: Listeners,
    /// The values of the `on*` handlers (`handlers.rs`).
    pub(super) handlers: super::handlers::OwnHandlers,
    pub(crate) media: Option<Box<crate::media_queries::MediaQueryState>>,
    /// The state of an `AbortSignal` (`abort.rs`).
    pub(crate) signal: Option<Box<crate::abort::SignalState>>,
    /// The state of an `XMLHttpRequest` (`xhr.rs`).
    pub(crate) xhr: Option<Box<crate::xhr::XhrState>>,
    /// The state of a `FileReader` (`file_api/reader.rs`).
    pub(crate) reader: Option<Box<crate::file_api::ReaderState>>,
    /// The state of a `MessagePort` (`message_port.rs`).
    pub(crate) port: Option<Box<crate::message_port::PortState>>,
    /// The record of an `Animation` (`animations.rs`).
    pub(crate) animation: Option<Box<crate::animations::AnimationData>>,
    /// The record of a `MediaSource`, `SourceBuffer` or `SourceBufferList`
    /// (`media_source.rs`).
    pub(crate) mse: Option<Box<crate::media_source::MseData>>,
    /// What a text track object is (`text_tracks.rs`).
    pub(crate) text_track: Option<Box<crate::text_tracks::TrackData>>,
    /// The worker of a `Worker` (`workers.rs`).
    pub(crate) worker: Option<Box<crate::workers::WorkerObject>>,
    /// The state of an `OffscreenCanvas` (`canvas_offscreen.rs`).
    pub(crate) offscreen: Option<Box<crate::canvas_offscreen::OffscreenData>>,
    /// The connection of a `WebSocket` (`web_socket.rs`).
    pub(crate) socket: Option<Box<crate::web_socket::SocketState>>,
    /// The stream of an `EventSource` (`event_source.rs`).
    pub(crate) event_source: Option<Box<crate::event_source::SourceState>>,
    /// The state of a `BroadcastChannel` (`broadcast_channel.rs`).
    pub(crate) channel: Option<Box<crate::broadcast_channel::ChannelState>>,
    /// The state of an `IDBRequest`, `IDBTransaction` or `IDBDatabase` (`indexed_db.rs`).
    pub(crate) idb: Option<Box<crate::indexed_db::Target>>,
}

impl TargetData {
    /// True if a listener or a handler gets an event of one of `kinds`: the root rules of
    /// the objects that something outside the heap can wake.
    pub(crate) fn hears(&self, kinds: &[&str]) -> bool {
        kinds.iter().any(|kind| self.listeners.has_kind(kind))
    }

    /// True if there is a listener or a handler for any event.
    pub(crate) fn hears_anything(&self) -> bool {
        self.listeners.count() > 0
    }
}

impl GenericData for TargetData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.listeners.trace(tracer);
        self.handlers.trace(tracer);
        if let Some(media) = &self.media {
            media.trace(tracer);
        }
        if let Some(signal) = &self.signal {
            signal.trace(tracer);
        }
        if let Some(xhr) = &self.xhr {
            xhr.trace(tracer);
        }
        if let Some(reader) = &self.reader {
            reader.trace(tracer);
        }
        if let Some(port) = &self.port {
            port.trace(tracer);
        }
        if let Some(idb) = &self.idb {
            idb.trace(tracer);
        }
        if let Some(animation) = &self.animation {
            animation.trace(tracer);
        }
        if let Some(mse) = &self.mse {
            mse.trace(tracer);
        }
        if let Some(track) = &self.text_track {
            track.trace(tracer);
        }
        if let Some(offscreen) = &self.offscreen {
            offscreen.trace(tracer);
        }
    }

    fn heap_size(&self) -> usize {
        self.listeners.heap_size()
            + self.handlers.heap_size()
            + self.media.as_ref().map_or(0, |m| m.heap_size())
            + self.signal.as_ref().map_or(0, |s| s.heap_size())
            + self.xhr.as_ref().map_or(0, |x| x.heap_size())
            + self.reader.as_ref().map_or(0, |r| r.heap_size())
            + self.offscreen.as_ref().map_or(0, |o| o.heap_size())
            + self.event_source.as_ref().map_or(0, |s| s.heap_size())
            + self.channel.as_ref().map_or(0, |c| c.heap_size())
            + self.idb.as_ref().map_or(0, |i| i.heap_size())
    }
}

/// Removes the listener `callback` of `kind` and `capture` from the event
/// target `target` (an `AbortSignal` that aborts does it for the listeners
/// that were added with it). A target that is gone or not an event target
/// is ignored.
pub(crate) fn remove_listener(
    rt: &mut Runtime,
    target: Gc<Object>,
    kind: &str,
    callback: Gc<Object>,
    capture: bool,
) -> VmResult<()> {
    // The signal can belong to another document than the target.
    let entered = crate::state::enter_object(rt, target)?;
    let result = match kind_of(rt, target) {
        Ok(target) => remove(rt, target, |list| list.remove(kind, callback, capture)).map(drop),
        Err(_) => Ok(()),
    };
    crate::state::leave(rt, entered);
    result
}

/// True if the event target `object` has a listener or an event handler
/// for one of the event types `types` (the "upload listener flag" of
/// `XMLHttpRequest`).
pub(crate) fn has_listener_for(rt: &mut Runtime, object: Gc<Object>, types: &[&str]) -> bool {
    let Ok(target) = kind_of(rt, object) else {
        return false;
    };
    if super::handlers::sync(rt, target).is_err() {
        return false;
    }
    types
        .iter()
        .any(|kind| listeners_of(rt, target, kind).is_ok_and(|list| !list.is_empty()))
}

/// The kind of an event target, which says where its listeners are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TargetKind {
    Node(NodeId),
    /// The window, or the global object of a worker.
    Window,
    /// A constructed `EventTarget`: the handle of its [`TargetData`].
    Constructed(Gc<Generic>),
}

/// The kind of the event target `object`.
pub(crate) fn kind_of(rt: &Runtime, object: Gc<Object>) -> VmResult<TargetKind> {
    let value = object.into();
    let illegal = || VmError::type_error("Illegal invocation");
    let (_, data) = rt.host_object(value).ok_or_else(illegal)?;
    if rt.implements(value, g::NODE) {
        return b::node_here(rt, data)
            .map(TargetKind::Node)
            .ok_or_else(illegal);
    }
    if rt.implements(value, g::WINDOW) {
        // The list of `TargetKind::Window` is the current document's.
        if rt.host_flag() && rt.host_object_realm(value) != crate::state::doc_realm(rt).ok() {
            return Err(illegal());
        }
        return Ok(TargetKind::Window);
    }
    match data {
        swb_js::HostData::Generic(handle) if rt.heap().generic::<TargetData>(handle).is_ok() => {
            Ok(TargetKind::Constructed(handle))
        }
        // The global object of a worker, whose runtime has one document.
        _ if rt.implements(value, g::WORKER_GLOBAL_SCOPE) => Ok(TargetKind::Window),
        _ => Err(illegal()),
    }
}

/// The listeners of `kind` of a target, cloned for a dispatch.
pub(crate) fn listeners_of(
    rt: &Runtime,
    target: TargetKind,
    kind: &str,
) -> VmResult<Vec<std::rc::Rc<Listener>>> {
    Ok(match target {
        TargetKind::Node(node) => state(rt)?
            .doc
            .listeners
            .get(&node)
            .map(|l| l.of_type(kind))
            .unwrap_or_default(),
        TargetKind::Window => state(rt)?.doc.window_listeners.of_type(kind),
        TargetKind::Constructed(handle) => rt
            .heap()
            .generic::<TargetData>(handle)?
            .listeners
            .of_type(kind),
    })
}

/// Runs `f` on the listener list of a target (a node's list is created on
/// the first use).
pub(crate) fn with_listeners<R>(
    rt: &mut Runtime,
    target: TargetKind,
    f: impl FnOnce(&mut Listeners) -> R,
) -> VmResult<R> {
    Ok(match target {
        TargetKind::Node(node) => f(state_mut(rt)?.doc.listeners.entry(node).or_default()),
        TargetKind::Window => f(&mut state_mut(rt)?.doc.window_listeners),
        TargetKind::Constructed(handle) => {
            f(&mut rt.heap_mut().generic_mut::<TargetData>(handle)?.listeners)
        }
    })
}

/// DOM "default passive value": true for the touch and wheel events at
/// the window, a document, its document element and its body.
pub(super) fn default_passive(rt: &Runtime, target: TargetKind, kind: &str) -> VmResult<bool> {
    if !matches!(kind, "touchstart" | "touchmove" | "wheel" | "mousewheel") {
        return Ok(false);
    }
    Ok(match target {
        TargetKind::Window => true,
        TargetKind::Constructed(_) => false,
        TargetKind::Node(node) => {
            let dom = dom(rt)?;
            let document = dom.node_document(node);
            let element = dom.element_children(document).next();
            let body = element
                .filter(|&e| dom.is_html_element(e, &local_name!("html")))
                .and_then(|html| {
                    dom.element_children(html).find(|&c| {
                        dom.is_html_element(c, &local_name!("body"))
                            || dom.is_html_element(c, &local_name!("frameset"))
                    })
                });
            node == document || Some(node) == element || Some(node) == body
        }
    })
}

/// The listeners on the nodes and the window of the document.
fn document_listeners(rt: &Runtime) -> VmResult<usize> {
    let state = state(rt)?;
    Ok(state.doc.listener_count)
}

impl g::event_target::EventTargetImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let data = cx.rt.alloc_host_data(TargetData::default())?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    /// DOM "add an event listener" with the flattened options.
    fn add_event_listener(
        cx: &mut Cx<'_>,
        this: Platform,
        kind: String,
        callback: Option<EventListener>,
        options: AddEventListenerOptionsOrBoolean,
    ) -> b::Result<()> {
        let target = kind_of(cx.rt, this.object)?;
        let Some(EventListener(callback)) = callback else {
            return Ok(());
        };
        super::handlers::sync(cx.rt, target)?;
        let (capture, passive, once, signal) = match options {
            AddEventListenerOptionsOrBoolean::Boolean(capture) => (capture, None, false, None),
            AddEventListenerOptionsOrBoolean::AddEventListenerOptions(o) => {
                (o.capture, o.passive, o.once, o.signal)
            }
        };
        // DOM "add an event listener": a signal that is aborted adds
        // nothing.
        if let Some(signal) = signal
            && crate::abort::is_aborted(cx.rt, signal.object)?
        {
            return Ok(());
        }
        let passive = match passive {
            Some(passive) => passive,
            None => default_passive(cx.rt, target, &kind)?,
        };
        let in_document = !matches!(target, TargetKind::Constructed(_));
        if in_document && document_listeners(cx.rt)? >= MAX_DOCUMENT_LISTENERS {
            log::warn!("a document has more than {MAX_DOCUMENT_LISTENERS} event listeners");
            return Err(cx
                .rt
                .terminate("too many event listeners in the document")
                .into());
        }
        let listener = Listener {
            callback,
            capture,
            passive,
            once,
            removed: Cell::new(false),
            handler: None,
        };
        state_mut(cx.rt)?.listened.note(&kind, passive);
        let added = with_listeners(cx.rt, target, |list| list.add(&kind, listener))?;
        if added && in_document {
            state_mut(cx.rt)?.doc.listener_count += 1;
        }
        if let TargetKind::Constructed(_) = target {
            crate::media_queries::register(cx.rt, this.object)?;
        }
        // The listener goes away when the signal aborts. A listener that
        // was a duplicate (`added` false) has no new algorithm.
        if added && let Some(signal) = signal {
            crate::abort::remove_on_abort(
                cx.rt,
                signal.object,
                this.object,
                &kind,
                callback,
                capture,
            )?;
        }
        Ok(())
    }

    /// DOM `removeEventListener`.
    fn remove_event_listener(
        cx: &mut Cx<'_>,
        this: Platform,
        kind: String,
        callback: Option<EventListener>,
        options: EventListenerOptionsOrBoolean,
    ) -> b::Result<()> {
        let target = kind_of(cx.rt, this.object)?;
        let Some(EventListener(callback)) = callback else {
            return Ok(());
        };
        super::handlers::sync(cx.rt, target)?;
        let capture = match options {
            EventListenerOptionsOrBoolean::Boolean(capture) => capture,
            EventListenerOptionsOrBoolean::EventListenerOptions(o) => o.capture,
        };
        remove(cx.rt, target, |list| list.remove(&kind, callback, capture))?;
        Ok(())
    }

    /// DOM `dispatchEvent`.
    fn dispatch_event(cx: &mut Cx<'_>, this: Platform, event: Platform) -> b::Result<bool> {
        let handle = super::event_handle(event.data)?;
        let data = super::data_mut(cx.rt, handle)?;
        if data.dispatching {
            return Err(b::Exception::dom(
                "InvalidStateError",
                "The event is already being dispatched.",
            ));
        }
        if !data.initialized {
            return Err(b::Exception::dom(
                "InvalidStateError",
                "The event provided is uninitialized.",
            ));
        }
        data.is_trusted = false;
        let realm = cx.realm();
        Ok(super::handlers::with_context(
            cx.rt,
            "Failed to execute 'dispatchEvent' on 'EventTarget'",
            |rt| super::dispatch::dispatch(rt, realm, this.object, event.object, None),
        )?)
    }
}

/// Removes a listener from a target with `f` (which returns true if it
/// removed one), and counts it for the document's limit.
pub(crate) fn remove(
    rt: &mut Runtime,
    target: TargetKind,
    f: impl FnOnce(&mut Listeners) -> bool,
) -> VmResult<bool> {
    let removed = with_listeners(rt, target, f)?;
    if let TargetKind::Node(node) = target {
        let state = state_mut(rt)?;
        if state
            .doc
            .listeners
            .get(&node)
            .is_some_and(Listeners::is_empty)
        {
            state.doc.listeners.remove(&node);
        }
    }
    if removed && !matches!(target, TargetKind::Constructed(_)) {
        let state = state_mut(rt)?;
        state.doc.listener_count = state.doc.listener_count.saturating_sub(1);
    }
    Ok(removed)
}
