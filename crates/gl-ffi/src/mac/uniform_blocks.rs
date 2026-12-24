//! The uniform blocks of every draw on macOS (ADR 0180): OpenGL 4.1 has no
//! robust buffer access, so a uniform block whose buffer is missing or
//! too small would make the driver read other memory.
//!
//! The page's indexed bindings of `UNIFORM_BUFFER` do not go to the
//! driver when the page makes them: a page may bind a range that lies
//! outside the buffer, and may change the size of the buffer after the
//! bind. The layer keeps them, and before each draw it does this for
//! every active uniform block of the program in use:
//!
//! - It asks the driver for the block's binding point and for
//!   `UNIFORM_BLOCK_DATA_SIZE`, the bytes that the driver reads.
//! - It takes the page's binding of that point and the size that the
//!   driver reported for the buffer after its last `glBufferData`
//!   (`mac/bounds.rs`). The bytes that the binding gives are the whole
//!   buffer, or the part of the range that lies inside the buffer. If
//!   they are fewer than the block's bytes, the draw does not reach the
//!   driver and the caller gets [`Error::OutOfRange`] (WebGL 2 §5.26:
//!   `INVALID_OPERATION`; probe case `uniform-block-draws`).
//! - It makes the driver's binding of the point that buffer with exactly
//!   those bytes, if the driver has something else, and asks the driver
//!   again. So the driver never has a range of a draw that leaves its
//!   buffer.
//!
//! A program in use whose last link failed keeps its old code in the
//! driver, but the queries describe the failed link: such a draw is
//! refused.
//!
//! **Padded storage.** Apple's drivers give `UNIFORM_BLOCK_DATA_SIZE` as a
//! multiple of 16 bytes (48 for a block that ends at byte 44; measured on
//! the software and the accelerated renderer), and WebGL gives the page
//! the end of the last member (Chromium: 44), so a page may draw with a
//! buffer of 44 bytes. The layer therefore asks the driver for storage of
//! a multiple of [`PAD`] bytes at every `glBufferData` and sets the bytes
//! after the buffer's size to zero. The check of a block counts this
//! storage: the driver reads the padding of the block from the padding of
//! the buffer. Everything else uses the size that the caller gave
//! (`mac/bounds.rs`). An element array buffer has no padding: the layer
//! reads its contents back with the size that it has.

use std::ffi::c_void;

use super::{GL_UNIFORM_BUFFER, IndexedBinding};
use crate::Error;
use crate::consts::{
    GL_ACTIVE_UNIFORM_BLOCKS, GL_ELEMENT_ARRAY_BUFFER, GL_LINK_STATUS, GL_UNIFORM_BLOCK_BINDING,
    GL_UNIFORM_BLOCK_DATA_SIZE, GL_UNIFORM_BUFFER_BINDING, GL_UNIFORM_BUFFER_SIZE,
    GL_UNIFORM_BUFFER_START,
};
use crate::context::GlContext;
use crate::loader::GlFunctions;
use crate::mac::consts::GL_CURRENT_PROGRAM;

/// More active uniform blocks than this are refused (the drivers allow
/// fewer for a program).
const MAX_CHECKED_BLOCKS: u32 = 1024;

/// The storage of a buffer is a multiple of this many bytes (module
/// docs): the alignment of the largest member of a std140 block.
const PAD: u64 = 16;

/// The bytes that the layer adds to a store of `size` bytes through
/// `target`.
pub(crate) fn padding(target: u32, size: u64) -> u64 {
    if target == GL_ELEMENT_ARRAY_BUFFER {
        return 0;
    }
    size.next_multiple_of(PAD) - size
}

