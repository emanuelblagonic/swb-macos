//! `AnimationEffect` and `KeyframeEffect` (Web Animations 1 §6.5 and §6.6,
//! <https://drafts.csswg.org/web-animations-1/#the-animationeffect-interface>;
//! ADR 0076).
//!
//! The effect of a CSS animation or transition reads the engine's record
//! ([`Kind::Css`]). An effect of a script ([`Kind::Script`]) has its state
//! here, and the engine gets a copy of it ([`model`]) when it belongs to an
//! animation and after each change ([`push`]). A CSS effect becomes one of a
//! script when a script changes more than its timing, or takes it from its
//! animation ([`own`]); the `animation-*` properties do not change it any
//! more then (a departure from Chrome, where the properties that no script
//! set still apply).
//!
//! An effect belongs to at most one animation. The two can be of different
//! windows: a command for the animation runs in the animation's document,
//! and a target of another document than the animation's has no effect.

use std::sync::Arc;

use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmError, VmResult};
use swb_style::PseudoKind;
use swb_style::animation::{
    AnimationOwner, Composition, ComputedTiming, FillMode, PlaybackDirection, ScriptEffect, Timing,
    TimingUpdate,
};

use super::keyframes::{self, Keyframes};
use super::{EffectSlot, Origin, data, data_mut, handle_of, time_value};
use crate::bindings::{self as b, Cx, Exception, NodeRef, Platform};
use crate::generated as g;
use crate::generated::types::{self, UnrestrictedDoubleOrDomString as Duration};
use crate::state::{WebState, engine_mut};
use crate::{AnimationCommand, AnimationInfo};

/// The host data of a `KeyframeEffect`.
#[derive(Clone, Debug)]
pub(super) struct EffectData {
    /// The animation whose effect it is.
    animation: Option<Gc<Object>>,
    kind: Kind,
}

/// Where the state of an effect is.
#[derive(Clone, Debug)]
enum Kind {
    /// In the engine's record of a CSS animation or transition.
    Css { id: u64, origin: Origin },
    /// Here.
    Script(Box<Script>),
}

/// The state of an effect of a script.
#[derive(Clone, Debug, Default)]
struct Script {
    /// The wrapper of the target element.
    target: Option<Gc<Object>>,
    /// `pseudoElement`.
    pseudo: Option<String>,
    composite: Composition,
    /// The timing that the engine uses: `auto` is `none` and 0 here.
    timing: Timing,
    auto_fill: bool,
    auto_duration: bool,
    keyframes: Keyframes,
}

impl EffectData {
    /// The effect of the CSS animation or transition `id` with the wrapper
    /// `animation`.
    pub(super) fn css(id: u64, origin: Origin, animation: Gc<Object>) -> EffectData {
        EffectData {
            animation: Some(animation),
            kind: Kind::Css { id, origin },
        }
    }
}

impl GenericData for EffectData {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(animation) = self.animation {
            tracer.object(animation);
        }
        match &self.kind {
            Kind::Script(script) => {
                if let Some(target) = script.target {
                    tracer.object(target);
                }
            }
            Kind::Css { origin, .. } => {
                tracer.note_word(crate::reach::node_word(origin.target));
            }
        }
    }

    fn heap_size(&self) -> usize {
        let Kind::Script(script) = &self.kind else {
            return 0;
        };
        // The parsed keyframes are about as large as their texts.
        let frames = script.keyframes.infos.iter();
        let texts = frames.map(|f| {
            let values = f.values.iter().map(|(n, v)| n.len() + v.len() + 64);
            size_of_val(f) + f.easing.len() + values.sum::<usize>()
        });
        size_of::<Script>() + 2 * texts.sum::<usize>()
    }
}

/// The data of the effect `object`.
fn effect(rt: &Runtime, object: Gc<Object>) -> VmResult<&EffectData> {
    Ok(rt.heap().generic::<EffectData>(handle_of(rt, object)?)?)
}

/// The data of the effect `object`, to change.
fn effect_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut EffectData> {
    let handle = handle_of(rt, object)?;
    Ok(rt.heap_mut().generic_mut::<EffectData>(handle)?)
}

