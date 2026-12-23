//! `WebAssembly.Memory`, `Table`, `Global`, `Tag` and `Exception` (JS API
//! §5.3 to §5.5, §5.7 and §5.8). Each object stands for an entity of the
//! store.

use std::rc::Rc;

use swb_js::{Gc, NativeCall, NativeReturn, Object, Runtime, Value, VmError, VmResult};
use swb_wasm::{Entity, GlobalType, Limits, MAX_PAGES, MAX_TABLE_SIZE, Reference, TableType};
use swb_wasm::{ValType, slots_of};

use super::agent::{Agent, agent, entity_data, new_object, set_extra};
use super::calls::{list_of, new_exception, stack_text};
use super::values::{NOT_A_FUNCTION, exported_reference, has_js_value, to_slot, to_value};
use super::{Kind, argument_error, classes, constructor_object};
use crate::bindings as b;

// --- Arguments ---

/// The entity of `this`.
fn receiver(rt: &Runtime, call: &NativeCall, kind: Kind, name: &str) -> VmResult<Entity> {
    entity_of(rt, call.this(), kind)?.ok_or_else(|| {
        argument_error(
            name,
            &format!("Receiver is not a WebAssembly.{}", kind.name()),
        )
    })
}

/// The entity of a value that is an object of `kind`.
fn entity_of(rt: &Runtime, value: Value, kind: Kind) -> VmResult<Option<Entity>> {
    let class = classes(rt)?.of(kind);
    Ok(entity_data(rt, value, class).map(|data| data.entity))
}

/// The number of an entity that is no reference.
fn number_of(entity: Entity) -> u32 {
    match entity {
        Entity::Instance(number)
        | Entity::Table(number)
        | Entity::Memory(number)
        | Entity::Global(number)
        | Entity::Tag(number)
        | Entity::Reference(
            Reference::Function {
                instance: number, ..
            }
            | Reference::HostFunction(number)
            | Reference::Extern(number)
            | Reference::Exception(number),
        ) => number,
    }
}

/// `[EnforceRange] unsigned long` (Web IDL §3.2.4) with the messages of
/// Chromium; `what` names the value.
fn unsigned(rt: &mut Runtime, name: &str, what: &str, value: Value) -> VmResult<u32> {
    let number = rt.number_of(value)?;
    let problem = if !number.is_finite() {
        "must be convertible to a valid number"
    } else if number.trunc() < 0.0 {
        "must be non-negative"
    } else if number.trunc() > f64::from(u32::MAX) {
        "must be in the unsigned long range"
    } else {
        return Ok(number as u32);
    };
    Err(argument_error(name, &format!("{what} {problem}")))
}

/// A property of a descriptor.
fn property(rt: &mut Runtime, descriptor: Value, name: &str) -> VmResult<Value> {
    let key = rt.key_from_str(name)?;
    let value = rt.get_key(descriptor, key)?;
    b::keep(rt, value);
    Ok(value)
}

/// The members `initial` and `maximum` of a descriptor; `initial` and
/// `maximum` are the largest values that they can have.
fn limits(
    rt: &mut Runtime,
    name: &str,
    descriptor: Value,
    [initial, maximum]: [u32; 2],
) -> VmResult<Limits> {
    let mut read = |member: &str, low: u32, high: u32| -> VmResult<Option<u32>> {
        let value = property(rt, descriptor, member)?;
        if value.is_undefined() {
            return Ok(None);
        }
        let what = format!("Property '{member}'");
        let size = unsigned(rt, name, &what, value)?;
        let problem = if size < low {
            format!("is below the lower bound {low}")
        } else if size > high {
            format!("is above the upper bound {high}")
        } else {
            return Ok(Some(size));
        };
        Err(VmError::range_error(format!(
            "{name}: {what}: value {size} {problem}"
        )))
    };
    let Some(min) = read("initial", 0, initial)? else {
        return Err(argument_error(name, "Property 'initial' is required"));
    };
    let max = read("maximum", min, maximum)?;
    Ok(Limits { min, max })
}

