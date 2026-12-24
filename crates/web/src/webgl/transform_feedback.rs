//! Transform feedback (ADR 0181 section 4): the objects, their indexed
//! buffer bindings, the captures, and the outputs that a program
//! captures.
//!
//! The browser checks every rule here, on its shadow, and sends only
//! commands that the GPU process then accepts: a draw that would write
//! more than a buffer holds gives `INVALID_OPERATION` and is not sent
//! (OpenGL ES 3.0.6 §2.15.2; the GPU process and `swb-gl-ffi` compute the
//! same numbers again). Where the specifications leave a choice, the
//! rules are Chrome's (measured: probe cases `tf` and `tf-2`).
//!
//! A buffer that is bound to a binding point of the bound transform
//! feedback object and to another kind of binding point at once is not
//! read or written (WebGL 2 §5.1 "Buffer Object Binding" and §3.7.15):
//! [`Context::feedback_refuses`] for the buffer calls and the pixel
//! transfers, [`Context::feedback_draw`] for the draws.
//!
//! Deliberate departures:
//!
//! - A deleted buffer leaves the binding points of the bound transform
//!   feedback object. The objects that are not bound keep it (OpenGL ES
//!   3.0.6 Appendix D.1.2; Chrome, measured: probe case
//!   `tf-deleted-buffer`), but only for the queries: for every rule such a
//!   point has no buffer, so no capture begins with it. In Chrome the
//!   capture begins and writes into the deleted buffer. `swb-gl-ffi`
//!   forgets a deleted buffer at once, and a capture into it could not be
//!   checked.
//! - A program that captures an array, an array element or a member of a
//!   struct does not link (OpenGL ES 3.0.6 §2.12.8 allows whole arrays).
//!   Chrome on macOS refuses arrays too.
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#3.7.15>

use std::collections::HashMap;

use swb_glsl::types::{Base, Scalar, Type};
use swb_glsl::{InterfaceKind, Program, Shader};
use swb_gpu_ipc::{
    Command, ErrorCode, ExtCommand, FeedbackCommand, FeedbackMode, MAX_FEEDBACK_BUFFERS,
    MAX_FEEDBACK_NAME, encode_varying_names,
};

use super::context::{BufferKind, Context, ObjectKind, ObjectRef, Param};
use super::programs::ActiveEntry;

/// The most transform feedback objects of a context (ADR 0060 section 6).
pub(crate) const MAX_FEEDBACKS: usize = 65_536;

const TRANSFORM_FEEDBACK: u32 = 0x8E22;
const INTERLEAVED_ATTRIBS: u32 = 0x8C8C;
const SEPARATE_ATTRIBS: u32 = 0x8C8D;
pub(super) const TRANSFORM_FEEDBACK_BUFFER: u32 = 0x8C8E;
const TRANSFORM_FEEDBACK_BUFFER_BINDING: u32 = 0x8C8F;
const TRANSFORM_FEEDBACK_BUFFER_START: u32 = 0x8C84;
const TRANSFORM_FEEDBACK_BUFFER_SIZE: u32 = 0x8C85;
const TRANSFORM_FEEDBACK_BINDING: u32 = 0x8E25;
const TRANSFORM_FEEDBACK_ACTIVE: u32 = 0x8E24;
const TRANSFORM_FEEDBACK_PAUSED: u32 = 0x8E23;

/// The binding points of an object.
const POINTS: usize = MAX_FEEDBACK_BUFFERS as usize;
/// `MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS` and
/// `MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS` (`limits.rs`).
const MAX_INTERLEAVED_COMPONENTS: u32 = 64;
const MAX_SEPARATE_COMPONENTS: u32 = 4;
/// The longest list of names that `transformFeedbackVaryings` keeps; a
/// longer one cannot link (64 components at most).
const MAX_WANTED: usize = 1024;

/// What `transformFeedbackVaryings` set for the next link.
#[derive(Clone, Debug, Default)]
struct Wanted {
    names: Vec<String>,
    separate: bool,
}

/// One captured output of a linked program.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Varying {
    /// The page's name.
    name: String,
    /// The name in the emitted shader.
    emitted: String,
    /// The type as `getTransformFeedbackVarying` gives it.
    kind: u32,
    components: u32,
}

/// The outputs that a linked program captures.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Captured {
    varyings: Vec<Varying>,
    separate: bool,
}

