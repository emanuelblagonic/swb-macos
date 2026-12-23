//! The running scrolls of a document: smooth scrolls of scripts and links
//! (`scroll-behavior: smooth`, `behavior: 'smooth'`), and the movement to a
//! snap position after the user scrolled (ADR 0075). The rendering update
//! moves them one step per frame ([`ScrollAnimations::step`]).
//!
//! Measured in Chrome 159: a smooth scroll over `d` px takes `sqrt(d) / 60`
//! seconds, at most 1.5, with the curve `cubic-bezier(0.4, 0, 0, 1)` from
//! the time of the call (0.3 px of error over 3900 px, frame by frame).
//! `prefers-reduced-motion` does not change it. A key that goes to a snap
//! position moves the same way; without one it takes 150 ms and eases in
//! and out. The movement to a snap position after the wheel takes 200 ms
//! and eases in and out, over any distance.
//!
//! A scroll to the position that the container moves to already changes
//! nothing. Another position starts a new curve from where the content is:
//! a target that moves by 1 px in each frame advances by 2 px per frame, as
//! in Chrome.

use swb_dom::NodeId;
use swb_layout::Point;
use swb_style::animation::Easing;

/// The length of a frame in milliseconds.
const FRAME_MS: f64 = 1000.0 / 60.0;

/// Milliseconds of the movement to a snap position after the wheel.
const SNAP_MS: f64 = 200.0;

/// Milliseconds of a key step without a snap position.
const KEY_MS: f64 = 150.0;

/// The frames without a wheel event after which a scroll container snaps
/// (100 ms), for a wheel that does not say when its gesture ends, and after
/// the end of a gesture: its momentum starts in that time.
const SETTLE_FRAMES: u8 = 6;

/// The frames between the last step of a smooth scroll and `scrollend`.
const END_FRAMES: u8 = 2;

/// Who moves the content, for the length and the curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    /// A smooth scroll of a script or a link, or a key step to a snap
    /// position.
    Smooth,
    /// The movement to a snap position after the wheel.
    Snap,
    /// A key step without a snap position.
    Key,
}

/// One scroll container (the document: the viewport) on its way.
#[derive(Clone, Debug)]
struct Running {
    node: NodeId,
    from: Point,
    to: Point,
    motion: Motion,
    /// The time of the start; `None` before the first step.
    start: Option<f64>,
}

impl Running {
    /// The length in milliseconds.
    fn duration(&self) -> f64 {
        match self.motion {
            Motion::Snap => SNAP_MS,
            Motion::Key => KEY_MS,
            Motion::Smooth => {
                let distance = f64::from((self.to.x - self.from.x).hypot(self.to.y - self.from.y));
                (distance.sqrt() / 60.0).min(1.5) * 1000.0
            }
        }
    }

    /// The offset at the time `now`, and whether it is the last one.
    fn at(&self, now: f64) -> (Point, bool) {
        let elapsed = now - self.start.unwrap_or(now);
        let progress = elapsed / self.duration();
        // Also for a distance of 0 (NaN).
        if progress.is_nan() || progress >= 1.0 {
            return (self.to, true);
        }
        let curve = match self.motion {
            Motion::Smooth => [0.4, 0.0, 0.0, 1.0],
            Motion::Snap | Motion::Key => [0.42, 0.0, 0.58, 1.0],
        };
        let part = Easing::CubicBezier(curve).evaluate(progress.max(0.0), false) as f32;
        let offset = Point::new(
            self.from.x + (self.to.x - self.from.x) * part,
            self.from.y + (self.to.y - self.from.y) * part,
        );
        (offset, false)
    }
}

/// The running scrolls of a document, and the scroll containers that wait
/// for the end of a wheel gesture or for their `scrollend` event.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScrollAnimations {
    running: Vec<Running>,
    /// The scroll containers that the wheel scrolled, with the frames left
    /// until the gesture counts as ended: then they snap.
    settling: Vec<(NodeId, u8)>,
    /// The fingers are on the trackpad, or the content still coasts: the
    /// settling containers wait for the end.
    gesture: bool,
    /// Ended scrolls with the frames left until `scrollend`.
    ended: Vec<(NodeId, u8)>,
}

/// What a step did.
#[derive(Debug, Default)]
pub(crate) struct Step {
    /// The new offsets.
    pub(crate) moves: Vec<(NodeId, Point)>,
    /// The scroll containers whose wheel gesture ended: they snap now.
    pub(crate) settled: Vec<NodeId>,
}

impl ScrollAnimations {
    /// True if a frame has something to do. A running gesture needs none.
    pub(crate) fn is_active(&self) -> bool {
        let settles = !self.settling.is_empty() && !self.gesture;
        !self.running.is_empty() || settles || !self.ended.is_empty()
    }

