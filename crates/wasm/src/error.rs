//! The errors of decoding, validation, linking and execution. The texts are
//! those of Chromium 159 (measured, ADR 0070 section 6), without the prefix
//! that names the method (`WebAssembly.Module(): `).

/// A module that is malformed or not valid.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message} @+{offset}")]
pub struct ModuleError {
    /// What is wrong.
    pub message: String,
    /// The offset in the bytes of the module.
    pub offset: usize,
}

/// The result of decoding or validation. The error is in a box: a function
/// body returns one at each instruction.
pub(crate) type Result<T> = std::result::Result<T, Box<ModuleError>>;

/// An error result.
#[cold]
#[inline(never)]
pub(crate) fn fail<T>(offset: usize, message: impl Into<String>) -> Result<T> {
    Err(Box::new(ModuleError {
        message: message.into(),
        offset,
    }))
}

/// Why running code stopped (core specification section 4.4, "trap").
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Trap {
    /// `unreachable`.
    #[error("unreachable")]
    Unreachable,
    /// An access outside the memory.
    #[error("memory access out of bounds")]
    MemoryOutOfBounds,
    /// An access outside a table, or an indirect call past its end.
    #[error("table index is out of bounds")]
    TableOutOfBounds,
    /// An indirect call of null.
    #[error("null function")]
    NullFunction,
    /// An indirect call of a function of another type.
    #[error("function signature mismatch")]
    SignatureMismatch,
    /// An integer division by zero.
    #[error("divide by zero")]
    DivideByZero,
    /// An integer remainder of a division by zero.
    #[error("remainder by zero")]
    RemainderByZero,
    /// The quotient of the smallest integer and -1.
    #[error("divide result unrepresentable")]
    DivideUnrepresentable,
    /// A float that no integer of the type stands for.
    #[error("float unrepresentable in integer range")]
    FloatUnrepresentable,
    /// `memory.init` outside its segment or the memory.
    #[error("data segment out of bounds")]
    DataSegmentOutOfBounds,
    /// `table.init` outside its segment.
    #[error("element segment out of bounds")]
    ElementSegmentOutOfBounds,
    /// `throw_ref` of null.
    #[error("dereferencing a null pointer")]
    NullReference,
    /// Too many nested calls (a `RangeError` in the JavaScript API).
    #[error("Maximum call stack size exceeded")]
    StackOverflow,
    /// No room for an exception in the budget (a `RangeError` in the
    /// JavaScript API).
    #[error("Out of memory: exception")]
    OutOfMemory,
    /// A fault of this crate: the compiled code or the store is not what
    /// it must be.
    #[error("internal error: {0}")]
    Internal(&'static str),
}

/// Why an instance could not be made.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// An import that does not fit (`LinkError`).
    #[error("{0}")]
    Import(String),
    /// An active segment outside its memory or table (`RuntimeError`).
    #[error("{0}")]
    Segment(String),
    /// Memory that is not available (`RangeError`).
    #[error("{0}")]
    Memory(&'static str),
}
