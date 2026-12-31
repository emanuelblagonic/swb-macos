//! The animation input of the cascade (ADR 0044 section 3, M13 feature
//! 3b): the animated values of an element's CSS animations enter the
//! compute step of its cascade as computed values.
//!
//! [`input`] takes the style computed from the winning declarations (the
//! *base style*, whose values are the underlying values of the animations),
//! brings the element's animation records up to date with its
//! `animation-*` lists ([`DocumentAnimations::sync`]), and finds, for each
//! animated property, its part of the effect stack (Web Animations 1 §5.4.4,
//! <https://drafts.csswg.org/web-animations-1/#the-effect-stack>): the
//! effects with keyframes for the property and a value at their current
//! time, in composite order (the CSS animations by their place in
//! `animation-name`, then the effects of scripts), from the last one whose
//! value does not depend on the effects below it. A property
//! whose winner is an `!important` author or user-agent declaration is not
//! animated (CSS Cascade 5 §6.1: animations sit between important and
//! normal author declarations). `compute()` then runs again with the input:
//!
//! - the animated custom properties replace their winners before `var()` is
//!   substituted ([`custom_values`]), so a `width: var(--len)` follows an
//!   animated `--len`;
//! - each animated longhand takes its value at its place in the order
//!   ([`animate_longhand`]): its two keyframes are computed with the
//!   element's `ComputeContext` (so `em`, `var()` and `currentcolor` resolve
//!   as for the element), an implicit 0% or 100% keyframe takes the
//!   underlying value (that of the effect below, of the base style for the
//!   first), a keyframe with `add` or `accumulate` adds to it, and the two
//!   values are interpolated with the computed-value rules of the property.
//!
//! CSS transitions (M13 feature 5): in a style change event
//! ([`AnimationTarget::change`]), the style with the animated values is
//! the after-change style; [`transition_effects`] runs the rules of CSS
//! Transitions 1 §3 against the owner's before-change style
//! ([`DocumentAnimations::sync_transitions`]) and gives the values of the
//! running transitions, which win over the animations of their properties
//! (CSS Cascade 5 §6.1: transitions are the highest origin), but not over
//! the effects of scripts: those win over a transition of their property, as
//! in the effect stack, with the base style as the underlying value
//! (measured in Chromium 148). `compute()` then runs once more with both.

use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::{Arc, LazyLock};

use foldhash::{HashMap, HashMapExt};
use swb_css::ComponentValue;
use swb_dom::NodeId;

use super::{CascadeContext, ImportantPhase, ResolvedVariables, apply_declaration};
use crate::ComputedStyle;
use crate::animation::interpolate::{compose_custom, compose_longhand, interpolate_longhand};
use crate::animation::keyframes::{AnimatedProperty, Keyframe};
use crate::animation::records::{
    BeforeChange, TransitionEffect, TransitionTarget, TransitionValue, interpolate_slots,
};
use crate::animation::transition_properties::TransitionStyle;
use crate::animation::{
    AnimationOwner, AnimationStyle, Composition, DocumentAnimations, Easing, KeyframeSet,
};
use crate::custom::{CustomPool, CustomProperties, Registered, compute_custom_properties};
use crate::properties::compute::ComputeContext;
use crate::properties::set::LonghandSet;
use crate::properties::{CssWideKeyword, CustomDeclaration, LonghandId, PropertyDeclaration};
use crate::values::{BorderStyle, Content, Display};

/// The element or pseudo-element whose animations a cascade applies.
pub(crate) struct AnimationTarget<'t> {
    /// The document's animations.
    pub(crate) animations: &'t RefCell<DocumentAnimations>,
    /// The owner of the animations.
    pub(crate) owner: AnimationOwner,
    /// The evaluated `@media` conditions of the stylist (for the
    /// `@keyframes` rules).
    pub(crate) media: &'t [bool],
    /// True if the cascade creates, updates and cancels the owner's
    /// records; false if it only reads them.
    pub(crate) sync: bool,
    /// The style change event of this cascade, if it is one: then the
    /// owner's transitions are started, reversed and cancelled; else (an
    /// animation tick, the style of a query) they are only read.
    pub(crate) change: Option<StyleChange>,
    /// True if the owner is an element with element children, or with
    /// pseudo-elements that can have transitions (a rule for `::before`,
    /// `::after`, `::marker` or `::placeholder` sets a `transition-*`
    /// longhand): styles that inherit from its style.
    pub(crate) children: bool,
    /// The element whose style the owner inherits from (`None`: the root).
    pub(crate) parent: Option<NodeId>,
}

