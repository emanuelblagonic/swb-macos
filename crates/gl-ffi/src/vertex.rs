//! Buffers, vertex attributes, vertex array objects and draws (ADR 0060
//! section 8): no call reads client memory through an offset.
//!
//! OpenGL ES reads vertex and index data from client memory when no buffer
//! is bound and vertex array object 0 is bound, and then the "offset" of
//! `glVertexAttribPointer` and `glDrawElements` is an address. The context
//! therefore makes its own vertex array object, which stands for the
//! page's default vertex array, and never binds 0: a page's vertex array
//! object ([`VertexArray`]) is bound in its place, and the context's own
//! one comes back for `None` and when the bound one is deleted (OpenGL ES
//! 3.0.6 §2.11 would revert to 0). The layer keeps a shadow of what each
//! vertex array object reads through: the element array buffer, and for
//! each attribute whether it is enabled and whether its pointer was set
//! with a buffer bound. A draw with an enabled attribute without a buffer,
//! and an indexed draw without an element array buffer, are refused. Reads
//! past the end of a buffer rely on robust buffer access (ADR 0060 section
//! 7), which every context has. macOS has no robust buffer access: there
//! the layer checks the bounds of every draw itself (`mac/draws.rs`, ADR
//! 0179 section 5).
//!
//! The shadow follows the driver only if every call that changes it
//! succeeds in the driver. So the layer checks the arguments of those calls
//! with the error rules of OpenGL ES 3.0.6 (§2.9.6 `VertexAttribPointer`,
//! §2.10.1 `BindBuffer`, §2.11 `BindVertexArray`) before it calls, and
//! refuses what the driver would refuse. A deleted buffer is unbound from
//! the bindings of the context and of the bound vertex array object
//! (§2.10.1, Appendix D.1.2); a vertex array object that is not bound keeps
//! it, and the driver keeps its storage while it is attached. The shadow
//! names buffers by a serial number of their own, so a buffer name that the
//! driver gives again after a delete is not taken for the old buffer.
//!
//! The shadow alone does not carry the guarantee: before each draw the
//! layer also asks the driver for the buffer binding of every attribute
//! that the shadow has enabled, and for an indexed draw the element array
//! buffer binding, and refuses the draw if one is 0 (see
//! `check_driver_bindings`). The guarantee then does not depend on the
//! driver keeping a deleted buffer in a vertex array object that is not
//! bound (OpenGL ES 3.0.6 Appendix D.1.2).
//!
//! The pixel buffer targets and the generic transform feedback target are
//! recorded only: the driver has a pixel buffer bound only inside a
//! transfer of the layer (`pixel_buffers.rs`, ADR 0181 section 3), and
//! buffers at the transform feedback points only between a begin and an
//! end (`transform_feedback.rs`, section 4). `COPY_READ_BUFFER` and
//! `COPY_WRITE_BUFFER` are bound (they change no pointer's meaning).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Error;
use crate::consts::{
    GL_ARRAY_BUFFER, GL_BYTE, GL_COPY_READ_BUFFER, GL_COPY_WRITE_BUFFER, GL_ELEMENT_ARRAY_BUFFER,
    GL_ELEMENT_ARRAY_BUFFER_BINDING, GL_FIXED, GL_FLOAT, GL_HALF_FLOAT, GL_INT,
    GL_INT_2_10_10_10_REV, GL_MAP_READ_BIT, GL_MAX_VERTEX_ATTRIBS, GL_PIXEL_PACK_BUFFER,
    GL_PIXEL_UNPACK_BUFFER, GL_SHORT, GL_TRANSFORM_FEEDBACK_BUFFER, GL_UNIFORM_BUFFER,
    GL_UNSIGNED_BYTE, GL_UNSIGNED_INT, GL_UNSIGNED_INT_2_10_10_10_REV, GL_UNSIGNED_SHORT,
    GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING,
};
use crate::context::GlContext;
use crate::data::{Bytes, BytesMut};
use crate::handles::{Buffer, VertexArray};
use crate::loader::GlFunctions;
use crate::pixel_buffers::leave_pixel_target;

// macOS: the bounds check of the draws (ADR 0179).
#[cfg(target_os = "macos")]
#[path = "mac/draws.rs"]
mod mac;

/// At most this many attributes are tracked (OpenGL ES 3.0 requires 16).
const MAX_TRACKED_ATTRIBUTES: usize = 64;

/// What one vertex array object reads through: its element array buffer,
/// and per attribute whether it is enabled and the buffer that its pointer
/// reads (by serial; 0: none, the pointer would be an address).
#[derive(Clone, Debug, Default)]
struct ArrayShadow {
    element_buffer: u64,
    attributes: Vec<(bool, u64)>,
}

/// The vertex state of a context; see the module docs.
#[derive(Debug, Default)]
pub(crate) struct VertexShadow {
    /// The driver's name of the context's own vertex array object.
    own: u32,
    /// The name of the bound vertex array object (`own` or a page's).
    bound: u32,
    /// Each vertex array object by name, the context's own one too.
    arrays: HashMap<u32, ArrayShadow>,
    /// The serial of each live buffer, by name.
    buffers: HashMap<u32, u64>,
    next_serial: u64,
    /// The context's bindings: `ARRAY_BUFFER`, `COPY_READ_BUFFER`,
    /// `COPY_WRITE_BUFFER` (names; 0: none).
    array_buffer: u32,
    pub(crate) copy_read: u32,
    copy_write: u32,
    /// The bindings of `UNIFORM_BUFFER` (`uniform_blocks.rs`).
    pub(crate) uniform: crate::uniform_blocks::UniformBindings,
    /// The buffers of `PIXEL_PACK_BUFFER` and `PIXEL_UNPACK_BUFFER`
    /// (names; 0: none). They are recorded only: the driver has them
    /// bound only inside a call of the layer (`pixel_buffers.rs`).
    pub(crate) pixel_pack: u32,
    pub(crate) pixel_unpack: u32,
    /// The buffer of the generic binding point `TRANSFORM_FEEDBACK_BUFFER`
    /// (a name; 0: none), recorded only as the two above: the driver's
    /// transform feedback bindings are those of a capture
    /// (`transform_feedback.rs`).
    pub(crate) feedback_buffer: u32,
    /// The number of attributes.
    count: usize,
    /// True once a draw was refused because the driver's bindings had no
    /// buffer (one `warn!`).
    warned: AtomicBool,
}

