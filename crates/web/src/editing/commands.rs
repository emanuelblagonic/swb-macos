//! `document.execCommand`, the `queryCommand*` methods and
//! `document.designMode` (<https://w3c.github.io/editing/docs/execCommand/>,
//! <https://html.spec.whatwg.org/multipage/interaction.html#making-entire-documents-editable:-the-designmode-idl-attribute>).
//!
//! The commands and their answers are those of Chromium 148 (measured). A
//! command fires `input` if it ran and changed something, or ran on a
//! selection (a command that finds nothing to change fires too), and no
//! `beforeinput`; a command from a listener of the events of another command
//! does nothing (as in Chromium). `copy` and `cut` work after an action of
//! the user and fire the clipboard events; `paste` returns false (measured).
//! swb lacks the commands of
//! Chromium that no standard names (`findString`, `transpose`, `print`,
//! `pasteAndMatchStyle` and others): `queryCommandSupported` is false for
//! them.

use swb_dom::NodeId;
use swb_js::Runtime;

use super::user::{clipboard_event, run};
use super::{EditKind, EditUnit};
use crate::bindings::{self as b, Cx};
use crate::events::{
    DispatchTarget, EventInterface, TrustedEvent, UserEvent, UserKind, fire_trusted,
};
use crate::html::selection_events::note_document_change;
use crate::state::{dom, dom_mut, engine, engine_mut, state, state_mut};

/// A command of `execCommand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Edit(EditKind),
    SelectAll,
    Unselect,
    Copy,
    Cut,
    StyleWithCss,
    /// The old, inverted name of `styleWithCSS`.
    UseCss,
    ParagraphSeparator,
}

