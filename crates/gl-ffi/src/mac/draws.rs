//! The bounds check of every draw on macOS (ADR 0179): OpenGL 4.1 has no
//! robust buffer access, and Apple's renderers read past the end of a
//! buffer (the software renderer crashes). Before a draw reaches the
//! driver, the layer computes what the draw reads of each enabled
//! attribute's buffer and of the element array buffer (`mac/bounds.rs`).
//!
//! What the check uses:
//!
//! - The layout of each enabled attribute (components, type, stride,
//!   offset, divisor) and its buffer binding: asked from the driver for
//!   this draw, so they are what the driver will use.
//! - The size of each buffer: what the driver reported after the
//!   `glBufferData` of the buffer, kept by the buffer's serial number. The
//!   driver's binding must name the buffer that the shadow of `vertex.rs`
//!   has for the attribute. A deleted buffer keeps its size while a vertex
//!   array object refers to it (OpenGL ES 3.0.6 Appendix D.1.2).
//! - The indices: a copy of the element array buffer, read back from the
//!   driver through a mapping.
//!
//! A draw that would leave a buffer does not reach the driver:
//!
//! - If the attribute is one that the program in use reads, or the indices
//!   leave the element array buffer, the draw is not done and the caller
//!   gets [`Error::OutOfRange`] (WebGL 1 §6.6: `INVALID_OPERATION`, which
//!   Chromium on macOS gives too; probe case `buffers-and-ranges`).
//! - If the program does not read the attribute, the layer disables the
//!   array in the driver for this draw only, so the driver has no reason
//!   to read it (Chromium draws in this case).

use std::ffi::{c_char, c_void};

use super::VertexShadow;
use crate::Error;
use crate::consts::{
    GL_ARRAY_BUFFER, GL_COPY_READ_BUFFER, GL_COPY_WRITE_BUFFER, GL_ELEMENT_ARRAY_BUFFER,
    GL_ELEMENT_ARRAY_BUFFER_BINDING, GL_LINK_STATUS, GL_MAP_READ_BIT,
    GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING,
};
use crate::context::GlContext;
use crate::loader::GlFunctions;
use crate::mac::bounds::{IndexRange, Layout, Reads, element_size, restart_index};
use crate::mac::consts::{
    GL_ACTIVE_ATTRIBUTES, GL_BUFFER_SIZE, GL_CURRENT_PROGRAM, GL_FLOAT_MAT2, GL_FLOAT_MAT2X3,
    GL_FLOAT_MAT2X4, GL_FLOAT_MAT3, GL_FLOAT_MAT3X2, GL_FLOAT_MAT3X4, GL_FLOAT_MAT4,
    GL_FLOAT_MAT4X2, GL_FLOAT_MAT4X3, GL_VERTEX_ATTRIB_ARRAY_DIVISOR,
    GL_VERTEX_ATTRIB_ARRAY_POINTER, GL_VERTEX_ATTRIB_ARRAY_SIZE, GL_VERTEX_ATTRIB_ARRAY_STRIDE,
    GL_VERTEX_ATTRIB_ARRAY_TYPE,
};

/// The vertices of a draw.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Vertices {
    /// `count` vertices from `first`.
    Arrays { first: i32, count: i32 },
    /// `count` indices of the type `kind` at `offset` of the element array
    /// buffer.
    Elements {
        count: i32,
        kind: u32,
        offset: usize,
    },
}

/// The attribute arrays that the layer disabled for one draw (a bit per
/// attribute index).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub(crate) struct Disabled(u64);

/// The room for the name of an active attribute.
const NAME_ROOM: usize = 256;

/// The attribute locations that an active attribute of the type `kind`
/// with `size` elements takes: one per matrix column and element.
fn locations(kind: u32, size: i32) -> u32 {
    let columns = match kind {
        GL_FLOAT_MAT2 | GL_FLOAT_MAT2X3 | GL_FLOAT_MAT2X4 => 2,
        GL_FLOAT_MAT3 | GL_FLOAT_MAT3X2 | GL_FLOAT_MAT3X4 => 3,
        GL_FLOAT_MAT4 | GL_FLOAT_MAT4X2 | GL_FLOAT_MAT4X3 => 4,
        _ => 1,
    };
    columns * u32::try_from(size).unwrap_or(1).clamp(1, 64)
}

/// The bits of the locations `first..first + count` (below 64).
fn location_bits(first: u32, count: u32) -> u64 {
    (first..first.saturating_add(count))
        .filter(|&location| location < 64)
        .fold(0, |bits, location| bits | 1 << location)
}

/// A count of a draw: a negative one is outside every bound.
fn non_negative(value: i32) -> Result<u64, Error> {
    u64::try_from(value).map_err(|_| Error::OutOfRange)
}

