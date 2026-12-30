# ADR 0075: A scroll moves the pixels of the last frame

- Status: accepted (M28 step 2)
- Date: 2026-12-29
- Applies to: `crates/paint/src/damage/scroll.rs`, `crates/paint/src/damage.rs`,
  `crates/paint/src/raster.rs` and `raster/` (the device coordinates, the bands of linear
  gradients, the region raster), `crates/engine/src/document/frame_damage.rs`,
  `crates/swb/src/gui/compose.rs`, `crates/swb/src/gui/framelog.rs`, `crates/swb/src/bench.rs`
- Builds on: ADR 0044 section 9 (the cost of a frame) and section 18 (the damage rectangles and
  the region raster), ADR 0063 (scroll offsets in whole device px)
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `f32455ba` (its ADR 0044
  section 23), as at `71049cec`. The fork allows rounding differences after a scroll; swb does
  not (section 3).

## Context

A scroll of the viewport was a full raster (ADR 0044 section 18): the raster parameters change,
so the last frame could not be compared. On a page at scale 2 a wheel step rasterized 4 Mpx,
although most of them were already in the last frame, moved by the scroll distance.

The fork moves the kept pixels and draws only what a full raster at the new offset draws
differently. Its frames after a scroll are not exact: the positions of curves, scaled images
and gradients are `f32`, and the same drawing at another row rounds differently. Its oracle
allows 1 % of the pixels off by 2 levels, and in random lists 16 pixels off by 32 levels.

The owner's rule for swb: each frame after a scroll equals a full raster of that frame, byte
for byte.

## Decision

### 1. When the pixels move

`render_frame` (`frame_damage.rs`) moves the kept pixels when the caller kept them
(`render_update`), the last frame was complete (no budget left anything out), the target has
the same size, and `Shift::between` finds a shift: the raster parameters differ in the viewport
scroll offset only, at the same scale, and both offsets are whole device px
(`RasterParams::whole_device_scroll`: the product of offset and scale is within 10^-6 relative,
at least 10^-3 px, of a whole number). The engine keeps the viewport offsets in whole device px
at every scale (ADR 0063), so every scroll of the viewport qualifies, also at 1.1, 1.25 and 1.5
and with a page zoom. A shift that leaves no pixel inside the target is a full raster.

`Shift::apply` moves the rows (and columns) of the target with `copy_within`. The damage of the
scroll ([`scroll_damage`], section 3) with the exposed strips, the overlay of the scroll
indicators at their old and new places, and the boxes of backdrop filters that it touches
becomes at most 48 disjoint rectangles (`merge_scroll_damage`: the rows between edges are cut
into pieces; with more pieces, the least costly pairs are merged until 48 remain). More than
three quarters of the viewport is a full raster. The region raster draws the rectangles.

The walk of the two lists stops as soon as its damage surely covers more than three quarters of
the viewport (`Covered`): a grid of 32 x 32 cells over the viewport counts the cells that a
rectangle of damage or an exposed strip holds whole. Their area is at most that of the damage,
which the merge only makes larger (whole pixels, merged boxes, the boxes of backdrop filters),
so the frame is a full raster either way. Damage inside an open filter group does not count
(the end of the group clips it). On BBC the walk stops at the fixed layer that covers the
viewport; that layer comes last in the order of painting, so little of the walk is saved there.

### 2. The raster draws a moved item at moved device coordinates

