# ADR 0071: The rest of the 2D canvas

- Status: accepted (M26 step 7: sections 1 to 4; steps 8a and 8b add the sections after 4)
- Date: 2026-12-27
- Applies to: `crates/canvas/src/` (`text.rs`, `measure.rs`, `path2d.rs`, `pattern.rs`,
  `paths.rs`, `path.rs`, `raster.rs`, `strokes.rs`, `document.rs`, `lib.rs`),
  `crates/web/src/canvas_2d.rs`, `crates/web/src/canvas_2d/` (`text_members.rs`,
  `path_members.rs`, `pattern.rs`, `styles.rs`), `crates/web/src/canvas_path2d.rs`,
  `crates/web/idl/canvas.idl`, `crates/text/src/metrics.rs`,
  `crates/style/src/cssom/canvas_font.rs`, `crates/layout/src/svg/path.rs`,
  `crates/engine/src/document/canvas_hooks.rs`
- Amends: ADR 0051 (the canvas members that it says are missing: `measureText`, the text
  styles, `createPattern`, `Path2D`, `roundRect`; the `top` baseline) and ADR 0052
  (`strokeText`, `isPointInStroke`)
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `3c61292c` (its ADR 0167).
  The code is adapted; every value is measured again in Chromium 148 on Linux. The fork's
  values are Chrome 159 on macOS and differ in places (listed in the notes of step 7). No
  source of another browser was read.

## Context

Chart libraries, games, editors and fingerprint scripts use the parts of the 2D context that
M18 and M19 left out: `measureText` (to lay out a label), `strokeText` (outlined titles),
`roundRect` and `Path2D` (vector sprites, icons from SVG path data), `isPointInStroke` (hit
tests of lines) and `createPattern` (backgrounds, hatching). Until step 7 a script that called
one of them threw a `TypeError`, or, for `strokeText`, drew nothing.

Step 7 measured Chromium 148: `tools/probes/canvas-2d-text-paths.json` (25 cases, 680 keys;
answers in `crates/engine/tests/data/canvas-2d-text-paths.json`, three byte-identical runs).
`crates/engine/tests/canvas_text_paths.rs` runs it in swb (bounds of pixel lists in
`data/canvas-2d-text-paths-tolerances.tsv`, departures in
`canvas_text_paths/tables.rs`). The cross-origin case needs a server: the test serves its
`resources` from a fake one.

## Decision

### 1. Text

**The em box and the baselines.** Chromium's `top`, `middle` and `bottom` baselines use an em
box whose top above the alphabetic baseline is
`round64(size * typoAscent / (typoAscent + typoDescent))` px (in 1/64 px, the OS/2
`sTypoAscender` and `sTypoDescender`; 16 px Liberation Sans 12.40625, 24 px Liberation Serif
18.296875, 16 px Liberation Mono 12.234375): `top` is that distance, `bottom` is
`top - size`, `middle` is `top - size / 2`. `hanging` is 0.8 of the rounded ascent and
`ideographic` is minus the rounded descent (`TextBaseline::offset`, `BoxMetrics`). The rule
reproduces the 60 keys of `tm-baselines` (10 fonts, 6 baselines) and the pixel font in
`tm-press-start`; the first rule of ADR 0051 section 13
was 1 or 2 px off for the sans and serif families. `swb_text::FontMetrics` has the typographic
values (`typo_ascent`, `typo_descent`; a font without an OS/2 table uses its ascent and
descent). The baseline is rounded half up in device space, as for `fillText`.

**`measureText`** returns the members of Chromium 148: `width`, `actualBoundingBox{Left,Right,
Ascent,Descent}`, `fontBoundingBox{Ascent,Descent}`, `hangingBaseline`, `alphabeticBaseline`,
`ideographicBaseline` (no `emHeight*`, which the fork's Chrome 159 has). They are distances from
the alignment point of the call: the font box is the rounded ascent and descent moved by the
baseline (`fontBoundingBoxAscent = A - base`); the ink box is the union of the glyph boxes. A
glyph box is the bounds of its outline at the glyph's size, rounded out to whole pixels, placed
at the glyph's float position (Chromium takes the bounds from its font library; the 155 strings of
`tm-ink` agree). A glyph without ink has an empty box; empty boxes count only
if no glyph has ink, and then the box is the point of the last glyph; text without glyphs has
the box of the pen's point (at a baseline other than `alphabetic` its ascent is minus the
baseline offset). The text is prepared and charged as for `fillText`; the work of the task
bounds a text of 10 MB (zeros once the budget is used up).

