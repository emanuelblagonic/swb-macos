//! Transform feedback (ADR 0181 section 4; OpenGL ES 3.0.6 §2.15, OpenGL
//! 4.1 §2.17): the driver writes the outputs of the vertex shader into
//! buffers.
//!
//! The layer does not rely on the driver for the limits of those writes
//! (Apple's OpenGL 4.1 has no robust buffer access, ADR 0179 section 5),
//! and desktop OpenGL drops what does not fit without an error where
//! OpenGL ES refuses the draw. So the layer keeps the state of every
//! capture itself:
//!
//! - A binding of a buffer to a point of a transform feedback object is
//!   recorded only. The driver gets the bindings when a capture begins:
//!   each point that the program writes, as a range that ends inside the
//!   buffer; the other points get no buffer. When the capture ends, the
//!   driver's points have no buffer again. Outside a capture the driver
//!   has no buffer bound for transform feedback.
//! - When a capture begins, the layer asks the driver what the program in
//!   use captures (`glGetTransformFeedbackVarying`) and computes the bytes
//!   of one vertex at each point, and the bytes that each point may take:
//!   the range of the binding, cut at the end of the buffer.
//! - Before a draw that captures, the layer computes the vertices that
//!   the draw writes. A draw that would write more than a point has room
//!   for is refused, also a draw of another primitive mode, a draw with
//!   indices, and a draw that reads one of the buffers that it writes
//!   (OpenGL ES 3.0.6 §2.15.2; desktop OpenGL allows some of these).
//! - While a buffer is in a capture, its storage cannot change
//!   (`glBufferData` is refused), the program cannot be linked again, and
//!   a deleted program lives until the capture ends. A buffer that is
//!   deleted ends the capture in the driver: the object stays active for
//!   the caller, but no draw can capture any more.
//! - A paused capture can end while another program, or none, is in use.
//!   Apple's drivers do not take that (the software renderer reads through
//!   a null pointer, the accelerated one keeps the capture), so the layer
//!   puts the program of the capture in use around the end. For that no
//!   program in use may be on its last reference: the driver gets the
//!   delete of a program only when it is not in use and in no capture.
//! - Without a program in use, a capture runs in the layer only and no
//!   draw can capture. The GPU process uses no program when the driver
//!   did not link the one that the page uses.
//!
//! On macOS each captured draw tells the bounds of draws that the bytes
//! of the buffers changed (`mac/bounds.rs`): a buffer with captured data
//! can be an element array buffer later.

use std::collections::HashMap;
use std::ffi::{CString, c_char};

use crate::Error;
use crate::consts::{
    GL_FLOAT, GL_INT, GL_LINES, GL_POINTS, GL_TRANSFORM_FEEDBACK_BUFFER, GL_TRIANGLES,
    GL_UNSIGNED_INT,
};
use crate::context::GlContext;
use crate::handles::{Buffer, Program, TransformFeedback};
use crate::images::{delete, generate};
use crate::loader::GlFunctions;

const GL_TRANSFORM_FEEDBACK: u32 = 0x8E22;
const GL_TRANSFORM_FEEDBACK_ACTIVE: u32 = 0x8E24;
const GL_TRANSFORM_FEEDBACK_VARYINGS: u32 = 0x8C83;
const GL_TRANSFORM_FEEDBACK_BUFFER_MODE: u32 = 0x8C7F;
const GL_INTERLEAVED_ATTRIBS: u32 = 0x8C8C;
const GL_SEPARATE_ATTRIBS: u32 = 0x8C8D;
const GL_CURRENT_PROGRAM: u32 = 0x8B8D;
const GL_LINK_STATUS: u32 = 0x8B82;

/// The binding points of a transform feedback object
/// (`MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS` of the subset).
pub const FEEDBACK_BUFFERS: usize = 4;
/// The most outputs that a program may capture.
const MAX_VARYINGS: usize = 64;

/// One binding point: the buffer (by name and serial; 0: none), the
/// offset, and the size of a range (`None`: to the end of the buffer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Point {
    name: u32,
    serial: u64,
    offset: u64,
    size: Option<u64>,
}