/// The options of a new effect.
pub(super) struct Options {
    timing: types::OptionalEffectTiming,
    composite: types::CompositeOperation,
    pseudo: Option<String>,
}

impl From<types::KeyframeAnimationOptions> for Options {
    fn from(o: types::KeyframeAnimationOptions) -> Options {
        Options {
            timing: types::OptionalEffectTiming {
                delay: Some(o.delay),
                direction: Some(o.direction),
                duration: Some(o.duration),
                easing: Some(o.easing),
                end_delay: Some(o.end_delay),
                fill: Some(o.fill),
                iteration_start: Some(o.iteration_start),
                iterations: Some(o.iterations),
            },
            composite: o.composite,
            pseudo: o.pseudo_element,
        }
    }
}

impl From<types::KeyframeEffectOptions> for Options {
    fn from(o: types::KeyframeEffectOptions) -> Options {
        Options {
            timing: types::OptionalEffectTiming {
                delay: Some(o.delay),
                direction: Some(o.direction),
                duration: Some(o.duration),
                easing: Some(o.easing),
                end_delay: Some(o.end_delay),
                fill: Some(o.fill),
                iteration_start: Some(o.iteration_start),
                iterations: Some(o.iterations),
            },
            composite: o.composite,
            pseudo: o.pseudo_element,
        }
    }
}

/// The data of a new effect of a script without an animation.
pub(super) fn create(
    rt: &mut Runtime,
    target: Option<Gc<Object>>,
    frames: Option<Gc<Object>>,
    options: Options,
) -> b::Result<EffectData> {
    let mut script = Script {
        target,
        pseudo: options.pseudo.as_deref().map(pseudo_text).transpose()?,
        composite: composition(options.composite),
        auto_fill: true,
        auto_duration: true,
        ..Script::default()
    };
    update(&mut script, options.timing)?;
    script.keyframes = keyframes::process(rt, frames)?;
    Ok(EffectData {
        animation: None,
        kind: Kind::Script(Box::new(script)),
    })
}

fn composition(composite: types::CompositeOperation) -> Composition {
    match composite {
        types::CompositeOperation::Replace => Composition::Replace,
        types::CompositeOperation::Add => Composition::Add,
        types::CompositeOperation::Accumulate => Composition::Accumulate,
    }
}

/// `pseudoElement` as it reads back.
fn pseudo_text(text: &str) -> b::Result<String> {
    match crate::cssom::effect_pseudo(text) {
        Some((text, _)) => Ok(text),
        None => Err(Exception::dom(
            "SyntaxError",
            format!("{text} is a syntactically invalid pseudo-element"),
        )),
    }
}

/// Checks `timing` ("update the timing properties of an animation effect",
/// <https://drafts.csswg.org/web-animations-1/#update-the-timing-properties-of-an-animation-effect>)
/// and gives the change for the engine, with `auto` as `none` and 0.
fn timing_update(timing: &types::OptionalEffectTiming) -> b::Result<TimingUpdate> {
    let negative = |v: Option<f64>| v.is_some_and(|v| v.is_nan() || v < 0.0);
    if negative(timing.iteration_start) {
        return Err(Exception::type_error("iterationStart must be non-negative"));
    }
    if negative(timing.iterations) {
        return Err(Exception::type_error("iterationCount must be non-negative"));
    }
    let duration = match &timing.duration {
        None => None,
        Some(Duration::DomString(text)) if text == "auto" => Some(0.0),
        Some(Duration::UnrestrictedDouble(v)) if *v >= 0.0 => Some(*v),
        Some(_) => {
            return Err(Exception::type_error(
                "duration must be non-negative or auto",
            ));
        }
    };
    let easing = match &timing.easing {
        Some(text) => Some(keyframes::easing(text)?),
        None => None,
    };
    Ok(TimingUpdate {
        delay: timing.delay,
        end_delay: timing.end_delay,
        duration,
        auto_duration: matches!(timing.duration, Some(Duration::DomString(_))),
        iterations: timing.iterations,
        iteration_start: timing.iteration_start,
        direction: timing.direction.map(|d| match d {
            types::PlaybackDirection::Normal => PlaybackDirection::Normal,
            types::PlaybackDirection::Reverse => PlaybackDirection::Reverse,
            types::PlaybackDirection::Alternate => PlaybackDirection::Alternate,
            types::PlaybackDirection::AlternateReverse => PlaybackDirection::AlternateReverse,
        }),
        fill: timing.fill.map(|f| match f {
            types::FillMode::None | types::FillMode::Auto => FillMode::None,
            types::FillMode::Forwards => FillMode::Forwards,
            types::FillMode::Backwards => FillMode::Backwards,
            types::FillMode::Both => FillMode::Both,
        }),
        easing,
    })
}

