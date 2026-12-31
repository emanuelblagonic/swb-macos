//! Animations for scripts (Web Animations 1 §6,
//! <https://drafts.csswg.org/web-animations-1/#programming-interface>; CSS
//! Animations 2 §6.1, CSS Transitions 2 §6.1; ADR 0044 section 7, ADR 0076):
//! `Element.animate()`, `getAnimations()` of documents and elements,
//! `Animation` with its subclasses `CSSAnimation` and `CSSTransition`, and
//! the document timeline. The effects are in `animations/effect.rs`, the
//! `keyframes` argument in `animations/keyframes.rs`, the promises in
//! `animations/promises.rs`; `AnimationEvent` and `AnimationPlaybackEvent`
//! in `events/misc.rs`.
//!
//! The engine keeps the animation records (`swb_style::animation`). A wrapper
//! is an event target whose data ([`AnimationData`]) holds the record's id,
//! its `[SameObject]` effect and its promises. It belongs to the document of
//! its realm. Three rules keep the objects and the records together:
//!
//! - The bindings trace the wrapper of each record that is alive
//!   ([`AnimationObjects`]), so `getAnimations()` gives the same object for
//!   the same record, and the events of an animation that no script holds
//!   still arrive. The ids of the records that went
//!   ([`crate::EngineHost::released_animations`]) and of the animations of
//!   scripts that rest (idle, or finished without a fill:
//!   [`crate::EngineHost::rested_animations`]) end this; the objects stay for
//!   their events of the next rendering update.
//! - The record of an animation of a script goes when the collector frees
//!   its wrapper: the data puts its id on a list ([`DeadIds`]).
//! - An animation of a script that fills or has no end never rests. Now and
//!   then a search frees those that nothing can observe
//!   (`reach.rs`).
//!
//! A wrapper whose CSS record went answers as an idle animation that keeps
//! its `animationName` and `effect.target`.

mod effect;
mod keyframes;
mod promises;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use swb_dom::NodeId;
use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmError, VmResult};
use swb_style::animation::{AnimationError, AnimationPlayState, ReplaceState};

use promises::{Which, after_command, cancel_promises, current_promise};

use crate::bindings::{self as b, Cx, Platform};
use crate::events::TargetData;
use crate::generated as g;
use crate::generated::types::{self, GetAnimationsOptions};
use crate::reach::{self, Candidate, Search};
use crate::state::{WebState, engine, engine_mut, state, state_mut};
use crate::{AnimationCommand, AnimationInfo};

/// The ids of animations whose wrappers the collector freed.
type DeadIds = Rc<RefCell<Vec<u64>>>;

/// The fewest candidates for which a search for unreachable animations is
/// worth its time.
const FEWEST_UNOBSERVED: usize = 500;

/// The wrappers of the live animations that scripts have seen, by id.
#[derive(Default)]
pub(crate) struct AnimationObjects {
    wrappers: HashMap<u64, Gc<Object>>,
    /// The wrappers of animations that ended since the last rendering
    /// update: their last events are not dispatched yet.
    leaving: HashMap<u64, Gc<Object>>,
    /// The same for the events that are dispatched now.
    dispatching: HashMap<u64, Gc<Object>>,
    /// The wrappers with a pending `ready` or `finished` promise, by id
    /// (also after their record went). Promises settle in the order of the
    /// ids, which is the order of creation, so a run is deterministic.
    waiting: BTreeMap<u64, Gc<Object>>,
    /// The state epoch of the engine's records at the last settling of the
    /// waiting promises ([`swb_style::animation::DocumentAnimations::state_epoch`]):
    /// while it is the current one, no play state or pending flag changed
    /// and the promises have nothing to settle.
    settled_epoch: Option<u64>,
    /// `document.timeline` (`[SameObject]`).
    timeline: Option<Gc<Object>>,
    dead: DeadIds,
}

impl AnimationObjects {
    /// Reports the wrappers to the collector, without those that a search for
    /// unreachable animations holds back.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>, search: Option<&Search>) {
        for object in self
            .wrappers
            .iter()
            .chain(&self.waiting)
            .filter(|(id, _)| search.is_none_or(|search| !search.holds_candidate(**id)))
            .map(|(_, object)| object)
            .chain(self.leaving.values())
            .chain(self.dispatching.values())
            .chain(&self.timeline)
        {
            tracer.object(*object);
        }
    }

    /// The wrapper of the live animation `id`, if a script has seen it.
    pub(crate) fn wrapper(&self, id: u64) -> Option<Gc<Object>> {
        self.wrappers.get(&id).copied()
    }

    /// True if a promise of an animation waits and the records changed
    /// since the last settling (`epoch` is the engine's state epoch), or
    /// wrappers of ended animations wait for their last events.
    pub(crate) fn promises_due(&self, epoch: u64) -> bool {
        (!self.waiting.is_empty() && self.settled_epoch != Some(epoch)) || !self.leaving.is_empty()
    }
}

