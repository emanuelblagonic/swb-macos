//! The running scrolls of a document: the smooth scrolls of scripts, links
//! and the history (`scroll-behavior: smooth`, `behavior: 'smooth'`), and
//! the scrolls of the wheel and the keys when the page animates them (ADR
//! 0077, section "Smooth scrolling"). The rendering update moves them one
//! step per frame ([`ScrollAnimations::step`]) and fires `scrollend`
//! (CSSOM View 1 "scrollend",
//! <https://drafts.csswg.org/cssom-view/#scrolling-events>) when they end.
//!
//! Measured in Chromium 148 (`tools/probes/smooth-scrolling.json`):
//!
//! - A smooth scroll over `d` px takes `sqrt(d) / 60` seconds, at most 1.5,
//!   with the curve `cubic-bezier(0.4, 0, 0, 1)` from the time of the call
//!   (the first frame after it, or the frame of an animation frame callback
//!   that made the call). A call with the target that the scroll already
//!   has changes nothing; another target starts a new curve from where the
//!   content is (so a target that moves by 1 px in each frame advances by
//!   2 px per frame). `prefers-reduced-motion` changes nothing.
//! - A key moves in 150 ms with `ease-in-out` (`cubic-bezier(0.42, 0, 0.58,
//!   1)`), whatever the distance; each key that comes while one moves
//!   starts the curve again from where the content is, to the sum of the
//!   targets. A wheel notch takes about 195 ms with the same curve, and
//!   170 ms when it comes while the content moves (a fit to the samples of
//!   one, two and three notches).
//! - A scroll container that snaps (ADR 0077 section 13,
//!   `tools/probes/scroll-snap.json`) goes on after the animation of a wheel
//!   notch: one frame after its last step the container moves to the snap
//!   position in the direction of the wheel in 150 ms with the curve of a
//!   key ([`Motion::Snap`]); the gesture then ends with that animation, and
//!   without a snap position 520 ms after the last notch. The keys of a snap
//!   container take the curve of a smooth scroll to the snap position.
//! - `scrollend` comes two frames after the last step of an animation; for
//!   an instant scroll in the frame of its `scroll` event; for a wheel
//!   gesture about 520 ms after the last notch. An instant scroll that
//!   interrupts an animation gives the `scrollend` of the animation, before
//!   its own `scroll` event, and no other.

use std::collections::HashMap;

use swb_dom::NodeId;
use swb_layout::Point;
use swb_style::animation::Easing;

/// The duration of the movement of a key, in milliseconds.
const KEY_MS: f64 = 150.0;

/// The duration of a wheel notch, in milliseconds, and of one that comes
/// while the content moves (170 ms: a fit to the notches of the probe, not
/// a measured rule).
const WHEEL_MS: f64 = 195.0;
const WHEEL_AGAIN_MS: f64 = 170.0;

/// How far before the frame of the last step of a wheel animation the move to the snap position
/// counts as started, in milliseconds: its first frame shows 9 % of the distance in Chromium 148
/// (`wheel-1` of `tools/probes/scroll-snap.json`).
pub(crate) const SNAP_LEAD_MS: f64 = 16.0;

/// The frames between the last step of an animation and `scrollend`.
const END_FRAMES: u8 = 2;

/// The frames without a wheel notch after which the gesture ends (520 ms:
/// a fit, not a measured rule).
const WHEEL_GESTURE_FRAMES: u16 = 31;

/// The frames after the end of a gesture of a trackpad until the scroll ends
/// (100 ms): the momentum starts in that time.
const REST_FRAMES: u16 = 6;

/// The longest duration of a smooth scroll of a script, in milliseconds.
const SMOOTH_MAX_MS: f64 = 1500.0;

/// What moves the content, for the length and the curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    /// A smooth scroll of a script, a link, the history or `focus()`.
    Smooth,
    /// The wheel (the first notch of a gesture, or one that comes while the
    /// content moves).
    Wheel { again: bool },
    /// A key.
    Key,
    /// The move of a snap container to its snap position after a wheel
    /// notch: as a key.
    Snap,
}

/// When an animation starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StartAt {
    /// At the next frame: a call from a task, outside a rendering update.
    NextFrame,
    /// At this time (the frame of an animation frame callback; the time of
    /// an input event).
    Time(f64),
}

