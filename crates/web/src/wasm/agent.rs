//! The WebAssembly store of a runtime and its link with the JavaScript heap
//! (ADR 0070 section 5).
//!
//! **References.** The store names the JavaScript values that WebAssembly
//! code holds by number ([`Agent::add_value`]). The platform objects
//! (`Memory`, exported functions and the others) hold an [`Entity`] of the
//! store. One collection covers both sides: the collector of the JavaScript
//! heap marks; a platform object marks its entity in the store, and an entity
//! that the store reaches marks its values and its platform object. The store
//! frees what was not reached at its next use ([`agent`]).
//!
//! A value that is only in a Rust variable while something can collect is
//! held with [`swb_wasm::Store::hold`].
//!
//! **Memories.** The bytes of a memory are in its `ArrayBuffer`, if it has
//! one, while scripts run, and in the store while WebAssembly code runs
//! ([`Agent::fetch_memory`], [`Agent::return_memories`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmError, VmResult};
use swb_wasm::{Budget, Entity, Reference, Store};

use crate::bindings as b;
use crate::state::{state, state_mut};

/// The bytes that one value in the list of the agent counts in the heap.
const VALUE_COST: usize = 48;

/// The growth of the memories of the page after which a new memory collects
/// first.
const COLLECT_AFTER: usize = 256 << 20;

/// The store of a runtime and what belongs to it.
pub(super) struct Agent {
    pub(super) store: RefCell<Store>,
    budget: Budget,
    /// The use of the budget at the last collection.
    used: Cell<usize>,
    /// The JavaScript values that the store names.
    values: RefCell<Vec<Value>>,
    /// The platform objects of the entities, but not of functions of an
    /// instance.
    objects: RefCell<HashMap<Entity, Gc<Object>>>,
    /// The exported functions of each instance by index.
    functions: RefCell<HashMap<u32, HashMap<u32, Gc<Object>>>>,
    /// The `ArrayBuffer` of each memory that has one.
    buffers: RefCell<HashMap<u32, Gc<Object>>>,
    /// The memories with an `ArrayBuffer` whose bytes are in the store.
    fetched: RefCell<Vec<u32>>,
    /// Whether the heap collected since the last sweep of the store.
    marked: Cell<bool>,
}

/// The agent of the runtime, made at the first use, after the sweep of the
/// store that a collection left to do.
pub(super) fn agent(rt: &mut Runtime) -> VmResult<Rc<Agent>> {
    if let Some(agent) = &state(rt)?.wasm.agent {
        agent.settle();
        return Ok(Rc::clone(agent));
    }
    let state = state_mut(rt)?;
    let agent = Rc::new(Agent::new(state.wasm.budget.0.clone()));
    state.wasm.agent = Some(Rc::clone(&agent));
    Ok(agent)
}

impl Agent {
    fn new(budget: Budget) -> Agent {
        Agent {
            store: RefCell::new(Store::new(budget.clone())),
            used: Cell::new(budget.used()),
            budget,
            values: RefCell::default(),
            objects: RefCell::default(),
            functions: RefCell::default(),
            buffers: RefCell::default(),
            fetched: RefCell::default(),
            marked: Cell::new(false),
        }
    }

    // --- The collector ---

    /// The start of a collection: the roots of the store.
    pub(super) fn trace_roots(&self, tracer: &mut Tracer<'_>) {
        self.marked.set(true);
        self.marking(tracer, |store, reached| store.begin_marking(reached));
    }

    /// A platform object of `entity` is alive.
    fn trace_entity(&self, entity: Entity, tracer: &mut Tracer<'_>) {
        self.marking(tracer, |store, reached| store.mark(entity, reached));
    }

