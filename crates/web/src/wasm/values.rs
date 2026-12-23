//! The conversions between JavaScript values and WebAssembly values (JS API
//! §5.6, "`ToJSValue`" and "`ToWebAssemblyValue`",
//! <https://webassembly.github.io/spec/js-api/#tojsvalue>), and the platform
//! object of each entity.

use std::rc::Rc;

use swb_js::{Gc, Object, Runtime, Value, VmError, VmResult};
use swb_wasm::{Entity, Reference, ValType};

use super::agent::{Agent, entity_data, new_object};
use super::calls::exported_function_native;
use super::{Kind, classes};
use crate::bindings as b;

/// Chromium's message for a value that has no JavaScript counterpart, and for
/// an argument of the type `funcref` that is no exported function.
const INCOMPATIBLE: &str = "type incompatibility when transforming from/to JS";

/// Chromium's words for a value that is no function reference.
pub(super) const NOT_A_FUNCTION: &str =
    "function-typed object must be null (if nullable) or a Wasm function object";

/// Whether a value of the type can go to a script.
pub(super) fn has_js_value(ty: ValType) -> bool {
    !matches!(ty, ValType::V128 | ValType::ExnRef)
}

/// The error of a call whose type has a value that scripts cannot have.
pub(super) fn incompatible() -> VmError {
    VmError::type_error(INCOMPATIBLE)
}

/// `ToWebAssemblyValue(value, ty)`: the slots of the value. Can run script
/// code. A reference in the result is not held.
pub(super) fn to_slot(rt: &mut Runtime, agent: &Agent, value: Value, ty: ValType) -> VmResult<u64> {
    Ok(match ty {
        ValType::I32 => u64::from(rt.int32_of(value)? as u32),
        ValType::I64 => rt.int64_of(value)? as u64,
        ValType::F32 => u64::from((rt.number_of(value)? as f32).to_bits()),
        ValType::F64 => rt.number_of(value)?.to_bits(),
        ValType::FuncRef => Reference::slot_or_null(function_reference(rt, value)?),
        ValType::ExternRef => match value {
            Value::Null => 0,
            _ => agent.add_value(rt, value)?.slot(),
        },
        ValType::V128 | ValType::ExnRef => return Err(incompatible()),
    })
}

/// The reference of an exported function, `None` for `null`; an error for
/// another value.
pub(super) fn function_reference(rt: &Runtime, value: Value) -> VmResult<Option<Reference>> {
    if value == Value::Null {
        return Ok(None);
    }
    exported_reference(rt, value)?
        .map(Some)
        .ok_or_else(incompatible)
}

/// The reference that an exported function stands for; `None` for another
/// value.
pub(super) fn exported_reference(rt: &Runtime, value: Value) -> VmResult<Option<Reference>> {
    let Value::Object(function) = value else {
        return Ok(None);
    };
    let Some(slot) = rt.function_slot(function) else {
        return Ok(None);
    };
    let class = classes(rt)?.of(Kind::Function);
    Ok(match entity_data(rt, slot, class).map(|data| data.entity) {
        Some(Entity::Reference(reference)) => Some(reference),
        _ => None,
    })
}

/// `ToJSValue` of the slot of a value of the type `ty`. The value is recorded
/// in the current handle scope.
pub(super) fn to_value(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    slot: u64,
    ty: ValType,
) -> VmResult<Value> {
    Ok(match ty {
        ValType::I32 => Value::Int(slot as u32 as i32),
        ValType::I64 => rt.bigint_from_int64(slot as i64)?,
        ValType::F32 => Value::number(f64::from(f32::from_bits(slot as u32))),
        ValType::F64 => Value::number(f64::from_bits(slot)),
        ValType::FuncRef => match Reference::from_slot(slot) {
            Some(reference) => function_object(rt, agent, realm, reference, None)?.into(),
            None => Value::Null,
        },
        ValType::ExternRef => match Reference::from_slot(slot) {
            Some(Reference::Extern(number)) => {
                let value = agent.value(number);
                b::keep(rt, value);
                value
            }
            _ => Value::Null,
        },
        ValType::V128 | ValType::ExnRef => return Err(incompatible()),
    })
}

/// The Exported Function of a reference (JS API §5.6 "a new Exported
/// Function"). `index` is its index in the module that exports it, the name of
/// a function that a script made.
pub(super) fn function_object(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    reference: Reference,
    index: Option<u32>,
) -> VmResult<Gc<Object>> {
    let entity = Entity::Reference(reference);
    if let Some(object) = agent.object(entity) {
        b::keep(rt, object.into());
        return Ok(object);
    }
    let index = match reference {
        Reference::Function { index, .. } => index,
        _ => index.unwrap_or(0),
    };
    let length = {
        let store = agent.store.borrow();
        let ty = store.function_type(reference);
        ty.map_or(0, |ty| ty.params.len() as u32)
    };
    let class = classes(rt)?.of(Kind::Function);
    let data = rt.alloc_host_data(super::agent::EntityData {
        agent: Rc::clone(agent),
        entity,
        extra: Value::Undefined,
    })?;
    let inner = rt.new_host_object_with_proto(realm, None, class, data)?;
    b::keep(rt, inner.into());
    let function = rt.new_function_with_slot(
        realm,
        &index.to_string(),
        length,
        exported_function_native,
        inner.into(),
    )?;
    agent.keep_object(entity, function);
    Ok(function)
}

/// The platform object of an entity that an instance exports.
pub(super) fn entity_object(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    entity: Entity,
    index: u32,
) -> VmResult<Gc<Object>> {
    let kind = match entity {
        Entity::Reference(reference) => {
            return function_object(rt, agent, realm, reference, Some(index));
        }
        Entity::Memory(_) => Kind::Memory,
        Entity::Table(_) => Kind::Table,
        Entity::Global(_) => Kind::Global,
        Entity::Tag(_) => Kind::Tag,
        Entity::Instance(_) => Kind::Instance,
    };
    if let Some(object) = agent.object(entity) {
        b::keep(rt, object.into());
        return Ok(object);
    }
    let class = classes(rt)?.of(kind);
    new_object(rt, agent, realm, class, entity, None)
}