impl VertexShadow {
    /// The serial of the buffer bound to `target` (0: none).
    fn target_serial(&self, target: u32) -> u64 {
        match target {
            GL_ARRAY_BUFFER => self.serial(self.array_buffer),
            GL_COPY_READ_BUFFER => self.serial(self.copy_read),
            GL_COPY_WRITE_BUFFER => self.serial(self.copy_write),
            GL_ELEMENT_ARRAY_BUFFER => self.current().map_or(0, |array| array.element_buffer),
            _ => 0,
        }
    }

    /// True if a vertex array object reads through the buffer `serial`.
    fn referenced(&self, serial: u64) -> bool {
        self.arrays.values().any(|array| {
            array.element_buffer == serial
                || array.attributes.iter().any(|&(_, buffer)| buffer == serial)
        })
    }
}

impl GlContext {
    /// Records the deletion of the buffer that had `serial`, after the
    /// shadow recorded it.
    pub(crate) fn bounds_deleted(&self, serial: u64) {
        let mut bounds = self.mac.bounds.borrow_mut();
        bounds.delete(serial, self.vertex.referenced(serial));
        bounds.prune(|serial| self.vertex.referenced(serial));
    }

    /// Forgets the deleted buffers that no vertex array object refers to,
    /// after a vertex array object was deleted.
    pub(crate) fn bounds_pruned(&self) {
        let mut bounds = self.mac.bounds.borrow_mut();
        bounds.prune(|serial| self.vertex.referenced(serial));
    }

    /// The name of the buffer bound to `target` in the shadow (0: none or
    /// unknown).
    fn target_name(&self, target: u32) -> u32 {
        match target {
            GL_ARRAY_BUFFER => self.vertex.array_buffer,
            GL_COPY_READ_BUFFER => self.vertex.copy_read,
            GL_COPY_WRITE_BUFFER => self.vertex.copy_write,
            _ => 0,
        }
    }

    /// Records the size that the driver has for the buffer bound to
    /// `target`, after a `glBufferData`.
    pub(crate) fn bounds_stored(&self, target: u32) {
        let serial = self.vertex.target_serial(target);
        let mut size = 0i64;
        // SAFETY: the query gives one integer; a buffer is bound to the
        // target (checked by the caller).
        unsafe {
            (self.display.api.mac.get_buffer_parameteri64v)(target, GL_BUFFER_SIZE, &raw mut size);
        }
        let size = u64::try_from(size).unwrap_or(0);
        let name = if target == GL_ELEMENT_ARRAY_BUFFER {
            let mut binding = 0;
            // SAFETY: the query gives one integer.
            unsafe {
                (self.display.api.gl.get_integerv)(
                    GL_ELEMENT_ARRAY_BUFFER_BINDING,
                    &raw mut binding,
                );
            }
            u32::try_from(binding).unwrap_or(0)
        } else {
            self.target_name(target)
        };
        self.mac.bounds.borrow_mut().set_size(serial, name, size);
    }

    /// Records a write to the buffer bound to `target`.
    pub(crate) fn bounds_written(&self, target: u32) {
        let serial = self.vertex.target_serial(target);
        self.mac.bounds.borrow_mut().written(serial);
    }

    /// Checks the draw that is about to run (module docs). `Ok`: the draw
    /// may run, with the arrays of the result disabled (give it to
    /// [`GlContext::end_bounded_draw`] after the draw).
    /// [`Error::OutOfRange`]: the draw must not run.
    pub(crate) fn bounded_draw(
        &self,
        gl: &GlFunctions,
        vertices: Vertices,
        instances: Option<i32>,
    ) -> Result<Disabled, Error> {
        let instances = instances.map_or(Ok(1), non_negative)?;
        let last_vertex = match vertices {
            Vertices::Arrays { first, count } => {
                let (first, count) = (non_negative(first)?, non_negative(count)?);
                (first + count).checked_sub(1).filter(|_| count > 0)
            }
            Vertices::Elements {
                count,
                kind,
                offset,
            } => {
                let range = IndexRange {
                    kind,
                    offset: offset as u64,
                    count: non_negative(count)?,
                };
                self.set_restart_index(kind);
                if range.count == 0 || instances == 0 {
                    None
                } else {
                    self.largest_index(gl, range)?.map(u64::from)
                }
            }
        };
        let reads = Reads {
            last_vertex: last_vertex.filter(|_| instances > 0),
            instances,
        };
        let mut failing = 0u64;
        let attributes = &self.vertex.current()?.attributes;
        for (index, &(enabled, serial)) in attributes.iter().enumerate().take(64) {
            if enabled && !self.attribute_fits(gl, index as u32, serial, reads) {
                failing |= 1 << index;
            }
        }
        if failing == 0 {
            return Ok(Disabled(0));
        }
        if failing & self.used_attributes(gl) != 0 {
            return Err(Error::OutOfRange);
        }
        for index in (0..64).filter(|index| failing & (1 << index) != 0) {
            // SAFETY: an index below MAX_VERTEX_ATTRIBS (an entry of the
            // shadow).
            unsafe { (gl.disable_vertex_attrib_array)(index) };
        }
        Ok(Disabled(failing))
    }