impl AnimationTarget<'_> {
    /// True if transitions of the owner can start from its rules in `@starting-style`: this
    /// is a style change event and it has no before-change style, or was `display: none`. The
    /// document element never has them (measured in Chrome 159).
    pub(crate) fn may_have_starting_style(&self) -> bool {
        self.change.as_ref().is_some_and(|change| {
            let before = change.before.as_ref();
            !change.is_root && before.is_none_or(|b| b.display == Display::None)
        })
    }
}

/// The style that the after-change styles of the children of `node`
/// inherit from, if it is not `node`'s style (ADR 0044 section 20).
pub(crate) fn transition_parent(
    target: &AnimationTarget<'_>,
    node: NodeId,
) -> Option<Arc<ComputedStyle>> {
    target
        .animations
        .try_borrow()
        .ok()
        .and_then(|a| a.transition_parent(node))
}

/// True if the owner of `target` keeps the style that the after-change
/// styles of its children inherit from (ADR 0044 section 20): it has
/// children ([`AnimationTarget::children`]) and a style of the document can
/// start a transition of an inherited value.
pub(crate) fn keeps_parent_style(target: &AnimationTarget<'_>) -> bool {
    target.owner.pseudo.is_none()
        && target.children
        && target
            .animations
            .try_borrow()
            .is_ok_and(|a| a.inherited_transitions_seen())
}

/// True if the kept style of the owner of `target` counts every value, not
/// only the inherited ones: a style of the document that can start a
/// transition takes a non-inherited value with `inherit`.
pub(crate) fn keeps_every_value(target: &AnimationTarget<'_>) -> bool {
    target
        .animations
        .try_borrow()
        .is_ok_and(|a| a.reset_inherited_seen())
}

/// Keeps `style` as [`transition_parent`] of the owner of `target` (`None`:
/// its own style is it).
pub(crate) fn set_transition_parent(
    target: &AnimationTarget<'_>,
    style: Option<Arc<ComputedStyle>>,
) {
    if let Ok(mut animations) = target.animations.try_borrow_mut() {
        animations.set_transition_parent(target.owner.node, style);
    }
}

/// A style change event of one element or pseudo-element (CSS Transitions
/// 1 §3, ADR 0044 section 3).
pub(crate) struct StyleChange {
    /// The before-change style: the owner's style before the event; `None`
    /// for an element that had none (inserted, coming out of `display:
    /// none`).
    pub(crate) before: Option<Arc<ComputedStyle>>,
    /// True for the document element (its fix-ups).
    pub(crate) is_root: bool,
    /// The fix-ups that the owner's style goes through.
    pub(crate) fixup: Fixup,
    /// The user's color scheme preference (for the used color scheme of
    /// the before-change and after-change styles).
    pub(crate) prefers: swb_css::ColorScheme,
}

/// Whether the style of an element or pseudo-element goes through the
/// fix-ups of [`super::apply_fixups`] (blockification, the border widths of
/// `border-style: none`): the after-change style of its transitions must
/// too.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fixup {
    /// No fix-ups (`::marker`, `::placeholder`).
    None,
    /// The fix-ups of a box.
    Box {
        /// The display of the parent box.
        parent: Option<Display>,
        /// `Some` for an element in the top layer (true) and for a `::backdrop` (false).
        top_layer: Option<bool>,
    },
}

/// One animation that has a value at its current time.
#[derive(Clone)]
pub(crate) struct Effect {
    /// The keyframes of its `@keyframes` rule.
    set: Arc<KeyframeSet>,
    /// The iteration progress.
    progress: f64,
    /// The before flag of the easing.
    before: bool,
    /// The `animation-timing-function`: the default keyframe easing.
    easing: Easing,
    /// The composite operation of the keyframes that have none.
    composite: Composition,
    /// True if a script made the effect.
    scripted: bool,
}

/// One entry of the effect stack of a property: (property, effect,
/// property index in the effect's keyframe set).
type StackEntry<P> = (P, usize, usize);

