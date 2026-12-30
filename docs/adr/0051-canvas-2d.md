# ADR 0051: Canvas 2D

- Status: accepted (2026-12-08)
- Date: 2026-12-08
- Amended by ADR 0071 (M26 step 7): `strokeText`, `measureText`, the text drawing
  styles, the baselines `top`, `middle` and `bottom` of every font, `Path2D`,
  `roundRect`, `isPointInStroke` and patterns exist; (M26 steps 8a and 8b) shadows,
  `filter`, `toBlob`, the JPEG and WebP exports, `ImageBitmap`, `OffscreenCanvas` and SVG
  images exist (ADR 0071 sections 5 to 10). The parts of this ADR that say they do not are
  marked below.

## Context

Target 12 (iso3200.net/super-on-and-off-road, M18) is a racing game that
draws everything into one 480 x 300 `<canvas>` with the Canvas 2D API and
scales it to the window with `image-rendering: pixelated`. Until M18 swb had
no Canvas 2D: `getContext('2d')` returned `null` (M12). The game's loading
makes 3.4 million `fillRect` calls, each after a `fillStyle` set of a hex
string; a race frame makes about 1,200 `fillRect`, 700 `globalAlpha` sets,
50 `drawImage` calls (four with `lighter`, `multiply`, `screen` and
`destination-out`), 16 `fillText`, paths, clips and gradients (`docs/milestone-records.md`,
M18 "Step 1 results").

