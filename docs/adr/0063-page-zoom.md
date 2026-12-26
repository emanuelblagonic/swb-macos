# ADR 0063: Page zoom

- Status: accepted (M24 step 2); sections 1 to 4 amended in step 3;
  section 5 built in step 4a ("As built"; the scroll rule of section 4
  now uses S); sections 1 and 4 amended in step 4b (the viewport as a
  product, the `srcset` boundary); section 5: line heights in step 4e;
  section 6 built in step 5; section 5: rule B for margins and paddings
  not built (owner, 2026-12-26); section 3: a zoom during a load (step
  6).
- Date: 2026-12-24
- Changes the statement of `docs/architecture.md`, "Units", that only the
  raster uses the device pixel ratio (section 5; changed in step 4a).

## Context

M24 adds page zoom to the GUI as Chromium and Firefox have it: Ctrl+Plus,
Ctrl+Minus, Ctrl+0 and Ctrl + wheel make the whole page larger or smaller,
and the page lays out again for its new width (owner, 2026-12-24; the
decisions are in `docs/ground-rules.md`: the zoom per host while swb runs,
Ctrl + wheel, a percent button in the address field).

Step 1 measured Chromium 148 with a window on Xvfb and real key and wheel
input (`tools/probes/zoom-chromium.json`, three equal runs) and compared
swb with Chromium at the zoom scales (milestone records, "M24 step 1:
results"). The facts that this ADR builds on:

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
step 3) and gives the document the viewport times `1 / f32(Z)` (step 4b:
the product, not the quotient, which can differ in the last bit; see
section 4, `srcset`) and the scale times `f32(Z)`; at Z = 1 these are the
values of today. The zoom also gives the values that Chromium does not
zoom: `outerWidth` and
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

A zoom during a load (amended in step 6): Chromium commits a navigation
when the response head arrives (probe cases `load-parts` and
`load-late-headers`, three runs each). From then on the zoom keys change
the zoom of the new host; before it, that of the page that is shown.
swb's document request completes only with the whole body, so the
network fetcher notes the URL of the final head (after redirects; not
for 204, 205 and 3xx with `Location`) in `swb_net::HeadSeen`. While the
navigation waits for its body after that head and the new host differs
from the shown page's, a zoom step stores the zoom for the new host and
leaves the shown page as it is; the new document starts at that zoom.
`Page::zoom()` then gives the new host's zoom (the GUI's percent button
shows it), and `Page::shown_zoom()` the shown page's (the GUI maps input
with it). Not measured in Chromium: a download or a response that does
not become a document (the original notes its head too; in this port the
head of a file to save is not noted); Stop, Back or another navigation
after the head (the new host keeps the zoom). `file:`,
`data:` and replayed responses note no head and keep the rule of the
shown page.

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
images from `srcset` are chosen again for the new density. Where a
candidate is exactly as wide as the image needs (`sizes="25vw"`, `320w`,
150 %), the choice depends on the last bit of `f32` values: Chromium takes
the next larger candidate at 150 % and 75 % and the exact one at 14 other
scales. The rule that fits all 138 measured cases (step 4b,
`srcsetb-*` of `tools/probes/zoom-images.json`) is `f32` arithmetic in a
given order: the viewport is the window times `1 / Z`, `vw` is the
viewport times `percent / 100`, the density is `w / size`, and a
candidate counts if its density is at least the scale. A `px` source size
takes the exact candidate. The rule is the simplest fit found, not a known
copy of Chromium's computation. The document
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
Step 4a measured both with a real device scale: the rule uses S, not Z
(section 5).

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

As built (step 4a). Each rule below comes from probe cases with a real
device scale (`tools/probes/zoom-scale.json`, the `z4-*` cases at 0.667,
0.8, 0.9, 1, 1.1, 1.25, 1.5 and 2; three equal Chromium runs) or from
window cases with the zoom keys (`scroller-*` of `zoom-chromium.json`):

- border and outline widths, `outline-offset`: whole device px, a width
  below 1 device px is 1 (`snap_border_width(px, scale)`);
- text: shaped at the font size times S; advances and offsets in device
  px, widths snapped up to 1/64 device px, letter and word spacing added
  in device px;
- line metrics: taken from the device size truncated to 1/100 px,
  ascent, descent and line gap rounded in device px; above S = 1 the
  descent of a system font rounds up and the ascent takes the rest of the
  rounded sum, while a web font rounds each value (the mechanism is not
  known: a black-box rule; `FontContext::is_web_font`);
- the half-leading: floor of half the leading in whole device px; the
  `+ 1` of `vertical-align: sub` and `super` is 1 device px; small
  capitals sizes rounded in device px;
- form controls: character widths at the device size, the content
  widths of text fields, text areas and selects rounded up to whole
  device px;