/// One scroll container (the document: the viewport) on its way.
#[derive(Clone, Debug)]
struct Running {
    from: Point,
    to: Point,
    motion: Motion,
    /// The time of the start; `None` before the first step.
    start: Option<f64>,
    /// The number of the call that started it.
    order: u64,
}

impl Running {
    /// The length in milliseconds.
    fn duration(&self) -> f64 {
        match self.motion {
            Motion::Key | Motion::Snap => KEY_MS,
            Motion::Wheel { again: false } => WHEEL_MS,
            Motion::Wheel { again: true } => WHEEL_AGAIN_MS,
            Motion::Smooth => {
                let distance = f64::from((self.to.x - self.from.x).hypot(self.to.y - self.from.y));
                (distance.sqrt() / 60.0 * 1000.0).min(SMOOTH_MAX_MS)
            }
        }
    }

    /// The offset at the time `now`, and whether it is the last one.
    fn at(&self, now: f64) -> (Point, bool) {
        let elapsed = now - self.start.unwrap_or(now);
        let progress = elapsed / self.duration();
        // Also for a distance of 0 (NaN). The tolerance keeps a frame that
        // lands on the end of the duration (frames are multiples of 1/60 s,
        // and so are some durations) from missing it by a rounding error.
        if progress.is_nan() || progress >= 1.0 - 1e-9 {
            return (self.to, true);
        }
        let curve = match self.motion {
            Motion::Smooth => [0.4, 0.0, 0.0, 1.0],
            Motion::Wheel { .. } | Motion::Key | Motion::Snap => [0.42, 0.0, 0.58, 1.0],
        };
        let part = Easing::CubicBezier(curve).evaluate(progress.max(0.0), false) as f32;
        let offset = Point::new(
            self.from.x + (self.to.x - self.from.x) * part,
            self.from.y + (self.to.y - self.from.y) * part,
        );
        (offset, false)
    }
}

/// The way of the content after notches of the wheel, for a window that moves the page
/// itself (ADR 0192).
#[derive(Clone, Debug)]
pub struct WheelGlide(Running);

impl WheelGlide {
    /// The way to `to` from (0, 0). `again`: the content moves already.
    pub fn new(to: Point, again: bool) -> WheelGlide {
        WheelGlide(Running {
            from: Point::default(),
            to,
            motion: Motion::Wheel { again },
            start: Some(0.0),
            order: 0,
        })
    }

    /// Where the content is after `ms` milliseconds, and whether that is the end.
    pub fn at(&self, ms: f64) -> (Point, bool) {
        self.0.at(ms)
    }

    /// The end.
    pub fn to(&self) -> Point {
        self.0.to
    }
}

/// The running scrolls of a document, and the scroll containers that wait
/// for their `scrollend` event. The maps are by node, so that a page with
/// thousands of scroll containers costs a constant for each lookup; the
/// order of the events is the order of the calls (`order`).
#[derive(Clone, Debug, Default)]
pub(crate) struct ScrollAnimations {
    running: HashMap<NodeId, Running>,
    /// Scroll containers that the wheel moved, with the frames left until
    /// the gesture counts as ended.
    wheel_gestures: HashMap<NodeId, u16>,
    /// Ended scrolls with the frames left until `scrollend`, and their order.
    ended: HashMap<NodeId, (u8, u64)>,
    /// Animations that an instant scroll stopped: `scrollend` comes in the
    /// next frame, before the `scroll` events. With their order.
    cancelled: HashMap<NodeId, u64>,
    /// Snap containers that the wheel moves, with the delta of the last
    /// notch: when its animation ends the container goes to a snap position.
    snap_wheels: HashMap<NodeId, Point>,
    /// Snap containers whose wheel animation ended in the last step, with
    /// the delta of the last notch, in the order of the calls.
    settled: Vec<(NodeId, Point)>,
    /// The fingers are on the trackpad, or the content still coasts.
    gesture: bool,
    /// Scroll containers that the gesture of a trackpad moved, with the frames
    /// left until the scroll ends; they do not count down during the gesture.
    followed: HashMap<NodeId, u16>,
    /// The ones of `followed` whose scroll ended in the last step.
    rested: Vec<NodeId>,
    /// The number of the next call (the order of the events).
    order: u64,
}