Step 1 measured Chromium 148's rules: 105 probe cases (106 with the case
of step 2b) in `tools/probes/canvas-2d.json` with byte-exact answers in
`crates/engine/tests/data/canvas-2d.json` (step 1 notes, section 3). This
ADR records the structure of Canvas 2D in swb, the arithmetic that gives
Chromium's bytes, the rendering of a canvas, the limits, and the order of
the later steps. Step 2a (this ADR's first implementation) has the state,
`fillRect`, `clearRect`, the composite operations, the pixel transfers, the
canvas element in rendering and `image-rendering`. Step 2b adds `drawImage`
(section 9). Step 3 adds paths, `clip`, gradients and `isPointInPath`
(section 10).

## Decisions

### 1. Where the bitmap and the state live: the crate `swb-canvas`

A new crate, `crates/canvas` (`swb-canvas`), holds `Canvas`: the bitmap and
the drawing state of one canvas element with its 2D context, and every
drawing operation. It depends on `tiny-skia` (the bitmap type), `log`, and
since step 4 on `swb-text` (the glyphs of `fillText`) and `flate2` (the
PNG of `toDataURL`): no DOM, no script engine, no style. So the arithmetic is tested
without JavaScript (its unit tests run all 26 composite tables of the probe
answers through the canvas), and the dependency rules hold:

- `web` (the bindings) converts a script's arguments and calls `Canvas`;
- `engine` makes the canvases (`EngineHost::new_canvas`), keeps them by
  element in its document state (`document/canvases.rs`) and gives their
  bitmaps to paint as images;
- `paint` knows nothing of canvases: a canvas is the image of its node.

The canvas object is shared: `Rc<RefCell<Canvas>>`, held by the engine's
table (to paint it) and by the script's context object (its host data), so
that a draw goes from the generated glue to the canvas with no look-up by
node, and a context of a canvas in another document draws into its own
canvas. A module of `web` would have made the engine ask the script runtime
for the pixels before each frame (the runtime is lent during tasks, and a
page has several runtimes); a module of `engine` would not be callable by
the bindings (`web` does not depend on `engine`).

The colors come from swb's CSS color parser through `swb_style`
(`parse_canvas_color`, `canvas_color_parts`, `canvas_color_text`): the
bindings resolve a color to straight 8-bit RGBA and keep the text of a
color that serializes in its own form (`color()`, `lab()`, mixes);
`swb-canvas` stores what it gets.

### 2. The interface

`crates/web/idl/canvas.idl` has `CanvasRenderingContext2D` copied from the
HTML standard with its mixins, cut to the members of the steps done (a
member that is not there does not exist for scripts, ADR 0028 section 5).
Step 2a: `canvas`, `getContextAttributes()` (with Chromium's
`toneMapping`), `save`, `restore`, `reset`, `isContextLost`, the transform
methods (`setTransform` with six numbers or a `DOMMatrix2DInit`,
`getTransform` as a new 2D `DOMMatrix`), `globalAlpha`,
`globalCompositeOperation`, `imageSmoothingEnabled`,
`imageSmoothingQuality`, `fillStyle`, `clearRect`, `fillRect`,
`createImageData` (both forms), `getImageData`, `putImageData` (3 and 7
arguments). Step 2b: `drawImage` (section 9), declared as one `[SwbCustom]`
operation (the bindings tell the 3, 5 and "9 or more" argument forms apart
by hand; 0, 1, 2, 4, 6, 7 and 8 arguments are a `TypeError`, as in Chromium).
Step 3: `beginPath`, `closePath`, `moveTo`, `lineTo`, `quadraticCurveTo`,
`bezierCurveTo`, `arcTo`, `rect`, `arc`, `ellipse`, `fill`, `clip`,
`isPointInPath` (no `Path2D`, `roundRect` or `isPointInStroke`),
`createLinearGradient`, `createRadialGradient`, `createConicGradient` and the
interface `CanvasGradient` with `addColorStop` (no `createPattern`:
`CanvasPattern` does not exist in M18). Step 4: `fillText`, `font`,
`textAlign`, `textBaseline`, `direction`, `stroke()` and `strokeText()` (the
last two draw nothing, section 13), `toDataURL` on the canvas element, and
`document.fonts` (`FontFaceSet` and `FontFace`, section 13).

- `getContext('2d')` makes the context at the first call and keeps it in
  the element's side table (`Slot::Canvas2d`): the same object on every
  call, also with other options. Other ids return `null` (no WebGL,
  `bitmaprenderer` or `OffscreenCanvas` in M18); with a 2D context the
  WebGL ids do not fire `webglcontextcreationerror`.
- `{alpha: false}` makes an opaque canvas (opaque black; `clearRect` clears
  to opaque black).
- Setting `width` or `height`, also to the old value and also with
  `setAttribute` or `removeAttribute`, resets the bitmap and the state
  (`canvas_2d::size_attribute_changed`, called from the attribute change
  steps of `dom/attrs.rs`). The layout reads the size from the attributes,
  as before.
- `fillStyle` is `[SwbCustom]`: a short Latin-1 string is copied to the
  stack; a hex color (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`) is parsed
  there, another string comes from the context's cache of parsed strings
  (256 entries); so the setter allocates nothing in the game's form. An
  invalid string keeps the old value; a Symbol throws; another value is
  converted with `ToString`. `currentcolor` is the canvas element's `color`
  at the time of the set (black without a style).
- The type of `fillStyle` is `(DOMString or CanvasGradient)` (step 3; the
  standard's union has `CanvasPattern` too). A `CanvasGradient` object is
  assigned by reference and `ctx.fillStyle === g` holds: the state keeps the
  gradient (`Rc<Gradient>`), the context object keeps the script's object of
  each gradient that was assigned in a table (traced by the garbage
  collector); when the table has 64 or twice the size it had after the last
  pruning, the objects of gradients that no saved state holds are dropped, so
  a loop that makes a gradient per frame holds no more than a few. The
  gradient's stops are shared: `addColorStop` after the assignment changes
  later fills, as in the standard.

### 3. Pixel format and library

The bitmap is premultiplied 8-bit RGBA in a `tiny_skia::Pixmap` behind an
`Arc` (Chromium's results show premultiplied 8-bit storage:
`rgba(10,20,30,0.002)` reads back `00000001`). A frame takes a snapshot by
cloning the `Arc`; the next draw copies the pixels (`Arc::make_mut`) only
while a frame holds the old ones, so a loop of draws between two frames
copies nothing and a frame costs one copy of a changed canvas.

tiny-skia is used for the storage and, in paint, to draw the canvas as an
image. The canvas blends with its own code: Chromium's bytes come from three
different kinds of arithmetic (section 4: a shifted `source-over`, integer
products rounded in two ways, and `f32`), which one blend pipeline does
not give; tiny-skia's blend modes were not compared cell by cell. Its
source code was not read (ADR 0021).

### 4. Chromium's arithmetic (measured, fitted to the probe answers)

- **Premultiply** (`putImageData`, the fill color): `round(c * a / 255)`,
  halves up.
- **Unpremultiply** (`getImageData`): in `f32`,
  `c * (1/255) * (1 / (a * (1/255))) * 255`, rounded to even. A value
  exactly between two levels goes either way by the rounding of the `f32`
  steps (`(15, 30)` gives 127, `(1, 2)` gives 128); this matches all 4 x 256
  round trips of the answers.
- **The source of a fill**: the alpha is `round(globalAlpha * a)` in `f32`
  (alpha 0.3 gives 77).
- **Composite operations**, three families (`swb_canvas::composite`; all 26
  `fill` tables equal but one cell):
  - `source-over`: `S + (D * (256 - Sa)) >> 8` (`S` premultiplied, rounded);
    with a partial coverage `c` the source is first scaled by
    `(c + 1) / 256`, shifted.
  - The other Porter-Duff operators and the separable modes without a
    division: integer arithmetic; a sum of products divided by 255 as
    `(x + 255) >> 8`; the single product of `source-in`, `source-out`,
    `destination-over`, `destination-in`, `destination-out` and `screen`
    rounded exactly; the alpha of a blend mode `Sa + Da * (255 - Sa) / 255`.
  - `color-dodge`, `color-burn`, `soft-light`, `hue`, `saturation`,
    `color`, `luminosity`: `f32` with the source premultiplied in float,
    results rounded to even, the luminance with fused multiply-adds (the
    formulas of Compositing and Blending Level 1 in premultiplied form). One
    cell of `color-dodge` differs (224.49 becomes 225 in Chromium: an
    approximate reciprocal, whose result depends on the CPU).
  - The operations that are not bounded by the source (`source-in`,
    `source-out`, `destination-in`, `destination-atop`, `copy`) clear the
    destination outside the shape, inside the clip (step 3, section 10: they
    act on the clip's bounds, not on the whole bitmap).
    Each of them gives transparent black for a transparent source over any
    destination pixel (a unit test checks it), so the pixels outside the
    shape's bounds are cleared with a plain fill of zeros, and only the
    pixels inside the bounds go through the per-pixel blend (a unit test
    compares the result with a per-pixel pass over the whole bitmap). The
    work of such a draw is the whole bitmap, counted in the work budget
    (section 7).
- **The coverage of an axis-aligned `fillRect`**: the rectangle is clipped
  to the bitmap; along each axis a pixel that one edge cuts has
  `floor(f * 256)` (at most 255) of its covered fraction `f`, a pixel that
  both edges cut `floor(f * 256) - 1`, the others 255; a pixel's coverage is
  the product of its column's and row's divided by 255, truncated. All
  values of the probes are equal (`(0.1, 0.1, 0.8, 0.8)` gives 161).
- **A rotated or sheared `fillRect`**: the exact area of each pixel inside
  the transformed rectangle, `floor(area * 256)`. Chromium's anti-aliasing
  differs by up to 38 levels at edges (the test compares those keys within
  40); tiny-skia's differed by up to about 100.
- **`clearRect`**: the edges rounded half up to whole pixels, no
  anti-aliasing (under a rotation: the pixels whose centers are inside),
  whatever the global alpha and the composite operation.
- **The fast path** of the game's form (whole pixels, an opaque color,
  `source-over`, an integer translation or none): the premultiplied color is
  copied into the rows.

### 5. The state and the transform

`DrawState` is what `save()` keeps: the fill style (a color or a gradient),
`globalAlpha`, the composite operation, smoothing and its quality, the
transform, the clip (step 3) and the text state (step 4: `font`,
`textAlign`, `textBaseline`, `direction`); the path is not part of it. The transform
is an `f64` affine matrix; non-finite arguments are ignored, a singular
matrix draws nothing, and so does a matrix whose product overflowed to a
non-finite number (`translate(1e308, 1e308)` twice; Chromium's result is
not measured, no probe case has it; `getTransform()` then gives the
non-finite numbers). The matrix stays until `setTransform`, `restore` or
`reset` replaces it, and the same goes for a rectangle whose device corner
is NaN, for example `x + w` overflowing under a matrix with a zero: it
covers nothing, `fillRect` and `clearRect` alike. `rotate` gives exact
zeros at quarter turns (Chromium's
`getTransform()` after `rotate(Math.PI / 2)` is `[0, 1, -1, 0]`), and a
rotation too small to move a corner by a 256th of a pixel fills as
axis-aligned (`rotate(1e-9)` fills whole pixels in Chromium).

### 6. The canvas element in rendering

- Layout makes a canvas (with scripting on) a replaced box whose content is
  the image of its node (`BoxContent::Image`), so paint draws it as an
  `<img>`: placed with `object-fit` and `object-position`, clipped to the
  content box. A canvas without a context (or without a bitmap) has no image
  and paints nothing (transparent).
- Before each render (`Page::render`, `render_update`, `render_regions`,
  screenshots), `DocumentState::sync_canvas_images` gives the document's
  images a snapshot of each connected canvas whose bitmap changed. The new
  image bumps the content generation of the node's image (ADR 0047 section
  9, ADR 0044 section 18): the display list does not change, the damage of
  the frame is the canvas's box, and the region raster draws only it; no
  style or layout work runs. A canvas outside the document keeps its flag
  until it is connected.
- `Page::frame_outdated` is true after a draw (the documents' shared flag,
  `swb_canvas::DocumentCanvasState::changed`), so the GUI's loop requests a frame after
  a task that drew; a draw on a canvas outside the document makes no frame
  after the first.
- `image-rendering` (CSS Images 3 §7.6) is an inherited keyword property
  with the values that Chromium accepts: `auto`, `pixelated`, `crisp-edges`,
  `-webkit-optimize-contrast` (`smooth`, `high-quality` and the SVG names are
  invalid in Chromium 148). `pixelated` and `crisp-edges` draw an image (a
  canvas, an `<img>`, a video poster, a background image) by the nearest
  source pixel at the center of each device pixel, without the reduced
  levels of large reductions; the samples move by 1/1024 of a source pixel
  to the upper left, because Chromium shows the upper-left pixel for a
  center exactly on an edge at most measured points (scale 2.5: device
  pixel 2 shows source pixel 0). `auto` stays bilinear.

### 7. Limits (what a page past them sees)

- A bitmap has at most 32,767 px per side (Chromium's limit) and 64 Mi
  pixels (256 MiB); the bitmaps of all canvases of a document at most 512
  MiB (`swb_canvas::DocumentCanvasState`). A canvas past a limit has no
  bitmap: it draws nothing, `getImageData` reads transparent black, and it
  paints transparent; swb logs a warning. Chromium's limits differ (a larger
  area); the game holds about 954 canvases, most of them small sprites.
- Canvases that the page dropped give their bytes back (2026-12-24). The
  wrapper of an element lives as long as the document, so a collection alone
  frees no canvas element. A search (`web/src/reach.rs`, that of ADR 0044
  section 24) finds the canvas elements outside the document that no script
  can reach, and drops their contexts and bitmaps; a `WeakRef` to such a
  canvas gives `undefined` from then on. `getContext('2d')` runs it
  when half of the budget is in use and an eighth of it was taken since the
  last collection, and when a bitmap does not fit; `getContext` of WebGL does
  the same with its own counts (ADR 0183 section 2).
- The memory that the budget does not count: the copy that the next draw
  makes while a frame still holds the old snapshot (section 3; one copy per
  canvas that a frame shows, until the next sync replaces the snapshot that
  the renderer's images hold), and the buffers of
  `getImageData` and `createImageData` (the script heap's limit bounds them,
  `Runtime::array_buffer_fits`). The worst case is a document at its budget
  of 512 MiB with every canvas copied once (another 512 MiB) plus the heap
  limit's worth of image buffers. A held snapshot is not counted because the
  canvas cannot tell when the frame drops it.
- Step 3 adds to the work (section 10): the points of a path that a fill
  or a clip reads (8 pixels each), the crossings of its edges with the
  sub-scanlines (4 pixels each), the points that an arc or a curve adds (8
  pixels each), the points that `isPointInPath` reads (1 each), and the
  gradient weights; a clip mask is charged to the memory budget; a path
  keeps at most 2 Mi points and a gradient 262,144 stops.
- The work of one call is bounded by the bitmap (a fill touches at most its
  pixels; an unbounded composite operation the whole bitmap, or the clip's
  bounds), and the work
  of one task by a budget: `TASK_PIXELS` = 2^28 pixels (about 3 s of the
  slowest draw at 10 ns per pixel). Each draw counts the pixels it touches:
  the rectangle of `fillRect` and `clearRect` (its bounds under a rotation,
  which also allocates a coverage map of that size), the whole bitmap for an
  unbounded operation (also when its shape is empty: the operation still
  clears the bitmap), the part of the bitmap that `putImageData` writes or
  `getImageData` reads, and for `drawImage` (step 2b) the destination
  pixels that it touches times a weight for the sampling (a row copy 1, nearest
  2, `low` 3, `medium` 4, `high` 12; the weights follow the measured cost,
  section 8) plus the whole bitmap when the source is the canvas itself (the
  copy that the next write makes). Past the budget the draws of the task do nothing
  (`getImageData` reads transparent black), and swb logs a warning once for
  the document; the call that crosses the limit still runs, so one draw (at
  most one bitmap) goes past it. A `drawImage` that costs more than what is
  left does not run in full: it takes a cheaper filter or is skipped (section
  8). A new task resets the count
  (`Runtime::task` calls `EngineHost::begin_task`), and so does each frame
  (`sync_canvas_images`), so a document that a script draws into from
  another document's task does not stay without work. The numbers: the game
  does about 1.2 million pixels of fills and 1.2 million of `drawImage` per
  frame (2.4 million, about 1 % of the budget) and 3.4 million `fillRect`
  calls of a few pixels in its load task (about 1 to 10 % of it); a loop of
  `copy` fills on an 8,192 x 8,192 canvas ends after 4 calls (0.15 s, the
  hostile case `canvas-copy-loop`), a loop of rotated fills that cover it
  after about 4 calls (1.3 s, `canvas-rotated-fill-loop`). The pixels of an
  unbounded draw outside the shape are cleared with a plain fill of zeros,
  not blended (section 4).
- `getImageData` and `createImageData` throw Chromium's `RangeError` when
  the script heap cannot hold the image (`Runtime::array_buffer_fits`),
  before any allocation: `50000 x 50000` throws at once, `4096 x 4096`
  works.
- The save stack holds 262,144 states; further `save()` calls are counted
  and change nothing, and their `restore()` calls pop nothing.
- Canvases live as long as their document (this ended with ADR 0196; ADR 0028
  section 16); the document's budget bounds them.

### 8. The cost

Measured with the release build, a page with a 480 x 300 canvas and a loop
of 1,000,000 iterations, timed in the page with `performance.now()` (real
clock), M18 step 2a:

| Loop body | Time |
|---|---|
| `fillStyle` = one of 200 hex strings, `fillRect(x, y, 1, 1)` | 218 ms (0.22 µs per pair) |
| the same on a plain object with an empty method | 120 ms |
| `fillRect(x, y, 1, 1)` alone | 133 ms |
| `fillStyle` = a hex string alone | 93 ms |
| `fillStyle = 'rgba(1,2,3,0.5)'` (the cache) and `fillRect` | 228 ms |

So the bindings and the canvas add about 0.1 µs per pair to the
interpreter's loop; the game's 3.4 million pairs cost about 0.75 s of
script time in swb.

`drawImage` (M18 step 2b, release build, 480 x 300 destination, timed in the
page with `performance.now()`; `tmp/draw-perf.html` of the step, the pattern of
a race frame: 42 draws of 32 x 24 sprite canvases at whole positions and four
draws of 480 x 300 canvases with `lighter`, `multiply`, `screen` and
`destination-out` at `globalAlpha` 0.3):

| Draw | Time |
|---|---|
| the pattern of a race frame (the background fill, 42 sprites, 4 layers) | 5.4 ms |
| 42 sprite draws of 32 x 24 at whole positions | 0.07 ms (1.7 µs a call) |
| a 480 x 300 layer at (0, 0): `source-over` | 0.42 ms (2.9 ns a pixel) |
| the same with `lighter`, `multiply`, `screen`, `destination-out` | 0.90, 0.98, 1.03, 0.90 ms (6 to 7 ns a pixel) |
| the same, `source-over`, `globalAlpha` 0.5 | 0.74 ms |
| scaled by 2 (a 240 x 150 part to 480 x 300): nearest, `low`, `high` | 1.85, 3.47, 7.94 ms (13, 24, 55 ns a pixel) |
| at a fractional offset (0.5, 0.5), `low` | 3.46 ms |
| rotated by 0.3 rad around the center, `low` | 3.52 ms |

So the race frame's draws take a third of a 16 ms frame; the unscaled draw
at a whole offset copies rows (the sprites and layers of the game); the
weights of the work budget (section 7) follow these costs, so a task that
spends its budget in draws of one kind runs for about 2 s at most (`high`:
2^28 / 12 pixels at 55 ns).

A single call is bounded too. Before a `drawImage` samples, its cost (the
pixels times the weight of the filter, plus the whole bitmap for an unbounded
operation) is compared with what is left of the task's budget. A call that
does not fit takes the next cheaper filter (`high` or `medium`, then `low`,
then nearest) and is skipped if not even nearest fits. Without this check, a
`high` draw of a 1 x 1 canvas to an 8,192 x 8,192 canvas as the first draw of
a task (805 M units against 2^28) took 3.4 s; now it takes `low` (201 M units).
The worst single call is a draw of at most 2^28 units, the limit itself. The
time per unit depends on the filter: the `nearest` draws that were measured
took about 4 ns a unit, so 2^28 units of them take about 1.1 s; a weight is
the cost of the filter in units of a `nearest` pixel (`high` is 12), so a
`high` draw that fits takes at most 2^28 / 12 pixels. The hostile case
`canvas-draw-image-one-pixel-scaled` starts with that draw. A fill (not
`drawImage`) that crosses the limit still runs in full; its cost is the
bitmap at most.

### 9. `drawImage` (step 2b)

The code is `swb_canvas::image` (`crates/canvas/src/image.rs`) and the
bindings in `crates/web/src/canvas_2d.rs`. The rules are Chromium's, measured
(the cases `drawimage-*` and `drawimage-taint` and the `image` and
`image_alpha50` tables of `composite-*`).

- **Sources.** An `HTMLCanvasElement` (also the destination itself), an
  `HTMLImageElement`; an `HTMLVideoElement` draws nothing without an error
  (video frames are not drawn yet); any other value, `null` and the other
  elements are a `TypeError` naming the union type of the standard. A canvas
  of width or height 0 is an `InvalidStateError`. A canvas that never got a
  context is transparent (nothing drawn); a canvas without a bitmap (past a
  limit) draws nothing. An `<img>` that is not complete or has no `src` draws nothing without
  an error; one that shows an SVG image draws it at the size at which the call needs it
  (amended by M26 step 8b, ADR 0071 section 9; in M18 it drew nothing); a complete image with a
  `src` and no decoded image (a failed load) is an `InvalidStateError`
  ("broken"). `EngineHost::image_pixels` gives the raster of an `<img>`, also
  one that is not in the document (`new Image()`), shared with the engine's
  image (no copy); the 3 and 5 argument forms draw at the density-corrected
  natural size, and the source rectangle of the 9 argument form is in those CSS
  pixels.
- **SVG images** (2026-12-24; Chrome 159, `crates/engine/tests/svg_on_canvas.rs`). The
  engine draws the image at the size at which it shows
  (`EngineHost::vector_pixels`, `DecodedImage::vector_pixels`), so it stays
  sharp when the context or the call magnifies it: at most 8 Mpx, else the
  draw scales it. The renderings are in the same cache as those of the page.
  An image without a size of its own has the size of the canvas (contained
  in it if it has a ratio), and `naturalWidth` and `naturalHeight` say it
  with 300 x 150. `createImageBitmap` needs a width and a height in the image,
  or both resize options; Chrome gives a transparent bitmap for the second
  case, swb draws the image, as HTML says. A WebGL texture of an SVG image has
  the `width` and the `height` of the element, if the image has a size (or
  one length and a ratio) or the element one of the two attributes; else
  `texImage2D` is an `INVALID_VALUE`.
- **The origin-clean flag** (HTML "origin-clean"). An image whose response URL
  (the final URL after the redirects, not the request URL) is not a
  `data:` URL and whose origin is not the origin of the document
  (`DocumentState::origin()`: opaque for a sandboxed frame without
  `allow-same-origin`, so every image but a `data:` one taints there; the
  creator's origin for `about:blank` and `srcdoc` frames), or whose fetch
  made the response opaque (a `no-cors` request that went to another origin
  at any hop, also when the chain returns), makes the canvas not
  origin-clean. A `file:` URL is an opaque origin, so a `file:` image in a
  `file:` page taints too. A canvas that is not origin-clean taints every
  canvas that it is drawn into. `getImageData` of such a canvas is a
  `SecurityError`, checked before the size (a tainted canvas answers
  `getImageData(0, 0, 0, 1)` with it). `putImageData` and `createImageData`
  work. The flag is set only by a draw that has a rectangle to draw (an empty
  or outside source rectangle does not taint), a new `width` or `height`
  clears it, `reset()` does not; a draw under a singular matrix has a
  rectangle and still taints (not measured; the standard taints at the draw).
  The flag of an `<img>` is decided once, when its load completes
  (`Images::note_origin`: a set of the images that are clean), so a
  same-origin URL that redirects to another origin taints, and a draw does no
  URL parsing. An image with `crossorigin` is a CORS request and leaves the
  canvas clean if the server allows it (ADR 0176). A node without a selected image counts as not clean (fail closed).
- **The rectangles.** The 3, 5 and 9 (or more) argument forms; non-finite
  numbers, an empty source or destination rectangle and a source rectangle
  outside the image draw nothing and throw nothing. Negative sizes are
  normalized (the image is not mirrored). A source rectangle that leaves the
  image is clipped and the destination shrinks in proportion. Overflowing
  products draw nothing.
- **The pixels that a draw covers.** Under a transform that keeps rectangles
  axis-aligned (the right angles and flips included), the device edges of the
  destination are rounded half up to whole pixels and every pixel between them
  is covered fully, with no anti-aliasing: `drawImage(img, 0.5, 0.5)` draws at
  1, 1, `drawImage(img, 1, 1, 2.5, 2.5)` covers 3 x 3 pixels. A destination
  smaller than a pixel along an axis is anti-aliased there as `fillRect` is
  (measured: a 0.5 x 0.5 rectangle at 1, 1 covers the pixel by 63; the rule
  for the boundary between the two is a guess, only 0.5 and 1.2 were
  measured). Under a rotation or shear the coverage is the exact area of each
  pixel inside the transformed rectangle (up to about 40 levels from
  Chromium's edges).
- **The sample.** Each covered pixel samples the source at its center, mapped
  back by the inverse transform. Nearest (`imageSmoothingEnabled` false) takes
  the pixel under the point, moved 1/1024 source pixel to the upper left (a
  point on an edge takes the earlier pixel: scale 0.5 takes columns 0 and 2).
  The probes measure the direction, not the size: any size from about 1e-9 to
  1/512 gives the same cells. 1/1024 is chosen: a power of two (exact in
  floating point), small enough not to move a point that is not on an edge, and
  the constant of `image-rendering: pixelated` in `swb-paint`.
  `low` (the default) is bilinear on the premultiplied bytes of the four
  neighbours: the fraction of each axis truncated to sixteenths
  (`floor(f * 16)`), the four products over 256 summed and shifted by 8 (this
  fits all scales of the probe byte for byte). Neighbours beyond the image edge
  are the edge pixels, also the pixels beyond the source rectangle that lie
  inside the image (a part of an image scaled up shows its neighbours at the
  edge). An unscaled draw whose offset is within 1/512 pixel of a whole number
  is an exact copy (the probes measured that 0.001 snaps, not the limit;
  1/512 is chosen, the next power of two above it). `medium` and `high` apply
  when the image is scaled up along both axes and equal `low` when it is
  scaled down: `medium` is the bilinear filter in `f32` on the values over
  255, rounded to even (all but 5 of 370 pixels of the probe, each one level
  off); `high` is the bicubic filter of Mitchell and Netravali (B = C = 1/3)
  over 4 x 4 taps on premultiplied values, the colors clamped to the alpha,
  rounded half up (equal to Chromium's bytes at scales 2 and 4; the game uses it
  once, for a 4x scale of the cloud layer).
- **The composite.** The sample is the source of the composite operation:
  the premultiplied 8-bit pixel, and for the `f32` family that value over 255
  (the "u8 source"). The 26 `image` tables equal Chromium's but one cell of
  `color-dodge`. `globalAlpha` below 1: the operations of the `f32` family
  and `source-over` take it as a coverage of `round(ga * 255)` (the same code
  as a partial coverage of `fillRect`: the `f32` family is equal to Chromium's
  `image_alpha50` tables but one cell, `source-over` is one level off in 23 of
  64 cells); the other operations scale each premultiplied channel by it,
  rounded half up (equal in 14 of the 19 `image_alpha50` tables; the other
  five are a level off in some cells). Chromium's arithmetic here is not one
  formula (the source alpha of a pixel of alpha 1 at 0.5 is 0 for
  `destination-in` and 1 for `lighter`); fitting it further was not worth the
  cost, the differences are one level of 255. The unbounded operations clear
  the destination outside the drawn rectangle as for `fillRect` (section 4).
- **A canvas as its own source** is read from a snapshot taken before the draw
  (`Arc` of the bitmap: the next write copies the pixels) and counts the bitmap
  as work (section 7).
- **The sprite path.** An unscaled draw at a whole offset (nearest at any
  fractional offset, which rounds to a whole one, and bilinear after the
  snap) with a source rectangle on whole pixels copies rows through the
  per-pixel blend, with `source-over` of an opaque pixel a plain copy and a
  transparent one skipped (section 8).
- **The scaled sprite path (M19 step 4b).** A scaled or fractional draw with the
  nearest or `low` filter and `source-over`, under a transform without rotation
  or shear, with no clip or a clip of whole pixels, computes the source column
  of each pixel and the source line of each row once per draw (tables), not by
  the matrix for each pixel: the bytes are the general path's (the test
  `the_fast_path_equals_the_general_path`), the weights of the work budget and
  the budget checks are the same. The strategy game's frame (about 250 tree
  sprites scaled 2:1 and the fog layer scaled 32:1 over the screen) took 21 ns
  a pixel in the general path and 5 to 6 ns now: a frame of 33 ms takes 8 ms.
- **The rotated path (M23 step 6).** A draw with the nearest or `low` filter
  and `source-over` under a rotation or a shear (a coverage map), with no clip
  or a clip of whole pixels, runs each line only over the columns that the
  map covers, with direct slices and no per-pixel closure. The `low` filter
  samples each pixel as the general path does. The nearest filter draws runs
  of pixels that show one source pixel: along a line each source coordinate
  is a monotone function of the column (each rounded step of the mapping is
  monotone), so two columns that show the same source pixel enclose a run of
  it. The end of a run is predicted from the slope and checked with the exact
  sample at the end and one pixel past it (2.1 samples a run in the voxel
  game's hand); a run of an opaque pixel under full coverage is a slice fill.
  A line samples each pixel unless the source coordinates at both of its
  ends are finite.
  The bytes, the work and the budget checks are the general path's (tests
  against the general path, also with 300 random matrices and 1,400 random
  draws). The coverage map
  fills the fully covered middle of each line at once. The voxel game's hand
  (25 draws of a 20 x 28 canvas scaled 13.9 times under a rotation and a
  shear, on 1280 x 720) took 29.8 ms a frame in the general path and 6.6 ms
  now (unit test on a performance core; 8.6 ms in the page).
- **Floors and roundings without library calls (M23 step 6).** The baseline
  x86-64 target has no instruction for `floor` and `round_ties_even`, so they
  are library calls. The per-pixel code uses exact replacements: `floor_i64`,
  casts of numbers that are not negative, and `+ 2^23 - 2^23` for ties to even
  in 0..=255. Each is tested against the library function.
- **A whole-canvas `clearRect` (M23 step 6)** while a frame holds the
  snapshot makes a new zeroed bitmap instead of the copy of section 3, which
  the clear would overwrite. It spends the work first: past the budget it
  allocates nothing.

### 10. Paths, `clip`, gradients and `isPointInPath` (step 3)

The code is `swb_canvas::{path, raster, clip, gradient, paths}` and the
bindings in `crates/web/src/canvas_2d.rs`. The rules are Chromium's,
measured (the cases `path-*`, `gradient-*`, `composite-clip-and-restrict-to-source-area`,
`composite-fillrect-translucent-on-gradient-bg`, and the path and clip keys of
`drawimage-transforms`, `clearrect-state`, `state-save-restore`,
`canvas-element-width-height`).

- **The path** is a list of subpaths of points in device space: each point is
  mapped by the matrix of its call (HTML: "transformed by the current
  transformation matrix"). A non-finite argument, a point that maps to a
  non-finite one, and a singular matrix make a call do nothing (measured for
  the arguments; the singular matrix as Chromium's `fillRect`). `closePath`
  marks the subpath closed and starts the next at its first point; `rect` adds
  a closed subpath and a new one at its corner; `lineTo` without a subpath
  starts one; `moveTo` after a `moveTo` replaces the lone point; a negative
  radius of `arc`, `ellipse` and `arcTo` is an `IndexSizeError` (after the
  non-finite check). A sweep of 2 pi or more is the whole circle, and so is
  a counter-clockwise `arc(x, y, r, 0, 2 * Math.PI, true)` and a clockwise
  `arc(x, y, r, 2 * Math.PI, 0)` (measured: `two_circles_opposite`); the
  same angle twice is no sweep. `isPointInPath(x, y)` takes canvas
  coordinates (HTML; the path is in them already), a point on the path's edge
  is inside, a non-finite number is outside. No `Path2D` (the game does not
  use it; `Path2D` exists since M26 step 7, ADR 0071).
- **Curves** are cut into line segments as they are added, by textbook
  geometry (`path.rs`). The first version of this rule (conics cut into
  quadratic curves, a bit-length rule for the segments) had a structure that
  three probe circles do not suggest, and its provenance could not be
  shown; the step 3 fix round replaced it, and nothing of its structure is
  left. An arc of radius `r` (the larger semi-axis in
  device pixels) and sweep `t` is cut into `n` equal steps, the smallest
  `n` with `r (1 - cos(t / 2n)) <= 0.2` (the sagitta of a chord of the
  circle; elementary trigonometry), and with at least 4 steps per quarter
  turn. A quadratic Bezier curve is cut into `n` equal steps in the
  parameter, the smallest `n` with `|p0 - 2 c + p| / (4 n^2) <= 0.2` (the
  error of linear interpolation, `h^2 / 8 * max |B''|`, numerical analysis);
  a cubic one with `3 M / (4 n^2) <= 0.2`, `M` the larger second difference
  of its control points. At most 4,096 steps. The vertices lie on the
  curve (the polygon is inscribed). Since M19 step 2b the path also keeps
  each curve next to its polygon; strokes cut it again (ADR 0052 section 2),
  fills use the polygon. Only two numbers come from Chromium's
  answers: the tolerance 0.2 (the sagitta of 16 sides at radius 10) and the
  minimum of 4 steps per quarter turn (the circles of radius 3.5 to 10 are
  polygons of 16 sides). Fits that were tried and dropped: a larger or
  smaller tolerance (it matters only above radius 10, where no probe
  measures), a scaled radius of the vertices (it trades one radius for
  another), 3, 5 and 6 steps per quarter (worse on average). The edge
  pixels differ from Chromium's by up to 81 levels of alpha (`circle_r3_5`
  of `path-arc`: Chromium's small circles are squarer than a regular
  polygon, which no sagitta rule gives; 57 at `circle_frac_center`, 54 on
  `e_game_shadow`, 51 on two circles drawn together, 36 on `quarter`, most
  other keys below 30); a circle of radius 6 under a gradient (`on_path`)
  by 60. Chromium's rasterizer also samples the top of a circle and its
  bottom unevenly, which swb does not copy. Against the first version of the
  rule (conics cut into quadratic curves; largest difference 44 on arcs and
  ellipses, 27 on `circle_r3_5`, 10 on `circle_frac_center`, 4 on
  `two_circles_nonzero`, 3 on `e_circle`, mean of the keys about 20) the
  differences are wider on the small circles (largest 81, mean about 30)
  and narrower on `quarter` (44 to 36), `half` (26 to 22), `three_quarters`,
  `e_rot_neg`; the rule is simpler and not derived from Chromium's shape.
  `LIST_TOLERANCES` has one value per key (the measured maximum); the keys
  of `path-arc` and `path-ellipse` that are not listed are exact.
- **The coverage of a filled path** (`raster.rs`): 16 sub-scanlines per
  pixel row, at their centers; each gives the exact spans of its winding
  rule (`nonzero` or `evenodd`, any other string a `TypeError`) and the exact
  fraction of each pixel in a span; the mean over the 16 lines is the
  coverage, `round(mean * 255)`. A path that is one axis-aligned rectangle
  has its area computed directly (equal where the edges are on sixteenths),
  and one on whole pixels is the rectangle of `fillRect` (the fast path
  runs: a `rect` fill of 100 x 100 takes 1.3 us). Measured against Chromium:
  a rectangle at 1.5 gives the clip alpha 0x80 at an edge and 0x40 at a corner
  (`round(area * 255)`), the fill of the same path 0x7f and 0x3f
  (`for_fill`, applied to the rectangle shortcut only: a partial coverage of
  a rectangle fill is 1 lower, then `source-over` scales the source by `c +
  1`; the sloped edges of the general rasterizer are exact in Chromium: a
  triangle's diagonal is 0x80, and every key of `path-lines-and-close`
  but the stars and `triangle_frac` is byte-exact); the star's non-zero and
  even-odd fills are within 8 and 15 levels and `triangle_frac` within 6
  (the edges at fractional slopes: Chromium's sampling differs). The edge
  list of a general fill (at most one 48-byte edge per point, 96 MiB for the
  largest path) is charged to the document's memory budget while it lives;
  a fill that does not fit is skipped (one warning). An edge whose slope
  overflows (1e308 px over 1e-13 px) is skipped.
- **`clip()`** (`clip.rs`) makes the clipping region the intersection of the
  old one and the path's coverage (an empty path clips everything; the path
  stays). The region is a rectangle of whole pixels (no memory, no
  per-pixel work) or a coverage mask over a rectangle, the product of the
  coverages `(a * b + 127) / 255` (measured: `rect_frac_quarter` 0xbf 0x8f
  0x30 0x10; two fractional rectangles 0x40 at the corner); a mask whose
  covered pixels are all 255 is a rectangle again. It is in the drawing
  state, so `save` and `restore` keep it. Every draw of steps 2a and 2b
  (`fillRect`, `clearRect`, `drawImage`, `fill`) multiplies the coverage by
  the clip's (one multiply per pixel, none for a rectangle of whole pixels,
  which only bounds the loops); `putImageData` is not clipped; the unbounded
  operations act on the clip's bounds, and the pixels of the clip's mask mix
  the clearing in by its coverage (measured: `clip copy`, `clip source-in`).
  A mask is charged to the document's memory budget (`reserve`) and given
  back when the last state that holds it goes; a clip that does not fit, or
  that the work budget does not allow, clips everything (fail closed, one
  warning). `rect(...)` on whole pixels clips with no map. The sprite row copy
  of `drawImage` is off under a clip (the general sampler handles it).
- **Gradients** (`gradient.rs`; `createLinearGradient`, `createRadialGradient`,
  `createConicGradient`, `CanvasGradient.addColorStop`). `fillStyle` holds
  the object by reference (section 2). The coordinates are in the transform at
  the fill (the device pixel center is mapped back by the inverse matrix);
  the color at an offset is interpolated in non-premultiplied sRGB, 8 bit per
  channel, and then premultiplied with `globalAlpha` as a color is. No stop:
  nothing; one stop: its color everywhere; the ends continue; equal offsets
  keep the order of the calls (a hard edge: at the offset itself the later
  stop wins). A degenerate linear gradient (a point) and the same two circles
  of a radial one paint nothing; a radial gradient follows HTML's
  two-circle rule (the largest offset whose circle holds the point and has a
  radius of 0 or more; the circles extend beyond 0 and 1; a pixel without one
  is transparent). Errors (Chromium's order and classes): an offset outside 0
  to 1 an `IndexSizeError`, a color that does not parse a `SyntaxError` (so
  does a `null` or number), a non-finite coordinate a `TypeError`, a
  negative radius an `IndexSizeError`; `currentcolor` and `transparent` are
  accepted. Stops are added in constant time and sorted (stable) when a draw
  reads them; a gradient keeps at most 262,144 stops (24 bytes each, 6.3 MB),
  which count in the script heap with the object of the gradient (the
  heap limit ends the script of a page that holds many large gradients:
  hostile case `canvas-gradients-many-large`). Gap: the stops count only
  while the gradient's wrapper object lives; a gradient that only the
  context's state or its save stack holds (`fillStyle = g`, then the script
  drops `g`) is outside every budget (a review could not show growth: the
  heap limit ended the test script first). A fill of 4,096 pixels
  or more reads its colors from a table of 1,024 entries (about 1/4 level of
  error), a smaller one computes them. Chromium dithers the color channels of its gradients, and swb
  does the same since M18 step 5 (see "Gradient dither" below): the tests
  compare gradients exactly, except for the edges of rotated shapes and one
  pixel of a radial gradient.
- **The work budget** counts, in pixels of a solid fill (3 ns): the points that
  a fill or a clip reads (8 each: the edge list), the crossings of the edges
  with the 16 sub-scanlines of each row (4 each: 10 to 15 ns with the sort of
  the active edges; 1,000 edges across 300 rows take 75 ms), the bounds'
  pixels, the points that an arc or a curve adds (8 each), and a gradient's
  pixels times a weight (linear 4, radial 9, conic 12: 12, 27 and 36 ns a
  pixel with the table of colors); `isPointInPath` counts the points that it
  reads (1 each). A fill or a clip whose edges cost more than what is left in
  the task is not made (one warning; a clip then clips everything), so the
  call that crosses the limit runs at most the budget; arcs and curves stop
  adding points when the task's work is used up; the path stops at 2 Mi
  points (one warning).
- **Numbers** (release build, 480 x 300 canvas, `tmp/path-perf.html`: 100,000
  or fewer calls per test, one task per test): `fillRect` 100 x 100: 1.1 us;
  the same as a `rect` path on whole pixels: 1.3 us; a fractional 100 x 100
  rectangle path: 75 us (a coverage map); a circle of radius 30: 46 us; a
  triangle of 100 x 100: 84 us; save, rect clip on whole pixels, fill 480 x
  300, restore: 1.4 us; a circle clip of radius 30: 49 us; a circle clip of radius
  200 (a mask of the canvas): 1.06 ms; a 480 x 300 fill with a linear gradient
  1.7 ms, radial 3.8 ms, conic 5.2 ms; `isPointInPath` of a circle: 0.2 us; a
  radial gradient with 3 stops made, assigned and used for a 20 x 20 fill:
  12 us; a game-like frame (5 clipped fills, 2 full gradient layers, 8
  ellipses, 20 rectangles): 3.6 ms. The hostile cases
  `canvas-path-million-segments` (0.6 s), `canvas-path-huge-arcs` (0.5 s),
  `canvas-clip-nested-deep` (10,000 nested mask clips, 1.0 s, 260 MiB),
  `canvas-clip-in-a-loop` (1.1 s), `canvas-gradients-many-stops` (1.2 s) and
  `canvas-gradients-bad-numbers` (0.9 s).
- **The gradient fast path (M23 step 6).** A gradient fill with `source-over`
  computes the gradient positions of a line in a loop of its own (the terms
  that do not depend on the pixel once) and blends only the float form of the
  source in a loop that the compiler vectorizes (`Canvas::paint_graded`,
  `graded_source_over`). The bytes are the general path's (tests: every
  gradient kind and shape, global alpha, clips). The voxel game's hit flash (a
  radial gradient over 1280 x 720) took 52 ms and takes 17 ms now (unit
  test). The weights of the work budget stay: the fast paths are cheaper than
  the weights assume, so the budget stays an upper bound.

### 12. Tests

(There is no section 11: its list of the later steps is done. The section
numbers stay as they are because the code and the docs refer to them.)

The end state: 108 probe cases in `canvas_2d.rs`, each with Chromium's answer;
the departures are keys with a reason (a departure that is equal now fails the
test).

- `swb-canvas` unit tests: the composite tables, the round trips, the
  coverage rules, the transfers, the state, the limits, and `drawImage`
  (`image/tests.rs`: the scales, the weights, the quality filters, the
  fractional offsets, the rectangles and the non-finite numbers, the right
  angles, the own canvas as source, the unbounded operations, `globalAlpha`,
  the row copy against the sampled draw, the origin-clean flag, the work budget,
  a 1 x 1 source scaled to a huge destination).
- `crates/engine/tests/canvas_2d.rs`: the cases of the probe file with
  Chromium's answers, key by key, with the departures by reason. The case
  `drawimage-taint` checks the origin-clean flag and the broken image against
  Chromium.
- `crates/engine/tests/damage_oracle.rs`, `a_canvas_that_changes`: the
  damage of each frame after a draw is the canvas's box and the region
  raster equals a full render.
- Step 3: unit tests in `paths/tests.rs` (the fills and fill rules, the winding
  of subpaths, the transform of each call, circles and `arcTo`, curves, clips:
  bounds, nesting, `save` and `restore`, anti-aliased edges, the unbounded
  operations, the memory and work budgets, 10,000 nested clips), `path.rs`
  (the sweep, the cutting of circles), `raster.rs` (coverage values, the
  rectangle shortcut against the sub-scanlines, the point test) and
  `gradient.rs` (interpolation, stops, degenerate shapes, the radial rule, the
  conic one); the cases of `canvas_2d.rs` with a tolerance per key
  (`LIST_TOLERANCES`: the measured maxima; curves up to 81; gradients exact
  since the dither of step 5).
- Step 4: unit tests in `text/tests.rs` (the alignment, `start` and `end` by
  direction, the baselines, the rounding of y and the quarter pixels of x,
  `maxWidth`, bad numbers and empty text, the transform, alpha and clip, the
  saved state, a text of 4 MB and a font of a million pixels, the work charged),
  `png.rs` (the CRC, the PNG decoded to the pixels, no bitmap, the work),
  `style/src/cssom/canvas_font.rs` (27 font strings with their
  serialization, relative sizes), `crates/text/tests/web_fonts.rs` (the faces
  that a query finds and the states); `canvas_2d.rs` runs all cases (the 8 of
  `font-*` and `text-*` too; the departures are listed there with their
  reasons); `crates/engine/tests/canvas_text.rs` (a missing font file, the
  status, `ready`, text that starts a load, the set's methods, `toDataURL`,
  the taint check, `stroke`, the `font` attribute against the element);
  `damage_oracle.rs` `a_canvas_that_changes` with text draws.
- The hostile-page set, module `canvas` (section 7 and, for step 4, section 13).

### 13. Text, `document.fonts` and `toDataURL` (step 4)

The code is `swb_canvas::{text, png}`, `swb_style::parse_canvas_font`
(`style/src/cssom/canvas_font.rs`), the bindings in `web/src/canvas_2d.rs` and
`web/src/font_loading.rs` (IDL: `canvas.idl`, `css-font-loading.idl`), and the
engine's `document/fonts_api.rs`. The rules are Chromium's, measured (the
cases `font-*` and `text-*` of `tools/probes/canvas-2d.json`).

- **`font`** is parsed as the CSS `font` shorthand with swb's own parser and
  computed against the canvas element's style (`parse_canvas_font`: a style
  is computed from the declarations of the shorthand as the cascade does, font
  family first). The line height is dropped, `inherit`, `var()`, a size
  without a family, a negative size and an unquoted family with a word that
  starts with a digit are invalid (the old value stays), a relative size
  (`1em`, `larger`, `%`) resolves against the element (`10px sans-serif` is
  the initial value). The getter returns `[italic|oblique] [small-caps] [bold|N]
  Npx family, ...`: a family name that is one plain identifier unquoted, any
  other quoted; the `font-stretch` keywords parse and are not part of the string
  (Chromium's too). A string without a relative unit is cached by text (256
  entries per context); one with a relative unit asks the engine for the
  element's computed style. `textAlign`, `textBaseline` and `direction` ignore
  invalid values (the enumeration setters of Web IDL); all four are in
  `DrawState` and so in `save`, `restore` and `reset`.
- **`fillText(text, x, y[, maxWidth])`**: the text is shaped with swb's text
  stack (`FontContext::itemize` and `shape`: the document's web faces first,
  then the system families and the fallback of the generic families, as for
  HTML text). ASCII whitespace becomes U+0020. A position that is not finite,
  a `maxWidth` that is not a positive finite number, an empty text and a
  singular matrix draw nothing. `maxWidth` narrower than the text compresses it
  horizontally. The alignment moves the origin by 0, half or all of the width
  (`start` and `end` follow `direction`; `direction = 'inherit'` reads the
  element's). The baseline (replaced by ADR 0071 section 1; the first rule of
  step 4, `(A - D + S) / 2` for the top of the em box, fitted the pixel font and
  the monospace family and was 1 or 2 px off for the sans and serif families):
  the em box of the font takes its proportions from the OS/2 typographic ascent
  and descent. `top` puts its top at `y`, `middle` its middle, `bottom` its
  bottom; `hanging` is 0.8 of the rounded ascent and `ideographic` the rounded
  descent above `y`. The baseline is rounded half up in device space, x is not rounded:
  each glyph's mask is placed on the quarter pixel nearest to its position
  (as HTML text is, `text-align-baseline-positions`: 10.4, 10.5 and 10.6 give
  the same pixels, 10.25 and 10.75 others).
- **Drawing**: under a translation with an even scale (`a = d > 0`, `b = c =
  0`) the glyphs are the masks of the font at the device size (`FontContext::glyph_mask`,
  the same masks and cache as HTML text), united into one coverage map over
  the part of the bitmap inside the clip's bounds (`a + b - a b / 255`), and
  the map is filled like any shape (`fill_shape`: the fill color or gradient,
  `globalAlpha`, the composite operation, the clip). Under any other matrix, a
  `maxWidth` compression or a device size over 2,048 px, the glyphs are
  their outlines (`glyph_outline`) turned into path points under the matrix and
  filled non-zero as one path (`coverage_of`); the baseline is a pixel row
  when the matrix has no rotation or shear. A glyph whose box is off the bitmap
  is skipped before its mask is made. The pixel font at 8 to 32 px gives
  Chromium's rows byte for byte (`text-pixel-font-exact-rows`: 9 strings);
  `text-pixel-font-sizes` equal (bounding boxes, sums, hashes).
- **Work**: a call costs 24 units per byte of text (about 70 ns, measured: 4.6
  us for 7 characters at 8 px, 14 us for 4 characters at 32 px, 47 us for 60
  characters at 16 px, a rotated draw of 7 characters 45 us, a compressed one
  38 us, release-like build) and its coverage map's pixels (a call that does not fit what is
  left in the task is skipped, one warning), the outline points 8 each; the map
  and its edges count in the memory budget while they live. A text of 1 MB
  takes 0.65 s (hostile case `canvas-text-megabyte`).
- **Web fonts**: itemization asks for the faces that the text needs; the
  engine brings the context's face set up to date with the stylist before
  each call (a script can run before the first layout) and starts the loads
  that were requested after it (`DocumentState::canvas_fonts`). A face that is
  not loaded draws the next family (the fallback) and `document.fonts.status`
  is `loading` from the request (measured). The text is not drawn again when
  the face arrives: the page does that.
- **`document.fonts`** (amended by ADR 0173 section 1: the constructor, setters, `loaded`,
  `has` and the events exist, and `length` and `item` are gone. CSS Font Loading Module
  Level 3): `FontFaceSet` with
  `size`, `length` and `item` (the value iterator needs an indexed getter in
  swb's generator; Chromium has no `length`), iteration, `add`, `delete` and `clear`
  (the faces are the document's `@font-face` rules; the standard's `new FontFace()`
  is not there, so these only accept a face of the set and change nothing),
  `load(font, text = " ")`, `check(font, text = " ")`, `ready` and `status`; and
  `FontFace` with `family`, `style`, `weight`, `stretch`, `unicodeRange`,
  `variant`, `featureSettings`, `display`, `status` and `load()` (no `loaded`
  attribute, no setters). A string that is no font is a `SyntaxError` (a
  rejection for `load`); `load()` without arguments rejects with a
  `TypeError`. The faces that a call finds (`FontContext::web_faces_for`): of
  each named family with web faces, the faces with the descriptors that
  CSS Fonts 4 §5.2 selects for the query's weight, stretch and style (also a
  face that failed), whose `unicode-range` holds a character of the text; a
  system family finds none (so `load` gives `[]` and `check` true). `check` is
  false while a found face is not loaded (also an empty text: no face covers a
  character, so true); `load` asks the page to load the unloaded faces among them
  and gives a promise that resolves with the `FontFace` objects (the same
  objects as the iteration's) when all are loaded, and rejects with a
  `NetworkError` when one failed (a `QuotaExceededError` rejection when 4,096
  calls wait). `status` is `loading` from the first request (text or `load`)
  until the task after the one that settled the promises (measured: a `then`
  callback of `load()` still sees `loading`), when `ready` resolves (one
  promise per load cycle: `fonts.ready === fonts.ready`; a new pending one
  when a load starts). The engine
  tells the runtime when a font file arrived or failed (`Page::deliver_font_events`
  after the completions and in `pump`), which polls its waiting calls
  (`ScriptRuntime::fonts_settled`) and, once nothing waits and no file loads,
  runs `fonts_done`. (M26 step 4 removed the departures that this text had:
  no events, no `FontFace` constructor, no `FontFace.loaded`, no `has`; see
  the amendment below. The text about `length` and `item` is superseded too.)
- **Amendment (2026-12-27, M26 step 4): the fonts of scripts.** The code is
  `web/src/font_loading.rs` (the set), `font_loading/face.rs` (`FontFace`),
  `font_loading/event.rs` (`FontFaceSetLoadEvent`), `swb_style::FontFace`
  (`style/src/font_face/script.rs`: the descriptors that a script gives, with
  the parsers of the `@font-face` rule), `swb_text` (`text/src/web/script.rs`:
  the faces of scripts next to those of the rules) and the engine
  (`document/script_fonts.rs`, `web_fonts.rs`). The values are Chromium 148's
  (`tools/probes/font-faces.json`, `crates/engine/tests/font_faces.rs`).
  - `new FontFace(family, source, descriptors)` takes a `src` text or an
    `ArrayBuffer` or view. A descriptor goes through the parser of its
    `@font-face` descriptor; a value that does not parse, or a source that does
    not, makes a face with the status `error` and a `loaded` promise that is
    rejected with a `SyntaxError` and counts as handled (Chromium); the same
    for a buffer that is no font (`Invalid font data in ArrayBuffer.`). The
    attributes read back the text of the value as Chromium writes it (keywords
    in lower case, `unicodeRange` as `U+25-FF, U+400-4FF`, feature and variation
    settings in the order of the page); setters throw a `SyntaxError` for an
    invalid value. `variant` takes `normal` and `small-caps` only; `width` does
    not exist (both measured). A buffer is decoded and parsed in the
    constructor (the status is `loaded` at once); a `url()` face loads when
    text needs it or when `load()` or `FontFaceSet.load()` asks: through the
    loader as the faces of rules, with the CORS rules of M25 step 1.
  - `FontFaceSet` is an `EventTarget` and `setlike<FontFace>` (the generator
    writes the iteration; `size`, `has`, `add`, `delete` and `clear` are in the
    IDL), with `onloading`, `onloadingdone`, `onloadingerror` and
    `FontFaceSetLoadEvent`; `length` and `item` are gone. The set lists the
    faces of the rules, then the faces that scripts added in the order of the
    additions. `add` of a rule's face does nothing, `delete` of it gives false
    and `clear` leaves it (measured). The iterators and `forEach` work on the
    elements that the set had when they started (measured: a face added or
    deleted meanwhile is not seen). `fontfaces` of an event is a new frozen
    array at each read (measured).
  - The events: `loading` when the set goes from `loaded` to `loading` (a face
    of the set starts to load), `loadingdone` with the faces that loaded or
    failed, `loadingerror` with the failed ones, then `ready` resolves, in the
    task after the one that settled the promises. A face that is not in the set
    loads without events; a face that leaves the set while it loads is listed in
    the next `loadingdone`.
  - A face of a script takes part in text and canvas `font` matching while it
    is in the set, after the faces of the rules and in the order of the
    additions, so a face added later wins over an equal one. A missing
    descriptor and its initial value (`font-weight: 400`, `font-style: normal`)
    are the same for the matching, also for two faces of rules: they are one
    composite font (Chromium 148, probe case `rule-composite`). The faces of
    scripts stay when the sheets change. A face of the set loads when text needs
    it (HTML text and canvas), not when it is added.
  - Limits: a document has at most 4,096 faces of scripts and 256 MiB of
    decoded buffers (faces that are not in the set and that no object holds go
    first); over them `new FontFace()` gives a face with the status `error`
    and the message `The document has too many fonts.`. A buffer is at most 32
    MiB (the limit of web fonts). The set takes at most 8,192 faces of
    scripts (`add` ignores more, with a warning). At most 4,096 `load()` calls
    wait, and the faces that they hold (the arrays that they resolve with) are
    at most 1,048,576 together; the others reject with a `QuotaExceededError`.
    Calls that find the same faces share one list. A call settles when the
    engine reports a font file (not at each new `load()`); a new call looks only
    at itself and at the faces that it started. `new FontFace()` checks the
    length of a buffer against the 32 MiB before it copies the bytes.
  - Setters of the face of a rule check the value and change what the object
    reads back; the rule and the matching stay (Chromium changes the face).
  - Departures (the rows of `font_faces.rs`): `FontFaceSet` is a global (Chromium
    has no interface object); `calc()` in a descriptor reads back as written
    and `oblique 1turn`, a `calc()` stretch and `"wght"` without a number do not
    parse; `url(` without `)` as a source is an error (Chromium takes it as an
    empty URL: status `unloaded`); the prototype of the set's iterators has
    `%IteratorPrototype%` as its parent (in Chromium 148 it has not: the
    parent is a different object; not in the probe file); a set takes no face of another document, and a face of a frame
    that went away has the status `error`; the face objects of the rules stay
    when the sheets change. `FontFaceSet` is not in workers (`[Exposed=Window]`:
    swb has no fonts in workers).
  - This port also has `FontFace.width` (Chrome 159 has it; ADR 0173).
- **`toDataURL(type, quality)`** (`HTMLCanvasElement`): the PNG of the bitmap
  (`png.rs`: the straight pixels of `getImageData`, rows without filter, zlib
  `Compression::fast`), every `type` and `quality` give a PNG (the standard for
  a type that is not supported; Chromium has JPEG and WebP; since M26 step 8a
  JPEG and WebP exist, ADR 0071 section 6); `data:,` for a
  canvas of width or height 0, for a canvas past a limit (no bitmap), for a call
  that does not fit the task's work (3 units per pixel) and for a PNG over 64
  MiB; a `SecurityError` for a canvas that is not origin-clean (the message of
  Chromium); a canvas without a context gives the PNG of a blank image, encoded
  row by row without a bitmap (`Canvas::blank_png`) and charged to the document's
  work budget like any other (so a loop of calls on a canvas of 8,192 x 8,192
  gets `data:,` after the first in a task).
  Chromium's bytes are not matched (its encoder's); the pixels are. 765 us for
  480 x 300. The encoder is hand-written (signature, chunks, CRC, zlib through
  `flate2`) and not the `image` crate's PNG encoder, for two reasons. It takes
  the rows from a callback and compresses each one at once, so a canvas without
  a bitmap (`Canvas::blank_png`, up to 64 Mi pixels) is encoded without a buffer
  of the whole image, and its work is charged before the first row (the
  must-fix of step 4: `toDataURL` of a huge canvas without a context); the
  `image` encoder takes a whole buffer. A switch would also change the output
  bytes. `toBlob`, `captureStream` and `transferControlToOffscreen` do not
  exist (`toBlob` exists since M26 step 8a, ADR 0071 section 6).
- **`stroke()` and `strokeText()`** exist and draw nothing (one warning): the AWS
  WAF script of Ars Technica (a fingerprint of the 2D context) calls both after
  `fillText`, and with the members missing its promise threw a `TypeError`
  that Chromium does not have. M18 has no stroker; a real one is the work of
  M19 (the backlog). `measureText` is not in M18 (the game does not use it).
  Since M19 step 2, `stroke()`, `strokeRect`, `strokeStyle` and the line styles
  draw (ADR 0052); since M26 step 7 `strokeText()` and `measureText()` too (ADR 0071
  sections 1 and 2).
- **Hostile cases** (module `canvas`): `canvas-text-megabyte` (a text of
  1,000,000 characters, 3 alignments, a rotation: 0.65 s), `canvas-text-huge-font`
  (sizes of 1e6 and 1e300 px, huge scales, 5,000 calls: 0.3 s),
  `canvas-text-many-fonts` (10,000 different fonts: 0.5 s),
  `canvas-fonts-load-in-a-loop` (100,000 `load` and `check` calls: 2.5 s),
  `canvas-to-data-url-huge` (8,192 x 8,192, 20,000 x 3,000 and 32,767 x 1
  canvases, 150 calls, and two canvases without a context in loops of 100,000
  calls).

### 14. Gradient dither and the racing game (step 5)

**Gradient dither.** The racing game showed it: its full-screen light and
shade layers are gradients, and swb's frames differed from Chromium's by up to 7
levels over the whole frame (the game then quantizes the layers itself in steps of
5 or 6 levels, so a difference of one level at a step's edge becomes 5 or 6).
Chromium dithers the color channels of a gradient and does not dither the
alpha (the cases `gradient-dither-opaque` and
`gradient-dither-alpha-on-black` of `canvas-2d.json`: a gradient of one level
over 100,000 px at 65 fractions of the level, premultiplied, on a clear canvas
and over black). The pattern is an ordered one of 8 x 8 device pixels of the canvas
(period 8 in both directions, 64 distinct thresholds: `DITHER` in `gradient.rs`).
The order of the steps (measured with the alpha cases): the gradient's color is
premultiplied in float, the threshold's offset from the middle of a level
(`(64.5 - k) / 64 - 0.5`, `k` the table's entry) is added to each color
channel, the channel is cut to the source's alpha (so a color of alpha 100.25
never shows 101), and only then is the source blended with the destination in
float and the result stored with one rounding. swb does the same for
`source-over`, `lighter`, `multiply`, `screen` and `destination-out`
(`graded_blend` in `composite.rs`); the other operations read the dithered
bytes. Result: every gradient key of `canvas-2d.json`, both new cases and the
hash of the game's layers are exact (the tolerances `DITHER` and `layers_same`
of `canvas_2d.rs` are gone), except for rotated edges. In the game's frames
the differences fell from up to 7 levels in 10,000 pixels (half of the frame
differed) to the edges of curves: 436 pixels, up to 9 levels.

### 15. The game in the GUI (step 6)

The window loop of ADR 0040 runs the game as it runs the clock: the game's
`requestAnimationFrame` loop asks for a frame after each task that drew, the
canvas snapshot bumps the content generation of its image, and the frame is a
paint-only refresh (no style, no layout, no display list work; the
`race_frames` test counts 0 style and 0 layout runs in 40 frames). The canvas
is scaled by the game's `fit()` to 1200 x 750 CSS px at a 1280 x 800 viewport
(2.5 times, `image-rendering: pixelated`), 88 % of the page: the frame is a
full raster by the 50 % rule of ADR 0044 section 18 (4.4 ms median). At a page
where the canvas covers less than half (2400 x 800) the damage is the canvas's
box (the test asserts at least 35 of the 40 frames are region frames, none a
full raster, and every damage rectangle lies in the box) and each frame equals
a full render. The test `race_frames` (7 tests, about 30 s) also checks that
the box of `#screen` in a rendered frame holds only colors that the canvas has
(nearest sampling; a smooth scale adds blends).

One defect kept the game from behaving as in Chromium: `KeyboardEvent.repeat`
was always false, so a held key in a menu moved the selection at the repeat
rate (the game ignores repeats: `if (!e.repeat) hits.add(code)`).
`Page::key_down_repeating` sets `repeat` on `keydown` and `keypress`; the GUI
passes winit's `KeyEvent::repeat` (X11 detectable autorepeat: a press with
`repeat` true after 650 ms, then about 24 per second, no release between).
The GUI skips the presses that winit makes up when the window gets the focus
(`is_synthetic`; Chromium sends no `keydown` for a key that is already down)
and keeps the synthetic releases. When the window loses the focus, or the
address bar takes it, the page gets `blur` at the window and
`document.hasFocus()` turns false (`Page::set_window_focus`); it gets `focus`
when the focus comes back. The game clears its held keys on `blur`.

Measured on a private Xvfb with the release build (`gui-latency
super-on-and-off-road --js --trace race-drive --settle 10`, 1280 x 840 window;
Chromium 148 headless, muted, `animation-cpu super-on-and-off-road --js
--query ?demo`, 10 s):

| | swb | Chromium |
|---|---|---|
| frames per second in a race | 39.9 | 60 |
| frame interval median / p90 / max | 22 / 35 / 96 ms | 16.7 ms |
| page render per frame (median / max) | 4 / 11 ms | n/a |
| CPU of the process | 96 % of one core | 30.5 % (renderer 23, GPU 7) |

The main thread is saturated: of 0.52 s of busy time, 0.40 s is the pump (the
game's script, the interpreter) and 0.11 s the redraws. The game's fixed step
(1/60 s) runs at the frame rate that this allows. No tuning was done (owner decision).

### 16. The exit test (step 7)

`crates/engine/tests/m18_exit.rs` (pattern: `m17_exit.rs`) has a module per works
item with its map and guards that every named test, probe case, answer and hostile
case exists. Step 7a ran the tools (release build, main at ceee9a34); the numbers
are in the modules and in `docs/milestone-records.md` (M18 "Step 7
results"). One test was added:
`fixture_scores.rs` `the_racing_game_without_javascript_is_chromiums_screenshot`
(item 7: the tool's pixel score of 1.0000 had no Rust test).

Verdicts:

| Item | Verdict |
|---|---|
| 1 Loading and title | Met with departures: curve edges in the canvas (at most 2 levels at grid points); the tool's pixel score of the JS-on page is 0.5145 under `--virtual-time` (the game's "until 3 ms" loops reach the 5 s limit: roadmap backlog, "Automation API and virtual time"); Chromium's console on the game is not recorded. |
| 2 Menus | Met with departures: the state is exact in all cases; curve edges; `menu-track-row-switch` compares the first two track switches only. |
| 3 The race | Met with departures: the state is exact; about 440 of 144,000 pixels a frame differ (shadows and wheels), at most 3 levels at the grid points (4 in some menu and real-key cases); two cases run only in the ignored release test (24.5 s, passed). |
| 4 Driving | Met with departures: the state is exact in all 18 cases, with synthetic and real keys; curve edges; no fixed sequence drives a full lap. |
| 5 The GUI | Met with departures: the game runs and is played with the keyboard, the canvas is scaled crisp (nearest), no layout in a frame; 39.9 frames per second and 96 % of a core against Chromium's 60 and 30.5 % (no number was required; the interpreter is not tuned); at 10 sample points of the scale probes (scales 3.5 and 481/480, not the game's 2.5) a device pixel on a source pixel edge shows the other source pixel in Chromium. The owner plays at the end. |
| 6 The pixel font | Met with departures: the pixel font at whole-pixel positions and `document.fonts` equal Chromium's byte for byte; at fractional positions and under a `maxWidth` compression the glyph coverage is one level off in some pixels (127 against 128); the system fonts differ (hinting, `top` baseline), also in the fallback before the load; no `measureText`. |
| 7 JavaScript off | Met: geometry, size, relative and pixels 1.0000; every pixel of the screenshot within 2 levels (test). |
| 8 Canvas 2D beyond the game | Met with the listed departures of "Departures (backlog)" (small circles, rotated edges, one `color-dodge` cell, image alpha, system fonts, missing strokes, `measureText`, `createPattern`, `Path2D`). |
| 9 Hostile pages, other targets, no script error | Met with open points: all 29 canvas cases ok (the 28 cases of `hostile_cases/canvas.py` and `canvas-huge-sizes-js-on` of `inline_svg.py`; max 5.07 s, 390 MiB); the other targets equal M17 with JavaScript on and off, except `js-ars-technica` pixels 0.9980 to 0.9990 (its random A/B variant, not M18); `CANVAS_GAP_ERRORS` is empty. Open: the console of the other targets was not compared with Chromium's or M17's. |

Not part of the checks: a hostile case `color-mix-200000-distinct-colors` went over
its memory limit by 1 % in step 7a (1,035 of 1,024 MiB). The same code as at the end of
M17 (d50b6a1) now measures 1,033 MiB on this machine (1,022 MiB in M17 step 4a), so M18
did not cause it; the case's limit is 1,100 MiB now.

### Departures (backlog)

- Text (step 4): the system fonts' hinted glyphs (Chromium hints them: the ink
  differs by up to 2.5 %, a row more or less) and the `top` baseline of the sans and
  serif families (1 or 2 px); the half coverage of a glyph at a fractional x, under
  a compression by `maxWidth` and under a transform that is not a translation
  differs by one level in some pixels (127 against FreeType's 128; the sources
  are scaled by `c + 1`); the tests compare within 1 (`LIST_TOLERANCES`);
  `small-caps` is parsed and not drawn; no `measureText`, `letterSpacing`,
  `fontKerning`, `textRendering`, `wordSpacing`, `fontStretch`,
  `fontVariantCaps`, `lang` (all of them exist since M26 step 7, ADR 0071);
  `strokeText()` draws since M26 step 7 (`stroke()` since M19 step 2, ADR 0052);
  `toDataURL` gives PNG for every type (JPEG and WebP since M26 step 8a, ADR 0071
  section 6); `document.fonts` has no events and no
  `FontFace` constructor; `document.fonts.length` and `document.fonts[i]` exist
  (Chromium has neither; the value iterator needs the indexed getter); a
  `font` string with `rem`, `rlh`, `vw`, `vh` or the like is resolved against a
  root font size of 16 px and the default viewport, not the page's root element
  and viewport (the string is parsed against the canvas element's computed
  style).

- Paths (step 3): curves differ from Chromium's by up to 81 levels at an edge
  pixel (a circle of radius 3.5; 60 at a circle of radius 6; most keys below
  55; Chromium's small circles are squarer and its rasterizer is uneven
  between the top and the bottom of a circle), sloped edges by up to 15; the
  cutting of cubic and quadratic curves is the textbook bound and not
  measured; the minimum of 16 sides and the tolerance are fitted to the
  circles and ellipses of the probe only (radius 0.5 to 10); `Path2D`,
  `roundRect`, `isPointInStroke`
  and `createPattern` do not exist (strokes: ADR 0052, M19 step 2); a path under a singular matrix adds
  nothing (Chromium's rule for `arc` and the curves is not measured); a path
  keeps at most 2 Mi points.
- Gradients (step 3): a fill of 4,096 pixels or more quantizes the offset to
  1/1,023 (interpolated between the entries).
- Clip (step 3): a clip mask that the memory budget does not allow, or that
  the work budget does not allow, clips everything (Chromium has no such
  limit).

- Rotated fills: exact area coverage, not Chromium's supersampling (up to
  38 levels at an edge pixel).
- `color-dodge`: one cell of 64 (Chromium's approximate reciprocal).
- Nearest-pixel scaling: at a few points where a device pixel's center is
  exactly on a source pixel edge, Chromium's float rounding takes the other
  pixel (scale 3.5 at row 262; the 481 x 301 sizes).
- `image-rendering: auto` scales a canvas up bilinear; Chromium uses
  another filter for scaling up (2 x 2 to 6 x 6: 175 where bilinear gives
  170).
- The system color `Highlight` in `fillStyle`: swb's CSS value #b5d5ff,
  Chromium's canvas rgba(0, 65, 198, 0.8).
- `getImageData` with `{colorSpace: 'display-p3'}` labels the sRGB pixels
  `display-p3` (no conversion).
- No WebGL: a canvas that asked for WebGL still gets a 2D context.
- `drawImage` (step 2b): `globalAlpha` below 1 on an image is a level off in
  some cells (`source-over` 23 of 64 at 0.5, `source-in`, `source-out`,
  `destination-in`, `destination-atop` 5 to 22, and a few cells at 0.1 and
  0.25); `medium` 5 pixels of 370 one level off; rotated and skewed images
  have the exact-area edges (up to about 40 levels from Chromium's); the
  bicubic `high` and `medium` filters apply when the image is scaled up along
  both axes (Chromium's switch for a scale up in one axis and down in the other
  is not measured); a destination smaller than a pixel is anti-aliased, the
  boundary between that and the rounded pixels is a guess; an image of another
  origin taints the canvas (with `crossorigin` and the consent of its server it does
  not: ADR 0176); video elements as sources draw nothing (they draw since ADR 0167); a node of another document as the source is
  a `TypeError`. (Amended by M26 step 8b, ADR 0071 sections 8 to 10: SVG images
  draw, at the size at which the call needs them, and taint a canvas as raster
  images do; `ImageBitmap`, `OffscreenCanvas` and `createImageBitmap` exist.)

## Consequences

- A canvas costs its bitmap once, plus one copy per frame in which it
  changed and shows.
- The composite arithmetic is swb's own code: a change of tiny-skia does
  not change canvas pixels; a change of Chromium's needs new answers.
- `DisplayItem::Image` has a `pixelated` flag; the damage diff and the
  equality of items compare it.

## Alternatives

- Bitmap in the script's host data only, and the engine asking the runtime
  for pixels before a frame: the runtime is lent during tasks and a page
  has several, so the engine would need a path into each.
- tiny-skia's blend modes and path filling for the canvas: simpler, but
  one pipeline cannot give the three kinds of arithmetic of section 4, and
  its anti-aliasing was up to about 100 levels off at rotated edges
  (measured on `transform-fill-rect`).
- A canvas as its own display item: the image item already has the damage,
  the region raster, the clips and `object-fit`.