/// Changes the timing of an effect of a script; nothing changes on an
/// error.
fn update(script: &mut Script, timing: types::OptionalEffectTiming) -> b::Result<()> {
    timing_update(&timing)?.apply(&mut script.timing);
    if let Some(fill) = timing.fill {
        script.auto_fill = matches!(fill, types::FillMode::Auto);
    }
    if let Some(duration) = timing.duration {
        script.auto_duration = matches!(duration, Duration::DomString(_));
    }
    Ok(())
}

/// The effect of a script `object` as the engine uses it, for an animation
/// of the current document.
pub(super) fn model(rt: &mut Runtime, object: Gc<Object>) -> VmResult<ScriptEffect> {
    let Kind::Script(script) = &effect(rt, object)?.kind else {
        return Err(VmError::type_error("Illegal invocation"));
    };
    let target = script
        .target
        .and_then(|t| target_ref(rt, t))
        .and_then(|t| t.here(rt));
    let pseudo: Option<Option<PseudoKind>> = match &script.pseudo {
        None => Some(None),
        // A pseudo-element that swb does not style: no target.
        Some(text) => crate::cssom::effect_pseudo(text)
            .and_then(|(_, kind)| kind)
            .map(Some),
    };
    Ok(ScriptEffect {
        target: target
            .zip(pseudo)
            .map(|(node, pseudo)| AnimationOwner { node, pseudo }),
        keyframes: Arc::clone(&script.keyframes.set),
        composite: script.composite,
        timing: script.timing.clone(),
        auto_duration: script.auto_duration,
    })
}

/// The element of the wrapper `target` as it is now.
fn target_ref(rt: &Runtime, target: Gc<Object>) -> Option<NodeRef> {
    let (_, data) = rt.host_object(target.into())?;
    NodeRef::of(target, data)
}

/// Runs `f` in the document of the animation `animation`.
fn in_document_of<R>(
    rt: &mut Runtime,
    animation: Gc<Object>,
    f: impl FnOnce(&mut Runtime) -> b::Result<R>,
) -> b::Result<R> {
    let entered = crate::state::enter_object(rt, animation)?;
    let result = f(rt);
    crate::state::leave(rt, entered);
    result
}

/// Sends the effect of a script to its animation.
fn push(rt: &mut Runtime, object: Gc<Object>) -> b::Result<()> {
    let Some(animation) = effect(rt, object)?.animation else {
        return Ok(());
    };
    in_document_of(rt, animation, |rt| {
        let model = model(rt, object)?;
        let id = data(rt, animation)?.id;
        super::command(rt, animation, id, AnimationCommand::SetEffect(Some(model)))
    })
}

/// Makes `animation` the animation of the effect `object`.
pub(super) fn associate(
    rt: &mut Runtime,
    object: Gc<Object>,
    animation: Option<Gc<Object>>,
) -> VmResult<()> {
    effect_mut(rt, object)?.animation = animation;
    Ok(())
}

/// Takes the effect `object` from its animation, whose effect is null then.
pub(super) fn detach(rt: &mut Runtime, object: Gc<Object>) -> b::Result<()> {
    own(rt, object)?;
    let Some(animation) = effect(rt, object)?.animation else {
        return Ok(());
    };
    associate(rt, object, None)?;
    data_mut(rt, animation)?.effect = EffectSlot::Set(None);
    in_document_of(rt, animation, |rt| {
        let id = data(rt, animation)?.id;
        super::command(rt, animation, id, AnimationCommand::SetEffect(None))
    })
}