/// The part of an `Animation`'s event target data.
#[derive(Debug)]
pub(crate) struct AnimationData {
    /// The record; 0 for none (the page has too many animations).
    id: u64,
    effect: EffectSlot,
    timeline: TimelineSlot,
    /// The `id` attribute.
    name: String,
    /// The current ready promise, once read (never a rejected one).
    ready: Option<Gc<Object>>,
    /// The current finished promise, once read (never a rejected one).
    finished: Option<Gc<Object>>,
    /// The name and the target of a CSS animation or transition, which stay
    /// true after its record went; `None` for an animation of a script.
    origin: Option<Origin>,
    /// The end time of a CSS transition whose record went after its end:
    /// the wrapper reads `finished` and this `currentTime` (measured in
    /// Chromium 148, probe `api-promises-after-end`).
    ended: Option<f64>,
    /// Where the id goes with the data.
    dead: DeadIds,
}

/// The `effect` of an animation.
#[derive(Clone, Copy, Debug)]
enum EffectSlot {
    /// The effect of a CSS animation or transition that no script has read.
    Unread,
    /// The effect, or null.
    Set(Option<Gc<Object>>),
}

/// The `timeline` of an animation.
#[derive(Clone, Copy, Debug)]
enum TimelineSlot {
    /// `document.timeline`.
    Document,
    /// A timeline of a script, or null.
    Set(Option<Gc<Object>>),
}

/// The name and the target of a CSS animation, kept by its wrapper: a wrapper
/// whose record went still answers `animationName` and `effect.target`
/// (measured in Chromium 148, probe `remove-element`).
#[derive(Clone, Debug)]
struct Origin {
    name: String,
    target: NodeId,
    pseudo: Option<&'static str>,
}

impl AnimationData {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        let effect = match self.effect {
            EffectSlot::Set(effect) => effect,
            EffectSlot::Unread => None,
        };
        let timeline = match self.timeline {
            TimelineSlot::Set(timeline) => timeline,
            TimelineSlot::Document => None,
        };
        if let Some(origin) = &self.origin {
            tracer.note_word(reach::node_word(origin.target));
        }
        for object in [effect, timeline, self.ready, self.finished]
            .into_iter()
            .flatten()
        {
            tracer.object(object);
        }
    }
}

impl Drop for AnimationData {
    fn drop(&mut self) {
        // Never borrowed while the collector runs.
        if self.id != 0
            && let Ok(mut dead) = self.dead.try_borrow_mut()
        {
            dead.push(self.id);
        }
    }
}

/// The host data of a `DocumentTimeline`: its origin time in ms.
struct TimelineData {
    origin: f64,
}

impl GenericData for TimelineData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

/// The handle of a generic host object.
fn generic(data: HostData) -> VmResult<Gc<swb_js::Generic>> {
    match data {
        HostData::Generic(handle) => Ok(handle),
        HostData::Word(_) => Err(VmError::type_error("Illegal invocation")),
    }
}

/// The handle of the host data of the wrapper `object`.
fn handle_of(rt: &Runtime, object: Gc<Object>) -> VmResult<Gc<swb_js::Generic>> {
    match rt.host_object(object.into()) {
        Some((_, data)) => generic(data),
        None => Err(VmError::type_error("Illegal invocation")),
    }
}

/// The data of the animation wrapper `object`.
fn data(rt: &Runtime, object: Gc<Object>) -> VmResult<&AnimationData> {
    let handle = handle_of(rt, object)?;
    rt.heap()
        .generic::<TargetData>(handle)?
        .animation
        .as_deref()
        .ok_or(VmError::type_error("Illegal invocation"))
}

/// The data of the animation wrapper `object`, to change.
fn data_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut AnimationData> {
    let handle = handle_of(rt, object)?;
    rt.heap_mut()
        .generic_mut::<TargetData>(handle)?
        .animation
        .as_deref_mut()
        .ok_or(VmError::type_error("Illegal invocation"))
}

