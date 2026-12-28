//! `document.execCommand`, the `queryCommand*` methods and
//! `document.designMode` (<https://w3c.github.io/editing/docs/execCommand/>,
//! <https://html.spec.whatwg.org/multipage/interaction.html#making-entire-documents-editable:-the-designmode-idl-attribute>).
//!
//! The commands and their answers are those of Chromium (measured). A
//! command fires `input` if it changed something, and no `beforeinput`; a
//! command from a listener of the events of another command does nothing (as
//! in Chromium). Only the core commands are here (`insertText`, `delete`,
//! `forwardDelete`, `insertParagraph`, `insertLineBreak`, `undo`, `redo`); the
//! others are not supported yet, and `queryCommandSupported` is false for
//! them.

use swb_dom::NodeId;
use swb_js::Runtime;

use super::user::run;
use super::{EditKind, EditUnit};
use crate::bindings::{self as b, Cx};
use crate::events::{
    DispatchTarget, EventInterface, TrustedEvent, UserEvent, UserKind, fire_trusted,
};
use crate::state::{dom, dom_mut, engine_mut, state, state_mut};

/// A command of `execCommand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Edit(EditKind),
}

/// The command of a name, in any case.
fn command(name: &str) -> Option<Command> {
    let delete = |forward| {
        let unit = EditUnit::Character;
        Command::Edit(EditKind::Delete { unit, forward })
    };
    Some(match name.to_ascii_lowercase().as_str() {
        "inserttext" => Command::Edit(EditKind::InsertText),
        "insertparagraph" => Command::Edit(EditKind::InsertParagraph),
        "insertlinebreak" => Command::Edit(EditKind::InsertLineBreak),
        "delete" => delete(false),
        "forwarddelete" => delete(true),
        "undo" => Command::Edit(EditKind::Undo),
        "redo" => Command::Edit(EditKind::Redo),
        _ => return None,
    })
}

/// True for the document of the window, the only one with commands.
fn is_current(document: NodeId) -> bool {
    document == NodeId::DOCUMENT
}

/// `execCommand`.
pub(crate) fn exec(cx: &mut Cx<'_>, document: NodeId, name: &str, value: &str) -> b::Result<bool> {
    let Some(command) = command(name).filter(|_| is_current(document)) else {
        return Ok(false);
    };
    if std::mem::replace(&mut state_mut(cx.rt)?.doc.in_command, true) {
        return Ok(false);
    }
    let result = perform(cx.rt, command, value);
    state_mut(cx.rt)?.doc.in_command = false;
    result
}

fn perform(rt: &mut Runtime, command: Command, value: &str) -> b::Result<bool> {
    let Command::Edit(kind) = command;
    // Undo and redo without a history do nothing and answer true.
    let history = matches!(kind, EditKind::Undo | EditKind::Redo);
    Ok(edit(rt, kind, value)? || history)
}

/// Runs an edit and fires `input` if it changed something. Returns whether
/// the edit applies here.
fn edit(rt: &mut Runtime, kind: EditKind, value: &str) -> b::Result<bool> {
    let Some(target) = engine_mut(rt)?.edit_target() else {
        return Ok(false);
    };
    let outcome = run(rt, kind, value)?;
    if outcome.changed && dom(rt)?.is_connected(target.node) {
        let user = UserEvent {
            kind: UserKind::Input,
            input_type: kind.input_type().to_owned(),
            data: kind.has_data().then(|| value.to_owned()),
            ..UserEvent::default()
        };
        let mut event = TrustedEvent::new("input");
        event.bubbles = true;
        event.composed = true;
        event.interface = EventInterface::User(Box::new(user));
        fire_trusted(rt, DispatchTarget::Node(target.node), &event)?;
    }
    Ok(outcome.handled)
}

/// `queryCommandEnabled`.
pub(crate) fn enabled(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<bool> {
    let Some(Command::Edit(kind)) = command(name).filter(|_| is_current(document)) else {
        return Ok(false);
    };
    Ok(engine_mut(cx.rt)?.edit_enabled(kind))
}

/// `queryCommandState`.
pub(crate) fn command_state(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<bool> {
    match command(name).filter(|_| is_current(document)) {
        Some(Command::Edit(kind)) => Ok(engine_mut(cx.rt)?.edit_state(kind).on),
        None => Ok(false),
    }
}

/// `queryCommandValue`.
pub(crate) fn command_value(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<String> {
    match command(name).filter(|_| is_current(document)) {
        Some(Command::Edit(kind)) => Ok(engine_mut(cx.rt)?.edit_state(kind).value),
        None => Ok(String::new()),
    }
}

/// `queryCommandSupported`.
pub(crate) fn supported(name: &str) -> bool {
    command(name).is_some()
}

/// `designMode`.
pub(crate) fn design_mode(cx: &Cx<'_>, document: NodeId) -> b::Result<String> {
    let on = is_current(document) && dom(cx.rt)?.design_mode();
    Ok(if on { "on" } else { "off" }.to_owned())
}

/// The setter of `designMode`: another value than `on` and `off` changes
/// nothing.
pub(crate) fn set_design_mode(cx: &mut Cx<'_>, document: NodeId, value: &str) -> b::Result<()> {
    if !is_current(document) || state(cx.rt)?.doc.retired {
        return Ok(());
    }
    if value.eq_ignore_ascii_case("on") {
        dom_mut(cx.rt)?.set_design_mode(true);
    } else if value.eq_ignore_ascii_case("off") {
        dom_mut(cx.rt)?.set_design_mode(false);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_any_case() {
        assert_eq!(
            command("INSERTTEXT"),
            Some(Command::Edit(EditKind::InsertText))
        );
        assert_eq!(command("paste"), None);
        assert_eq!(command("heading"), None);
    }
}