impl VertexShadow {
    /// Makes and binds the context's own vertex array object of the context
    /// that is current; the shadow of a new context.
    pub(crate) fn create(gl: &GlFunctions) -> VertexShadow {
        let mut vertex_array = 0;
        // SAFETY: room for one name.
        unsafe { (gl.gen_vertex_arrays)(1, &raw mut vertex_array) };
        // SAFETY: binds the context's own vertex array object (a name from
        // glGenVertexArrays); 0 is never bound.
        unsafe { (gl.bind_vertex_array)(vertex_array) };
        let mut max = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_MAX_VERTEX_ATTRIBS, &raw mut max) };
        VertexShadow::new(vertex_array, max)
    }

    fn new(own: u32, max_attributes: i32) -> VertexShadow {
        let count = usize::try_from(max_attributes)
            .unwrap_or(0)
            .min(MAX_TRACKED_ATTRIBUTES);
        let mut shadow = VertexShadow {
            own,
            bound: own,
            count,
            ..VertexShadow::default()
        };
        shadow.arrays.insert(own, shadow.new_array());
        shadow
    }

    fn new_array(&self) -> ArrayShadow {
        ArrayShadow {
            element_buffer: 0,
            attributes: vec![(false, 0); self.count],
        }
    }

    /// True once the context's own vertex array object exists.
    fn ready(&self) -> Result<(), Error> {
        if self.own == 0 {
            return Err(Error::Refused("no vertex array object"));
        }
        Ok(())
    }

    /// The bound vertex array object's shadow.
    fn current(&self) -> Result<&ArrayShadow, Error> {
        self.arrays
            .get(&self.bound)
            .ok_or(Error::Refused("no vertex array object"))
    }

    fn current_mut(&mut self) -> Result<&mut ArrayShadow, Error> {
        self.arrays
            .get_mut(&self.bound)
            .ok_or(Error::Refused("no vertex array object"))
    }

    /// Records a new buffer name.
    fn created(&mut self, name: u32) {
        self.next_serial += 1;
        self.buffers.insert(name, self.next_serial);
    }

    /// The serial of a live buffer name (0 for 0).
    pub(crate) fn serial(&self, name: u32) -> u64 {
        self.buffers.get(&name).copied().unwrap_or(0)
    }

    /// The serial of the buffer bound to `target` (0: none).
    pub(crate) fn target_serial(&self, target: u32) -> u64 {
        match target {
            GL_ARRAY_BUFFER => self.serial(self.array_buffer),
            GL_COPY_READ_BUFFER => self.serial(self.copy_read),
            GL_COPY_WRITE_BUFFER => self.serial(self.copy_write),
            GL_UNIFORM_BUFFER => self.serial(self.uniform.generic),
            GL_PIXEL_PACK_BUFFER => self.serial(self.pixel_pack),
            GL_PIXEL_UNPACK_BUFFER => self.serial(self.pixel_unpack),
            GL_TRANSFORM_FEEDBACK_BUFFER => self.serial(self.feedback_buffer),
            GL_ELEMENT_ARRAY_BUFFER => self.current().map_or(0, |array| array.element_buffer),
            _ => 0,
        }
    }

    /// Records a `glBindBuffer` of one of the bound targets.
    pub(crate) fn bind(&mut self, target: u32, buffer: u32) -> Result<(), Error> {
        let serial = self.serial(buffer);
        match target {
            GL_ARRAY_BUFFER => self.array_buffer = buffer,
            GL_COPY_READ_BUFFER => self.copy_read = buffer,
            GL_COPY_WRITE_BUFFER => self.copy_write = buffer,
            GL_UNIFORM_BUFFER => self.uniform.generic = buffer,
            GL_PIXEL_PACK_BUFFER => self.pixel_pack = buffer,
            GL_PIXEL_UNPACK_BUFFER => self.pixel_unpack = buffer,
            GL_TRANSFORM_FEEDBACK_BUFFER => self.feedback_buffer = buffer,
            GL_ELEMENT_ARRAY_BUFFER => self.current_mut()?.element_buffer = serial,
            _ => return Err(Error::Refused("a buffer target outside the subset")),
        }
        Ok(())
    }

    /// The buffer bound to `target` (a name; the element array buffer only
    /// as "some buffer"); refused for other targets and for no buffer.
    fn bound(&self, target: u32) -> Result<(), Error> {
        let bound = match target {
            GL_ARRAY_BUFFER => self.array_buffer != 0,
            GL_COPY_READ_BUFFER => self.copy_read != 0,
            GL_COPY_WRITE_BUFFER => self.copy_write != 0,
            GL_UNIFORM_BUFFER => self.uniform.generic != 0,
            GL_PIXEL_PACK_BUFFER => self.pixel_pack != 0,
            GL_PIXEL_UNPACK_BUFFER => self.pixel_unpack != 0,
            GL_TRANSFORM_FEEDBACK_BUFFER => self.feedback_buffer != 0,
            GL_ELEMENT_ARRAY_BUFFER => self.current()?.element_buffer != 0,
            _ => return Err(Error::Refused("a buffer target outside the subset")),
        };
        if !bound {
            return Err(Error::Refused("no buffer bound to the target"));
        }
        Ok(())
    }

    /// Records the deletion of the buffer `name`: unbound from the context
    /// and from the bound vertex array object.
    fn deleted(&mut self, name: u32) {
        let serial = self.buffers.remove(&name).unwrap_or(0);
        self.uniform.deleted(name);
        for binding in [
            &mut self.array_buffer,
            &mut self.copy_read,
            &mut self.copy_write,
            &mut self.pixel_pack,
            &mut self.pixel_unpack,
            &mut self.feedback_buffer,
        ] {
            if *binding == name {
                *binding = 0;
            }
        }
        if serial == 0 {
            return;
        }
        if let Some(array) = self.arrays.get_mut(&self.bound) {
            if array.element_buffer == serial {
                array.element_buffer = 0;
            }
            for attribute in &mut array.attributes {
                if attribute.1 == serial {
                    attribute.1 = 0;
                }
            }
        }
    }

    /// True if an enabled attribute of the bound vertex array object
    /// reads the buffer `serial`.
    pub(crate) fn reads(&self, serial: u64) -> bool {
        serial != 0
            && self.current().is_ok_and(|array| {
                array
                    .attributes
                    .iter()
                    .any(|&(enabled, buffer)| enabled && buffer == serial)
            })
    }

    /// Records an enable or disable; refused for an index that the driver
    /// does not have.
    fn set_enabled(&mut self, index: u32, enabled: bool) -> Result<(), Error> {
        let attribute = self
            .current_mut()?
            .attributes
            .get_mut(index as usize)
            .ok_or(Error::Refused("attribute index"))?;
        attribute.0 = enabled;
        Ok(())
    }

    /// Checks the arguments of `glVertexAttribPointer` (`integer`: of
    /// `glVertexAttribIPointer`) by OpenGL ES 3.0.6 §2.9.6, so the driver
    /// takes the call, and records the buffer.
    fn pointer(
        &mut self,
        index: u32,
        size: i32,
        kind: u32,
        stride: i32,
        integer: bool,
    ) -> Result<(), Error> {
        let packed = matches!(kind, GL_INT_2_10_10_10_REV | GL_UNSIGNED_INT_2_10_10_10_REV);
        let whole = matches!(
            kind,
            GL_BYTE | GL_UNSIGNED_BYTE | GL_SHORT | GL_UNSIGNED_SHORT | GL_INT | GL_UNSIGNED_INT
        );
        let known = if integer {
            whole
        } else {
            whole || packed || matches!(kind, GL_FIXED | GL_FLOAT | GL_HALF_FLOAT)
        };
        if !known || !(1..=4).contains(&size) || (packed && size != 4) || stride < 0 {
            return Err(Error::Refused("vertex attribute pointer arguments"));
        }
        if self.array_buffer == 0 {
            return Err(Error::Refused("no array buffer bound"));
        }
        let serial = self.serial(self.array_buffer);
        let attribute = self
            .current_mut()?
            .attributes
            .get_mut(index as usize)
            .ok_or(Error::Refused("attribute index"))?;
        attribute.1 = serial;
        Ok(())
    }

    /// Refused if an enabled attribute of the bound vertex array object has
    /// no buffer.
    fn check_attributes(&self) -> Result<(), Error> {
        if self
            .current()?
            .attributes
            .iter()
            .any(|&(enabled, buffer)| enabled && buffer == 0)
        {
            return Err(Error::Refused("an enabled attribute without a buffer"));
        }
        Ok(())
    }

    /// Refused for an attribute index that the driver does not have.
    fn check_index(&self, index: u32) -> Result<(), Error> {
        if index as usize >= self.count {
            return Err(Error::Refused("attribute index"));
        }
        Ok(())
    }
}