/// The animated properties of an element and the effects of each.
pub(crate) struct AnimationInput {
    /// The style without the animations: the underlying values.
    base: Arc<ComputedStyle>,
    effects: Vec<Effect>,
    /// The effect stacks of the animated longhands, sorted by longhand; the
    /// entries of one longhand in composite order.
    longhands: Vec<StackEntry<LonghandId>>,
    /// The animated longhands as a set.
    pub(crate) set: LonghandSet,
    /// The effect stacks of the animated custom properties, sorted by name.
    custom: Vec<StackEntry<Arc<str>>>,
    /// The values of the running transitions: they win over the
    /// animations.
    transitions: Vec<TransitionEffect>,
    /// The transitioning longhands: (longhand, index in `transitions`),
    /// sorted by longhand.
    transition_longhands: Vec<(LonghandId, usize)>,
}

impl AnimationInput {
    /// An input with no animation: only the transitions that
    /// [`AnimationInput::add_transitions`] adds, over the after-change
    /// style `base`.
    pub(crate) fn transitions_only(base: Arc<ComputedStyle>) -> AnimationInput {
        AnimationInput {
            base,
            effects: Vec::new(),
            longhands: Vec::new(),
            set: LonghandSet::new(),
            custom: Vec::new(),
            transitions: Vec::new(),
            transition_longhands: Vec::new(),
        }
    }

    /// Adds the values of the running transitions (a later one of a
    /// property wins).
    pub(crate) fn add_transitions(&mut self, effects: Vec<TransitionEffect>) {
        let mut longhands: HashMap<LonghandId, usize> = HashMap::new();
        for (i, effect) in effects.iter().enumerate() {
            if let TransitionTarget::Longhand(id) = effect.target {
                longhands.insert(id, i);
                self.set.insert(id);
            }
        }
        let mut longhands: Vec<(LonghandId, usize)> = longhands.into_iter().collect();
        longhands.sort_by_key(|&(id, _)| id as usize);
        self.transition_longhands = longhands;
        self.transitions = effects;
    }

    /// True if an animation drives the longhand `id` now.
    fn animates(&self, id: LonghandId) -> bool {
        !self.longhand(id).is_empty()
    }

    /// True if an effect of a script is in the effect stack `stack`.
    fn has_script<P>(&self, stack: &[StackEntry<P>]) -> bool {
        stack
            .iter()
            .any(|&(_, effect, _)| self.effects.get(effect).is_some_and(|e| e.scripted))
    }

    /// The style without the animations.
    pub(crate) fn base(&self) -> &Arc<ComputedStyle> {
        &self.base
    }

    /// The input without the effects of scripts (`None`: nothing is left);
    /// `important` is that of [`input`].
    pub(crate) fn without_scripts(
        &self,
        important: &ImportantPhase<'_, '_>,
    ) -> Option<AnimationInput> {
        let effects: Vec<Effect> = self
            .effects
            .iter()
            .filter(|e| !e.scripted)
            .cloned()
            .collect();
        if effects.is_empty() {
            return None;
        }
        stacks(effects, Arc::clone(&self.base), important)
    }

    /// The properties that the effects of scripts drive; `None` if there
    /// are none.
    pub(crate) fn scripted_properties(&self) -> Option<(LonghandSet, Vec<Arc<str>>)> {
        let scripted = |effect: usize| self.effects.get(effect).is_some_and(|e| e.scripted);
        let mut longhands = LonghandSet::new();
        let mut any = false;
        for &(id, effect, _) in &self.longhands {
            if scripted(effect) {
                longhands.insert(id);
                any = true;
            }
        }
        // Sorted by name, as the stacks are.
        let mut custom: Vec<Arc<str>> = self
            .custom
            .iter()
            .filter(|&&(_, effect, _)| scripted(effect))
            .map(|(name, _, _)| Arc::clone(name))
            .collect();
        custom.dedup();
        (any || !custom.is_empty()).then_some((longhands, custom))
    }

    /// The transition of the longhand `id`, if one runs.
    fn transition(&self, id: LonghandId) -> Option<&TransitionEffect> {
        let at = self
            .transition_longhands
            .binary_search_by_key(&(id as usize), |&(l, _)| l as usize)
            .ok()?;
        let &(_, effect) = self.transition_longhands.get(at)?;
        self.transitions.get(effect)
    }

    /// The effect stack of the longhand `id`, empty if it is not animated.
    fn longhand(&self, id: LonghandId) -> &[StackEntry<LonghandId>] {
        if !self.set.contains(id) {
            return &[];
        }
        let index = id as usize;
        let start = self
            .longhands
            .partition_point(|&(l, _, _)| (l as usize) < index);
        let rest = self.longhands.get(start..).unwrap_or_default();
        // A stack has one entry in most cases: scan instead of a second search.
        let len = rest
            .iter()
            .take_while(|&&(l, _, _)| l as usize == index)
            .count();
        rest.get(..len).unwrap_or_default()
    }
}