impl ScrollAnimations {
    /// The number of the next call.
    fn next_order(&mut self) -> u64 {
        self.order += 1;
        self.order
    }

    /// True if a frame has something to do. A running gesture needs none.
    pub(crate) fn is_active(&self) -> bool {
        !(self.running.is_empty()
            && (self.gesture || self.followed.is_empty())
            && self.wheel_gestures.is_empty()
            && self.ended.is_empty()
            && self.cancelled.is_empty())
    }

    /// A gesture of the trackpad starts or ends (with its momentum).
    pub(crate) fn set_gesture(&mut self, running: bool) {
        self.gesture = running;
        for frames in self.followed.values_mut() {
            *frames = REST_FRAMES;
        }
    }

    /// True while a gesture of the trackpad runs.
    pub(crate) fn in_gesture(&self) -> bool {
        self.gesture
    }

    /// `node` follows the fingers on the trackpad: what moved it stops, and
    /// one `scrollend` comes after the gesture.
    pub(crate) fn follow(&mut self, node: NodeId) {
        self.running.remove(&node);
        self.wheel_gestures.remove(&node);
        self.snap_wheels.remove(&node);
        self.ended.remove(&node);
        self.cancelled.remove(&node);
        self.followed.insert(node, REST_FRAMES);
    }

    /// `node` follows the wheel without a gesture of the trackpad: the scroll ends about
    /// 520 ms after the start of the last notch, which moves for [`WHEEL_MS`].
    pub(crate) fn follow_wheel(&mut self, node: NodeId) {
        self.follow(node);
        let moving = (WHEEL_MS * 0.06).ceil() as u16;
        self.followed.insert(node, WHEEL_GESTURE_FRAMES - moving);
    }

