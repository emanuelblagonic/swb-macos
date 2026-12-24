//! Uniform buffers and the uniform blocks of programs (ADR 0180): the
//! indexed bindings of `UNIFORM_BUFFER` (`bindBufferBase`,
//! `bindBufferRange`, `getIndexedParameter`), the queries of the uniform
//! blocks of a linked program, `uniformBlockBinding`, and the rule of the
//! draws.
//!
//! The answers come from the checker's link (`swb_glsl::Program::blocks`),
//! never from the driver. The rules are those of WebGL 2 §3.7.16 and
//! §5.26 ("Uniform Buffer Object Bindings": a draw needs, for each active
//! uniform block of the program, a buffer at the block's binding point
//! with at least the block's bytes, else `INVALID_OPERATION`) and OpenGL ES
//! 3.0.6 §2.10.1.1 and §2.12.6; where they leave a choice, Chrome 159's
//! answers (probe cases `uniform-buffer-calls`,
//! `uniform-block-program-calls` and `uniform-block-draws` of
//! `tools/probes/webgl-shaders.json`).
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#3.7.16>,
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.26>

use std::rc::Rc;

use swb_glsl::Program;
use swb_gpu_ipc::{Command, ErrorCode};

use super::context::{BufferKind, Context, ObjectKind, ObjectRef, Param};
use super::programs::valid_name;

const UNIFORM_BUFFER: u32 = 0x8A11;
const UNIFORM_BUFFER_BINDING: u32 = 0x8A28;
const UNIFORM_BUFFER_START: u32 = 0x8A29;
const UNIFORM_BUFFER_SIZE: u32 = 0x8A2A;
const MAX_UNIFORM_BUFFER_BINDINGS: u32 = 0x8A2F;
const UNIFORM_BUFFER_OFFSET_ALIGNMENT: u32 = 0x8A34;
const UNIFORM_BLOCK_BINDING: u32 = 0x8A3F;
const UNIFORM_BLOCK_DATA_SIZE: u32 = 0x8A40;
const UNIFORM_BLOCK_ACTIVE_UNIFORMS: u32 = 0x8A42;
const UNIFORM_BLOCK_ACTIVE_UNIFORM_INDICES: u32 = 0x8A43;
const UNIFORM_BLOCK_REFERENCED_BY_VERTEX_SHADER: u32 = 0x8A44;
const UNIFORM_BLOCK_REFERENCED_BY_FRAGMENT_SHADER: u32 = 0x8A46;
/// `INVALID_INDEX`.
const INVALID_INDEX: u32 = u32::MAX;

/// A call that set its error (or a call on a lost context): it does
/// nothing more.
struct Refused;

/// One binding point of `UNIFORM_BUFFER`: the buffer, and the range of
/// `bindBufferRange` as offset and size (`None`: the whole buffer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BindingPoint {
    buffer: Option<u32>,
    range: Option<(u64, u64)>,
}

impl BindingPoint {
    /// The bytes that the binding gives of a buffer of `size` bytes: the
    /// whole buffer, or the part of the range that lies inside it
    /// (Chrome, measured: a range may end after the buffer).
    fn available(self, size: u64) -> u64 {
        match self.range {
            None => size,
            Some((offset, length)) => length.min(size.saturating_sub(offset)),
        }
    }
}

/// The bindings of `UNIFORM_BUFFER` of a context.
#[derive(Debug, Default)]
pub(super) struct UniformBuffers {
    /// `UNIFORM_BUFFER_BINDING`: the generic binding.
    pub(super) generic: Option<u32>,
    /// The binding points that were bound, by index (a missing one has no
    /// buffer).
    points: Vec<BindingPoint>,
}

impl UniformBuffers {
    fn point(&self, index: u32) -> BindingPoint {
        self.points.get(index as usize).copied().unwrap_or_default()
    }

    /// True if the buffer is at the generic binding or at a binding
    /// point: it is then bound outside transform feedback (ADR 0181
    /// section 4).
    pub(super) fn binds(&self, buffer: u32) -> bool {
        self.generic == Some(buffer) || self.points.iter().any(|p| p.buffer == Some(buffer))
    }

    /// `deleteBuffer`: the generic binding and every binding point of the
    /// buffer have no buffer then (OpenGL ES 3.0.6 §2.10.1; Chrome,
    /// measured: start and size are 0 again).
    pub(super) fn deleted(&mut self, buffer: u32) {
        if self.generic == Some(buffer) {
            self.generic = None;
        }
        for point in &mut self.points {
            if point.buffer == Some(buffer) {
                *point = BindingPoint::default();
            }
        }
    }
}