    fn marking(&self, tracer: &mut Tracer<'_>, mark: impl FnOnce(&Store, &mut dyn FnMut(Entity))) {
        // Nothing borrows the store for writing while the heap can collect.
        let (Ok(store), Ok(values)) = (self.store.try_borrow(), self.values.try_borrow()) else {
            log::error!("a collection during a change of the WebAssembly store");
            return;
        };
        let (objects, functions) = (self.objects.borrow(), self.functions.borrow());
        let buffers = self.buffers.borrow();
        mark(&store, &mut |entity| {
            if let Some(object) = objects.get(&entity) {
                tracer.object(*object);
            }
            match entity {
                Entity::Reference(Reference::Extern(number)) => {
                    if let Some(value) = values.get(number as usize) {
                        tracer.value(*value);
                    }
                }
                Entity::Instance(number) => {
                    for function in functions.get(&number).into_iter().flat_map(HashMap::values) {
                        tracer.object(*function);
                    }
                }
                Entity::Memory(number) => {
                    if let Some(buffer) = buffers.get(&number) {
                        tracer.object(*buffer);
                    }
                }
                _ => {}
            }
        });
    }

    /// Frees what the last collection did not reach.
    fn settle(&self) {
        if !self.marked.replace(false) {
            return;
        }
        let mut values = self.values.borrow_mut();
        let mut objects = self.objects.borrow_mut();
        let mut functions = self.functions.borrow_mut();
        let mut buffers = self.buffers.borrow_mut();
        self.store.borrow_mut().sweep(&mut |entity| {
            objects.remove(&entity);
            match entity {
                Entity::Reference(Reference::Extern(number)) => {
                    if let Some(value) = values.get_mut(number as usize) {
                        *value = Value::Undefined;
                    }
                }
                Entity::Instance(number) => {
                    functions.remove(&number);
                }
                Entity::Memory(number) => {
                    buffers.remove(&number);
                }
                _ => {}
            }
        });
        self.used.set(self.budget.used());
    }

    /// Collects if the memories grew much since the last collection.
    pub(super) fn relieve(&self, rt: &mut Runtime) {
        if self.budget.used() > self.used.get().saturating_add(COLLECT_AFTER) {
            self.collect(rt);
        }
    }

    /// Collects the heap and the store.
    pub(super) fn collect(&self, rt: &mut Runtime) {
        rt.collect();
        self.settle();
        self.used.set(self.budget.used());
    }

    // --- Values ---

    /// Puts a JavaScript value in the list of the store. The value must be
    /// rooted; the result is not (`Store::hold`).
    pub(super) fn add_value(&self, rt: &mut Runtime, value: Value) -> VmResult<Reference> {
        rt.charge_host_growth(VALUE_COST)?;
        let number = self.store.borrow_mut().new_extern();
        let mut values = self.values.borrow_mut();
        let index = number as usize;
        if values.len() <= index {
            values.resize(index + 1, Value::Undefined);
        }
        if let Some(slot) = values.get_mut(index) {
            *slot = value;
        }
        Ok(Reference::Extern(number))
    }

    /// The value with a number.
    pub(super) fn value(&self, number: u32) -> Value {
        let values = self.values.borrow();
        values.get(number as usize).copied().unwrap_or_default()
    }

    // --- Platform objects ---

    /// The platform object of an entity, if it was made.
    pub(super) fn object(&self, entity: Entity) -> Option<Gc<Object>> {
        match entity {
            Entity::Reference(Reference::Function { instance, index }) => {
                let functions = self.functions.borrow();
                functions.get(&instance)?.get(&index).copied()
            }
            _ => self.objects.borrow().get(&entity).copied(),
        }
    }

    /// Keeps the platform object of an entity: later uses give the same one.
    pub(super) fn keep_object(&self, entity: Entity, object: Gc<Object>) {
        match entity {
            Entity::Reference(Reference::Function { instance, index }) => {
                let mut functions = self.functions.borrow_mut();
                functions.entry(instance).or_default().insert(index, object);
            }
            _ => {
                self.objects.borrow_mut().insert(entity, object);
            }
        }
    }

    // --- Memories ---

    /// The `ArrayBuffer` of a memory whose object is `owner`, made if it has
    /// none.
    pub(super) fn buffer(
        &self,
        rt: &mut Runtime,
        realm: u32,
        memory: u32,
        owner: Gc<Object>,
    ) -> VmResult<Gc<Object>> {
        if let Some(buffer) = self.buffers.borrow().get(&memory) {
            return Ok(*buffer);
        }
        let bytes = {
            let mut store = self.store.borrow_mut();
            store.take_grown(memory);
            store.take_bytes(memory).map(|(bytes, _)| bytes)
        };
        let bytes = bytes.ok_or(VmError::invariant("a memory without its bytes"))?;
        let buffer = rt.create_memory_buffer(realm, bytes, owner)?;
        self.buffers.borrow_mut().insert(memory, buffer);
        Ok(buffer)
    }

