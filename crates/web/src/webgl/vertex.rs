//! Vertex attributes and vertex array objects (OpenGL ES 3.0.6 §2.8, §2.9
//! and §2.11; WebGL 1 §6.3, §6.6 and §6.9; WebGL 2 §5.14.10 and §5.14.11),
//! M23 steps 5a3a and 5b1: the pointers (`vertexAttribPointer`,
//! `vertexAttribIPointer`), the divisors, the enables, the current values
//! (`vertexAttrib*`, `vertexAttribI4*`), the queries, and the vertex array
//! objects with a shadow each (their element array buffer and attributes).
//!
//! The shadow follows OpenGL ES 3.0.6 and Chromium (probe cases
//! `buffer-calls`, `vertex-attrib-calls`, `attrib-types` and
//! `vertex-array-calls` of `tools/probes/webgl-design.json`): the current
//! values and `ARRAY_BUFFER` belong to the context, the rest to the bound
//! vertex array; a deleted buffer leaves the context's bindings and the
//! bound vertex array, and stays in a vertex array that is not bound (its
//! state lives on until no vertex array uses it, `context.rs`).

use std::collections::HashMap;
use std::rc::Rc;

use swb_glsl::Program;
use swb_gpu_ipc::{AttribType, Command, ErrorCode, Vec4Value};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::uniforms::ValueClass;

const VERTEX_ATTRIB_ARRAY_ENABLED: u32 = 0x8622;
const VERTEX_ATTRIB_ARRAY_SIZE: u32 = 0x8623;
const VERTEX_ATTRIB_ARRAY_STRIDE: u32 = 0x8624;
const VERTEX_ATTRIB_ARRAY_TYPE: u32 = 0x8625;
const CURRENT_VERTEX_ATTRIB: u32 = 0x8626;
const VERTEX_ATTRIB_ARRAY_POINTER: u32 = 0x8645;
const VERTEX_ATTRIB_ARRAY_NORMALIZED: u32 = 0x886A;
const VERTEX_ATTRIB_ARRAY_BUFFER_BINDING: u32 = 0x889F;
const VERTEX_ATTRIB_ARRAY_INTEGER: u32 = 0x88FD;
const VERTEX_ATTRIB_ARRAY_DIVISOR: u32 = 0x88FE;
const FLOAT: u32 = 0x1406;

/// The most vertex arrays of a context (ADR 0060 section 6).
pub(crate) const MAX_VERTEX_ARRAYS: usize = 65_536;

/// The shadow of a vertex attribute of a vertex array.
#[derive(Clone, Copy, Debug)]
pub(super) struct Attrib {
    pub(super) enabled: bool,
    size: u8,
    kind: u32,
    normalized: bool,
    /// Set by `vertexAttribIPointer`.
    integer: bool,
    stride: u32,
    offset: u64,
    pub(super) divisor: u32,
    pub(super) buffer: Option<u32>,
}

impl Default for Attrib {
    fn default() -> Attrib {
        Attrib {
            enabled: false,
            size: 4,
            kind: FLOAT,
            normalized: false,
            integer: false,
            stride: 0,
            offset: 0,
            divisor: 0,
            buffer: None,
        }
    }
}

impl Attrib {
    /// The end, in bytes of the buffer, of the element `index` of the
    /// array (OpenGL ES 3.0.6 §2.9, Table 2.9); `None` on overflow.
    pub(super) fn end_of(&self, index: u64) -> Option<u64> {
        let element = match AttribType::from_gl(self.kind) {
            Some(AttribType::Int2101010Rev | AttribType::UnsignedInt2101010Rev) => 4,
            kind => u64::from(self.size) * kind.map_or(4, type_size),
        };
        let stride = match self.stride {
            0 => element,
            stride => u64::from(stride),
        };
        index
            .checked_mul(stride)?
            .checked_add(self.offset)?
            .checked_add(element)
    }

    /// The class of the values that the attribute's array gives.
    fn class(&self) -> ValueClass {
        match (self.integer, AttribType::from_gl(self.kind)) {
            (false, _) => ValueClass::Float,
            (
                true,
                Some(
                    AttribType::UnsignedByte | AttribType::UnsignedShort | AttribType::UnsignedInt,
                ),
            ) => ValueClass::Uint,
            (true, _) => ValueClass::Int,
        }
    }
}

/// A vertex array: the default one or a page's.
#[derive(Clone, Debug)]
pub(super) struct VertexArrayState {
    pub(super) element_buffer: Option<u32>,
    pub(super) attribs: Vec<Attrib>,
    /// Bound once (`isVertexArray`).
    bound_once: bool,
}

