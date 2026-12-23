//! The animated images of a document in the pipeline (ADR 0056): a refresh before each style
//! computation for a paint, and at each rendering update, brings the images that the display
//! list draws in view to the current page time; the page asks when the next frame of one is due.
//!
//! The time is the page time of the document timeline, as for SMIL (ADR 0049): the frame time
//! at a rendering update, the frame grid time at or before now for a paint, so that headless
//! runs under virtual time show one defined frame at a given time.

use std::collections::HashSet;
use std::rc::Rc;

use crate::access::ImageKey;
use swb_layout::Rect;

use super::DocumentState;
use crate::image_animations::{ADVANCE_WORK, MAX_FLUSH_WORK};

impl DocumentState {
    /// The page time (ms) of the document timeline.
    pub(crate) fn image_now(&self) -> f64 {
        self.animations
            .try_borrow()
            .map_or(0.0, |a| a.current_timeline_time() + a.origin())
    }

    /// The URLs of the animated images that the last display list draws in view (or near it).
    fn animated_in_view(&self) -> Rc<HashSet<ImageKey>> {
        let Some(list) = self.display_list.as_deref() else {
            return Rc::default();
        };
        let (x, y) = (self.scroll.x, self.scroll.y);
        let (width, height) = (self.view.viewport.width, self.view.viewport.height);
        let key = (
            self.list_serial,
            [x.to_bits(), y.to_bits(), width.to_bits(), height.to_bits()],
            self.images.animated.len(),
        );
        self.images.animated.in_view(key, || {
            let refs = swb_paint::images_near(list, Rect::new(x, y, width, height));
            self.images.animated_urls(&refs)
        })
    }

    /// True if the page paints frames (the GUI): see [`Page::set_paints_frames`].
    ///
    /// [`Page::set_paints_frames`]: crate::Page::set_paints_frames
    pub(crate) fn paints_frames(&self) -> bool {
        self.media.ctx.viewport_rule()
    }

    /// Brings the animated images in view to the current time. True if a frame changed (the
    /// next frame draws it).
    ///
    /// With painted frames (the GUI) one call decodes at most [`ADVANCE_WORK`]: an animation
    /// that is behind catches up in the next rendering updates, between which the page thread
    /// handles input. Without (a headless run, which has no later frame), the call brings
    /// every animation to the exact frame of the page time, with at most [`MAX_FLUSH_WORK`]
    /// for all of them, in a fixed order (ADR 0056 section 5): the same page at the same
    /// virtual time shows the same frames.
    pub(crate) fn refresh_image_animations(&mut self) -> bool {
        if self.images.animated.is_empty() {
            return false;
        }
        let now = self.image_now();
        let in_view = self.animated_in_view();
        let gui = self.paints_frames();
        let work = if gui { ADVANCE_WORK } else { MAX_FLUSH_WORK };
        let (changed, behind) = self.images.advance_animations(now, &in_view, work);
        if behind > 0 && !gui {
            log::warn!(
                "{behind} animated images are behind the page time: the work of one flush is used up"
            );
        }
        changed
    }

    /// The page time (ms) of the next frame change of an animated image in view, if a
    /// painted frame is wanted (`frames`: the GUI). Without painted frames (a headless run)
    /// the images advance when a paint or screenshot asks.
    pub(crate) fn image_animation_time(&self, frames: bool) -> Option<f64> {
        if !frames || self.images.animated.is_empty() {
            return None;
        }
        self.images.animated.next_due(&self.animated_in_view())
    }
}
