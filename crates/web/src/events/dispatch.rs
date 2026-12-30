//! The dispatch algorithm (DOM §2.9, <https://dom.spec.whatwg.org/#concept-event-dispatch>,
//! and §2.10, "firing events"), `composedPath` (DOM §2.2), and the entry
//! for events that the engine fires ([`dispatch_trusted`]).
//!
//! The path is the target, then the nodes of DOM "get the parent" (the
//! assigned slot of a slottable, the parent, the host of a shadow root that
//! a composed event leaves) and, for a node of the window's document and an
//! event other than `load`, the window (ADR 0036 section 7). A struct that
//! leaves a shadow tree gets a shadow-adjusted target; `relatedTarget` is
//! retargeted for each struct. Listeners are called with
//! [`Runtime::call_function`], so that a call from the engine gets the
//! semantics of an outermost run and a call from `dispatchEvent` charges
//! the recursion budget; an exception of a listener is reported (HTML
//! "report an exception": an `error` event at the window, `errors.rs`)
//! and the dispatch goes on. After each listener of an event that the
//! engine fires, a microtask checkpoint runs (`event_loop.rs`). A
//! termination ends the dispatch after its cleanup and goes up.
//!
//! Not implemented: the legacy `webkit` renames of trusted animation
//! events without listeners (DOM "invoke", step 9; swb fires no animation
//! events) and touch targets (swb has no touch events).

use std::rc::Rc;

use swb_dom::NodeId;
use swb_js::{ClassId, Gc, Generic, Object, Runtime, ScriptError, Value, VmError, VmResult};

use super::listeners::Listener;
use super::target::{TargetKind, kind_of, listeners_of};
use super::user::UserEvent;
use super::{AT_TARGET, BUBBLING_PHASE, CAPTURING_PHASE, EventData, Extra, NONE, PathItem, Target};
use crate::bindings::{self as b, Host};
use crate::generated as g;
use crate::generated::types::EventInit;
use crate::state::{WebState, dom};

/// Where the engine dispatches an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchTarget {
    /// A node of the document.
    Node(NodeId),
    /// The window.
    Window,
    /// The animation with this id, if a script has its object (`finish`,
    /// `cancel`, `remove`).
    Animation(u64),
}

/// The interface and the attributes of an event that the engine fires.
#[derive(Clone, Debug, PartialEq)]
pub enum EventInterface {
    /// `Event`.
    Event,
    /// `PageTransitionEvent` (`pageshow`, `pagehide`).
    PageTransition {
        /// `persisted`.
        persisted: bool,
    },
    /// `FocusEvent` (`focus`, `blur`, `focusin`, `focusout`), with the
    /// window as `view`.
    Focus {
        /// `relatedTarget`.
        related_target: Option<NodeId>,
    },
    /// `SubmitEvent` (`submit`).
    Submit {
        /// `submitter`.
        submitter: Option<NodeId>,
    },
    /// An event of the user's input: a mouse, pointer, wheel, keyboard or
    /// input event ([`UserEvent`]).
    User(Box<UserEvent>),
    /// `PopStateEvent` (`popstate`): the state of the entry that became
    /// current, deserialized when the event is made (`None` is `null`).
    PopState {
        /// `state`.
        state: Option<Rc<crate::Serialized>>,
    },
    /// `HashChangeEvent` (`hashchange`).
    HashChange {
        /// `oldURL`.
        old_url: String,
        /// `newURL`.
        new_url: String,
    },
    /// `ClipboardEvent` (`copy`, `cut`, `paste` and the events before them).
    Clipboard {
        /// The `DataTransfer` object.
        data: Gc<Object>,
    },
    /// `FormDataEvent` (`formdata`).
    FormData {
        /// `formData`.
        form_data: Gc<Object>,
    },
    /// `AnimationPlaybackEvent` (`finish`, `cancel` and `remove` of an
    /// animation), with times in ms.
    AnimationPlayback {
        /// `currentTime`.
        current_time: Option<f64>,
        /// `timelineTime`, on the document's timeline.
        timeline_time: Option<f64>,
    },
    /// `AnimationEvent` (`animationstart`, `animationiteration`,
    /// `animationend`, `animationcancel`; ADR 0044 section 6).
    Animation {
        /// `animationName`.
        animation_name: String,
        /// `elapsedTime` in seconds.
        elapsed_time: f64,
        /// `pseudoElement` (`""` or `"::before"` and so on).
        pseudo_element: String,
    },
    /// `TransitionEvent` (`transitionrun`, `transitionstart`,
    /// `transitionend`, `transitioncancel`; ADR 0044 section 6).
    Transition {
        /// `propertyName`.
        property_name: String,
        /// `elapsedTime` in seconds.
        elapsed_time: f64,
        /// `pseudoElement` (`""` or `"::before"` and so on).
        pseudo_element: String,
    },
    /// `ToggleEvent` (`beforetoggle`, `toggle`; ADR 0037).
    Toggle {
        /// `oldState`.
        old: swb_dom::ToggleState,
        /// `newState`.
        new: swb_dom::ToggleState,
        /// `source`, a node of the current document.
        source: Option<NodeId>,
        /// `source` when it is an element of another document (`showPopover`
        /// with such a `source`: Chromium accepts it): the wrapper.
        foreign: Option<Gc<Object>>,
    },
    /// `CommandEvent` (`command`; M26 step 5b).
    Command {
        /// `command`.
        command: String,
        /// `source`, a node of the current document.
        source: NodeId,
    },
}