/// A capture that runs (between begin and end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Capture {
    mode: u32,
    paused: bool,
    /// The driver runs the capture. False once the capture can write
    /// nothing more: a point has no room for one vertex, a buffer was
    /// deleted, or the driver did not begin.
    in_driver: bool,
    /// The driver still runs it, and the layer ends it there when the
    /// object is bound the next time (a buffer of an object that was not
    /// bound was deleted).
    doomed: bool,
    /// The program that was in use at the begin.
    program: u32,
    /// The bytes of one vertex at each point (0: the program does not
    /// write the point).
    strides: [u64; FEEDBACK_BUFFERS],
    /// The bytes that each point may take.
    room: [u64; FEEDBACK_BUFFERS],
    /// The buffers of the points at the begin, by serial.
    serials: [u64; FEEDBACK_BUFFERS],
    /// The vertices written so far.
    written: u64,
}

/// A transform feedback object.
#[derive(Clone, Copy, Debug, Default)]
struct Object {
    points: [Point; FEEDBACK_BUFFERS],
    capture: Option<Capture>,
}

/// The transform feedback state of a context; see the module docs.
#[derive(Debug, Default)]
pub(crate) struct FeedbackShadow {
    /// The objects by name; 0 is the context's own object.
    objects: HashMap<u32, Object>,
    bound: u32,
    /// Programs whose delete waits: in use, or in a capture.
    waiting: Vec<u32>,
}

impl FeedbackShadow {
    fn current(&mut self) -> &mut Object {
        self.objects.entry(self.bound).or_default()
    }

    fn capture(&self) -> Option<&Capture> {
        self.objects.get(&self.bound)?.capture.as_ref()
    }

    /// True if the bound object captures and is not paused.
    pub(crate) fn capturing(&self) -> bool {
        self.capture().is_some_and(|capture| !capture.paused)
    }

    /// True if a capture of any object has the buffer `serial`.
    pub(crate) fn holds_buffer(&self, serial: u64) -> bool {
        serial != 0
            && self.objects.values().any(|object| {
                object
                    .capture
                    .is_some_and(|capture| capture.serials.contains(&serial))
            })
    }

    /// True if a capture of any object runs with `program`.
    fn holds_program(&self, program: u32) -> bool {
        self.objects
            .values()
            .any(|object| object.capture.is_some_and(|c| c.program == program))
    }

    /// Deletes the waiting programs that are not in use and in no capture.
    fn delete_waiting(&mut self, gl: &GlFunctions) {
        if self.waiting.is_empty() {
            return;
        }
        let used = program_in_use(gl);
        for program in std::mem::take(&mut self.waiting) {
            if program == used || self.holds_program(program) {
                self.waiting.push(program);
            } else {
                // SAFETY: a name from glCreateProgram that the caller gave
                // back.
                unsafe { (gl.delete_program)(program) };
            }
        }
    }
}

/// The components of a type that `glGetTransformFeedbackVarying` names
/// (OpenGL ES 3.0.6 Table 2.15); `None` for another type.
fn components(kind: u32) -> Option<u64> {
    Some(match kind {
        GL_FLOAT | GL_INT | GL_UNSIGNED_INT => 1,
        // FLOAT_VEC2, INT_VEC2, UNSIGNED_INT_VEC2.
        0x8B50 | 0x8B53 | 0x8DC6 => 2,
        0x8B51 | 0x8B54 | 0x8DC7 => 3,
        // The vectors of 4 and FLOAT_MAT2.
        0x8B52 | 0x8B55 | 0x8DC8 | 0x8B5A => 4,
        // FLOAT_MAT2x3 and FLOAT_MAT3x2.
        0x8B65 | 0x8B67 => 6,
        // FLOAT_MAT2x4 and FLOAT_MAT4x2.
        0x8B66 | 0x8B69 => 8,
        // FLOAT_MAT3.
        0x8B5B => 9,
        // FLOAT_MAT3x4 and FLOAT_MAT4x3.
        0x8B68 | 0x8B6A => 12,
        // FLOAT_MAT4.
        0x8B5C => 16,
        _ => return None,
    })
}

