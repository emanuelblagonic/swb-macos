//! The edits of the user in editable content, with their events (Input
//! Events Level 2, <https://w3c.github.io/input-events/>, UI Events §5.6 and
//! §5.7, <https://w3c.github.io/uievents/#events-compositionevents>), the
//! clipboard events (<https://w3c.github.io/clipboard-apis/#clipboard-events-and-interfaces>)
//! and the compositions of input methods and dead keys.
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

use super::data_transfer::{TransferItems, event_target, items_of};
use super::{CompositionStep, EditKind, EditOutcome, EditTarget};
use crate::bindings::ce;
use crate::events::{
    DispatchTarget, EventInterface, TrustedEvent, UserEvent, UserKind, fire_trusted,
};
use crate::html::selection_events::note_document_change;
use crate::runtime::with_listener_checkpoints;
use crate::state::{doc_realm, dom, engine_mut, state, state_mut};

/// An edit that the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserEdit {
    /// The edit.
    pub kind: EditKind,
    /// The text, for the edits that insert some.
    pub text: String,
    /// The markup of a paste.
    pub html: Option<String>,
}

impl UserEdit {
    /// An edit without markup.
    pub fn new(kind: EditKind, text: &str) -> UserEdit {
        UserEdit {
            kind,
            text: text.to_owned(),
            html: None,
        }
    }
}

/// The clipboard events of a gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardAction {
    /// `copy`.
    Copy,
    /// `cut`.
    Cut,
    /// `paste`.
    Paste,
}

impl ClipboardAction {
    pub(crate) fn name(self) -> &'static str {
        match self {
            ClipboardAction::Copy => "copy",
            ClipboardAction::Cut => "cut",
            ClipboardAction::Paste => "paste",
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
    transfer: Option<&'a TransferItems>,
    composing: bool,
}

impl InputEvent<'_> {
    fn user_event(&self) -> UserEvent {
        UserEvent {
            kind: UserKind::Input,
            input_type: self.kind.input_type().to_owned(),
            data: self.data.map(str::to_owned),
            transfer: self.transfer.cloned(),
            composing: self.composing,
            ..UserEvent::default()
        }
    }

