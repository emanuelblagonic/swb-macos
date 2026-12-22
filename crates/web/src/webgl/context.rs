//! The browser's side of one WebGL 2 context (ADR 0060 section 3): the
//! ids of its objects, the shadow of the state that the rules need, the
//! error flags, and the calls of M23 step 5a3a with the argument checks of
//! WebGL 2 (§4 to §6, and WebGL 1 §5 and §6 that it keeps) and of OpenGL ES
//! 3.0.6. A call that passes is recorded for the GPU process; one that
//! fails sets its error and records nothing.
//!
//! The order of the checks of a call, where a call can fail in several
//! ways, is Chromium's (measured: probe cases `state-calls` and
//! `buffer-calls` of `tools/probes/webgl-design.json`).
//!
//! The objects of the page are plain ids here ([`ObjectRef`]); the
//! bindings (`bindings.rs`) keep the script objects.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use swb_gpu_ipc::{
    AttribType, BlendFactor, BufferSource, BufferTarget, BufferUsage, CLEAR_BITS, Capability,
    Command, Data, ErrorCode, INLINE_DATA_MAX,
};

use super::drawing::{Attributes, SAMPLES};
use super::errors::ErrorFlags;
use super::limits::{
    LimitValue, Limits, MAX_COMBINED_TEXTURE_IMAGE_UNITS, MAX_DRAW_BUFFERS, MAX_SAMPLES,
    MAX_VERTEX_ATTRIBS,
};
use super::page::{ContextShared, PageGl, Report};

/// The kinds of WebGL objects that a context makes (`create*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ObjectKind {
    Buffer,
    Shader,
    Program,
    Texture,
    Framebuffer,
}

/// A WebGL object as a call gets it: the key of the context that made it
/// and its id there (0: an invalidated object, which no context has).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ObjectRef {
    pub(crate) context: u64,
    pub(crate) id: u32,
}

/// The most buffers of a context (ADR 0060 section 6).
pub(crate) const MAX_BUFFERS: usize = 65_536;

/// The largest data of one `bufferData` call: the transfer area of the
/// protocol (64 MiB). Larger data needs uploads in parts, which the
/// protocol of step 5a has no record for.
pub(crate) const MAX_BUFFER_DATA: u64 = swb_gpu_ipc::AREA_MAX;

// The names of `getParameter`, `getBufferParameter` and `getVertexAttrib`
// that this module answers itself.
const ARRAY_BUFFER: u32 = 0x8892;
const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
const COPY_READ_BUFFER: u32 = 0x8F36;
const COPY_WRITE_BUFFER: u32 = 0x8F37;
const TRANSFORM_FEEDBACK_BUFFER: u32 = 0x8C8E;
const UNIFORM_BUFFER: u32 = 0x8A11;
const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
const BUFFER_SIZE: u32 = 0x8764;
const BUFFER_USAGE: u32 = 0x8765;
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
const STATIC_DRAW: u32 = 0x88E4;
const CONSTANT_COLORS: [u32; 2] = [0x8001, 0x8002];
const CONSTANT_ALPHAS: [u32; 2] = [0x8003, 0x8004];

/// The WebGL buffer type of a buffer (WebGL 2 §6.1): set by its first
/// binding; an element array buffer never binds to another target that the
/// GPU writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BufferKind {
    Undefined,
    ElementArray,
    Other,
}

/// The shadow of a buffer.
#[derive(Debug)]
pub(super) struct BufferState {
    pub(super) kind: BufferKind,
    pub(super) size: u64,
    usage: u32,
    /// The block maxima of the indices, for the index checks of ADR 0060
    /// section 7; a write clears them.
    pub(super) index_blocks: super::draws::IndexBlocks,
    // The copy of an element array buffer's data (ADR 0060 section 7, for
    // the index checks of the draws in step 5a3b) is in
    // `ContextShared::copies`.
}

/// The shadow of a vertex attribute of the default vertex array.
#[derive(Clone, Copy, Debug)]
pub(super) struct Attrib {
    pub(super) enabled: bool,
    size: u8,
    kind: u32,
    normalized: bool,
    stride: u32,
    offset: u64,
    pub(super) buffer: Option<u32>,
}

impl Default for Attrib {
    fn default() -> Attrib {
        Attrib {
            enabled: false,
            size: 4,
            kind: FLOAT,
            normalized: false,
            stride: 0,
            offset: 0,
            buffer: None,
        }
    }
}

/// The state of the context that its rules and queries need.
#[derive(Debug)]
pub(super) struct Shadow {
    /// The enabled capabilities, a bit per [`Capability::ALL`] index.
    caps: u16,
    /// `BLEND_SRC_RGB`, `BLEND_DST_RGB`, `BLEND_SRC_ALPHA`, `BLEND_DST_ALPHA`.
    blend: [u32; 4],
    depth_mask: bool,
    viewport: [i32; 4],
    array_buffer: Option<u32>,
    /// The element array buffer of the default vertex array.
    pub(super) element_buffer: Option<u32>,
    pub(super) attribs: Vec<Attrib>,
    pub(super) buffers: HashMap<u32, BufferState>,
    /// Shaders and programs (`programs.rs`).
    pub(super) programs: super::programs::ShaderPrograms,
    /// Textures, texture units and the pixel store (`textures.rs`).
    pub(super) textures: super::textures::TextureUnits,
    /// Framebuffers and their bindings (`framebuffers.rs`).
    pub(super) framebuffers: super::framebuffers::FramebufferBindings,
}

