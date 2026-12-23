//! The animated images of a document (ADR 0056): GIF, WebP and APNG files whose image shows
//! one frame at a time. The set holds, per image URL, the decoder of the file and the time that
//! its animation started; [`ImageAnimations::advance`] brings the images that are in view to
//! the current page time and gives the frames that changed. All elements and backgrounds that
//! use one URL share its animation, so they show the same frame (measured: Chromium 148).
//!
//! The animation starts when the image is decoded. Chromium starts it at the first paint; the
//! two agree for an image that is on screen when it loads. An image that is not in view does
//! not advance (it needs no frame); when it comes into view it shows the frame of the current
//! time, as in Chromium.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::access::ImageKey;
use swb_paint::{Animation, Pixmap};

/// The most memory that the decoders and frames of one document's animations may hold: an
/// animation that does not fit shows its first frame only.
pub(crate) const MAX_ANIMATION_BYTES: usize = 256 * 1024 * 1024;

/// The most work (units: [`Animation::frame_work`] for each frame decoded) that one rendering
/// update of the GUI decodes: one pass of a 2048 x 2048 canvas, about 12 to 22 ms. At least one
/// frame of the first animation that is due is decoded; an image that is behind catches up in
/// the next updates (ADR 0056 section 5).
pub(crate) const ADVANCE_WORK: u64 = 4 * 1024 * 1024;

/// The most work that one style flush of a run without painted frames decodes, for all
/// animations together: the animations that are left show the frame that they reached.
pub(crate) const MAX_FLUSH_WORK: u64 = 2 * 1024 * 1024 * 1024;

/// One animation.
struct Entry {
    animation: Animation,
    /// The page time (ms) at which the animation started.
    start: f64,
    /// The index of the frame that the image shows.
    shown: usize,
    /// The page time of the next change of the frame; `None` after the last.
    due: Option<f64>,
}

/// What the set of the URLs in view was computed for: the serial of the display list, the
/// scroll offset and the viewport (as bits), and the number of animations.
pub(crate) type ViewKey = (u64, [u32; 4], usize);

/// The animations of a document, by image URL.
#[derive(Default)]
pub(crate) struct ImageAnimations {
    entries: HashMap<ImageKey, Entry>,
    /// What the entries hold ([`Animation::memory`]).
    bytes: usize,
    /// The URLs in view for a key: the scan of a long display list is not made at each frame
    /// decision.
    in_view: RefCell<Option<(ViewKey, Rc<HashSet<ImageKey>>)>>,
}

impl ImageAnimations {
    /// The URLs in view for `key`: the last answer if `key` is the same, else `compute()`.
    pub(crate) fn in_view(
        &self,
        key: ViewKey,
        compute: impl FnOnce() -> HashSet<ImageKey>,
    ) -> Rc<HashSet<ImageKey>> {
        let mut cached = self.in_view.borrow_mut();
        if let Some((at, urls)) = cached.as_ref()
            && *at == key
        {
            return Rc::clone(urls);
        }
        let urls = Rc::new(compute());
        *cached = Some((key, Rc::clone(&urls)));
        urls
    }

    /// The number of animations.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if no image animates.
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Starts the animation of the image at `url` at the page time `now`. Returns the first
    /// frame (to be the image), or `None` if the animation does not start (the memory is
    /// used up, or the first frame does not decode). An earlier animation of the URL is
    /// replaced.
    pub(crate) fn start(
        &mut self,
        url: &ImageKey,
        mut animation: Animation,
        now: f64,
    ) -> Option<Arc<Pixmap>> {
        self.forget(url);
        let bytes = animation.memory();
        if self.bytes.saturating_add(bytes) > MAX_ANIMATION_BYTES {
            log::debug!("image {url}: no memory left for an animation");
            return None;
        }
        let mut budget = u64::MAX;
        let (_, first) = animation.frame(0, &mut budget)?;
        let due = animation
            .timing()
            .at(0)
            .next_change
            .map(|ms| now + ms as f64);
        self.bytes += bytes;
        self.entries.insert(
            url.clone(),
            Entry {
                animation,
                start: now,
                shown: 0,
                due,
            },
        );
        Some(first)
    }

    /// Stops the animation of `url`.
    pub(crate) fn forget(&mut self, url: &ImageKey) {
        if let Some(entry) = self.entries.remove(url) {
            self.bytes = self.bytes.saturating_sub(entry.animation.memory());
        }
    }

