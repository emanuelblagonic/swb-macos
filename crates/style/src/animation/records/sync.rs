//! The sync of the records of a document with the computed styles of
//! the elements (CSS Animations 1 §3,
//! <https://drafts.csswg.org/css-animations-1/#animations>): the cascade
//! calls [`DocumentAnimations::sync`] for each styled element, which makes,
//! keeps, updates and drops the records of its `animation-name` list.
//! Also the page-wide limit of records that each document draws from
//! ([`RoomShare`], ADR 0044 section 11) and the CSS events of a phase
//! change ([`push_phase_events`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::script::EffectSource;
use super::{
    AnimationId, AnimationOwner, AnimationRecord, DocumentAnimations, Pending, RecordRoom,
};
use crate::ComputedStyle;
use crate::animation::events::{
    PendingAnimationEvent, PhaseChange, event_time, events_of, scheduled_time, transition_events_of,
};
use crate::animation::keyframes::KeyframeSet;
use crate::animation::properties::{AnimationEntry, AnimationStyle, PlayState};
use crate::animation::visibility::{self, reach_of};
use crate::properties::LonghandId;
use crate::values::Display;

impl DocumentAnimations {
    /// Brings the records of `owner` up to date with its computed
    /// `animation-*` lists in `style` (CSS Animations 1 §3): one record per
    /// name that `lookup` finds a keyframe set for, in the order of the
    /// names, the existing record of a name kept. `exists` is false for a
    /// pseudo-element without a box (it has no animations). Returns the
    /// records with their keyframe sets, in composite order. An element
    /// with `display: none` has only the animations that animate `display`
    /// (measured in Chromium 148, `interp-lengths-numbers`: `ds`), and
    /// none that starts now unless it `was_shown` before.
    pub(crate) fn sync(
        &mut self,
        owner: AnimationOwner,
        style: &ComputedStyle,
        exists: bool,
        was_shown: bool,
        lookup: &mut dyn FnMut(&str) -> Option<Arc<KeyframeSet>>,
    ) -> Vec<(AnimationId, Arc<KeyframeSet>)> {
        let old = self.owners.remove(&owner).unwrap_or_default();
        let mut out: Vec<(AnimationId, Arc<KeyframeSet>)> = Vec::new();
        if exists && AnimationStyle::has_names(style) {
            let hidden = style.display == Display::None;
            let list = AnimationStyle::of(style);
            let mut previous = self.identities(&old);
            let mut seen: HashMap<&str, usize> = HashMap::new();
            for i in 0..list.len() {
                let Some(entry) = list.entry(i) else {
                    continue;
                };
                let Some(name) = entry.name else {
                    continue;
                };
                let occurrence = {
                    let n = seen.entry(name).or_insert(0);
                    *n += 1;
                    *n - 1
                };
                let Some(set) = lookup(name) else {
                    continue;
                };
                if hidden && !set.animates(LonghandId::Display) {
                    continue;
                }
                let existing = previous.remove(&(Arc::from(name), occurrence));
                let id = match existing {
                    Some(id) => id,
                    None if hidden && !was_shown => continue,
                    None => match self.create(owner, name, i, occurrence) {
                        Some(id) => id,
                        None => continue,
                    },
                };
                self.update_record(id, i, &entry, &set, style, existing.is_none());
                out.push((id, set));
            }
        }
        let kept: HashSet<AnimationId> = out.iter().map(|(id, _)| *id).collect();
        let time = self.time;
        for id in old {
            if !kept.contains(&id) {
                self.release(id, Some(time));
            }
        }
        if !out.is_empty() {
            self.owners
                .insert(owner, out.iter().map(|(id, _)| *id).collect());
        }
        out
    }

    /// The identity of each record in `ids`: (name, occurrence among the
    /// entries of that name) to id, built once per sync.
    fn identities(&self, ids: &[AnimationId]) -> HashMap<(Arc<str>, usize), AnimationId> {
        ids.iter()
            .filter_map(|id| {
                let r = self.records.get(id)?;
                Some(((Arc::clone(&r.name), r.occurrence), *id))
            })
            .collect()
    }

