//! The animations that follow a scroll offset (`animation-timeline`, ADR 0210): what a record
//! keeps besides the others ([`ScrollDriven`]), and the change from one timeline to another.
//!
//! The times of such an animation are percentages of its timeline, in the fields that hold ms for
//! the timeline of the document. The engine finds the scroll containers and the subjects in the
//! layout and gives a [`TimelineSample`] per animation, once per frame
//! ([`DocumentAnimations::set_samples`]); between two of them the time stands still, so a script
//! reads the values of the last frame (measured in Chrome 159). No clock moves these animations:
//! they ask for no frames, except for the first sample after a change.
//!
//! <https://drafts.csswg.org/web-animations-2/#progress-based-timelines>,
//! <https://drafts.csswg.org/web-animations-2/#setting-the-timeline>.

use std::sync::Arc;

use super::{
    AnimationId, AnimationOwner, AnimationPlayState, AnimationRecord, DocumentAnimations, Pending,
    round_noise,
};
use crate::animation::keyframes::KeyframeSet;
use crate::animation::properties::AnimationEntry;
use crate::animation::timeline::{AnimationTimeline, RangeBound, RangeName, TimelineSpan};
use crate::animation::timing::{ComputedTiming, Timing};

/// The elapsed time in seconds that Chrome 159 gives the events of these animations for the whole
/// timeline.
const EVENT_SECONDS: f64 = 0.006_4;

/// The largest distance (percent) that counts as float noise: the percentages of styles are
/// `f32`.
const NOISE: f64 = 1e-5;

/// What an animation on a scroll timeline or a view timeline has besides the others.
#[derive(Clone, Debug)]
pub(super) struct ScrollDriven {
    timeline: AnimationTimeline,
    /// `animation-range`.
    range: [RangeBound; 2],
    /// The timing as specified, in ms.
    specified: Timing,
    /// True if `animation-duration` is `auto`.
    auto: bool,
    /// The time of the timeline in percent at the last sample; `None` while it is inactive.
    now: Option<f64>,
    /// What the timeline measured at the last sample.
    span: Option<TimelineSpan>,
    /// The start and the end of the range in percent of the timeline.
    attachment: (f64, f64),
    /// True while the start time follows the range ("auto align start time"): not after a script
    /// moved the animation.
    aligned: bool,
    /// True until the next sample: the animation is new, or a command changed it.
    waits: bool,
    /// The part of its end time that an animation paused on another timeline holds, until the
    /// first sample tells the end.
    held: Option<f64>,
    /// The keyframes, if some have offsets in named ranges.
    source: Option<Arc<KeyframeSet>>,
    /// True if the timing or the keyframes changed since the last update.
    changed: bool,
}

/// An animation whose timeline the engine samples.
#[derive(Clone, Debug)]
pub struct TimelineRequest {
    /// The animation.
    pub id: AnimationId,
    /// Its element: names and the nearest scroll container count from it, and it is the subject
    /// of `view()`.
    pub owner: AnimationOwner,
    /// `animation-timeline`.
    pub timeline: AnimationTimeline,
}

/// The state of a timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimelineSample {
    /// No timeline has the name: as `animation-timeline: none`.
    Missing,
    /// An inactive timeline: no scroll container, or several of one name.
    Inactive,
    /// The timeline at a scroll offset.
    Active {
        /// The time in percent ([`TimelineSpan::progress`]).
        now: f64,
        /// What it measures.
        span: TimelineSpan,
    },
}

impl ScrollDriven {
    fn new(entry: &AnimationEntry<'_>, specified: Timing) -> Self {
        ScrollDriven {
            timeline: entry.timeline.clone(),
            range: entry.range.map(Clone::clone),
            specified,
            auto: false,
            now: None,
            span: None,
            attachment: (0.0, 100.0),
            aligned: true,
            waits: true,
            held: None,
            source: None,
            changed: true,
        }
    }

