//! `ElementInternals`, `CustomStateSet` and `attachInternals()` (HTML
//! §4.13.7, <https://html.spec.whatwg.org/multipage/custom-elements.html#element-internals>;
//! the ADR 0035 amendment). What they hold is in the DOM (`swb_dom::ElementInternals`),
//! the submission value in the engine; the objects only name their element.
//! The messages are those of Chromium 148 (probe case `element-internals`).

use swb_dom::NodeId;
use swb_js::{Gc, Object};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::dom::{ElementList, lists};
use crate::generated as g;
use crate::generated::types::{FileOrUsvStringOrFormData, ValidityStateFlags};
use crate::host::{FormDataValue, SubmissionValue};
use crate::html::validation;
use crate::state::{Slot, WebState, dom, dom_mut, engine_mut, same_object};

fn not_supported(message: &'static str) -> Exception {
    Exception::dom("NotSupportedError", message)
}

/// `element.attachInternals()`.
/// <https://html.spec.whatwg.org/multipage/custom-elements.html#dom-attachinternals>
pub(crate) fn attach(cx: &mut Cx<'_>, element: NodeId) -> b::Result<Gc<Object>> {
    let refused = || not_supported("Unable to attach ElementInternals to non-custom elements.");
    let doc = dom(cx.rt)?;
    let Some(data) = doc.element(element) else {
        return Err(refused());
    };
    if doc.is_value(element).is_some() {
        return Err(not_supported(
            "Unable to attach ElementInternals to a customized built-in element.",
        ));
    }
    let (_, own) = doc.custom_element_state(element);
    let number = match own {
        0 => super::look_up(cx.rt, doc.node_document(element), data.local_name(), None),
        own => Some(own),
    };
    let Some(number) = number else {
        return Err(refused());
    };
    if super::definition(cx.rt, number)?.disable_internals {
        return Err(not_supported(
            "ElementInternals is disabled by disabledFeature static field.",
        ));
    }
    if doc.internals(element).is_some_and(|i| i.attached) {
        return Err(not_supported(
            "ElementInternals for the specified element was already attached.",
        ));
    }
    // The constructor runs, or the element is a custom element.
    if own == 0 {
        return Err(refused());
    }
    if !dom_mut(cx.rt)?.change_internals(element, false, |i| i.attached = true) {
        return Err(not_supported(
            "The internals of the document are too large.",
        ));
    }
    let realm = cx.realm();
    Ok(same_object(cx.rt, element, Slot::Internals, |rt| {
        let data = crate::state::node_data_here(rt, element)?;
        rt.new_host_object(realm, g::ELEMENT_INTERNALS, data)
    })?)
}

/// The element of an `ElementInternals` or a `CustomStateSet`.
fn element_of(cx: &Cx<'_>, this: Platform) -> b::Result<NodeId> {
    b::node_here(cx.rt, this.data).ok_or_else(|| Exception::type_error("Illegal invocation"))
}

/// The element of `this`, which must be form-associated.
fn control_of(cx: &Cx<'_>, this: Platform) -> b::Result<NodeId> {
    let node = element_of(cx, this)?;
    if !dom(cx.rt)?
        .element(node)
        .is_some_and(swb_dom::ElementData::is_form_associated)
    {
        return Err(not_supported(
            "The target element is not a form-associated custom element.",
        ));
    }
    Ok(node)
}

/// A file or a string as an entry value.
fn submission_value(
    cx: &mut Cx<'_>,
    value: Option<FileOrUsvStringOrFormData>,
) -> b::Result<Option<SubmissionValue>> {
    Ok(match value {
        None => None,
        Some(FileOrUsvStringOrFormData::UsvString(text)) => {
            Some(SubmissionValue::Value(FormDataValue::Text(text)))
        }
        Some(FileOrUsvStringOrFormData::File(file)) => {
            let budget = crate::file_api::HOST_ENTRIES_BUDGET as u64;
            if crate::file_api::blob_of(cx.rt, file.object.into())
                .is_some_and(|d| d.bytes.len() > budget)
            {
                return Err(cx.rt.terminate("the budget of form control values").into());
            }
            crate::file_api::blob_of(cx.rt, file.object.into()).map(|data| {
                SubmissionValue::Value(FormDataValue::File {
                    filename: data
                        .file
                        .as_ref()
                        .map(|f| f.name.clone())
                        .unwrap_or_default(),
                    content_type: data.kind.clone(),
                    data: data.bytes.to_vec(),
                })
            })
        }
        Some(FileOrUsvStringOrFormData::FormData(data)) => {
            Some(SubmissionValue::Entries(crate::file_api::to_host_entries(
                cx.rt,
                data.object,
                crate::file_api::HOST_ENTRIES_BUDGET,
            )?))
        }
    })
}