/// `glBufferData` of `size` bytes with the padding of the module docs:
/// the bytes of `pointer` (or bytes without a defined value, for null),
/// then zeros.
///
/// # Safety
///
/// `pointer` is null or has `size` readable bytes; `size` is not
/// negative.
pub(crate) unsafe fn store_padded(
    gl: &GlFunctions,
    target: u32,
    size: isize,
    pointer: *const c_void,
    usage: u32,
) {
    let pad = padding(target, size as u64) as isize;
    let Some(padded) = size.checked_add(pad).filter(|_| pad > 0) else {
        // SAFETY: the driver reads `size` bytes from `pointer`, which has
        // that many, or none (null): the caller's promise.
        unsafe { (gl.buffer_data)(target, size, pointer, usage) };
        return;
    };
    // SAFETY: no pointer: the driver allocates `padded` bytes.
    unsafe { (gl.buffer_data)(target, padded, std::ptr::null(), usage) };
    if !pointer.is_null() && size > 0 {
        // SAFETY: the driver reads `size` bytes from `pointer`, which has
        // that many (the caller's promise); it checks the range against
        // the storage that it has.
        unsafe { (gl.buffer_sub_data)(target, 0, size, pointer) };
    }
    let zeros = [0u8; PAD as usize];
    // SAFETY: the driver reads `pad` bytes, fewer than the 16 of `zeros`.
    unsafe { (gl.buffer_sub_data)(target, size, pad, zeros.as_ptr().cast()) };
}

/// What the driver must have at a binding point so that a block of
/// `data_size` bytes reads inside the buffer that the page bound as
/// `page`: the buffer's name, the offset and the size (0 and 0 for the
/// whole buffer). The buffer has `size` bytes and the driver has `storage`
/// bytes for it (the size and the padding). `None` if the bytes that the
/// binding gives, with the padding after them, are fewer than the
/// block's.
fn fitting(
    page: IndexedBinding,
    (size, storage): (u64, u64),
    data_size: u64,
) -> Option<(u32, u64, u64)> {
    if page.name == 0 || page.serial == 0 {
        return None;
    }
    let (offset, length, available) = match page.range {
        None => (0, 0, storage),
        Some((offset, length)) => {
            // The part of the range inside the buffer, up to the next
            // multiple of the padding, and never past the storage.
            let inside = length.min(size.saturating_sub(offset));
            let padded = inside
                .next_multiple_of(PAD)
                .min(storage.saturating_sub(offset));
            (offset, padded, padded)
        }
    };
    (available >= data_size.max(1)).then_some((page.name, offset, length))
}

impl GlContext {
    /// Records the page's binding of the point `index`. The driver gets
    /// the generic binding now and the indexed one before a draw that
    /// reads it (module docs).
    pub(super) fn bind_indexed(
        &mut self,
        gl: &GlFunctions,
        index: u32,
        binding: IndexedBinding,
        _checked: Option<(isize, isize)>,
    ) {
        // SAFETY: a name from glGenBuffers that was not deleted, or 0.
        unsafe { (gl.bind_buffer)(GL_UNIFORM_BUFFER, binding.name) };
        let page = &mut self.vertex.uniform.page;
        let index = index as usize;
        if page.len() <= index {
            page.resize(index + 1, IndexedBinding::default());
        }
        if let Some(entry) = page.get_mut(index) {
            *entry = binding;
        }
    }

