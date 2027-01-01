# ADR 0006: Text stack and font matching

- Status: accepted
- Date: 2026-10-02
- Updated: 2026-10-02 (M1 maintenance): the generic-family and
  character-fallback steps now describe the implementation in full. The
  decision did not change.
- Updated: 2026-10-04 (M2 maintenance): see "Update (2026-10-04)" at the
  end. The decision did not change.
- Updated: 2026-10-07 (M3, Wikipedia): see "Update (2026-10-07)" at the
  end: line break rules, glyph advances, small capitals and
  right-to-left shaping as in Chromium. The libraries did not change.
- Updated: 2026-10-08 (M4): web fonts (`@font-face`) are in
  [ADR 0022](0022-web-fonts.md); a font's identity now includes all its
  variation axis values (`wght`, `wdth`, `slnt`, `ital`). System fonts
  still get only `wght`.
- Updated: 2026-12-22 (macOS port): system fonts through Core Text on
  macOS, see "Update (2026-12-22)" at the end. Nothing changes on other
  systems.

## Context

The `text` crate selects fonts, splits text into runs by font, shapes runs,
gives font metrics and rasterizes glyphs. [ADR 0004](0004-engine-structure.md)
chose harfrust, skrifa, fontconfig and unicode-linebreak, but left the
fontconfig binding open.

Reference comparisons run Chromium on Linux. Layout geometry matches only if
both browsers pick the same font files and get the same metrics and
advances. So the text crate copies Chromium's rules where they are known,
not only the CSS specification.

Sources read for the rules: Blink
`font_cache_skia.cc`, `font_cache_linux.cc`, `alternate_font_family.h`,
`font_platform_data.cc`; Chromium `ui/gfx/font_fallback_linux.cc`,
`ui/gfx/linux/fontconfig_util.cc`; Skia `SkFontConfigInterface_direct.cpp`,
`SkFontHost_FreeType.cpp`, `SkScalerContext.cpp`, `SkTextFormatParams.h`.
Two pieces of data are derived from Skia (BSD-3-Clause; see
`THIRD_PARTY_NOTICES.md`): the metric-compatible family classes
(`GetFontEquivClass`) and the synthetic bold stroke widths
(`SkTextFormatParams.h`). No other code was copied. (Corrected
2026-10-07; this sentence said "no code copied".)

## Decision

### Libraries

| Crate                  | Version | License            | Use                                  |
|------------------------|---------|--------------------|--------------------------------------|
| `harfrust`             | 0.13    | MIT                | shaping                              |
| `skrifa`               | 0.46    | MIT OR Apache-2.0  | font tables, metrics, outlines       |
| `fontconfig`           | 0.11    | MIT                | system fonts (Unix except macOS)     |
| `core-text`, `core-foundation` | 20.1, 0.9 | MIT OR Apache-2.0 | system fonts (macOS)       |
| `unicode-linebreak`    | 0.1     | Apache-2.0         | Line_Break property (Unicode 15.0)   |
| `unicode-segmentation` | 1       | MIT OR Apache-2.0  | grapheme clusters for itemization    |
| `unicode-normalization` | 0.1    | MIT OR Apache-2.0  | NFC/NFD forms for coverage checks    |
| `tiny-skia`            | 0.12    | BSD-3-Clause       | glyph masks (already used by paint)  |

harfrust 0.13 and skrifa 0.46 both depend on `read-fonts` 0.43, so the
build has one copy of the font parser. When you upgrade one of them, pick
versions of both that use the same `read-fonts` minor version.

### fontconfig binding

Options:

1. The `fontconfig` crate (YesLogic, MIT): a safe wrapper over
   libfontconfig. It exposes pattern creation, `FcConfigSubstitute`,
   `FcDefaultSubstitute`, `FcFontMatch`, `FcFontSort` and `FcFontList`.
2. `fontdb` (MIT) with `fontconfig-parser`: pure Rust. It reads the font
   directories from the configuration files, but it does not implement
   fontconfig's rule engine (aliases, `<match>` rules, bindings, language
   preferences) or its match scoring. We would have to write that, and it
   would still differ from the real library in edge cases.

