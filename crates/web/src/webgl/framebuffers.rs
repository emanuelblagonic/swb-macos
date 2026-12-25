//! Framebuffers of a context (WebGL 2 §5.14.6, OpenGL ES 3.0.6 §4.2.1 and
//! §4.4): the objects with their attachments (texture images, layers of 3D
//! and 2D array textures, renderbuffers), draw buffers and read buffer, the
//! draw and read bindings, and the completeness rules of OpenGL ES 3.0.6
//! §4.4.4 with WebGL's additions (WebGL 1 §6.6: depth and stencil
//! attachments of different images are `FRAMEBUFFER_UNSUPPORTED`), computed
//! on the shadow (ADR 0060 section 3).
//!
//! Chromium's answers (probe cases
//! `framebuffer-renderbuffer-calls`, `framebuffer-texture-params` and
//! `framebuffer-layer-calls`) add: one image at two color attachments is
//! `FRAMEBUFFER_UNSUPPORTED`; attachments of different sample counts are
//! `FRAMEBUFFER_INCOMPLETE_MULTISAMPLE`; a layer past the depth of its level
//! has no image (`FRAMEBUFFER_INCOMPLETE_ATTACHMENT`).
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>

use std::collections::HashMap;

use swb_gpu_ipc::{
    Attachment, ColorBuffer, Command, ErrorCode, FramebufferTarget, ImageTarget,
    TextureImageTarget, TextureTarget,
};

use super::context::{Context, ObjectKind, ObjectRef, Param};
use super::formats::Kind;
use super::limits::{MAX_COLOR_ATTACHMENTS, MAX_DRAW_BUFFERS};
use super::textures::{FormatInfo, format_info};
use super::uniforms::ValueClass;

/// The most framebuffers of a context (ADR 0060 section 6).
pub(crate) const MAX_FRAMEBUFFERS: usize = 65_536;

/// `checkFramebufferStatus` answers.
pub(crate) const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const INCOMPLETE_ATTACHMENT: u32 = 0x8CD6;
const INCOMPLETE_MISSING_ATTACHMENT: u32 = 0x8CD7;
const INCOMPLETE_DIMENSIONS: u32 = 0x8CD9;
const FRAMEBUFFER_UNSUPPORTED: u32 = 0x8CDD;
const INCOMPLETE_MULTISAMPLE: u32 = 0x8D56;

const NONE: u32 = 0;
const BACK: u32 = 0x0405;
pub(super) const COLOR_ATTACHMENT0: u32 = 0x8CE0;
/// `COLOR_ATTACHMENT15`, the last name of the enum.
const COLOR_ATTACHMENT15: u32 = 0x8CEF;
/// `DEPTH` and `STENCIL`: attachments of the drawing buffer.
const DEPTH: u32 = 0x1801;
const STENCIL: u32 = 0x1802;
const RENDERBUFFER: u32 = 0x8D41;

// `getFramebufferAttachmentParameter` names.
const OBJECT_TYPE: u32 = 0x8CD0;
const OBJECT_NAME: u32 = 0x8CD1;
const TEXTURE_LEVEL: u32 = 0x8CD2;
const TEXTURE_CUBE_MAP_FACE: u32 = 0x8CD3;
const TEXTURE_LAYER: u32 = 0x8CD4;
const COLOR_ENCODING: u32 = 0x8210;
const COMPONENT_TYPE: u32 = 0x8211;
const RED_SIZE: u32 = 0x8212;
const STENCIL_SIZE: u32 = 0x8217;
const TEXTURE: u32 = 0x1702;
const FRAMEBUFFER_DEFAULT: u32 = 0x8218;
const LINEAR: u32 = 0x2601;
const SRGB: u32 = 0x8C40;

// Formats of the drawing buffer (ADR 0060 section 4).
const DEPTH_COMPONENT24: u32 = 0x81A6;
const DEPTH24_STENCIL8: u32 = 0x88F0;
const STENCIL_INDEX8: u32 = 0x8D48;

/// An attachment of a framebuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Attached {
    /// A 2D texture image or a cube map face (`framebufferTexture2D`).
    Texture {
        texture: u32,
        target: TextureImageTarget,
        level: u32,
    },
    /// A layer of a 3D or 2D array texture (`framebufferTextureLayer`).
    Layer {
        texture: u32,
        level: u32,
        layer: u32,
    },
    /// A renderbuffer (`framebufferRenderbuffer`).
    Renderbuffer(u32),
}

impl Attached {
    /// The texture of a texture attachment.
    pub(super) fn texture(self) -> Option<u32> {
        match self {
            Attached::Texture { texture, .. } | Attached::Layer { texture, .. } => Some(texture),
            Attached::Renderbuffer(_) => None,
        }
    }