impl Captured {
    /// The bytes of one vertex at each binding point (0: not written).
    fn strides(&self) -> [u64; POINTS] {
        let mut strides = [0u64; POINTS];
        for (index, varying) in self.varyings.iter().enumerate() {
            let point = if self.separate { index } else { 0 };
            if let Some(stride) = strides.get_mut(point) {
                *stride += u64::from(varying.components) * 4;
            }
        }
        strides
    }
}

/// The transform feedback state of a program.
#[derive(Debug, Default)]
pub(super) struct ProgramFeedback {
    wanted: Wanted,
    /// Of the last link (empty: the program captures nothing or did not
    /// link).
    captured: Captured,
    /// A link passed once.
    linked_once: bool,
}

/// One binding point of an object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Point {
    /// The buffer that the queries name.
    buffer: Option<u32>,
    offset: u64,
    /// The size of a range (`bindBufferRange`); `None`: the whole buffer.
    size: Option<u64>,
    /// The buffer was deleted while the object was not bound (see the
    /// module docs).
    deleted: bool,
}

impl Point {
    /// The buffer that a capture can write: none after its deletion.
    fn live(&self) -> Option<u32> {
        self.buffer.filter(|_| !self.deleted)
    }
}

/// A capture that runs.
#[derive(Clone, Copy, Debug)]
struct Capture {
    mode: FeedbackMode,
    paused: bool,
    program: u32,
    strides: [u64; POINTS],
    /// The vertices written so far.
    written: u64,
}

/// A transform feedback object.
#[derive(Debug, Default)]
struct FeedbackObject {
    /// `bindTransformFeedback` named it once (`isTransformFeedback`).
    bound_once: bool,
    points: [Point; POINTS],
    capture: Option<Capture>,
}

/// The transform feedback objects of a context and their bindings.
#[derive(Debug, Default)]
pub(crate) struct Feedbacks {
    objects: HashMap<u32, FeedbackObject>,
    /// The context's own object (bound as `null`).
    own: FeedbackObject,
    bound: Option<u32>,
    /// The generic binding point `TRANSFORM_FEEDBACK_BUFFER`.
    pub(super) generic: Option<u32>,
    /// The objects that capture (also paused ones).
    captures: usize,
}

impl Feedbacks {
    /// True if the object `id` exists.
    pub(super) fn has(&self, id: u32) -> bool {
        self.objects.contains_key(&id)
    }

    fn current(&self) -> &FeedbackObject {
        self.bound
            .and_then(|id| self.objects.get(&id))
            .unwrap_or(&self.own)
    }

    fn current_mut(&mut self) -> &mut FeedbackObject {
        match self.bound.and_then(|id| self.objects.get_mut(&id)) {
            Some(object) => object,
            None => &mut self.own,
        }
    }

    fn all(&self) -> impl Iterator<Item = &FeedbackObject> {
        self.objects.values().chain(std::iter::once(&self.own))
    }

    /// True if the bound object captures and is not paused.
    pub(super) fn capturing(&self) -> bool {
        self.captures > 0 && self.current().capture.is_some_and(|c| !c.paused)
    }

    /// True if a capture of any object runs with the program.
    pub(super) fn holds_program(&self, program: u32) -> bool {
        self.captures > 0
            && self
                .all()
                .any(|o| o.capture.is_some_and(|c| c.program == program))
    }

    /// True if a capture of any object, also a paused one, has the buffer
    /// at a binding point.
    fn captures_into(&self, buffer: u32) -> bool {
        self.captures > 0
            && self
                .all()
                .any(|o| o.capture.is_some() && o.points.iter().any(|p| p.live() == Some(buffer)))
    }

    /// True if the bound object has the buffer at a binding point.
    pub(super) fn has_at_point(&self, buffer: u32) -> bool {
        self.current()
            .points
            .iter()
            .any(|p| p.live() == Some(buffer))
    }
}