We use the `fontconfig` crate with its `dlopen` feature. Chromium calls
libfontconfig; calling the same library with the same patterns gives the
same answers, including the distribution's and the user's configuration.
With `dlopen`, the library is loaded at run time: the build needs no
`-dev` package, and without libfontconfig the browser still runs (without
system fonts). The crate needs no `unsafe` code in swb.

The crate has gaps. We work around them:

- It reads only the first value of a property. Skia accepts a match if any
  of its family names fits. We check the other names by listing the
  requested family and looking for the matched file.
- It cannot add boolean values, so the pattern cannot ask for
  `FC_SCALABLE`. We reject matches whose format is not TrueType or CFF
  instead, as Chromium's validity check does.
- It cannot read character sets. Fallback reads the `cmap` table of each
  candidate font file (only that table, not the whole file).

### Font selection in system mode

- Named family (Skia `SkFontConfigInterfaceDirect::matchFamilyName`):
  fontconfig matches a pattern with the family and regular style. The
  match is accepted if its family is the requested name, the first family
  of the pattern after configuration substitution (a strong alias), or a
  metric-compatible replacement from Skia's fixed table (Arial, Arimo and
  Liberation Sans; Times New Roman, Tinos and Liberation Serif; and so on).
  Otherwise the family does not exist and the next CSS family is tried.
  Before that, Blink's alternate names are tried: Arial and Helvetica,
  Times and Times New Roman, Courier and Courier New.
- Generic family: first the family of Chrome's default font settings on
  Linux (serif: Times New Roman, sans-serif: Arial, cursive: Comic Sans
  MS, fantasy: Impact), resolved with the named-family rules above. If it
  does not exist, fontconfig's match for the CSS keyword, which is always
  accepted. When no family of the list exists, Blink uses its standard
  font, which is serif; fontconfig's `sans` is the last resort. (Measured
  with Chromium: a list of only missing families renders in serif.)
- Within the family: the CSS font matching algorithm (font-stretch, then
  font-style, then font-weight) over the faces that fontconfig lists for
  the family. Chromium instead lets fontconfig score weight, slant and
  width. Both give the same face for normal font families.
- Synthetic bold (Blink `CreateFontPlatformData`): if the requested weight
  is more than 200 above the face weight. So `bold` (700) on a regular face
  is synthesized, `600` is not.
- Synthetic oblique: if italic or oblique is requested and the face is
  upright. (Blink synthesizes only for `italic`; we also do it for
  `oblique`, as the CSS specification says.)
- Variable fonts with a `wght` axis get the requested weight, clamped to
  the axis range, for shaping, metrics and outlines.

### Character fallback

Itemization works on extended grapheme clusters, so marks and variation
selectors stay with their base. For each cluster: the fonts of the
requested families, then system fallback, then the requested families
and the fallback font that have the base character, then the first font
(`.notdef`).
A font covers a cluster if it has glyphs for the cluster as written, or
for its NFC or NFD form, because HarfBuzz composes and decomposes during
shaping (so `e` + U+0301 stays in a font that has `é`).

System fallback follows Chromium's `gfx::GetFallbackFontForChar`:
`FcFontSort` with the content language (default `en-us`), without a
family, then the first usable face whose `cmap` has the character. The
sorted list is computed once per language. Results are cached per
(character, language). As in Blink `PlatformFallbackFontForCharacter`, the
fallback face is used as found (normally the regular face) and gets
synthetic bold if the requested weight is at least 600 and the face is not
bold, and synthetic oblique if the request is slanted and the face is not.

### Directory mode

`FontContext::from_directory` reads the fonts of one directory and uses an
explicit `GenericFamilyMap`: the family for each generic family, a default
family, aliases for missing named families, and a fallback order. It never
calls fontconfig, so tests give the same results on every machine. Fallback
tries the regular face of each fallback family, then every face in order of
file path.

The bundled fonts in `fixtures/fonts` have a matching `fonts.conf`, so that
Chromium can run with exactly the same fonts and rules. A test checks that
system mode with that file agrees with directory mode.

### Metrics