/// Brings the wrappers up to date with the records: those of the records
/// that went or rest are no longer kept (but for their last events), and the
/// records of the collected wrappers go.
fn sweep(rt: &mut Runtime) -> VmResult<()> {
    let dead = std::mem::take(&mut *state_mut(rt)?.doc.animations.dead.borrow_mut());
    let engine = engine_mut(rt)?;
    for id in dead {
        // Never an error for this command.
        let _ = engine.animation_command(id, AnimationCommand::Forget);
    }
    let released = engine.released_animations();
    let rested = engine.rested_animations();
    for (id, end) in released {
        let objects = &mut state_mut(rt)?.doc.animations;
        let Some(object) = objects.wrappers.remove(&id) else {
            continue;
        };
        objects.leaving.insert(id, object);
        if end.is_some() {
            data_mut(rt, object)?.ended = end;
        }
    }
    promises::settle_rested(rt, &rested)?;
    let objects = &mut state_mut(rt)?.doc.animations;
    for id in rested {
        if let Some(object) = objects.wrappers.remove(&id) {
            objects.leaving.insert(id, object);
        }
        objects.waiting.remove(&id);
    }
    Ok(())
}

/// The start of the step "update animations and send events": settles the
/// promises (`epoch` is the engine's state epoch); the wrappers of the
/// animations that ended stay until [`end_events`].
pub(crate) fn begin_events(rt: &mut Runtime, epoch: u64) -> VmResult<()> {
    sweep(rt)?;
    let objects = &mut state_mut(rt)?.doc.animations;
    objects.dispatching = std::mem::take(&mut objects.leaving);
    if objects.promises_due(epoch) {
        promises::settle_promises(rt, epoch)?;
    }
    Ok(())
}

/// The end of the step: the events are dispatched. The animations that
/// nothing can observe any more go, if there can be many.
pub(crate) fn end_events(rt: &mut Runtime) -> VmResult<()> {
    state_mut(rt)?.doc.animations.dispatching = HashMap::new();
    free_unreachable(rt)
}

/// Drops the animations that nothing can observe, if a search is due. Runs
/// between two tasks.
fn free_unreachable(rt: &mut Runtime) -> VmResult<()> {
    if !engine(rt)?.animation_search_due() {
        return Ok(());
    }
    let unobserved = engine_mut(rt)?.unobserved_candidates();
    let wrappers = &state(rt)?.doc.animations.wrappers;
    let candidates: Vec<Candidate> = unobserved
        .into_iter()
        .filter_map(|(id, node)| {
            let object = *wrappers.get(&id)?;
            Some(Candidate { id, node, object })
        })
        .collect();
    if candidates.len() >= FEWEST_UNOBSERVED {
        let dom = engine(rt)?.dom();
        let search = Search::new(state(rt)?, dom, &candidates, FEWEST_UNOBSERVED);
        for id in search.map_or(Ok(Vec::new()), |search| reach::run(rt, search))? {
            forget(rt, id)?;
        }
    }
    engine_mut(rt)?.animations_searched();
    Ok(())
}

/// Drops the animation `id`, which nothing can observe.
pub(crate) fn forget(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let objects = &mut state_mut(rt)?.doc.animations;
    objects.wrappers.remove(&id);
    objects.waiting.remove(&id);
    // Never an error for this command.
    let _ = engine_mut(rt)?.animation_command(id, AnimationCommand::Forget);
    Ok(())
}

/// The wrapper of the animation `id` for its events.
pub(crate) fn object_of(rt: &mut Runtime, id: u64) -> VmResult<Option<Gc<Object>>> {
    let objects = &state_mut(rt)?.doc.animations;
    Ok([&objects.wrappers, &objects.dispatching, &objects.leaving]
        .iter()
        .find_map(|map| map.get(&id).copied()))
}

/// The data of a new wrapper.
fn new_data(
    rt: &mut Runtime,
    id: u64,
    effect: EffectSlot,
    timeline: TimelineSlot,
    origin: Option<Origin>,
) -> VmResult<TargetData> {
    let dead = Rc::clone(&state_mut(rt)?.doc.animations.dead);
    let mut data = TargetData::default();
    data.animation = Some(Box::new(AnimationData {
        id,
        effect,
        timeline,
        name: String::new(),
        ready: None,
        finished: None,
        origin,
        ended: None,
        dead,
    }));
    Ok(data)
}

/// The wrappers of `ids`, made for the ids that have none (CSS animations
/// and transitions; an animation of a script has one while it is alive).
fn wrappers(cx: &mut Cx<'_>, ids: &[u64]) -> b::Result<Vec<Gc<Object>>> {
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if let Some(object) = state_mut(cx.rt)?.doc.animations.wrappers.get(&id) {
            out.push(*object);
            continue;
        }
        let info = engine_mut(cx.rt)?.animation(id);
        let class = if info.as_ref().is_some_and(|i| i.transition) {
            g::CSS_TRANSITION
        } else {
            g::CSS_ANIMATION
        };
        let origin = info.map_or(
            Origin {
                name: String::new(),
                target: NodeId::DOCUMENT,
                pseudo: None,
            },
            |info| Origin {
                name: info.name,
                target: info.target,
                pseudo: info.pseudo,
            },
        );
        let data = new_data(
            cx.rt,
            id,
            EffectSlot::Unread,
            TimelineSlot::Document,
            Some(origin),
        )?;
        let data = cx.rt.alloc_host_data(data)?;
        let realm = cx.realm();
        let object = cx.rt.new_host_object(realm, class, data)?;
        state_mut(cx.rt)?.doc.animations.wrappers.insert(id, object);
        // Never an error for this command.
        let _ = engine_mut(cx.rt)?.animation_command(id, AnimationCommand::Track);
        out.push(object);
    }
    Ok(out)
}