    /// Moves the bytes of a memory from its `ArrayBuffer` to the store.
    pub(super) fn fetch_memory(&self, rt: &mut Runtime, memory: u32) -> VmResult<()> {
        let buffer = self.buffers.borrow().get(&memory).copied();
        let Some(buffer) = buffer else {
            return Ok(());
        };
        if let Some(bytes) = rt.take_memory_bytes(buffer)? {
            self.store.borrow_mut().put_bytes(memory, bytes);
            self.fetched.borrow_mut().push(memory);
        }
        Ok(())
    }

    /// Moves the bytes of the memories back, before a script runs. A memory
    /// that grew leaves its `ArrayBuffer` detached.
    #[inline]
    pub(super) fn return_memories(&self, rt: &mut Runtime) -> VmResult<()> {
        if self.fetched.borrow().is_empty() {
            return Ok(());
        }
        self.return_fetched(rt)
    }

    fn return_fetched(&self, rt: &mut Runtime) -> VmResult<()> {
        loop {
            let Some(memory) = self.fetched.borrow_mut().pop() else {
                return Ok(());
            };
            let Some(buffer) = self.buffers.borrow().get(&memory).copied() else {
                continue;
            };
            let grown = self.store.borrow_mut().take_grown(memory);
            if grown {
                self.buffers.borrow_mut().remove(&memory);
                rt.detach_memory_buffer(buffer)?;
                continue;
            }
            let bytes = self.store.borrow_mut().take_bytes(memory);
            if let Some((bytes, _)) = bytes {
                rt.put_memory_bytes(buffer, bytes)?;
            }
        }
    }
}

/// The host data of a platform object that stands for an entity.
pub(super) struct EntityData {
    pub(super) agent: Rc<Agent>,
    pub(super) entity: Entity,
    /// A value that the object holds besides: the `exports` of an instance,
    /// the `stack` of an exception.
    pub(super) extra: Value,
}

impl GenericData for EntityData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.value(self.extra);
        self.agent.trace_entity(self.entity, tracer);
    }

    fn heap_size(&self) -> usize {
        0
    }
}

/// A new platform object of `class` for `entity`, whose prototype is
/// `proto`, or the one of the class. The agent keeps it.
pub(super) fn new_object(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    class: swb_js::ClassId,
    entity: Entity,
    proto: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    // The object is not there while its parts are allocated.
    let held = agent.store.borrow_mut().hold_entity(entity);
    let object = new_unheld(rt, agent, realm, class, entity, proto);
    agent.store.borrow_mut().release(held);
    object
}

fn new_unheld(
    rt: &mut Runtime,
    agent: &Rc<Agent>,
    realm: u32,
    class: swb_js::ClassId,
    entity: Entity,
    proto: Option<Gc<Object>>,
) -> VmResult<Gc<Object>> {
    let data = rt.alloc_host_data(EntityData {
        agent: Rc::clone(agent),
        entity,
        extra: Value::Undefined,
    })?;
    let object = match proto {
        Some(proto) => rt.new_host_object_with_proto(realm, Some(proto), class, data)?,
        None => rt.new_host_object(realm, class, data)?,
    };
    b::keep(rt, object.into());
    agent.keep_object(entity, object);
    Ok(object)
}

/// The data of a platform object, if `value` is one of `class`.
#[inline]
pub(super) fn entity_data(
    rt: &Runtime,
    value: Value,
    class: swb_js::ClassId,
) -> Option<&EntityData> {
    let (found, HostData::Generic(handle)) = rt.host_object(value)? else {
        return None;
    };
    if found != class {
        return None;
    }
    rt.heap().generic(handle).ok()
}

/// Changes the value that a platform object holds besides its entity.
pub(super) fn set_extra(rt: &mut Runtime, object: Gc<Object>, extra: Value) -> VmResult<()> {
    if let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) {
        rt.heap_mut().generic_mut::<EntityData>(handle)?.extra = extra;
    }
    Ok(())
}