/// A value for the memory or table of the function `name`, or the error
/// `text` when the budget of the page is empty, also after a collection.
fn with_room<T>(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    mut make: impl FnMut(&Agent) -> Option<T>,
    text: &str,
) -> VmResult<T> {
    agent.relieve(rt);
    if let Some(made) = make(agent) {
        return Ok(made);
    }
    agent.collect(rt);
    make(agent).ok_or_else(|| VmError::range_error(text.to_owned()))
}

fn object_of(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    call: &NativeCall,
    kind: Kind,
    entity: Entity,
    proto: Gc<Object>,
) -> VmResult<NativeReturn> {
    let class = classes(rt)?.of(kind);
    let object = new_object(rt, agent, call.realm(), class, entity, Some(proto))?;
    Ok(NativeReturn::Value(object.into()))
}

// --- Memory ---

/// `new WebAssembly.Memory({ initial, maximum })`.
pub(super) fn memory(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Memory()";
    let proto = constructor_object(rt, call, Kind::Memory)?;
    let descriptor = rt.arg(call, 0);
    if !matches!(descriptor, Value::Object(_)) {
        return Err(argument_error(
            NAME,
            "Argument 0 must be a memory descriptor",
        ));
    }
    let limits = limits(rt, NAME, descriptor, [MAX_PAGES; 2])?;
    let shared = property(rt, descriptor, "shared")?;
    if rt.truthy(shared)? {
        if limits.max.is_none() {
            return Err(argument_error(
                NAME,
                "If shared is true, maximum property should be defined.",
            ));
        }
        // swb has no shared memory: a page that asks for threads finds that
        // there are none (`crossOriginIsolated` is false).
        return Err(VmError::range_error(format!(
            "{NAME}: could not allocate shared memory"
        )));
    }
    let agent = agent(rt)?;
    let number = with_room(
        rt,
        &agent,
        |agent| agent.store.borrow_mut().new_memory(limits),
        "WebAssembly.Memory(): could not allocate memory",
    )?;
    object_of(
        rt,
        &agent,
        call,
        Kind::Memory,
        Entity::Memory(number),
        proto,
    )
}

/// `memory.grow(delta)`.
pub(super) fn memory_grow(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Memory.grow()";
    let memory = number_of(receiver(rt, call, Kind::Memory, NAME)?);
    let delta = unsigned(rt, NAME, "Argument 0", rt.arg(call, 0))?;
    let agent = agent(rt)?;
    agent.fetch_memory(rt, memory)?;
    let old = agent.store.borrow_mut().grow_memory(memory, delta);
    agent.return_memories(rt)?;
    match old {
        Some(old) => Ok(NativeReturn::Value(Value::number(f64::from(old)))),
        None => Err(VmError::range_error(format!(
            "{NAME}: Maximum memory size exceeded"
        ))),
    }
}

/// `get memory.buffer`.
pub(super) fn memory_buffer(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Memory.buffer";
    let memory = number_of(receiver(rt, call, Kind::Memory, NAME)?);
    let agent = agent(rt)?;
    let Value::Object(owner) = call.this() else {
        return Err(VmError::invariant("a memory that is no object"));
    };
    let buffer = agent.buffer(rt, call.realm(), memory, owner)?;
    Ok(NativeReturn::Value(buffer.into()))
}

// --- Table ---

/// `ToWebAssemblyValue` of an element; an error with the message `text` for
/// a value that is no function reference.
fn element(
    rt: &mut Runtime,
    agent: &Agent,
    ty: ValType,
    value: Value,
    text: &str,
) -> VmResult<u64> {
    if ty == ValType::FuncRef && value != Value::Null && exported_reference(rt, value)?.is_none() {
        return Err(VmError::type_error(text.to_owned()));
    }
    to_slot(rt, agent, value, ty)
}

