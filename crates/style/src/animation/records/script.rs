//! The animations and effects of scripts in the records of a document (Web
//! Animations 1, ADR 0076).
//!
//! An animation that a script made (`Element.animate()`, `new
//! Animation()`) is an [`AnimationRecord`] without an owning element: its
//! effect ([`ScriptEffect`]) names the target. A script can also give a new
//! effect to a CSS animation or transition, or none; the record keeps its
//! owning element then, for its identity and its events.
//!
//! [`DocumentAnimations::script_ids_of`] is the part of the effect stack
//! that scripts made, in composite order: CSS transitions and CSS animations
//! with an effect of a script, then the animations of scripts in the order
//! of their creation (Web Animations 1 §5.4.2,
//! <https://drafts.csswg.org/web-animations-1/#animation-class>).
//!
//! **Rest.** An animation of a script that is idle, or finished without a
//! fill, or removed changes no output and needs no time: its record moves
//! to the table of the resting ones, so that an update does not visit it,
//! and the bindings let go of its object
//! ([`DocumentAnimations::take_rested`]). A command of a script wakes it.
//! The bindings give up a resting record when the object was collected
//! ([`DocumentAnimations::forget`]).
//!
//! **Removal** (Web Animations 1 §5.5,
//! <https://drafts.csswg.org/web-animations-1/#replacing-animations>): when
//! an animation of a script finishes, the finished animations of its target
//! that fill, below others that animate the same properties, are removed,
//! unless a script asked them to persist.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use swb_dom::NodeId;

use super::{
    AnimationError, AnimationId, AnimationOwner, AnimationPlayState, AnimationRecord,
    DocumentAnimations, TransitionValue, cancel_event,
};
use crate::ComputedStyle;
use crate::animation::easing::Easing;
use crate::animation::events::{
    AnimationEventKind, PendingAnimationEvent, PlaybackTimes, event_time,
};
use crate::animation::keyframes::{AnimatedProperty, KeyframeSet};
use crate::animation::properties::Composition;
use crate::animation::script_keyframes::ScriptKeyframe;
use crate::animation::timing::{ComputedTiming, FillMode, Phase, PlaybackDirection, Timing};
use crate::animation::visibility::{Reach, base_is_rotation, is_composited, reach_of};

/// An effect that a script made: the parts of a `KeyframeEffect` that the
/// cascade and the timing need.
#[derive(Clone, Debug)]
pub struct ScriptEffect {
    /// The target; `None` for no target, or one of another document.
    pub target: Option<AnimationOwner>,
    /// The keyframes.
    pub keyframes: Arc<KeyframeSet>,
    /// The composite operation of the keyframes that have none.
    pub composite: Composition,
    /// The timing.
    pub timing: Timing,
    /// True if `duration` is `auto`, which is 0 in `timing`.
    pub auto_duration: bool,
}

/// Where the keyframes of a record come from.
#[derive(Clone, Debug, Default)]
pub(crate) enum EffectSource {
    /// A CSS animation or transition: from the styles.
    #[default]
    Css,
    /// A script.
    Script {
        target: Option<AnimationOwner>,
        keyframes: Arc<KeyframeSet>,
        composite: Composition,
    },
    /// The animation has no effect.
    None,
}

/// The replace state of an animation
/// (<https://drafts.csswg.org/web-animations-1/#replace-state>).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReplaceState {
    /// In use.
    #[default]
    Active,
    /// Removed: other animations replaced it.
    Removed,
    /// A script asked to keep it.
    Persisted,
}

impl ReplaceState {
    /// The IDL string.
    pub fn as_str(self) -> &'static str {
        match self {
            ReplaceState::Active => "active",
            ReplaceState::Removed => "removed",
            ReplaceState::Persisted => "persisted",
        }
    }
}

/// The timing properties that `updateTiming()` sets; `None` stays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimingUpdate {
    /// `delay`.
    pub delay: Option<f64>,
    /// `endDelay`.
    pub end_delay: Option<f64>,
    /// `duration`.
    pub duration: Option<f64>,
    /// True if `duration` is `auto`, which is 0 there.
    pub auto_duration: bool,
    /// `iterations`.
    pub iterations: Option<f64>,
    /// `iterationStart`.
    pub iteration_start: Option<f64>,
    /// `direction`.
    pub direction: Option<PlaybackDirection>,
    /// `fill`.
    pub fill: Option<FillMode>,
    /// `easing`.
    pub easing: Option<Easing>,
}

