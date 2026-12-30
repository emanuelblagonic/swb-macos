//! The `ready` and `finished` promises of an `Animation` (Web Animations 1
//! §4.4.13 to §4.4.15) and its finish notification.
//!
//! A wrapper keeps its current promises, made at the first read. A pending
//! one puts the wrapper on the waiting list ([`super::AnimationObjects`]);
//! [`settle_promises`] settles them from the state of the records: at the
//! step "update animations and send events" of the rendering update (before
//! its microtask checkpoint) and after each command of a script. `ready`
//! resolves when no play or pause is pending, `finished` with the finish
//! notification; an animation whose record went (a cancel by a style change)
//! and `cancel()` reject both with an `AbortError` marked as handled, and
//! the next read makes new ones.
//!
//! The finish notification (§4.4.15 "finish notification steps") of an
//! animation that a command of a script finished runs in a microtask: a
//! script that seeks to the end and back in one task sees no `finish`.
//! `finish()` runs it at once, and an update of the timeline too.

use swb_js::{Gc, Object, ReactionKind, Runtime, Value, VmError, VmResult};
use swb_style::animation::AnimationPlayState;

use super::{data, data_mut};
use crate::bindings::{self as b, Cx, Platform};
use crate::generated as g;
use crate::state::{engine_mut, state_mut};
use crate::{AnimationCommand, AnimationState};

/// Which promise of an animation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Ready,
    Finished,
}

/// The id and the current promise `which` of the animation wrapper
/// `object`.
fn promise_of(
    rt: &Runtime,
    object: Gc<Object>,
    which: Which,
) -> VmResult<(u64, Option<Gc<Object>>)> {
    let animation = data(rt, object)?;
    let promise = match which {
        Which::Ready => animation.ready,
        Which::Finished => animation.finished,
    };
    Ok((animation.id, promise))
}

/// Replaces the current promise `which` of the animation wrapper `object`.
fn set_promise(
    rt: &mut Runtime,
    object: Gc<Object>,
    which: Which,
    promise: Option<Gc<Object>>,
) -> VmResult<()> {
    let animation = data_mut(rt, object)?;
    match which {
        Which::Ready => animation.ready = promise,
        Which::Finished => animation.finished = promise,
    }
    Ok(())
}

/// True if `promise` is pending.
fn is_pending(rt: &Runtime, promise: Gc<Object>) -> bool {
    matches!(
        rt.promise_settlement(promise.into()),
        Some((swb_js::PromiseStatus::Pending, _))
    )
}

/// True if the promise `which` of an animation in `state` (`None` when the
/// record went) is settled (resolved): `ready` when no play or pause is
/// pending (also of an idle animation), `finished` after the finish
/// notification.
fn resolved_in(which: Which, state: Option<AnimationState>) -> bool {
    let Some(state) = state else {
        return false;
    };
    match which {
        Which::Ready => !state.pending,
        Which::Finished => state.play_state == AnimationPlayState::Finished && state.notified,
    }
}

/// Rejects `promise` with an `AbortError` and marks it as handled ("cancel
/// an animation"): no `unhandledrejection` follows.
fn reject_aborted(rt: &mut Runtime, promise: Gc<Object>) -> VmResult<()> {
    let realm = crate::state::doc_realm(rt)?;
    let error = b::dom_exception::create(
        rt,
        realm,
        g::DOM_EXCEPTION,
        "AbortError",
        "The user aborted a request.",
    )?;
    rt.mark_promise_handled(promise);
    rt.reject_pending_promise(promise, error.into())
}

/// Settles the pending promises of the animation wrapper `object` from
/// `state`; a record that went (`None`) was cancelled, which rejects them
/// and drops them (the next read makes new ones). Returns true if a
/// promise still waits (and the animation is not idle: an idle animation's
/// `finished` waits for a `play()`, which adds it to the list again).
fn settle_wrapper(
    rt: &mut Runtime,
    object: Gc<Object>,
    state: Option<AnimationState>,
) -> VmResult<bool> {
    let mut waits = false;
    for which in [Which::Ready, Which::Finished] {
        let (_, promise) = promise_of(rt, object, which)?;
        let Some(promise) = promise.filter(|&p| is_pending(rt, p)) else {
            continue;
        };
        if state.is_none() {
            reject_aborted(rt, promise)?;
            set_promise(rt, object, which, None)?;
        } else if resolved_in(which, state) {
            rt.resolve_pending_promise(promise, object.into())?;
        } else {
            waits = true;
        }
    }
    Ok(waits && state.is_some_and(|s| s.play_state != AnimationPlayState::Idle))
}

/// The state of the animation `id`.
fn state_of(rt: &mut Runtime, id: u64) -> VmResult<Option<AnimationState>> {
    let states = engine_mut(rt)?.animation_states(&[id]);
    Ok(states.first().copied().flatten())
}

/// Settles the promises of the animation wrapper `object` (id `id`) now
/// and keeps it on the waiting list while one waits.
fn refresh(
    rt: &mut Runtime,
    object: Gc<Object>,
    id: u64,
    state: Option<AnimationState>,
) -> VmResult<()> {
    let waits = settle_wrapper(rt, object, state)?;
    let objects = &mut state_mut(rt)?.doc.animations;
    if waits {
        objects.waiting.insert(id, object);
    } else {
        objects.waiting.remove(&id);
    }
    Ok(())
}