/// The value of a new element when the script gives none: `undefined` for
/// `externref`, `null` for a function (JS API "`DefaultValue`").
fn default_element(ty: ValType) -> Value {
    if ty == ValType::ExternRef {
        Value::Undefined
    } else {
        Value::Null
    }
}

/// `new WebAssembly.Table({ element, initial, maximum }, value)`.
pub(super) fn table(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Table()";
    let proto = constructor_object(rt, call, Kind::Table)?;
    let descriptor = rt.arg(call, 0);
    if !matches!(descriptor, Value::Object(_)) {
        return Err(argument_error(
            NAME,
            "Argument 0 must be a table descriptor",
        ));
    }
    let element_type = property(rt, descriptor, "element")?;
    let element_type = match &*rt.to_rust_string(element_type)? {
        "anyfunc" => ValType::FuncRef,
        "externref" => ValType::ExternRef,
        _ => {
            return Err(argument_error(
                NAME,
                "Descriptor property 'element' must be a WebAssembly reference type",
            ));
        }
    };
    let limits = limits(rt, NAME, descriptor, [MAX_TABLE_SIZE, u32::MAX])?;
    let agent = agent(rt)?;
    let value = if call.argc() > 1 && !rt.arg(call, 1).is_undefined() {
        rt.arg(call, 1)
    } else {
        default_element(element_type)
    };
    let slot = element(
        rt,
        &agent,
        element_type,
        value,
        &format!(
            "{NAME}: Argument 2 must be undefined or a value of type compatible with the type of \
             the new table: {NOT_A_FUNCTION}."
        ),
    )?;
    let ty = TableType {
        element: element_type,
        limits,
    };
    let held = agent.store.borrow_mut().hold(slot);
    let made = with_room(
        rt,
        &agent,
        |agent| agent.store.borrow_mut().new_table(ty, slot),
        "WebAssembly.Table(): could not allocate table",
    );
    agent.store.borrow_mut().release(held);
    object_of(rt, &agent, call, Kind::Table, Entity::Table(made?), proto)
}

/// The type of the table of `this`, and its number.
fn table_receiver(
    rt: &mut Runtime,
    call: &NativeCall,
    name: &str,
) -> VmResult<(Rc<Agent>, u32, TableType)> {
    let table = number_of(receiver(rt, call, Kind::Table, name)?);
    let agent = agent(rt)?;
    let ty = agent.store.borrow().table_type(table);
    let ty = ty.ok_or(VmError::invariant("a table without an entity"))?;
    Ok((agent, table, ty))
}

/// `get table.length`.
pub(super) fn table_length(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let (_, _, ty) = table_receiver(rt, call, "WebAssembly.Table.length")?;
    Ok(NativeReturn::Value(Value::number(f64::from(ty.limits.min))))
}

/// `table.grow(delta, value)`.
pub(super) fn table_grow(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Table.grow()";
    let (agent, table, ty) = table_receiver(rt, call, NAME)?;
    let delta = unsigned(rt, NAME, "Argument 0", rt.arg(call, 0))?;
    let value = if call.argc() > 1 && !rt.arg(call, 1).is_undefined() {
        rt.arg(call, 1)
    } else {
        default_element(ty.element)
    };
    let text = format!("{NAME}: Argument 1 is invalid: {NOT_A_FUNCTION}");
    let slot = element(rt, &agent, ty.element, value, &text)?;
    match agent.store.borrow_mut().table_grow(table, delta, slot) {
        Some(old) => Ok(NativeReturn::Value(Value::number(f64::from(old)))),
        None => Err(VmError::range_error(format!(
            "{NAME}: failed to grow table by {delta}"
        ))),
    }
}

/// The `RangeError` of an index past the end of a table.
fn invalid_address(name: &str, index: u32, ty: TableType) -> VmError {
    let element = if ty.element == ValType::FuncRef {
        "funcref"
    } else {
        "externref"
    };
    VmError::range_error(format!(
        "{name}: invalid address {index} in {element} table of size {}",
        ty.limits.min
    ))
}