    /// Enables again the arrays that [`GlContext::bounded_draw`] disabled.
    pub(crate) fn end_bounded_draw(gl: &GlFunctions, disabled: Disabled) {
        for index in (0..64).filter(|index| disabled.0 & (1 << index) != 0) {
            // SAFETY: an index below MAX_VERTEX_ATTRIBS, as when it was
            // disabled.
            unsafe { (gl.enable_vertex_attrib_array)(index) };
        }
    }

    /// Sets the primitive restart index to the maximum of the index type
    /// `kind`, if it is another one now.
    fn set_restart_index(&self, kind: u32) {
        let index = restart_index(kind);
        if self.mac.restart_index.replace(index) != index {
            // SAFETY: one value.
            unsafe { (self.display.api.mac.primitive_restart_index)(index) };
        }
    }

    /// The largest index of `range` of the bound element array buffer that
    /// is not the restart index.
    fn largest_index(&self, gl: &GlFunctions, range: IndexRange) -> Result<Option<u32>, Error> {
        let serial = self.vertex.current()?.element_buffer;
        let mut binding = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_ELEMENT_ARRAY_BUFFER_BINDING, &raw mut binding) };
        if serial == 0 || !self.is_buffer(serial, binding) {
            return Err(Error::OutOfRange);
        }
        self.mac
            .bounds
            .borrow_mut()
            .largest_index(serial, range, |size| self.read_element_array(gl, size))
            .map_err(|_| Error::OutOfRange)
    }

    /// The contents of the bound element array buffer, if the driver has
    /// `size` bytes for it.
    fn read_element_array(&self, gl: &GlFunctions, size: u64) -> Option<Vec<u8>> {
        let mut driver_size = 0i64;
        // SAFETY: the query gives one integer; the element array buffer is
        // bound (checked by the caller).
        unsafe {
            (self.display.api.mac.get_buffer_parameteri64v)(
                GL_ELEMENT_ARRAY_BUFFER,
                GL_BUFFER_SIZE,
                &raw mut driver_size,
            );
        }
        if u64::try_from(driver_size).ok() != Some(size) {
            return None;
        }
        let len = usize::try_from(size).ok()?;
        let mut data = Vec::new();
        data.try_reserve_exact(len).ok()?;
        data.resize(len, 0u8);
        if len == 0 {
            return Some(data);
        }
        let length = isize::try_from(len).ok()?;
        // SAFETY: maps the whole bound buffer for reading; null if the
        // driver refuses (OpenGL 4.1 §2.9.3).
        let mapped: *mut c_void =
            unsafe { (gl.map_buffer_range)(GL_ELEMENT_ARRAY_BUFFER, 0, length, GL_MAP_READ_BIT) };
        if mapped.is_null() {
            return None;
        }
        // SAFETY: the mapping has `len` readable bytes (the driver's size
        // of the buffer, asked above) and `data` has `len` writable bytes;
        // they do not overlap.
        unsafe { std::ptr::copy_nonoverlapping(mapped.cast::<u8>(), data.as_mut_ptr(), len) };
        // SAFETY: unmaps the buffer mapped above; the pointer is not used
        // after.
        unsafe { (gl.unmap_buffer)(GL_ELEMENT_ARRAY_BUFFER) };
        Some(data)
    }

    /// True if the driver's buffer binding `binding` is the name of the
    /// buffer that the shadow knows as `serial`. A buffer without storage
    /// has no recorded name: its size is 0, so no read of it fits.
    fn is_buffer(&self, serial: u64, binding: i32) -> bool {
        match self.mac.bounds.borrow().name(serial) {
            Some(name) => u32::try_from(binding) == Ok(name),
            None => true,
        }
    }

    /// One integer of `glGetVertexAttribiv`.
    fn attribute_integer(gl: &GlFunctions, index: u32, pname: u32) -> i32 {
        let mut value = 0;
        // SAFETY: the index is below the driver's attribute count (an
        // entry of the shadow); the query gives one integer.
        unsafe { (gl.get_vertex_attribiv)(index, pname, &raw mut value) };
        value
    }

    /// True if the draw's reads of the enabled attribute `index` stay
    /// inside its buffer, which the shadow knows as `serial`.
    fn attribute_fits(&self, gl: &GlFunctions, index: u32, serial: u64, reads: Reads) -> bool {
        let integer = |pname| GlContext::attribute_integer(gl, index, pname);
        let binding = integer(GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING);
        if serial == 0 || !self.is_buffer(serial, binding) {
            return false;
        }
        let size = integer(GL_VERTEX_ATTRIB_ARRAY_SIZE);
        let kind = integer(GL_VERTEX_ATTRIB_ARRAY_TYPE) as u32;
        let Some(element_size) = element_size(size, kind) else {
            return false;
        };
        let Ok(stride) = u64::try_from(integer(GL_VERTEX_ATTRIB_ARRAY_STRIDE)) else {
            return false;
        };
        let mut pointer: *mut c_void = std::ptr::null_mut();
        // SAFETY: the index is below the driver's attribute count; the
        // query writes one pointer (the offset into the buffer).
        unsafe {
            (self.display.api.mac.get_vertex_attrib_pointerv)(
                index,
                GL_VERTEX_ATTRIB_ARRAY_POINTER,
                &raw mut pointer,
            );
        }
        let layout = Layout {
            element_size,
            stride: if stride == 0 { element_size } else { stride },
            offset: pointer.addr() as u64,
            divisor: integer(GL_VERTEX_ATTRIB_ARRAY_DIVISOR) as u32,
        };
        layout.fits(reads, self.mac.bounds.borrow().size(serial))
    }

    /// The attribute locations that the program in use reads (a bit per
    /// location); all bits when the layer cannot tell.
    fn used_attributes(&self, gl: &GlFunctions) -> u64 {
        let mac = &self.display.api.mac;
        let mut program = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_CURRENT_PROGRAM, &raw mut program) };
        let Some(program) = u32::try_from(program).ok().filter(|&name| name != 0) else {
            return u64::MAX;
        };
        let program_integer = |pname| {
            let mut value = 0;
            // SAFETY: the name of the program in use; the query gives one
            // integer.
            unsafe { (gl.get_programiv)(program, pname, &raw mut value) };
            value
        };
        if program_integer(GL_LINK_STATUS) != 1 {
            return u64::MAX;
        }
        let count = u32::try_from(program_integer(GL_ACTIVE_ATTRIBUTES)).unwrap_or(0);
        let mut used = 0;
        for index in 0..count.min(256) {
            let mut name = [0 as c_char; NAME_ROOM];
            let (mut length, mut size, mut kind) = (0, 0, 0);
            // SAFETY: an index below ACTIVE_ATTRIBUTES; the driver writes
            // at most `NAME_ROOM` bytes of the name with its NUL, and one
            // value to each of the other three.
            unsafe {
                (mac.get_active_attrib)(
                    program,
                    index,
                    NAME_ROOM as i32,
                    &raw mut length,
                    &raw mut size,
                    &raw mut kind,
                    name.as_mut_ptr(),
                );
            }
            // A name that did not fit: the layer cannot ask its location.
            if !(1..NAME_ROOM as i32 - 1).contains(&length) {
                return u64::MAX;
            }
            if let Some(last) = name.last_mut() {
                *last = 0;
            }
            // SAFETY: `name` is NUL-terminated (its last byte is 0) and
            // outlives the call; the function only reads it.
            let location = unsafe { (mac.get_attrib_location)(program, name.as_ptr()) };
            // A built-in (`gl_VertexID`) has no location.
            if let Ok(location) = u32::try_from(location) {
                used |= location_bits(location, locations(kind, size));
            }
        }
        used
    }
}

#[cfg(test)]
mod tests {
    use super::{location_bits, locations, non_negative};
    use crate::consts::GL_FLOAT;
    use crate::mac::consts::{GL_FLOAT_MAT3, GL_FLOAT_MAT4X2};

    #[test]
    fn a_matrix_takes_a_location_per_column() {
        assert_eq!(locations(GL_FLOAT, 1), 1);
        assert_eq!(locations(GL_FLOAT_MAT3, 1), 3);
        assert_eq!(locations(GL_FLOAT_MAT4X2, 2), 8);
        assert_eq!(locations(GL_FLOAT, -1), 1);
        assert_eq!(location_bits(1, 3), 0b1110);
        assert_eq!(location_bits(62, 4), 0b11 << 62);
        assert_eq!(location_bits(u32::MAX, 4), 0);
    }

    #[test]
    fn negative_counts_are_out_of_range() {
        assert_eq!(non_negative(3).ok(), Some(3));
        assert!(non_negative(-1).is_err());
    }
}
