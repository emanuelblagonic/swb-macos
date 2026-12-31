//! The playback of one animation (Web Animations 1 §4.4,
//! <https://drafts.csswg.org/web-animations-1/#animations>): the current
//! time, the play state, and the procedures that scripts and the cascade
//! run (play, pause, finish, cancel, reverse, the playback rates, the start
//! time, the seek), on the start time, the hold time and the pending task
//! of an [`AnimationRecord`].
//!
//! Two parts differ from the text of the specification, with the same
//! results:
//!
//! - A pending pause takes its hold time at once (scripts read the same
//!   current time until the update that ends it).
//! - The hold time of a finished animation is not stored: the current time
//!   of an animation that ran past its end is the later of the end and the
//!   current time of the last update or seek ([`AnimationRecord::previous`]),
//!   which is what "update an animation's finished state" makes of it. The
//!   start time stays, and with it the times of the events.
//!
//! Every time that a script gives is made finite and at most [`MAX_TIME`]
//! ([`finite_time`]), so that no sum of times is NaN.

use super::script::EffectSource;
use super::{AnimationPlayState, AnimationRecord, FRAME_MS, Pending, cancel_elapsed, round_noise};
use crate::animation::Phase;
use crate::animation::timing::ComputedTiming;

/// The largest time (ms) that a record holds.
const MAX_TIME: f64 = 1e300;

/// `time` as a finite number of at most [`MAX_TIME`]; NaN is 0.
fn finite_time(time: f64) -> f64 {
    if time.is_nan() {
        0.0
    } else {
        time.clamp(-MAX_TIME, MAX_TIME)
    }
}

/// Why a procedure of an animation failed (the caller throws).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationError {
    /// `finish()` of an animation with an infinite end.
    InfiniteEnd,
    /// `finish()` with a playback rate of 0.
    ZeroRate,
    /// An animation that plays backwards has an infinite end to start from.
    ReversedInfinite,
    /// `reverse()` without an active timeline.
    NoTimeline,
    /// The current time cannot become unresolved.
    Unresolved,
}

impl AnimationRecord {
    /// The current time at the timeline time `timeline`; `None` when idle.
    /// A running animation's time is rounded to 1e-9 ms ([`round_noise`]):
    /// `timeline - start` has float noise, and an update at the scheduled
    /// end of an iteration must see the boundary reached (349.795982 −
    /// 149.795982 is 199.99999999999997). It stops at the end.
    /// <https://drafts.csswg.org/web-animations-1/#the-current-time-of-an-animation>
    pub fn current_time(&self, timeline: f64) -> Option<f64> {
        if self.hold_time.is_some() {
            return self.hold_time;
        }
        let time = self.unconstrained_time(timeline)?;
        if self.pending.is_some() {
            return Some(time);
        }
        let end = self.timing.end_time();
        if self.follows_scroll() {
            if matches!(self.source, EffectSource::None) && self.previous.is_some() {
                // A script took the effect away: the time stands still.
                return self.previous;
            }
            // The end can move at each layout.
            return Some(if self.rate > 0.0 {
                time.min(end)
            } else {
                time.max(0.0)
            });
        }
        if self.rate > 0.0 && time >= end {
            return Some(self.previous.map_or(end, |p| p.max(end)));
        }
        if self.rate < 0.0 && time <= 0.0 {
            return Some(self.previous.map_or(0.0, |p| p.min(0.0)));
        }
        Some(time)
    }

    /// The current time from the start time alone, also past the end.
    pub(super) fn unconstrained_time(&self, timeline: f64) -> Option<f64> {
        let elapsed = self.timeline_time(timeline)? - self.start_time?;
        Some(round_noise(if self.rate == 1.0 {
            elapsed
        } else {
            finite_time(elapsed * self.rate)
        }))
    }

    /// The timeline time at which a running animation with the start time
    /// `start` has the current time `local`.
    pub(super) fn timeline_time_of(&self, start: f64, local: f64) -> f64 {
        if self.rate == 1.0 {
            start + local
        } else {
            start + local / self.rate
        }
    }