/// `getAnimations()` of the document (`element` `None`) or an element.
fn get_animations(
    cx: &mut Cx<'_>,
    element: Option<NodeId>,
    subtree: bool,
) -> b::Result<Vec<Gc<Object>>> {
    let ids = engine_mut(cx.rt)?.animations(element, subtree);
    sweep(cx.rt)?;
    wrappers(cx, &ids)
}

/// `document.getAnimations()`.
pub(crate) fn document_animations(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Vec<Gc<Object>>> {
    if this != NodeId::DOCUMENT {
        return Ok(Vec::new());
    }
    get_animations(cx, None, false)
}

/// `shadowRoot.getAnimations()`: the animations of the elements of the
/// shadow tree (the engine reads a shadow root as a scope).
pub(crate) fn shadow_root_animations(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Vec<Gc<Object>>> {
    get_animations(cx, Some(this), true)
}

/// `element.getAnimations(options)`.
pub(crate) fn element_animations(
    cx: &mut Cx<'_>,
    this: NodeId,
    options: &GetAnimationsOptions,
) -> b::Result<Vec<Gc<Object>>> {
    get_animations(cx, Some(this), options.subtree)
}

/// `element.animate(keyframes, options)`
/// (<https://drafts.csswg.org/web-animations-1/#dom-animatable-animate>).
/// The animation belongs to the document of the element.
pub(crate) fn animate(
    cx: &mut Cx<'_>,
    this: NodeId,
    keyframes: Option<Gc<Object>>,
    options: types::UnrestrictedDoubleOrKeyframeAnimationOptions,
) -> b::Result<Gc<Object>> {
    use types::UnrestrictedDoubleOrKeyframeAnimationOptions as Union;
    // The wrapper: a getter of the keyframes can move the element.
    let target = <WebState as b::Host>::wrap_node(cx.rt, 0, this)?;
    let options = match options {
        Union::KeyframeAnimationOptions(options) => options,
        Union::UnrestrictedDouble(duration) => {
            let realm = cx.realm();
            let mut options =
                types::KeyframeAnimationOptions::from_js(cx.rt, realm, Value::Undefined)?;
            options.duration = types::UnrestrictedDoubleOrDomString::UnrestrictedDouble(duration);
            options
        }
    };
    let name = options.id.clone();
    let timeline = match options.timeline {
        None => TimelineSlot::Document,
        Some(timeline) => TimelineSlot::Set(timeline.map(|t| t.object)),
    };
    let realm = crate::state::doc_realm(cx.rt)?;
    let effect = effect::create(
        cx.rt,
        Some(target),
        keyframes,
        effect::Options::from(options),
    )?;
    let data = cx.rt.alloc_host_data(effect)?;
    let effect = cx.rt.new_host_object(realm, g::KEYFRAME_EFFECT, data)?;
    b::keep(cx.rt, effect.into());
    let data = animation_data(cx.rt, Some(effect), timeline)?;
    let id = data.animation.as_ref().map_or(0, |a| a.id);
    let data = cx.rt.alloc_host_data(data)?;
    let animation = cx.rt.new_host_object(realm, g::ANIMATION, data)?;
    b::keep(cx.rt, animation.into());
    effect::associate(cx.rt, effect, Some(animation))?;
    data_mut(cx.rt, animation)?.name = name;
    // Without a timeline it stays idle (measured in Chromium 148).
    if !matches!(timeline, TimelineSlot::Set(None)) {
        command(cx.rt, animation, id, AnimationCommand::Play)?;
    }
    Ok(animation)
}

/// The data of a new animation of a script, with its record.
fn animation_data(
    rt: &mut Runtime,
    effect: Option<Gc<Object>>,
    timeline: TimelineSlot,
) -> b::Result<TargetData> {
    sweep(rt)?;
    let model = match effect {
        Some(effect) => Some(effect::model(rt, effect)?),
        None => None,
    };
    let active = !matches!(timeline, TimelineSlot::Set(None));
    let id = engine_mut(rt)?.create_animation(model, active).unwrap_or(0);
    Ok(new_data(rt, id, EffectSlot::Set(effect), timeline, None)?)
}

/// The id of the animation `this`.
fn animation_id(cx: &Cx<'_>, this: Platform) -> b::Result<u64> {
    Ok(data(cx.rt, this.object)?.id)
}

/// The state of the animation `this`; `None` once its record went.
fn info(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<AnimationInfo>> {
    let id = animation_id(cx, this)?;
    Ok(engine_mut(cx.rt)?.animation(id))
}

/// The styles that changed act on the CSS animation or transition `this` before a script reads its
/// state. As in Chrome 159 only `playState`, `pending` and `getTiming()` do this.
fn update_styles(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
    let id = animation_id(cx, this)?;
    engine_mut(cx.rt)?.update_css_animation(id);
    Ok(())
}

/// The end time of the animation `this` if its record went after its end
/// (a CSS transition, [`AnimationData::ended`]).
fn ended(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
    // The ids of the records that went since the last listing carry it.
    sweep(cx.rt)?;
    Ok(data(cx.rt, this.object)?.ended)
}

/// Runs a command on the animation `object` with the id `id`, and what
/// follows from it for the promises.
fn command(
    rt: &mut Runtime,
    object: Gc<Object>,
    id: u64,
    command: AnimationCommand,
) -> b::Result<()> {
    engine_mut(rt)?
        .animation_command(id, command)
        .map_err(exception)?;
    after_command(rt, object, id)?;
    Ok(())
}

/// [`command`] on the animation `this`.
fn command_on(cx: &mut Cx<'_>, this: Platform, change: AnimationCommand) -> b::Result<()> {
    let id = animation_id(cx, this)?;
    command(cx.rt, this.object, id, change)
}

/// The exception of a refused command, with the messages of Chromium 148.
fn exception(error: AnimationError) -> b::Exception {
    let message = match error {
        AnimationError::InfiniteEnd => {
            "Cannot finish Animation with an infinite target effect end."
        }
        AnimationError::ZeroRate => "Cannot finish Animation with a playbackRate of 0.",
        AnimationError::ReversedInfinite => {
            "Cannot play reversed Animation with infinite target effect end."
        }
        AnimationError::NoTimeline => "Cannot reverse an animation with no active timeline",
        AnimationError::Unresolved => {
            return b::Exception::type_error(
                "currentTime may not be changed from resolved to unresolved",
            );
        }
    };
    b::Exception::dom("InvalidStateError", message)
}

/// `document.timeline`: one `DocumentTimeline` per window.
pub(crate) fn document_timeline(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    if let Some(timeline) = state_mut(cx.rt)?.doc.animations.timeline {
        return Ok(timeline);
    }
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(TimelineData { origin: 0.0 })?;
    let timeline = cx.rt.new_host_object(realm, g::DOCUMENT_TIMELINE, data)?;
    state_mut(cx.rt)?.doc.animations.timeline = Some(timeline);
    Ok(timeline)
}

/// The origin time (ms) of the timeline in `slot`, 0 for null.
fn origin_of(rt: &Runtime, slot: TimelineSlot) -> VmResult<f64> {
    match slot {
        TimelineSlot::Document | TimelineSlot::Set(None) => Ok(0.0),
        TimelineSlot::Set(Some(timeline)) => {
            let handle = handle_of(rt, timeline)?;
            Ok(rt.heap().generic::<TimelineData>(handle)?.origin)
        }
    }
}

/// [`timeline_shift`] for the timeline of the animation `object`.
fn animation_shift(rt: &mut Runtime, object: Gc<Object>) -> VmResult<f64> {
    let slot = data(rt, object)?.timeline;
    Ok(timeline_shift(rt)? - origin_of(rt, slot)?)
}

/// The `timelineTime` of an event of the animation `object` for the time
/// `time` of the engine's timeline.
pub(crate) fn event_timeline_time(
    rt: &mut Runtime,
    object: Gc<Object>,
    time: Option<f64>,
) -> VmResult<Option<f64>> {
    let Some(time) = time else {
        return Ok(None);
    };
    Ok(time_value(Some(time + animation_shift(rt, object)?), false))
}

/// What a start time of the document timeline gains on the scale of
/// `document.timeline.currentTime`: the scripts' timeline time minus the
/// timeline's own time. The scripts' time is coarsened as
/// `performance.now()` is, so a start time moves with it and
/// `currentTime` stays `document.timeline.currentTime - startTime`
/// (Chromium 148, `timeline-time` of `css-animations-3c.json`).
fn timeline_shift(rt: &mut Runtime) -> VmResult<f64> {
    let Some((time, zero)) = engine_mut(rt)?.animation_timeline() else {
        return Ok(0.0);
    };
    Ok(state(rt)?.doc.clock.at(zero + time) - time)
}

/// A time for an IDL `double?`: `None` stays. A hold time (`held`: a
/// seeked or paused animation) is read unchanged (Chromium reads back
/// `2500.0004` as written); a running animation's time is rounded to
/// 1e-9 ms, which removes the float noise of `timeline - start time` but
/// keeps a time that a script set (Chromium reads back `2500.0004` from a
/// running animation too; ADR 0044 section 15).
fn time_value(time: Option<f64>, held: bool) -> Option<f64> {
    time.map(|t| {
        if held {
            t
        } else {
            swb_style::animation::round_noise(t) + 0.0
        }
    })
}

impl g::animation::AnimationImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        effect: Option<Platform>,
        timeline: Option<Option<Platform>>,
    ) -> b::Result<Gc<Object>> {
        let timeline = match timeline {
            None => TimelineSlot::Document,
            Some(timeline) => TimelineSlot::Set(timeline.map(|t| t.object)),
        };
        let effect = effect.map(|e| e.object);
        if let Some(effect) = effect {
            effect::detach(cx.rt, effect)?;
        }
        let data = animation_data(cx.rt, effect, timeline)?;
        let data = cx.rt.alloc_host_data(data)?;
        let animation = cx.new_instance::<WebState>(data)?;
        if let Some(effect) = effect {
            effect::associate(cx.rt, effect, Some(animation))?;
        }
        Ok(animation)
    }

    fn id(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(data(cx.rt, this.object)?.name.clone())
    }

    fn set_id(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        data_mut(cx.rt, this.object)?.name = value;
        Ok(())
    }

    fn effect(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        effect_of(cx, this)
    }

    /// "Set the associated effect of an animation"
    /// (<https://drafts.csswg.org/web-animations-1/#setting-the-associated-effect>).
    fn set_effect(cx: &mut Cx<'_>, this: Platform, value: Option<Platform>) -> b::Result<()> {
        let old = effect_of(cx, this)?;
        let new = value.map(|e| e.object);
        if old == new {
            return Ok(());
        }
        if let Some(old) = old {
            effect::own(cx.rt, old)?;
            effect::associate(cx.rt, old, None)?;
        }
        let model = match new {
            Some(new) => {
                effect::detach(cx.rt, new)?;
                effect::associate(cx.rt, new, Some(this.object))?;
                Some(effect::model(cx.rt, new)?)
            }
            None => None,
        };
        data_mut(cx.rt, this.object)?.effect = EffectSlot::Set(new);
        command_on(cx, this, AnimationCommand::SetEffect(model))
    }

    /// Null for an animation on a scroll timeline: there are no objects for those (ADR 0210).
    fn timeline(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        if info(cx, this)?.is_some_and(|i| i.on_scroll || i.no_timeline) {
            return Ok(None);
        }
        match data(cx.rt, this.object)?.timeline {
            TimelineSlot::Document => Ok(Some(document_timeline(cx)?)),
            TimelineSlot::Set(timeline) => Ok(timeline),
        }
    }

    /// The start time keeps its number on the new timeline.
    fn set_timeline(cx: &mut Cx<'_>, this: Platform, value: Option<Platform>) -> b::Result<()> {
        let old = data(cx.rt, this.object)?.timeline;
        let new = TimelineSlot::Set(value.map(|t| t.object));
        let on_scroll = info(cx, this)?.is_some_and(|i| i.on_scroll);
        let current = <Self as g::animation::AnimationImpl>::timeline(cx, this)?;
        if !on_scroll && current == value.map(|t| t.object) {
            return Ok(());
        }
        let shift = origin_of(cx.rt, new)? - origin_of(cx.rt, old)?;
        data_mut(cx.rt, this.object)?.timeline = new;
        let change = AnimationCommand::SetTimeline {
            active: value.is_some(),
            shift,
        };
        command_on(cx, this, change)
    }

    /// The start time on the scale of `document.timeline.currentTime`; on a scroll timeline its
    /// percentage as a number (ADR 0210: there is no `CSSUnitValue`).
    fn start_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        let info = info(cx, this)?;
        let start = info.as_ref().and_then(|i| i.start_time);
        if info.is_some_and(|i| i.on_scroll) {
            return Ok(start);
        }
        let shift = animation_shift(cx.rt, this.object)?;
        Ok(time_value(start.map(|s| s + shift), false))
    }

    fn set_start_time(cx: &mut Cx<'_>, this: Platform, value: Option<f64>) -> b::Result<()> {
        refuse_time(cx, this, value, "startTime")?;
        let shift = animation_shift(cx.rt, this.object)?;
        let start = value.map(|v| v - shift);
        command_on(cx, this, AnimationCommand::SetStartTime(start))
    }

    fn current_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        match info(cx, this)? {
            Some(i) => Ok(time_value(i.current_time, i.held)),
            None => ended(cx, this),
        }
    }

    fn set_current_time(cx: &mut Cx<'_>, this: Platform, value: Option<f64>) -> b::Result<()> {
        refuse_time(cx, this, value, "currentTime")?;
        command_on(cx, this, AnimationCommand::SetCurrentTime(value))
    }

    fn playback_rate(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        Ok(info(cx, this)?.map_or(1.0, |i| i.playback_rate))
    }

    fn set_playback_rate(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        command_on(cx, this, AnimationCommand::SetPlaybackRate(value))
    }

    fn play_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<types::AnimationPlayState> {
        update_styles(cx, this)?;
        let state = match info(cx, this)? {
            Some(i) => i.play_state,
            None if ended(cx, this)?.is_some() => AnimationPlayState::Finished,
            None => AnimationPlayState::Idle,
        };
        Ok(match state {
            AnimationPlayState::Idle => types::AnimationPlayState::Idle,
            AnimationPlayState::Running => types::AnimationPlayState::Running,
            AnimationPlayState::Paused => types::AnimationPlayState::Paused,
            AnimationPlayState::Finished => types::AnimationPlayState::Finished,
        })
    }

    fn replace_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<types::AnimationReplaceState> {
        Ok(match info(cx, this)?.map(|i| i.replace_state) {
            Some(ReplaceState::Removed) => types::AnimationReplaceState::Removed,
            Some(ReplaceState::Persisted) => types::AnimationReplaceState::Persisted,
            Some(ReplaceState::Active) | None => types::AnimationReplaceState::Active,
        })
    }

    fn pending(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        update_styles(cx, this)?;
        Ok(info(cx, this)?.is_some_and(|i| i.pending))
    }

    fn ready(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        current_promise(cx, this, Which::Ready)
    }

    fn finished(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        current_promise(cx, this, Which::Finished)
    }

    /// The current time as a part of the end time
    /// (<https://drafts.csswg.org/web-animations-2/#the-overall-progress-of-an-animation>).
    fn overall_progress(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        let no_effect = matches!(data(cx.rt, this.object)?.effect, EffectSlot::Set(None));
        let Some(info) = info(cx, this)?.filter(|_| !no_effect) else {
            return Ok(None);
        };
        let end = info.timing.end_time();
        Ok(info.current_time.map(|time| {
            if end == 0.0 {
                f64::from(u8::from(time >= 0.0))
            } else if end.is_infinite() {
                0.0
            } else {
                (time / end).clamp(0.0, 1.0)
            }
        }))
    }

    fn cancel(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let id = animation_id(cx, this)?;
        // An idle animation keeps its promises.
        let idle = info(cx, this)?.is_none_or(|i| i.play_state == AnimationPlayState::Idle);
        // Chromium decides at the call whether the event comes.
        let heard = crate::events::has_listener_for(cx.rt, this.object, &["cancel"]);
        let command = if heard {
            AnimationCommand::Cancel
        } else {
            AnimationCommand::CancelUnheard
        };
        engine_mut(cx.rt)?
            .animation_command(id, command)
            .map_err(exception)?;
        if !idle {
            cancel_promises(cx.rt, this.object, id)?;
        }
        Ok(())
    }

    /// `commitStyles()`
    /// (<https://drafts.csswg.org/web-animations-1/#dom-animation-commitstyles>).
    fn commit_styles(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let effect = effect_of(cx, this)?;
        let target = match effect {
            Some(effect) => effect::styled_target(cx.rt, effect)?,
            None => None,
        };
        let Some(target) = target.and_then(|t| t.here(cx.rt)) else {
            return Err(b::Exception::dom(
                "NoModificationAllowedError",
                "Animation not associated with a styled element",
            ));
        };
        let id = animation_id(cx, this)?;
        let Some(values) = engine_mut(cx.rt)?.committed_styles(id) else {
            return Err(b::Exception::dom(
                "InvalidStateError",
                "Target element is not rendered.",
            ));
        };
        crate::cssom::set_inline_properties(cx.rt, target, &values)
    }

    fn finish(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        // Chromium decides at the call whether the event comes.
        let heard = crate::events::has_listener_for(cx.rt, this.object, &["finish"]);
        let command = if heard {
            AnimationCommand::Finish
        } else {
            AnimationCommand::FinishUnheard
        };
        command_on(cx, this, command)
    }

    fn play(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        command_on(cx, this, AnimationCommand::Play)
    }

    fn pause(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        command_on(cx, this, AnimationCommand::Pause)
    }

    fn persist(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        command_on(cx, this, AnimationCommand::Persist)
    }

    fn reverse(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        command_on(cx, this, AnimationCommand::Reverse)
    }

    fn update_playback_rate(cx: &mut Cx<'_>, this: Platform, playback_rate: f64) -> b::Result<()> {
        command_on(
            cx,
            this,
            AnimationCommand::UpdatePlaybackRate(playback_rate),
        )
    }
}