/// An event that the engine fires (DOM "fire an event"): `isTrusted` is
/// true.
#[derive(Clone, Debug, PartialEq)]
pub struct TrustedEvent {
    /// The type (`load`, `click`, ...).
    pub kind: String,
    /// `bubbles`.
    pub bubbles: bool,
    /// `cancelable`.
    pub cancelable: bool,
    /// `composed`.
    pub composed: bool,
    /// The interface.
    pub interface: EventInterface,
    /// The legacy target override flag of DOM "dispatch": for an event at
    /// the window, the target is the document (HTML fires `load` at the
    /// window this way).
    pub legacy_target_override: bool,
}

impl TrustedEvent {
    /// A trusted `Event` of `kind` that neither bubbles nor can be
    /// canceled.
    pub fn new(kind: &str) -> TrustedEvent {
        TrustedEvent {
            kind: kind.to_owned(),
            bubbles: false,
            cancelable: false,
            composed: false,
            interface: EventInterface::Event,
            legacy_target_override: false,
        }
    }
}

/// A new event object of `class` with `data` and the `[LegacyUnforgeable]`
/// `isTrusted` (for `createEvent` and the engine's events).
pub(crate) fn new_event_object(
    rt: &mut Runtime,
    realm: u32,
    class: ClassId,
    data: EventData,
) -> VmResult<Gc<Object>> {
    let data = rt.alloc_host_data(data)?;
    let object = rt.new_host_object(realm, class, data)?;
    b::glue::install_unforgeables::<WebState>(rt, realm, class, object)?;
    Ok(object)
}

/// The wrapper of a node that an event may have.
fn wrap_optional(
    rt: &mut Runtime,
    realm: u32,
    node: Option<NodeId>,
) -> VmResult<Option<Gc<Object>>> {
    node.map(|node| WebState::wrap_node(rt, realm, node))
        .transpose()
}

/// Fires a trusted event at `target` in realm 0 (DOM "fire an event"; the
/// caller runs it as a task). Returns false if the event was canceled.
/// Call it with an open handle scope.
pub(crate) fn dispatch_trusted(
    rt: &mut Runtime,
    target: DispatchTarget,
    event: &TrustedEvent,
) -> VmResult<bool> {
    // An event that no listener of its type can see has no observable
    // dispatch (its object is not reachable by script): no path, no
    // objects. The click keeps its walk for the activation behavior.
    if event.kind != "click" && !super::listened::may_have_listener(rt, &event.kind)? {
        return Ok(true);
    }
    let realm = crate::state::doc_realm(rt)?;
    let target_object = match target {
        DispatchTarget::Node(node) => WebState::wrap_node(rt, realm, node)?,
        DispatchTarget::Window => crate::state::window_proxy(rt)?,
        DispatchTarget::Animation(id) => return fire_playback(rt, id, event),
    };
    let mut init = EventInit {
        bubbles: event.bubbles,
        cancelable: event.cancelable,
        composed: event.composed,
    };
    let (class, extra) = match &event.interface {
        EventInterface::Event => (g::EVENT, Extra::None),
        EventInterface::PageTransition { persisted } => (
            g::PAGE_TRANSITION_EVENT,
            Extra::PageTransition {
                persisted: *persisted,
            },
        ),
        EventInterface::Focus { related_target } => {
            let mut fields = super::ui::Fields::new(super::ui::Family::Focus);
            fields.view = Some(crate::state::window_proxy(rt)?);
            fields.related_target = wrap_optional(rt, realm, *related_target)?;
            (g::FOCUS_EVENT, Extra::Ui(Box::new(fields)))
        }
        EventInterface::Submit { submitter } => {
            let submitter = wrap_optional(rt, realm, *submitter)?;
            (
                g::SUBMIT_EVENT,
                Extra::Other(Box::new(super::misc::Other::Submit { submitter })),
            )
        }
        EventInterface::PopState { state } => {
            let state = match state {
                Some(record) => crate::location::state_value(rt, realm, record)
                    .map_err(|_| VmError::type_error("the state of the history entry"))?,
                None => Value::Null,
            };
            (
                g::POP_STATE_EVENT,
                Extra::Other(Box::new(super::misc::Other::PopState {
                    state,
                    has_ua_visual_transition: false,
                })),
            )
        }
        EventInterface::HashChange { .. }
        | EventInterface::Clipboard { .. }
        | EventInterface::AnimationPlayback { .. }
        | EventInterface::Animation { .. }
        | EventInterface::Transition { .. } => plain_parts(&event.interface),
        EventInterface::FormData { form_data } => (
            g::FORM_DATA_EVENT,
            Extra::Other(Box::new(super::misc::form_data(*form_data))),
        ),
        EventInterface::Toggle {
            old,
            new,
            source,
            foreign,
        } => {
            let source = wrap_optional(rt, realm, *source)?.or(*foreign);
            let other = super::misc::Other::Toggle {
                old_state: old.as_str().to_owned(),
                new_state: new.as_str().to_owned(),
                source,
            };
            (g::TOGGLE_EVENT, Extra::Other(Box::new(other)))
        }
        EventInterface::Command { command, source } => command_parts(rt, realm, command, *source)?,
        EventInterface::User(user) => {
            // Chromium makes a `wheel` event cancelable only when a
            // listener on its path can cancel it.
            if user.kind == super::user::UserKind::Wheel && init.cancelable {
                let kind = kind_of(rt, target_object)?;
                init.cancelable =
                    !user.scrolled && super::user::has_blocking_listener(rt, kind, &event.kind)?;
            }
            let (class, fields) = super::user::fields_of(rt, user)?;
            (class, Extra::Ui(Box::new(fields)))
        }
    };
    let mut data = EventData::new(event.kind.clone(), &init, super::now(rt), extra);
    data.is_trusted = true;
    let object = new_event_object(rt, realm, class, data)?;
    let target_override = if event.legacy_target_override && target == DispatchTarget::Window {
        Some(WebState::wrap_node(rt, realm, NodeId::DOCUMENT)?)
    } else {
        None
    };
    dispatch(rt, realm, target_object, object, target_override)
}