impl TimingUpdate {
    /// Sets the properties of `timing`.
    pub fn apply(&self, timing: &mut Timing) {
        fn set<T: Clone>(to: &mut T, from: Option<&T>) {
            if let Some(value) = from {
                *to = value.clone();
            }
        }
        set(&mut timing.delay, self.delay.as_ref());
        set(&mut timing.end_delay, self.end_delay.as_ref());
        set(&mut timing.duration, self.duration.as_ref());
        set(&mut timing.iterations, self.iterations.as_ref());
        set(&mut timing.iteration_start, self.iteration_start.as_ref());
        set(&mut timing.direction, self.direction.as_ref());
        set(&mut timing.fill, self.fill.as_ref());
        set(&mut timing.easing, self.easing.as_ref());
    }

    /// Adds the properties of a later update.
    fn merge(&mut self, later: TimingUpdate) {
        fn set<T>(to: &mut Option<T>, from: Option<T>) {
            if from.is_some() {
                *to = from;
            }
        }
        set(&mut self.delay, later.delay);
        set(&mut self.end_delay, later.end_delay);
        if later.duration.is_some() {
            self.duration = later.duration;
            self.auto_duration = later.auto_duration;
        }
        set(&mut self.iterations, later.iterations);
        set(&mut self.iteration_start, later.iteration_start);
        set(&mut self.direction, later.direction);
        set(&mut self.fill, later.fill);
        set(&mut self.easing, later.easing);
    }
}

/// The effects that a `commitStyles()` sees at one element: those up to the
/// animation itself ([`DocumentAnimations::begin_commit`]).
#[derive(Debug)]
pub(crate) struct CommitScope {
    owner: AnimationOwner,
    id: AnimationId,
    /// The animations above it in the effect stack.
    hidden: HashSet<AnimationId>,
}

/// The place of an animation class in composite order.
const CLASS_TRANSITION: u8 = 0;
const CLASS_CSS_ANIMATION: u8 = 1;
const CLASS_SCRIPT: u8 = 2;

/// The animations of one target with an effect of a script, in composite
/// order: (class, id).
pub(super) type ScriptStack = BTreeSet<(u8, AnimationId)>;

impl AnimationRecord {
    /// True for an animation that a script made (`Animation`, not
    /// `CSSAnimation` or `CSSTransition`).
    pub fn is_scripted(&self) -> bool {
        self.scripted
    }

    /// True if the effect comes from the styles.
    pub fn has_css_effect(&self) -> bool {
        matches!(self.source, EffectSource::Css)
    }

    /// True if the animation has no effect (`effect` is null).
    pub fn has_no_effect(&self) -> bool {
        matches!(self.source, EffectSource::None)
    }

    /// The element whose style the effect changes.
    pub fn target(&self) -> Option<AnimationOwner> {
        match &self.source {
            EffectSource::Css => Some(self.owner),
            EffectSource::Script { target, .. } => *target,
            EffectSource::None => None,
        }
    }

    /// The keyframes and the composite operation of an effect of a script.
    pub(crate) fn script_keyframes(&self) -> Option<(&Arc<KeyframeSet>, Composition)> {
        match &self.source {
            EffectSource::Script {
                keyframes,
                composite,
                ..
            } => Some((keyframes, *composite)),
            _ => None,
        }
    }

    /// [`AnimationRecord::computed_timing`] for a `commitStyles()`: the end
    /// (and the start) of the active interval belongs to it, so that an
    /// animation that finished without a fill commits its last values.
    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-commitstyles>
    fn commit_timing(&self, timeline: f64) -> ComputedTiming {
        let local = self.current_time(timeline);
        let timing = &self.timing;
        let ends = [timing.delay, timing.delay + timing.active_duration()];
        if local.is_some_and(|t| ends.contains(&t)) {
            let mut timing = timing.clone();
            timing.fill = FillMode::Both;
            return timing.compute_in(local, self.rate < 0.0);
        }
        self.computed_timing(timeline)
    }

    /// True once the finish notification ran for the present end.
    pub fn finish_notified(&self) -> bool {
        self.notified
    }

    /// The replace state.
    pub fn replace_state(&self) -> ReplaceState {
        self.replace_state
    }

    /// True if the effect can change pixels: it has a target with a style.
    pub(super) fn has_output(&self) -> bool {
        match &self.source {
            EffectSource::Css => true,
            EffectSource::Script {
                target, keyframes, ..
            } => target.is_some() && self.styled && !keyframes.is_empty(),
            EffectSource::None => false,
        }
    }