/// Makes the effect of a CSS animation or transition one of a script with
/// the same state. The engine learns of it with the next [`push`].
pub(super) fn own(rt: &mut Runtime, object: Gc<Object>) -> b::Result<()> {
    let data = effect(rt, object)?;
    let (Kind::Css { id, origin }, Some(animation)) = (data.kind.clone(), data.animation) else {
        return Ok(());
    };
    let script = in_document_of(rt, animation, |rt| {
        let engine = engine_mut(rt)?;
        let infos = engine.animation_keyframes(id).into();
        let css = engine.css_effect(id);
        let target = <WebState as b::Host>::wrap_node(rt, 0, origin.target)?;
        let auto_duration = css.as_ref().is_some_and(|c| c.auto_duration);
        let (set, timing) = css.map_or_else(Default::default, |c| (c.keyframes, c.timing));
        Ok(Script {
            target: Some(target),
            pseudo: origin.pseudo.map(str::to_owned),
            timing,
            auto_duration,
            keyframes: Keyframes { infos, set },
            ..Script::default()
        })
    })?;
    effect_mut(rt, object)?.kind = Kind::Script(Box::new(script));
    Ok(())
}

/// Changes the effect `object` of a script (or makes it one) with `f`, and
/// sends it to its animation.
fn change(
    rt: &mut Runtime,
    object: Gc<Object>,
    f: impl FnOnce(&mut Script) -> b::Result<()>,
) -> b::Result<()> {
    own(rt, object)?;
    if let Kind::Script(script) = &mut effect_mut(rt, object)?.kind {
        f(script)?;
    }
    push(rt, object)
}