/// [`dispatch_trusted`] of an `AnimationPlaybackEvent` at the animation
/// `id`; nothing happens if no script has its object.
fn fire_playback(rt: &mut Runtime, id: u64, event: &TrustedEvent) -> VmResult<bool> {
    let EventInterface::AnimationPlayback {
        current_time,
        timeline_time,
    } = event.interface
    else {
        return Ok(true);
    };
    let Some(target) = crate::animations::object_of(rt, id)? else {
        return Ok(true);
    };
    let other = super::misc::Other::AnimationPlayback {
        current_time,
        timeline_time: crate::animations::event_timeline_time(rt, target, timeline_time)?,
    };
    let extra = Extra::Other(Box::new(other));
    let class = g::ANIMATION_PLAYBACK_EVENT;
    fire_at_object(rt, target, class, &event.kind, event.cancelable, extra)
}

/// The interface and the data of a trusted `CommandEvent`.
fn command_parts(
    rt: &mut Runtime,
    realm: u32,
    command: &str,
    source: NodeId,
) -> VmResult<(ClassId, Extra)> {
    let other = super::misc::Other::Command {
        command: command.to_owned(),
        source: Some(WebState::wrap_node(rt, realm, source)?),
    };
    Ok((g::COMMAND_EVENT, Extra::Other(Box::new(other))))
}

/// The interface and the data of a trusted `HashChangeEvent`, `ClipboardEvent`,
/// `AnimationEvent` or `TransitionEvent` (nothing to make in the realm); `Event`
/// for the others (an `AnimationPlaybackEvent` has its own target,
/// [`fire_playback`]).
fn plain_parts(interface: &EventInterface) -> (ClassId, Extra) {
    let (class, other) = match interface {
        EventInterface::HashChange { old_url, new_url } => (
            g::HASH_CHANGE_EVENT,
            super::misc::Other::HashChange {
                old_url: old_url.clone(),
                new_url: new_url.clone(),
            },
        ),
        EventInterface::Clipboard { data } => (
            g::CLIPBOARD_EVENT,
            super::misc::Other::Clipboard { data: Some(*data) },
        ),
        EventInterface::Animation {
            animation_name,
            elapsed_time,
            pseudo_element,
        } => (
            g::ANIMATION_EVENT,
            super::misc::Other::Animation {
                animation_name: animation_name.clone(),
                elapsed_time: *elapsed_time,
                pseudo_element: pseudo_element.clone(),
            },
        ),
        EventInterface::Transition {
            property_name,
            elapsed_time,
            pseudo_element,
        } => (
            g::TRANSITION_EVENT,
            super::misc::Other::Transition {
                property_name: property_name.clone(),
                elapsed_time: *elapsed_time,
                pseudo_element: pseudo_element.clone(),
            },
        ),
        _ => return (g::EVENT, Extra::None),
    };
    (class, Extra::Other(Box::new(other)))
}

/// [`dispatch_trusted`] in a handle scope of its own, for a native
/// function that fires an event while script runs (`focus()`,
/// `form.reset()`). Returns false if the event was canceled.
pub(crate) fn fire_trusted(
    rt: &mut Runtime,
    target: DispatchTarget,
    event: &TrustedEvent,
) -> VmResult<bool> {
    let scope = rt.heap_mut().open_scope();
    let result = dispatch_trusted(rt, target, event);
    if let Err(error) = rt.heap_mut().close_scope(scope) {
        log::warn!("the handle scope of an event was not the last one: {error:?}");
    }
    result
}

/// Fires the trusted event `kind` of the interface `class` at the object
/// `target` (not a node) in realm 0, in a handle scope of its own: it does
/// not bubble and is cancelable if `cancelable` says so. Returns false if
/// a listener canceled it.
pub(crate) fn fire_at_object(
    rt: &mut Runtime,
    target: Gc<Object>,
    class: ClassId,
    kind: &str,
    cancelable: bool,
    extra: Extra,
) -> VmResult<bool> {
    let fired = fire_bubbling(rt, target, class, kind, (false, cancelable), extra)?;
    Ok(!fired.canceled)
}

