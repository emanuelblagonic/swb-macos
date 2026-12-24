//! The HTML element interfaces for scripts (HTML Standard, "Elements",
//! <https://html.spec.whatwg.org/multipage/semantics.html>), feature 6c of
//! M8.
//!
//! - `classes.rs`: which interface an element gets (a table by tag name);
//! - `element.rs`: `HTMLElement` and the elements that have a few members
//!   of their own (`title`, `base`, `a`, `img`, `link`, ...);
//! - `hyperlink.rs`: the URL decomposition members of `a` and `area`
//!   (HTML `HTMLHyperlinkElementUtils`);
//! - `token_lists.rs`: `relList`, `sizes`, `sandbox`, `blocking`,
//!   `htmlFor` and `supports`;
//! - `factories.rs`: the factory functions `Image` and `Option`;
//! - `owner.rs`: form owners and the listed elements of a form;
//! - `form_controls.rs`: `value`, `checked`, `selectedIndex` and the other
//!   members that depend on the state of a control (the engine's form
//!   state, [`crate::EngineHost`]);
//! - `focus.rs`: `focus()`, `blur()`, `activeElement` and `hasFocus()`;
//! - `activation.rs`: `click()`, the activation behaviors and the form
//!   methods `submit()`, `requestSubmit()` and `reset()`;
//! - `forms.rs`: `form`, `label`, `select`, `option`, `fieldset`,
//!   `output`, `textarea` and the collections of a form and a select;
//! - `tables.rs`: `table`, `tbody`, `tr` and `td`;
//! - `inner_text.rs`: `innerText` and `outerText` (feature 7b2);
//! - `validation.rs`: constraint validation (`validity`,
//!   `checkValidity()`, `invalid` events, ...) and `labels` (feature 9b2);
//! - `text_selection.rs`: the selection members of `input` and `textarea`
//!   (feature 9b1);
//! - `selection_events.rs`: their `select` and `selectionchange` events
//!   (feature 9b2);
//! - `popover.rs`: the popover members, `popoverTargetElement`, the
//!   invokers, the `toggle` task and the host of the top-layer algorithms
//!   (M10 6a, ADR 0037);
//! - `dialog.rs`: `HTMLDialogElement`, its `toggle` and `close` tasks and
//!   the form method `dialog` (M10 6d).
//!
//! Reflected attributes (`[Reflect]` and its variants) are generated from
//! the IDL (`crates/web/idl/html.idl`); this module has what the standard
//! describes in prose.

pub(crate) mod activation;
pub(crate) mod canvas;
mod classes;
mod command;
pub(crate) mod dialog;
pub(crate) mod element;
pub(crate) mod factories;
pub(crate) mod focus;
mod form_controls;
mod forms;
mod hyperlink;
mod inner_text;
mod numbers;
mod owner;
pub(crate) mod popover;
pub(crate) mod selection_events;
mod slot;
mod tables;
mod text_selection;
mod token_lists;
pub(crate) mod validation;

pub(crate) use classes::class_of_html;
pub(crate) use form_controls::{after_type_change, before_type_change};
pub(crate) use owner::{
    form_owner, labeled_control, legend_form, option_form, owner_with, select_of_option,
};
pub(crate) use token_lists::{supported_tokens, token_list};

use swb_dom::{LocalName, NodeId, QualName, ns};

use crate::bindings::{self as b, Cx};
use crate::state::dom;

/// The value of the content attribute `name` of `element` (a copy).
pub(crate) fn attribute(cx: &Cx<'_>, element: NodeId, name: &str) -> b::Result<Option<String>> {
    Ok(dom(cx.rt)?
        .element(element)
        .and_then(|e| e.attr(name))
        .map(str::to_owned))
}

/// Writes the value of a text field or text area through the engine. The
/// task ends if the values that scripts wrote reached the budget of the
/// document (ADR 0028 section 16).
pub(crate) fn write_control_value(cx: &mut Cx<'_>, node: NodeId, value: &str) -> b::Result<()> {
    let before = selection_events::key(cx.rt, node, false)?;
    let result = crate::state::engine_mut(cx.rt)?.set_control_value(node, value);
    over_limit(cx, result)?;
    // A value that moved the caret queues `selectionchange`.
    Ok(selection_events::script_changed(
        cx.rt, node, before, false, false,
    )?)
}

/// Ends the task if a write to a control reached the budget of the values.
pub(crate) fn over_limit(cx: &mut Cx<'_>, result: crate::ControlWrite) -> b::Result<()> {
    if result == crate::ControlWrite::OverLimit {
        return Err(cx.rt.terminate("the budget of form control values").into());
    }
    Ok(())
}

/// Sets the content attribute `name` of `element`.
pub(crate) fn set_attribute(
    cx: &mut Cx<'_>,
    element: NodeId,
    name: &str,
    value: &str,
) -> b::Result<()> {
    let name = QualName::new(None, ns!(), LocalName::from(name));
    crate::dom::set_attribute(cx.rt, element, &name, value)
}

/// Removes the content attribute `name` of `element`.
pub(crate) fn remove_attribute(cx: &mut Cx<'_>, element: NodeId, name: &str) -> b::Result<()> {
    let name = QualName::new(None, ns!(), LocalName::from(name));
    crate::dom::remove_attribute(cx.rt, element, &name)?;
    Ok(())
}

/// True if `element` is an HTML element with the local name `local`.
pub(crate) fn is_html(cx: &Cx<'_>, element: NodeId, local: &str) -> b::Result<bool> {
    Ok(dom(cx.rt)?
        .element(element)
        .is_some_and(|e| e.is_html() && &**e.local_name() == local))
}

/// True for an HTML `button` element.
pub(crate) fn is_button(e: &swb_dom::ElementData) -> bool {
    e.is_html() && &**e.local_name() == "button"
}
