//! The browser's side of one WebGL 2 context (ADR 0060 section 3): the
//! ids of its objects, the shadow of the state that the rules need, the
//! error flags, and the calls with the argument checks of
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
    BlendFactor, BufferSource, BufferTarget, BufferUsage, CLEAR_BITS, Capability, Command, Data,
    ErrorCode, INLINE_DATA_MAX,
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
    VertexArray,
    Sampler,
    Renderbuffer,
    Query,
    TransformFeedback,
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

/// The largest data of one record: the transfer area of the protocol (64
/// MiB). Larger data goes in parts (`buffers.rs`).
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
const STATIC_DRAW: u32 = 0x88E4;
pub(super) const CONSTANT_COLORS: [u32; 2] = [0x8001, 0x8002];
pub(super) const CONSTANT_ALPHAS: [u32; 2] = [0x8003, 0x8004];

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
    // the index checks of the draws) is in
    // `ContextShared::copies`.
    /// The uses by vertex arrays (as element array buffer and by
    /// attributes), and by the binding points of transform feedback
    /// objects that keep the buffer after its deletion.
    uses: u32,
    /// `deleteBuffer` ran: the buffer lives on (and keeps its memory)
    /// while a vertex array or a transform feedback object that is not
    /// bound uses it (OpenGL ES 3.0.6 Appendix D.1.2; Chromium, measured).
    pub(super) deleted: bool,
}

/// The state of the context that its rules and queries need.
#[derive(Debug)]
pub(super) struct Shadow {
    /// The enabled capabilities, a bit per [`Capability::ALL`] index.
    caps: u16,
    /// `BLEND_SRC_RGB`, `BLEND_DST_RGB`, `BLEND_SRC_ALPHA`, `BLEND_DST_ALPHA`.
    pub(super) blend: [u32; 4],
    depth_mask: bool,
    viewport: [i32; 4],
    /// The other fixed-function state (`state.rs`).
    pub(super) fixed: super::state::FixedState,
    pub(super) array_buffer: Option<u32>,
    copy_read: Option<u32>,
    copy_write: Option<u32>,
    /// The bindings of `UNIFORM_BUFFER` (`uniform_buffers.rs`).
    pub(super) uniform: super::uniform_buffers::UniformBuffers,
    /// The pixel buffer bindings (`pixel_buffers.rs`).
    pub(super) pixel: super::pixel_buffers::PixelBuffers,
    /// The vertex arrays and the current attribute values (`vertex.rs`).
    pub(super) vertex: super::vertex::VertexArrays,
    pub(super) buffers: HashMap<u32, BufferState>,
    /// Shaders and programs (`programs.rs`).
    pub(super) programs: super::programs::ShaderPrograms,
    /// Textures, texture units and the pixel store (`textures.rs`).
    pub(super) textures: super::textures::TextureUnits,
    /// Framebuffers and their bindings (`framebuffers.rs`).
    pub(super) framebuffers: super::framebuffers::FramebufferBindings,
    /// Sampler objects and the sampler of each unit (`samplers.rs`).
    pub(super) samplers: super::samplers::Samplers,
    /// Renderbuffers and their binding (`renderbuffers.rs`).
    pub(super) renderbuffers: super::renderbuffers::Renderbuffers,
    /// Query objects and the active queries (`queries.rs`).
    pub(super) queries: super::queries::Queries,
    /// Transform feedback objects (`transform_feedback.rs`).
    pub(super) feedback: super::transform_feedback::Feedbacks,
}

