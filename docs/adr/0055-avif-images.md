# ADR 0055: AVIF images

- Status: accepted (M20 step 4a). Applies ADR 0003 (dependency policy). Amended by
  ADR 0188 (2026-12-29): a page in a window decodes its images on other threads.
- Date: 2026-12-10

## Context

YouTube's watch page (target 14) shows 40 related videos. Their
thumbnails are AVIF files behind `.jpg` URLs (`i.ytimg.com/vi/ID/hqdefault.jpg`):
the server sends `image/avif` whatever the `Accept` header says (M20 step
1a, measured with swb's header, which did not name AVIF). swb had no AVIF
decoder, so the list had no thumbnails. M20 works item 3 asks for the
thumbnails to render as in Chromium, and item 7 for truncated, huge and
malformed AVIF files to end cleanly.

A still AVIF image is two things: a HEIF container (ISO base media file
format boxes, ISO/IEC 14496-12 and 23008-12, with the constraints of
<https://aomediacodec.github.io/av1-avif/>) and an AV1 intra frame
(<https://aomediacodec.github.io/av1-spec/>). The AV1 decoder is the large
part: the specification has about 600 pages and a decoder is 30,000 to
50,000 lines.

## Decision

### 1. The AV1 decoder: `re_rav1d`

swb depends on the crate `re_rav1d` 0.1.3 (BSD-2-Clause), a Rust port of
the dav1d AV1 decoder (BSD-2-Clause, VideoLAN) that the Rerun project
publishes with a safe Rust API (`re_rav1d::dav1d`: `Settings`, `Decoder`,
`Picture`; the API is derived from the MIT-licensed `dav1d-rs`). The
features are `bitdepth_8` and `bitdepth_16` (8, 10 and 12 bits); the
default feature `asm` is off (on for macOS since ADR 0207). It is a
dependency of `swb-paint`, and of `swb-media` for AV1 video (ADR 0207).

The options that the research (2026-12-10) found:

| Option | License | Pure Rust | Result |
|--------|---------|-----------|--------|
| `re_rav1d` 0.1.3, the Rust port of dav1d with a safe API | BSD-2-Clause, MIT (the API part) | yes | **chosen** |
| `rav1d` 1.1.0 (the upstream port) | BSD-2-Clause | yes | its public API is `unsafe extern "C"` functions: swb would need its own `unsafe` wrapper (`unsafe` is forbidden in swb) |
| `rav1d-safe`, `zenavif` | AGPL-3.0-only or a commercial license | yes | excluded (ADR 0003) |
| `gamut-av1`, `gamut-avif` | MIT or Apache-2.0 | yes | `gamut-av1` is "the header and tile-framing layer so far": no decoder |
| `dav1d` crate + libdav1d (VideoLAN) | MIT (crate), BSD-2-Clause (library) | no (C) | a C library and a build with `meson` and `nasm` in the default build: needs the owner's decision (ADR 0047 section 2); not needed |
| libaom, `libheif` | BSD-2-Clause, LGPL-3.0 | no (C) | the same, and libheif is LGPL |
| an AV1 decoder written for swb | | yes | 30,000 lines or more; no reason when a permissive Rust one exists |

The containers: `avif-parse` and `mp4parse` are MPL-2.0 (excluded by
ADR 0003); `avif-decode` depends on `avif-parse`; `gamut-isobmff` (MIT or
Apache-2.0) is a young crate. swb writes its own parser (section 2): the
boxes that a still image needs are about 600 lines.

No option needed the owner's decision: the dependency is permissive, pure
Rust, in the scope of ADR 0003 (image decoding), and needs no C compiler
or build tool (`nasm` only for the optional `asm` feature).

What the dependency costs:

- **Unsafe code.** `re_rav1d` is c2rust output that was rewritten: 563
  lines with `unsafe` in 49,500 lines. The safe API wraps the C-like
  functions of the port. swb's code has no `unsafe`.
- **Aborts.** The port checks the arguments of its API functions with a
  macro. With debug assertions (the dev and test builds) a failed check
  aborts the process (not the thread); in a release build it returns an
  error. Empty data to `send_data` is the only check that swb's calls
  could fail, and swb checks the data first (section 5). The bitstream parsing returns errors, and a
  Rust panic (an `unreachable!` after damaged data was seen once in 120,000
  mutated files) unwinds and is caught (section 5).
- **Speed.** Without `asm` the port runs its Rust fallbacks (section 8:
  3 ms for a thumbnail).
- **Maintenance.** `re_rav1d` follows `rav1d`, which follows dav1d. The
  crate is an alternative of a Rerun product; if it stops, `rav1d` with a
  safe wrapper of swb's own (an ADR for the `unsafe`) is the way out.

### 2. The container

`crates/paint/src/avif/container.rs` reads `ftyp` and `meta`
(`pitm`, `iinf`, `iloc`, `iref`, `iprp` with `ipco` and `ipma`, `idat`)
and ignores every other box. It reads a fixed set of levels (top level,
`meta`, `iprp`, `ipco`) and never recurses, so nesting costs nothing. Box
sizes (32 bit, 64 bit, "to the end"), the counts of items, extents,
properties and references, and every offset are checked against the data
before they are used; a count that the box cannot hold is refused before
anything is allocated. At most 65,536 items and 65,536 extents.

Detection is by content: an `ftyp` box whose major or compatible brands
include `avif` or `avis`. The `Content-Type` and the URL do not matter.

Supported: the primary item (`pitm`) of type `av01` or `grid`; the item
data from the file (`iloc` construction method 0, several extents) or from
`idat` (method 1); the properties `ispe`, `av1C`, `colr` (type `nclx`),
`irot`, `imir`, `auxC`; an auxiliary alpha image (an item that refers to
the primary item with `auxl` and has an `auxC` of the alpha URN), with the
`prem` reference (premultiplied color); a `grid` of up to 1,024 tiles
(`dimg` references), the tiles `av01` items of one size, which cover the
output size, with the primary and the alpha image as grids too. An image
sequence (`avis` with a `meta` box and a primary item) shows the primary
item. Not supported: image sequences without a primary item (they need
the `moov` tracks), `iovl` overlays, `iloc` construction method 2, ICC
profiles, primaries and transfer functions other than sRGB (the picture is
taken as sRGB), `grid` in `grid`, depth maps, animation. The AV1
configuration OBUs of `av1C` go in front of the item data.

### 3. Color

`crates/paint/src/avif/yuv.rs` converts the picture to 8-bit RGB: the
matrix is the `matrix_coefficients` of `colr` or else of the AV1 sequence
header (identity, BT.709, FCC, BT.601, YCgCo, BT.2020; "unspecified" is
BT.601), the range is the one of `colr` or else of the sequence header
(section 6), the bit depth is
8, 10 or 12, the layouts are 4:2:0, 4:2:2, 4:4:4 and monochrome. Film grain
is applied by the decoder. Premultiplication follows: a straight alpha is
multiplied into the color; with `prem` the color stays and is limited to
the alpha.

### 4. Limits

The size of an image is `ispe` (after `irot`). It is checked against the
limits of the other formats (16,384 px per side) before the decoder
starts, with a lower pixel cap, 16 Mi pixels (4096 x 4096), because the
decode runs on the page's thread and its time grows with the detail of the
image (section 8: up to 3.7 s at the cap; a cap of 64 Mi pixels would allow
tens of seconds). The cap applies to `ispe`, the output size of a grid, the
size of the tiles and, through `frame_size_limit`, to the AV1 frame
(`raster_size` reads only the container). The decoder gets
`frame_size_limit` = the pixels of `ispe`, so a frame that is larger than
the container says is refused before it is allocated (`ispe` of 1 x 1 around
a large AV1 frame). A frame that differs from `ispe` is an error. A budget
of one cap for the color image and one for the alpha image counts the
pixels of the tiles of a grid. The geometry of a grid is checked before any
tile decodes: the tiles have one size, cover the output, and none starts
outside it (the tile is never decoded). Backlog: when the decode runs off
the page's thread for all formats, raise the cap to `MAX_PIXELS`.
The decoder runs with one thread and a frame delay of 1: the decode is on
the page's thread, as for the other formats.

### 5. Robustness

The AV1 decode runs inside `catch_unwind`: a panic in the Rust side of the
port's interface is an error. (Corrected with ADR 0207 section 5: the decode
itself is behind functions with the interface of C, which a panic does not
cross; one there would end the process. None of the damaged files below
caused one.) The data is checked before it goes to the port: not empty, and
its OBUs are scanned (`avif/obu.rs`, AV1 specification section 5.3). An
item with more than one frame (`OBU_FRAME_HEADER` or `OBU_FRAME`), with a
tile list OBU, or with OBUs that do not parse (a bad `leb128`, a size past
the end of the data) is refused. The decoder decodes every frame of its
data until one is shown, and `frame_size_limit` counts one frame: an item
with many hidden frames would cost many decodes. The AVIF specification
(section 2.1, "AV1 Image Item") does not require one frame (an item is the
content of a sync sample with one sequence header), so the check is a
departure (section 6); layered images with more than one frame per item
are refused with it.
Tests: every prefix of three files, 120,000 single-byte mutations (a
one-off run: `SWB_AVIF_DAMAGE`), 300 per file in the test suite, and the
hostile cases `avif-*` (`tools/swbtools/hostile_cases/avif.py`).

### 6. Where swb follows Chromium and not the specification

Measured with the probe tool (`tools/probes/avif-images.json`, 47 files;
`avif-selection.json`), Chromium 148. The unit tests have each rule.

- The blue channel of a limited-range YCbCr picture has at most the gain
  2.0 (BT.709 and BT.2020 would need 2.11 and 2.14): pure blue is
  (0, 0, 243) and (0, 0, 239) in Chromium. Full range is exact.
- Chroma is upsampled bilinear (centered between the luma samples) at 8
  and 10 bits and in 4:2:2; 4:2:0 at 12 bits repeats the samples. The last
  column of an odd width uses its chroma sample alone.
- `imir`: axis 0 reverses the rows, axis 1 the columns. The rotation is
  applied before the mirror, whatever the order of the properties.
- The clean aperture `clap` is ignored (the specification crops).
- `prem`: the color channels are limited to the alpha.
- Limits: an image of more than 16 Mi pixels is an error in swb (Chromium
  decodes more), and an AV1 item with more than one frame is an error (the
  time bound; section 5).
- A file whose `colr` (nclx) disagrees with the AV1 sequence header uses the
  range and the matrix of `colr` (probe cases `variant-colr-*`; the alpha
  image uses its own sequence header). The identity matrix with a 4:2:0
  picture gives a transparent image in Chromium (an error in swb: same
  display, but the natural size differs).
- A grid with a tile that starts outside the output is a transparent image
  of the output size in Chromium (`variant-grid-tile-outside`); an error
  in swb.
- A file without `pitm` is an error. A grid of tiles smaller than 64 px
  does not decode in Chromium (a transparent image): swb decodes it. A
  `grid` whose tiles do not cover the output, or an `ispe` that is not the
  AV1 frame size, is an image of the declared size in Chromium (transparent,
  or cropped, or scaled); swb gives an error. An `avis` file without a
  primary item is an error in both; with one, Chromium plays the sequence
  and swb shows the item.
- `Accept` of image requests: `image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8`.
- `image/avif` is a supported type for `<source type>` and `image-set()
  type()`: Chromium selects AVIF there.

### 7. Not done

- AVIF in SVG images (`<image href=x.avif>` inside an SVG image: usvg
  does not know it), animated AVIF, ICC profiles and HDR transfer
  functions.
- A decode off the page's thread (`docs/performance.md`, "BBC with
  hydration": all image decodes are on that thread), and `asm` on x86-64 (it
  needs `nasm`; the owner can decide on it if the speed needs it; on for macOS
  on Apple silicon since ADR 0207).
- The `type()` of `image-set()` does not skip candidates of unsupported
  types (the style parser ignores it; Chromium skips them; the probe case
  `image-set-type-unsupported-first` shows it). `type('image/avif')`
  works because the first candidate is taken.

### 8. Measurements (release build, 2026-12-10)

- All 40 AVIF thumbnails of the fixture `youtube-watch` decode (336 x 188,
  8-bit 4:2:0, full range, BT.601) and every pixel is within 1 level of
  255 of Chromium's canvas. The replay of the page requests 7 of them (the
  others come after a scroll); each decodes in 2.6 to 3.5 ms, 21 ms in
  all. The pixels score of `compare --js youtube-watch` goes from 0.8433 to
  0.9182; its geometry stays at 0.2241 (other causes: backlog of M20). The
  page without JavaScript keeps geometry 1.0000 and pixels 0.9951.