/// The ARIA members: each a value of the internals, `null` until it is set.
macro_rules! aria_members {
    ($($get:ident $set:ident $name:literal,)*) => {
        $(
            fn $get(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<String>> {
                aria(cx, this, $name)
            }

            fn $set(cx: &mut Cx<'_>, this: Platform, value: Option<String>) -> b::Result<()> {
                set_aria(cx, this, $name, value)
            }
        )*
    };
}

fn aria(cx: &Cx<'_>, this: Platform, name: &'static str) -> b::Result<Option<String>> {
    let element = element_of(cx, this)?;
    Ok(dom(cx.rt)?.internals(element).and_then(|i| {
        let (_, value) = i.aria.iter().find(|(n, _)| *n == name)?;
        Some(value.clone())
    }))
}

fn set_aria(
    cx: &mut Cx<'_>,
    this: Platform,
    name: &'static str,
    value: Option<String>,
) -> b::Result<()> {
    let element = element_of(cx, this)?;
    dom_mut(cx.rt)?.change_internals(element, false, |i| {
        i.aria.retain(|(n, _)| *n != name);
        i.aria.extend(value.map(|value| (name, value)));
    });
    Ok(())
}

impl g::element_internals::ElementInternalsImpl for WebState {
    fn form(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<NodeId>> {
        let node = control_of(cx, this)?;
        Ok(crate::html::form_owner(dom(cx.rt)?, node))
    }

    fn will_validate(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        let node = control_of(cx, this)?;
        validation::will_validate(cx, node)
    }

    fn validity(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let node = control_of(cx, this)?;
        validation::validity(cx, node)
    }

    fn validation_message(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let node = control_of(cx, this)?;
        validation::validation_message(cx, node)
    }

    fn labels(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let node = control_of(cx, this)?;
        lists::element_list(cx, node, ElementList::Labels)
    }

    fn states(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let node = element_of(cx, this)?;
        let realm = cx.realm();
        Ok(same_object(cx.rt, node, Slot::CustomStates, |rt| {
            let data = crate::state::node_data_here(rt, node)?;
            rt.new_host_object(realm, g::CUSTOM_STATE_SET, data)
        })?)
    }

    /// The shadow root, also a closed one.
    fn shadow_root(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<NodeId>> {
        let node = element_of(cx, this)?;
        Ok(dom(cx.rt)?.shadow_root(node))
    }

    fn check_validity(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        let node = control_of(cx, this)?;
        validation::check_validity(cx, node)
    }

    fn report_validity(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        let node = control_of(cx, this)?;
        validation::report_validity(cx, node)
    }

    /// The state is for the restoring of a form's state, which swb has not.
    fn set_form_value(
        cx: &mut Cx<'_>,
        this: Platform,
        value: Option<FileOrUsvStringOrFormData>,
        _state: Option<Option<FileOrUsvStringOrFormData>>,
    ) -> b::Result<()> {
        let node = control_of(cx, this)?;
        let value = submission_value(cx, value)?;
        let result = engine_mut(cx.rt)?.set_submission_value(node, value);
        crate::html::over_limit(cx, result)
    }

    /// <https://html.spec.whatwg.org/multipage/custom-elements.html#dom-elementinternals-setvalidity>
    fn set_validity(
        cx: &mut Cx<'_>,
        this: Platform,
        flags: ValidityStateFlags,
        message: Option<String>,
        anchor: Option<NodeId>,
    ) -> b::Result<()> {
        let node = control_of(cx, this)?;
        let members = [
            flags.value_missing,
            flags.type_mismatch,
            flags.pattern_mismatch,
            flags.too_long,
            flags.too_short,
            flags.range_underflow,
            flags.range_overflow,
            flags.step_mismatch,
            flags.bad_input,
            flags.custom_error,
        ];
        let validity = members
            .iter()
            .enumerate()
            .fold(0, |bits, (i, &on)| bits | (u16::from(on) << i));
        let message = message.unwrap_or_default();
        if validity != 0 && message.is_empty() {
            return Err(Exception::type_error(
                "The second argument should not be empty if one or more flags in the first \
                 argument are true.",
            ));
        }
        if let Some(anchor) = anchor {
            let doc = dom(cx.rt)?;
            if anchor != node && !doc.shadow_including_ancestors(anchor).any(|a| a == node) {
                return Err(Exception::dom(
                    "NotFoundError",
                    "The Element argument should be a shadow-including inclusive descendant of \
                     the target element.",
                ));
            }
        }
        dom_mut(cx.rt)?.change_internals(node, true, |i| {
            i.validity = validity;
            i.message = if validity == 0 {
                String::new()
            } else {
                message
            };
        });
        Ok(())
    }

    aria_members! {
        role set_role "role",
        aria_atomic set_aria_atomic "ariaAtomic",
        aria_auto_complete set_aria_auto_complete "ariaAutoComplete",
        aria_busy set_aria_busy "ariaBusy",
        aria_braille_label set_aria_braille_label "ariaBrailleLabel",
        aria_braille_role_description set_aria_braille_role_description "ariaBrailleRoleDescription",
        aria_checked set_aria_checked "ariaChecked",
        aria_col_count set_aria_col_count "ariaColCount",
        aria_col_index set_aria_col_index "ariaColIndex",
        aria_col_span set_aria_col_span "ariaColSpan",
        aria_current set_aria_current "ariaCurrent",
        aria_description set_aria_description "ariaDescription",
        aria_disabled set_aria_disabled "ariaDisabled",
        aria_expanded set_aria_expanded "ariaExpanded",
        aria_has_popup set_aria_has_popup "ariaHasPopup",
        aria_hidden set_aria_hidden "ariaHidden",
        aria_invalid set_aria_invalid "ariaInvalid",
        aria_key_shortcuts set_aria_key_shortcuts "ariaKeyShortcuts",
        aria_label set_aria_label "ariaLabel",
        aria_level set_aria_level "ariaLevel",
        aria_live set_aria_live "ariaLive",
        aria_modal set_aria_modal "ariaModal",
        aria_multi_line set_aria_multi_line "ariaMultiLine",
        aria_multi_selectable set_aria_multi_selectable "ariaMultiSelectable",
        aria_orientation set_aria_orientation "ariaOrientation",
        aria_placeholder set_aria_placeholder "ariaPlaceholder",
        aria_pos_in_set set_aria_pos_in_set "ariaPosInSet",
        aria_pressed set_aria_pressed "ariaPressed",
        aria_read_only set_aria_read_only "ariaReadOnly",
        aria_relevant set_aria_relevant "ariaRelevant",
        aria_required set_aria_required "ariaRequired",
        aria_role_description set_aria_role_description "ariaRoleDescription",
        aria_row_count set_aria_row_count "ariaRowCount",
        aria_row_index set_aria_row_index "ariaRowIndex",
        aria_row_span set_aria_row_span "ariaRowSpan",
        aria_selected set_aria_selected "ariaSelected",
        aria_set_size set_aria_set_size "ariaSetSize",
        aria_sort set_aria_sort "ariaSort",
        aria_value_max set_aria_value_max "ariaValueMax",
        aria_value_min set_aria_value_min "ariaValueMin",
        aria_value_now set_aria_value_now "ariaValueNow",
        aria_value_text set_aria_value_text "ariaValueText",
        aria_col_index_text set_aria_col_index_text "ariaColIndexText",
        aria_row_index_text set_aria_row_index_text "ariaRowIndexText",
    }
}

/// The states of a `CustomStateSet`, in the order of insertion.
impl g::custom_state_set::CustomStateSetImpl for WebState {
    fn size(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        let element = element_of(cx, this)?;
        let states = dom(cx.rt)?.internals(element).map_or(0, |i| i.states.len());
        Ok(u32::try_from(states).unwrap_or(u32::MAX))
    }

    fn pair_at(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Option<(String, String)>> {
        let element = element_of(cx, this)?;
        let state = dom(cx.rt)?
            .internals(element)
            .and_then(|i| i.states.get(index as usize));
        Ok(state.map(|state| (state.clone(), state.clone())))
    }

    fn add(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        let element = element_of(cx, this)?;
        let dom = dom_mut(cx.rt)?;
        if !dom.has_custom_state(element, &value) {
            dom.change_internals(element, true, |i| i.states.push(value));
        }
        Ok(())
    }

    fn clear(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let element = element_of(cx, this)?;
        dom_mut(cx.rt)?.change_internals(element, true, |i| i.states.clear());
        Ok(())
    }

    fn delete(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<bool> {
        let element = element_of(cx, this)?;
        let dom = dom_mut(cx.rt)?;
        if !dom.has_custom_state(element, &value) {
            return Ok(false);
        }
        Ok(dom.change_internals(element, true, |i| i.states.retain(|s| *s != value)))
    }

    fn has(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<bool> {
        let element = element_of(cx, this)?;
        Ok(dom(cx.rt)?.has_custom_state(element, &value))
    }
}