/// The type of a captured output: its GL name and its components. `None`
/// for a type that no vertex output has.
fn varying_type(ty: Type) -> Option<(u32, u32)> {
    let Base::Num { scalar, cols, rows } = ty.base else {
        return None;
    };
    let kind = match (scalar, cols, rows) {
        (Scalar::Float, 1, 1) => 0x1406,
        (Scalar::Float, 1, 2) => 0x8B50,
        (Scalar::Float, 1, 3) => 0x8B51,
        (Scalar::Float, 1, 4) => 0x8B52,
        (Scalar::Int, 1, 1) => 0x1404,
        (Scalar::Int, 1, 2) => 0x8B53,
        (Scalar::Int, 1, 3) => 0x8B54,
        (Scalar::Int, 1, 4) => 0x8B55,
        (Scalar::Uint, 1, 1) => 0x1405,
        (Scalar::Uint, 1, 2) => 0x8DC6,
        (Scalar::Uint, 1, 3) => 0x8DC7,
        (Scalar::Uint, 1, 4) => 0x8DC8,
        (Scalar::Float, 2, 2) => 0x8B5A,
        (Scalar::Float, 3, 3) => 0x8B5B,
        (Scalar::Float, 4, 4) => 0x8B5C,
        (Scalar::Float, 2, 3) => 0x8B65,
        (Scalar::Float, 2, 4) => 0x8B66,
        (Scalar::Float, 3, 2) => 0x8B67,
        (Scalar::Float, 3, 4) => 0x8B68,
        (Scalar::Float, 4, 2) => 0x8B69,
        (Scalar::Float, 4, 3) => 0x8B6A,
        _ => return None,
    };
    Some((kind, u32::from(cols) * u32::from(rows)))
}

/// The captured output of the name `name` of a linked program, or the
/// reason why the program cannot capture it (OpenGL ES 3.0.6 §2.12.8).
fn varying(name: &str, vertex: &Shader, link: &Program) -> Result<Varying, String> {
    // `gl_Position` and `gl_PointSize`: only when the shader uses them
    // (Chrome, measured: the link fails else).
    let builtin = match name {
        "gl_Position" => Some((0x8B52, 4)),
        "gl_PointSize" => Some((0x1406, 1)),
        _ => None,
    };
    if let Some((kind, components)) = builtin {
        let used = vertex.info.as_ref().is_some_and(|info| {
            info.variables
                .iter()
                .any(|v| v.builtin && v.used && v.name == name)
        });
        if !used {
            return Err(format!(
                "the vertex shader does not use the captured output '{name}'"
            ));
        }
        return Ok(Varying {
            name: name.to_owned(),
            emitted: name.to_owned(),
            kind,
            components,
        });
    }
    let output = link
        .vertex
        .iter()
        .flat_map(|emitted| emitted.interface.iter())
        .find(|v| v.kind == InterfaceKind::Output && v.name == name);
    let Some(output) = output else {
        return Err(format!(
            "the captured output '{name}' is not an output of the vertex shader"
        ));
    };
    if output.array.is_some() || output.ty.array.is_some() {
        return Err(format!("the captured output '{name}' is an array"));
    }
    let Some((kind, components)) = varying_type(output.ty) else {
        return Err(format!(
            "the captured output '{name}' is not a number, a vector or a matrix"
        ));
    };
    if output.emitted.len() > MAX_FEEDBACK_NAME {
        return Err(format!(
            "the name of the captured output '{name}' is too long"
        ));
    }
    Ok(Varying {
        name: name.to_owned(),
        emitted: output.emitted.clone(),
        kind,
        components,
    })
}

/// The outputs that a link with the names of `transformFeedbackVaryings`
/// captures, or the line of the info log for a link that fails by them
/// (OpenGL ES 3.0.6 §2.12.8: a name that is no output, a name twice, too
/// many components).
fn captured(wanted: &Wanted, vertex: &Shader, link: &Program) -> Result<Captured, String> {
    let mut varyings: Vec<Varying> = Vec::new();
    let mut total = 0u32;
    for name in &wanted.names {
        if varyings.iter().any(|v| &v.name == name) {
            return Err(format!("the captured output '{name}' is named twice"));
        }
        let varying = varying(name, vertex, link)?;
        total = total.saturating_add(varying.components);
        let over = if wanted.separate {
            varying.components > MAX_SEPARATE_COMPONENTS
        } else {
            total > MAX_INTERLEAVED_COMPONENTS
        };
        if over {
            return Err("the captured outputs have too many components".to_owned());
        }
        varyings.push(varying);
    }
    if wanted.separate && varyings.len() > POINTS {
        return Err("too many captured outputs for separate buffers".to_owned());
    }
    Ok(Captured {
        varyings,
        separate: wanted.separate,
    })
}

