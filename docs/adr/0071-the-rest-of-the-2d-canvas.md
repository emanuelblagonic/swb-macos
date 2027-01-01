# ADR 0071: The rest of the 2D canvas

- Status: accepted (M26 step 7: sections 1 to 4; step 8a: sections 5 to 7; step 8b: sections 8 to 10)
- Date: 2026-12-27 (steps 8a and 8b: 2026-12-28)
- Applies to: `crates/canvas/src/` (`text.rs`, `measure.rs`, `path2d.rs`, `pattern.rs`,
  `paths.rs`, `path.rs`, `raster.rs`, `strokes.rs`, `document.rs`, `lib.rs`),
  `crates/web/src/canvas_2d.rs`, `crates/web/src/canvas_2d/` (`text_members.rs`,
  `path_members.rs`, `pattern.rs`, `styles.rs`), `crates/web/src/canvas_path2d.rs`,
  `crates/web/idl/canvas.idl`, `crates/text/src/metrics.rs`,
  `crates/style/src/cssom/canvas_font.rs`, `crates/layout/src/svg/path.rs`,
  `crates/engine/src/document/canvas_hooks.rs`; step 8a: `crates/canvas/src/layer.rs`,
  `crates/canvas/src/png.rs`, `crates/web/src/canvas_2d/effects.rs`,
  `crates/web/src/canvas_blob.rs`, `crates/style/src/cssom/canvas_filter.rs`,
  `crates/paint/src/canvas_export.rs`; step 8b: `crates/web/src/canvas_source.rs`,
  `crates/web/src/canvas_bitmap.rs`, `crates/web/src/canvas_offscreen.rs`,
  `crates/engine/src/document/canvases.rs`, `crates/engine/src/workers/host.rs`,
  `crates/paint/src/image.rs`, `crates/layout/src/replaced.rs`
- Amends: ADR 0051 (the canvas members that it says are missing: `measureText`, the text
  styles, `createPattern`, `Path2D`, `roundRect`, the shadows, `filter`, `toBlob`,
  `ImageBitmap`, `OffscreenCanvas` and `createImageBitmap`; SVG images as sources; the
  `top` baseline; `toDataURL` gave only PNG) and ADR 0052 (`strokeText`, `isPointInStroke`)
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

