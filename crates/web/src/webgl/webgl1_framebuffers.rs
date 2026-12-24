//! The framebuffer rules of WebGL 1 (§6.6 and §5.14.6, OpenGL ES 2.0.25
//! §4.4, ADR 0180 section 6) where they differ from WebGL 2:
//!
//! - `DEPTH_ATTACHMENT`, `STENCIL_ATTACHMENT` and
//!   `DEPTH_STENCIL_ATTACHMENT` are three attachment points. Two of them
//!   with an image are `FRAMEBUFFER_UNSUPPORTED`; each takes only an image
//!   of its own kind of format.
//! - With `WEBGL_draw_buffers`, color attachments of different formats are
//!   `FRAMEBUFFER_UNSUPPORTED`.
//! - `getFramebufferAttachmentParameter` knows no drawing buffer
//!   (`INVALID_OPERATION`) and, at a point without an image, only the
//!   object type.
//!
//! The driver has the depth and the stencil point of OpenGL ES 3.0: the
//! shadow keeps the three points of WebGL 1 beside them and gives the
//! driver the image of the depth point, or else of the depth-stencil
//! point, at its depth point, and the same for stencil. A framebuffer
//! that is complete here has one of the three, in the format of the point,
//! so that the driver's framebuffer is complete too.
//!
//! Chromium's answers: probe cases `webgl1-framebuffers` and
//! `webgl1-extensions`.

use swb_gpu_ipc::{Attachment, Command, ErrorCode, FramebufferTarget, TextureImageTarget};

use super::context::{Context, ObjectKind, Param};
use super::framebuffers::{
    Attached, DEPTH_POINT, FRAMEBUFFER_COMPLETE, FramebufferState, ImageFacts, STENCIL_POINT,
    WEBGL1_POINTS,
};
use swb_gpu_ipc::Extension;

const INCOMPLETE_ATTACHMENT: u32 = 0x8CD6;
const INCOMPLETE_MISSING_ATTACHMENT: u32 = 0x8CD7;
const INCOMPLETE_DIMENSIONS: u32 = 0x8CD9;
const FRAMEBUFFER_UNSUPPORTED: u32 = 0x8CDD;

/// The place of a depth or stencil attachment among the three points of
/// WebGL 1; `None` for a color attachment.
fn separate(attachment: Attachment) -> Option<usize> {
    match attachment {
        Attachment::Depth => Some(0),
        Attachment::Stencil => Some(1),
        Attachment::DepthStencil => Some(2),
        _ => None,
    }
}

/// The record that attaches `attached` (or nothing) at `attachment` of the
/// bound framebuffer.
fn attach(attachment: Attachment, attached: Option<Attached>) -> Command<'static> {
    let target = FramebufferTarget::Framebuffer;
    match attached {
        Some(Attached::Texture {
            texture,
            target: texture_target,
            level,
        }) => Command::FramebufferTexture2d {
            target,
            attachment,
            texture_target,
            texture: Some(texture),
            level,
        },
        Some(Attached::Renderbuffer(id)) => Command::FramebufferRenderbuffer {
            target,
            attachment,
            renderbuffer: Some(id),
        },
        // WebGL 1 attaches no layers.
        Some(Attached::Layer { .. }) | None => Command::FramebufferRenderbuffer {
            target,
            attachment,
            renderbuffer: None,
        },
    }
}

impl Context {
    /// `framebufferRenderbuffer` and `framebufferTexture2D` of a WebGL 1
    /// context at a depth or stencil attachment: sets the point of WebGL 1
    /// and gives the driver's points their images. False for a color
    /// attachment and for a WebGL 2 context (the caller goes on).
    pub(super) fn webgl1_set_attachment(
        &mut self,
        framebuffer: u32,
        attachment: Attachment,
        attached: Option<Attached>,
    ) -> bool {
        let Some(place) = separate(attachment).filter(|_| self.webgl1()) else {
            return false;
        };
        self.replace_point(framebuffer, WEBGL1_POINTS + place, attached);
        self.webgl1_sync_points(framebuffer);
        true
    }

