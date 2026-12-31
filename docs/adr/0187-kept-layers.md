# ADR 0187: Kept layers, put together on the graphics card

- Status: accepted (2026-12-26)
- Applies to: `crates/paint/src/scene.rs` and `scene/`, `crates/engine/src/document/layers.rs`,
  `crates/macos/src/compositor.rs` and `compositor/`, `crates/swb/src/gui/screen.rs`, `gui/card.rs`,
  `gui/compose/layers.rs`
- Amends: ADR 0162 (its `IOSurface` is the second way now), ADR 0044 section 8 (the frame grid follows
  the display), ADR 0040 section 2 (when a frame is drawn)

## Context

ADR 0186 made a frame 2 to 4.5 times as fast. A page with an animation over its whole window still needed 46 ms for a
frame at 1440 x 900 CSS px with two device px, and most of a second on a 6K screen when the limits of the filters sent
it back to one thread. More threads do not help: the memory is the limit.

These frames change little. A picture moves, a bar stays where it is while the page scrolls below it. The damage of a
frame (ADR 0044 section 18) cannot use that, because a moved pixel is a changed pixel.

## Decision

### 1. The display list is divided into layers

`Scene::build` walks the display list. A *mover* starts a layer of its own:

- a composited transform group (its transform or opacity is animated);
- a box that is fixed to the viewport, and a sticky box.

What is painted between and above movers goes to the lowest layer that keeps the paint order. Boxes that move against
each other when the page scrolls down count as overlapping if their columns overlap, and all of them do if the page
scrolls in both directions. So a scroll does not change the division, and it is made once for a display list. A clip
around a mover becomes a clip of the step. A `backdrop-filter` is a step between the layers.

Some lists cannot be divided. What reads the pixels below it (blend modes, a `backdrop-filter` inside a turned box) or is
drawn as one group (filters, masks) must not have movers inside or below it. Then the window draws the page as before,
into kept pixels with damage, and gives it to the graphics card as one texture.

The same happens above the limits, so that a page cannot take all memory: 400 steps, 8 groups inside each other, 4096
tiles in a frame, a layer that shows more than 6 times the pixels of the window, layers that show more than 12 times
these pixels (and more than 512 MB) together. A page that was over a limit of pixels or tiles gets its next try after
30 frames.

### 2. Tiles

Each layer has a grid of 1024 x 256 px, with 1 px of the neighbours around a tile. A frame draws the tiles that show and
are new or changed. The change is the damage of the layer's own list (`list_damage`), with the media keys of images,
videos and canvases; a list that is the same object as in the last frame is not compared. A tile that does not show
remembers its damage. Tiles that do not show go when the textures are larger than 256 MB and than 4 windows, the oldest
first.

What a frame draws of a layer is a raster of parts, in bands on several cores (ADR 0186). Parts far from each other are
rasters of their own: a group with a filter is as large as the box around all parts of a raster. On linear.app, frames
with a column and a caret far from it took 78 to 139 ms, and frames with the column alone 12 to 24 ms.

A layer that an animation scales keeps its pixels while the scale changes: its resolution is the scale rounded up to a
power of two, as for the layers of ADR 0044 section 19. A layer of more than 2 million pixels has four steps between these
powers. A picture over the whole window that goes from 1.12 to 1 had four times the pixels that showed, took 60 ms for a
frame and lost its blur, because it was over the work limit of the filters.

A box snaps to the same pixel in all tiles, because positions are rounded to a grid before the origin of the tile is
subtracted.

### 3. The compositor

`swb_macos::Compositor` draws the picture with Metal into a `CAMetalLayer`. The toolbar, the status bubble and the
notices are textures too. It has the operations of the scene: quads with a transform and an opacity, up to 4 rounded
clips, groups, and backdrops (a blur in two passes of 16-bit floats at a reduced resolution, and color changes).

- The passes of a frame are planned before they are encoded. The textures are private memory of the card; writes are
  copied at the start of the next command buffer, so a frame that is still being drawn keeps the old pixels.
- The corners of neighbouring tiles are joined if they are closer than 1/128 px, or a turned layer shows seams.
- The shaders are compiled from source at the start (4 to 5 ms), so the build needs no Metal toolchain.
- A frame of 252 tiles at 6016 x 3384 px takes 0.12 ms of the processor and 2.4 ms of the card.

