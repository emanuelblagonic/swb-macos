//! The Pointer Lock API for scripts (<https://www.w3.org/TR/pointerlock-2/>;
//! ADR 0062): `Element.requestPointerLock()`, `Document.exitPointerLock()`,
//! `pointerLockElement`, and the delivery of the promises and of the
//! `pointerlockchange` and `pointerlockerror` events.
//!
//! The state is the engine's (`EngineHost::pointer_lock_element`): a call
//! here asks the host ([`EngineHost::pointer_lock_request`](crate::EngineHost)),
//! which checks the request and queues it. The promises live here by the
//! engine's number (`DocState::pointer_lock`); the engine settles them in a
//! task of their own ([`ScriptRuntime::pointer_lock_settle`]) and fires the
//! events in the next task ([`ScriptRuntime::pointer_lock_events`]), so that
//! a `then` callback of the promise runs first (measured in Chromium 148 with
//! `tools/probes/pointer-lock.json`: the promise resolves before
//! `pointerlockchange`). Both events are plain `Event`s at the document that
//! do not bubble.

use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, Value, VmResult};

use crate::bindings::{self as b, Cx};
use crate::events::{DispatchTarget, TrustedEvent};
use crate::generated as g;
use crate::host::{PointerLockCall, PointerLockFire, PointerLockRejection, PointerLockSettle};
use crate::runtime::ScriptRuntime;
use crate::state::{dom, engine, engine_mut, state_mut};

impl ScriptRuntime {
    /// Settles the pointer lock promises of `settles` (one task): resolves
    /// them with `undefined`, or rejects them with a `DOMException`. A number
    /// without a promise is skipped.
    pub fn pointer_lock_settle(&mut self, settles: &[PointerLockSettle]) {
        let _ = self.task("a pointer lock promise", |rt| {
            settle(rt, settles).map_err(crate::runtime::task_error)
        });
    }

    /// Fires the pointer lock events of `events`, in order (one task each).
    pub fn pointer_lock_events(&mut self, events: &[PointerLockFire]) {
        for event in events {
            let _ = self.task("a pointer lock event", |rt| {
                fire(rt, *event).map_err(crate::runtime::task_error)
            });
        }
    }
}

/// The name and Chromium's message of a rejection (Chromium 148 for the
/// first three; the others are not measured, see [`PointerLockRejection`]).
fn exception(why: PointerLockRejection) -> (&'static str, &'static str) {
    match why {
        PointerLockRejection::NotConnected => (
            "WrongDocumentError",
            "Failed to execute 'requestPointerLock' on 'Element': Target Element removed from DOM",
        ),
        PointerLockRejection::Pending => (
            "InUseAttributeError",
            "Failed to execute 'requestPointerLock' on 'Element': Pointer lock pending.",
        ),
        PointerLockRejection::Unsupported => (
            "NotSupportedError",
            "The options asked for in this request are not supported on this platform.",
        ),
        PointerLockRejection::InFrame => (
            "NotSupportedError",
            "Failed to execute 'requestPointerLock' on 'Element': Pointer lock is not supported in a frame.",
        ),
        PointerLockRejection::NeedsGesture => (
            "NotAllowedError",
            "Failed to execute 'requestPointerLock' on 'Element': A user gesture is required after the user exited the lock.",
        ),
        PointerLockRejection::NotFocused => (
            "WrongDocumentError",
            "Failed to execute 'requestPointerLock' on 'Element': The window does not have the focus.",
        ),
        PointerLockRejection::EndedBeforeGrant => (
            "SecurityError",
            "The user has exited the lock before this request was completed.",
        ),
        PointerLockRejection::Refused => (
            "SecurityError",
            "Failed to execute 'requestPointerLock' on 'Element': The pointer lock was not granted.",
        ),
    }
}

fn error_value(rt: &mut Runtime, realm: u32, why: PointerLockRejection) -> VmResult<Value> {
    let (name, message) = exception(why);
    Ok(b::dom_exception::create(rt, realm, g::DOM_EXCEPTION, name, message)?.into())
}

fn settle(rt: &mut Runtime, settles: &[PointerLockSettle]) -> VmResult<()> {
    for one in settles {
        let Some((promise, realm)) = state_mut(rt)?.doc.pointer_lock.remove(&one.id) else {
            continue;
        };
        match one.rejection {
            None => rt.resolve_pending_promise(promise, Value::Undefined)?,
            Some(why) => {
                let error = error_value(rt, realm, why)?;
                rt.reject_pending_promise(promise, error)?;
            }
        }
    }
    Ok(())
}

fn fire(rt: &mut Runtime, event: PointerLockFire) -> VmResult<()> {
    let name = if event.error {
        "pointerlockerror"
    } else {
        "pointerlockchange"
    };
    // A plain `Event` at the document: not bubbling, not cancelable, not
    // composed (measured).
    let trusted = TrustedEvent::new(name);
    crate::scripts::fire(rt, DispatchTarget::Node(NodeId::DOCUMENT), &trusted).map(drop)
}

/// A promise that is rejected already.
fn rejected(cx: &mut Cx<'_>, why: PointerLockRejection) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    let error = error_value(cx.rt, realm, why)?;
    cx.rt.reject_pending_promise(promise, error)?;
    Ok(promise)
}

/// `Element.requestPointerLock(options)`.
/// <https://www.w3.org/TR/pointerlock-2/#dom-element-requestpointerlock>
pub(crate) fn request_pointer_lock(
    cx: &mut Cx<'_>,
    node: NodeId,
    options: &g::types::PointerLockOptions,
) -> b::Result<Gc<Object>> {
    let now = state_mut(cx.rt)?.doc.clock.page_now();
    let call = match engine_mut(cx.rt)?.pointer_lock_request(node, options.unadjusted_movement, now)
    {
        Ok(call) => call,
        Err(why) => return rejected(cx, why),
    };
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    match call {
        PointerLockCall::Pending(id) => {
            state_mut(cx.rt)?
                .doc
                .pointer_lock
                .insert(id, (promise, realm));
        }
        PointerLockCall::Resolved => cx.rt.resolve_pending_promise(promise, Value::Undefined)?,
    }
    Ok(promise)
}

/// `Document.exitPointerLock()`.
/// <https://www.w3.org/TR/pointerlock-2/#dom-document-exitpointerlock>
pub(crate) fn exit_pointer_lock(cx: &mut Cx<'_>) -> b::Result<()> {
    engine_mut(cx.rt)?.pointer_lock_exit();
    Ok(())
}

/// `pointerLockElement` of the document or shadow root `root`: the locked
/// element, retargeted against `root`, if it is in `root`'s tree (the
/// shadow host rule of `DocumentOrShadowRoot`, as for `fullscreenElement`;
/// measured: null at once after the element left the document). A document
/// other than the window's has none.
pub(crate) fn pointer_lock_element(cx: &Cx<'_>, root: NodeId) -> b::Result<Option<NodeId>> {
    let dom = dom(cx.rt)?;
    let Some(locked) = engine(cx.rt)?.pointer_lock_element() else {
        return Ok(None);
    };
    if dom.get(locked).is_none() || !dom.is_connected(locked) {
        return Ok(None);
    }
    let candidate = dom.retarget(locked, root);
    Ok((dom.root(candidate) == root).then_some(candidate))
}