- Worst cases under the cap (a 4096 x 4096 image, libaom, release build,
  decode time in `swb --headless`): a flat image 0.28 s; a Mandelbrot
  image (391 KB) 1.2 s; noise over a gradient with `-crf 20` (8.5 MB) 1.3 s,
  with `-crf 4` and noise in all planes (20 MB) 2.8 s, lossless (30 MB)
  3.7 s. The review measured 24.7 s for an 8192 x 8192 image of noise over a
  gradient (50 MB; 0.37 s per megapixel), which the cap now refuses from the
  container (0.05 s). The time grows with the detail of the content, and
  not with the pixels only.
- The binary grows by 5.5 MB (229.3 to 234.8 MB, with line tables). The
  decoder and its 19 crates compile in 7 s (29 s of CPU) in a release
  build; the clean release build of `swb` takes 2 min 23 s (14 min 47 s of
  CPU).
- The other targets are unchanged: the JavaScript-off snapshot of all
  fixtures and layout tests is byte-identical, and `compare --js` of 15
  fixtures equals the scores before (the random cases of `ars-technica`
  and `senko-rts` vary as before).

## Consequences

- The thumbnails of the YouTube related list render as in Chromium.
- The default build has 20 more crates (`re_rav1d`, `av-data`, `atomig`,
  `raw-cpuid`, `strum` 0.26, `zerocopy` 0.7 next to 0.8 and others) and
  swb's binary is larger by the decoder.
- `cargo deny check licenses bans sources` (what `just check` runs)
  passes: the licenses of the tree are BSD-2-Clause, MIT, Apache-2.0 and
  Unlicense. One more version of `zerocopy` is a warning. `cargo deny
  check advisories` is not part of `just check`; it reports `paste`
  (a procedural macro of the decoder, unmaintained: RUSTSEC-2024-0436; no
  code of it runs in swb, and no bug is known) next to older findings of
  the base (`rustix`, `serde_json`, `url`, `ttf-parser`, ...).
- The decoder is on the page's thread. A thumbnail of 0.06 Mpx takes
  3 ms, a smooth image of 16 Mpx about 0.3 to 1.2 s and the worst content
  under the cap 3.7 s (section 8), which is why AVIF has a cap of 16 Mi
  pixels; a decode in a worker thread is a step for all image formats
  together (backlog), and the `asm` feature (needs `nasm`) is the other
  way to speed it up.