/// An animation on a scroll timeline takes no times in ms (the message is Chrome 159's).
fn refuse_time(cx: &mut Cx<'_>, this: Platform, value: Option<f64>, member: &str) -> b::Result<()> {
    if value.is_none() || !info(cx, this)?.is_some_and(|i| i.on_scroll) {
        return Ok(());
    }
    Err(b::Exception::type_error(format!(
        "Failed to set the '{member}' property on 'Animation': Invalid {member}. Setting \
         {member} using absolute time values is not supported for progress based animations."
    )))
}

/// The effect of the animation `this`; that of a CSS animation is made at
/// the first read.
fn effect_of(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
    let (id, origin) = {
        let animation = data(cx.rt, this.object)?;
        match (animation.effect, &animation.origin) {
            (EffectSlot::Set(effect), _) => return Ok(effect),
            (EffectSlot::Unread, None) => return Ok(None),
            (EffectSlot::Unread, Some(origin)) => (animation.id, origin.clone()),
        }
    };
    let data = effect::EffectData::css(id, origin, this.object);
    let data = cx.rt.alloc_host_data(data)?;
    let realm = cx.realm();
    let effect = cx.rt.new_host_object(realm, g::KEYFRAME_EFFECT, data)?;
    data_mut(cx.rt, this.object)?.effect = EffectSlot::Set(Some(effect));
    Ok(Some(effect))
}

