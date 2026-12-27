//! The commands of buttons: `command`, `commandForElement`, the event
//! `command` and the built-in commands of popovers and dialogs.
//!
//! <https://html.spec.whatwg.org/multipage/form-elements.html#attr-button-command>
//!
//! Measured in Chromium 148 (probe `dom-control-members`): a button with
//! `command` or `commandfor` and without a valid `type` has the type
//! `button`, so it does nothing while it has a form owner (it neither
//! submits nor runs its command) unless its `type` says `button`; the event
//! does not bubble, is cancelable and is not composed; `CommandEvent.command`
//! is a known command in lower case, or the custom command as it is written;
//! `popovertarget` does nothing when there is a target of a command. Only a
//! `button` runs a command, not an `input`.

use swb_dom::{Document, ElementData, NodeId, TargetAction};
use swb_js::{Runtime, VmResult};

use super::popover::{Association, WebHost, associated};
use crate::bindings::{self as b, Cx, Exception};
use crate::events::{DispatchTarget, EventInterface, TrustedEvent, fire_trusted};
use crate::state::dom;

/// A command of the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    ShowPopover,
    HidePopover,
    TogglePopover,
    ShowModal,
    Close,
    RequestClose,
}

const COMMANDS: [(&str, Command); 6] = [
    ("show-popover", Command::ShowPopover),
    ("hide-popover", Command::HidePopover),
    ("toggle-popover", Command::TogglePopover),
    ("show-modal", Command::ShowModal),
    ("close", Command::Close),
    ("request-close", Command::RequestClose),
];

/// The command of a value of the attribute `command`: its text for scripts,
/// and `None` as the command for a custom one.
fn parse(value: &str) -> Option<(&str, Option<Command>)> {
    if value.starts_with("--") {
        return Some((value, None));
    }
    COMMANDS
        .iter()
        .find(|(name, _)| value.eq_ignore_ascii_case(name))
        .map(|&(name, command)| (name, Some(command)))
}

/// True for a `button` whose `type` is missing or invalid and that has an
/// attribute of a command: it is no submit button.
pub(crate) fn is_command_button(e: &ElementData) -> bool {
    e.is_command_button()
}

/// `button.command`.
pub(super) fn command(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
    let value = dom(cx.rt)?.element(this).and_then(|e| e.attr("command"));
    Ok(value
        .and_then(parse)
        .map(|(name, _)| name.to_owned())
        .unwrap_or_default())
}

/// `button.type`: `submit` for a missing or invalid value, but `button` for
/// a button with a command.
///
/// Departure: Chromium keeps the type `button` after a script removes the
/// attribute `command` or `commandfor` (it stores the type when an attribute
/// changes); swb reads the attributes each time.
pub(super) fn button_type(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
    let Some(e) = dom(cx.rt)?.element(this) else {
        return Ok(String::new());
    };
    let known = e.button_type_keyword();
    let default = if e.is_command_button() {
        "button"
    } else {
        "submit"
    };
    Ok(known.unwrap_or(default).to_owned())
}

/// The target of the command of `button` for its activation: `None` for a
/// disabled button, for one that submits or resets its form, and for one
/// without `commandfor`.
fn target_of(rt: &Runtime, button: NodeId) -> VmResult<Option<NodeId>> {
    let doc = dom(rt)?;
    let Some(e) = doc.element(button) else {
        return Ok(None);
    };
    if !e.has_attr("commandfor")
        || !super::is_button(e)
        || swb_style::is_actually_disabled(doc, button)
        || (swb_dom::invoker_acts_on_form(doc, button) && super::form_owner(doc, button).is_some())
    {
        return Ok(None);
    }
    associated(rt, button, Association::Command)
}

/// True if a click on `node` runs a command or invokes a popover.
pub(super) fn invokes(rt: &Runtime, node: NodeId) -> VmResult<bool> {
    Ok(target_of(rt, node)?.is_some() || super::popover::invoker_target(rt, node)?.is_some())
}

/// Runs the command of `button`, or else the invoker of its popover, for a
/// click whose target was `event_target`.
/// <https://html.spec.whatwg.org/multipage/form-elements.html#the-button-element:activation-behaviour>
pub(super) fn invoke(rt: &mut Runtime, button: NodeId, event_target: NodeId) -> VmResult<()> {
    match target_of(rt, button)? {
        Some(target) => activate(rt, button, target),
        None => super::popover::activate(rt, button, event_target),
    }
}

/// HTML "command steps" of `target`: the `command` event, then the built-in
/// command if the event was not canceled.
fn activate(rt: &mut Runtime, button: NodeId, target: NodeId) -> VmResult<()> {
    let value = dom(rt)?.element(button).and_then(|e| e.attr("command"));
    let command = value.map(str::to_owned);
    let Some((name, command)) = command.as_deref().and_then(parse) else {
        return Ok(());
    };
    if command.is_some_and(|command| !applies(dom(rt).ok(), command, target)) {
        return Ok(());
    }
    let mut event = TrustedEvent::new("command");
    event.cancelable = true;
    event.interface = EventInterface::Command {
        command: name.to_owned(),
        source: button,
    };
    let proceed = fire_trusted(rt, DispatchTarget::Node(target), &event)?;
    let doc = dom(rt)?;
    if !proceed || !doc.is_connected(target) {
        return Ok(());
    }
    if let Some(command) = command {
        run(rt, command, button, target)?;
    }
    Ok(())
}

/// HTML "is valid command steps" of `target`: the popover commands for each
/// HTML element, the others for a `dialog`.
fn applies(doc: Option<&Document>, command: Command, target: NodeId) -> bool {
    let Some(e) = doc.and_then(|doc| doc.element(target)) else {
        return false;
    };
    match command {
        Command::ShowPopover | Command::HidePopover | Command::TogglePopover => e.is_html(),
        Command::ShowModal | Command::Close | Command::RequestClose => {
            e.is_html() && &**e.local_name() == "dialog"
        }
    }
}

fn run(rt: &mut Runtime, command: Command, button: NodeId, target: NodeId) -> VmResult<()> {
    let doc = dom(rt)?;
    let value = doc
        .element(button)
        .and_then(|e| e.attr("value"))
        .map(str::to_owned);
    let is_popover = doc.popover_state(target).is_some();
    let open = doc.element(target).is_some_and(|e| e.has_attr("open"));
    let mut host = WebHost::new(rt);
    let result = match command {
        Command::ShowPopover | Command::HidePopover | Command::TogglePopover => {
            if !is_popover {
                return Ok(());
            }
            let action = TargetAction::of(Some(match command {
                Command::ShowPopover => "show",
                Command::HidePopover => "hide",
                _ => "toggle",
            }));
            swb_dom::popover_target_activation(&mut host, button, target, (action, button))
        }
        Command::ShowModal if open => return Ok(()),
        Command::ShowModal => swb_dom::show_modal(&mut host, target, Some(button)),
        Command::Close => swb_dom::close_dialog_from(&mut host, target, value, Some(button)),
        Command::RequestClose => {
            swb_dom::request_close_dialog_from(&mut host, target, value, Some(button))
        }
    };
    // Other errors end the activation silently.
    match host.finish(result) {
        Err(Exception::Js(error)) => Err(error),
        _ => Ok(()),
    }
}