**The text styles** are in `TextStyle` (state: saved, restored, reset):

- `letterSpacing`, `wordSpacing`: a CSS length in the form that Chromium accepts: a number with
  a unit, no space around it, no `0` without a unit, no `calc()`; a comment at the start or
  end is dropped; the unit is read without case and written in lower case; the getter writes
  the number with 6 significant digits (`1.12346px`, `1.00000e+8px`, `1.00000e-7px`). The units
  that need the viewport, a container or the line height are accepted and count as 0 px
  (listed in the backlog). The spacing follows each cluster; `wordSpacing` also follows
  U+00A0 and the other word separators. A spacing other than 0 turns off `liga` and `clig`.
- `fontKerning` (`none` turns `kern` off), `textRendering` and `lang`. Measured: the text is
  shaped word by word, so that no kerning pair involves a space, unless `fontKerning` is
  `normal` or `textRendering` is `optimizeLegibility` or `geometricPrecision` (then the whole
  text is one run). `optimizeSpeed` changes nothing, against the fork's guess. `lang` goes to
  the shaper; the getter gives `inherit` or the string.
- `fontStretch` and `fontVariantCaps`: set by the `font` setter from the shorthand, and
  separately by their own setters. Measured: setting `lang` builds the font again from the
  `font` string, which loses the stretch and a caps value other than `small-caps`. The
  `font` getter writes `small-caps` as the caps value says (and no stretch); its order is
  style, weight, `small-caps`, size, family, and `oblique` reads `italic`
  (`TextState::font_text`, `parse_canvas_font`).
- Caps without the font feature: `small-caps` and `petite-caps` draw the lower case as
  upper case at 0.7 of the size rounded to whole px (24 px gives 17 px); `all-small-caps` and
  `all-petite-caps` draw every character so, spaces too; `unicase` draws everything that is
  not lower case at the small size, in its own case; `titling-caps` changes nothing (the 56 keys of `tm-caps-sizes`
agree). A font
  with the feature (`smcp`, `pcap`, `c2sc`, `c2pc`, `unic`, `titl`) uses it.
- `direction` is `inherit` at first (Chromium; ADR 0051 had `ltr`) and reads back as the
  element's direction (`ltr` or `rtl`), also after the element's style changes.

**`strokeText(text, x, y[, maxWidth])`** strokes the outlines of the glyphs with the stroke
style and the line styles of ADR 0052, at the position of `fillText` (the same alignment,
baseline and rounding of y under a translation). A `maxWidth` narrower than the text is a scale
of the drawing in x: the pen is compressed with the glyphs (the stroke is built under the
compressed matrix). A width of exactly 1 device pixel is an outline, not a hairline (as
`strokeRect`; measured: the coverage is that of a 1 px outline). The work of the outline is
charged as for `stroke()`; a text of 5,000 characters with a `lineWidth` of 1e6 ends within
the budget.

### 2. Paths: `Path2D`, `roundRect`, `isPointInStroke`

A `Path2D` keeps its commands in user space (`PathCommand`: `moveTo`, `lineTo`, `closePath`,
`rect`, the curves, `ellipse` for `arc`, `arcTo`, `roundRect`, and `Push(matrix)` ... `Pop` for
`addPath`). The transform of the context applies when the path is used, so one path can be used
under several transforms. A use builds the device path with the canvas's own path methods
(`build_path`), so the rules of ADR 0051 section 10 hold (`arc` as a polygon, the negative
radius errors, non-finite numbers). The limit is 2^20 commands per path; further commands are
dropped (one warning per path), and `addPath` of a path that would pass the limit adds
nothing. A path that is copied, or added to itself, shares its commands until one changes
(`Rc::make_mut`), and an added path is moved, not copied, when it is built (a chain of 12,000
`addPath` calls builds in linear time). The heap of the script is charged the commands.