/// `table.get(index)`.
pub(super) fn table_get(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Table.get()";
    let (agent, table, ty) = table_receiver(rt, call, NAME)?;
    let index = unsigned(rt, NAME, "Argument 0", rt.arg(call, 0))?;
    // The conversion of the index can have grown the table.
    let slot = agent.store.borrow().table_get(table, index);
    let slot = slot.ok_or_else(|| invalid_address(NAME, index, ty))?;
    let value = to_value(rt, &agent, call.realm(), slot, ty.element)?;
    Ok(NativeReturn::Value(value))
}

/// `table.set(index, value)`.
pub(super) fn table_set(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Table.set()";
    let (agent, table, ty) = table_receiver(rt, call, NAME)?;
    let index = unsigned(rt, NAME, "Argument 0", rt.arg(call, 0))?;
    if agent.store.borrow().table_get(table, index).is_none() {
        return Err(invalid_address(NAME, index, ty));
    }
    let value = if call.argc() > 1 {
        rt.arg(call, 1)
    } else {
        default_element(ty.element)
    };
    let text = format!("{NAME}: Argument 1 is invalid for table: {NOT_A_FUNCTION}");
    let slot = element(rt, &agent, ty.element, value, &text)?;
    agent.store.borrow_mut().table_set(table, index, slot);
    Ok(NativeReturn::Value(Value::Undefined))
}

// --- Global ---

/// The type that a string names in the API (`ValueType`).
fn value_type(text: &str) -> Option<ValType> {
    Some(match text {
        "i32" => ValType::I32,
        "i64" => ValType::I64,
        "f32" => ValType::F32,
        "f64" => ValType::F64,
        "v128" => ValType::V128,
        "externref" => ValType::ExternRef,
        "anyfunc" => ValType::FuncRef,
        "exnref" => ValType::ExnRef,
        _ => return None,
    })
}

/// `new WebAssembly.Global({ value, mutable }, value)`.
pub(super) fn global(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Global()";
    let proto = constructor_object(rt, call, Kind::Global)?;
    let descriptor = rt.arg(call, 0);
    if !matches!(descriptor, Value::Object(_)) {
        return Err(argument_error(
            NAME,
            "Argument 0 must be a global descriptor",
        ));
    }
    let mutable = property(rt, descriptor, "mutable")?;
    let mutable = rt.truthy(mutable)?;
    let ty = property(rt, descriptor, "value")?;
    let ty = rt.to_rust_string(ty)?;
    let Some(ty) = value_type(&ty) else {
        return Err(argument_error(
            NAME,
            "Descriptor property 'value' must be a WebAssembly type",
        ));
    };
    let agent = agent(rt)?;
    let value = rt.arg(call, 1);
    let slot = match ty {
        ValType::V128 => {
            return Err(argument_error(
                NAME,
                "A global of type 'v128' cannot be created in JavaScript",
            ));
        }
        ValType::ExnRef => 0,
        ValType::FuncRef if !value.is_undefined() => {
            element(rt, &agent, ty, value, &format!("{NAME}: {NOT_A_FUNCTION}"))?
        }
        ValType::ExternRef => to_slot(rt, &agent, value, ty)?,
        _ if value.is_undefined() => 0,
        _ => to_slot(rt, &agent, value, ty)?,
    };
    let ty = GlobalType { value: ty, mutable };
    let number = agent.store.borrow_mut().new_global(ty, [slot, 0]);
    object_of(
        rt,
        &agent,
        call,
        Kind::Global,
        Entity::Global(number),
        proto,
    )
}