    /// Puts `attached` at `point` of `framebuffer`, with the counts of the
    /// objects.
    fn replace_point(&mut self, framebuffer: u32, point: usize, attached: Option<Attached>) {
        let Some(state) = self.shadow.framebuffers.framebuffers.get_mut(&framebuffer) else {
            return;
        };
        let old = std::mem::replace(&mut state.points[point], attached);
        if let Some(new) = attached {
            self.hold_attachment(new, 1);
        }
        if let Some(old) = old {
            self.release_attachment(old);
        }
    }

    /// Gives the driver's depth and stencil points of `framebuffer` (which
    /// is bound) the images of the points of WebGL 1; records what
    /// changes. Does nothing in a WebGL 2 context.
    pub(super) fn webgl1_sync_points(&mut self, framebuffer: u32) {
        if !self.webgl1() {
            return;
        }
        let Some(state) = self.shadow.framebuffers.framebuffers.get(&framebuffer) else {
            return;
        };
        let [depth, stencil, both] = [0, 1, 2].map(|i| state.points[WEBGL1_POINTS + i]);
        let wanted = [
            (DEPTH_POINT, Attachment::Depth, depth.or(both)),
            (STENCIL_POINT, Attachment::Stencil, stencil.or(both)),
        ];
        for (point, attachment, attached) in wanted {
            let now = self
                .shadow
                .framebuffers
                .framebuffers
                .get(&framebuffer)
                .and_then(|s| s.points[point]);
            if now != attached {
                self.replace_point(framebuffer, point, attached);
                self.record(&attach(attachment, attached));
            }
        }
    }

    /// The completeness of a framebuffer of a WebGL 1 context (WebGL 1
    /// §6.6, OpenGL ES 2.0.25 §4.4.5, `WEBGL_draw_buffers`), in Chromium's
    /// order (measured: probe case `webgl1-draws`): two of the depth and
    /// stencil points, each attachment, the color formats, the sizes.
    pub(super) fn webgl1_framebuffer_status(&self, state: &FramebufferState) -> u32 {
        if state.points.iter().all(Option::is_none) {
            return INCOMPLETE_MISSING_ATTACHMENT;
        }
        let separate_points = state.points[WEBGL1_POINTS..].iter().flatten().count();
        if separate_points > 1 {
            return FRAMEBUFFER_UNSUPPORTED;
        }
        let mut images: Vec<ImageFacts> = Vec::new();
        let mut colors: Vec<(Attached, u32)> = Vec::new();
        for (i, slot) in state.points.iter().enumerate() {
            // The driver's depth and stencil points repeat the three.
            let Some(a) = slot.filter(|_| i != DEPTH_POINT && i != STENCIL_POINT) else {
                continue;
            };
            let Some(facts) = self.attached_image(a) else {
                return INCOMPLETE_ATTACHMENT;
            };
            let (depth, stencil) = (facts.info.depth, facts.info.stencil);
            let fits = match i.checked_sub(WEBGL1_POINTS) {
                Some(0) => depth && !stencil,
                Some(1) => stencil && !depth,
                Some(_) => depth && stencil,
                None => facts.info.color_renderable,
            };
            if !fits || facts.size.contains(&0) {
                return INCOMPLETE_ATTACHMENT;
            }
            if i < DEPTH_POINT {
                let bits = facts.info.bits.iter().map(|&b| u32::from(b)).sum();
                colors.push((a, bits));
            }
            images.push(facts);
        }
        // One image at two color attachments (as WebGL 2), or color
        // attachments with different bits for a pixel of the page's format
        // (Chrome 159, measured with 13 formats: `RGBA4`, `RGB5_A1` and
        // `RGB565` go together, `RGBA` and `RGB` floats do not).
        let repeated = colors.iter().enumerate().any(|(i, (a, bits))| {
            colors[i + 1..]
                .iter()
                .any(|(b, other)| a == b || bits != other)
        });
        if repeated {
            return FRAMEBUFFER_UNSUPPORTED;
        }
        if let Some(first) = images.first()
            && images.iter().any(|f| f.size != first.size)
        {
            return INCOMPLETE_DIMENSIONS;
        }
        FRAMEBUFFER_COMPLETE
    }

