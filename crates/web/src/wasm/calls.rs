//! Calls between scripts and WebAssembly code (JS API §5.6, "call an Exported
//! Function" and "create a host function",
//! <https://webassembly.github.io/spec/js-api/#exported-function-exotic-objects>).
//!
//! The interpreter does not call the host. It returns to [`run`] with an
//! [`Outcome`], and `run` does what the code waits for: a call of a script
//! function, the bytes of a memory, a look at the time limit. A script
//! function can call WebAssembly code again; the calls nest.

use std::rc::Rc;

use swb_js::{NativeCall, NativeReturn, Runtime, ThrowKind, Value, VmError, VmResult};
use swb_wasm::{Activation, Entity, FuncType, Outcome, Reference, Trap, slots_of};

use super::agent::{Agent, agent, entity_data};
use super::values::{has_js_value, incompatible, to_slot, to_value};
use super::{ErrorClass, Kind, classes, error};
use crate::bindings as b;

/// The steps of the interpreter ([`Outcome::Poll`]) that count as one step of a
/// script in the time of the page: a step of the interpreter takes about 1 ns,
/// and the virtual clock counts 5 ns for a step of a script.
const STEPS: u64 = 5;

/// The native of the exported functions; the function carries the entity.
pub(super) fn exported_function_native(
    rt: &mut Runtime,
    call: &NativeCall,
) -> VmResult<NativeReturn> {
    let slot = rt.function_slot(call.callee()).unwrap_or_default();
    let class = classes(rt)?.of(Kind::Function);
    let Some(Entity::Reference(function)) = entity_data(rt, slot, class).map(|data| data.entity)
    else {
        return Err(VmError::invariant(
            "an exported function without its entity",
        ));
    };
    let agent = agent(rt)?;
    let ty = agent.store.borrow().function_type(function).cloned();
    let ty = ty.ok_or(VmError::invariant("an exported function without a type"))?;
    let types = ty.params.iter().chain(&*ty.results);
    if !types.copied().all(has_js_value) {
        return Err(incompatible());
    }
    let held = agent.store.borrow_mut().hold(function.slot());
    let result = call_with(rt, &agent, call, function, &ty);
    agent.store.borrow_mut().release(held);
    result.map(NativeReturn::Value)
}

fn call_with(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    call: &NativeCall,
    function: Reference,
    ty: &FuncType,
) -> VmResult<Value> {
    let mut few = [0; 8];
    let mut many = Vec::new();
    let slots = if let Some(few) = few.get_mut(..ty.params.len()) {
        few
    } else {
        many.resize(ty.params.len(), 0);
        many.as_mut_slice()
    };
    for (index, (slot, &param)) in slots.iter_mut().zip(&*ty.params).enumerate() {
        *slot = to_slot(rt, agent, rt.arg(call, index), param)?;
        if param.is_ref() {
            agent.store.borrow_mut().hold(*slot);
        }
    }
    let mut results = [0];
    match run(rt, agent, call.realm(), function, slots, ty, &mut results)? {
        None => match ty.results.first() {
            Some(&result) => {
                if result.is_ref() {
                    agent.store.borrow_mut().hold(results[0]);
                }
                to_value(rt, agent, call.realm(), results[0], result)
            }
            None => Ok(Value::Undefined),
        },
        Some(results) => {
            let mut values = Vec::with_capacity(results.len());
            for &slot in &results {
                agent.store.borrow_mut().hold(slot);
            }
            for (slot, &ty) in results.into_iter().zip(&*ty.results) {
                values.push(to_value(rt, agent, call.realm(), slot, ty)?);
            }
            Ok(rt.new_array_of(call.realm(), &values)?.into())
        }
    }
}

/// Calls a function without parameters and results: the start function of an
/// instance.
pub(super) fn call_start(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    function: Reference,
) -> VmResult<()> {
    let ty = FuncType::default();
    run(rt, agent, realm, function, &[], &ty, &mut [0])?;
    Ok(())
}

/// Calls a function with the slots of its arguments. One result goes to
/// `one`; more come back as a list.
fn run(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    function: Reference,
    arguments: &[u64],
    ty: &FuncType,
    one: &mut [u64; 1],
) -> VmResult<Option<Vec<u64>>> {
    let begun = agent.store.borrow_mut().begin(function, arguments);
    let mut activation = begun.map_err(|trap| trap_error(rt, realm, trap))?;
    let result = drive(rt, agent, realm, &mut activation);
    let mut store = agent.store.borrow_mut();
    let mut list = None;
    if result.is_ok() {
        let results = store.values(&activation, ty.results.len());
        match results {
            [] => {}
            [result] => *one = [*result],
            _ => list = Some(results.to_vec()),
        }
    }
    store.end(&activation);
    drop(store);
    agent.return_memories(rt)?;
    result.map(|()| list)
}