Font metrics follow Skia's FreeType port: the OS/2 typographic ascent,
descent and line gap if `USE_TYPO_METRICS` is set; otherwise `hhea`; if both
`hhea` ascender and descender are zero, the OS/2 typographic values, then
the Windows values. Skia checks `USE_TYPO_METRICS` itself, so Chromium uses
the typographic values for such fonts even with FreeType versions that
ignore the flag. skrifa's `Metrics` implements the same order and applies
`MVAR` deltas for variable fonts. x-height and cap height come from OS/2,
or from the outlines of `x` and `H`. Values are not rounded; Blink rounds
ascent and descent for line layout (`FontMetrics::line_ascent` and
`line_descent`).

### Shaping and rasterization

- Shaping runs in font units and scales to pixels without rounding. Shape
  plans are cached per font; shaping results are not cached.
- Glyph masks: unhinted outlines from skrifa, anti-aliased fill with
  tiny-skia (4x supersampled for small masks, see Update 2026-10-09),
  horizontal subpixel offsets in quarter pixels. Synthetic bold
  strokes and fills the outline like Skia (stroke width: font size times
  1/24 at 9 px, 1/32 at 36 px, linear in between). Synthetic oblique shears
  by 0.25. Advances do not change for synthetic bold, as in Skia.
- Color glyphs (COLR, CBDT, sbix; except the emoji font of macOS, see
  "Update (2026-12-22)") are not supported yet: `glyph_mask`
  returns `None` and logs a warning once per face.

## Consequences

- System mode needs libfontconfig at run time. It is present on every
  desktop Linux system.
- System mode results depend on the machine, as they do in Chromium. Tests
  use directory mode or the bundled `fonts.conf`.
- Chromium on Linux renders glyphs with FreeType and slight hinting. Our
  unhinted masks differ by a few pixels in pixel comparisons, but advances
  and metrics are the same.
- Font data stays in memory after first use. There is no cap yet. Glyph
  masks are cached up to 64 MiB in total (at most 32K entries); when a new
  mask does not fit, the cache is cleared. Masks larger than 256×256
  pixels are not cached; they are rasterized for every use.
- Not done yet: color glyphs and emoji presentation selection (done for the
  emoji font of macOS, see the updates of 2026-12-22), vertical text,
  `font-synthesis`, Blink's "first family at normal style" fallback step
  for bold or italic text.

## Update (2026-10-04)

Corrections to the consequences above, from the M2 maintenance review:

- The glyph mask cache limits a mask by its area, not by its sides:
  masks of more than 65,536 pixels (256 × 256) are not cached. A
  1024 × 64 mask is cached.
- Directory mode (`FontContext::from_directory`, used by tests and
  `swb --test-fonts`) reads every font file when the context is created,
  not on first use. The data stays in memory.
- System mode keeps the `cmap` table of every face that system fallback
  has checked (`FontconfigSource::cmaps`, at most 16 MiB per table). There
  is no limit on the total.

## Update (2026-10-07)

Measurements with Chromium 148 on Wikipedia's references showed that
plain UAX #14 and unrounded advances do not give Chromium's lines.