/// What the listeners of an event did.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fired {
    /// A listener canceled the event.
    pub(crate) canceled: bool,
    /// A listener threw.
    pub(crate) threw: bool,
}

/// [`fire_at_object`] for an event that bubbles and can be canceled if the two `flags` say
/// so: the objects of `IndexedDB` have parents.
pub(crate) fn fire_bubbling(
    rt: &mut Runtime,
    target: Gc<Object>,
    class: ClassId,
    kind: &str,
    flags: (bool, bool),
    extra: Extra,
) -> VmResult<Fired> {
    let init = EventInit {
        bubbles: flags.0,
        cancelable: flags.1,
        composed: false,
    };
    let mut data = EventData::new(kind.to_owned(), &init, super::now(rt), extra);
    data.is_trusted = true;
    let realm = crate::state::doc_realm(rt)?;
    let scope = rt.heap_mut().open_scope();
    let result = new_event_object(rt, realm, class, data).and_then(|event| {
        let canceled = !dispatch(rt, realm, target, event, None)?;
        let threw = match rt.host_object(event.into()) {
            Some((_, data)) => super::data(rt, super::event_handle(data)?)?.threw,
            None => false,
        };
        Ok(Fired { canceled, threw })
    });
    if let Err(error) = rt.heap_mut().close_scope(scope) {
        log::warn!("the handle scope of an event was not the last one: {error:?}");
    }
    result
}

/// A listener of `event` threw.
fn note_throw(rt: &mut Runtime, event: Gc<Object>) -> VmResult<()> {
    if let Some((_, data)) = rt.host_object(event.into()) {
        let handle = super::event_handle(data)?;
        super::data_mut(rt, handle)?.threw = true;
    }
    Ok(())
}

/// DOM "dispatch" of `event` to `target`, with the legacy target override
/// (the target object that listeners see instead of `target`). The caller
/// checked the dispatch and initialized flags. Returns false if the event
/// was canceled.
pub(crate) fn dispatch(
    rt: &mut Runtime,
    realm: u32,
    target: Gc<Object>,
    event: Gc<Object>,
    target_override: Option<Gc<Object>>,
) -> VmResult<bool> {
    let (_, data) = rt
        .host_object(event.into())
        .ok_or(VmError::type_error("Illegal invocation"))?;
    let handle = super::event_handle(data)?;
    super::data_mut(rt, handle)?.dispatching = true;
    // Steps 5.4 to 5.10 of "dispatch": the activation target and its
    // legacy-pre-activation behavior (HTML activation behaviors).
    let result = build_path(rt, realm, target, handle, target_override)
        .and_then(|nodes| {
            let activation = activation_before(rt, target, handle, &nodes)?;
            super::mouse::place_at_target(rt, event, handle, target)?;
            run_phases(rt, handle, event)?;
            Ok(activation)
        })
        .and_then(|activation| {
            // Steps 5.15 and 5.16, after the path is done.
            super::data_mut(rt, handle)?.dispatching = false;
            let (canceled, origin, offset, mods) = {
                let data = super::data(rt, handle)?;
                let (detail, offset, mods) = match &data.extra {
                    Extra::Ui(fields) => (fields.detail, fields.mouse.offset, fields.mods),
                    _ => (0, (0.0, 0.0), 0),
                };
                // The point of the click relative to the target, for an
                // image button (HTML "form submission", `x` and `y`).
                let coordinate = (
                    offset.0.floor().max(0.0) as i32,
                    offset.1.floor().max(0.0) as i32,
                );
                (data.canceled, (data.is_trusted, detail), coordinate, mods)
            };
            match activation {
                Some(activation) => crate::html::activation::after_dispatch(
                    rt, activation, canceled, origin, offset, mods,
                ),
                None => Ok(()),
            }
        });
    // Steps 7 to 10, also after a termination.
    let data = super::data_mut(rt, handle)?;
    data.phase = NONE;
    data.current_target = None;
    data.path = Vec::new();
    if std::mem::take(&mut data.clear_targets) {
        data.target = None;
        data.set_related_target(None);
    }
    data.dispatching = false;
    data.stop_propagation = false;
    data.stop_immediate_propagation = false;
    let canceled = data.canceled;
    result.map(|()| !canceled)
}

/// The activation target of a `click` `MouseEvent` and its
/// legacy-pre-activation behavior (DOM §2.9, "dispatch", steps 5.4 to
/// 5.10): the target if it has an activation behavior, else, if the event
/// bubbles, the nearest element of the path that has one. `nodes` is the
/// path ([`build_path`]). `None` for other events.
fn activation_before(
    rt: &mut Runtime,
    target: Gc<Object>,
    handle: Gc<Generic>,
    nodes: &[NodeId],
) -> VmResult<Option<crate::html::activation::Activation>> {
    let event = super::data(rt, handle)?;
    let is_click =
        event.kind == "click" && matches!(&event.extra, Extra::Ui(f) if f.family.is_mouse());
    if !is_click || nodes.is_empty() {
        return Ok(None);
    }
    let bubbles = event.bubbles;
    if !matches!(kind_of(rt, target)?, TargetKind::Node(_)) {
        return Ok(None);
    }
    match crate::html::activation::find_target(rt, nodes, bubbles)? {
        Some(activation) => {
            let activation = crate::html::activation::pre_activation(rt, activation)?;
            Ok(Some(activation))
        }
        None => Ok(None),
    }
}

