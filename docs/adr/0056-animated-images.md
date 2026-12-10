# ADR 0056: Animated images

- Status: accepted (M20 step 4b). Applies ADR 0003 (dependency policy), ADR 0044 (the page
  clock and the frame loop) and ADR 0049 (SMIL: the other time-driven image).
- Date: 2026-12-10

## Context

The YouTube watch page (target 14) shows a moving preview when the pointer rests on a related
thumbnail: an animated WebP (`i.ytimg.com/an_webp/.../mqdefault_6s.webp`, 320 x 180, 18 lossy
frames of 125 ms with alpha and blending, loop for ever). Before this step swb decoded the
first frame of an animated GIF, WebP or APNG and showed it for ever. M20 works item 3 asks
that the preview renders as in Chromium, item 4 that a hover shows it moving (the hover is
step 6; this step makes the image move), item 7 that hostile images do not crash or hang swb.

Chromium 148 was measured with the probe tool (`tools/probes/animated-*.json`, 122 cases; the
new query `watch`, which takes screenshots of an element's box one after another, because
`drawImage` and `createImageBitmap` of an image that was not painted give frame 0). The
answers that tests use are in `crates/paint/tests/data/animated-chromium.json`. Method and
files: docs/testing.md, "Animated images (M20 step 4b)".