    /// The start time with which the current time is `local` at the
    /// timeline time `timeline`.
    pub(super) fn start_for(&self, local: f64, timeline: f64) -> f64 {
        if self.rate == 1.0 {
            timeline - local
        } else if self.rate == 0.0 {
            timeline
        } else {
            finite_time(timeline - local / self.rate)
        }
    }

    /// True if the current time is a hold time (paused, or not started).
    pub fn is_held(&self) -> bool {
        self.hold_time.is_some()
    }

    /// The start time, if resolved.
    pub fn start_time(&self) -> Option<f64> {
        self.start_time
    }

    /// The playback rate.
    pub fn playback_rate(&self) -> f64 {
        self.rate
    }

    /// The effective playback rate: the pending one, else the current one.
    /// <https://drafts.csswg.org/web-animations-1/#effective-playback-rate>
    pub(super) fn effective_rate(&self) -> f64 {
        self.pending_rate.unwrap_or(self.rate)
    }

    pub(super) fn apply_pending_rate(&mut self) {
        if let Some(rate) = self.pending_rate.take() {
            self.rate = rate;
        }
    }

    /// True if a play or pause is pending (`pending`).
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The play state at the timeline time `timeline`.
    pub fn play_state(&self, timeline: f64) -> AnimationPlayState {
        let current = self.current_time(timeline);
        if current.is_none() && self.start_time.is_none() && self.pending.is_none() {
            return AnimationPlayState::Idle;
        }
        if self.pending == Some(Pending::Pause)
            || (self.start_time.is_none() && self.pending != Some(Pending::Play))
        {
            return AnimationPlayState::Paused;
        }
        let rate = self.effective_rate();
        if current.is_some_and(|c| {
            (rate > 0.0 && c >= self.timing.end_time()) || (rate < 0.0 && c <= 0.0)
        }) {
            return AnimationPlayState::Finished;
        }
        AnimationPlayState::Running
    }

    /// The timing of the effect at the timeline time `timeline`.
    pub fn computed_timing(&self, timeline: f64) -> ComputedTiming {
        self.timing_on_scroll(self.current_time(timeline))
    }

    /// Plays ("play an animation"): with `rewind`, an animation that is idle
    /// or at the end of its direction starts again; a paused one resumes
    /// from its current time.
    /// <https://drafts.csswg.org/web-animations-1/#playing-an-animation-section>
    pub(super) fn play(&mut self, timeline: f64, rewind: bool) -> Result<(), AnimationError> {
        if self.follows_scroll() {
            self.play_aligned();
            return Ok(());
        }
        let current = self.current_time(timeline);
        let end = self.timing.end_time();
        let rate = self.effective_rate();
        let seek = if rate > 0.0 {
            (rewind && current.is_none_or(|c| c < 0.0 || c >= end)).then_some(0.0)
        } else if rate < 0.0 {
            if rewind && current.is_none_or(|c| c <= 0.0 || c > end) {
                if !end.is_finite() {
                    return Err(AnimationError::ReversedInfinite);
                }
                Some(end)
            } else {
                None
            }
        } else {
            current.is_none().then_some(0.0)
        };
        self.cancelled = false;
        if let Some(seek) = seek {
            self.hold_time = Some(seek);
            self.start_time = None;
            self.previous = Some(seek);
            // Another end follows, also at once (no duration).
            self.notified = false;
        } else if self.hold_time.is_some() {
            self.start_time = None;
        } else if self.pending_rate.is_none() {
            // Running already.
            self.pending = None;
            return Ok(());
        }
        self.pending = Some(Pending::Play);
        Ok(())
    }

    /// Pauses at the current time (an idle animation at its start).
    /// <https://drafts.csswg.org/web-animations-1/#pausing-an-animation-section>
    pub(super) fn pause(&mut self, timeline: f64) -> Result<(), AnimationError> {
        if self.pending == Some(Pending::Pause)
            || (self.start_time.is_none() && self.hold_time.is_some() && self.pending.is_none())
        {
            return Ok(());
        }
        let time = match self.current_time(timeline) {
            Some(time) => time,
            None if self.rate >= 0.0 => 0.0,
            None => {
                let end = self.timing.end_time();
                if !end.is_finite() {
                    return Err(AnimationError::ReversedInfinite);
                }
                end
            }
        };
        self.cancelled = false;
        // The hold time loses the float noise of `timeline - start_time`
        // (about 1e-12 ms): scripts read a held time unchanged.
        self.hold_time = Some(round_noise(time));
        // On a scroll timeline the start time stays until the next sample (Chrome 159).
        if !self.follows_scroll() {
            self.start_time = None;
        }
        self.pending = Some(Pending::Pause);
        self.commanded(true);
        Ok(())
    }