/// True if the event is one that a disabled form control cuts.
/// Measured in Chromium 148 (`disabled-events-*` of
/// `tools/probes/web-nested-activation.json`): `mousedown`, `mouseup`,
/// `click` and `dblclick` of the user's pointer reach a target inside a
/// disabled `button` (or one that a disabled `fieldset` disables) but go no
/// further than its child: the button, its ancestors, the document and the
/// window get nothing, and no activation behavior above runs. The
/// other events (pointer events, `mouseover`, `contextmenu`, `auxclick`) and
/// the events that scripts dispatch have the whole path.
fn is_cut_event(data: &EventData) -> bool {
    data.is_trusted && matches!(&*data.kind, "mousedown" | "mouseup" | "click" | "dblclick")
}

/// True if `node` is the disabled form control that cuts the path
/// ([`is_cut_event`]).
fn is_cut_control(dom: &swb_dom::Document, node: NodeId) -> bool {
    dom.element(node).is_some_and(|e| {
        e.is_html()
            && matches!(
                &**e.local_name(),
                "button" | "input" | "select" | "textarea"
            )
    }) && swb_style::is_actually_disabled(dom, node)
}

/// A struct of the path, before its objects are made.
struct Step {
    /// The invocation target; `None` for the window.
    node: Option<NodeId>,
    /// True if the struct has a shadow-adjusted target (the target of the
    /// first struct, the parent for a struct that leaves a shadow tree).
    adjusted: bool,
    /// The `relatedTarget` retargeted against this struct; `None` leaves
    /// the event's own.
    related: Option<NodeId>,
    in_shadow: bool,
    root_closed: bool,
    slot_closed: bool,
}

/// How the walk up reached a struct.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Via {
    /// A parent in the same tree.
    Parent,
    /// The assigned slot of a slottable.
    Slot,
    /// The host of a shadow root.
    Host,
}

/// The event's `relatedTarget` retargeted against `against` (DOM
/// "retarget"), if it is a node of a shadow tree; else `None` (the event's
/// own value stands).
fn retarget_related(
    dom: &swb_dom::Document,
    related: Option<NodeId>,
    against: Option<NodeId>,
) -> Option<NodeId> {
    let related = related.filter(|&r| dom.in_shadow_tree(r))?;
    Some(dom.retarget(related, against.unwrap_or(NodeId::DOCUMENT)))
}

/// Steps 5.3 to 5.9 of "dispatch": the event path, stored in the event;
/// the result is the nodes of its structs in order, for the activation
/// target. The walk follows DOM "get the parent" (slots, hosts), marks the
/// structs that leave a shadow tree (they get a shadow-adjusted target),
/// retargets `relatedTarget` for each struct, and ends at a struct whose
/// parent is the retargeted `relatedTarget`. A path that a disabled control
/// cuts ([`is_cut_event`]) ends below it. The walk is iterative and visits
/// each node once.
fn build_path(
    rt: &mut Runtime,
    realm: u32,
    target: Gc<Object>,
    event: Gc<Generic>,
    target_override: Option<Gc<Object>>,
) -> VmResult<Vec<NodeId>> {
    let kind = kind_of(rt, target)?;
    let related_object = super::data(rt, event)?.related_target();
    let related_node = match related_object.map(|o| kind_of(rt, o)) {
        Some(Ok(TargetKind::Node(n))) => Some(n),
        _ => None,
    };
    let mut steps = Vec::with_capacity(16);
    let mut clear = false;
    let want_nodes = super::data(rt, event)?.kind == "click";
    if let TargetKind::Node(node) = kind {
        let data = super::data(rt, event)?;
        let (composed, cut, load) = (data.composed, is_cut_event(data), data.kind == "load");
        let dom = dom(rt)?;
        walk(dom, node, composed, cut, load, related_node, &mut steps);
        // DOM "dispatch" step 5.9: the path stays empty if the target
        // equals its retargeted related target, unless the event's own
        // related target is the target.
        let first_related = steps.first().and_then(|s| s.related).or(related_node);
        if first_related == Some(node) && related_node != Some(node) {
            steps.clear();
        }
        clear = clear_targets(dom, &steps, related_node);
    } else {
        steps.push(Step {
            node: None,
            adjusted: true,
            related: None,
            in_shadow: false,
            root_closed: false,
            slot_closed: false,
        });
    }
    // The nodes are for the activation target of a click.
    let key = crate::state::document_key(rt)?;
    let mut nodes = Vec::new();
    let mut path = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let invocation = match (index, step.node) {
            (0, _) => Target::Object(target),
            (_, Some(node)) => Target::Node(key, node),
            (_, None) => Target::Object(crate::state::window_proxy(rt)?),
        };
        if want_nodes {
            nodes.extend(step.node);
        }
        let adjusted = match (index, step.adjusted) {
            (0, _) => Some(Target::Object(target_override.unwrap_or(target))),
            (_, true) => Some(invocation),
            _ => None,
        };
        let related_target = match step.related {
            Some(n) if related_node == Some(n) => related_object,
            Some(n) => Some(WebState::wrap_node(rt, realm, n)?),
            None => related_object,
        };
        path.push(PathItem {
            target: invocation,
            in_shadow_tree: step.in_shadow,
            shadow_adjusted_target: adjusted,
            related_target,
            root_of_closed_tree: step.root_closed,
            slot_in_closed_tree: step.slot_closed,
        });
    }
    if let TargetKind::Constructed(data) = kind {
        // "Get the parent" of the objects of `IndexedDB`.
        for parent in crate::indexed_db::parents(rt, data) {
            path.push(PathItem {
                target: Target::Object(parent),
                in_shadow_tree: false,
                shadow_adjusted_target: None,
                related_target: None,
                root_of_closed_tree: false,
                slot_in_closed_tree: false,
            });
        }
    }
    let data = super::data_mut(rt, event)?;
    data.path = path;
    data.clear_targets = clear;
    Ok(nodes)
}