/// What `glBufferData` gets.
#[derive(Clone, Copy, Debug)]
pub enum BufferData<'a> {
    /// The new contents.
    Bytes(Bytes<'a>),
    /// A size; the driver gives the contents no defined value.
    Size(u64),
}

/// A generic attribute's current value (`glVertexAttrib4fv`,
/// `glVertexAttribI4iv`, `glVertexAttribI4uiv`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AttribValue {
    /// Floats.
    Float([f32; 4]),
    /// Signed integers.
    Int([i32; 4]),
    /// Unsigned integers.
    Uint([u32; 4]),
}

impl GlContext {
    /// Asks the driver, for the draw that is about to run, for the buffer
    /// binding of each attribute that the shadow has enabled and (for an
    /// indexed draw) of the element array buffer of the bound vertex array
    /// object; refused if one is 0, whatever the shadow says, since the
    /// driver would then read client memory. Costs one `glGetVertexAttribiv`
    /// per enabled attribute, and one `glGetIntegerv` for an indexed draw.
    fn check_driver_bindings(&self, gl: &GlFunctions, indexed: bool) -> Result<(), Error> {
        let mut missing = false;
        for (index, &(enabled, _)) in self.vertex.current()?.attributes.iter().enumerate() {
            if !enabled {
                continue;
            }
            let mut binding = 0;
            // SAFETY: the index is below the driver's attribute count (the
            // shadow has `MAX_VERTEX_ATTRIBS` entries at most); the query
            // gives one integer.
            unsafe {
                (gl.get_vertex_attribiv)(
                    index as u32,
                    GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING,
                    &raw mut binding,
                );
            }
            missing |= binding == 0;
        }
        if indexed {
            let mut binding = 0;
            // SAFETY: the query gives one integer.
            unsafe { (gl.get_integerv)(GL_ELEMENT_ARRAY_BUFFER_BINDING, &raw mut binding) };
            missing |= binding == 0;
        }
        if missing {
            if !self.vertex.warned.swap(true, Ordering::Relaxed) {
                log::warn!("a draw was refused: the driver has no buffer for an enabled attribute");
            }
            return Err(Error::Refused("the driver has no buffer for the draw"));
        }
        Ok(())
    }

