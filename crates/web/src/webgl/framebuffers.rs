//! Framebuffers of a context (WebGL 2 §5.14.6, OpenGL ES 3.0.6 §4.2.1 and
//! §4.4): the objects with their texture attachments, draw buffers and read
//! buffer, the draw and read bindings, and the completeness rules of OpenGL
//! ES 3.0.6 §4.4.4 with WebGL's additions (WebGL 1 §6.6: depth and stencil
//! attachments of different images are `FRAMEBUFFER_UNSUPPORTED`), computed
//! on the shadow (ADR 0060 section 3).
//!
//! Step 5a attaches textures only (`framebufferTexture2D`); renderbuffers
//! and `framebufferTextureLayer` follow the not-done rule.
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use std::collections::HashMap;

use swb_gpu_ipc::{
    Attachment, ColorBuffer, Command, ErrorCode, FramebufferTarget, TextureImageTarget,
    TextureTarget,
};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::limits::{MAX_COLOR_ATTACHMENTS, MAX_DRAW_BUFFERS};
use super::textures::format_info;
use super::uniforms::ValueClass;

/// The most framebuffers of a context (ADR 0060 section 6).
pub(crate) const MAX_FRAMEBUFFERS: usize = 65_536;

/// `checkFramebufferStatus` answers.
pub(crate) const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const INCOMPLETE_ATTACHMENT: u32 = 0x8CD6;
const INCOMPLETE_MISSING_ATTACHMENT: u32 = 0x8CD7;
const INCOMPLETE_DIMENSIONS: u32 = 0x8CD9;
const FRAMEBUFFER_UNSUPPORTED: u32 = 0x8CDD;

const NONE: u32 = 0;
const BACK: u32 = 0x0405;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
/// `COLOR_ATTACHMENT15`, the last name of the enum.
const COLOR_ATTACHMENT15: u32 = 0x8CEF;

// `getFramebufferAttachmentParameter` names.
const OBJECT_TYPE: u32 = 0x8CD0;
const OBJECT_NAME: u32 = 0x8CD1;
const TEXTURE_LEVEL: u32 = 0x8CD2;
const TEXTURE_CUBE_MAP_FACE: u32 = 0x8CD3;
const TEXTURE_LAYER: u32 = 0x8CD4;
const COMPONENT_TYPE: u32 = 0x8211;
const TEXTURE: u32 = 0x1702;
const FRAMEBUFFER_DEFAULT: u32 = 0x8218;

/// An attached texture image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Attached {
    pub(super) texture: u32,
    pub(super) target: TextureImageTarget,
    pub(super) level: u32,
}

/// The attachment points of a framebuffer: the six color attachments,
/// depth and stencil (`DEPTH_STENCIL_ATTACHMENT` sets both).
const POINTS: usize = 8;
const DEPTH: usize = 6;
const STENCIL: usize = 7;

/// A framebuffer object.
#[derive(Debug)]
pub(super) struct FramebufferState {
    pub(super) points: [Option<Attached>; POINTS],
    pub(super) draw_buffers: [ColorBuffer; 6],
    pub(super) read_buffer: ColorBuffer,
    /// Bound once (`isFramebuffer`).
    bound: bool,
}

impl Default for FramebufferState {
    fn default() -> FramebufferState {
        let mut draw_buffers = [ColorBuffer::None; 6];
        draw_buffers[0] = ColorBuffer::Color0;
        FramebufferState {
            points: [None; POINTS],
            draw_buffers,
            read_buffer: ColorBuffer::Color0,
            bound: false,
        }
    }
}

/// The framebuffers of a context and its bindings (`None`: the drawing
/// buffer).
#[derive(Debug)]
pub(crate) struct FramebufferBindings {
    pub(super) framebuffers: HashMap<u32, FramebufferState>,
    pub(super) draw: Option<u32>,
    pub(super) read: Option<u32>,
    /// `drawBuffers` and `readBuffer` of the drawing buffer (`BACK` or
    /// `NONE`).
    default_draw: ColorBuffer,
    default_read: ColorBuffer,
}