/// The structs of the path of an event at `node`, nearest first (the loop
/// of DOM "dispatch" step 5.9); `related` is the event's `relatedTarget` if
/// it is a node of this document.
fn walk(
    dom: &swb_dom::Document,
    node: NodeId,
    composed: bool,
    cut: bool,
    load: bool,
    related: Option<NodeId>,
    steps: &mut Vec<Step>,
) {
    let plain = |node: Option<NodeId>| Step {
        node,
        adjusted: false,
        related: None,
        in_shadow: false,
        root_closed: false,
        slot_closed: false,
    };
    if !dom.has_shadow_trees() {
        // No shadow trees: the parents, then the window.
        steps.push(Step {
            adjusted: true,
            ..plain(Some(node))
        });
        let mut top = node;
        for ancestor in dom.ancestors(node) {
            if cut && is_cut_control(dom, ancestor) {
                return;
            }
            steps.push(plain(Some(ancestor)));
            top = ancestor;
        }
        if !load && top == NodeId::DOCUMENT {
            steps.push(plain(None));
        }
        return;
    }
    let is_closed = |root: NodeId| {
        dom.shadow_root_data(root)
            .is_some_and(|d| d.mode == swb_dom::ShadowRootMode::Closed)
    };
    // The root of the tree of the target, and the root whose host the path
    // enters next: a struct that is that root leaves the shadow tree.
    let target_root = dom.root(node);
    let mut leaving_root = target_root;
    let mut in_shadow = dom.shadow_host(target_root).is_some();
    steps.push(Step {
        node: Some(node),
        adjusted: true,
        related: retarget_related(dom, related, Some(node)),
        in_shadow,
        root_closed: is_closed(node),
        slot_closed: false,
    });
    let mut current = node;
    loop {
        let parent = dom.event_parent(current, composed, target_root);
        let Some(parent) = parent else {
            // "Get the parent" of a document: the window, unless the event
            // is `load` (the document of the window only has a browsing
            // context).
            if !load && current == NodeId::DOCUMENT {
                steps.push(Step {
                    node: None,
                    adjusted: false,
                    related: retarget_related(dom, related, None),
                    in_shadow: false,
                    root_closed: false,
                    slot_closed: false,
                });
            }
            return;
        };
        if cut && is_cut_control(dom, parent) {
            return;
        }
        let via = match dom.parent(current) {
            Some(p) if p == parent => Via::Parent,
            Some(_) => Via::Slot,
            None => Via::Host,
        };
        let mut adjusted = false;
        let mut closed_slot = false;
        match via {
            Via::Parent => {}
            Via::Slot => {
                in_shadow = true;
                closed_slot = is_closed(dom.root(parent));
            }
            Via::Host => {
                // `current` is a shadow root. The struct leaves a shadow
                // tree if that is the tree of the target (or the one that
                // the last such struct moved to).
                adjusted = current == leaving_root;
                let tree_root = dom.root(parent);
                in_shadow = dom.shadow_host(tree_root).is_some();
                if adjusted {
                    leaving_root = tree_root;
                }
            }
        }
        let related_here = retarget_related(dom, related, Some(parent));
        // DOM "dispatch" step 5.9.6: a struct that leaves a shadow tree is
        // not appended, and the path ends, where its parent is the related
        // target.
        if adjusted && related_here.or(related) == Some(parent) {
            return;
        }
        steps.push(Step {
            node: Some(parent),
            adjusted,
            related: related_here,
            in_shadow,
            root_closed: is_closed(parent),
            slot_closed: closed_slot,
        });
        current = parent;
    }
}

/// DOM "dispatch" step 5.11: `target` and `relatedTarget` are cleared after
/// the dispatch if the last struct with a shadow-adjusted target, or its
/// related target, is a node of a shadow tree.
fn clear_targets(dom: &swb_dom::Document, steps: &[Step], related: Option<NodeId>) -> bool {
    let Some(last) = steps.iter().rfind(|s| s.adjusted) else {
        return false;
    };
    if last.in_shadow && last.node.is_some() {
        return true;
    }
    let related = last.related.or(related);
    related.is_some_and(|r| dom.in_shadow_tree(r))
}