impl Shadow {
    fn new(size: (u32, u32), attribs: u32, units: u32) -> Shadow {
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        Shadow {
            caps: cap_bit(Capability::Dither),
            blend: [1, 0, 1, 0],
            depth_mask: true,
            viewport: [0, 0, side(size.0), side(size.1)],
            array_buffer: None,
            element_buffer: None,
            attribs: vec![Attrib::default(); attribs as usize],
            buffers: HashMap::new(),
            programs: super::programs::ShaderPrograms::default(),
            textures: super::textures::TextureUnits::new(units),
            framebuffers: super::framebuffers::FramebufferBindings::default(),
        }
    }
}

fn cap_bit(cap: Capability) -> u16 {
    let index = Capability::ALL
        .iter()
        .position(|&c| c == cap)
        .expect("every capability is in Capability::ALL");
    1 << index
}

/// The answer of a query (`getParameter` and the others), for the bindings
/// to convert.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Param {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(&'static str),
    Int32Array(Vec<i32>),
    Float32Array(Vec<f32>),
    Uint32Array(Vec<u32>),
    Bools(Vec<bool>),
    /// A WebGL object of this context.
    Object(ObjectKind, u32),
}

/// What `bufferData` gets as its data (the bindings convert the overloads).
#[derive(Clone, Copy, Debug)]
pub(crate) enum BufferInput<'a> {
    /// `bufferData(target, size, usage)`.
    Size(i64),
    /// The bytes of the data (a range of a view).
    Bytes(&'a [u8]),
    /// `null` (WebGL 1 §5.14.5: `INVALID_VALUE`).
    Null,
    /// A `srcOffset` or `length` past the end of the view (WebGL 2
    /// §5.14.5: `INVALID_VALUE`).
    OutOfRange,
}

/// The browser's side of a context.
pub(crate) struct Context {
    pub(crate) shared: Rc<ContextShared>,
    pub(crate) page: Rc<PageGl>,
    pub(crate) attributes: Attributes,
    pub(crate) limits: Limits,
    /// The drawing buffer's size and its size at creation (`SCISSOR_BOX`).
    size: (u32, u32),
    initial_size: (u32, u32),
    errors: ErrorFlags,
    /// The context saw its loss and dropped its shadow.
    seen_loss: bool,
    pub(super) shadow: Shadow,
    next_id: HashMap<ObjectKind, u32>,
    /// The members that logged their warning (not done).
    pub(super) warned: HashSet<&'static str>,
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("key", &self.shared.key)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        self.page.release(&self.shared);
    }
}

impl Context {
    /// A new context with a drawing buffer of `size` whose memory the page
    /// was charged already.
    pub(crate) fn new(
        shared: Rc<ContextShared>,
        page: Rc<PageGl>,
        attributes: Attributes,
        limits: Limits,
        size: (u32, u32),
    ) -> Context {
        let attribs = limits
            .count(MAX_VERTEX_ATTRIBS)
            .min(swb_gpu_ipc::MAX_VERTEX_ATTRIBS);
        let units = limits
            .count(MAX_COMBINED_TEXTURE_IMAGE_UNITS)
            .min(swb_gpu_ipc::MAX_TEXTURE_UNITS);
        Context {
            shadow: Shadow::new(size, attribs, units),
            shared,
            page,
            attributes,
            limits,
            size,
            initial_size: size,
            errors: ErrorFlags::default(),
            seen_loss: false,
            next_id: HashMap::new(),
            warned: HashSet::new(),
        }
    }

    /// The key of the context.
    pub(crate) fn key(&self) -> u64 {
        self.shared.key
    }

    /// The drawing buffer's size.
    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// True while the context is not lost. A context that sees its loss
    /// for the first time drops its shadow (its objects are invalid) and
    /// makes `getError` return `CONTEXT_LOST_WEBGL` once.
    pub(crate) fn live(&mut self) -> bool {
        if !self.shared.lost.get() {
            return true;
        }
        if !self.seen_loss {
            self.seen_loss = true;
            self.errors.lost();
            let attribs = self.shadow.attribs.len() as u32;
            let units = self.shadow.textures.units.len() as u32;
            self.shadow = Shadow::new(self.size, attribs, units);
        }
        false
    }

    /// Sets the flag of `code`.
    pub(crate) fn error(&mut self, code: ErrorCode) {
        self.errors.set(code);
    }