Step 7 measured Chromium 148: `tools/probes/canvas-2d-text-paths.json` (26 cases, 688 keys;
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

### 5. Shadows and `filter`

A draw call with a shadow or a filter (`DrawState::shadow`, `DrawState::filter`) does not take
the direct path. `Canvas::with_effects` (`layer.rs`) runs the call on a **layer**: a canvas
that holds only the window of the shape's device bounds, grown by the reach of the blur and the
filter and by 3 px for anti-aliasing, and cut to the part that can reach a pixel of the canvas
inside the clip (the clip's bounds). The layer starts with the transform of the context shifted
by the window's origin, no clip, no shadow, no filter and the source-over operation; the global
alpha, the styles and the line styles are those of the call. Calls without effects keep the old
path. The window makes a draw cost what its shape covers: 100,000 fills of 8 x 8 px with a shadow
in one task end in 0.4 s (release build, hostile case `canvas-effects-many-small-shadows`). A test
(`windowed_layers_give_the_pixels_of_whole_layers`) draws a scene with layers of the whole
canvas and with windows and compares the pixels.

The order is the standard's ("shadows", "filters"): the layer is filtered first
(`ctx.filter`), then the shadow is made from the alpha of the **filtered** layer, composited
first with the shadow color and the composite operation, then the layer itself with the same
operation and the clip. The shadow of a shape outside the canvas that shadows into it is drawn
(the shadow has its own window, moved by the offset). The offsets are canvas pixels, not
transformed (measured: `fx-shadow-state` `translate`, `scale`, `rotate`, `skew`). The shadow
takes its alpha from the layer, so the global alpha and the alpha of the style multiply with the
shadow color's alpha (measured: `alpha_both`, `global_alpha`). An unbounded operation (`copy`,
`source-in`, `destination-in`, ...) acts on the whole clip for the shadow and for the layer
(measured: `op *`, `copy_full`, `dest_out_full`).

- `shadowColor`, `shadowBlur`, `shadowOffsetX`, `shadowOffsetY`: a value that is not finite is
  ignored, and so is a negative `shadowBlur`; the numbers are `float`s (measured: `1e300` reads
  back as `3.4028234663852886e+38`, `0.1` as `0.10000000149011612`). `shadowColor` is a color
  as `fillStyle` takes it (the same getter, `currentcolor` is the element's color when it is
  set). A shadow is drawn if the color is not transparent and the blur or an offset is not 0.
  The state of `save()`, `restore()` and `reset()` holds all four and `filter`.
- **The blur** has a standard deviation of `shadowBlur / 2`, at most 256 (`MAX_SIGMA`). Below
  a deviation of 8 it is the Gaussian kernel itself: the weights are the integral of the density
  over each pixel, three deviations to each side, two passes in 16-bit fixed point. From 8 it is
  the three box blurs of CSS `blur()` (the kernel would be 50 taps or more, and the boxes agree
  within 1 level there; `b20` and `b100` of the probe). Measured in Chromium 148 (probe
  `fx-shadow-fill-blur`): the edge of a wide shape follows the Gaussian within 3 levels from
  `shadowBlur` 2 (the box blurs were 4 levels short in the tails at `shadowBlur` 4 and blurred
  nothing below a deviation of 1.6). A thin or small shape keeps more of its peak in Chromium (a
  1 px point at `shadowBlur` 2: alpha 57 against 37), and `shadowBlur` 1 keeps the pixels of the
  shape at their alpha and puts 17 % of it in the next pixel outside. The cause is not known:
  the point needs a deviation of about 0.8 where the edges of wide shapes need 1, so no single
  linear kernel gives both (a backlog item names the probe cases that can find it). These are
  departures with bounds of up to 40 levels (`TINY_BLUR`, `SHADOW_BLUR` in the tables).
- **`filter`** is a CSS `filter` list (`parse_canvas_filter` of `swb-style`: the property
  parser and the computing of the style system). The setter ignores a string that is no list
  (measured: `blur(2)`, `blur(-1px)`, `inherit`, `foo`, `""`, `none none`, a `var()`), accepts
  `calc()` and `url()`, and keeps the string as it was set: the getter returns it unchanged
  (`BLUR(2PX)`, `blur( 2px )`, `blur(1em)`; probe `fx-interface`). `none` is the initial value.
  The functions are those of the CSS filter code of `swb-paint` (ADR 0033 and the box blurs of
  its `blur()`): `blur()`, `brightness()`, `contrast()`, `drop-shadow()`, `grayscale()`,
  `hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()`, one device pixel per canvas
  pixel and the lengths in canvas pixels, not transformed (a `blur(2px)` under `scale(2)` is
  2 px). A `url()` reference does nothing: Chromium draws the shape unfiltered for a missing
  target and for a `data:` URL (measured), and a reference to an SVG filter of the page is not
  measured. **`em` is the size of the context's `font` at the time the filter is set** (10 px
  at first), not the element's `font-size` (measured with an element of 6 px and with `font` set
  before and after the filter: `em_shadow_*`); `rem` is 16 px; `currentcolor` (and the default
  color of `drop-shadow()`) is the element's `color`, black for a canvas outside the document.
  The filter is parsed when it is set; the lengths do not change when the style or the font
  changes later. The filter applies to `fillRect`, `strokeRect`, `fill`, `stroke`,
  `fillText`, `strokeText` and `drawImage`; `clearRect` and `putImageData` ignore it (measured:
  `clear_rect`, `put_image_data`).
- **Taint.** Chromium 148 taints a canvas that drew a `drop-shadow()` with `currentcolor` (or
  without a color), so that its pixels cannot be read, also after `reset()`. swb does not copy
  that: the pixels can be read (a departure; the color is checked in
  `drop_shadow_currentcolor_is_the_color_of_the_canvas`). A `url()` filter does not taint.

