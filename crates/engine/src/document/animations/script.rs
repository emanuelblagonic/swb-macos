//! The animations of scripts in a document (Web Animations 1, ADR 0076):
//! the commands of scripts, the keyframes of effects,
//! `commitStyles()` and `getAnimations()` in composite order.

use std::sync::Arc;

use swb_dom::{Document, NodeId};
use swb_style::PseudoKind;
use swb_style::animation::{
    AnimationError, AnimationOwner, ParsedKeyframes, ScriptEffect, ScriptKeyframe,
    member_of_property, parse_script_keyframes,
};
use swb_web::{AnimationCommand, AnimationState, CssEffect, KeyframeInfo};

use super::super::DocumentState;

/// The animations that `getAnimations()` lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    /// Those of one element, without its pseudo-elements.
    Element(NodeId),
    /// Those of the elements in the subtree of a node, with their
    /// pseudo-elements.
    Subtree(NodeId),
    /// Those of the elements of the tree with this root.
    Tree(NodeId),
}

impl Scope {
    /// True if `owner` belongs to it. The effect of a script can have a
    /// target outside the document: it is not rendered, and no list has it
    /// (measured in Chromium 148).
    fn holds(self, dom: &Document, owner: AnimationOwner) -> bool {
        match self {
            Scope::Element(node) => owner.node == node && owner.pseudo.is_none(),
            Scope::Subtree(root) => {
                owner.node == root || dom.ancestors(owner.node).any(|n| n == root)
            }
            Scope::Tree(root) => dom.root(owner.node) == root,
        }
    }
}

impl DocumentState {
    /// The relevant animations with effects of scripts in `scope`, in
    /// composite order: the CSS animations and transitions that a script
    /// gave another target, then the animations of scripts.
    pub(super) fn script_animation_list(&self, scope: Scope) -> Vec<u64> {
        let animations = self.animations.borrow();
        if !animations.has_script_targets() {
            return Vec::new();
        }
        let time = animations.time();
        let owners: Vec<AnimationOwner> = match scope {
            Scope::Element(node) => vec![AnimationOwner { node, pseudo: None }],
            _ => animations
                .script_targets()
                .filter(|&o| scope.holds(&self.dom, o))
                .collect(),
        };
        let mut out: Vec<(bool, u64)> = owners
            .into_iter()
            .filter(|o| self.dom.is_connected(o.node))
            // `getAnimations({ subtree: true })` lists the pseudo-elements
            // that exist; that of the document lists all targets (measured in
            // Chromium 148).
            .filter(|&o| !matches!(scope, Scope::Subtree(_)) || self.has_pseudo_box(o))
            .flat_map(|owner| {
                animations
                    .script_ids_of(owner)
                    .filter_map(|id| animations.record(id))
                    .filter(move |r| r.is_scripted() || r.owner != owner)
            })
            .filter(|r| r.is_relevant(time))
            .map(|r| (r.is_scripted(), r.id))
            .collect();
        out.sort_unstable();
        out.into_iter().map(|(_, id)| id).collect()
    }

    /// False if `owner` is a pseudo-element that its element does not
    /// generate.
    fn has_pseudo_box(&self, owner: AnimationOwner) -> bool {
        let Some(kind) = owner.pseudo else {
            return true;
        };
        let styles = self.styles.as_ref();
        styles.is_some_and(|styles| styles.pseudo(owner.node, kind).is_some())
    }

    /// An idle animation for a script.
    pub(crate) fn create_animation(
        &mut self,
        effect: Option<ScriptEffect>,
        timeline: bool,
    ) -> Option<u64> {
        if self.retired {
            return None;
        }
        self.settle_animations();
        self.animations.get_mut().create_script(effect, timeline)
    }

    /// A command of a script for the animation `id`.
    pub(crate) fn animation_command(
        &mut self,
        id: u64,
        command: AnimationCommand,
    ) -> Result<(), AnimationError> {
        self.settle_animations();
        let animations = self.animations.get_mut();
        match command {
            AnimationCommand::Play => animations.play(id)?,
            AnimationCommand::Pause => animations.pause(id)?,
            AnimationCommand::Reverse => animations.reverse(id)?,
            AnimationCommand::SetCurrentTime(time) => animations.set_current_time(id, time)?,
            AnimationCommand::SetStartTime(time) => animations.set_start_time(id, time),
            AnimationCommand::SetPlaybackRate(rate) => animations.set_playback_rate(id, rate),
            AnimationCommand::UpdatePlaybackRate(rate) => {
                animations.update_playback_rate(id, rate);
            }
            AnimationCommand::SetTimeline { active, shift } => {
                animations.set_timeline(id, active, shift);
            }
            AnimationCommand::SetEffect(effect) => animations.set_effect(id, effect),
            AnimationCommand::UpdateTiming(update) => animations.update_css_timing(id, update),
            AnimationCommand::Cancel => animations.cancel(id),
            AnimationCommand::CancelUnheard => animations.cancel_unheard(id),
            AnimationCommand::Finish => animations.finish(id)?,
            AnimationCommand::FinishUnheard => animations.finish_unheard(id)?,
            AnimationCommand::Persist => animations.persist(id),
            AnimationCommand::NotifyFinished => animations.notify_finished(id),
            AnimationCommand::Track => animations.track(id),
            AnimationCommand::Forget => animations.forget(id),
        }
        Ok(())
    }

    /// What decides the promises of each animation of `ids` (`None` once
    /// gone).
    pub(crate) fn animation_states(&self, ids: &[u64]) -> Vec<Option<AnimationState>> {
        self.settle_animations();
        let animations = self.animations.borrow();
        let time = animations.time();
        ids.iter()
            .map(|&id| {
                let record = animations.record(id)?;
                Some(AnimationState {
                    play_state: record.play_state(time),
                    pending: record.pending(),
                    notified: record.finish_notified(),
                })
            })
            .collect()
    }