/// Steps 5.13 and 5.14 of "dispatch": the capture pass from the end of
/// the path, then the bubble pass from its start.
fn run_phases(rt: &mut Runtime, handle: Gc<Generic>, event: Gc<Object>) -> VmResult<()> {
    // Step 1 of "invoke" for each struct: the shadow-adjusted target of
    // the struct or of the nearest preceding one (found once, not by a
    // scan per struct). The path holds the objects for the dispatch.
    let mut last = None;
    let targets: Vec<Option<Target>> = super::data(rt, handle)?
        .path
        .iter()
        .map(|item| {
            last = item.shadow_adjusted_target.or(last);
            last
        })
        .collect();
    let target = |index: usize| targets.get(index).copied().flatten();
    let len = targets.len();
    for index in (0..len).rev() {
        let at_target = path_item(rt, handle, index)?
            .shadow_adjusted_target
            .is_some();
        super::data_mut(rt, handle)?.phase = if at_target {
            AT_TARGET
        } else {
            CAPTURING_PHASE
        };
        invoke(rt, handle, event, index, target(index), Phase::Capturing)?;
    }
    for index in 0..len {
        let at_target = path_item(rt, handle, index)?
            .shadow_adjusted_target
            .is_some();
        let data = super::data_mut(rt, handle)?;
        if at_target {
            data.phase = AT_TARGET;
        } else {
            if !data.bubbles {
                continue;
            }
            data.phase = BUBBLING_PHASE;
        }
        invoke(rt, handle, event, index, target(index), Phase::Bubbling)?;
    }
    Ok(())
}

/// A struct of the event's path.
fn path_item(rt: &Runtime, handle: Gc<Generic>, index: usize) -> VmResult<PathItem> {
    super::data(rt, handle)?
        .path
        .get(index)
        .copied()
        .ok_or(VmError::type_error(
            "the event path changed during the dispatch",
        ))
}

/// The pass of "invoke".
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Capturing,
    Bubbling,
}

/// DOM "invoke" for the struct at `index` of the path; `target` is the
/// result of its step 1.
fn invoke(
    rt: &mut Runtime,
    handle: Gc<Generic>,
    event: Gc<Object>,
    index: usize,
    target: Option<Target>,
    phase: Phase,
) -> VmResult<()> {
    let item = path_item(rt, handle, index)?;
    let data = super::data_mut(rt, handle)?;
    data.target = target;
    data.set_related_target(item.related_target);
    if data.stop_propagation {
        return Ok(());
    }
    data.current_target = Some(item.target);
    let kind = data.kind.clone();
    // A node of the document keeps its wrapper unmade until a listener or a
    // script needs it, except one that a listener has moved to another
    // document: its wrapper then decides the document of the call.
    let target = match item.target {
        Target::Node(key, node)
            if crate::state::document_key(rt)? != key || crate::state::node_moved(rt, node)? =>
        {
            Target::Object(item.target.object(rt)?)
        }
        other => other,
    };
    match target {
        Target::Object(object) => {
            let entered = crate::state::enter_object(rt, object)?;
            let result = (|| {
                let target_kind = kind_of(rt, object)?;
                super::handlers::sync(rt, target_kind)?;
                let listeners = listeners_of(rt, target_kind, &kind)?;
                let current = Current {
                    object,
                    in_shadow_tree: item.in_shadow_tree,
                };
                inner_invoke(
                    rt,
                    handle,
                    event,
                    &listeners,
                    phase,
                    current,
                    target_kind,
                    &kind,
                )
            })();
            crate::state::leave(rt, entered);
            result
        }
        Target::Node(_, node) => {
            let target_kind = TargetKind::Node(node);
            super::handlers::sync(rt, target_kind)?;
            let listeners = listeners_of(rt, target_kind, &kind)?;
            if listeners.is_empty() {
                return Ok(());
            }
            let current = Current {
                object: item.target.object(rt)?,
                in_shadow_tree: item.in_shadow_tree,
            };
            inner_invoke(
                rt,
                handle,
                event,
                &listeners,
                phase,
                current,
                target_kind,
                &kind,
            )
        }
    }
}

/// The current target of an invocation: its object and whether its tree is a
/// shadow tree.
#[derive(Clone, Copy)]
struct Current {
    object: Gc<Object>,
    in_shadow_tree: bool,
}