/// Drops the entries of each effect stack that cannot show: those below the
/// last effect whose value does not depend on the underlying one. `entries`
/// is in composite order; the result is sorted by `order`, each stack in
/// composite order.
fn visible_stacks<P: Clone + PartialEq, K: Ord>(
    mut entries: Vec<StackEntry<P>>,
    effects: &[Effect],
    order: impl Fn(&P) -> K,
) -> Vec<StackEntry<P>> {
    // Fast path (CSS animations only, in practice): each property occurs
    // once and the entries are in order already, so no stack has an entry
    // to drop and nothing to sort.
    if entries
        .windows(2)
        .all(|w| matches!((w.first(), w.get(1)), (Some(a), Some(b)) if order(&a.0) < order(&b.0)))
    {
        return entries;
    }
    // Stable: the composite order stays within a property.
    entries.sort_by_key(|(property, _, _)| order(property));
    let opaque = |&(_, effect, property): &StackEntry<P>| {
        effects.get(effect).is_some_and(|e| {
            e.set
                .properties
                .get(property)
                .is_some_and(|list| !list.uses_underlying(e.composite))
        })
    };
    let mut out: Vec<StackEntry<P>> = Vec::with_capacity(entries.len());
    // The start of the stack of the current property in `out`.
    let mut start = 0;
    for entry in entries {
        if out.last().is_some_and(|(p, _, _)| *p != entry.0) {
            start = out.len();
        }
        if out.len() > start && opaque(&entry) {
            out.truncate(start);
        }
        out.push(entry);
    }
    out
}

/// True if a pseudo-element with the style `style` has a box (and so
/// animations): `::before` and `::after` need a `content`.
fn pseudo_exists(owner: AnimationOwner, style: &ComputedStyle) -> bool {
    use crate::style_map::PseudoKind;
    match owner.pseudo {
        None => true,
        Some(PseudoKind::Before | PseudoKind::After) => {
            style.display != Display::None
                && !matches!(style.content, Content::Normal | Content::None)
        }
        Some(_) => style.display != Display::None,
    }
}

/// True if `target` with the base style `base` can have animations or
/// transitions: it has an animation name, a transition to start (in a
/// style change event) or records (the common case, none, costs one look
/// at the style, and at the index only in a document with animations).
pub(crate) fn may_animate(target: &AnimationTarget<'_>, base: &ComputedStyle) -> bool {
    if target.sync && AnimationStyle::has_names(base) {
        return true;
    }
    if TransitionStyle::may_transition(base) {
        if let Ok(mut animations) = target.animations.try_borrow_mut() {
            animations.see_transitions(
                || TransitionStyle::may_transition_inherited(base),
                base.inherits_reset,
            );
        }
        if target.change.is_some() {
            return true;
        }
    }
    target.animations.try_borrow().is_ok_and(|animations| {
        // A style change event ends the set of completed transitions,
        // whatever its after-change style is (the records of a completed
        // transition may be gone).
        (target.change.is_some() && animations.has_completed(target.owner))
            || animations.has_script_effects(target.owner)
            || (!animations.is_empty()
                && (!animations.ids_of(target.owner).is_empty()
                    || animations.has_transitions(target.owner)))
    })
}