impl VertexArrayState {
    fn new(count: usize) -> VertexArrayState {
        VertexArrayState {
            element_buffer: None,
            attribs: vec![Attrib::default(); count],
            bound_once: false,
        }
    }

    /// The buffers that the array uses, once per use.
    pub(super) fn buffers(&self) -> impl Iterator<Item = u32> + '_ {
        self.element_buffer
            .into_iter()
            .chain(self.attribs.iter().filter_map(|a| a.buffer))
    }
}

/// The vertex arrays of a context and its current attribute values.
#[derive(Debug)]
pub(super) struct VertexArrays {
    default: VertexArrayState,
    pub(super) arrays: HashMap<u32, VertexArrayState>,
    /// The bound vertex array (`None`: the default one).
    pub(super) bound: Option<u32>,
    /// The current value of each generic attribute (context state).
    values: Vec<Vec4Value>,
}

impl VertexArrays {
    pub(super) fn new(count: usize) -> VertexArrays {
        VertexArrays {
            default: VertexArrayState::new(count),
            arrays: HashMap::new(),
            bound: None,
            values: vec![Vec4Value::Float([0.0, 0.0, 0.0, 1.0]); count],
        }
    }

    /// The number of attributes.
    pub(super) fn count(&self) -> usize {
        self.values.len()
    }

    /// The bound vertex array.
    pub(super) fn current(&self) -> &VertexArrayState {
        self.bound
            .and_then(|id| self.arrays.get(&id))
            .unwrap_or(&self.default)
    }

    pub(super) fn current_mut(&mut self) -> &mut VertexArrayState {
        match self.bound.and_then(|id| self.arrays.get_mut(&id)) {
            Some(array) => array,
            None => &mut self.default,
        }
    }
}

/// The values of a `vertexAttrib*` call: the list (at least `needed` of
/// them for the `v` forms) of its type.
#[derive(Clone, Debug)]
pub(crate) enum AttribInput {
    /// `vertexAttrib{n}f[v]`: the values and `n`.
    Float(Vec<f32>, usize),
    /// `vertexAttribI4i[v]`.
    Int(Vec<i32>),
    /// `vertexAttribI4ui[v]`.
    Uint(Vec<u32>),
}

/// The number of attribute locations of an input of the type `ty`.
pub(super) fn locations(ty: u32) -> u32 {
    input_class(ty).1
}

/// The class of the values of a shader input type and the locations that
/// it takes (a matrix one per column).
fn input_class(ty: u32) -> (ValueClass, u32) {
    match ty {
        0x1404 | 0x8B53..=0x8B55 => (ValueClass::Int, 1),
        0x1405 | 0x8DC6..=0x8DC8 => (ValueClass::Uint, 1),
        0x8B5A | 0x8B65 | 0x8B66 => (ValueClass::Float, 2),
        0x8B5B | 0x8B67 | 0x8B68 => (ValueClass::Float, 3),
        0x8B5C | 0x8B69 | 0x8B6A => (ValueClass::Float, 4),
        _ => (ValueClass::Float, 1),
    }
}

fn value_class(value: &Vec4Value) -> ValueClass {
    match value {
        Vec4Value::Float(_) => ValueClass::Float,
        Vec4Value::Int(_) => ValueClass::Int,
        Vec4Value::Uint(_) => ValueClass::Uint,
    }
}

impl Context {
    fn attrib_index(&mut self, index: u32) -> Option<usize> {
        let index = usize::try_from(index)
            .ok()
            .filter(|&i| i < self.shadow.vertex.count());
        if index.is_none() {
            self.error(ErrorCode::InvalidValue);
        }
        index
    }

    /// `enableVertexAttribArray` and `disableVertexAttribArray`.
    pub(crate) fn set_attrib_array(&mut self, index: u32, on: bool) {
        if !self.live() {
            return;
        }
        let Some(i) = self.attrib_index(index) else {
            return;
        };
        if let Some(attrib) = self.shadow.vertex.current_mut().attribs.get_mut(i) {
            attrib.enabled = on;
        }
        self.record(&if on {
            Command::EnableVertexAttribArray { index }
        } else {
            Command::DisableVertexAttribArray { index }
        });
    }