    /// `glGenBuffers` of one name.
    pub fn create_buffer(&mut self) -> Result<Buffer, Error> {
        let gl = self.gl()?;
        let mut name = 0;
        // SAFETY: room for one name.
        unsafe { (gl.gen_buffers)(1, &raw mut name) };
        if name == 0 {
            return Err(Error::Refused("glGenBuffers failed"));
        }
        self.vertex.created(name);
        Ok(Buffer::new(name, self.id))
    }

    /// `glDeleteBuffers` of one buffer; the bindings of the context and of
    /// the bound vertex array object that used it have no buffer then.
    pub fn delete_buffer(&mut self, buffer: Buffer) -> Result<(), Error> {
        let name = buffer.into_name_in(self.id)?;
        let gl = self.gl()?;
        self.feedback_buffer_deleted(gl, self.vertex.serial(name));
        // SAFETY: one name.
        unsafe { (gl.delete_buffers)(1, &raw const name) };
        #[cfg(target_os = "macos")]
        let released = self.vertex.bound_references(name);
        self.vertex.deleted(name);
        #[cfg(target_os = "macos")]
        self.bounds_deleted(released);
        Ok(())
    }

    /// `glBindBuffer` of `ARRAY_BUFFER`, `ELEMENT_ARRAY_BUFFER`,
    /// `COPY_READ_BUFFER`, `COPY_WRITE_BUFFER` or `UNIFORM_BUFFER`. A bind
    /// of `PIXEL_PACK_BUFFER` or `PIXEL_UNPACK_BUFFER` is recorded and not
    /// given to the driver (`pixel_buffers.rs`): it would change the
    /// meaning of the pointers of pixel transfers. Other targets are
    /// refused.
    pub fn bind_buffer(&mut self, target: u32, buffer: Option<&Buffer>) -> Result<(), Error> {
        let name = buffer.map_or(Ok(0), |b| b.name_in(self.id))?;
        if !matches!(
            target,
            GL_ARRAY_BUFFER
                | GL_ELEMENT_ARRAY_BUFFER
                | GL_COPY_READ_BUFFER
                | GL_COPY_WRITE_BUFFER
                | GL_UNIFORM_BUFFER
        ) {
            return self.record_pixel_buffer(target, name);
        }
        self.vertex.ready()?;
        let gl = self.gl()?;
        // SAFETY: a target of the subset and a name from glGenBuffers that
        // was not deleted (or 0); OpenGL ES 3.0.6 §2.10.1: the bind then
        // succeeds.
        unsafe { (gl.bind_buffer)(target, name) };
        #[cfg(target_os = "macos")]
        self.bounds_binding(target, name);
        self.vertex.bind(target, name)
    }

    /// `glBufferData` of the buffer bound to `target`.
    pub fn buffer_data(&self, target: u32, data: BufferData<'_>, usage: u32) -> Result<(), Error> {
        self.vertex.bound(target)?;
        let (size, pointer) = match data {
            BufferData::Bytes(bytes) => (bytes.len() as u64, bytes.pointer()),
            BufferData::Size(size) => (size, std::ptr::null()),
        };
        let size = isize::try_from(size).map_err(|_| Error::Refused("buffer size"))?;
        self.feedback_allows_storage(self.vertex.target_serial(target))?;
        let gl = self.gl()?;
        self.enter_pixel_target(gl, target);
        // SAFETY: the driver reads `size` bytes from `pointer`, which has
        // that many (the slice or the checked shared range), or none
        // (null).
        #[cfg(not(target_os = "macos"))]
        unsafe {
            (gl.buffer_data)(target, size, pointer, usage);
        }
        // SAFETY: as above; the function reads no other byte of `pointer`.
        #[cfg(target_os = "macos")]
        unsafe {
            crate::uniform_blocks::store_padded(gl, target, size, pointer, usage);
        }
        #[cfg(target_os = "macos")]
        self.bounds_stored(target, size as u64);
        leave_pixel_target(gl, target);
        Ok(())
    }

    /// `glBufferSubData` of the buffer bound to `target`: `data` at
    /// `offset`. The driver checks the range against the buffer's size
    /// (`INVALID_VALUE` outside it, OpenGL ES 3.0.6 §2.10.2) and reads
    /// `data.len()` bytes.
    pub fn buffer_sub_data(&self, target: u32, offset: u64, data: Bytes<'_>) -> Result<(), Error> {
        self.vertex.bound(target)?;
        let offset = isize::try_from(offset).map_err(|_| Error::Refused("buffer offset"))?;
        let size = isize::try_from(data.len()).map_err(|_| Error::Refused("buffer size"))?;
        let gl = self.gl()?;
        self.enter_pixel_target(gl, target);
        // SAFETY: the driver reads `size` bytes from the pointer, which has
        // that many (the slice or the checked shared range).
        unsafe { (gl.buffer_sub_data)(target, offset, size, data.pointer()) };
        leave_pixel_target(gl, target);
        #[cfg(target_os = "macos")]
        self.bounds_written(target);
        Ok(())
    }

