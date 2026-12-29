# ADR 0052: Canvas 2D strokes

- Status: accepted (2026-12-08)
- Date: 2026-12-08
- Amended by ADR 0071 (M26 step 7): `strokeText`, `isPointInStroke`, `Path2D` and
  `roundRect` exist.

## Context

Target 13 (the owner's strategy game, M19) strokes its sprites, icons,
terrain decorations, selection ellipses and the minimap frame: lines,
polygons, rounded rectangles (`arcTo`), arcs and ellipses, widths 0.6 to 16
(often 1 to 2, also under `scale(2, 2)`), round and butt caps, the default
miter joins, dashes of 3 to 5 px, `strokeRect`. Until M19 step 2, swb had
no strokes: `stroke()` and `strokeText()` drew nothing (ADR 0051 section 13)
and `strokeRect`, the line styles and `setLineDash` did not exist, so the
game's script threw in its sprite build.

Step 1 measured Chromium 148: `tools/probes/canvas-strokes.json` (29 cases,
1,371 canvases; answers in `crates/engine/tests/data/canvas-strokes.json`,
three byte-identical runs; step 2b added the case `stroke-close-degenerate`,
86 keys, so 30 cases and 1,457 keys). Step 2b also measured the geometry of
curves with `isPointInStroke` (`tools/probes/canvas-stroke-geometry.json`,
answers in `crates/engine/tests/data/canvas-stroke-geometry.json`, three
equal runs; no test reads them): where a dash of length `L` ends on circles
of radius 3 to 150 and on the selection ellipses, and the edges of stroked
circles. The facts that this ADR builds on (keys in brackets):

- A stroke of device width at most 1 is no outline but a hairline: a line
  one pixel wide whose alpha is scaled by the width (`stroke-hairlines`,
  `stroke-line-*`).
- A stroke of width 3 or more equals the fill of its outline byte for byte
  (`stroke-vs-fill`: 12 of 19 keys); one `stroke()` is one fill of the union
  (`stroke-subpaths`: no double alpha where a path overlaps itself).
- Chromium never hangs: 1,000,000 segments in 0.36 s (`stroke-extremes`).

## Decisions

### 1. A stroker of swb's own, filled by swb's rasterizer

The code is `swb_canvas::{stroke, hairline, strokes}`
(`crates/canvas/src/stroke.rs` with `stroke/dash.rs` and `stroke/outline.rs`,
`hairline.rs`, `strokes.rs`). The stroker is written from the standard
("trace a path", <https://html.spec.whatwg.org/multipage/canvas.html#trace-a-path>)
and elementary geometry; tiny-skia's stroker (which `swb-paint` uses for
SVG through its public API) is not used. Why:

- The outline must be filled by swb's rasterizer (`raster.rs`): its exact
  coverage gives Chromium's bytes for straight edges (the lines, rectangles
  and miters of `stroke-vs-fill` that Chromium fills byte for byte), and
  tiny-skia's anti-aliasing differed by up to about 100 levels at rotated
  edges (ADR 0051). tiny-skia's stroker gives curves (its round joins and
  caps), which would have to be cut into lines again.
- The hairlines, the most common strokes of the game (width 1, and 0.6 to
  0.9), are not strokes in Chromium: they have their own rasterizer, whose
  rules were fitted to the probe answers byte for byte (section 3). The rules
  of tiny-skia's hairlines are not known (its source may not be read, ADR
  0021), and its anti-aliasing is not swb's composite arithmetic.
- The limits need control inside the stroker: segments and dashes outside
  the bitmap are skipped, a dash pattern with millions of dashes is solid, the
  outline is clipped to the bitmap, every step counts in the task's work
  budget (section 5).

tiny-skia's stroker was not tried against the probe answers; the reasons
above decided before a measurement.

### 2. The outline (`stroke.rs`, `stroke/dash.rs`, `stroke/outline.rs`)

- **The space.** The standard traces the path in the space of the transform
  at `stroke()` time. swb keeps the path in device space (ADR 0051 section
  10), so the stroke is traced in a "pen space": device space when the
  transform is a similarity (rotation, uniform scale, mirror: the pen is a
  circle there too; the width and the dash lengths are scaled by the
  factor), user space otherwise (the points mapped back by the inverse and
  the outline forward). A singular transform draws nothing.