    /// The object of the attachment without its image: two attachments
    /// of one texture or of one renderbuffer are equal here.
    pub(super) fn object(self) -> (bool, u32) {
        match self {
            Attached::Texture { texture, .. } | Attached::Layer { texture, .. } => (true, texture),
            Attached::Renderbuffer(id) => (false, id),
        }
    }

    /// The level of a texture attachment (0 for a renderbuffer).
    pub(super) fn level(self) -> u32 {
        match self {
            Attached::Texture { level, .. } | Attached::Layer { level, .. } => level,
            Attached::Renderbuffer(_) => 0,
        }
    }

    /// True if the attachment is the image `layer` of `level` of
    /// `texture` at `target` (a copy's destination; the layer counts for
    /// the 3D targets only).
    pub(super) fn is_image(
        self,
        texture: u32,
        target: ImageTarget,
        level: u32,
        layer: u32,
    ) -> bool {
        match self {
            Attached::Texture {
                texture: t,
                target: tt,
                level: l,
            } => t == texture && l == level && tt.gl() == target.gl(),
            Attached::Layer {
                texture: t,
                level: l,
                layer: y,
            } => t == texture && l == level && y == layer && target.is_3d(),
            Attached::Renderbuffer(_) => false,
        }
    }
}

/// What the completeness rules, the blits and the queries need of an
/// attached image (or of a buffer of the drawing buffer).
#[derive(Clone, Copy, Debug)]
pub(super) struct ImageFacts {
    pub(super) size: [u32; 2],
    pub(super) info: FormatInfo,
    pub(super) samples: u32,
    /// The sized internal format (0 for the luminance and alpha formats,
    /// which have none).
    pub(super) format: u32,
}

impl ImageFacts {
    /// The depth and stencil bits of the image.
    fn depth_stencil_bits(&self) -> (u32, u32) {
        match self.format {
            0x81A5 => (16, 0),            // DEPTH_COMPONENT16
            DEPTH_COMPONENT24 => (24, 0), // DEPTH_COMPONENT24
            0x8CAC => (32, 0),            // DEPTH_COMPONENT32F
            DEPTH24_STENCIL8 => (24, 8),  // DEPTH24_STENCIL8
            0x8CAD => (32, 8),            // DEPTH32F_STENCIL8
            STENCIL_INDEX8 => (0, 8),     // STENCIL_INDEX8
            _ => (0, 0),
        }
    }

    /// `FRAMEBUFFER_ATTACHMENT_COMPONENT_TYPE`.
    fn component_type(&self) -> u32 {
        const UNSIGNED_NORMALIZED: u32 = 0x8C17;
        const FLOAT: u32 = 0x1406;
        const UNSIGNED_INT: u32 = 0x1405;
        match self.info.kind {
            Kind::Snorm => 0x8F9C, // SIGNED_NORMALIZED
            Kind::Float => FLOAT,
            Kind::Int => 0x1404, // INT
            Kind::Uint => UNSIGNED_INT,
            // Stencil alone, the floating-point depth formats, the others.
            Kind::Depth if self.format == STENCIL_INDEX8 => UNSIGNED_INT,
            Kind::Depth if matches!(self.format, 0x8CAC | 0x8CAD) => FLOAT,
            Kind::Unorm | Kind::Depth => UNSIGNED_NORMALIZED,
        }
    }

    /// A size query (`RED_SIZE` to `STENCIL_SIZE`).
    fn bits(&self, pname: u32) -> u32 {
        let (depth, stencil) = self.depth_stencil_bits();
        match pname {
            0x8212..=0x8215 => u32::from(self.info.bits[(pname - RED_SIZE) as usize]),
            0x8216 => depth,
            _ => stencil,
        }
    }
}

/// The format facts of `STENCIL_INDEX8` (a renderbuffer format only).
pub(super) fn stencil_index8_info() -> FormatInfo {
    FormatInfo {
        bytes: 1,
        kind: Kind::Depth,
        class: ValueClass::Uint,
        color_renderable: false,
        filterable: false,
        depth: false,
        stencil: true,
        components: 0,
        bits: [0; 4],
        srgb: false,
        uploads: &[],
    }
}

/// The attachment points of a framebuffer: the six color attachments,
/// depth and stencil (`DEPTH_STENCIL_ATTACHMENT` sets both), and the
/// depth, stencil and depth-stencil points of a WebGL 1 context, which
/// has three (`webgl1_framebuffers.rs`; empty in a WebGL 2 context).
const POINTS: usize = 11;
pub(super) const DEPTH_POINT: usize = 6;
pub(super) const STENCIL_POINT: usize = 7;
pub(super) const WEBGL1_POINTS: usize = 8;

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
    pub(super) default_draw: ColorBuffer,
    pub(super) default_read: ColorBuffer,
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
        Attachment::Depth | Attachment::DepthStencil => DEPTH_POINT,
        Attachment::Stencil => STENCIL_POINT,
    }
}

