//! The number members of `input` controls: `valueAsNumber`, `valueAsDate`,
//! `stepUp()` and `stepDown()`.
//!
//! <https://html.spec.whatwg.org/multipage/input.html#common-input-element-apis>
//!
//! The rules (which types have numbers and dates, rounding, the step
//! arithmetic) are the engine's (`EngineHost::control_number` and the calls
//! next to it); this module converts the script values and the errors. The
//! messages are Chromium 148's (probe `dom-control-members`).

use swb_dom::NodeId;
use swb_js::{Gc, Object, Slots};

use crate::bindings::{self as b, Cx, Exception};
use crate::host::StepError;
use crate::state::engine_mut;

fn invalid_state(message: &'static str) -> Exception {
    Exception::dom("InvalidStateError", message)
}

/// `input.valueAsNumber`: NaN for a type without numbers and for a value
/// that is no number.
pub(super) fn value_as_number(cx: &mut Cx<'_>, node: NodeId) -> b::Result<f64> {
    Ok(engine_mut(cx.rt)?.control_number(node).unwrap_or(f64::NAN))
}

pub(super) fn set_value_as_number(cx: &mut Cx<'_>, node: NodeId, x: f64) -> b::Result<()> {
    if x.is_infinite() {
        return Err(Exception::type_error("The value provided is infinite."));
    }
    let Some(text) = engine_mut(cx.rt)?.control_number_text(node, x) else {
        return Err(invalid_state(
            "This input element does not support Number values.",
        ));
    };
    super::write_control_value(cx, node, &text)
}

/// `input.valueAsDate`: a new `Date` at each read, or `null`.
pub(super) fn value_as_date(cx: &mut Cx<'_>, node: NodeId) -> b::Result<Option<Gc<Object>>> {
    let ms = engine_mut(cx.rt)?.control_date(node);
    let Some(ms) = ms.filter(|ms| ms.is_finite()) else {
        return Ok(None);
    };
    let realm = cx.realm();
    Ok(Some(cx.rt.create_date(realm, ms)?))
}

pub(super) fn set_value_as_date(
    cx: &mut Cx<'_>,
    node: NodeId,
    date: Option<Gc<Object>>,
) -> b::Result<()> {
    let ms = match date {
        None => f64::NAN,
        Some(date) => match cx.rt.slots_of(date)? {
            Slots::Date(ms) => ms,
            _ => return Err(Exception::type_error("The provided value is not a Date.")),
        },
    };
    let Some(text) = engine_mut(cx.rt)?.control_date_text(node, ms) else {
        return Err(invalid_state(
            "This input element does not support Date values.",
        ));
    };
    super::write_control_value(cx, node, &text)
}

/// `stepUp(count)`, and `stepDown` with a negative count. No event fires.
pub(super) fn step(cx: &mut Cx<'_>, node: NodeId, count: f64) -> b::Result<()> {
    match engine_mut(cx.rt)?.control_step(node, count) {
        Ok(Some(value)) => super::write_control_value(cx, node, &value),
        Ok(None) => Ok(()),
        Err(StepError::NotSteppable) => Err(invalid_state("This form element is not steppable.")),
        Err(StepError::NoStep) => Err(invalid_state(
            "This form element does not have an allowed value step.",
        )),
    }
}