/// The value of the global of `this`.
fn read_global(rt: &mut Runtime, call: &NativeCall, name: &str) -> VmResult<NativeReturn> {
    let global = number_of(receiver(rt, call, Kind::Global, name)?);
    let agent = agent(rt)?;
    let found = agent.store.borrow().global(global);
    let (ty, [slot, _]) = found.ok_or(VmError::invariant("a global without an entity"))?;
    if !has_js_value(ty.value) {
        return Err(VmError::type_error(format!(
            "{name}: Can't get the value of {} WebAssembly.Global",
            ty.value
        )));
    }
    let value = to_value(rt, &agent, call.realm(), slot, ty.value)?;
    Ok(NativeReturn::Value(value))
}

/// `get global.value`.
pub(super) fn global_value(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    read_global(rt, call, "get WebAssembly.Global.value)")
}

/// `global.valueOf()`.
pub(super) fn global_value_of(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    read_global(rt, call, "WebAssembly.Global.valueOf()")
}

/// `set global.value`.
pub(super) fn set_global_value(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "set WebAssembly.Global.value)";
    let global = number_of(receiver(rt, call, Kind::Global, NAME)?);
    let agent = agent(rt)?;
    let found = agent.store.borrow().global(global);
    let (ty, _) = found.ok_or(VmError::invariant("a global without an entity"))?;
    if !ty.mutable {
        return Err(argument_error(
            NAME,
            "Can't set the value of an immutable global.",
        ));
    }
    if !has_js_value(ty.value) {
        return Err(argument_error(
            NAME,
            &format!("Can't set the value of {} WebAssembly.Global", ty.value),
        ));
    }
    let value = rt.arg(call, 0);
    let text = format!("{NAME}: {NOT_A_FUNCTION}");
    let slot = element(rt, &agent, ty.value, value, &text)?;
    agent.store.borrow_mut().set_global(global, [slot, 0]);
    Ok(NativeReturn::Value(Value::Undefined))
}

// --- Tag and Exception ---

/// `WebAssembly.JSTag`: the tag of the values that scripts throw.
pub(super) fn js_tag(rt: &mut Runtime, realm: u32) -> VmResult<Value> {
    let agent = agent(rt)?;
    let entity = Entity::Tag(agent.store.borrow().js_tag());
    if let Some(object) = agent.object(entity) {
        return Ok(object.into());
    }
    let class = classes(rt)?.of(Kind::Tag);
    Ok(new_object(rt, &agent, realm, class, entity, None)?.into())
}

/// `new WebAssembly.Tag({ parameters })`.
pub(super) fn tag(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Tag()";
    let proto = constructor_object(rt, call, Kind::Tag)?;
    let descriptor = rt.arg(call, 0);
    if !matches!(descriptor, Value::Object(_)) {
        return Err(argument_error(NAME, "Argument 0 must be a tag type"));
    }
    let parameters = property(rt, descriptor, "parameters")?;
    if !matches!(parameters, Value::Object(_)) {
        return Err(argument_error(
            NAME,
            "Argument 0 must be a tag type with 'parameters'",
        ));
    }
    let mut types = Vec::new();
    for (index, value) in list_of(rt, parameters)?.into_iter().enumerate() {
        let text = rt.to_rust_string(value)?;
        let Some(ty) = value_type(&text) else {
            return Err(argument_error(
                NAME,
                &format!("Argument 0 parameter type at index #{index} must be a value type"),
            ));
        };
        types.push(ty);
    }
    let agent = agent(rt)?;
    let number = agent.store.borrow_mut().new_tag(&types);
    object_of(rt, &agent, call, Kind::Tag, Entity::Tag(number), proto)
}