/// Runs an activation to its end.
fn drive(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    activation: &mut Activation,
) -> VmResult<()> {
    let mut outcome = agent.store.borrow_mut().run(activation);
    loop {
        outcome = match outcome {
            Outcome::Done => return Ok(()),
            Outcome::Host(function) => {
                agent.return_memories(rt)?;
                match call_script(rt, agent, realm, activation, function) {
                    Ok(()) => agent.store.borrow_mut().run(activation),
                    Err(thrown) => {
                        let exception = scoped(rt, |rt| {
                            // The end of the script (a time limit) passes.
                            let value = rt.value_of_error(thrown)?;
                            exception_of(rt, agent, value)
                        })?;
                        agent.store.borrow_mut().throw(activation, exception)
                    }
                }
            }
            Outcome::Memory(memory) => {
                agent.fetch_memory(rt, memory)?;
                agent.store.borrow_mut().run(activation)
            }
            Outcome::Poll(steps) => {
                rt.charge_steps(usize::try_from(steps / STEPS).unwrap_or(usize::MAX))?;
                if agent.store.borrow().wants_collection() {
                    agent.collect(rt);
                }
                agent.store.borrow_mut().run(activation)
            }
            Outcome::Trap(trap) => return Err(trap_error(rt, realm, trap)),
            Outcome::Exception(exception) => {
                let value = value_of(rt, agent, realm, exception)?;
                b::keep(rt, value);
                if agent.store.borrow().wants_collection() {
                    agent.collect(rt);
                }
                return Err(VmError::Throw(value));
            }
        };
    }
}

/// The JavaScript error of a trap.
fn trap_error(rt: &mut Runtime, realm: u32, trap: Trap) -> VmError {
    match trap {
        Trap::StackOverflow | Trap::OutOfMemory => VmError::range_error(trap.to_string()),
        Trap::Internal(text) => VmError::invariant(text),
        _ => error(rt, realm, ErrorClass::Runtime, &trap.to_string()),
    }
}

/// Calls the script function of a host function ("run a host function") and
/// gives its results to the code that waits.
fn call_script(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    activation: &Activation,
    function: u32,
) -> VmResult<()> {
    scoped(rt, |rt| {
        call_in_scope(rt, agent, realm, activation, function)
    })
}

/// Runs `f` in a handle scope of its own.
pub(super) fn scoped<T>(
    rt: &mut Runtime,
    f: impl FnOnce(&mut Runtime) -> VmResult<T>,
) -> VmResult<T> {
    let scope = rt.heap_mut().open_scope();
    let result = f(rt);
    let closed = rt.heap_mut().close_scope(scope);
    let value = result?;
    closed?;
    Ok(value)
}

fn call_in_scope(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    activation: &Activation,
    function: u32,
) -> VmResult<()> {
    let (ty, callee) = {
        let store = agent.store.borrow();
        let ty = store.function_type(Reference::HostFunction(function));
        (ty.cloned(), store.host_callee(function))
    };
    let (Some(ty), Some(callee)) = (ty, callee) else {
        return Err(VmError::invariant("a host function without its value"));
    };
    if !ty
        .params
        .iter()
        .chain(&*ty.results)
        .copied()
        .all(has_js_value)
    {
        return Err(incompatible());
    }
    // Each of the types takes one slot.
    let mut few = [Value::Undefined; 8];
    let mut many = Vec::new();
    let arguments = if let Some(few) = few.get_mut(..ty.params.len()) {
        few
    } else {
        many.resize(ty.params.len(), Value::Undefined);
        many.as_mut_slice()
    };
    for (index, (argument, &param)) in arguments.iter_mut().zip(&*ty.params).enumerate() {
        let slot = agent
            .store
            .borrow()
            .values(activation, index + 1)
            .last()
            .copied();
        *argument = to_value(rt, agent, realm, slot.unwrap_or_default(), param)?;
    }
    let value = rt.call(agent.value(callee), Value::Undefined, arguments)?;
    match *ty.results {
        [] => {}
        [result] => {
            let slot = to_slot(rt, agent, value, result)?;
            agent.store.borrow_mut().set_values(activation, &[slot]);
        }
        _ => {
            let held = agent.store.borrow_mut().hold(0);
            let slots = results_of(rt, agent, value, &ty);
            if let Ok(slots) = &slots {
                agent.store.borrow_mut().set_values(activation, slots);
            }
            agent.store.borrow_mut().release(held);
            slots?;
        }
    }
    Ok(())
}

