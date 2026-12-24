# ADR 0063: Page zoom

- Status: accepted (M24 step 2); sections 1 to 4 amended in step 3.
- Date: 2026-12-24
- Changes the statement of `docs/architecture.md`, "Units", that only the
  raster uses the device pixel ratio (section 5; `architecture.md` changes
  with step 4).

## Context

M24 adds page zoom to the GUI as Chromium and Firefox have it: Ctrl+Plus,
Ctrl+Minus, Ctrl+0 and Ctrl + wheel make the whole page larger or smaller,
and the page lays out again for its new width (owner, 2026-12-24; the
decisions are in `docs/ground-rules.md`: the zoom per host while swb runs,
Ctrl + wheel, a percent button in the address field).

Step 1 measured Chromium 148 with a window on Xvfb and real key and wheel
input (`tools/probes/zoom-chromium.json`, three equal runs) and compared
swb with Chromium at the zoom scales (roadmap, "M24 step 1: results").
The facts that this ADR builds on:

- A zoom changes the ratio of CSS px to device px, as a device scale
  factor does: `devicePixelRatio` is the desktop's scale times the zoom,
  the CSS viewport is the window divided by it (fractional: 1163.64 x
  727.27 CSS px for 1280 x 800 device px at 110 %), and a real device scale
  factor (`--force-device-scale-factor`) gives the same boxes and pixels
  as a zoom. DevTools' scale emulation does not.
- Under a scale other than 1, Chromium lays the page out in device
  pixels: line heights and border widths are whole device px, and text is
  shaped at the device size.
- swb lays out in CSS px. Its layout copies Chromium's roundings at a
  scale of 1 (border widths: `snap_border_width`; the font sizes of
  shaping: `chromium_sizes`; ascent and descent rounded to whole px; 1/64
  px layout units in flex and in resolved values), and only the raster
  uses the scale. So swb's boxes do not change with the scale, and
  Chromium's do: on Hacker News at 90 % the difference is 34.5 px at the
  end of the page.

## Decision

### 1. The page scale

The page scale is the desktop's scale factor D (winit's `scale_factor`)
times the zoom Z, both in `f32` as Chromium has them
(`devicePixelRatio` 1.100000023841858 at 110 %). `Page::set_viewport`
keeps its meaning: the window at zoom 1 (the viewport in CSS px at D, and
D). The page keeps the zoom itself (`crates/engine/src/page/zoom.rs`,
step 3) and gives the document the viewport divided by `f32(Z)` and the
scale times `f32(Z)`; at Z = 1 these are the values of today. The zoom
also gives the values that Chromium does not zoom: `outerWidth` and
`outerHeight` (in swb the viewport times Z, desktop px), `screen.*` (the
same), and the wheel deltas (below). Headless runs keep `--scale` and
`page.setViewport` as the device scale. The automation methods
`page.zoom`, `page.setZoom`, `input.browserKey` and `input.zoomWheel` set
the zoom or send zoom input through the rules of section 2
(`docs/automation.md`).

### 2. The steps and the input

- The steps are Chromium's: 25, 33.33, 50, 66.67, 75, 80, 90, 100, 110,
  125, 150, 175, 200, 250, 300, 400 and 500 %. Ctrl+0 returns to 100 %.
- Keys: on `keydown` with Ctrl (no Alt, no Meta), after the page:
  `=` (with or without Shift) and numpad + zoom in, `-` and numpad - zoom
  out, `0` and numpad 0 (Num Lock on) reset. A page that cancels the
  `keydown` keeps its zoom. `keypress` and `keyup` do not zoom, a repeat
  of a held key does not zoom (one step per press), and the page gets no
  `keypress` for these keys. As F5 and Ctrl+R today (`reload_key`), the
  GUI asks the engine whether the page cancelled the event: it calls
  `Page::browser_key_down`, which sends the `keydown` and then zooms. The
  numpad keys reach the engine as `Key::Keypad` (with the Num Lock state;
  `location` 3, `code` `NumpadAdd` and others, as measured).
- Ctrl + wheel: one step per notch (line delta), after the page: a
  `wheel` event with `ctrlKey` and the notch's delta divided by the zoom
  (Chromium: `deltaY` 120 / Z); if a non-passive listener cancels it, the
  zoom stays; else the zoom changes and the page does not scroll. Pixel
  deltas (touchpads) add up, one step per 120 desktop px; Chromium's rule
  for them was not measured (XTEST has wheel buttons only), so the owner's
  try checks it. `Page::zoom_wheel` applies these rules for the GUI and
  the automation. Step 3 found that Chromium's `wheel` event shows the
  zoom from before or from after its notch (it varies between runs:
  `deltaY` 40 or 60 for the notch from 300 to 250 %); swb always uses the
  zoom from before the notch.
- When the address field has the focus, the keys zoom the page without
  sending it the key (not measured in Chromium).

### 3. The zoom per host