/// The result of a link with the transform feedback state of the program:
/// the link result, its log, and what the program captures. A link that
/// passed and cannot capture the wanted outputs fails with a line of its
/// own in the log.
pub(super) fn link(
    feedback: &ProgramFeedback,
    vertex: &Shader,
    result: Program,
    log: String,
) -> (Program, String, Captured) {
    if !result.linked {
        return (result, log, Captured::default());
    }
    match captured(&feedback.wanted, vertex, &result) {
        Ok(captured) => (result, log, captured),
        Err(why) => (
            Program::default(),
            format!("ERROR: transform feedback: {why}\n\0"),
            Captured::default(),
        ),
    }
}

impl ProgramFeedback {
    /// Records the outputs of a link (`passed`: it linked).
    pub(super) fn linked(&mut self, passed: bool, captured: Captured) {
        self.captured = captured;
        self.linked_once |= passed;
    }

    /// `TRANSFORM_FEEDBACK_VARYINGS` of the last link.
    pub(super) fn count(&self) -> i64 {
        i64::try_from(self.captured.varyings.len()).unwrap_or(0)
    }

    /// `TRANSFORM_FEEDBACK_BUFFER_MODE`: the mode of the last link when
    /// it captures something; else `INTERLEAVED_ATTRIBS` before the first
    /// link that passed and 0 after it (Chrome, measured: probe cases
    /// `program-calls` and `tf-3`).
    pub(super) fn mode(&self) -> i64 {
        if self.captured.varyings.is_empty() {
            return if self.linked_once {
                0
            } else {
                i64::from(INTERLEAVED_ATTRIBS)
            };
        }
        i64::from(if self.captured.separate {
            SEPARATE_ATTRIBS
        } else {
            INTERLEAVED_ATTRIBS
        })
    }

    /// The bytes of the names for the `Varyings` record of the link.
    pub(super) fn record_names(&self) -> Vec<u8> {
        let names: Vec<&str> = self
            .captured
            .varyings
            .iter()
            .map(|v| v.emitted.as_str())
            .collect();
        encode_varying_names(&names)
    }

    /// True if the last link captures each output to its own buffer.
    pub(super) fn separate(&self) -> bool {
        self.captured.separate
    }
}

impl Context {
    fn feedback_command(&mut self, command: FeedbackCommand<'_>) {
        self.record(&Command::Ext(ExtCommand::Feedback(command)));
    }

    /// The `Varyings` record of a link of the program `id` that passed:
    /// the emitted names of the outputs that the driver's link captures.
    pub(super) fn record_feedback_varyings(&mut self, id: u32) {
        let Some(state) = self.shadow.programs.programs.get(&id) else {
            return;
        };
        let (names, separate) = (state.feedback.record_names(), state.feedback.separate());
        self.feedback_command(FeedbackCommand::Varyings {
            program: id,
            separate,
            names: &names,
        });
    }

    /// The id of a transform feedback argument: `INVALID_OPERATION` for
    /// another context's or a deleted object.
    fn feedback_arg(&mut self, object: ObjectRef) -> Option<u32> {
        let id = self.own(object)?;
        if !self.shadow.feedback.objects.contains_key(&id) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(id)
    }

    /// `createTransformFeedback`.
    pub(crate) fn create_transform_feedback(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.feedback.objects.len();
        let id = self.new_id(ObjectKind::TransformFeedback, live, MAX_FEEDBACKS)?;
        self.shadow
            .feedback
            .objects
            .insert(id, FeedbackObject::default());
        self.feedback_command(FeedbackCommand::Create { feedback: id });
        Some(id)
    }

    /// `isTransformFeedback`: an object of this context that was bound
    /// once and is not deleted.
    pub(crate) fn is_transform_feedback(&mut self, object: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        object.is_some_and(|o| {
            o.context == self.shared.key
                && self
                    .shadow
                    .feedback
                    .objects
                    .get(&o.id)
                    .is_some_and(|s| s.bound_once)
        })
    }