    /// `getFramebufferAttachmentParameter` of a WebGL 1 context, after the
    /// check of the target: the attachment (`INVALID_ENUM`), the drawing
    /// buffer (`INVALID_OPERATION`), then the name. A point without an
    /// image has only the object type (OpenGL ES 2.0.25 §6.1.3).
    pub(super) fn webgl1_attachment_parameter(&mut self, attachment: u32, pname: u32) -> Param {
        const OBJECT_TYPE: u32 = 0x8CD0;
        const OBJECT_NAME: u32 = 0x8CD1;
        const TEXTURE_LEVEL: u32 = 0x8CD2;
        const TEXTURE_CUBE_MAP_FACE: u32 = 0x8CD3;
        const COLOR_ENCODING: u32 = 0x8210;
        const COMPONENT_TYPE: u32 = 0x8211;
        let Some(a) = self.attachment_arg(attachment) else {
            return Param::Null;
        };
        let Some(id) = self.shadow.framebuffers.draw else {
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        };
        let point = match separate(a) {
            Some(place) => WEBGL1_POINTS + place,
            None => (attachment - super::framebuffers::COLOR_ATTACHMENT0) as usize,
        };
        let attached = self
            .shadow
            .framebuffers
            .framebuffers
            .get(&id)
            .and_then(|state| state.points.get(point).copied().flatten());
        let int = |v: u32| Some(Param::Int(i64::from(v)));
        let answer = match (attached, pname) {
            // Without an image only the type has an answer.
            (None, OBJECT_TYPE) => int(0),
            // RENDERBUFFER, TEXTURE.
            (Some(Attached::Renderbuffer(_)), OBJECT_TYPE) => int(0x8D41),
            (Some(_), OBJECT_TYPE) => int(0x1702),
            (Some(Attached::Renderbuffer(id)), OBJECT_NAME) => {
                Some(Param::Object(ObjectKind::Renderbuffer, id))
            }
            (
                Some(Attached::Texture { texture, .. } | Attached::Layer { texture, .. }),
                OBJECT_NAME,
            ) => Some(Param::Object(ObjectKind::Texture, texture)),
            (Some(Attached::Texture { level, .. }), TEXTURE_LEVEL) => int(level),
            (Some(Attached::Texture { target, .. }), TEXTURE_CUBE_MAP_FACE) => {
                int(if target == TextureImageTarget::Texture2d {
                    0
                } else {
                    target.gl()
                })
            }
            // `EXT_sRGB`: SRGB_EXT or LINEAR.
            (Some(a), COLOR_ENCODING) if !self.lacks(Extension::Srgb) => {
                let srgb = self.attached_image(a).is_some_and(|f| f.info.srgb);
                int(if srgb { 0x8C40 } else { 0x2601 })
            }
            // The combined point has no component type (OpenGL ES 3.0.6
            // §6.1.13, as in a WebGL 2 context; Chrome 159, measured:
            // probe case `read-format-parameters`).
            (Some(_), COMPONENT_TYPE) if a == Attachment::DepthStencil => {
                self.error(ErrorCode::InvalidOperation);
                return Param::Null;
            }
            // `WEBGL_color_buffer_float`, `EXT_color_buffer_half_float`:
            // FLOAT or UNSIGNED_NORMALIZED_EXT (the member layer lets the
            // name through with one of them).
            (Some(a), COMPONENT_TYPE) => {
                let float = self
                    .attached_image(a)
                    .is_some_and(|f| f.info.kind == super::formats::Kind::Float);
                int(if float { 0x1406 } else { 0x8C17 })
            }
            _ => None,
        };
        answer.unwrap_or_else(|| {
            self.error(ErrorCode::InvalidEnum);
            Param::Null
        })
    }
}