/// DOM "inner invoke".
#[allow(
    clippy::too_many_arguments,
    reason = "the arguments of the specification's steps"
)]
fn inner_invoke(
    rt: &mut Runtime,
    handle: Gc<Generic>,
    event: Gc<Object>,
    listeners: &[Rc<Listener>],
    phase: Phase,
    item: Current,
    target: TargetKind,
    kind: &str,
) -> VmResult<()> {
    for listener in listeners {
        if listener.removed.get()
            || (phase == Phase::Capturing && !listener.capture)
            || (phase == Phase::Bubbling && listener.capture)
        {
            continue;
        }
        if listener.once {
            super::target::remove(rt, target, |list| list.remove_listener(kind, listener))?;
        }
        // Steps 6 to 9: the current event of the window of the callback's
        // realm (measured: `window.event` of the function's window), the
        // passive flag.
        let window = crate::state::document_of_function(rt, listener.callback)?;
        let current_event = crate::state::current_event_of(rt, window)?;
        if !item.in_shadow_tree {
            crate::state::set_current_event_of(rt, window, Some(event))?;
        }
        super::data_mut(rt, handle)?.in_passive_listener = listener.passive;
        b::keep(rt, Value::Object(listener.callback));
        let result = match listener.handler {
            Some(name) => super::handlers::call(rt, target, name, event, handle, item.object),
            None => call_listener(rt, listener.callback, item.object, event, kind),
        };
        super::data_mut(rt, handle)?.in_passive_listener = false;
        crate::state::set_current_event_of(rt, window, current_event)?;
        result?;
        // HTML "clean up after running a callback" (for the engine's
        // events; a no-op while script runs).
        crate::event_loop::after_listener(rt)?;
        if super::data(rt, handle)?.stop_immediate_propagation {
            break;
        }
    }
    Ok(())
}

/// Step 11 of "inner invoke": "call a user object's operation" (Web IDL
/// §3.11) with `handleEvent`, `this` = the current target for a function.
/// An exception is reported and the call returns `Ok`; a termination or an
/// engine error goes up.
fn call_listener(
    rt: &mut Runtime,
    callback: Gc<Object>,
    current_target: Gc<Object>,
    event: Gc<Object>,
    kind: &str,
) -> VmResult<()> {
    let args = [Value::Object(event)];
    let mut function = callback;
    let result = if rt.callable(callback.into())? {
        rt.call_function(callback.into(), current_target.into(), &args)
    } else {
        let key = rt.key_from_str("handleEvent")?;
        let method = match rt.get_key(callback.into(), key) {
            Ok(method) => method,
            Err(error) => {
                note_throw(rt, event)?;
                return report_vm_error(rt, kind, error);
            }
        };
        if !rt.callable(method)? {
            note_throw(rt, event)?;
            let error = VmError::type_error("The provided callback is not callable.");
            return report_vm_error(rt, kind, error);
        }
        if let Value::Object(method) = method {
            function = method;
        }
        rt.call_function(method, callback.into(), &args)
    };
    match result {
        Ok(_) => Ok(()),
        Err(ScriptError::Terminated(termination)) => Err(VmError::Terminated(termination)),
        Err(ScriptError::Internal(error)) => Err(VmError::Internal(error)),
        Err(error) => {
            note_throw(rt, event)?;
            let name = listener_name(kind);
            crate::errors::report_callback(rt, function, &crate::errors::Site::named(&name), &error)
        }
    }
}

/// Reports an exception that is not of a call (the lookup of
/// `handleEvent`) to the console only: Chromium fires no `error` event for
/// it (measured; HTML would). A termination or an engine error goes up.
fn report_vm_error(rt: &mut Runtime, kind: &str, error: VmError) -> VmResult<()> {
    let value = match error {
        VmError::Throw(value) => value,
        VmError::Raise { kind, message } => Value::Object(rt.new_error(kind, &message)?),
        other => return Err(other),
    };
    b::keep(rt, value);
    let text = format!("Uncaught {}", crate::runtime::thrown_value_text(rt, value));
    crate::runtime::report_line(rt, &listener_name(kind), &text);
    Ok(())
}

/// The name of a listener in the log.
fn listener_name(kind: &str) -> String {
    format!("a listener of '{kind}'")
}

/// `composedPath()` (DOM §2.2) of a path with the current target.
pub(crate) fn composed_path(path: &[PathItem], current_target: Option<Target>) -> Vec<Target> {
    let Some(current_target) = current_target else {
        return Vec::new();
    };
    if path.is_empty() {
        return Vec::new();
    }
    let mut current_index = 0;
    let mut current_hidden_level = 0_i32;
    for (index, item) in path.iter().enumerate().rev() {
        if item.root_of_closed_tree {
            current_hidden_level += 1;
        }
        if item.target == current_target {
            current_index = index;
            break;
        }
        if item.slot_in_closed_tree {
            current_hidden_level -= 1;
        }
    }
    let mut before = Vec::new();
    let (mut level, mut max_level) = (current_hidden_level, current_hidden_level);
    for item in path[..current_index].iter().rev() {
        if item.root_of_closed_tree {
            level += 1;
        }
        if level <= max_level {
            before.push(item.target);
        }
        if item.slot_in_closed_tree {
            level -= 1;
            max_level = max_level.min(level);
        }
    }
    before.reverse();
    let mut composed = before;
    composed.push(current_target);
    let (mut level, mut max_level) = (current_hidden_level, current_hidden_level);
    for item in path.iter().skip(current_index + 1) {
        if item.slot_in_closed_tree {
            level += 1;
        }
        if level <= max_level {
            composed.push(item.target);
        }
        if item.root_of_closed_tree {
            level -= 1;
            max_level = max_level.min(level);
        }
    }
    composed
}