/// The command of a name, in any case.
fn command(name: &str) -> Option<Command> {
    let delete = |forward| {
        let unit = EditUnit::Character;
        Command::Edit(EditKind::Delete { unit, forward })
    };
    Some(match name.to_ascii_lowercase().as_str() {
        "inserttext" => Command::Edit(EditKind::InsertText),
        "inserthtml" => Command::Edit(EditKind::InsertHtml),
        "insertparagraph" => Command::Edit(EditKind::InsertParagraph),
        "insertlinebreak" => Command::Edit(EditKind::InsertLineBreak),
        "delete" => delete(false),
        "forwarddelete" => delete(true),
        "bold" => Command::Edit(EditKind::Bold),
        "italic" => Command::Edit(EditKind::Italic),
        "underline" => Command::Edit(EditKind::Underline),
        "strikethrough" => Command::Edit(EditKind::StrikeThrough),
        "subscript" => Command::Edit(EditKind::Subscript),
        "superscript" => Command::Edit(EditKind::Superscript),
        "forecolor" => Command::Edit(EditKind::ForeColor),
        "backcolor" | "hilitecolor" => Command::Edit(EditKind::BackColor),
        "fontname" => Command::Edit(EditKind::FontName),
        "fontsize" => Command::Edit(EditKind::FontSize),
        "createlink" => Command::Edit(EditKind::CreateLink),
        "unlink" => Command::Edit(EditKind::Unlink),
        "removeformat" => Command::Edit(EditKind::RemoveFormat),
        "formatblock" => Command::Edit(EditKind::FormatBlock),
        "insertorderedlist" => Command::Edit(EditKind::OrderedList),
        "insertunorderedlist" => Command::Edit(EditKind::UnorderedList),
        "indent" => Command::Edit(EditKind::Indent),
        "outdent" => Command::Edit(EditKind::Outdent),
        "justifyleft" => Command::Edit(EditKind::JustifyLeft),
        "justifycenter" => Command::Edit(EditKind::JustifyCenter),
        "justifyright" => Command::Edit(EditKind::JustifyRight),
        "justifyfull" => Command::Edit(EditKind::JustifyFull),
        "justifynone" => Command::Edit(EditKind::JustifyNone),
        "inserthorizontalrule" => Command::Edit(EditKind::HorizontalRule),
        "insertimage" => Command::Edit(EditKind::Image),
        "undo" => Command::Edit(EditKind::Undo),
        "redo" => Command::Edit(EditKind::Redo),
        "selectall" => Command::SelectAll,
        "unselect" => Command::Unselect,
        "copy" => Command::Copy,
        "cut" => Command::Cut,
        "stylewithcss" => Command::StyleWithCss,
        "usecss" => Command::UseCss,
        "defaultparagraphseparator" => Command::ParagraphSeparator,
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
    match command {
        Command::Edit(kind) => {
            // Undo and redo where nothing is editable answer true (measured).
            let outside = engine_mut(rt)?.edit_target().is_none();
            Ok(edit(rt, kind, value)?
                || (outside && matches!(kind, EditKind::Undo | EditKind::Redo)))
        }
        Command::SelectAll => {
            engine_mut(rt)?.select_everything();
            note_document_change(rt)?;
            Ok(true)
        }
        Command::Unselect => {
            engine_mut(rt)?.unselect_everything();
            note_document_change(rt)?;
            Ok(true)
        }
        Command::Copy => {
            if !activated(rt)? {
                return Ok(false);
            }
            clipboard_event(rt, "beforecopy", Vec::new())?;
            copy(rt, "copy")?;
            Ok(true)
        }
        Command::Cut => {
            if !activated(rt)? {
                return Ok(false);
            }
            clipboard_event(rt, "beforecut", Vec::new())?;
            if copy(rt, "cut")? && !selected_text(rt)?.is_empty() {
                edit(rt, EditKind::Cut, "")?;
            }
            Ok(true)
        }
        Command::StyleWithCss | Command::UseCss => {
            let mut settings = engine(rt)?.edit_settings();
            let off = value.eq_ignore_ascii_case("false");
            settings.css = off == (command == Command::UseCss);
            engine_mut(rt)?.set_edit_settings(settings);
            Ok(true)
        }
        Command::ParagraphSeparator => {
            let mut settings = engine(rt)?.edit_settings();
            settings.separator = match value.to_ascii_lowercase().as_str() {
                "div" => "div",
                "p" => "p",
                _ => settings.separator,
            };
            engine_mut(rt)?.set_edit_settings(settings);
            Ok(true)
        }
    }
}

/// Runs an edit and fires `input` if it changed something. Returns whether
/// the edit applies here.
fn edit(rt: &mut Runtime, kind: EditKind, value: &str) -> b::Result<bool> {
    let Some(target) = engine_mut(rt)?.edit_target() else {
        return Ok(false);
    };
    let outcome = run(rt, kind, value)?;
    if outcome.changed && dom(rt)?.is_connected(target.node) {
        // Markup into an `<input>` counts as text (measured).
        let text =
            target.control && kind == EditKind::InsertHtml && !is_text_area(rt, target.node)?;
        let shown = if text { EditKind::InsertText } else { kind };
        let has_data = shown.has_data();
        let user = UserEvent {
            kind: UserKind::Input,
            input_type: shown.input_type().to_owned(),
            data: has_data.then(|| outcome.text.unwrap_or_else(|| value.to_owned())),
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

fn is_text_area(rt: &Runtime, node: NodeId) -> b::Result<bool> {
    let element = dom(rt)?.element(node);
    Ok(element.is_some_and(|e| &*e.name.local == "textarea"))
}

/// True if the user acted a short time ago: a script can use the clipboard
/// only then.
fn activated(rt: &mut Runtime) -> b::Result<bool> {
    let now = crate::event_loop::page_now(rt);
    Ok(engine_mut(rt)?.user_activation(now).1)
}

/// The text that is selected, in the page or in a text control.
fn selected_text(rt: &mut Runtime) -> b::Result<String> {
    Ok(engine_mut(rt)?.selection_text())
}

/// Fires `copy` or `cut` and writes the clipboard: the data of the listener
/// that canceled the event, or the selected text. Returns whether the event
/// was not canceled.
fn copy(rt: &mut Runtime, kind: &str) -> b::Result<bool> {
    let (goes_on, items) = clipboard_event(rt, kind, Vec::new())?;
    let (text, html) = if goes_on {
        (selected_text(rt)?, None)
    } else {
        let find = |name: &str| {
            items
                .iter()
                .find(|(ty, _)| ty == name)
                .map(|(_, value)| value.clone())
        };
        (find("text/plain").unwrap_or_default(), find("text/html"))
    };
    if !text.is_empty() || html.is_some() {
        engine_mut(rt)?.write_clipboard(text, html);
    }
    Ok(goes_on)
}

/// `queryCommandEnabled`.
pub(crate) fn enabled(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<bool> {
    let Some(command) = command(name).filter(|_| is_current(document)) else {
        return Ok(false);
    };
    Ok(match command {
        Command::Edit(kind) => engine_mut(cx.rt)?.edit_enabled(kind),
        // A listener that cancels the event enables the command.
        Command::Copy => {
            !clipboard_event(cx.rt, "beforecopy", Vec::new())?.0
                || !selected_text(cx.rt)?.is_empty()
        }
        Command::Cut => {
            !clipboard_event(cx.rt, "beforecut", Vec::new())?.0
                || engine_mut(cx.rt)?.edit_enabled(EditKind::Cut)
        }
        Command::SelectAll => {
            // Not in an empty editing host.
            match engine_mut(cx.rt)?.edit_target() {
                Some(target) if !target.control => {
                    dom(cx.rt)?.node(target.node).first_child().is_some()
                }
                _ => true,
            }
        }
        Command::Unselect => {
            let target = engine_mut(cx.rt)?.edit_target();
            let selection = dom(cx.rt)?.selection();
            // A caret outside editable content has nothing to remove.
            selection.is_some_and(|s| target.is_some() || !s.range.is_collapsed())
        }
        _ => true,
    })
}

/// `queryCommandState`.
pub(crate) fn command_state(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<bool> {
    match command(name).filter(|_| is_current(document)) {
        Some(Command::Edit(kind)) => Ok(engine_mut(cx.rt)?.edit_state(kind).on),
        Some(Command::StyleWithCss) => Ok(engine(cx.rt)?.edit_settings().css),
        _ => Ok(false),
    }
}

/// `queryCommandIndeterm`: some of the selection has the style, not all of
/// it.
pub(crate) fn command_indeterm(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<bool> {
    match command(name).filter(|_| is_current(document)) {
        Some(Command::Edit(kind)) => Ok(engine_mut(cx.rt)?.edit_state(kind).mixed),
        _ => Ok(false),
    }
}

/// `queryCommandValue`.
pub(crate) fn command_value(cx: &mut Cx<'_>, document: NodeId, name: &str) -> b::Result<String> {
    match command(name).filter(|_| is_current(document)) {
        // The highlight of text alone has no value (measured).
        Some(Command::Edit(EditKind::BackColor)) if name.eq_ignore_ascii_case("hiliteColor") => {
            Ok(String::new())
        }
        Some(Command::Edit(kind)) => Ok(engine_mut(cx.rt)?.edit_state(kind).value),
        Some(Command::ParagraphSeparator) => {
            Ok(engine(cx.rt)?.edit_settings().separator.to_owned())
        }
        _ => Ok(String::new()),
    }
}

/// `queryCommandSupported`: false for a document that has no window.
pub(crate) fn supported(document: NodeId, name: &str) -> bool {
    is_current(document) && command(name).is_some()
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
        assert_eq!(command("BOLD"), Some(Command::Edit(EditKind::Bold)));
        assert_eq!(command("selectAll"), Some(Command::SelectAll));
        assert_eq!(command("paste"), None);
        assert_eq!(command("heading"), None);
    }
}
