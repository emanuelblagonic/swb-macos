//! Uniform buffers and uniform blocks (ADR 0180): the indexed bindings of
//! `UNIFORM_BUFFER` (`glBindBufferBase`, `glBindBufferRange`), the index of
//! a program's uniform block and the binding point of a block (OpenGL ES
//! 3.0.6 §2.10.1.1 and §2.12.6.2).
//!
//! A draw reads, for each active uniform block of the program in use, the
//! block's bytes from the buffer at the block's binding point. With robust
//! buffer access the driver keeps these reads inside the buffer. macOS has
//! no robust buffer access: there the layer keeps the page's bindings in a
//! shadow, checks them against the size of each block before every draw,
//! and gives the driver only ranges that lie inside the buffer
//! (`mac/uniform_blocks.rs`). The shadow has the buffer of a binding by
//! name and by serial number, as `vertex.rs` has its buffers.
//!
//! The layer checks the arguments of the calls with the error rules of
//! OpenGL ES 3.0.6 before it calls, so that the driver takes every call
//! that the shadow records.

use std::ffi::CString;

use crate::Error;
use crate::consts::{
    GL_ACTIVE_UNIFORM_BLOCKS, GL_INVALID_INDEX, GL_MAX_UNIFORM_BUFFER_BINDINGS,
    GL_UNIFORM_BLOCK_DATA_SIZE, GL_UNIFORM_BUFFER, GL_UNIFORM_BUFFER_OFFSET_ALIGNMENT,
};
use crate::context::GlContext;
use crate::handles::{Buffer, Program};
use crate::loader::GlFunctions;

// macOS: the check of the uniform blocks of every draw (ADR 0180).
#[cfg(target_os = "macos")]
#[path = "mac/uniform_blocks.rs"]
mod mac;
#[cfg(target_os = "macos")]
pub(crate) use mac::{padding, store_padded};

/// At most this many binding points are used (OpenGL ES 3.0 requires 24).
const MAX_TRACKED_BINDINGS: u32 = 256;

/// One indexed binding of `UNIFORM_BUFFER`: the buffer by name and serial
/// (0: none) and the range of `glBindBufferRange` as offset and size
/// (`None`: the whole buffer, `glBindBufferBase`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct IndexedBinding {
    pub(crate) name: u32,
    pub(crate) serial: u64,
    pub(crate) range: Option<(u64, u64)>,
}

/// The bindings of `UNIFORM_BUFFER` of a context.
#[derive(Debug, Default)]
pub(crate) struct UniformBindings {
    /// The generic binding (a name; 0: none).
    pub(crate) generic: u32,
    /// The driver's `MAX_UNIFORM_BUFFER_BINDINGS` (at most
    /// [`MAX_TRACKED_BINDINGS`]) and `UNIFORM_BUFFER_OFFSET_ALIGNMENT`,
    /// asked once.
    limits: Option<(u32, u64)>,
    /// What the page bound to each binding point (macOS; an index without
    /// an entry has no buffer).
    #[cfg(target_os = "macos")]
    pub(crate) page: Vec<IndexedBinding>,
}

impl UniformBindings {
    /// Records the deletion of the buffer `name`: no binding has it then
    /// (OpenGL ES 3.0.6 §2.10.1: every binding of the context is reset).
    pub(crate) fn deleted(&mut self, name: u32) {
        if name == 0 {
            return;
        }
        if self.generic == name {
            self.generic = 0;
        }
        #[cfg(target_os = "macos")]
        for binding in &mut self.page {
            if binding.name == name {
                *binding = IndexedBinding::default();
            }
        }
    }

    /// The number of binding points and the offset alignment of the
    /// driver.
    fn limits(&mut self, gl: &GlFunctions) -> (u32, u64) {
        if let Some(limits) = self.limits {
            return limits;
        }
        let (mut count, mut alignment) = (0, 0);
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_MAX_UNIFORM_BUFFER_BINDINGS, &raw mut count) };
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_UNIFORM_BUFFER_OFFSET_ALIGNMENT, &raw mut alignment) };
        let limits = (
            u32::try_from(count).unwrap_or(0).min(MAX_TRACKED_BINDINGS),
            u64::try_from(alignment).unwrap_or(1).max(1),
        );
        self.limits = Some(limits);
        limits
    }
}

/// The checked arguments of `glBindBufferRange`: refused for a size of 0,
/// an offset that is not a multiple of `alignment`, and values that the
/// driver's types cannot hold.
fn checked_range(range: (u64, u64), alignment: u64) -> Result<(isize, isize), Error> {
    let (offset, size) = range;
    if size == 0 || !offset.is_multiple_of(alignment) || offset.checked_add(size).is_none() {
        return Err(Error::Refused("uniform buffer range"));
    }
    let number = |v: u64| isize::try_from(v).map_err(|_| Error::Refused("uniform buffer range"));
    Ok((number(offset)?, number(size)?))
}