/// The transitions of `target` with the after-change style `after`: in a
/// style change event, the rules of CSS Transitions 1 §3 run first
/// ([`DocumentAnimations::sync_transitions`]); then the values of its
/// running transitions now. `input` holds the animations of the element:
/// the properties they drive start no transition. The effects of scripts are
/// in neither style of the event ([`ComputedStyle::unscripted`]), and a
/// property that one drove before the event starts no transition either:
/// `cancel()` shows the value of the style at once (measured in Chromium 148).
/// A pseudo-element without a box has no transitions. An element without
/// running transitions whose after-change style equals its before-change
/// style has nothing to do: it costs one comparison and no allocation.
/// `starting` is the style of the rules in `@starting-style`, for an element
/// without a before-change style.
pub(crate) fn transition_effects(
    target: &AnimationTarget<'_>,
    after: &ComputedStyle,
    starting: Option<&ComputedStyle>,
    input: Option<&AnimationInput>,
) -> Vec<TransitionEffect> {
    let Ok(mut animations) = target.animations.try_borrow_mut() else {
        return Vec::new();
    };
    if starting.is_some() {
        // An element without a style before has no value from older transitions, and in a
        // container pass none from those that the first pass started.
        animations.forget_completed(target.owner);
        animations.cancel_transitions(target.owner, None);
    }
    let running = animations.has_transitions(target.owner);
    if let Some(change) = &target.change
        && pseudo_exists(target.owner, after)
        && (change.before.is_some() || starting.is_some() || running)
    {
        // The before-change style went through the fix-ups of the element
        // (blockification, the border widths of `border-style: none`); the
        // after-change style must too, or their changes would show where
        // there are none.
        let fix = |style: &ComputedStyle| match change.fixup {
            Fixup::Box { parent, top_layer } if change.before.is_some() || starting.is_some() => {
                let mut style = style.clone();
                if let Some(element) = top_layer {
                    super::top_layer_fixup(&mut style, element);
                }
                super::apply_fixups(&mut style, change.is_root, parent);
                Some(style)
            }
            _ => None,
        };
        let starting = starting.map(|s| {
            let mut fixed = fix(s).unwrap_or_else(|| s.clone());
            // The style of a border has no part in the change: `border-style: none` in the
            // starting style alone does not animate the width (measured in Chrome 159).
            let width = |own: f32, style: BorderStyle| {
                if style.has_no_width() { 0.0 } else { own }
            };
            fixed.border_top_width = width(s.border_top_width, after.border_top_style);
            fixed.border_right_width = width(s.border_right_width, after.border_right_style);
            fixed.border_bottom_width = width(s.border_bottom_width, after.border_bottom_style);
            fixed.border_left_width = width(s.border_left_width, after.border_left_style);
            fixed
        });
        let starting = starting.map(Arc::new);
        let change_before = starting.as_ref().or(change.before.as_ref());
        let fixed = fix(after);
        let after = fixed.as_ref().unwrap_or(after);
        let unscripted = change_before.and_then(|before| before.unscripted.as_deref());
        let fixed_before = unscripted.and_then(|u| fix(&u.style));
        let before = fixed_before
            .as_ref()
            .or(unscripted.map(|u| &*u.style))
            .or(change_before.map(|b| &**b));
        // The value before the change of a property with a completed transition is not in the
        // before-change style.
        let completed = animations.has_completed(target.owner);
        if !running && !completed && before.is_some_and(|before| before == after) {
            animations.forget_completed(target.owner);
            return Vec::new();
        }
        let animated = |t: &TransitionTarget| match t {
            TransitionTarget::Longhand(id) => {
                input.is_some_and(|i| i.animates(*id))
                    || unscripted.is_some_and(|u| u.longhands.contains(*id))
            }
            TransitionTarget::Custom(name) => {
                input.is_some_and(|i| i.custom.iter().any(|(n, _, _)| n == name))
                    || unscripted.is_some_and(|u| u.custom.contains(name))
            }
        };
        let before = change_before
            .zip(before)
            .map(|(key, style)| BeforeChange { key, style });
        animations.sync_transitions(
            target.owner,
            before,
            after,
            target.children,
            change.prefers,
            &animated,
        );
    } else if target.change.is_some() {
        animations.forget_completed(target.owner);
    }
    if !animations.has_transitions(target.owner) {
        return Vec::new();
    }
    animations.transition_effects(target.owner)
}

