//! The images at the color attachment points of the page's framebuffers, on
//! macOS (ADR 0181 section 6).
//!
//! `mac/blits.rs` needs the size of an attached image. The driver gives the
//! name of the image, and its size by that name. But a framebuffer that is
//! not bound keeps an image that the page deletes, and then the name is
//! free, or belongs to another object. So the layer records which image it
//! attached where, and asks for the size of an image just before its
//! delete.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use super::mac_blits::MAX_BUFFERS;
use super::mac_levels::integer;
use crate::consts::{GL_COLOR_ATTACHMENT0, GL_READ_FRAMEBUFFER, GL_RENDERBUFFER};
use crate::context::GlContext;
use crate::loader::GlFunctions;
use crate::mac::consts::{
    GL_DRAW_FRAMEBUFFER_BINDING, GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME,
    GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE, GL_READ_FRAMEBUFFER_BINDING, GL_TEXTURE,
    GL_TEXTURE_CUBE_MAP,
};

/// An image as an attachment call names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Object {
    Renderbuffer(u32),
    Texture(u32),
}

/// The size of an image, and true for a renderbuffer with samples.
pub(super) type Extent = ([u32; 2], bool);

/// An image at an attachment point.
#[derive(Clone, Copy, Debug)]
struct Attached {
    object: Object,
    /// The level of a texture.
    level: u32,
    /// The image target of a face of a cube map, else 0.
    face: u32,
    /// The size, once the page deleted the image.
    deleted: Option<Extent>,
}

/// The color attachments of the framebuffers of a context, by the driver's
/// name of the framebuffer and the attachment point.
#[derive(Debug, Default)]
pub(crate) struct Attachments {
    framebuffers: RefCell<HashMap<u32, BTreeMap<u32, Attached>>>,
}

impl GlContext {
    /// After an attachment call: `object` (none: the point is empty now) is
    /// at `attachment` of the framebuffer bound to `target`, unless the
    /// driver refused the call.
    pub(super) fn note_attachment(
        &self,
        gl: &GlFunctions,
        target: u32,
        attachment: u32,
        object: Option<Object>,
        [level, face]: [u32; 2],
    ) {
        if !(GL_COLOR_ATTACHMENT0..GL_COLOR_ATTACHMENT0 + MAX_BUFFERS).contains(&attachment) {
            return;
        }
        let framebuffer = integer(gl, binding_of(target));
        if framebuffer == 0 || self.attached_object(target, attachment) != object {
            return;
        }
        let mut framebuffers = self.mac.attachments.framebuffers.borrow_mut();
        let points = framebuffers.entry(framebuffer).or_default();
        if let Some(object) = object {
            let attached = Attached {
                object,
                level,
                face: if is_face(face) { face } else { 0 },
                deleted: None,
            };
            points.insert(attachment, attached);
        } else {
            points.remove(&attachment);
        }
    }

    /// The image that the driver has at a point.
    fn attached_object(&self, target: u32, attachment: u32) -> Option<Object> {
        let parameter = |pname: u32| self.attachment_parameter(target, attachment, pname);
        let name = || parameter(GL_FRAMEBUFFER_ATTACHMENT_OBJECT_NAME);
        match parameter(GL_FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE) {
            GL_RENDERBUFFER => Some(Object::Renderbuffer(name())),
            GL_TEXTURE => Some(Object::Texture(name())),
            _ => None,
        }
    }

    /// Before the delete of an image: its size goes to each attachment
    /// point that has it. (The driver itself takes it away from the
    /// framebuffers that are bound, and names no image there afterwards.)
    pub(super) fn note_deleted(&self, gl: &GlFunctions, object: Object) {
        let mut framebuffers = self.mac.attachments.framebuffers.borrow_mut();
        let points = framebuffers.values_mut().flat_map(BTreeMap::values_mut);
        for point in points.filter(|p| p.object == object && p.deleted.is_none()) {
            point.deleted = match object {
                Object::Renderbuffer(name) => Some(self.renderbuffer_size(gl, name)),
                Object::Texture(name) => self
                    .texture_level_size(gl, name, point.level, point.face)
                    .map(|size| (size, false)),
            };
        }
    }

    /// After the delete of a framebuffer.
    pub(super) fn forget_framebuffer(&self, name: u32) {
        self.mac.attachments.framebuffers.borrow_mut().remove(&name);
    }

    /// The size of the image at `attachment` of the framebuffer bound to
    /// `target`, if the page deleted that image.
    pub(super) fn deleted_size(
        &self,
        gl: &GlFunctions,
        target: u32,
        attachment: u32,
    ) -> Option<Extent> {
        let framebuffer = integer(gl, binding_of(target));
        let framebuffers = self.mac.attachments.framebuffers.borrow();
        framebuffers.get(&framebuffer)?.get(&attachment)?.deleted
    }

    /// The color attachment points of the framebuffer `name` that got an
    /// image.
    pub(super) fn attachment_points(&self, name: u32) -> Vec<u32> {
        let framebuffers = self.mac.attachments.framebuffers.borrow();
        let points = framebuffers.get(&name);
        points.map_or_else(Vec::new, |points| points.keys().copied().collect())
    }
}

/// The query of the binding of the framebuffer target `target`
/// (`FRAMEBUFFER` is the draw framebuffer).
fn binding_of(target: u32) -> u32 {
    if target == GL_READ_FRAMEBUFFER {
        GL_READ_FRAMEBUFFER_BINDING
    } else {
        GL_DRAW_FRAMEBUFFER_BINDING
    }
}

/// True for the six image targets of a cube map.
fn is_face(target: u32) -> bool {
    const FIRST: u32 = GL_TEXTURE_CUBE_MAP + 2;
    (FIRST..FIRST + 6).contains(&target)
}