### 6. `toBlob` and the JPEG and WebP exports

`canvas.toBlob(callback, type, quality)` and `toDataURL(type, quality)` serialize the bitmap
(`crates/web/src/canvas_blob.rs`, HTML "serializing bitmaps"). The `type` is read without case:
`image/jpeg`, `image/webp`; every other type, also an empty one and a `type` with parameters
(`image/jpeg; q=1`), gives a PNG (measured). `quality` counts only if it is a number from 0 to
1; every other value is the default, which is 0.92 for a JPEG (measured: `q_bad_is_default`).
PNG ignores it.

- **JPEG** (`swb_paint::encode_jpeg`, the `image` crate): the pixels are the premultiplied RGB,
  so transparent pixels are black and a half-transparent one is its color over black (measured:
  `bare image/jpeg`, `jpeg_pixels`). The encoder does not subsample the chroma; Chromium's at
  the default quality does, so that the pixels of an image with sharp color edges differ by up
  to 172 levels (a departure with bounds; `jpeg_q1_pixels` is within 2 levels).
- **WebP** (`encode_webp`): lossless, with the straight alpha. Chromium's is lossy below quality
  1 and lossless at 1 (measured: `webp_q1_pixels` equals the PNG's); swb's pixels are always
  exact, so a script that decodes the file gets the canvas's pixels.
- **The bytes are not Chromium's** (the tests compare decoded pixels, the type of the blob and
  the first bytes: `ffd8ff`, `RIFF....WEBP`, the PNG signature).
- **`toBlob`** encodes at the call (the file is of the bitmap at that moment, measured:
  `snapshot_at_call`), makes the `Blob` and queues a task that calls the callback with the blob,
  or `null` for a canvas of size 0 or a bitmap that swb does not have or that the budget does not
  allow to encode. The task is due 2 ms of page time after the call: in Chromium the callback
  comes after a `setTimeout(0)` and a message that were queued with it and before a timer of
  30 ms (measured: `order`); calls run in order (`fifty`); the callback's `this` is the window
  and an exception in it is reported (`throws_in_callback`). The callback and the blob are
  traced by the event loop (`EventLoop::blobs`); the blob's bytes count in the script heap from
  the call, so the heap limit bounds what waiting callbacks hold (the work budget refuses the
  encode first: 100,000 calls on a 4,096 x 4,096 canvas in one task give 5 blobs and 99,995
  `null`s, 184 MiB). A missing or non-function callback is a
  `TypeError` with Chromium's messages (`fx-interface`).
