//! The edits of the user in editable content, with their events (Input
//! Events Level 2, <https://w3c.github.io/input-events/>, UI Events §5.6 and
//! §5.7).
//!
//! The order of Chromium (measured): `beforeinput` at the editing host;
//! `textInput` for inserted text; the change of the document and of the
//! selection; `input`; then the microtasks (`MutationObserver`), and
//! `selectionchange` in a task. Editors depend on it: they cancel
//! `beforeinput`, or they read the changed document in a mutation observer.
//! An edit whose `beforeinput` or `textInput` is canceled does nothing. A
//! listener can change the document and the selection: the edit works on what
//! is there after it, and does nothing if that is not editable.

use swb_dom::NodeId;
use swb_js::{Runtime, VmResult};

use super::{EditKind, EditOutcome};
use crate::bindings::ce;
use crate::events::{
    DispatchTarget, EventInterface, TrustedEvent, UserEvent, UserKind, fire_trusted,
};
use crate::html::selection_events::note_document_change;
use crate::runtime::with_listener_checkpoints;
use crate::state::{dom, engine_mut};

/// An edit that the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserEdit {
    /// The edit.
    pub kind: EditKind,
    /// The text, for the edits that insert some.
    pub text: String,
}

impl UserEdit {
    /// An edit without markup.
    pub fn new(kind: EditKind, text: &str) -> UserEdit {
        UserEdit {
            kind,
            text: text.to_owned(),
        }
    }
}

/// Dispatches a trusted event of the user: with a microtask checkpoint after
/// each listener.
fn dispatch(rt: &mut Runtime, target: NodeId, event: &TrustedEvent) -> VmResult<bool> {
    with_listener_checkpoints(rt, |rt| {
        fire_trusted(rt, DispatchTarget::Node(target), event)
    })
}

/// A trusted event of the interface of `user`.
fn event_of(kind: &str, cancelable: bool, user: UserEvent) -> TrustedEvent {
    let mut event = TrustedEvent::new(kind);
    event.bubbles = true;
    event.cancelable = cancelable;
    event.composed = true;
    event.interface = EventInterface::User(Box::new(user));
    event
}

/// `beforeinput` or `input` for an edit.
struct InputEvent<'a> {
    kind: EditKind,
    data: Option<&'a str>,
}

impl InputEvent<'_> {
    fn user_event(&self) -> UserEvent {
        UserEvent {
            kind: UserKind::Input,
            input_type: self.kind.input_type().to_owned(),
            data: self.data.map(str::to_owned),
            ..UserEvent::default()
        }
    }

    /// `beforeinput`; false if it was canceled.
    fn before(&self, rt: &mut Runtime, at: NodeId) -> VmResult<bool> {
        let mut user = self.user_event();
        user.ranges = engine_mut(rt)?.edit_ranges(self.kind);
        dispatch(rt, at, &event_of("beforeinput", true, user))
    }

    fn after(&self, rt: &mut Runtime, at: NodeId) -> VmResult<()> {
        if dom(rt)?.is_connected(at) {
            dispatch(rt, at, &event_of("input", false, self.user_event()))?;
        }
        Ok(())
    }
}

/// `textInput` (UI Events, "Legacy `TextEvent` events"); false if it was
/// canceled.
fn text_input(rt: &mut Runtime, at: NodeId, data: &str) -> VmResult<bool> {
    if !dom(rt)?.is_connected(at) {
        return Ok(true);
    }
    let user = UserEvent {
        kind: UserKind::Text,
        data: Some(data.to_owned()),
        ..UserEvent::default()
    };
    dispatch(rt, at, &event_of("textInput", true, user))
}

/// Runs the edit in the engine, with the reactions of custom elements after
/// it.
pub(crate) fn run(rt: &mut Runtime, kind: EditKind, value: &str) -> VmResult<EditOutcome> {
    let outcome = ce::scope(rt, |rt| Ok(engine_mut(rt)?.run_edit(kind, value)))
        .map_err(crate::bindings::Exception::into_vm_error)?;
    note_document_change(rt)?;
    rt.check_time()?;
    Ok(outcome)
}

/// The edit of the user, with its events. Returns true if there was something
/// editable (the key is used up, also when a listener canceled the edit).
pub(crate) fn user_edit(rt: &mut Runtime, edit: &UserEdit) -> VmResult<bool> {
    let Some(target) = engine_mut(rt)?.edit_target() else {
        return Ok(false);
    };
    let text = &edit.text;
    let rich = !target.control && !target.plain;
    // Ctrl+B, Ctrl+I and Ctrl+U do nothing in plain text, and fire nothing
    // (measured).
    if !rich
        && matches!(
            edit.kind,
            EditKind::Bold | EditKind::Italic | EditKind::Underline
        )
    {
        return Ok(false);
    }
    let kind = match edit.kind {
        // Enter in plain text makes a line break (measured).
        EditKind::InsertParagraph if !rich => EditKind::InsertLineBreak,
        kind => kind,
    };
    let event = InputEvent {
        kind,
        data: kind.has_data().then_some(text.as_str()),
    };
    let at = target.node;
    if !event.before(rt, at)? {
        return Ok(true);
    }
    let typed = match kind {
        EditKind::InsertText => Some(text.as_str()),
        EditKind::InsertParagraph | EditKind::InsertLineBreak => Some("\n"),
        _ => None,
    };
    if let Some(typed) = typed
        && !text_input(rt, at, typed)?
    {
        return Ok(true);
    }
    // A listener can have moved the selection.
    let Some(target) = engine_mut(rt)?.edit_target() else {
        return Ok(true);
    };
    let outcome = run(rt, kind, text)?;
    if outcome.changed {
        event.after(rt, target.node)?;
    }
    Ok(true)
}