    /// `glCopyBufferSubData` between the buffers bound to two targets; the
    /// driver checks the ranges (OpenGL ES 3.0.6 §2.10.5). No client
    /// memory.
    pub fn copy_buffer_sub_data(
        &self,
        targets: [u32; 2],
        read_offset: u64,
        write_offset: u64,
        size: u64,
    ) -> Result<(), Error> {
        let [read, write] = targets;
        self.vertex.bound(read)?;
        self.vertex.bound(write)?;
        let number = |v: u64| isize::try_from(v).map_err(|_| Error::Refused("buffer range"));
        let (r, w, n) = (number(read_offset)?, number(write_offset)?, number(size)?);
        let gl = self.gl()?;
        self.enter_pixel_target(gl, read);
        self.enter_pixel_target(gl, write);
        // SAFETY: values only: both targets have a buffer (no address).
        unsafe { (gl.copy_buffer_sub_data)(read, write, r, w, n) };
        leave_pixel_target(gl, read);
        leave_pixel_target(gl, write);
        #[cfg(target_os = "macos")]
        self.bounds_written(write);
        Ok(())
    }

    /// Copies `out.len()` bytes from `offset` of `buffer` into `out`
    /// (`getBufferSubData`): the buffer is mapped for reading through
    /// `COPY_READ_BUFFER`, copied and unmapped, and the binding of
    /// `COPY_READ_BUFFER` is restored. False if the driver refused the
    /// mapping (a range outside the buffer).
    pub fn read_buffer_range(
        &mut self,
        buffer: &Buffer,
        offset: u64,
        mut out: BytesMut<'_>,
    ) -> Result<bool, Error> {
        let name = buffer.name_in(self.id)?;
        let len = out.len();
        let offset = isize::try_from(offset).map_err(|_| Error::Refused("buffer offset"))?;
        let size = isize::try_from(len).map_err(|_| Error::Refused("buffer size"))?;
        let destination = out.pointer()?.cast::<u8>();
        self.vertex.ready()?;
        let gl = self.gl()?;
        let previous = self.vertex.copy_read;
        // SAFETY: a name from glGenBuffers that was not deleted.
        unsafe { (gl.bind_buffer)(GL_COPY_READ_BUFFER, name) };
        // SAFETY: maps `size` bytes of the bound buffer for reading; null if
        // the range is outside it (OpenGL ES 3.0.6 §2.10.3).
        let mapped: *mut c_void =
            unsafe { (gl.map_buffer_range)(GL_COPY_READ_BUFFER, offset, size, GL_MAP_READ_BIT) };
        let ok = !mapped.is_null();
        if ok {
            // SAFETY: the mapping has `len` readable bytes (the range that
            // was mapped) and `destination` has `len` writable bytes (the
            // checked slice or shared range); they do not overlap.
            unsafe { std::ptr::copy_nonoverlapping(mapped.cast::<u8>(), destination, len) };
            // SAFETY: unmaps the buffer mapped above; the pointer is not used
            // after.
            unsafe { (gl.unmap_buffer)(GL_COPY_READ_BUFFER) };
        }
        // SAFETY: the previous binding: a live name or 0.
        unsafe { (gl.bind_buffer)(GL_COPY_READ_BUFFER, previous) };
        Ok(ok)
    }

    /// `glEnableVertexAttribArray` of the bound vertex array object.
    pub fn enable_vertex_attrib_array(&mut self, index: u32) -> Result<(), Error> {
        self.vertex.ready()?;
        let gl = self.gl()?;
        self.vertex.set_enabled(index, true)?;
        // SAFETY: an index below MAX_VERTEX_ATTRIBS (checked by the shadow).
        unsafe { (gl.enable_vertex_attrib_array)(index) };
        Ok(())
    }

    /// `glDisableVertexAttribArray`.
    pub fn disable_vertex_attrib_array(&mut self, index: u32) -> Result<(), Error> {
        self.vertex.ready()?;
        let gl = self.gl()?;
        self.vertex.set_enabled(index, false)?;
        // SAFETY: as above.
        unsafe { (gl.disable_vertex_attrib_array)(index) };
        Ok(())
    }

    /// `glVertexAttribPointer` with an offset into the bound array buffer;
    /// refused without one (the offset would be an address) and for
    /// arguments that the driver would refuse.
    pub fn vertex_attrib_pointer(
        &mut self,
        index: u32,
        size: i32,
        kind: u32,
        normalized: bool,
        stride: i32,
        offset: u64,
    ) -> Result<(), Error> {
        let offset = usize::try_from(offset).map_err(|_| Error::Refused("offset"))?;
        self.vertex.ready()?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        let before = self.vertex.attribute_serial(index);
        self.vertex.pointer(index, size, kind, stride, false)?;
        #[cfg(target_os = "macos")]
        self.bounds_pointer(index, before);
        // SAFETY: a buffer is bound to ARRAY_BUFFER, so the pointer is an
        // offset into it (OpenGL ES 3.0.6 §2.10.6), not an address; the
        // arguments pass the checks of §2.9.6, so the driver records the
        // buffer as the shadow did.
        unsafe {
            (gl.vertex_attrib_pointer)(
                index,
                size,
                kind,
                u8::from(normalized),
                stride,
                std::ptr::without_provenance(offset),
            );
        };
        Ok(())
    }