    /// Sets the current time ("set the current time"): a paused animation
    /// holds it, a running one moves its start time. A pending pause
    /// completes. An unresolved time is an error once the animation has a
    /// current time.
    /// <https://drafts.csswg.org/web-animations-1/#setting-the-current-time-of-an-animation>
    pub(super) fn set_current_time(
        &mut self,
        time: Option<f64>,
        timeline: f64,
    ) -> Result<(), AnimationError> {
        let Some(time) = time else {
            return match self.current_time(timeline) {
                Some(_) => Err(AnimationError::Unresolved),
                None => Ok(()),
            };
        };
        self.seek(finite_time(time), timeline);
        if self.pending == Some(Pending::Pause) {
            self.hold_time = Some(finite_time(time));
            self.apply_pending_rate();
            self.start_time = None;
            self.pending = None;
        }
        Ok(())
    }

    /// "Silently set the current time".
    fn seek(&mut self, time: f64, timeline: f64) {
        self.commanded(false);
        let now = self.timeline_time(timeline);
        match now {
            Some(now)
                if self.hold_time.is_none() && self.start_time.is_some() && self.rate != 0.0 =>
            {
                self.start_time = Some(self.start_for(time, now));
            }
            _ => {
                self.hold_time = Some(time);
                if now.is_none() {
                    self.start_time = None;
                }
            }
        }
        self.previous = Some(time);
    }

    /// Cancels ("cancel an animation"): no current time, no pending task.
    /// Returns the `animationcancel` event's elapsed time (ms) when the
    /// animation was in its before or active phase at the last update
    /// (CSS Animations 2 §5.1: idle from a phase other than idle or after).
    pub(super) fn cancel(&mut self, timeline: f64) -> Option<f64> {
        let elapsed = matches!(self.last_phase, Some(Phase::Before | Phase::Active))
            .then(|| cancel_elapsed(&self.timing, self.current_time(timeline)));
        self.apply_pending_rate();
        self.hold_time = None;
        self.start_time = None;
        self.previous = None;
        self.pending = None;
        self.last_phase = Some(Phase::Idle);
        self.last_iteration = None;
        self.last_time = None;
        elapsed
    }

    /// Finishes ("finish an animation"): the current time jumps to the end
    /// of its direction, and the animation runs (a pending play or pause is
    /// done). An error, with no change, when the end is infinite or the
    /// rate is 0.
    /// <https://drafts.csswg.org/web-animations-1/#finishing-an-animation-section>
    pub(super) fn finish(&mut self, timeline: f64) -> Result<(), AnimationError> {
        let rate = self.effective_rate();
        let end = self.timing.end_time();
        if rate == 0.0 {
            return Err(AnimationError::ZeroRate);
        }
        if rate > 0.0 && !end.is_finite() {
            return Err(AnimationError::InfiniteEnd);
        }
        self.apply_pending_rate();
        let limit = if rate > 0.0 { end } else { 0.0 };
        self.cancelled = false;
        self.previous = Some(limit);
        self.commanded(false);
        if let Some(now) = self.timeline_time(timeline) {
            self.hold_time = None;
            self.start_time = Some(self.start_for(limit, now));
            self.pending = None;
        } else {
            self.hold_time = Some(limit);
            self.start_time = None;
        }
        Ok(())
    }