/// The vertices that a draw of `count` vertices and `instances` instances
/// captures in `mode`: whole primitives (OpenGL ES 3.0.6 §2.15.2).
fn captured(mode: u32, count: i32, instances: Option<i32>) -> Result<u64, Error> {
    let per = match mode {
        GL_POINTS => 1,
        GL_LINES => 2,
        GL_TRIANGLES => 3,
        _ => return Err(Error::Refused("transform feedback mode")),
    };
    let number = |v: i32| u64::try_from(v).map_err(|_| Error::Refused("a negative count"));
    let (count, instances) = (number(count)?, number(instances.unwrap_or(1))?);
    Ok((count / per * per).saturating_mul(instances))
}

/// True for a name that the layer gives to `glTransformFeedbackVaryings`:
/// an identifier, of the built-in names only the two outputs. Desktop
/// OpenGL has names that change where the values go (`gl_NextBuffer`,
/// `gl_SkipComponents1`) and takes array elements.
fn is_varying_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let identifier = bytes.first().is_some_and(|b| !b.is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_');
    let builtin = name.starts_with("gl_");
    identifier && (!builtin || matches!(name, "gl_Position" | "gl_PointSize"))
}

/// One integer of `glGetIntegerv`.
fn integer(gl: &GlFunctions, pname: u32) -> i32 {
    let mut value = 0;
    // SAFETY: the callers name queries that give one integer.
    unsafe { (gl.get_integerv)(pname, &raw mut value) };
    value
}

/// The program in use; 0 for none.
fn program_in_use(gl: &GlFunctions) -> u32 {
    u32::try_from(integer(gl, GL_CURRENT_PROGRAM)).unwrap_or(0)
}

/// One integer of `glGetProgramiv` of a program name of the driver.
fn program_integer(gl: &GlFunctions, program: u32, pname: u32) -> i32 {
    let mut value = 0;
    // SAFETY: the callers name queries that give one integer.
    unsafe { (gl.get_programiv)(program, pname, &raw mut value) };
    value
}

/// The bytes of one vertex at each binding point, for the linked program
/// `program`, as the driver reports its captured outputs.
fn strides(gl: &GlFunctions, program: u32) -> Result<[u64; FEEDBACK_BUFFERS], Error> {
    if program_integer(gl, program, GL_LINK_STATUS) != 1 {
        return Err(Error::Refused(
            "a capture with a program that is not linked",
        ));
    }
    let count =
        usize::try_from(program_integer(gl, program, GL_TRANSFORM_FEEDBACK_VARYINGS)).unwrap_or(0);
    let separate = match program_integer(gl, program, GL_TRANSFORM_FEEDBACK_BUFFER_MODE) as u32 {
        GL_INTERLEAVED_ATTRIBS => false,
        GL_SEPARATE_ATTRIBS => true,
        _ => return Err(Error::Refused("transform feedback buffer mode")),
    };
    if count == 0 || count > MAX_VARYINGS || (separate && count > FEEDBACK_BUFFERS) {
        return Err(Error::Refused("a capture with a program without outputs"));
    }
    let mut strides = [0u64; FEEDBACK_BUFFERS];
    for index in 0..count {
        let (mut length, mut size, mut kind) = (0i32, 0i32, 0u32);
        let mut name = [0 as c_char; 8];
        // SAFETY: an index below TRANSFORM_FEEDBACK_VARYINGS of a linked
        // program; the driver writes at most 8 bytes of the name with its
        // NUL, and one value into each of the other three.
        unsafe {
            (gl.get_transform_feedback_varying)(
                program,
                index as u32,
                name.len() as i32,
                &raw mut length,
                &raw mut size,
                &raw mut kind,
                name.as_mut_ptr(),
            );
        }
        let bytes = components(kind)
            .zip(u64::try_from(size).ok().filter(|&size| size > 0))
            .and_then(|(components, size)| components.checked_mul(size)?.checked_mul(4))
            .ok_or(Error::Refused("the type of a captured output"))?;
        let point = if separate { index } else { 0 };
        strides[point] = strides[point].saturating_add(bytes);
    }
    Ok(strides)
}

impl GlContext {
    /// `glGenTransformFeedbacks` of one name.
    pub fn create_transform_feedback(&self) -> Result<TransformFeedback, Error> {
        let gl = self.gl()?;
        let name = generate(gl.gen_transform_feedbacks)?;
        Ok(TransformFeedback::new(name, self.id))
    }