    /// `glVertexAttribIPointer`, as [`GlContext::vertex_attrib_pointer`]
    /// with the integer types.
    pub fn vertex_attrib_i_pointer(
        &mut self,
        index: u32,
        size: i32,
        kind: u32,
        stride: i32,
        offset: u64,
    ) -> Result<(), Error> {
        let offset = usize::try_from(offset).map_err(|_| Error::Refused("offset"))?;
        self.vertex.ready()?;
        let gl = self.gl()?;
        #[cfg(target_os = "macos")]
        let before = self.vertex.attribute_serial(index);
        self.vertex.pointer(index, size, kind, stride, true)?;
        #[cfg(target_os = "macos")]
        self.bounds_pointer(index, before);
        // SAFETY: as in `vertex_attrib_pointer`: the pointer is an offset
        // into the bound array buffer.
        unsafe {
            (gl.vertex_attrib_i_pointer)(
                index,
                size,
                kind,
                stride,
                std::ptr::without_provenance(offset),
            );
        };
        Ok(())
    }

    /// `glVertexAttribDivisor` of the bound vertex array object.
    pub fn vertex_attrib_divisor(&self, index: u32, divisor: u32) -> Result<(), Error> {
        self.vertex.check_index(index)?;
        let gl = self.gl()?;
        // SAFETY: values only.
        unsafe { (gl.vertex_attrib_divisor)(index, divisor) };
        Ok(())
    }

    /// The current value of a generic attribute (`glVertexAttrib4fv`,
    /// `glVertexAttribI4iv`, `glVertexAttribI4uiv`): the driver reads 4
    /// values, which the value has.
    pub fn vertex_attrib(&self, index: u32, value: &AttribValue) -> Result<(), Error> {
        self.vertex.check_index(index)?;
        let gl = self.gl()?;
        match value {
            // SAFETY: the driver reads 4 floats, which the array has.
            AttribValue::Float(v) => unsafe { (gl.vertex_attrib4fv)(index, v.as_ptr()) },
            // SAFETY: the driver reads 4 integers, which the array has.
            AttribValue::Int(v) => unsafe { (gl.vertex_attrib_i4iv)(index, v.as_ptr()) },
            // SAFETY: as above.
            AttribValue::Uint(v) => unsafe { (gl.vertex_attrib_i4uiv)(index, v.as_ptr()) },
        }
        Ok(())
    }

