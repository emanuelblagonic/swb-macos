# ADR 0162: The window on macOS

- Status: accepted (2026-12-22), amended by ADR 0187 (2026-12-26): the graphics card puts the window together;
  the surface below is the way without it
- Applies to: `crates/macos`, `crates/swb/src/gui/screen.rs`,
  `crates/paint/src/raster/parallel.rs`

## Context

On a Retina screen a window has four times the pixels of the screens that swb
was tuned for. Video showed two costs (window of 1280 x 860 CSS px, scale 2):

- softbuffer 0.4 allocates a buffer per frame, never reuses one (buffer age
  0) and shows it as an image in the color space of the device. Core
  Animation converts its colors on the CPU. This took 40 % of the time of an
  MP4 and 17 % on the YouTube watch page.
- The rasterizer uses one thread. The bilinear scale of a video frame and the
  composite of its layer took most of the rest.

Faster drawing here needs an exception to the rule about `unsafe` code.

## Decision

**A crate for macOS, `swb-macos`.** It holds the calls into Apple's frameworks
that winit does not have. It may contain `unsafe` code, with the lints of
`swb-media-ffi` (ADR 0047 section 4). It is empty on other systems. Its
dependencies are the `objc2` bindings, which winit, softbuffer and arboard
already use.

The crate also has the menu bar, context menus, the lists of selects, the panel for
files, the URLs that other applications open, and the clicks in the title bar
(ADR 0163).

**Frames in shared memory.** `Surface` owns up to three `IOSurface` buffers and
a layer over the window's view. A frame goes into a buffer that the window
server does not read (`IOSurfaceIsInUse`); when it reads all three, the
oldest one is used, and that frame may tear. Each buffer keeps the rows that
changed since it was last written, so a frame writes only those. The buffers
are tagged as sRGB: the window server converts on the GPU. softbuffer stays
the way on the other systems.

**Large images in bands.** An image whose drawn rectangle has at least 192 Ki
pixels is drawn in bands of 32 rows by up to 6 threads (8 since ADR 0186). The bands start at
fixed rows and the choice depends on the size of the whole image, so a raster
of parts still equals a full raster. A band samples at positions with another
rounding: single pixels differ from one pass by one level. For that reason
bands are on macOS only. The composite of a large layer uses the same threads
on all systems, because its pixels are the same bit for bit.

**Update (2026-12-25):** the merge of the original's M23 step 8c brought fast
paths for images at whole pixels that have the general path's bytes
(`raster/image_fast.rs`). They replace this port's own two (a copy at 1:1, a
scale within one level), use the threads on all systems, and draw the opaque
frames of videos too. The bands of this section are left for what these paths do
not draw: tiles, an opacity below 1, surfaces above 8192 px.

## Alternatives

- **Metal or wgpu.** Drawing on the GPU would be faster still, but it replaces
  the rasterizer (and its exact tests). It is a project of its own.
- **`rayon`.** A thread pool saves the start of the threads (about 30 µs for
  each). `std::thread::scope` needs no dependency; the frames take 10 ms.
- **The color space of the display for softbuffer's image.** softbuffer has no
  way to set it.

## Consequences

Measured on an Apple silicon Mac:

| Page | Before | After |
|---|---|---|
| YouTube watch page, frames a second | 12 to 15 | 59 |
| MP4 of 720 x 404 CSS px, share of a core | 77 % | 40 % with the surface; 64 % in all threads with bands |

The bands spend more time in total to end each frame sooner.