    /// `glDeleteTransformFeedbacks` of one object; refused while it
    /// captures. A deleted object that was bound leaves the context's own
    /// object bound.
    pub fn delete_transform_feedback(&self, feedback: TransformFeedback) -> Result<(), Error> {
        let name = feedback.into_name_in(self.id)?;
        let gl = self.gl()?;
        let mut shadow = self.feedback.borrow_mut();
        if shadow
            .objects
            .get(&name)
            .is_some_and(|o| o.capture.is_some())
        {
            return Err(Error::Refused("the delete of an object that captures"));
        }
        shadow.objects.remove(&name);
        if shadow.bound == name {
            bind_in_driver(gl, &mut shadow, 0);
        }
        delete(gl.delete_transform_feedbacks, name);
        Ok(())
    }

    /// `glBindTransformFeedback`; `None` is the context's own object.
    /// Refused while the bound object captures and is not paused.
    pub fn bind_transform_feedback(
        &self,
        feedback: Option<&TransformFeedback>,
    ) -> Result<(), Error> {
        let name = feedback.map_or(Ok(0), |f| f.name_in(self.id))?;
        let gl = self.gl()?;
        let mut shadow = self.feedback.borrow_mut();
        if shadow.capturing() {
            return Err(Error::Refused("a bind while the bound object captures"));
        }
        bind_in_driver(gl, &mut shadow, name);
        Ok(())
    }

    /// Records the buffer of the binding point `index` of the bound
    /// object (`glBindBufferBase` and `glBindBufferRange` with
    /// `TRANSFORM_FEEDBACK_BUFFER`); `range` is an offset and a size. The
    /// driver gets the binding when a capture begins. Refused while the
    /// object captures.
    pub fn bind_feedback_buffer(
        &self,
        index: u32,
        buffer: Option<&Buffer>,
        range: Option<[u64; 2]>,
    ) -> Result<(), Error> {
        let name = buffer.map_or(Ok(0), |b| b.name_in(self.id))?;
        if index as usize >= FEEDBACK_BUFFERS {
            return Err(Error::Refused("transform feedback binding point"));
        }
        if let Some([offset, size]) = range
            && (offset % 4 != 0 || size % 4 != 0 || size == 0)
        {
            return Err(Error::Refused("transform feedback range"));
        }
        let mut shadow = self.feedback.borrow_mut();
        let object = shadow.current();
        if object.capture.is_some() {
            return Err(Error::Refused("a binding while the object captures"));
        }
        object.points[index as usize] = if name == 0 {
            Point::default()
        } else {
            Point {
                name,
                serial: self.vertex.serial(name),
                offset: range.map_or(0, |[offset, _]| offset),
                size: range.map(|[_, size]| size),
            }
        };
        Ok(())
    }

    /// `glTransformFeedbackVaryings`: the outputs that the next link of
    /// `program` captures, each to its own binding point (`separate`) or
    /// all to the first.
    pub fn transform_feedback_varyings(
        &self,
        program: &Program,
        names: &[&str],
        separate: bool,
    ) -> Result<(), Error> {
        let program = program.name_in(self.id)?;
        let limit = if separate {
            FEEDBACK_BUFFERS
        } else {
            MAX_VARYINGS
        };
        if names.len() > limit || !names.iter().all(|name| is_varying_name(name)) {
            return Err(Error::Refused("the names of the captured outputs"));
        }
        let names: Vec<CString> = names
            .iter()
            .map(|name| CString::new(*name))
            .collect::<Result<_, _>>()
            .map_err(|_| Error::Refused("the names of the captured outputs"))?;
        let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
        let mode = if separate {
            GL_SEPARATE_ATTRIBS
        } else {
            GL_INTERLEAVED_ATTRIBS
        };
        let gl = self.gl()?;
        // SAFETY: `pointers` has `names.len()` pointers to strings with a
        // NUL at the end, which live until after the call; the driver
        // copies them.
        unsafe {
            (gl.transform_feedback_varyings)(
                program,
                pointers.len() as i32,
                pointers.as_ptr(),
                mode,
            );
        }
        Ok(())
    }