- **A canvas that is not origin-clean** throws `SecurityError` (message "Tainted canvases may not
  be exported.", prefixed as the other members) from `toBlob` and `toDataURL`, for every type
  (`fx-blob-taint`; a new size clears the flag, `reset()` does not). The check is before the
  callback is queued.
- **A canvas without a context** is a transparent bitmap of its size (a JPEG of it is black), made
  and charged like a canvas for the encoder; a WebGL canvas gives its drawing buffer (feature
  `webgl`).

### 7. Limits of the exports

`Canvas::encode_allowed` takes the work and the memory of a JPEG or WebP encoder from the task's
and the document's budgets before the encoder runs: 8 units of work a pixel (measured in a release
build on 16.7 Mpx: 15 to 35 ns a pixel for a JPEG, 3 to 7 ns for a WebP, 6 ns for a PNG at 3
units; `LOSSY_PIXEL_WORK`), and 5 bytes a pixel for a JPEG (the RGB copy and the file) or 12 for a
WebP (the straight copy, the encoder's arrays and the file; measured peak 16 B/px with the input),
held until the file is made and then given back. A task exports about 33 Mpx (a canvas of 5,800 x
5,800); one of 8,192 x 8,192 gives `data:,` (and `null` from `toBlob`) with one warning, and the
next task can export a smaller one. The WebP of a canvas needs 12 bytes a pixel besides the bitmap
of the 512 MiB of the document: about 21 Mpx. The WebP format holds at most 16,383 px a side: a
wider or higher canvas gives `data:,` and `null` as WebP (a canvas of 32,767 x 100 px exports as
JPEG and PNG). A PNG keeps its limits (ADR 0051 section 7).

### 8. `ImageBitmap`, `createImageBitmap` and `OffscreenCanvas`

**Sources** (`crates/web/src/canvas_source.rs`, shared by `drawImage`, `createPattern` and
`createImageBitmap`): an `HTMLCanvasElement` (also one without a context: transparent, of its
size), an `OffscreenCanvas`, an `ImageBitmap`, an `HTMLImageElement` (raster or SVG, section 9),
and for `createImageBitmap` also an `ImageData` and a `Blob` (or `File`). An `HTMLVideoElement`
and an SVG `image` element are sources that draw nothing: swb gives no video frame, so
`createImageBitmap` of a video is an `InvalidStateError`, as in Chromium for a video without
data (departure for a video that plays). The `TypeError` for another value names the types in
Chromium's order, which differs by member (`drawImage` of a window context, `drawImage` of an
offscreen context and `createPattern`, `createImageBitmap`: measured, `bm-sources`,
`oc-worker`).

**`createImageBitmap(image, options)` and `(image, sx, sy, sw, sh, options)`** are on `Window`
and `WorkerGlobalScope` (the mixin `WindowOrWorkerGlobalScope`, `[SwbCustom]`). Measured in
Chromium 148 (probe `canvas-2d-bitmaps.json`, 16 cases with the `svg-bitmap-size` case of the fix round, three byte-identical runs):

- Every error is a rejection. No argument: `TypeError` "1 argument required"; three or four
  arguments: `TypeError` "Overload resolution failed."; two arguments with a number as the
  options: `TypeError` for `ImageBitmapOptions`; a seventh argument is ignored. The source type
  is checked first, then the crop, then the options (read in the order `colorSpaceConversion`,
  `imageOrientation`, `premultiplyAlpha`, `resizeHeight`, `resizeQuality`, `resizeWidth`).
- The crop numbers are `long`s that wrap (not enforced): `2^32 + 1` is 1, `NaN` is 0, a fraction
  is cut toward 0. A width or height of 0 is a `RangeError` "The crop rect width is 0."; a
  negative size moves the origin (`[3, 2, -2, -2]` is the rectangle at 1, 0). The part outside
  the image is transparent black.
- `resizeWidth` and `resizeHeight` are `[EnforceRange] unsigned long` (`TypeError`s of the
  converter); a value of 0 (also `null`) is an `InvalidStateError` "The ImageBitmap could not be
  allocated." (as a size past the limits of a bitmap). With one of them given, the other keeps the
  ratio of the crop and is rounded up (`3 x 2` with `resizeHeight: 1` is `2 x 1`).
- `resizeQuality`: `pixelated` is nearest neighbour; `low`, `medium` and the default are
  bilinear (equal in Chromium); `high` is the bicubic filter of `imageSmoothingQuality`. A crop
  that is resized is cut out first, so that the resize does not read the pixels around it.
- `imageOrientation: "flipY"` flips after the crop. The Exif orientation of a file is applied
  for `"from-image"`, `"none"` and the default alike (the three give the same pixels: measured
  for all eight orientations, `bm-exif`; M25 step 4 decodes it). `premultiplyAlpha` and
  `colorSpaceConversion` change no pixel that a canvas can read (measured), so swb stores
  premultiplied sRGB pixels for every value.
- The source is read at the call: a canvas or an `ImageData` that changes after it does not change
  the bitmap. A bitmap without a crop, flip or resize shares the pixels of its source (they are
  immutable; a canvas copies its bitmap at the next draw).