    /// Brings the animations of the URLs in `in_view` to the page time `now`; returns the new
    /// frame of each image that changed, and the number of animations that are still behind.
    /// At most `work` units of frames are decoded (and at least one frame, if one is due). The
    /// animations that are due are served in a fixed order: the earliest due first, then by
    /// URL; one that is behind shows the frame it reached and goes on in the next call.
    pub(crate) fn advance(
        &mut self,
        now: f64,
        in_view: &HashSet<ImageKey>,
        mut work: u64,
    ) -> (Vec<(ImageKey, Arc<Pixmap>)>, usize) {
        let mut order: Vec<(f64, ImageKey)> = self
            .entries
            .iter()
            .filter(|(url, _)| in_view.contains(*url))
            .filter_map(|(url, entry)| Some((entry.due.filter(|&due| due <= now)?, url.clone())))
            .collect();
        order.sort_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.url.as_str().cmp(b.1.url.as_str()))
        });
        let mut changed = Vec::new();
        let mut behind = 0;
        for (_, url) in order {
            let Some(entry) = self.entries.get_mut(&url) else {
                continue;
            };
            if work == 0 {
                behind += 1;
                continue;
            }
            let elapsed = (now - entry.start).max(0.0) as u64;
            let position = entry.animation.timing().at(elapsed);
            let mut reached = entry.shown;
            if position.index != entry.shown {
                let Some((index, pixmap)) = entry.animation.frame(position.index, &mut work) else {
                    entry.due = None;
                    continue;
                };
                reached = index;
                if index != entry.shown {
                    entry.shown = index;
                    changed.push((url, pixmap));
                }
            }
            entry.due = if entry.animation.failed() {
                None
            } else if reached != position.index {
                // Behind: the next call goes on.
                behind += 1;
                Some(now)
            } else {
                position.next_change.map(|ms| entry.start + ms as f64)
            };
        }
        (changed, behind)
    }

    /// The page time at which the next frame of an animation in `in_view` is due; `None` if
    /// none is (no animation in view, or all have ended).
    pub(crate) fn next_due(&self, in_view: &HashSet<ImageKey>) -> Option<f64> {
        self.entries
            .iter()
            .filter(|(url, _)| in_view.contains(url))
            .filter_map(|(_, entry)| entry.due)
            .reduce(f64::min)
    }

    /// What the animation of `url` holds ([`Animation::memory`]), if the image animates.
    pub(crate) fn memory_of(&self, url: &ImageKey) -> Option<usize> {
        self.entries.get(url).map(|e| e.animation.memory())
    }

    /// True if the image at `url` animates.
    pub(crate) fn has(&self, url: &ImageKey) -> bool {
        self.entries.contains_key(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red for 300 ms, green for 200 ms, blue for 100 ms, for ever (4 x 2 px).
    const TIMING: &[u8] = include_bytes!("../../paint/tests/data/animated/gif-timing.gif");
    /// Red and green for 200 ms each, played twice.
    const LOOP_1: &[u8] = include_bytes!("../../paint/tests/data/animated/gif-loop-1.gif");

    fn url(name: &str) -> ImageKey {
        ImageKey::no_cors(swb_net::Url::parse(&format!("https://site.test/{name}")).unwrap())
    }

    fn started(data: &[u8], name: &str, at: f64) -> (ImageAnimations, ImageKey) {
        let mut set = ImageAnimations::default();
        let url = url(name);
        let animation = Animation::probe(data).unwrap();
        assert!(set.start(&url, animation, at).is_some());
        (set, url)
    }

    /// The changed frames of an advance without a work limit.
    fn advance(
        set: &mut ImageAnimations,
        now: f64,
        in_view: &HashSet<ImageKey>,
    ) -> Vec<(ImageKey, Arc<Pixmap>)> {
        set.advance(now, in_view, u64::MAX).0
    }

    fn view(url: &ImageKey) -> HashSet<ImageKey> {
        HashSet::from([url.clone()])
    }

    #[test]
    fn an_image_in_view_advances_at_its_frame_times() {
        let (mut set, url) = started(TIMING, "a.gif", 1000.0);
        let in_view = view(&url);
        assert_eq!(set.next_due(&in_view), Some(1300.0));
        // Before the due time: no change, and the time stays.
        assert_eq!(advance(&mut set, 1299.0, &in_view).len(), 0);
        assert_eq!(set.next_due(&in_view), Some(1300.0));
        let changed = advance(&mut set, 1300.0, &in_view);
        assert_eq!(changed.len(), 1);
        assert_eq!(set.next_due(&in_view), Some(1500.0));
        // A late call skips to the frame of the time: the third frame, then the first of the
        // next play.
        assert_eq!(advance(&mut set, 1550.0, &in_view).len(), 1);
        assert_eq!(set.next_due(&in_view), Some(1600.0));
        assert_eq!(
            advance(&mut set, 1000.0 + 600.0 * 1000.0 + 10.0, &in_view).len(),
            1
        );
    }

    #[test]
    fn an_image_out_of_view_does_not_advance_and_wakes_nothing() {
        let (mut set, url) = started(TIMING, "b.gif", 0.0);
        let none = HashSet::new();
        assert_eq!(set.next_due(&none), None);
        assert_eq!(advance(&mut set, 10_000.0, &none).len(), 0);
        // In view later: it shows the frame of the time at once.
        let in_view = view(&url);
        assert_eq!(set.next_due(&in_view), Some(300.0));
        assert_eq!(advance(&mut set, 10_050.0, &in_view).len(), 1);
    }

    #[test]
    fn a_finished_animation_wakes_nothing() {
        let (mut set, url) = started(LOOP_1, "c.gif", 0.0);
        let in_view = view(&url);
        // Two plays of 400 ms.
        assert_eq!(advance(&mut set, 10_000.0, &in_view).len(), 1);
        assert_eq!(set.next_due(&in_view), None);
        assert_eq!(advance(&mut set, 20_000.0, &in_view).len(), 0);
    }

    #[test]
    fn starting_again_replaces_and_forgetting_frees() {
        let (mut set, url) = started(TIMING, "d.gif", 0.0);
        let bytes = set.bytes;
        assert!(bytes > 0);
        let again = Animation::probe(TIMING).unwrap();
        assert!(set.start(&url, again, 50.0).is_some());
        assert_eq!(set.bytes, bytes);
        assert_eq!(set.len(), 1);
        set.forget(&url);
        assert_eq!((set.bytes, set.len()), (0, 0));
    }

    #[test]
    fn the_set_of_urls_in_view_is_kept_for_a_key() {
        let set = ImageAnimations::default();
        let a = url("a");
        let first = set.in_view((1, [0; 4], 1), || view(&a));
        // The same key: the computation does not run again.
        let again = set.in_view((1, [0; 4], 1), || unreachable!());
        assert!(Rc::ptr_eq(&first, &again));
        let other = set.in_view((2, [0; 4], 1), HashSet::new);
        assert!(other.is_empty());
    }

    #[test]
    fn due_animations_are_served_by_due_time_then_url_within_the_work_limit() {
        let mut set = ImageAnimations::default();
        // Started at 0, 40 and 40 ms: due at 300, 340, 340.
        let urls = [url("c.gif"), url("a.gif"), url("b.gif")];
        for (url, at) in urls.iter().zip([0.0, 40.0, 40.0]) {
            let animation = Animation::probe(TIMING).unwrap();
            assert!(set.start(url, animation, at).is_some());
        }
        let in_view: HashSet<ImageKey> = urls.iter().cloned().collect();
        // One frame costs 4,096 units (a tiny canvas). A limit of one frame still decodes one
        // frame of the first due animation, `c`, and leaves the two others behind.
        let (changed, behind) = set.advance(400.0, &in_view, 1);
        assert_eq!(
            changed.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(),
            [urls[0].clone()]
        );
        assert_eq!(behind, 2);
        // Two frames of work: `a` then `b` (the same due time: by URL).
        let (changed, _) = set.advance(400.0, &in_view, 2 * 4096);
        assert_eq!(
            changed.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(),
            [urls[1].clone(), urls[2].clone()]
        );
        // Nothing is left.
        assert_eq!(set.advance(400.0, &in_view, 1).0.len(), 0);
    }

    #[test]
    fn an_animation_that_is_not_reached_counts_as_behind() {
        let (mut set, url) = started(TIMING, "e.gif", 0.0);
        let other = url_other(&mut set);
        let in_view = HashSet::from([url.clone(), other]);
        // A work limit that the first animation uses up: the second waits.
        let (_, behind) = set.advance(10_050.0, &in_view, 1);
        assert_eq!(behind, 1);
    }

    fn url_other(set: &mut ImageAnimations) -> ImageKey {
        let other = url("f.gif");
        assert!(
            set.start(&other, Animation::probe(TIMING).unwrap(), 0.0)
                .is_some()
        );
        other
    }

    #[test]
    fn the_memory_of_an_animation_is_known_by_its_url() {
        let (set, url) = started(TIMING, "g.gif", 0.0);
        assert_eq!(set.memory_of(&url), Some(set.bytes));
        assert_eq!(set.memory_of(&self::url("h.gif")), None);
    }
}
