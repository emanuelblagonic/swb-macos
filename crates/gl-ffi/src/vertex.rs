//! Buffers, vertex attributes and draws (ADR 0060 section 8): no call
//! reads client memory through an offset.
//!
//! OpenGL ES reads vertex and index data from client memory when no buffer
//! is bound, and then the "offset" of `glVertexAttribPointer` and
//! `glDrawElements` is an address. The context therefore keeps its own
//! vertex array object bound for its whole life (no method binds another)
//! and a shadow of what that object reads through: the `ARRAY_BUFFER`
//! binding, the element array buffer, and for each attribute whether it is
//! enabled and whether its pointer was set with a buffer bound. A draw with
//! an enabled attribute without a buffer, and an indexed draw without an
//! element array buffer, are refused. Reads past the end of a buffer rely
//! on robust buffer access (ADR 0060 section 7), which every context has.
//!
//! The shadow follows the driver only if every call that changes it
//! succeeds in the driver. So the layer checks the arguments of those calls
//! with the error rules of OpenGL ES 3.0.6 (§2.9.6 `VertexAttribPointer`,
//! §2.10.1 `BindBuffer`) before it calls, and refuses what the driver would
//! refuse. A buffer that is deleted is unbound from the bindings of the
//! current context (§2.10.1, Appendix D.1.2); the shadow then also drops it
//! from the attributes, which is either what the driver does or more
//! careful than it.

use crate::Error;
use crate::consts::{
    GL_ARRAY_BUFFER, GL_BYTE, GL_ELEMENT_ARRAY_BUFFER, GL_FIXED, GL_FLOAT, GL_HALF_FLOAT, GL_INT,
    GL_INT_2_10_10_10_REV, GL_MAX_VERTEX_ATTRIBS, GL_SHORT, GL_UNSIGNED_BYTE, GL_UNSIGNED_INT,
    GL_UNSIGNED_INT_2_10_10_10_REV, GL_UNSIGNED_SHORT,
};
use crate::context::GlContext;
use crate::data::Bytes;
use crate::handles::Buffer;
use crate::loader::GlFunctions;

/// At most this many attributes are tracked (OpenGL ES 3.0 requires 16).
const MAX_TRACKED_ATTRIBUTES: usize = 64;

/// What the private vertex array object reads through.
#[derive(Debug, Default)]
pub(crate) struct VertexShadow {
    /// The driver's name of the private vertex array object.
    vertex_array: u32,
    /// The `ARRAY_BUFFER` binding (context state).
    array_buffer: u32,
    /// The element array buffer (state of the vertex array object).
    element_buffer: u32,
    /// Per attribute: enabled, and the buffer that its pointer reads (0:
    /// none, the pointer would be an address).
    attributes: Vec<(bool, u32)>,
}

impl VertexShadow {
    /// Makes and binds the private vertex array object of the context that
    /// is current; the shadow of a new context.
    pub(crate) fn create(gl: &GlFunctions) -> VertexShadow {
        let mut vertex_array = 0;
        // SAFETY: room for one name.
        unsafe { (gl.gen_vertex_arrays)(1, &raw mut vertex_array) };
        // SAFETY: binds the context's own vertex array object; it stays
        // bound for the life of the context (no method binds another).
        unsafe { (gl.bind_vertex_array)(vertex_array) };
        let mut max = 0;
        // SAFETY: the query gives one integer.
        unsafe { (gl.get_integerv)(GL_MAX_VERTEX_ATTRIBS, &raw mut max) };
        VertexShadow::new(vertex_array, max)
    }

    fn new(vertex_array: u32, max_attributes: i32) -> VertexShadow {
        let count = usize::try_from(max_attributes)
            .unwrap_or(0)
            .min(MAX_TRACKED_ATTRIBUTES);
        VertexShadow {
            vertex_array,
            array_buffer: 0,
            element_buffer: 0,
            attributes: vec![(false, 0); count],
        }
    }

    /// True once the private vertex array object exists.
    fn ready(&self) -> Result<(), Error> {
        if self.vertex_array == 0 {
            return Err(Error::Refused("no vertex array object"));
        }
        Ok(())
    }

    /// Records a `glBindBuffer` of one of the two targets.
    fn bind(&mut self, target: u32, buffer: u32) -> Result<(), Error> {
        match target {
            GL_ARRAY_BUFFER => self.array_buffer = buffer,
            GL_ELEMENT_ARRAY_BUFFER => self.element_buffer = buffer,
            _ => return Err(Error::Refused("a buffer target outside the subset")),
        }
        Ok(())
    }