    /// True if the animation is relevant (`getAnimations()` lists it):
    /// its effect is in the before or the active phase, or in effect (a
    /// fill). Measured in Chromium 148 (`fill-modes`): a paused animation
    /// past its end without a `forwards` fill is not listed.
    /// <https://drafts.csswg.org/web-animations-1/#relevant-animations>
    pub fn is_relevant(&self, timeline: f64) -> bool {
        if self.play_state(timeline) == AnimationPlayState::Idle
            || self.has_no_effect()
            || self.replace_state == ReplaceState::Removed
        {
            return false;
        }
        // The offset can go back into the range at any time, and an inactive timeline can get a
        // time (Chrome 159 lists both).
        if self.follows_scroll() {
            return true;
        }
        let timing = self.computed_timing(timeline);
        matches!(timing.phase, Phase::Before | Phase::Active) || timing.active_time.is_some()
    }

    /// True if a record of a script needs no time and changes no output: it
    /// can rest.
    fn can_rest(&self, timeline: f64) -> bool {
        self.scripted
            && self.pending.is_none()
            && self.play_state(timeline) != AnimationPlayState::Running
            && !self.is_relevant(timeline)
    }

    fn class(&self) -> u8 {
        if self.scripted {
            CLASS_SCRIPT
        } else if self.transition.is_some() {
            CLASS_TRANSITION
        } else {
            CLASS_CSS_ANIMATION
        }
    }

    /// The length of one step in ms of an effect of a script (`None`:
    /// continuous): of the steps of its own easing, else of its keyframes.
    fn script_step_period(&self, set: &KeyframeSet) -> Option<f64> {
        let duration = self.timing.duration;
        match self.timing.easing.computed() {
            Easing::Linear => Self::step_period_of(set, &Easing::Linear, duration),
            Easing::Steps { count, .. } if count > 0 => Some(duration / f64::from(count)),
            _ => None,
        }
    }
}

/// The number of records from which on the bindings search for animations
/// that nothing can observe.
const FIRST_SEARCH: usize = 1000;

/// The most new records between two searches.
const SEARCH_STEP: usize = 10_000;

impl DocumentAnimations {
    /// Makes an animation for a script, idle, with `effect`; `timeline` is
    /// false for one without a timeline. `None` when the page has no room
    /// for more records.
    pub fn create_script(
        &mut self,
        effect: Option<ScriptEffect>,
        timeline: bool,
    ) -> Option<AnimationId> {
        let id = self.reserve_id()?;
        let owner = AnimationOwner {
            node: NodeId::DOCUMENT,
            pseudo: None,
        };
        let mut record = AnimationRecord::new(id, owner, Arc::from(""), 0, 0);
        record.scripted = true;
        record.tracked = true;
        record.detached = !timeline;
        set_source(&mut record, effect);
        // Nothing plays it yet: it rests until a command.
        self.resting.insert(id, record);
        Some(id)
    }

    /// The record `id`, taken out of its rest.
    pub(super) fn awake(&mut self, id: AnimationId) -> Option<&mut AnimationRecord> {
        if let Some(record) = self.resting.remove(&id) {
            self.records.insert(id, record);
        }
        self.records.get_mut(&id)
    }

    /// Runs the procedure `f` of a script on the record `id`, then brings
    /// everything that depends on the record up to date. `None` when the
    /// record is gone.
    pub(super) fn change<R>(
        &mut self,
        id: AnimationId,
        f: impl FnOnce(&mut AnimationRecord, f64) -> R,
    ) -> Option<R> {
        let time = self.time;
        let record = self.awake(id)?;
        let before = record.target();
        let result = f(record, time);
        if record.play_state(time) != AnimationPlayState::Finished {
            record.notified = false;
        }
        let after = record.target();
        for target in [before, after].into_iter().flatten() {
            self.marked.insert(target.node);
        }
        self.settle_record(id);
        self.invalidate();
        Some(result)
    }

