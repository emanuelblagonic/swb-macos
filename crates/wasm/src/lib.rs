//! WebAssembly: a decoder, a validator and an interpreter (ADR 0070), after
//! the core specification, <https://webassembly.github.io/spec/core/>:
//! version 2.0 with the vector instructions, tail calls and exceptions. Not
//! included: threads, garbage-collected types, 64-bit and multiple memories.
//!
//! [`Module::new`] decodes and validates a module; a module is immutable and
//! can go to other threads. A [`Store`] holds instances and what belongs to
//! them. The JavaScript API is in the crate `swb-web`.

mod arena;
mod budget;
mod code;
mod const_expr;
mod error;
mod exec;
mod module;
mod names;
mod numeric;
mod ops;
mod reader;
mod reference;
mod simd;
mod store;
mod types;
mod validate;
mod walk;

pub use budget::{Budget, Reservation};
pub use error::{LinkError, ModuleError, Trap};
pub use exec::{Activation, Outcome};
pub use module::{Export, Import, MAX_PAGES, MAX_TABLE_SIZE, Module, PAGE};
pub use reference::Reference;
pub use store::{Entity, MAX_MEMORY_PAGES, Store};
pub use types::{
    ExternKind, FuncType, GlobalType, ImportType, Limits, TableType, ValType, slots_of,
};