    /// Measures the range on `span`.
    ///
    /// Until the timeline was active, a range with an offset has no length (Chrome 159).
    fn measure(&mut self) {
        let [start, end] = &self.range;
        let normal = |bound: &RangeBound| bound.name.is_none() && bound.offset.is_none();
        let (first, last) = match self.span {
            Some(span) => span.attachment(start, end),
            None if normal(end) => (0.0, 100.0),
            None => (0.0, 0.0),
        };
        self.attachment = (round_noise(first), round_noise(last));
        self.changed = true;
    }

    /// The timing in percent.
    fn timing(&self) -> Timing {
        let (first, last) = self.attachment;
        self.specified
            .for_progress(self.auto, round_noise(last - first))
    }
}

impl AnimationRecord {
    /// The scroll-driven part, while the animation has such a timeline.
    fn scroll(&self) -> Option<&ScrollDriven> {
        self.scroll.as_deref().filter(|_| !self.detached)
    }

    /// The timing as the styles and scripts gave it, in ms, and whether the duration is `auto`.
    pub fn specified_timing(&self) -> (&Timing, bool) {
        let timing = self.scroll().map_or(&self.timing, |s| &s.specified);
        (timing, self.auto_duration)
    }

    /// A script changes the specified timing (in ms), and with `auto` whether the duration is
    /// `auto`; the percentages of a scroll timeline follow.
    pub(super) fn change_timing(&mut self, auto: Option<bool>, change: impl FnOnce(&mut Timing)) {
        self.auto_duration = auto.unwrap_or(self.auto_duration);
        let Some(scroll) = &mut self.scroll else {
            change(&mut self.timing);
            return;
        };
        change(&mut scroll.specified);
        scroll.auto = self.auto_duration;
        scroll.changed = true;
        self.retime();
    }

    /// True while the animation has no timeline: a script or the styles took it away, or no
    /// timeline has the name.
    pub fn has_no_timeline(&self) -> bool {
        self.detached
    }

    /// True while the animation follows a scroll offset: its times are percentages.
    pub fn follows_scroll(&self) -> bool {
        self.scroll().is_some()
    }

    /// The offset of a keyframe at the part `part` of the range `name`, on the timeline as the
    /// last sample measured it.
    pub fn range_offset(&self, name: RangeName, part: f64) -> Option<f64> {
        let scroll = self.scroll()?;
        scroll.span?.keyframe_offset(name, part, scroll.attachment)
    }

    /// The time of the animation's timeline when that of the document is at `document`; `None`
    /// without a timeline or with an inactive one.
    pub(super) fn timeline_time(&self, document: f64) -> Option<f64> {
        if self.detached {
            return None;
        }
        match &self.scroll {
            Some(scroll) => scroll.now,
            None => Some(document),
        }
    }

    /// True until the engine sampled the timeline.
    pub(super) fn waits_for_sample(&self) -> bool {
        self.scroll.as_ref().is_some_and(|s| s.waits)
    }

    /// Notes a command of a script or of the styles; `aligned` tells if the start time follows
    /// the range from the next sample on.
    pub(super) fn commanded(&mut self, aligned: bool) {
        if let Some(scroll) = &mut self.scroll {
            scroll.aligned = aligned;
            scroll.waits = true;
        }
    }

    /// On a scroll timeline whose range gives the start time, notes a new playback rate: the
    /// next sample moves the start time to the edge of the new direction. False otherwise.
    pub(super) fn keeps_aligned(&mut self) -> bool {
        let Some(scroll) = self.scroll().filter(|s| s.aligned) else {
            return false;
        };
        let (first, last) = scroll.attachment;
        if self.hold_time.is_none() && self.start_time.is_some() {
            self.start_time = Some(if self.rate < 0.0 { last } else { first });
        }
        self.commanded(true);
        true
    }

    /// Plays on a scroll timeline: from the next sample on the start time is the start of the
    /// range (its end when the animation plays backwards).
    pub(super) fn play_aligned(&mut self) {
        self.cancelled = false;
        if self.hold_time.is_some() {
            self.start_time = None;
        }
        self.pending = Some(Pending::Play);
        self.commanded(true);
    }