The crate gets one dependency, `objc2-metal` 0.3 (Zlib, Apache-2.0 or MIT), of the family that it already uses.

`SWB_COMPOSITOR=off` in the environment leaves the card out. The window also does without it on a Mac without a Metal
device and after three failures; then `Surface` (ADR 0162) shows the pixels.

### 4. When a frame is drawn

- `-[CAMetalLayer nextDrawable]` blocks while the display has no place for a frame. A thread calls it as soon as a
  frame is on its way and wakes the event loop when the next one can be drawn. Before that, the window draws nothing, and
  scripts and input run on. The call gives nothing after a second for a window that does not show; then the thread tries
  again, so the last frame is drawn when the window comes back. The main thread waited 25 ms for each frame before.
- The frame grid of the page has the rate of the display, up to 60 Hz (`Page::set_frame_rate`). A display of 30 Hz got
  two rendering updates for each picture before.
- On a display slower than 50 Hz only two frames are in work, not three: each one that waits is a delay of 33 ms.

### 5. Only the window of macOS

`swb_paint::scene` and `Page::render_layers` are on all systems, with no caller in the window of Linux. Screenshots,
headless mode and the tests of pages draw as before.

## Checks

- `scene/tests.rs`: hand-made lists, and 150 random lists with fixed and sticky boxes, masks, clips and filters, each
  changed three times and drawn at two scroll offsets, put together by `scene::software` and compared with one raster of
  the list.
- The frame oracles of the engine (`tests/common/damage.rs`) draw every frame of their pages in layers too, with the
  same textures from frame to frame.
- `gui/compose.rs`: windows with toolbar, bubble and scrolling, in software and on the graphics card, against the pixels
  of the simple path.
- `window.screenshot` with `shown` gives the last frame as the card draws it. Four pages were compared with their plain
  pictures at two device px: except for what moved between the two, at most 124 of 4.6 million pixels differ by more
  than 24 levels.

What is turned, scaled or placed at a part of a pixel has other edges than in one raster: the card samples kept pixels,
the raster draws the shape again. The 124 pixels are two small arrows in a sticky box, one pixel higher or lower. The
tests allow a few such pixels. At a zoom like 125 % or 67 %, a row of text or an edge at half a pixel can round to the
other side.

## Result

Apple M1 Max, two device px per CSS px, medians in ms. "Bands" is ADR 0186.

| Page | Animation: at first | Bands | Layers | Scroll: at first | Bands | Layers |
|---|---|---|---|---|---|---|
| A sports club, 1440 x 900 | 210 | 44 | 3.5 | 101 | 51 | 0.9 |
| The same, 3008 x 1600 | — | 799 | 3.1 | — | 183 | 1.3 |
| linear.app | — | 80 | 29 | 227 | 79 | 0.4 |
| Classified ads | | | | 153 | 64 | 0.4 |
| notion.com | | | | 158 | 54 | 0.9 |

The sports club shows 30 pictures a second in the window, which is all that the display of 30 Hz can show (4 to 11
before), with about 40 % of a core instead of 210 %. While it scrolls, it shows 22: pictures are decoded on the page
thread when they first show (roadmap). The footprint of the process grows by 75 to 140 MB.

The animation of notion.com changes a small part of the page and gains nothing (2 to 8 ms with both ways, from run to
run).

## Known limits

- An `iframe` and a scroll container inside the page are content of a layer: a scroll inside them draws. (A video was too;
  it has a layer of its own since ADR 0212.)
- An `iframe` whose content reads the pixels below it (a blend mode) sees only those of its own layer.
- A display faster than 60 Hz gets 60.
- Not checked: what the glass of the display shows (only the pixels of the card), the change of the window size by hand,
  a minimized or covered window, a real failure of the graphics card.

## Alternatives

- **Core Animation layers** (`CALayer` for each layer). The system would put them together, but clips, groups and
  backdrops of CSS do not map to its layer tree, and its picture cannot be read back for a test.
- **`wgpu`.** It is portable, but a large dependency for a few shaders. The scene does not depend on Metal, so another
  backend can come.
- **Draw everything on the graphics card.** Text, gradients and paths would have to be written again, with other
  pixels than the raster that all tests compare.
- **Larger tiles or whole layers.** A layer is as long as the page.