/// The effects of the animations of `target` that have a value now, in
/// composite order: with `target.sync`, after its records were brought up
/// to date with the base style `base`.
fn effects(
    cx: &CascadeContext<'_>,
    target: &AnimationTarget<'_>,
    base: &ComputedStyle,
) -> Vec<Effect> {
    let stylist = cx.stylist;
    let mut lookup = |name: &str| stylist.keyframes(name, target.media, &cx.layer_ranks);
    let Ok(mut animations) = target.animations.try_borrow_mut() else {
        return Vec::new();
    };
    let list: Vec<_> = if target.sync {
        let exists = pseudo_exists(target.owner, base);
        let before = target.change.as_ref().and_then(|c| c.before.as_ref());
        let was_shown = before.is_some_and(|b| b.display != Display::None);
        let list = animations.sync(target.owner, base, exists, was_shown, &mut lookup);
        if !target.children {
            animations.note_no_dependents(target.owner);
        }
        list
    } else {
        let ids = animations.ids_of(target.owner).to_vec();
        ids.into_iter()
            .filter_map(|id| {
                let record = animations.record(id)?;
                Some((id, lookup(&record.name)?))
            })
            .collect()
    };
    let mut effects: Vec<Effect> = list
        .into_iter()
        .filter_map(|(id, set)| {
            let record = animations.record(id)?;
            // The effect of a script is in the stack of its target.
            if !record.has_css_effect() {
                return None;
            }
            let timing = animations.cascade_timing(id)?;
            let progress = timing.progress?;
            Some(Effect {
                set: record.keyframes_at(set, progress),
                progress,
                before: record.timing.keyframe_before_flag(&timing),
                easing: record.keyframe_easing.clone(),
                composite: Composition::Replace,
                scripted: false,
            })
        })
        .collect();
    if animations.has_script_effects(target.owner) {
        script_effects(&mut animations, target.owner, base, &mut effects);
    }
    effects
}

/// Adds the effects of scripts on `owner` that have a value now to
/// `effects`, in composite order.
fn script_effects(
    animations: &mut DocumentAnimations,
    owner: AnimationOwner,
    base: &ComputedStyle,
    effects: &mut Vec<Effect>,
) {
    for id in animations.cascade_script_ids(owner) {
        animations.note_script_style(id, base);
        let (Some(record), Some(timing)) = (animations.record(id), animations.cascade_timing(id))
        else {
            continue;
        };
        let (Some((set, composite)), Some(progress)) = (record.script_keyframes(), timing.progress)
        else {
            continue;
        };
        effects.push(Effect {
            set: Arc::clone(set),
            progress,
            before: record.timing.keyframe_before_flag(&timing),
            easing: Easing::Linear,
            composite,
            scripted: true,
        });
    }
}

/// The animation input of `target` for its base style `base`; `None` if no
/// animation has a value for a property now.
pub(crate) fn input(
    cx: &CascadeContext<'_>,
    target: &AnimationTarget<'_>,
    base: &ComputedStyle,
    important: &ImportantPhase<'_, '_>,
) -> Option<AnimationInput> {
    let effects = effects(cx, target, base);
    if effects.is_empty() {
        return None;
    }
    stacks(effects, Arc::new(base.clone()), important)
}

/// The input of the effects `effects` (in composite order) over the base
/// style `base`; `None` if none of them drives a property.
fn stacks(
    effects: Vec<Effect>,
    base: Arc<ComputedStyle>,
    important: &ImportantPhase<'_, '_>,
) -> Option<AnimationInput> {
    let important = important.collect();
    let mut longhands: Vec<StackEntry<LonghandId>> = Vec::new();
    let mut custom: Vec<StackEntry<Arc<str>>> = Vec::new();
    for (e, effect) in effects.iter().enumerate() {
        for (p, list) in effect.set.properties.iter().enumerate() {
            match &list.property {
                AnimatedProperty::Longhand(id) => {
                    if !important.longhands.contains(*id) {
                        longhands.push((*id, e, p));
                    }
                }
                AnimatedProperty::Custom(name) => {
                    if !important.custom.iter().any(|n| *n == &**name) {
                        custom.push((Arc::clone(name), e, p));
                    }
                }
            }
        }
    }
    if longhands.is_empty() && custom.is_empty() {
        return None;
    }
    let longhands = visible_stacks(longhands, &effects, |&id| id as usize);
    let custom = visible_stacks(custom, &effects, Arc::clone);
    let mut set = LonghandSet::new();
    for &(id, _, _) in &longhands {
        set.insert(id);
    }
    Some(AnimationInput {
        base,
        effects,
        longhands,
        set,
        custom,
        transitions: Vec::new(),
        transition_longhands: Vec::new(),
    })
}