    /// The keyframes of a script, parsed as in a style sheet of the
    /// document.
    pub(crate) fn parse_keyframes(&self, keyframes: &[ScriptKeyframe]) -> ParsedKeyframes {
        let base = Arc::new(self.base_url.value().clone());
        let quirks = self.dom.quirks_mode == swb_dom::QuirksMode::Quirks;
        parse_script_keyframes(keyframes, Some(&base), quirks)
    }

    /// The effect of the CSS animation or transition `id`, for a script that
    /// changes it: the keyframes of its rule, or its two values.
    pub(crate) fn css_effect(&mut self, id: u64) -> Option<CssEffect> {
        let (timing, auto_duration, transition, name, easing) = {
            let animations = self.animations.borrow();
            let record = animations.record(id)?;
            let (timing, auto_duration) = record.specified_timing();
            (
                timing.clone(),
                auto_duration,
                animations.transition_keyframes(id),
                Arc::clone(&record.name),
                record.keyframe_easing.clone(),
            )
        };
        let keyframes = if let Some(frames) = transition {
            Arc::new(self.parse_keyframes(&frames).set)
        } else {
            let env = self.media_environment();
            self.stylist
                .as_ref()
                .and_then(|s| s.keyframes_in(&name, &env))
                .map(|set| Arc::new(set.with_easing(&easing)))
                .unwrap_or_default()
        };
        Some(CssEffect {
            keyframes,
            timing,
            auto_duration,
        })
    }

    /// `getKeyframes()` of the CSS transition `id`: its start and end
    /// values; `None` for another animation.
    pub(super) fn transition_keyframe_infos(&self, id: u64) -> Option<Vec<KeyframeInfo>> {
        let animations = self.animations.borrow();
        let frames = animations.transition_keyframes(id)?;
        Some(
            frames
                .into_iter()
                .map(|frame| KeyframeInfo {
                    offset: Some(frame.offset),
                    computed_offset: frame.offset,
                    easing: frame.easing.computed_text(),
                    composite: "auto",
                    values: frame
                        .values
                        .into_iter()
                        .map(|(name, value)| (member_of_property(&name), value))
                        .collect(),
                })
                .collect(),
        )
    }

    /// The computed values that `commitStyles()` of the animation `id`
    /// writes to the target's `style` attribute: those of the properties of
    /// its effect, with the effect stack up to the animation (Web Animations
    /// 1 §6.4.6,
    /// <https://drafts.csswg.org/web-animations-1/#dom-animation-commitstyles>).
    /// `None` if the target is not rendered.
    pub(crate) fn committed_styles(&mut self, id: u64) -> Option<Vec<(String, String)>> {
        let owner = self.animations.borrow().record(id)?.target()?;
        // Brings the style sheets and the marks of the animations up to date.
        self.query_element_style(owner.node)?;
        let properties = self.effect_property_names(id);
        self.animations.get_mut().begin_commit(id)?;
        let style = self.fresh_style(owner);
        self.animations.get_mut().end_commit();
        let style = style?;
        let value = |name: String| {
            let text = swb_style::cssom::resolved::committed_value(&name, &style, owner.pseudo);
            (name, text)
        };
        Some(properties.into_iter().map(value).collect())
    }

    /// The names of the properties that the effect of `id` changes.
    fn effect_property_names(&self, id: u64) -> Vec<String> {
        let names = self.animations.borrow().effect_properties(id);
        if !names.is_empty() {
            return names;
        }
        // A CSS animation: from its rule.
        let Some(name) = self
            .animations
            .borrow()
            .record(id)
            .filter(|r| r.has_css_effect())
            .map(|r| Arc::clone(&r.name))
        else {
            return Vec::new();
        };
        let env = self.media_environment();
        self.stylist
            .as_ref()
            .and_then(|s| s.keyframes_in(&name, &env))
            .map(|set| set.property_names())
            .unwrap_or_default()
    }

    /// The computed style of `owner`, from the cascade of its element and
    /// the ancestors, not from the kept styles; `None` for an element that
    /// is not rendered.
    fn fresh_style(&self, owner: AnimationOwner) -> Option<Arc<swb_style::ComputedStyle>> {
        let stylist = self.stylist.as_ref()?;
        let env = self.media_environment();
        let chain = swb_style::compute_element_styles_animated(
            &self.dom,
            stylist,
            &env,
            &self.states,
            self.base_url.value(),
            owner.node,
            &self.container_sizes,
            Some(&self.animations),
        );
        if chain
            .iter()
            .any(|(_, s)| s.display == swb_style::Display::None)
        {
            return None;
        }
        let kind: PseudoKind = match owner.pseudo {
            None => return chain.last().map(|(_, s)| Arc::clone(s)),
            Some(kind) => kind,
        };
        swb_style::compute_pseudo_element_style_animated(
            &self.dom,
            stylist,
            &env,
            &self.states,
            self.base_url.value(),
            &chain,
            kind,
            &self.container_sizes,
            Some(&self.animations),
        )
        .map(Arc::new)
    }

    /// The subtree of `root` goes to another document: its elements are no
    /// targets here any more.
    pub(crate) fn forget_animation_targets(&mut self, root: NodeId) {
        if !self.animations.get_mut().has_script_targets() {
            return;
        }
        let gone: Vec<NodeId> = self
            .animations
            .get_mut()
            .script_targets()
            .map(|o| o.node)
            .filter(|&n| n == root || self.dom.shadow_including_root(n) == root)
            .collect();
        for node in gone {
            self.animations.get_mut().forget_target(node);
        }
    }
}