    /// A gesture of the trackpad starts or ends (with its momentum).
    /// Without a gesture the time since the last wheel event decides.
    pub(crate) fn set_gesture(&mut self, running: bool) {
        self.gesture = running;
        for (_, frames) in &mut self.settling {
            *frames = SETTLE_FRAMES;
        }
    }

    /// True while a gesture of the trackpad runs.
    pub(crate) fn in_gesture(&self) -> bool {
        self.gesture
    }

    /// True if `node` still moves or waits to snap: its `scrollend` comes
    /// later.
    pub(crate) fn moves(&self, node: NodeId) -> bool {
        self.running.iter().any(|r| r.node == node) || self.settling.iter().any(|(n, _)| *n == node)
    }

    /// Where the key steps without a snap position move `node`, if they do.
    pub(crate) fn key_target(&self, node: NodeId) -> Option<Point> {
        self.running
            .iter()
            .find(|r| r.node == node && r.motion == Motion::Key)
            .map(|r| r.to)
    }

    /// Starts to move `node`; replaces what moves it now. A movement to the
    /// same position goes on.
    pub(crate) fn start(&mut self, node: NodeId, from: Point, to: Point, motion: Motion) {
        let same = |r: &Running| r.node == node && r.to == to && r.motion == motion;
        if self.running.iter().any(same) {
            return;
        }
        self.stop(node);
        self.ended.retain(|(n, _)| *n != node);
        self.running.push(Running {
            node,
            from,
            to,
            motion,
            start: None,
        });
    }

    /// Stops the movement of `node` where it is. True if it moved.
    pub(crate) fn stop(&mut self, node: NodeId) -> bool {
        let before = self.running.len() + self.settling.len();
        self.running.retain(|r| r.node != node);
        self.settling.retain(|(n, _)| *n != node);
        before != self.running.len() + self.settling.len()
    }

    /// The wheel scrolled `node`: the gesture ends later (it snaps then, and
    /// `scrollend` follows).
    pub(crate) fn settle(&mut self, node: NodeId) {
        self.stop(node);
        self.settling.push((node, SETTLE_FRAMES));
    }

    /// A scroll of `node` ended: `scrollend` follows after `END_FRAMES`, or
    /// (`now`) in the next frame.
    pub(crate) fn end(&mut self, node: NodeId, now: bool) {
        self.ended.retain(|(n, _)| *n != node);
        self.ended.push((node, if now { 0 } else { END_FRAMES }));
    }

    /// The step of the frame at the time `now`.
    pub(crate) fn step(&mut self, now: f64) -> Step {
        let mut step = Step::default();
        let mut ended = Vec::new();
        self.running.retain_mut(|r| {
            // The first frame is one frame after the start.
            r.start.get_or_insert(now - FRAME_MS);
            let (offset, last) = r.at(now);
            step.moves.push((r.node, offset));
            if last {
                ended.push(r.node);
            }
            !last
        });
        let gesture = self.gesture;
        self.settling.retain_mut(|(node, frames)| {
            if gesture {
                return true;
            }
            *frames = frames.saturating_sub(1);
            if *frames == 0 {
                step.settled.push(*node);
            }
            *frames > 0
        });
        for node in ended {
            self.end(node, false);
        }
        step
    }

    /// The scroll containers whose `scrollend` event is due in this frame.
    pub(crate) fn take_ended(&mut self) -> Vec<NodeId> {
        let mut due = Vec::new();
        self.ended.retain_mut(|(node, frames)| {
            if *frames == 0 {
                due.push(*node);
                return false;
            }
            *frames -= 1;
            true
        });
        due
    }

    /// True if a `scrollend` of `node` waits.
    pub(crate) fn ends(&self, node: NodeId) -> bool {
        self.ended.iter().any(|(n, _)| *n == node)
    }