/// The value of the custom property `name` at the keyframe `keyframe` of
/// `effect` over the value `under` of the stack below (which is the value
/// of an implicit keyframe). `map` has the registrations, `registered` and
/// `pool` compute the value.
fn custom_keyframe_value(
    (name, keyframe): (&Arc<str>, Option<&Keyframe>),
    under: Option<&Arc<[ComponentValue]>>,
    effect: &Effect,
    base: &ComputedStyle,
    (map, registered, pool): (&CustomProperties, Option<Registered<'_>>, &CustomPool),
) -> Option<Arc<[ComponentValue]>> {
    let Some(keyframe) = keyframe else {
        return under.cloned();
    };
    let PropertyDeclaration::Custom(_, declaration) = &keyframe.declaration else {
        return None;
    };
    let parent = base.custom_properties.as_ref();
    let own = compute_custom_properties(parent, &[(name, declaration)], registered, pool)
        .and_then(|m| m.get(name).cloned());
    if keyframe.composite.unwrap_or(effect.composite) == Composition::Replace {
        return own;
    }
    match (under, &own) {
        (Some(under), Some(v)) => compose_custom(map, name, under, v, base.color).or(own),
        _ => own,
    }
}

/// The animated values of the custom properties of `input`, as
/// declarations that replace their winners: each keyframe value is
/// computed against the base style's custom properties (`var()`
/// substituted, a registered property computed by its syntax), then the
/// two are interpolated ([`crate::animation::interpolate_custom`], with the
/// base style's `color` for `currentcolor`).
pub(crate) fn custom_values(
    input: &AnimationInput,
    registered: Option<Registered<'_>>,
) -> Vec<(Arc<str>, CustomDeclaration)> {
    if input.custom.is_empty()
        && !input
            .transitions
            .iter()
            .any(|t| matches!(t.target, TransitionTarget::Custom(_)))
    {
        return Vec::new();
    }
    let base = input.base.custom_properties.as_ref();
    let blank;
    let map: &CustomProperties = if let Some(map) = base {
        map
    } else {
        blank = CustomProperties::new(registered.map(|r| r.registry));
        &blank
    };
    // The keyframe values of registered properties take the element's font
    // size and line height (`em`, `lh`).
    let lengths = registered.map(|r| {
        let mut lengths = *r.lengths;
        lengths.font_size = input.base.font_size;
        lengths.line_height = input.base.line_height_px();
        lengths
    });
    let registered = match (registered, lengths.as_ref()) {
        (Some(r), Some(lengths)) => Some(Registered { lengths, ..r }),
        _ => None,
    };
    let pool = CustomPool::default();
    let mut out: Vec<(Arc<str>, CustomDeclaration)> = Vec::with_capacity(input.custom.len());
    let mut stacks = input.custom.chunk_by(|a, b| a.0 == b.0);
    for stack in &mut stacks {
        let Some((name, _, _)) = stack.first() else {
            continue;
        };
        let mut value = map.get(name).cloned();
        for &(_, e, p) in stack {
            let Some(effect) = input.effects.get(e) else {
                continue;
            };
            let Some(interval) =
                effect
                    .set
                    .interval(p, effect.progress, &effect.easing, effect.before)
            else {
                continue;
            };
            let value_of = |k| {
                let context = (map, registered, &pool);
                custom_keyframe_value((name, k), value.as_ref(), effect, &input.base, context)
            };
            let from = value_of(interval.from);
            let to = value_of(interval.to);
            value = crate::animation::interpolate_custom(
                map,
                name,
                from.as_ref(),
                to.as_ref(),
                input.base.color,
                interval.progress,
            );
        }
        let declaration = match value {
            Some(tokens) => CustomDeclaration::Value(tokens),
            None => CustomDeclaration::CssWide(CssWideKeyword::Initial),
        };
        out.push((Arc::clone(name), declaration));
    }
    // The transitions of custom properties win over their CSS animations.
    for effect in &input.transitions {
        let TransitionTarget::Custom(name) = &effect.target else {
            continue;
        };
        let start = input.custom.partition_point(|(n, _, _)| n < name);
        let rest = input.custom.get(start..).unwrap_or_default();
        let len = rest.partition_point(|(n, _, _)| n == name);
        if input.has_script(rest.get(..len).unwrap_or_default()) {
            continue;
        }
        let value = crate::animation::interpolate_custom(
            map,
            name,
            effect.from.tokens(),
            effect.to.tokens(),
            input.base.color,
            effect.progress,
        );
        let declaration = match value {
            Some(tokens) => CustomDeclaration::Value(tokens),
            None => CustomDeclaration::CssWide(CssWideKeyword::Initial),
        };
        out.retain(|(n, _)| n != name);
        out.push((Arc::clone(name), declaration));
    }
    out
}

/// The winning custom declarations with the animated values of `values`
/// in place of their winners (and added where a property has none).
pub(crate) fn with_custom_values<'a>(
    winners: &'a [(&'a Arc<str>, &'a CustomDeclaration)],
    values: &'a [(Arc<str>, CustomDeclaration)],
) -> Cow<'a, [(&'a Arc<str>, &'a CustomDeclaration)]> {
    if values.is_empty() {
        return Cow::Borrowed(winners);
    }
    let mut list: Vec<(&Arc<str>, &CustomDeclaration)> = winners
        .iter()
        .copied()
        .filter(|(name, _)| !values.iter().any(|(n, _)| n == *name))
        .collect();
    list.extend(values.iter().map(|(name, value)| (name, value)));
    Cow::Owned(list)
}