impl Default for FramebufferBindings {
    fn default() -> FramebufferBindings {
        FramebufferBindings {
            framebuffers: HashMap::new(),
            draw: None,
            read: None,
            default_draw: ColorBuffer::Back,
            default_read: ColorBuffer::Back,
        }
    }
}

/// The attachment point of an attachment of the protocol.
fn point(attachment: Attachment) -> usize {
    match attachment {
        Attachment::Color0 => 0,
        Attachment::Color1 => 1,
        Attachment::Color2 => 2,
        Attachment::Color3 => 3,
        Attachment::Color4 => 4,
        Attachment::Color5 => 5,
        Attachment::Depth | Attachment::DepthStencil => DEPTH,
        Attachment::Stencil => STENCIL,
    }
}

/// The texture target that a `textarget` needs.
fn texture_target(target: TextureImageTarget) -> TextureTarget {
    if target == TextureImageTarget::Texture2d {
        TextureTarget::Texture2d
    } else {
        TextureTarget::CubeMap
    }
}

/// The color attachment `i` as a draw or read buffer.
fn color_buffer(i: usize) -> ColorBuffer {
    [
        ColorBuffer::Color0,
        ColorBuffer::Color1,
        ColorBuffer::Color2,
        ColorBuffer::Color3,
        ColorBuffer::Color4,
        ColorBuffer::Color5,
    ]
    .get(i)
    .copied()
    .unwrap_or(ColorBuffer::None)
}

impl Context {
    /// The framebuffers bound to a `bindFramebuffer` target: draw, read or
    /// both; `None` (and `INVALID_ENUM`) for another target.
    fn framebuffer_target(&mut self, target: u32) -> Option<FramebufferTarget> {
        let target = FramebufferTarget::from_gl(target);
        if target.is_none() {
            self.error(ErrorCode::InvalidEnum);
        }
        target
    }

    /// The framebuffer bound to `target` for a change (`FRAMEBUFFER` is
    /// the draw framebuffer).
    fn bound_framebuffer(&self, target: FramebufferTarget) -> Option<u32> {
        match target {
            FramebufferTarget::ReadFramebuffer => self.shadow.framebuffers.read,
            FramebufferTarget::DrawFramebuffer | FramebufferTarget::Framebuffer => {
                self.shadow.framebuffers.draw
            }
        }
    }

    /// `createFramebuffer`.
    pub(crate) fn create_framebuffer(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.framebuffers.framebuffers.len();
        let id = self.new_id(ObjectKind::Framebuffer, live, MAX_FRAMEBUFFERS)?;
        self.shadow
            .framebuffers
            .framebuffers
            .insert(id, FramebufferState::default());
        self.record(&Command::CreateFramebuffer { framebuffer: id });
        Some(id)
    }

    /// `isFramebuffer`: a framebuffer of this context that exists and was
    /// bound once.
    pub(crate) fn is_framebuffer(&mut self, framebuffer: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        framebuffer.is_some_and(|f| {
            f.context == self.shared.key
                && self
                    .shadow
                    .framebuffers
                    .framebuffers
                    .get(&f.id)
                    .is_some_and(|f| f.bound)
        })
    }