    /// Brings the place of the record `id` in the effect stack up to date,
    /// and lets it rest if nothing needs it.
    fn settle_record(&mut self, id: AnimationId) {
        let time = self.time;
        let Some(record) = self.records.get_mut(&id) else {
            return;
        };
        let rests = record.can_rest(time);
        let place = match (&record.source, record.replace_state) {
            (
                EffectSource::Script { target, .. },
                ReplaceState::Active | ReplaceState::Persisted,
            ) if !rests => target.map(|owner| (owner, record.class())),
            _ => None,
        };
        let old = std::mem::replace(&mut record.stacked, place);
        if old != place {
            if let Some((owner, class)) = old {
                self.unstack(owner, (class, id));
            }
            if let Some((owner, class)) = place {
                self.stacks.entry(owner).or_default().insert((class, id));
            }
        }
        if rests && let Some(record) = self.records.remove(&id) {
            self.resting.insert(id, record);
            self.rested.push(id);
            self.wake = true;
        }
    }

    fn unstack(&mut self, owner: AnimationOwner, entry: (u8, AnimationId)) {
        if let Some(stack) = self.stacks.get_mut(&owner) {
            stack.remove(&entry);
            if stack.is_empty() {
                self.stacks.remove(&owner);
            }
        }
    }

    /// Takes the record `id` out of the effect stack (it goes).
    pub(super) fn leave_stack(&mut self, record: &AnimationRecord) {
        if let Some((owner, class)) = record.stacked {
            self.unstack(owner, (class, record.id));
        }
    }