    /// [`AnimationRecord::resolve_pending`] on a scroll timeline.
    pub(super) fn resolve_on_scroll(&mut self) {
        let Some(scroll) = self.scroll() else {
            return;
        };
        let (aligned, now) = (scroll.aligned, scroll.now);
        let edges = scroll.attachment;
        let edge = |rate: f64| if rate < 0.0 { edges.1 } else { edges.0 };
        let Some(now) = now else {
            // The animation waits for its timeline, at the start of the range.
            if aligned && self.pending == Some(Pending::Play) && self.start_time.is_none() {
                self.start_time = Some(edge(self.rate));
            }
            return;
        };
        let pending = self.pending.take();
        if pending.is_some() {
            self.apply_pending_rate();
        }
        let edge = edge(self.rate);
        match pending {
            Some(Pending::Play) => {
                self.start_time = Some(match self.hold_time {
                    Some(hold) if !aligned => self.start_for(hold, now),
                    _ => edge,
                });
                self.hold_time = None;
            }
            Some(Pending::Pause) => {
                if self.hold_time.is_none() {
                    // Paused from the start: it holds the present place.
                    self.start_time = Some(edge);
                    self.hold_time = self.current_time(now);
                }
                self.start_time = None;
            }
            None if aligned && self.start_time.is_some() => self.start_time = Some(edge),
            None => {}
        }
    }

    /// The timing of the effect at the local time `local` in percent. The ends of the active
    /// interval belong to it where the timeline has its own ends: without a fill, an animation
    /// over the whole timeline shows its last value at the end of the scroll range.
    /// <https://drafts.csswg.org/web-animations-2/#at-progress-timeline-boundary>
    pub(super) fn timing_on_scroll(&self, local: Option<f64>) -> ComputedTiming {
        let timing = &self.timing;
        let backwards = self.rate < 0.0;
        let (Some(scroll), Some(local)) = (self.scroll(), local) else {
            return timing.compute_in(local, backwards);
        };
        let active = timing.active_duration();
        // The parts of the percentages carry float noise.
        let local = [timing.delay, timing.delay + active]
            .into_iter()
            .find(|end| (end - local).abs() < NOISE)
            .unwrap_or(local);
        // The place on the timeline that the local time stands for.
        let place = if backwards {
            scroll.attachment.1 - local
        } else {
            scroll.attachment.0 + local
        };
        let at = |now: f64| (now - place).abs() < NOISE;
        let there = self.start_time.is_none() || scroll.now.is_some_and(at);
        let at_end = there && (at(0.0) || at(100.0));
        timing.compute_at(Some(local), backwards, at_end && active > 0.0)
    }

    /// The elapsed time of an event in seconds, for `elapsed` in the unit of the timing.
    pub(super) fn event_seconds(&self, elapsed: f64) -> f64 {
        if self.follows_scroll() {
            (elapsed * 1e5).round() / 1e7 * EVENT_SECONDS
        } else {
            elapsed / 1000.0
        }
    }

    /// The keyframes that count at the iteration `progress`: `set`, the ones of the `@keyframes`
    /// rule, or if some are in named ranges, those around `progress` at their places.
    pub(crate) fn keyframes_at(&self, set: Arc<KeyframeSet>, progress: f64) -> Arc<KeyframeSet> {
        let Some((scroll, span)) = self.scroll().and_then(|s| Some((s, s.span?))) else {
            return set;
        };
        let Some(source) = &scroll.source else {
            return set;
        };
        let place = |name, part| span.keyframe_offset(name, part, scroll.attachment);
        Arc::new(source.placed_around(progress, place))
    }

    /// Notes that the timing and the keyframes of the last sample were looked at; true if they
    /// had changed.
    pub(super) fn take_measured(&mut self) -> bool {
        self.scroll
            .as_mut()
            .is_some_and(|s| std::mem::take(&mut s.changed))
    }

