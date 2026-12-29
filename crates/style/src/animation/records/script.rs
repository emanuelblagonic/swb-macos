//! The animations and effects of scripts in the records of a document (Web
//! Animations 1, ADR 0076).
//!
//! An animation that a script made (`Element.animate()`) is an
//! [`AnimationRecord`] without an owning element: its effect
//! ([`ScriptEffect`]) names the target. (M28 step 3b lets a script give a
//! new effect to a CSS animation or transition, or none; the record keeps
//! its owning element then, for its identity and its events.)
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
//! Not yet (M28 step 3b): the removal of replaced animations, `persist()`,
//! `commitStyles()`, the playback events, and the commands that change an
//! effect, the timeline or the direction.

use std::collections::BTreeSet;
use std::sync::Arc;

use swb_dom::NodeId;

use super::{
    AnimationError, AnimationId, AnimationOwner, AnimationPlayState, AnimationRecord,
    DocumentAnimations, TransitionValue, cancel_event,
};
use crate::ComputedStyle;
use crate::animation::easing::Easing;
use crate::animation::keyframes::KeyframeSet;
use crate::animation::properties::Composition;
use crate::animation::script_keyframes::ScriptKeyframe;
use crate::animation::timing::{ComputedTiming, Phase, Timing};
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

    /// True once the finish notification ran for the present end.
    pub fn finish_notified(&self) -> bool {
        self.notified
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
        if self.play_state(timeline) == AnimationPlayState::Idle || self.has_no_effect() {
            return false;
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
        let place = match &record.source {
            EffectSource::Script { target, .. } if !rests => {
                target.map(|owner| (owner, record.class()))
            }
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
        !self.stacks.is_empty() && self.stacks.contains_key(&owner)
    }

    /// The timing of the animation `id` for the cascade at the current
    /// timeline time.
    pub(crate) fn cascade_timing(&self, id: AnimationId) -> Option<ComputedTiming> {
        Some(self.record(id)?.computed_timing(self.time))
    }

    /// The effects of scripts on `owner` for the cascade, in composite
    /// order.
    pub(crate) fn cascade_script_ids(&self, owner: AnimationOwner) -> Vec<AnimationId> {
        self.script_ids_of(owner).collect()
    }

    /// True if resting animations wait for [`DocumentAnimations::take_rested`].
    pub fn has_rested(&self) -> bool {
        !self.rested.is_empty()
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

    /// `play()` by a script.
    pub fn play(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, |record, time| record.play(time, true))
    }

    /// `pause()` by a script.
    pub fn pause(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, AnimationRecord::pause)
    }

    /// `finish()` by a script. The caller throws the error: the end of the
    /// effect is infinite, or the playback rate is 0.
    pub fn finish(&mut self, id: AnimationId) -> Result<(), AnimationError> {
        self.command(id, AnimationRecord::finish)?;
        self.notify_finished(id);
        Ok(())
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

    /// The finish notification of the animation `id`, if it is finished and
    /// had none (M28 step 3b adds the `finish` event). The bindings call it
    /// in a microtask after a command; an update does it itself.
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
    }

    /// Lets the records `ids` rest if they can (after an update).
    pub(super) fn rest(&mut self, ids: Vec<AnimationId>) {
        for id in ids {
            self.settle_record(id);
        }
    }

    /// Takes the animations of scripts that went to rest since the last
    /// call and still rest, by id: the bindings let go of their objects.
    pub fn take_rested(&mut self) -> Vec<AnimationId> {
        let mut ids = std::mem::take(&mut self.rested);
        ids.retain(|id| self.resting.contains_key(id));
        // A record can go to rest twice between two calls.
        ids.sort_unstable();
        ids.dedup();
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

    /// True if a script's effect has a target.
    pub fn has_script_targets(&self) -> bool {
        !self.stacks.is_empty()
    }

    /// `cancel()` by a script: the animation goes idle; a CSS animation
    /// stays so while its name stays in `animation-name`. An
    /// `animationcancel` event is queued if it was in its before or active
    /// phase, and a `cancel` event at the animation.
    pub fn cancel(&mut self, id: AnimationId) {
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
        if let Some(record) = record
            && let Some(elapsed) = elapsed
            && !record.scripted
        {
            self.events.push(cancel_event(record, elapsed, Some(time)));
        }
        if transition {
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
    record.step_key = (0, Easing::Linear, f64::NAN, false);
    record.composited = false;
    record.reach = Reach::default();
    record.inherited_due = false;
    if let Some(effect) = effect {
        record.timing = effect.timing;
        record.keyframe_easing = Easing::Linear;
        record.source = EffectSource::Script {
            target: effect.target,
            keyframes: effect.keyframes,
            composite: effect.composite,
        };
    } else {
        record.timing = Timing::default();
        record.source = EffectSource::None;
    }
}

#[cfg(test)]
mod tests;