    /// Applies what the GPU process reported since the context's last call
    /// (ADR 0060 section 3): the driver's errors join the flags, and a
    /// program that the driver rejected counts as not linked.
    pub(crate) fn apply_reports(&mut self) {
        if self.shared.reports.borrow().is_empty() {
            return;
        }
        let reports = std::mem::take(&mut *self.shared.reports.borrow_mut());
        for report in reports {
            match report {
                Report::Errors(codes) => {
                    // The GPU process logged them with their commands.
                    for code in codes {
                        self.error(code);
                    }
                }
                Report::ProgramFailed {
                    program,
                    shader_log,
                    link_log,
                } => self.program_failed(program, &shader_log, &link_log),
            }
        }
    }

    /// Records `command`; a sink that fails loses the context. A clear or a
    /// draw into the drawing buffer makes the next present show it (WebGL 1
    /// §2.2).
    pub(super) fn record(&mut self, command: &Command<'_>) {
        let result = match self.page.sink.try_borrow_mut() {
            Ok(mut sink) => sink.record(self.shared.id, command),
            Err(_) => Err(swb_gpu_ipc::HostError::ProcessEnded),
        };
        match result {
            Ok(()) => {
                self.page.dirty.set(true);
                let draws = matches!(
                    command,
                    Command::Clear { .. }
                        | Command::DrawArrays { .. }
                        | Command::DrawElements { .. }
                );
                if draws && self.shadow.framebuffers.draw.is_none() {
                    self.shared.mark_drawn();
                }
            }
            Err(error) => {
                log::warn!("WebGL: a record failed ({error}): the context is lost");
                self.page.lose_restorable(&self.shared);
                self.live();
            }
        }
    }