/// The name of the CSS animation or transition `this`: its record's, or the
/// kept one after the record went.
fn css_name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
    if let Some(info) = info(cx, this)? {
        return Ok(info.name);
    }
    let origin = &data(cx.rt, this.object)?.origin;
    Ok(origin.as_ref().map(|o| o.name.clone()).unwrap_or_default())
}

impl g::css_transition::CSSTransitionImpl for WebState {
    fn transition_property(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        css_name(cx, this)
    }
}

impl g::css_animation::CSSAnimationImpl for WebState {
    fn animation_name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        css_name(cx, this)
    }
}

impl g::animation_timeline::AnimationTimelineImpl for WebState {
    /// The time of the document timeline as `performance.now()` gives it
    /// for the same page time (so it equals the timestamp of the animation
    /// frame callbacks of the update, as in Chromium 148:
    /// `timeline-time` of `css-animations-3c.json`).
    fn current_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<f64>> {
        let origin = origin_of(cx.rt, TimelineSlot::Set(Some(this.object)))?;
        let Some((time, zero)) = engine_mut(cx.rt)?.animation_timeline() else {
            return Ok(None);
        };
        let now = state(cx.rt)?.doc.clock.at(zero + time);
        Ok(Some(now - origin))
    }

    /// Only progress-based timelines have a duration.
    fn duration(_cx: &mut Cx<'_>, _this: Platform) -> b::Result<Option<f64>> {
        Ok(None)
    }
}

