//! `blitFramebuffer` and `invalidate(Sub)Framebuffer` (WebGL 2 §5.14.6,
//! OpenGL ES 3.0.6 §4.3.3 and §4.5; M23 step 5b3).
//!
//! The rules of a blit and their order are Chromium's (probe case
//! `blit-calls`), which adds to OpenGL ES 3.0.6: a buffer of the mask that
//! the read framebuffer lacks while the draw framebuffer has it is
//! `INVALID_OPERATION` (OpenGL ES ignores it); the same image as source and
//! destination is `INVALID_OPERATION`; a rectangle whose span does not fit
//! an `i32` is `INVALID_VALUE`. The drawing buffer is a framebuffer like
//! the others, multisampled with `antialias: true` (ADR 0060 section 4), so
//! a blit into it is `INVALID_OPERATION` then, and a blit from it keeps
//! its rectangle.
//!
//! Invalidation is a hint (WebGL 2 §5.14.6 allows doing nothing): the
//! calls check their arguments and record nothing (ADR 0060 section 10).
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.14.6>

use swb_gpu_ipc::{CLEAR_BITS, Command, ErrorCode, FramebufferTarget};

use super::context::Context;
use super::framebuffers::{Attached, COLOR_ATTACHMENT0, FRAMEBUFFER_COMPLETE, ImageFacts};
use super::limits::{MAX_COLOR_ATTACHMENTS, MAX_DRAW_BUFFERS};
use super::uniforms::ValueClass;

const NEAREST: u32 = 0x2600;
const LINEAR: u32 = 0x2601;
const DEPTH_BUFFER_BIT: u32 = 0x0100;
const STENCIL_BUFFER_BIT: u32 = 0x0400;
const COLOR_BUFFER_BIT: u32 = 0x4000;

// The attachments of `invalidateFramebuffer`.
const COLOR: u32 = 0x1800;
const DEPTH: u32 = 0x1801;
const STENCIL: u32 = 0x1802;
const DEPTH_ATTACHMENT: u32 = 0x8D00;
const STENCIL_ATTACHMENT: u32 = 0x8D20;
const DEPTH_STENCIL_ATTACHMENT: u32 = 0x821A;
/// `COLOR_ATTACHMENT31`: the color attachment names go up to it (Chromium
/// gives `INVALID_OPERATION` for `COLOR_ATTACHMENT16`, measured).
const COLOR_ATTACHMENT31: u32 = 0x8CFF;

/// A rectangle of a blit: x0, y0, x1, y1.
type Rect = [i32; 4];

/// True if both spans of `rect` fit an `i32`.
fn spans_fit(rect: Rect) -> bool {
    [(rect[0], rect[2]), (rect[1], rect[3])]
        .iter()
        .all(|&(a, b)| i32::try_from((i64::from(b) - i64::from(a)).unsigned_abs()).is_ok())
}

/// What an attachment name of `invalidateFramebuffer` is.
enum Invalidated {
    /// A name of the framebuffer's kind.
    Fine,
    /// A color attachment past `MAX_COLOR_ATTACHMENTS`.
    PastMax,
    /// Another name.
    Bad,
}