/// The error of an offset and a size of `bindBufferRange` that no buffer can
/// have, also when the buffer is `null` (Chrome 159, measured for both
/// targets): a negative offset, then a number that 31 bits do not hold, then
/// a negative size.
pub(super) fn range_error(offset: i64, size: i64) -> Option<ErrorCode> {
    let limit = i64::from(i32::MAX);
    if offset < 0 {
        Some(ErrorCode::InvalidValue)
    } else if offset > limit || size > limit {
        Some(ErrorCode::InvalidOperation)
    } else {
        (size < 0).then_some(ErrorCode::InvalidValue)
    }
}

impl Context {
    /// The number of binding points (`MAX_UNIFORM_BUFFER_BINDINGS`).
    fn uniform_binding_points(&self) -> u32 {
        self.limits.count(MAX_UNIFORM_BUFFER_BINDINGS)
    }

    /// The buffer argument of `bindBufferBase` and `bindBufferRange`:
    /// `INVALID_OPERATION` for another context's, a deleted or an element
    /// array buffer (WebGL 2 §6.1).
    fn uniform_buffer_arg(&mut self, buffer: Option<ObjectRef>) -> Result<Option<u32>, Refused> {
        let Some(object) = buffer else {
            return Ok(None);
        };
        let id = self.own(object).ok_or(Refused)?;
        let usable = self
            .shadow
            .buffers
            .get(&id)
            .is_some_and(|s| !s.deleted && s.kind != BufferKind::ElementArray);
        if !usable {
            self.error(ErrorCode::InvalidOperation);
            return Err(Refused);
        }
        Ok(Some(id))
    }

    /// The checks that `bindBufferBase` and `bindBufferRange` share, with
    /// the buffer's id (`None` for `null`): the target (`INVALID_ENUM`;
    /// the script members send `TRANSFORM_FEEDBACK_BUFFER` to
    /// `transform_feedback.rs`, so it is no target here), the index
    /// (`INVALID_VALUE`) and the buffer.
    fn indexed_binding_args(
        &mut self,
        target: u32,
        index: u32,
        buffer: Option<ObjectRef>,
    ) -> Result<Option<u32>, Refused> {
        if !self.live() {
            return Err(Refused);
        }
        if target != UNIFORM_BUFFER {
            self.error(ErrorCode::InvalidEnum);
            return Err(Refused);
        }
        if index >= self.uniform_binding_points() {
            self.error(ErrorCode::InvalidValue);
            return Err(Refused);
        }
        self.uniform_buffer_arg(buffer)
    }

    /// Records a binding of the point `index`; the generic binding is the
    /// buffer too (OpenGL ES 3.0.6 §2.10.1.1). A buffer of undefined type
    /// becomes a buffer of other data (WebGL 2 §6.1).
    fn bind_uniform_point(&mut self, index: u32, buffer: Option<u32>, range: Option<(u64, u64)>) {
        if let Some(state) = buffer.and_then(|id| self.shadow.buffers.get_mut(&id))
            && state.kind == BufferKind::Undefined
        {
            state.kind = BufferKind::Other;
        }
        let range = range.filter(|_| buffer.is_some());
        let uniform = &mut self.shadow.uniform;
        let at = index as usize;
        if uniform.points.len() <= at {
            uniform.points.resize(at + 1, BindingPoint::default());
        }
        if let Some(point) = uniform.points.get_mut(at) {
            *point = BindingPoint { buffer, range };
        }
        uniform.generic = buffer;
        self.record(&Command::BindUniformBuffer {
            index,
            buffer,
            range,
        });
    }

    /// `bindBufferBase` of `UNIFORM_BUFFER` (WebGL 2 §3.7.16).
    pub(crate) fn bind_buffer_base(&mut self, target: u32, index: u32, buffer: Option<ObjectRef>) {
        let Ok(buffer) = self.indexed_binding_args(target, index, buffer) else {
            return;
        };
        self.bind_uniform_point(index, buffer, None);
    }