    /// The animations of `owner` whose effects scripts made, in composite
    /// order: above the CSS animations with effects of the styles.
    pub fn script_ids_of(&self, owner: AnimationOwner) -> impl Iterator<Item = AnimationId> + '_ {
        self.stacks
            .get(&owner)
            .into_iter()
            .flatten()
            .map(|&(_, id)| id)
    }

    /// True if a script's effect applies to `owner`.
    pub(crate) fn has_script_effects(&self, owner: AnimationOwner) -> bool {
        (!self.stacks.is_empty() && self.stacks.contains_key(&owner))
            || self.commit.as_ref().is_some_and(|c| c.owner == owner)
    }

    /// The timing of the animation `id` of `owner` for the cascade at the
    /// current timeline time; `None` for one that a `commitStyles()` does
    /// not see.
    pub(crate) fn cascade_timing(&self, id: AnimationId) -> Option<ComputedTiming> {
        let record = self.record(id)?;
        match &self.commit {
            Some(commit) if commit.hidden.contains(&id) => None,
            Some(commit) if commit.id == id => Some(record.commit_timing(self.time)),
            _ => Some(record.computed_timing(self.time)),
        }
    }

    /// The effects of scripts on `owner` for the cascade, in composite
    /// order: also the animation that commits its styles, if it rests or was
    /// removed.
    pub(crate) fn cascade_script_ids(&self, owner: AnimationOwner) -> Vec<AnimationId> {
        let mut ids: Vec<AnimationId> = self.script_ids_of(owner).collect();
        if let Some(commit) = &self.commit
            && commit.owner == owner
            && !ids.contains(&commit.id)
            && self.record(commit.id).is_some_and(|r| !r.has_css_effect())
        {
            ids.push(commit.id);
        }
        ids
    }

    /// Starts (`Some`) or ends (`None`) the style computation of a
    /// `commitStyles()` of the animation `id`: until its end the cascade of
    /// the target sees no animation above `id` in the effect stack, and `id`
    /// itself also when it was removed. Returns the target, if the effect has
    /// one.
    pub fn begin_commit(&mut self, id: AnimationId) -> Option<AnimationOwner> {
        let record = self.record(id)?;
        let owner = record.target()?;
        let scripted = record.scripted;
        let stack = self
            .transition_ids_of(owner)
            .iter()
            .chain(self.ids_of(owner))
            .copied()
            .chain(self.script_ids_of(owner));
        let hidden = if scripted {
            stack
                .filter(|&other| other > id && self.record(other).is_some_and(|r| r.scripted))
                .collect()
        } else {
            stack.skip_while(|&other| other != id).skip(1).collect()
        };
        self.commit = Some(CommitScope { owner, id, hidden });
        Some(owner)
    }

    /// Ends the scope of [`DocumentAnimations::begin_commit`].
    pub fn end_commit(&mut self) {
        self.commit = None;
    }

    /// True if resting animations wait for [`DocumentAnimations::take_rested`].
    pub fn has_rested(&self) -> bool {
        !self.rested.is_empty()
    }

    /// The properties that the effect of the animation `id` changes, by CSS
    /// name, for `commitStyles()` of an effect of a script or a transition.
    pub fn effect_properties(&self, id: AnimationId) -> Vec<String> {
        let Some(record) = self.record(id) else {
            return Vec::new();
        };
        match record.script_keyframes() {
            Some((set, _)) => set.property_names(),
            None if record.is_transition() => vec![record.name.to_string()],
            None => Vec::new(),
        }
    }

    /// The start and end values of the CSS transition `id` as keyframes, for
    /// `getKeyframes()` and for a script that changes its effect.
    pub fn transition_keyframes(&self, id: AnimationId) -> Option<Vec<ScriptKeyframe>> {
        let state = self.record(id)?.transition.as_deref()?;
        let name = state.target.name();
        let frame = |offset: f64, value: &TransitionValue| ScriptKeyframe {
            offset,
            easing: Easing::Linear,
            composite: None,
            values: vec![(name.to_owned(), value.text(&state.target))],
        };
        Some(vec![frame(0.0, &state.start), frame(1.0, &state.end)])
    }

    /// The targets of the effects of scripts, in no order.
    pub fn script_targets(&self) -> impl Iterator<Item = AnimationOwner> + '_ {
        self.stacks.keys().copied()
    }

    /// Notes which targets of scripts' effects have a style: the
    /// animations of the others need no frames.
    pub(crate) fn note_styled(&mut self, styled: impl Fn(AnimationOwner) -> bool) {
        let mut changed = false;
        for (owner, stack) in &self.stacks {
            let styled = styled(*owner);
            for (_, id) in stack {
                if let Some(record) = self.records.get_mut(id)
                    && record.styled != styled
                {
                    record.styled = styled;
                    changed = true;
                }
            }
        }
        if changed {
            self.invalidate();
        }
    }

    /// Notes the base style of the target of the script's effect `id`: what
    /// its animation can change, for the frames ([`Reach`]) and the paint.
    pub(crate) fn note_script_style(&mut self, id: AnimationId, base: &ComputedStyle) {
        let Some(record) = self.records.get_mut(&id) else {
            return;
        };
        let Some((set, composite)) = record.script_keyframes() else {
            return;
        };
        let set = Arc::clone(set);
        let rotation = base_is_rotation(base);
        let key = (
            Arc::as_ptr(&set) as usize,
            record.timing.easing.clone(),
            record.timing.duration,
            rotation,
        );
        if key == record.step_key {
            return;
        }
        record.step_key = key;
        record.step_period = record.script_step_period(&set);
        record.reach = match reach_of(&set, base) {
            // A rotation on top of the underlying transform, which can be
            // that of another effect.
            Reach::Rotation if set.properties.iter().any(|p| p.uses_underlying(composite)) => {
                Reach::Clip
            }
            reach => reach,
        };
        record.composited = is_composited(&set);
        self.invalidate();
    }

    /// Gives the animation `id` the effect `effect` of a script, or none
    /// (`Animation.effect`, and every change of an effect that a script
    /// made).
    /// <https://drafts.csswg.org/web-animations-1/#setting-the-associated-effect>
    pub fn set_effect(&mut self, id: AnimationId, effect: Option<ScriptEffect>) {
        self.change(id, |record, time| {
            // The current time at the old end stays the current time.
            record.previous = record.current_time(time);
            set_source(record, effect);
        });
        self.check_replaced(id);
    }

    /// `updateTiming()` of the effect of a CSS animation or transition: the
    /// `animation-*` properties no longer change these parts of its timing
    /// (CSS Animations 2 §2,
    /// <https://drafts.csswg.org/css-animations-2/#animations>).
    pub fn update_css_timing(&mut self, id: AnimationId, update: TimingUpdate) {
        self.change(id, |record, time| {
            record.previous = record.current_time(time);
            let auto = update.duration.map(|_| update.auto_duration);
            record.change_timing(auto, |timing| update.apply(timing));
            record
                .timing_overrides
                .get_or_insert_default()
                .merge(update);
        });
    }

    /// `play()` by a script.
    pub fn play(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, |record, time| record.play(time, true))
    }

    /// `pause()` by a script.
    pub fn pause(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, AnimationRecord::pause)
    }

    /// `reverse()` by a script.
    pub fn reverse(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, AnimationRecord::reverse)
    }

    /// `finish()` by a script. The caller throws the error: the end of the
    /// effect is infinite, or the playback rate is 0.
    pub fn finish(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, AnimationRecord::finish)?;
        self.notify_finished(id);
        Ok(())
    }

    /// `finish()` by a script when nothing listens for the `finish` event
    /// of the animation: no event is queued for this finish, also if a
    /// listener comes before the next update (Chromium decides at the call;
    /// the cases `events: the listeners of the moment of finish()` of the
    /// probe `web-animations.json`).
    pub fn finish_unheard(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, AnimationRecord::finish)?;
        let tracked = self.records.get(&id).map(|r| r.tracked);
        self.set_tracked(id, false);
        self.notify_finished(id);
        self.set_tracked(id, tracked.unwrap_or(false));
        Ok(())
    }

    /// Sets the flag `tracked` of the record `id` (see [`DocumentAnimations::track`]).
    fn set_tracked(&mut self, id: AnimationId, tracked: bool) {
        if let Some(record) = self
            .records
            .get_mut(&id)
            .or_else(|| self.resting.get_mut(&id))
        {
            record.tracked = tracked;
        }
    }

    /// Runs a procedure that takes the play state out of the hands of
    /// `animation-play-state` (CSS Animations 2 §2).
    fn command(
        &mut self,
        id: AnimationId,
        f: impl FnOnce(&mut AnimationRecord, f64) -> Result<(), AnimationError>,
    ) -> Result<(), AnimationError> {
        self.change(id, |record, time| {
            let result = f(record, time);
            record.script_override |= result.is_ok();
            result
        })
        .unwrap_or(Ok(()))
    }

    /// Sets `startTime` (ms, `None` for null) by a script.
    pub fn set_start_time(&mut self, id: AnimationId, start: Option<f64>) {
        self.change(id, |record, time| {
            record.script_override = true;
            record.set_start_time(start, time);
        });
    }

    /// Sets `currentTime` (ms, `None` for null) by a script.
    pub fn set_current_time(
        &mut self,
        id: AnimationId,
        current: Option<f64>,
    ) -> Result<(), AnimationError> {
        self.change(id, |record, time| record.set_current_time(current, time))
            .unwrap_or(Ok(()))
    }

    /// Sets `playbackRate` by a script.
    pub fn set_playback_rate(&mut self, id: AnimationId, rate: f64) {
        self.change(id, |record, time| record.set_playback_rate(rate, time));
    }

    /// `updatePlaybackRate()` by a script.
    pub fn update_playback_rate(&mut self, id: AnimationId, rate: f64) {
        self.change(id, |record, time| record.update_playback_rate(rate, time));
    }

    /// Sets the timeline: `active` is false for null; `shift` is what a
    /// start time gains on the document timeline when its timeline changes.
    pub fn set_timeline(&mut self, id: AnimationId, active: bool, shift: f64) {
        self.change(id, |record, time| record.set_timeline(!active, shift, time));
        self.note_scroll_driven(id);
    }

    /// `persist()` by a script: the animation is not removed, and a removed
    /// one applies again.
    pub fn persist(&mut self, id: AnimationId) {
        self.change(id, |record, _| {
            record.replace_state = ReplaceState::Persisted;
        });
    }

    /// Notes that a script has the object of the animation `id`: its
    /// `finish`, `cancel` and `remove` events are queued from now on.
    pub fn track(&mut self, id: AnimationId) {
        self.track_released = true;
        if let Some(record) = self.records.get_mut(&id) {
            record.tracked = true;
        }
    }

    /// The finish notification of the animation `id`, if it is finished and
    /// had none: the `finish` event is queued. The bindings call it in a
    /// microtask after a command; an update does it itself.
    /// <https://drafts.csswg.org/web-animations-1/#finish-notification-steps>
    pub fn notify_finished(&mut self, id: AnimationId) {
        let time = self.time;
        let record = match self.records.get_mut(&id) {
            Some(record) => record,
            None => match self.resting.get_mut(&id) {
                Some(record) => record,
                None => return,
            },
        };
        if record.notified || record.play_state(time) != AnimationPlayState::Finished {
            return;
        }
        record.notified = true;
        let event = playback_event(record, AnimationEventKind::Finish, time);
        self.events.extend(event);
        self.check_replaced(id);
    }

    /// Asks for the removal of the animations that the animation `id`
    /// replaces or is replaced by, if it is one of a script.
    fn check_replaced(&mut self, id: AnimationId) {
        if let Some(record) = self.records.get(&id)
            && record.scripted
            && let Some(owner) = record.target()
        {
            self.replace_due.insert(owner);
            self.wake = true;
        }
    }

    /// "Remove replaced animations" for the targets that need it.
    pub(super) fn remove_replaced(&mut self) {
        if self.replace_due.is_empty() {
            return;
        }
        let time = self.time;
        let mut removed = Vec::new();
        for owner in std::mem::take(&mut self.replace_due) {
            let Some(stack) = self.stacks.get(&owner) else {
                continue;
            };
            let mut covered: HashSet<&AnimatedProperty> = HashSet::new();
            for (class, id) in stack.iter().rev() {
                let Some(record) = self.records.get(id) else {
                    continue;
                };
                let Some((set, _)) = record.script_keyframes() else {
                    continue;
                };
                let replaceable = *class == CLASS_SCRIPT
                    && !record.detached
                    && !set.is_empty()
                    && record.play_state(time) == AnimationPlayState::Finished
                    && record.computed_timing(time).progress.is_some();
                if !replaceable {
                    continue;
                }
                let properties = || set.properties.iter().map(|p| &p.property);
                if record.replace_state == ReplaceState::Active
                    && properties().all(|p| covered.contains(p))
                {
                    removed.push(*id);
                } else {
                    covered.extend(properties());
                }
            }
        }
        removed.sort_unstable();
        for id in removed {
            if let Some(record) = self.records.get_mut(&id) {
                record.replace_state = ReplaceState::Removed;
                let event = playback_event(record, AnimationEventKind::Remove, time);
                self.events.extend(event);
                if let Some(target) = record.target() {
                    self.marked.insert(target.node);
                }
            }
            self.settle_record(id);
        }
    }

    /// Lets the records `ids` rest if they can (after an update).
    pub(super) fn rest(&mut self, ids: Vec<AnimationId>) {
        for id in ids {
            self.settle_record(id);
        }
    }

    /// Takes the animations of scripts that went to rest since the last
    /// call and still rest: the bindings let go of their objects.
    pub fn take_rested(&mut self) -> Vec<AnimationId> {
        let mut ids = std::mem::take(&mut self.rested);
        ids.retain(|id| self.resting.contains_key(id));
        ids
    }

    /// Drops the record of the animation `id` of a script: no object is
    /// left. A CSS animation or transition stays.
    pub fn forget(&mut self, id: AnimationId) {
        let record = match self.resting.remove(&id) {
            Some(record) => record,
            None if self.records.get(&id).is_some_and(|r| r.scripted) => {
                match self.records.remove(&id) {
                    Some(record) => record,
                    None => return,
                }
            }
            None => return,
        };
        self.leave_stack(&record);
        if let Some(target) = record.target() {
            self.marked.insert(target.node);
        }
        if let Some(room) = &mut self.room {
            room.give();
        }
    }

    /// The element `node` left the document for another one: the effects of
    /// scripts no longer have it as their target.
    pub fn forget_target(&mut self, node: NodeId) {
        let owners: Vec<AnimationOwner> = self
            .stacks
            .keys()
            .copied()
            .filter(|o| o.node == node)
            .collect();
        for owner in owners {
            let ids: Vec<AnimationId> = self.script_ids_of(owner).collect();
            for id in ids {
                self.change(id, |record, _| {
                    if let EffectSource::Script { target, .. } = &mut record.source {
                        *target = None;
                    }
                });
            }
        }
        // `change` above marks the node for a restyle; the node has left
        // the document, so no restyle can use the mark.
        self.marked.remove(&node);
    }

    /// True if enough records were made since the last call of
    /// [`DocumentAnimations::unobserved_candidates`] for another one.
    pub fn search_due(&self) -> bool {
        self.records.len() >= self.search_at.max(FIRST_SEARCH)
    }

    /// The animations of scripts that change no more by themselves, with
    /// their targets: a fill that was reported as finished, a paused one,
    /// and one without an end. Only a script can still see or change such an
    /// animation while its target is outside the document.
    pub fn unobserved_candidates(&self) -> Vec<(AnimationId, NodeId)> {
        let still = |record: &AnimationRecord| {
            record.scripted
                && record.pending.is_none()
                && match record.play_state(self.time) {
                    AnimationPlayState::Finished => record.notified,
                    AnimationPlayState::Paused => true,
                    AnimationPlayState::Running => record.timing.end_time().is_infinite(),
                    AnimationPlayState::Idle => false,
                }
        };
        self.records
            .values()
            .filter(|r| still(r))
            .filter_map(|r| Some((r.id, r.target()?.node)))
            .collect()
    }

    /// The live animations of scripts with a target, with their targets.
    pub fn targets_of_scripts(&self) -> Vec<(AnimationId, NodeId)> {
        self.records
            .values()
            .filter(|record| record.scripted)
            .filter_map(|record| Some((record.id, record.target()?.node)))
            .collect()
    }

    /// The search for unreachable animations ended: the next one comes
    /// after as many new records as are left, at most
    /// [`SEARCH_STEP`].
    pub fn searched(&mut self) {
        let left = self.records.len();
        self.search_at = left + left.min(SEARCH_STEP);
    }

    /// True if a script's effect has a target.
    pub fn has_script_targets(&self) -> bool {
        !self.stacks.is_empty()
    }

    /// `cancel()` by a script: the animation goes idle; a CSS animation
    /// stays so while its name stays in `animation-name`. An
    /// `animationcancel` event is queued if it was in its before or active
    /// phase, and a `cancel` event at the animation.
    pub fn cancel(&mut self, id: AnimationId) {
        self.cancel_with(id, true);
    }

    /// `cancel()` by a script when nothing listens for the `cancel` event of
    /// the animation: no event at the animation (Chromium decides at the
    /// call, as for [`DocumentAnimations::finish_unheard`]); the CSS events
    /// are queued as before.
    pub fn cancel_unheard(&mut self, id: AnimationId) {
        self.cancel_with(id, false);
    }

    fn cancel_with(&mut self, id: AnimationId, heard: bool) {
        let time = self.time;
        let record = self.records.get(&id).or_else(|| self.resting.get(&id));
        let Some(record) = record.filter(|r| r.play_state(time) != AnimationPlayState::Idle) else {
            return;
        };
        let owner = record.owner;
        let transition = record.is_transition();
        let elapsed = self
            .change(id, |record, time| {
                record.script_override = true;
                record.cancelled = true;
                record.cancel(time)
            })
            .flatten();
        let record = self.records.get(&id).or_else(|| self.resting.get(&id));
        if let Some(record) = record {
            if let Some(elapsed) = elapsed
                && !record.scripted
            {
                self.events.push(cancel_event(record, elapsed, Some(time)));
            }
            if heard {
                self.events.extend(playback_event(
                    record,
                    AnimationEventKind::PlaybackCancel,
                    time,
                ));
            }
        }
        if transition {
            // The value before the next change is the one that the transition went to.
            let state = self.records.get(&id).and_then(|r| r.transition.as_deref());
            if let Some((target, end)) = state.map(|s| (s.target.clone(), s.end.clone())) {
                let list = self.completed.entry(owner).or_default();
                list.retain(|(t, _)| *t != target);
                list.push((target, end));
            }
            // A cancelled transition is no longer running: it leaves its
            // owner and goes at the next update (after its promises).
            if let Some(list) = self.transitions.get_mut(&owner) {
                list.retain(|&other| other != id);
                if list.is_empty() {
                    self.transitions.remove(&owner);
                }
            }
            self.finished.push(id);
        }
    }
}