/// The slots of several results: `value` is an iterable of them.
fn results_of(rt: &mut Runtime, agent: &Agent, value: Value, ty: &FuncType) -> VmResult<Vec<u64>> {
    let values = list_of(rt, value)?;
    if values.len() != ty.results.len() {
        return Err(VmError::type_error("multi-return length mismatch"));
    }
    let mut slots = Vec::with_capacity(slots_of(&ty.results) as usize);
    for (value, &ty) in values.into_iter().zip(&*ty.results) {
        let slot = to_slot(rt, agent, value, ty)?;
        agent.store.borrow_mut().hold(slot);
        slots.push(slot);
    }
    Ok(slots)
}

/// The values of an iterable ("`IteratorToList`"), recorded in the current
/// handle scope.
pub(super) fn list_of(rt: &mut Runtime, value: Value) -> VmResult<Vec<Value>> {
    let key = rt.iterator_key();
    let method = match value {
        Value::Undefined | Value::Null => Value::Undefined,
        _ => rt.get_key(value, key)?,
    };
    if !rt.callable(method)? {
        return Err(rt.not_iterable_error(value));
    }
    let mut iterator = rt.iterator_from_method(value, method)?;
    let mut values = Vec::new();
    while let Some(value) = rt.iterator_next(&mut iterator)? {
        b::keep(rt, value);
        if values.len() >= MAX_VALUES {
            return Err(VmError::range_error("too many values"));
        }
        values.push(value);
    }
    Ok(values)
}

/// The longest list that [`list_of`] makes: more than a function type has.
const MAX_VALUES: usize = 1001;

/// The exception of the store for a value that a script threw: that of a
/// `WebAssembly.Exception`, else one with the tag `WebAssembly.JSTag`.
fn exception_of(rt: &mut Runtime, agent: &Rc<Agent>, value: Value) -> VmResult<u32> {
    let class = classes(rt)?.of(Kind::Exception);
    let entity = entity_data(rt, value, class).map(|data| data.entity);
    if let Some(Entity::Reference(Reference::Exception(exception))) = entity {
        return Ok(exception);
    }
    b::keep(rt, value);
    let slot = match value {
        Value::Null => 0,
        _ => agent.add_value(rt, value)?.slot(),
    };
    let held = agent.store.borrow_mut().hold(slot);
    let tag = agent.store.borrow().js_tag();
    let exception = new_exception(rt, agent, tag, &[slot]);
    agent.store.borrow_mut().release(held);
    exception
}

/// A new exception of the store. The host must hold its values.
pub(super) fn new_exception(
    rt: &mut Runtime,
    agent: &Agent,
    tag: u32,
    slots: &[u64],
) -> VmResult<u32> {
    if agent.store.borrow().wants_collection() {
        agent.collect(rt);
    }
    if let Some(exception) = agent.store.borrow_mut().new_exception(tag, slots) {
        return Ok(exception);
    }
    agent.collect(rt);
    let exception = agent.store.borrow_mut().new_exception(tag, slots);
    exception.ok_or_else(|| VmError::range_error(Trap::OutOfMemory.to_string()))
}

/// The value that a script catches for an exception of the store.
fn value_of(rt: &mut Runtime, agent: &Rc<Agent>, realm: u32, exception: u32) -> VmResult<Value> {
    let slot = {
        let store = agent.store.borrow();
        match store.exception(exception) {
            Some((tag, [slot])) if tag == store.js_tag() => Some(*slot),
            _ => None,
        }
    };
    if let Some(slot) = slot {
        return to_value(rt, agent, realm, slot, swb_wasm::ValType::ExternRef);
    }
    let entity = Entity::Reference(Reference::Exception(exception));
    if let Some(object) = agent.object(entity) {
        return Ok(object.into());
    }
    let class = classes(rt)?.of(Kind::Exception);
    let object = super::agent::new_object(rt, agent, realm, class, entity, None)?;
    Ok(object.into())
}

/// The stack of the running frames as a string, for
/// `new WebAssembly.Exception(tag, values, { traceStack: true })`.
pub(super) fn stack_text(rt: &mut Runtime) -> VmResult<Value> {
    let error = rt.new_error(ThrowKind::Error, "")?;
    let key = rt.key_from_str("stack")?;
    rt.get_key(error.into(), key)
}
