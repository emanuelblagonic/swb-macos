//! The events of the selection of text controls: `select` and
//! `selectionchange` (HTML §4.10.5.5 "Common input element APIs", and
//! the Selection API,
//! <https://w3c.github.io/selection-api/#selectionchange-event>).
//!
//! Measured in Chromium 148 (`tools/probes/web-forms-selection.json`,
//! `sel-events`, `sel-user` and the cases that follow them):
//!
//! - Both are plain `Event`s fired at the control; both bubble (measured:
//!   `select` too, although HTML says it does not), neither can be
//!   canceled.
//! - A script's change of the selection (`select()`, `setSelectionRange()`,
//!   the setters of `selectionStart`, `selectionEnd` and
//!   `selectionDirection`) queues `selectionchange` and `select` for a task
//!   after the script, in that order, if the selection (start, end or
//!   direction) changed; a call that changes nothing queues nothing. Two
//!   calls in a task queue one `selectionchange` and two `select` events.
//!   `setRangeText()` queues `selectionchange` always and `select` if the
//!   selection changed; a write of `value` queues `selectionchange` if the
//!   caret moved. A control that is not in the document gets none.
//! - A text control that gets the focus while another control (or none)
//!   owns the selection of the document gets `selectionchange` (the
//!   focus moves the selection into it); `blur()` does not give up the
//!   ownership, so a focus right after it queues nothing.
//! - The user's selection fires `select` at once, when the new selection
//!   is not empty (Shift and arrow keys, Ctrl+A, a double or triple click,
//!   a drag), and queues `selectionchange`. Typing, deleting and moving the
//!   caret queue `selectionchange` only.
//! - The events wait in one queue and one task delivers them; a change
//!   that is already waiting for the same control adds no second
//!   `selectionchange`.
//!
//! Departure: the order of the two events for `select()` on an unfocused
//! control varies in Chromium (it was `select`, `selectionchange` once
//! when another control had the focus and the selection had been set
//! before); swb always fires `selectionchange` first for a script.
//!
//! The document's `selectionchange` (M10 sub-feature 9b-2, ADR 0039 section
//! 3) waits in the same queue, under the document node: a plain `Event`
//! that does not bubble, queued at the first change of the document's
//! selection after the last event, so that later changes add nothing (the
//! document's "has scheduled selectionchange event" flag). The text control
//! that owns the document's selection is part of the selection's state in
//! the arena (`swb_dom::SelectionState::control`).

use std::collections::HashSet;

use swb_dom::NodeId;
use swb_js::{Runtime, ScriptError, VmResult};

use crate::event_loop::{Task, queue_task};
use crate::events::{DispatchTarget, TrustedEvent, fire_trusted};
use crate::host::SelectionKey;
use crate::state::{dom, dom_mut, engine_mut, state, state_mut};

/// The most events that wait for the task: a loop of calls cannot grow
/// the queue without end.
const MAX_PENDING: usize = 4096;

/// The events that wait.
#[derive(Debug, Default)]
pub(crate) struct SelectionEvents {
    /// The events in the order of queuing: the control (or the document
    /// node) and whether it is `select` (else `selectionchange`).
    pending: Vec<(NodeId, bool)>,
    /// The nodes with a `selectionchange` in `pending`.
    changes: HashSet<NodeId>,
    /// True while the task is queued.
    queued: bool,
}

impl SelectionEvents {
    /// The nodes that wait for an event.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = NodeId> {
        self.pending.iter().map(|(node, _)| *node)
    }

    /// The controls among `pairs` (old id, new id) went to another document:
    /// their events go.
    pub(crate) fn forget(&mut self, pairs: &[(NodeId, NodeId)]) {
        if self.pending.is_empty() {
            return;
        }
        let gone: HashSet<NodeId> = pairs.iter().map(|&(old, _)| old).collect();
        self.pending.retain(|(node, _)| !gone.contains(node));
        self.changes.retain(|node| !gone.contains(node));
    }
}

/// The text control that owns the document's selection, if it is still in
/// the document.
pub(crate) fn owner(rt: &Runtime) -> VmResult<Option<NodeId>> {
    let dom = dom(rt)?;
    Ok(dom
        .selection()
        .and_then(|s| s.control)
        .filter(|&c| dom.is_connected(c)))
}

/// The document's selection changed (a `Selection` method, a script's
/// change of its range, a user's gesture): queues `selectionchange` at the
/// document unless one waits.
pub(crate) fn document_changed(rt: &mut Runtime) -> VmResult<()> {
    crate::range::watch_selection(rt)?;
    push(rt, NodeId::DOCUMENT, false)
}