impl g::document_timeline::DocumentTimelineImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        options: types::DocumentTimelineOptions,
    ) -> b::Result<Gc<Object>> {
        let origin = options.origin_time;
        let data = cx.rt.alloc_host_data(TimelineData { origin })?;
        Ok(cx.new_instance::<WebState>(data)?)
    }
}

#[cfg(test)]
mod tests {
    use super::time_value;

    #[test]
    fn a_time_that_a_script_set_reads_back_unchanged() {
        // Chromium 148 reads back `2500.0004` after `a.currentTime =
        // 2500.0004`, from a paused and from a running animation (the
        // review's probe `current-time-values`). A running animation's time
        // is `timeline - start time`, with float noise.
        let timeline = 61.0 * 1000.0 / 60.0;
        let start = timeline - 2500.0004;
        assert_eq!(time_value(Some(timeline - start), false), Some(2500.0004));
        assert_eq!(time_value(Some(2500.0004), true), Some(2500.0004));
        assert_eq!(
            time_value(Some(123.456_789_012_345), true),
            Some(123.456_789_012_345)
        );
        assert_eq!(time_value(Some(1e300), false), Some(1e300));
        assert_eq!(
            time_value(Some(timeline - (timeline - 5.0)), false),
            Some(5.0)
        );
        assert_eq!(
            time_value(Some(-0.0), false).map(f64::is_sign_negative),
            Some(false)
        );
        assert_eq!(time_value(None, false), None);
    }
}
