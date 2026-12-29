# ADR 0076: The Web Animations API

- Status: accepted (M28 step 3a: the model and `Element.animate()`)
- Date: 2026-12-29
- Amends: ADR 0044 (section 7, "Out of scope, and how it fails"; section 11, the record limit)
- Applies to: `crates/style/src/animation/` (`records.rs`, `records/script.rs`,
  `records/playback.rs`, `records/transitions.rs`, `script_keyframes.rs`, `keyframes.rs`,
  `timing.rs`, `interpolate/`), `crates/style/src/cascade/animated.rs`,
  `crates/style/src/cascade/transition_styles.rs`, `crates/engine/src/document/animations.rs`,
  `crates/engine/src/document/animations/script.rs`, `crates/web/idl/web-animations.idl`,
  `crates/web/src/animations.rs`, `crates/web/src/animations/` (`effect.rs`, `keyframes.rs`,
  `promises.rs`)
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `0f84f148` as at
  `71049cec` (its ADR 0044 section 24), cut to the parts of step 3a. The values are those of
  Chromium 148 on Linux.

## Context

[Web Animations 1](https://drafts.csswg.org/web-animations-1/) lets scripts make animations:
`Element.animate()`, and the constructors of `Animation` and `KeyframeEffect`. Motion libraries
and many sites call `animate()`; stripe.com replaced itself with an error page without it (the
fork's reason). swb had, since M13 (ADR 0044), the CSS animations and transitions with a part
of `Animation` and `KeyframeEffect` for them, and no `animate()`.

The values below come from the probe file `tools/probes/web-animations.json`: the fork's 55
cases (`crates/engine/tests/script_animations/{errors,keyframes,playback,stack,transitions}.js`)
and 19 cases of step 3a (`animate.js`), each a `test()` in `page.html`, run in Chromium 148
(three equal runs). Chromium 148 gives the values that the fork measured in Chrome 159 for all
55 cases. `crates/engine/tests/script_animations.rs` checks every row.

Step 3 has two parts. Step 3a (this decision) builds the model and `animate()`. Step 3b adds
the rest of the interface (section 8).

## Decision

### 1. The animations of scripts are records

An animation that `animate()` makes is an `AnimationRecord` of the same `DocumentAnimations` as
the CSS animations and transitions (`records/script.rs`). So it shares the timeline, the
catch-up of ADR 0044 section 2, the visibility rule and the frame scheduling of section 8, and
the composited layers of `opacity` and `transform`: an animation of a script costs what a CSS
animation costs.

A record of a script has no owning element: its effect (`ScriptEffect`) names the target (an
element, or an element and a pseudo-element). The record has an `EffectSource`: the `@keyframes`
rule (`Css`), the keyframes of a script (`Script`), or none. It has a playback rate and a
pending playback rate (`records/playback.rs`): the procedures of Web Animations 1 §4.4 (play,
pause, finish, cancel, set the current time, set the start time, set the playback rate) run on
the start time, the hold time, the pending task and the rates. Times that a script gives are
made finite and at most 1e300 ms, so no sum of times is NaN. The current time of an animation
past its end is the later of the end and the time of the last update or seek ("update an
animation's finished state" without a stored hold time).

A CSS animation or transition that a script moves to another phase (`finish()`, a seek) asks
for the next update: the events of the change come from that update (ADR 0044 section 8 gave
such a record no next time, so its `animationend` or `transitionend` waited for an update with
another reason).

### 2. Rest

A record of a script that is idle, or finished without a fill, changes no output and needs no
time. It leaves the map that each update visits and waits in `resting` until a command wakes
it; the bindings let go of its object (`take_rested`). When the collector frees the object of
an animation of a script, its record goes and gives its room back (the drop of the wrapper's
data puts the id on a list that the bindings read at the next call). So an idle page runs no
update, and a page that made many short animations pays nothing after their ends.

An animation with a fill or without an end never rests. Its record stays while the page lives
or until the collector frees its object; step 3b adds a search for those whose target is out of
the document and that nothing can observe.

### 3. The effect stack

Each animated property of an element has the list of its effects in composite order (Web
Animations 1 §5.4.2): the CSS transitions, the CSS animations, then the animations of scripts in
the order of their creation (`cascade/animated.rs`). The walk goes up from the base value: an
effect that replaces makes the entries under it needless; `add` and `accumulate` (`Blend::Sum`
in `animation/interpolate`) compose the keyframe value with the value below; an implicit keyframe
(no value at offset 0 or 1) takes the value below. `!important` declarations win over the
effects of scripts. A running transition is under an effect of a script.

This corrects a case of CSS animations: of two animations of one property, the upper one with an
implicit keyframe now starts from the value of the lower one (the probe row `animate: two CSS
animations with an implicit keyframe`: 0.2, 0.475, 0.7, 0.8 at 0, 250, 500 and 1000 ms; swb gave
the interpolation from the base value before).

### 4. Keyframes

`animate(keyframes, options)` reads both forms of Web Animations 1 §6.6.3 (`web/src/animations/
keyframes.rs`): a list of keyframe objects (any iterable) and one object with a list of values
per property, with `offset`, `easing` and `composite` per keyframe, the property names in camel
case, `cssFloat`, `cssOffset` and custom properties. The reads run script (getters, iterators),
in the order of Chromium. The errors are `TypeError`s with Chromium's messages: offsets out of
order or out of range, an easing that does not parse or is empty, a `composite` that is not a
`CompositeOperationOrAuto`. The values are parsed as in a style sheet of the document
(`script_keyframes.rs`): a value that does not parse is dropped, a longhand wins over its
shorthand, two keyframes at one offset stay two. `getKeyframes()` gives the keyframes with their
`computedOffset`, `easing` and `composite`, the values as Chromium serializes them.

The options are a number (the duration) or `KeyframeAnimationOptions`: `id`, `delay`,
`endDelay`, `fill`, `iterationStart`, `iterations`, `duration` (a number or `"auto"`),
`direction`, `easing`, `composite`, `pseudoElement`, `timeline` (`null` gives an animation without
a timeline, which stays idle until a script seeks it). `getTiming()` and `getComputedTiming()`
give the timing of the options.

### 5. Transitions under scripts

The before-change style and the after-change style of CSS Transitions leave out the effects of
scripts (`cascade/transition_styles.rs`; measured: the rows of `transitions.js`). So the start, a
change and the `cancel()` of an animation of a script start no transition on its target, and a
property that such an effect drove before a style change starts none when its base value changes
in the same change. A running transition goes on under the effect. The children that inherit the
value do start transitions. A style that the effects of scripts changed keeps its values without
them (`ComputedStyle::unscripted`) for the next style change.

### 6. Limits

The record limit of ADR 0044 section 11 (100,000) counts all records of a page: CSS animations,
transitions and the animations of scripts. Past it, `animate()` gives an `Animation` without a
record that stays idle and does nothing (one warning). The keyframes and properties of one
effect have no limit of their own: the script that builds them pays for them in its heap, and the
cascade interpolates each animated property once per frame. The hostile cases are in
`tools/swbtools/hostile_cases/web_animations.py`.

### 7. Departures

- `cssOffset` names no property: swb has no `offset` shorthand (CSS Motion Path).
- Chromium 148 puts a CSS animation that the next style change makes above an animation of a
  script made before it when no style flush lies between the `animate()` call and the style
  change (50px in the probe), and below it when a flush lies between them (35px). swb always
  gives 35px: it keeps the composite order of Web Animations 1 §5.4.2 (CSS animations below the
  animations of scripts), which does not depend on when a flush happens. The owner decides at
  the milestone review whether to copy Chromium's timing-dependent result.
- The effect of an element that moves to another document has no target any more (Chromium keeps
  the animation running there).

### 8. Step 3b

Step 3b adds: the constructors of `Animation`, `KeyframeEffect` and `DocumentTimeline`,
`AnimationPlaybackEvent`; `reverse()`, `updatePlaybackRate()`, `commitStyles()`, `persist()`;
the removal of replaced animations and the `remove` event; the `finish` and `cancel` events with
`onfinish`, `oncancel` and `onremove`; `updateTiming()`, `setKeyframes()`; the setters of
`effect`, `timeline`, `id`, `KeyframeEffect.target`, `pseudoElement` and `composite`;
`overallProgress` and `AnimationTimeline.duration`; and the late phase of the garbage collector
that frees the animations that nothing can observe. Until then `replaceState` is always
`"active"`. The test lists the rows that need these (`STEP_3B`).

Not in M28: `iterationComposite`, `animation-composition`, `rangeStart` and `rangeEnd`, scroll
timelines.

## Consequences

- Pages that call `animate()` run their animations; feature tests that looked for `animate` take
  the path of modern browsers.
- A record of a script costs no time while it rests; one that runs costs what a CSS animation
  costs. Pages without animations of scripts pay one check of an empty map per animated element.
- The cascade's animated path walks a stack per property instead of taking the top animation.

## Alternatives

- A separate model for the animations of scripts: two timelines and two frame schedules, and the
  composite order across them would need a merge. Rejected.
- Keep the old behaviour of implicit keyframes of CSS animations: it differs from Chromium and
  from §5.4.2 once scripts add effects to the same stack.