/// Sets the animated value of the longhand `id` in `style`, if `input`
/// animates it: that of its transition, or of its effect stack from the
/// bottom to the top, each effect over the value of the one below.
pub(crate) fn animate_longhand(
    cx: &CascadeContext<'_>,
    input: &AnimationInput,
    id: LonghandId,
    ccx: &ComputeContext<'_>,
    style: &mut ComputedStyle,
    resolved: &mut ResolvedVariables,
) {
    let stack = input.longhand(id);
    if let Some(transition) = input.transition(id)
        && !input.has_script(stack)
    {
        if let (TransitionValue::Longhand(from), TransitionValue::Longhand(to)) =
            (&transition.from, &transition.to)
        {
            interpolate_slots(id, from, to, transition.progress, style);
        }
        return;
    }
    // The value of the effects so far, once there is one.
    let mut under: Option<ComputedStyle> = None;
    let mut rest = stack.iter().peekable();
    while let Some(&(_, effect, property)) = rest.next() {
        let Some(effect) = input.effects.get(effect) else {
            continue;
        };
        let below = under.as_ref().unwrap_or(&input.base);
        apply_effect(cx, effect, property, (id, below), ccx, style, resolved);
        if rest.peek().is_some() {
            under = Some(style.clone());
        }
    }
}

/// Sets the value of the longhand `id` of `effect` in `style`: the two
/// keyframes around the effect's progress, computed with the element's
/// context `ccx` and composed with the underlying value of `below` (the
/// implicit 0% and 100% keyframes are the underlying value), interpolated
/// at the eased progress.
fn apply_effect(
    cx: &CascadeContext<'_>,
    effect: &Effect,
    property: usize,
    (id, below): (LonghandId, &ComputedStyle),
    ccx: &ComputeContext<'_>,
    style: &mut ComputedStyle,
    resolved: &mut ResolvedVariables,
) {
    let Some(interval) =
        effect
            .set
            .interval(property, effect.progress, &effect.easing, effect.before)
    else {
        return;
    };
    let mut value_of = |k: Option<&Keyframe>| {
        let mut s = style.clone();
        let Some(k) = k else {
            id.copy_value(below, &mut s);
            return s;
        };
        apply_declaration(id, &k.declaration, ccx, &mut s, &cx.initial, resolved);
        let composite = k.composite.unwrap_or(effect.composite);
        if composite != Composition::Replace {
            let mut sum = s.clone();
            if compose_longhand(id, composite, below, &s, &mut sum) {
                return sum;
            }
        }
        s
    };
    let from = value_of(interval.from);
    let same = match (interval.from, interval.to) {
        (Some(a), Some(b)) => std::ptr::eq(a, b),
        (None, None) => interval.progress == 0.0,
        _ => false,
    };
    let to = if same {
        from.clone()
    } else {
        value_of(interval.to)
    };
    interpolate_longhand(id, &from, &to, interval.progress, style);
}

/// The `animation-*` and `transition-*` longhands.
static ANIMATION_LONGHANDS: LazyLock<Vec<LonghandId>> = LazyLock::new(|| {
    LonghandId::ALL
        .iter()
        .copied()
        .filter(|id| id.is_animation_or_transition())
        .collect()
});

/// `--animations off` (ADR 0044 section 10): the `animation-*` and
/// `transition-*` longhands compute to their initial values, as if
/// `animation: none !important; transition: none !important` applied to
/// every element and pseudo-element at the highest author precedence.
pub(crate) fn reset_animation_properties(style: &mut ComputedStyle, initial: &ComputedStyle) {
    // Both groups are initial while their shared records are absent.
    if style.animations.is_none() && style.transitions.is_none() {
        return;
    }
    for &id in ANIMATION_LONGHANDS.iter() {
        id.copy_value(initial, style);
    }
}