- Errors of the sources (`InvalidStateError`, no "Failed to execute" prefix for the decoder):
  a canvas of width or height 0 "The image source's width is 0." (the width first); an
  `OffscreenCanvas` without a context "The ImageBitmap could not be allocated."; an image that is
  not complete, has no `src`, a video, a closed bitmap or an SVG `image` element "The image source
  is not usable."; a broken image "The HTMLImageElement provided is in the 'broken' state."; a
  blob that is no raster image (also an SVG blob) "The source image could not be decoded."; an
  `ImageData` with a detached buffer "The source data has been detached.".
- The bitmap keeps the origin-clean flag of its source; a bitmap of a tainted canvas, and a bitmap
  of a cross-origin image, taint a canvas that draws them (`bm-taint`).

**`ImageBitmap`** has `width`, `height` and `close()`; `close()` makes the sizes 0 and frees the
bytes at once (twice is fine). `drawImage` and `createPattern` of a closed bitmap throw an
`InvalidStateError` "The image source is detached" (also before the check of the repetition
string), `createImageBitmap` of it "not usable". It is no message value in M26: `postMessage` and
`structuredClone` of a bitmap throw a `DataCloneError` (departure).

**`OffscreenCanvas`** (`canvas_offscreen.rs`) is an `EventTarget` in windows and dedicated
workers. `new OffscreenCanvas(w, h)` takes two `[EnforceRange] unsigned long`s (Chromium 148:
32 bits; the fork's 64 are Chrome 159's); `width` and `height` set the size, which clears the
bitmap and resets the context state. `getContext('2d', options)` makes an
`OffscreenCanvasRenderingContext2D` (the same object at each call; `getContextAttributes()` and
the settings as for the element, `alpha: false` makes an opaque canvas); its members are those
of `CanvasRenderingContext2D` without `drawFocusIfNeeded` (the two interfaces include the same
mixins, and the members are implemented once, `context_members!` in `canvas_2d.rs`; `canvas` is
the `OffscreenCanvas`). The other types of the enumeration (`bitmaprenderer`, `webgl`, `webgl2`,
`webgpu`) answer `null`: swb has none of these contexts there; a value outside the enumeration is
a `TypeError` of Chromium's message. `currentcolor` is black; a `font` with a relative unit
takes the initial style. Text, shadows, `filter`, patterns and `Path2D` work as in a window; a
worker has system fonts for canvas text (`WorkerHost::with_canvas_fonts`, loaded at the first
use).

- `transferToImageBitmap()` gives the bitmap as an `ImageBitmap` and leaves a transparent one;
  the state of the context stays (measured). Without a context it is an `InvalidStateError`
  "Cannot transfer an ImageBitmap from an OffscreenCanvas with no context"; with a size of 0 (or
  past the limits) an `UnknownError` "ImageBitmap construction failed" (the fork said
  `InvalidStateError`).
- `convertToBlob({type, quality})` encodes at the call (as `toBlob`, section 6) and settles its
  promise in a later task, after a `setTimeout(0)` that was queued with it (`order`: `sync, micro,
  t0, blob`; the delay is that of `toBlob`). `quality` is 1 by default (a JPEG of `{quality:
  undefined}` is the one of quality 1) and a value outside 0 to 1 is 0.92. The rejections:
  `IndexSizeError` "The size of "OffscreenCanvas" is zero." (first), `InvalidStateError`
  ""OffscreenCanvas" has no rendering context.", `SecurityError` "Tainted "OffscreenCanvas" may not
  be exported." for a canvas that is not origin-clean. An encoder that the budget refuses is an
  `EncodingError` (not measurable).