    /// `glBeginTransformFeedback` with the program in use: the driver
    /// gets the bindings of the points that the program writes, each cut
    /// at the end of its buffer. Refused while the object captures, with
    /// a program that is not linked or captures nothing, without a live
    /// buffer at a point that the program writes, and with one buffer at
    /// two of them. Without a program in use the capture runs in the
    /// layer only.
    pub fn begin_transform_feedback(&self, mode: u32) -> Result<(), Error> {
        if !matches!(mode, GL_POINTS | GL_LINES | GL_TRIANGLES) {
            return Err(Error::Refused("transform feedback mode"));
        }
        let gl = self.gl()?;
        let mut shadow = self.feedback.borrow_mut();
        let object = shadow.current();
        if object.capture.is_some() {
            return Err(Error::Refused("a begin while the object captures"));
        }
        let program = program_in_use(gl);
        let strides = if program == 0 {
            [0; FEEDBACK_BUFFERS]
        } else {
            strides(gl, program)?
        };
        let mut capture = Capture {
            mode,
            paused: false,
            in_driver: program != 0,
            doomed: false,
            program,
            strides,
            room: [0; FEEDBACK_BUFFERS],
            serials: [0; FEEDBACK_BUFFERS],
            written: 0,
        };
        for (index, point) in object.points.iter().enumerate() {
            if strides[index] == 0 {
                continue;
            }
            let live = point.serial != 0 && self.vertex.serial(point.name) == point.serial;
            if !live || capture.serials.contains(&point.serial) {
                return Err(Error::Refused("the buffers of a capture"));
            }
            let size = self.buffer_size(gl, point.name);
            let room = size.saturating_sub(point.offset);
            let room = point.size.map_or(room, |size| size.min(room));
            // Whole words only: a range of the driver is a multiple of 4.
            capture.room[index] = room / 4 * 4;
            capture.serials[index] = point.serial;
            // A point without room for one vertex: no draw can capture.
            capture.in_driver &= capture.room[index] >= strides[index];
        }
        if capture.in_driver {
            for (index, point) in object.points.iter().enumerate() {
                let used = strides[index] != 0;
                bind_point(gl, index, used.then_some((point, capture.room[index])))?;
            }
            // The driver must agree that nothing captures before, and that
            // it captures after.
            let idle = integer(gl, GL_TRANSFORM_FEEDBACK_ACTIVE) == 0;
            if idle {
                // SAFETY: one enum of the three modes.
                unsafe { (gl.begin_transform_feedback)(mode) };
            }
            if !idle || integer(gl, GL_TRANSFORM_FEEDBACK_ACTIVE) != 1 {
                log::warn!("the driver did not begin a transform feedback");
                unbind_points(gl);
                capture.in_driver = false;
            }
        }
        object.capture = Some(capture);
        Ok(())
    }

    /// `glEndTransformFeedback`; the driver's binding points have no
    /// buffer after it. Refused when the object does not capture.
    pub fn end_transform_feedback(&self) -> Result<(), Error> {
        let gl = self.gl()?;
        let mut shadow = self.feedback.borrow_mut();
        let Some(mut capture) = shadow.current().capture.take() else {
            return Err(Error::Refused("an end without a capture"));
        };
        end_in_driver(gl, &mut capture);
        shadow.delete_waiting(gl);
        Ok(())
    }

    /// `glPauseTransformFeedback`.
    pub fn pause_transform_feedback(&self) -> Result<(), Error> {
        let gl = self.gl()?;
        let mut shadow = self.feedback.borrow_mut();
        match &mut shadow.current().capture {
            Some(capture) if !capture.paused => {
                capture.paused = true;
                if capture.in_driver {
                    // SAFETY: no arguments; the driver captures.
                    unsafe { (gl.pause_transform_feedback)() };
                }
                Ok(())
            }
            _ => Err(Error::Refused("a pause without a capture that runs")),
        }
    }

    /// `glResumeTransformFeedback`; refused when the program in use is
    /// not the one of the begin (OpenGL ES 3.0.6 §2.15.2).
    pub fn resume_transform_feedback(&self) -> Result<(), Error> {
        let gl = self.gl()?;
        let mut shadow = self.feedback.borrow_mut();
        let program = program_in_use(gl);
        match &mut shadow.current().capture {
            Some(capture) if capture.paused && capture.program == program => {
                capture.paused = false;
                if capture.in_driver {
                    // SAFETY: no arguments; the driver's capture is paused.
                    unsafe { (gl.resume_transform_feedback)() };
                }
                Ok(())
            }
            _ => Err(Error::Refused("a resume without a paused capture")),
        }
    }