/// `new WebAssembly.Exception(tag, values, { traceStack })`.
pub(super) fn exception(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Exception()";
    let proto = constructor_object(rt, call, Kind::Exception)?;
    let Some(Entity::Tag(tag)) = entity_of(rt, rt.arg(call, 0), Kind::Tag)? else {
        return Err(argument_error(NAME, "Argument 0 must be a WebAssembly tag"));
    };
    let agent = agent(rt)?;
    if tag == agent.store.borrow().js_tag() {
        return Err(argument_error(
            NAME,
            "Argument 0 cannot be WebAssembly.JSTag",
        ));
    }
    let values = rt.arg(call, 1);
    if !matches!(values, Value::Object(_)) {
        return Err(argument_error(
            NAME,
            "Exception values must be an iterable object",
        ));
    }
    let types: Vec<ValType> = agent.store.borrow().tag_params(tag).to_vec();
    let values = list_of(rt, values)?;
    if values.len() != types.len() {
        return Err(argument_error(
            NAME,
            "Number of exception values does not match signature length",
        ));
    }
    let held = agent.store.borrow_mut().hold(0);
    let mut slots = Vec::with_capacity(slots_of(&types) as usize);
    let mut converted = Ok(());
    for (value, &ty) in values.into_iter().zip(&types) {
        match to_slot(rt, &agent, value, ty) {
            Ok(slot) => {
                agent.store.borrow_mut().hold(slot);
                slots.push(slot);
            }
            Err(error) => {
                converted = Err(error);
                break;
            }
        }
    }
    let number = converted.and_then(|()| new_exception(rt, &agent, tag, &slots));
    agent.store.borrow_mut().release(held);
    let number = number?;
    let options = rt.arg(call, 2);
    let entity = Entity::Reference(Reference::Exception(number));
    let class = classes(rt)?.of(Kind::Exception);
    let object = new_object(rt, &agent, call.realm(), class, entity, Some(proto))?;
    if matches!(options, Value::Object(_)) {
        let trace = property(rt, options, "traceStack")?;
        if rt.truthy(trace)? {
            let stack = stack_text(rt)?;
            set_extra(rt, object, stack)?;
        }
    }
    Ok(NativeReturn::Value(object.into()))
}

/// The exception of `this` and the tag of the argument 0.
fn exception_receiver(
    rt: &mut Runtime,
    call: &NativeCall,
    name: &str,
) -> VmResult<(Rc<Agent>, u32, bool)> {
    let exception = number_of(receiver(rt, call, Kind::Exception, name)?);
    let Some(Entity::Tag(tag)) = entity_of(rt, rt.arg(call, 0), Kind::Tag)? else {
        return Err(argument_error(name, "Argument 0 must be a WebAssembly.Tag"));
    };
    let agent = agent(rt)?;
    let same = agent
        .store
        .borrow()
        .exception(exception)
        .is_some_and(|(own, _)| own == tag);
    Ok((agent, exception, same))
}

/// `exception.is(tag)`.
pub(super) fn exception_is(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let (_, _, same) = exception_receiver(rt, call, "WebAssembly.Exception.is()")?;
    Ok(NativeReturn::Value(Value::Bool(same)))
}

/// `exception.getArg(tag, index)`.
pub(super) fn exception_argument(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Exception.getArg()";
    let (agent, exception, same) = exception_receiver(rt, call, NAME)?;
    let index = unsigned(rt, NAME, "Index", rt.arg(call, 1))?;
    if !same {
        return Err(argument_error(
            NAME,
            "First argument does not match the exception tag",
        ));
    }
    let found = {
        let store = agent.store.borrow();
        store.exception(exception).and_then(|(tag, slots)| {
            let types = store.tag_params(tag);
            let &ty = types.get(index as usize)?;
            let before = types.get(..index as usize)?;
            Some((ty, *slots.get(slots_of(before) as usize)?))
        })
    };
    let Some((ty, slot)) = found else {
        return Err(VmError::range_error(format!("{NAME}: Index out of range")));
    };
    let value = to_value(rt, &agent, call.realm(), slot, ty)?;
    Ok(NativeReturn::Value(value))
}

/// `get exception.stack`.
pub(super) fn exception_stack(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Exception.stack";
    receiver(rt, call, Kind::Exception, NAME)?;
    let class = classes(rt)?.of(Kind::Exception);
    let stack = entity_data(rt, call.this(), class).map(|data| data.extra);
    Ok(NativeReturn::Value(stack.unwrap_or_default()))
}