/// Queues `selectionchange` at the document if the arena reports a change of
/// the selection since the last look.
pub(crate) fn note_document_change(rt: &mut Runtime) -> VmResult<()> {
    if dom_mut(rt)?.take_selection_changed() {
        document_changed(rt)?;
    }
    Ok(())
}

/// Queues one event for the control.
fn push(rt: &mut Runtime, node: NodeId, select: bool) -> VmResult<()> {
    let connected = dom(rt)?.is_connected(node);
    let events = &mut state_mut(rt)?.doc.selection_events;
    // The document's event is one at most (coalesced below), so it does not
    // count against the bound: a queue full of `select` events keeps it.
    if !connected || (events.pending.len() >= MAX_PENDING && node != NodeId::DOCUMENT) {
        return Ok(());
    }
    if !select && !events.changes.insert(node) {
        return Ok(());
    }
    events.pending.push((node, select));
    if !events.queued {
        events.queued = true;
        queue_task(rt, Task::SelectionEvents)?;
    }
    Ok(())
}

/// The key of the selection of the control, if it has one. With `sync`
/// the state of the control is made current first.
pub(crate) fn key(rt: &mut Runtime, node: NodeId, sync: bool) -> VmResult<Option<SelectionKey>> {
    Ok(engine_mut(rt)?.control_selection_key(node, sync))
}

/// A script changed the selection of the control (or its value):
/// `before` is the key from before the call. `select` says whether the
/// call is one that fires `select` when the selection changes; `always`
/// that `selectionchange` follows although the selection stayed
/// (`setRangeText`).
pub(crate) fn script_changed(
    rt: &mut Runtime,
    node: NodeId,
    before: Option<SelectionKey>,
    select: bool,
    always: bool,
) -> VmResult<()> {
    // A value write does not make the state current (`select` and
    // `always` are false then): without a state before, there is nothing
    // to compare.
    let sync = select || always;
    if before.is_none() && !sync {
        return Ok(());
    }
    let after = key(rt, node, sync)?;
    if after.is_none() {
        return Ok(());
    }
    let changed = before != after;
    // A change of the focused control's selection takes the document's
    // selection back from a script's (measured, `control-script-selection`).
    if changed && crate::html::focus::focused(rt)? == Some(node) && owner(rt)? != Some(node) {
        dom_mut(rt)?.set_selection_control(node);
    }
    if changed || always {
        push(rt, node, false)?;
    }
    if changed && select {
        push(rt, node, true)?;
    }
    Ok(())
}

/// The text control `node` got the focus: if the selection of the document
/// was somewhere else, it moves into the control (a `selectionchange`).
pub(crate) fn focused(rt: &mut Runtime, node: NodeId) -> VmResult<()> {
    if key(rt, node, true)?.is_none() {
        return Ok(());
    }
    if owner(rt)? == Some(node) {
        return Ok(());
    }
    dom_mut(rt)?.set_selection_control(node);
    push(rt, node, false)
}

/// The user's selection in the focused text control `node` changed:
/// `select` fires now if `select`; `selectionchange` follows in a task.
pub(crate) fn user_changed(rt: &mut Runtime, node: NodeId, select: bool) -> VmResult<()> {
    // The events exist for the types with the selection API only.
    if key(rt, node, false)?.is_none() {
        return Ok(());
    }
    dom_mut(rt)?.set_selection_control(node);
    if select {
        let mut event = TrustedEvent::new("select");
        event.bubbles = true;
        fire_trusted(rt, DispatchTarget::Node(node), &event)?;
    }
    push(rt, node, false)
}

/// The task: fires the waiting events in order. Controls that left the
/// document since get none.
pub(crate) fn deliver(rt: &mut Runtime) -> Result<(), ScriptError> {
    let pending = {
        let events = &mut state_mut(rt)
            .map_err(crate::runtime::task_error)?
            .doc
            .selection_events;
        events.queued = false;
        events.changes.clear();
        std::mem::take(&mut events.pending)
    };
    for (node, select) in pending {
        let connected = state(rt)
            .and_then(|_| dom(rt))
            .map_err(crate::runtime::task_error)?
            .is_connected(node);
        if !connected {
            continue;
        }
        let mut event = TrustedEvent::new(if select { "select" } else { "selectionchange" });
        // The document's event does not bubble (measured).
        event.bubbles = node != NodeId::DOCUMENT;
        fire_trusted(rt, DispatchTarget::Node(node), &event).map_err(crate::runtime::task_error)?;
    }
    Ok(())
}
