//! `AnimationEffect` and `KeyframeEffect` (Web Animations 1 §6.5 and §6.6,
//! <https://drafts.csswg.org/web-animations-1/#the-animationeffect-interface>;
//! ADR 0076).
//!
//! The effect of a CSS animation or transition reads the engine's record
//! ([`Kind::Css`]). An effect of a script ([`Kind::Script`]) has its state
//! here, and the engine gets a copy of it ([`model`]) when its animation is
//! made. Scripts cannot change an effect yet (M28 step 3b adds
//! `updateTiming()`, `setKeyframes()` and the setters; ADR 0076).
//!
//! An effect belongs to at most one animation. The target of an effect can
//! be an element of another document than the animation's: it has no effect
//! then.

use std::sync::Arc;

use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value, VmError, VmResult};
use swb_style::PseudoKind;
use swb_style::animation::{
    AnimationOwner, Composition, ComputedTiming, FillMode, PlaybackDirection, ScriptEffect, Timing,
};

use super::keyframes::{self, Keyframes};
use super::{Origin, data, handle_of, time_value};
use crate::AnimationInfo;
use crate::bindings::{self as b, Cx, Exception, NodeRef, Platform};
use crate::generated as g;
use crate::generated::types::{self, UnrestrictedDoubleOrDomString as Duration};
use crate::state::{WebState, engine_mut};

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
            Kind::Css { .. } => {}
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

/// The options of a new effect (`KeyframeAnimationOptions`, or a duration).
pub(super) struct Options {
    timing: types::EffectTiming,
    composite: types::CompositeOperation,
    pseudo: Option<String>,
}

impl From<types::KeyframeAnimationOptions> for Options {
    fn from(o: types::KeyframeAnimationOptions) -> Options {
        Options {
            timing: types::EffectTiming {
                delay: o.delay,
                direction: o.direction,
                duration: o.duration,
                easing: o.easing,
                end_delay: o.end_delay,
                fill: o.fill,
                iteration_start: o.iteration_start,
                iterations: o.iterations,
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
    options: &Options,
) -> b::Result<EffectData> {
    let pseudo = options.pseudo.as_deref().map(pseudo_text).transpose()?;
    let timing = timing_of(&options.timing)?;
    let script = Script {
        target,
        pseudo,
        composite: composition(options.composite),
        auto_fill: matches!(options.timing.fill, types::FillMode::Auto),
        auto_duration: matches!(options.timing.duration, Duration::DomString(_)),
        timing,
        keyframes: keyframes::process(rt, frames)?,
    };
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

/// Checks `timing` (the steps of "update the timing properties of an
/// animation effect" that check the values,
/// <https://drafts.csswg.org/web-animations-1/#update-the-timing-properties-of-an-animation-effect>)
/// and gives the timing for the engine, with `auto` as `none` and 0.
fn timing_of(timing: &types::EffectTiming) -> b::Result<Timing> {
    let negative = |v: f64| v.is_nan() || v < 0.0;
    if negative(timing.iteration_start) {
        return Err(Exception::type_error("iterationStart must be non-negative"));
    }
    if negative(timing.iterations) {
        return Err(Exception::type_error("iterationCount must be non-negative"));
    }
    let duration = match &timing.duration {
        Duration::DomString(text) if text == "auto" => 0.0,
        Duration::UnrestrictedDouble(v) if *v >= 0.0 => *v,
        _ => {
            return Err(Exception::type_error(
                "duration must be non-negative or auto",
            ));
        }
    };
    Ok(Timing {
        delay: timing.delay,
        end_delay: timing.end_delay,
        duration,
        iterations: timing.iterations,
        iteration_start: timing.iteration_start,
        direction: match timing.direction {
            types::PlaybackDirection::Normal => PlaybackDirection::Normal,
            types::PlaybackDirection::Reverse => PlaybackDirection::Reverse,
            types::PlaybackDirection::Alternate => PlaybackDirection::Alternate,
            types::PlaybackDirection::AlternateReverse => PlaybackDirection::AlternateReverse,
        },
        fill: match timing.fill {
            types::FillMode::None | types::FillMode::Auto => FillMode::None,
            types::FillMode::Forwards => FillMode::Forwards,
            types::FillMode::Backwards => FillMode::Backwards,
            types::FillMode::Both => FillMode::Both,
        },
        easing: keyframes::easing(&timing.easing)?,
    })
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

/// Makes `animation` the animation of the effect `object`.
pub(super) fn associate(
    rt: &mut Runtime,
    object: Gc<Object>,
    animation: Option<Gc<Object>>,
) -> VmResult<()> {
    effect_mut(rt, object)?.animation = animation;
    Ok(())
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
        let info = animation_info(cx.rt, this.object)?;
        let timing = info.map(|i| i.timing).unwrap_or_default();
        Ok(effect_timing(&timing, false, false))
    }

    fn get_computed_timing(
        cx: &mut Cx<'_>,
        this: Platform,
    ) -> b::Result<types::ComputedEffectTiming> {
        let info = animation_info(cx.rt, this.object)?;
        let model = match (&effect(cx.rt, this.object)?.kind, &info) {
            (Kind::Script(script), _) => script.timing.clone(),
            (Kind::Css { .. }, Some(info)) => info.timing.clone(),
            (Kind::Css { .. }, None) => Timing::default(),
        };
        let computed: ComputedTiming = match &info {
            Some(info) => info.computed,
            None => model.compute(None),
        };
        let timing = effect_timing(&model, false, false);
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
}

impl g::keyframe_effect::KeyframeEffectImpl for WebState {
    fn target(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let node = match &effect(cx.rt, this.object)?.kind {
            Kind::Script(script) => {
                return Ok(script.target.map_or(Value::Null, Value::Object));
            }
            Kind::Css { origin, .. } => origin.target,
        };
        Ok(<WebState as b::Host>::wrap_node(cx.rt, 0, node)?.into())
    }

    fn pseudo_element(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<String>> {
        Ok(match &effect(cx.rt, this.object)?.kind {
            Kind::Script(script) => script.pseudo.clone(),
            Kind::Css { origin, .. } => origin.pseudo.map(str::to_owned),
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
}