The raster used to compute device coordinates as `(x - scroll) * scale`. With an offset of
`f32` CSS px that is a whole number of device px only up to rounding (0.8 at scale 1.25), the
results at two offsets did not differ by a whole number. Now, when the offset is whole
(`whole_device_scroll`, the page's raster, not a transform layer), the raster multiplies first
and subtracts the offset `D` (whole device px) last: `x * scale - D`
(`Rasterizer::list_point_to_device`, `device_translation`, the matrix of paths, transform and
composited layers). Where the result is visible (from 0 up), `x * scale - D` is exact in `f32`,
so the device coordinates of an item at two offsets differ by exactly the shift. At offset 0 the
formula is the old one: full rasters at the top of a page do not change.

Rounding to whole pixels is halves up also below 0 (`round_half_up` in `snap`,
`snap_by_size` and the baseline of text): `f32::round` rounds -2.5 to -3, which a shift of 3 px
turns into another pixel than 0.5. For values from 0 up the result is that of `round`. A
frame's origin inside the page is computed from its snapped corner plus `D`, the same at every
offset.

### 3. What is damage after a scroll

The diff of ADR 0044 section 18 compares the old and the new list at the new offset: what moves
with the page moved with the pixels. To its result comes what is equal in both lists and still
has other pixels (`scrolled_item`, `scrolled_group`):

- fixed boxes, and sticky boxes whose offset changed: their items at the old place and at the
  new one;
- what the edge of the viewport cuts (the *kept area* is the part of the viewport whose pixels
  were inside it before): a path that reaches out of it was clipped by the edge of one of the
  pixmaps, and tiny-skia gives its curves other coverage;
- items that snap to whole pixels (rectangles, borders without rounded corners, clips, single
  images) whose snapped edges do not move by exactly the shift, computed with the arithmetic of
  the raster in both frames;
- text whose baseline or subpixel positions round differently in the two frames (computed in
  the same way);
- paths that tiny-skia fills in `f32` (rounded corners, rounded borders, SVG paths): measured as
  a black box (`tiny_skia_moves_paths_in_one_binade_exactly`), a path whose coordinates in two
  frames differ by exactly n px gives the same coverage moved by n px when all its coordinates
  stay in one binade of `f32` (between two powers of two) on the axis of the scroll, in both
  frames; across a power of two the rounding of a sum can differ (about 2 % of random curves
  differed). So a path item is damage when its device extent with 2 px of margin, at both
  offsets, crosses a power of two, and the corners of rounded rectangles and the bands of
  rounded borders across the axis of the scroll (their curves and inner edges) are damage under
  the same test. The straight edges of a snapped box are on whole pixels. The test covers every
  value that the raster computes for the drawing: a rounded border computes its inner edge at
  the bottom (right) from the one at the top (left), so its bottom band is damage when its top
  band is; a border whose sides are filled one by one (`draws_rings` is false) also computes the
  middle of the box and the joins of the sides from them, so its bands are damage when the
  whole box crosses a power of two (found by the random lists at base offsets near 256 and
  4096);
- images drawn at a scale that is not a power of two (1, 2, 4, ...): tiny-skia's sample
  positions round differently at each offset (measured: 84 % of random scales differed, none of
  the powers of two, `tiny_skia_moves_images_scaled_by_powers_of_two_exactly`);
- radial and conic gradients that the viewport cuts or whose origin does not move exactly
  (they compute each pixel from its distance to the origin: exact when the origin moves);
  tiled ones whose tile is not whole device px (many tiles are rendered once and drawn as an
  image);
- linear gradients: see section 4; after a horizontal scroll they are damage;
- strokes that the raster builds in device px (dashed and dotted borders, the marks of
  controls), transform groups that are not translations (their layer is resampled), masks,
  frames (their documents are not compared item by item), backdrop filters that the viewport
  cuts, the corners of cut borders whose sides meet at a diagonal.

Groups that no kept pixel shows, and transforms that cannot be inverted (they draw nothing), add
nothing.

### 4. Linear gradients start their coordinates at bands of the page

tiny-skia's linear gradient computes the color of a pixel from its device position through a
matrix: at another row it rounds differently (one level, in the tests at scale 1). The raster
now draws a linear gradient in bands of 256 device rows of the page (`SHADER_BAND`,
`Rasterizer::shader_bands`): each band is drawn into the rows of the surface that it covers,
with the coordinates of the shader relative to the band's first row (or the surface's, if
lower), so the shader gets the same numbers at every offset of whole device px. Only the band
that the top of the viewport cuts starts at the top of the viewport; its rows are damage after a
scroll (at most 256 rows plus the shift, where a gradient is). Inside a transform layer
gradients are drawn as before.

This changes the pixels of some linear gradients below the first 256 rows by 1 or 2 levels
(the snapshot: 4 of 418 files, up to 3,794 pixels of a page, at most 2 levels: the video
controls of `layout-video-sizing`, a bar of `page-senko-rts`, the progress bar of
`page-videojs-700x900`). Pages whose gradients are in the first band are unchanged.

### 5. Region rasters from the fork