    /// The buffer bound to `target`; refused for other targets and for no
    /// buffer.
    fn bound(&self, target: u32) -> Result<u32, Error> {
        let buffer = match target {
            GL_ARRAY_BUFFER => self.array_buffer,
            GL_ELEMENT_ARRAY_BUFFER => self.element_buffer,
            _ => return Err(Error::Refused("a buffer target outside the subset")),
        };
        if buffer == 0 {
            return Err(Error::Refused("no buffer bound to the target"));
        }
        Ok(buffer)
    }

    /// Records the deletion of `buffer`.
    fn deleted(&mut self, buffer: u32) {
        if self.array_buffer == buffer {
            self.array_buffer = 0;
        }
        if self.element_buffer == buffer {
            self.element_buffer = 0;
        }
        for attribute in &mut self.attributes {
            if attribute.1 == buffer {
                attribute.1 = 0;
            }
        }
    }

    /// Records an enable or disable; refused for an index that the driver
    /// does not have.
    fn set_enabled(&mut self, index: u32, enabled: bool) -> Result<(), Error> {
        let attribute = self
            .attributes
            .get_mut(index as usize)
            .ok_or(Error::Refused("attribute index"))?;
        attribute.0 = enabled;
        Ok(())
    }

    /// Checks the arguments of `glVertexAttribPointer` by OpenGL ES 3.0.6
    /// §2.9.6 (so the driver takes the call) and records the buffer.
    fn pointer(&mut self, index: u32, size: i32, kind: u32, stride: i32) -> Result<(), Error> {
        let packed = matches!(kind, GL_INT_2_10_10_10_REV | GL_UNSIGNED_INT_2_10_10_10_REV);
        let known = packed
            || matches!(
                kind,
                GL_BYTE
                    | GL_UNSIGNED_BYTE
                    | GL_SHORT
                    | GL_UNSIGNED_SHORT
                    | GL_INT
                    | GL_UNSIGNED_INT
                    | GL_FIXED
                    | GL_FLOAT
                    | GL_HALF_FLOAT
            );
        if !known || !(1..=4).contains(&size) || (packed && size != 4) || stride < 0 {
            return Err(Error::Refused("vertex attribute pointer arguments"));
        }
        if self.array_buffer == 0 {
            return Err(Error::Refused("no array buffer bound"));
        }
        let buffer = self.array_buffer;
        let attribute = self
            .attributes
            .get_mut(index as usize)
            .ok_or(Error::Refused("attribute index"))?;
        attribute.1 = buffer;
        Ok(())
    }