/// The points of an attachment (`DEPTH_STENCIL_ATTACHMENT` has two).
fn points_of(attachment: Attachment) -> &'static [usize] {
    match attachment {
        Attachment::DepthStencil => &[DEPTH_POINT, STENCIL_POINT],
        Attachment::Depth => &[DEPTH_POINT],
        Attachment::Stencil => &[STENCIL_POINT],
        Attachment::Color0 => &[0],
        Attachment::Color1 => &[1],
        Attachment::Color2 => &[2],
        Attachment::Color3 => &[3],
        Attachment::Color4 => &[4],
        Attachment::Color5 => &[5],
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
pub(super) fn color_buffer(i: usize) -> ColorBuffer {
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
    pub(super) fn framebuffer_target(&mut self, target: u32) -> Option<FramebufferTarget> {
        let target = FramebufferTarget::from_gl(target);
        if target.is_none() {
            self.error(ErrorCode::InvalidEnum);
        }
        target
    }

    /// The framebuffer bound to `target` for a change (`FRAMEBUFFER` is
    /// the draw framebuffer).
    pub(super) fn bound_framebuffer(&self, target: FramebufferTarget) -> Option<u32> {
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
                let Some(id) = self.object_arg(
                    object,
                    |shadow, id| shadow.framebuffers.framebuffers.contains_key(&id),
                    ErrorCode::InvalidOperation,
                ) else {
                    return;
                };
                if let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&id) {
                    state.bound = true;
                }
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
    /// §4.4.1); its attachments let go of their images.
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
            self.release_attachment(attached);
        }
    }

    /// One attachment point let go of `attached`'s object.
    pub(super) fn release_attachment(&mut self, attached: Attached) {
        match attached {
            Attached::Texture { texture, .. } | Attached::Layer { texture, .. } => {
                if let Some(t) = self.shadow.textures.textures.get_mut(&texture) {
                    t.attachments = t.attachments.saturating_sub(1);
                }
                self.end_texture_if_free(texture);
            }
            Attached::Renderbuffer(id) => {
                if let Some(r) = self.shadow.renderbuffers.objects.get_mut(&id) {
                    r.attachments = r.attachments.saturating_sub(1);
                }
                self.end_renderbuffer_if_free(id);
            }
        }
    }

    /// One more attachment point has `attached`'s object.
    pub(super) fn hold_attachment(&mut self, attached: Attached, points: u32) {
        match attached {
            Attached::Texture { texture, .. } | Attached::Layer { texture, .. } => {
                if let Some(t) = self.shadow.textures.textures.get_mut(&texture) {
                    t.attachments += points;
                }
            }
            Attached::Renderbuffer(id) => {
                if let Some(r) = self.shadow.renderbuffers.objects.get_mut(&id) {
                    r.attachments += points;
                }
            }
        }
    }

    /// A deleted object leaves the attachments of the bound framebuffers
    /// (OpenGL ES 3.0.6 §4.4.2.3 for textures, §4.4.2.2 for renderbuffers);
    /// `matches` names its attachments. The GPU process's driver does the
    /// same at its delete.
    pub(super) fn detach_from_bound_framebuffers(&mut self, matches: impl Fn(Attached) -> bool) {
        let f = &self.shadow.framebuffers;
        let mut bound = vec![f.draw, f.read];
        bound.dedup();
        let mut released = Vec::new();
        for id in bound.into_iter().flatten() {
            let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&id) else {
                continue;
            };
            for slot in &mut state.points {
                if let Some(a) = *slot
                    && matches(a)
                {
                    *slot = None;
                    released.push(a);
                }
            }
        }
        for attached in released {
            self.release_attachment(attached);
        }
        if let Some(id) = self.shadow.framebuffers.draw {
            self.webgl1_sync_points(id);
        }
    }

    /// Attaches `attached` (or nothing) at `attachment` of `framebuffer`
    /// and records `command`.
    fn set_attachment(
        &mut self,
        framebuffer: u32,
        attachment: Attachment,
        attached: Option<Attached>,
        command: &Command<'_>,
    ) {
        if self.webgl1_set_attachment(framebuffer, attachment, attached) {
            return;
        }
        let points = points_of(attachment);
        let mut released = Vec::new();
        if let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&framebuffer) {
            for &p in points {
                if let Some(old) = std::mem::replace(&mut state.points[p], attached) {
                    released.push(old);
                }
            }
        }
        if let Some(a) = attached {
            self.hold_attachment(a, points.len() as u32);
        }
        for old in released {
            self.release_attachment(old);
        }
        self.record(command);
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
        // WebGL 1 takes level 0 only, without `OES_fbo_render_mipmap`.
        if level != 0 && self.lacks(swb_gpu_ipc::Extension::FboRenderMipmap) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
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
                Some(Attached::Texture {
                    texture: id,
                    target: textarget,
                    level: level.cast_unsigned(),
                })
            }
        };
        let command = Command::FramebufferTexture2d {
            target,
            attachment,
            texture_target: textarget,
            texture: attached.and_then(Attached::texture),
            level: attached.map_or(0, Attached::level),
        };
        self.set_attachment(framebuffer, attachment, attached, &command);
    }

    /// `framebufferTextureLayer` (OpenGL ES 3.0.6 §4.4.2.4, WebGL 2
    /// §5.14.6), in Chromium's order (probe case
    /// `framebuffer-layer-calls`): the target and the attachment
    /// (`INVALID_ENUM`), the bound framebuffer, the texture and its target
    /// (3D or 2D array, `INVALID_OPERATION`), the level and the layer
    /// against the limits of the target (`INVALID_VALUE`). `null` detaches
    /// without a check of the level or the layer.
    pub(crate) fn framebuffer_texture_layer(
        &mut self,
        target: u32,
        attachment: u32,
        texture: Option<ObjectRef>,
        level: i32,
        layer: i32,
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
        let Some(framebuffer) = self.bound_framebuffer(target) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let attached = match texture {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let kind = self
                    .shadow
                    .textures
                    .textures
                    .get(&id)
                    .filter(|t| !t.deleted)
                    .and_then(|t| t.target);
                let Some(kind @ (TextureTarget::Texture3d | TextureTarget::Texture2dArray)) = kind
                else {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                };
                let (side, layers) = self.max_sides(kind);
                let max_level = side.max(1).ilog2();
                if level < 0
                    || layer < 0
                    || level.cast_unsigned() > max_level
                    || layer.cast_unsigned() >= layers
                {
                    self.error(ErrorCode::InvalidValue);
                    return;
                }
                Some(Attached::Layer {
                    texture: id,
                    level: level.cast_unsigned(),
                    layer: layer.cast_unsigned(),
                })
            }
        };
        let (level, layer) = match attached {
            Some(Attached::Layer { level, layer, .. }) => (level, layer),
            _ => (0, 0),
        };
        let command = Command::FramebufferTextureLayer {
            target,
            attachment,
            texture: attached.and_then(Attached::texture),
            level,
            layer,
        };
        self.set_attachment(framebuffer, attachment, attached, &command);
    }

    /// `framebufferRenderbuffer` (OpenGL ES 3.0.6 §4.4.2.3): the target,
    /// the attachment and `renderbuffertarget` (`INVALID_ENUM`), the bound
    /// framebuffer, then a renderbuffer of another context, a deleted one
    /// or one that was never bound (`INVALID_OPERATION`; Chromium,
    /// measured: probe case `framebuffer-renderbuffer-calls`).
    pub(crate) fn framebuffer_renderbuffer(
        &mut self,
        target: u32,
        attachment: u32,
        renderbuffer_target: u32,
        renderbuffer: Option<ObjectRef>,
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
        if renderbuffer_target != RENDERBUFFER {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        let Some(framebuffer) = self.bound_framebuffer(target) else {
            self.error(ErrorCode::InvalidOperation);
            return;
        };
        let attached = match renderbuffer {
            None => None,
            Some(object) => {
                let Some(id) = self.own(object) else { return };
                let usable = self
                    .shadow
                    .renderbuffers
                    .objects
                    .get(&id)
                    .is_some_and(|r| !r.deleted && r.bound_once);
                if !usable {
                    self.error(ErrorCode::InvalidOperation);
                    return;
                }
                Some(Attached::Renderbuffer(id))
            }
        };
        let command = Command::FramebufferRenderbuffer {
            target,
            attachment,
            renderbuffer: match attached {
                Some(Attached::Renderbuffer(id)) => Some(id),
                _ => None,
            },
        };
        self.set_attachment(framebuffer, attachment, attached, &command);
    }

    /// An attachment argument: `INVALID_ENUM` for a name that is not an
    /// attachment, also a color attachment past `MAX_COLOR_ATTACHMENTS`
    /// (Chromium, measured: probe case `framebuffer-calls`; OpenGL ES 3.0.6
    /// §4.4.2.4 says `INVALID_OPERATION`).
    pub(super) fn attachment_arg(&mut self, attachment: u32) -> Option<Attachment> {
        let color = attachment.wrapping_sub(COLOR_ATTACHMENT0);
        let a = Attachment::from_gl(attachment)
            .filter(|_| color >= 16 || color < self.limits.count(MAX_COLOR_ATTACHMENTS));
        if a.is_none() {
            self.error(ErrorCode::InvalidEnum);
        }
        a
    }

    /// The facts of an attached image; `None` if it has no image (no image
    /// at the level or face, a layer past the depth of the level, a
    /// renderbuffer without storage, a deleted object's state gone), and
    /// for an image that no framebuffer can use
    /// ([`super::textures::TextureState::attachable`]; Chromium, measured
    /// in both versions: probe case `fbo-rules`).
    pub(super) fn attached_image(&self, a: Attached) -> Option<ImageFacts> {
        let texture_facts = |texture: u32, face: u32, level: u32, layer: Option<u32>| {
            let state = self.shadow.textures.textures.get(&texture)?;
            let image = state.image(face, level)?;
            if layer.is_some_and(|l| l >= image.size[2]) {
                return None;
            }
            if !state.attachable(level) {
                return None;
            }
            Some(ImageFacts {
                size: [image.size[0], image.size[1]],
                info: self.texture_info(image.format),
                samples: 0,
                format: image
                    .format
                    .effective()
                    .map_or(0, swb_gpu_ipc::SizedFormat::gl),
            })
        };
        match a {
            Attached::Texture {
                texture,
                target,
                level,
            } => {
                let face = match target {
                    TextureImageTarget::Texture2d => 0,
                    other => other.gl() - TextureImageTarget::CubeMapPositiveX.gl(),
                };
                texture_facts(texture, face, level, None)
            }
            Attached::Layer {
                texture,
                level,
                layer,
            } => texture_facts(texture, 0, level, Some(layer)),
            Attached::Renderbuffer(id) => self.renderbuffer_image(id),
        }
    }

    /// The color buffer of the drawing buffer: `RGBA8` (`RGB8` with `alpha:
    /// false`) or the format of `drawingBufferStorage`, multisampled with
    /// `antialias` (ADR 0060 section 4).
    pub(super) fn default_color_image(&self) -> ImageFacts {
        let (format, sized) = self.drawing_color_format();
        ImageFacts {
            size: [self.size().0, self.size().1],
            info: format_info(sized),
            samples: self.default_samples(),
            format,
        }
    }

    /// The depth and stencil buffer of the drawing buffer, if it has one:
    /// `DEPTH_COMPONENT24`, `STENCIL_INDEX8` or `DEPTH24_STENCIL8`.
    pub(super) fn default_depth_image(&self) -> Option<ImageFacts> {
        let (format, info) = match (self.attributes.depth, self.attributes.stencil) {
            (false, false) => return None,
            (true, false) => (
                DEPTH_COMPONENT24,
                format_info(swb_gpu_ipc::SizedFormat::DepthComponent24),
            ),
            (false, true) => (STENCIL_INDEX8, stencil_index8_info()),
            (true, true) => (
                DEPTH24_STENCIL8,
                format_info(swb_gpu_ipc::SizedFormat::Depth24Stencil8),
            ),
        };
        Some(ImageFacts {
            size: [self.size().0, self.size().1],
            info,
            samples: self.default_samples(),
            format,
        })
    }

    /// The samples of the drawing buffer's buffers.
    fn default_samples(&self) -> u32 {
        if self.attributes.antialias {
            super::drawing::SAMPLES.min(self.limits.count(super::limits::MAX_SAMPLES))
        } else {
            0
        }
    }

    /// The completeness of framebuffer `id` (OpenGL ES 3.0.6 §4.4.4.2, WebGL
    /// 1 §6.6, and Chromium's rules of the module docs).
    pub(super) fn framebuffer_status(&self, id: u32) -> u32 {
        let Some(state) = self.shadow.framebuffers.framebuffers.get(&id) else {
            return FRAMEBUFFER_COMPLETE;
        };
        if self.webgl1() {
            return self.webgl1_framebuffer_status(state);
        }
        if state.points.iter().all(Option::is_none) {
            return INCOMPLETE_MISSING_ATTACHMENT;
        }
        let mut images = Vec::new();
        for (i, slot) in state.points.iter().enumerate() {
            let Some(a) = *slot else { continue };
            let Some(facts) = self.attached_image(a) else {
                return INCOMPLETE_ATTACHMENT;
            };
            let fits = match i {
                DEPTH_POINT => facts.info.depth,
                STENCIL_POINT => facts.info.stencil,
                _ => facts.info.color_renderable,
            };
            if !fits || facts.size.contains(&0) {
                return INCOMPLETE_ATTACHMENT;
            }
            images.push(facts);
        }
        if let (Some(d), Some(s)) = (state.points[DEPTH_POINT], state.points[STENCIL_POINT])
            && d != s
        {
            return FRAMEBUFFER_UNSUPPORTED;
        }
        let colors: Vec<Attached> = state.points[..DEPTH_POINT]
            .iter()
            .flatten()
            .copied()
            .collect();
        if colors
            .iter()
            .enumerate()
            .any(|(i, a)| colors[i + 1..].contains(a))
        {
            return FRAMEBUFFER_UNSUPPORTED;
        }
        // Attachments of different sizes (WebGL 1 §6.6, kept by WebGL 2 in
        // Chromium, measured; OpenGL ES 3.0 allows them).
        if let Some(first) = images.first()
            && images.iter().any(|f| f.size != first.size)
        {
            return INCOMPLETE_DIMENSIONS;
        }
        if let Some(first) = images.first()
            && images.iter().any(|f| f.samples != first.samples)
        {
            return INCOMPLETE_MULTISAMPLE;
        }
        FRAMEBUFFER_COMPLETE
    }

    /// The samples of the images of framebuffer `id` (the largest; the
    /// same for all in a complete framebuffer).
    pub(super) fn framebuffer_samples(&self, id: u32) -> u32 {
        self.shadow
            .framebuffers
            .framebuffers
            .get(&id)
            .map_or(0, |state| {
                state
                    .points
                    .iter()
                    .flatten()
                    .filter_map(|a| self.attached_image(*a))
                    .map(|f| f.samples)
                    .max()
                    .unwrap_or(0)
            })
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

    /// The image of the read buffer of the read framebuffer (`readPixels`,
    /// OpenGL ES 3.0.6 §4.3.2, and the copies, §3.8.5): its size, its
    /// format facts (the drawing buffer is `RGBA8`, or `RGB8` with
    /// `alpha: false`, read resolved) and the attachment. Errors: an
    /// incomplete read framebuffer (`INVALID_FRAMEBUFFER_OPERATION`), a
    /// multisampled one, a read buffer `NONE` or one without an image
    /// (`INVALID_OPERATION`).
    pub(super) fn read_image(&self) -> Result<([u32; 2], FormatInfo, Option<Attached>), ErrorCode> {
        if let Some(id) = self.shadow.framebuffers.read
            && self.framebuffer_status(id) == FRAMEBUFFER_COMPLETE
            && self.framebuffer_samples(id) > 0
        {
            return Err(ErrorCode::InvalidOperation);
        }
        self.read_buffer_image()
    }

    /// [`Context::read_image`] without the rule for a multisampled
    /// framebuffer: the image whose format the read parameters name
    /// (`IMPLEMENTATION_COLOR_READ_FORMAT`).
    pub(super) fn read_buffer_image(
        &self,
    ) -> Result<([u32; 2], FormatInfo, Option<Attached>), ErrorCode> {
        let Some(id) = self.shadow.framebuffers.read else {
            if self.shadow.framebuffers.default_read == ColorBuffer::None {
                return Err(ErrorCode::InvalidOperation);
            }
            let image = self.default_color_image();
            return Ok((image.size, image.info, None));
        };
        if self.framebuffer_status(id) != FRAMEBUFFER_COMPLETE {
            return Err(ErrorCode::InvalidFramebufferOperation);
        }
        let attached = self.read_attachment();
        match attached.and_then(|a| self.attached_image(a).map(|f| (f, a))) {
            Some((facts, a)) => Ok((facts.size, facts.info, Some(a))),
            None => Err(ErrorCode::InvalidOperation),
        }
    }

    /// The attachment of the read buffer of the read framebuffer object.
    pub(super) fn read_attachment(&self) -> Option<Attached> {
        let state = self
            .shadow
            .framebuffers
            .read
            .and_then(|id| self.shadow.framebuffers.framebuffers.get(&id))?;
        let point = (0..6).find(|&p| color_buffer(p) == state.read_buffer)?;
        state.points[point]
    }

    /// The attachment at draw buffer `i` of the draw framebuffer object
    /// (`None` for `NONE`, the drawing buffer or no attachment).
    pub(super) fn draw_attachment(&self, i: usize) -> Option<Attached> {
        let state = self
            .shadow
            .framebuffers
            .draw
            .and_then(|id| self.shadow.framebuffers.framebuffers.get(&id))?;
        let buffer = *state.draw_buffers.get(i)?;
        let point = (0..6).find(|&p| color_buffer(p) == buffer)?;
        state.points[point]
    }

    /// The image at draw buffer `i` of the draw framebuffer (the drawing
    /// buffer's color buffer at draw buffer 0 when it is `BACK`).
    pub(super) fn draw_buffer_image(&self, i: usize) -> Option<ImageFacts> {
        if self.shadow.framebuffers.draw.is_none() {
            let back = i == 0 && self.shadow.framebuffers.default_draw == ColorBuffer::Back;
            return back.then(|| self.default_color_image());
        }
        self.draw_attachment(i).and_then(|a| self.attached_image(a))
    }

    /// `RED_BITS` to `STENCIL_BITS` (`pname`) of the draw framebuffer
    /// object (OpenGL ES 3.0.6 Table 6.35): the bits of the image at color
    /// attachment 0, at the depth point and at the stencil point; 0
    /// without an image, for an image without the component and for a
    /// color image that is not color-renderable. Chromium, measured in
    /// both versions: probe case `webgl1-draws`.
    pub(super) fn framebuffer_bits(&self, pname: u32) -> u32 {
        const RED_BITS: u32 = 0x0D52;
        let point = match pname {
            0x0D56 => DEPTH_POINT,
            0x0D57 => STENCIL_POINT,
            _ => 0,
        };
        let id = self.shadow.framebuffers.draw;
        let state = id.and_then(|id| self.shadow.framebuffers.framebuffers.get(&id));
        state
            .and_then(|state| state.points[point])
            .and_then(|a| self.attached_image(a))
            .filter(|facts| point != 0 || facts.info.color_renderable)
            .map_or(0, |facts| facts.bits(RED_SIZE + (pname - RED_BITS)))
    }

    /// The class of the values of the color buffer at draw buffer `i` of
    /// the draw framebuffer; `None` for `NONE` or no image (the drawing
    /// buffer is normalized fixed point at draw buffer 0 when it is
    /// `BACK`).
    pub(super) fn draw_buffer_class(&self, i: usize) -> Option<ValueClass> {
        self.draw_buffer_image(i).map(|f| f.info.class)
    }

    /// The image of the depth (`stencil` false) or stencil point of the
    /// framebuffer bound to `target` (or of the drawing buffer).
    pub(super) fn depth_stencil_image(
        &self,
        target: FramebufferTarget,
        stencil: bool,
    ) -> Option<ImageFacts> {
        let Some(id) = self.bound_framebuffer(target) else {
            return self.default_depth_image().filter(|f| {
                if stencil {
                    f.info.stencil
                } else {
                    f.info.depth
                }
            });
        };
        let point = if stencil { STENCIL_POINT } else { DEPTH_POINT };
        self.shadow
            .framebuffers
            .framebuffers
            .get(&id)
            .and_then(|f| f.points[point])
            .and_then(|a| self.attached_image(a))
    }

    /// The attachment of the depth or stencil point of the framebuffer
    /// object bound to `target`.
    pub(super) fn depth_stencil_attachment(
        &self,
        target: FramebufferTarget,
        stencil: bool,
    ) -> Option<Attached> {
        let id = self.bound_framebuffer(target)?;
        let point = if stencil { STENCIL_POINT } else { DEPTH_POINT };
        self.shadow
            .framebuffers
            .framebuffers
            .get(&id)
            .and_then(|f| f.points[point])
    }

    /// The stencil bits of the draw framebuffer (8 or 0: every stencil
    /// format of WebGL 2 has 8).
    pub(super) fn draw_stencil_bits(&self) -> u32 {
        let has = self
            .depth_stencil_image(FramebufferTarget::DrawFramebuffer, true)
            .is_some_and(|f| f.info.stencil);
        if has { 8 } else { 0 }
    }

    /// The attachments of the draw framebuffer.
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

    /// `getFramebufferAttachmentParameter` (OpenGL ES 3.0.6 §6.1.13) in
    /// Chromium's answers (probe cases `framebuffer-renderbuffer-calls`,
    /// `framebuffer-texture-params`, `framebuffer-layer-calls`): the object
    /// type and name, the texture's level, cube face and layer, the bits of
    /// each component, the component type and the color encoding.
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
        if self.webgl1() {
            return self.webgl1_attachment_parameter(attachment, pname);
        }
        let Some(id) = self.bound_framebuffer(target) else {
            return self.default_attachment_parameter(attachment, pname);
        };
        let Some(a) = self.attachment_arg(attachment) else {
            return Param::Null;
        };
        let Some(state) = self.shadow.framebuffers.framebuffers.get(&id) else {
            return Param::Null;
        };
        let attached = if a == Attachment::DepthStencil {
            let (depth, stencil) = (state.points[DEPTH_POINT], state.points[STENCIL_POINT]);
            if depth.map(Attached::object) != stencil.map(Attached::object) {
                self.error(ErrorCode::InvalidOperation);
                return Param::Null;
            }
            if depth != stencil {
                return self.two_images_parameter(depth, pname);
            }
            depth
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
        let facts = self.attached_image(attached);
        let int = |v: u32| Param::Int(i64::from(v));
        let texture_only = |v: Option<u32>| v.map(int);
        let (level, face, layer) = match attached {
            Attached::Texture { target, level, .. } => (
                Some(level),
                Some(if target == TextureImageTarget::Texture2d {
                    0
                } else {
                    target.gl()
                }),
                Some(0),
            ),
            Attached::Layer { level, layer, .. } => (Some(level), Some(0), Some(layer)),
            Attached::Renderbuffer(_) => (None, None, None),
        };
        let answer = match pname {
            OBJECT_TYPE => Some(int(match attached {
                Attached::Renderbuffer(_) => RENDERBUFFER,
                _ => TEXTURE,
            })),
            OBJECT_NAME => Some(match attached {
                Attached::Renderbuffer(id) => Param::Object(ObjectKind::Renderbuffer, id),
                Attached::Texture { texture, .. } | Attached::Layer { texture, .. } => {
                    Param::Object(ObjectKind::Texture, texture)
                }
            }),
            TEXTURE_LEVEL => texture_only(level),
            TEXTURE_CUBE_MAP_FACE => texture_only(face),
            TEXTURE_LAYER => texture_only(layer),
            RED_SIZE..=STENCIL_SIZE => Some(int(facts.map_or(0, |f| f.bits(pname)))),
            COMPONENT_TYPE if a == Attachment::DepthStencil => {
                self.error(ErrorCode::InvalidOperation);
                return Param::Null;
            }
            COMPONENT_TYPE => Some(int(facts.map_or(NONE, |f| f.component_type()))),
            COLOR_ENCODING => Some(int(if facts.is_some_and(|f| f.info.srgb) {
                SRGB
            } else {
                LINEAR
            })),
            _ => None,
        };
        answer.unwrap_or_else(|| {
            self.error(ErrorCode::InvalidEnum);
            Param::Null
        })
    }

    /// `getFramebufferAttachmentParameter` of `DEPTH_STENCIL_ATTACHMENT`
    /// when the depth point and the stencil point have two images of one
    /// texture (other levels, layers or faces). Chromium, measured (probe
    /// case `depth-stencil-points`): the type and the name of the object
    /// are answered, the component type is `INVALID_OPERATION` as always
    /// for this attachment, and every other name is 0 with
    /// `INVALID_OPERATION`. Two objects are `INVALID_OPERATION` for every
    /// name (OpenGL ES 3.0.6 §6.1.13).
    fn two_images_parameter(&mut self, depth: Option<Attached>, pname: u32) -> Param {
        let texture = depth.and_then(Attached::texture);
        match (pname, texture) {
            (OBJECT_TYPE, Some(_)) => Param::Int(i64::from(TEXTURE)),
            (OBJECT_NAME, Some(texture)) => Param::Object(ObjectKind::Texture, texture),
            (
                TEXTURE_LEVEL
                | TEXTURE_CUBE_MAP_FACE
                | TEXTURE_LAYER
                | COLOR_ENCODING
                | RED_SIZE..=STENCIL_SIZE,
                _,
            ) => {
                self.error(ErrorCode::InvalidOperation);
                Param::Int(0)
            }
            (COMPONENT_TYPE, _) => {
                self.error(ErrorCode::InvalidOperation);
                Param::Null
            }
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// `getFramebufferAttachmentParameter` of the drawing buffer: `BACK`,
    /// `DEPTH` and `STENCIL` (other names `INVALID_ENUM`); a buffer that the
    /// context attributes leave out has the type `NONE` and every other
    /// name is `INVALID_OPERATION` (Chromium, measured).
    fn default_attachment_parameter(&mut self, attachment: u32, pname: u32) -> Param {
        let image = match attachment {
            BACK => Some(self.default_color_image()),
            DEPTH => self.default_depth_image().filter(|f| f.info.depth),
            STENCIL => self.default_depth_image().filter(|f| f.info.stencil),
            _ => {
                self.error(ErrorCode::InvalidEnum);
                return Param::Null;
            }
        };
        let int = |v: u32| Param::Int(i64::from(v));
        let Some(image) = image else {
            if pname == OBJECT_TYPE {
                return int(NONE);
            }
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        };
        match pname {
            OBJECT_TYPE => int(FRAMEBUFFER_DEFAULT),
            RED_SIZE..=STENCIL_SIZE => int(image.bits(pname)),
            // The drawing buffer's components are normalized, also those of
            // its stencil buffer (Chromium, measured).
            COMPONENT_TYPE => int(0x8C17),
            COLOR_ENCODING => int(LINEAR),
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
            // SAMPLE_BUFFERS and SAMPLES of a framebuffer object (the
            // drawing buffer's come from the attributes).
            0x80A8 | 0x80A9 if f.draw.is_some() => {
                let samples = f.draw.map_or(0, |id| self.framebuffer_samples(id));
                Some(Param::Int(i64::from(if pname == 0x80A9 {
                    samples
                } else {
                    u32::from(samples > 0)
                })))
            }
            _ => None,
        }
    }
}