    /// Applies the entry `i` of the animation lists to the record `id`: the
    /// timing, the easing and the play state (a fresh record starts playing,
    /// or paused; an existing one follows `animation-play-state` unless a
    /// script took over), and the step period of its keyframes.
    fn update_record(
        &mut self,
        id: AnimationId,
        i: usize,
        entry: &AnimationEntry<'_>,
        set: &Arc<KeyframeSet>,
        base: &ComputedStyle,
        fresh: bool,
    ) {
        let time = self.time;
        let Some(record) = self.records.get_mut(&id) else {
            return;
        };
        let mut changed = fresh;
        record.index = i;
        // The effect of a script keeps its own timing.
        let from_styles = record.has_css_effect();
        if from_styles {
            let mut timing = entry.timing.clone();
            let mut auto = entry.auto_duration;
            if let Some(overrides) = &record.timing_overrides {
                overrides.apply(&mut timing);
                auto = overrides.duration.map_or(auto, |_| overrides.auto_duration);
            }
            changed |= record.keyframe_easing != *entry.keyframe_easing;
            changed |= record.follow(entry, (timing, auto), set, (fresh, time));
            record.keyframe_easing = entry.keyframe_easing.clone();
        } else if let EffectSource::Script { keyframes, .. } = &record.source {
            // The timeline and its range still come from the styles.
            let (timing, auto) = record.specified_timing();
            let (timing, keyframes) = (timing.clone(), Arc::clone(keyframes));
            changed |= record.follow(entry, (timing, auto), &keyframes, (fresh, time));
        }
        let paused = entry.play_state == PlayState::Paused;
        if record.cancelled {
            // Cancelled by a script: `animation-play-state` does not play
            // it again (CSS Animations 2 §2).
        } else if fresh {
            if paused {
                // On a scroll timeline the first sample tells the time.
                record.hold_time = (!record.follows_scroll()).then_some(0.0);
                record.pending = Some(Pending::Pause);
            } else {
                // A CSS animation plays forwards: it can always start.
                let _ = record.play(time, true);
            }
        } else if !record.script_override && paused != record.css_paused {
            // Neither fails while no script changed the playback rate.
            let _ = if paused {
                record.pause(time)
            } else {
                record.play(time, true)
            };
            self.marked.insert(record.owner.node);
            changed = true;
        }
        record.css_paused = paused;
        let key = (
            Arc::as_ptr(set) as usize,
            record.keyframe_easing.clone(),
            record.timing.duration,
            visibility::base_is_rotation(base),
        );
        if from_styles && key != record.step_key {
            record.step_period = AnimationRecord::step_period_of(
                set,
                &record.keyframe_easing,
                record.timing.duration,
            );
            record.step_key = key;
            record.reach = reach_of(set, base);
            record.composited = visibility::is_composited(set);
            record.inherited_due = visibility::is_inherited(set);
            changed = true;
        }
        if changed {
            self.note_scroll_driven(id);
            self.invalidate();
        }
    }

    /// A new record, unless the document has [`MAX_RECORDS`].
    pub(super) fn create(
        &mut self,
        owner: AnimationOwner,
        name: &str,
        index: usize,
        occurrence: usize,
    ) -> Option<AnimationId> {
        let id = self.reserve_id()?;
        self.records.insert(
            id,
            AnimationRecord::new(id, owner, Arc::from(name), index, occurrence),
        );
        Some(id)
    }
}

/// A document's share of the page's [`RecordRoom`]: the records it holds,
/// given back when the document goes.
#[derive(Debug)]
pub(super) struct RoomShare {
    room: RecordRoom,
    held: usize,
}

impl RoomShare {
    /// A share that holds no record yet.
    pub(super) fn new(room: RecordRoom) -> Self {
        RoomShare { room, held: 0 }
    }

    /// Takes room for one record; false if there is none.
    pub(super) fn take(&mut self) -> bool {
        let left = self.room.get();
        if left == 0 {
            return false;
        }
        self.room.set(left - 1);
        self.held += 1;
        true
    }

    /// Gives the room of one record back.
    pub(super) fn give(&mut self) {
        if self.held > 0 {
            self.held -= 1;
            self.room.set(self.room.get() + 1);
        }
    }
}

impl Drop for RoomShare {
    fn drop(&mut self) {
        self.room.set(self.room.get() + self.held);
    }
}

/// Adds the CSS events of `record` for the phase change `change` at an
/// update at the timeline time `time` to `out`.
pub(super) fn push_phase_events(
    record: &AnimationRecord,
    change: PhaseChange,
    time: f64,
    out: &mut Vec<PendingAnimationEvent>,
) {
    // The timeline time of local time 0, to place the events: the start time
    // of a running animation as it is (`time - current` would carry the
    // rounding of the current time, and the start and end of a finished
    // animation could swap), else the time minus the hold time.
    let zero = match (record.hold_time, record.start_time) {
        (Some(hold), _) => time - hold,
        (None, Some(start)) => start,
        (None, None) => time,
    };
    let generation = record.transition_generation();
    let events = if generation.is_some() {
        transition_events_of(&record.timing, change)
    } else {
        events_of(&record.timing, change)
            .into_iter()
            .map(|(kind, elapsed)| (kind, elapsed, Some(elapsed)))
            .collect()
    };
    for (kind, elapsed, at) in events {
        // A `transitionrun` is scheduled at the start time (local time 0),
        // the others at their boundary.
        let scheduled = match at {
            _ if record.follows_scroll() => event_time(time),
            Some(elapsed) if record.rate != 1.0 && record.hold_time.is_none() => {
                let local = record.timing.delay + elapsed;
                event_time(record.timeline_time_of(zero, local))
            }
            Some(elapsed) => scheduled_time(&record.timing, zero, elapsed),
            None => event_time(zero),
        };
        out.push(PendingAnimationEvent {
            kind,
            id: record.id,
            owner: record.owner,
            name: Arc::clone(&record.name),
            index: record.index,
            elapsed: record.event_seconds(elapsed),
            scheduled: Some(scheduled),
            generation,
            playback: None,
        });
    }
}