/// The state of the animation of the effect `object`, if it has one.
fn animation_info(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Option<AnimationInfo>> {
    let Some(animation) = effect(rt, object)?.animation else {
        return Ok(None);
    };
    in_document_of(rt, animation, |rt| {
        let id = data(rt, animation)?.id;
        Ok(engine_mut(rt)?.animation(id))
    })
}

/// The element that `commitStyles()` changes: the target if the effect has
/// one with a `style` attribute, and no pseudo-element.
pub(super) fn styled_target(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Option<NodeRef>> {
    let target = match &effect(rt, object)?.kind {
        Kind::Css { origin, .. } if origin.pseudo.is_some() => return Ok(None),
        Kind::Css { origin, .. } => Some(<WebState as b::Host>::wrap_node(rt, 0, origin.target)?),
        Kind::Script(script) if script.pseudo.is_some() => return Ok(None),
        Kind::Script(script) => script.target,
    };
    let styled = [g::HTML_ELEMENT, g::SVG_ELEMENT];
    Ok(target
        .filter(|t| styled.iter().any(|c| rt.implements((*t).into(), *c)))
        .and_then(|t| target_ref(rt, t)))
}

/// `getTiming()` for `timing`.
fn effect_timing(timing: &Timing, auto_duration: bool, auto_fill: bool) -> types::EffectTiming {
    types::EffectTiming {
        delay: timing.delay,
        direction: match timing.direction {
            PlaybackDirection::Normal => types::PlaybackDirection::Normal,
            PlaybackDirection::Reverse => types::PlaybackDirection::Reverse,
            PlaybackDirection::Alternate => types::PlaybackDirection::Alternate,
            PlaybackDirection::AlternateReverse => types::PlaybackDirection::AlternateReverse,
        },
        duration: if auto_duration {
            Duration::DomString("auto".to_owned())
        } else {
            Duration::UnrestrictedDouble(timing.duration)
        },
        easing: match timing.easing.declared_text() {
            // Chromium 148 reads these two as functions.
            text if text.starts_with("step-") => timing.easing.computed_text(),
            text => text,
        },
        end_delay: timing.end_delay,
        fill: match timing.fill {
            _ if auto_fill => types::FillMode::Auto,
            FillMode::None => types::FillMode::None,
            FillMode::Forwards => types::FillMode::Forwards,
            FillMode::Backwards => types::FillMode::Backwards,
            FillMode::Both => types::FillMode::Both,
        },
        iteration_start: timing.iteration_start,
        iterations: timing.iterations,
    }
}

impl g::animation_effect::AnimationEffectImpl for WebState {
    fn get_timing(cx: &mut Cx<'_>, this: Platform) -> b::Result<types::EffectTiming> {
        if let Kind::Script(script) = &effect(cx.rt, this.object)?.kind {
            return Ok(effect_timing(
                &script.timing,
                script.auto_duration,
                script.auto_fill,
            ));
        }
        if let Some(animation) = effect(cx.rt, this.object)?.animation {
            in_document_of(cx.rt, animation, |rt| {
                let id = data(rt, animation)?.id;
                engine_mut(rt)?.update_css_animation(id);
                Ok(())
            })?;
        }
        let info = animation_info(cx.rt, this.object)?;
        Ok(match info {
            Some(info) => effect_timing(&info.specified, info.auto_duration, false),
            None => effect_timing(&Timing::default(), false, false),
        })
    }

    fn get_computed_timing(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<types::ComputedEffectTiming> {
        let info = animation_info(cx.rt, this.object)?;
        let model = match (&effect(cx.rt, this.object)?.kind, &info) {
            (Kind::Script(script), Some(info)) if !info.on_scroll => script.timing.clone(),
            (_, Some(info)) => info.timing.clone(),
            (Kind::Script(script), None) => script.timing.clone(),
            (Kind::Css { .. }, None) => Timing::default(),
        };
        let computed: ComputedTiming = match &info {
            Some(info) => info.computed,
            None => model.compute(None),
        };
        let mut timing = effect_timing(&model, false, false);
        // On a scroll timeline the lengths are percentages, but the delays stay as they are
        // (measured in Chrome 159).
        if let Some(info) = info.as_ref().filter(|i| i.on_scroll) {
            timing.delay = info.specified.delay;
            timing.end_delay = info.specified.end_delay;
        }
        Ok(types::ComputedEffectTiming {
            delay: timing.delay,
            direction: timing.direction,
            duration: timing.duration,
            easing: timing.easing,
            end_delay: timing.end_delay,
            fill: timing.fill,
            iteration_start: timing.iteration_start,
            iterations: timing.iterations,
            active_duration: model.active_duration(),
            current_iteration: computed.current_iteration,
            end_time: model.end_time(),
            local_time: info
                .as_ref()
                .and_then(|i| time_value(i.current_time, i.held)),
            progress: computed.progress,
        })
    }

    fn update_timing(
        cx: &mut Cx<'_>,
        this: Platform,
        timing: types::OptionalEffectTiming,
    ) -> b::Result<()> {
        let data = effect(cx.rt, this.object)?;
        let (Kind::Css { id, .. }, Some(animation)) = (&data.kind, data.animation) else {
            return change(cx.rt, this.object, |script| update(script, timing));
        };
        // The other timing properties still follow the style.
        let id = *id;
        let update = timing_update(&timing)?;
        in_document_of(cx.rt, animation, |rt| {
            super::command(rt, animation, id, AnimationCommand::UpdateTiming(update))
        })
    }
}

impl g::keyframe_effect::KeyframeEffectImpl for WebState {
    fn constructor_1(
        cx: &mut Cx<'_>,
        target: Option<NodeRef>,
        keyframes: Option<Gc<Object>>,
        options: types::UnrestrictedDoubleOrKeyframeEffectOptions,
    ) -> b::Result<Gc<Object>> {
        use types::UnrestrictedDoubleOrKeyframeEffectOptions as Union;
        let options = match options {
            Union::KeyframeEffectOptions(options) => options,
            Union::UnrestrictedDouble(duration) => {
                let realm = cx.realm();
                let mut options =
                    types::KeyframeEffectOptions::from_js(cx.rt, realm, Value::Undefined)?;
                options.duration = Duration::UnrestrictedDouble(duration);
                options
            }
        };
        let target = target.map(|t| t.object);
        let data = create(cx.rt, target, keyframes, Options::from(options))?;
        let data = cx.rt.alloc_host_data(data)?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    /// A copy without an animation.
    fn constructor_2(cx: &mut Cx<'_>, source: Platform) -> b::Result<Gc<Object>> {
        let mut data = effect(cx.rt, source.object)?.clone();
        if matches!(data.kind, Kind::Css { .. }) {
            // The copy is one of a script; the source stays as it is.
            let handle = cx.rt.alloc_host_data(data)?;
            let realm = cx.realm();
            let copy = cx.rt.new_host_object(realm, g::KEYFRAME_EFFECT, handle)?;
            b::keep(cx.rt, copy.into());
            own(cx.rt, copy)?;
            data = effect(cx.rt, copy)?.clone();
        }
        data.animation = None;
        let data: HostData = cx.rt.alloc_host_data(data)?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    fn target(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let node = match &effect(cx.rt, this.object)?.kind {
            Kind::Script(script) => {
                return Ok(script.target.map_or(Value::Null, Value::Object));
            }
            Kind::Css { origin, .. } => origin.target,
        };
        Ok(<WebState as b::Host>::wrap_node(cx.rt, 0, node)?.into())
    }

    fn set_target(cx: &mut Cx<'_>, this: Platform, value: Value) -> b::Result<()> {
        let target = match value {
            Value::Undefined | Value::Null => None,
            _ => match b::convert::node_ref(cx.rt, value, g::ELEMENT, "Element") {
                Ok(node) => Some(node.object),
                Err(_) => {
                    return Err(Exception::type_error(
                        "Failed to convert value to 'Element'.",
                    ));
                }
            },
        };
        change(cx.rt, this.object, |script| {
            script.target = target;
            Ok(())
        })
    }

    fn pseudo_element(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<String>> {
        Ok(match &effect(cx.rt, this.object)?.kind {
            Kind::Script(script) => script.pseudo.clone(),
            Kind::Css { origin, .. } => origin.pseudo.map(str::to_owned),
        })
    }

    fn set_pseudo_element(cx: &mut Cx<'_>, this: Platform, value: Option<String>) -> b::Result<()> {
        let pseudo = value.as_deref().map(pseudo_text).transpose()?;
        change(cx.rt, this.object, |script| {
            script.pseudo = pseudo;
            Ok(())
        })
    }

    fn composite(cx: &mut Cx<'_>, this: Platform) -> b::Result<types::CompositeOperation> {
        let Kind::Script(script) = &effect(cx.rt, this.object)?.kind else {
            return Ok(types::CompositeOperation::Replace);
        };
        Ok(match script.composite {
            Composition::Replace => types::CompositeOperation::Replace,
            Composition::Add => types::CompositeOperation::Add,
            Composition::Accumulate => types::CompositeOperation::Accumulate,
        })
    }

    fn set_composite(
        cx: &mut Cx<'_>,
        this: Platform,
        value: types::CompositeOperation,
    ) -> b::Result<()> {
        change(cx.rt, this.object, |script| {
            script.composite = composition(value);
            Ok(())
        })
    }

    fn get_keyframes(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<Gc<Object>>> {
        let realm = cx.realm();
        let data = effect(cx.rt, this.object)?;
        let infos = match (&data.kind, data.animation) {
            (Kind::Script(script), _) => Arc::clone(&script.keyframes.infos),
            (Kind::Css { id, .. }, Some(animation)) => {
                let id = *id;
                in_document_of(cx.rt, animation, |rt| {
                    Ok(engine_mut(rt)?.animation_keyframes(id).into())
                })?
            }
            (Kind::Css { .. }, None) => Arc::default(),
        };
        keyframes::objects(cx.rt, realm, &infos)
    }

    fn set_keyframes(
        cx: &mut Cx<'_>,
        this: Platform,
        keyframes: Option<Gc<Object>>,
    ) -> b::Result<()> {
        let keyframes = keyframes::process(cx.rt, keyframes)?;
        change(cx.rt, this.object, |script| {
            script.keyframes = keyframes;
            Ok(())
        })
    }
}
