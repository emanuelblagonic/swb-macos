//! The queuing strategies (Streams §7, <https://streams.spec.whatwg.org/#qs>):
//! `ByteLengthQueuingStrategy` and `CountQueuingStrategy`, their `size`
//! functions (one of each per realm, §7.2.2 and §7.3.2), and
//! `ExtractHighWaterMark` and `ExtractSizeAlgorithm` of the stream
//! constructors (§7.4).

use swb_js::{Gc, GenericData, NativeCall, NativeReturn, Object, Runtime, Tracer, Value, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::{Function, QueuingStrategy, QueuingStrategyInit};
use crate::state::{WebState, state_mut};

/// `[[highWaterMark]]` of a strategy.
struct StrategyData {
    high_water_mark: f64,
}

impl GenericData for StrategyData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        8
    }
}

/// `ExtractHighWaterMark(strategy, defaultHWM)`.
pub(crate) fn extract_high_water_mark(strategy: &QueuingStrategy, default: f64) -> b::Result<f64> {
    match strategy.high_water_mark {
        None => Ok(default),
        Some(value) if value.is_nan() || value < 0.0 => Err(Exception::range_error(
            "A queuing strategy's highWaterMark property must be a nonnegative, non-NaN number",
        )),
        Some(value) => Ok(value),
    }
}

/// `ExtractSizeAlgorithm(strategy)`: the page's function, or `None` (an
/// algorithm that returns 1). The member is `any` in swb's IDL: a value
/// that is not a function is Chromium's `TypeError` here.
pub(crate) fn size_algorithm(
    rt: &mut Runtime,
    strategy: &QueuingStrategy,
) -> b::Result<Option<Gc<Object>>> {
    let size = strategy.size.unwrap_or(Value::Undefined);
    match size {
        Value::Undefined => Ok(None),
        Value::Object(object) if rt.callable(size)? => Ok(Some(object)),
        _ => Err(Exception::type_error(
            "A queuing strategy's size property must be a function",
        )),
    }
}

/// The size function of the realm of `this`: index 0 for byte length, 1
/// for count, made at its first use.
fn size_function(rt: &mut Runtime, this: Platform, index: usize) -> b::Result<Gc<Object>> {
    let realm = super::realm_of(rt, this.object);
    let functions = &state_mut(rt)?.streams.size_functions;
    if let Some(function) = functions
        .iter()
        .find(|(r, _)| *r == realm)
        .and_then(|(_, f)| f[index])
    {
        return Ok(function);
    }
    let function = if index == 0 {
        rt.new_host_method(realm, "size", 1, byte_length_size)?
    } else {
        rt.new_host_method(realm, "size", 0, count_size)?
    };
    let functions = &mut state_mut(rt)?.streams.size_functions;
    if let Some((_, f)) = functions.iter_mut().find(|(r, _)| *r == realm) {
        f[index] = Some(function);
    } else {
        let mut f = [None, None];
        f[index] = Some(function);
        functions.push((realm, f));
    }
    Ok(function)
}

/// The byte length queuing strategy size function: `GetV(chunk,
/// "byteLength")`.
fn byte_length_size(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let chunk = rt.arg(call, 0);
    let key = rt.key_from_str("byteLength")?;
    Ok(NativeReturn::Value(rt.get_key(chunk, key)?))
}

/// The count queuing strategy size function: 1.
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of a native function"
)]
fn count_size(_rt: &mut Runtime, _call: &NativeCall) -> VmResult<NativeReturn> {
    Ok(NativeReturn::Value(Value::Int(1)))
}

/// A new strategy object for a constructor.
fn construct(cx: &mut Cx<'_>, init: &QueuingStrategyInit) -> b::Result<Gc<Object>> {
    let data = cx.rt.alloc_host_data(StrategyData {
        high_water_mark: init.high_water_mark,
    })?;
    Ok(cx.new_instance::<WebState>(data)?)
}

impl g::byte_length_queuing_strategy::ByteLengthQueuingStrategyImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, init: QueuingStrategyInit) -> b::Result<Gc<Object>> {
        construct(cx, &init)
    }

    fn high_water_mark(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        Ok(b::glue::generic_data::<StrategyData>(cx.rt, this)?.high_water_mark)
    }

    fn size(cx: &mut Cx<'_>, this: Platform) -> b::Result<Function> {
        size_function(cx.rt, this, 0).map(Function)
    }
}

impl g::count_queuing_strategy::CountQueuingStrategyImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, init: QueuingStrategyInit) -> b::Result<Gc<Object>> {
        construct(cx, &init)
    }

    fn high_water_mark(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        Ok(b::glue::generic_data::<StrategyData>(cx.rt, this)?.high_water_mark)
    }

    fn size(cx: &mut Cx<'_>, this: Platform) -> b::Result<Function> {
        size_function(cx.rt, this, 1).map(Function)
    }
}