- **Break opportunities** (`linebreak.rs`): UAX #14 for Unicode 17.0
  (Chromium 148's version: U+2013 is class HH) with Chromium's
  tailorings. `linebreak.rs` and its tools (`swbtools linebreaks` and
  `linebreak-tables`) are written clean-room from the specification, the
  Unicode Character Database and measurements; no browser or ICU code was
  read for them. `swbtools linebreaks` measures Chromium (each string in a box of width
  0, the line of each code point from its rectangle) and writes the
  opportunity of every pair of U+0020..U+00FF, of every pair of about 120
  samples of all classes in several contexts, and of a list of strings,
  for `word-break: normal`, `break-all`, `keep-all` and `hyphens: none`;
  `crates/text/tests/linebreak.rs` checks every measured string and pair
  (about 360,000).
  `unicode-linebreak` gives the classes of Unicode 15.0;
  `swbtools linebreak-tables` generates the 17.0 differences and the
  other properties (East Asian width, Pi/Pf quotes, letters for
  `keep-all`) from the UCD. The rules, in order:
  - A break after a run of spaces and tabs, before anything (also after
    U+3000 that follows spaces: a break before U+200B, U+2060 and U+200D
    too, measured); never before a space, a tab or U+3000. (So the `SP*`
    forms of LB14 to LB17 never prevent a break.)
  - Between two code points of U+0000..U+00FF, a pair table measured in
    Chromium decides (one for `normal`/`keep-all`, one for `break-all`);
    it differs from UAX #14 in many places, for example no break after
    `!`, `/`, `}` or `|` before letters, and no break between `$`, `+`, `%`
    and other punctuation. Context only for `-` before a digit (a break
    after an ASCII letter or digit only: `978-1`, not `(-1)`) and before
    a letter of U+00A0..U+00FF (LB20a, LB21a).
  - Otherwise UAX #14, with CJ as ID, SA as AL (marks as CM), BK and NL
    breaking after them without forcing, and look-behind that stops at
    the last break opportunity (so a hyphen after `?` or `-` is
    word-initial for LB20a).
  - `break-all`: breaks added between letters (AL, AI, HL, NU, SA, not
    XX) and letters, OP, PR, BA and HY, and between some punctuation and
    letters or hyphens (a measured class table); `keep-all`: no break
    between two letter units (General_Category L or N, not SA).
  - `hyphens: none`: no break after U+00AD, except the breaks of
    `break-all`.

  Differences that remain: Chromium breaks Thai and Lao at dictionary
  word boundaries (swb only at spaces); Chromium does not break inside a
  glyph cluster (layout skips such opportunities too) and, with
  `break-all`, where marks are shaped across the position; some control
  characters. 27 measured strings and pairs differ, listed with reasons in
  `crates/text/tests/linebreak/known-differences.txt`.
- **Advances** (`shape.rs`, `chromium_sizes` and `font_scale`), as
  measured in Chromium 148 by `swbtools measure font-size-sweep`
  (`tools/swbtools/font_sizes.py`) for every CSS size from 9.000 to
  24.000 px in steps of 0.001 px (15,001 sizes, each alone on a new
  page; the results are `crates/text/tests/chromium-font-sizes.txt` and
  `chromium-font-widths.txt`): the font size is truncated to 1/100 px in
  `f32` (16.21 px becomes 16.2 px, because 16.21 in `f32` is just below
  it), kerning uses that size, and the nominal advances use it truncated
  again to 1/64 px (16.1875 px; 14.390625 px for 14.4 px). Each part is
  rounded to 16.16 fixed point. The kerning of a pair is its font units
  times the kerning size in 16.16 fixed point, truncated (`HarfBuzz`'s
  font scale), divided by `unitsPerEm` and rounded; the untruncated size
  gives 1/65536 px more or less per pair, and a different width of 200
  glyphs for 10 of 1,154 sizes. The unit test
  `font_size_rule_matches_chromium` checks the two sizes at all 15,001
  sizes; `tests/font_widths.rs` checks the widths of 20 digits in three
  families and of 100 times `AV` in Liberation Sans (strong kerning) at
  1,154 of them.

  An earlier version of this ADR said that all 645 sampled widths were
  equal. That held for the sampled sizes only. A scan of all 15,001
  sizes in one page (as the `font-size` of 15,001 `<div>` elements)
  differs from the rule for 684 of them, 1/64 px in the advance size:
  see "Shared fonts" below.

  Layout adds advances exactly and rounds the width of each text item on a
  line up to 1/64 px, as the difference of the rounded advances from the
  start of the item: exact for an item that starts on the line, up to
  1/64 px less for one that continues from the line before (and for a word
  cut by `overflow-wrap`, whose two parts are measured separately).
  Content fits on a line if it is at most 1/64 px wider. Chromium first
  converts the exact sum of the advances of an item to `f32`, which has
  steps of 1/8192 px from 1,024 px and of 1/4096 px from 2,048 px; for the
  200 glyphs of the `AV` text (1,200 to 3,200 px) that changes the rounded
  width of 41 of 15,001 sizes. Layout does not do this (shorter text is
  affected less).
- **Right-to-left text**: with `Direction::Ltr`, the characters of
  right-to-left scripts (Arabic, Hebrew; with their marks) are shaped
  right to left in their own segments, so that their letters join and
  get their right-to-left positions, and their clusters are returned in
  logical order (there is no bidi reordering yet). The other characters
  are shaped left to right, so brackets are not mirrored.
  `ShapeOptions::pre_context` and `post_context` give `HarfBuzz` the text
  around a run, so that Arabic joins across font fallback and element
  boundaries, as measured in Chromium 148.
  Layout ends the context at the edges of isolating boxes
  (`unicode-bidi: isolate`, `isolate-override`, `plaintext`; `<bdi>`,
  `dir`) and at forced line breaks: measured in Chromium 148, Arabic does
  not join across them (it joins across `embed` boxes, floats and
  absolutely positioned boxes).
  A box with `unicode-bidi: bidi-override` or `isolate-override` and
  `direction: ltr` makes the shaper treat its text as left to right
  (`ShapeOptions::bidi_override`): its Arabic letters then join
  differently. Measured in Chromium 148 for the word `بال` at 16 px in DejaVu
  Sans between Arabic words: 13.58 px with `bidi-override` (right to left:
  14.2 px, as without `unicode-bidi`), and 24.19 px with `isolate-override`
  (right to left, and `isolate`: 20.95 px). With `direction: rtl` the
  override boxes give the widths of right-to-left text. The box's own
  context rules stay as above (`bidi-override` takes the context of the
  words around it, `isolate-override` does not). The innermost box with a
  `unicode-bidi` other than `normal` decides; an override on a block does
  not reach text in inline boxes inside it (not done).
- **`FontContext::has_feature`** tells whether a font has an OpenType
  feature; layout synthesizes small capitals when the primary font has
  no `smcp`, and chooses the fonts for the uppercased text as measured in
  Chromium 148 (see `layout/src/inline/caps.rs`); a fallback font
  without `smcp` synthesizes them itself (not measured: no bundled font
  has `smcp`). `FontContext::covers_cluster`
  tells whether a font has the glyphs of a grapheme cluster.
  For the line height, a fallback font counts with its metrics at the
  size it is shaped at, so small capitals (70 % of the font size, whole
  pixels) in a fallback font make a shorter line than the same letters at
  the font size. Measured in Chromium 148 (`tests/layout/text-small-caps-metrics.html`):
  `font: 16px sans-serif; font-variant: small-caps` with `xաy` (the
  Armenian letter comes from DejaVu Sans) gives a line of 18 px, as
  without the letter, and 19 px without `small-caps`; an Armenian capital
  letter, which stays at the font size, gives 19 px again. The primary
  font keeps the metrics of the font size: its box has them already.
- **Shared fonts** (not done). In one page, Chromium makes a font once for
  each key, which is the font size truncated to 1/100 px twice
  (`trunc(100 * (trunc(100 * s) / 100))` in `f32`), and the first size
  that asks for a key decides the sizes of every later size with that
  key. This changes the result only for the 92 of 1,501 hundredths of a
  pixel between 9.00 and 24.00 px whose `f32` value times 100 is below
  the decimal number (9.11, 9.15, 9.19, 9.23, 9.36, ... 10.23 and 16.05
  ... 20.47): a page that asks for 9.110 px and then for 9.115 px gets the
  sizes of 9.110 px (advance size 582/64 px, not 583/64 px) for both. In a
  scan of all 15,001 sizes in one page (ascending), 684 sizes (4.6 %) get
  the sizes of an earlier size; the model predicts every one of the
  15,001 results. A review scan of this kind found 531 sizes where the
  advance size of swb was 1/64 px larger than that of Chromium; they are
  this effect (and so are the examples 16.211 to 16.220 px, which get the
  sizes of 16.2 px). swb shapes each size alone, which is what a page gets
  whose sizes differ by more than 0.01 px.

Not done: the hyphen that Chromium draws at a break after U+00AD;
dictionary breaks for Thai, Lao and other complex-context scripts;
bidi reordering; the shared fonts above; the `bidi-override` or
`isolate-override` of a block for the text in inline boxes inside it.
Chromium shapes the start and the end of a line again
when the line breaks inside a text item (measured: at a `break-all`
break inside `AVAV…`, the kerning pair across the break is gone); swb
keeps the shaping of the whole text, so at a `break-all` or
`overflow-wrap` break a kerning pair or an Arabic joining across the
break stays (a line can be up to one kerning value narrower than in
Chromium).

## Update (2026-10-09): glyph edge precision

M5 item 4 measured the text pixel differences on the BBC and Ars pages
(tools/probes/glyph-positions.json). swb and Chromium place glyphs at the
same advances and the same quarter-pixel offsets. The difference is the
coverage at the edges: tiny-skia's anti-aliased fill resolves an edge to
1/4 px (edge coverage comes in steps of 0.25), while Chromium's glyphs
(FreeType) have exact area coverage. Stems were up to 1/8 px away from
Chromium's (mean centroid shift 0.07 px, maximum 0.22 px on a BBC
heading).