impl Shadow {
    fn new(size: (u32, u32), attribs: u32, units: u32) -> Shadow {
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        Shadow {
            caps: cap_bit(Capability::Dither),
            blend: [1, 0, 1, 0],
            depth_mask: true,
            viewport: [0, 0, side(size.0), side(size.1)],
            fixed: super::state::FixedState::new(size),
            array_buffer: None,
            copy_read: None,
            copy_write: None,
            uniform: super::uniform_buffers::UniformBuffers::default(),
            pixel: super::pixel_buffers::PixelBuffers::default(),
            vertex: super::vertex::VertexArrays::new(attribs as usize),
            buffers: HashMap::new(),
            programs: super::programs::ShaderPrograms::default(),
            textures: super::textures::TextureUnits::new(units),
            framebuffers: super::framebuffers::FramebufferBindings::default(),
            samplers: super::samplers::Samplers::new(units),
            renderbuffers: super::renderbuffers::Renderbuffers::default(),
            queries: super::queries::Queries::default(),
            feedback: super::transform_feedback::Feedbacks::default(),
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
    /// A list of numbers (`getActiveUniforms`).
    Ints(Vec<i64>),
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
    /// The extensions that the page enabled (`extensions.rs`).
    pub(super) extensions: swb_gpu_ipc::ExtensionSet,
    /// The drawing buffer's size.
    size: (u32, u32),
    /// The storage that `drawingBufferStorage` chose (`drawing_storage.rs`).
    pub(super) drawing: super::drawing_storage::DrawingStorage,
    errors: ErrorFlags,
    /// The context saw its loss and dropped its shadow.
    seen_loss: bool,
    pub(super) shadow: Shadow,
    next_id: HashMap<ObjectKind, u32>,
    /// The members that logged their warning (not done).
    pub(super) warned: HashSet<&'static str>,
    /// WebGL 1 or WebGL 2 (`webgl1.rs`).
    pub(crate) version: super::webgl1::Version,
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
            extensions: swb_gpu_ipc::ExtensionSet::EMPTY,
            size,
            drawing: super::drawing_storage::DrawingStorage::new(size),
            errors: ErrorFlags::default(),
            seen_loss: false,
            next_id: HashMap::new(),
            warned: HashSet::new(),
            version: super::webgl1::Version::default(),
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
            let attribs = self.shadow.vertex.count() as u32;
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
                Report::QueryResults(results) => self.query_results(&results),
            }
        }
    }

    /// Records `command`; a sink that fails loses the context. A clear or a
    /// draw into the drawing buffer makes the next present show it (WebGL 1
    /// §2.2).
    pub(super) fn record(&mut self, command: &Command<'_>) {
        if !self.page.apply_resize(&self.shared) {
            self.live();
            return;
        }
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
                        | Command::ClearBuffer { .. }
                        | Command::DrawArrays { .. }
                        | Command::DrawElements { .. }
                        | Command::DrawArraysInstanced { .. }
                        | Command::DrawElementsInstanced { .. }
                        | Command::BlitFramebuffer { .. }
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

    /// The id of an object argument of this context that exists in the
    /// shadow (`exists` says so: each caller states whether an object that
    /// `delete*` marked but that is still in use counts as existing):
    /// `INVALID_OPERATION` for an object of another context or an
    /// invalidated one (as [`Context::own`]), then `code` for one that does
    /// not exist (WebGL 1 §5.14, "object validation").
    pub(super) fn object_arg(
        &mut self,
        object: ObjectRef,
        exists: impl FnOnce(&Shadow, u32) -> bool,
        code: ErrorCode,
    ) -> Option<u32> {
        let id = self.own(object)?;
        if exists(&self.shadow, id) {
            Some(id)
        } else {
            self.error(code);
            None
        }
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
        let Some(capability) = self.capability(cap) else {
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

    /// True if `capability` is enabled.
    pub(super) fn capability_on(&self, capability: Capability) -> bool {
        self.shadow.caps & cap_bit(capability) != 0
    }

    /// `isEnabled`.
    pub(crate) fn is_enabled(&mut self, cap: u32) -> bool {
        if !self.live() {
            return false;
        }
        if let Some(capability) = self.capability(cap) {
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
    /// (OpenGL ES 3.0.6 §4.4.4.4); the color of an integer color buffer is
    /// `INVALID_OPERATION` (WebGL 2 §5.14.11).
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
        if self.clears_integer_buffer(mask) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if mask != 0 {
            let masked = self.webgl1_mask_alpha();
            self.record(&Command::Clear { mask });
            self.webgl1_unmask_alpha(masked);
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
                uses: 0,
                deleted: false,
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
                    .is_some_and(|s| s.kind != BufferKind::Undefined && !s.deleted)
        })
    }

    /// `deleteBuffer`: unbinds the buffer from the bindings of the context
    /// and of the bound vertex array (OpenGL ES 3.0.6 §2.10.1 and D.1.2); a
    /// deleted buffer is no error. A vertex array that is not bound keeps
    /// it: its state lives on until no vertex array uses it.
    pub(crate) fn delete_buffer(&mut self, buffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(buffer) = buffer else { return };
        let Some(id) = self.own(buffer) else { return };
        let Some(state) = self.shadow.buffers.get_mut(&id).filter(|s| !s.deleted) else {
            return;
        };
        state.deleted = true;
        let shadow = &mut self.shadow;
        shadow.uniform.deleted(id);
        for binding in [
            &mut shadow.array_buffer,
            &mut shadow.copy_read,
            &mut shadow.copy_write,
            &mut shadow.pixel.pack,
            &mut shadow.pixel.unpack,
        ] {
            if *binding == Some(id) {
                *binding = None;
            }
        }
        self.feedback_buffer_deleted(id);
        let array = self.shadow.vertex.current_mut();
        let mut dropped = 0;
        if array.element_buffer == Some(id) {
            array.element_buffer = None;
            dropped += 1;
        }
        for attrib in &mut array.attribs {
            if attrib.buffer == Some(id) {
                attrib.buffer = None;
                dropped += 1;
            }
        }
        for _ in 0..dropped {
            self.buffer_uses_changed(Some(id), None);
        }
        self.collect_buffer(id);
        self.record(&Command::DeleteBuffer { buffer: id });
    }

    /// A use of a buffer (by a vertex array, or by a binding point of a
    /// transform feedback object that keeps a deleted buffer) moved from
    /// `old` to `new`; a deleted buffer without a use ends.
    pub(super) fn buffer_uses_changed(&mut self, old: Option<u32>, new: Option<u32>) {
        if old == new {
            return;
        }
        if let Some(state) = new.and_then(|id| self.shadow.buffers.get_mut(&id)) {
            state.uses += 1;
        }
        if let Some(id) = old {
            if let Some(state) = self.shadow.buffers.get_mut(&id) {
                state.uses = state.uses.saturating_sub(1);
            }
            self.collect_buffer(id);
        }
    }

    /// Ends the state of a deleted buffer without a use: its memory and
    /// its element array copy go back to the page.
    fn collect_buffer(&mut self, id: u32) {
        let ended = self
            .shadow
            .buffers
            .get(&id)
            .is_some_and(|s| s.deleted && s.uses == 0);
        if !ended {
            return;
        }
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
    }

    /// The buffers of `COPY_READ_BUFFER` and `COPY_WRITE_BUFFER`.
    pub(super) fn copy_bindings(&self) -> [Option<u32>; 2] {
        [self.shadow.copy_read, self.shadow.copy_write]
    }

    /// The protocol's target of a WebGL 2 buffer target: `Err(true)` for
    /// a valid target that is not done (none is left), `Err(false)` for an
    /// invalid one.
    pub(super) fn buffer_target(target: u32) -> Result<BufferTarget, bool> {
        match target {
            ARRAY_BUFFER => Ok(BufferTarget::Array),
            ELEMENT_ARRAY_BUFFER => Ok(BufferTarget::ElementArray),
            COPY_READ_BUFFER => Ok(BufferTarget::CopyRead),
            COPY_WRITE_BUFFER => Ok(BufferTarget::CopyWrite),
            UNIFORM_BUFFER => Ok(BufferTarget::Uniform),
            PIXEL_PACK_BUFFER => Ok(BufferTarget::PixelPack),
            PIXEL_UNPACK_BUFFER => Ok(BufferTarget::PixelUnpack),
            TRANSFORM_FEEDBACK_BUFFER => Ok(BufferTarget::TransformFeedback),
            _ => Err(false),
        }
    }

    /// The buffer bound to a valid target (the targets that are not in M23
    /// have none).
    pub(super) fn bound(&self, target: Result<BufferTarget, bool>) -> Option<u32> {
        match target {
            Ok(BufferTarget::Array) => self.shadow.array_buffer,
            Ok(BufferTarget::ElementArray) => self.shadow.vertex.current().element_buffer,
            Ok(BufferTarget::CopyRead) => self.shadow.copy_read,
            Ok(BufferTarget::CopyWrite) => self.shadow.copy_write,
            Ok(BufferTarget::Uniform) => self.shadow.uniform.generic,
            Ok(BufferTarget::PixelPack) => self.shadow.pixel.pack,
            Ok(BufferTarget::PixelUnpack) => self.shadow.pixel.unpack,
            Ok(BufferTarget::TransformFeedback) => self.shadow.feedback.generic,
            Err(_) => None,
        }
    }

    /// `bindBuffer` (WebGL 2 §5.14.5 and §6.1). The targets that are not
    /// done (uniform and transform feedback buffers): binding `null` there
    /// changes nothing, binding a buffer is a member that is not done. An
    /// element array buffer binds to the copy targets too; a buffer of
    /// undefined type that is bound to a copy target becomes an "other"
    /// buffer (Chromium, measured). The pixel buffer targets take "other"
    /// buffers only (ADR 0181 section 3).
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
                self.not_done("bindBuffer");
                return;
            }
        };
        let id = match buffer {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let Some(state) = self.shadow.buffers.get_mut(&id).filter(|s| !s.deleted) else {
                    // A deleted buffer (WebGL 2 §6.1).
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                let (wanted, copy) = match kind {
                    BufferTarget::ElementArray => (BufferKind::ElementArray, false),
                    BufferTarget::Array
                    | BufferTarget::Uniform
                    | BufferTarget::PixelPack
                    | BufferTarget::PixelUnpack
                    | BufferTarget::TransformFeedback => (BufferKind::Other, false),
                    BufferTarget::CopyRead | BufferTarget::CopyWrite => (BufferKind::Other, true),
                };
                if state.kind != BufferKind::Undefined && state.kind != wanted && !copy {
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
            BufferTarget::CopyRead => self.shadow.copy_read = id,
            BufferTarget::CopyWrite => self.shadow.copy_write = id,
            BufferTarget::Uniform => self.shadow.uniform.generic = id,
            BufferTarget::PixelPack => self.shadow.pixel.pack = id,
            BufferTarget::PixelUnpack => self.shadow.pixel.unpack = id,
            BufferTarget::TransformFeedback => self.shadow.feedback.generic = id,
            BufferTarget::ElementArray => {
                let old =
                    std::mem::replace(&mut self.shadow.vertex.current_mut().element_buffer, id);
                self.buffer_uses_changed(old, id);
            }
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
        if !self.feedback_allows(id) {
            return;
        }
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
        // The protocol's limit: up to 2^31-1 bytes (data over the transfer
        // area goes in parts, `upload`).
        let too_big = size > i32::MAX as u64;
        // Charge the growth first and refund the shrinkage after: a failed
        // charge leaves the accounting as it was.
        let grow = (
            new_page.saturating_sub(old_page),
            size.saturating_sub(old_host),
        );
        if too_big || !self.page.charge(&self.shared, grow.0, grow.1) {
            if too_big && self.warned.insert("bufferData size") {
                log::warn!("WebGL: bufferData of {size} bytes is over 2^31-1: OUT_OF_MEMORY");
            }
            self.error(ErrorCode::OutOfMemory);
            return;
        }
        self.page.refund(
            &self.shared,
            old_page.saturating_sub(new_page),
            old_host.saturating_sub(size),
        );
        if !self.record_buffer_data(kind, usage_kind, size, bytes) {
            // The context is lost: its state and accounting are dropped, and
            // the size and the copy of this buffer do not change.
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

    /// The records of a `bufferData` that passed: the data inline, through
    /// the transfer area, or (over the transfer area) a zero-filled buffer
    /// and then the data in parts (ADR 0060 section 2). False if a record
    /// or a part could not be sent (the context is lost).
    fn record_buffer_data(
        &mut self,
        target: BufferTarget,
        usage: BufferUsage,
        size: u64,
        bytes: Option<&[u8]>,
    ) -> bool {
        let source = match bytes {
            Some(bytes) if bytes.len() as u64 > MAX_BUFFER_DATA => {
                self.record(&Command::BufferData {
                    target,
                    source: BufferSource::Zeroed(size),
                    usage,
                });
                return !self.shared.lost.get() && self.upload(target, 0, bytes);
            }
            Some(bytes) if bytes.len() <= INLINE_DATA_MAX => {
                BufferSource::Data(Data::Inline(bytes))
            }
            Some(bytes) => match self.data(bytes) {
                Some(data) => BufferSource::Data(data),
                None => return false,
            },
            None => BufferSource::Zeroed(size),
        };
        self.record(&Command::BufferData {
            target,
            source,
            usage,
        });
        !self.shared.lost.get()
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

    /// The copy of the data of an element array buffer (for the draws).
    #[cfg(test)]
    pub(crate) fn element_data(&self, id: u32) -> Option<Vec<u8>> {
        self.shared.copies.borrow().get(&id).cloned()
    }

    // ----- Size -----

    /// The canvas got a new size: the drawing buffer gets the size of the
    /// rules of `drawing.rs`, its old buffers count as free (ADR 0060
    /// section 4). The viewport does not change (WebGL 1 §2.3).
    pub(crate) fn resize(&mut self, canvas: (u32, u32)) {
        if !self.live() || self.drawing.keeps(canvas) {
            return;
        }
        let per_pixel = self.drawing_pixel_bytes();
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
        self.new_drawing_buffer(size);
    }

    /// The drawing buffer has new, cleared storage of `size` (its memory is
    /// charged).
    pub(super) fn new_drawing_buffer(&mut self, size: (u32, u32)) {
        self.size = size;
        // The sink gets the size with the next record, present or read
        // (`PageGl::apply_resize`): the records before it ran at the old
        // size, and a resize clears the buffer, so only the last of several
        // resizes between them matters.
        self.shared.resize_pending.set(true);
        // A present of the old size is no longer read; the new, cleared
        // buffer is shown at the next one.
        self.shared.size.set(size);
        self.shared.presented.set(None);
        super::present::canvas_resized(&self.shared);
        self.shared.drew.set(false);
        self.shared.mark_drawn();
    }

    /// The drawing buffer left the context (`transferToImageBitmap` of an
    /// `OffscreenCanvas`): the context gets a new one of the same size,
    /// cleared. The sink makes it as it makes the buffer of a new size
    /// (`PageGl::apply_resize`): new storage, cleared, with the page's
    /// state kept.
    pub(crate) fn replace_drawing_buffer(&mut self) {
        if !self.live() {
            return;
        }
        self.shared.resize_pending.set(true);
        self.shared.presented.set(None);
        self.shared.drew.set(false);
        self.shared.mark_drawn();
    }

    /// The bytes of the drawing buffer.
    pub(super) fn drawing_bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * self.drawing_pixel_bytes()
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
        if let Some(capability) = self.capability(pname) {
            return Param::Bool(self.shadow.caps & cap_bit(capability) != 0);
        }
        if let Some(param) = self.extension_parameter(pname) {
            return param;
        }
        if let Some(param) = self.read_format_parameter(pname) {
            return param;
        }
        if let Some(param) = self.fixed_parameter(pname) {
            return param;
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
            0x1F02 | 0x8B8C if self.webgl1() => Param::Text(super::webgl1::text(pname)),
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
            0x8895 => buffer(self.shadow.vertex.current().element_buffer), // ELEMENT_ARRAY_BUFFER_BINDING
            0x8F36 => buffer(self.shadow.copy_read), // COPY_READ_BUFFER_BINDING
            0x8F37 => buffer(self.shadow.copy_write), // COPY_WRITE_BUFFER_BINDING
            0x8A28 => buffer(self.shadow.uniform.generic), // UNIFORM_BUFFER_BINDING
            0x88ED => buffer(self.shadow.pixel.pack), // PIXEL_PACK_BUFFER_BINDING
            0x88EF => buffer(self.shadow.pixel.unpack), // PIXEL_UNPACK_BUFFER_BINDING
            0x85B5 => self.vertex_array_binding(),   // VERTEX_ARRAY_BINDING
            0x8CA7 => self.renderbuffer_binding(),   // RENDERBUFFER_BINDING
            // RED_BITS to STENCIL_BITS of a framebuffer object.
            0x0D52..=0x0D57 if self.shadow.framebuffers.draw.is_some() => {
                Param::Int(i64::from(self.framebuffer_bits(pname)))
            }
            // The drawing buffer (WebGL 1 §2.2, the attributes).
            0x0D52..=0x0D54 => Param::Int(8), // RED_BITS, GREEN_BITS, BLUE_BITS
            0x0D55 => bits(attrs.alpha, 8),   // ALPHA_BITS
            0x0D56 => bits(attrs.depth, 24),  // DEPTH_BITS
            0x0D57 => bits(attrs.stencil, 8), // STENCIL_BITS
            0x80A8 => bits(attrs.antialias, 1), // SAMPLE_BUFFERS
            0x80A9 => Param::Int(samples),    // SAMPLES
            0x8B8D => self
                .shadow
                .programs
                .current
                .map_or(Param::Null, |id| Param::Object(ObjectKind::Program, id)), // CURRENT_PROGRAM
            // The defaults of the state of members that are not done.
            0x86A3 => Param::Uint32Array(Vec::new()), // COMPRESSED_TEXTURE_FORMATS
            // The binding of objects that are not made: SAMPLER_BINDING.
            0x8919 => Param::Null,
            // The transform feedback names (`transform_feedback.rs`).
            _ => self.feedback_parameter(pname).unwrap_or_else(|| {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }),
        }
    }
}