    /// Sets the start time ("set the start time of an animation"): a
    /// resolved start time runs the animation from it, an unresolved one
    /// holds the current time. A pending play or pause is done.
    /// <https://drafts.csswg.org/web-animations-1/#setting-the-start-time-of-an-animation>
    pub(super) fn set_start_time(&mut self, start: Option<f64>, timeline: f64) {
        self.commanded(false);
        if self.timeline_time(timeline).is_none() && start.is_some() {
            self.hold_time = None;
        }
        let current = self.current_time(timeline);
        self.apply_pending_rate();
        self.start_time = start.map(finite_time);
        self.hold_time = if start.is_some() && self.rate != 0.0 {
            None
        } else {
            current
        };
        self.pending = None;
        self.previous = self.hold_time.or_else(|| self.unconstrained_time(timeline));
        if start.is_some() {
            self.cancelled = false;
        }
    }

    /// Sets the playback rate at once; the current time stays.
    /// <https://drafts.csswg.org/web-animations-1/#setting-the-playback-rate-of-an-animation>
    pub(super) fn set_playback_rate(&mut self, rate: f64, timeline: f64) {
        let current = self.current_time(timeline);
        self.pending_rate = None;
        self.rate = rate;
        if self.keeps_aligned() {
            return;
        }
        if let Some(current) = current {
            self.seek(current, timeline);
        }
    }

    /// Changes the playback rate without a jump: a running animation gets it
    /// when it is ready ("seamlessly update the playback rate").
    /// <https://drafts.csswg.org/web-animations-1/#seamlessly-updating-the-playback-rate-of-an-animation>
    pub(super) fn update_playback_rate(&mut self, rate: f64, timeline: f64) {
        let state = self.play_state(timeline);
        self.pending_rate = Some(rate);
        if self.pending.is_some() {
            return;
        }
        match state {
            AnimationPlayState::Idle | AnimationPlayState::Paused => self.apply_pending_rate(),
            AnimationPlayState::Finished => {
                let time = self.unconstrained_time(timeline);
                self.apply_pending_rate();
                if self.keeps_aligned() {
                    return;
                }
                if let (Some(time), Some(now)) = (time, self.timeline_time(timeline)) {
                    self.start_time = Some(self.start_for(time, now));
                    self.previous = Some(time);
                }
            }
            // Cannot fail: without a rewind there is no seek to an
            // infinite end.
            AnimationPlayState::Running => {
                let _ = self.play(timeline, false);
            }
        }
    }

    /// Plays in the other direction ("reverse an animation").
    /// <https://drafts.csswg.org/web-animations-1/#reversing-an-animation-section>
    pub(super) fn reverse(&mut self, timeline: f64) -> Result<(), AnimationError> {
        if self.timeline_time(timeline).is_none() {
            return Err(AnimationError::NoTimeline);
        }
        let pending = self.pending_rate;
        self.pending_rate = Some(-self.effective_rate());
        let result = self.play(timeline, true);
        if result.is_err() {
            self.pending_rate = pending;
        }
        result
    }

    /// Connects the animation to the document timeline, or disconnects it
    /// ("set the timeline of an animation"); `shift` moves the start time
    /// (two timelines with different origins). An animation that leaves a
    /// scroll timeline keeps its progress at the time `timeline` of the
    /// document's.
    pub(super) fn set_timeline(&mut self, detached: bool, shift: f64, timeline: f64) {
        self.timeline_set = true;
        if self.leave_scroll(detached, timeline) {
            return;
        }
        self.detached = detached;
        if let Some(start) = &mut self.start_time {
            *start = finite_time(*start + shift);
            self.hold_time = None;
        }
    }

    /// Resolves a pending play or pause at the ready time `timeline`.
    pub(super) fn resolve_pending(&mut self, timeline: f64) {
        if self.follows_scroll() {
            self.resolve_on_scroll();
            return;
        }
        if self.detached {
            return;
        }
        match self.pending.take() {
            Some(Pending::Play) => {
                if let Some(hold) = self.hold_time {
                    self.apply_pending_rate();
                    self.start_time = Some(self.start_for(hold, timeline));
                    if self.rate != 0.0 {
                        self.hold_time = None;
                    }
                } else if self.pending_rate.is_some() {
                    let current = self.unconstrained_time(timeline).unwrap_or(0.0);
                    self.apply_pending_rate();
                    self.start_time = Some(self.start_for(current, timeline));
                    if self.rate == 0.0 {
                        self.hold_time = Some(current);
                    }
                }
            }
            Some(Pending::Pause) => self.apply_pending_rate(),
            None => {}
        }
    }