Decision: a glyph whose mask can be cached (at most 65,536 pixels) is
filled in a mask 4 times larger in each direction and averaged down,
which gives edges to 1/16 px (maximum shift 0.06 px; 8 times gives no
more). Larger glyphs are filled directly: the precision does not show at
that size, they are not cached, and the larger mask (up to 16 times the
pixels) would cost time and memory on every use. The larger mask is at
most 1 MiB.

Consequences: the raster stage takes about 5 % longer on a cold cache.
Viewport pixel scores rise (Hacker News 0.9981 → 0.9988, senko.net
0.9973 → 0.9989, BBC 0.9985 → 0.9987); 148 of the 346 snapshot files
change (only images). What remains are 1–3 % ink differences inside
glyphs, from FreeType's own coverage computation. The hostile case
`huge-glyphs` checks the memory of large glyphs (128 MiB limit).

## Update (2026-12-22): system fonts on macOS

`source/coretext.rs` implements `FontSource` with Core Text. Before, macOS
had no system fonts.

**Binding.** `core-text` 20.1 (MIT OR Apache-2.0) has safe functions for
everything the source needs, so swb needs no `unsafe` code. It uses the
`core-foundation` 0.9 and `core-graphics` 0.23 that winit 0.30 already
brings, so it adds one crate to the tree; newer versions would add second
copies of both. `objc2-core-text` is generated and most of its functions
are `unsafe`. Reading the font directories without Core Text would lose the
fallback order, the localized family names and the fonts that the user
turned off.