    /// Drops the waiting `scrollend` events (no script sees them).
    pub(crate) fn drop_ended(&mut self) {
        self.ended.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The offsets of a scroll of `distance` px, frame by frame.
    fn frames(distance: f32, motion: Motion) -> Vec<f32> {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        animations.start(node, Point::default(), Point::new(0.0, distance), motion);
        let mut out = Vec::new();
        for i in 1..200 {
            let step = animations.step(f64::from(i) * FRAME_MS + 1000.0);
            out.extend(step.moves.iter().map(|(_, p)| p.y));
        }
        out
    }

    /// Chrome 159: `scrollTo({top: 4000, behavior: 'smooth'})` from 100,
    /// `scrollY` in each animation frame.
    #[test]
    fn a_smooth_scroll_moves_as_in_chrome() {
        let measured = [
            2, 9, 22, 41, 68, 104, 151, 213, 292, 395, 527, 697, 910, 1162, 1429, 1685, 1913, 2112,
            2285, 2435, 2567, 2685, 2789, 2884, 2969, 3047, 3118, 3183, 3243, 3298, 3349, 3396,
            3440, 3480, 3518, 3552, 3585, 3615, 3643, 3668, 3692, 3715, 3735, 3754, 3772, 3788,
            3802, 3816, 3828, 3839, 3849, 3859, 3867, 3874, 3880, 3885, 3889, 3893, 3896, 3898,
            3899, 3900,
        ];
        let steps = frames(3900.0, Motion::Smooth);
        assert_eq!(steps.len(), 63);
        for (i, (got, want)) in steps.iter().zip(measured).enumerate() {
            assert!((got - want as f32).abs() <= 1.0, "{i}: {got} {want}");
        }
    }

    #[test]
    fn the_length_grows_with_the_square_root() {
        // 1 px takes 1/60 s, which is one frame or (rounded) two; 100 px:
        // 167 ms; from 8100 px on 1.5 s.
        assert!(frames(1.0, Motion::Smooth).len() <= 2);
        assert_eq!(frames(100.0, Motion::Smooth).len(), 10);
        assert_eq!(frames(1e6, Motion::Smooth).len(), 90);
        assert_eq!(frames(1e30, Motion::Smooth).last(), Some(&1e30));
        assert_eq!(frames(0.0, Motion::Smooth), [0.0]);
        assert_eq!(frames(210.0, Motion::Snap).len(), 12);
        assert_eq!(frames(210.0, Motion::Key).len(), 9);
    }

    /// Chrome 159, frame by frame: back from 48 px to a snap position after
    /// a wheel event, an arrow key to a snap position 100 px away, and an
    /// arrow key without one (80 px).
    #[test]
    fn snaps_and_keys_move_as_in_chrome() {
        let cases: [(f32, Motion, &[f32]); 3] = [
            (
                48.0,
                Motion::Snap,
                &[1., 3., 6., 11., 17., 24., 31., 37., 42., 45., 47., 48.],
            ),
            (
                100.0,
                Motion::Smooth,
                &[3., 20., 57., 76., 86., 92., 96., 98., 100., 100.],
            ),
            (
                80.0,
                Motion::Key,
                &[2., 9., 20., 34., 49., 63., 73., 78., 80.],
            ),
        ];
        for (distance, motion, measured) in cases {
            let steps = frames(distance, motion);
            assert_eq!(steps.len(), measured.len(), "{motion:?}: {steps:?}");
            for (got, want) in steps.iter().zip(measured) {
                assert!((got - want).abs() <= 2.0, "{motion:?}: {steps:?}");
            }
        }
    }

    #[test]
    fn the_same_target_goes_on_and_another_one_starts_again() {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        let mut at = Point::default();
        for i in 0..200 {
            if i < 120 {
                animations.start(node, at, Point::new(0.0, 2000.0), Motion::Smooth);
            }
            for (_, offset) in animations.step(f64::from(i) * FRAME_MS).moves {
                at = offset;
            }
            if at.y == 2000.0 {
                assert_eq!(i, 44);
                break;
            }
        }
        assert_eq!(at.y, 2000.0);
    }

    #[test]
    fn a_gesture_holds_the_containers_until_it_ends() {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        animations.set_gesture(true);
        animations.settle(node);
        assert!(animations.moves(node) && !animations.is_active());
        for _ in 0..500 {
            assert_eq!(animations.step(0.0).settled.len(), 0);
        }
        animations.set_gesture(false);
        assert!(animations.is_active());
        let waits = (0..20).position(|_| !animations.step(0.0).settled.is_empty());
        assert_eq!(waits, Some(usize::from(SETTLE_FRAMES) - 1));
    }

    #[test]
    fn a_gesture_settles_after_the_last_wheel_event() {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        for _ in 0..3 {
            animations.settle(node);
            assert_eq!(animations.step(0.0).settled.len(), 0);
        }
        assert!(animations.moves(node));
        let waits = (0..20).position(|_| !animations.step(0.0).settled.is_empty());
        assert_eq!(waits, Some(4));
        assert!(!animations.is_active());
    }

    #[test]
    fn scrollend_comes_two_frames_after_the_last_step() {
        let mut animations = ScrollAnimations::default();
        animations.end(NodeId::DOCUMENT, false);
        assert_eq!(animations.take_ended().len(), 0);
        assert_eq!(animations.take_ended().len(), 0);
        assert_eq!(animations.take_ended(), [NodeId::DOCUMENT]);
        animations.end(NodeId::DOCUMENT, true);
        assert_eq!(animations.take_ended(), [NodeId::DOCUMENT]);
    }
}