- `new Path2D(path | svgData)`: SVG path data goes through the SVG parser of the layout crate
  (`path_segments`): the segments before the first error, a lone move kept, at most 2^20.
  `EngineHost::svg_path` is the hook (the workers have it too). The parser (`svgtypes`)
  accepts a number with a trailing dot that Chromium does not (a departure).
- `addPath(path, matrix)`: a `DOMMatrix2DInit` (the errors of the matrix are the conversion's);
  a matrix with a non-finite number adds nothing; a non-`Path2D` is a `TypeError`.
- `roundRect(x, y, w, h, radii)`: one radius, or a list of 1 to 4 numbers or `DOMPointInit`
  (`undefined` and `null` in a list are the point 0, 0). The order of the checks is Chromium's:
  a count other than 1 to 4 is a `RangeError` always; a negative finite radius is one when the
  rectangle's numbers are finite (the message names `X-radius` or `Y-radius` for a point);
  then a number that is not finite as a `float` (also 1e300) makes the call do nothing.
  Radii that are longer than a side together are scaled down together; a negative width or
  height mirrors the corners; the shape is a closed subpath followed by a `moveTo` at the
  corner.
- `fill`, `stroke`, `clip`, `isPointInPath`, `isPointInStroke` take a `Path2D` first. The forms
  are told apart by the argument count as Chromium does: `isPointInPath(x, y)` with two
  arguments is the numbers form whatever `x` is; with three, a `Path2D` or `(x, y, rule)`;
  from four, the first must be a `Path2D`. The current path is not touched. The messages and
  the order of the `TypeError`s are measured (`path2d-draw`, `path2d-points`,
  `path-point-in-stroke`).
- A subpath without area (a line, a point) contains only its vertices: `isPointInPath` is true
  at the end of a line and false in its middle (measured; `raster::contains`).
- `isPointInStroke(x, y)` tests the point (canvas coordinates, not transformed) against the
  outline that `stroke()` would draw, with the line styles and dashes, built for the area
  around the point; a hairline uses its true width. A non-finite point, a singular matrix
  and a path past the work budget give false.

### 3. Patterns

`createPattern(image, repetition)` takes the sources of `drawImage` (`draw_source` and
`resolve_source`, with Chromium's own messages for `createPattern`: the type list of the
`TypeError` and the text of the `InvalidStateError` of a broken image): a canvas, an
`<img>`, and every source that `drawImage` learns later (step 8b adds `ImageBitmap` and SVG
images here without a change of the pattern). A video and a canvas that never made a context
give a transparent pattern; an image that is not complete gives `null`. The repetition is
`repeat` (also `null` and the empty string), `repeat-x`, `repeat-y` or `no-repeat`; another
value is a `SyntaxError` after the check of the image (Chromium's order).

The pattern keeps the pixels as they are when it is made (`Arc<Pixmap>`; a later draw into the
source canvas copies the canvas's pixels first) with the density of the image, so a
`CanvasPattern` is a snapshot. Its bytes are charged to the document's canvas budget once per
distinct pixels (`DocumentCanvasState::charge_shared`: the first pattern takes the bytes, the
last one gives them back); a pattern that does not fit is `null`, and 2,000 patterns of one
64 x 64 canvas cost 16 KiB. The heap of the script sees a sixteenth of the pixels, so that a
loop that makes patterns collects them.

`fillStyle` and `strokeStyle` take a pattern (the union `(DOMString or CanvasGradient or
CanvasPattern)`); the getter returns the same object (a table of the context, pruned like the
gradients' when no saved state holds the pattern). The canvas becomes not origin-clean when a
pattern of another origin's image is set as a style, not when it is made (measured: also for
`strokeStyle`, also when set inside `save()`; `reset()` keeps the flag and a new size clears
it; a pattern of a tainted canvas taints at the style). `setTransform` takes a
`DOMMatrix2DInit`; a non-finite number is an error of the conversion and the matrix of the
pattern stays.

### 4. Sampling of patterns

A device pixel takes the color of the image at the pattern point under its center: the
inverse of `ctm * patternMatrix * density` maps it, bilinear between the four nearest pixels
with `imageSmoothingEnabled`, the nearest pixel without, except that a mapping by a whole
translation reads pixels exactly. At a tile's edge the pixels of the other side are used where
the pattern repeats, transparent pixels where it does not. The sources are premultiplied; the
color is `Source::from_premul` with the global alpha. A fill with a pattern, a stroke, text
and a clip all use `Canvas::paint_shape`, so the composite operations apply as for a color
(measured for nine of them, `op *` keys). Chromium's filters differ from this bilinear
sampling by up to 255 levels in the pixels where a sample falls on a tile edge under a scale or a
rotation (the bounds are in the tolerance file: `pattern-repetition`).

## Limits and work

- A `Path2D` has at most 2^20 commands; a canvas path at most `MAX_POINTS` (ADR 0051).
  A use charges 8 units of work per command and the points of the path as before.
- SVG path data is parsed up to 2^20 segments; a string of 50 MiB does not parse past them.
- `measureText`, `fillText` and `strokeText` charge 24 units per character before shaping;
  `strokeText` charges the points of the outlines and the stroker's work.
- A pattern's pixels are charged once per image to the canvas budget (section 3).

Hostile cases (`tools/swbtools/hostile_cases/canvas_paths.py`, run in a debug build): a
`Path2D` of two million commands (1.9 s), SVG path data of 50 MiB (1.7 s), `addPath` of a path
to itself 40 times and 2,000 more times on the full path (2.6 s in a debug build before the
fix round; 0.66 s in release: past the limit the call returns before it copies the path), `measureText` of 10 MB ten times (4.3 s), patterns of canvases of
16,384 (no bitmap), 8,192 and 6,000 px a side, and 10,000 patterns of one canvas (0.1 s), `strokeText` with `lineWidth` 1e6 and 1e300 (1.2 s),
and 200,000 `roundRect` calls with `isPointInStroke` on 100,000 segments (1.5 s).

## Departures from Chromium 148 (listed in `canvas_text_paths/tables.rs`)

- Curves: the pixels at the edges of arcs, ellipses, Béziers and rounded corners, and the
  points of a grid within a pixel of such an edge (the polygons of ADR 0051 section 10).
- Strokes of text: the coverage of anti-aliased edges (up to 64 levels where two strokes meet in
  one pixel, a level of rounding elsewhere); strokes narrower than a pixel under a small scale.
  Measured cause, from swb's pixels (`SWB_TP_DUMP`) against the rows of `stroke-text-pixel-font`
  `plain` (48 x 16 px, `AB` at 8 px, width 1): 121 pixels differ. In 114 of them swb is one level
  below Chromium (`0x40`, `0x80`, `0xbf` for `0x41`, `0x81`, `0xc0`): Chromium's rasterizer
  rounds the coverage up. In 7 of them (the pixels at the edge where `A` meets `B`, and the
  inner corners of `A`) two half-covered stroke edges share one pixel: swb adds the areas
  (exact: `0xff`), Chromium gets `0xc0` (0.75, that is `1 - (1 - 0.5)(1 - 0.5)`) and `0xa1`
  against swb's `0xbf` at a corner. The same 7 pixels set the bound of 63 levels of the keys that draw
  `AB` at width 1. This is a difference of method (Chromium's coverage is not the exact area where
  outlines overlap in a pixel), not a fault of swb's join: `width2`, where no two edges share a
  pixel, is exact. swb keeps the exact area.
- Spacing: `letterSpacing` and `wordSpacing` are clamped to +-1e6 px (the work of the layout
  stays bounded); Chromium's limit at that size is not measured (backlog). `ex` and `ch` use
  the font's x-height and the advance of "0" (ADR 0053), as the page's CSS does.
- System fonts: Chromium hints the glyphs; the ink of a text differs by up to 5 % and its box
  by a pixel.
- Patterns: Chromium's sampling under a scale, a rotation or a fractional offset (section 4),
  and the tie at a tile edge with smoothing off.
- The own property names of `Path2D.prototype` come in alphabetical order (the generator sorts
  them); Chromium has `roundRect` after `addPath`.
- The SVG parser accepts `10.` as a number.
- Not done (backlog): reordering of right-to-left runs in canvas text, the units of
  `letterSpacing` that need the viewport, a cross-origin SVG image does not taint (step 8b),
  `drawFocusIfNeeded`.
