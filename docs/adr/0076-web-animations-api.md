# ADR 0076: The Web Animations API

- Status: accepted (M28 step 3a: the model and `Element.animate()`; step 3b: the rest of the interface,
  the playback events, the removal of replaced animations, the late phase of the collector)
- Date: 2026-12-29
- Amends: ADR 0044 (section 7, "Out of scope, and how it fails"; section 11, the record limit), the
  `js` crate's collector (`heap/gc.rs`: a late phase, section 10)
- Applies to: `crates/style/src/animation/` (`records.rs`, `records/script.rs`,
  `records/playback.rs`, `records/transitions.rs`, `script_keyframes.rs`, `keyframes.rs`,
  `timing.rs`, `interpolate/`), `crates/style/src/cascade/animated.rs`,
  `crates/style/src/cascade/transition_styles.rs`, `crates/engine/src/document/animations.rs`,
  `crates/engine/src/document/animations/script.rs`, `crates/web/idl/web-animations.idl`,
  `crates/web/src/animations.rs`, `crates/web/src/animations/` (`effect.rs`, `keyframes.rs`,
  `promises.rs`, `reach.rs`), `crates/web/src/events/` (`AnimationPlaybackEvent`),
  `crates/js/src/heap/gc.rs`, `crates/js/src/host/mod.rs`
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `0f84f148` as at
  `71049cec` (its ADR 0044 section 24), in two steps (3a, 3b). The values are those of
  Chromium 148 on Linux.

## Context