    /// `beforeinput`; false if it was canceled.
    fn before(&self, rt: &mut Runtime, at: NodeId) -> VmResult<bool> {
        let mut user = self.user_event();
        user.ranges = engine_mut(rt)?.edit_ranges(self.kind);
        dispatch(rt, at, &event_of("beforeinput", !self.composing, user))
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
    let UserEdit { text, html, .. } = edit;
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
    let paste = kind == EditKind::Paste;
    // `dataTransfer` of the events of a paste in rich content; in plain text
    // `data` is the text (measured).
    let transfer: Option<TransferItems> = (paste && rich).then(|| {
        let plain = (!text.is_empty()).then(|| ("text/plain".to_owned(), text.clone()));
        let markup = html.iter().map(|h| ("text/html".to_owned(), h.clone()));
        plain.into_iter().chain(markup).collect()
    });
    let event = InputEvent {
        kind,
        data: (kind.has_data() || (paste && !rich)).then_some(text.as_str()),
        transfer: transfer.as_ref(),
        composing: false,
    };
    // The events of the clipboard go to the element of the selection
    // (measured), the others to the host, which has the focus.
    let at = if matches!(kind, EditKind::Paste | EditKind::Cut) {
        event_target(rt)?
    } else {
        target.node
    };
    if !event.before(rt, at)? {
        return Ok(true);
    }
    let typed = match kind {
        // No `textInput` for a paste of nothing (measured).
        EditKind::Paste if rich => (!text.is_empty() || html.is_some()).then_some(""),
        EditKind::InsertText | EditKind::Paste => Some(text.as_str()),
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
    let outcome = match html {
        Some(html) if paste && !target.control && !target.plain => {
            run(rt, EditKind::PasteHtml, html)?
        }
        _ => run(rt, kind, text)?,
    };
    if outcome.changed {
        // The `input` event of a paste in plain text has the line breaks as
        // `\n`; `beforeinput` and `textInput` have the text as it came
        // (measured).
        let normalized = (paste && !rich).then(|| text.replace("\r\n", "\n").replace('\r', "\n"));
        let after = InputEvent {
            data: normalized.as_deref().or(event.data),
            ..event
        };
        after.after(rt, target.node)?;
    }
    Ok(true)
}

/// A step of a composition in editable content. Returns true if there was
/// something editable.
pub(crate) fn compose(rt: &mut Runtime, step: &CompositionStep) -> VmResult<bool> {
    let composing = state(rt)?.doc.composition;
    if let CompositionStep::Finish(text) = step {
        // The host can have lost the focus or its place already.
        if composing.is_some() {
            end_composition(rt, None, text)?;
        }
        return Ok(composing.is_some());
    }
    let Some(target) = engine_mut(rt)?.edit_target().filter(|t| !t.control) else {
        if composing.is_some() {
            end_composition(rt, None, "")?;
        }
        return Ok(false);
    };
    if composing.is_some_and(|host| host != target.node) {
        // The selection went to another host.
        end_composition(rt, None, "")?;
    }
    let composing = state(rt)?.doc.composition.is_some();
    match step {
        CompositionStep::Update(text) => {
            if !composing {
                if text.is_empty() {
                    return Ok(true);
                }
                state_mut(rt)?.doc.composition = Some(target.node);
                engine_mut(rt)?.note_composition(false);
                // The data is the text that the composition replaces.
                let replaced = engine_mut(rt)?.selection_text();
                composition_event(rt, target.node, "compositionstart", &replaced)?;
            }
            composed(rt, target, text, Ends::Update)?;
        }
        CompositionStep::Commit(text) if composing => {
            composed(rt, target, text, Ends::Commit)?;
            end_composition(rt, Some(target.node), text)?;
        }
        CompositionStep::Commit(text) => {
            return user_edit(rt, &UserEdit::new(EditKind::InsertText, text));
        }
        CompositionStep::Cancel => {
            if composing {
                composed(rt, target, "", Ends::Cancel)?;
                end_composition(rt, Some(target.node), "")?;
            }
        }
        // Done above.
        CompositionStep::Finish(_) => {}
    }
    Ok(true)
}

/// How a step of a composition ends the composition, or not.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    /// It goes on.
    Update,
    /// It ends with the text: `textInput` comes before `input`.
    Commit,
    /// It ends without text: `textInput` with no text, and `input` with no
    /// `data` (measured).
    Cancel,
}

/// `compositionupdate`, `beforeinput`, the change, `input`.
fn composed(rt: &mut Runtime, target: EditTarget, text: &str, ends: Ends) -> VmResult<()> {
    engine_mut(rt)?.select_composition();
    note_document_change(rt)?;
    composition_event(rt, target.node, "compositionupdate", text)?;
    let event = InputEvent {
        kind: EditKind::Compose,
        data: Some(text),
        transfer: None,
        composing: true,
    };
    event.before(rt, target.node)?;
    if ends != Ends::Update && !text_input(rt, target.node, text)? {
        return Ok(());
    }
    if engine_mut(rt)?.edit_target().is_none_or(|t| t.control) {
        return Ok(());
    }
    let outcome = run(rt, EditKind::Compose, text)?;
    engine_mut(rt)?.note_composition(true);
    if outcome.changed {
        let after = InputEvent {
            data: (ends != Ends::Cancel).then_some(text),
            ..event
        };
        after.after(rt, target.node)?;
    }
    Ok(())
}

fn end_composition(rt: &mut Runtime, at: Option<NodeId>, text: &str) -> VmResult<()> {
    let host = state_mut(rt)?.doc.composition.take();
    engine_mut(rt)?.note_composition(false);
    if let Some(host) = at.or(host)
        && dom(rt)?.is_connected(host)
    {
        composition_event(rt, host, "compositionend", text)?;
    }
    Ok(())
}

fn composition_event(rt: &mut Runtime, at: NodeId, kind: &str, data: &str) -> VmResult<()> {
    let user = UserEvent {
        kind: UserKind::Composition,
        data: Some(data.to_owned()),
        ..UserEvent::default()
    };
    // `compositionstart` is cancelable in the standard; that has no effect in
    // Chromium.
    dispatch(rt, at, &event_of(kind, kind == "compositionstart", user))?;
    Ok(())
}

/// Fires a `ClipboardEvent`. Returns whether the default action follows, and
/// the data that the listeners left.
pub(crate) fn clipboard_event(
    rt: &mut Runtime,
    kind: &str,
    items: TransferItems,
) -> VmResult<(bool, TransferItems)> {
    let target = event_target(rt)?;
    let realm = doc_realm(rt)?;
    // Listeners of `copy` and `cut` set the data; those of `paste` can read it
    // only (measured). The object is empty after the event.
    let writable = matches!(kind, "copy" | "cut");
    let transfer = super::data_transfer::transfer_object(rt, realm, items, writable)?;
    crate::bindings::keep(rt, transfer.into());
    let mut event = TrustedEvent::new(kind);
    event.bubbles = true;
    event.cancelable = true;
    event.composed = true;
    event.interface = EventInterface::Clipboard { data: transfer };
    let goes_on = fire_trusted(rt, DispatchTarget::Node(target), &event)?;
    let items = items_of(rt, transfer);
    super::data_transfer::disable(rt, transfer);
    Ok((goes_on, items))
}

/// [`clipboard_event`] for a gesture of the user: with `beforecopy` or
/// `beforecut` before it.
pub(crate) fn user_clipboard(
    rt: &mut Runtime,
    action: ClipboardAction,
    items: TransferItems,
) -> VmResult<(bool, TransferItems)> {
    with_listener_checkpoints(rt, |rt| {
        // `beforecut` comes only with a selection (measured).
        let selected = dom(rt)?.selection().is_some();
        match action {
            ClipboardAction::Copy => clipboard_event(rt, "beforecopy", Vec::new())?.0,
            ClipboardAction::Cut if selected => clipboard_event(rt, "beforecut", Vec::new())?.0,
            ClipboardAction::Cut | ClipboardAction::Paste => true,
        };
        clipboard_event(rt, action.name(), items)
    })
}