    /// Applies `animation-timeline` and `animation-range` of `entry`, and the timing `timing` (in
    /// ms; `auto` tells if its duration is `auto`) at the time `document` of the document's timeline; `set` are the keyframes. A timeline
    /// that a script set stays. Returns true if something changed.
    pub(super) fn follow(
        &mut self,
        entry: &AnimationEntry<'_>,
        (mut timing, auto): (Timing, bool),
        set: &Arc<KeyframeSet>,
        (fresh, document): (bool, f64),
    ) -> bool {
        self.auto_duration = auto;
        let on_scroll = !matches!(
            entry.timeline,
            AnimationTimeline::Auto | AnimationTimeline::None
        );
        if !on_scroll || self.timeline_set {
            let detached = if self.timeline_set {
                self.detached
            } else {
                matches!(entry.timeline, AnimationTimeline::None)
            };
            let changed = self.timing != timing;
            if !fresh && (self.scroll.is_some() || self.detached != detached) {
                self.change_timeline(document, |record| {
                    record.scroll = None;
                    record.detached = detached;
                    record.timing = timing;
                });
                return true;
            }
            self.detached = detached;
            self.timing = timing;
            return changed;
        }
        let source = (!set.ranged.is_empty()).then(|| Arc::clone(set));
        if let Some(scroll) = &mut self.scroll
            && scroll.timeline == *entry.timeline
        {
            let same_keyframes = match (&scroll.source, &source) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if same_keyframes
                && scroll.auto == auto
                && scroll.specified == timing
                && scroll.range.each_ref() == entry.range
            {
                return false;
            }
            scroll.source = source;
            scroll.auto = auto;
            std::mem::swap(&mut scroll.specified, &mut timing);
            scroll.range = entry.range.map(Clone::clone);
            scroll.measure();
            scroll.waits = true;
            self.retime();
            return true;
        }
        let mut scroll = Box::new(ScrollDriven::new(entry, timing));
        scroll.source = source;
        scroll.auto = auto;
        scroll.measure();
        if fresh {
            self.scroll = Some(scroll);
            self.retime();
        } else {
            self.change_timeline(document, |record| {
                record.scroll = Some(scroll);
                record.detached = false;
                record.retime();
            });
        }
        true
    }

    /// Takes the scroll timeline away for a script's timeline; `detached` tells if that is null.
    /// False if there was none.
    pub(super) fn leave_scroll(&mut self, detached: bool, document: f64) -> bool {
        let Some(timing) = self.scroll.as_ref().map(|s| s.specified.clone()) else {
            return false;
        };
        self.change_timeline(document, |record| {
            record.scroll = None;
            record.detached = detached;
            record.timing = timing;
        });
        true
    }

    /// Computes the timing from the specified one and the range.
    fn retime(&mut self) {
        if let Some(scroll) = &self.scroll {
            self.timing = if self.detached {
                scroll.specified.clone()
            } else {
                scroll.timing()
            };
        }
    }

    /// "Set the timeline of an animation": `change` sets the timeline and the timing. An
    /// animation that leaves a scroll timeline keeps its progress, one that comes to such a
    /// timeline follows it unless it is paused.
    fn change_timeline(&mut self, document: f64, change: impl FnOnce(&mut Self)) {
        let state = self.play_state(document);
        let end = self.timing.end_time();
        let part = self.current_time(document).map(|current| {
            if end > 0.0 && end.is_finite() {
                current / end
            } else {
                0.0
            }
        });
        let from_scroll = self.follows_scroll();
        change(self);
        self.notified = false;
        self.previous = None;
        if self.follows_scroll() {
            self.apply_pending_rate();
            self.start_time = None;
            self.hold_time = None;
            self.pending = None;
            match state {
                AnimationPlayState::Running | AnimationPlayState::Finished => {
                    self.pending = Some(Pending::Play);
                }
                AnimationPlayState::Paused => {
                    let part = part.unwrap_or(0.0);
                    self.hold_time = Some(part * self.timing.end_time());
                    if let Some(scroll) = &mut self.scroll {
                        scroll.held = Some(part);
                    }
                }
                AnimationPlayState::Idle => {}
            }
            return;
        }
        if !from_scroll || state == AnimationPlayState::Idle {
            return;
        }
        if let Some(part) = part {
            // Never fails: the time is resolved.
            let _ = self.set_current_time(Some(part * self.timing.end_time()), document);
            return;
        }
        // The timeline was never active: it starts now.
        self.start_time = None;
        self.hold_time = Some(0.0);
        if self.pending.is_none() {
            self.pending = Some(Pending::Play);
        }
    }