The region raster skips items, transform groups and layers that touch no part
(`Rasterizer::can_show`), multiplies the coverage of clip paths only in the parts, and
composites plain layers only in the parts (`blend_layer`). A rounded border composites only the
four bands along its sides (`BorderGeometry::bands`), in full rasters too. The pixels are the
same: `just snapshot` before and after these changes (and the device coordinates of section 2)
is byte for byte equal.

### 6. The GUI

`FrameDamage::shift` says that the kept pixels moved; `changes_every_row` is true for a full
raster and for a shift, and the composer then marks every row of the page as changed
(`compose.rs`). The frame log has `moved=1` for such frames. Tried on a private Xvfb at scales
1, 1.25 and 2 on the Wikipedia and GitHub fixtures: 12 wheel and key steps moved their pixels,
and the window's page area equals the automation's full render of the same frame byte for byte.

### 7. Tests

- `crates/paint/src/damage/scroll/tests.rs`: 2,500 random lists (rectangles, rounded boxes,
  lines, backdrop filters, clips, opacity, blend, transform and filter groups from
  `random_pairs.rs`, and text, borders of all styles, linear and radial gradients, tiled or
  not, filled paths; fixed and sticky groups) scrolled by whole device px at the scales 1, 1.1,
  1.25, 1.5 and 2, from base offsets near 0, 256 and 4096 device px with the items moved by the
  base (a third of the cases each: the band of 256 rows of linear gradients and the powers of
  two of section 3); every frame equals a full raster byte for byte, and where the walk stops
  early the whole walk also gives a full raster (`SCROLL_CASES` and `SCROLL_SEED` run more:
  eight runs of 30,000 other cases were exact). The cells of `Covered` lie inside the damage
  (400 random cases). The black-box tests of tiny-skia of section 3; the move of pixels, the
  shift between offsets, the disjoint parts, the strip and a sidebar, the limits.
- `crates/engine/tests/scroll_oracle.rs` with the exact `DamageOracle`: synthetic pages (boxes
  of every effect, fixed and sticky content, groups with fixed content, a frame, a table with
  collapsed borders, columns, a backdrop filter over the viewport, a gradient over the page, a
  fixed background) at the scales 0.5, 0.75, 0.9, 1, 1.1, 1.25, 1.5 and 2 and at scale 1 with a
  zoom of 110 %, scrolled by scripts, the wheel and the keys, with animations and document
  changes in the same frames; a page of images (a raster image at 1:1, 2x, 4x and 0.5x,
  pixelated at 1:1 and 2x, an SVG image, tiled backgrounds with a whole and a fractional
  origin, a video poster) at 0.5, 1, 1.1, 1.5 and 2 and with a zoom of 200 % (9 of 20 scrolls
  move at the scales where the images are at powers of two, 6 elsewhere); canvases at 0.9, 1
  and 1.25; scrolls between changes of the zoom (120 %, 90 %), the viewport size and the scale,
  at 1 and 1.25; the eight page fixtures at 1, 1.1, 1.25 and 2. Each session also checks how
  many frames moved their pixels, so that a change cannot turn the move off unnoticed.
- The existing damage, region and paint-only oracles pass unchanged.
- Hostile cases `scroll-shift-20000-rounded-boxes`, `scroll-shift-gradients-and-paths-across-bands`
  (`tools/swbtools/hostile_cases/scroll_shift.py`, `--bench 1` at scale 2).

### 8. Measurements

Release build, `swb --bench 3` with `--js` and the fixture's clock, `--size 1280x800`, one
wheel step with its render (the `scroll` stage: up to 40 steps down and back up), medians of
three runs; before: `8460f381` (every step a full raster), after: this step. The `scroll_full`
stage of the same build renders the same steps with a full raster each. Both scroll stages
start with empty raster caches (`Page::clear_raster_cache`), so that they do the same work;
in a first version `scroll_full` ran with the cache that `scroll` had filled, which made full
rasters look faster than they are.

| Fixture, scale | Median before | Median after | p90 before | p90 after | `scroll_full` |
|---|---|---|---|---|---|
| wikipedia-web-browser, 1 | 1.96 | 1.91 | 2.18 | 2.10 | 1.97 |
| wikipedia-web-browser, 2 | 4.36 | 4.12 | 5.05 | 4.53 | 4.19 |
| github-swb, 1 | 5.73 | 3.53 | 11.38 | 6.86 | 3.63 |
| github-swb, 2 | 16.34 | 9.04 | 38.98 | 19.29 | 12.15 |
| bbc, 1 | 9.10 | 9.25 | 15.86 | 10.66 | 9.09 |
| bbc, 2 | 29.03 | 27.70 | 30.66 | 29.11 | 27.91 |