    /// The data of a record: inline up to 64 KiB, else through the
    /// transfer area. `None` (the context is lost) if the sink fails.
    pub(super) fn data(&mut self, bytes: &[u8]) -> Option<Data<'static>> {
        let result = match self.page.sink.try_borrow_mut() {
            Ok(mut sink) => sink.transfer(bytes),
            Err(_) => Err(swb_gpu_ipc::HostError::ProcessEnded),
        };
        match result {
            Ok(data) => Some(data),
            Err(error) => {
                log::warn!("WebGL: a transfer failed ({error}): the context is lost");
                self.page.lose_restorable(&self.shared);
                self.live();
                None
            }
        }
    }

    /// The rule for a member that is not done (ADR 0060 section 10): a
    /// warning once per context and member, `INVALID_OPERATION`. Nothing
    /// on a lost context.
    pub(crate) fn not_done(&mut self, member: &'static str) {
        if !self.live() {
            return;
        }
        self.warn_once(member);
        self.error(ErrorCode::InvalidOperation);
    }

    /// The warning of a member that swb does not support, once per context
    /// and member.
    pub(crate) fn warn_once(&mut self, member: &'static str) {
        if self.warned.insert(member) {
            log::warn!("WebGL2RenderingContext.{member} is not supported by swb");
        }
    }

    /// `getError`.
    pub(crate) fn get_error(&mut self) -> u32 {
        self.live();
        self.errors.take()
    }

    /// The id of an object argument of this context, or `INVALID_OPERATION`
    /// for an object of another context or an invalidated one (WebGL 1
    /// §5.14, "object validation").
    pub(super) fn own(&mut self, object: ObjectRef) -> Option<u32> {
        if object.context != self.shared.key || object.id == 0 {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(object.id)
    }

    /// A new id of `kind`, counted up and never reused; `None` past the
    /// cap of the kind (then `OUT_OF_MEMORY` and an invalidated object).
    pub(super) fn new_id(&mut self, kind: ObjectKind, live: usize, cap: usize) -> Option<u32> {
        let next = self.next_id.entry(kind).or_insert(1);
        if live >= cap || *next == u32::MAX {
            if self.warned.insert("object cap") {
                log::warn!(
                    "WebGL: a context has {cap} objects of a kind (or used every id): OUT_OF_MEMORY"
                );
            }
            self.errors.set(ErrorCode::OutOfMemory);
            return None;
        }
        let id = *next;
        *next += 1;
        Some(id)
    }

    // ----- State -----

    /// `enable` and `disable` (OpenGL ES 3.0.6 §2.16 and WebGL 2's list).
    pub(crate) fn set_capability(&mut self, cap: u32, on: bool) {
        if !self.live() {
            return;
        }
        let Some(capability) = Capability::from_gl(cap) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        if on {
            self.shadow.caps |= cap_bit(capability);
            self.record(&Command::Enable { capability });
        } else {
            self.shadow.caps &= !cap_bit(capability);
            self.record(&Command::Disable { capability });
        }
    }

    /// `isEnabled`.
    pub(crate) fn is_enabled(&mut self, cap: u32) -> bool {
        if !self.live() {
            return false;
        }
        if let Some(capability) = Capability::from_gl(cap) {
            return self.shadow.caps & cap_bit(capability) != 0;
        }
        self.error(ErrorCode::InvalidEnum);
        false
    }

    /// `blendFunc`: both factors in Table 4.2 of OpenGL ES 3.0.6; a
    /// constant color with a constant alpha is `INVALID_OPERATION` (WebGL 1
    /// §6.13).
    pub(crate) fn blend_func(&mut self, source: u32, destination: u32) {
        if !self.live() {
            return;
        }
        let (Some(s), Some(d)) = (
            BlendFactor::from_gl(source),
            BlendFactor::from_gl(destination),
        ) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let mixed = |a: u32, b: u32| CONSTANT_COLORS.contains(&a) && CONSTANT_ALPHAS.contains(&b);
        if mixed(source, destination) || mixed(destination, source) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.shadow.blend = [source, destination, source, destination];
        self.record(&Command::BlendFunc {
            source: s,
            destination: d,
        });
    }

    /// `depthMask`.
    pub(crate) fn depth_mask(&mut self, write: bool) {
        if !self.live() {
            return;
        }
        self.shadow.depth_mask = write;
        self.record(&Command::DepthMask { write });
    }

    /// `viewport`: a negative side is `INVALID_VALUE`; the sides are kept
    /// as given and clamped to `MAX_VIEWPORT_DIMS` when read and drawn
    /// (OpenGL ES 3.0.6 §2.12.1).
    pub(crate) fn viewport(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if !self.live() {
            return;
        }
        if width < 0 || height < 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        self.shadow.viewport = [x, y, width, height];
        let [w, h] = self.clamped_viewport_size();
        self.record(&Command::Viewport {
            x,
            y,
            width: w,
            height: h,
        });
    }

    fn clamped_viewport_size(&self) -> [u32; 2] {
        let max = self.limits.viewport_dims();
        let [_, _, w, h] = self.shadow.viewport;
        [w.unsigned_abs().min(max[0]), h.unsigned_abs().min(max[1])]
    }

    /// `clear`: bits other than the three buffers are `INVALID_VALUE`; an
    /// incomplete draw framebuffer is `INVALID_FRAMEBUFFER_OPERATION`
    /// (OpenGL ES 3.0.6 §4.4.4.4).
    pub(crate) fn clear(&mut self, mask: u32) {
        if !self.live() {
            return;
        }
        if mask & !CLEAR_BITS != 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        if !self.draw_framebuffer_complete() {
            self.error(ErrorCode::InvalidFramebufferOperation);
            return;
        }
        if mask != 0 {
            self.record(&Command::Clear { mask });
        }
    }

    // ----- Buffers -----

    /// `createBuffer`: the id, or `None` for an invalidated object (a lost
    /// context, the cap).
    pub(crate) fn create_buffer(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let id = self.new_id(ObjectKind::Buffer, self.shadow.buffers.len(), MAX_BUFFERS)?;
        self.shadow.buffers.insert(
            id,
            BufferState {
                kind: BufferKind::Undefined,
                size: 0,
                usage: STATIC_DRAW,
                index_blocks: super::draws::IndexBlocks::default(),
            },
        );
        self.record(&Command::CreateBuffer { buffer: id });
        Some(id)
    }

    /// `isBuffer`: a buffer of this context that exists and was bound once
    /// (WebGL 1 §5.14.5); no error for another context's buffer.
    pub(crate) fn is_buffer(&mut self, buffer: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        buffer.is_some_and(|b| {
            b.context == self.shared.key
                && self
                    .shadow
                    .buffers
                    .get(&b.id)
                    .is_some_and(|s| s.kind != BufferKind::Undefined)
        })
    }

    /// `deleteBuffer`: unbinds the buffer from the bindings of the context
    /// and of the default vertex array (OpenGL ES 3.0.6 §2.10.1 and D.1.2);
    /// a deleted buffer is no error.
    pub(crate) fn delete_buffer(&mut self, buffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(buffer) = buffer else { return };
        let Some(id) = self.own(buffer) else { return };
        let Some(state) = self.shadow.buffers.remove(&id) else {
            return;
        };
        let copy = self
            .shared
            .copies
            .borrow_mut()
            .remove(&id)
            .map_or(0, |d| d.len() as u64);
        self.page
            .refund(&self.shared, state.size + copy, state.size);
        let shadow = &mut self.shadow;
        for binding in [&mut shadow.array_buffer, &mut shadow.element_buffer] {
            if *binding == Some(id) {
                *binding = None;
            }
        }
        for attrib in &mut shadow.attribs {
            if attrib.buffer == Some(id) {
                attrib.buffer = None;
            }
        }
        self.record(&Command::DeleteBuffer { buffer: id });
    }

    /// The protocol's target of a WebGL 2 buffer target: `Err(true)` for
    /// another valid target (no step 5a record), `Err(false)` for an
    /// invalid one.
    fn buffer_target(target: u32) -> Result<BufferTarget, bool> {
        match target {
            ARRAY_BUFFER => Ok(BufferTarget::Array),
            ELEMENT_ARRAY_BUFFER => Ok(BufferTarget::ElementArray),
            COPY_READ_BUFFER
            | COPY_WRITE_BUFFER
            | TRANSFORM_FEEDBACK_BUFFER
            | UNIFORM_BUFFER
            | PIXEL_PACK_BUFFER
            | PIXEL_UNPACK_BUFFER => Err(true),
            _ => Err(false),
        }
    }

    /// The buffer bound to a valid target (the other targets have none in
    /// step 5a).
    fn bound(&self, target: Result<BufferTarget, bool>) -> Option<u32> {
        match target {
            Ok(BufferTarget::Array) => self.shadow.array_buffer,
            Ok(BufferTarget::ElementArray) => self.shadow.element_buffer,
            Err(_) => None,
        }
    }

    /// `bindBuffer` (WebGL 2 §5.14.5 and §6.1). The other targets of WebGL
    /// 2 (copy, uniform, transform feedback and pixel buffers) have no
    /// record in step 5a: binding `null` there changes nothing, binding a
    /// buffer is a member that is not done.
    pub(crate) fn bind_buffer(&mut self, target: u32, buffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let kind = match Self::buffer_target(target) {
            Ok(kind) => kind,
            Err(false) => {
                self.error(ErrorCode::InvalidEnum);
                return;
            }
            Err(true) if buffer.is_none() => return,
            Err(true) => {
                self.not_done(not_done_target(target));
                return;
            }
        };
        let id = match buffer {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let Some(state) = self.shadow.buffers.get_mut(&id) else {
                    // A deleted buffer (WebGL 2 §6.1).
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                let wanted = match kind {
                    BufferTarget::ElementArray => BufferKind::ElementArray,
                    BufferTarget::Array => BufferKind::Other,
                };
                if state.kind != BufferKind::Undefined && state.kind != wanted {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                if state.kind == BufferKind::Undefined {
                    state.kind = wanted;
                    if wanted == BufferKind::ElementArray {
                        self.shared.copies.borrow_mut().insert(id, Vec::new());
                    }
                }
                Some(id)
            }
        };
        match kind {
            BufferTarget::Array => self.shadow.array_buffer = id,
            BufferTarget::ElementArray => self.shadow.element_buffer = id,
        }
        self.record(&Command::BindBuffer {
            target: kind,
            buffer: id,
        });
    }

    /// `bufferData`, all overloads (WebGL 2 §5.14.5, OpenGL ES 3.0.6
    /// §2.10.2): the checks in Chromium's order (target, bound buffer,
    /// usage, size, data), then the memory limits.
    pub(crate) fn buffer_data(&mut self, target: u32, input: BufferInput<'_>, usage: u32) {
        if !self.live() {
            return;
        }
        let target_kind = Self::buffer_target(target);
        if target_kind == Err(false) {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let Some(id) = self.bound(target_kind) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let Ok(kind) = target_kind else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let Some(usage_kind) = BufferUsage::from_gl(usage) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let (size, bytes) = match input {
            BufferInput::Size(size) => {
                let Ok(size) = u64::try_from(size) else {
                    self.error(ErrorCode::InvalidValue);
                    return;
                };
                (size, None)
            }
            BufferInput::Bytes(bytes) => (bytes.len() as u64, Some(bytes)),
            BufferInput::Null | BufferInput::OutOfRange => {
                self.error(ErrorCode::InvalidValue);
                return;
            }
        };
        let Some(state) = self.shadow.buffers.get(&id) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let element = state.kind == BufferKind::ElementArray;
        let old_copy = self
            .shared
            .copies
            .borrow()
            .get(&id)
            .map_or(0, |d| d.len() as u64);
        let old_page = state.size + old_copy;
        let old_host = state.size;
        let new_page = if element { size * 2 } else { size };
        // The protocol's limits: a zero-filled buffer up to 2^31-1 bytes,
        // data up to the transfer area.
        let too_big = size > i32::MAX as u64 || (bytes.is_some() && size > MAX_BUFFER_DATA);
        // Charge the growth first and refund the shrinkage after: a failed
        // charge leaves the accounting as it was.
        let grow = (
            new_page.saturating_sub(old_page),
            size.saturating_sub(old_host),
        );
        if too_big || !self.page.charge(&self.shared, grow.0, grow.1) {
            if too_big && self.warned.insert("bufferData size") {
                log::warn!(
                    "WebGL: bufferData of {size} bytes is over what swb uploads at once: OUT_OF_MEMORY"
                );
            }
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        let source = match bytes {
            None => BufferSource::Zeroed(size),
            Some(bytes) if bytes.len() <= INLINE_DATA_MAX => {
                BufferSource::Data(Data::Inline(bytes))
            }
            Some(bytes) => match self.data(bytes) {
                Some(data) => BufferSource::Data(data),
                None => return,
            },
        };
        self.page.refund(
            &self.shared,
            old_page.saturating_sub(new_page),
            old_host.saturating_sub(size),
        );
        self.record(&Command::BufferData {
            target: kind,
            source,
            usage: usage_kind,
        });
        if self.shared.lost.get() {
            return;
        }
        if let Some(state) = self.shadow.buffers.get_mut(&id) {
            state.size = size;
            state.usage = usage;
            state.index_blocks.clear();
            if element {
                self.shared.copies.borrow_mut().insert(
                    id,
                    match bytes {
                        Some(bytes) => bytes.to_vec(),
                        None => vec![0; usize::try_from(size).unwrap_or(0)],
                    },
                );
            }
        }
    }

    /// `getBufferParameter`: `null` with `INVALID_ENUM` for a bad target or
    /// name; 0 with `INVALID_OPERATION` when no buffer is bound (Chromium,
    /// measured).
    pub(crate) fn buffer_parameter(&mut self, target: u32, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let target_kind = Self::buffer_target(target);
        if target_kind == Err(false) || !matches!(pname, BUFFER_SIZE | BUFFER_USAGE) {
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        }
        let Some(state) = self
            .bound(target_kind)
            .and_then(|id| self.shadow.buffers.get(&id))
        else {
            self.error(ErrorCode::InvalidOperation);
            return Param::Int(0);
        };
        if pname == BUFFER_SIZE {
            Param::Int(i64::try_from(state.size).unwrap_or(i64::MAX))
        } else {
            Param::Int(i64::from(state.usage))
        }
    }

    /// The copy of the data of an element array buffer (for the draws of
    /// step 5a3b).
    #[cfg(test)]
    pub(crate) fn element_data(&self, id: u32) -> Option<Vec<u8>> {
        self.shared.copies.borrow().get(&id).cloned()
    }

    // ----- Vertex attributes -----

    fn attrib_index(&mut self, index: u32) -> Option<usize> {
        let index = usize::try_from(index)
            .ok()
            .filter(|&i| i < self.shadow.attribs.len());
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
        if let Some(attrib) = self.shadow.attribs.get_mut(i) {
            attrib.enabled = on;
        }
        self.record(&if on {
            Command::EnableVertexAttribArray { index }
        } else {
            Command::DisableVertexAttribArray { index }
        });
    }

    /// `vertexAttribPointer` (WebGL 2 §5.14.10, WebGL 1 §6.3, §6.6, §6.9,
    /// OpenGL ES 3.0.6 §2.9.6), the checks in Chromium's order: the index,
    /// the type, the size, the stride (at most 255) and the offset, a
    /// packed type with a size other than 4, the alignment of the offset
    /// and the stride to the type's size, a non-zero offset without an
    /// `ARRAY_BUFFER`, an offset over 2^31-1.
    ///
    /// Without an `ARRAY_BUFFER` (offset 0) the attribute gets no buffer:
    /// the shadow changes and nothing is recorded (the GPU process's safe
    /// layer takes no pointer without a buffer); a draw with the attribute
    /// enabled is `INVALID_OPERATION` in the browser (step 5a3b).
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
    ) {
        if !self.live() {
            return;
        }
        let Some(i) = self.attrib_index(index) else {
            return;
        };
        let Some(attrib_type) = AttribType::from_gl(kind) else {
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
        if let Some(attrib) = self.shadow.attribs.get_mut(i) {
            *attrib = Attrib {
                enabled: attrib.enabled,
                size,
                kind,
                normalized,
                stride,
                offset,
                buffer,
            };
        }
        if buffer.is_some() {
            self.record(&Command::VertexAttribPointer {
                index,
                size,
                kind: attrib_type,
                normalized,
                stride,
                offset: u32::try_from(offset).unwrap_or(0),
            });
        }
    }

    /// `getVertexAttrib` for what step 5a3a keeps: `null` with
    /// `INVALID_VALUE` for a bad index, with `INVALID_ENUM` for another name
    /// (also `VERTEX_ATTRIB_ARRAY_POINTER`).
    pub(crate) fn vertex_attrib(&mut self, index: u32, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(i) = self.attrib_index(index) else {
            return Param::Null;
        };
        let Some(&a) = self.shadow.attribs.get(i) else {
            return Param::Null;
        };
        match pname {
            VERTEX_ATTRIB_ARRAY_ENABLED => Param::Bool(a.enabled),
            VERTEX_ATTRIB_ARRAY_SIZE => Param::Int(i64::from(a.size)),
            VERTEX_ATTRIB_ARRAY_STRIDE => Param::Int(i64::from(a.stride)),
            VERTEX_ATTRIB_ARRAY_TYPE => Param::Int(i64::from(a.kind)),
            VERTEX_ATTRIB_ARRAY_NORMALIZED => Param::Bool(a.normalized),
            VERTEX_ATTRIB_ARRAY_INTEGER => Param::Bool(false),
            VERTEX_ATTRIB_ARRAY_DIVISOR => Param::Int(0),
            VERTEX_ATTRIB_ARRAY_BUFFER_BINDING => a
                .buffer
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Buffer, id)),
            // `vertexAttrib*` is not done in step 5a3a: the default.
            CURRENT_VERTEX_ATTRIB => Param::Float32Array(vec![0.0, 0.0, 0.0, 1.0]),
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
            .attribs
            .get(i)
            .map_or(0, |a| i64::try_from(a.offset).unwrap_or(0))
    }

    // ----- Size -----

    /// The canvas got a new size: the drawing buffer gets the size of the
    /// rules of `drawing.rs`, its old buffers count as free (ADR 0060
    /// section 4). The viewport does not change (WebGL 1 §2.3).
    pub(crate) fn resize(&mut self, canvas: (u32, u32)) {
        if !self.live() {
            return;
        }
        let per_pixel = self.attributes.bytes_per_pixel();
        let old = self.drawing_bytes();
        let budget = self.page.available().saturating_add(old);
        let Some(size) = super::drawing::drawing_buffer_size(
            canvas,
            self.limits.viewport_dims(),
            per_pixel,
            budget,
        ) else {
            return;
        };
        if size == self.size {
            return;
        }
        let new = u64::from(size.0) * u64::from(size.1) * per_pixel;
        self.page.refund(&self.shared, old, old);
        if !self.page.charge(&self.shared, new, new) {
            let _ = self.page.charge(&self.shared, old, old);
            return;
        }
        self.size = size;
        let result = match self.page.sink.try_borrow_mut() {
            Ok(mut sink) => sink.resize(self.shared.id, size.0, size.1),
            Err(_) => Err(swb_gpu_ipc::HostError::ProcessEnded),
        };
        if let Err(error) = result {
            log::warn!("WebGL: a resize failed ({error}): the context is lost");
            self.page.lose_restorable(&self.shared);
            self.live();
            return;
        }
        // A present of the old size is no longer read; the new, cleared
        // buffer is shown at the next one.
        self.shared.size.set(size);
        self.shared.presented.set(None);
        super::present::canvas_resized(&self.shared);
        self.shared.drew.set(false);
        self.shared.mark_drawn();
    }

    /// The bytes of the drawing buffer.
    fn drawing_bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * self.attributes.bytes_per_pixel()
    }

    // ----- getParameter -----

    /// `getParameter` (WebGL 1 §5.14.3 and WebGL 2 §5.14.3): the state of
    /// this module, the limits, and the defaults of the state that only
    /// calls that are not done yet would change. `INVALID_ENUM` and `null`
    /// for another name.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per group of names of the table"
    )]
    pub(crate) fn parameter(&mut self, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        if let Some(limit) = self.limits.get(pname) {
            return match limit {
                LimitValue::Int(v) => Param::Int(v),
                LimitValue::Float(v) => Param::Float(v),
                LimitValue::IntPair(v) => Param::Int32Array(
                    v.iter()
                        .map(|&x| i32::try_from(x).unwrap_or(i32::MAX))
                        .collect(),
                ),
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "the ranges are small numbers, exact in f32"
                )]
                LimitValue::FloatPair(v) => {
                    Param::Float32Array(v.iter().map(|&x| x as f32).collect())
                }
            };
        }
        if let Some(capability) = Capability::from_gl(pname) {
            return Param::Bool(self.shadow.caps & cap_bit(capability) != 0);
        }
        let attrs = self.attributes;
        let samples = if attrs.antialias {
            i64::from(SAMPLES).min(self.limits.int(MAX_SAMPLES))
        } else {
            0
        };
        let int = |v: u32| Param::Int(i64::from(v));
        let bits = |on: bool, n: i64| Param::Int(if on { n } else { 0 });
        let buffer =
            |id: Option<u32>| id.map_or(Param::Null, |id| Param::Object(ObjectKind::Buffer, id));
        let draw_buffers = self.limits.count(MAX_DRAW_BUFFERS);
        if let Some(param) = self
            .texture_parameter(pname)
            .or_else(|| self.framebuffer_parameter(pname, draw_buffers))
        {
            return param;
        }
        match pname {
            // The strings (ADR 0060 section 10).
            0x1F00 => Param::Text("WebKit"),
            0x1F01 => Param::Text("WebKit WebGL"),
            0x1F02 => Param::Text("WebGL 2.0 (OpenGL ES 3.0 swb)"),
            0x8B8C => Param::Text("WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 swb)"),
            // The state of this module.
            0x80C8..=0x80CB => {
                let i = match pname {
                    0x80C9 => 0, // BLEND_SRC_RGB
                    0x80C8 => 1, // BLEND_DST_RGB
                    0x80CB => 2, // BLEND_SRC_ALPHA
                    _ => 3,      // BLEND_DST_ALPHA
                };
                int(self.shadow.blend[i])
            }
            0x0B72 => Param::Bool(self.shadow.depth_mask), // DEPTH_WRITEMASK
            0x0BA2 => {
                // VIEWPORT
                let [left, bottom, _, _] = self.shadow.viewport;
                let [width, height] = self.clamped_viewport_size();
                let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
                Param::Int32Array(vec![left, bottom, side(width), side(height)])
            }
            0x8894 => buffer(self.shadow.array_buffer), // ARRAY_BUFFER_BINDING
            0x8895 => buffer(self.shadow.element_buffer), // ELEMENT_ARRAY_BUFFER_BINDING
            // The drawing buffer (WebGL 1 §2.2, the attributes).
            0x0D52..=0x0D54 => Param::Int(8), // RED_BITS, GREEN_BITS, BLUE_BITS
            0x0D55 => bits(attrs.alpha, 8),   // ALPHA_BITS
            0x0D56 => bits(attrs.depth, 24),  // DEPTH_BITS
            0x0D57 => bits(attrs.stencil, 8), // STENCIL_BITS
            0x80A8 => bits(attrs.antialias, 1), // SAMPLE_BUFFERS
            0x80A9 => Param::Int(samples),    // SAMPLES
            0x0C10 => {
                // SCISSOR_BOX: the drawing buffer at creation.
                let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
                Param::Int32Array(vec![
                    0,
                    0,
                    side(self.initial_size.0),
                    side(self.initial_size.1),
                ])
            }
            0x8B8D => self
                .shadow
                .programs
                .current
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Program, id)), // CURRENT_PROGRAM
            0x0B45 => int(0x0405), // CULL_FACE_MODE: BACK
            // The defaults of the state of members that are not done.
            0x8005 | 0x0C22 => Param::Float32Array(vec![0.0; 4]), // BLEND_COLOR, COLOR_CLEAR_VALUE
            0x8009 | 0x883D => int(0x8006), // BLEND_EQUATION_RGB, _ALPHA: FUNC_ADD
            0x0C23 => Param::Bools(vec![true; 4]), // COLOR_WRITEMASK
            0x86A3 => Param::Uint32Array(Vec::new()), // COMPRESSED_TEXTURE_FORMATS
            0x0B73 | 0x0B21 | 0x80AA => Param::Float(1.0), // DEPTH_CLEAR_VALUE, LINE_WIDTH, SAMPLE_COVERAGE_VALUE
            0x0B74 => int(0x0201),                         // DEPTH_FUNC: LESS
            0x0B70 => Param::Float32Array(vec![0.0, 1.0]), // DEPTH_RANGE
            0x0B46 => int(0x0901),                         // FRONT_FACE: CCW
            0x8192 | 0x8B8B => int(0x1100),                // the hints: DONT_CARE
            0x8B9B => int(0x1908),                         // IMPLEMENTATION_COLOR_READ_FORMAT: RGBA
            0x8B9A => int(0x1401), // IMPLEMENTATION_COLOR_READ_TYPE: UNSIGNED_BYTE
            0x8038 | 0x2A00 => Param::Float(0.0), // POLYGON_OFFSET_FACTOR, _UNITS
            0x80AB | 0x8E24 | 0x8E23 => Param::Bool(false), // SAMPLE_COVERAGE_INVERT, TRANSFORM_FEEDBACK_ACTIVE, _PAUSED
            0x0B94 | 0x0B95 | 0x0B96 | 0x8801 | 0x8802 | 0x8803 => int(0x1E00), // the stencil operations: KEEP
            0x0B92 | 0x8800 => int(0x0207), // STENCIL_FUNC, STENCIL_BACK_FUNC: ALWAYS
            0x0B93 | 0x0B98 | 0x8CA4 | 0x8CA5 => int(u32::MAX), // the stencil masks
            // STENCIL_REF, STENCIL_BACK_REF, STENCIL_CLEAR_VALUE.
            0x0B97 | 0x8CA3 | 0x0B91 => Param::Int(0),
            // The bindings of objects that step 5a does not make:
            // RENDERBUFFER_BINDING, COPY_READ_BUFFER_BINDING,
            // COPY_WRITE_BUFFER_BINDING, PIXEL_PACK_BUFFER_BINDING,
            // PIXEL_UNPACK_BUFFER_BINDING, SAMPLER_BINDING,
            // TRANSFORM_FEEDBACK_BINDING, TRANSFORM_FEEDBACK_BUFFER_BINDING,
            // UNIFORM_BUFFER_BINDING, VERTEX_ARRAY_BINDING.
            0x8CA7 | 0x8F36 | 0x8F37 | 0x88ED | 0x88EF | 0x8919 | 0x8E25 | 0x8C8F | 0x8A28
            | 0x85B5 => Param::Null,
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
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

/// The name of `bindBuffer` with a target that step 5a does not record.
fn not_done_target(target: u32) -> &'static str {
    match target {
        COPY_READ_BUFFER | COPY_WRITE_BUFFER => "bindBuffer (copy buffer targets)",
        TRANSFORM_FEEDBACK_BUFFER => "bindBuffer (TRANSFORM_FEEDBACK_BUFFER)",
        UNIFORM_BUFFER => "bindBuffer (UNIFORM_BUFFER)",
        _ => "bindBuffer (pixel buffer targets)",
    }
}