**Division of work.** Core Text answers which files a family has, which
font is the system font, the fallback order for a language, and which fonts
are installed. The faces are described from the tables of their files, with
the code of the other sources, so weights, styles and `local()` names mean
the same everywhere. Only the tables `name`, `OS/2`, `head`, `fvar` and
`cmap` are read until a face is used, because some files have 200 MB. One
correction comes from Core Text: a face that it calls italic is italic,
because some of Apple's files do not mark theirs (Avenir Next Condensed).

**No page text to Core Text.** For the name of a font that macOS offers but
has not installed, Core Text asks the user to download it, and the call
blocks. So a page could stop the browser and open system dialogs. Names of
pages are therefore looked up in the lists of installed names, and Core Text
only gets names from those lists. Languages are checked for their form, and
at most 64 different ones get their own fallback order.

**Unlisted families.** Those lists omit fonts that come with macOS and work
in Chrome: Times, Courier, Iowan Old Style, Athelas, Seravek and about 100
Noto fonts of rare scripts. Their names come from the files in
`/System/Library/Fonts`, except names that start with `.`. This reads the
description tables of about 370 files once, at the first name that is not in
the lists: 12 ms when the files are in the disk cache, 60 ms in another run.

**Rules.** Measured as a black box in Chrome 159 on macOS 26 (text widths
in headless Chrome; ADR 0021):

- serif is Times, sans-serif Helvetica, monospace Menlo, cursive Apple
  Chancery, fantasy Papyrus, math STIX Two Math, `system-ui` the system
  font. `emoji` gives the font of an unknown family, which is Times.
- A PostScript name works as a family name (`Helvetica-Bold`), a full name
  (`Helvetica Bold`) does not. Hidden fonts (`.AppleSystemUIFont`) do not
  exist.

**Fallback.** Times first, then the cascade list of the first font of the text
for the content language, then all installed faces, regular ones first (see the
update of 2026-12-23). Private use characters have no fallback (measured for
U+E000 to U+F8FE and samples of planes 15 and 16), except U+F8FF, Apple's
logo: the icons of a web font that did not load do not become glyphs of
another font.

