//! `WebAssembly.Instance` (JS API §5.2,
//! <https://webassembly.github.io/spec/js-api/#instances>): the read of the
//! imports, the instantiation and the exports object.

use std::rc::Rc;
use std::sync::Arc;

use swb_js::{Attributes, Gc, NativeCall, NativeReturn, Object, Runtime, Value, VmError, VmResult};
use swb_wasm::{Entity, GlobalType, Import, ImportType, LinkError, Module, Reference, ValType};

use super::agent::{Agent, agent, entity_data, new_object, set_extra};
use super::calls::call_start;
use super::module::module_of;
use super::values::{NOT_A_FUNCTION, entity_object, exported_reference, to_slot};
use super::{ErrorClass, Kind, argument_error, classes, constructor_object, error};
use crate::bindings as b;

/// `new WebAssembly.Instance(module, imports)`.
pub(super) fn construct(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    const NAME: &str = "WebAssembly.Instance()";
    let proto = constructor_object(rt, call, Kind::Instance)?;
    let Some(module) = module_of(rt, rt.arg(call, 0)) else {
        return Err(argument_error(
            NAME,
            "Argument 0 must be a WebAssembly.Module",
        ));
    };
    let imports = rt.arg(call, 1);
    check_imports(NAME, imports)?;
    let instance = instantiate(rt, call.realm(), NAME, &module, imports, Some(proto))?;
    Ok(NativeReturn::Value(instance.into()))
}

/// `get exports` of an instance.
pub(super) fn exports(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let class = classes(rt)?.of(Kind::Instance);
    match entity_data(rt, call.this(), class) {
        Some(data) => Ok(NativeReturn::Value(data.extra)),
        None => Err(argument_error(
            "WebAssembly.Instance.exports",
            "Receiver is not a WebAssembly.Instance",
        )),
    }
}

/// The check of the import object before anything runs.
pub(super) fn check_imports(name: &str, imports: Value) -> VmResult<()> {
    match imports {
        Value::Undefined | Value::Object(_) => Ok(()),
        _ => Err(argument_error(name, "Argument 1 must be an object")),
    }
}

/// Instantiates a module with an import object: the `WebAssembly.Instance`.
/// `name` is the function for the messages.
pub(super) fn instantiate(
    rt: &mut Runtime,
    realm: u32,
    name: &str,
    module: &Arc<Module>,
    imports: Value,
    proto: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    let agent = agent(rt)?;
    let held = agent.store.borrow_mut().hold(0);
    let result = instantiate_held(rt, &agent, realm, name, module, imports, proto);
    agent.store.borrow_mut().release(held);
    result
}

fn instantiate_held(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    name: &str,
    module: &Arc<Module>,
    imports: Value,
    proto: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    let values = read_imports(rt, name, module, imports)?;
    let mut entities = Vec::with_capacity(values.len());
    for (index, (import, value)) in module.imports().iter().zip(values).enumerate() {
        let entity = import_entity(rt, agent, module, import, value)?
            .map_err(|text| link_error(rt, realm, name, &import.error(index, text)))?;
        // A function or global that this import made has no other root.
        agent.store.borrow_mut().hold_entity(entity);
        let checked = agent.store.borrow().check_import(module, index, entity);
        checked.map_err(|failure| link_error(rt, realm, name, &failure))?;
        entities.push(entity);
    }
    agent.relieve(rt);
    for entity in &entities {
        if let Entity::Memory(memory) = entity {
            agent.fetch_memory(rt, *memory)?;
        }
    }
    let mut made = agent.store.borrow_mut().instantiate(module, &entities);
    if matches!(made, Err(LinkError::Memory(_))) {
        // The memory of dead instances can be enough.
        agent.collect(rt);
        made = agent.store.borrow_mut().instantiate(module, &entities);
    }
    if let Ok(number) = made {
        agent
            .store
            .borrow_mut()
            .hold_entity(Entity::Instance(number));
    }
    agent.return_memories(rt)?;
    let number = made.map_err(|failure| link_error(rt, realm, name, &failure))?;
    let class = classes(rt)?.of(Kind::Instance);
    let entity = Entity::Instance(number);
    let instance = new_object(rt, agent, realm, class, entity, proto)?;
    let exports = exports_object(rt, agent, realm, module, number)?;
    set_extra(rt, instance, exports.into())?;
    let start = agent.store.borrow().start_function(number);
    if let Some(start) = start {
        call_start(rt, agent, realm, start)?;
    }
    Ok(instance)
}

/// The error of a failed instantiation.
fn link_error(rt: &mut Runtime, realm: u32, name: &str, failure: &LinkError) -> VmError {
    let text = format!("{name}: {failure}");
    match failure {
        LinkError::Import(_) => error(rt, realm, ErrorClass::Link, &text),
        LinkError::Segment(_) => error(rt, realm, ErrorClass::Runtime, &text),
        LinkError::Memory(_) => VmError::range_error(text),
    }
}