    /// Refused if an enabled attribute has no buffer.
    fn check_attributes(&self) -> Result<(), Error> {
        if self
            .attributes
            .iter()
            .any(|&(enabled, buffer)| enabled && buffer == 0)
        {
            return Err(Error::Refused("an enabled attribute without a buffer"));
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

impl GlContext {
    /// `glGenBuffers` of one name.
    pub fn create_buffer(&self) -> Result<Buffer, Error> {
        let gl = self.gl()?;
        let mut name = 0;
        // SAFETY: room for one name.
        unsafe { (gl.gen_buffers)(1, &raw mut name) };
        if name == 0 {
            return Err(Error::Refused("glGenBuffers failed"));
        }
        Ok(Buffer::new(name, self.id))
    }

    /// `glDeleteBuffers` of one buffer; the bindings and attributes that
    /// used it have no buffer then.
    pub fn delete_buffer(&mut self, buffer: Buffer) -> Result<(), Error> {
        let name = buffer.into_name_in(self.id)?;
        let gl = self.gl()?;
        // SAFETY: one name.
        unsafe { (gl.delete_buffers)(1, &raw const name) };
        self.vertex.deleted(name);
        Ok(())
    }

    /// `glBindBuffer` of `ARRAY_BUFFER` or `ELEMENT_ARRAY_BUFFER` (other
    /// targets are refused: the pixel buffer targets would change the
    /// meaning of the pointers of pixel transfers).
    pub fn bind_buffer(&mut self, target: u32, buffer: Option<&Buffer>) -> Result<(), Error> {
        let name = buffer.map_or(Ok(0), |b| b.name_in(self.id))?;
        if !matches!(target, GL_ARRAY_BUFFER | GL_ELEMENT_ARRAY_BUFFER) {
            return Err(Error::Refused("a buffer target outside the subset"));
        }
        self.vertex.ready()?;
        let gl = self.gl()?;
        // SAFETY: a target of the subset and a name from glGenBuffers that
        // was not deleted (or 0); OpenGL ES 3.0.6 §2.10.1: the bind then
        // succeeds.
        unsafe { (gl.bind_buffer)(target, name) };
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
        let gl = self.gl()?;
        // SAFETY: the driver reads `size` bytes from `pointer`, which has
        // that many (the slice or the checked shared range), or none
        // (null).
        unsafe { (gl.buffer_data)(target, size, pointer, usage) };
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
        // SAFETY: the driver reads `size` bytes from the pointer, which has
        // that many (the slice or the checked shared range).
        unsafe { (gl.buffer_sub_data)(target, offset, size, data.pointer()) };
        Ok(())
    }

    /// `glEnableVertexAttribArray`.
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
        self.vertex.pointer(index, size, kind, stride)?;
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

    /// `glDrawArrays`; refused if an enabled attribute has no buffer.
    pub fn draw_arrays(&self, mode: u32, first: i32, count: i32) -> Result<(), Error> {
        self.vertex.ready()?;
        self.vertex.check_attributes()?;
        let gl = self.gl()?;
        // SAFETY: every enabled attribute reads from a buffer, inside its
        // bounds or as robust buffer access defines.
        unsafe { (gl.draw_arrays)(mode, first, count) };
        Ok(())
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
        let offset = usize::try_from(offset).map_err(|_| Error::Refused("offset"))?;
        self.vertex.ready()?;
        self.vertex.bound(GL_ELEMENT_ARRAY_BUFFER)?;
        self.vertex.check_attributes()?;
        let gl = self.gl()?;
        // SAFETY: the indices come from the bound element array buffer (the
        // pointer is an offset into it); the attributes as in
        // `draw_arrays`.
        unsafe { (gl.draw_elements)(mode, count, kind, std::ptr::without_provenance(offset)) };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::VertexShadow;
    use crate::consts::{
        GL_ARRAY_BUFFER, GL_ELEMENT_ARRAY_BUFFER, GL_FLOAT, GL_INT_2_10_10_10_REV, GL_UNSIGNED_BYTE,
    };

    fn shadow() -> VertexShadow {
        VertexShadow::new(1, 16)
    }

    #[test]
    fn an_enabled_attribute_needs_a_buffer() {
        let mut s = shadow();
        assert!(s.check_attributes().is_ok());
        s.set_enabled(3, true).expect("index below 16");
        assert!(s.check_attributes().is_err());
        assert!(s.pointer(3, 3, GL_FLOAT, 0).is_err(), "no array buffer");
        s.bind(GL_ARRAY_BUFFER, 7).expect("target");
        s.pointer(3, 3, GL_FLOAT, 36).expect("valid");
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
        assert!(s.pointer(16, 1, GL_FLOAT, 0).is_err(), "index");
        assert!(s.pointer(0, 0, GL_FLOAT, 0).is_err(), "size 0");
        assert!(s.pointer(0, 5, GL_FLOAT, 0).is_err(), "size 5");
        assert!(
            s.pointer(0, 3, GL_INT_2_10_10_10_REV, 0).is_err(),
            "packed size"
        );
        assert!(s.pointer(0, 4, 0x1234, 0).is_err(), "type");
        assert!(s.pointer(0, 4, GL_UNSIGNED_BYTE, -1).is_err(), "stride");
        // A refused pointer leaves the attribute without a buffer.
        s.set_enabled(0, true).expect("index");
        assert!(s.check_attributes().is_err());
        s.pointer(0, 4, GL_INT_2_10_10_10_REV, 0).expect("valid");
        assert!(s.check_attributes().is_ok());
    }

    #[test]
    fn element_array_and_targets() {
        let mut s = shadow();
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_err());
        s.bind(GL_ELEMENT_ARRAY_BUFFER, 4).expect("target");
        assert_eq!(s.bound(GL_ELEMENT_ARRAY_BUFFER).ok(), Some(4));
        s.deleted(4);
        assert!(s.bound(GL_ELEMENT_ARRAY_BUFFER).is_err());
        // PIXEL_PACK_BUFFER is never bound.
        assert!(s.bind(0x88EB, 4).is_err());
        assert!(s.bound(0x88EB).is_err());
        assert!(s.set_enabled(16, true).is_err());
        assert!(VertexShadow::default().ready().is_err());
        assert_eq!(VertexShadow::new(1, 1000).attributes.len(), 64);
        assert_eq!(VertexShadow::new(1, -3).attributes.len(), 0);
    }
}