    /// Takes a sample of the timeline at the time `document` of the document's timeline. Returns
    /// true if it differs from the last one.
    fn sample(&mut self, sample: &TimelineSample, document: f64) -> bool {
        let Some(scroll) = &mut self.scroll else {
            return false;
        };
        let mut changed = std::mem::take(&mut scroll.waits);
        let missing = *sample == TimelineSample::Missing;
        if missing != self.detached {
            self.change_timeline(document, |record| {
                record.detached = missing;
                record.retime();
            });
            changed = true;
        }
        let (now, span) = match *sample {
            TimelineSample::Active { now, span } => (Some(now), Some(span)),
            TimelineSample::Missing | TimelineSample::Inactive => (None, None),
        };
        let Some(scroll) = &mut self.scroll else {
            return changed;
        };
        changed |= scroll.now != now;
        scroll.now = now;
        // An inactive timeline keeps what it measured: the time tells that there is no value.
        if span.is_some() && scroll.span != span {
            scroll.span = span;
            scroll.measure();
            self.retime();
            changed = true;
        }
        if now.is_some()
            && let Some(part) = self.scroll.as_mut().and_then(|s| s.held.take())
            && self.hold_time.is_some()
        {
            self.hold_time = Some(part * self.timing.end_time());
        }
        changed
    }
}

impl DocumentAnimations {
    /// True if an animation follows a scroll offset: then the engine samples the timelines
    /// ([`DocumentAnimations::timeline_requests`]) at each frame.
    pub fn has_scroll_driven(&self) -> bool {
        !self.scroll_driven.is_empty()
    }

    /// True if one of these animations is new or got a command since its last sample.
    pub fn waits_for_samples(&self) -> bool {
        let mut ids = self.scroll_driven.iter();
        ids.any(|&id| {
            self.record(id)
                .is_some_and(AnimationRecord::waits_for_sample)
        })
    }

    /// The animations that follow a scroll offset, with their timelines.
    pub fn timeline_requests(&self) -> Vec<TimelineRequest> {
        self.scroll_driven
            .iter()
            .filter_map(|&id| {
                let record = self.record(id)?;
                Some(TimelineRequest {
                    id,
                    owner: record.owner,
                    timeline: record.scroll.as_ref()?.timeline.clone(),
                })
            })
            .collect()
    }

    /// Sets the samples of timelines, one per request. Returns true if one differs from the last
    /// one: then an update ([`DocumentAnimations::update`]) applies them.
    pub fn set_samples(&mut self, samples: &[(AnimationId, TimelineSample)]) -> bool {
        let time = self.time;
        let mut changed = false;
        for (id, sample) in samples {
            if let Some(record) = self.records.get_mut(id) {
                changed |= record.sample(sample, time);
            }
        }
        if changed {
            self.invalidate();
        }
        changed
    }

    /// Lets the animations stay as they are until the next samples: there is no layout to
    /// sample.
    pub fn skip_samples(&mut self) {
        for id in &self.scroll_driven {
            if let Some(scroll) = self.records.get_mut(id).and_then(|r| r.scroll.as_mut()) {
                scroll.waits = false;
            }
        }
        self.invalidate();
    }

    /// Keeps the list of the animations that follow a scroll offset for the record `id`.
    pub(super) fn note_scroll_driven(&mut self, id: AnimationId) {
        if self.records.get(&id).is_some_and(|r| r.scroll.is_some()) {
            self.scroll_driven.insert(id);
        } else if !self.scroll_driven.is_empty() {
            self.scroll_driven.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests;