- An `OffscreenCanvas` as a source: a draw of it needs a size (`InvalidStateError` "The image
  argument is an OffscreenCanvas element with a width or height of 0."); without a context it is
  transparent; it can draw itself.

### 9. SVG images on canvases

`drawImage`, `createPattern` and `createImageBitmap` took no pixels of an SVG `<img>`: the engine
decodes an SVG image to a vector tree, which has no raster. Now `image_pixels(node,
default_size)` answers `ImageDraw::Vector` with the size at which the image draws by default,
and `vector_pixels(node, image, size)` renders it at `size` pixels (the fork's design, adapted;
`swb_paint::DecodedImage::vector_pixels`, with the cache of the page's renderings and at most 8
Mpx; a larger request renders fewer pixels, which the draw scales).

- **The size at which an SVG image draws** (the "concrete size", `NaturalSize::concrete`):
  both sides if it has a width and a height; one side and a ratio (`viewBox`) give the other;
  only a ratio is contained in the default size; one side without a ratio takes the default for
  the other (`width="20"` gives 20 x H); none takes the default. The default is the size of the
  canvas that draws (measured: `svg-draw`; `box` with a 2 x 4 `viewBox` draws 150 x 300 on a 400
  x 300 canvas and 20 x 40 on one of 120 x 80); for `naturalWidth`, `naturalHeight` and `width`
  of an image that is not in the document it is 300 x 150 (`box`: 75 x 150, `wide-box`: 300 x
  75). Before step 8b `naturalWidth` of such an image was 0, and `new Image().width` was 0 after
  `onload` (an image that is not rendered has its attribute or its natural size).
- **The pixels**: the rendering is at the size that the call needs: the 3 argument form at the
  natural size times the scale of the transform, the 5 argument form at the destination, the 9
  argument form at the destination over the source rectangle (`zoom`), so an enlarged SVG stays
  sharp. A pattern draws at the natural size without the transform of the context
  (`createPattern`: `1`), `createPattern` of an image of size 0 is `null`.
- **`createImageBitmap`** (measured: `svg-bitmap`): the size is that of the SVG, and
  `resizeWidth` and `resizeHeight` render it at that size (not scaled up from a raster). An SVG
  with a width of 0 or a height of 0 is an `InvalidStateError` "The image source's width is 0."; one
  without both a width and a height is "The image element contains an SVG image without
  natural dimensions, and no resize options are specified." unless both `resizeWidth` and
  `resizeHeight` are given, and then its bitmap is transparent (Chromium 148, measured: an SVG with only a `viewBox` gives a
  blank bitmap; swb does the same). The bitmap of a whole image (no crop, flip or resize
  option) has the rounded natural size (`100.5 x 20.5` gives 101 x 21), also where the render is
  capped (8 Mpx, 16,384 a side): the call scales the capped render to that size. A natural size that
  `bitmap_size_allowed` refuses (after rounding: 40000 x 10, 100000 x 100, 20000 x 20000, or
  less than 0.5) rejects with "could not be allocated" before any render; Chromium 148
  makes bitmaps of these sizes (departure, probe case `svg-bitmap-size`). A crop or a resize of
  such an image works. An SVG `Blob` is "could not be decoded"; an SVG image of another
  origin taints the bitmap; so does a canvas that drew one.
- **Taint** (`svg-taint`, `svg-sources`): an SVG of the same origin, a `data:` and a `blob:` URL
  do not taint; one of another origin, also after a redirect, and also if the server allows
  CORS but the image has no `crossorigin`, does. The images do not make CORS requests yet, so a
  cross-origin image with `crossorigin="anonymous"` stays tainted (departure, backlog).

### 10. Memory and limits of bitmaps

- Bitmaps, patterns and offscreen canvases count in the canvas budget of their realm: 512 MiB for
  a document, and for the dedicated workers of one page together (each worker has a state of
  its own, `WorkerHost::canvas_budget`, whose bytes also count against the page's
  `SharedCanvasBytes`, an atomic counter in `WorkerPool`; `reserve_bytes` takes from both and
  `ByteCharge` gives back to both). Before this, each worker had 512 MiB: 12 workers with two
  canvases of 8,192 x 8,192 reached 6.3 GiB.
  A bitmap charges `4 x width x height` bytes when it is made, a pattern once per image
  (section 3), a canvas its bitmap. A request past `MAX_SIDE` (32,767), `MAX_PIXELS` (2^26) or
  the budget makes no bitmap: `createImageBitmap` rejects, a canvas of that size draws nothing
  and reads transparent black. Every size from a page is checked before any allocation
  (`swb_canvas::bitmap_size_allowed`).
- The script heap sees a share of the pixels (one sixteenth), so that a loop that makes
  bitmaps, patterns or canvases collects the dead ones; a full budget runs one collection and
  tries again (`collect_for_canvases`), at most once for each `max(heap /
  GC_RETRY_HEAP_DIVISOR, GC_RETRY_BYTES)` of allocation (the share of pixels in the heap is
  `PIXELS_HEAP_DIVISOR`, both in `canvas_source.rs`), so that a page that really is over its budget does not collect at each call. The
  fork also searched for canvas elements that left the document; swb does not (a canvas element
  of the document stays until the page goes).
- A bitmap made with a crop, flip or resize draws once into a canvas of its size; the draw is
  charged to the work of the task as any draw (`TASK_PIXELS`).
- The decoder of a `Blob` reads the size from the header first (`bitmap_size_allowed`) and has
  its own limits (64 Mpx).
- An SVG render has no budget of its own per task: each call asks for one render within the
  limits of the frame (`MAX_FRAME_WORK`) and 8 Mpx, and the time limit of the task ends a script
  that asks for thousands (backlog).

Hostile cases of step 8b (`tools/swbtools/hostile_cases/canvas_bitmaps.py`, debug build):
`createImageBitmap` 100,000 times held by the promises and 100,000 one at a time (2.7 s, 638 MiB),
sizes of 65,535 x 65,535 and 2^32 - 1 (0.05 s), `OffscreenCanvas` of 32,767 x 2,048 made 200 times
in a worker (1.4 s, 337 MiB), `convertToBlob` 10,000 times and 200 awaited on a canvas of
2,000 x 2,000 (0.6 s), an SVG image of 1,000,000 elements (past the limit of 8 MiB: it does
not load, 1,000 draws throw) and one of 20,000 elements drawn 150 times (about 7 s), and SVG
images nested 30 deep (4 s; the inner images are left out by the limit of elements).

## Limits and work

- A `Path2D` has at most 2^20 commands; a canvas path at most `MAX_POINTS` (ADR 0051).
  A use charges 8 units of work per command and the points of the path as before.
- SVG path data is parsed up to 2^20 segments; a string of 50 MiB does not parse past them.
- `measureText`, `fillText` and `strokeText` charge 24 units per character before shaping;
  `strokeText` charges the points of the outlines and the stroker's work.
- A pattern's pixels are charged once per image to the canvas budget (section 3).
- A layer of a shadow or a filter is charged `2 x` its pixels (the clear and the composite) and
  8 units for each point of the current path that it copies, before it is made; the blur of a
  shadow one unit a pixel per offset of the kernel (3 to 49 units) or `6` (boxes) over the bounds of the layer's content grown
  by the reach, and the filter its own work (`CanvasFilter::work`). The pixels of a filter's
  scratch buffer and a shadow's planes (4 bytes a pixel) count against the document's canvas
  memory while they exist; a layer that does not fit is not drawn, with one warning. A layer
  past `MAX_PIXELS` or `MAX_SIDE` is not made. `shadowBlur` and the offsets are `float`s and
  the deviation is capped at 256, so `1e9` and `1e300` act as 256 px and as an offset beyond
  the canvas.

Hostile cases of step 8a (`tools/swbtools/hostile_cases/canvas_effects.py`, release build):
`shadowBlur` 1e9 with offsets of 1e300 on a canvas of 16,384 x 4,096 (0.5 s, 581 MiB), a filter of
1,000 `blur()` functions, one of 1,000,000 functions and strings of 10 MB (0.5 s, 384 MiB),
`toBlob` 10,000 times in a loop (0.4 s), the JPEG and WebP exports of an 8,192 x 8,192 canvas
(refused, 0.4 s with a smaller one that runs) and 100,000 fills of 8 x 8 px with a shadow in one
task (0.4 s).

Hostile cases of step 7 (`tools/swbtools/hostile_cases/canvas_paths.py`, run in a debug build): a
`Path2D` of two million commands (1.9 s), SVG path data of 50 MiB (1.7 s), `addPath` of a path
to itself 40 times and 2,000 more times on the full path (2.6 s in a debug build before the
fix round; 0.66 s in release: past the limit the call returns before it copies the path), `measureText` of 10 MB ten times (4.3 s), patterns of canvases of
16,384 (no bitmap), 8,192 and 6,000 px a side, and 10,000 patterns of one canvas (0.1 s), `strokeText` with `lineWidth` 1e6 and 1e300 (1.2 s),
and 200,000 `roundRect` calls with `isPointInStroke` on 100,000 segments (1.5 s).

## Departures from Chromium 148 (listed in `canvas_text_paths/tables.rs`; for step 8a in
`canvas_effects/tables.rs`, with their bounds in `data/canvas-2d-effects-tolerances.tsv`)

