# ADR 0068: The raster on threads

- Status: accepted (M25 step 5)
- Date: 2026-12-27
- Extends ADR 0044 (the section 23 there was the first record of this decision; it points
  here) and ADR 0047 section 6 (the fix for a paused video that becomes visible).

## Context

A full-window image or layer at device scale 2 is millions of pixels. The raster drew
them on the thread of the page: a bilinear scale of a video frame, the composite of a
layer under a rounded clip, a copy of an opaque frame. The rows of these draws are
independent. The swb-macos fork (CONTRIBUTORS.md) divided them among threads and had a
switch (`IMAGE_BANDS`) that also drew the general path of a large image in bands, on
macOS only.

## Decision

### 1. Scoped threads by rows

`paint/src/raster/parallel.rs` divides the rows of a draw among scoped threads
(`std::thread::scope`, so no thread outlives the call):

- the work must be 192 Ki pixels or more (`MIN_PIXELS`); a thread costs about 30 us to
  start;
- at most 6 threads (`MAX_THREADS`; `available_parallelism`; more do not help because
  memory is the limit); the calling thread works too;
- the rows go out in bands of 32 as a queue, so a thread that starts late does not hold
  the others; a thread that cannot start leaves its work to the others;
- no `unwrap()` on the lock (`PoisonError::into_inner`).

The users are `composite::blend_over` (the composite of a layer), `composite::copy` (an
opaque video frame that replaces the pixels) and `image_fast::bilinear` (1:1 and scaled
images at whole pixels). The rows are independent, so the bytes are those of one thread.
Tests: `composite::tests::threads_give_the_bytes_of_one_thread`, the differential tests
of `raster/tests/image_fast.rs` (also video frames), and hostile cases
`many-large-layers-on-threads` and `huge-image-pixel-for-pixel`.

### 2. Image bands: off on all systems

`IMAGE_BANDS` draws the general path of a large image in bands. Measured on Linux (M25
step 5): a band samples the image at positions that round differently, so single pixels
differ by one level from one pass. The full page of the bbc fixture changes in 7,123
pixels (1,280 px wide) and 884 (700 px wide), so `just snapshot` differs. Against
Chromium 148 the number of exactly different pixels is 2,517,986 without bands and
2,516,783 with them (the score 0.9987 is the same). The bands are 3.5 to 4.3 times
faster for a full-window bilinear image (9.8 ms to 2.8 ms at scale 1, 39.8 ms to 9.3 ms
at scale 2; `time_of_bands`).

Decision: the constant is `false` on all systems, because bands change pixels and the
snapshots, and the fast paths of section 1 already use the threads with the same bytes.
The code stays. A test-only switch (`parallel::TEST_BANDS`, which also steps the fast
paths aside) runs `a_large_image_in_parts_equals_the_full_raster` with the bands on, so
the integration in `raster.rs` (`in_bands`, the clip of whole pixels, `image_piece`)
cannot rot unseen; `bands_equal_one_fill` tests `fill_in_bands` itself. Open (roadmap
backlog): bands that give the bytes of one pass.

### 3. A paused video that becomes visible

`Pipeline::set_painted` took a frame only if a current frame existed. `newly_painted` now
keeps the wish until a frame is known (ADR 0047 section 6). It is behaviour for all
systems, and it has a test and a hostile case of its own.

## Consequences

- A large layer or image draws faster on a machine with several cores, with the same
  pixels as before. Numbers: `docs/performance.md`.
- The raster is no longer single-threaded. The threads live for one call and share only
  rows of one pixmap; a panic in one propagates to the caller at the end of the scope.
- `IMAGE_BANDS` is code that nothing uses in a release build.