impl GlContext {
    /// `glBindBufferBase` (`range` `None`) or `glBindBufferRange` (offset
    /// and size) of `UNIFORM_BUFFER`: the buffer of the binding point
    /// `index`, and the generic binding too. `None` for no buffer (a range
    /// is ignored then). Refused for an index that the driver does not
    /// have and for a range that the driver would refuse.
    pub fn bind_uniform_buffer(
        &mut self,
        index: u32,
        buffer: Option<&Buffer>,
        range: Option<(u64, u64)>,
    ) -> Result<(), Error> {
        let name = buffer.map_or(Ok(0), |b| b.name_in(self.id))?;
        let gl = self.gl()?;
        let (count, alignment) = self.vertex.uniform.limits(gl);
        if index >= count {
            return Err(Error::Refused("uniform buffer binding index"));
        }
        let range = range.filter(|_| name != 0);
        let checked = range
            .map(|range| checked_range(range, alignment))
            .transpose()?;
        let binding = IndexedBinding {
            name,
            serial: self.vertex.serial(name),
            range,
        };
        self.bind_indexed(gl, index, binding, checked);
        self.vertex.uniform.generic = name;
        Ok(())
    }

    /// Gives the binding to the driver. The arguments passed the checks of
    /// OpenGL ES 3.0.6 §2.10.1.1, so the driver takes the call, and its
    /// generic binding is the buffer then.
    #[cfg(not(target_os = "macos"))]
    #[allow(clippy::unused_self, reason = "the macOS variant keeps a shadow")]
    fn bind_indexed(
        &mut self,
        gl: &GlFunctions,
        index: u32,
        binding: IndexedBinding,
        checked: Option<(isize, isize)>,
    ) {
        match checked {
            // SAFETY: values only: an index below the driver's count, a
            // live name (or 0), and a range that §2.10.1.1 allows.
            Some((offset, size)) => unsafe {
                (gl.bind_buffer_range)(GL_UNIFORM_BUFFER, index, binding.name, offset, size);
            },
            // SAFETY: values only, as above.
            None => unsafe { (gl.bind_buffer_base)(GL_UNIFORM_BUFFER, index, binding.name) },
        }
    }

    /// `glGetUniformBlockIndex`: the index of the active uniform block
    /// `name` of the linked program; `None` for no such block and for a
    /// name with a NUL.
    pub fn uniform_block_index(&self, program: &Program, name: &str) -> Result<Option<u32>, Error> {
        let program = program.name_in(self.id)?;
        let Ok(name) = CString::new(name) else {
            return Ok(None);
        };
        let gl = self.gl()?;
        // SAFETY: a NUL-terminated name that lives during the call.
        let index = unsafe { (gl.get_uniform_block_index)(program, name.as_ptr()) };
        Ok((index != GL_INVALID_INDEX).then_some(index))
    }

    /// `glUniformBlockBinding`: the binding point of the active uniform
    /// block `block` of the program. Refused for a block or a binding
    /// point that the driver does not have.
    pub fn uniform_block_binding(
        &mut self,
        program: &Program,
        block: u32,
        binding: u32,
    ) -> Result<(), Error> {
        let name = program.name_in(self.id)?;
        let gl = self.gl()?;
        let (count, _) = self.vertex.uniform.limits(gl);
        if binding >= count || block >= self.active_uniform_blocks(program)? {
            return Err(Error::Refused("uniform block binding"));
        }
        // SAFETY: values only: an active block of the program and a
        // binding point below the driver's count.
        unsafe { (gl.uniform_block_binding)(name, block, binding) };
        Ok(())
    }

    /// `ACTIVE_UNIFORM_BLOCKS` of the program.
    pub fn active_uniform_blocks(&self, program: &Program) -> Result<u32, Error> {
        let name = program.name_in(self.id)?;
        let gl = self.gl()?;
        let mut count = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_programiv)(name, GL_ACTIVE_UNIFORM_BLOCKS, &raw mut count) };
        Ok(u32::try_from(count).unwrap_or(0))
    }

    /// `UNIFORM_BLOCK_DATA_SIZE` of the active uniform block `block` of the
    /// program: the bytes that a draw reads of the block's buffer. Refused
    /// for a block that the program does not have.
    pub fn uniform_block_data_size(&self, program: &Program, block: u32) -> Result<u64, Error> {
        let name = program.name_in(self.id)?;
        if block >= self.active_uniform_blocks(program)? {
            return Err(Error::Refused("uniform block index"));
        }
        let gl = self.gl()?;
        let mut size = 0;
        // SAFETY: an active block of the program; the query gives one
        // integer.
        unsafe {
            (gl.get_active_uniform_blockiv)(name, block, GL_UNIFORM_BLOCK_DATA_SIZE, &raw mut size);
        }
        Ok(u64::try_from(size).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::{IndexedBinding, UniformBindings, checked_range};

    #[test]
    fn ranges_follow_the_rules_of_the_driver() {
        assert_eq!(checked_range((32, 16), 16).ok(), Some((32, 16)));
        assert_eq!(checked_range((0, 1), 256).ok(), Some((0, 1)));
        assert!(checked_range((0, 0), 16).is_err());
        assert!(checked_range((8, 16), 16).is_err());
        assert!(checked_range((u64::MAX - 15, 32), 16).is_err());
        assert!(checked_range((0, u64::MAX), 1).is_err());
    }

    #[test]
    fn a_deleted_buffer_leaves_the_generic_binding() {
        let mut bindings = UniformBindings {
            generic: 7,
            ..UniformBindings::default()
        };
        bindings.deleted(3);
        assert_eq!(bindings.generic, 7);
        bindings.deleted(7);
        assert_eq!(bindings.generic, 0);
        assert_eq!(IndexedBinding::default().name, 0);
    }
}