Step 8a (probe `tools/probes/canvas-2d-effects.json`, 11 cases, answers in
`crates/engine/tests/data/canvas-2d-effects.json`, three byte-identical runs;
`crates/engine/tests/canvas_effects.rs`):

- The blur of thin and small shapes and `shadowBlur` 1 (section 5); the bounds are up to 40 levels
  at the edge of a shadow of blur 1, 8 levels for the other blurs of a wide shape, up to 38 for
  the text keys (glyph strokes of 2 px).
- The same arcs, rounded corners, sloped edges and image samplers as in the departures of step 7
  and of ADR 0051 (up to 87 levels for an arc's edge pixels).
- `blur()` of a filter is the box approximation of the CSS filter code (ADR 0033): up to 3 levels against
  Chromium's Gaussian; the color matrices differ by a level of rounding in some pixels.
- JPEG without chroma subsampling; WebP always lossless (section 6).
- `drop-shadow()` with `currentcolor` does not taint the canvas (section 5).
- The members of `HTMLCanvasElement.prototype` come in alphabetical order; `captureStream` and
  `transferControlToOffscreen` are not there.
- The order of the callback of `toBlob` is by a delay of 2 ms (section 6); Chromium's depends on
  its encoder thread.

Step 8b (probe `tools/probes/canvas-2d-bitmaps.json`, 16 cases, answers in
`crates/engine/tests/data/canvas-2d-bitmaps.json`, three byte-identical runs;
`crates/engine/tests/canvas_bitmaps.rs`, the tables in `canvas_bitmaps/tables.rs`):

- No WebGL, `bitmaprenderer` or `webgpu` context on an `OffscreenCanvas` (`getContext` answers
  `null`); no `drawFocusIfNeeded`; `transferControlToOffscreen` and the transfer or clone of an
  `OffscreenCanvas` or `ImageBitmap` in a message do not exist.
- A video gives no frame, so it is no source of pixels.
- An SVG image without a `viewBox` and without both a width and a height (`none`, `width`,
  `height` in the probe) draws its percentages against 100 px (usvg), not against the size that
  the canvas draws it at (Chromium): the content is too small. With a `viewBox`, or with both
  sizes, the boxes of the red and blue quarters are equal for 3, 5 and 9 arguments, a scaled
  context and patterns.
- `<text>` and `foreignObject` of an SVG image are not drawn (ADR 0011; they are since ADR 0217 and ADR 0225).
- A box of visible pixels of a rotated or fractionally sized SVG rendering is 1 px off at an
  anti-aliased edge.
- The bilinear sampling of `createImageBitmap` with a resize and of `drawImage` differs by up
  to 4 levels; the blur of a shadow on an `OffscreenCanvas` as in section 5.
- A fill color is not converted to a `display-p3` canvas (as for the element).
- An image with `crossorigin` of another origin taints the canvas (no CORS for images).

Step 7:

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
  `letterSpacing` that need the viewport, `drawFocusIfNeeded`.
