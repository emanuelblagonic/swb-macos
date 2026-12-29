//! The number members of controls: `value`, `max` and `position` of
//! `progress` and the six numbers of `meter` (ADR 0173), and
//! `valueAsNumber`, `valueAsDate`, `stepUp()` and `stepDown()` of `input`.
//!
//! <https://html.spec.whatwg.org/multipage/input.html#common-input-element-apis>
//!
//! The rules of `input` (which types have numbers and dates, rounding, the step
//! arithmetic) are the engine's (`EngineHost::control_number` and the calls
//! next to it); this module converts the script values and the errors. The
//! messages are Chromium 148's (probe `dom-control-members`).

use swb_dom::{ElementData, NodeId, float_text, parse_float};
use swb_js::{Gc, Object, Slots};

use crate::bindings::{self as b, Cx, Exception};
use crate::dom::{ElementList, lists};
use crate::generated as g;
use crate::host::StepError;
use crate::state::{WebState, dom, engine_mut};

/// The number of the attribute `name`.
fn number(e: &ElementData, name: &str) -> Option<f64> {
    parse_float(e.attr(name)?)
}

/// Reads something of the attributes of `node`.
fn read(cx: &Cx<'_>, node: NodeId, f: impl FnOnce(&ElementData) -> f64) -> b::Result<f64> {
    Ok(dom(cx.rt)?.element(node).map_or(0.0, f))
}

fn write(cx: &mut Cx<'_>, node: NodeId, name: &str, x: f64) -> b::Result<()> {
    super::set_attribute(cx, node, name, &float_text(x))
}

/// The maximum of a `progress`.
fn progress_max(e: &ElementData) -> f64 {
    number(e, "max").filter(|&max| max > 0.0).unwrap_or(1.0)
}

/// The current value of a `progress`.
fn progress_value(e: &ElementData) -> f64 {
    let value = number(e, "value").unwrap_or(0.0);
    value.clamp(0.0, progress_max(e))
}

/// <https://html.spec.whatwg.org/multipage/form-elements.html#the-progress-element>
impl g::html_progress_element::HTMLProgressElementImpl for WebState {
    fn value(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, progress_value)
    }

    /// Chromium sets no value below 0 (measured).
    fn set_value(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "value", value.max(0.0))
    }

    fn max(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, progress_max)
    }

    /// A maximum that is not above 0 changes nothing (HTML "limited to only
    /// positive numbers").
    fn set_max(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        if value > 0.0 {
            write(cx, this, "max", value)?;
        }
        Ok(())
    }

    fn position(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| {
            if e.has_attr("value") {
                progress_value(e) / progress_max(e)
            } else {
                -1.0
            }
        })
    }

    fn labels(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Gc<Object>> {
        lists::element_list(cx, this, ElementList::Labels)
    }
}

/// The numbers of a `meter`, each within the bounds of the earlier ones.
/// <https://html.spec.whatwg.org/multipage/form-elements.html#the-meter-element>
struct Meter {
    min: f64,
    max: f64,
    value: f64,
    low: f64,
    high: f64,
    optimum: f64,
}

impl Meter {
    fn of(e: &ElementData) -> Meter {
        let min = number(e, "min").unwrap_or(0.0);
        let max = number(e, "max").unwrap_or(1.0).max(min);
        let low = number(e, "low").unwrap_or(min).clamp(min, max);
        Meter {
            min,
            max,
            value: number(e, "value").unwrap_or(0.0).clamp(min, max),
            low,
            high: number(e, "high").unwrap_or(max).clamp(low, max),
            optimum: number(e, "optimum")
                .unwrap_or(f64::midpoint(min, max))
                .clamp(min, max),
        }
    }
}

impl g::html_meter_element::HTMLMeterElementImpl for WebState {
    fn value(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| Meter::of(e).value)
    }

    fn set_value(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "value", value)
    }

    fn min(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| Meter::of(e).min)
    }

    fn set_min(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "min", value)
    }

    fn max(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| Meter::of(e).max)
    }

    fn set_max(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "max", value)
    }

    fn low(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| Meter::of(e).low)
    }

    fn set_low(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "low", value)
    }

    fn high(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| Meter::of(e).high)
    }

    fn set_high(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "high", value)
    }

    fn optimum(cx: &mut Cx<'_>, this: NodeId) -> b::Result<f64> {
        read(cx, this, |e| Meter::of(e).optimum)
    }

    fn set_optimum(cx: &mut Cx<'_>, this: NodeId, value: f64) -> b::Result<()> {
        write(cx, this, "optimum", value)
    }

    fn labels(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Gc<Object>> {
        lists::element_list(cx, this, ElementList::Labels)
    }
}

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