- **The union.** The outline is a list of convex polygons, one per segment
  (the rectangle that the line sweeps), join, cap and dot, each turned to a
  positive area and clipped to the visible part of the bitmap (Sutherland and
  Hodgman); one non-zero fill of all of them is the union. Overlaps of one
  stroke are not doubled (`stroke-subpaths`).
- **Joins** (the standard's triangle and its additions). `miter` when
  `1 / sin(theta / 2) <= miterLimit`, `theta` the angle between the segments
  (`stroke-miter-cutoff`: the cutoff at limits 1.5 to 100 in steps of 0.25
  degrees), else bevel; the test is done in float32 from float32 points, which
  gives Chromium's answer at the exact cutoff for the limits 1.5, 2, 3, 5 and
  10 of `sweep_l*` (f64 does not); `round` is the fan of the arc; a reversal
  (180 degrees) has the half disc ahead and no miter.
- **Curves** (step 2b). The path keeps each curve next to its polygon
  (`path::Curve`: an arc as the matrix that maps the unit circle to it, with
  its start and sweep; a Bézier curve as its control points; `CurveSpan`
  names the points of the polygon that it made), and the points that are
  inner points of a curve (`Subpath::smooth`). Fills use the polygon (ADR
  0051 section 10; `canvas_2d.rs` is unchanged). A stroke cuts each curve
  again (`stroke/dash.rs` `fine_curve`): the outline into equal steps of the
  parameter whose offset at the half width lies within 0.05 device px
  (`CURVE_TOLERANCE`; for an arc the sagitta rule at the larger semi-axis
  plus the half width, below a radius of 10 px the path's own polygon of 16
  sides, `SMALL_RADIUS`; for a Bézier curve the distance bound of the path),
  a hairline into the polygon of `Curve::hairline_steps` (section 3). At an
  inner point the two segments meet at the point offset along the bisector of
  their normals, so the outline of a circle is the two polygons inscribed in
  the circles of radius `r - w / 2` and `r + w / 2` (Chromium's stroke of a
  circle is the even-odd fill of the two circles: `circle_ring_r10_w3`),
  unless the turn is sharper than 45 degrees (`SMOOTH_TURN_COS`: chosen
  above the turns of smooth polygons, at most 22.5 degrees per step of the
  path's polygon and less in the finer one, so that only a cusp is sharper)
  or the half width reaches the curve's radius there (the side over the
  turn's angle: the offset of a circle of radius `r` at a distance `h >= r`
  turns inside out, elementary geometry); then the point is a join, and a
  join at an inner point is round whatever `lineJoin` is (measured:
  `quad_sharp_cusp` ends in a half disc with miter joins). An arc whose
  matrix is singular (a radius of 0) is a line back and forth, not a curve
  (`ellipse_zero_rx`: flat ends). An arc of a whole turn that is all of its
  subpath joins its end to its start (`Subpath::whole_turn`; measured: a
  stroked circle has no notch at angle 0).
- **Caps and dots.** `butt` nothing, `round` the half disc, `square` the half
  square. A subpath without length (also segments shorter than 1e-6 device
  pixels, `tinyLine2`) draws a dot, the two caps back to back along the user
  space's x axis (`zero_length_rotated_square`), with round and square caps,
  unless it is closed with two or more points; a lone `moveTo` draws nothing,
  `moveTo` with `closePath`, a lone `lineTo` and an arc of no sweep draw the
  dot (`stroke-zero-length`; the path keeps a closed one-point subpath and a
  `lineTo` without a subpath adds its point twice, which changes no fill).
  A `closePath` on the one-point subpath that a `closePath` or `rect()`
  started does nothing (step 2b, `stroke-close-degenerate`: `rect();
  closePath()`, a second `closePath()` after a polygon or an arc draw no dot
  with any cap; `moveTo` and `closePath` twice draw one dot).
  Round caps, joins and dots are cut by the rule of the path's arcs and at
  least to a sagitta of 0.05 px (`ROUND_TOLERANCE`, chosen: Chromium's caps
  have the area of the half disc within 0.3 px² at widths 1 to 9,
  `stroke-caps`, step 1a; an inscribed polygon misses about `2/3 s L` of
  the area, 0.47 px² for the cap of width 9 at `s` = 0.05), with at most
  4,096 steps (the most chords of a path's curve, ADR 0051 section 10) and a
  dot with at least 4 (the fewest that give a dot of any width an area;
  chosen).
- **Dashes** (the standard's dash steps). The pattern restarts at each
  subpath, shifted by `lineDashOffset` (modulo its length); an odd list is
  repeated at `setLineDash`; a dash that ends exactly at a segment's end ends
  in the next one, so on a closed subpath the last dash joins the first
  (`dash_4_4_whole`); a dash of length 0 is a dot along the line (`p0_6_*`,
  also at the start); all entries 0 is a solid line. On a curve the dashes
  measure the length of another polygon (step 2b, `Curve::measure_steps`):
  for an arc, 8 times a power of two sides per whole turn, the fewest whose
  sagitta at the larger semi-axis is at most 0.5 px (`MEASURE_SAGITTA`), in
  proportion to the sweep and from its start; for a Bézier curve, the path's
  polygon. Measured with `isPointInStroke` (`dash-ends-on-circles`): the
  length per turn on which Chromium's dashes end is that of a polygon of 8
  sides at radius 3 and 5, 16 at 8 to 24, 32 at 30 to 100, 64 at 150 (the
  chord over the arc, 0.993 at radius 9 and 24, 0.998 at 30 and 100), and the
  sagittas between 0.48 (32 sides at radius 100) and 0.58 (16 at 30) allow
  these and no others. The points of the finer polygon carry the ratio of
  the measuring polygon's length between their parameters (a side in
  proportion to the parameter) to their own length (`Run::scale`), so a dash
  ends on the curve where the measuring polygon is that long. Chromium's
  ends oscillate by about 0.1 px around this rule (its parameter is not the
  angle). The step 2 rule (the chords of the path's polygon) is 0.6 px
  behind at the end of a circle of radius 20 (152 levels on
  `ellipse_dashed_hover`; now 54). A pattern shorter than 1e-5 device px draws nothing (`[1e-6, 1e-6]`), more
  than 1,000,000 dashes on the visible part is a solid line (Chromium draws
  `[3, 3]` on 100,000 segments across 200 x 200 as the solid path, byte for
  byte).
- **Extremes.** A device coordinate of the path beyond 1e36 draws nothing
  (Chromium: lines at 1e30 draw, at 1e300 not; a width of 1e30 draws, of
  3.4e38 not), and so does a `miterLimit` above 1.8e19 with miter joins (1e9
  draws the spike, 1e300 nothing).

### 3. Hairlines (`hairline.rs`)

A stroke whose device width is at most 1 is drawn as Chromium draws it (the
rules fitted to the keys named, byte for byte on lines): the device width is
`lineWidth` times the largest stretch of the transform (its larger singular
value: `scale(2, 1)` with 0.55 is no hairline, with 0.5 it is). Each segment
(after the dashes) is a line one pixel wide, sampled once per column (or per
row for lines steeper than 45 degrees, and at exactly 45 degrees:
`thr_w1_diag_half`) at the pixel's center, its position shared by the two
nearest pixel centers: `floor(f * 256)` for the lower, 255 minus it for the
upper (`w1_y0`: 127 and 128; `w1_y0.1`: 103 and 152), the sampling by distance
to the pixel centers of X. Wu's anti-aliased lines. Coordinates are cut to
1/64 pixel (floor: `w1_y0.9`, `xthird_w1`); an end pixel is covered by the
part of the segment in its column (`xhalf_w1`). Caps lengthen an open end by
0.5 px (`square`) or pi / 8 px (`round`, the half disc's area over a width of
1), whatever the width (`thr_w1_diag_*`, `w0.5_*_cap`); a dot is a line of
twice that. Segments of one stroke add as `source-over`: `c + old (256 - c) /
256` (a corner of two halves is 190: `rect_path_half`; many lines over a pixel
reach 255, as in Chromium). The color's alpha is scaled by `floor(m * 256) /
256`, `m` the device width (the mean of the two stretches times
`lineWidth`: `scaled_2x1_w0.5` is 191), after the global alpha (`alpha_w*`);
a width that is 0 as float32 (5e-324) is a full hairline (`lw5e-324_line`),
and a scale of 0 draws nothing (1e-3 and less). `strokeRect` of device width
exactly 1 is no hairline (it fills its frame: `rect_w1_half`, `lw1_*`).

Curves in a hairline (step 2b, `Curve::hairline_steps`): an arc is the
polygon of 8 times a power of two sides per whole turn whose sagitta is at
most 0.35 px (`HAIRLINE_SAGITTA`; fitted: circles of radius 5 to 16 have 16
sides, of radius 20 and 30 have 32: `circle_r16_w1` 104 levels with the
path's 20 sides, 20 with 16; `circle_r30_w1` 80 with 28, 1 with 32; the
allowed sagittas lie between 0.31 and 0.38), a Bézier curve the power of two
of equal steps at or above those of the distance bound 0.4 px
(`HAIRLINE_BEZIER`; `quad_game_w1`: 49 levels with the path's polygon, 1
with 4 steps).

### 4. The interface

`crates/web/idl/canvas.idl` gains `strokeStyle` (`[SwbCustom]`, the code of
`fillStyle` with a `Which` switch: colors, gradients, the getter's
serialization, the gradient objects that the getter returns),
`strokeRect`, `CanvasPathDrawingStyles` (`lineWidth`, `lineCap`, `lineJoin`,
`miterLimit`, `setLineDash`, `getLineDash`, `lineDashOffset`), and `stroke()`
becomes `[SwbCustom]` (a call with an argument is the `TypeError` of the
standard's `stroke(Path2D)` overload, as Chromium's `stroke(null)`).
`LineStyle` and the stroke style are in `DrawState`, so `save`, `restore`,
`reset()` and a new `width` or `height` keep and reset them. The numbers are
stored as float32 (`1e-9` reads back `9.999999717180685e-10`, `1e300` the
float32 maximum); zero, negative and non-finite widths and limits, and
non-finite offsets, are ignored; a dash list with a negative or non-finite
entry is ignored whole, and so is one of more than 2^20 entries after an
odd list is doubled (`MAX_DASH_ENTRIES`; Chromium keeps every list that the
probe gave it, up to 1,000,000 entries and odd lists of 100,001 doubled:
`dash_list_length`, step 2b) or one whose memory does not fit in the
document's budget (8 bytes an entry, taken from the 512 MiB of the
document's canvases, ADR 0051 section 7, while a drawing state or a saved
one holds the list: `DashList`, `Canvas::set_line_dash`; one warning per
list); `lineCap` and `lineJoin` are IDL enumerations (other
strings are ignored). `strokeRect` does not touch the path; non-finite
arguments draw nothing; negative sizes stroke the same rectangle from its top
left corner; one side 0 is a closed line (joins at its ends), both 0 draw
nothing. `strokeText`, `isPointInStroke`, `Path2D` and `roundRect` did not exist then;
they exist since M26 step 7 (ADR 0071: `strokeText` strokes the glyph outlines
with this stroker, `isPointInStroke` tests the outline of section 2).

### 5. Limits and work

- The outline is a path and stops at `MAX_POINTS` (2 Mi points, one
  warning); its fill counts its points and edges in the task's work and its
  edges in the document's memory, as `fill()` does (ADR 0051 sections 7 and
  10). Making the outline counts 8 units per point (the unit of a point that
  an arc adds to a path, ADR 0051 section 7); a stroke whose making passes
  the work left in the task draws nothing. The walk counts 1 unit per point
  of the path and of the finer polygons of its curves; a curve is cut again
  only while the subpath's points stay within `MAX_POINTS` (else it keeps
  the path's polygon), and one curve has at most 4,096 steps. The path
  keeps each curve (a span of 88 bytes) next to its polygon: a span counts
  as 6 points (96 bytes against a point's 16) in the room check against
  `MAX_POINTS` (`SPAN_POINTS`; `Path::len` stays the exact count of
  points), so the points and spans of a path take at most 32 MiB together
  (2^21 calls of `quadraticCurveTo(x, y, x, y)` would hold 185 MB of spans
  otherwise).
- Segments and dashes that cannot reach the bitmap (its clip's bounds
  widened by the pen's reach) make no polygons; the dash pattern passes over
  them by a binary search in its running sums. Polygons are clipped to the
  bitmap, so a width of 1e30 or a line from -1e30 to 1e30 stays small and
  exact.
- A hairline's coverage map covers the path's bounds inside the clip's
  bounds (charged to the document's memory while it lives); its work is the
  pixels that its segments visit.
- Hostile cases (module `canvas`): `canvas-stroke-huge-widths`,
  `canvas-stroke-dashes`, `canvas-stroke-million-segments`,
  `canvas-stroke-bad-numbers`; step 2b: `canvas-stroke-million-subpaths`
  (1,000,000 one-segment subpaths with round caps, dashed and as hairlines,
  and a closed dashed path of 1,000,000 segments of 0.01 px),
  `canvas-stroke-many-dash-lists` (80 canvases and 10 saved states, each
  with a list of 1,000,000 entries: the lists past 512 MiB are ignored);
  step 2c: `canvas-stroke-curve-spans` (16 canvases, each with 2,100,000
  calls that make one-step curves: the spans count against `MAX_POINTS`).

### 6. Tests

- `swb-canvas` unit tests: `stroke/tests.rs` (rectangles, caps, the miter
  cutoff, dots of zero-length subpaths, dashes and their offset, a dashed
  rectangle's last dash joining the first, tiny patterns and too many dashes,
  far segments, the pen under a transform, the hairline threshold, huge values,
  float32 storage), `hairline.rs` (the bytes of the hairline keys, the corner
  of two halves), `path.rs` (smooth points, whole turns, an arc of no sweep).
- `crates/engine/tests/canvas_strokes.rs`: every key of the 30 cases against
  Chromium's answers. A key's pixel lists may differ by its measured bound in
  `tests/data/canvas-strokes-tolerances.tsv`: the largest channel difference
  and the number of pixels that differ (written by the test with
  `SWB_STROKE_REPORT`; the reason of each key in `canvas_strokes/tables.rs`,
  `KEY_REASONS` by pattern where a case's keys differ for different reasons,
  else the case's); the other differences are listed departures with
  reasons. A bound four levels or a tenth of its pixels (at least 4) above
  the measurement, a key with a bound and no reason, or a departure that is
  equal, fails the test.
- `path.rs`: the curves kept next to their polygons, the rules of the
  measuring and hairline polygons; `stroke/tests.rs`: the finer outline of
  a circle and the end of a dash measured on the polygon of 16 sides, the
  dash list's memory in the budget.
- `canvas_text.rs` `stroke_text_and_stroke_draw`.

### 7. The exit test of M19 (step 6)

`crates/engine/tests/m19_exit.rs` has a module per works item of M19 (the
strategy game, target 13): the map of the item's tests, probe cases and
answer files, tool runs with their numbers, hostile cases, the departures and
what no test checks. Its guards check that every test and file that a map
names exists (a named test is a `#[test]` that runs; the one of all 35 game
cases is `#[ignore]`), that the subset of game cases that `just check` runs
has a case of each of the items 2, 4, 5 and 6, that every case of
`rts-game.json` (35), `canvas-strokes.json` (30), `css-radial-gradient.json`
(28), `css-ch-unit.json` (5) and `rts-interface.json` (6) has Chromium's
answer and an item, that the hostile stroke cases of item 8 are the seven
`canvas-stroke-*` cases of `hostile_cases/canvas.py` with their kinds, that
`rts_game.rs` counts a console error of the page as a difference (the "no
script error that Chromium does not have" of items 2 and 8), and that the
game's JS-off row of `fixtures/scores.json` is not below its value after step
3. The gap that the maps found, the pixels of the JS-off page, is
`fixture_scores.rs`
`the_strategy_game_without_javascript_is_close_to_chromiums_screenshot`.

Verdicts (the runs are step 6a's, a release build of main at 76d899a5):

1. The interface: met, with departures. JavaScript off: geometry 1.0000,
   pixels 0.9997 (0.9827 and 0.9655 before step 3); the radial gradients, the
   `ch` boxes and the shadows within the bounds of their probe tests. The
   departures: no dither in CSS gradients (3 levels), glyph edges, the blur
   of a 10 px shadow (5 levels), the properties and forms that the game does
   not use (listed in the roadmap backlog, "Canvas 2D").
2. Boot and title: met, with departures. No script error in the cases; the
   game's state is exact in every snapshot; the canvases within the
   `DEPARTURES` rules (the hash differs because of the anti-aliased edges of
   strokes and arcs; the grid points by at most 5 levels). The terrain phase
   is slow in real time (33 s for the 36 chunks in the GUI; Chromium 0.6 s).
3. Strokes: met, with departures. 687 of 1,457 keys equal, 736 within a
   measured bound, 34 listed departures; 23 keys exceed 81 levels (the M18
   bound for curved fills): closed hairlines with round or square caps, a
   cubic loop, tiny dashes, the hairline corners of `strokeRect`, a ring and
   a hairline dot. The game's own shapes are within 81 levels, except one
   ring (93, in the fill part).
4. Start and play with the mouse: met, with departures. The game's state is
   exact in all 223 snapshots of the 35 cases; the canvases as in item 2.
   The departures: the cases use a small map (a first frame after a map
   change of 1,600 x 900 or more reaches the 5 s task limit; the owner kept
   the limit), and no case plays long or to the end of a game.
5. The minimap and the panels: met, with departures: the glyph edges of the
   panels (up to 38 levels at the sampled points) and the missing dither of
   the console's gradients.
6. The keyboard: met, with departures: F11 goes to the page (Chromium
   toggles fullscreen); `ContextMenu` is not in the key table.
7. The GUI: met by the GUI runs of steps 5 and 5b (the game starts, plays
   with the mouse and the keyboard, no swb menu, the cursor, the screen edge,
   F10 and Ctrl or Alt + digits); the departures are the frame rate (28.8
   a second in play, 17.9 on the title with all chunks, 1.8 in the terrain
   phase; Chromium 60) and the CPU (one core; the owner accepts it). The
   owner's own play in the GUI is still to come, after the maintenance; no
   test covers the GUI's wiring of the buttons.
8. Hostile pages and the other targets: met, with one open point. The hostile
   set (736 cases): 702 ok, the known failure `nest-div-100000`, 33 skipped
   (media only), none failed; the seven stroke cases within 4.6 s and 824
   MiB. The other targets keep their scores: the 11 older JS-off rows equal
   to M18 to 4 digits, the JS-on rows equal except Ars Technica (the random
   headline test), `js-super-on-and-off-road` (0.5145 to 0.9865: the virtual
   time inside a task) and the two videojs pages (0.0002 and 0.0001 lower).
   Open: the console of the other targets with JavaScript on is not compared
   with Chromium's (the tools keep no Chromium console; the same point as M18
   item 9); the hostile set did not run with the media build in step 6.

### Departures

Scores of the 1,457 keys (step 2b's run): 687 equal (one within the number
tolerance); 736 with pixel lists that differ, within the bound of each key
(109 by 1 level, 17 by 2, 35 by up to 4, 63 by up to 8, 114 by up to 16, 214
by up to 40, 161 by up to 81, 23 by more; 19,098 levels and 57,741 pixels in
all); 34 listed departures (`canvas_strokes/tables.rs`). Step 2's run of the
1,371 keys of then: 656 equal, 684 with pixel lists that differ (47 by more
than 81; 23,131 levels in all with the 86 keys of step 2b), 31 departures.
The 81 keys of the game's curves (arcs and circles of radius 9 to 30 at
widths 0.6 to 3, `arc_game_*`, the selection ellipses, `rrect_*`, the dashed
circles and ellipses, `scale2_circle`, `quad_game_*`) went from a largest
difference of 152 levels to 93 (5,202 levels and 15,480 pixels in all to
3,175 and 13,340); each is within 81 but `circle_ring_r10_w3` (93, its fill
part: the polygon of fills); 8 of them differ at 1 to 7 more pixels than in
step 2, with smaller differences (the selection ellipses of radius 16 to 30,
`circle_half_r20_w3`, `scale1x0.48_circle_w1`).

- **Curves** (step 2b; up to 77 levels, most keys of arcs and ellipses 40 to
  60): the edges of the rings are polygons within 0.05 px of the offset
  curves (section 2), Chromium's are its own curves and its coverage of
  sloped edges (below); the ends of dashes on curves follow the measuring
  polygon within about 0.1 px (`ellipse_dashed_hover` 54, the dashed circles
  41 to 76). Bézier curves: no equal cut of the parameter fits both the S
  curve and the loop of the probe (`bezier_loop_w3` 95 with the cut of
  0.05, 82 with the path's polygon, where `bezier_s_w8` is 89; tolerances
  0.02 to 0.4 and powers of two of steps were tried); the data that would
  decide: the edges of stroked Bézier curves measured with `isPointInStroke`
  as for circles. A circle whose stroke is wider than its diameter has a hole
  in Chromium (`arc_wide_stroke_r2_w9`, `lw1e6_circle`: departures).
- **Hairlines with round or square caps on closed subpaths** (up to 150
  levels at 18 to 52 pixels, `stroke-close-degenerate` `*_w1_*`): Chromium
  lengthens the start of the first segment by the cap and moves the closing
  segment back by about the cap's length along the first segment's direction
  (`square_w1_rectOnly`: the left edge 0.5 px to the left). A model of that
  (the translation) took the rectangles from 128 to 64 levels but the closed
  arcs from 56 to 118 and `rect(x, y, 0, h)` from 64 to 110; it is not kept.
  The game resets `lineCap` to `butt` after its round-capped lines. The data
  that would decide: closed polygons with the first segment at several
  angles and lengths, and closed arcs.
- **Sloped edges of strokes wider than 1 px** (up to 60 levels on 45-degree
  lines; a 45-degree line of width 3 is about 3 % thinner in Chromium), and
  the widths just above 1 (`thr_w1.001` to `thr_w1.5`): Chromium's coverage is
  not the exact area, no rule was found. The data that would decide: lines at
  many angles and fractional offsets of one width.
- **Round caps, joins and dots** (up to 74 levels): Chromium's are squarer
  than the circle's polygon.
- **Hairlines of curves and corners** (up to 80 levels on curves,
  `rrect_half`): the polygons of section 3 fit circles of radius 12 to 30
  within 20 levels, ellipses and rounded rectangles less; the corners where
  two segments meet (Chromium draws each segment's end pixels by another
  rule at a joint: `lw0.5_*` of `stroke-rect`, up to 107 levels).
- **Tiny dashes** (`[0.001, 0.001]`: up to 118 levels): swb gives their exact
  area, Chromium much less.
- **The miter at the exact cutoff** (`full_l3_d0`, `sweep_l100`:
  departures): float rounding decides in Chromium, and the float32 test of
  section 2 does not give its answer in every geometry.
- **Extremes**: spikes of 1 and 0.01 degrees with a miter limit of 1e9 are
  shorter in Chromium; a line from -1e30 to 1e30 loses its slope there; arcs of
  radius 1e6 and 1e9 are cut into at most 4,096 chords in swb; hashes of
  canvases with anti-aliased edges.
- **Not implemented**: `isPointInStroke`, `strokeText` (draws nothing),
  `Path2D`, `roundRect`, shadows (`shadow_offset`).

## Consequences

- A stroke costs its pieces, its outline polygons and one fill; a hairline
  its pixels. The canvas keeps the inner points of curves (`Subpath::smooth`,
  one byte per point of a path with curves) and each curve (`CurveSpan`, about
  90 bytes a curve). The finer polygons make a stroked circle of radius 12
  cost 38 us (25 in step 2) and a frame of 200 strokes with 50 dashed
  ellipses 2.7 ms (1.5) in a release build.
- The path gives a lone `lineTo` two points and an arc of no sweep a second
  point (zero-length lines): no fill changes.

## Alternatives

- tiny-skia's stroker through its public API (section 1): its output would
  be filled by swb's rasterizer anyway, its hairlines are not Chromium's
  measured rules, and the limits would be outside swb's control.
- Hairlines as the outline of width 1 with the alpha scaled: the exact area
  of a 45-degree line of width 1 is 33.9 px per 24 rows, Chromium's hairline
  24.0 (`thr_w1_diag`); the byte-exact rules of section 3 were found instead.
- Dashes measured along the arcs of curves: worse on circles of some radii
  (section 2); with the finer polygon of step 2b (nearly the arc's length)
  the dashed shapes went from 152 to 202 levels. The measuring polygon of
  section 2 took them to 76.
- Step 2b's experiments on the curves (the sum of the keys' largest
  differences, then the game's curve keys above 81): the path's polygon
  23,131 and 23 keys; the outline cut finer at 0.1, 0.05 and 0.02 px with
  the dashes on its chords (the first stage) 22,266 (16 keys), 22,328 (15)
  and 22,513 (17); with the measuring polygon 21,142 (5); hairlines on polygons of 8 times a
  power of two sides at 0.3, 0.35 and 0.4 px 20,584 (2), 20,426 (1) and
  21,081 (3); the measuring sagitta at 0.45 worse (20,660), at 0.55 the same;
  outline tolerances 0.1, 0.02, 0.01 and powers of two per turn at 0.03 to
  0.2 within 1 % of 0.05; the path's polygon below radius 10, 19,098 (from
  19,136). (The sums in the comment of `CURVE_TOLERANCE`, 20,393 to
  20,606 for the tolerances 0.1 to 0.01, are of the final stage, with the
  measuring polygon and the hairlines, so they differ from the first
  stage's above.) Kept: 0.05, the measuring polygon at 0.5, hairlines at 0.35, the
  path's polygon below radius 10, round joins at cusps (`quad_sharp_cusp`
  255 to 15).