    /// The driver's buffer binding of attribute `index` and of the element
    /// array buffer of the bound vertex array object (names; 0: none).
    /// For the driver tests.
    #[cfg(feature = "driver-tests")]
    pub fn driver_bindings(&self, index: u32) -> Result<(i32, i32), Error> {
        let gl = self.gl()?;
        let (mut attribute, mut element) = (0, 0);
        // SAFETY: the query gives one integer; an index that the driver does
        // not have is an error flag only.
        unsafe {
            (gl.get_vertex_attribiv)(
                index,
                GL_VERTEX_ATTRIB_ARRAY_BUFFER_BINDING,
                &raw mut attribute,
            );
        }
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_ELEMENT_ARRAY_BUFFER_BINDING, &raw mut element) };
        Ok((attribute, element))
    }

    /// Deletes the buffer in the driver only, behind the shadow's back, so
    /// that the shadow and the driver differ. For the driver tests of the
    /// refusal by the driver's bindings.
    #[cfg(feature = "driver-tests")]
    pub fn delete_buffer_behind_the_shadow(&self, buffer: &Buffer) -> Result<(), Error> {
        let name = buffer.name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.delete_buffers)(1, &raw const name) };
        Ok(())
    }

    /// `glGenVertexArrays` of one page vertex array object.
    pub fn create_vertex_array(&mut self) -> Result<VertexArray, Error> {
        self.vertex.ready()?;
        let gl = self.gl()?;
        let mut name = 0;
        // SAFETY: room for one name.
        unsafe { (gl.gen_vertex_arrays)(1, &raw mut name) };
        if name == 0 || self.vertex.arrays.contains_key(&name) {
            return Err(Error::Refused("glGenVertexArrays failed"));
        }
        let array = self.vertex.new_array();
        self.vertex.arrays.insert(name, array);
        Ok(VertexArray::new(name, self.id))
    }

    /// `glBindVertexArray` of a page vertex array object, or of the
    /// context's own one for `None` (never 0).
    pub fn bind_vertex_array(&mut self, array: Option<&VertexArray>) -> Result<(), Error> {
        self.vertex.ready()?;
        let name = match array {
            Some(array) => array.name_in(self.id)?,
            None => self.vertex.own,
        };
        if !self.vertex.arrays.contains_key(&name) {
            return Err(Error::Refused("a vertex array object that does not exist"));
        }
        let gl = self.gl()?;
        // SAFETY: a name from glGenVertexArrays that was not deleted, so the
        // bind succeeds (OpenGL ES 3.0.6 §2.11); never 0.
        unsafe { (gl.bind_vertex_array)(name) };
        self.vertex.bound = name;
        Ok(())
    }

    /// `glDeleteVertexArrays` of a page vertex array object; if it was
    /// bound, the context's own one is bound instead (OpenGL ES 3.0.6 §2.11
    /// would revert to 0, which reads client memory).
    pub fn delete_vertex_array(&mut self, array: VertexArray) -> Result<(), Error> {
        let name = array.into_name_in(self.id)?;
        self.vertex.ready()?;
        #[cfg(target_os = "macos")]
        let released = self.vertex.array_references(name);
        if name == self.vertex.own || self.vertex.arrays.remove(&name).is_none() {
            return Err(Error::Refused("a vertex array object that does not exist"));
        }
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.delete_vertex_arrays)(1, &raw const name) };
        #[cfg(target_os = "macos")]
        self.bounds_released(&released);
        if self.vertex.bound == name {
            let own = self.vertex.own;
            // SAFETY: the context's own vertex array object, which exists.
            unsafe { (gl.bind_vertex_array)(own) };
            self.vertex.bound = own;
        }
        Ok(())
    }

    /// `glDrawArrays`; refused if an enabled attribute has no buffer (in
    /// the shadow or in the driver).
    pub fn draw_arrays(&self, mode: u32, first: i32, count: i32) -> Result<(), Error> {
        self.draw_arrays_instanced(mode, first, count, None)
    }

    /// `glDrawArraysInstanced` (`glDrawArrays` for `None`); refused if an
    /// enabled attribute has no buffer.
    pub fn draw_arrays_instanced(
        &self,
        mode: u32,
        first: i32,
        count: i32,
        instances: Option<i32>,
    ) -> Result<(), Error> {
        self.vertex.ready()?;
        self.vertex.check_attributes()?;
        let captured = self.feedback_draw(mode, count, instances)?;
        let gl = self.gl()?;
        self.check_driver_bindings(gl, false)?;
        #[cfg(target_os = "macos")]
        self.uniform_blocks_fit(gl)?;
        #[cfg(target_os = "macos")]
        let disabled = self.bounded_draw(gl, mac::Vertices::Arrays { first, count }, instances)?;
        match instances {
            // SAFETY: every enabled attribute reads from a buffer, inside its
            // bounds or as robust buffer access defines.
            None => unsafe { (gl.draw_arrays)(mode, first, count) },
            // SAFETY: as above, for every instance.
            Some(n) => unsafe { (gl.draw_arrays_instanced)(mode, first, count, n) },
        }
        #[cfg(target_os = "macos")]
        GlContext::end_bounded_draw(gl, disabled);
        if let Some(vertices) = captured {
            self.feedback_drawn(vertices);
        }
        Ok(())
    }

    /// Primitive restart with the maximum of the index type as the restart
    /// index (`PRIMITIVE_RESTART_FIXED_INDEX`, OpenGL ES 3.0.6 §2.9.1) on
    /// or off; a WebGL 1 context turns it off (ADR 0180 section 6).
    #[cfg(not(target_os = "macos"))]
    pub fn primitive_restart(&self, on: bool) -> Result<(), Error> {
        const GL_PRIMITIVE_RESTART_FIXED_INDEX: u32 = 0x8D69;
        if on {
            self.enable(GL_PRIMITIVE_RESTART_FIXED_INDEX)
        } else {
            self.disable(GL_PRIMITIVE_RESTART_FIXED_INDEX)
        }
    }

    /// `glDrawElements` with an offset into the element array buffer;
    /// refused without one or if an enabled attribute has no buffer.
    pub fn draw_elements(
        &self,
        mode: u32,
        count: i32,
        kind: u32,
        offset: u64,
    ) -> Result<(), Error> {
        self.draw_elements_instanced(mode, count, kind, offset, None)
    }

    /// `glDrawElementsInstanced` (`glDrawElements` for `None`), as
    /// [`GlContext::draw_elements`].
    pub fn draw_elements_instanced(
        &self,
        mode: u32,
        count: i32,
        kind: u32,
        offset: u64,
        instances: Option<i32>,
    ) -> Result<(), Error> {
        let offset = usize::try_from(offset).map_err(|_| Error::Refused("offset"))?;
        self.vertex.ready()?;
        self.vertex.bound(GL_ELEMENT_ARRAY_BUFFER)?;
        self.vertex.check_attributes()?;
        self.feedback_allows_elements()?;
        let gl = self.gl()?;
        self.check_driver_bindings(gl, true)?;
        #[cfg(target_os = "macos")]
        self.uniform_blocks_fit(gl)?;
        #[cfg(target_os = "macos")]
        let disabled = {
            let vertices = mac::Vertices::Elements {
                count,
                kind,
                offset,
            };
            self.bounded_draw(gl, vertices, instances)?
        };
        let indices = std::ptr::without_provenance(offset);
        match instances {
            // SAFETY: the indices come from the bound element array buffer
            // (the pointer is an offset into it); the attributes as in
            // `draw_arrays_instanced`.
            None => unsafe { (gl.draw_elements)(mode, count, kind, indices) },
            // SAFETY: as above, for every instance.
            Some(n) => unsafe { (gl.draw_elements_instanced)(mode, count, kind, indices, n) },
        }
        #[cfg(target_os = "macos")]
        GlContext::end_bounded_draw(gl, disabled);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::VertexShadow;
    use crate::consts::{
        GL_ARRAY_BUFFER, GL_COPY_READ_BUFFER, GL_ELEMENT_ARRAY_BUFFER, GL_FLOAT, GL_INT,
        GL_INT_2_10_10_10_REV, GL_PIXEL_PACK_BUFFER, GL_PIXEL_UNPACK_BUFFER,
        GL_TRANSFORM_FEEDBACK_BUFFER, GL_UNIFORM_BUFFER, GL_UNSIGNED_BYTE,
    };

    fn shadow() -> VertexShadow {
        let mut s = VertexShadow::new(1, 16);
        for name in 1..10 {
            s.created(name);
        }
        s
    }

    #[test]
    fn an_enabled_attribute_needs_a_buffer() {
        let mut s = shadow();
        assert!(s.check_attributes().is_ok());
        s.set_enabled(3, true).expect("index below 16");
        assert!(s.check_attributes().is_err());
        assert!(
            s.pointer(3, 3, GL_FLOAT, 0, false).is_err(),
            "no array buffer"
        );
        s.bind(GL_ARRAY_BUFFER, 7).expect("target");
        s.pointer(3, 3, GL_FLOAT, 36, false).expect("valid");
        assert!(s.check_attributes().is_ok());
        // Unbinding the array buffer keeps the attribute's buffer.
        s.bind(GL_ARRAY_BUFFER, 0).expect("target");
        assert!(s.check_attributes().is_ok());
        // Deleting it drops the buffer from the attribute.
        s.deleted(7);
        assert!(s.check_attributes().is_err());
        s.set_enabled(3, false).expect("index");
        assert!(s.check_attributes().is_ok());
    }

    #[test]
    fn pointer_arguments_that_the_driver_refuses_are_refused() {
        let mut s = shadow();
        s.bind(GL_ARRAY_BUFFER, 2).expect("target");
        assert!(s.pointer(16, 1, GL_FLOAT, 0, false).is_err(), "index");
        assert!(s.pointer(0, 0, GL_FLOAT, 0, false).is_err(), "size 0");
        assert!(s.pointer(0, 5, GL_FLOAT, 0, false).is_err(), "size 5");
        assert!(
            s.pointer(0, 3, GL_INT_2_10_10_10_REV, 0, false).is_err(),
            "packed size"
        );
        assert!(s.pointer(0, 4, 0x1234, 0, false).is_err(), "type");
        assert!(
            s.pointer(0, 4, GL_UNSIGNED_BYTE, -1, false).is_err(),
            "stride"
        );
        assert!(s.pointer(0, 4, GL_FLOAT, 0, true).is_err(), "integer float");
        assert!(
            s.pointer(0, 4, GL_INT_2_10_10_10_REV, 0, true).is_err(),
            "integer packed"
        );
        // A refused pointer leaves the attribute without a buffer.
        s.set_enabled(0, true).expect("index");
        assert!(s.check_attributes().is_err());
        s.pointer(0, 4, GL_INT, 0, true).expect("valid");
        assert!(s.check_attributes().is_ok());
    }

    #[test]
    fn element_array_and_targets() {
        let mut s = shadow();
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_err());
        s.bind(GL_ELEMENT_ARRAY_BUFFER, 4).expect("target");
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_ok());
        s.bind(GL_COPY_READ_BUFFER, 4).expect("target");
        s.deleted(4);
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_err());
        assert!(s.bound(GL_COPY_READ_BUFFER).is_err());
        // The pixel buffer targets are recorded (`pixel_buffers.rs`); a
        // deleted buffer leaves them.
        assert!(s.bound(GL_PIXEL_PACK_BUFFER).is_err());
        s.bind(GL_PIXEL_PACK_BUFFER, 5).expect("target");
        s.bind(GL_PIXEL_UNPACK_BUFFER, 5).expect("target");
        assert!(s.bound(GL_PIXEL_PACK_BUFFER).is_ok() && s.bound(GL_PIXEL_UNPACK_BUFFER).is_ok());
        assert_eq!((s.pixel_pack, s.pixel_unpack), (5, 5));
        s.deleted(5);
        assert_eq!((s.pixel_pack, s.pixel_unpack), (0, 0));
        // So is the generic binding point of transform feedback.
        assert!(s.bound(GL_TRANSFORM_FEEDBACK_BUFFER).is_err());
        s.bind(GL_TRANSFORM_FEEDBACK_BUFFER, 6).expect("target");
        assert!(s.bound(GL_TRANSFORM_FEEDBACK_BUFFER).is_ok());
        assert_eq!(s.target_serial(GL_TRANSFORM_FEEDBACK_BUFFER), s.serial(6));
        s.deleted(6);
        assert_eq!(s.feedback_buffer, 0);
        // And the generic binding of the uniform buffers.
        assert!(s.bound(GL_UNIFORM_BUFFER).is_err());
        s.bind(GL_UNIFORM_BUFFER, 7).expect("target");
        assert!(s.bound(GL_UNIFORM_BUFFER).is_ok());
        assert_eq!(s.target_serial(GL_UNIFORM_BUFFER), s.serial(7));
        s.deleted(7);
        assert_eq!(s.uniform.generic, 0);
        // A target outside the subset (DRAW_INDIRECT_BUFFER).
        assert!(s.bind(0x8F3F, 4).is_err());
        assert!(s.bound(0x8F3F).is_err());
        assert!(s.set_enabled(16, true).is_err());
        assert!(VertexShadow::default().ready().is_err());
        assert_eq!(VertexShadow::new(1, 1000).count, 64);
        assert_eq!(VertexShadow::new(1, -3).count, 0);
    }

    /// A vertex array object that is not bound keeps a deleted buffer (the
    /// driver keeps its storage); a name that the driver gives again is
    /// another buffer.
    #[test]
    fn vertex_arrays_keep_their_own_state() {
        let mut s = shadow();
        let page = 20;
        let array = s.new_array();
        s.arrays.insert(page, array);
        s.bound = page;
        s.bind(GL_ARRAY_BUFFER, 5).expect("target");
        s.bind(GL_ELEMENT_ARRAY_BUFFER, 6).expect("target");
        s.set_enabled(0, true).expect("index");
        s.pointer(0, 4, GL_FLOAT, 0, false).expect("valid");
        // The context's own array has none of it.
        s.bound = 1;
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_err());
        assert!(s.check_attributes().is_ok());
        // Deleted while the page's array is not bound: it keeps both.
        s.deleted(5);
        s.deleted(6);
        s.created(5);
        s.bound = page;
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_ok());
        assert!(s.check_attributes().is_ok());
        // Deleting the new buffer 5 does not touch the old one.
        s.deleted(5);
        assert!(s.check_attributes().is_ok());
    }
}
