//! `createPattern` and `CanvasPattern` (HTML "patterns",
//! <https://html.spec.whatwg.org/multipage/canvas.html#patterns>).

use std::rc::Rc;

use swb_canvas::{Matrix, Pattern};
use swb_js::{Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmResult};

use super::styles::prune_patterns;
use super::{data_of, this_context};
use crate::bindings::{self as b, Context, Cx, Exception, Platform};
use crate::canvas_source::{self, Pixels, VectorUse};
use crate::generated as g;
use crate::generated::types::DOMMatrix2DInit;
use crate::state::{WebState, engine_mut};

/// The data of a `CanvasPattern` object.
pub(super) struct PatternData {
    pub(super) pattern: Rc<Pattern>,
    /// The image's bytes in the canvas budget, one charge for all patterns
    /// of the same unchanged pixels (a canvas or bitmap that owns them too
    /// has its own: the charge is high, never low).
    _charge: Rc<swb_canvas::ByteCharge>,
}

impl GenericData for PatternData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    /// The image counts in the canvas budget; the heap sees a part of it, so
    /// that a loop that makes patterns collects them.
    fn heap_size(&self) -> usize {
        size_of::<PatternData>() + self.pattern.bytes() / 16
    }
}

/// The repetition of a `createPattern` argument.
fn repetition(rt: &mut Runtime, value: Value) -> b::Result<(bool, bool)> {
    // `[LegacyNullToEmptyString] DOMString`.
    let text = if value == Value::Null {
        String::new()
    } else {
        b::convert::dom_string(rt, value)?
    };
    match text.as_str() {
        "" | "repeat" => Ok((true, true)),
        "repeat-x" => Ok((true, false)),
        "repeat-y" => Ok((false, true)),
        "no-repeat" => Ok((false, false)),
        other => Err(Exception::dom(
            "SyntaxError",
            format!(
                "The provided type ('{other}') is not one of 'repeat', 'no-repeat', \
                 'repeat-x', or 'repeat-y'."
            ),
        )),
    }
}

/// `createPattern(image, repetition)`: `null` for an image that has no
/// pixels yet.
pub(super) fn create_pattern(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    b::glue::run(
        rt,
        call,
        Context::Operation("CanvasRenderingContext2D", "createPattern"),
        g::DOM_EXCEPTION,
        |rt| {
            let this = this_context(rt, call)?;
            if call.argc() < 2 {
                return Err(Exception::type_error(format!(
                    "2 arguments required, but only {} present.",
                    call.argc()
                )));
            }
            let _ = data_of(rt, this)?;
            let image = rt.arg(call, 0);
            let source = canvas_source::source_of(rt, image)?;
            let value = rt.arg(call, 1);
            let repeat = repetition(rt, value)?;
            let vector = VectorUse {
                default_size: {
                    let canvas = data_of(rt, this)?.canvas.clone();
                    let canvas = canvas
                        .try_borrow()
                        .map_err(|_| Exception::type_error("the canvas is in use"))?;
                    (canvas.width(), canvas.height())
                },
                zoom: &|_| (1.0, 1.0),
            };
            let resolved = canvas_source::resolve(rt, &source, None, &vector)?;
            let Some(budget) = engine_mut(rt)?.canvas_budget() else {
                return Ok(Value::Null);
            };
            let (pixels, clean) = match resolved.pixels {
                Pixels::Shared(pixels, clean) => (pixels, clean),
                Pixels::Transparent => {
                    // Every size of nothing repeats to nothing.
                    let Some(pixels) = canvas_source::blank(rt, &budget, (1, 1)) else {
                        return Ok(Value::Null);
                    };
                    (pixels, true)
                }
                Pixels::Nothing | Pixels::Own => return Ok(Value::Null),
            };
            let mut charge = budget.charge_shared(&pixels);
            if charge.is_none() {
                // Patterns that no state holds any more die first.
                prune_patterns(rt, this)?;
                if canvas_source::collect_for_canvases(rt, &budget) {
                    charge = budget.charge_shared(&pixels);
                }
            }
            let Some(charge) = charge else {
                return Ok(Value::Null);
            };
            let pattern = Pattern::new(pixels, resolved.scale, repeat, clean);
            let realm = call.realm();
            let data = rt.alloc_host_data(PatternData {
                pattern,
                _charge: charge,
            })?;
            let object = rt.new_host_object(realm, g::CANVAS_PATTERN, data)?;
            Ok(Value::Object(object))
        },
    )
}

/// The pattern of a `CanvasPattern` object.
pub(super) fn pattern_of(rt: &Runtime, object: Gc<Object>) -> Option<Rc<Pattern>> {
    let (_, swb_js::HostData::Generic(handle)) = rt.host_object(object.into())? else {
        return None;
    };
    rt.heap()
        .generic::<PatternData>(handle)
        .ok()
        .map(|data| Rc::clone(&data.pattern))
}

impl g::canvas_pattern::CanvasPatternImpl for WebState {
    fn set_transform(cx: &mut Cx<'_>, this: Platform, transform: DOMMatrix2DInit) -> b::Result<()> {
        let [a, b_, c, d, e, f] = crate::dom_matrix::values_of_2d_init(&transform)?;
        b::glue::generic_data::<PatternData>(cx.rt, this)?
            .pattern
            .set_transform(&Matrix::new(a, b_, c, d, e, f));
        Ok(())
    }
}