    /// Before `glUseProgram`: refused while the bound object captures and
    /// is not paused.
    pub(crate) fn feedback_allows_use_program(&self) -> Result<(), Error> {
        if self.feedback.borrow().capturing() {
            return Err(Error::Refused("a program change during a capture"));
        }
        Ok(())
    }

    /// Before `glLinkProgram`: refused while a capture runs with the
    /// program.
    pub(crate) fn feedback_allows_link(&self, program: u32) -> Result<(), Error> {
        if self.feedback.borrow().holds_program(program) {
            return Err(Error::Refused("a link of the program of a capture"));
        }
        Ok(())
    }

    /// `glDeleteProgram`, now or when the program is not in use and no
    /// capture runs with it any more.
    pub(crate) fn delete_program_or_wait(&self, gl: &GlFunctions, program: u32) {
        let mut shadow = self.feedback.borrow_mut();
        if !shadow.waiting.contains(&program) {
            shadow.waiting.push(program);
        }
        shadow.delete_waiting(gl);
    }

    /// After `glUseProgram`: the program that was in use can go, if its
    /// delete waited.
    pub(crate) fn delete_waiting_programs(&self, gl: &GlFunctions) {
        self.feedback.borrow_mut().delete_waiting(gl);
    }

    /// Before `glBufferData`: refused while a capture has the buffer
    /// `serial` (the room of the capture is that of its begin).
    pub(crate) fn feedback_allows_storage(&self, serial: u64) -> Result<(), Error> {
        if self.feedback.borrow().holds_buffer(serial) {
            return Err(Error::Refused("new storage for the buffer of a capture"));
        }
        Ok(())
    }

    /// Before `glDeleteBuffers` of the buffer `serial`: no binding point
    /// has it any more, and a capture that has it ends in the driver (now
    /// for the bound object, else when its object is bound again).
    pub(crate) fn feedback_buffer_deleted(&self, gl: &GlFunctions, serial: u64) {
        if serial == 0 {
            return;
        }
        let mut shadow = self.feedback.borrow_mut();
        let bound = shadow.bound;
        for (&name, object) in &mut shadow.objects {
            for point in &mut object.points {
                if point.serial == serial {
                    *point = Point::default();
                }
            }
            let Some(capture) = &mut object.capture else {
                continue;
            };
            if !capture.serials.contains(&serial) {
                continue;
            }
            if name == bound {
                end_in_driver(gl, capture);
            } else if capture.in_driver {
                capture.doomed = true;
            }
        }
    }

    /// Before a draw without indices: the vertices that the draw
    /// captures; `None` when the bound object does not capture or is
    /// paused. Refused: another mode than that of the begin, more
    /// vertices than a binding point has room for, and a draw that reads
    /// a buffer of the capture through an enabled attribute.
    pub(crate) fn feedback_draw(
        &self,
        mode: u32,
        count: i32,
        instances: Option<i32>,
    ) -> Result<Option<u64>, Error> {
        let shadow = self.feedback.borrow();
        let Some(capture) = shadow.capture().filter(|capture| !capture.paused) else {
            return Ok(None);
        };
        if mode != capture.mode {
            return Err(Error::Refused("a draw of another mode than the capture's"));
        }
        let vertices = captured(mode, count, instances)?;
        if vertices == 0 {
            return Ok(Some(0));
        }
        if !capture.in_driver || capture.doomed {
            return Err(Error::Refused("a draw into a capture that cannot write"));
        }
        let end = capture
            .written
            .checked_add(vertices)
            .ok_or(Error::Refused("the vertices of a capture"))?;
        for index in 0..FEEDBACK_BUFFERS {
            let stride = capture.strides[index];
            if stride == 0 {
                continue;
            }
            let fits = end
                .checked_mul(stride)
                .is_some_and(|bytes| bytes <= capture.room[index]);
            if !fits {
                return Err(Error::Refused("a draw that captures past its buffer"));
            }
            let serial = capture.serials[index];
            if self.vertex.reads(serial) || self.block_reads(serial) {
                return Err(Error::Refused(
                    "a draw that reads the buffer of its capture",
                ));
            }
        }
        Ok(Some(vertices))
    }