/// Settles the `ready` and `finished` promises of the animations that
/// wait (the step "update animations and send events", before its
/// microtask checkpoint).
pub(super) fn settle_promises(rt: &mut Runtime, epoch: u64) -> VmResult<()> {
    state_mut(rt)?.doc.animations.settled_epoch = Some(epoch);
    let waiting: Vec<(u64, Gc<Object>)> = state_mut(rt)?
        .doc
        .animations
        .waiting
        .iter()
        .map(|(id, object)| (*id, *object))
        .collect();
    if waiting.is_empty() {
        return Ok(());
    }
    let ids: Vec<u64> = waiting.iter().map(|(id, _)| *id).collect();
    let states = engine_mut(rt)?.animation_states(&ids);
    let mut done = Vec::new();
    for ((id, object), state) in waiting.into_iter().zip(states) {
        if !settle_wrapper(rt, object, state)? {
            done.push(id);
        }
    }
    let objects = &mut state_mut(rt)?.doc.animations;
    for id in done {
        objects.waiting.remove(&id);
    }
    Ok(())
}

/// Settles what the animations `ids` that went to rest settled: they leave
/// the waiting list.
pub(super) fn settle_rested(rt: &mut Runtime, ids: &[u64]) -> VmResult<()> {
    if state_mut(rt)?.doc.animations.waiting.is_empty() {
        return Ok(());
    }
    for &id in ids {
        let waiting = state_mut(rt)?.doc.animations.waiting.get(&id).copied();
        if let Some(object) = waiting {
            let state = state_of(rt, id)?;
            settle_wrapper(rt, object, state)?;
        }
    }
    Ok(())
}

/// The current promise `which` of the animation `this`: the stored one
/// while it is pending, or resolved and still right for the state; else a
/// new one, resolved at once if the state says so.
pub(super) fn current_promise(
    cx: &mut Cx<'_>,
    this: Platform,
    which: Which,
) -> b::Result<Gc<Object>> {
    let object = this.object;
    let (id, stored) = promise_of(cx.rt, object, which)?;
    let state = state_of(cx.rt, id)?;
    if let Some(promise) = stored
        && (is_pending(cx.rt, promise) || resolved_in(which, state))
    {
        return Ok(promise);
    }
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    set_promise(cx.rt, object, which, Some(promise))?;
    if resolved_in(which, state) {
        cx.rt.resolve_pending_promise(promise, object.into())?;
    } else if state.is_some_and(|s| s.play_state != AnimationPlayState::Idle) {
        state_mut(cx.rt)?.doc.animations.waiting.insert(id, object);
    }
    Ok(promise)
}

/// After a command of a script: settles the promises of the animation
/// `object` (id `id`) that the command settled (`finish()`, a seek or a new
/// start time end a pending task), keeps the wrapper while its animation is
/// alive, and queues the finish notification.
pub(super) fn after_command(rt: &mut Runtime, object: Gc<Object>, id: u64) -> VmResult<()> {
    let state = state_of(rt, id)?;
    let Some(now) = state else {
        return refresh(rt, object, id, None);
    };
    state_mut(rt)?.doc.animations.wrappers.insert(id, object);
    refresh(rt, object, id, state)?;
    if now.play_state == AnimationPlayState::Finished && !now.notified {
        let realm = crate::state::doc_realm(rt)?;
        crate::streams::queue_microtask(rt, realm, notify_finished, object.into())?;
    }
    Ok(())
}

/// The microtask of [`after_command`]: the finish notification, if the
/// animation is still finished.
fn notify_finished(
    rt: &mut Runtime,
    animation: Value,
    _kind: ReactionKind,
    _value: Value,
) -> VmResult<Value> {
    let Value::Object(object) = animation else {
        return Ok(Value::Undefined);
    };
    let entered = crate::state::enter_object(rt, object)?;
    let result = (|| {
        let id = data(rt, object)?.id;
        // Never an error for this command.
        let _ = engine_mut(rt)?.animation_command(id, AnimationCommand::NotifyFinished);
        let state = state_of(rt, id)?;
        if state.is_some() {
            refresh(rt, object, id, state)?;
        }
        Ok::<(), VmError>(())
    })();
    crate::state::leave(rt, entered);
    result.map(|()| Value::Undefined)
}

/// `cancel()`: the record goes idle; a pending `ready` and a pending
/// `finished` are rejected with an `AbortError`, marked as handled. The
/// `finished` is dropped, and the next read makes a pending one. A resolved
/// `ready` stays; one that was pending has a pending one after it (measured
/// in Chromium 148; Web Animations would resolve it).
pub(super) fn cancel_promises(rt: &mut Runtime, object: Gc<Object>, id: u64) -> VmResult<()> {
    for which in [Which::Ready, Which::Finished] {
        let (_, promise) = promise_of(rt, object, which)?;
        if let Some(promise) = promise {
            let pending = is_pending(rt, promise);
            if pending {
                reject_aborted(rt, promise)?;
            }
            let next = match which {
                Which::Ready if pending => {
                    let realm = crate::state::doc_realm(rt)?;
                    Some(rt.new_pending_promise(realm)?)
                }
                Which::Ready => Some(promise),
                Which::Finished => None,
            };
            set_promise(rt, object, which, next)?;
        }
    }
    state_mut(rt)?.doc.animations.waiting.remove(&id);
    Ok(())
}