    /// `bindFramebuffer`: a deleted framebuffer is `INVALID_OPERATION`
    /// (WebGL 1 §5.14.6).
    pub(crate) fn bind_framebuffer(&mut self, target: u32, framebuffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(target) = self.framebuffer_target(target) else {
            return;
        };
        let id = match framebuffer {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&id) else {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                state.bound = true;
                Some(id)
            }
        };
        let f = &mut self.shadow.framebuffers;
        match target {
            FramebufferTarget::ReadFramebuffer => f.read = id,
            FramebufferTarget::DrawFramebuffer => f.draw = id,
            FramebufferTarget::Framebuffer => {
                f.read = id;
                f.draw = id;
            }
        }
        self.record(&Command::BindFramebuffer {
            target,
            framebuffer: id,
        });
    }

    /// `deleteFramebuffer`: a bound framebuffer is unbound (OpenGL ES 3.0.6
    /// §4.4.1); its attachments let go of their textures.
    pub(crate) fn delete_framebuffer(&mut self, framebuffer: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(framebuffer) = framebuffer else {
            return;
        };
        let Some(id) = self.own(framebuffer) else {
            return;
        };
        let Some(state) = self.shadow.framebuffers.framebuffers.remove(&id) else {
            return;
        };
        let f = &mut self.shadow.framebuffers;
        for binding in [&mut f.draw, &mut f.read] {
            if *binding == Some(id) {
                *binding = None;
            }
        }
        self.record(&Command::DeleteFramebuffer { framebuffer: id });
        for attached in state.points.into_iter().flatten() {
            self.release_attachment(attached.texture);
        }
    }

    /// One attachment point let go of `texture`.
    fn release_attachment(&mut self, texture: u32) {
        if let Some(t) = self.shadow.textures.textures.get_mut(&texture) {
            t.attachments = t.attachments.saturating_sub(1);
        }
        self.end_texture_if_free(texture);
    }

    /// A deleted texture leaves the attachments of the bound framebuffers
    /// (OpenGL ES 3.0.6 §4.4.2.3). The GPU process's driver does the same
    /// at its `glDeleteTextures`.
    pub(super) fn detach_from_bound_framebuffers(&mut self, texture: u32) {
        let f = &self.shadow.framebuffers;
        let mut bound = vec![f.draw, f.read];
        bound.dedup();
        let mut released = 0;
        for id in bound.into_iter().flatten() {
            let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&id) else {
                continue;
            };
            for slot in &mut state.points {
                if slot.is_some_and(|a| a.texture == texture) {
                    *slot = None;
                    released += 1;
                }
            }
        }
        for _ in 0..released {
            self.release_attachment(texture);
        }
    }

    /// `framebufferTexture2D` (OpenGL ES 3.0.6 §4.4.2.4, WebGL 2 §5.14.6):
    /// the checks of the enums, the bound framebuffer, the texture, its
    /// target and the level.
    pub(crate) fn framebuffer_texture_2d(
        &mut self,
        target: u32,
        attachment: u32,
        textarget: u32,
        texture: Option<ObjectRef>,
        level: i32,
    ) {
        if !self.live() {
            return;
        }
        let Some(target) = self.framebuffer_target(target) else {
            return;
        };
        let Some(attachment) = self.attachment_arg(attachment) else {
            return;
        };
        let Some(textarget) = TextureImageTarget::from_gl(textarget) else {
            self.error(ErrorCode::InvalidEnum);
            return;
        };
        let Some(framebuffer) = self.bound_framebuffer(target) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let attached = match texture {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let Some(state) = self
                    .shadow
                    .textures
                    .textures
                    .get(&id)
                    .filter(|t| !t.deleted)
                else {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                if state.target != Some(texture_target(textarget)) {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                let max = if textarget == TextureImageTarget::Texture2d {
                    self.limits.count(super::limits::MAX_TEXTURE_SIZE)
                } else {
                    self.limits.count(super::limits::MAX_CUBE_MAP_TEXTURE_SIZE)
                };
                let max_level = max.max(1).ilog2();
                if level < 0 || level.cast_unsigned() > max_level {
                    self.error(ErrorCode::InvalidValue);
                    return;
                }
                Some(Attached {
                    texture: id,
                    target: textarget,
                    level: level.cast_unsigned(),
                })
            }
        };
        let points: &[usize] = match attachment {
            Attachment::DepthStencil => &[DEPTH, STENCIL],
            other => &[point(other)],
        };
        let mut released = Vec::new();
        if let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&framebuffer) {
            for &p in points {
                if let Some(old) = std::mem::replace(&mut state.points[p], attached) {
                    released.push(old.texture);
                }
            }
        }
        if let Some(a) = attached
            && let Some(t) = self.shadow.textures.textures.get_mut(&a.texture)
        {
            t.attachments += points.len() as u32;
        }
        for texture in released {
            self.release_attachment(texture);
        }
        self.record(&Command::FramebufferTexture2d {
            target,
            attachment,
            texture_target: textarget,
            texture: attached.map(|a| a.texture),
            level: attached.map_or(0, |a| a.level),
        });
    }

    /// An attachment argument: `INVALID_ENUM` for a name that is not an
    /// attachment, also a color attachment past `MAX_COLOR_ATTACHMENTS`
    /// (Chromium, measured: probe case `framebuffer-calls`; OpenGL ES 3.0.6
    /// §4.4.2.4 says `INVALID_OPERATION`).
    fn attachment_arg(&mut self, attachment: u32) -> Option<Attachment> {
        let color = attachment.wrapping_sub(COLOR_ATTACHMENT0);
        let a = Attachment::from_gl(attachment)
            .filter(|_| color >= 16 || color < self.limits.count(MAX_COLOR_ATTACHMENTS));
        if a.is_none() {
            self.error(ErrorCode::InvalidEnum);
        }
        a
    }

    /// The size and format facts of an attached image, `None` if it has
    /// no image (no image at the level or face, a deleted texture's state
    /// gone).
    fn attached_image(&self, a: Attached) -> Option<([u32; 2], super::textures::FormatInfo)> {
        let texture = self.shadow.textures.textures.get(&a.texture)?;
        let face = match a.target {
            TextureImageTarget::Texture2d => 0,
            other => other.gl() - TextureImageTarget::CubeMapPositiveX.gl(),
        };
        let image = texture.image(face, a.level)?;
        Some(([image.size[0], image.size[1]], image.format.info()))
    }

    /// The completeness of framebuffer `id` (OpenGL ES 3.0.6 §4.4.4.2, WebGL
    /// 1 §6.6).
    pub(super) fn framebuffer_status(&self, id: u32) -> u32 {
        let Some(state) = self.shadow.framebuffers.framebuffers.get(&id) else {
            return FRAMEBUFFER_COMPLETE;
        };
        if state.points.iter().all(Option::is_none) {
            return INCOMPLETE_MISSING_ATTACHMENT;
        }
        for (i, slot) in state.points.iter().enumerate() {
            let Some(a) = *slot else { continue };
            let Some((size, info)) = self.attached_image(a) else {
                return INCOMPLETE_ATTACHMENT;
            };
            let fits = match i {
                DEPTH => info.depth,
                STENCIL => info.stencil,
                _ => info.color_renderable,
            };
            if !fits || size.contains(&0) {
                return INCOMPLETE_ATTACHMENT;
            }
        }
        if let (Some(d), Some(s)) = (state.points[DEPTH], state.points[STENCIL])
            && d != s
        {
            return FRAMEBUFFER_UNSUPPORTED;
        }
        // Attachments of different sizes (WebGL 1 §6.6, kept by WebGL 2 in
        // Chromium, measured; OpenGL ES 3.0 allows them).
        let mut sizes = state
            .points
            .iter()
            .flatten()
            .filter_map(|a| self.attached_image(*a).map(|(size, _)| size));
        if let Some(first) = sizes.next()
            && sizes.any(|s| s != first)
        {
            return INCOMPLETE_DIMENSIONS;
        }
        FRAMEBUFFER_COMPLETE
    }

    /// `checkFramebufferStatus`: 0 with `INVALID_ENUM` for a bad target.
    pub(crate) fn check_framebuffer_status(&mut self, target: u32) -> u32 {
        if !self.live() {
            return FRAMEBUFFER_UNSUPPORTED;
        }
        let Some(target) = self.framebuffer_target(target) else {
            return 0;
        };
        self.bound_framebuffer(target)
            .map_or(FRAMEBUFFER_COMPLETE, |id| self.framebuffer_status(id))
    }

    /// True if the draw framebuffer is complete (the drawing buffer is).
    pub(super) fn draw_framebuffer_complete(&self) -> bool {
        self.shadow
            .framebuffers
            .draw
            .is_none_or(|id| self.framebuffer_status(id) == FRAMEBUFFER_COMPLETE)
    }

    /// The read buffer of the read framebuffer for `readPixels` (OpenGL ES
    /// 3.0.6 §4.3.2): its size and the class of its values (the drawing
    /// buffer is normalized fixed point). Errors: an incomplete read
    /// framebuffer (`INVALID_FRAMEBUFFER_OPERATION`), a read buffer `NONE`
    /// or one without an image (`INVALID_OPERATION`).
    pub(super) fn read_source(&self) -> Result<([u32; 2], ValueClass), ErrorCode> {
        self.read_image().map(|(size, info, _)| (size, info.class))
    }

    /// The image of the read buffer (the copies, OpenGL ES 3.0.6 §3.8.5):
    /// its size, its format facts (the drawing buffer is `RGBA8`, or `RGB8`
    /// with `alpha: false`) and the attached texture image; the errors of
    /// [`Context::read_source`].
    pub(super) fn read_image(
        &self,
    ) -> Result<([u32; 2], super::textures::FormatInfo, Option<Attached>), ErrorCode> {
        let Some(id) = self.shadow.framebuffers.read else {
            if self.shadow.framebuffers.default_read == ColorBuffer::None {
                return Err(ErrorCode::InvalidOperation);
            }
            let (width, height) = self.size();
            let format = if self.attributes.alpha {
                swb_gpu_ipc::SizedFormat::Rgba8
            } else {
                swb_gpu_ipc::SizedFormat::Rgb8
            };
            return Ok(([width, height], format_info(format), None));
        };
        if self.framebuffer_status(id) != FRAMEBUFFER_COMPLETE {
            return Err(ErrorCode::InvalidFramebufferOperation);
        }
        let state = self.shadow.framebuffers.framebuffers.get(&id);
        let point = state.and_then(|s| (0..6).find(|&p| color_buffer(p) == s.read_buffer));
        let attached = point.and_then(|i| state.and_then(|s| s.points[i]));
        match attached.and_then(|a| self.attached_image(a).map(|(size, info)| (size, info, a))) {
            Some((size, info, a)) => Ok((size, info, Some(a))),
            None => Err(ErrorCode::InvalidOperation),
        }
    }

    /// The class of the values of the color buffer at draw buffer `i` of
    /// the draw framebuffer; `None` for `NONE` or no image (the drawing
    /// buffer is normalized fixed point at draw buffer 0 when it is
    /// `BACK`).
    pub(super) fn draw_buffer_class(&self, i: usize) -> Option<ValueClass> {
        let Some(id) = self.shadow.framebuffers.draw else {
            let back = i == 0 && self.shadow.framebuffers.default_draw == ColorBuffer::Back;
            return back.then_some(ValueClass::Float);
        };
        let state = self.shadow.framebuffers.framebuffers.get(&id)?;
        let buffer = *state.draw_buffers.get(i)?;
        let point = (0..6).find(|&p| color_buffer(p) == buffer)?;
        let attached = state.points[point]?;
        self.attached_image(attached).map(|(_, info)| info.class)
    }

    /// The stencil bits of the draw framebuffer (8 or 0: every stencil
    /// format of WebGL 2 has 8).
    pub(super) fn draw_stencil_bits(&self) -> u32 {
        let has = match self.shadow.framebuffers.draw {
            None => self.attributes.stencil,
            Some(id) => self
                .shadow
                .framebuffers
                .framebuffers
                .get(&id)
                .and_then(|f| f.points[STENCIL])
                .and_then(|a| self.attached_image(a))
                .is_some_and(|(_, info)| info.stencil),
        };
        if has { 8 } else { 0 }
    }

    /// The textures (and levels) attached to the draw framebuffer.
    pub(super) fn draw_attachments(&self) -> Vec<Attached> {
        self.shadow
            .framebuffers
            .draw
            .and_then(|id| self.shadow.framebuffers.framebuffers.get(&id))
            .map(|f| f.points.iter().flatten().copied().collect())
            .unwrap_or_default()
    }

    /// `drawBuffers` (OpenGL ES 3.0.6 §4.2.1, WebGL 2 §5.14.6): at most
    /// `MAX_DRAW_BUFFERS` (`INVALID_VALUE`); the drawing buffer takes one
    /// `BACK` or `NONE`, a framebuffer `COLOR_ATTACHMENTi` or `NONE` at
    /// place `i` (`INVALID_OPERATION`); other names are `INVALID_ENUM`.
    pub(crate) fn draw_buffers(&mut self, buffers: &[u32]) {
        if !self.live() {
            return;
        }
        if buffers.len() > self.limits.count(MAX_DRAW_BUFFERS) as usize {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let named = |b: u32| {
            b == NONE || b == BACK || (COLOR_ATTACHMENT0..=COLOR_ATTACHMENT15).contains(&b)
        };
        if !buffers.iter().all(|&b| named(b)) {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let draw = self.shadow.framebuffers.draw;
        let list: Option<Vec<ColorBuffer>> = if draw.is_none() {
            match buffers {
                [b] if *b == BACK || *b == NONE => ColorBuffer::from_gl(*b).map(|b| vec![b]),
                _ => None,
            }
        } else {
            buffers
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    if b == NONE {
                        Some(ColorBuffer::None)
                    } else if b == COLOR_ATTACHMENT0 + i as u32 {
                        Some(color_buffer(i))
                    } else {
                        None
                    }
                })
                .collect()
        };
        let Some(list) = list else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        match draw.and_then(|id| self.shadow.framebuffers.framebuffers.get_mut(&id)) {
            Some(state) => {
                let mut all = [ColorBuffer::None; 6];
                for (slot, b) in all.iter_mut().zip(&list) {
                    *slot = *b;
                }
                state.draw_buffers = all;
            }
            None => {
                self.shadow.framebuffers.default_draw =
                    list.first().copied().unwrap_or(ColorBuffer::None);
            }
        }
        self.record(&Command::DrawBuffers { buffers: list });
    }

    /// `readBuffer` (OpenGL ES 3.0.6 §4.3.1): the drawing buffer takes
    /// `BACK` or `NONE`, a framebuffer `NONE` or a color attachment below
    /// `MAX_COLOR_ATTACHMENTS` (`INVALID_OPERATION`); other names are
    /// `INVALID_ENUM`.
    pub(crate) fn read_buffer(&mut self, source: u32) {
        if !self.live() {
            return;
        }
        // A name below the color attachments other than `NONE` and `BACK`
        // is `INVALID_ENUM`; any name from `COLOR_ATTACHMENT0` up is a color
        // attachment (Chromium, measured: `COLOR_ATTACHMENT16` gives
        // `INVALID_OPERATION`).
        if source != NONE && source != BACK && source < COLOR_ATTACHMENT0 {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let read = self.shadow.framebuffers.read;
        let valid = match read {
            None => source == NONE || source == BACK,
            Some(_) => {
                source == NONE
                    || (source != BACK
                        && source - COLOR_ATTACHMENT0 < self.limits.count(MAX_COLOR_ATTACHMENTS))
            }
        };
        let buffer = ColorBuffer::from_gl(source).filter(|_| valid);
        let Some(buffer) = buffer else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        match read.and_then(|id| self.shadow.framebuffers.framebuffers.get_mut(&id)) {
            Some(state) => state.read_buffer = buffer,
            None => self.shadow.framebuffers.default_read = buffer,
        }
        self.record(&Command::ReadBuffer { source: buffer });
    }

    /// `getFramebufferAttachmentParameter` for texture attachments and the
    /// drawing buffer (OpenGL ES 3.0.6 §6.1.13): the object type, the
    /// texture, its level, cube face and layer, the component type.
    pub(crate) fn framebuffer_attachment_parameter(
        &mut self,
        target: u32,
        attachment: u32,
        pname: u32,
    ) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(target) = self.framebuffer_target(target) else {
            return Param::Null;
        };
        let Some(id) = self.bound_framebuffer(target) else {
            // The drawing buffer: `BACK`, `DEPTH` and `STENCIL`; a buffer
            // that the context attributes leave out is `NONE` (measured).
            let present = match attachment {
                BACK => true,
                0x1801 => self.attributes.depth,
                0x1802 => self.attributes.stencil,
                _ => {
                    self.error(ErrorCode::InvalidEnum);
                    return Param::Null;
                }
            };
            if pname == OBJECT_TYPE {
                return Param::Int(i64::from(if present { FRAMEBUFFER_DEFAULT } else { NONE }));
            }
            self.error(ErrorCode::InvalidEnum);
            return Param::Null;
        };
        let Some(a) = self.attachment_arg(attachment) else {
            return Param::Null;
        };
        let Some(state) = self.shadow.framebuffers.framebuffers.get(&id) else {
            return Param::Null;
        };
        let attached = if a == Attachment::DepthStencil {
            if state.points[DEPTH] != state.points[STENCIL] {
                self.error(ErrorCode::InvalidOperation);
                return Param::Null;
            }
            state.points[DEPTH]
        } else {
            state.points[point(a)]
        };
        let Some(attached) = attached else {
            return match pname {
                OBJECT_TYPE => Param::Int(i64::from(NONE)),
                OBJECT_NAME => Param::Null,
                _ => {
                    self.error(ErrorCode::InvalidOperation);
                    Param::Null
                }
            };
        };
        match pname {
            OBJECT_TYPE => Param::Int(i64::from(TEXTURE)),
            OBJECT_NAME => Param::Object(ObjectKind::Texture, attached.texture),
            TEXTURE_LEVEL => Param::Int(i64::from(attached.level)),
            TEXTURE_CUBE_MAP_FACE => {
                Param::Int(if attached.target == TextureImageTarget::Texture2d {
                    0
                } else {
                    i64::from(attached.target.gl())
                })
            }
            TEXTURE_LAYER => Param::Int(0),
            COMPONENT_TYPE => {
                let class = self.attached_image(attached).map(|(_, info)| info.class);
                Param::Int(match class {
                    Some(ValueClass::Int) => 0x1404,
                    Some(ValueClass::Uint) => 0x1405,
                    _ => 0x8C17, // UNSIGNED_NORMALIZED
                })
            }
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// The `getParameter` answers of the framebuffer state, `None` for
    /// another name.
    pub(super) fn framebuffer_parameter(&self, pname: u32, draw_buffers: u32) -> Option<Param> {
        let f = &self.shadow.framebuffers;
        let binding = |id: Option<u32>| {
            id.map_or(Param::Null, |id| Param::Object(ObjectKind::Framebuffer, id))
        };
        let buffer = |b: ColorBuffer| Param::Int(i64::from(b.gl()));
        match pname {
            0x8CA6 => Some(binding(f.draw)), // DRAW_FRAMEBUFFER_BINDING
            0x8CAA => Some(binding(f.read)), // READ_FRAMEBUFFER_BINDING
            0x0C02 => Some(buffer(
                match f.read.and_then(|id| f.framebuffers.get(&id)) {
                    Some(state) => state.read_buffer,
                    None => f.default_read,
                },
            )),
            // DRAW_BUFFER0 to DRAW_BUFFER15.
            0x8825..=0x8834 if pname - 0x8825 < draw_buffers => {
                let i = (pname - 0x8825) as usize;
                Some(buffer(
                    match f.draw.and_then(|id| f.framebuffers.get(&id)) {
                        Some(state) => state
                            .draw_buffers
                            .get(i)
                            .copied()
                            .unwrap_or(ColorBuffer::None),
                        // The drawing buffer: `BACK` at every place (Chromium,
                        // ADR 0060 section 14) unless `drawBuffers([NONE])`.
                        None => f.default_draw,
                    },
                ))
            }
            _ => None,
        }
    }
}