    /// The scroll containers whose scroll by a gesture of the trackpad ended
    /// in the last step: they snap now, or their scroll ends
    /// ([`ScrollAnimations::end`]).
    pub(crate) fn take_rested(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.rested)
    }

    /// True if `node` still moves or waits for the end of a wheel gesture:
    /// its `scrollend` comes later.
    pub(crate) fn moves(&self, node: NodeId) -> bool {
        self.running.contains_key(&node)
            || self.wheel_gestures.contains_key(&node)
            || self.followed.contains_key(&node)
    }

    /// Adds the scroll containers with an event to come.
    pub(crate) fn add_waiting(&self, nodes: &mut std::collections::HashSet<NodeId>) {
        nodes.extend(self.ended.keys().chain(self.cancelled.keys()).copied());
        nodes.extend(self.settled.iter().map(|(node, _)| *node));
        nodes.extend(self.rested.iter().copied());
    }

    /// Forgets the nodes that left the arena `dom`.
    pub(crate) fn drop_gone(&mut self, dom: &swb_dom::Document) {
        self.running.retain(|node, _| dom.has(*node));
        self.wheel_gestures.retain(|node, _| dom.has(*node));
        self.snap_wheels.retain(|node, _| dom.has(*node));
        self.followed.retain(|node, _| dom.has(*node));
    }

    /// True if `scrollend` of `node` is on its way (an animation ended, or
    /// an instant scroll stopped one).
    pub(crate) fn ends(&self, node: NodeId) -> bool {
        self.ended.contains_key(&node) || self.cancelled.contains_key(&node)
    }

    /// The target and the motion of the animation of `node`, if it moves.
    pub(crate) fn target(&self, node: NodeId) -> Option<(Point, Motion)> {
        self.running.get(&node).map(|r| (r.to, r.motion))
    }

    /// Starts to move `node`; replaces what moves it now. A movement to the
    /// same target with the same motion goes on.
    pub(crate) fn start(
        &mut self,
        node: NodeId,
        from: Point,
        to: Point,
        motion: Motion,
        at: StartAt,
    ) {
        if self
            .running
            .get(&node)
            .is_some_and(|r| r.to == to && r.motion == motion)
        {
            return;
        }
        self.ended.remove(&node);
        self.cancelled.remove(&node);
        self.followed.remove(&node);
        if motion == Motion::Snap {
            // The gesture ends with the move to the snap position.
            self.wheel_gestures.remove(&node);
        }
        let order = self.next_order();
        self.running.insert(
            node,
            Running {
                from,
                to,
                motion,
                start: match at {
                    StartAt::NextFrame => None,
                    StartAt::Time(t) => Some(t),
                },
                order,
            },
        );
    }

    /// An instant scroll of `node` (or another scroll that replaces what
    /// moves it): stops the animation where it is. Its `scrollend` comes in
    /// the next frame. True if something moved it.
    pub(crate) fn interrupt(&mut self, node: NodeId) -> bool {
        self.snap_wheels.remove(&node);
        let stopped = self.running.remove(&node).is_some()
            | self.wheel_gestures.remove(&node).is_some()
            | self.followed.remove(&node).is_some();
        if stopped && !self.cancelled.contains_key(&node) {
            let order = self.next_order();
            self.cancelled.insert(node, order);
        }
        stopped
    }

    /// The wheel moved `node`: the gesture ends 520 ms after the last notch,
    /// and `scrollend` follows.
    pub(crate) fn wheel_notch(&mut self, node: NodeId) {
        self.ended.remove(&node);
        self.wheel_gestures.insert(node, WHEEL_GESTURE_FRAMES);
    }

    /// The wheel moves the snap container `node` by `delta`: when the
    /// animation ends, the container goes to a snap position in the
    /// direction of the delta ([`ScrollAnimations::take_settled`]).
    pub(crate) fn wheel_snap(&mut self, node: NodeId, delta: Point) {
        self.snap_wheels.insert(node, delta);
    }

    /// The snap containers whose wheel animation ended in the last step,
    /// with the delta of the last notch. Each one goes to its snap position
    /// ([`Motion::Snap`], by [`ScrollAnimations::start`]); one that has none
    /// is quiet until the gesture ends.
    pub(crate) fn take_settled(&mut self) -> Vec<(NodeId, Point)> {
        std::mem::take(&mut self.settled)
    }

    /// A scroll of `node` ended: `scrollend` follows after the frames of
    /// the delay, or (`now`) in the next frame.
    pub(crate) fn end(&mut self, node: NodeId, now: bool) {
        let order = self.next_order();
        self.ended
            .insert(node, (if now { 0 } else { END_FRAMES }, order));
    }

    /// The step of the frame at the time `now`: the new offsets, the
    /// viewport first (measured in Chromium 148: its `scroll` event comes
    /// before the container's in each frame), then in the order of the calls.
    pub(crate) fn step(&mut self, now: f64) -> Vec<(NodeId, Point)> {
        let mut moves = Vec::with_capacity(self.running.len());
        let mut finished = Vec::new();
        self.running.retain(|&node, r| {
            // A call from a task starts with the first frame after it.
            r.start.get_or_insert(now);
            let (offset, last) = r.at(now);
            moves.push((node, r.order, offset));
            if last {
                finished.push((r.order, node, r.motion));
            }
            !last
        });
        self.settled.clear();
        moves.sort_by_key(|(node, order, _)| (*node != NodeId::DOCUMENT, *order));
        finished.sort_by_key(|(order, _, _)| *order);
        for (_, node, motion) in finished {
            // The gesture of a wheel ends later than its animation.
            if matches!(motion, Motion::Wheel { .. }) {
                if let Some(delta) = self.snap_wheels.remove(&node) {
                    self.settled.push((node, delta));
                }
            } else {
                self.end(node, false);
            }
        }
        let mut done = Vec::new();
        self.wheel_gestures.retain(|&node, frames| {
            *frames = frames.saturating_sub(1);
            if *frames == 0 {
                done.push(node);
            }
            *frames > 0
        });
        done.sort_by_key(|node| node.index());
        for node in done {
            // The animation has ended long ago (195 ms against 520 ms).
            if !self.running.contains_key(&node) {
                self.end(node, true);
            }
        }
        if !self.gesture && !self.followed.is_empty() {
            let rested = &mut self.rested;
            self.followed.retain(|&node, frames| {
                *frames = frames.saturating_sub(1);
                if *frames == 0 {
                    rested.push(node);
                }
                *frames > 0
            });
            rested.sort_by_key(|node| node.index());
        }
        moves
            .into_iter()
            .map(|(node, _, offset)| (node, offset))
            .collect()
    }

    /// The scroll containers whose `scrollend` is due in this frame, after
    /// the interrupted ones ([`ScrollAnimations::take_interrupted`]).
    pub(crate) fn take_ended(&mut self) -> Vec<NodeId> {
        let mut due = Vec::new();
        self.ended.retain(|&node, (frames, order)| {
            if *frames == 0 {
                due.push((*order, node));
                return false;
            }
            *frames -= 1;
            true
        });
        due.sort_by_key(|(order, _)| *order);
        due.into_iter().map(|(_, node)| node).collect()
    }

    /// The scroll containers whose animation an instant scroll stopped:
    /// `scrollend` before the `scroll` events of the frame.
    pub(crate) fn take_interrupted(&mut self) -> Vec<NodeId> {
        let mut stopped: Vec<(u64, NodeId)> = std::mem::take(&mut self.cancelled)
            .into_iter()
            .map(|(node, order)| (order, node))
            .collect();
        stopped.sort_by_key(|(order, _)| *order);
        stopped.into_iter().map(|(_, node)| node).collect()
    }

    /// Drops the waiting `scrollend` events (no script sees them).
    pub(crate) fn drop_ended(&mut self) {
        self.ended.clear();
        self.cancelled.clear();
        // A wheel gesture without a script that listens has no use.
        self.wheel_gestures.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The length of a frame in milliseconds.
    const FRAME_MS: f64 = 1000.0 / 60.0;

    /// The offsets of a scroll of `distance` px, frame by frame; the call
    /// is made in the frame at 0.
    fn frames(distance: f32, motion: Motion) -> Vec<f32> {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        animations.start(
            node,
            Point::default(),
            Point::new(0.0, distance),
            motion,
            StartAt::Time(1000.0),
        );
        let mut out = Vec::new();
        for i in 1..200 {
            let moves = animations.step(f64::from(i) * FRAME_MS + 1000.0);
            out.extend(moves.iter().map(|(_, p)| p.y));
        }
        out
    }

    /// Chromium 148: `scrollTo({top: 4000, behavior: 'smooth'})` from an
    /// animation frame callback, `scrollY` in each animation frame after it.
    #[test]
    fn a_smooth_scroll_moves_as_in_chromium() {
        let measured = [
            2, 9, 22, 41, 67, 103, 150, 211, 289, 390, 520, 686, 895, 1144, 1414, 1677, 1915, 2123,
            2303, 2460, 2599, 2721, 2831, 2930, 3019, 3100, 3174, 3242, 3304, 3362, 3415, 3464,
            3510, 3552, 3591, 3628, 3661, 3693, 3722, 3749, 3775, 3798, 3820, 3840, 3858, 3875,
            3891, 3906, 3919, 3931, 3942, 3952, 3960, 3968, 3975, 3981, 3986, 3990, 3994, 3996,
            3998, 3999, 4000,
        ];
        let steps = frames(4000.0, Motion::Smooth);
        for (i, (got, want)) in steps.iter().zip(measured).enumerate() {
            assert!((got - want as f32).abs() <= 1.0, "{i}: {got} {want}");
        }
        // The offset shows as 4000 (whole px) in the 63rd frame; the step that
        // ends the curve is one later.
        assert_eq!(steps.iter().position(|y| y.round() == 4000.0), Some(62));
        assert_eq!(steps.iter().position(|y| *y == 4000.0), Some(63));
    }

    #[test]
    fn the_length_grows_with_the_square_root() {
        // 100 px: 167 ms, that is 10 frames; from 8100 px on 1.5 s.
        assert_eq!(frames(100.0, Motion::Smooth).len(), 10);
        assert_eq!(frames(1e6, Motion::Smooth).len(), 90);
        assert_eq!(frames(1e30, Motion::Smooth).last(), Some(&1e30));
        assert_eq!(frames(0.0, Motion::Smooth), [0.0]);
        // A key takes 150 ms, whatever the distance.
        assert_eq!(frames(40.0, Motion::Key).len(), 9);
        assert_eq!(frames(29400.0, Motion::Key).len(), 9);
    }

    /// Chromium 148 in a window: a key of 40 px and a wheel notch of 120 px,
    /// `scrollY` in each animation frame (the input came 12 and 46 ms after
    /// the start of the sampling).
    #[test]
    fn keys_and_notches_move_as_in_chromium() {
        let cases: [(f32, Motion, f64, &[f32]); 2] = [
            (
                40.0,
                Motion::Key,
                12.0,
                &[3., 7., 14., 21., 29., 35., 38., 40.],
            ),
            (
                120.0,
                Motion::Wheel { again: false },
                46.0,
                &[2., 7., 16., 29., 45., 63., 80., 95., 107., 115., 119., 120.],
            ),
        ];
        for (distance, motion, input, measured) in cases {
            let mut animations = ScrollAnimations::default();
            animations.start(
                NodeId::DOCUMENT,
                Point::default(),
                Point::new(0.0, distance),
                motion,
                StartAt::Time(input),
            );
            // The frames at 40, 57, 74, ... for the key; 57, 74, ... for the
            // wheel (the grid of the sampling).
            let first = if input < 40.0 { 40.0 } else { 57.0 };
            let steps: Vec<f32> = (0..measured.len())
                .map(|i| {
                    let moves = animations.step(first + i as f64 * FRAME_MS);
                    moves.last().map_or(0.0, |(_, p)| p.y)
                })
                .collect();
            for (got, want) in steps.iter().zip(measured) {
                // The input and the frames of the sampling are not on one grid (the
                // first frames of the sample are 22 ms apart).
                assert!((got - want).abs() <= 8.0, "{motion:?}: {steps:?}");
            }
        }
    }

    #[test]
    fn the_same_target_goes_on_and_another_one_starts_again() {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        let mut at = Point::default();
        let mut arrived = None;
        for i in 0..200 {
            if i < 120 {
                // 1 px more in each frame: the curve starts again.
                let to = Point::new(0.0, 2000.0 + i as f32);
                animations.start(node, at, to, Motion::Smooth, StartAt::NextFrame);
            }
            for (_, offset) in animations.step(f64::from(i) * FRAME_MS) {
                at = offset;
            }
            if i > 0 && arrived.is_none() && at.y >= 2000.0 {
                arrived = Some(i);
            }
        }
        // Advances by about 2 px per frame while the target moves, then
        // runs out: the content is far from the target after 120 frames.
        assert!(arrived.is_some_and(|i| i >= 120), "{arrived:?}");
        let mut same = ScrollAnimations::default();
        let mut at = Point::default();
        for i in 0..200 {
            if i < 120 {
                same.start(
                    node,
                    at,
                    Point::new(0.0, 2000.0),
                    Motion::Smooth,
                    StartAt::NextFrame,
                );
            }
            for (_, offset) in same.step(f64::from(i) * FRAME_MS) {
                at = offset;
            }
            if at.y == 2000.0 {
                assert_eq!(i, 45);
                break;
            }
        }
        assert_eq!(at.y, 2000.0);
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

    #[test]
    fn an_instant_scroll_gives_one_scrollend_before_its_scroll_event() {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        animations.start(
            node,
            Point::default(),
            Point::new(0.0, 900.0),
            Motion::Smooth,
            StartAt::NextFrame,
        );
        animations.step(0.0);
        assert!(animations.moves(node));
        assert!(animations.interrupt(node));
        assert!(!animations.moves(node) && animations.ends(node));
        assert_eq!(animations.take_interrupted(), [node]);
        assert!(!animations.is_active());
        // Nothing moved it: no `scrollend` of its own.
        assert!(!animations.interrupt(node));
    }

    #[test]
    fn a_wheel_gesture_ends_after_a_pause() {
        let mut animations = ScrollAnimations::default();
        let node = NodeId::DOCUMENT;
        animations.wheel_notch(node);
        assert!(animations.moves(node));
        for _ in 0..30 {
            animations.step(0.0);
            assert_eq!(animations.take_ended().len(), 0);
        }
        animations.step(0.0);
        assert_eq!(animations.take_ended(), [node]);
        assert!(!animations.is_active());
        // A notch in the pause starts the wait again.
        animations.wheel_notch(node);
        for _ in 0..20 {
            animations.step(0.0);
        }
        animations.wheel_notch(node);
        for _ in 0..30 {
            animations.step(0.0);
        }
        assert_eq!(animations.take_ended().len(), 0);
    }
}