/// Gives `record` the effect of a script, or none.
fn set_source(record: &mut AnimationRecord, effect: Option<ScriptEffect>) {
    record.timing_overrides = None;
    record.step_key = (0, Easing::Linear, f64::NAN, false);
    record.composited = false;
    record.reach = Reach::default();
    record.inherited_due = false;
    if let Some(effect) = effect {
        record.change_timing(Some(effect.auto_duration), |timing| *timing = effect.timing);
        record.keyframe_easing = Easing::Linear;
        record.source = EffectSource::Script {
            target: effect.target,
            keyframes: effect.keyframes,
            composite: effect.composite,
        };
    } else {
        record.change_timing(Some(false), |timing| *timing = Timing::default());
        record.source = EffectSource::None;
    }
}

/// The `finish`, `cancel` or `remove` event of `record` at the timeline
/// time `time`, if a script has its object. Its scheduled time is `time`,
/// so that the events of one update come in composite order, after the
/// events of CSS animations (measured in Chromium 148).
pub(super) fn playback_event(
    record: &AnimationRecord,
    kind: AnimationEventKind,
    time: f64,
) -> Option<PendingAnimationEvent> {
    record.tracked.then(|| PendingAnimationEvent {
        kind,
        id: record.id,
        owner: record.owner,
        name: Arc::clone(&record.name),
        index: record.index,
        elapsed: 0.0,
        scheduled: Some(event_time(time)),
        generation: record.transition_generation(),
        playback: Some(PlaybackTimes {
            current: record.current_time(time),
            timeline: record.timeline_time(time),
            scripted: record.scripted,
        }),
    })
}

#[cfg(test)]
mod tests;