/// "Read the imports": the value of each import. The values are recorded in
/// the current handle scope.
fn read_imports(
    rt: &mut Runtime,
    name: &str,
    module: &Module,
    imports: Value,
) -> VmResult<Vec<Value>> {
    if module.imports().is_empty() {
        return Ok(Vec::new());
    }
    if !matches!(imports, Value::Object(_)) {
        return Err(argument_error(
            name,
            "Imports argument must be present and must be an object",
        ));
    }
    let mut values = Vec::with_capacity(module.imports().len());
    for (index, import) in module.imports().iter().enumerate() {
        let key = rt.key_from_str(&import.module)?;
        let from = rt.get_key(imports, key)?;
        b::keep(rt, from);
        if !matches!(from, Value::Object(_)) {
            return Err(argument_error(
                name,
                &format!(
                    "Import #{index} \"{}\": module is not an object or function",
                    import.module
                ),
            ));
        }
        let key = rt.key_from_str(&import.name)?;
        let value = rt.get_key(from, key)?;
        b::keep(rt, value);
        values.push(value);
    }
    Ok(values)
}

/// The entity for the value of an import, or the text of the `LinkError`.
fn import_entity(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    module: &Module,
    import: &Import,
    value: Value,
) -> VmResult<Result<Entity, &'static str>> {
    let classes = classes(rt)?;
    let entity =
        |rt: &Runtime, kind: Kind| entity_data(rt, value, classes.of(kind)).map(|data| data.entity);
    Ok(match import.ty {
        ImportType::Function(ty) => {
            if !rt.callable(value)? {
                return Ok(Err("function import requires a callable"));
            }
            if let Some(function) = exported_reference(rt, value)? {
                return Ok(Ok(Entity::Reference(function)));
            }
            let callee = agent.add_value(rt, value)?;
            let (Some(ty), Reference::Extern(number)) = (module.ty(ty), callee) else {
                return Err(VmError::invariant("an import without a type"));
            };
            let function = agent.store.borrow_mut().new_host_function(ty, number);
            Ok(Entity::Reference(function))
        }
        ImportType::Table(_) => {
            entity(rt, Kind::Table).ok_or("table import requires a WebAssembly.Table")
        }
        ImportType::Memory(_) => {
            entity(rt, Kind::Memory).ok_or("memory import must be a WebAssembly.Memory object")
        }
        ImportType::Tag(_) => entity(rt, Kind::Tag).ok_or("tag import requires a WebAssembly.Tag"),
        ImportType::Global(ty) => match entity(rt, Kind::Global) {
            Some(global) => Ok(global),
            None => global_import(rt, agent, ty, value)?,
        },
    })
}

/// A value that is no `WebAssembly.Global` for the import of a global.
fn global_import(
    rt: &mut Runtime,
    agent: &Agent,
    ty: GlobalType,
    value: Value,
) -> VmResult<Result<Entity, &'static str>> {
    if ty.mutable {
        return Ok(Err(
            "imported mutable global must be a WebAssembly.Global object",
        ));
    }
    let number = matches!(value, Value::Int(_) | Value::Double(_));
    let fits = match ty.value {
        ValType::I32 | ValType::F32 | ValType::F64 => number,
        ValType::I64 => matches!(value, Value::BigInt(_)),
        ValType::V128 => {
            return Ok(Err(
                "global import of type v128 must be a WebAssembly.Global",
            ));
        }
        ValType::FuncRef => {
            if value != Value::Null && exported_reference(rt, value)?.is_none() {
                return Ok(Err(NOT_A_FUNCTION));
            }
            true
        }
        ValType::ExternRef => true,
        ValType::ExnRef => false,
    };
    if !fits {
        return Ok(Err(
            "global import must be a number, valid Wasm reference, or WebAssembly.Global object",
        ));
    }
    let slot = to_slot(rt, agent, value, ty.value)?;
    let global = agent.store.borrow_mut().new_global(ty, [slot, 0]);
    Ok(Ok(Entity::Global(global)))
}

/// "Create an exports object": frozen, without a prototype.
fn exports_object(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    module: &Module,
    number: u32,
) -> VmResult<Gc<Object>> {
    let object = rt.new_plain_object(realm)?;
    b::keep(rt, object.into());
    rt.set_prototype(object, None)?;
    for export in module.exports() {
        let entity = agent.store.borrow().export(number, export);
        let entity = entity.ok_or(VmError::invariant("an export of nothing"))?;
        let value = entity_object(rt, agent, realm, entity, export.index)?;
        rt.define_value(
            object,
            &export.name,
            value.into(),
            Attributes {
                writable: false,
                enumerable: true,
                configurable: false,
            },
        )?;
    }
    rt.freeze(object)?;
    Ok(object)
}