    /// True if the page has the buffer `serial` at a binding point of
    /// `UNIFORM_BUFFER`: a uniform block of the draw can read it (the
    /// values would be undefined, OpenGL ES 3.0.6 §2.15.2). The layer
    /// keeps these bindings on macOS only (`uniform_blocks.rs`); with
    /// another driver the browser side alone refuses such a draw, and the
    /// driver's robust buffer access keeps the read inside the buffer.
    fn block_reads(&self, serial: u64) -> bool {
        #[cfg(target_os = "macos")]
        let reads = serial != 0
            && self
                .vertex
                .uniform
                .page
                .iter()
                .any(|binding| binding.serial == serial);
        #[cfg(not(target_os = "macos"))]
        let reads = {
            let _ = serial;
            false
        };
        reads
    }

    /// After a draw that captured `vertices` vertices.
    pub(crate) fn feedback_drawn(&self, vertices: u64) {
        let mut shadow = self.feedback.borrow_mut();
        let Some(capture) = &mut shadow.current().capture else {
            return;
        };
        capture.written = capture.written.saturating_add(vertices);
        #[cfg(target_os = "macos")]
        for index in 0..FEEDBACK_BUFFERS {
            if capture.strides[index] != 0 {
                self.mac.bounds.borrow_mut().written(capture.serials[index]);
            }
        }
    }

    /// Before a draw with indices: refused while the bound object
    /// captures and is not paused (OpenGL ES 3.0.6 §2.15.2).
    pub(crate) fn feedback_allows_elements(&self) -> Result<(), Error> {
        if self.feedback.borrow().capturing() {
            return Err(Error::Refused("a draw with indices during a capture"));
        }
        Ok(())
    }
}

/// Binds the object `name` (0: the context's own) in the driver and in
/// the shadow, and ends its capture in the driver if a buffer of it was
/// deleted while another object was bound.
fn bind_in_driver(gl: &GlFunctions, shadow: &mut FeedbackShadow, name: u32) {
    // SAFETY: a name from glGenTransformFeedbacks that was not deleted, or
    // 0.
    unsafe { (gl.bind_transform_feedback)(GL_TRANSFORM_FEEDBACK, name) };
    shadow.bound = name;
    if let Some(capture) = &mut shadow.current().capture
        && capture.doomed
    {
        end_in_driver(gl, capture);
    }
}

/// Gives the driver the binding point `index` of the bound object: the
/// range of `room` bytes from the point's offset, or no buffer.
fn bind_point(gl: &GlFunctions, index: usize, point: Option<(&Point, u64)>) -> Result<(), Error> {
    let index = index as u32;
    match point {
        Some((point, room)) => {
            let number =
                |v: u64| isize::try_from(v).map_err(|_| Error::Refused("transform feedback range"));
            let (offset, size) = (number(point.offset)?, number(room)?);
            // SAFETY: a live buffer name (checked by the caller) and a
            // range inside the buffer with a size above 0.
            unsafe {
                (gl.bind_buffer_range)(
                    GL_TRANSFORM_FEEDBACK_BUFFER,
                    index,
                    point.name,
                    offset,
                    size,
                );
            }
        }
        // SAFETY: values only: no buffer.
        None => unsafe { (gl.bind_buffer_base)(GL_TRANSFORM_FEEDBACK_BUFFER, index, 0) },
    }
    // The generic binding point follows an indexed bind; the layer keeps
    // it without a buffer outside its calls (`pixel_buffers.rs`).
    // SAFETY: values only: no buffer.
    unsafe { (gl.bind_buffer)(GL_TRANSFORM_FEEDBACK_BUFFER, 0) };
    Ok(())
}

/// Takes the buffers from all binding points of the bound object.
fn unbind_points(gl: &GlFunctions) {
    for index in 0..FEEDBACK_BUFFERS {
        // SAFETY: values only: no buffer.
        unsafe { (gl.bind_buffer_base)(GL_TRANSFORM_FEEDBACK_BUFFER, index as u32, 0) };
    }
    // SAFETY: values only: no buffer.
    unsafe { (gl.bind_buffer)(GL_TRANSFORM_FEEDBACK_BUFFER, 0) };
}