impl Context {
    /// `blitFramebuffer` (WebGL 2 §5.14.6, OpenGL ES 3.0.6 §4.3.3); the
    /// rules of the module docs in Chromium's order: the filter
    /// (`INVALID_ENUM`), the mask (`INVALID_VALUE`), `LINEAR` with depth or
    /// stencil (`INVALID_OPERATION`), the spans (`INVALID_VALUE`), an
    /// incomplete read or draw framebuffer (`INVALID_FRAMEBUFFER_OPERATION`),
    /// a multisampled draw framebuffer and the rectangles of a multisampled
    /// read framebuffer, then the buffers of the mask (`INVALID_OPERATION`).
    pub(crate) fn blit_framebuffer(
        &mut self,
        source: Rect,
        destination: Rect,
        mask: u32,
        filter: u32,
    ) {
        if !self.live() {
            return;
        }
        if filter != NEAREST && filter != LINEAR {
            self.error(ErrorCode::InvalidEnum);
            return;
        }
        if mask & !CLEAR_BITS != 0 {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let linear = filter == LINEAR;
        if linear && mask & (DEPTH_BUFFER_BIT | STENCIL_BUFFER_BIT) != 0 {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if !spans_fit(source) || !spans_fit(destination) {
            self.error(ErrorCode::InvalidValue);
            return;
        }
        let f = &self.shadow.framebuffers;
        let complete = |id: Option<u32>| {
            id.is_none_or(|id| self.framebuffer_status(id) == FRAMEBUFFER_COMPLETE)
        };
        if !complete(f.read) || !complete(f.draw) {
            self.error(ErrorCode::InvalidFramebufferOperation);
            return;
        }
        let read_samples = self.samples_of(FramebufferTarget::ReadFramebuffer);
        let draw_samples = self.samples_of(FramebufferTarget::DrawFramebuffer);
        if draw_samples > 0 || (read_samples > 0 && source != destination) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        if mask & COLOR_BUFFER_BIT != 0 && !self.blit_colors_ok(linear, read_samples > 0) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        for (bit, stencil) in [(DEPTH_BUFFER_BIT, false), (STENCIL_BUFFER_BIT, true)] {
            if mask & bit != 0 && !self.blit_depth_stencil_ok(stencil) {
                self.error(ErrorCode::InvalidOperation);
                return;
            }
        }
        self.record(&Command::BlitFramebuffer {
            source,
            destination,
            mask,
            linear,
        });
    }

    /// The samples of the framebuffer bound to `target` (or of the drawing
    /// buffer).
    fn samples_of(&self, target: FramebufferTarget) -> u32 {
        match self.bound_framebuffer(target) {
            Some(id) => self.framebuffer_samples(id),
            None => self.default_color_image().samples,
        }
    }

    /// The color rules of a blit: a read buffer for the draw buffers that
    /// have images (WebGL 2), not the same image as any of them, value
    /// classes that match, no `LINEAR` for integers, and from a
    /// multisampled read buffer the same format.
    fn blit_colors_ok(&self, linear: bool, multisample: bool) -> bool {
        let read = match self.shadow.framebuffers.read {
            None => (self.shadow.framebuffers.default_read != swb_gpu_ipc::ColorBuffer::None)
                .then(|| (self.default_color_image(), None)),
            Some(_) => self
                .read_attachment()
                .and_then(|a| self.attached_image(a).map(|f| (f, Some(a)))),
        };
        let draws: Vec<(ImageFacts, Option<Attached>)> = (0..self.limits.count(MAX_DRAW_BUFFERS)
            as usize)
            .filter_map(|i| {
                let image = self.draw_buffer_image(i)?;
                Some((image, self.draw_attachment(i)))
            })
            .collect();
        if draws.is_empty() {
            return true;
        }
        let Some((read, read_attachment)) = read else {
            return false;
        };
        let both_default =
            self.shadow.framebuffers.read.is_none() && self.shadow.framebuffers.draw.is_none();
        if linear && read.info.class != ValueClass::Float {
            return false;
        }
        draws.iter().all(|(draw, attachment)| {
            let same =
                both_default || (read_attachment.is_some() && *attachment == read_attachment);
            !same
                && draw.info.class == read.info.class
                && (!multisample || draw.format == read.format)
        })
    }

    /// The depth (`stencil` false) or stencil rules of a blit: the draw
    /// framebuffer without the buffer ignores it; a read framebuffer
    /// without it, another format, or the same image are
    /// `INVALID_OPERATION`.
    fn blit_depth_stencil_ok(&self, stencil: bool) -> bool {
        let read = self.depth_stencil_image(FramebufferTarget::ReadFramebuffer, stencil);
        let draw = self.depth_stencil_image(FramebufferTarget::DrawFramebuffer, stencil);
        let Some(draw) = draw else {
            return true;
        };
        let Some(read) = read else {
            return false;
        };
        let read_attachment =
            self.depth_stencil_attachment(FramebufferTarget::ReadFramebuffer, stencil);
        let draw_attachment =
            self.depth_stencil_attachment(FramebufferTarget::DrawFramebuffer, stencil);
        let both_default =
            self.shadow.framebuffers.read.is_none() && self.shadow.framebuffers.draw.is_none();
        let same =
            both_default || (read_attachment.is_some() && read_attachment == draw_attachment);
        !same && read.format == draw.format
    }

    /// `invalidateFramebuffer` and `invalidateSubFramebuffer` (`rect`):
    /// the target (`INVALID_ENUM`), each attachment in order (`INVALID_ENUM`
    /// for a name that the framebuffer does not have, `INVALID_OPERATION`
    /// for a color attachment past `MAX_COLOR_ATTACHMENTS`); the sub form
    /// checks the names first, then a negative size (`INVALID_VALUE`), then
    /// the color attachments (Chromium, measured: probe case
    /// `invalidate-calls`). Nothing is recorded.
    pub(crate) fn invalidate_framebuffer(
        &mut self,
        target: u32,
        attachments: &[u32],
        rect: Option<[i32; 4]>,
    ) {
        if !self.live() {
            return;
        }
        let Some(target) = self.framebuffer_target(target) else {
            return;
        };
        let default = self.bound_framebuffer(target).is_none();
        let max = self.limits.count(MAX_COLOR_ATTACHMENTS);
        let kinds: Vec<Invalidated> = attachments
            .iter()
            .map(|&a| match a {
                COLOR | DEPTH | STENCIL if default => Invalidated::Fine,
                DEPTH_ATTACHMENT | STENCIL_ATTACHMENT | DEPTH_STENCIL_ATTACHMENT if !default => {
                    Invalidated::Fine
                }
                COLOR_ATTACHMENT0..=COLOR_ATTACHMENT31 if !default => {
                    if a - COLOR_ATTACHMENT0 < max {
                        Invalidated::Fine
                    } else {
                        Invalidated::PastMax
                    }
                }
                _ => Invalidated::Bad,
            })
            .collect();
        let error = match rect {
            None => kinds.iter().find_map(|k| match k {
                Invalidated::Fine => None,
                Invalidated::PastMax => Some(ErrorCode::InvalidOperation),
                Invalidated::Bad => Some(ErrorCode::InvalidEnum),
            }),
            Some([_, _, width, height]) => {
                if kinds.iter().any(|k| matches!(k, Invalidated::Bad)) {
                    Some(ErrorCode::InvalidEnum)
                } else if width < 0 || height < 0 {
                    Some(ErrorCode::InvalidValue)
                } else if kinds.iter().any(|k| matches!(k, Invalidated::PastMax)) {
                    Some(ErrorCode::InvalidOperation)
                } else {
                    None
                }
            }
        };
        if let Some(code) = error {
            self.error(code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::spans_fit;

    #[test]
    fn spans_that_fit() {
        assert!(spans_fit([0, 0, i32::MAX, i32::MAX]));
        assert!(spans_fit([i32::MAX, 0, 0, 1]));
        assert!(!spans_fit([-1, 0, i32::MAX, 0]));
        assert!(!spans_fit([i32::MIN, 0, i32::MAX, 0]));
        assert!(!spans_fit([0, i32::MAX, 0, i32::MIN]));
    }
}