    /// Checks the uniform blocks of the draw that is about to run and
    /// gives the driver their buffers (module docs). `Ok`: the draw may
    /// run. [`Error::OutOfRange`]: a block has no buffer or too few bytes;
    /// the draw must not run.
    pub(crate) fn uniform_blocks_fit(&self, gl: &GlFunctions) -> Result<(), Error> {
        let mut program = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_CURRENT_PROGRAM, &raw mut program) };
        let Some(program) = u32::try_from(program).ok().filter(|&name| name != 0) else {
            return Ok(());
        };
        let program_integer = |pname| {
            let mut value = 0;
            // SAFETY: the name of the program in use; the query gives one
            // integer.
            unsafe { (gl.get_programiv)(program, pname, &raw mut value) };
            value
        };
        if program_integer(GL_LINK_STATUS) != 1 {
            return Err(Error::Refused("the program in use is not linked"));
        }
        let count = u32::try_from(program_integer(GL_ACTIVE_UNIFORM_BLOCKS)).unwrap_or(0);
        if count > MAX_CHECKED_BLOCKS {
            return Err(Error::OutOfRange);
        }
        let mut rebound = false;
        let mut result = Ok(());
        for block in 0..count {
            result = self.block_fits(gl, program, block, &mut rebound);
            if result.is_err() {
                break;
            }
        }
        if rebound {
            // `glBindBufferBase` and `glBindBufferRange` change the
            // generic binding too.
            // SAFETY: the name that the shadow has for the generic
            // binding: a live buffer or 0.
            unsafe { (gl.bind_buffer)(GL_UNIFORM_BUFFER, self.vertex.uniform.generic) };
        }
        result
    }

    /// Checks one active block of the program in use and makes the
    /// driver's binding of its point what the block may read. Sets
    /// `rebound` when it bound a buffer, also when the check fails then.
    fn block_fits(
        &self,
        gl: &GlFunctions,
        program: u32,
        block: u32,
        rebound: &mut bool,
    ) -> Result<(), Error> {
        let block_integer = |pname| {
            let mut value = -1;
            // SAFETY: an active block of the program in use (an index
            // below ACTIVE_UNIFORM_BLOCKS); the query gives one integer.
            unsafe { (gl.get_active_uniform_blockiv)(program, block, pname, &raw mut value) };
            u64::try_from(value).map_err(|_| Error::OutOfRange)
        };
        let point = block_integer(GL_UNIFORM_BLOCK_BINDING)?;
        let data_size = block_integer(GL_UNIFORM_BLOCK_DATA_SIZE)?;
        let page = usize::try_from(point)
            .ok()
            .and_then(|point| self.vertex.uniform.page.get(point).copied())
            .unwrap_or_default();
        // A deleted buffer has no serial; its name can be another buffer.
        if self.vertex.serial(page.name) != page.serial {
            return Err(Error::OutOfRange);
        }
        let sizes = {
            let bounds = self.mac.bounds.borrow();
            (bounds.size(page.serial), bounds.storage(page.serial))
        };
        let wanted = fitting(page, sizes, data_size).ok_or(Error::OutOfRange)?;
        let point = point as u32;
        if self.driver_binding(point) == wanted {
            return Ok(());
        }
        let (name, offset, size) = wanted;
        *rebound = true;
        if size == 0 {
            // SAFETY: values only: a binding point that the page's
            // binding passed the check of, and a live name.
            unsafe { (gl.bind_buffer_base)(GL_UNIFORM_BUFFER, point, name) };
        } else {
            // SAFETY: values only, as above; the range lies inside the
            // buffer (`fitting`), so both values fit their type.
            unsafe {
                (gl.bind_buffer_range)(
                    GL_UNIFORM_BUFFER,
                    point,
                    name,
                    offset as isize,
                    size as isize,
                );
            }
        }
        if self.driver_binding(point) != wanted {
            return Err(Error::OutOfRange);
        }
        Ok(())
    }

    /// The driver's binding of the point `point`: the name of the buffer,
    /// the offset and the size.
    fn driver_binding(&self, point: u32) -> (u32, u64, u64) {
        let mac = &self.display.api.mac;
        let mut name = 0;
        // SAFETY: the query gives one integer (an index that the driver
        // does not have gives an error and no value).
        unsafe { (mac.get_integeri_v)(GL_UNIFORM_BUFFER_BINDING, point, &raw mut name) };
        let wide = |pname| {
            let mut value = 0i64;
            // SAFETY: as above, with one 64-bit integer.
            unsafe { (mac.get_integer64i_v)(pname, point, &raw mut value) };
            u64::try_from(value).unwrap_or(u64::MAX)
        };
        (
            u32::try_from(name).unwrap_or(0),
            wide(GL_UNIFORM_BUFFER_START),
            wide(GL_UNIFORM_BUFFER_SIZE),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{IndexedBinding, fitting, padding};

    fn bound(range: Option<(u64, u64)>) -> IndexedBinding {
        IndexedBinding {
            name: 7,
            serial: 3,
            range,
        }
    }

    #[test]
    fn a_block_needs_its_bytes_inside_the_buffer() {
        // The whole buffer.
        assert_eq!(fitting(bound(None), (48, 48), 48), Some((7, 0, 0)));
        assert_eq!(fitting(bound(None), (32, 32), 48), None);
        assert_eq!(fitting(bound(None), (0, 0), 16), None);
        // A range: the part inside the buffer counts.
        let whole = (64, 64);
        assert_eq!(fitting(bound(Some((16, 32))), whole, 32), Some((7, 16, 32)));
        assert_eq!(fitting(bound(Some((48, 32))), whole, 16), Some((7, 48, 16)));
        assert_eq!(fitting(bound(Some((48, 32))), whole, 32), None);
        assert_eq!(fitting(bound(Some((64, 32))), whole, 16), None);
        assert_eq!(fitting(bound(Some((80, 32))), whole, 16), None);
        assert_eq!(fitting(bound(Some((0, 8))), (48, 48), 32), None);
        assert_eq!(fitting(bound(Some((u64::MAX - 15, 16))), whole, 16), None);
    }

    #[test]
    fn the_padding_of_the_buffer_holds_the_padding_of_the_block() {
        // A buffer of 44 bytes has 48 in the driver; the driver's block
        // has 48.
        assert_eq!(fitting(bound(None), (44, 48), 48), Some((7, 0, 0)));
        assert_eq!(fitting(bound(None), (44, 48), 64), None);
        // A range of 44 bytes is given to the driver as 48, inside the
        // storage.
        assert_eq!(
            fitting(bound(Some((16, 44))), (128, 128), 48),
            Some((7, 16, 48))
        );
        assert_eq!(
            fitting(bound(Some((16, 44))), (60, 64), 48),
            Some((7, 16, 48))
        );
        // A range of 20 bytes gives 32 at most.
        assert_eq!(
            fitting(bound(Some((0, 20))), (48, 48), 16),
            Some((7, 0, 32))
        );
        assert_eq!(fitting(bound(Some((0, 20))), (48, 48), 48), None);
        // Storage without padding (a store that failed, an element
        // array): nothing past it.
        assert_eq!(fitting(bound(Some((16, 44))), (56, 56), 48), None);
        assert_eq!(
            fitting(bound(Some((16, 44))), (56, 56), 32),
            Some((7, 16, 40))
        );
    }

    #[test]
    fn stores_are_padded_to_16_bytes() {
        use crate::consts::{GL_ARRAY_BUFFER, GL_ELEMENT_ARRAY_BUFFER};
        assert_eq!(padding(GL_ARRAY_BUFFER, 44), 4);
        assert_eq!(padding(GL_ARRAY_BUFFER, 48), 0);
        assert_eq!(padding(GL_ARRAY_BUFFER, 0), 0);
        assert_eq!(padding(GL_ARRAY_BUFFER, 1), 15);
        assert_eq!(padding(GL_ELEMENT_ARRAY_BUFFER, 44), 0);
    }

    #[test]
    fn no_buffer_and_an_empty_block() {
        assert_eq!(fitting(IndexedBinding::default(), (64, 64), 16), None);
        let deleted = IndexedBinding {
            name: 7,
            serial: 0,
            range: None,
        };
        assert_eq!(fitting(deleted, (64, 64), 16), None);
        // A block of no bytes still needs a buffer with a byte.
        assert_eq!(fitting(bound(None), (0, 0), 0), None);
        assert_eq!(fitting(bound(None), (1, 16), 0), Some((7, 0, 0)));
    }
}
