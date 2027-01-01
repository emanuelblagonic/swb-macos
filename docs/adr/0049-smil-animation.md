# ADR 0049: SMIL animation of inline SVG

- Status: accepted (2026-12-04)
- Date: 2026-12-04

## Context

The clock of target 11 (senko.net/clock/) moves with SMIL: its minute and
second rings are circles with an `<animate attributeName="stroke-dashoffset"
from="C" to="0" dur="3600s|60s" begin="-Xs" repeatCount="indefinite">`, and
its markers and their labels are groups with `<animateTransform
attributeName="transform" type="rotate" from="a cx cy" to="a+360 cx cy"
dur="86400s" begin="-Xs" repeatCount="indefinite">` (the labels with the
opposite rotation about their own point). The script builds the SVG once
with `innerHTML` and draws again only at midnight and from the theme button.
Before M17 swb ran no SMIL: the rings were empty and the markers stood still.

M17 step 1 measured Chromium 148 with the probe tool (`tools/probes/smil.json`,
311 cases, and `tools/probes/smil-clock.json`, 44 cases of the clock page;
answers in `crates/engine/tests/data/`; method in docs/testing.md, "Probe SVG
text, dashes and SMIL"). The rules below come from those measurements and
from these specifications:

- SVG Animations Level 2 (<https://svgwg.org/specs/animations/>): the
  animation elements, the value and timing attributes, the time control of
  `SVGSVGElement`;
- SMIL 3.0 Timing and Synchronization
  (<https://www.w3.org/TR/SMIL3/smil-timing.html>): clock values, the
  active duration, intervals, `fill`, `restart`;
- SMIL 3.0 Animation (<https://www.w3.org/TR/SMIL3/smil-animation.html>):
  the animation function (`from`, `to`, `by`, `values`), `calcMode`,
  `keyTimes`, the animation sandwich;
- SVG 2 (<https://svgwg.org/svg2-draft/>): presentation attributes (§6.6),
  the `transform` attribute (§8.5), the interface `SVGSVGElement` (§5.11 and
  the SVG 1.1 members that it refers to).

This ADR is steps 3a and 3b of M17; section 6 also has the results of
step 4c, and the notes at the end are those of step 4b. Step 3a: the model, the value types of
the clock and the cheap ones next to them, the time control, frames and
repaint. Step 3b: colors, lists, paths, strings, `additive` and `accumulate`
(the animation sandwich), conditional processing, and the limits and
hostile cases (sections 4, 8 and 9).

## Decisions

### 1. Where the model lives

The style crate holds the model (`crates/style/src/smil/`): the time values
(`clock.rs`), the intervals of one animation element (`timing.rs`), the
animation function (`values.rs`) and `SmilDocument` (`document.rs`): the
timelines of the `svg` elements, the animation elements as read, and the
animated values of each element. It lives in `DocumentAnimations` (ADR 0044),
which the cascade already reads, so the animated values need no new
parameter through the style passes. The engine drives it
(`crates/engine/src/document/smil.rs`): the drain of the DOM changes notes the
`svg` and animation elements that were inserted or changed, a refresh brings
the values to the current time, and the bindings call the time control
through `EngineHost::svg_timeline`.

Alternatives: a crate of its own (the values must become declarations of the
cascade, whose types are private to the style crate); the engine (it would
put the parsing of property values outside the style crate).

### 2. Timelines

Every `svg` element has a timeline (a time container), nested ones too; an
animation element follows the timeline of its nearest `svg` ancestor
(measured: `origin-nested-svg`: `setCurrentTime()` of the outer `svg` does not
move an animation inside an inner `svg`, the inner one's does).

A timeline is 0 until its `svg` element is connected and a frame runs (a
rendering update or a paint); it then runs with the page clock (measured:
`getCurrentTime()` is 0 in the task that made the `svg` and 0.0 to 0.02 a frame
later; a detached `svg` stays at 0; `display: none` does not stop it). A
replaced `svg` is a new element with a new timeline; the removed one runs on
and keeps its paused state and time (measured: `origin-svg-replaced`,
`update-replaces-the-svg`). The time is that of the document timeline of ADR
0044 section 2 (the frame time at a rendering update, the frame grid time at
or before now for a task), so all reads of one task agree and virtual time
gives the same answers in every run.

`pauseAnimations()` keeps the time, `unpauseAnimations()` runs on from it,
`setCurrentTime(t)` sets it (a negative `t` is 0; `NaN`, the infinities and a
missing argument throw `TypeError`, which the WebIDL `float` conversion
gives); `getCurrentTime()` returns a 32-bit float (measured: 0.001 reads
0.0010000000474974513, 123456.789 reads 123456.7890625; the animated values
follow the rounded time).

Memory: the timelines of removed `svg` elements are kept (scripts can ask
them), at most about 10,000; past it the oldest go when the list doubles, so
a script that replaces its SVG in every frame costs no scan per frame.

### 3. Intervals

Only offset times resolve in swb: `begin` and `end` are lists of offset
values (`2s`, `-46770.250s`, `+2s`, `00:02`, `300ms`; SMIL 3.0 §5.4.1 clock
values, with white space around). An entry of another kind (an event, a
syncbase, `indefinite`, `wallclock(...)`, an access key) or an invalid one
gives no time. `begin` missing is 0; `begin` present without an offset never
begins. A timecount has no exponent (the SMIL grammar; `1e3s` is invalid)
and may start with its fraction (`.5s`, which the grammar does not allow);
neither is measured.

- Simple duration: `dur` as a clock value; missing, `indefinite`, `media`,
  zero, negative or invalid is indefinite (measured, `dur-*`: such an
  animation shows its first value for ever).
- Active duration (SMIL 3.0 §5.4.4): the smaller of `dur` × `repeatCount` and
  `repeatDur` where given, else `dur`. `repeatCount` takes a number with an
  exponent (`1e9`, measured) or `indefinite`; zero, negative and invalid
  values are ignored (measured).
- Intervals (SMIL 3.0 §5.4.5): one per `begin` value in increasing order; it
  ends at its active duration, at the first `end` value at or after its begin
  (an `end` list with offsets but none at or after the begin makes no
  interval: `end-before-begin`, `end-negative`; `end` equal to `begin` makes
  an empty one), and with `restart="always"` (the default) at the next
  begin (`begin-list-overlap`). `whenNotActive` skips begins inside an
  interval, `never` keeps the first interval.
- An interval that ends at or before time 0 is dropped (measured: a negative
  `begin` whose interval ends before 0 shows nothing, also with
  `fill="freeze"`: `begin-negative-past-end-freeze`,
  `begin-negative-exactly-end`). SMIL 3.0 leaves this to the time container's
  begin; Chromium's answer is the rule.
- At a time `t`: the last interval that begins at or before `t`; inside it the
  progress is `((t - begin) mod dur) / dur` (one remainder: a 1 µs duration
  that repeats for ever costs the same as a 1 hour one); after it, with
  `fill="freeze"` the frozen progress (1 when the active duration ends a
  repeat, else the place in the repeat: `repeat-count-fraction` freezes at
  0.5), else no effect.
- Times are whole microseconds: the attribute values are rounded to them, the
  time of a sample is truncated. Derivation: Chromium's answers at 0.45 s for a
  0.3 s animation from 60 to 120 (89.9998, that is 0.449999 s, the `float` 0.45
  truncated to µs) and at 0.5 s for a 1 ms animation that repeats (at its
  start; with `f64` seconds the remainder is 0.000999… and the value at the
  end). A `dur` below 0.5 µs is indefinite.
- At most 10,000 intervals per element (the first `begin` values) and
  100,000 running animation elements per document (`MAX_ANIMATIONS`; one
  warning).

### 4. Values

The animation function (SMIL 3.0 §3.2.2): `values` (a `;` list, white space
trimmed, a trailing `;` ignored) wins; else `from`-`to`, `from`-`by`, `by`
(added to the value under the animation, see "The sandwich" below), `to`
(from the value under the animation). `calcMode="discrete"` changes the value
at equal parts or at `keyTimes`; every other mode is linear (`paced` and
`spline` are not in M17). `keyTimes` must have one entry per value, start at
0, not decrease, and for `linear` end at 1; otherwise the animation has no
effect (measured, `animate-keytimes-*`). An invalid value anywhere makes the
animation have no effect (`animate-invalid-*`).

A value is typed (step 3b, `values.rs`: `Sampled`), by the attribute that is
animated (`shape_of` in `document.rs`):

- Numbers with units (`20`, `20px`, `1em`, `50%`, `10mm`) interpolate in their
  unit; a plain number counts as px next to px; two fixed units interpolate
  in px; a fixed length and a percentage give a length of `Apx + B%` (the text
  `calc(Apx + B%)`, which layout reads for geometry and the cascade for
  properties); other pairs become a `calc()` of the two (resolved by the
  cascade with the element's font size). A number property (`opacity`,
  `fill-opacity`, `stroke-opacity`, `stroke-miterlimit`) takes plain numbers
  only (measured: `opacity` from `100%` has no effect).
- Colors (`fill`, `stroke`, `color`, `stop-color`, `flood-color`,
  `lighting-color`; `color.rs`, `AnimColor`; the file was `paint.rs` until
  the maintenance of M17): the channels interpolate in sRGB, not
  premultiplied, from the 8-bit values of the parsed colors (`rgba(255, 0, 0,
  .5)` is alpha 128/255), and the result is rounded to 8 bits (measured:
  `type-color-fill-rgba`, `color-modern-syntax`: alpha .5 to 1 at a quarter
  gives .627, from 128/255). `hsl()`, hex, names and `transparent` all give
  the same results as `rgb()`. `currentColor` is a color of its own: the value
  between it and a color is a `color-mix(in srgb, currentcolor X%, color)` of
  the cascade (the painted color is equal to Chromium's, the computed value is
  serialized as `color(srgb ...)`: a departure). A system color
  (`canvastext`), `none`, a paint server (`url(...)`) and `inherit` are no
  colors: the animation has no effect (measured: `color-system`, `color-url-to`,
  `color-none-then-red`; `inherit` is a departure: Chromium interpolates from
  the parent's color). One quirk is measured and kept: when the target's own
  paint is `none`, an animation with a `none` value makes it black while it
  runs (`type-color-fill-none-to-color`, `color-stroke-none-to-color`).
- Lists of numbers (`stroke-dasharray`, `points`): lists of the same length
  interpolate entry by entry with the rules of numbers; of different lengths
  they change at half the duration, the `to` value at half and after (measured:
  `dash-same-length`, `type-stroke-dasharray-different-lengths`,
  `points-diff-count`). `none` is no list: no effect (`dash-none-to-list`).
- Path data (`d`; `path.rs`; SVG Animations 2 §3.2.4): the paths interpolate
  when, with relative commands made absolute, they have the same command letters
  (`d-rel-vs-abs`, `d-curve`); the flags of an arc switch at half (`d-arc`);
  other pairs change at half (`type-d-path-different-commands`). A path with an
  error, with more than 100,000 segments or without a leading `moveto` is
  invalid. The computed value of `d` is `path("M 10 10 L 50 10 ...")` with the
  segments as written (relative commands kept; `computed_path`).
- Other values (keywords) change from one to the next: for a `from` and a `to`
  after half of the duration (measured: `hidden` to `visible` is `hidden` at
  exactly half and `visible` after, `vis-hidden-visible`), for a `values` list
  at equal parts as `calcMode="discrete"` does (`fill-rule-three`,
  `vis-three`, `type-discrete-display`).
- `set` sets its `to`; a missing `to` sets 0 (measured: `opacity`, `x` and
  `width` read 0, `fill` has no effect, `set-no-to*`); an empty `to` has no
  effect. The `to` must be valid for the attribute, as the values of an
  `animate` must (`set` of `fill` to `none` has no effect, `color-none-set`).
- `animateTransform`: `type` `translate` (also when missing), `scale`,
  `rotate`, `skewX`, `skewY`; `matrix` and unknown types have no effect
  (measured). A value is a list of numbers (commas or white space): `rotate`
  takes 1 or 3 (angle and centre), `translate` and `scale` 1 or 2, a skew 1;
  another count has no effect (measured: `rotate` with 2 or 4 numbers). The
  numbers interpolate one by one, so a rotation about a moving centre is not
  a rotation about the end points (measured,
  `transform-rotate-different-centers`), and the angle goes past 360 without
  a wrap (`transform-rotate-more-than-360`). The value is one matrix
  (`rotate(a cx cy)` = translate, rotate, translate back).

The value at a progress is the text of an attribute value; the caller parses
it as the attribute or property is parsed, so no value type needs its own
code in the cascade.

The sandwich (step 3b; SMIL 3.0 §3.3.2 and §3.3.6): the animations of one
attribute of one element are ordered by the begin of their current interval,
then by tree order, the lowest first. The value starts at the last animation
that replaces; each later animation that is additive adds to the value under
it, and an additive animation with nothing under it adds to the attribute's own
value (`underlying_text`). An animation is additive when it has
`additive="sum"` and when it is a `by` animation without `from` (its values
are 0 and `by`; measured: `add-accumulate-by`, `add-transform-by-sum`). A `set`
never adds. Sums (`Sampled::sum`): numbers add in their unit, in px, or as a
length of `Apx + B%`; colors add by channel up to 255; lists add by entry (the
same length); transforms multiply as a transform list, the value under the
animation first (measured: `transform-own-attribute-sum-order`: `rotate(45 20
20)` then `translate`); a value that cannot be added (keywords, lists of
different lengths, `currentColor`) replaces the value under it. An attribute
that does not parse (a `transform="bogus"`) is the identity. `accumulate="sum"`
adds the last value of the animation times the number of the repeat before
the one that runs, also in the frozen value (measured: `repeat-accumulate-sum`,
`add-accumulate-values`: from 20 to 60 over 3 repeats ends at 180); a transform
accumulates by component (`rotate` adds the angle and the centre:
`add-transform-accum-rotate`).

The value under a `to` animation is the cascaded value of the property in
Chromium. swb has no cascaded value without the animation at the point where
SMIL reads it, so it reads, in this order, the `style` attribute, the
attribute, the same of the ancestors for an inherited property, and the
initial value (`underlying_text`, read when the animation is read): an author
rule that sets the value is not seen (`to-underlying-css-rule`; backlog).

What holds now: the departures of this section that remain are a `to`
animation under an author rule, `inherit` as a color, and a mix with
`currentColor` that `getComputedStyle()` shows as `color(srgb ...)`; the
departure lists of `crates/engine/tests/smil.rs` hold the rows.

### 5. Where the values go

Measured precedence (`css-*` and `transform-*` cases): an animated
presentation attribute beats the attribute, author rules, the `style`
attribute and `:hover`; author and inline `!important` beat it; an
`animateTransform` loses to an author `transform` rule. So the values go to
two levels:

- An animated CSS property (a presentation attribute of
  `svg_attributes.rs`: `stroke-dashoffset`, `opacity`, `fill`, ...) is a
  declaration that the cascade adds right after the `!important` phase and
  before every normal author declaration (`cascade.rs`, `ExtraDeclarations::smil`;
  SVG Animations 2 §3.5.2 puts the animation above the CSS cascade's author
  styles; the `!important` rule is the measured order).
- An animated `transform` attribute (and `width`/`height` of an `svg`
  element) replaces the attribute's presentational hint
  (`svg_attributes::apply_animated_hints`), which stays below all author
  rules.
- An animated geometry attribute that a property has (`x`, `y`, `width`, `height`,
  `r`, `rx`, `ry`, `cx`, `cy` of the elements that have them, except `svg`; ADR
  0213) is a declaration at the same level as a presentation attribute, so that
  `!important` beats it. Until ADR 0213 layout read it.
- The others (`x1`, `y1`, `x2`, `y2`, `d`, `points`, and `x` and `y` of a nested
  `svg`) are read by the layout
  of inline SVG instead of the attribute (`LayoutInput::smil`); a change drops
  the layout.

Among the animations of one attribute the one whose current interval began
last wins, then the later one in tree order (SMIL 3.0 §3.3.6, measured:
`fill-freeze-two-animations`), unless it is additive (the sandwich in section
4). Animated `d` and `points` are geometry attributes for layout (the path of
a `path`, `polygon` or `polyline`).

What scripts see (measured): `getAttribute()` and `style` keep the base value;
`getComputedStyle()` shows the animated value: `x`, `width`, `r`, ... are
properties (ADR 0213), and `transform` of an element inside
inline SVG is its `matrix()` (Chromium's resolved value; swb gave `none`
without a CSS box). `getBBox()`, `getBoundingClientRect()` and hit testing
follow the layout and the paint of the animated values.

The target is the parent element, or the element that `href` or
`xlink:href` names with `#id` in the same tree; only SVG elements are
targets.

### 6. Frames, repaint and the cost of a frame

A refresh runs at each rendering update (the frame time) and before each
style computation (the time of the document timeline). The changed elements
are marked like the owners of CSS animations (ADR 0044 section 3), so the
next style flush restyles them with ADR 0041's targeted walk; a changed
geometry attribute also drops the layout.

Read by a script (`getComputedStyle()` right after `innerHTML`), new
animation elements and new timelines wait for the next frame or a
`setCurrentTime()` (measured: right after an `innerHTML` the computed style
still has the base value, `origin-negative-begin-at-creation`; a removed
animation element loses its effect at once, a reinserted one waits,
`mutation-remove-and-reinsert-animate`). After a task that changed the DOM of
a document that ever made an animation element, the page asks for a frame,
so that new `svg` elements start their timelines at it.

Scheduling (as ADR 0044 section 8): with painted frames (the GUI) an
animation whose value moves needs every frame while its `svg` element is
rendered and its timeline runs; otherwise the next begin or end. An `svg`
with no running animation, a paused timeline or a `display: none` `svg` asks
for no frame. In headless mode values are computed when styles are read, so
no update is needed except to start timelines.

Paint-only frames (ADR 0044 section 9): `stroke-dasharray`,
`stroke-dashoffset`, `fill-opacity` and `stroke-opacity` join the paint
properties (only the drawing commands of inline SVG read them); text,
`tspan` and elements that draw nothing (the animation elements, which inherit
the animated values, `title`, `desc`) are no hazards of SVG content any more.
A paint-only change of a text's style keeps its shaped glyphs
(`SvgContent::replace_styles`), and the text of an `<svg>` is shaped once per
box tree (a cache in `SvgContent`), not at each layout of the box. The
clock's frame is a targeted restyle of 18 elements, a paint-only refresh, a
display list and a damage raster: about 1.3 ms in a release build (before
step 4c; see below), 60 frames per second.

The raster was most of it (step 4c, measured with `--frame-loop-ms` and
callgrind): the damage of a clock frame is one box of about 238 x 254 device
px around the rings, and the region raster drew every path whose bounding box
held a part, as a whole on the full-size pixmap: 29 fills of outlines per
frame, 530,000 instructions each, 83 % of the frame in tiny-skia's
`fill_path`. The month and year rings (radius 190 and 168) and their arcs have
boxes that hold the damage box but strokes that pass outside it. The region
raster now skips a path whose outline touches no part (ADR 0044 section 18,
"What a region raster skips of the paths"): per frame 16 of the 57 paths that
reach the planning are skipped, and the raster of a frame falls from 1.0 ms to
0.44 ms (release, `frame_damage` debug line). In the GUI (three runs of
`gui-latency senko-clock --js --trace idle-10s --idle 20`, a private Xvfb): 60
frames per second, no interval above 18.0 ms, `render` median 0.6 ms (p90 0.7,
max 1.0 to 1.1; before 1.1, 1.8, 2.2), CPU 5.3 to 5.8 % in the trace and 5.0
to 5.4 % idle (before 8.3 to 9.3 %; Chromium 6.0 to 6.4 %).

What remains of the raster is the drawing of the paths that really lie in the
box: the hour ring (a circle and two arcs), the dashed minute and second
rings and the arcs that cross a corner of the box (about 6 strokes and 20
small fills per frame, 4 of them 47 to 90 µs each). They are static for most
frames; only the dash of the second ring and the markers change. A damage
box per changed item (not one box around all of them) would draw only
those (not done).

### 7. Interfaces

`SVGSVGElement` gets `pauseAnimations`, `unpauseAnimations`,
`animationsPaused`, `getCurrentTime`, `setCurrentTime` and `forceRedraw` (a
no-op); `animate`, `set`, `animateTransform` and `animateMotion` get their
interfaces (`SVGAnimationElement` and the four below it) without members
(`beginElement()` and the others are not in M17).

### 8. Out of scope (M17 ends here)

Event and syncbase times, `min`, `max`, `calcMode` `paced` and `spline`,
`animateMotion`, the members of `SVGAnimationElement`, `animVal` of the length
interfaces, `getScreenCTM()` and `getCTM()`, the animation of `viewBox`, `class`
and `href`, the position lists of `text` (`x` as a list), paint servers
(`stop-color`, `offset` and `gradientTransform`, masks and patterns: no paint
servers in inline SVG, backlog of M13), `inherit` as a color value, the
`flood-color` of filter primitives, geometry as real CSS properties (an author
rule or an `!important` declaration of `width` on a shape), and the value under
a `to` animation from an author style rule. The measured state of each case of
`smil.json` and `smil-3b.json` is the departure lists of
`crates/engine/tests/smil.rs`, with a reason for each. The text features
that ADR 0050 does not support ("Not supported") and the roadmap backlog are
the lists to keep current; this section is the state at the end of step 3b.

### 9. Limits and robustness

Hostile pages (`tools/swbtools/hostile_cases/smil.py`, 19 cases) set these
limits; each is a constant with a test:

- 100,000 animation elements per document run (`MAX_ANIMATIONS`), 10,000
  intervals per element (`MAX_INTERVALS`), 10,000 timelines of removed `svg`
  elements kept.
- 100,000 entries in `values` or `keyTimes` (`MAX_VALUES`) and 1,000,000
  numbers in all values of one animation (`MAX_NUMBERS`: a list of numbers, the
  coordinates of paths); past a limit the animation has no effect. A path value
  has at most 100,000 segments.
- The cost of a frame is one pass over the running animations (the place in
  a repeat is one remainder, the sandwich of an attribute is one sort and the
  samples from the last replacing animation on), and of the changed values
  (one parse and one restyle). An attribute that changes in a script (`setAttribute`
  of `dur`, `begin`, `values`, ...) only notes the `svg` root: the animations
  of the root are read once at the next frame, a seek (`setCurrentTime()`) or a
  script's read that follows a removal, not at each change.
- Every number that comes from an attribute is finite (`plain_number` and
  the parsers refuse `NaN` and the infinities; a sum or an accumulated value
  that overflows prints as 0).

## Consequences

- The clock moves: all 44 cases of `smil-clock.json` equal Chromium's (five
  pixels on the edges of label glyphs depart, ADR 0050's unhinted outlines);
  282 of the 311 cases of `smil.json` and 91 of the 96 cases of
  `smil-3b.json` are equal (step 3b; 236 at step 3a; 284 since ADR 0213). The others have a reason
  each in `crates/engine/tests/smil.rs`.
- Pages with SMIL get rendering updates only while an animation runs in a
  rendered `svg`; pages without animation elements pay nothing (the drain
  checks the namespace of inserted elements; the DOM keeps one flag for
  animation elements).
- A geometry animation lays the page out in each frame (a later step can
  rebuild only the SVG content).
- The attributes of an animation element are layout-free in the DOM change
  journal (`dom_changes.rs`): a script that sets `dur` or `values` in a loop
  keeps the layout of a large SVG, and reading the animation element again
  costs one element, not all (`SmilDocument::read_changed`).

## Alternatives

- Values as computed values through the animation input of ADR 0044 (two
  keyframes and a progress): exact for CSS properties, but `transform` must
  stay at the attribute level and the geometry attributes are no properties
  in swb; the text route covers all three with one parser.
- Timelines that start at the first style computation: simpler, but scripts
  would see animated values in the task that made them, against the
  measurements.
- Seconds as `f64` without the µs grid: differs from Chromium at repeat
  boundaries of short durations.

## Implementation notes (M17 step 4b)

The exit test of M17 and the verdict per works item (`docs/milestone-records.md`,
"M17 plan"). The runs are step 4a's (GUI, scores, hostile set) and step 4c's
(the cost of the clock's frame); this step wrote the test and the one
deterministic test that the GUI item lacked. No Chromium run was needed.

- **The exit test** `crates/engine/tests/m17_exit.rs` (in `swb-engine`
  with `smil.rs`, `svg_text_dash.rs` and `clock_frames.rs`; it reads
  files, so it needs no local fixture). One module per works item with
  the map in its docs (tests, probe cases, answer files, tool runs with
  their numbers, hostile cases, departures, what no test checks).
  Guards: every test and file that a map names exists (a Rust test with
  `#[test]` and without `#[ignore]`); the 44 cases of `smil-clock.json`
  each have an answer from Chromium and belong to one of the items 1 to
  4; the 19 hostile SMIL cases are the cases of `hostile_cases/smil.py`;
  each of the 35 entries of the step 1 hostile list names its cases or
  says why it has none (13 entries have a reason: 5 with no case at all
  (a hidden `svg` with 10,000 animations, dashes animated to NaN,
  `stroke-dashoffset` 1e308, `endEvent` listeners, an animated `href` in
  a cycle), which unit tests or section 8 cover; 8 with cases that run a
  smaller size than the list or cover a part of the entry, such as
  25,000 replacements of the SVG instead of 100,000).
- **The gap of item 5**, `clock_frames.rs` (virtual time, painted
  frames, no wall clock): 60 ticks of 17 ms. Each tick asks for a frame
  (`Page::frame_outdated`) and a rendered frame is not outdated; the 60
  frames run no layout, no paint-only fallback (61 refreshes and 60
  display lists); none is a full raster (180 damage rectangles, 3 per
  frame); each rectangle lies in the box of `earth-clock` (500 x 500 CSS
  px at (390, 176.3), within 2 px; the test reads the box from the
  layout). A second test checks that the load, 60 frames and a click on
  the theme button write nothing at `error` and `warn` to the console.
  No new API: `flush_counters()` and `frame_outdated()` were public.
  Chromium's console on the clock was not recorded.
- **Verdicts.**
  1. First view: *met with departures*. All 12 `first-view-*` cases
     equal Chromium's; `compare --js senko-clock` geometry 1.0000, pixels
     0.9996 (0.9965 before step 3; the two screenshots are some tens of ms
     apart in page time). Departures: five pixel points on the glyph
     edges of TK and SF (unhinted outlines, ADR 0050); the clock's ink 1.0
     to 1.3 % above Chromium's (circle strokes have 2 to 4 % more ink,
     backlog); dashes of a circle end up to 0.2 px early.
  2. Motion: *met*. 24 `motion-*` cases (1 s to 7,200.25 s, the minute
     and hour boundaries), the seek order, the redraw at midnight,
     `update()` and the mapping of `Date` and the SMIL time: 44 of 44
     equal.
  3. Theme button: *met*. `theme-dark-first-view`, `theme-dark-and-back`
     equal. Not checked: the frames of the 0.3 s transition. Backlog: the
     cost of `update()` grows with the number of calls.
  4. Narrow window: *met with a departure*. Both cases equal; the label
     boxes differ by up to 0.8 px (Chromium measures the font at the
     scaled size).
  5. GUI: *met*. Three runs on a private Xvfb after step 4c: 60 frames
     per second, longest interval 18.0 ms, `render` median 0.6 ms (p90
     0.7, max 1.0 to 1.1), swb 5.0 to 5.8 % of a core (5.3 to 5.8 in the
     trace, 5.0 to 5.4 idle); Chromium's process tree 6.0 to 6.4 % (three
     runs). Before step 4c: swb 8.3 to 9.3 %, render median 1.1 ms: over
     Chromium's. The damage of a frame is 3 rectangles of 61,973 device
     px in all; only the first frame and the start are full rasters (2 or
     3 of 1,864 to 1,866 frames in the frame logs of step 4a's runs).
     Departures: the CPU values are of two kinds (one process against a
     tree with its GPU process); the goal of step 4c of at most 5 % was
     reached only by the idle number of one run, and 0.44 ms of raster per
     frame did not reach the aim of 0.4 ms; a damage box per changed item
     would save about 1 % (not done). The owner looks at the clock in the
     GUI.
  6. JavaScript off: *met*. `compare senko-clock` geometry 1.0000, pixels
     0.9999; the ratchet in `fixtures/scores.json`.
  7. SMIL beyond the page: *met with departures*. `smil.json` 282 of 311
     equal (29 departures), `smil-3b.json` 91 of 96 (5). Of these, out of
     the item's list: `paced`, `spline`, syncbase, `min`, `max`,
     `animateMotion`, the members of `SVGAnimationElement`, `animVal`,
     paint servers, `class`, `href` and `viewBox`. Inside it: the computed
     value of a `currentColor` mix, a color at an exact half of an 8-bit
     step, `inherit` as a color, `flood-color`, geometry as CSS properties
     and the `to` value under an author rule (roadmap backlog). (`flood-color` animates since
     ADR 0215, the geometry since ADR 0213.)
  8. Hostile pages and the other targets: *met*. The default hostile set
     (684 cases): all 19 `smil-*` and the 7 `svg-text-*` cases ok (72 to
     298 MiB; 1,102 MiB for `smil-100500-animations-by-innerhtml` against
     its 2,048 limit); the other results are the known failure
     `nest-div-100000`, 33 media cases skipped and one `inactive` row that
     passes alone. JavaScript off and on: no score of the other targets
     changed (the M16 end against now, videojs with media too), only the
     clock rose. No script error in swb's console on the clock.