The page (`Page`, one per window) keeps a map from host name to zoom for
its life; nothing is written to disk. Amended in step 3: the ADR first
gave the map to the GUI, but a new document must get its zoom in
`Page::set_document`, before its first layout, and only the page sees
every navigation (also a script's, Back, Forward and Reload). The GUI
reads `Page::zoom()` for its button. The key is the host of the top-level document's URL,
without scheme and port (two ports of 127.0.0.1 share a zoom; `localhost`
is another host). A URL without a host (`file:`, `data:`, `about:blank`)
keeps its zoom only for its document; a new document of such a URL starts
at 100 %. A zoom step changes the map entry, and every later document of
the host starts at that zoom: a navigation, Back, Forward and Reload. The
new document is laid out at its zoom from the start; it gets no `resize`
for it. Frames have the top-level document's zoom, also frames of other
hosts.

### 4. What the page sees

At a step, as in Chromium: `innerWidth` and `innerHeight` are the CSS
viewport made whole, the layout uses the fractional one;
`devicePixelRatio` is the page scale; `outerWidth`, `outerHeight`,
`screen.*` and `visualViewport.scale` (1) do not change. Step 3 measured
the rounding: `innerHeight` (and the root's `clientHeight`) is the height
rounded to 1/64 px and then down (727 for 727.27, 888 for 888.89, but 1200
for 1199.9994 under a device scale of 0.666667; also at zoom 1 with a
fractional viewport); for `innerWidth` no rule of the value fits (1164 for
1163.64, 426 for 426.67), and swb rounds it to the nearest (6 of 8).

The events of one step, in Chromium's order: `resize`, `visualViewport`
`resize`, `scroll`, the `matchMedia` changes, then `ResizeObserver`;
images from `srcset` are chosen again for the new density. The document
gets `scroll` at each step when it is scrolled, also when `scrollY` does
not change, and frames get `resize` also when their size in CSS px does
not change. swb has no `visualViewport` (backlog).

`scrollY` (CSS px) stays, limited to the new maximum. Under a zoom, scroll
offsets are whole device px: after a step, `scrollY` is
`round(scrollY * Z) / Z` (5013 becomes 5012.727 at 110 %), and the end of
the page is rounded down to a device px. Chromium does not keep an anchor
across a step: on a page whose paragraphs wrap differently at each zoom
(case `scroll-wrapped`), `scrollY` stays 3000 and the first visible
paragraph changes. swb adds no scroll anchoring. Scroll containers of
elements keep whole CSS px offsets (step 4 checks Chromium's rule).

### 5. Layout at the device scale

Every rounding by which swb's layout copies Chromium at scale 1 is made in
device px at the page scale S: a rounding `r(x)` becomes `r(x * S) / S`.
At S = 1 each gives today's value, so nothing changes at 100 % (`just
snapshot` equal). The known ones:

- border and outline widths and `outline-offset` (`snap_border_width`):
  `snap(w * S) / S` (a 1 px border is 0.667 CSS px at 150 %, 1.11 at 90 %);
- the shaping sizes of text (`chromium_sizes`): text is shaped at the
  font size times S, and its advances are divided by S;
- line metrics: ascent and descent rounded at the font size times S, so
  that a line's height is whole device px (14 px text: 15.56 CSS px at
  90 %);
- layout units: 1/64 px becomes 1/(64 S) CSS px (flex, resolved values).

Step 4 lists every rounding of the style, layout and text crates, checks
each with probe cases at the zoom scales (`zoom-scale.json` with a real
device scale), and keeps the rule. The scale becomes an input of the style
computation (border widths) and of the text measurement; the engine
already restyles on a scale change (`Document::set_view`). The same rule
holds at a desktop scale other than 1 (HiDPI), where Chromium does the
same, so swb's layout at desktop scale 2 changes towards Chromium's too.

The display list stays in CSS px and the raster in device px; paint does
not change.

### 6. The GUI

The toolbar and the status bubble keep the desktop scale D; the page is
drawn at S under them. A window position in device px maps to the toolbar
at `p / D` and to the page at `(p - toolbar_height * D) / S`. Wheel pixel
deltas for scrolling are divided by S, line deltas by Z. When Z is not 1,
the address field shows a button with the zoom in whole percent at its
right end ("110%", "33%"); a click resets the zoom of the host to 100 %.
In fullscreen the page keeps its zoom (not measured in Chromium).

### 7. Limits

S can reach 10 (D = 2, Z = 5), above `MAX_SCALE` (8), which bounds the
scale that users give to `--scale` and `page.setViewport`; the GUI does
not check it. The raster works on the window's device px, which a zoom
does not change; a zoom of 25 % gives a CSS viewport four times as wide
(5120 CSS px for 1280 device px), a layout of that width. A zoom step
costs a restyle, a layout and a raster of the page; works item 7 sets its
time budget.

## Consequences

- `architecture.md`: layout depends on the page scale through the
  roundings of section 5; the page keeps the zoom per host.
- Comparisons at a zoom use a real device scale factor in Chromium
  (`compare --scale Z`, the probe key `scale`); the scale effect (the
  score at Z minus the width-only score) is the measure of works item 6.
- Text shaped at another size per scale: the shaping caches hold one
  entry per (size, scale); a zoom step fills them again.
- Not in M24: zoom of the text only, pinch zoom and the visual viewport,
  a default zoom setting, zooms on disk, CSS `zoom`.

## Alternatives

- Chromium's own model, lengths multiplied by the zoom at computed-value
  time and layout in zoomed px: every API that returns CSS px (geometry,
  computed style, events, scroll) would divide again. It touches far more
  code than section 5 and gives the same numbers, because swb already
  copies each of Chromium's roundings.
- Layout without the scale (today): swb's boxes then differ from
  Chromium's at every fractional scale (step 1).
- DevTools' emulation as the reference: it is not what a zoom does
  (borders).