**Outlines.** Faces without a `glyf`, `CFF` or `CFF2` table are left out.
That excludes PingFang, the Chinese system font: its outlines are in
Apple's undocumented `hvgl` table. Hiragino Sans GB (simplified) and Heiti
TC (traditional) take its place in the cascade list.

**Check.** The widths of a 40-character text at 20 px in normal, bold and
italic are equal to Chrome's (to 0.01 px) for `serif`, `sans-serif`,
`monospace`, `cursive`, `fantasy`, `math`, Menlo (by its PostScript name),
Helvetica Neue, Arial, Georgia, Verdana, Avenir Next, Avenir Next
Condensed, Futura and Lucida Grande. They differ
for Skia (its weight axis), for PingFang (not drawn) and for italic text in
`Helvetica-Bold` (Chrome takes the italic of the whole family). See `docs/macos-port.md`.

**Line height.** Chrome on macOS makes the lines of Times, Helvetica and
Courier higher: it adds 15 % of ascent plus descent to the ascent. It takes
the rounded values and rounds the result, after `ascent-override` and
`size-adjust`. The family name in the font (name ID 1) decides, in this
spelling, also for web fonts. `FontMetrics::line_ascent` implements this for
line layout and SVG text. The line boxes (above and below the baseline) are
then equal to Chrome's for 21 family names (system fonts and `local()` web
fonts) at 20 sizes from 9 to 1000 px. The `textBaseline` positions of canvas
text do not use the taller ascent, as in Chrome. On other systems the rule is
off.

**Size of the system font.** San Francisco changes with the font size
(`text/src/system_ui.rs`): the `opsz` axis gets the font size, and each glyph
advance gets the tracking of the font's `trak` table for that size. So
`FontQuery` has the font size, and for such a font the size is part of the
`FontId`, in steps of 1/64 px, so that an animated size cannot make fonts
without end. Only hidden system fonts (PostScript name with `.`) are treated
so: Chrome gives no tracking to other fonts with a `trak` table or to web
fonts. `font-optical-sizing` and the feature `trak` have no effect on it, as
in Chrome. The widths of a 46-character text and of 100 times `n` are then
within 0.05 px of Chrome's at 25 sizes from 6 to 200 px in six styles (before:
12 % narrower at 12 px). Web fonts with the axis get the
font size there too, as in Chromium, but no tracking (2026-12-23; without it
the headings in Inter were 7 % too wide). `font-optical-sizing: none` is not
supported, and with CSS `zoom` swb takes the zoomed size, Chromium the
specified one.