- `width` and `height` px lengths, at S other than 1 only: truncated to
  1/64 device px (Chromium's layout unit); flex line breaking with item
  sizes in 1/64 device px;
- the values that scripts read (`getComputedStyle`, element geometry,
  `ResizeObserver`): layout units of 1/(64 S) CSS px; the viewport's
  `scrollWidth` and `scrollHeight` from the content rounded to whole
  device px;
- the scroll offsets of elements and of the document: whole device px at
  S, `round(v * S) / S` (round half up; at S = 2, 1235.3 becomes 1235.5);
  their range is `(round(content * S) - round(port * S)) / S`
  (`Scrollers::update(tree, scale)`, `clamp_scroll`; the `z4-scroll-*`
  cases, S = 0.667 to 2). Step 3 used Z, which is the same at desktop
  scale 1; at desktop scale 2 and zoom 1 the offsets are now multiples of
  0.5 CSS px. At S = 1 they are whole CSS px;
- line heights (step 4e): whole 1/64 device px at S other than 1, with
  R(x) = round(64 x) / 64 and F(x) = floor(64 x) / 64 in device px: a
  length L gives R(L * S) / S, a number n gives F(n * R(font-size * S)) / S
  (`ComputedStyle::used_line_height(normal, scale)`; probes `lh-x*` of
  `tools/probes/wikipedia-widths.json`, 66 of 66 at 0.8 to 2).
  `getComputedStyle` keeps the specified value, as Chromium does.

The test `crates/automation/tests/zoom_scale.rs` runs every `z4-*` case
in swb at its scale and compares the values that scripts read with
Chromium's, so that a later change cannot lose a rule unseen.

Not done (backlog, "Page zoom"): margins, paddings, insets, `min-*` and
`max-*` and gaps are not truncated to layout units (their computed values
are what scripts read, and layout reads them in over 100 places without
the scale). Chromium's rule for margins and paddings (steps 4d and 4f,
probes `mp-x*` and `mp-neg-x*`) is T(L * S) / S for px and em lengths,
with T truncating toward zero to 1/64 device px (negative margins too);
on Wikipedia it is the whole remaining scale effect at 0.5 to 1.1. The
owner tried the zoom in the GUI (2026-12-26) and saw no difference from
Chromium on Wikipedia at any zoom level and window width up to 1920 px:
rule B is not built, and the backlog keeps it. At S = 1 neither line
heights nor these lengths are rounded, while Chromium rounds them there
too.
Also not done: interpolated border widths; the heights of `select` and
text fields; `lh` with `line-height: normal`; the computed `outline-width:
medium` (3 device px in Chromium); the width of `input size=20` at
S = 1.1.

The shaped text is cached per layout pass, so per scale; at S = 1 the
divisions are by 1.0, with no extra pass or allocation.

### 6. The GUI

The toolbar and the status bubble keep the desktop scale D; the page is
drawn at S under them. A window position in device px maps to the toolbar
at `p / D` and to the page at `(p - toolbar_height * D) / S`. Wheel pixel
deltas for scrolling are divided by S, line deltas by Z. When Z is not 1,
the address field shows a button with the zoom in whole percent at its
right end ("110%", "33%"); a click resets the zoom of the host to 100 %.
In fullscreen the page keeps its zoom (not measured in Chromium).

As built (step 5). With `rows` = `round(40 * D)` (0 in fullscreen), the
toolbar is at `p / D` and the page at `(x / S, (y - rows) / S)`; this
covers clicks, hover, drag, selection, the cursor, pointer lock and
fullscreen. The page's CSS viewport at zoom 1 is the window below the
toolbar times `1 / D` in `f32`, and the page applies the zoom. The
composer needs no second scale: `Page::render` draws the page pixmap at
the page's own scale, and only the toolbar, the bubble and the notice use
D. Wheel: a line is 48 / Z CSS px, a pixel delta device px / S. Ctrl +
wheel goes to `Page::zoom_wheel` at once, at the pointer in the page
area; over the toolbar it does nothing. Zoom keys go through
`Page::browser_key_down` (the page first); with the address field focused
a zoom key zooms and the page gets nothing; a repeat does not zoom.
winit's numpad keys (`KeyLocation::Numpad`) reach the engine as
`Key::Keypad`, all of them (Num Lock from the logical key), and act as
the key they stand for (`Key::acting_as`). The percent button (46 x 24
CSS px at the right end of the address field) shows while the zoom
rounds to a percent other than 100; a click resets the zoom of the host
and changes no focus. It hides when the address field is narrower than
184 CSS px, and the field's text scrolls so that the caret stays left of
it. Pointer lock keeps `movementX` in desktop CSS px
(raw / D) under a zoom, so mouse look does not change with the zoom (not
measured in Chromium). The toolbar's lines are at least 1 device px. The
viewport's scroll indicator uses the engine's range in whole device px
(`swb_paint::scroll_indicators_in`).

**The macOS port** (2026-12-26). It had a zoom of its own, a scale of the window
that the page did not know; this design took its place. What differs there:

- The tabs share the zooms of the hosts (`ZoomHosts`, `Page::share_zooms`), and
  the profile keeps them (ADR 0164). A tab that shows again takes the zoom that
  its host has now (`Page::refresh_zoom`).
- Command with `+`, `-` and `0` and the menu change the zoom. The page gets the
  key first and can cancel it. Ctrl with these keys and Ctrl with the wheel do not
  zoom.
- The address field has no percent button.
- With the system fonts of macOS, section 5 has other font metrics (ADR 0006,
  "Device pixels").

### 7. Limits

S can reach 10 (D = 2, Z = 5), above `MAX_SCALE` (8), which bounds the
scale that users give to `--scale` and `page.setViewport`; the GUI does
not check it. The raster works on the window's device px, which a zoom
does not change; a zoom of 25 % gives a CSS viewport four times as wide
(5120 CSS px for 1280 device px), a layout of that width. A zoom step
costs a restyle, a layout and a raster of the page; works item 7 sets its
time budget: 100 ms from the key to the first frame in the GUI on the
large targets (Chromium: 27 to 68 ms; milestone records, "M24 step 1:
results").

## Consequences

- `architecture.md`: layout depends on the page scale through the
  roundings of section 5; the page keeps the zoom per host.
- Comparisons at a zoom use a real device scale factor in Chromium
  (`compare --scale Z`, the probe key `scale`); the scale effect (the
  score at Z minus the width-only score) is the measure of works item 6.
- Text shaped at another size per scale: the shaping caches hold one
  entry per (size, scale); a zoom step fills them again.
- Not in M24: zoom of the text only, pinch zoom and the visual viewport,
  a default zoom setting, zooms on disk (the macOS port has them, section 6),
  CSS `zoom`.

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