    /// The next timeline time at which the output or the events of the
    /// animation can change (ADR 0044 section 8), at the timeline time
    /// `timeline`: with `frames`, the next frame while a continuous easing
    /// runs and the next step boundary for `steps()`; without (headless:
    /// nothing paints between steps), only the event times (the end of the
    /// delay, of each iteration, of the active phase and of the animation).
    /// `None` when idle, paused or finished, unless a script changed the
    /// phase of a CSS animation or transition since the last update.
    pub(super) fn next_time(&self, timeline: f64, frames: bool) -> Option<f64> {
        if self.waits_for_sample() {
            return Some(timeline);
        }
        if self.detached {
            return None;
        }
        // A script moved a CSS animation or transition to another phase
        // since the last update (`finish()`, a seek): the events of the
        // change wait for the next update.
        if !self.scripted
            && self
                .last_phase
                .is_some_and(|phase| phase != self.computed_timing(timeline).phase)
        {
            return Some(timeline);
        }
        if self.follows_scroll() {
            // No clock moves it: the engine samples its timeline.
            return None;
        }
        if self.pending.is_some()
            || (self.transition.is_some() && self.last_phase.is_none() && self.start_time.is_some())
        {
            // The ready time, or the first update of a transition that
            // started at once (its events): the next update.
            return Some(timeline);
        }
        let start = self.start_time?;
        if self.hold_time.is_some() || self.rate == 0.0 {
            return None;
        }
        let current = self.unconstrained_time(timeline)?;
        let (boundary, active) = if self.rate > 0.0 {
            self.boundary_after(current)?
        } else {
            self.boundary_before(current)?
        };
        let event = self.timeline_time_of(start, boundary);
        let frames = frames && active && self.has_output();
        if event <= timeline {
            // Float precision: the time is too large for the boundary to be
            // after it (a script set a huge `currentTime`). Nothing
            // distinguishes the next time from now; a painted frame still
            // shows the animation, a headless run has nothing to wait for.
            return frames.then_some(timeline + FRAME_MS);
        }
        if !frames {
            return event.is_finite().then_some(event);
        }
        let frame = match self.step_period {
            Some(period) if self.rate > 0.0 && period / self.rate >= FRAME_MS => {
                let delay = self.timing.delay;
                let k = ((current - delay) / period + 1e-9).floor() + 1.0;
                let step = (delay + k * period).min(boundary);
                self.timeline_time_of(start, step)
            }
            _ => timeline + FRAME_MS,
        };
        Some(frame.min(event))
    }

    /// The first time after `current` at which the phase, the iteration or
    /// the play state of an animation that plays forwards changes, and
    /// whether it is in the active interval now.
    fn boundary_after(&self, current: f64) -> Option<(f64, bool)> {
        let timing = &self.timing;
        let end = timing.end_time();
        let active_end = timing.delay + timing.active_duration();
        let (boundary, active) = if current < timing.delay {
            (timing.delay, false)
        } else if current >= active_end || timing.duration <= 0.0 {
            (end, false)
        } else {
            let iteration = ((current - timing.delay) / timing.duration).floor();
            let next = timing.delay + (iteration + 1.0) * timing.duration;
            (next.min(active_end), true)
        };
        let boundary = if current < end {
            boundary.min(end)
        } else {
            boundary
        };
        (boundary > current || active).then_some((boundary, active))
    }

    /// [`AnimationRecord::boundary_after`] of an animation that plays
    /// backwards: the first time before `current`.
    fn boundary_before(&self, current: f64) -> Option<(f64, bool)> {
        let timing = &self.timing;
        if current <= 0.0 {
            return None;
        }
        let active_end = timing.delay + timing.active_duration();
        let (boundary, active) = if current > active_end {
            (active_end, false)
        } else if current <= timing.delay || timing.duration <= 0.0 {
            (0.0, false)
        } else {
            let iteration = ((current - timing.delay) / timing.duration).ceil() - 1.0;
            let next = if timing.duration.is_finite() {
                timing.delay + iteration * timing.duration
            } else {
                timing.delay
            };
            (next.max(timing.delay), true)
        };
        Some((boundary.max(0.0), active))
    }
}