**Emoji and dingbats.** Apple Color Emoji stores PNG pictures in the table
`sbix` (190 MB of 192). `text/src/color_bitmap.rs` builds a font of the other
tables and reads a picture from the file when it is drawn, so a page with
emoji costs a few MB. The decoder is the crate `image` (already used by
`paint`), with a limit on the side and on the cache (32 MB). `raster.rs` of
`paint` and `text.rs` of `canvas` draw the pictures; the alpha of `color` or
of the fill style is their opacity. A canvas has one device pixel per CSS px
on every screen, and its composite operation sees a text with emoji as one
source. Core Text makes small emoji larger (16 px: 20 px), which Chrome
measures in device pixels; swb follows it in advances, metrics and position
(equal to Chrome's at 45 sizes, at one and at two device pixels per CSS px).
A cluster with U+FE0F or with an emoji base takes the emoji font, and the
other characters of the block Dingbats take Zapf Dingbats
(`itemize.rs`). The rule is on with the system fonts of macOS only
(`FontContext::mac_rules`). COLR and CBDT glyphs are still not drawn, on any
system.

**Device pixels.** Chrome on macOS rounds ascent, descent, line gap and half
leading to device pixels, so to half CSS pixels on a Retina screen. Since the
original's M24, layout asks for the metrics at the device size on all systems
(ADR 0063 section 5; `layout/src/fonts.rs`), and macOS keeps two rules of its
own there: each value of a font of the system is rounded by itself (Chromium on
Linux rounds the descent up), and the device size is not cut to 1/100 px. The
system font takes its optical size and its tracking from the CSS size, also when
the text is shaped at the device size (`ShapeOptions::css_size`): in Chrome 159
its widths in CSS px are the same at one and at two device pixels per CSS px.

**Font smoothing.** Chrome on macOS lets the system thicken text.
`text/src/smoothing.rs` does the same: `Smoothing::for_color` selects one of
four curves by the upper two bits of red, green and blue, the outline grows by a
part of the font size, and the curve changes the coverage. All numbers were
measured in Chrome 159 with a font of rectangles. The mask cache has one entry
for each curve that a page uses. The growth is a stroke around the outline, so
the first drawing of a glyph costs more than without it; the masks are cached.
The display list carries the smoothing of each text, because
`-webkit-font-smoothing` can switch it off. Text of SVG and canvas text under a
rotation are drawn as paths, without smoothing.

## Update (2026-12-23): fallback by the first font, widths of the system font

On macOS only, with the system fonts (`FontContext::mac_rules`), measured in
Chrome 159 by the widths of single characters and texts.

**Fallback.** Core Text has a cascade list for each font: serif text gets other
Hindi, Chinese and Korean fonts than sans-serif text, and bold text gets bold
ones. `FontSource::fallback_face_for` has the first font of the text
(`FallbackBase`); the orders are cached for each font and language, at most 256.
A web font has the order of its class (`DesignClass`): monospace if the `post`
table says fixed pitch, serif for the classes 1 to 5 and 7 of `sFamilyClass`,
else sans-serif. The PANOSE numbers do not count. Before the list, Chrome tries
Times, also when the page's list names no other font. The lists contain aliases
that name no file (`.TimesFB`, `.AppleSymbolsFB`, PingFang); `SUBSTITUTES` has
the font that Chrome's widths show for each, and `alias_has` the characters that
an alias does not have although its font does.

Of 48,856 pairs of a character and a font (6107 characters from U+00A0 to U+FFFF,
8 fonts), 44,726 have Chrome's width; before, 39,015. For Times and Georgia it
is 5858 of 6107, for `system-ui` 4868. Left: PingFang, which has no outlines
that swb can read; characters after the end of the list, where Chrome picks
other rare fonts; several aliases of the system font for Chinese, Japanese and
the scripts of India; and texts with several symbols, for which Chrome takes one
font and swb the best font for each character.

**`font-stretch`** of the system font is its `wdth` axis, from 30 to 300 %. The
italic face has no such axis, in Chrome neither. The widths are within 0.05 px
of Chrome's in seven styles.

**`ch` and `ex`** of the system font depend on the font size. They are linear
between 17, 19, 24 and 28 px and constant outside, so swb measures the font at
these four sizes only (`FONT_UNIT_SIZES`): the size is not part of the key, and
nested or animated sizes in `ch` need no other measure. They are within 0.001 em
of a direct measure, and those within 0.0003 em of Chrome's.

**`-apple-system`** is an unknown family in Chrome 159 on macOS: the next family
of the list counts, and Times if there is none. So it is one in swb on macOS.
`BlinkMacSystemFont` and `system-ui` are the system font. With the test fonts and
on other systems `-apple-system` stays `system-ui`.

## Update (2027-01-01): synthetic bold on macOS

Measured in Chrome 159 with 21 fonts at seven weights, and three fonts at eleven more.

- **When.** An installed font gets a synthetic bold from every requested weight above 500 if its best face is not bold. Core Text decides what is bold (`FaceDesc::system_bold`), and not the weight in the file:
  Impact, Silom and Krungthep say 400 there and get none. The choice of the face still takes the weight in the file. A web font keeps its own rule: from a requested weight of 600 on, if its
  `@font-face` rule and its file are lighter than 600 (measured again, also in Chrome 159 on macOS). Everything on Linux keeps the rules above.
- **How.** The system does not thicken such a glyph, and its edges are those of a stroke (`smoothing::spread`, `apply_to_stroke`). swb had thickened it twice.

139 of 151 drawings are as in Chrome; before, 100 were. The others are Skia, whose weight axis has a scale of its own (backlog), and ideographs, for which Chrome takes another font.