    /// `bindBufferRange` of `UNIFORM_BUFFER`: the buffer and the numbers that
    /// no range has ([`range_error`]) come before the target and the index
    /// (Chrome 159, measured); then, with a buffer, a size of 0 and an offset
    /// that is not a multiple of `UNIFORM_BUFFER_OFFSET_ALIGNMENT` are
    /// `INVALID_VALUE`. The range may end after the buffer: the draws check
    /// it.
    pub(crate) fn bind_buffer_range(
        &mut self,
        target: u32,
        index: u32,
        buffer: Option<ObjectRef>,
        offset: i64,
        size: i64,
    ) {
        if !self.live() || self.uniform_buffer_arg(buffer).is_err() {
            return;
        }
        if let Some(error) = range_error(offset, size) {
            self.error(error);
            return;
        }
        let Ok(buffer) = self.indexed_binding_args(target, index, buffer) else {
            return;
        };
        if buffer.is_none() {
            self.bind_uniform_point(index, None, None);
            return;
        }
        let alignment = self.limits.int(UNIFORM_BUFFER_OFFSET_ALIGNMENT).max(1);
        if size == 0 || offset % alignment != 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let range = (offset.cast_unsigned(), size.cast_unsigned());
        self.bind_uniform_point(index, buffer, Some(range));
    }