    /// `deleteTransformFeedback`: `INVALID_OPERATION` while the object
    /// captures (also paused); the bound object leaves the context's own
    /// one bound.
    pub(crate) fn delete_transform_feedback(&mut self, object: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(object) = object else { return };
        let Some(id) = self.own(object) else { return };
        let Some(state) = self.shadow.feedback.objects.get(&id) else {
            return;
        };
        if state.capture.is_some() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if let Some(state) = self.shadow.feedback.objects.remove(&id) {
            for point in state.points {
                self.release_kept(point);
            }
        }
        if self.shadow.feedback.bound == Some(id) {
            self.shadow.feedback.bound = None;
            self.feedback_command(FeedbackCommand::Bind { feedback: None });
        }
        self.feedback_command(FeedbackCommand::Delete { feedback: id });
    }

    /// `bindTransformFeedback`: a deleted object (`INVALID_OPERATION`),
    /// the target (`INVALID_ENUM`), and a bind while the bound object
    /// captures and is not paused (`INVALID_OPERATION`). The order is
    /// Chrome's (measured: probe case `tf-3`).
    pub(crate) fn bind_transform_feedback(&mut self, target: u32, object: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let id = match object {
            None => None,
            Some(object) => match self.feedback_arg(object) {
                Some(id) => Some(id),
                None => return,
            },
        };
        if target != TRANSFORM_FEEDBACK {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        if self.shadow.feedback.capturing() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.shadow.feedback.bound = id;
        if let Some(state) = id.and_then(|id| self.shadow.feedback.objects.get_mut(&id)) {
            state.bound_once = true;
        }
        self.feedback_command(FeedbackCommand::Bind { feedback: id });
    }

    /// A target of `bindBufferBase` or `bindBufferRange`, or a name of
    /// `getIndexedParameter`, that WebGL 2 does not have: `INVALID_ENUM`.
    pub(crate) fn indexed_target_unknown(&mut self) {
        if self.live() {
            self.error(ErrorCode::InvalidEnum);
        }
    }

    /// `bindBufferBase` and `bindBufferRange` (`range`: the offset and the
    /// size) with `TRANSFORM_FEEDBACK_BUFFER`, with the checks in Chrome's
    /// order (measured: probe case `tf-3`): a bind while the object
    /// captures, the buffer and its type (`INVALID_OPERATION`), the index,
    /// and a range that is not of whole words or is empty
    /// (`INVALID_VALUE`; not for `null`). The generic binding point
    /// follows.
    pub(crate) fn feedback_bind_buffer(
        &mut self,
        index: u32,
        buffer: Option<ObjectRef>,
        range: Option<(i64, i64)>,
    ) {
        if !self.live() {
            return;
        }
        if self.shadow.feedback.current().capture.is_some() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let id = match buffer {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let kind = self
                    .shadow
                    .buffers
                    .get(&id)
                    .filter(|s| !s.deleted)
                    .map(|s| s.kind);
                // A deleted buffer, and an element array buffer (WebGL 2
                // §5.1).
                if !matches!(kind, Some(BufferKind::Undefined | BufferKind::Other)) {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                Some(id)
            }
        };
        if index >= MAX_FEEDBACK_BUFFERS {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let range = match (id, range) {
            (Some(_), Some((offset, size))) => {
                // Chromium's limit, and the order of its errors (measured).
                let limit = i64::from(i32::MAX);
                if offset >= 0 && (offset > limit || size > limit) {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                let whole = |v: i64| u64::try_from(v).ok().filter(|v| v % 4 == 0);
                let (Some(offset), Some(size)) = (whole(offset), whole(size).filter(|&s| s > 0))
                else {
                    self.error(ErrorCode::InvalidValue);
                    return;
                };
                Some([offset, size])
            }
            _ => None,
        };
        if let Some(state) = id.and_then(|id| self.shadow.buffers.get_mut(&id)) {
            state.kind = BufferKind::Other;
        }
        let point = Point {
            buffer: id,
            offset: range.map_or(0, |[offset, _]| offset),
            size: range.map(|[_, size]| size),
            deleted: false,
        };
        let points = &mut self.shadow.feedback.current_mut().points;
        let old = std::mem::replace(&mut points[index as usize], point);
        self.release_kept(old);
        self.shadow.feedback.generic = id;
        self.feedback_command(FeedbackCommand::BindBuffer {
            index,
            buffer: id,
            range,
        });
        self.record(&Command::BindBuffer {
            target: swb_gpu_ipc::BufferTarget::TransformFeedback,
            buffer: id,
        });
    }

    /// `getIndexedParameter` of the three transform feedback names; `None`
    /// for another name. An index outside the binding points is
    /// `INVALID_VALUE`, with `null` for the buffer and -1 for the numbers
    /// (Chrome, measured).
    pub(crate) fn feedback_indexed_parameter(&mut self, target: u32, index: u32) -> Option<Param> {
        let number = matches!(
            target,
            TRANSFORM_FEEDBACK_BUFFER_START | TRANSFORM_FEEDBACK_BUFFER_SIZE
        );
        if !number && target != TRANSFORM_FEEDBACK_BUFFER_BINDING {
            return None;
        }
        if !self.live() {
            return Some(Param::Null);
        }
        let Some(point) = self.shadow.feedback.current().points.get(index as usize) else {
            self.error(ErrorCode::InvalidValue);
            return Some(if number { Param::Int(-1) } else { Param::Null });
        };
        let int = |v: u64| Param::Int(i64::try_from(v).unwrap_or(i64::MAX));
        Some(match target {
            TRANSFORM_FEEDBACK_BUFFER_START => int(point.offset),
            TRANSFORM_FEEDBACK_BUFFER_SIZE => int(point.size.unwrap_or(0)),
            _ => point
                .buffer
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Buffer, id)),
        })
    }

    /// `getParameter` of the transform feedback names; `None` for another
    /// name.
    pub(super) fn feedback_parameter(&self, pname: u32) -> Option<Param> {
        let feedback = &self.shadow.feedback;
        let capture = feedback.current().capture;
        Some(match pname {
            TRANSFORM_FEEDBACK_BINDING => feedback.bound.map_or(Param::Null, |id| {
                Param::Object(ObjectKind::TransformFeedback, id)
            }),
            TRANSFORM_FEEDBACK_ACTIVE => Param::Bool(capture.is_some()),
            TRANSFORM_FEEDBACK_PAUSED => Param::Bool(capture.is_some_and(|c| c.paused)),
            TRANSFORM_FEEDBACK_BUFFER_BINDING => feedback
                .generic
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Buffer, id)),
            _ => return None,
        })
    }

    /// `transformFeedbackVaryings`: for the next link. The mode
    /// (`INVALID_ENUM`), more names than binding points in the separate
    /// mode (`INVALID_VALUE`).
    pub(crate) fn transform_feedback_varyings(
        &mut self,
        program: ObjectRef,
        names: Vec<String>,
        mode: u32,
    ) {
        if !self.live() {
            return;
        }
        let Some(id) = self.program_arg(program) else {
            return;
        };
        let separate = match mode {
            INTERLEAVED_ATTRIBS => false,
            SEPARATE_ATTRIBS => true,
            _ => {
                self.error(ErrorCode::InvalidEnum);
                return;
            }
        };
        if separate && names.len() > POINTS {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let mut names = names;
        // More names than components cannot link; the list stays short.
        names.truncate(MAX_WANTED);
        for name in &mut names {
            // The name ends at a NUL, as a C string does (Chrome,
            // measured).
            if let Some(end) = name.find('\0') {
                name.truncate(end);
            }
        }
        if let Some(state) = self.shadow.programs.programs.get_mut(&id) {
            state.feedback.wanted = Wanted { names, separate };
        }
    }

    /// `getTransformFeedbackVarying`: the name, the size (1: no arrays)
    /// and the type of a captured output of the last link.
    /// `INVALID_OPERATION` for a program that is not linked,
    /// `INVALID_VALUE` for an index that the link does not have.
    pub(crate) fn transform_feedback_varying(
        &mut self,
        program: ObjectRef,
        index: u32,
    ) -> Option<ActiveEntry> {
        if !self.live() {
            return None;
        }
        let id = self.program_arg(program)?;
        let state = self.shadow.programs.programs.get(&id)?;
        if !state.linked() {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        let found = state
            .feedback
            .captured
            .varyings
            .get(index as usize)
            .map(|v| ActiveEntry {
                name: v.name.clone(),
                size: 1,
                kind: v.kind,
            });
        if found.is_none() {
            self.error(ErrorCode::InvalidValue);
        }
        found
    }

    /// `beginTransformFeedback`: the mode (`INVALID_ENUM`); then
    /// `INVALID_OPERATION` while the object captures, without a program
    /// in use that captures, without a buffer at a binding point that the
    /// program writes, and with one buffer at two binding points of the
    /// object.
    pub(crate) fn begin_transform_feedback(&mut self, mode: u32) {
        if !self.live() {
            return;
        }
        let Some(mode) = FeedbackMode::from_gl(mode) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let program = self.shadow.programs.current;
        let strides = program
            .and_then(|id| self.shadow.programs.programs.get(&id))
            .filter(|state| state.linked())
            .map(|state| state.feedback.captured.strides())
            .filter(|strides| strides.iter().any(|&s| s != 0));
        let object = self.shadow.feedback.current();
        let (Some(program), Some(strides), None) = (program, strides, object.capture) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let points = &object.points;
        let missing = (0..POINTS).any(|i| strides[i] != 0 && points[i].live().is_none());
        let twice = (0..POINTS).any(|i| {
            points[i].buffer.is_some() && points[..i].iter().any(|p| p.buffer == points[i].buffer)
        });
        if missing || twice {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.shadow.feedback.current_mut().capture = Some(Capture {
            mode,
            paused: false,
            program,
            strides,
            written: 0,
        });
        self.shadow.feedback.captures += 1;
        self.feedback_command(FeedbackCommand::Begin { mode });
    }

    /// `endTransformFeedback`: `INVALID_OPERATION` when the bound object
    /// does not capture.
    pub(crate) fn end_transform_feedback(&mut self) {
        if !self.live() {
            return;
        }
        if self.shadow.feedback.current_mut().capture.take().is_none() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        let feedback = &mut self.shadow.feedback;
        feedback.captures = feedback.captures.saturating_sub(1);
        self.feedback_command(FeedbackCommand::End);
    }

    /// `pauseTransformFeedback` (`resume` false) and
    /// `resumeTransformFeedback`: `INVALID_OPERATION` when the bound
    /// object does not capture or is in that state already, and for a
    /// resume with another program in use than that of the begin.
    pub(crate) fn pause_transform_feedback(&mut self, resume: bool) {
        if !self.live() {
            return;
        }
        let program = self.shadow.programs.current;
        let ok = match &mut self.shadow.feedback.current_mut().capture {
            Some(capture)
                if capture.paused == resume && (!resume || Some(capture.program) == program) =>
            {
                capture.paused = !resume;
                true
            }
            _ => false,
        };
        if !ok {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.feedback_command(if resume {
            FeedbackCommand::Resume
        } else {
            FeedbackCommand::Pause
        });
    }

    /// True if no call may read or write the buffer now: a capture of any
    /// object has it (also a paused one), or the bound transform feedback
    /// object has it at a binding point while it is bound to another kind
    /// of binding point too (Chrome, measured: probe case `tf-2`).
    pub(super) fn feedback_refuses(&self, buffer: u32) -> bool {
        let feedback = &self.shadow.feedback;
        feedback.captures_into(buffer)
            || (feedback.has_at_point(buffer) && self.bound_outside_feedback(buffer))
    }

    /// [`Context::feedback_refuses`] with its error.
    pub(super) fn feedback_allows(&mut self, buffer: u32) -> bool {
        if self.feedback_refuses(buffer) {
            self.error(ErrorCode::InvalidOperation);
            return false;
        }
        true
    }

    /// True if the buffer is bound to a binding point that is not one of
    /// transform feedback: a target of `bindBuffer`, a binding point of
    /// `UNIFORM_BUFFER`, or an attribute of the bound vertex array object
    /// (enabled or not).
    fn bound_outside_feedback(&self, buffer: u32) -> bool {
        let shadow = &self.shadow;
        let id = Some(buffer);
        shadow.array_buffer == id
            || shadow.uniform.binds(buffer)
            || self.copy_bindings().contains(&id)
            || shadow.pixel.pack == id
            || shadow.pixel.unpack == id
            || shadow
                .vertex
                .current()
                .attribs
                .iter()
                .any(|a| a.buffer == id)
    }

    /// The checks of a draw for transform feedback, after the other
    /// checks of the draw. `indexed`: a draw with indices. `false` with
    /// `INVALID_OPERATION`:
    ///
    /// - an enabled attribute reads a buffer of a binding point of the
    ///   bound object;
    /// - while the object captures and is not paused: a draw with
    ///   indices, another mode than that of the begin, a buffer of the
    ///   object that is bound outside transform feedback too, a binding
    ///   point that the program writes without a buffer (it was deleted),
    ///   and more vertices than a buffer has room for.
    ///
    /// A draw that passes counts its vertices.
    pub(super) fn feedback_draw(
        &mut self,
        mode: u32,
        count: u32,
        instances: u32,
        indexed: bool,
    ) -> bool {
        let object = self.shadow.feedback.current();
        if object.capture.is_none() && object.points.iter().all(|p| p.live().is_none()) {
            return true;
        }
        let Some(vertices) = self.feedback_draw_fits(mode, count, instances, indexed) else {
            self.error(ErrorCode::InvalidOperation);
            return false;
        };
        if let Some(capture) = &mut self.shadow.feedback.current_mut().capture
            && !capture.paused
        {
            capture.written = capture.written.saturating_add(vertices);
        }
        true
    }

    /// The vertices that the draw captures (0 without a capture); `None`
    /// for a draw that [`Context::feedback_draw`] refuses.
    fn feedback_draw_fits(
        &self,
        mode: u32,
        count: u32,
        instances: u32,
        indexed: bool,
    ) -> Option<u64> {
        let object = self.shadow.feedback.current();
        let attribs = &self.shadow.vertex.current().attribs;
        let read = |buffer: Option<u32>| {
            buffer.is_some() && attribs.iter().any(|a| a.enabled && a.buffer == buffer)
        };
        if object.points.iter().any(|p| read(p.live())) {
            return None;
        }
        let Some(capture) = object.capture.filter(|c| !c.paused) else {
            return Some(0);
        };
        if indexed || mode != capture.mode.gl() {
            return None;
        }
        let vertices = capture.mode.captured(count, instances);
        let end = capture.written.checked_add(vertices)?;
        for (point, stride) in object.points.iter().zip(capture.strides) {
            if point
                .live()
                .is_some_and(|id| self.bound_outside_feedback(id))
            {
                return None;
            }
            if stride == 0 {
                continue;
            }
            let size = self.buffer_size(point.live()?);
            let room = size.saturating_sub(point.offset);
            let room = point.size.map_or(room, |size| size.min(room));
            if end.checked_mul(stride)? > room {
                return None;
            }
        }
        Some(vertices)
    }

    /// A deleted buffer leaves the generic binding point and the binding
    /// points of the bound object. The other objects keep it for their
    /// queries only (see the module docs).
    pub(super) fn feedback_buffer_deleted(&mut self, buffer: u32) {
        let feedback = &mut self.shadow.feedback;
        if feedback.generic == Some(buffer) {
            feedback.generic = None;
        }
        let bound = feedback
            .bound
            .filter(|id| feedback.objects.contains_key(id));
        let own = std::iter::once((None, &mut feedback.own));
        let objects = feedback.objects.iter_mut().map(|(&id, o)| (Some(id), o));
        let mut kept = 0;
        for (id, object) in objects.chain(own) {
            for point in &mut object.points {
                if point.buffer != Some(buffer) || point.deleted {
                    continue;
                }
                if id == bound {
                    *point = Point::default();
                } else {
                    point.deleted = true;
                    kept += 1;
                }
            }
        }
        // Each point that keeps the buffer is a use of it: the state and
        // the script object of the buffer live until the last one lets go.
        for _ in 0..kept {
            self.buffer_uses_changed(None, Some(buffer));
        }
    }

    /// A binding point let go of `point`: a deleted buffer that it kept
    /// has one use less, and ends with its last use.
    fn release_kept(&mut self, point: Point) {
        if point.deleted {
            self.buffer_uses_changed(point.buffer, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Captured, Varying};

    fn varying(components: u32) -> Varying {
        Varying {
            name: "v".to_owned(),
            emitted: "_uv".to_owned(),
            kind: 0x1406,
            components,
        }
    }

    #[test]
    fn the_bytes_of_a_vertex_at_each_binding_point() {
        let mut captured = Captured {
            varyings: vec![varying(4), varying(1), varying(9)],
            separate: false,
        };
        assert_eq!(captured.strides(), [56, 0, 0, 0]);
        captured.separate = true;
        assert_eq!(captured.strides(), [16, 4, 36, 0]);
        assert_eq!(Captured::default().strides(), [0; 4]);
    }
}