Specifications: GIF 89a (<https://www.w3.org/Graphics/GIF/spec-gif89a.txt>, graphic control
extension, application extension), the WebP container
(<https://developers.google.com/speed/webp/docs/riff_container>), APNG
(<https://wiki.mozilla.org/APNG_Specification>). The HTML Standard leaves the animation of
images to the user agent
(<https://html.spec.whatwg.org/multipage/images.html#images-processing-model>).

## Decision

### 1. Formats and decoders

Animated GIF, animated WebP and APNG, by one path. No new dependency: the decoders of the
`image` crate 0.25 (`GifDecoder`, `WebPDecoder` over `image-webp`, `PngDecoder::apng`) give
the frames in order through `AnimationDecoder::into_frames`, composited on the canvas (GIF
disposal, WebP dispose and blend, APNG dispose and blend). `crates/paint/src/image_animation.rs`
scans the container of a file for the delay of each frame, the canvas size and the loop count
without decoding any pixels (the blocks of a GIF, the `ANMF` chunks of a WebP, the `fcTL`
chunks of an APNG; every length is checked against the data) and returns an `Animation` if
the file has two frames or more. Animated AVIF stays in the backlog.

An image that animates has a canvas of at most 4 Mi pixels (2048 x 2048), at most 65,536
frames (the frames after them are not played) and one play of at most 1 Gi units of work
(section 5). A larger canvas, or a longer play, shows its first frame only, as before.

### 2. The frame model and its memory

An `Animation` holds the file (shared, as it came), the delays (a `Vec<u64>` of the ends of
the frames: 8 bytes per frame, at most 512 KB), the decoder (`image::Frames`, which holds the
state of the format) and the frame that it decoded last. The decoded frames before it are not
kept. So the memory of an animation is its file, the delays and four buffers of its canvas
(`Animation::memory`), and does not grow with the frame count. The four were counted in the
decoders of the `image` crate 0.25.10, the canvas-size buffers that live at the peak of one
frame, plus the pixmap of the frame that swb keeps (it lives until the next frame replaces
it): GIF: the canvas that is not disposed, the buffer of the frame and the composite buffer
(the two exist while a frame that does not cover the canvas decodes), and the pixmap; WebP: the
canvas, the decoded frame (RGBA, or RGB and its conversion), the output buffer, and the pixmap;
APNG: `current`, `previous`, the output copy of `current`, and the pixmap. The buffers of the
`gif` and `png` crates (the LZW tables, a row) are not canvas-size and are not counted. A frame behind the
decoder (the loop wrapped, or the image was out of view for a play) makes a new decoder and
decodes again from the start; a frame ahead decodes the frames in between (they are needed
for the composition). Chromium keeps a cache of decoded frames; swb decodes again, which
costs CPU only when the image is large (section 5).

The memory of the animations of a document is limited to 256 MiB (`MAX_ANIMATION_BYTES`,
counted as four canvases per animation); an animation that does not fit shows its first
frame. The images of frame documents are charged to the page-wide budget of their frame
documents (`MAX_IMAGE_BYTES`) with the same number (`Images::admit`): an animated image costs
`Animation::memory`, not one canvas; an image that does not fit fails and its animation stops. One URL has one animation: all `<img>` elements, CSS backgrounds and other users of
one URL share it (section 3), so 20,000 images of one file cost one animation.

The image that the page uses (`Images::by_url`) is a `DecodedImage` of the current frame. A
new frame makes a new `DecodedImage` (a new id) of the shared pixmap; every place that reads
the image (layout, paint, `drawImage`, masks) sees the current frame without a change. The
natural size does not change between frames (the canvas is fixed).

### 3. The timeline

Measured in Chromium 148 (a window of 4 x 2 px of colored frames, `watch` screenshots, 20 to
40 ms resolution):

- **Delays.** A frame of 10 ms or less lasts 100 ms: GIF delays 0 and 1 (the field is in
  hundredths of a second), a missing graphic control extension, WebP durations 0 to 10 ms,
  APNG delays up to 10 ms (also a denominator of 0, which the specification makes 100).
  Delays of 11 ms or more are used as they are (110 ms measured; 50 and 60 ms; shorter ones
  cannot be told from the 33 ms of the screenshot loop: 20 and 30 ms are not raised).
- **Loops.** GIF without the NETSCAPE2.0 extension: one play. With a count `n` > 0: `n + 1`
  plays. Count 0: for ever. APNG `num_plays` and WebP loop count: that number of plays, 0 for
  ever. After the last play the last frame stays. Chromium's 65,535 plays cannot be told from
  for ever in a measurement (a play lasts at least 200 ms: 13,000 s); swb takes the count as
  given: it is finite, the animation ends after that many plays.
- **Start.** The animation starts when the image is first painted (an image that was
  `display: none`, or below the fold, shows frame 0 when it first shows). It then runs in
  real time, whether the image is painted or not: an image that is removed, hidden
  (`display: none`, `visibility: hidden`, `opacity: 0`) or scrolled out of view shows the
  frame of the elapsed time when it shows again.
- **Sharing.** All users of one image resource run in step: a second `<img>` of the same URL
  that is inserted later (also one that `new Image()` loaded before), a clone, a CSS
  `background-image` of the same URL show the frame that the first shows. Setting `src` to the
  same URL restarts the animation (for all users); removing and inserting an element does not.
- `drawImage` of an animated `<img>` draws its current frame once the image was painted.

swb: the timeline of an animation starts at the page time when the image was decoded (a
departure from "first paint" that is invisible for an image on screen when it loads, which is
the usual case; it keeps the first frame at the load, and the start deterministic). The time is
the page time of the document timeline (ADR 0044 section 2, as SMIL in ADR 0049): the frame
time at a rendering update and the frame grid time at or before now for a paint, so in
virtual time (headless runs, tests) an image shows one defined frame at a given time. The
frame at the elapsed time `t` of an animation with the ends `e` and `p` plays: `t mod
(sum of the delays)` while plays are left, else the last frame; a time far ahead costs one
remainder and a binary search. Setting `src` again does not restart (backlog).

### 4. Scheduling and damage

An animation advances only while the display list of the document draws its image in view or
within one viewport size of it (`swb_paint::images_near`: the rectangle and the clip of an
`Image` item against the viewport widened by its own size on each side; an item in a
transform group counts always; masks and nested scroll containers are not looked at, they may
only draw too much). The set of URLs in view comes from the last display list, and is kept for
the serial of the list, the scroll offset, the viewport and the number of animations
(`ImageAnimations::in_view`): the scan of a long list is not made at each frame decision.

- **GUI** (painted frames): `Page::frame_time()` includes the time of the next change of a frame
  of an animation in view (`DocumentState::image_animation_time`); it goes through the frame
  grid like the other animation times (`animation_time`, ADR 0044 section 8). At the rendering
  update `Images::advance_animations` brings the animations to the frame time; a new frame
  raises `media_generation`, which the paint stamp holds, so `frame_outdated()` asks for a
  frame. The display list and the layout stay; the damage is the item's bounds, since the
  media key of an `Image` item holds the id of the decoded image (ADR 0044 section 9). A page
  with an animated image and nothing else wakes at each frame change (8 times per second for
  the YouTube preview), not 60 times, and a finished animation or one out of view wakes the
  page no more.
- **Headless** (no painted frames): nothing wakes the page. A style flush for a paint or a
  screenshot (`update_style`) advances the animations to the current time first.
- The frame documents of a page have their own `Images`, so their animations run in their own
  documents (`animated_documents`).

### 5. The time of a decode

A frame decodes on the page's thread, as every image (ADR 0055 section 4). The unit of work is
the decode of one frame: it costs `max(canvas pixels, 4096)` (every frame of the three formats
composites on a canvas pass; the minimum counts the fixed cost of a frame of a tiny canvas).
Bounds:

- **One play.** An animation whose one play costs more than `MAX_PLAY_WORK` = 1 Gi units (the
  frames times the cost of a frame) does not animate: `Animation::probe` refuses it with a
  `warn!`, and the image shows its first frame, as an animation over the memory limit does. So
  any frame of an animation is at most one play of work away from the start (a frame ahead of
  the decoder decodes the frames in between; a frame behind makes a new decoder, which decodes
  from the first). The most that fits: 256 frames of 2048 x 2048 px, or 65,536 frames of 128 x
  32 px or smaller. Measured (release, 2048 x 2048 flat GIF frames, 4 Mi units each, 2.3 s
  per Gi): one play at the bound takes 2.4 s. Chromium plays such files (it keeps decoded
  frames); this is a departure (section 6).
- **One flush without painted frames** (headless, screenshots, virtual time; no later frame
  comes): the style flush for a paint (and the rendering update of such a run) brings every
  animation in view to the exact frame of the page time, so a screenshot shows one defined
  frame at a given time whatever the catch-up. All animations together use at most
  `MAX_FLUSH_WORK` = 2 Gi units (4.7 s measured); the animations that are left show the frame
  that they reached, with a `warn!`. The order is fixed (the earliest due time first, then
  the URL), so the same page at the same virtual time shows the same frames.
- **One rendering update of the GUI** decodes at most `ADVANCE_WORK` = 4 Mi units (one pass
  of a 2048 x 2048 canvas, 12 to 22 ms), and at least one frame of the first animation that is
  due; the others wait for the next update, which the scheduler runs at once (an image that is
  behind shows the frame it reached; frames are never queued: ADR 0044 section 8). With the
  bound of one play, a catch-up is at most 1 Gi units: 256 updates of 4 Mi, at the frame rate
  of 60 Hz 4.3 s with about 12 to 22 ms of each 16.7 ms frame in decode (the page thread is
  busy most of that time; it handles input between the steps, as between any two rendering
  updates). A catch-up of this size comes when an animation of 4 Mpx comes into view late (or
  after a wrap), which is rare; the usual image (under 1 Mpx) costs a few steps. The style
  flush of a GUI paint decodes nothing: the rendering update did.
- a canvas of at most 4 Mi pixels (a flat GIF frame of 2048 x 2048 decodes in 13 ms, a noisy
  one of 512 x 512 in 1.4 ms, which is about 22 ms for 4 Mi pixels; section 8);
- the decoders run with `Limits` (`max_alloc` of eight canvases, the canvas as the largest
  dimension);
- the frame count is bounded by the scan (65,536); the file by the network limits;
- a panic of a decoder on damaged data (`catch_unwind` around each frame, as for AV1 in ADR 0055)
  ends the animation at its last frame.

A virtual-time catch-up is bounded in the same way: a time that is far ahead costs at most one
play of decoding (the remainder) and the flush bound, and a loop of 100,000 frames of 1 x 1 px
costs the units of the frames (4,096 each), not the frames: tests below. A frame that fails to
decode (a damaged or cut file) stops the animation at the last frame that decoded; the image
stays visible.

### 6. Where swb follows Chromium and where not

Measured cases that swb equals (`crates/paint/tests/animated.rs`, 236 frames of 94 files at the
middle of each frame that lasts 200 ms or more; the YouTube preview within 1 level): GIF
disposal methods 0, 1, 2, 3, 5, 6 and 7 (0, 1 and 5 to 7 keep, 2 clears to transparent, 3
restores), the first frame with disposal, transparency (kept pixels, cleared, restored), local
color tables, an interlaced frame, frames that cover part of the canvas and leave the rest
transparent (the background color index is ignored), a transparent index that no pixel
uses; APNG dispose and blend (source and over), a default image that is not part of the
animation; WebP dispose and blend, a frame that is partial, a background color that is ignored,
lossy frames with alpha; the loop counts; the delays that last 100 ms or more.

Departures (listed as `DEPARTURES` in the test; every one is an edge of the decoders of the
`image` crate, which swb does not replace):

- GIF disposal method 4 restores the previous canvas in Chromium (5 to 7 keep); the decoder
  keeps (`gif-disposal-4`).
- A GIF frame that reaches beyond the logical screen: Chromium clips it (and widens the image
  to a first frame that reaches beyond: `gif-outside-first`: 6 x 2 for a screen of 4 x 2); the
  decoder returns an error for such a frame, so the animation stops at the last frame
  before it (`gif-outside-partly`, `gif-larger-later`, `gif-larger-frame`). A screen of 0 x 0
  takes the size of the frame in Chromium; swb shows a transparent image of 1 x 1.
- APNG `dispose_op` previous after a frame that disposed to the background: the decoder of
  the `image` crate restores the canvas from before that disposal (`apng-dispose-2`).
- A GIF frame that is cut short: Chromium shows the rows that decoded
  (`gif-truncated-inside-3`: the first rows of blue, the rest transparent, in the loop); swb
  plays only the complete frames. A cut file with one frame is a still image of the rows that
  decode, as before. An animated WebP that is cut (`webp-truncated-1`, `-2`) is a transparent
  image of the canvas size in Chromium; swb shows it as a broken image (as before).
- A WebP without the animation flag in `VP8X` but with `ANMF` chunks is a broken image in both.
- WebP blending (libwebp's formula, in `image-webp`) turns an opaque 255 that is blended over a
  transparent canvas into 254: one level, no visible change.
- The animation starts at the decode, not at the first paint (section 3). Setting `src` again
  does not restart.
- An animation whose play is over 1 Gi units of work (for example 300 frames of 2048 x 2048 px,
  or 3,000 frames of 1 x 1 px on that canvas) shows its first frame only; Chromium plays it
  (section 5). Such files are not found on web pages.
- An image with `opacity: 0` counts as in view, so it wakes the page at each frame change
  (Chromium keeps the time of hidden images too and draws nothing); the cost is the wake-up
  and one decode per frame.
- SVG `<image href=gif>` inside an inline SVG: Chromium's answer is not known (the probe case
  `svg-image` showed nothing: the load did not finish in the case); swb shows the first frame as
  before.

### 7. Not done

- Animated AVIF (backlog), animated images in SVG images (`usvg` decodes the first frame),
  animated ICO or BMP (none exist).
- A cache of decoded frames (swb decodes again after a wrap; for the images of web pages,
  mostly under 1 Mpx, this costs less than 1 % of a core). A decode off the page's thread for
  all formats stays in the backlog of ADR 0055.
- `prefers-reduced-motion` and the animation policy of Chromium (`image-animation` is not
  supported; ADR 0044 section 10 for `--animations off`: it does not stop image animations;
  they are not CSS animations).
- The restart of an animation by `img.src = same` and the start at the first paint.

### 8. Measurements (release build, 2026-12-10)

- The YouTube preview (320 x 180, 18 frames, 101 KB): the 25 sampled points of each frame are
  within 1 level of Chromium's; a frame decodes in 1.4 ms (`time_the_frames`, an ignored test of
  `crates/paint/tests/animated.rs`); an animation holds 0.9 MB of buffers (four canvases) and
  the 101 KB file; the GUI process (Xvfb :77) uses 1.2 % of a core while it plays (8 frame
  changes per second), 74 MiB resident against 70 MiB for a static page.
- Frame decode times: 2048 x 2048 flat GIF frames 12.7 ms each (50 MB of buffers), 512 x 512
  frames of random pixels 1.4 ms each.
- One GIF of 128 x 128 with 10 random frames: 0.4 % of a core, 20 of them 4.4 % (200
  frame changes per second, each a damage raster of 128 x 128); 78 MiB resident against 70.
- `compare --js youtube-watch` and `compare youtube-watch`: unchanged (geometry 0.2241 and
  pixels 0.9182 with JavaScript; geometry 1.0000 and pixels 0.9951 without). `just snapshot`
  before and after the step is byte-identical (408 files). The YouTube preview is the only
  animated image in the fixtures, and it is requested on hover, so the first views of the
  JavaScript fixtures do not change either.
- Hostile cases `animated-*` (15; `tools/swbtools/hostile_cases/animated.py`, release,
  2026-12-10): all within 5.1 s and 265 MiB. `animated-gif-largest-frames` (200 frames of 2048 x
  2048, the last frame of the third play: 199 frames in one flush) 2.0 s, 152 MiB;
  `animated-flush-over-the-bound` (three GIFs of 256 frames of 2048 x 2048, 3 Gi units: 2 Gi
  are decoded) 5.1 s, 265 MiB; `animated-play-over-the-bound` (300 frames of 2048 x 2048: the
  first frame) 0.05 s; the page with 20,000 images and backgrounds of one GIF 0.3 s, 238 MiB;
  the others 0.05 s.

## Consequences

- The related-video previews of the YouTube page, GIFs and APNGs move in the GUI; screenshots
  and snapshots in virtual time show the frame of the time.
- The animated images of a page cost one decoder state each and wake the page at each frame
  change while they are in view. An image that is out of view costs nothing until it shows.
- The images of the first view do not change, so the JavaScript-off snapshots stay equal.
- The edges of the `image` crate's decoders (section 6) are known departures. A decoder of
  swb's own for GIF would remove most of them (about 400 lines); the decision is for a later
  step if a page needs it.