Times in ms. The two builds ran in turns, one run each, three times
(`out/m28/step2-scrollbench.py`), at a load average of 2.5 to 6. Full rasters of this step are
faster than before also without the move (the region raster changes of section 5 and the bands
of rounded borders apply to full rasters too). On GitHub a step rasterizes 17 % of the viewport
(median of 0.70 Mpx of 4.1 Mpx at scale 2) and every step moves its pixels: 9.0 ms against
12.2 ms for a full raster at scale 2, about the same at scale 1. At the top of the page a region
frame costs about a full raster: both compute the coverage of the two clip paths that the
viewport cuts and fill the ring of the large rounded border (section "Consequences"); the first
wheel step takes 6.6 ms against 6.1 ms for a full raster at scale 1 (scale 2: 20.7 against
19.5 ms): the raster of a third of the viewport costs what a full one does (5.3 against 5.2 ms),
and the move and the walk add 0.5 ms. The next steps take less than a full raster (5.8 against
6.7 ms at the third step).
On Wikipedia a step rasterizes 30 % of the viewport, and the copy of the move (about 2 ms at
scale 2) costs about what the raster saves. On BBC a fixed layer covers the viewport and every
step is a full raster; the walk stops at that layer (section 1), but it comes last in the order
of painting, so the time of the damage stays at about 0.25 ms. The fork's numbers (Apple
silicon, scale 2): Wikipedia 5.1 to 3.2 ms, GitHub 21.8 to 7.4 ms, BBC 1.8 ms both.

## Consequences

- A wheel step rasterizes the exposed strip and what does not move: on GitHub and Wikipedia a
  fifth to a third of the viewport.
- Where the drawing of a few large items does not depend on the size of the region (the
  coverage of a clip path whose layer the viewport cuts, the ring of a large rounded border), a
  region frame costs about a full raster, and the first step after the top of a page can take
  up to 0.5 ms (8 %) longer than a full raster (GitHub). No rule picks the full raster there:
  the next steps of the same part of the page are faster as region frames, and a rule that
  forced full rasters while such a layer is cut would make them slower (backlog).
- Moving the pixels costs a copy of the viewport (16 MB at scale 2, about 2 ms): on a flat page
  this is about the cost of a full raster.
- Pages with fixed content over most of the viewport (BBC's fixed layer, Craigslist's cover)
  still get a full raster each step.
- The exactness rests on tiny-skia's arithmetic, measured as a black box. The two tests of
  section 3 fail if an update of tiny-skia changes it.
- Linear gradients below the first 256 rows can differ from before by up to 2 levels.

## Alternatives

- The fork's tolerance: rejected by the owner's rule.
- Linear gradients with swb's own per-pixel code (as radial and conic): exact relative to their
  box at any offset, but every linear gradient would change, and a page-wide gradient computed
  per pixel costs more than tiny-skia's pipeline. The bands keep tiny-skia's colors.
- Bands for every drawing that tiny-skia does in `f32` (paths and images too): exact at any
  binade and any image scale, but it changes the pixels of paths and images and draws a large
  path once per band. Kept as a backlog item.
- A ring buffer for the window's pixels instead of the copy of the move: a change of the GUI and
  of softbuffer's use; backlog.

## Update (2026-12-30, the macOS port): content fixed in a composited group

The random scrolls of section 3 have composited transform groups here (`random_pairs.rs`), and 12 of
2,500 cases then showed old pixels after a scroll. The groups had content fixed to the viewport
inside, as an element with an animated `opacity` and a fixed child has. Two things were wrong:

- `scrolled_group` compared a group with the edge of the viewport by its `bounds`, which leave out
  what is fixed inside (`fixed_bounds`). A group with nothing but fixed content had empty bounds, was
  "outside", and the pixels of that content moved with the scroll. Such a group is redrawn whole now
  (`Group::Whole`).
- `fixed_bounds` of a transform group was the area of the hit regions, without what a filter adds to
  the painted area, so the outermost pixels of a blur stayed. It is the union of both now
  (`group_bounds.rs`).

With both, seven different sets of 2,500 random scrolls equal full rasters byte for byte.