    /// `getIndexedParameter` (WebGL 2 §3.7.16): the buffer, the start and
    /// the size of a binding point of `UNIFORM_BUFFER`. An index past the
    /// binding points is `INVALID_VALUE` (`null`, or -1 for the numbers,
    /// as Chrome). The script members send the names of the transform
    /// feedback buffers to `transform_feedback.rs`: they are no names
    /// here.
    pub(crate) fn indexed_parameter(&mut self, target: u32, index: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        if !matches!(
            target,
            UNIFORM_BUFFER_BINDING | UNIFORM_BUFFER_START | UNIFORM_BUFFER_SIZE
        ) {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        if index >= self.uniform_binding_points() {
            self.error(ErrorCode::InvalidValue);
            return if target == UNIFORM_BUFFER_BINDING {
                Param::Null
            } else {
                Param::Int(-1)
            };
        }
        let point = self.shadow.uniform.point(index);
        let (start, size) = point.range.unwrap_or((0, 0));
        let number = |v: u64| Param::Int(i64::try_from(v).unwrap_or(i64::MAX));
        match target {
            UNIFORM_BUFFER_BINDING => point
                .buffer
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Buffer, id)),
            UNIFORM_BUFFER_START => number(start),
            _ => number(size),
        }
    }

    /// The link of a program argument of a block query: `None` with
    /// `INVALID_VALUE` for a deleted program and `INVALID_OPERATION` for
    /// another context's or one that is not linked.
    fn block_program(&mut self, program: ObjectRef) -> Option<(u32, Rc<Program>)> {
        let id = self.program_arg(program)?;
        let link = self
            .shadow
            .programs
            .programs
            .get(&id)
            .and_then(|p| p.linked_program().cloned());
        if link.is_none() {
            self.error(ErrorCode::InvalidOperation);
        }
        Some((id, link?))
    }

    /// `getUniformBlockIndex`: the index of the block `name` (`B`, or
    /// `B[1]` for an element of an array of blocks); `INVALID_INDEX` for
    /// another name (a long one too) and for a program that is not
    /// linked, without an error. A name with a character outside the GLSL
    /// set (WebGL 1 §6.18) is `INVALID_VALUE` and gives 0, as an invalid
    /// program does (Chrome, measured).
    pub(crate) fn uniform_block_index(&mut self, program: ObjectRef, name: &str) -> u32 {
        if !self.live() {
            return INVALID_INDEX;
        }
        let Some(id) = self.program_arg(program) else {
            return 0;
        };
        if !valid_name(name) {
            self.error(ErrorCode::InvalidValue);
            return 0;
        }
        self.shadow
            .programs
            .programs
            .get(&id)
            .and_then(|p| p.linked_program())
            .and_then(|link| link.block_index(name))
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(INVALID_INDEX)
    }

    /// `getActiveUniformBlockName`: `INVALID_VALUE` for an index past the
    /// active blocks.
    pub(crate) fn active_uniform_block_name(
        &mut self,
        program: ObjectRef,
        index: u32,
    ) -> Option<String> {
        if !self.live() {
            return None;
        }
        let (_, link) = self.block_program(program)?;
        let name = link.blocks.get(index as usize).map(|b| b.name.clone());
        if name.is_none() {
            self.error(ErrorCode::InvalidValue);
        }
        name
    }

    /// `getActiveUniformBlockParameter` (WebGL 2 §3.7.16): the index is
    /// checked before the name (`INVALID_VALUE`, then `INVALID_ENUM`;
    /// `UNIFORM_BLOCK_NAME_LENGTH` is not a WebGL name).
    pub(crate) fn active_uniform_block_parameter(
        &mut self,
        program: ObjectRef,
        index: u32,
        pname: u32,
    ) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some((id, link)) = self.block_program(program) else {
            return Param::Null;
        };
        let Some(block) = link.blocks.get(index as usize) else {
            self.error(ErrorCode::InvalidValue);
            return Param::Null;
        };
        match pname {
            UNIFORM_BLOCK_BINDING => Param::Int(i64::from(self.block_binding(id, index))),
            UNIFORM_BLOCK_DATA_SIZE => Param::Int(i64::from(block.size)),
            UNIFORM_BLOCK_ACTIVE_UNIFORMS => {
                Param::Int(i64::try_from(block.uniforms.len()).unwrap_or(i64::MAX))
            }
            UNIFORM_BLOCK_ACTIVE_UNIFORM_INDICES => Param::Uint32Array(block.uniforms.clone()),
            UNIFORM_BLOCK_REFERENCED_BY_VERTEX_SHADER => Param::Bool(block.vertex),
            UNIFORM_BLOCK_REFERENCED_BY_FRAGMENT_SHADER => Param::Bool(block.fragment),
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// The binding point of the block `index` of the program `id` (0
    /// after a link).
    fn block_binding(&self, id: u32, index: u32) -> u32 {
        self.shadow
            .programs
            .programs
            .get(&id)
            .and_then(|p| p.block_bindings.get(index as usize).copied())
            .unwrap_or(0)
    }

    /// `uniformBlockBinding`: `INVALID_VALUE` for a block that the program
    /// does not have and for a binding point past
    /// `MAX_UNIFORM_BUFFER_BINDINGS`.
    pub(crate) fn uniform_block_binding(&mut self, program: ObjectRef, index: u32, binding: u32) {
        if !self.live() {
            return;
        }
        let Some((id, link)) = self.block_program(program) else {
            return;
        };
        let Some(block) = link.blocks.get(index as usize) else {
            self.error(ErrorCode::InvalidValue);
            return;
        };
        if binding >= self.uniform_binding_points() {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let Some(state) = self.shadow.programs.programs.get_mut(&id) else {
            return;
        };
        let at = index as usize;
        if state.block_bindings.len() <= at {
            state.block_bindings.resize(at + 1, 0);
        }
        if let Some(slot) = state.block_bindings.get_mut(at) {
            *slot = binding;
        }
        self.record(&Command::UniformBlockBinding {
            program: id,
            block: &block.emitted,
            binding,
        });
    }

    /// The rule of the draws (WebGL 2 §5.26): every active uniform block
    /// of the program `id` has a buffer at its binding point that gives
    /// at least the block's bytes. The size of the buffer is the one that
    /// it has now (a `bufferData` after the bind counts). A buffer that is
    /// at a binding point of the bound transform feedback object too is
    /// no buffer for a block, with or without a capture (WebGL 2 §6.1:
    /// "any attempted use of such a double bound buffer fails"; Chrome,
    /// measured: probe case `tf-uniform-buffers`).
    pub(super) fn uniform_blocks_backed(&self, id: u32, link: &Program) -> bool {
        (0u32..).zip(&link.blocks).all(|(index, block)| {
            let point = self.shadow.uniform.point(self.block_binding(id, index));
            let Some(buffer) = point.buffer else {
                return false;
            };
            !self.shadow.feedback.has_at_point(buffer)
                && self.shadow.buffers.get(&buffer).is_some_and(|state| {
                    !state.deleted && point.available(state.size) >= u64::from(block.size)
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{BindingPoint, UniformBuffers};

    #[test]
    fn a_range_gives_its_part_inside_the_buffer() {
        let whole = BindingPoint {
            buffer: Some(1),
            range: None,
        };
        assert_eq!(whole.available(48), 48);
        let range = |offset, size| BindingPoint {
            buffer: Some(1),
            range: Some((offset, size)),
        };
        assert_eq!(range(16, 16).available(64), 16);
        assert_eq!(range(48, 32).available(64), 16);
        assert_eq!(range(64, 16).available(64), 0);
        assert_eq!(range(4096, 16).available(64), 0);
        assert_eq!(range(0, 20).available(48), 20);
        assert_eq!(range(u64::MAX, u64::MAX).available(64), 0);
    }

    #[test]
    fn a_deleted_buffer_leaves_its_binding_points() {
        let mut buffers = UniformBuffers {
            generic: Some(2),
            points: vec![
                BindingPoint {
                    buffer: Some(2),
                    range: Some((16, 16)),
                },
                BindingPoint {
                    buffer: Some(3),
                    range: None,
                },
            ],
        };
        buffers.deleted(2);
        assert_eq!(buffers.generic, None);
        assert_eq!(buffers.point(0), BindingPoint::default());
        assert_eq!(buffers.point(1).buffer, Some(3));
        assert_eq!(buffers.point(100), BindingPoint::default());
    }
}