    /// `vertexAttribPointer` and (`integer`) `vertexAttribIPointer` (WebGL
    /// 2 §5.14.10, WebGL 1 §6.3, §6.6, §6.9, OpenGL ES 3.0.6 §2.9.6), the
    /// checks in Chromium's order: the index, the type (`vertexAttribIPointer`
    /// takes the integer types only), the size, the stride (at most 255)
    /// and the offset, a packed type with a size other than 4, the
    /// alignment of the offset and the stride to the type's size, a
    /// non-zero offset without an `ARRAY_BUFFER`, an offset over 2^31-1.
    ///
    /// Without an `ARRAY_BUFFER` (offset 0) the attribute gets no buffer:
    /// the shadow changes and nothing is recorded (the GPU process's safe
    /// layer takes no pointer without a buffer); a draw with the attribute
    /// enabled is `INVALID_OPERATION`.
    #[allow(
        clippy::too_many_arguments,
        reason = "the arguments of vertexAttribPointer"
    )]
    pub(crate) fn vertex_attrib_pointer(
        &mut self,
        index: u32,
        size: i32,
        kind: u32,
        normalized: bool,
        stride: i32,
        offset: i64,
        integer: bool,
    ) {
        if !self.live() {
            return;
        }
        let Some(i) = self.attrib_index(index) else {
            return;
        };
        let Some(attrib_type) = AttribType::from_gl(kind).filter(|t| !integer || t.is_integer())
        else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let (Ok(size), Ok(stride), Ok(offset)) = (
            u8::try_from(size),
            u32::try_from(stride),
            u64::try_from(offset),
        ) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        if !(1..=4).contains(&size) || stride > swb_gpu_ipc::MAX_STRIDE {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let packed = matches!(
            attrib_type,
            AttribType::Int2101010Rev | AttribType::UnsignedInt2101010Rev
        );
        if packed && size != 4 {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let unit = type_size(attrib_type);
        if offset % unit != 0 || u64::from(stride) % unit != 0 {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let buffer = self.shadow.array_buffer;
        if (buffer.is_none() && offset != 0) || offset > i32::MAX as u64 {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let Some(attrib) = self.shadow.vertex.current_mut().attribs.get_mut(i) else {
            return;
        };
        let old = attrib.buffer;
        *attrib = Attrib {
            size,
            kind,
            normalized: normalized && !integer,
            integer,
            stride,
            offset,
            buffer,
            ..*attrib
        };
        self.buffer_uses_changed(old, buffer);
        // Without an `ARRAY_BUFFER` nothing is recorded (the GPU process
        // never sees the pointer): safe, since a draw with this attribute
        // enabled is `INVALID_OPERATION` (WebGL 2 §5.14.9), so no draw reads it.
        let Some(_) = buffer else { return };
        let offset = u32::try_from(offset).unwrap_or(0);
        self.record(&if integer {
            Command::VertexAttribIPointer {
                index,
                size,
                kind: attrib_type,
                stride,
                offset,
            }
        } else {
            Command::VertexAttribPointer {
                index,
                size,
                kind: attrib_type,
                normalized,
                stride,
                offset,
            }
        });
    }

    /// `vertexAttribDivisor`: the index only (`INVALID_VALUE`).
    pub(crate) fn vertex_attrib_divisor(&mut self, index: u32, divisor: u32) {
        if !self.live() {
            return;
        }
        let Some(i) = self.attrib_index(index) else {
            return;
        };
        if let Some(attrib) = self.shadow.vertex.current_mut().attribs.get_mut(i) {
            attrib.divisor = divisor;
        }
        self.record(&Command::VertexAttribDivisor { index, divisor });
    }

    /// `vertexAttrib{1,2,3,4}f[v]`, `vertexAttribI4i[v]` and
    /// `vertexAttribI4ui[v]`: the index, then a list shorter than the form
    /// needs (`INVALID_VALUE`); the missing components of the `f` forms are
    /// (0, 0, 1).
    pub(crate) fn vertex_attrib_value(&mut self, index: u32, input: AttribInput) {
        if !self.live() {
            return;
        }
        let Some(i) = self.attrib_index(index) else {
            return;
        };
        let value = match input {
            AttribInput::Float(values, n) => values.get(..n).map(|part| {
                let mut v = [0.0, 0.0, 0.0, 1.0];
                v[..n].copy_from_slice(part);
                Vec4Value::Float(v)
            }),
            AttribInput::Int(values) => values
                .get(..4)
                .and_then(|v| <[i32; 4]>::try_from(v).ok())
                .map(Vec4Value::Int),
            AttribInput::Uint(values) => values
                .get(..4)
                .and_then(|v| <[u32; 4]>::try_from(v).ok())
                .map(Vec4Value::Uint),
        };
        let Some(value) = value else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        if let Some(slot) = self.shadow.vertex.values.get_mut(i) {
            *slot = value;
        }
        self.record(&Command::VertexAttrib { index, value });
    }

    /// `getVertexAttrib`: `null` with `INVALID_VALUE` for a bad index,
    /// with `INVALID_ENUM` for another name (also
    /// `VERTEX_ATTRIB_ARRAY_POINTER`). `CURRENT_VERTEX_ATTRIB` gives a new
    /// typed array of the value's type.
    pub(crate) fn vertex_attrib(&mut self, index: u32, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(i) = self.attrib_index(index) else {
            return Param::Null;
        };
        let Some(&a) = self.shadow.vertex.current().attribs.get(i) else {
            return Param::Null;
        };
        match pname {
            VERTEX_ATTRIB_ARRAY_ENABLED => Param::Bool(a.enabled),
            VERTEX_ATTRIB_ARRAY_SIZE => Param::Int(i64::from(a.size)),
            VERTEX_ATTRIB_ARRAY_STRIDE => Param::Int(i64::from(a.stride)),
            VERTEX_ATTRIB_ARRAY_TYPE => Param::Int(i64::from(a.kind)),
            VERTEX_ATTRIB_ARRAY_NORMALIZED => Param::Bool(a.normalized),
            VERTEX_ATTRIB_ARRAY_INTEGER => Param::Bool(a.integer),
            // A `GLint`: Chromium gives 2^31-1 for a larger divisor
            // (measured).
            VERTEX_ATTRIB_ARRAY_DIVISOR => Param::Int(i64::from(a.divisor.min(i32::MAX as u32))),
            VERTEX_ATTRIB_ARRAY_BUFFER_BINDING => a
                .buffer
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Buffer, id)),
            CURRENT_VERTEX_ATTRIB => match self.shadow.vertex.values.get(i) {
                Some(Vec4Value::Int(v)) => Param::Int32Array(v.to_vec()),
                Some(Vec4Value::Uint(v)) => Param::Uint32Array(v.to_vec()),
                Some(Vec4Value::Float(v)) => Param::Float32Array(v.to_vec()),
                None => Param::Null,
            },
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// `getVertexAttribOffset`: 0 with the error of a bad index or name.
    pub(crate) fn vertex_attrib_offset(&mut self, index: u32, pname: u32) -> i64 {
        if !self.live() {
            return 0;
        }
        let Some(i) = self.attrib_index(index) else {
            return 0;
        };
        if pname != VERTEX_ATTRIB_ARRAY_POINTER {
            self.error(ErrorCode::InvalidEnum);
            return 0;
        }
        self.shadow
            .vertex
            .current()
            .attribs
            .get(i)
            .map_or(0, |a| i64::try_from(a.offset).unwrap_or(0))
    }

    /// WebGL 2 §5 "`VertexAttrib` function must match shader attribute
    /// type": each location of each active input of the program takes the
    /// class of its values from the enabled array (`vertexAttribIPointer` of
    /// an unsigned type: unsigned; of a signed type: signed; else float) or
    /// from the current value. Inputs that the program does not use are not
    /// checked (Chromium, measured: probe case `attrib-types`).
    pub(super) fn attribute_types_match(&self, link: &Rc<Program>) -> bool {
        let vertex = &self.shadow.vertex;
        let array = vertex.current();
        link.attributes.iter().all(|input| {
            let Some(first) = input.location else {
                return true;
            };
            let (class, locations) = input_class(input.ty);
            (first..first + locations).all(|location| {
                let i = location as usize;
                let given = match array.attribs.get(i) {
                    Some(a) if a.enabled => a.class(),
                    _ => vertex.values.get(i).map_or(ValueClass::Float, value_class),
                };
                given == class
            })
        })
    }

    // ----- Vertex array objects -----

    /// `createVertexArray`: the id, or `None` for an invalidated object (a
    /// lost context, the cap).
    pub(crate) fn create_vertex_array(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.vertex.arrays.len();
        let id = self.new_id(ObjectKind::VertexArray, live, MAX_VERTEX_ARRAYS)?;
        let count = self.shadow.vertex.count();
        self.shadow
            .vertex
            .arrays
            .insert(id, VertexArrayState::new(count));
        self.record(&Command::CreateVertexArray { vertex_array: id });
        Some(id)
    }

    /// The id of a vertex array argument of this context, or
    /// `INVALID_OPERATION` (another context's, an invalidated or a deleted
    /// one).
    fn own_vertex_array(&mut self, array: ObjectRef) -> Option<u32> {
        let id = self.own(array)?;
        if !self.shadow.vertex.arrays.contains_key(&id) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(id)
    }

    /// `bindVertexArray` (`null`: the default one).
    pub(crate) fn bind_vertex_array(&mut self, array: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let id = match array {
            None => None,
            Some(object) => {
                let Some(id) = self.own_vertex_array(object) else {
                    return;
                };
                Some(id)
            }
        };
        if let Some(state) = id.and_then(|id| self.shadow.vertex.arrays.get_mut(&id)) {
            state.bound_once = true;
        }
        self.shadow.vertex.bound = id;
        self.record(&Command::BindVertexArray { vertex_array: id });
    }

    /// `deleteVertexArray`: another context's is `INVALID_OPERATION`, a
    /// deleted one and `null` nothing; the bound one leaves the default
    /// bound (OpenGL ES 3.0.6 §2.11). Its buffers lose a use.
    pub(crate) fn delete_vertex_array(&mut self, array: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(array) = array else { return };
        let Some(id) = self.own(array) else { return };
        let Some(state) = self.shadow.vertex.arrays.remove(&id) else {
            return;
        };
        if self.shadow.vertex.bound == Some(id) {
            self.shadow.vertex.bound = None;
        }
        for buffer in state.buffers() {
            self.buffer_uses_changed(Some(buffer), None);
        }
        self.record(&Command::DeleteVertexArray { vertex_array: id });
    }

    /// `isVertexArray`: a vertex array of this context that exists and was
    /// bound once; no error for another context's.
    pub(crate) fn is_vertex_array(&mut self, array: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        let Some(array) = array else { return false };
        if array.context != self.shared.key {
            return false;
        }
        self.shadow
            .vertex
            .arrays
            .get(&array.id)
            .is_some_and(|a| a.bound_once)
    }

    /// `VERTEX_ARRAY_BINDING`.
    pub(super) fn vertex_array_binding(&self) -> Param {
        self.shadow
            .vertex
            .bound
            .map_or(Param::Null, |id| Param::Object(ObjectKind::VertexArray, id))
    }
}

/// The bytes of one component of a vertex attribute type.
fn type_size(kind: AttribType) -> u64 {
    match kind {
        AttribType::Byte | AttribType::UnsignedByte => 1,
        AttribType::Short | AttribType::UnsignedShort | AttribType::HalfFloat => 2,
        AttribType::Int
        | AttribType::UnsignedInt
        | AttribType::Float
        | AttribType::Int2101010Rev
        | AttribType::UnsignedInt2101010Rev => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{context, error};
    use super::AttribInput;
    use crate::webgl::context::{ObjectRef, Param};

    const INVALID_ENUM: u32 = 0x0500;
    const INVALID_VALUE: u32 = 0x0501;
    const INVALID_OPERATION: u32 = 0x0502;
    const INT: u32 = 0x1404;
    const SHORT: u32 = 0x1402;
    const FLOAT: u32 = 0x1406;
    const ARRAY_BUFFER: u32 = 0x8892;
    const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;

    #[test]
    fn current_values_and_their_types() {
        let (mut gl, _) = context();
        gl.vertex_attrib_value(0, AttribInput::Float(vec![5.0], 1));
        assert_eq!(
            gl.vertex_attrib(0, 0x8626),
            Param::Float32Array(vec![5.0, 0.0, 0.0, 1.0])
        );
        gl.vertex_attrib_value(4, AttribInput::Float(vec![1.0, 2.0], 3));
        assert_eq!(error(&mut gl), INVALID_VALUE);
        gl.vertex_attrib_value(16, AttribInput::Float(vec![1.0], 1));
        assert_eq!(error(&mut gl), INVALID_VALUE);
        gl.vertex_attrib_value(7, AttribInput::Int(vec![-1, 2, -3, 4, 9]));
        assert_eq!(
            gl.vertex_attrib(7, 0x8626),
            Param::Int32Array(vec![-1, 2, -3, 4])
        );
        gl.vertex_attrib_value(9, AttribInput::Uint(vec![1, 2, 3]));
        assert_eq!(error(&mut gl), INVALID_VALUE);
        gl.vertex_attrib_value(9, AttribInput::Uint(vec![1, 2, 3, u32::MAX]));
        assert_eq!(
            gl.vertex_attrib(9, 0x8626),
            Param::Uint32Array(vec![1, 2, 3, u32::MAX])
        );
        assert_eq!(error(&mut gl), 0);
    }

    /// `vertexAttribIPointer` (probe case `vertex-attrib-calls`).
    #[test]
    fn integer_pointers() {
        let (mut gl, recorder) = context();
        let b = gl.create_buffer().unwrap();
        let key = gl.key();
        gl.bind_buffer(
            ARRAY_BUFFER,
            Some(ObjectRef {
                context: key,
                id: b,
            }),
        );
        gl.buffer_data(
            ARRAY_BUFFER,
            crate::webgl::context::BufferInput::Size(64),
            0x88E4,
        );
        let cases = [
            ((1, 3, INT, 12, 4), 0),
            ((1, 3, FLOAT, 0, 0), INVALID_ENUM),
            ((1, 4, 0x8D9F, 0, 0), INVALID_ENUM),
            ((1, 0, INT, 0, 0), INVALID_VALUE),
            ((1, 5, FLOAT, 0, 0), INVALID_ENUM),
            ((1, 1, SHORT, 256, 0), INVALID_VALUE),
            ((1, 1, SHORT, 3, 0), INVALID_OPERATION),
            ((1, 1, SHORT, 0, -2), INVALID_VALUE),
            ((1, 1, SHORT, 0, 1), INVALID_OPERATION),
            ((16, 1, INT, 0, 0), INVALID_VALUE),
        ];
        for (i, ((index, size, kind, stride, offset), code)) in cases.into_iter().enumerate() {
            gl.vertex_attrib_pointer(index, size, kind, false, stride, offset, true);
            assert_eq!(error(&mut gl), code, "case {i}");
        }
        assert_eq!(gl.vertex_attrib(1, 0x88FD), Param::Bool(true));
        gl.vertex_attrib_divisor(1, u32::MAX);
        assert_eq!(gl.vertex_attrib(1, 0x88FE), Param::Int(i64::from(i32::MAX)));
        gl.vertex_attrib_divisor(16, 1);
        assert_eq!(error(&mut gl), INVALID_VALUE);
        let records = recorder.borrow().commands_of(1);
        assert!(
            records
                .iter()
                .any(|c| c.starts_with("VertexAttribIPointer")),
            "{records:?}"
        );
    }

    /// Each vertex array has its own element array buffer and attributes;
    /// `ARRAY_BUFFER` and the current values are the context's (probe case
    /// `vertex-array-calls`).
    #[test]
    fn vertex_arrays_keep_their_state() {
        let (mut gl, _) = context();
        let key = gl.key();
        let object = |id| Some(ObjectRef { context: key, id });
        let va = gl.create_vertex_array().unwrap();
        assert!(!gl.is_vertex_array(object(va)), "not bound yet");
        gl.bind_vertex_array(object(va));
        assert!(gl.is_vertex_array(object(va)));
        let b = gl.create_buffer().unwrap();
        let e = gl.create_buffer().unwrap();
        gl.bind_buffer(ARRAY_BUFFER, object(b));
        gl.bind_buffer(ELEMENT_ARRAY_BUFFER, object(e));
        gl.set_attrib_array(2, true);
        gl.vertex_attrib_value(3, AttribInput::Float(vec![7.0], 1));
        gl.bind_vertex_array(None);
        assert_eq!(gl.vertex_attrib(2, 0x8622), Param::Bool(false));
        assert_eq!(gl.parameter(0x8895), Param::Null, "no element buffer");
        assert_eq!(
            gl.vertex_attrib(3, 0x8626),
            Param::Float32Array(vec![7.0, 0.0, 0.0, 1.0])
        );
        gl.bind_vertex_array(object(va));
        assert_eq!(gl.vertex_attrib(2, 0x8622), Param::Bool(true));
        // Deleting the bound array binds the default one.
        gl.delete_vertex_array(object(va));
        assert_eq!(gl.parameter(0x85B5), Param::Null);
        assert!(!gl.is_vertex_array(object(va)));
        gl.bind_vertex_array(object(va));
        assert_eq!(error(&mut gl), INVALID_OPERATION);
        // Another context's array.
        let foreign = Some(ObjectRef {
            context: key + 1,
            id: 1,
        });
        assert!(!gl.is_vertex_array(foreign));
        assert_eq!(error(&mut gl), 0);
        gl.bind_vertex_array(foreign);
        assert_eq!(error(&mut gl), INVALID_OPERATION);
    }
}