/// Ends the capture of the bound object in the driver, if the driver
/// runs it, with the capture's program in use (module docs).
fn end_in_driver(gl: &GlFunctions, capture: &mut Capture) {
    if capture.in_driver {
        let used = program_in_use(gl);
        if used != capture.program {
            // Only a paused capture has another program beside it.
            // SAFETY: the program of a capture is linked and not deleted
            // before the capture ends; the driver's capture is paused.
            unsafe { (gl.use_program)(capture.program) };
        }
        // SAFETY: no arguments; the driver captures (or is paused).
        unsafe { (gl.end_transform_feedback)() };
        unbind_points(gl);
        if used != capture.program {
            // SAFETY: the driver never has the delete of a program in use
            // (`FeedbackShadow::delete_waiting`), so the name is alive;
            // 0 for none.
            unsafe { (gl.use_program)(used) };
        }
    }
    capture.in_driver = false;
    capture.doomed = false;
}

#[cfg(test)]
mod tests {
    use super::{Capture, FeedbackShadow, captured, components, is_varying_name};
    use crate::consts::{GL_LINES, GL_POINTS, GL_TRIANGLES};

    #[test]
    fn a_draw_captures_whole_primitives() {
        assert_eq!(captured(GL_POINTS, 5, None).expect("points"), 5);
        assert_eq!(captured(GL_LINES, 5, None).expect("lines"), 4);
        assert_eq!(captured(GL_TRIANGLES, 7, Some(2)).expect("triangles"), 12);
        assert_eq!(captured(GL_TRIANGLES, 2, Some(9)).expect("triangles"), 0);
        assert_eq!(captured(GL_POINTS, 9, Some(0)).expect("no instance"), 0);
        assert_eq!(
            captured(GL_POINTS, i32::MAX, Some(i32::MAX)).expect("many"),
            (i32::MAX as u64) * (i32::MAX as u64)
        );
        assert!(captured(GL_POINTS, -1, None).is_err());
        assert!(captured(GL_POINTS, 1, Some(-1)).is_err());
        assert!(captured(5, 3, None).is_err(), "TRIANGLE_STRIP");
    }

    #[test]
    fn the_types_of_captured_outputs() {
        assert_eq!(components(0x1406), Some(1));
        assert_eq!(components(0x8B52), Some(4));
        assert_eq!(components(0x8B5B), Some(9));
        assert_eq!(components(0x8B5C), Some(16));
        assert_eq!(components(0x8DC7), Some(3));
        assert_eq!(components(0x140A), None, "DOUBLE");
        assert_eq!(components(0), None);
    }

    #[test]
    fn names_for_the_driver() {
        for name in ["a", "_a1", "gl_Position", "gl_PointSize"] {
            assert!(is_varying_name(name), "{name}");
        }
        for name in [
            "",
            "1a",
            "a[0]",
            "a.b",
            "a b",
            "gl_NextBuffer",
            "gl_SkipComponents1",
            "gl_FragCoord",
            "a\0",
            "caf\u{e9}",
        ] {
            assert!(!is_varying_name(name), "{name:?}");
        }
    }

    #[test]
    fn the_shadow_knows_what_a_capture_holds() {
        let mut shadow = FeedbackShadow::default();
        assert!(!shadow.capturing());
        shadow.bound = 7;
        shadow.current().capture = Some(Capture {
            mode: GL_POINTS,
            paused: false,
            in_driver: true,
            doomed: false,
            program: 3,
            strides: [8, 0, 0, 0],
            room: [64, 0, 0, 0],
            serials: [5, 0, 0, 0],
            written: 0,
        });
        assert!(shadow.capturing());
        assert!(shadow.holds_buffer(5));
        assert!(!shadow.holds_buffer(0) && !shadow.holds_buffer(6));
        assert!(shadow.holds_program(3) && !shadow.holds_program(4));
        // Another object is bound: the capture still holds its buffer.
        shadow.bound = 0;
        assert!(!shadow.capturing());
        assert!(shadow.holds_buffer(5) && shadow.holds_program(3));
    }
}
