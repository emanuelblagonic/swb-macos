# ADR 0186: Drawing a frame on several cores

- Status: accepted (2026-12-26)
- Since the merge of 2026-12-29 the parts that ADR 0068 covers too follow ADR 0068; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/paint/src/raster/bands.rs`, `raster/share.rs`,
  `raster/strips.rs`, `raster/composited.rs`, `raster/svg_clip.rs`,
  `raster/parallel.rs`, `raster/layers.rs`, `crates/text/src/glyphs.rs`,
  `crates/engine/src/resources.rs` (`Pictures`), `crates/engine/src/frames/paint.rs`
- Amends: ADR 0044 sections 18 and 19 (the raster of parts and its caches now
  have several threads), ADR 0162 (threads for large images and composites)

## Context

A Retina screen has four times the pixels of the screens that the original was
measured on. On an Apple M1 Max one core drew a frame of these pages at
1440 x 900 CSS px with two device px for each (median, ms):

| Page | Full frame | One step of a scroll |
|---|---|---|
| A sports club: a picture moves over the whole window | 207 | 101 |
| linear.app | 308 | 227 |
| Classified ads: a long page of cards | 147 | 153 |
| notion.com | 58 | 158 |

A frame at 60 Hz has 16 ms. The page of the club got 4 to 11 frames a second in the
window, and the thread that draws also runs the page's scripts. Threads existed only inside one image or one composite
(ADR 0162), which are a small part of these frames.

The raster of parts (ADR 0044 section 18) already draws any rectangle of a frame
with the bits of a full frame. So the parts can be drawn at the same time, if the
raster can share what it writes: the glyph caches, the raster cache, the
budgets.

## Decision

### 1. Bands

`bands::plan` divides the target into 16 bands of rows (at least 48 rows each),
two for each of the 8 threads, because the work is not the same in all of them.
Each band is a raster of the parts inside it. A band draws into a scratch pixmap
with the size of the target and copies its rows; the system gives memory only to
the rows that are touched. The raster cache of a document keeps the scratch
pixmaps between frames.

A `backdrop-filter`, also one in a frame, reads pixels around the ones that it
changes. The band draws those rows too and does not copy them. A box that every
band would have to draw almost whole stays in one band.

One thread draws the frame if the target is small, or if the raster has no
background (then the pixels below are in the target, where other bands write).

### 2. What the bands share

- **Glyphs.** `swb_text::Glyphs` borrows the fonts from `FontContext` and has the
  mask caches behind a mutex, which is free while a mask is made. The rasterizer
  takes `&Glyphs`, not `&mut FontContext`.
- **Composited layers and clip coverages** (`share.rs`). Several bands can need
  the same layer. The first one makes it, the others wait for it. A thread waits
  only for what is inside the layer that it makes, so no circle is possible.
- **The raster cache** and the caches of SVG renderings and reduced images have
  locks of their own.
- **Images.** `ImageSource` is `Sync`. The engine gives the raster a `Pictures`
  value: the images of the document without its script state.

### 3. Budgets

A frame has budgets for its work (ADR 0044 section 18 and the hostile-page set).
Each band has the budgets of one raster. If a band leaves something out, or all
bands together do more than 8 times the work of one budget or hold more than 3
times the open layers (`Budget::most_of_bands`), the bands stop, and one pass
draws the frame. So the limits hold, and what is left out does not depend on the
threads.

Deviation: a frame with 1 to 8 times the work of a budget is drawn complete by
the bands, where one pass leaves out its last groups. One raster of parts has the
same freedom, because it does not count what is outside the parts.

### 4. Only on macOS

The threads for one image or one composite (ADR 0162) are 8 now, not 6, on all
systems. Work inside a band starts no more threads.

`bands::ON` is `cfg!(target_os = "macos")`, as `IMAGE_BANDS` in ADR 0162. The
pixels do not depend on it, but nobody measured the time on Linux, and the tests
there compare more pages with stored pictures.

## Checks

- `damage/random_bands.rs`: 1,500 random lists, with transforms, clips, masks,
  filters and backdrops, drawn in bands of 7, 40 and 64 rows and in one pass, with
  and without a raster cache, and 60 larger ones on threads. All bytes are equal.
- The tests of the damage, of the raster cache and of the hostile pages run with
  the bands on.
- The review found four cases, each with a test now: joint work without a limit,
  a layer with a backdrop drawn in parts, mask rows of a band without its origin,
  and a filter that was cut at the edge of a band.

## Result

The same pages and the same machine (ms):

| Page | Full frame | Scroll | Frame of the animation |
|---|---|---|---|
| The club | 48 | 53 | 46 (before: 210) |
| linear.app | 95 | 77 | 65 |
| Classified ads | 51 | 59 | |
| notion.com | 27 | 53 | |

This is 2 to 4.5 times as fast and not enough. The rest cannot come from more
threads: the memory is the limit when 8 cores blend whole windows. The next step
is not to draw what did not change (ADR 0187).

## Alternatives

- **One thread for each layer.** The pages above have one large layer and many
  small ones.
- **A thread pool crate (`rayon`).** The work is one flat list of bands.
  `std::thread::scope` with a shared queue is 40 lines and has no dependency. The
  start of the threads costs about 0.1 ms.
- **Bands of columns.** Rows of text cross them, and rows are what a copy into
  the window can take as they are.