[Web Animations 1](https://drafts.csswg.org/web-animations-1/) lets scripts make animations:
`Element.animate()`, and the constructors of `Animation` and `KeyframeEffect`. Motion libraries
and many sites call `animate()`; stripe.com replaced itself with an error page without it (the
fork's reason). swb had, since M13 (ADR 0044), the CSS animations and transitions with a part
of `Animation` and `KeyframeEffect` for them, and no `animate()`.

The values below come from the probe file `tools/probes/web-animations.json`: the fork's 55
rows (`crates/engine/tests/script_animations/{errors,keyframes,playback,stack,transitions}.js`),
19 rows of step 3a (`animate.js`) and 21 rows of step 3b (`events.js`), each a `test()` in
`page.html`, run in Chromium 148 (three equal runs). Chromium 148 gives the values that the fork measured in Chrome 159 for all
55 rows. `crates/engine/tests/script_animations.rs` checks every row.

Step 3 has two parts. Step 3a builds the model and `animate()` (sections 1 to 7). Step 3b adds
the rest of the interface (sections 8 to 11).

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
or until the collector frees its object, or (step 3b, section 10) until a search finds that its
target is out of the document and that nothing can observe it.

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

### 8. The constructors, the setters and the methods (step 3b)

`new Animation(effect, timeline)`, `new KeyframeEffect(target, keyframes, options)`,
`new KeyframeEffect(source)` (a copy; the copy of the effect of a CSS animation is one of a
script), `new DocumentTimeline({originTime})` and `new AnimationPlaybackEvent(type, init)` take the
values and the messages of Chromium 148. An effect belongs to at most one animation: giving an
effect to another animation takes it from the first, whose effect is null then. The setters of
`effect`, `timeline`, `id`, `KeyframeEffect.target`, `pseudoElement` and `composite`, and
`setKeyframes()` and `updateTiming()` change the effect that the script holds and send the engine
a copy (`ScriptEffect`) after each change (`web/src/animations/effect.rs`). The effect of a CSS
animation or transition becomes one of a script when a script changes more than its timing, or takes
it from its animation; `updateTiming()` on a CSS effect overrides single timing properties and the
others still follow the style (`TimingUpdate`). A `timeline` setter keeps the start time as a number
on the new timeline (the origin of a `DocumentTimeline` shifts it). `reverse()`,
`updatePlaybackRate()` (the pending rate, applied when the animation is ready) and `persist()` are
the procedures of Web Animations 1 §4.4 and §5.5 (`records/playback.rs`). `overallProgress`
(level 2) is the current time as a part of the end time. `commitStyles()` computes the target's
style once with the effects up to the animation (`begin_commit`; the effects above it are hidden,
and a removed animation or one that ended without a fill shows its last value) and writes the
properties of its effect, as `getComputedStyle` gives them but with the functions of `transform`, to
the `style` attribute. It throws `NoModificationAllowedError` for a target without a `style` (no
target, a pseudo-element, a non-HTML and non-SVG element) and `InvalidStateError` for a target that
is not rendered.

### 9. Events, promises and the removal of replaced animations

The events `finish`, `cancel` and `remove` are `AnimationPlaybackEvent`s at the animation
(`DispatchTarget::Animation`), with `currentTime` and `timelineTime`, `onfinish`, `oncancel` and
`onremove`. They come after the CSS events of the same update, `finish` events in composite order and
all `finish` events before the `remove` events. A `finish` or `cancel` that a script causes by
`finish()` or `cancel()` is queued only if the animation has a listener or handler for that type at
the call (`FinishUnheard`, `CancelUnheard`; measured: a listener added later in the same task gets no
event, a handler that replaces another one at the call's time is the one that runs; a seek past the
end and the natural end decide at the notification). The finish notification of a seek runs in a
microtask. `cancel()` rejects a pending `finished` with an `AbortError` (marked handled). Not
measured: a `once` listener, a listener on an instance of a subclass of `Animation` and a
listener that an `AbortSignal` removed; swb decides them by the same rule (the listeners and the
handler at the call).

At each update, and when a script finishes an animation, the animations of a script that are finished,
fill, and have all their properties covered by a later animation of a script, get `replaceState`
`"removed"` (Web Animations 1 §5.5): they leave the effect stack and `getAnimations()`, and the `remove`
event follows. `persist()` sets `"persisted"`, which keeps an animation and brings a removed one back.
The wrapper of an animation stays until its events of the next rendering update are sent
(`AnimationObjects::leaving` and `dispatching`), also when the record rests.

### 10. The late phase of the collector

An animation with a fill or without an end stays in effect, and node wrappers live as long as the
document, so a script object cannot tell that a target is lost. After 1,000 records, and then after
as many new ones (at most 10,000 more), the bindings search for the animations of scripts that change
no more by themselves and whose target is out of the document (`animation_search_due`,
`unobserved_candidates`; `web/src/animations/reach.rs`; in the macOS port `web/src/reach.rs`, which
also finds the canvases of lost elements). With 500 candidates or more the search is one
collection:

1. The bindings hold back the objects of the detached trees with such animations: the wrappers of the
   nodes and animations, the objects of the nodes (`style`, `classList`, attributes), and the
   listeners and handlers of the nodes.
2. The collector marks what the other roots reach.
3. In the late phase (`HostState::trace_late`, called by `Tracer::late_phase` until it returns false,
   inside the ephemeron phase) each held-back object of a tree marks the whole tree, as the DOM leads
   from each node to all others (`Tracer::when_marked`, `is_marked`). A generic object that names a node
   without a handle of the wrapper (an item of a static `NodeList`, a `MutationRecord`, an observer
   entry, a `StaticRange`) notes its node (`Tracer::note_word`); the collector gives the words back.
4. The trees that nothing marked are unreachable: their animations go (`Forget`). The collection marks
   everything that it held back, so it frees none of it; the next one frees the wrappers.

In doubt a tree counts as reachable: it holds a node that a live range or an observer names, it is the
contents of a template, or an element of it can load something and has a listener. A `WeakRef` does not
keep the animation. The cost is a share of the cost of the animations; up to about 1,000 lost animations
stay. The change to `swb-js` is the two hooks (`has_late_roots`, `trace_late`) and the three methods of
the tracer, with `crates/js/tests/late_roots.rs`.

### 11. Departures of step 3b

- A script that changes more than the timing of the effect of a CSS animation (`setKeyframes()`, the
  target, the composite) pins its whole timing; Chromium keeps following the `animation-*` properties
  that no script set through `updateTiming()` (`events: a CSS effect that a script changed`).
- `getTiming()` and `getComputedTiming()` of a CSS animation read the last style computation; Chromium
  computes the style first (`events: a style change and getTiming() without a flush`). Done in ADR 0211.
- `startTime` is null as soon as a pause is pending; Chromium keeps it until the pause is done
  (`events: the start time while a pause is pending`).
- The effect of an element that a script moves to another document has no target (section 7).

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
