# Roadmap

Milestones are ordered. Each milestone ends with one or more commits that
leave the browser usable. Update this file when plans change; record
completed work in [devlog.md](devlog.md).

## M0: Foundation (vertical slice) — done

Open a URL in a window and read the page. ADRs 0001 to 0007.

- Repository, documentation, ADRs, tooling (`just check`, CI, cargo-deny).
- `net`: `http`, `https`, `file`, `data`, `about` URLs; redirects;
  compression; worker-thread loading; fixture replay and recording.
- `dom`: arena DOM, html5ever tree builder, encoding detection.
- `css`: tokenizer, parser, selectors (Level 4 incl. `:has()`), media
  queries, `@supports`.
- `style`: cascade, ~110 longhands with shorthands, custom properties,
  user-agent stylesheet, presentational hints, quirks mode.
- `text`: fontconfig font selection with Chromium's rules, fallback,
  harfrust shaping, glyph rasterization; bundled test fonts.
- `layout`: block flow with margin collapsing, inline layout (line
  breaking, vertical-align, shaping across elements), list markers,
  replaced elements, flexbox, relative positioning.
- `paint`: backgrounds (colors, images, linear gradients), borders,
  text and decorations, stacking order, opacity, overflow clipping.
- `engine`: page loading, history, scrolling, hit testing, link clicks.
- `swb`: window with toolbar and address bar; headless screenshot and
  dump modes.
- Test tooling: fixture capture, Chromium references, comparison reports,
  scores with ratchet, layout tests.

Details: devlog, 2026-10-02.

## M1: senko.net, automation API — done

Target 1 (senko.net).

- Automation API (WebSocket, JSON-RPC style) with a Rust and a Python
  client; integration tests drive a headless browser
  ([automation.md](automation.md), ADR 0008).
- Element states: `:hover`, `:active`, `:focus`, `:focus-visible`,
  `:target` restyles; cursor shapes; Tab focus navigation with Chromium's
  focus ring; Enter follows the focused link (ADR 0009).
- Text selection (drag, double and triple click, Shift+click, Ctrl+A),
  highlight, copy to the clipboard and the primary selection.
- `capture-missing`: adds only the requests missing from a fixture.
- Performance baseline per fixture and stage
  ([performance.md](performance.md)).

Details: devlog, 2026-10-02.

## M2: Hacker News — done

Target 2 (news.ycombinator.com).

- Table layout (auto and fixed, separated and collapsing borders),
  `-webkit-center` alignment, quirks-mode line height and table cell
  rules (ADR 0010).
- SVG images (`resvg`): `<img>` and CSS backgrounds, natural sizes and
  CSS default sizing, rendering at device resolution, resource limits
  (ADR 0011).
- Forms: text fields, text areas, buttons, checkboxes, radio buttons,
  drop-down selects, labels; editing; GET/POST submission with the three
  encodings; POST results in history; automation `input.type` and
  `dom.value` (ADR 0013).
- Cookies (RFC 6265bis jar, `SameSite`, Public Suffix List) and `POST`
  requests with `Origin` (ADRs 0012, 0014).
- Exit: geometry 1.0 (all 818 element boxes within 2 px of Chromium),
  logo and vote arrows, search form.

Details: devlog, 2026-10-03 to 2026-10-04.

## M3: Wikipedia — done

Target 3 (Wikipedia "Web browser"); accepted by the owner. Five
workstreams (ADRs 0015 to 0019), then a final pass on the page.

- Floats, clearance and block formatting contexts (ADR 0015).
- Absolute, fixed and sticky positioning; 2D `transform` (ADR 0016).
- Grid layout (ADR 0017).
- `mask-image` and the other mask properties (icons) (ADR 0018).
- Scroll containers: `overflow` scrolling inside elements (ADR 0019).
- Responsive images (`srcset`, `sizes`, `<picture>`) (ADR 0011 update).
- Final pass: flex container min/max sizes and baselines, `<video>` and
  `<audio>` elements without playback (ADR 0020), CSS counters, line
  breaking and text measurement.
- Exit: geometry 0.9978 (4,052 element boxes), pixels 0.9936.

`@font-face` came in M4 (ADR 0022), `@import` in ADR 0193.

Details: devlog, 2026-10-04 to 2026-10-08.

## After M3: shared tools, robustness, maintenance — done

- Review worktree: `tools/review-tree.sh` (`just review-tree`), a
  persistent worktree with its own target directory.
- Chromium probe: `swbtools probe` runs case files (HTML documents and
  what to read: boxes, line rectangles, computed values, script values)
  in Chromium with the test settings, and optionally in swb. It
  replaces ad hoc measurement scripts.
- Hostile-page set: `swbtools hostile` (`just hostile`) generates the
  hostile pages behind the limits in ADRs 0007, 0010, 0011 and 0015 to
  0019, runs swb on each with a time and memory limit, and fails on a
  panic, a timeout or too much memory.
- Generated content size limit: 1 MiB per box tree.
- M3 maintenance review; `just snapshot` showed no change.

Details: devlog, 2026-10-08.

## M4: Ars Technica — done

Target 4 (arstechnica.com), JavaScript off; accepted. Baseline on
2026-10-08: geometry 0.0531, pixels 0.7841 (1,943 elements).

- `aspect-ratio` for non-replaced boxes; `:host` selectors that match
  nothing; `sizes="auto"` for lazy images.
- Web fonts (ADR 0022): `@font-face` with WOFF, WOFF2, TrueType and
  OpenType (`wuff` plus swb's own decompressors and limits),
  `unicode-range`, variable fonts, synthetic bold and italic,
  `font-variation-settings`, `font-feature-settings`, the metric
  descriptors and `src: local()`.
- Inline SVG painted by swb itself (ADR 0023): shapes, paths, fill and
  stroke, `clipPath`, `defs`, `use`, `shape-rendering`, the box dump and
  hit testing as Chromium reports them. Nested `svg` was left for later.
- A raster cost model for dense paths, clips and SVG images, so that
  hostile paths are rejected in about 0.05 s (ADR 0023, part 3).
- Final pass: static position of absolute flex children, rounded
  overflow clips (also for circular thumbnails), averaging of images
  drawn at less than half size (ADR 0024).
- Exit: geometry 1.0000, pixels 0.9992 (1,093 element boxes within 2 px).

Details: devlog, 2026-10-08 to 2026-10-09.

## M5: BBC — done

Target 5 (www.bbc.com), JavaScript off; accepted. Baseline after M4:
geometry 0.8786, pixels 0.9985.

- `compare --full-page` and `compare --click` (tools).
- `<details>` and `<summary>`: the closed content box is laid out but
  not drawn, hit tested or selected; click, Enter and Space toggle it.
- `display: grid` and `inline-grid` on `<button>`; `scrollbar-width`.
- Glyph masks filled at four times the size and averaged down (1/16 px
  edges, ADR 0006 update); images scaled into the pixel-snapped
  rectangle.
- Exit: geometry 1.0000, pixels 0.9987 (2,745 element boxes; full page
  0.9987). Not done: the `name` attribute of `details`, the `toggle`
  event (in the backlog).

Details: devlog, 2026-10-09.

## M6: JavaScript — preparation — done

Preparation for the JavaScript engine (ADRs 0025 and 0026); no target
page.

- Study: five memos on existing engines
  ([js-study/README.md](js-study/README.md)); the sources are in
  `docs/credits.md`.
- Design: ADR 0026 (crates `js-text`, `js-regexp`, `js-syntax`, `js`; AST
  front end; register machine; mark-and-sweep over arenas with
  generational handles and handle scopes).
- Spike on the branch `js-spike` in six sessions: lexer, parser subset
  with scope analysis, heap and GC, compiler and interpreter core,
  exceptions and limits, tools (the `swb-js` shell, `just test262`,
  `just jsdiff`, `just jsbench`).
- Exit: [js-spike-report.md](js-spike-report.md). The design held; the
  spike's choices are in ADR 0026 section 14; the branch merged into
  `main`. Lexer 125 MB/s on the 60 BBC scripts; GC pause 16 ms for one
  million small objects; about 290 + 210 scripts equal to Node 22, also
  in GC stress mode.

Details: devlog, 2026-10-09.

## M7: JavaScript language core — done

ECMA-262 2025 with Annex B, without `Intl`; no target page yet (design:
ADR 0026). Each area passes at least 95 % of its test262 tests in scope.

- Full syntax with all early errors and scope analysis, including
  modules (parse only): all 60 BBC and 24 Ars Technica scripts parse.
- Fundamental objects, language semantics (classes, destructuring,
  generators, `eval`, `with`, mapped `arguments`), numbers (exact
  conversions), strings, `JSON`, arrays, `Map`, `Set`, iterator helpers.
- Generators, `Promise`, `async` functions and generators.
- Regular expressions in `js-regexp` (own engine, ADR 0026 section 10);
  `Proxy`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry`;
  `BigInt`; `ArrayBuffer`, typed arrays, `DataView`.
- `Date` with a time zone library (ADR 0027).
- Performance: inline caches, a global cache, shape caches for object
  literals, native callbacks without re-entry, one-byte source text,
  elision of temporal-dead-zone checks. 2.05 times `node --jitless` over
  107 programs (3.4 times at the start).
- Module loading was postponed (no target used it); it came in M10
  (ADR 0034). Lazy function compilation came later (ADR 0054).
- Exit (2026-10-22): test262 subset 40,286 pass, 43 fail, the same in
  GC stress mode; parse-only 42,240. Seven groups of 13 to 38 tests
  are below 95 %, each with one or two failures that the backlog lists.

Details: devlog, 2026-10-09 to 2026-10-22.

## M8: JavaScript in the browser — done

Engine integration (ADR 0028) for Hacker News (target 2), Wikipedia
without its video player (target 3) and a Craigslist posting (target 6),
with JavaScript on; targets accepted. JavaScript stays off by default
(ADR 0025). Stack Overflow was dropped (Cloudflare answers headless
Chromium and swb with a challenge page).

- Survey of the targets' scripts and Web APIs (`capture --js`,
  `js-survey`, [js-survey.md](js-survey.md)); fixtures with JavaScript
  on in `fixtures/js/`, local only.
- Design: crates `web` (bindings, event loop, script processing) and
  `webidl` (binding glue generated from WebIDL); one runtime per
  document; HTML event loop with 5 s per task (ADR 0028).
- The JavaScript setting and the scripting flag; DOM core, events, input
  events; resumable parser; scripts in the parser; style and layout
  queries from scripts; window and document APIs; observers; forms;
  `fetch`, XHR, CORS check, cookies and storage (ADR 0028).
- Global allocator jemalloc (ADR 0029); Chrome's user-agent string with
  swb's token at the end (ADR 0030).
- `filter`, `clip-path` basic shapes, `contentEditable` (no editing),
  DOMMatrix, `alert`, `confirm`, `prompt` dismissed.
- Exit: Wikipedia geometry 0.9991, pixels 0.9967, `load` at 0.285 s
  (budget 0.7 s); Hacker News 1.0000 / 0.9986; Craigslist 0.9804 /
  0.9976, `load` 3.32 s (budget 3.65 s on the legacy path; the favorites
  item waited for frames, M9). Integration tests drive each item of the
  works lists.

Details: devlog, 2026-10-22 to 2026-11-01. Works list: [milestone
records](milestone-records.md#m8).

## M9: Ars Technica and BBC with JavaScript, frames — done

Targets 4 and 5 with JavaScript on (accepted); frames also with
JavaScript off; Craigslist favorites through its storage frame.

- Small DOM gaps (`ShadowRoot` object, `Attr` names), `document.write`
  during the parse, minimal `Intl` (ADR 0027 update).
- Lazy loading of images (ADR 0032); `backdrop-filter` (ADR 0033).
- CSSOM sheets and rules (styled-components); module scripts without
  imports; `MessageChannel` and `MessagePort`.
- Frames (ADR 0031): frame tree, loading and rendering, input in frames,
  `WindowProxy` and same-origin realms, one runtime per origin,
  cross-origin `Window` and `Location`, `postMessage`, storage keys and
  `storage` events across frames.
- `NodeIterator`, `NodeFilter`, `createNodeIterator`; BBC's consent
  dialog renders in its cross-origin frame and its buttons close it.
- Click on nested interactive elements follows Chromium's rule (ADR 0028
  "Nested activation").
- Exit: Ars Technica geometry 0.9956, pixels 0.9891 to 0.9901; BBC
  1.0000 / 0.9977, `load` 0.37 s, hydrated 3.2 s (budget 4.60 s);
  Craigslist 1.0000 / 0.9992. `document.open` on frames is not done
  (backlog).

Details: devlog, 2026-11-01 to 2026-11-07. Works list: [milestone
records](milestone-records.md#m9).

## M10: GitHub (github.com/senko/swb) — done

Target 7 (front page of the repository, logged out) with JavaScript on
and off; status `done`, not accepted. Start: JS off geometry 0.1576,
pixels 0.9344; JS on 0.1425 / 0.9167.

- Cascade layers (`@layer`); flex min-content sizes of row containers.
- ES modules with import maps, `import()`, `import.meta` (ADR 0034).
- Custom elements (ADR 0035), shadow DOM with the flat tree, style
  scoping and constructable style sheets (ADR 0036).
- `popover`, `dialog` and the top layer with modal inertness (ADR 0037).
- Container queries, `@property`, `color-mix()`, `field-sizing`,
  `content-visibility` (ADR 0038).
- `TreeWalker`, live `Range` and `Selection` with the contents
  operations and range geometry (ADR 0039).
- Only parser-inserted `link` sheets block rendering, as in Chromium.
- Exit: JS off geometry 1.0000, pixels 0.9980; JS on 1.0000 / 0.9975;
  `load` 0.60 s, final DOM 1.20 s (budget 1.514 s). Three integration
  tests compare the first view, the interactions, the Tab order and the
  navigations with Chromium's records. CSS anchor positioning is not
  done (backlog).

Details: devlog, 2026-11-07 to 2026-11-15. Works list: [milestone
records](milestone-records.md#m10).

## M11: Interaction performance — done

No new target. Input in the GUI becomes fast on GitHub and Ars Technica
with JavaScript on; rendering must not change.

- Measurement tools: `--bench` interaction stages, the GUI frame log,
  `swbtools gui-latency` (XTest on a private Xvfb display).
- Frame scheduling and composition in the GUI (ADR 0040): pointer moves
  coalesce, no redraw when nothing changed, the page draws straight into
  the frame buffer, composition by runs.
- Cheaper style comparison; restyle of the elements that a state or a
  DOM change affects (ADRs 0041 and 0042), with oracle tests.
- Exit (2026-11-17): GitHub pointer move p90 36 ms (limit 100), wheel
  p90 19 ms (50); Ars Technica idle CPU 1.8 % (5 %), move p90 52 ms
  (50); hover change with render GitHub 17.6 ms (20), Ars Technica
  14.6 ms (15), Wikipedia 2.6 ms (8). JS-off snapshot identical.
  Incremental layout, a raster cache for scrolling and image decoding
  off the page thread stay in the backlog.

Details: devlog, 2026-11-15 to 2026-11-17.

## M12: OpenStreetMap (Zagreb, Ban Jelačić Square) — done

Target 8 (map of Zagreb's central square, logged out) with JavaScript on
and off; status `done`. The vector maps need WebGL and are not in M12.
Start: JS on geometry 0.3973, pixels 0.4631 (the page stops at
`new Worker`).

- Diagnosis and tools: `capture --js --steps` records the load and 60
  step groups in one live visit ([osm-diagnosis.md](osm-diagnosis.md)).
- `Attr` as a `Node`, `ImageData`, a `Worker` stand-in, `getContext`
  returning null for WebGL, GIF without a color table, scroll of text
  fields after a script sets the value.
- Mouse events after a layout change under a still pointer; SVG `<use>`
  of a `<symbol>`; `z-index` of flex and grid items; `appearance`;
  network completions after a frame in virtual time.
- `mix-blend-mode`, rounded borders with unequal sides, floats with
  negative margins, the `resize` handle (ADR 0043).
- Exit: JS off geometry 1.0000, pixels 0.9993; JS on pixels 0.9982;
  `load` 0.20 s (budget 0.40 s); map drag to frame p90 11 to 13 ms. The
  exit test `crates/automation/tests/osm_zagreb.rs` compares 60 step
  groups with Chromium; one departure is left (the "+" glyph of an icon
  font).

Details: devlog, 2026-11-17 to 2026-11-19. Works list: [milestone
records](milestone-records.md#m12).

## M13: CSS transitions and animations (videojs.org) — done

The first of three milestones for the front page of videojs.org (target
9, with JavaScript on and off): the page without playback. Target 9 was
accepted on 2026-12-03 (after M15); M13 ended on 2026-11-24.

- Diagnosis `docs/videojs-diagnosis.md`, the fixtures `fixtures/pages/videojs`
  (JS off, committed) and `fixtures/js/videojs` (JS on, local), and Chromium probe files for
  animations and transitions (`animations: true` in the probe tool).
- The model of CSS animations and transitions (Web Animations timing
  model in `style`, animated values in the cascade, events,
  `Animation` and `CSSTransition` objects, `getAnimations()`), ADR 0044.
- Static CSS of the page: `translate`, `rotate`, `scale`; drawn
  `box-shadow`, `text-shadow`; `-webkit-text-stroke`; `corner-shape`;
  `text-wrap: balance` and `pretty`; `background-clip: text`; wide
  colors (`oklch()` and others keep their space); font variants (ADR
  0045, ADR 0046).
- Cheap frames: paint-only frames, damage rectangles with a bit-exact
  region raster, a raster cache, composited layers for running
  `transform` and `opacity` animations (ADR 0044 sections 17 to 19).
- Exit: `crates/automation/tests/videojs.rs` compares values, events,
  console and pixels with Chromium's replay (83 groups; the departures
  are media, PostHog's bot warning, theme swatches, `scrollbar-color`).
  GUI budgets met (`docs/performance.md`, "M13 exit"): frame p90 8.7 ms,
  60 frames per second, idle CPU 0 %, 12 % with the marquee in view,
  `load` 0.18 s. JS off geometry 1.0000, pixels 0.9999.

Details: devlog, 2026-11-20 to 2026-11-24. Works list: [milestone
records](milestone-records.md#m13).

## M14: Media playback — done

`<video>` and `<audio>` play through FFmpeg and PipeWire. No target page
of its own: videojs.org needs Media Source Extensions (M15). The works
list was confirmed on 2026-11-24; M14 ended on 2026-11-27.

- FFmpeg 9.0.2, built from the pinned release with 7 demuxers and 13
  decoders (MP4/MOV, WebM/Matroska, Ogg, MP3, FLAC, WAV, ADTS; H.264,
  VP8, VP9, AAC, MP3, Opus, Vorbis, FLAC, PCM), static, LGPL, no
  network. The Cargo feature `media` is off by default; `just ffmpeg`,
  `just check-media`, a CI job. `swb-media-ffi` is the only crate with
  `unsafe` (ADR 0047).
- The media byte source with `Range` requests, the pipeline (fetch,
  demux and video threads; the audio clock is the master), the media
  element and its API, video frames in paint and in the GUI frame loop,
  audio output through PipeWire with swb's mixer, the default controls.
- Bounds: a process-wide frame budget (2 GiB), a retained-frame budget
  (256 MiB per document), at most 16 open pipelines; hostile media
  (`just hostile-media`, 18 cases).
- Exit: `crates/engine/tests/media_exit.rs`. All 8 works items met;
  departures are the Ogg duration after a seek, `ended` after a seek to
  the end of an audio file, the controls of a `<video>` with an audio
  file, and the CPU of a covered window with a playing video (11.6 %).
  Budgets: `docs/performance.md`, "M14 exit: media budgets" (1080p 30
  fps without dropped frames, sync 17.0 ms against 33.3 ms).
- Not in M14: `playbackRate` other than 1, AV1, native HLS,
  picture-in-picture.

Details: devlog, 2026-11-24 to 2026-11-27. Works list: [milestone
records](milestone-records.md#m14).

## M15: The videojs.org player — done

The hero player of videojs.org plays its HLS stream through hls.js over
Media Source Extensions (target 9, accepted 2026-12-03 after the owner's
try on the live site).

- Diagnosis `docs/player-diagnosis.md`; fixture `videojs-player` (one
  visit with the whole stream, local); test streams
  `fixtures/media/mse/`; swb's slow replay (`replay --slow`).
- Media Source Extensions (ADR 0048): swb reads the ISO BMFF byte
  stream itself and FFmpeg only decodes; track buffers with Chromium's
  quota (150 MiB video, about 10.4 MiB audio) and GOP eviction;
  rendition switches and `endOfStream`; limits on events and queues.
- WebVTT and text tracks (`TextTrack`, cues, `activeCues`, events),
  the thumbnail track of the timeline.
- The Fullscreen API and the GUI window going fullscreen (ADR 0037
  update); the player's 17 keys and digits, the 2.0 s auto-hide, the
  buffering spinner.
- Hostile MSE, VTT and fullscreen cases (24 new in the hostile set).
- Exit: `crates/automation/tests/m15_exit.rs`. Items 1, 3, 4, 6, 12
  met; 2, 5, 7, 11 met with departures. Missed (backlog, "Media and
  memory"): item 8 (25 to 35 dropped frames while the quality menu opens
  and closes), item 9 (sound 74 to 118 ms ahead of the picture, limit
  41.7 ms), item 10 (the 2160p peak +634 to +646 MiB, limit 600).
  The cause of the misses is the main thread at 98 % (step 7c fixed two
  paint costs; the rest is backlog). Score: videojs JS on geometry
  0.9300, pixels 0.9986 (the 9 missing elements are the
  picture-in-picture button).
- Later: native HLS, WebM and AV1 in MSE (backlog).

Details: devlog, 2026-11-30 to 2026-12-03. Works list: [milestone
records](milestone-records.md#m15).

## M16: Live audio streams (1.fm) — done

The station page https://www.1.fm/station/chilloutlounge (target 10)
plays a live MP3 stream without stutter. Owner listened in the GUI on
2026-12-04.

- Cause of the stutter: the demux thread read the server's burst (33 s
  of audio in 0.7 s) into its audio backlog and then waited at the live
  edge for 64 KiB blocks, so nothing refilled the 1 s sample ring.
- Fixes (ADR 0047 "What holds now (M16)"): the audio backlog of a
  pipeline without video is bounded by time (2 s); the byte source hands
  out the bytes of a block as they arrive; a stream that waits is not an
  error (`waiting`, then `stalled` after 1.1 s; a reset is a wait; close
  gives `durationchange` and `ended`); the element on live streams
  (`duration` `Infinity`, `seekable`, `buffered`); Icecast and Shoutcast
  forms; 8 hostile live cases.
- `width: fit-content`, `min-content`, `max-content` on a block in
  normal flow (a layout bug that the page showed).
- Tools: `swbtools live-record`, `live-serve`, `live-cases` (61 cases),
  `audio-gaps`; `swb --replay-route`; offline switches for Chromium on
  replays (`docs/testing.md`).
- Exit: `crates/automation/tests/m16_exit.rs`. Items 1, 3, 5, 8 met;
  2, 4, 6, 7, 9 met with departures. `playing` after 238 ms with the
  burst (limit 315), 1,024 ms without (1,920); 0 gaps in three 10-minute
  GUI runs; 0.33 % of a core over 30 minutes (Chromium 1.28 %). Known
  miss: no `WebSocket` for pages, so the page's "now playing" data does
  not load and its Socket.IO client logs a timeout (backlog; fixed in M27
  step 2, ADR 0072).

Details: devlog, 2026-12-03 to 2026-12-04. Works list: [milestone
records](milestone-records.md#m16).

## M17: The clock (senko.net/clock) — done

The owner's clock page (target 11): an SVG clock in a shadow root,
animated with SMIL. Accepted 2026-12-07.

- SVG `<text>` in inline SVG (position, anchor, baseline, fill, stroke,
  transforms) and stroke dashes with an odd count (ADR 0050).
- SMIL: `<animate>`, `<set>`, `<animateTransform>` with `from`, `to`,
  `by`, `values`, `begin`, `dur`, `end`, `repeatCount`, `repeatDur`,
  `fill`, `calcMode` `linear` and `discrete`; numbers, lengths, colors,
  transforms, lists, path data; timeline control for tests (ADR 0049).
  Not done: syncbase and event `begin`, `animateMotion`, `paced` and
  `spline`, the `SVGAnimationElement` methods (backlog).
- A frame of the clock restyles 18 elements and damages only the clock
  (region rasters skip paths outside the damage).
- Survey of 2026-12-04 (it chose the order M17 to M21): swb's
  interpreter takes about twice the time of V8 without JIT; the games
  need no interpreter tuning (owner, ground rules).
- Exit: `crates/engine/tests/m17_exit.rs`; 44 clock probe cases equal
  Chromium's; 282 of 311 `smil.json` cases and 91 of 96 `smil-3b.json`
  cases equal. JS on geometry 1.0000, pixels 0.9996; JS off 1.0000,
  0.9999. In the GUI 60 frames per second at 5.3 to 5.8 % of a core
  (Chromium 6.0 to 6.4 %).

Details: devlog, 2026-12-04 to 2026-12-07. Works list: [milestone
records](milestone-records.md#m17).

## M18: The racing game (iso3200.net/super-on-and-off-road) — done

Start a race on the Dust Bowl track and drive (target 12). Accepted
2026-12-08. The game is included with its author's permission
(`THIRD_PARTY_NOTICES.md`); it runs silent (no Web Audio).

- Canvas 2D (ADR 0051): the new crate `swb-canvas` (bitmap, state stack,
  `fillRect`, 26 composite operations, `getImageData` and `putImageData`,
  `drawImage`, paths, `clip`, gradients, `fillText`, `toDataURL`),
  Chromium's coverage of fractional edges fitted to probe answers.
- CSS `image-rendering: pixelated` and `crisp-edges`; `document.fonts`
  and `FontFace` for the canvas font.
- The GUI loop: repaint of the canvas box without layout; held keys,
  `KeyboardEvent.repeat`, `blur` and `focus` at the window.
- Hostile canvas cases (29: huge canvases, millions of draws).
- Exit: `crates/engine/tests/m18_exit.rs`. No item missed; 1 to 6 and 8
  met with departures (curve edges, system fonts); item 9 met with an
  open point (the console of the other targets is not compared with
  Chromium's). In the GUI 40 frames per second in a race (Chromium 60),
  96 % of a core; 77 % of the main thread is the game's script. State
  equals Chromium's in all 54 `race-game.json` cases.

Details: devlog, 2026-12-07 to 2026-12-08. Works list: [milestone
records](milestone-records.md#m18).

## M19: The strategy game (senko.net/vibecode-bench/2026/rts-opus-5.5.html) — done

Start the owner's game and build a few buildings and units (target 13).
Accepted 2026-12-09.

- Canvas 2D strokes with swb's own stroker (joins, caps, dashes,
  hairlines; ADR 0052) and the rest of the canvas API that the game uses.
- CSS `radial-gradient()` and `repeating-radial-gradient()`; `ch` and
  `ex` from the element's font (ADR 0053); the translucent shadow.
- Input: middle and right mouse buttons reach the page; F5 and Ctrl+R
  go to the page first; page cursors without a pointer move; the focus
  fix-up and function keys; virtual time advances inside a task.
- The long-task limit (5 s) no longer stops animation frame callbacks
  of the terrain phase; the owner kept the limit (ground rules).
- A cache of filter results in the raster (box shadows) and an integer
  source-over blend (ADR 0045 amendment).
- Exit: `crates/engine/tests/m19_exit.rs`. Items 1 to 6 and 8 met with
  departures; 7 met by the GUI runs. All 223 game states of
  `rts-game.json` equal Chromium's. JS off geometry 1.0000, pixels
  0.9997. In the GUI 28.8 frames per second in play (Chromium 60); the
  first frame after a map change takes 4.1 s in the default window.

Details: devlog, 2026-12-08 to 2026-12-09. Works list: [milestone
records](milestone-records.md#m19).

## M20: The YouTube watch page without playback (youtube.com/watch?v=9RKrSF9d2SE) — done

The page renders and works (target 14, with M21). Accepted 2026-12-16
after the owner's try on the live page.

- `CDATASection` (the ShadyDOM polyfill threw and stopped the app).
- The script heap: function bodies compile at their first call (ADR
  0054), one key index per key list, limits of 512 MiB per runtime and
  1 GiB per page (ADR 0028 amendment). Live data 216 MiB (Chromium 92).
- Images: AVIF (ADR 0055); animated GIF, WebP, APNG (ADR 0056).
- CSS: `-webkit-line-clamp`, `text-overflow: ellipsis`, white-space-only
  text as flex or grid item.
- Replay matches `POST` bodies without time stamps
  (`request_body_ignore`); `navigator.connection`, `deviceMemory`;
  `document.all` with `[[IsHTMLDDA]]`.
- GUI speed: attribute keys for style invalidation under `:has()` (ADR
  0042 amendment); no frames for rotations out of view (ADR 0044
  section 22). The `youtube-session` trace went from 4.4 to 6.2 frames
  per second; idle 3.5 % of a core (Chromium 2.0 %).
- Exit: `crates/automation/tests/m20_exit.rs`. Items 1 to 5, 7 met
  (1, 3, 4 with departures); item 6 met by the owner's try. Heap 369 MiB
  after the load, peak 439 MiB (limit 512). JS off 1.0000 / 0.9951; JS on
  geometry 0.9843, pixels 0.9406.

Details: devlog, 2026-12-10 to 2026-12-16. Works list: [milestone
records](milestone-records.md#m20).

## M21: YouTube playback, the fullscreen fix (youtube.com/watch?v=9RKrSF9d2SE) — done

Playback already worked on the live page after M20; only fullscreen
during playback showed an empty page. Target 14 accepted 2026-12-16.

- Cause: YouTube requests fullscreen for the root element, and swb gave
  the root `position: absolute` and `overflow: hidden`, so `html` was 0
  wide. A root in the top layer now keeps its box; the backdrop rule is
  `:fullscreen:not(:root)::backdrop` (ADR 0037 update).
- No playback fixture and no playback test (owner: a faithful recording
  of YouTube's video traffic is hard to make).
- Exit: `crates/automation/tests/m21_exit.rs`, 4 works items met; the
  hostile set passes.

Details: devlog, 2026-12-16. Works list: [milestone
records](milestone-records.md#m21).

## M22: Workers, `crypto.subtle`, streams (git.kernel.org) — done

Dedicated workers, `crypto.subtle` and streams, so that the Anubis
challenge of https://git.kernel.org/ solves itself (target 15).
Accepted 2026-12-20.

- Dedicated workers on their own threads, classic and module, nested,
  with `importScripts`, `fetch`, `XMLHttpRequest`, Blob URLs, their own
  time limits and memory limits; the stand-in of M12 is gone; virtual
  time runs the page and its workers in page-time order (ADR 0057).
- `isSecureContext`; `crypto.subtle` with `digest`, `importKey('raw')`,
  HMAC, AES-CTR, AES-CBC, AES-GCM (ADR 0059). The challenge takes 1.9 s
  (105 s with SHA-256 in JavaScript).
- Streams: `ReadableStream`, `WritableStream`, `TransformStream`,
  `pipeTo`, `pipeThrough`, `tee`, async iteration, `TextDecoderStream`,
  `TextEncoderStream`, `Request.body`, `Response.body`, `Blob.stream()`;
  `fetch()` bodies arrive in parts with back pressure and cancel (ADR
  0058).
- The outline follows `border-radius`. `just wpt` runs a subset of the
  web platform tests (4,634 pass; 437 before).
- Not in M22: the rest of `crypto.subtle`, `SharedWorker`, service
  workers, `SharedArrayBuffer`, `OffscreenCanvas`, WebAssembly, byte
  streams, streams as request bodies.
- Exit: `crates/automation/tests/m22_exit.rs`. Items 1 to 8 met (2, 4,
  5, 6 with departures); item 9 met by the owner's try (git.kernel.org,
  YouTube playback, videojs.org live). Hostile set 845 cases, 68 new:
  811 ok, 1 known failure (`nest-div-100000`), 33 media cases skipped
  without media.
  The survey of step 1 (hash rates, the APIs that the targets call) is
  in [milestone records](milestone-records.md#m22), "M22 step 1: the
  survey".

Details: devlog, 2026-12-16 to 2026-12-20. Works list: [milestone
records](milestone-records.md#m22).

## M23: WebGL2 (the voxel game) — done

WebGL 2 in builds with the feature `webgl`, so that the owner's voxel
game "Sunvale" runs (target 16). Accepted 2026-12-24.

- The GPU process (`swb --gpu-process`, ADR 0060): the system's OpenGL
  ES 3.0 driver through EGL, loaded at run time; no code for a specific
  GPU or vendor. The browser checks every call by WebGL 2 and OpenGL ES
  3.0.6 and sends command records; the process checks them again
  against the driver. Memory and time limits, context loss and restore,
  a crashed or hung process restarts; 10 WebGL hostile cases.
- swb's own GLSL ES 3.00 checker (`swb-glsl`, ADR 0061): compile and
  link statuses, logs and reflection as Chromium's, with listed
  departures; on the Khronos GLSL
  ES 3.00 tests 762 of 769 compile and 430 of 434 link statuses.
- The WebGL 2 calls of the page and the rest of the core API: buffers,
  vertex arrays, textures (arrays, 3D, depth and compare, immutable
  storage, uploads from views, canvases, `ImageData` and images),
  framebuffers, renderbuffers, blits, samplers, queries and sync
  objects, `readPixels`, `drawImage` and `toDataURL` of a WebGL canvas.
- Pointer lock, headless and in the GUI (ADR 0062), and left and right
  modifier keys.
- Fast paths for canvas images in the raster: the game in the GUI on the
  NVIDIA GPU at 49.7 frames per second at 1280 x 720 (36.1 before); the
  start takes 2.55 s.
- WebGL is off in the default build (owner); `just build-full` and `just
  run-full` build with every optional feature (`media` and `webgl`).
- Not in M23: Web Audio; WebGL 1 contexts and GLSL ES 1.00; uniform
  blocks and transform feedback; extensions; `OffscreenCanvas` and
  WebGL in workers; WebGPU and WebXR.
- Exit: `crates/automation/tests/m23_exit.rs`. Items 1 to 8 met (2 and 4
  with departures); item 9 met by the owner's try in the GUI (it works;
  median 31 frames per second at 1280 x 860). Hostile set 859 cases: 814
  ok, 1 known failure (`nest-div-100000`), 43 skipped (media and WebGL;
  the WebGL cases run in `just check-webgl`).
  The surveys of steps 1 and 2 are in [milestone
  records](milestone-records.md#m23), "M23 step 1: results" and "M23
  step 2: results".

Details: devlog, 2026-12-20 to 2026-12-24. Works list: [milestone
records](milestone-records.md#m23).

## M24: Page zoom — done

Page zoom in the GUI as in Chromium and Firefox: Ctrl+Plus, Ctrl+Minus,
Ctrl+0 and Ctrl + wheel make the whole page larger or smaller, and the
page lays out again for its new width. No new target page. The owner
tried it on 2026-12-26: "all looks fine".

- The zoom in the engine (ADR 0063, `engine/src/page/zoom.rs`):
  Chromium's 17 steps from 25 to 500 %; the page scale is the desktop's
  scale times the zoom, in `f32`; the CSS viewport is the window times
  `1 / Z`; `devicePixelRatio`, `innerWidth`, `resize`, `matchMedia` and
  the `srcset` choice as in Chromium; one zoom per host while swb runs
  (not on disk); the document's scroll offset in whole device px; a zoom
  during a load goes to the new host once its response head has arrived.
- Layout at the device scale: line heights, border widths and text
  shaping in device px and 1/64 device px, as Chromium, also at a
  desktop scale other than 1. At scale 1 the output did not change
  (`just snapshot` equal).
- The GUI: the keys (also on the numpad), Ctrl + wheel (one step per
  notch), the percent button at the right end of the address bar (a
  click resets to 100 %), the toolbar at the desktop's scale.
- Scores (works item 6): every mean of the scale effect is within -0.01
  except the page mean at 110 % (-0.015, Wikipedia). The rest are
  margins and paddings in layout units (rule B, not built by the owner's
  decision) and fixtures without Chromium's `srcset` candidates.
- From a zoom key to the first frame (item 7): Wikipedia 46 ms, GitHub
  84 ms, YouTube 570 ms (the page's own `resize` handlers; backlog).
- The hostile set at 25 and 500 % in the three builds and `gui-zoom
  --robust`: no panic, no hang.
- Not in M24: zoom of the text only; pinch zoom; a default zoom and a
  zoom menu; zooms saved on disk; zoom in headless runs.
- Exit: `crates/automation/tests/m24_exit.rs`. Items 1, 3, 4 and 9 met;
  2, 5 and 8 met with listed departures; 6 met with the owner's decision
  on rule B; 7 partly met (YouTube, backlog).

Details: devlog, 2026-12-24 to 2026-12-26. Works list and step results:
[milestone records](milestone-records.md#m24).

## M25 to M29: features from the swb-macos fork

The fork swb-macos (Emanuel Blagonic, see
[CONTRIBUTORS.md](../CONTRIBUTORS.md)) ported swb to macOS and added
many features in shared code. The owner chose to take the shared-code
features in five milestones (2026-12-26). No new target pages. Rules for
the five milestones:

- The code comes from the fork's commit
  `71049cec3e36f46e1d2f7dd7412c94b52e249ce0`, for its provenance, and is
  adapted to swb: the code conventions, the structure of main (M24
  changed files that the fork changed too), the tests and the docs. The
  fork's later commits are not used. The commit message of each step
  names the fork's files that it uses.
- The fork's expected values are Chrome 159's on macOS, most of them
  written down by hand. Each feature gets probe cases in `tools/probes/`
  with Chromium 148's output (three equal runs), and swb's tests compare
  with that output. Where Chromium 148 differs from the fork's code,
  Chromium 148 is right; a difference that stays is a departure with
  its reason.
- Behaviour that the fork turns on only on macOS
  (`cfg!(target_os = "macos")` in shared code) is turned on for all
  platforms or left out. Not taken: the platform constants as such
  (a later port gets a runtime platform setting instead).
- New hostile cases for each new interface that a page can drive.
- Each step is committed after its review and the full checks. The
  owner reviews each milestone at its end; decisions inside a step
  follow the orchestrator's recommendation and are listed for that
  review in the devlog.
- Exit of each milestone: every feature's probe cases match Chromium
  148 or are listed departures; no score of the page fixtures
  (`fixtures/scores.json`) or of the JavaScript fixtures
  (`out/js-scores.json`) is lower than at the milestone's base; the
  hostile set passes; the checks pass. An exit test
  `crates/automation/tests/mNN_exit.rs` records the verdicts, as in M24.

Not planned (owner, 2026-12-26): the HTTP cache and `<link
rel=preload>`, Subresource Integrity and CORS for `crossorigin`
resources, IndexedDB, WebAssembly, `Intl` for 77 languages (ICU4X),
`window.opener` and messages between tabs, the script limits of a
window, tabs and the other parts of the fork's browser UI, the macOS
port itself (Core Text, Core Audio, the window, WebGL on CGL), the
fork's WebGL features, and the drawn form controls of macOS.

## M25: small features from the fork — done

The small features of the fork, and behaviour that the fork turns on
only for macOS, on all platforms. The owner accepted M25 on 2026-12-27.

- Network (ADR 0064): `Referer` with the referrer policies, the
  `Sec-Fetch-*` headers and `Upgrade-Insecure-Requests`; a top-level
  document follows `<meta http-equiv=refresh>` and the `Refresh` header;
  the certificate store loads at the first HTTPS request.
- Fetch and Blob (ADR 0065): synchronous `XMLHttpRequest` in a window;
  `blob:` URLs for images, scripts, modules, style sheets and fonts; the
  blob images that nothing names are freed.
- Script interfaces: all methods of `console`, `CompressionStream` and
  `DecompressionStream`, `navigator.getGamepads()`, Resource Timing with
  `PerformanceObserver` (ADR 0066), the `stack` of a `DOMException`,
  observers of the elements of other documents; a short path of the
  interpreter for element reads and writes.
- Style and images (ADR 0067): rules filed under their rarest class, the
  initial values of 103 properties that swb does not parse in
  `getComputedStyle`, Exif orientation, conic gradients, radial and conic
  masks, the clip of `<img>` by rounded corners, `text-align` in static
  positions.
- Raster (ADR 0068): the composite and the image fast paths on up to 6
  threads; image bands stay off. Media: the paused-video fix.
- Exit: `crates/automation/tests/m25_exit.rs`. Items 4, 6, 7 and 8 met;
  1, 2, 3 and 5 met with listed departures. The page fixtures at least
  at the base; js-senko-rts pixels 0.7505 to 0.9981; the hostile set
  passes with the known failure `nest-div-100000`.
- The M25 review (2026-12-27): a page that sets a property of the
  initial-value table reads the initial value, not the set value as in
  Chromium. The owner accepted the recommendation to give the set value
  too (M26 step 1).

Details: devlog, 2026-12-26 to 2026-12-27. Works list and step results:
[milestone records](milestone-records.md#m25).

## M26: DOM members, XML, the 2D canvas — done

DOM members, XML documents, XPath and the rest of the 2D canvas from the
fork. The owner accepted M26 on 2026-12-28.

- Style and members: `getComputedStyle` gives the keyword values that a
  page sets on the properties of the initial-value table; the obsolete
  reflected members and `ARIAMixin`.
- XML (ADR 0069) and XPath (ADR 0070): XML documents, `XMLSerializer`,
  an XML parser for `DOMParser` and `responseXML`; `document.evaluate()`
  and XPath 1.0.
- Fonts and forms: `FontFace` and `FontFaceSet` for scripts; customized
  built-in elements, `ElementInternals` and `:state()`;
  `valueAsNumber`, `stepUp()`, `command` and `commandfor`.
- Shadow roots and the view: `setHTMLUnsafe()`, `getHTML()`,
  `checkVisibility()`, the caret positions from points, the members of
  `Document`.
- 2D canvas (ADR 0071): text metrics and drawing styles, `Path2D`,
  patterns, shadows, `filter`, `toBlob()`, JPEG and WebP exports,
  `ImageBitmap`, `OffscreenCanvas` in windows and workers, SVG images.
- Exit: `crates/automation/tests/m26_exit.rs`. Items 2 and 10 met, the
  others met with listed departures. The page fixtures equal the base;
  the JavaScript fixtures equal or higher; the hostile set passes with
  the known failure `nest-div-100000`.
- The M26 review (2026-12-28): the owner accepted the five decisions of
  the devlog entry "M26 exit test; M26 done" as recommended: the canvas
  departures stay, the fonts of workers and the exit-test helpers are in
  the backlog, only keyword values come through the initial-value
  table, and GitHub's `command` polyfill no longer runs.

Details: devlog, 2026-12-27 to 2026-12-28. Works list and step results:
[milestone records](milestone-records.md#m26).

## M27: editing and sockets — done

Sockets, event streams and editable content from the fork. The owner
accepted M27 on 2026-12-29.

- The probe tool gets a WebSocket server on the Python standard library
  and event streams that answer each request differently.
- Sockets (ADR 0072): `WebSocket` in windows and workers (the handshake
  with the TLS, proxy and cookie rules of the HTTP client; one pump
  thread for all sockets; the fork's limits), `EventSource` and
  `BroadcastChannel` between the documents and workers of a page.
- Editing (ADR 0073): `contenteditable` and `designMode`, the caret,
  typing, deletion, undo and redo with Chromium's events;
  `document.execCommand()` with the `queryCommand*()` methods and Ctrl+B,
  Ctrl+I, Ctrl+U; `Selection.modify()` and the caret keys; `copy`, `cut`
  and `paste` with a `DataTransfer` and a cleaned paste of markup;
  compositions and the input method of the window. The keys of Linux.
- Exit: `crates/automation/tests/m27_exit.rs`. Items 1 and 7 met, the
  others met with listed departures. The page fixtures equal the base;
  the JavaScript fixtures equal or higher but for two that vary at the
  base too; the hostile set passes with the known failure
  `nest-div-100000`. The exit-test helpers of M24 to M27 are shared
  (`crates/engine/tests/common/exit_guards.rs`).
- The M27 review (2026-12-29): the owner accepted the seven decisions of
  the devlog entry "M27 exit test; M27 done" as recommended.

Details: devlog, 2026-12-28 to 2026-12-29. Works list and step results:
[milestone records](milestone-records.md#m27).

## M28: CSS and rendering — done

CSS and rendering features from the fork. The owner accepted M28 on
2026-12-29.

- CSS nesting and its CSSOM (ADR 0074).
- A scroll of the viewport moves the pixels of the last frame and draws
  only what comes into view; the result equals a full raster exactly (ADR
  0075).
- `Element.animate()` and the Web Animations API on the records of the
  CSS animations (ADR 0076).
- The second set of CSS properties (ADR 0077): `aspect-ratio` on form
  controls and on flex and grid containers; the rare records and the
  small properties; `border-image`; 3D transforms; smooth scrolling and
  `scrollend` (the GUI animates the wheel and the keys); scroll snap.
- Exit: `crates/automation/tests/m28_exit.rs`. Items 2, 8 and 10 met, the
  others met with listed departures. The page fixtures equal the base;
  the JavaScript fixtures equal or higher; the hostile set passes with the
  known failure `nest-div-100000`.
- The M28 review (2026-12-29): the owner accepted the seven decisions of
  the devlog entry "M28 exit test; M28 done" as recommended.

Details: devlog, 2026-12-29. Works list and step results:
[milestone records](milestone-records.md#m28).

## M29: multi-column layout (planned)

From the fork: `column-count`, `column-width`, column rules, spanners,
balancing and nested columns, with a cap on the relayouts of nested
balancing and hostile cases.

## Backlog

Open work that no milestone has planned yet, grouped by area. Each item
ends with the milestone step that found it; the devlog entry of that
step has the context. An item moves into a milestone's plan when the
owner picks the milestone. Remove an item when it is done, and add new
findings to the area where they belong.

### Layout

- Static positions (M25 step 4, ADR 0067): a box next to a float of the same
  inline formatting context centers in the whole line, not in the free range
  (Chromium 148: the free range); `direction: rtl` with `text-align: start`
  aligns to the left. Found in the review: an inline-level absolutely
  positioned child on an empty line of a `list-style-position: inside` item
  starts at x 400, Chromium at 411 (after the marker; measured once in the
  review, not in a probe file).

#### Block layout, sizing and quirks

- Layout units for the other lengths under a page scale: margins,
  paddings, insets, `min-*` and `max-*` and gaps are not
  truncated (or rounded) to 1/64 device px as in Chromium; `width` and
  `height` px lengths are (ADR 0063 section 5). Their computed values are
  what `getComputedStyle` shows, so the truncation belongs in layout,
  which reads them in over 100 places without the scale. Effect: up to
  1/64 device px per box; `scroll-wrapped` of `zoom.rs` 3 px at the end at
  90 %, `wikipedia-web-browser` 1.5 px at 13,000 px at scale 2 (its
  geometry at `--scale 2` 0.801 to 0.782 in step 4a). At scale 1 swb does
  not truncate lengths either (10.3 px stays 10.3; Chromium 10.296875).
  (M24 step 4a) Line heights are done at S other than 1 (step 4e). Chromium's
  rule for margins and paddings (probes `mp-x*`): F(L * S) for px and em
  lengths, margin and padding alike, toward zero for negative values
  (step 4f); on Wikipedia it is the whole scale effect at 0.5 to 1.1
  after step 4e. Not built: the owner saw no difference from Chromium in
  the GUI (2026-12-26).
  At scale 1 Chromium rounds line heights too (swb equals it in 41 of
  the 66 `lh-x1` cases; 22.4 px is 22.40625): a change of the scale-1
  snapshot. (M24 step 4d)
- Narrow windows: at 640 CSS px (a 1280 px window at 200 %), both
  browsers at scale 1, the GitHub fixture loses 0.51 of its geometry
  score (0.56 with JavaScript) and the Craigslist posting with JavaScript
  0.19 of its pixel score and 0.89 of its geometry score; not diagnosed.
  (M24 step 1c)
- Size keywords (ADR 0202 made them act in all size properties and containers). What is left: a box with an
  `aspect-ratio` in a grid with a definite height and an `auto` row (Chrome 81 px, swb 70: Chrome lays the grid out more than once), and one in a
  column whose width a `max-width` limits (Chrome gives it the height of the ratio, swb that of the content); a box with `aspect-ratio: 1` and
  `max-height: 20px` around wider content in a flex container that fits its content (Chrome 20 x 20 px, swb as wide as the content); `max-height: min-content` of tables and inline grids that stretch;
  a form field with a percentage width and `min-width: min-content` in a row.
  `justify-self` and `justify-items` on blocks in block layout, which Chrome 159 follows (`justify-self: start` fits the content, `center` moves the
  box); the content sizes of a grid with a definite height, whose items have images with a percentage height (an `auto` row: Chrome gives the width
  for the height of the grid, swb the natural one; a row of 40 px: swb counts with the height of the grid); a row of a table whose cell has a height and a scroll container with
  `height: 100%` in it (Chrome 60 px, swb the 70 px of the contents); size keywords in `min-height` and `max-height` around a percentage height; an
  absolutely positioned item of a grid that `grid-column` places. Also open (older
  items): in quirks mode the body is not stretched to the viewport height
  (Chromium: 584 px in an 800x600 viewport with 8 px margins; swb: the
  content height). (M8 feature 7a2; M4; M3)
- Intrinsic sizes in flex and block layout: the max-content width of a
  column-wrap container with a definite height is the sum of its columns
  (Chromium 100, swb 50); a table item's hypothetical main size in a
  wrapping row is not at least its min-content width, so two tables stay on
  one line where Chromium breaks it (5 `review-table-wrap-*` cases). (M10 feature 2)
- Layout, `aspect-ratio` on boxes that are not replaced: `display: table`
  ignores the ratio; grid items that stretch in the block axis do not pass
  the stretched height as a transferred width contribution to the column
  sizing (Chromium sizes `1fr 2fr` columns with ratio items differently;
  `btn-in-grid-fr` of `aspect-ratio-controls.json`). (M3; flex and grid
  containers grow to their content since M28 step 4, ADR 0077)
- Layout, `aspect-ratio` (M28 step 4, ADR 0077; the departures of
  `crates/engine/tests/aspect_ratio_controls.rs`):
  the least width of a box whose width comes from its height (ADR 0202) differs from Chrome in 71 of
  2,704 cases: wrapping containers that shrink to fit, `max-height` in wrapping rows, `contain: inline-size` (also on
  selects and sliders), a percentage height in an item that is itself a flex container, `justify-self: stretch` on blocks, and
  columns of a grid that Chrome sizes again after it knows the rows (120 px, swb 90). A ratio
  of 1e-9 (a height beyond the length limit): Chromium gives a height of 0 or
  the content height, swb 33,554,432 px; a width from a ratio of 1e-9 and a
  height keeps the content width in Chromium (8 px for a button). `<input
  type=range|color|date>` are text fields in swb (intrinsic widths 129, 50
  and 133 px in Chromium; `color` ignores the ratio; range and date take the
  width from a stretched height); `<input type=file>` is a button in swb and
  follows the ratio in both axes, Chromium keeps its intrinsic width of 303
  px; list boxes (`multiple`, `size`)
  have another intrinsic width (12.91 px); a `select`'s height ignores
  `line-height` in Chromium (19 px, swb 22 px); `input type=image` without an
  image has another alt width and baseline; the baseline of an inline control
  that is smaller than its line (`max-height: 10px`) is 5 px higher in
  Chromium.
- Quirks mode `nowrap`: `<td nowrap width=40>` wraps in swb (the fixed width
  cancels `nowrap`, `hints.rs`); Chromium 148 keeps the text on one line.
  Older than M13. (M13 feature 2a review)
- Layout: with Wikipedia's small text size, boxes 5,700 px down the page are
  2 to 3 px off (the test allows 3 px). (M8 feature 12a)
- `noscript` with JavaScript off: an inline `noscript` with block children
  gets another union box than in Chromium (block-in-inline; Chromium y=42
  h=134, swb y=26 h=150). (M8 feature 2)

#### Flex, grid and tables

- Flexbox, what differs from Chrome 159 after ADR 0200 (random containers, 1 or 2 of 100): space that
  is shared by `space-around`, `space-evenly` and `flex-grow` is not rounded to 1/64 px; the least width of a
  wrapping column container with `wrap-reverse` and `last baseline`; a form field with a percentage width in a column,
  and an SVG image as an item of a wrapping column with a `min-height`; a box with an `aspect-ratio`, a `height` and
  `align-self: flex-start` in a column that is too small (Chrome shrinks it); a table with a percentage height as an
  item; `flex-basis: content` of an SVG image; the items of a flex container that stands in two columns. Buttons
  in vertical writing modes have the wrong size (vertical-lr, two lines: 30.75 x 36 px, Chrome 36 x 30.75).
- Grid: excluding items
  whose size depends on intrinsic tracks from baseline alignment; §12.1
  steps 3 and 4 (a second column pass for items whose width depends on their
  height, such as `height: 100%; aspect-ratio: 1` in an `auto` column: 0 px wide, Chrome 80); `width:
  fit-content(<length>)` (Chrome does not know it); inheritance of
  `justify-items: legacy`; absolutely
  positioned items placed by grid lines; fragmentation; subgrid; masonry; a percentage `min-height` in an item whose
  own `max-height` limits it; a percentage `height` of an image in an item.
  The intrinsic pass resolves a percentage `height` against an indefinite
  size, so `repeat(auto-fill)` rows can get another count there. (M3)
- Grid `subgrid`: `grid-template-rows: subgrid` (and columns) is invalid in
  swb. The sponsors section of videojs.org uses it; its boxes are not among
  the worst matches. The plan (more than 600 lines, track sizing) is in ADR
  0046. (M13 feature 2b)
- Tables: `visibility: collapse`; fragmentation (repeated headers); the
  quirky margins of the first and last children of cells and of the body;
  the body and html fill-viewport quirks; collapsed-border joints
  (horizontal edges always cover the joint; Chromium decides per joint);
  column percentages are ignored only inside cells and flex containers, not
  inside grid items (not compared with Chromium); inset/outset border
  shading; `width: min-content` keywords on inline-blocks. Limits: 10,000
  columns; collapsed grids over 2,000,000 edges (`MAX_EDGES`, all tables of
  a layout pass together) use each box's own borders and paint none; inline
  wrapper boxes only for the 8 innermost inline boxes. (M2)
- Table cell padding: Chromium rounds each padding down to 1/64 px, swb
  keeps the `f32` value (ADR 0010). A table of 755 rows ends 8 px lower
  (git.kernel.org, geometry 0.2455). Probably true for all boxes. Nothing
  is visible. (M22 step 1)

#### Inline layout, floats and positioning

- An inline `li` that contains an inline `ul` with vertical padding:
  Chromium's rects of the outer inline include the inner one's padding
  box, swb's do not (8 boxes of Wikipedia at every scale, scale 1
  included). (M24 step 4d)
- The `@2` snapshot of `senko-rts` lost pixels in step 4e (0.9833 to
  0.9746; geometry 1.0 both). The implementer's explanation (its first
  `p` has a `normal` line of 31 device px in swb and 32 in Chromium, and
  the step moves a text row across a rounding) is not confirmed: a 13 px
  `normal` test page gives 15 CSS px at scales 1 and 2. Next: a probe
  case of a small `normal` line at scale 2. (M24 step 4e)
- Line fit when a line starts inside a text item: swb sums the piece
  widths as `snap_up(end) - snap_up(start)` from the start of the item
  (`shaping.rs`, `snapped_span`); Chromium rounds up the advance of the
  part on the line. The two differ by 0 or 1/64 px, which decides an exact
  fit: in Wikipedia's paragraph "During the course of browsing" at 948 px,
  "typically" moves to the next line in Chromium and stays in swb (5
  boxes). Cases `fit-mid-item-*` of `tools/probes/wikipedia-widths.json`.
  A fix changes the fit tests of `inline/` (about 100 lines) and can move
  multi-line paragraphs in the snapshot. Owner: backlog (2026-12-25).
  (M24 step 4c)
- `vertical-align: super` at a page scale of 0.9 is 1 device px off
  Chromium (`vs` of `z4-lines`; the other scales are equal). The
  JavaScript fixture `wikipedia-web-browser` at 125 %: the body text is 1
  device px higher than Chromium's (pixels -0.054; `z4-leading` gives
  Chromium's baseline in 286 of 288 cases, so the cause is elsewhere).
  (M24 step 4a)
- Inline layout: an inline-block in `<div dir=rtl>` sits at x 10.67 in swb,
  79.33 in Chromium; `::first-line { font-size: 30px }` gives another line
  height; `[atomic]<wbr>[atomic]` in a `nowrap` parent: Chromium breaks at
  `<wbr>`, swb does not. Older than M10 8a. (M10 8a review)
- Inline-block with `overflow`: with `vertical-align: top`, the glyphs of
  the text after it sit 1 px lower than in Chromium. (M13 feature 2c)
- `text-wrap: balance` and `pretty`: fitted on Latin text only; bidi text is
  not measured. The `pretty` trigger (a one-word last line narrower than a
  third of the width) lies between 22 % and 47 % in the data; the exact
  threshold is not measured. (M13 feature 2a)
- Text: `white-space: break-spaces` does not wrap; with `text-align: right |
  center`, trailing `pre-wrap` spaces that fit are left out of the line
  width. (M3)
- Floats: `shape-outside` (also not parsed); right-to-left. Collapsed spaces
  lose their soft wrap opportunity before a float (only an empty span's 0×0
  box differs). A float inside an inline box paints its positioned
  descendants before that box (Chromium: after). An abspos box after a
  float, on an empty line of a block whose position is not known yet,
  ignores the float. Floats inside a positioned inline box with `z-index`
  paint in the container's float phase. Limits: more than 10,000 floats in
  one BFC, or a spent float work budget, put floats and boxes below all
  floats. (M3)
- Positioning: an abspos box directly before inline content that was
  block-level in the source is block-level in the box tree (aligned as in
  block flow; since M25 step 4 one that was inline-level is on the line); abspos children of table rows
  get the static position of an anonymous cell; `unsafe` alignment is
  ignored; block-level `justify-self` and `justify-items` for in-flow blocks
  (Chromium aligns them, which moves static positions); swb accepts
  `fit-content(<length>)` for `width` and `height` (Chromium rejects it);
  `hit_test` allocates the transform ends on each hit test that skips a
  group; grid areas as containing blocks (abspos children of a grid with
  `grid-row`/`grid-column`); abspos boxes inside floats inside positioned
  inline boxes use the next containing block; text selection in transformed,
  stuck sticky and scrolled fixed boxes uses layout positions; rotated,
  skewed and scaled text is a resampled layer (glyph outlines would keep it
  sharp); `transform-box`; `will-change` and
  `contain` as containing blocks for fixed boxes. (M3; the paint order of
  non-positioned opacity groups is in its own item; `z-index` on static flex
  items is in the paint item)
- `details`: Chromium draws the disclosure marker as a triangle, swb as a
  font glyph. An inside marker before a block child of `summary` is on its
  own line in Chromium (on the block's first line in swb; the intrinsic
  width approximates it); right-to-left inside markers are on the left in
  swb. Inside `disc` markers: Chromium starts the text at 22 px (16 px
  font), swb at 9.6 px. The default summary is not focusable. Fragment
  navigation, find and `scrollIntoView` do not open a closed `details`. A
  fixed box in closed content is placed relative to the viewport (Chromium:
  the content box). `columns` on `details` does not apply (the content box
  is a separate block). Hover and active states in content that closes stay
  until the next mouse move. `in_closed_details_content` walks the ancestors
  for each node in focus traversal (O(n · depth)). Two sources decide
  whether content is hidden: the selection reads the `contents_hidden`
  style, focus and activation read the `open` attribute
  (`in_closed_details_content`); they agree today. A `details` with
  `display: list-item` and no `summary` computes its `::marker` style twice,
  and the second overwrites the first (not measured in Chromium) (M5
  maintenance review). (M5 item 2)
- Popover root: its `::backdrop` computes `width` and `height` `auto` in
  swb and the viewport size in Chromium (swb builds no backdrop box for
  the root; the backdrop is transparent, so nothing shows). With
  `html { float: right }` the root's x is 263 in swb and 526 in Chromium:
  the float handling of the root, not the top layer. (M21 step 1)

#### Line clamp and ellipsis

- `direction: rtl` lines do not exist, so a line clamp and `text-overflow`
  cut at the right end. (M20 step 5)
- Legacy horizontal `-webkit-box` lays out as `flex`: no anonymous blocks
  for inline content between items, no `-webkit-box-flex`, `-pack`,
  `-align`, `-direction`, `-ordinal-group` (probe case
  `horizontal-text-and-el`: 4 to 9 px). (M20 step 5)
- Ellipsis details: the "…" in the box of a `<br>` (Chromium's rect of the
  `br` is 16 px wide); `text-overflow: <string>` and the two-value form;
  the end edges of inline boxes that the "…" cuts. (M20 step 5)
- `columns` on a line-clamp box: Chromium 60 px high, swb 40. (M20 step 5)
- `text-overflow` in vertical writing modes differs (probe case
  `te-vertical`); not examined. (M20 step 5)
- A text fragment that the "…" cuts keeps only its glyphs before the cut
  (Chromium's Range rect of it is not measured); selection and copy across
  the "…" are not measured (hidden text is not selectable in swb).
  (M20 step 5)

#### Scrolling, columns and visibility

- Scrolling: `Running.to` of a smooth scroll is not clamped again after a layout change (the
  end is right through `put_offset`; not measured). (M28 step 8)
- Scrolling: wheel-gesture latching; `overscroll-behavior` (smooth scrolling is done, M28
  step 8; snapping is done, M28 step 9, with the items below). (M28 step 8)
- Scrolling: the GUI scrolls 48 px for a wheel notch where Chromium on Linux scrolls 120 px
  (measured with `xwheel` in the window cases of `tools/probes/smooth-scrolling.json`); a
  decision for the owner. (M28 step 8)
- Scrolling: classic scrollbars that take space, `scrollbar-gutter`, dragging the indicators;
  `background-attachment: local`; table cells as scroll containers; keyboard-focusable
  scrollers; element offsets in history; autoscroll while drag-selecting; right-to-left,
  vertical writing modes and the start-edge overflow of reverse flex containers; scrolling of
  pseudo-elements. Absolutely positioned boxes inside a nested clipping box, whose containing
  block is outside it, do not extend the outer scroll range (the walk stops at clipping boxes
  to stay linear). `page.navigate` to a fragment of the current URL loads the document again
  (Chromium navigates within the document). (M3)
- Scroll snap (M28 step 9, ADR 0077 section 13): (1) the choice on both axes at a target between
  positions: Chromium 148 takes another area than swb in the grid case `both-grid` (a target
  between two rows and columns) and in `viewport-x-both` (a viewport of 800 px with areas of
  700 px); the rule for one axis, an axis without an area and an area that is not visible on the
  other axis are measured and equal. (2) A trackpad (winit's `PixelDelta`) should snap to the
  nearest position when its gesture ends (Chromium's pixel wheel; swb treats every wheel as a
  notch and goes on in its direction; the window of macOS does snap after a gesture, ADR 0175
  section 3, not tried by hand). (3) `direction: rtl` containers have no negative offsets
  in swb, so a snap container in `rtl` does not snap. (4) Chromium 148 ignores a wheel notch that
  comes 300 ms after the one that snapped (probe cases `wheel-*` with 300 ms; swb moves again),
  and moves one notch further than the snap position of an area larger than the port
  (`wheel-large-*`). (5) A key that comes while a key moves a snap container restarts the
  animation in Chromium, with a `scrollend` for the one it replaced; swb goes on with one.
  (6) The wheel without animation (the automation default) adds the notches of a gesture (520 ms
  apart at most) and takes the nearest position to the sum at each notch; Chromium snaps once,
  when the notches stop, so a page that reads the offset between two notches sees a position
  that Chromium shows later. (7) Measure a viewport snap at zoom 1.1 in Chromium 148 (window
  case with the zoom keys). At zoom 1.1 the port is 181.82 CSS px high and the items 200 px, so
  each area is larger than the port; the specification (CSS Scroll Snap 1 section 6.2, covering
  areas) makes every offset from the start of the area to start + 18.18 px a snap position,
  and swb does this (a `scrollTo` sweep gives 7 to 7.27, 21 to 105 to 18.18). Chromium probably
  does the same; no probe yet.
- Scroll anchoring (`overflow-anchor`): BBC's first wheel step scrolls 16 px
  less in Chromium; `bbc.rs` turns anchoring off in both browsers. Chromium
  values are in `tools/probes/web-bbc-gaps.json` (no adjustment at scroll
  offset 0, none for changes below or inside the viewport, none with
  `overflow-anchor: none` on `html` or `body`). (M9 feature 8)
- Multi-column layout (ADR 0177; the departures from Chrome are in it):
  lines beside a float do not reflow after a break; insets of absolutely
  positioned boxes do not reach a row of columns before a spanner;
  `break-inside: avoid` on boxes higher than a column and chains of `avoid`
  break in another place on hard pages; no `box-decoration-break: clone`,
  no repeated table headers, no `column-height` and `column-wrap`; the
  hostile-page set has no page with columns yet (the unit test
  `hostile_columns_end` has). Not measured: the scores of the page fixtures
  with columns, and the cost of pages without columns. A collapsed table of
  60,000 rows in 10,000 columns of 1 px takes 15 s (`columns/table.rs` walks
  all rows and borders for each column). When the steps are used up, a spanner
  that stays in the columns takes no height and lies over the next box.
- `content-visibility: auto`: does not skip off-screen boxes (no relevance,
  no remembered `contain-intrinsic-size: auto`, no
  `contentvisibilityautostatechange`). Chromium computes relevance after the
  first frame, so a JS-off page has two states. `checkVisibility()` takes the
  content as visible (M26 step 6), no
  find in page for `hidden=until-found`; the `scrollHeight` of a box with
  skipped contents is 0 (Chromium gives the content's overflow). (M10 7b)

#### Geometry APIs and box dumps

- `web`/`layout`, `getComputedStyle`: grid containers report their track
  sizes as specified (the used sizes are not in the fragment tree);
  `::marker` and `::placeholder` give no layout values; `::first-line`,
  `::selection` and the other pseudo-elements are not styled (they inherit
  from the element); the `auto` margins of flex items in the main axis and
  of grid items are 0px. (M8 feature 7a2)
- `web`/`layout`, `getComputedStyle`: the SVG geometry properties are
  missing (`rect` `width` is `auto`, Chromium `10px`; `r`, `cx`, `x` are
  empty, Chromium `3px`, `0px`, `0px`). swb's layout does not snap to layout
  units as Chromium does: an absolute box with `left: 10%` is 252.797px wide
  (Chromium 252.812px), a block with `padding: 3.3%` 712px (712.031px), a
  `details` 54.3906px high (54.375px). An unstyled pseudo-element
  (`::part(x)`) gives `width: auto` (Chromium the element's width). When a
  late font load invalidates the layout after the last layout pass of a
  flush, the layout values fall back to the computed values (`auto`). (M8
  7a2 review)
- `layout`/`web`: a culled inline box (no borders, padding or background)
  gives one rectangle per line in `getClientRects`; Chromium gives the
  rectangles of its children. SVG `text` and `foreignObject` (and its HTML
  content) have no boxes for geometry; an `area` without an image has no
  rectangle (Chromium: the `map`'s position). Chromium's largest box is
  33554428 px, swb's 33554432. (M8 feature 7b1) The layout box dump has the
  same gap: an inline element without decorations reports its own line box,
  Chromium the union of its children (culled inlines; Wikipedia navbox
  lists, 8 boxes). (M3)

### CSS and style

- Initial values (M25 step 4, ADR 0067): since M26 step 1 a property of `resolved/initial.rs`
  that a page sets to one keyword (or a CSS-wide keyword, or through `all`) reads the
  set value in `getComputedStyle` (`style/src/set_keywords.rs`); any other value (a
  length, a color, a string, a list, two keywords, `var()`) reads the initial value, and
  so do the properties without a keyword. `style`, the CSSOM writes (`el.style.cssText`
  drops the declaration), `CSS.supports()` and `@supports` still say that the property is
  unknown; `-webkit-line-break` is not linked with `line-break`. The step that adds a property removes its row (and its row in
  `set_keywords.rs`).

- `align=right` on a block computes `text-align: right` in swb and `-webkit-right` in Chromium
  148 (`getComputedStyle`). Found by `queryCommandValue`
  (`justifyRight`, the row `query-066` of `query_departures.json`, M27 step 5).

#### Selectors, parsing and the cascade

- CSS Nesting (ADR 0074), the rest: `@starting-style` is dropped, also
  inside style rules; `CSSStyleRule.styleMap`.
- `@scope` (ADR 0201), the rest: `insertRule('@namespace …')` in a group gives `SyntaxError` in place of
  `HierarchyRequestError`; `@supports at-rule()` is false for the at-rules that swb does not have (`@page`, `@namespace`,
  `@counter-style`, `@font-feature-values`, `@font-palette-values`, `@starting-style`, `@view-transition`, `@position-try`,
  `@function`; Chrome 159 has them).
- Selector parsing: `CSS.supports('selector(...)')` parses `:is()` and
  `:where()` as forgiving lists, so `selector(:is(.a, :bogus))` gives true
  (Chromium false); `:lang(en)` serializes as `:lang("en")` (Chromium
  `:lang(en)`). Probe case `revert-layer-contexts`. (M10 5c-1 review)
- `css`: Chromium accepts selectors that swb refuses with `SyntaxError`:
  `|p` (no namespace), `::part(x)` and `::slotted(x)` (`& p` and `div &`
  work since M28 step 1). A type selector matches foreign
  elements without regard to case in Chromium (`querySelectorAll('SVG')` and
  `('foreignobject')` find one element each; swb finds none, in style sheets
  too, as the HTML standard says). Measured in the review's probe runs; add
  them to a probe file before a change. (M8 6b review)
- `style`: swb's parsers differ from Chromium's. Chromium accepts and swb
  rejects: hashless colors in quirks mode, `display: math`, `tab-size:
  <length>`, `fill: context-fill`, `subgrid` (3D transforms: done in M28
  step 7). swb accepts and
  Chromium rejects: `width: fit-content(10px)`, `position: -webkit-sticky`,
  `text-align: match-parent`. `font-tech()` is false in `@supports`. (M8
  CSSOM probe in feature 7a1)
- Adopted sheets, layer order: Chromium keeps the cascade layer order of the
  previous style update while no layer with style rules appears that the
  update before did not have (also for `<style>` elements); after a reorder
  of adopted sheets by index writes it keeps the old cascade order until an
  entry goes. swb orders the layers anew at each stylist build (CSS Cascade
  5) and follows the array: departures, not bugs (probe cases
  `adopted-layer-order`, `adopted-array`). A sheet adopted twice is applied
  once, at its last place (not measured). `MediaList` closes an unclosed
  function of a `<general-enclosed>` (`bogus(` serializes as `bogus()`;
  Chromium keeps the text). A change of a constructed sheet drops the
  stylist even when no array holds the sheet; a style read after each change
  of an adopted array rebuilds the stylist (0.14 ms on a small page; 20,000
  rounds 2.8 s). A change of a constructed sheet by a script of another
  window invalidates the calling window's document, not the sheet's (by
  reading; not tested). (M10 5c-2)
- `getComputedStyle()` of `text-underline-position` and
  `text-decoration-skip-ink`: swb accepts both properties but keeps no
  value (`IGNORED_PROPERTIES`, since M8), so it gives `auto`; Chromium 148
  gives the set keyword (`under`, `none`). (M28 exit)
- CSSOM, `insertRule()` with text after the rule: `insertRule('a{top:0}}')`
  (a stray `}`) inserts the first rule in Chromium 148; swb throws a
  `SyntaxError`. Low value. Departure of `css-nesting.json` (ADR 0074).
  (M28 step 1)
- `getComputedStyle(e, '::first-line')` and `getComputedStyle(e,
  '::selection')` give the element's own style (Chromium: the style of the
  pseudo-element); `::marker` works. The cases without nesting differ the
  same way. Departures of `css-nesting.json`. (M28 step 1)
- CSSOM sheets: rule objects for the rules that the parser drops (`@page`,
  `@namespace`, keyframe rules) are missing from `cssRules` and are a
  `SyntaxError` in `insertRule` (Chromium: `@namespace` after rules is an
  `InvalidStateError`); `CSSFontFaceRule.style`; alternate style sheets;
  sheets of documents other than the window's (Ars Technica's GPT inserts a
  rule into a `createHTMLDocument` document and gets `null`); a `link` whose
  `href` changes keeps its old sheet until the new one loads in Chromium
  (swb: no sheet); the attribute selector flag `s` is accepted;
  `style.textContent = <the same text>` with a mutation observer replaces
  the text node and makes a new sheet in swb (inserted rules are lost;
  Chromium keeps the sheet; needs a journal marker). Memory: one large
  `<style>` costs about 100 MiB per 1.8 MB of text with JavaScript off too
  (320 bytes per short declaration; a compact declaration store would cut
  it); `element.style.setProperty` in a loop is quadratic (the attribute is
  written per call); `StyleDeclarations::set_declaration` searches linearly;
  the charge of script style data counts declarations that the cascade
  merges (an upper bound). Constructable sheets, `adoptedStyleSheets` (M10
  5c-2) and `@layer` rule objects are done. (M9 feature 6) Cascade layers
  and `@import`: an `@import ... layer(a b)` that
  `insertRule` adds: Chromium accepts it, swb keeps no layer and puts the
  function in the media list (it matches nothing). The hostile case
  `layers-many-names` (100,000 layers) uses 502 MiB, most of it the CSSOM
  rules. (M10 feature 1) `@import` has no `scope()`. (ADR 0193)
- `style`: the user-agent sheet has no `table { border-color: gray }`
  (Chromium's table borders are `rgb(128, 128, 128)` by default). Computed
  values lose what Chromium shows: CSS Color 4 functions become 8-bit sRGB,
  `ex` is 0.5em, `aspect-ratio` is one number, the oblique angle, `cursor`
  images, `legacy` alignment, `list-style-type`
  strings and counter-style names, `float: inline-start` becomes `left`, the
  alt text of `content`. (M8 feature 7a2)
- `css`: `calc()` in a media query is kept as written and cannot use `em`
  (Chromium simplifies it to `calc(1em + 100px)` and evaluates it); swb
  knows `inverted-colors`, Chromium 148 does not. The serialization of a
  general-enclosed condition is cut short
  (`matchMedia("(".repeat(10000)).media` has 130 characters, Chromium
  19,999). (M8 feature 7b2)
- Style: `background-position-x/-y` accept `x-start`, `x-end`, `y-start` and
  `y-end` (Chromium rejects them; affects `@supports` only); `background`
  with thousands of layers computes every layer on every element (masks keep
  only 32). `tab-size`, `pointer-events`, `background-attachment`,
  `text-overflow` and `text-decoration-style` are parsed and computed, but
  layout, paint and hit testing do not use them. (M3)
- CSS: media query and `sizes` lengths do not accept the units `svmin`,
  `lvmin`, `dvmin`, `svmax`, `lvmax`, `dvmax`, `vi`, `vb`, `lh`, `rlh`,
  `cap` and `ic` (style accepts them), so `@media (min-width: 10dvmin)` does
  not parse (found by the M3 maintenance review; not compared with
  Chromium). (M3)
- Style: `:required` and `:optional` match `range` and `color` inputs (the
  `required` attribute does not apply to them); `background: ... text` sets
  `background-origin` to `border-box` (`text` sets only `background-clip`);
  ignored properties (`text-underline-offset`, `text-decoration-thickness`,
  ...) accept any value, so `@supports` with an invalid value for them is
  true. (M2 maintenance)
- Style: the `background` and `list-style` shorthands reject `cross-fade()`,
  `element()` and `paint()` images (`looks_like_image`); `text-indent`
  accepts repeated keywords and `aspect-ratio` accepts `auto auto`; image
  URLs of pseudo-elements are requested in hash-map order, not in document
  order. (M1 maintenance)
- Style: the substitution budget of custom properties is not what ADR 0007
  says: a nested `var()` reference costs only the size of its result
  (`Resolver::resolve` in `custom.rs`), so one element can copy up to about
  128 × 100,000 component values. Still bounded. (M1 maintenance)
- Parser gaps: `font-family` serializes `-apple-system, BlinkMacSystemFont`
  as `system-ui, system-ui` (on macOS as `-apple-system, system-ui`).
  (M10 diagnosis)

#### Values, units and colors

- `lh` and `rlh` with `line-height: normal`
  (`LengthContext::normal_line_height`) round in CSS px under a page
  scale; `ex` and `ch` are ratios at a fixed measuring size, Chromium's
  would be of the device size (not measured). (M24 step 4a)
- The `f32` order of the viewport units: `vw` in media queries and
  `sizes` is `width * (value / 100)` (measured through the `srcset`
  choice, one case: `srcsetb-10vw-x1.5`); `vh`, `vmin`, `vmax` there and
  the viewport units of container queries (`container.rs`, `length_px`)
  keep `value * width / 100`. No Chromium data separates them; cases at an
  exact boundary under a page scale would. (M24 step 4b)
- `@property` and units: no `CSS.registerProperty` or `unregisterProperty`
  (GitHub's scripts do not call it); `<color>` values in `oklch()`, `lab()`
  or `color()` are kept as 8-bit sRGB; swb has no `lh`, `rlh`, `cap` and
  `ic` units. (M10 7b) The M13 note agrees: the page does not need
  `CSS.registerProperty`. (M13 feature 1)
- Gradients: `-webkit-radial-gradient()` is valid and paints nothing (Chromium paints
  it); a gray in a gradient `in lch` or `in oklch` has the hue of the other color, as CSS Color 4 says, where
  Chrome 159 mixes in a hue of its own (ADR 0206). (M19 step 3, M25 step 4)
- `ch` and `ex`: media and container queries keep 0.5 em; `font-size-adjust`
  and `zoom` are not supported; a script that reads `getComputedStyle`
  before the first layout sees 0.5 em for a font that is not measured yet;
  the measure ignores `font-variation-settings`. Whether Chromium starts a
  transition when a loading web font changes a `ch` value is not measured
  (swb starts none, ADR 0053). (M19 step 3)
- `@property` `<time>` has no `calc()`. (M13 feature 2a)
- `font-style: oblique <angle>` computes to `italic`, and `offset-rotate` keeps its text and does
  nothing. (ADR 0206)
- Color table: the table of `Wide` colors and mixes is process-wide, never
  shrinks (2^20 entries) and is shared by all documents (ADR 0038 section
  7b). A page that fills it (the review: 1,120,000 distinct `color-mix()`
  results in 6.1 s of script, 420 MB) makes the colors of later pages 8-bit
  (paint stays right, `getComputedStyle` shows `rgb()`) and makes a mix with
  `currentcolor` invalid in every page. Fix: a table per document (a handle
  at each parse, cascade, CSSOM and paint site, and a plan for values that
  move between documents), or a table that drops entries no document uses.
  (M13 feature 2b review, M10 7b)
- Color conversions: conversions between color spaces differ from Chromium's
  in the fifth significant digit (`color-mix(in oklch, red, blue)`; Chromium
  converts Lab, Lch, Oklab and XYZ through D50); paint is equal. The
  `element.style` text of a `color-mix()` keeps the order of a color and its
  percentage. (M13 feature 2b, M10 7b)
- What Chrome 159 supports and swb does not, from a comparison of 376 properties, values, selectors and rules with `CSS.supports()` (2026-12-31).
  Layout: `subgrid`, anchor positioning (`anchor-name`, `position-*`, `anchor-size()`, `@position-try`), `writing-mode`, `text-orientation` and
  `text-combine-upright`, `shape-outside`, `zoom`, `margin-trim`, `initial-letter`, `text-box`, `box-decoration-break`, `column-height`, `rule` in grids,
  `reading-flow`. Values: `calc-size()`, `sibling-index()` and `sibling-count()`, `random()`, `if()`, `attr()` with a type, custom functions
  (`@function`), the units `cap`, `ic`, `rex`, `rch`, `rcap` and `ric`, `revert-rule`. Motion: `@starting-style`, view transitions, `scroll-timeline`,
  `view-timeline`, `offset-path`, `scroll-initial-target`. Text: `font-size-adjust`, `font-palette`, `font-synthesis`, `text-emphasis`, `text-autospace`,
  `text-spacing-trim`, `text-justify`, `hyphenate-*`, `ruby-*`, `math-*`. Pictures: `image-orientation`, `object-view-box`, `clip-path: shape()`,
  `background-clip: border-area`, `overflow-clip-margin`, `-webkit-box-reflect`. Controls: `appearance: base-select`, `::picker()`, `::checkmark`,
  `::-webkit-scrollbar`, `::-webkit-slider-*`, `::-webkit-search-cancel-button`, `::-webkit-meter-*`, `::-webkit-progress-*`. Selectors:
  `::details-content`, `::highlight()`, `::cue`, `::scroll-marker`, `::scroll-button()`, `::column`, `:picture-in-picture`, `:muted`, `:playing`,
  `:target-current`, `:past`, `:current`, `:future`. In `@supports`: `font-tech()`, `font-format()`, `at-rule()`. Some of these
  work in part and are not reported.
- Scroll-driven animations: `animation-timeline` and `animation-range` parse and have no effect, and `CSS.supports()` answers `true`, so pages leave
  out their fallback for browsers without them. Then an element that a scroll should show or hide stays as its first or last keyframe has it (the bar
  of linear.app, the mask of the cookie dialog of reddit.com). Next item of the port.
- Relative colors and math functions: the departures of ADR 0208. The specified text of
  `box-shadow` and `text-shadow` keeps the order as written (Chrome: the color first, `0px` for `0`).
- Missing properties: `font-variant-east-asian`, `-position` and
  `-alternates` do not exist; `font-variant` accepts and ignores their
  keywords (`historical-forms` computes to `normal`). Also no
  `text-emphasis-color`,
  `flood-color`, `lighting-color`, and no computed values for `text-wrap`,
  `isolation`, `box-shadow`, `text-shadow`, the shorthands `column-rule` and
  `text-emphasis`; `getComputedStyle(details, '::details-content')` gives
  the initial style; a gradient with a `currentcolor` mix is written
  unresolved. `getComputedStyle` lists 313 names, Chromium 456. No
  `isolation` property (a page cannot isolate a blend group; Chromium
  "auto"). None is on a target page. (M13 feature 2b, M10 7b, M12 feature 3
  and 4)
- Logical `overscroll-behavior-inline` and `-block` are not mapped to the
  physical longhands. (M13 feature 2b)
- `all: unset`: a rule stores about 270 declarations (20,000 rules: 831
  MiB). Keep `all` as one declaration and expand it in the cascade. Also
  `style.length` counts the longhands (Chromium: one entry `all`), and
  `CSS.supports('all', 'unset !important')` is false (Chromium true). (M13
  feature 2b review)
- `calc(0px + 0%)`: Chromium computes it to `0%` for about 20 properties
  (positions, origins, `translate`, `text-indent`, radii, gaps, margins,
  paddings, widths, offsets, `flex-basis`, ...); swb does it for
  `background-size` and `mask-size` only. (M13 feature 5)
- `getComputedStyle(e).outlineWidth` gives the specified width (3px) when
  `outline-style` is `none`; Chromium gives 0px (seen in a review, not
  examined). (M20 step 7b)
- `element.style` shadow text: a specified shadow is written as given;
  Chromium writes the color first and drops trailing zero lengths. (M13
  feature 2a, CSSOM)
- Infinite easing values: an infinite `cubic-bezier()` or `linear()`
  argument set with `element.style.setProperty()` computes to 3.40282e+38
  (Chromium 1.79769e+308); swb parses the declared text again, which holds
  the number as a literal. Values from style sheets are right. (M13 feature
  3a)
- `style`/engine: the logical `scroll-margin-*` and `scroll-padding-*`
  longhands map to physical sides for horizontal left-to-right text only. In
  a `direction: rtl` scroll container `scrollIntoView({inline: 'start'})`
  gives `scrollLeft` 800 where Chromium gives -20 (the positive `scrollLeft`
  of RTL containers may be an older difference). (M8 12a review)
- `web`: `-webkit-user-modify` in `getComputedStyle`. (M8 feature 12b)
- Small properties of M28 step 5 (ADR 0077): `text-align: justify` and
  `text-align-last: justify` align to the start (swb does not justify text);
  `paint-order` is ignored on the shapes and the text of inline SVG; the
  gutter of `scrollbar-gutter` takes no space (Chromium 148 reserves 15 px,
  also in its headless shell, which draws no scroll bar); a line that
  `-webkit-line-clamp` cuts aligns with its ellipsis (Chromium aligns the text
  and puts the ellipsis after it, also outside the box); the marks of nested
  `q` of different languages (`quotes: auto`; the level is counted, the marks
  follow the element); `quotes: auto` has Chromium's table of 30 languages and
  `fr-CA`, `fr-CH` and `zh-Hant`; `caret-color: AccentColor` is valid in
  swb; the videojs.org search button: Chromium starts a `scrollbar-color`
  transition of its two `kbd` elements when the button is tabbed to or hovered,
  swb does not (the entries of `videojs-departures.json`; the theme change
  matches). (M28 step 5)
- Quotation marks: each pseudo-element style with a mark has its own
  `ComputedStyle` copy, because the level and the language sit in `content`
  (100,000 nested `q`: 574 MiB against 54 MiB for `i`). Fix: a side table of
  the `StyleMap` with the level and the language of each mark, written by the
  counter pass and read by the content of the pseudo-element, so that the
  pseudo styles stay shared (ADR 0077 section 9). (M28 step 5 fix round)
- Left of ADR 0175: `zoom` on elements (a factor of all lengths in the
  computed values); `text-emphasis`; `shape-outside`. (macOS, 2026-12-23)

#### Counters, containment and element rules

- Counters: `renders_children` (`style/src/element_kinds.rs`) is still true
  for `svg`, so counter properties of SVG descendants count, although the
  descendants have no boxes; not measured in Chromium. (M4)
- Counters: `contain: style` (counter scopes and list owners); markers of
  `::before`/`::after` with `display: list-item` (they take numbers but are
  not drawn); `@counter-style` and the other predefined styles (`armenian`
  and others fall back to decimal); inside symbol markers are narrower than
  in Chromium; layout renders the children of `progress`, `meter` and of
  `option` outside a `select` (Chromium does not; their counters already
  have no text); Chromium generates `::before`/`::after` for `canvas`,
  `object` and list-box `select`, and not for `svg` and `math`; Chromium
  numbers a failed `img` with `alt` and `input type=image` with `display:
  list-item` (an empty marker). (M3)
- Containment: size and inline-size containment (M10 7a) and layout and
  paint containment (M10 7b) are implemented; style containment (counters,
  quotes) and the `auto` form of `contain-intrinsic-*` (the remembered size
  of `content-visibility: auto`) are not. A flex item with size containment
  has no automatic minimum size. Ars uses `contain: layout style size` only
  on a hidden `.pswp`. (M3)
- Responsive images: `sizes="auto"` on a `<source>` gives 100vw, and for
  images that are not lazy-loaded `auto` gives 100vw as in Chromium (the
  specification skips it); Chromium's preference for a denser candidate in
  its memory cache; `ex` and `ch` in `sizes` are 0.5em; superseded image
  loads are not cancelled, and each selection walks the whole document. (M3)
  On the Ars Technica fixture, 11 `sizes="auto"` images choose another
  candidate than Chromium at every scale. (M24 step 1c)
- Canvas with JavaScript off: Chromium gives a block-level `<canvas>` with
  `width` and `height` attributes the `aspect-ratio: auto w / h` hint also
  with scripting off (an empty canvas with `width: 60px` and `width=2
  height=1` is 30 px high); swb adds the hint only with scripting on. A
  small change in `hints.rs`, but it changes JS-off rendering, so check the
  fixtures. (M8 feature 2)

#### Invalidation and restyle

- A compound of only `:has()` (the anchor of the YouTube rule) has no
  attribute key: every ancestor of a change is still an anchor candidate
  and its subtree is walked for key checks (no cascade). (M20 step 7b)
- The rule buckets (`RuleMap`) could bucket attribute-only subjects by
  attribute name too (fewer candidate rules per element). (M20 step 7b)
- Anchors of `:has()` rules without any key are tried at each ancestor of each change (ADR 0197); a filter of the
  classes in a subtree could skip them.
- `AttributeKeys::new` runs for every element with an attribute change
  (also class toggles) and allocates each name. Make it lazy, or skip it
  when the index has no attribute buckets. (M20 step 7b)
- XHTML documents were not tested with attribute keys. (M20 step 7b)
- Targeted restyle without `refresh_forms()`: the targeted restyle after a
  state change does not call `refresh_forms()` first; the one after DOM
  changes does. A state change alone, while the form controls are out of
  date, then depends on a later `sync()`. The oracles pass. (M11 maintenance
  review, not tested)
- Container queries (ADR 0038): an extra container pass restyles the whole
  document; a partial restyle (only the subtrees of containers whose results
  changed) would save part of one extra pass (GitHub JS on: 23.8 ms style
  and 4.8 ms layout; Wikipedia with a true container rule: +20.3 ms). One
  layout flush can do up to 5 style runs and 20 layouts. Not supported:
  style queries (`@container style(--x: y)`), scroll-state containers and
  queries (`container-type: scroll-state` acts as `normal`), `@supports
  at-rule(...)`, `rlh` in conditions; container units inside a condition use
  the viewport; `lh` in a condition takes 1.2 x the font size for
  `line-height: normal`; style containment (counters, quotes);
  `writing-mode` is missing, so container units and logical features are
  horizontal only. (M10 7a)
- `style`: a descendant selector that fails high in a deep chain is
  quadratic in the depth (bounded at 100,000,000 steps, 0.7 s per query). A
  check of the selector's ancestor keys against the names, ids and classes
  in the tree would make it linear; `querySelector('#id')` could use the id
  index. (M8 feature 6b)

#### Animations and transitions

- Animations (M28 maintenance, reviews A and B): the nesting code is written
  twice in `style/src/stylist.rs` (`add_rules` and `add_cssom_rules`: resolve
  the selector, charge, recurse with `NestingParent`, nested declarations);
  merge them when a third walker appears. Functions over 80 lines:
  `css/src/parser.rs` `handle_at_rule` (106; the four grouping arms differ
  only in the prelude), `records/transitions.rs` `sync_transitions` (132),
  `cascade/animated.rs` `custom_values` (100), `records.rs` `update` (97):
  shorten them with helpers.
- Animation keyframes rule objects: `CSSKeyframesRule` has no `cssRules`,
  `appendRule()`, `deleteRule()` or `findRule()`, and there is no
  `CSSKeyframeRule` (case `keyframes-rule-members` of
  `css-animations-3a.json` is in `NOT_IMPLEMENTED`). (M13 feature 3a)
- Registered `<transform-list>`: a list with `translate3d()`, `scale3d()`,
  `rotate3d()` or `matrix3d()` interpolates discretely (not measured in
  Chromium; `translateZ()`, `scaleZ()`, `rotateX()`, `rotateY()`,
  `rotateZ()` and `perspective()` pair by name since M28 step 7, and the
  registration accepts every 3D function). Number tokens of custom properties are written without an
  exponent, so a tiny value differs from Chromium's text (`6.12323e-17`).
  (M13 feature 3a)
- `getKeyframes()`: swb gives the specified values in its own property
  order; Chromium gives computed values, the underlying values in implicit
  keyframes, and empty keyframes (`keyframes-resolution` in
  `css-animations-3a.json`). It needs a serialization of computed values
  without layout and the element's style without its animations. Chromium's
  property order differs between the keyframes of one rule, so it would stay
  a departure (ADR 0044 section 16). No target page calls it. (M13 feature
  3b)
- `Animation.playbackRate`: setting it has no effect (Chromium:
  `playbackRate = 1000` runs the animation 1000 times faster and settles
  `finished`); swb's attribute is read-only 1 (ADR 0044 section 7). (M13
  feature 3c review)
- Animations in frame documents: a style change by the script of a frame
  document asks for no rendering update (`note_animation_styles` looks only
  at the top-level document), so its new animations start when something
  reads its styles or paints it. (M13 feature 3c)
- Animation wake flag: once scripts have animation objects, a released
  record asks for one extra update (the `wake` flag), also when no promise
  waits. (M13 feature 3c)
- Animation promise order: Chromium settles the `ready` promises of four
  animations that start in one update as 0 1 3 2 and the rejections of four
  cancels as 2 1 3 0; swb settles in the order of creation (`promise-order`
  in `css-animations-3c.json`). The row `finish-and-start-time` gives the
  events of two elements in either order between Chromium runs; in swb they
  tie and go by composite order (a departure in the test). (M13 feature 3c)
- Web Animations (M28 step 3b departures, ADR 0076 section 11): `getTiming()`
  and `getComputedTiming()` of a CSS animation read the last style
  computation, Chromium computes the style first (the row `events: a style
  change and getTiming() without a flush`); after `setKeyframes()` or another
  change of more than the timing, the `animation-*` properties no longer
  change the timing of a CSS effect (Chromium: those that no script set still
  apply); `startTime` is null while a pause is pending (Chromium keeps it).
  M22's YouTube exit test logged a console error for the missing
  `KeyframeEffect` constructor: it exists since step 3b. (M13 feature 3c,
  M28 step 3b)
- Web Animations, cost and checks (M28 step 3b review): the removal of
  replaced animations walks the effect stack of each due element, so many
  `persist()`ed animations on one element cost time linear in their number
  in each frame (no hostile case has `persist()`); `Tracer::when_marked`
  (`js/src/heap/gc.rs`) checks "only in the late phase" with a
  `debug_assert!` only: a call outside the late phase in a release build
  leaves the value unmarked (both callers are right now).
- Web Animations, not in the port either: `animation-composition` (it parses and has no
  effect; the effect stack can do it now); `rangeStart` and `rangeEnd`, with scroll and view
  timelines; an animation whose target moves to another document; the end of a CSS
  animation starts a transition from its last value when the property has a `transition`
  (Chrome 159 starts none). (macOS, 2026-12-23)
- Lost animations and canvases (`web/src/reach.rs`): every collection walks the nodes of all
  static `NodeList`s also on pages without animations (`dom/lists.rs`); an adoption into another
  document walks all targets of scripts to their roots; queued `select` and dialog `close` events
  do not hold a detached tree. (macOS, 2026-12-23)
- stripe.com shows its page since 2026-12-23. Open there: the "Sign in" button
  is white without its text, React reports hydration errors (#418, #425, #422:
  the page does not match the HTML of the server; the cause is not known). The button
  is a mask with `<text>`: text in SVG `<mask>` and `<clipPath>` does not cut the
  shape.
- `interpolate-size: allow-keywords`: no interpolation (ADR 0044 section 20:
  keep the keyword, the length and the progress, resolve in layout; a
  reversal needs a nested mix or the kept triple; its frames need layout).
  For the player's menus. (M13 feature 5)
- Transition replay: `play()` after `cancel()` does not replay a transition
  (the record goes at the cancel). (M13 feature 5; `getKeyframes()` of a
  `CSSTransition` gives its two keyframes since M28 step 3a)
- Transitions of inserted children: a child inserted during its parent's
  transition starts its own at the next script read in headless mode
  (Chromium: the next frame); `inherited_due` is not cleared by a full
  restyle in the ticks (headless frames go on until the animation ends).
  (M13 feature 5)
- `animation-trigger` does not parse (Chromium 148 parses it; a departure
  row in `css_animations.rs`). (M13 feature 3a)
- Used color scheme of transitions: a change of the used color scheme starts
  a `color` transition; swb takes it from the `color-scheme` property and
  the user's preference and does not read the page's `<meta
  name="color-scheme">`. (M13 feature 6)
- Tooltip transition: the tooltip of the player's play and settings buttons
  on focus and `blur()`: swb closes it with a `transform` transition
  (`translateY(8px)`), Chromium transitions `opacity`, `scale` and `filter`,
  and the popup stays open in later records. Found by sampling Tab to the
  play button; the exit test leaves these buttons out (`FOCUS_STEPS` in
  `tools/videojs_records.py`). (M13 feature 6)

#### SVG styling and SMIL

- SMIL: the underlying value of a `to` or `by` animation is read once, when
  the animation element is read (`function_of`, `underlying_text` in
  `crates/style/src/smil/document.rs`). A later change of the target's
  attribute, `style` attribute or an ancestor does not reach it
  (`<rect fill=red>` with `<animate to=blue>`, `setAttribute('fill',
  'lime')` at 5 s keeps the mix with red). Mark the target's animations
  dirty on such a change, or read the value in `compute` as the additive
  path does. Not measured in Chromium. (M17 step 3b review)
- SMIL, small: `AnimColor::lerp` (`smil/color.rs`) returns the mix and drops
  the other operand when one side is a `Mix` (rare; undocumented); no unit
  test that an `href` change on an animation element restyles the old and
  the new target. (M17 step 3b review)
- SMIL departures (ADR 0049; `SMIL_DEPARTURES` and `SMIL_3B_DEPARTURES` in
  `crates/engine/tests/smil.rs`, each with a reason), in the order of the
  likely need: CSS geometry properties on SVG shapes (`width`, `height`,
  `r`, `x`, ... with author rules and `!important`; layout reads the
  attributes); the cascaded value under a `to` or `by` animation (swb reads
  the `style` attribute, the attribute, ancestors and the initial value,
  not author rules); `transform-box: fill-box` and `transform-origin` of
  SVG elements; animation of `class`, `href` and `viewBox`; the position
  lists of `text`; `calcMode` `paced` and `spline`, syncbase and event
  times, `min`, `max`, `animateMotion`, the members of
  `SVGAnimationElement` and `animVal`; the computed value of a
  `currentColor` mix as `rgb(...)`; `inherit` as a color value; paint
  servers. A geometry animation lays out the whole page in each frame
  (rebuild only the SVG content); SMIL animations off screen still ask for
  frames (no viewport test, ADR 0044 section 8). (M17 step 3b)
- SMIL: `transform_matrix` (`crates/style/src/svg_attributes.rs`) widens the
  f32 parse of the `transform` attribute to f64, so the base value under an
  additive `animateTransform` has f32 precision (digits past the 7th). Not
  measured. (M17 maintenance review)
- `getComputedStyle`: the `transform` of an SVG element other than `<svg>`
  is a `matrix()` computed with a reference box of zero size, so a
  percentage in `translate` gives 0; Chromium uses the view box or the fill
  box. Numbers (the usual case) match. (M17 step 3a review)
- Transform properties on SVG and other gaps: `translate`, `rotate` and
  `scale` do not apply to SVG elements; `text-shadow` does not apply to text
  decorations; `corner-shape` does not apply to non-uniform borders. (M13
  feature 2a)

#### Anchor positioning

- CSS anchor positioning: `anchor-name`, `anchor-scope`, `position-anchor`,
  `anchor()`, `@position-try` are missing. GitHub's overlays (30 uses; cases
  in `tools/probes/github-css.json`) test `CSS.supports('position-anchor',
  ...)` and have a fallback; the highlight of the menu items in
  videojs.org's player settings menu needs it (owner decision on GitHub,
  2026-11-07). (M13 feature 1, M10)

### Text and fonts

- Line metrics of fractional font sizes: under a page scale they come
  from the device size truncated to 1/100 px (as Chromium's), at scale 1
  from the size as it is. Check with a probe (sizes such as 10.666 px at
  scale 1) and use one rule. The rule for a system font's descent above
  scale 1 (rounded up, the ascent takes the rest) is a black-box fit of
  `z4-metrics`, not explained. (M24 step 4a)
- Web fonts (ADR 0022), beyond part 2: `font-display` block and swap timers
  (all values act as `swap` with an infinite swap period); the angle of
  `oblique <angle>` in font matching and for the `slnt` axis (Chromium 148
  picks an italic face over an `oblique 20deg` face for `font-style:
  oblique`); collections with a `#PostScriptName` fragment (face 0 is used);
  loading the first available font for the `ch` and `ex` units, as Chromium
  does. (M4)
- Web font face entries and their font instances accumulate across
  navigations in one tab: `FontContext` frees the font data of a face that
  goes away, but keeps its entry. Reuse or remove the entries. The table of
  `font-variation-settings` lists (`MAX_VARIATION_SETS`, 4,096,
  `text/src/context.rs`) is not cleared by `reset_web_fonts` either, so
  after many navigations in one tab later pages lose their variation
  settings (a warning, then no variations), although ADR 0022 calls the
  limit per document (M4 maintenance review).
- `local()`: named instances of variable fonts (`Source Sans 3 Bold`) are
  not matched, only faces that fontconfig lists with index 0 of their file;
  the matching reads the first full name that fontconfig has, not the
  localized ones. (M4)
- `FontContext::font_info` reports the `wght` of the matching, not the value
  that `font-variation-settings` sets. (M4)
- `ch` units: swb uses 0.5em; Chromium measures the `0` of the first
  available font (`tools/probes/web-fonts.json`, `ch-unit-first-available`;
  not specific to web fonts). The same holds for `ex` (the x-height of the
  first available font; with `size-adjust` the adjusted one: 10ex is 250 px
  for `size-adjust: 50%` on a 100 px font with x-height 0.5em, swb gives 500
  px). (M4)
- `font-optical-sizing: auto`: Chromium sets the `opsz` axis from the font
  size; swb does so on macOS only (the system font and web fonts, ADR 0006),
  and has no `font-optical-sizing: none`. (M4)
- `letter-spacing` other than 0 turns off optional ligatures in Chromium
  (`liga` and the like; `'liga' 1` in `font-feature-settings` turns them on
  again): `tools/probes/web-fonts-2.json` case `ffs-shaping` measured 602.02
  px against swb's 596.5 px (with `letter-spacing: 1px` on DejaVu Sans, "fi
  fl ffi AV To" at 100 px). (M4)
- The YouTube title `h1` is 10.6 px narrower in swb, and the consent
  heading 7.9 px wider. Both have `font-variation-settings: "wdth" ...` on
  the font list `"YouTube Marquee", Roboto` (no `@font-face` for YouTube
  Marquee in the fixture). Cause not found. (M20 step 5)
- Icon-font glyph rasterization: the vertical stroke of Bootstrap Icons'
  `bi-plus-lg` at 20 px covers its two columns 0.55 and 0.62 in swb, 0.65
  and 0.65 in Chromium (departure G of `osm_zagreb.rs`). (M12 feature 4)
- Text: after the 1/16 px edges, glyph ink still differs by 1–3 % from
  FreeType's coverage. (M5)
- Ars Technica after item 9: the word "LIST" in the view selector is 0.36 px
  narrower than in Chromium (45.22 vs 45.58 px; check advance rounding of
  uppercase text in the variable web font), so the next buttons are drawn at
  another sub-pixel position. Inline SVG: Chromium may also snap the size,
  not only the origin (not measured). The probe tool has no hover step, so
  `:hover` is tested only in engine tests. When a frame runs out of the
  image reduction budget (ADR 0024), some images stay coarse until the next
  repaint; the engine does not schedule one. (M4)
- Text: item widths are rounded from the exact sum (Chromium converts the
  sum to `f32` first; 41 of 15,001 sizes differ for a 200-glyph text);
  Chromium shares one font between nearby sizes on a page (font cache key
  truncated to 1/100 px twice; not modelled); a block's `bidi-override` does
  not reach the inline boxes inside it. (M3)
- Text: the hyphen glyph at a break after U+00AD; a break before a space
  that follows a wrapping box inside nowrap text; `break-all` after a hyphen
  at the start of a line; Thai and Lao dictionary breaks; no bidi reordering
  and no `direction: rtl` alignment; no reshaping at line edges inside a
  text item (a kerning pair or Arabic joining across a `break-all` or
  `overflow-wrap` break stays); the space in a fallback-font run takes the
  fallback font (0.64 px too wide); clusters that no font covers fully;
  floats inside a word cut by `overflow-wrap`; letter-spacing is applied to
  cursive scripts, and optional ligatures stay on with letter-spacing;
  `break-spaces` breaks after the space run, not after every space. (M3)
- Text: `FcFontSort` for named families with old fontconfig; bounded caches
  for languages and features. (M0 review; the space after fallback
  characters is in the M3 text item)

### Paint, images, SVG and Canvas

#### Canvas 2D

- Left after ADR 0167 and ADR 0071: `ImageBitmapRenderingContext` (`getContext('bitmaprenderer')` is `null`); `OffscreenCanvas`
  `oncontextlost` and `oncontextrestored`; `createPattern` of an SVG image
  under a scaled context has one pixel per CSS pixel, and an SVG `image` element draws nothing; WebP with loss.

#### Exif orientation

- Exif (M25 step 4, ADR 0067): a JPEG with two Exif segments uses the last one
  (Chromium 148: the first); `createImageBitmap()` of a Blob and of an `<img>`
  follows the Exif orientation (M26 step 8b, probe case `bm-exif`); the `image-orientation` property is not parsed
  (Chromium 148 ignores `none` for `<img>` and backgrounds, so the output is the
  same; since M26 step 1 `getComputedStyle` gives the set keyword); AVIF `irot` and `imir` were not
  measured. `border-image` follows the Exif orientation of its JPEG as Chromium 148 does
  (M28 step 6, the `px-exif-o1` to `px-exif-o8` cases of `tools/probes/border-image.json`).

#### Borders, outlines and shadows

- `border-image` (M28 step 6, ADR 0077 section 10): an inline box that wraps draws one whole
  image around each line fragment where Chromium cuts one image over the fragments
  (`box-decoration-break: slice`; `clone` is not supported at all); no interpolation of the slice,
  the widths and the outsets, no cross-fade of the source; a slice of `33.3% 16.7%` with `round`
  gives copies of another size (`px-slice-percent-fractional`); `-webkit-border-image` is an
  alias of `border-image` in `element.style` (the text of `cssText`); `-webkit-mask-box-image`
  and its longhands are not known (Chromium 148 has them and not `mask-border`).
- `<image>` forms of `border-image-source` and the other properties: `-webkit-gradient()`,
  the prefixed radial gradient (Chromium draws them and keeps the prefix), the computed
  text of `image-set()` (a `url()` in swb), an empty `url()`,
  `paint()`. (M28 step 6, the rows of `g-source-forms`)
- An inline box on several lines paints its background image and its rounded
  corners on each line; Chrome slices them (`box-decoration-break: slice`).
  On Wikipedia, a link with the icon of external links shows it at the end
  of each line. The clip of pieces in columns (`columns.rs` in the display
  list builder, ADR 0177) can serve here too. (multi-column layout)
- The look of dotted, dashed, `groove` and `ridge` borders differs from
  Chrome's by some pixels (dot positions, shades). (multi-column layout)
- Under a page scale: interpolated border widths and `outline-offset`
  snap with the rule of scale 1 (the interpolation has no scale; equal end
  values are kept); `outline-offset: -0.75px` at 0.667 (-0.5 device px)
  is 0 in Chromium, -1 device px in swb (the rule for values below 1
  device px; `z4-borders-067`). (M24 step 4a)
- `getComputedStyle().outlineWidth` for `outline-width: medium` with
  `outline-style: none` under a page scale: Chromium gives 3 device px
  (`4.5px` at 0.667, `3.33333px` at 0.9, `1.5px` at 2), swb `3px`. The
  used widths are equal (no outline is drawn). `z4-borders-*`, a row of
  `DEPARTURES` in `crates/automation/tests/zoom_scale.rs`. (M24 step 4a)
- Dashes of `dashed` and `dotted` borders and outlines: Chromium 148 draws
  dashes of 12 px with gaps of 6 px at width 6, swb 18 and 18
  (`tools/probes/outline-radius.json`, `ref-border-dashed-black`: 1,392
  pixels differ). (M22 step 7.1)
- Black `inset`, `outset`, `groove` and `ridge` borders and outlines:
  Chromium paints the light sides in rgb(84, 84, 84), swb in black.
  (M22 step 7.1)
- An outline whose negative offset passes the middle of the box (offset
  -60 on a 100 px box, width 4): Chromium paints an 8 x 8 square in the
  middle, swb nothing. (M22 step 7.1)
- `corner-shape` on outlines: Chromium moves the box's own corner curve out
  by the distance (an offset curve); swb uses the border's ring with
  radius + distance (bevel: 692 pixels differ, scoop 1,250). (M22 step 7.1)
- Not measured: the outline of an inline box with radii that wraps across
  lines (swb rounds each fragment with its own radii). (M22 step 7.1)
- Borders on rounded boxes: `dashed` and `dotted` sides are strokes along
  the straight side and do not follow the corners, and `double` with unequal
  sides is solid (`border-radius-styles.json`); the anti-aliasing of a
  rounded ring differs by up to 25 levels at curve pixels; `inset` and
  `groove` shades differ by up to 38 levels. (M12 feature 4)
- Focus rings of inline elements split over lines: one outline around the
  union, as Chromium draws `outline-style: auto`. (M1)
- Shadows: the blur of a 10 px box shadow is up to 5 levels off; the text
  shadow of the hotkeys has 7 % more ink (step 1a item 4). (M19 step 3)
- Box shadow with opaque background: the outer shadow of a box with an
  opaque background has no clip; one anti-aliased corner pixel of a ring
  differs from Chromium's (246 against 207). (M13 feature 2a)
- `corner-shape` shadows: the shadow of a `corner-shape` box grows the radii
  by the spread; Chromium offsets the outline by the spread (the notch of a
  `scoop` shadow differs at one pixel). (M13 feature 2a)

#### Backgrounds, gradients and clipping

- Backgrounds: `background-repeat: space` and `round` are painted as
  `repeat`, for all images. `background-attachment: fixed`: two older notes
  say it is ignored or painted as `scroll`; the M19 note says that fixed
  boxes below the first screen of a full-page screenshot are painted, where
  Chromium paints nothing. Check which one holds. The dash phase of dashed
  borders differs from Chromium's. Text decoration thickness comes from the
  font size, not from the font's underline metrics. (M19 step 3; M13 feature
  2b review; M1 maintenance)
- Background clip with radius: with `background-clip: padding-box` or
  `content-box` and a `border-radius`, the background takes the outer radii,
  not the radii of its clip box (a 6 px border with a 14 px radius: the
  pixel (9,9) is white in swb, the background color in Chromium). A 1 x 1
  box with a border and a radius differs (Chromium (119,123,126), swb
  (76,76,76)). Older than M12. (M12 feature 4 review) The background color
  with `background-clip: padding-box` has the same fault: it uses the outer
  border radii instead of the inner ones. (M2 maintenance)
- CSS gradients have no dither. Chromium's pattern is the canvas's (`DITHER`
  in `crates/canvas/src/gradient.rs`): with it, 180 of 180 points of
  `rg-dither` `#a` and `#b` equal (132 and 130 with rounding). One function
  for linear and radial gradients would make most of the 8,571 points
  "within 2" equal. (M19 step 3)
- Tiled gradients, many copies: a gradient tile with more than 16 visible
  copies is rendered once at whole device pixels and scaled to its size, so
  fractional tiles differ from Chromium at the tile edges (`background-size:
  6.4px 100%`: up to 15 per channel; a 5.5 px tile with a hard stop: 3 to
  4). Render a group of copies whose size is close to whole pixels, or draw
  the copies of a row with one shader. (M13 feature 2b review)
- Tiled backgrounds at fractional positions: tiled gradients and images
  differ from Chromium, in square and rounded boxes alike (1,900 of 3,400
  points of a tiled image by more than 24 levels). (M13 feature 2c review)
- Rounded clip under a fractional transform: the clip group of a rounded box
  snaps to device pixels before the transform. With `translate(.3px, .3px)`
  on a box at `top: 10.6px`, the rounded edge moves to 11.3 px while the
  fill stays crisp at 10.9 px; Chromium blends both rows. Snap after the
  transform, as the rasterizer does for fills, or not at all under a
  fractional transform. (M13 feature 2c review)
- `corner-shape` and text masks paint in one clip group around the whole box
  (a layer of the box size); only the plain rounded case is split at the
  corner rows. (M13 feature 2c)
- Conic gradients (M25 step 4, ADR 0067): a pixel center exactly on a hard stop
  at the start angle gets the color after it (Chromium: the color before, 9 to 17
  points of a box).
- Backgrounds and masks of an inline box over several lines: Chrome slices
  one box over the lines (`box-decoration-break: slice`); swb starts again on
  each line.
- `style`/paint: `clip-path: shape()`; `clip-path` in transitions and
  animations. A wrapped inline box with `clip-path` is clipped per fragment;
  the reference box should be the union of the fragments. `rect()` and
  `xywh()` with `min()`, `max()` or `clamp()` compute wrong `inset()`
  values: the conversion samples the `calc()` at 0 and 100 % and takes it as
  linear (`xywh(0 0 max(10px, 20%) 10px)`; keep the function in the computed
  `calc()`; Chromium not measured). Since 12b the paint bounds of rounded
  overflow clips and SVG clip groups include the hit regions, so a
  transparent link box can make the rasterizer allocate a layer that paints
  nothing (bounded by the extent; output unchanged). (M8 feature 12b)
- Masks: SVG `<mask>` references (they hide the box, as a missing target
  does in Chromium); `-webkit-mask-box-image`; `mask-clip: text` (painted as `border-box`);
  masks of inline boxes split over lines (each fragment uses its own
  positioning area); CORS mode for mask images; `mask-repeat: space | round`
  (painted as `repeat`). (M3)
- Raster of root canvas: a gradient `body` background on an `html` of height
  0 paints in swb and is white in Chromium (the review's case
  `rv-backdrop-filter-edge`). (M10 6b)
- GitHub repository page, small paint gaps: the avatars have square corners
  in swb, rounded in Chromium; the 1 px line under the repository tabs is
  missing (`box-shadow: inset`). Not rechecked since M13 (box-shadow work,
  ADR 0045); in one of ten Chromium runs the `react-app` had two elements
  fewer (not understood; `github_swb.rs` compares its counts within 3). (M10
  8b)

#### Text paint

- Wide text strokes: a text stroke wider than twice the font size is
  narrower than Chromium's (the work bound of ADR 0045). (M13 feature 2a)
- `background-clip: text` gaps: an inline box with `background-clip: text`
  that wraps paints the gradient per line; Chromium slices one gradient
  across the lines. `zoom`, `writing-mode: vertical-rl` and `::first-letter`
  do not exist, so their text clips differ. A gradient with
  `background-clip: text` differs from Chromium by up to 12 per channel,
  animated or not (the `shimmer` pixel test). (M13 feature 2c review,
  feature 3b)
- Text clip boxes: `<tr>` and column backgrounds and the root canvas paint
  `text` as `border-box`; a list marker is in the text mask (Chromium: not);
  SVG `<text>` is not drawn. (M13 feature 2c)
- Underline of large text: the underline and line-through of large text lie
  lower than in Chromium (60 px text: Chromium's underline at y + 69, swb's
  at y + 75). (M13 feature 2c)

#### References of a tree (ADR 0204)

- `marker`, `marker-start`, `marker-mid` and `marker-end` in inline SVG are missing (2 of the 87 cases in shadow trees, and in documents).
- `url(https://host/page#id)` with the address of the page itself finds nothing; Chrome finds the element (charts of libraries that write the full address, pages
  with `<base>`).

#### SVG paint servers and masks (ADR 0194)

- `overflow` of a `pattern` (it always clips to the tile); `color-interpolation`
  (`linearRGB`); `href` of a gradient or pattern to another document.
- Images in the `mask` of an SVG element (`mask-image: linear-gradient(...)`): the
  layer has no effect; Chrome masks with it.
- The `<image>` element draws nothing. Drawing programs export photos as a pattern
  with an `<image>`, so a shape with such a pattern is empty.
- A change of the style of a definition takes a new layout; the paint-only path does
  not follow references.

#### Number, date and color fields (macOS, ADR 0195)

- The pieces of a date have no pseudo-elements (`::-webkit-datetime-edit`,
  `::-webkit-datetime-edit-fields-wrapper`, `-day-field` and so on): rules for them are
  valid and have no effect. `::-webkit-outer-spin-button` and `::-webkit-date-and-time-value`
  neither.
- `::-webkit-calendar-picker-indicator:hover` and other pseudo-classes after the four parts that
  swb has are valid and match nothing. Chrome 159 gives the part under the pointer its style.
- `showPicker()` on a date field with `readonly` does nothing. In Chrome it throws
  `InvalidStateError`.
- `color-scheme: dark` does not darken the fields, and the border of a field with a background of its
  own has two grays in place of a dark and a light side (all text fields; seen next to Chrome 159).
- Month names, placeholders (`mm/dd/yyyy`) and AM/PM are in English in every language.
- `<datalist>` has no list in a number, date or color field, nor in a text field.
- The icon of a date field is no stop of Tab. In Chrome it is, after the parts.
- A click on a day in the calendar, with a hand and not in a test, was not tried yet; nor
  VoiceOver in the fields.
- On Linux the fields are text fields as before: `swb_style::FIELD_PARTS`, and the window has no
  panels.

#### Images and decoders

- A failed `img` with `alt`: Chromium lays it out as an inline box with
  the alt text (91.5 x 18 for a short text), and a failed image with
  `width` and `height` attributes but no CSS size has no size from them;
  swb gives a box of 0 x 0 or of the attribute size. It shows wherever an
  image does not load: on the BBC fixture at widths other than 1280 CSS
  px, 137 of 138 image boxes differ and the page is 2256 px higher in swb
  (`tools/probes/zoom-images.json`, the `missing-*` cases). (M24 step 1c)
- AVIF: a page in a window decodes its images on other threads (ADR 0188).
  The cap of 16 Mi pixels (ADR 0055 section 4; up to 3.7 s at the cap) could
  go up to `MAX_PIXELS` there; a run without a window decodes on the page
  thread and still needs it. The `asm` feature of `re_rav1d` (needs `nasm`: the
  owner's decision) is the other way to speed it up. (M20 step 4a)
- AVIF: a malformed property of an item that swb does not use (a truncated
  `colr` of another item) fails the whole file; Chromium not measured.
  (M20 step 4a)
- `image-set()` ignores `type()`: it does not skip candidates of unsupported
  types (Chromium does; probe case `image-set-type-unsupported-first`).
  (M20 step 4a)
- AVIF and animated AVIF: AVIF inside SVG images (usvg does not decode it),
  animated AVIF, ICC profiles and HDR transfer functions. (M20 step 4a,
  ADR 0055)
- AVIF: an `ispe` that differs from the AV1 frame size: Chromium shows an
  image of the declared size (not a plain crop, not measured further); swb
  gives an error. (M20 step 4a)
- Animated images: setting `src` to the same URL does not restart the
  animation (Chromium restarts it for all users of the URL). The animation
  starts at the decode, not at the first paint (visible only for an image
  that loads out of view). (M20 step 4b)
- A GIF decoder of swb's own (about 400 lines) would remove most departures
  of ADR 0056 section 6: disposal 4, frames beyond the logical screen and
  the image that a first such frame widens, a 0 x 0 screen, the rows of a
  cut frame. (M20 step 4b)
- A truncated animated WebP: Chromium shows a transparent image of the
  canvas size, swb a broken image. (M20 step 4b)
- The Exif orientation of raster images inside an SVG image (usvg does not
  turn them; Chromium not measured), and `image-orientation: none`.
- SVG `<image href="a.gif">` inside an inline SVG: Chromium's answer is not
  known (probe case `svg-image` did not finish its load); swb shows the
  first frame. (M20 step 4b)
- A cache of decoded frames: swb decodes again from the first frame after a
  wrap or a late start. A play over 1 Gi units of work does not animate
  (Chromium plays it), and a late 4 Mpx animation catches up in up to 4.3 s
  of GUI updates. (M20 step 4b)
- An image with `opacity: 0` counts as in view and wakes the page at each
  frame change (Chromium keeps the time of hidden images too and draws
  nothing). (M20 step 4b)
- Repeated flushes at one virtual time give the animations that are behind a
  new 2 Gi units each (a page with `requestAnimationFrame` in virtual time
  pays about the real-time cost of its animations). (M20 step 4b)
- `drawImage` of an animated image in a headless page that has not painted
  since the frame changed gives the last painted frame (the first at the
  start): animations advance at a rendering update or a style flush for a
  paint (ADR 0056 section 4). Found by `gif-timing.gif` (a draw at 350 ms:
  red, the first frame); Chromium draws the current frame (not measured
  again). Advance the image's animation in `drawImage`. (M20 step 8)
- GIF in SVG images: a GIF without a color table inside an SVG image
  (decoded by `usvg`, not by `swb_paint::image::decode`) still fails. No
  engine test loads Leaflet's `emptyImageUrl` as a tile. (M12 feature 2)
- Paint, images: only single images are drawn into the pixel-snapped
  rectangle. A tiled image, and a `no-repeat` background whose tile is
  smaller than its area, use the unsnapped tile. `background-size: cover`
  and repeated backgrounds differ more: Chromium fades the image edge to
  transparent, swb pads it. An SVG image is rendered at the unsnapped size
  and then drawn into the snapped rectangle (resampled by up to 1 px). (M5)
- Ars: the avatar at (64, 572, 75 × 75) in the full-page comparison shows
  another image in its circle (Chromium: a beige placeholder grid; swb: a
  teal one). Check the selected `srcset` candidate and the decoding. (M5)
- `<img>` and video posters with `border-radius`: `replaced_image` clips to
  the content rectangle, not by the radius, so they are not clipped by it;
  the video's content is. The same clip would fix `<img>`; check it with a
  probe first. (M14 feature 7a; M13 feature 2c) Done for `<img>` (M25 step 4,
  `img_radius_clip.rs`).

#### Canvas 2D

- Canvas 2D strokes, closed hairlines with round or square caps: Chromium
  moves the closing segment by about the cap length; swb's model made the
  closed arcs worse (16 keys above 81 levels). Data needed: closed polygons
  with the first segment at several angles and lengths, closed arcs. The
  game sets `lineCap` back to `butt`. (M19 step 2, ADR 0052)
- Canvas 2D strokes, Bézier: no single cut fits both the S curve and the
  loop (`bezier_loop_w3` 95). Data needed: the edges of stroked Béziers
  with `isPointInStroke`, as `stroke-edges-of-circles`. The hairline Bézier
  rule (a power-of-two step count) rests on one key. (M19 step 2)
- Canvas 2D strokes, dash ends on curves: Chromium's are within about 0.1 px
  of the measuring-polygon rule (40 to 76 levels at dash ends). (M19
  step 2)
- Canvas 2D strokes: Chromium's coverage of sloped stroke edges (about 3 %
  thinner at 45 degrees, width 3) and of widths just above 1; its round
  caps; the hairline corners of `strokeRect` below width 1; tiny dashes: no
  rule found. (M19 step 2)
- Canvas 2D paths: small circles differ by up to 81 levels of alpha at edge
  pixels (Chromium's are squarer than a regular polygon and cover the bottom
  rows less than the top; a closer fit needs more probe data of small
  circles); quadratic and cubic curves have no probe data (only the textbook
  bound); closing a one-point subpath does nothing (strokes will need it);
  the 16 sub-scanlines per row are off by up to about 6 levels from the
  exact area for edges that are not on sixteenths; nested mask clips cost
  one mask each (a clip past the memory budget clips everything); the number
  of segments of a cubic curve is chosen, not measured; a path under a
  singular matrix adds nothing (Chromium's rule for curves not measured).
  (M18 step 3) Radius below 10: the outline keeps the path's 16-sided
  polygon; data between radius 10 and 12 would place the bound better. (M19
  step 2)
- Canvas 2D not implemented: `captureStream`, `transferControlToOffscreen`
  (M26 step 8b). (M19 step 2, M18 steps 3 and 4; the text and path members
  came in M26 step 7, shadows, `filter`, `toBlob` and the JPEG and WebP
  exports in step 8a)
- Canvas 2D effects (M26 step 8a, ADR 0071 sections 5 to 7): the blur of a
  thin or small shape keeps more of its peak in Chromium (1 px point at
  `shadowBlur` 2: alpha 57 against 37; the edge of a wide shape matches a
  deviation of 1 within 3 levels, the point needs about 0.8, so one linear
  kernel does not give both; cause unknown: probe points and lines of 1, 2
  and 4 px at `shadowBlur` 1 to 8), and `shadowBlur` 1 differs by up to
  40 levels at the edge; a JPEG has no chroma subsampling (Chromium: 4:2:0,
  up to 172 levels off at sharp color edges) and a WebP is always lossless
  (Chromium: lossy below quality 1); a `drop-shadow()` with `currentcolor`
  does not taint the canvas (Chromium 148 does). A `url()` filter does nothing
  (Chromium: also nothing for a missing or data URL target; a reference to an
  SVG filter of the page is not measured).
- Canvas 2D text: the system fonts are not hinted as in Chromium;
  `font` with viewport units or `rem` uses a viewport of 800 x 600 and a
  root of 16 px. (M18 step 4) Text with right-to-left runs is not reordered
  (an Arabic word is shaped left to right and its ink box differs from
  Chromium's by up to 2 px; `measureText` and `fillText` of mixed text), and
  the units of `letterSpacing` that need the viewport, a container or the
  line height (`vw`, `cqw`, `lh`, `cap`) are accepted and count as 0. The
  font getter writes `oblique 10deg` as `italic`; Chromium writes nothing.
  (M26 step 7) Data needed (no Chromium on the machine in the fix round,
  so not measured): `letterSpacing` and `wordSpacing` of 1e7 px and above
  (swb clamps each to +-1e6 px; Chromium's limit is unknown), and
  `ex`/`ch` spacing in a font whose x-height or "0" differs much from the
  common one (the unit ratios of the font are used; one case would confirm
  them). (M26 step 7 fix round)
- Fonts of scripts (M26 step 4, ADR 0051 section 13, departures of
  `crates/engine/tests/font_faces.rs`): `FontFaceSet` is a global (Chromium has
  no interface object: the generator has no `[LegacyNoInterfaceObject]`);
  `calc()` in a `FontFace` descriptor reads back as written, and `oblique
  1turn`, `"wght"` without a number and `url(` without
  `)` as a source (Chromium: an empty URL) do not parse; the parent of the
  prototype of the set's iterators is `%IteratorPrototype%` (Chromium 148: a
  different object); the set of a frame takes no face of another
  document, and a face of a frame that went away has the status `error`; the
  face objects of the rules stay when the sheets change (Chromium makes new
  ones); the setters of a rule's face do not change the matching.
- Canvas 2D (ADR 0051 "Departures"): rotated fills use the exact area as
  coverage, Chromium supersamples (up to 38 levels at an edge pixel); one
  cell of `color-dodge` (Chromium's approximate reciprocal); nearest-pixel
  scaling at a device pixel whose centre is exactly on a source pixel edge
  (10 points in the probes); `image-rendering: auto` scales a canvas up
  bilinear, Chromium with another filter (175 where bilinear gives 170);
  `-webkit-optimize-contrast` draws as `auto` (not measured); the system
  color `Highlight` in `fillStyle` (swb #b5d5ff, Chromium's canvas value
  rgba(0, 65, 198, 0.8)); partial coverage under operations other than
  `source-over` is a linear mix (not measured); `{alpha: false}` canvases
  are forced opaque only at the start and by `clearRect` (M23 step 8c:
  `putImageData` of transparent pixels leaves them transparent, and the
  page's background shows through; HTML fixes the alpha of such a canvas
  at 1, not measured in Chromium); `getImageData`
  with `colorSpace: 'display-p3'` labels sRGB pixels without a conversion.
  (M18 step 2a)
- Canvas 2D `drawImage`: `globalAlpha` on images is one level off in some
  cells of `source-over` and four other operations (data in probe case
  `image_alpha50`; no formula found); the change from nearest to
  anti-aliased below one pixel is measured at 0.5 and 1.2 only; the choice
  of `medium` or `high` for a scale up on one axis and down on the other is
  not measured; rotated image edges (SVG `<img>`, `ImageBitmap` and
  `OffscreenCanvas` sources: M26 step 8b; `<video>` sources and CORS images: done
  here); a canvas drawn
  into itself copies the whole bitmap (the source rectangle and 2 px
  would do). (M18 step 2b)
- Canvas 2D exports (M26 maintenance): the skip warning of a PNG export
  that the budget refuses names `toDataURL` also for `toBlob`
  (`canvas/src/png.rs`); a JPEG or WebP export whose memory does not fit
  gives `data:,` or `null` without the collection and retry that bitmaps,
  patterns and canvases make (`canvas_blob.rs` `encode_lossy`; measure
  what a page that frees canvases only by garbage collection gets in
  Chromium before a change).
- Canvas 2D bitmaps and SVG images (M26 step 8b, ADR 0071 sections 8 to 10): an SVG image
  without a `viewBox` and without both a width and a height draws the percentages of its
  content against 100 px (usvg) instead of the size at which it draws (the fix is a root
  size from the canvas before the tree is made, or a viewport in `SvgImage::render`);
  `<text>` and `foreignObject` of SVG images are not drawn; `<img crossorigin>` makes no CORS
  request (the fork's f244f73e has it); an SVG render has no work budget per task (the time of
  the task bounds a loop of renders); `createImageBitmap` of a whole SVG image whose rounded
  size is past the limits of a bitmap (32,767 a side, 64 Mpx) rejects, where Chromium 148
  makes 100000 x 100 and 20000 x 20000 (a bitmap of a vector image that it draws lazily); no video frame as a source of `createImageBitmap` and
  `drawImage`; `ImageBitmap` and `OffscreenCanvas` are no message values
  (`postMessage`, `structuredClone`, transfer), no `transferControlToOffscreen`; `WebGL`,
  `bitmaprenderer` and `webgpu` on an `OffscreenCanvas` answer `null`; `FontFace` is missing in
  workers.
- Canvas 2D in workers: each worker that draws text builds its own system `FontContext`
  (fontconfig source, face and family caches, loaded font data): measured about 6 MiB RSS
  per worker (2 workers 83 MiB, 30 workers 256 MiB, 300 workers 550 MiB; at most about
  0.8 GiB at the limit of 128 threads). A shared context needs a `FontSource` behind a lock
  and faces and instance tables that several threads read (`FontContext` is one mutable
  cache with `&mut self` queries): a large change in `swb-text`, left out of M26 step 8b.
  (M26 step 8b)
- Canvas 2D gradient dither: the pattern is anchored at the canvas's device
  pixel (0, 0) and measured only for fills at the origin. A fill at an
  offset that is not a multiple of 8, with `globalAlpha` or under a
  transform has no probe case (add one, for example `fillRect` at 3, 5 with
  `globalAlpha` 0.5). The operations other than `source-over`, `lighter`,
  `multiply`, `screen` and `destination-out` blend the dithered bytes (not
  measured). (M18 step 5)
- Canvas 2D speed: the voxel game's hit flash (a radial gradient over 1280
  x 720) still takes 17 ms (unit test), so the idle case's mean `drawHand`
  is 10.4 ms. Ideas: fewer instructions in `Sources::graded_at` (`f32::clamp`
  with its NaN rules, the table's saturating casts); the coverage of a
  whole-pixel rectangle per line instead of `Shape::at` per pixel.
  (M23 step 6)
- Canvas 2D speed: rotated nearest draws could lose about 1 ms more of the
  hand's 6.6 ms (the transitions of each source axis apart, fixed-size
  buffers in the clip of `polygon_shape`, the spans of each line from the
  coverage map). The `low` filter under a rotation samples each pixel (no
  runs). (M23 step 6)

#### SVG

- SVG text and the time text of the media controls take their line metrics at
  scale 1 (`layout/src/svg/text.rs`, `layout/src/media.rs`), not at the scale
  of the page: on macOS and with a page zoom a baseline can be off by up to
  0.5 CSS px. (merge of M24)
- SVG text (ADR 0050), in the order of the likely need: the text API of
  `SVGTextContentElement` (`getComputedTextLength`, `getNumberOfChars`,
  `getStartPositionOfChar`, `getExtentOfChar`, `getSubStringLength`,
  `getCharNumAtPosition`; the pieces have the advances); `<tspan>` boxes
  for `getBBox()` and hit testing; `dominant-baseline`,
  `alignment-baseline` per element and `baseline-shift` (the baseline of
  the whole text is that of the first piece); `rotate` on glyphs and
  `textLength`; `direction: rtl`; text decoration and `paint-order` (also
  for shapes); `<textPath>`; synthetic bold of
  outlines; Chromium's box includes the ink overhang of a glyph and is
  measured at the font size that the transform scale gives (up to 1 px in
  `getBBox()`); text in SVG image files (resvg has no fonts there).
  (M17 step 2)
- SVG lengths (not verified): `parse_length` in
  `crates/layout/src/svg/mod.rs` tries the mixed form `calc(Apx + B%)`
  (made for SMIL values) for every length attribute, so a static
  `<rect width="calc(10px + 50%)">` now draws with that width; before M17
  `svgtypes` refused it. Probe Chromium; if it ignores a static `calc()` in
  a geometry attribute, accept the mixed form only for animated values.
  (M17 maintenance review)
- Strokes of circles have 2 % to 4 % more ink than Chromium's (the rings of
  the clock, measured on `motion-t61`); the clock's ink is 1.0 % to 1.3 %
  above. When this is fixed, lower `INK_TOLERANCE` of
  `crates/engine/tests/smil.rs` (1.5 %) to about 1 %: now it leaves almost
  no margin above the bias. (M17 step 3a)
- Hairline offset curves (width of a pixel or less) stay at tiny-skia's
  resolution; a dash on a circle ends up to 0.2 px before Chromium's (its
  circle measure is 0.1 % to 0.16 % short, swb's is exact);
  `getTotalLength()` of a circle is 0.1 % above Chromium's. (M17 step 2)
- Inline SVG has no filters (`feGaussianBlur`, the shadows of the OSM pins on the
  map). (M12 feature 3)
- Inline SVG details: a nested `<svg>`, and the `refX`, `refY` and
  `clip-path` of a `symbol`, are ignored (not measured); percentages in the
  `transform-origin` of a symbol are not measured. A `use` of a symbol with
  `width=0`: Chromium's box dump gives the content box untransformed at
  (0,0), swb a zero box. (M12 feature 3)
- Inline SVG beyond parts 1 and 2 (ADR 0023): the geometry properties in CSS
  (`r`, `cx`, `cy`, `x`, `y`, `width`, `height`, `rx`, `ry`, `d`; Chromium
  lets `r: 40px` override the attribute), nested `svg` and `symbol` (also as
  a `use` target: Chromium gives a `use` of a `symbol` with `width` and
  `height` the viewport of the symbol, and its content clips to it),
  `image`,
  `foreignObject`, `switch`, markers, `paint-order`,
  `context-fill`, the `miter-clip` and `arcs` joins. The boxes of `text`,
  nested `svg`, `symbol`, `foreignObject`, `image` and `switch` are missing
  in the box dump (probe cases `box-other`, `box-switch-text-nested` and
  `box-use`: Chromium reports `text` with its glyph box, `foreignObject` and
  `image` with their x, y, width and height, `switch` as a group, and nested
  `svg` and the use of a `symbol` with the box of their content). (M4)
- `clip-path` beyond ADR 0023: the snapping of a clip rectangle of an
  SVG clip path to device pixels, not anti-aliased (case `clip-frac`). (The
  basic shapes on SVG elements and HTML boxes: done in M8 feature 12b.) (M4)
- Inline SVG anti-aliasing: tiny-skia's coverage differs from Chromium's on
  thin curved shapes (the Ars ring icon has 7 % more ink in
  `tools/probes/inline-svg.json`, case `ars-icon`), and a group opacity of
  0.5 composites at 128/255 where Chromium uses 129/255 (also for CSS
  `opacity`). (M4)
- Paths (inline SVG, polygons) whose device bounds exceed the 32-bit range
  are not drawn: tiny-skia rejects them. Clip such paths to the visible area
  before rasterizing, if a page needs it. (M4)
- SVG images: percentages in an image without a `viewBox` and without a size
  are of 100 px (`usvg`), not of the size at which the image is drawn;
  `<text>` is not drawn (no fonts in resvg); non-UTF-8 sources
  are rejected; `list-style-image` is not drawn (also for raster images);
  percentages inside an SVG without `viewBox` and absolute size resolve
  against 300×150; `ex` is half an `em`; decoding and rendering run on the
  page thread (up to about 0.6 s per rendering and 1.2 s per frame for
  hostile files); whole tiles are rendered, not only the visible part. On a
  hostile page, images beyond the per-frame budget stay blank or blurred
  until a repaint. The limits mirror resvg, usvg, roxmltree, svgtypes and
  simplecss as pinned in `Cargo.toml` (kurbo through `Cargo.lock`): an
  update of any of them needs the same adversarial review. (M2)
- Paint: `filter` on shapes and groups inside inline SVG; SVG `filter`
  elements and `filter: url()`. (M8 feature 12c)

#### Layers, paint order and compositing

- Blend isolation: a blend group that does not fit into the layer budget
  draws without its blend mode. (M12 feature 4; the missing `isolation`
  property is in the style item)
- `backdrop-filter`: a box inside a rotated, scaled or skewed group gets an
  empty backdrop (the nested rasterizer has only the layer; read the parent
  surface through the inverse matrix; a tiny ancestor rotation such as
  `rotate(0.01deg)` removes the blur). The backdrop ends at the surface
  edge, while Chromium reads the content beyond the viewport when the box
  reaches past it. In a viewport frame (the GUI) a tall box shows a band of
  mirrored blur at the window edges that changes while the page scrolls (30
  px stripes, a 200x1500 box with `blur(8px)`, viewport 400x300, pixel (100,
  295): viewport frame 255, full page 183). Fix: paint the backdrop root
  beyond the visible area for the reach of the blur. Full-page screenshots
  mirror at the strip boundaries; multi-line inline boxes are not measured.
  `drop-shadow()` at the box edge: Chromium mirrors the backdrop once and
  runs the whole function list on the extended image; swb mirrors per blur
  and crops after each function (94 against 105 in the probe; fix: extend
  once by the reach of the list, which costs the corners and a second budget
  check). `will-change: transform`, `perspective` and (for absolute boxes)
  `position` make a containing block in Chromium 148, inert in swb;
  `will-change: filter` on an inline box or the root element is not
  measured; opacity together with a mask, `clip-path` or `filter` on the
  same box uses one group; no pixel points for Ars Technica's sign-in
  overlay. The blur costs 3 ns per pixel and pass (scalar code): 18.7 ms of
  the 36.5 ms frame with Ars Technica's dialog. (M9 feature 5)
- Paint order of non-positioned stacking contexts: a box with `opacity`
  below 1, `mask` or `clip-path` that is not positioned paints in the
  foreground (inline content) phase, in normal-flow order. CSS paints it
  with the z-index 0/auto layer in tree order, so a positioned sibling
  earlier in the tree paints below it in Chromium and above it in swb. Also,
  outlines paint after each box, not in a last phase, and the image of a
  block-level replaced element paints with its background. (M8 feature 12b;
  M3)
- Opacity layers in HTML: each `opacity` below 1 makes a layer of the size
  of the box's paint bounds, with no limit on their number or total area
  (2,000 absolutely positioned 1200x800 divs with `opacity: .5` take 7.6 s).
  Inline SVG limits its layers (256 per document, ADR 0023); HTML needs a
  limit on the layer area per frame, with a fallback (no layer, or the
  opacity on each child) for the rest. (M4)
- Paint: `z-index` on non-positioned flex and grid items does not create a
  stacking context. (M3)
- Raster cost of dense paths (ADR 0023, part 3), beyond items 7 and 8.
  The model charges at least the measured time for all measured families,
  but slanted edges whose spans change between the sample rows of item 8
  are estimated, not bounded. It can reject a path that draws within the
  budget:
  - Item 8 cannot see rounding and sub-pixel position: diagonal hatching
    of 1,000 thin filled lines (106 ms) and the area under a chart of
    20,000 points (0.6 s) are rejected; paths of many small dots or
    rectangles are charged 1.7 times more than after item 7. SVG images
    count spans without a pixel grid: `svg-many-dense-paths` renders at
    33,000 instead of 120,000 px. An SVG image with a stroke of more than
    100,000 dash array entries is rejected (inline, such a stroke is drawn
    solid).
  - Decoding an SVG image of very many segments (parse, sweep, bound)
    costs about 40 ms per 250,000 segments outside the counting budget,
    with no limit per document: 100 such images take about 4 s. The
    counting budget goes to the images in load order.
  - Charged too much (false positives): the weights are rounded up to the
    slowest case of each kind, so a path is typically charged 1.5 to 3
    times its time, and up to 10 times for some kinds: 20,000 horizontal
    hairlines of 1,200 px (428 ms real, charged 4.8 billion units, budget
    2 billion) are rejected, because vertical and curved hairlines cost 60 ns per
    pixel and a horizontal one 18 ns.
  - An SVG image counts every stroke as an outline, because the hairline
    case depends on the rendering size: a noisy chart of 40,000 points with
    a thin stroke in an `<img>` is rejected (20,000 points get a lower
    resolution), while inline it draws in 0.4 s.
  - Constants come from one machine and tiny-skia 0.12.0; measure again
    after an update. The measuring programs of items 7 and 8 are not in
    the repository: add one to `tools/` (`CLOCK_THREAD_CPUTIME_ID`, the
    counts and work of `edges.rs` and `spans.rs` next to the time).
    `just hostile` still has
    `inline-svg-opacity-layers` at 2 s (limit 5 s).
  - Hit testing has a work budget per call (40 ms), but no bound per frame:
    cache the last result per (point, display list) if pointer events over a
    dense clip path become a problem.
- 3D transforms (M28 step 7, ADR 0077 section 11, "Departures"): the planes
  of a 3D context that cross are not split (the order comes from their
  centres; Chromium splits them); `contain: paint` and `content-visibility`
  flatten a 3D context, as CSS Transforms 2 says, where Chromium 148 keeps
  it; a sticky box in a 3D space is not a plane. The probe cases are the
  rows of `DEPARTURES` and `OTHER_DEPARTURES` of `transforms_3d.rs`. (M28
  exit)

### JavaScript engine

#### Heap, memory and GC

- Script source text and the heap: the heap does not charge the source text
  of a script after its top-level code is collected (older than M8): the
  functions keep the text alive, but no code object counts it (13 MiB on the
  YouTube page). Charge it through the shared source (ADR 0028). More
  leftovers of the M6 spike (not checked whether M7 or later fixed them):
  arenas give back only the free tail (`Arena::sweep`); `own_property_keys`
  returns an unaccounted vector; the value stack is not counted in the heap
  limit (bounded by the stack limit); the realm flag for array prototypes is
  open. (M20 step 1; M8; M6 step 3.3 and 3.4)
- Heap accounting: the heap policy counts free slots as live. The string
  arena keeps free slots in the middle and counts them as live, the
  collection threshold is twice the live size, and `live_bytes` counts each
  arena's slot vector with its whole capacity, so one live object at a high
  slot after a burst of garbage can raise the collection threshold up to 10
  times. 2 million appends of `'ab'` keep 7.3 MB after a collection for 4 MB
  of text; the `toLowerCase` row of `vm_bench` has 1 or 7 collections by
  this effect (time varies by about 8 %); with a heap limit of 64 MiB,
  240,000 objects that become garbage stop a later allocation of 12 arrays
  of 250,000 elements, which fits without them. After a burst of garbage a
  page can see a failed allocation of hundreds of MB (`typed_hostile.rs`
  `endless_sources_end_at_the_deadline` collects before each source for this
  reason). Options: compact the free list, leave free slots out of the
  threshold, allocate from the free list only after a collection, or compact
  the tail when a reservation fails. (M7 5a, 7a and 13a) On the YouTube page
  the counted heap holds about 100 MiB of free slots after the app's render
  burst (1.68 million object slots for 785,000 live objects), and the
  threshold of the next collection is twice that count. (M20 step 3b)
- The heap's `html_dda` flag stays set after the first object with the
  slot: on such a page every truth test, `typeof` and `==` of an object
  reads the object (+15 % in a loop of only these). A count of the live
  objects with the slot would clear it again. (M20 step 6c)
- `Realm collection` (priority): realms of removed frame documents stay
  until their runtime ends, and the budget of 256 counts them (ADR 0031
  "Budget of realms"). A long-lived page that replaces same-origin frames
  with scripts stops running scripts in new frames after 255 of them (600
  frames made, read and removed one after the other: 255 scripts ran). The
  budget is per runtime (one per origin of a page). Needs: a realm that is
  reachable only from live objects instead of a root, reuse of its index in
  `HostSlot`, and the release of its `DocState`. (M9 feature 12b1 review)
- `js`: `HOOK_WEIGHT` is the proxy weight (2 KiB), not measured. (M8)
- A smaller record for stubs: about 450 bytes each with the code object,
  15.7 MiB on the YouTube page. (M20 step 3)
- Adding keys past the 8th to a shape in a loop is 5 to 9 % slower since the
  key index belongs to the key list (step 3a): the new key is found in the
  list's index beyond the shape's length. A per-list mark "no key beyond
  this length" would remove it. (M20 step 3)
- Weak collections (M7 9b):
  - The host asks `Runtime::pending_finalization_cleanups` after its
    tasks (polling); the host-hook trait of ADR 0026 section 12 has no
    "schedule finalization cleanup" yet. The integration ADR decides.
    The host must also call `run_jobs` or `clear_kept_objects` after a
    script or a job that threw.
  - The per-collection cost of a weak table or a registry is linear in
    its size, also when nothing in it died; a generational or
    incremental collector needs remembered sets for weak tables.
  - The collector's memory for the ephemerons (the waiting lists, the
    bit vectors) is allocated without the heap-limit check. It is at
    most proportional to the entries with unmarked keys.
  - `heap_bench`: the pause for 1M reachable objects is about 5 % slower
    in wall time (16.9 → 17.7 ms) with 7.5 % fewer instructions. Measure
    cache misses if it persists.
  - `console.log`: Node prints an object with no entries in full at any
    depth (`{ a: { b: { c: {} } } }`, `MM(0) [Map] {}`); swb prints
    `[Object]` and `[Map]` past depth 2 (done for `WeakRef` and
    `FinalizationRegistry` only).
  - Spread or `for`-`of` over `new WeakSet()` or `new WeakMap()`:
    Chromium 148's `TypeError` names the expression (`WeakSet is not a
    function or its return value is not iterable`); swb gives its
    generic message. Check other `new X()` expressions.
  - Remove `WeakMap` from the EXCLUDED lists of `gen-proxy-cases.js`,
    `gen-collection-cases.js` and `gen-iterator-cases.js` (no snippet
    there uses it).
- `Map` and `Set` (M7 6b): a table of 1 to 4 entries costs about 300 bytes.
  `console.log` of Map and Set iterators shows them as ordinary objects
  (Node.js: `[Map Iterator] { 1, 2 }`), and a Map without a prototype as
  `Map(1) {…}` (Node.js: `[Map(1): null prototype] {…}`). A table of 2^24
  entries with one deleted grows its index to 2^26 slots on the next insert,
  and with the default heap limit of 1 GiB that ends the script (Chromium
  adds the entry). (String key hash and array destructuring over a map: done
  in M7 13d and 13e.)

#### Modules and script loading

- Modules, JSON and CSS: import attributes with `type` (JSON and CSS
  modules) are rejected with `TypeError: Unsupported module type 'json'`, a
  text that Chromium has no reason to give (ADR 0034; GitHub uses none). The
  probe tool cannot serve `resources` in subdirectories (a name with `/`);
  the module cases use a second origin instead. (M10 ADR 0034)
- Module details, `data:` and `import.meta`: `import('data:...')` settles
  after the timers queued with the call, because the loader's worker thread
  delivers the `data:` response (Chromium decodes it in an earlier task;
  case `import-call-timing-data-after-load`); complete `data:` script
  fetches without the thread. `import.meta.resolve` converts a non-string
  argument lossily, so a lone surrogate from its `toString` resolves
  (Chromium fails). An `import()` in flight at a Stop rejects at once, not
  in a later task. (M10 3b-1)
- Module link errors in cyclic graphs (cases `msg-cycle-*` of
  `tools/probes/web-module-graph.json`): Chromium reports a cycle of `export
  {...} from` entries as `SyntaxError: Detected cycle while resolving name
  'N' in 'S'` at the cycle entry that points to the module whose entry
  closes the cycle (a self-loop: at that entry); swb reports `The requested
  module 'S' does not provide an export named 'N'` at the entry that closes
  the cycle. Chromium also checks a strongly connected component from its
  first module down (swb: post-order, as the specification), so the first
  error of a cyclic graph can differ. A cycle through an `export *` edge
  gives "does not provide" in both. Only the console text of a graph that
  fails in every browser differs. Not measured: the text of a namespace
  binding in its dead zone that the `JSON.parse` reviver reads. (M10 3a-1)
- Active script search: each `eval` and `Function` call scans the frames
  from the top until a frame's code has a script or module. Code without one
  (only the automation API's `evaluate` since 3b-2) scans the whole stack:
  200,000 `eval` calls at the depth of 9,999 frames take 2.6 s instead of
  0.6 s. Bounded by the stack limit. Fix: keep the effective referrer in
  each frame (also for resumed generator and async frames), if a profile of
  a target shows the scan. (M10 3a-3)

#### Language semantics and conformance

- Assignment to a parenthesized function name: `(fn) = function () {}`
  gives the function the name `fn`; a parenthesized target must not name
  it (test262 `language/expressions/assignment/fn-name-lhs-cover.js`).
  Not checked whether a later change fixed it. (M7 exit)
- Strict `undeclared = (this.undeclared = 5)`: swb resolves the global at
  the store, as V8 does; the specification resolves it before the right
  side (test262 `identifier-resolution/assign-to-global-undefined.js`).
  Known failure; decide to keep the V8 behaviour. (M7 exit)
- `js-syntax`: the parameter of a `catch` clause and its block share one
  scope, so a closure in a default of a parameter pattern sees the block's
  lexical declarations (test262
  `statements/try/scope-catch-block-lex-open.js`). A fix needs a separate
  block scope and moves the early errors of §14.15.1 and Annex B.3.4 that
  now rely on the shared scope. The bindings of a catch parameter pattern
  also have no dead zone: `try { throw [] } catch ([e = (() => f)(), f]) {}`
  throws a `ReferenceError` in Node.js and nothing in swb (13e review). (M7
  3b)
- Calls (M7 13b):
  - Arguments objects of sloppy functions with non-simple parameters
    (defaults, rest, patterns) have `callee` as a data property; the
    spec (§10.4.4.6, `CreateUnmappedArgumentsObject`) and V8 give the
    `%ThrowTypeError%` accessor.
  - An arguments object costs about 0.21 µs (`node --jitless` 0.04 to
    0.06 µs): three allocations and one cell per mapped parameter;
    `arguments[i]` takes the generic `[[Get]]` (about 230
    instructions), a fast path for dense elements would halve it.
  - The interpreter loop spills the frame base, the stack length and the
    operands: about 12 instructions of dispatch per bytecode instruction
    and 9 per register access. Not tried: a local slice of the
    instructions with an outer loop for frame changes. The frame record
    is 128 bytes; `extra_args` and `new_target` could be smaller.
  - A call of a chain of 100,000 bound functions ends with "Invalid
    string length"; Node calls it (13b review; also at 13a).
- `[[VarNames]]`: the global environment does not record var names, so a
  later `let` of a name whose configurable property existed before a `var`
  (or a B.3.2.2 var) is allowed; the spec throws a `SyntaxError`. (M7 3f,
  older)
- Global declarations: GlobalDeclarationInstantiation throws a `SyntaxError`
  (V8's choice) where test262 wants a `TypeError`
  (`global-code/script-decl-func-err-non-*.js`). (M7 3e)
- `null[key] op= v` converts the key before the null check (M7 3e,
  `compound-assignment/S11.13.2_A7.*_T1`, about 30 tests).
- `js`: errors raised by natives are created in the realm of the catching
  frame; `eval` returns an approximate completion value. (M6 maintenance
  review; the `console.log` format specifiers are in the console item)
- Legacy `caller` and `arguments` of sloppy functions: V8 gives sloppy
  functions own `caller` and `arguments` properties (`f.caller` is the
  calling function or `null`); swb follows the spec, so `f.caller` reaches
  `Function.prototype.caller` and throws a `TypeError`. Old code that walks
  `arguments.callee.caller` breaks. No target script uses `.caller`; decide
  when one does. (M7 2c)
- Generators (M7 7a): Chromium ends a recursion of 5,000 generators through
  `yield*` with a `RangeError`; swb runs it, because its frame limit is
  10,000. (The `for`-`of` step over a generator: done in M7 13c.)
- Async functions (M7 7c):
  - Stack traces follow the `await` of an async function, but not
    `Promise.all`: V8's line `at async Promise.all (index N)` is
    missing. They also stop at a `then` and at `Promise.race`: for
    `await Promise.race([a()])`, Chromium shows `at a`, `at async b`;
    swb shows only `at a` (7c review).
  - Speed: 3.6 to 6.7 times slower than `node --jitless` (100k `await`s
    18 ms, Node.js 5 ms; feature 13).
  - For the engine integration ADR: a termination at the tick inside
    the resume of an async function drops that job, so the function
    stays suspended for good.
- Async iteration (M7 7d):
  - Messages of `for await` for operands that swb does not render
    (`{}`, `1 + 2`, `(0, 5)`): V8 renders the expression; swb says
    `undefined is not a function`.
  - `%AsyncIteratorPrototype%[Symbol.asyncDispose]` (Chromium 148) waits
    for explicit resource management (see above).
  - Speed: 5.5 to 9.3 times slower than `node --jitless` (100k values
    through `for await` over an async generator 81 ms, Node.js 15 ms):
    two jobs and 3 to 4 allocations per step (feature 13).
- Proxy (M7 9a):
  - Destructuring: the compiler resolves a keyed `var` binding target
    after `GetV`; the spec resolves the binding first (test262
    `keyed-destructuring-property-reference-target-evaluation-order-with-bindings.js`,
    which a `with` proxy makes observable).
  - A global read through a proxy on the prototype chain of the global
    object runs the traps without saving the pc, so the stack positions
    of errors in those traps are wrong.
  - A `construct` trap that is not callable: V8's message is "is not a
    function", swb's "is not a constructor".
  - A sloppy assignment to an undeclared name skips the `has` trap of a
    proxy on the prototype chain of the global object
    (`vm/global.rs`); ResolveBinding calls HasProperty first, and the
    strict path does.
  - A chain of about 2,000 proxies, or 1,500 with a script `get` trap,
    gives the `RangeError`. Measure Chromium's limit.
  - Speed: proxy operations are 5 to 8 times slower than in
    `node --jitless`. Possible: a cached "no trap" per handler shape, no
    handle scope per read.
  - `vm_bench` runs all programs in one runtime, so a change in the
    number of objects of a realm moves collections between rows (the
    `exec` row). Consider a new runtime per program.
  - Remove `Proxy` from the EXCLUDED lists of the older probe generators
    at their next re-probe (1 snippet in `js-arrays.json`).
- Interpreter details from the M6 spike (not checked whether fixed):
  each ordinary closure allocates its `prototype` object at once; an
  error that `finally` rethrows reports the offset of the `finally`
  block; catch code sits inline after the `try` block (one jump on the
  normal path); writes to index properties of String objects create
  own properties. (M6 step 3.4 and 3.5)
- `js`: `Object.assign` reads each source property with `[[GetOwnProperty]]`
  where the enumerable flag would do, so `Object.assign({}, window)` and
  `Object.getOwnPropertyDescriptors(window)` create every interface
  (correct, but slow). A creation near the heap limit does not collect first
  (it runs in a no-GC region), so with much garbage it fails where a
  collection would have made room; the runtime is then dropped as after any
  heap-limit stop. No test for the time limit inside a creation (the heap
  limit has one). (M8 lazy interfaces feature)
- `js`: `[[OwnPropertyKeys]]` of a host object with hooks lists stored index
  keys before stored strings; Web IDL lists the stored strings in creation
  order. Not observable while indexed definitions are refused. (M8)
- `Lexer::new` cuts the source at `MAX_SOURCE_LEN` without an error;
  `check_source_len` is the guard, and the examples skip it. (M6/M7)
- `join` and `String` of arrays nested 500 deep end with a `RangeError` (400
  work), because each level re-enters the interpreter through `ToPrimitive`,
  `toString` and `join`; V8 handles 1,000 (M7 6a).

#### Errors, messages and stack traces

- `js`: V8 says "Class constructor X cannot be invoked without 'new'" (with
  the class name); swb says "Class constructors cannot be invoked without
  'new'". (M8)
- `Error.prepareStackTrace` (V8) is not supported; a BBC script uses it only
  in an error path, behind a feature test. (M6/M7)
- Stack traces: V8 shows built-in frames (`at eval (<anonymous>)`, `at
  Array.map`); swb does not (since 2c). (M7 3e)
- Stack traces: a static method of an anonymous class is `Function.m` in V8
  and `m` in swb. (M7 3c)
- Messages: "Cannot assign to read only property 'y' of object '#<Object>'"
  names every ordinary object `#<Object>`; V8 uses the constructor's name
  for instances of classes and functions (`#<K>`). (M7 3c)
- Messages: the message for an incompatible receiver shows `#<Object>` where
  V8 shows `[object Array Iterator]` (the object text does not read
  `Symbol.toStringTag`). (M7 5b)
- Messages: `object_text` shows `[object Object]` for an object whose
  prototype is `null`; V8 also does so for an object whose prototype chain
  has no constructor (`Object.create(Object.create(null))`). Keys and
  sources in JSON messages are clipped at 1,024 units; V8's limit is not
  measured. (M7 5c)
- Bound function names: the 32,768-unit limit stops the 5,462nd `bind` of a
  `bind` result with "Invalid string length"; Chromium 148 binds 100,000
  times (measured 2026-10-16). Without the limit, the names are ropes, but
  the rebalance at depth 256 gives each rebalanced name its own flat copy,
  so 100,000 binds need 128 to 256 MiB (O(n²/256) code units). A rope form
  that shares a repeated prefix, or a name made when it is first read, would
  remove the limit. (M7 2a open item)

#### Built-ins, Intl and Date

- `Date` zone data: Debian's tzdata 2026f changes Morocco's rules (UTC+00
  after 2026); Chromium 148's data predates it, so the recorded values of
  `chromium_cases_casablanca` (`crates/js/tests/builtins_date.rs`) differ
  from swb's from 2026 on and in the zone names. The test skips the zone
  when the system's `tzdata.zi` is newer than 2026b. Measure the zone with a
  Chromium that has the new rules, then remove the skip. (M10 5c-2,
  2026-11-12)
- Left from the reviews of ADR 0166: a tag with more than about 25 variants is a
  `RangeError` a little earlier than in Chromium (the limit counts the language, script and
  region too); `Segments.prototype.containing` that goes backwards through a long text
  without line feeds is slow when the text is not ASCII (220 calls in 1.1 million
  characters: 3.2 s); `Reflect.construct` of an `Intl` constructor with a `newTarget` of
  another realm without a prototype object takes the prototype of the wrong realm.
- `Intl` (ADR 0166): calendars other than the Gregorian one (the default of
  `fa`, `th` and `ar-SA`); the locales `ak`, `am`, `kok`, `ml`, `pa`, `sd`, `te`
  and `uz` in the formats; the generic zone names in English
  (`shortGeneric`, `longGeneric`); the default locale from the system's
  settings, together with `navigator.language` and `Accept-Language`;
  `toLocaleLowerCase` and `toLocaleUpperCase` with `tr`, `az` and `lt`; the
  symbols of another numbering system in a locale without them (`en` with
  `arab`); locales beyond English in the formats on Linux
  (`intl::locale::EXTENDED`). The
  `TypeError` messages for a primitive receiver of the `format` getter and
  of `formatToParts` are not measured. Language tags: on Linux the older
  functions do not sort extensions, keywords and variants and do not replace
  aliases (`en-us-posix`). Zone names that differed before `Intl`
  too: `Australia/Lord_Howe` at 1970 (swb "Lord Howe Standard Time",
  Chromium "Australian Eastern Standard Time"), the short name of
  `Europe/Dublin` at 1970 (swb `GMT`, Chromium `GMT+1`). (M9 feature 3)
- BigInt size: `10n ** 300000n` throws "Maximum BigInt size exceeded";
  Chromium computes it. (M9)
- Numbers: the last bits of `Math.pow` and `**` (V8 has its own pow) and of
  the transcendental functions (the platform's libm). If a target depends on
  V8's results, write own code from the published algorithms; it also gives
  the same results on all platforms. (M7 4)
- Numbers: the lexer gives the digits of a decimal literal to Rust's float
  parser as one string, so a literal of 16 million digits builds a 16 MB
  string; `js_text::number` parses without the copy. (M7 4)
- `localeCompare`: a small table of alphabet positions for the extended
  Cyrillic letters (Ђ, Ѓ, Ї and others; ICU puts Ђ after д) and for other
  scripts, which go by code point when the call has no `locales` and
  `options` (with them, `Intl.Collator` has the order of CLDR). (M7 5d)
- `encodeURI` checks the room for the worst case of the rest of its input,
  so near the length limit it throws "Invalid string length" up to about 36
  KiB early (M7 5b).
- Built-ins of Chromium 148 that no M7 feature names: explicit resource
  management (`using`, `await using`, `DisposableStack`,
  `AsyncDisposableStack`, `SuppressedError`, `Symbol.dispose`,
  `Symbol.asyncDispose`, `Iterator.prototype[Symbol.dispose]`; test262
  feature `explicit-resource-management`) and `Error.isError`. Add them when
  a target uses them, or after M7. (M6/M7 found 2026-10-16)
- Date (M7 12a):
  - The KNOWN items where swb follows the spec and pages see V8:
    fractional `getTimezoneOffset` for old local mean times, the
    `toString` round trip for years below 100. (12b reads
    `"2000-02-30"` as March 1, as V8 does.)
  - The zone-dependent snippets use instants after 2026 (2100, 2400,
    1e14, the `realworld` loop to 2040): a tzdata change of the future
    rules of New York, Berlin, Adelaide or Lord Howe would break the
    test although swb is right. Move them to a `future` group that runs
    in UTC, Kolkata, Apia and New York only, with a comment on the
    tzdata-sensitive groups. The tests need the system tzdata with the
    22 zones of 12b.
  - Test data: the seven expected files repeat the same snippets
    (450 KB each); the `setters` group is half of the snippet bytes,
    and running it in four zones instead of seven cuts about 20 %.
  - `toString` (1M calls 593 ms after 12b, which took the
    allocation of the name away; a zone without a CLDR name still
    builds `GMT+01:00` for each call). `Date.now()` is 3.3 times and
    `new Date(t).getFullYear()` 2.7 times slower than `node --jitless`
    (call and allocation costs, feature 13).
  - The fallback to UTC without a zone database has no test, and the
    shell installs no logger, so its warning is not visible there.
- Date (M7 12b):
  - The `toString` parser of 12a reads any name in parentheses that
    ends with `)`; Chromium needs balanced parentheses
    (`(Eastern Sta)ndard Time)` is NaN there).
  - Chromium's quirks that the named forms do not read (KNOWN, ADR 0027
    section 8): a number alone as a month or a year (`Date.parse("5")`,
    `new Date("5")`), minute or second 60, offsets above 23:59, `h:`
    clocks, stray tokens after a date. Add a form only when a target
    needs it.
  - The end of the equivalent-year range (2^31 seconds) is not proved by
    a probe: no zone with year-dependent rules changes near 2038-01-19.
  - The names depend on the system tzdata: where its offsets differ from
    ICU's data (local mean times, `Africa/Casablanca` 1984 and 1985,
    `America/Vancouver`), the names differ too.
  - Alias zone names (`US/Eastern`, `Asia/Calcutta`, `GB`, `Japan`,
    `Europe/Kiev`) are unknown to `TimeZone::from_spec` when the system
    tzdata has no legacy links (Debian 13 without `tzdata-legacy`);
    Chromium knows them. The CLDR alias table of `zone_names_data.rs`
    could map them to a canonical name first.
  - Chromium reads more free text than swb: a word after a month name
    and before the first number (`Jul T 1 2024`), `_` and `[` as word
    characters (`_ Jul 1 2024`), a sign after free text as nothing
    (` -000001 01`). All are NaN in swb (KNOWN class).

#### Interpreter speed and caches

- The second parse at a first call parses the nested functions again. Skip
  their bodies with facts that the first parse records (spans, captured
  names, flags) (ADR 0054; 1.FM +11 %, GitHub +5 % load time). (M20
  step 3) Measured on eight large pages (2026-12-31): 56 % of the text that second parses read is that of
  nested functions (GitHub 69 %, Stripe 35 %), and the parses are 9 % of the time of the scripts.
- `js`: the global object is a dictionary after `init_global`. Global reads
  stay cached, but `window.x` and `globalThis.x` reads are not (dictionary
  receivers never are). If pages read `window.foo` in hot loops, an entry
  for the global object keyed by its epoch would cache them. (M8)
- `js`: a function that uses `arguments` only as `arguments.length` (and has
  no `eval` or `with`) still makes an arguments object (0.8 M objects on the
  Craigslist page); the heap estimate counts the capacity of the object
  arena (free slots too), so the heap at `load` reads 181 MB with about
  400,000 live objects and the next collection comes later;
  `Object.defineProperties` costs about 78,000 instructions per call on that
  page (not looked at); `string_key` of index-like strings (region codes
  such as `"419"`) costs about 290 instructions; the plain-array cache has
  one entry, so arrays with other own keys (regexp match results) between
  plain ones walk the chain again (measured: no slowdown); inline storage of
  small arrays in the object record would halve the allocations of `split`
  results. (M8 feature 11a)
- The lexer scans an identifier with a non-ASCII or escaped part twice; the
  interner copies one-byte names into a scratch buffer on each cache miss.
  Measure before a change. (M6/M7)
- `index_key` creates an atom for each index of 2^32 - 1 or more: measure a
  loop over such an array-like. (M6/M7)
- Callbacks from natives (M7 13c):
  - Iterator helpers step synchronously and call the mapper, the
    predicate and a script's `next` by re-entry. Native loops for the
    consumers alone were slower (instruction cache misses from the
    re-entries inside a step). A fix needs resumable helper steps: a
    pending state per helper (waiting for the underlying `next` or for
    the callback) and a consumer loop that keeps the stack of helpers
    in progress, with the rules for `return()`, `Executing` and
    `IfAbruptCloseIterator`.
  - Proxy traps and promise jobs use re-entry: as native loops (a boxed
    state, a record and two steps per call) they were slower (proxy
    `get` 36 %, 100k awaits 10 %). A state stored in the record, or a
    `ReturnTo` that checks a trap result, would make loops with one call
    cheaper.
  - Typed-array `sort` with a comparator uses re-entry; a state machine
    like `SortMachine` would convert it.
  - The `find` family reads a run of indices that no object of the
    chain stores as `undefined`, also when a callback adds an element
    there during the run (as before 13c); `[[Get]]` would see it.
  - The re-entry path has about 1 % more instructions than at 13b; the
    iterator-helper rows that call script functions are 2 to 6 %
    slower, the proxy `get` trap row 1 to 6 %.
  - Recursion through callbacks ends at the frame limit (4,999 levels
    of `f → forEach → callback`); V8 stops at about 2,800 for
    `forEach` and 705 for `replace`.
  - Stack traces show no frames of natives (V8: `at Array.forEach`).
- Strings and collections (M7 13d):
  - Every string buffer is a `malloc` (about 220 instructions when
    cold). Strings of up to 8 units stored in the slot would remove it;
    a leaf that `s += x` extends in place while no other value shares
    it would fix the row of 20k appends (6.7 times `node --jitless`).
  - `Object.keys` and other conversions of array indices to keys make a
    decimal string each time; a table for 0 to 255, like the one-unit
    strings, would help.
  - The site cache of primitives covers own properties of the realm's
    `String`, `Number` and `Boolean` prototypes only; properties further
    up the chain (`'x'.hasOwnProperty`) take the general `[[Get]]`.
  - `padStart` and `padEnd` with more than 256 units still make a rope
    of the filler.
- Compiler and memory (M7 13e):
  - The heap accounting of a script's code charges two bytes per source
    unit, more than `SourceText` uses. The real size moved a collection
    and made unrelated rows 13 to 25 % slower (same instruction counts);
    change it together with the memory budget of the engine
    integration.
  - A captured binding whose references all lost the dead-zone check
    still stores the marker at each scope entry.
  - `for`-`of` and spread over a plain array could use the record of
    array patterns and skip the Array Iterator (one allocation per
    loop). An array rest over an array with holes copies per element.
  - The cache of array patterns keeps one array shape. Patterns that
    alternate between two shapes (a pair and a `RegExp` match result)
    walk the prototypes at each use: 265 ms for 1M iterations against
    93 ms with one shape (710 ms at 13d). Two entries or a check that
    does not depend on the shape would fix it.
  - Layout noise: rows move by up to 7 % between builds that differ in
    code they do not run, with equal instruction counts. Try function
    alignment or `codegen-units = 1` in the release profile.
- Numbers (M7 4): `Math.random()` costs about 185 ns a call (`node
  --jitless` 16 ns), most of it outside the generator. `toString(radix)` on
  the multi-precision path clones a number for each digit (`MAX_VALUE` in
  radix 2: 7 µs). (`toFixed` fast path: done in M7 13d.)
- Index reads of ropes: `s[i]` flattens with `flatten_no_gc`, because
  `string_own_property` has callers that do not root the string, so it
  cannot collect first. After 2 million appends of `'ab'`, `s[5]` ends at a
  heap limit of 13 MiB, where `parseInt(s)` (which collects) runs. Make the
  element read of the interpreter a safepoint, with the base in its
  register. (M7 5a)
- Strings: `split` is 26 times slower than `node --jitless`, because each
  piece goes through the general property definition; a bulk append to a
  dense array for natives (feature 6). `for`-`of` over a string calls the
  generic `next` (a compiled path as for arrays), and each string of one
  code unit is a new allocation (a table of the 256 Latin-1 ones; feature
  13). (M7 5b)
- Numbers and JSON: `number_to_string` takes three formatting passes;
  `json_stringify.rs` has a faster path for numbers of at most 15 digits
  (`short_decimal`). Move it into `js-text` and use it for
  `Number.prototype.toString` too (about 3 times faster for prices and
  coordinates); `POWERS_OF_TEN` is in both `json_parse.rs` and
  `json_stringify.rs`. (M7 5c)
- JSON speed: `stringify` finds each member by its key (about 10 % of its
  time; a snapshot of keys and slots while the shape is unchanged); `parse`
  spends most of its time on allocation (a `Vec` per object and per string)
  and copies the source text out of the heap once. (M7 5c)
- Case functions: `first_change` decodes every code point of a wide string;
  a skip over runs of ASCII would speed up long wide strings. (M7 5d)
- Iterator helpers: a helper over a user iterator costs about 480 ns per
  element (the call of `next`, the result object, two reads; feature 13). A
  chain of helpers costs about 1 KiB of stack per level; smaller frames on
  that path would allow chains deeper than 2,000. `console.log` does not
  show the `@@toStringTag` of a prototype (Node.js: `Object [Iterator
  Helper] {}`). (M7 6c)
- Promises (M7 7b):
  - An executor runs through a re-entry of the interpreter (10 KiB of
    the recursion budget), so `new Promise` nested in executors settles
    about 400 levels; Chromium 148 settles 3,000. Deeper levels reject
    with a `RangeError`. A frame-based call of the executor would remove
    the limit.
  - V8 names `Object.create(Promise.prototype)` `#<Promise>` in
    messages, by the constructor on the prototype chain; swb says
    `#<Object>`. Check the rule on more receivers (class instances)
    before a change of `object_text`.
  - Speed: 7 to 9 times slower than `node --jitless`, mostly the native
    call from script, closures with a `prototype` and the job. A
    `Promise.all` element takes about 450 bytes at the peak, 3 times
    Node.js (feature 13).
  - test262 `built-ins/Promise/try/avoids-wrap*.js` test a 2026 change
    that Chromium 148 does not have; check again when Chromium has it.
  - The realm of a job is stored but not used (one realm). The incumbent settings
    object of HostMakeJobCallback is not modeled.
- Regular expressions (M7 8a):
  - `Matcher::new` allocates the capture and counter vectors for each
    match; the global loops of 8b (`replace`, `matchAll`, `split`) could
    reuse them.
  - Each plain character is a tree node, so a pattern of more than 4M
    characters is "too large" (V8 accepts at least 1M). Runs of plain
    characters could be one node.
  - An alternation of single characters (`a|b|c`) could compile to one
    set (a million alternatives give 3M instructions).
  - Nesting stops at 32,768 levels; V8 accepts 1,000,000 nested `(?:`.
  - No memoization and no linear-time fallback (ADR 0026 section 10).
  - Messages: a `-` right after a range in a `v` class gives "Invalid
    character in character class"; Chromium gives "Invalid character
    class" (`[a-b-c]`, `[a-b-\w]`) or, at the end of the pattern,
    "Unterminated character class" (`[a-b-`). Both reject. Add the
    cases and the modifier cases of ADR 0026 section 15 to the probe
    file.
  - The case closure of a class with `i` costs about 40 to 70 µs when
    the class is not in the cache (more than 16 ranges, or a new set):
    30,000 such classes take about 1.3 s to compile
    (docs/performance.md).
- The `RegExp` built-in (M7 8b):
  - Speed against `node --jitless`: `matchAll` 16x and literal
    evaluation 7.8x slower. Iterator results and exec results use the
    general object creation; a shaped iterator result for all built-in
    iterators would help (feature 13). One-character strings are
    allocated each time (V8 keeps them): `match` with `g` 7x.
  - `new RegExp(str)` in a loop compiles each time; V8 keeps a cache by
    source and flags.
  - The matcher uses 32 bytes per choice point, and `(?:a|b)*` takes two
    per iteration: the `RangeError` comes at about 4M iterations
    (Chromium about 10M), and earlier under a small heap limit. A
    smaller choice point, or one per iteration, would match Chromium
    without a larger bound.
  - Error messages that quote a pattern with lone surrogates show
    U+FFFD (the messages are Rust strings).
  - V8 rejects a literal of 100,000 characters as "Regular expression
    too large"; swb compiles it.
  - `console.log` of a RegExp String Iterator and of other built-in
    iterators prints `{}`; Node.js prints `Object [RegExp String
    Iterator] {}`.
  - `replace` and `split` with a non-callable `Symbol.replace` or
    `Symbol.split` give the generic message; measure Chromium's.
  - A call of `next` on a RegExp String Iterator from inside its own
    `exec` runs; not measured in V8.
  - The realm checks of the legacy RegExp features proposal are not
    modelled (V8 does not have them; no cross-realm tests in the
    runner).
  - Not RegExp, seen in the 8b review and not checked: after a
    collection, 300 strings made by `'a'.repeat(1000) + i` still counted
    235 KB (about 0.8 KB each). The note does not say if the strings
    were still reachable. Repeat the case and find out what the count
    holds.
- Unicode property sets (M7 8c):
  - The lone General_Category value with `v` and `i` (ADR 0026 section
    15): check whether the spec text is a known editorial error, and
    follow the text if it is changed.
  - The emoji ZWJ sequences take 25 KB of the 76 KB of data; a small
    dictionary for U+200D and U+FE0F would save about 7 KB.
  - A class such as `[\p{L}]` costs about 10 µs (union and hash); a
    cache for one-item classes would skip that.
  - A class with a property of strings, such as `[\p{RGI_Emoji}x]`,
    builds its strings in a `BTreeSet<Vec<u32>>`, about 1 ms per
    occurrence; a sorted vector would be faster.
  - The trie of a string list is built again for each occurrence (about
    0.3 ms for `\p{RGI_Emoji}`); a cache per list would skip that.
- BigInt arithmetic (M7 10a):
  - `toString` and the decimal parse are quadratic. A divide-and-conquer
    `toString` (split by powers of the radix) would be about 4.5 times
    faster and would allow a limit of 2^19 bits.
  - No Karatsuba multiplication (a product at the limit takes 3 ms;
    V8 is faster from about 100 limbs on).
  - `from_f64` of a double from 2^53 to 2^64 and the left shifts reserve
    one limb more than the result needs.
- BigInt in the language (M7 10b):
  - An operation on one-limb values costs about 70 ns (the
    multiply-add-modulo row of `vm_bench`: 280 ms, `node --jitless`
    80 ms). The library grows its result vectors
    (`RawVec::finish_grow`); with `malloc` and `free` that is about a
    third of the instructions. Size the result before the work.
  - The compiler's decimal text of a literal key and the size check of
    long literals are quadratic and not charged: 50 keys of 78,000
    digits (3.9 MB of source) take 1.9 s to compile. The time limit does
    not cover the compiler.
  - The callee text of a call with a computed key that is not a literal
    (`o[Symbol.iterator]()`): V8 shows the key expression, swb
    `(intermediate value)`. Not specific to `BigInt`.
  - The shell prints an uncaught `5n` as `Uncaught 5` (Node: `5n`).
  - `console.log` ignores format specifiers (`%d`, `%s`, `%o`), which
    Node applies. Not specific to `BigInt`.
  - The longer messages of an array `length` write come from a match on
    the message text (`length_write_message`); an error kind would be
    more robust.
  - Garbage-heavy loops under the default heap limit of 1 GiB (the heap
    accounting item of M7 7a): 12 million temporary objects reach
    311 MiB RSS, 12 million strings 554 MiB, 3 million `BigInt` steps
    242 MiB. A collection is not interrupted at the deadline: a loop
    that keeps rejected promises ends up to 170 ms after a 600 ms
    `--time-limit`, also with Numbers.
- Binary data (M7 11a):
  - A `DataView` get or set costs about 85 ns (1M `getInt32` reads:
    85 ms after 13b, `node --jitless` 23 ms). The call is about 100
    instructions now; the body about 300 (`ToIndex`, two lookups of the
    buffer, a generic decode). One buffer lookup and a decode per
    element type would cut it.
  - A new buffer is zero-filled at once, so every page is touched: 40
    buffers of 64 MiB take 271 ms (Node 21 ms, with lazy zero pages).
    std has no fallible `calloc`; a chunked lazy zero-fill would help.
  - `resize` grows the vector to the exact length, so a loop of
    `resize(length + 1)` copies each time (charged). Grow by a factor,
    capped at `maxByteLength`.
  - The RegExp and Promise species code can use the generic
    `Runtime::species_constructor`.
  - NaN from `0/0` has the hardware bits (0xFFF8…); V8 gives 0x7FF8….
    The spec leaves NaN bits to the implementation (KNOWN).
- Typed arrays (M7 11b):
  - `ta.length` walks two prototypes to its accessor on each read (the
    call itself is skipped): the Float64Array sum row takes 178 ms, the
    `Array` loop 127 ms. Inline caches, feature 13.
  - Spread and `Array.from` of a typed array take one iterator step per
    element; a bulk path in `spread_array_iterator` would help. The
    generic `Array.prototype` methods take the per-index steps on typed
    arrays.
  - The heap's `get_own_property` of a `BigInt` element is an internal
    error (it cannot allocate behind `&self`); all runtime paths go
    through `Runtime::own_property`. A heap read API that may allocate
    would remove the trap.
  - `Array.from.call(Uint8Array, [5, 6])` throws "Invalid typed array
    index" (the message of `Object.defineProperty`); Chromium says
    "Cannot redefine property: 0" for `CreateDataPropertyOrThrow`. Check
    class fields too.
  - Not specific to typed arrays: `console.log([].values())` prints `{}`
    (Node.js: `Object [Array Iterator] {}`); the message of `null[obj]`
    contains the key text (V8 leaves it out); a strict write to a
    non-extensible object whose prototype has a writable property says
    "Cannot assign to read only property" (V8: "Cannot add property x,
    object is not extensible").
- Typed-array methods (M7 11c):
  - The callback methods (`map`, `forEach`, `filter`, ...) cost one call
    of the interpreter per element: `map` over 1M elements takes 104 ms,
    `node --jitless` 8 ms. Feature 13 (native callbacks).
  - The default sort of 4- and 8-byte types keeps 2n keys of the
    element width (the keys and the merge buffer). An in-place merge
    would halve it.
  - Memory outside the heap (the sort keys, the list of `filter`, the
    decoder output) is checked with `reserve_buffer` but not counted
    while it lives, so two such buffers alive at once can exceed the
    limit by their sizes (the allocations use `try_reserve`, so no
    abort). The output of `fromBase64` and `fromHex` grows by doubling
    and can end up to twice the decoded size (inside the limit check).
  - V8's object text in messages (`NoSideEffectsToString`) differs from
    `object_text` (vm/messages.rs) for objects with their own `toString`,
    instances of anonymous constructors and length-tracking typed arrays
    (KNOWN in gen-typed-cases.js).
  - Intl: V8 passes `(locales, options)` to the element's
    `toLocaleString` (ECMA-402); swb passes no arguments, as for arrays.
  - Test data: the 11c cases are in the repository three times
    (`typed-method-snippets.txt` with the Chromium results, the derived
    `typed_methods_cases.js` and `tools/probes/js-typed.json`). The test
    can build the script from the snippets file (0.6 MB less). The
    Python generator of the snippets file is not in the repository; the
    snippets file is the source now.
- Property caches (M7 13a):
  - Not cached: receivers in dictionary mode (`window.foo` on a global
    object in dictionary mode, objects with more than 128 keys),
    primitive receivers (`s.length`, `s.charCodeAt`, `n.toFixed`),
    `TypeofGlobal` and `DeleteGlobal`; no polymorphic entries (add them
    only if the target scripts show many sites with two to four shapes).
    `DefineNamed` of literals with computed keys or spread could use the
    add entry.
  - A write through a proxy with a `set` trap runs three lookups (2.8 %
    more instructions than before 13a).

#### Host integration and shell

- `structuredClone` of a host object says "HTMLAllCollection object could
  not be cloned."; Chromium says "#<HTMLAllCollection> could not be
  cloned." (all host objects, not new). (M20 step 6c)
- `console.log` and the other levels take no format specifiers (`%s`, `%d`,
  `%o`; Node.js applies them) and do not group arrays of more than six
  elements into columns (`crates/js/src/builtins/console.rs`, "Deviations
  from Node.js"). The shell prints an uncaught `5n` as `Uncaught 5`
  (Node.js: `5n`). (M8; M7 10b)
- `$262.evalScript` in the `swb-js` shell loses unpaired surrogates.
  (M6 step 3.6)

### DOM and web APIs

#### Custom elements (M26 step 5)

- `:state()` and `:defined` share one invalidation key: a change of a custom
  state restyles what `:defined` rules reach from the element too (ADR 0197).
- The `disabled` attribute of a `fieldset` walks all its descendants, also
  when it has no form-associated element: track the controls of the document
  (`DocumentForms::all`) and walk only when one is below the fieldset.
- Inserting or removing a `legend` in a disabled fieldset changes
  `is_actually_disabled` of its controls without `formDisabledCallback`
  (`form_scan` recomputes the added and removed subtree only). Not measured
  against Chromium.
- The control members (M26 step 5b; maintenance review): the snap of
  `stepUp()` on a `range` writes the value with Rust's `Display`
  (`forms/values.rs` `format_range`, no exponent: `1e21` gives 22 digits),
  the `valueAsNumber` setters with `swb_dom::float_text` (`1e+21`); a range
  with an extreme `max` or `step` gives two texts. `forms/numbers.rs` parses
  a `range` value with `str::parse` without the check of a valid float
  (probably unreachable: the value is sanitized). Measure both in Chromium,
  then use one writer and one parser.

#### Events and error reporting

- `rejectionhandled` never fires, in workers and in pages: it needs the set
  of outstanding rejected promises and a report from `js` when a handler is
  added later (the case `worker-global-errors` of
  `tools/probes/worker-global.json` has Chromium's answer). Other gaps found
  in M9 feature 12b1: `<svg onload>` fires no `load` at an `svg` element; a
  `MediaQueryList` made after a style change that has no layout yet gets no
  first `change` (Chromium compares with the last laid-out size). (M22 step
  3.1; M9 feature 12b1; M8)
- `postMessage` `messageerror` could not be provoked in Chromium; find an
  input if a target needs it. (M15 step 1)
- `Attr` as an event target and node argument: `addEventListener` and
  `dispatchEvent` on an `Attr` throw "Illegal invocation" (Chromium accepts
  them: `Attr` is an `EventTarget`); `attr.childNodes` is a new list on each
  read (the spec says `[SameObject]`); `MutationObserver.observe(attr)` is a
  `TypeError`. `document.importNode(attr)`, `adoptNode(attr)`,
  `el.append(attr)`, `Range.setStart(attr, 0)` and `createTreeWalker(attr)`
  throw a `TypeError`; Chromium accepts an `Attr` there (only the `Node`
  members take one in swb). `Attr.ownerDocument` does not exist. (M12
  feature 2)
- `web`: the legacy `webkit` renames of animation events. (M8)
- `web`: nested `dispatchEvent` ends with a RangeError at about 408 levels
  (release build); Chromium allows more. No page needs it. (M8)
- `web`: a non-callable `handleEvent` reports a TypeError in swb's own
  words; Chromium's console text is not observable with the probe. (M8)
- `web`: `reportError(v)` of a value that is not an error object has no
  position (Chromium: the call site); it needs the caller's frame from `js`.
  (M8)
- `web`: in virtual time a document's clock starts at 0, so
  `Event.timeStamp` and `performance.now()` are 0 in its first task
  (Chromium: the time since the navigation start). (M8)
- `web`: muted errors of cross-origin classic scripts (HTML "muted errors":
  the `error` event gets `Script error.`, no position and a null `error`;
  the console keeps the real text). It needs the CORS state of the script's
  fetch. (M8 feature 5c)
- Engine: after a drag whose `mousedown` and `mouseup` targets have a common
  ancestor, Chromium fires `click` at that ancestor; swb fires none
  (`scripted_up` returns before the click when the press moved past
  `DRAG_THRESHOLD`, `crates/engine/src/page/events.rs`). That flag also
  keeps a drag from a link from following it: measure first (drag within one
  element, across two, from a link). The `click` of a selector step has a
  fractional `clientX`/`clientY` (Chromium: integers). The integration test
  `craigslist_posting.rs` compares the mouse events only after the double
  click and the context menu because of these two. (M8 feature 11d)
- Event handler attributes: an empty handler attribute (`onclick=""`) gives
  `function onclick() { [native code] }` in Chromium; swb gives `function
  onclick(event) {\n\n}`. Stack frames of handlers show no function name
  (Chromium: `at HTMLDivElement.onclick`), and their positions count from
  the synthesized source, not from the attribute's line (for a parser-made
  handler Chromium reports the line in the HTML document; swb 1:7). A body
  that closes the function early and continues (`}); x; ({`) gives "Single
  function literal required"; Chromium parses the body alone and says
  "Unexpected token '}'". Some compile error messages differ (`if (x) {`:
  Chromium "Unexpected end of input", swb "Unexpected token ')'"). (M8
  features 4c and 6d1)
- Nested activation (rows in
  `crates/automation/tests/nested_activation.rs`): `details` fires no
  `toggle` event; a `dispatchEvent` click on an image button gives the
  coordinates 0 (Chromium: negative values); with scripts, a click in the
  default summary of a `details` inside a link toggles it and also follows
  the link (the dispatch has no point of the click; the path without scripts
  is right); swb has no image map hit test (a click on an `area` goes to the
  `img`). swb fixes the activation target before the `click` listeners run,
  while Chromium checks the button again after them (a listener that removes
  the form or sets `type=button` or `disabled`: Chromium follows the link,
  swb does nothing). Older: a click with Ctrl, Shift or Alt on a link
  navigates in the same tab (Chromium opens the link elsewhere and the page
  stays); a `mousedown` listener that moves its target gives swb a `click`
  on the common ancestor (Chromium fires none); a GET form with no fields
  navigates to `?#S` in swb and to `#S` in Chromium. (M9 fix)

#### Focus, input and selection

- Focus: swb has no `inert` attribute in `focus()`, Tab and clicks (the
  fixup checks it; only the modal-dialog inert state exists); the fixup
  runs only in the top-level document and only on pages with scripts (a
  page without scripts has no rendering update); `innerText` is no layout
  read for the rule (Chromium: it is). (M19 step 4a)
- `bbc.rs` `bbc_consent_manage_options_starts_the_privacy_manager` still
  skips `active`: swb's active element is the `IFRAME`, Chromium's the
  `BODY` (the focus of frames). (M19 step 4b)
- The events under a still pointer while a transition moves content (the
  hero's `data-highlighted="pointer"` in an opening submenu): Chromium
  sends a `pointerenter` about 80 ms after the change, swb at the next
  move. The probe tool runs Chromium with animations off; measure with the
  replay tool (`--animations on`) on the hero, or add an animations option
  to the probe tool. In the `menus` scenario's "speed submenu" group swb
  gets the `pointerenter` only from the hover update that an unrelated
  completion asks for (the page's analytics retry), so the test equals
  Chromium by coincidence. (M15 steps 6a, 7b2)
- Pointer capture has no `pointercancel`, no touch or pen pointers and no
  `onpointerrawupdate`. A capture in a frame document's own press works but
  is not measured against Chromium. `mouse_leave` while the pointer is
  captured fires `pointerout` and `pointerleave` at the capture target;
  Chromium probably keeps the capture and fires none (not measured). (M15
  step 6a)
- Pointer lock (ADR 0062 section 7): a lock in a frame (the frame's own
  `pointerLockElement`, the `allow-pointer-lock` sandbox rule, the events
  in the frame; the probe cases `iframe-*` hold Chromium's answers); no
  `pointerrawupdate` (Chromium fires it before `pointermove`, also for a
  locked mouse); the event of an exit fires after a `setTimeout(0)` of
  the same task (Chromium: before); `unadjustedMovement` is always
  `NotSupportedError`. (M23 step 7a)
- Automation: a `hover` or `mouseDown` step with `modifiers` does not press
  the modifier keys (`key`, `click` and the other point steps do);
  Playwright sets `repeat` on the second `keydown` of any held key, swb
  only for the modifier keys. (M23 step 7a)
- Automation, virtual time: the test `a_host_that_asks_needs_the_focus_and_an_activation`
  (`crates/automation/tests/pointer_lock.rs`) needs a 9 s timer after an
  `eval` step before the step's transient activation counts as expired;
  with shorter timers the request still had an activation. The expiry is
  5 s. The cause is not found (the time of the activation against the
  virtual clock of the timers). (M23 step 7a review fixes)
- Engine: when the focused element is removed, focus becomes none, but
  `focus_start` and `last_press` can still name the removed node (a start
  for Tab and keyboard scrolling). A selection whose end is removed goes
  away; DOM ranges move the boundary instead. (M8)
- Engine: a `details` without a `summary` gets no focus from a click
  (Chromium focuses it). A `javascript:` link whose `target` names a
  browsing context counts as a new context, also when the name is
  `window.name` (found before M9 brought frames; not checked again since).
  Image maps do not work with JavaScript on or off: a click on an `area` of
  an `img usemap` does not navigate, and a link around an `img ismap` sends
  no `?x,y`. The GUI now sends a typed single character as `key_down`
  (number fields filter the characters). Dead keys and input methods work in
  the page since M27 step 6 (ADR 0073 sections 12 and 13); still missing:
  `keyCode` 229 for the keys of a composition, and the address field shows no
  composition text. (M8 6d2 review; M27 step 6)
- Engine: the scroll of `focus()` waits until the next geometry read of the
  task; if the script removes or hides the element before it, the scroll is
  lost (Chromium: `focus(); remove(); scrollY` gives the scrolled position,
  swb 0). (M8 7b1 review)
- Engine: a click on a visible child of a `visibility: hidden` focusable
  element focuses the hidden element; after a navigation starts and the user
  stops it, the old page's cancelled images stay "loading" and do not load
  until a reload. (M1 maintenance)
- `web`: `click()` on `input type=file` does nothing; Chromium-only handler
  names (`onsearch` and others) are not defined; the members of
  `PointerEvent` are in the generator's order; an element that stops being
  rendered (`display: none`) keeps the focus until the engine's next fixup;
  the handler table grows with the document. (M8 feature 6d1) An empty
  `iframe` is focusable in swb (Chromium: the other way round; probe cases
  of M9 feature 1).
- SVG links are not in the tab order (an `a` with `href` in SVG is focusable
  in Chromium); the HTML `pointer-events: none` is not applied to HTML boxes
  (swb parses it for shapes only). (M4)
- Engine: a change of the states of form controls or of the focus by a
  script property write (`:checked`, `:indeterminate`, `:invalid`,
  `:placeholder-shown`, `:focus-within`) does not invalidate the style
  before a `focus()` later in the same task, so its focusability check sees
  the old styles. Chromium sees the new ones. (M8 7a1 review, also before
  7a1)
- GitHub, found in 9 and 9a: the tooltip
  "success" that Chromium opens after Escape closes the check-status dialog
  does not open in swb; camelCase members of `getComputedStyle` for
  properties without a computed value (`boxShadow`) are `undefined`; the
  scrollbar of a scroll container takes no width (the file finder list:
  Chromium 625 px, swb 640 px). Found in 9c and its review: the focus stays
  on an element that becomes unrendered (Chromium moves it to the body after
  the next frame; the focus fixup rule); the page renders one element more
  or less at the load in some runs (1872 or 1873; Chromium 1873; the test
  tolerates 3); `stylesheets_settled` ignores `media`, so a parser `link
  media=print` that is still loading empties the styles and the layout
  (Chromium renders; measured); a script that changes the `href` of a parser
  `link` drops the old sheet at once (Chromium keeps it until the new one
  arrives; measured); the paint of a page whose script inserts its main
  sheet is not compared with Chromium's; the virtual clock puts the page's 1
  s retry timers on the steps of the Tab test, so keep the `wait` values of
  new step files off the page's timer values. `Worker` exists since M22.
  (M10 feature 9)
- Range and Selection, found in 9b-1 (ADR 0039): `Range.expand` and
  `ShadowRoot.getSelection` (Chromium has them, no
  fixture uses them); a `StaticRange` with an `Attr` container gives a
  TypeError (Chromium: InvalidNodeTypeError); the index of a node is a
  sibling walk (no index cache), so the range steps of one change near the
  end of a long child list walk it; a loop of single removals or insertions
  in a parent with many boundary points costs those points per call (the
  time limit ends the loop). (`getComposedRanges` exists.) (M10 9b-1)
- Range and Selection, found in 9b-2 and 9b-3: the user's selection in a
  shadow tree is not retargeted to the host, and a drag from the document
  into a shadow tree collapses at the focus (Chromium keeps a composed
  selection); a click in an empty block puts the caret in the nearest text
  (Chromium: in the block, at 0); a double click 0.01 px inside a space
  selects the space (Chromium: the word after it; needs probe cases at
  several x positions); text controls without the selection API (`email`,
  `number`) do not own the document's selection, so a click into one clears
  it; the automation steps run the event loop after every step, while
  Chromium handles consecutive input before posted tasks (`selectionchange`
  coalesces differently; a step option without the event loop would let
  tests compare event logs exactly); `String(getSelection())` after a DOM
  change flushes the layout and rebuilds the tree order (16 ms per call on a
  page of 20,000 elements); `createContextualFragment` of 100,000 nested
  elements ends at the time limit in the fragment parser, as `innerHTML` and
  the hostile case `nest-div-100000` do; range geometry does not enter
  shadow trees (unmeasured); `Element.getBoundingClientRect` keeps
  rectangles of width 0 in the union, the range variant drops them (measured
  for ranges only); what ends Chromium's stale `Range`/`forward` report of
  the selection, other than a change of the selection, is not measured; swb
  blurs a focused element that a contents operation removes before the walk,
  Chromium when the element leaves (a departure in ADR 0039); an empty line
  of preserved line breaks before the first or after the last fragment of a
  text node gives no rectangle, and the x of an empty line's rectangle is
  the next fragment's left edge (`text-align: center` not measured). (M10
  9b-2, 9b-3)
- `web`: the `innerText` of an inline element starts a line (Chromium keeps
  a leading space when its line has text before it). MathML elements are
  plain. Animation frame times are coarsened to 0.1 ms like
  `performance.now()` (Chromium gives microseconds); frames are not
  throttled for hidden documents (8a has `visibilityState`). (M8 feature
  7b2)

#### Forms and controls

- Form controls under a page scale: the `select` box is 1 to 2 device px
  higher than Chromium's at 0.667 to 0.9, a text field 0.75 device px at
  1.25 (`z4-controls-*`); the text area's scroll bar is 15 CSS px at every
  scale. (M24 step 4a)
- `input size=20` at page scale 1.1 is 8.2 CSS px wider than Chromium's
  (187.64 against 179.43; `z4-controls-11`, also in `--with-swb`); the
  other scales are equal within 2 device px. Cause not found. (M24 step
  4a)
- `ImageData`: the `rgba-float16` pixel format (needs `Float16Array`) throws
  `NotSupportedError`; a first argument that is an object but no
  `Uint8ClampedArray` is a `TypeError` (Chromium takes the numeric
  constructor and converts the object). No `WebGLContextEvent` interface:
  `webglcontextcreationerror` is a plain `Event` without `statusMessage`.
  (M12 feature 2)
- Text fields: `scrollLeft`, `scrollTop` and `scrollWidth` of a text field
  read 0 (the layout keeps the offset in `ControlState::scroll`);
  `setSelectionRange` does not scroll; a script `focus()` on a field with a
  value scrolls its text at the next layout, not at once (the pixels are the
  same). (M12 feature 2)
- Controls: a select with `appearance: auto` and an author `line-height` is
  36 px high in swb, 29 px in Chromium (which ignores the `line-height`); a
  button with `appearance: none` and the default `2px outset` border:
  Chromium draws rgb(84,84,84), swb rgb(118,118,118); the size of a checkbox
  or radio with `appearance: none` is not measured; the text of an input
  with padding is clipped about 2 px later than in Chromium (OSM group 55).
  The hover catch-up after a press that started in a frame is not measured
  in Chromium. (M12 feature 3)
- Control look: swb decides the native look of a control from computed
  values, Chromium from the author's declarations (a text area with `border:
  1px solid #888` keeps its native corners in swb, Chromium draws square
  ones); `color-scheme: dark` does not darken a native text area; the resize
  handle does not resize, and at a device scale factor other than 1 it is
  made of whole CSS pixels; the selection highlight of a text area at a line
  end is narrower than Chromium's. (M12 feature 4)
- Control sizes: `field-sizing` and controls: list-box selects (`multiple`,
  `size`) are not supported; swb's drop-down select is 22 px high at
  `line-height: normal` for 16 px sans-serif (Chromium 21); the sizes of
  `input type=date/time/color/range/file`; button heights with
  `line-height`; `width: stretch` on inputs; `datalist` indicator widths.
  (M10 7b)
- Engine, forms: the inputs that hold a file list of a script are known by their node alone, so an input that moves to the document of a frame does not follow
  later changes of the list; an option that leaves a select whose state no read has
  built loses its implicit selectedness (Chromium keeps the first option
  selected); a checked radio button that is removed, moved or joined by a newer one before anything read the states of its group does not count as beaten (7 of
  the 162 answers in `crates/engine/tests/radio_groups.rs`); a range value is not sanitized again when `min`, `max` or `step`
  change; a disabled option on a select without a built state gives
  `selectedIndex` -1 (Chromium 0); `setAttribute('selected')` on a select
  that the user changed selects in swb (no per-option dirtiness). (M8 6c1
  review) The dirty selectedness flag is kept per `select`, not per
  `option`: an option in a select that a script or the user changed does not
  follow later changes of its `selected` attribute; only options from `new
  Option()` do. The JS-off load time grew 1 % with the 6c2 fixes (one
  counter in `Document::record`); if it grows again, check the size and
  layout of `Document`. (M8 6c2 review)
- `web`: a space in `a.host` or `a.hostname` (Chromium writes `%20`; the
  `url` crate refuses it); `option.index` and `options[i]` loops over
  100,000 options are quadratic (1.8 s). (M8 6c1 review)
- Forms from scripts: `select.length`, `options.length` and `options[i]`
  walk the options again after each DOM change; the form's control list is
  rebuilt after each change, so a loop that alternates `appendChild` and
  `f.elements[name]` is quadratic (also why `form` has no
  `[LegacyOverrideBuiltIns]`). Missing: `files`; color names in a color input
  are not converted; `form.img` is not a named property. (M8 feature 6c1)
- `engine`/`web`: the up and down arrow keys do not step a `number` input;
  Chromium fires `beforeinput` for a typed character in a read-only input,
  swb none; `type=color` takes only `#rrggbb` (Chromium also CSS color names
  and functions); `[LegacyOverrideBuiltIns]` on `HTMLFormElement` needs an
  incremental index of control names to be cheap. Each `type` write on an
  input in the document rebuilds the forms (O(controls)); a clone of a
  checkbox whose type is `text` at that moment does not copy a dirty
  `checked` (`script_copy_control_state` copies it only for checkable
  types); `WebState::output_defaults` keeps the entries of removed `output`
  elements (bounded by their number). (M8 feature 9b1 and its review)
- `engine`/`web`: `:in-range` and `:out-of-range`; no validation bubble for
  `reportValidity()` and blocked submissions; whether a checkbox or select
  change counts as interaction for `:user-valid` (not measured). Departures:
  a URL host with a space or `%20` is valid in Chromium and invalid in swb
  (the `url` crate); a date typed as digits (`12312020`) is valid in
  Chromium and bad input in swb, which shows the date types as text fields;
  the order of `select` and `selectionchange` after `select()` on an
  unfocused control varies between Chromium runs (swb: `selectionchange`
  first); a `type` change to `number` fires `selectionchange` in Chromium,
  none in swb. Found in the review: the validity of one radio button
  (`validity`, `checkValidity()`, the check before each `invalid` event)
  scans all controls for its group, so a loop over n radio buttons, or
  `form.checkValidity()` over n invalid ones, is O(n²) (bounded by the task
  time limit; cache the groups per generation); if a listener empties the
  form during the only `invalid` event, `form.checkValidity()` returns false
  (the standard) and Chromium true; on a page with more than ten
  catastrophic patterns, a control after them can show `:valid` until the
  control states are rebuilt (ADR 0028 "Feature 9b2 notes", bounds). (M8
  feature 9b2)
- Forms: `readonly` blocks editing of range and color fields (shown as text
  fields); it does not apply to them. (M2 maintenance; on macOS they are
  controls of their own, ADR 0195)
- Forms: list boxes (`<select multiple>` or `size` > 1 look like drop-downs)
  and the popup list of a select (the keyboard changes the selection); date,
  time, color, range and file inputs (text fields or a button); image
  buttons show their `alt` text; the legend of a fieldset sits inside the
  border; `wrap=hard`; IME composition events in text controls (M27 step 6: the control gets the
  result only); middle-click paste into a field;
  mouse-wheel scrolling of a text area; ArrowUp/Down in a text area move by
  logical lines; `dir=auto` for `dirname`; every keystroke lays out the page
  again, and select option labels are measured again on every layout (cache
  their widths); the native look is decided from computed values (an author
  value equal to the default keeps the native look). (M2)
- Forms, the rest of the text fields against Chrome 159 (2026-12-31): the size, margins and position of `::placeholder` do
  not apply; a long text in a field with `dir=rtl` shows its start on the left (Chrome: its start on the right); a script that sets
  `scrollLeft` of a field changes nothing, and `scrollWidth` is the width of the padding box; a search
  field with `appearance: none` keeps no room for its button; `getComputedStyle(select).lineHeight` is the
  specified one on macOS (Chrome: `normal`).

#### Frames, windows and navigation

- `web`: the `Window` members `open`, `stop` and `status` are missing (the
  share menu's other choices call `window.open`). No
  `navigator.permissions`; with a clipboard permission, a per-window text
  store would answer `readText`. `Clipboard.read`/`write` need a check
  (`ClipboardItem` exists; `ClipboardEvent` since M27 step 6). TypeErrors that
  the engine raises during argument conversion lack Chromium's prefix
  "Failed to execute 'X' on 'Y':". The error reporting mode of the printing
  steps also hides reports from `reportError()` inside a listener (Chromium
  not measured). No test covers a `beforeprint` listener that the time limit
  ends. A new IDL file changes the header line of every generated file (the
  header lists all IDL files). (M8 feature 11c2) `window.stop()` does not
  exist in swb's script runtime (the call throws); `Page::stop` covers the
  browser's own stop (M15 step 6b review fixes). `Page::stop` should fire
  `readystatechange` (HTML "abort a parser"); measure Chromium's
  `window.stop()` first. (M8 feature 5c)
- Joint session history of frames: a frame navigation after the first
  document adds an entry in Chromium, and `history.back()` in the parent
  traverses the frame (ADR 0031 section 2; measured). (M9)
- Cross-origin objects (rows in
  `crates/engine/tests/frames/cross_origin.rs`): a frame that a script
  renames is found by its new name through a cross-origin parent (Chromium:
  by no name); `f.focus()` while the frame holds the focus changes nothing
  (Chromium's top window gets `focus` and `blur`); `location.href =
  'http://a b/'` throws `SyntaxError` (Chromium navigates to an error page);
  the texts of `null[w]` and `new Event('x', w)`. `Location.valueOf` and
  `Location.ancestorOrigins` do not exist. The natives `top`, `parent`,
  `length` and `closed` cost 40 instructions more. A set of `src` or
  `srcdoc` after a write to `location` in the same task loses to the write
  (Chromium: the last one wins); `w.location = 'about:srcdoc'` gives
  `about:blank`; a retired document's `Location` error lacks the prefix that
  names the property. `console.log(w)` prints `<Revoked Proxy>` and `throw
  w` prints no text (not compared). (M9 feature 13a)
- Runtimes per origin (rows in `crates/engine/tests/frames/agents.rs`, ADR
  0031 "Done (feature 13b)"): a same-origin removal fires `pagehide` and
  `unload` at the children first (Chromium: the parent first), and a frame
  of another runtime unloads after the remover's task and sees itself gone
  (Chromium inside `remove()`); a frame removed from a `load` listener:
  Chromium fires `load` and `pageshow` around it, and `pagehide` and
  `unload` after the top level's `pageshow`; swb ends them at the removal,
  without `pagehide` when the container's listener removes it; the initial
  `about:blank` that a commit of another origin replaces gets `unload`
  without `pagehide`; a press in a frame and a release in the top level: swb
  sends the frame's `mouseout` before the top's (Chromium after), and
  `mouseenter`/`mouseleave` reach a capturing listener of the window in swb,
  not in Chromium; a `setInterval` whose callback ended at the time limit
  does not repeat (not compared); byte limits per document multiply with the
  documents (scripts that wait, the text of `document.write`, the string
  handlers of timers; ADR 0031 section 11); `iframe.focus()` from the parent
  does not send keys to the frame (Chromium does; `f.contentWindow.focus()`
  and `Tab` do); the `frame_input` test waits 70 s in real time (`wait`
  steps), a page clock would make it short. (M9 feature 13b)
- Messages across runtimes (rows in
  `crates/engine/tests/frames/messages.rs`, ADR 0031 "Done (feature 14a)"):
  a pair of ports across runtimes with listeners on both sides that no
  script reaches stays until a side goes; Chromium collects it, so a page
  that makes one channel per call, sends one end to another origin and never
  closes them gets a `RangeError` from `new MessageChannel()` at call 32,769
  (Chromium made 40,000); closing needs marking across runtimes. `parent`
  and `top` are null in `unload` and `pagehide` of a removed frame
  (Chromium: still there), so a message that these listeners post to the
  parent does not leave. `beforeunload` does not fire in a frame that its
  parent navigates. A `fetch` and an `XMLHttpRequest` that complete
  together: Chromium fires the `fetch` first, swb the other. The top level's
  messages to a port of a frame that never starts count for the top level,
  so a frame can fill that budget with the top level's help (a second count
  for messages that leave a runtime would close this). A frame's ports that
  the top level got and dropped count for the frame until the top level's
  collector runs; at the limit, the frame's forced collection cannot help (a
  collection across runtimes would close this). A message that waited for a
  reused window reaches a listener of the first script of the new document;
  Chromium's does not see it. `document.hasStorageAccess` does not exist.
  (M9 feature 14a)
- Traversal and BBC's consent dialog (feature 15; ADR 0028 "Feature 15a",
  ADR 0031 "Done (feature 15)"): Tab does not enter a frame that a
  script focused with `iframe.focus()`: the top document's focused element
  is then the `iframe`, and `Page::focused_frame`
  (`crates/engine/src/page/frame_focus.rs`) takes that for a focus in the
  top document and resets the frame focus, so Tab starts at the `iframe` and
  leaves the page (Chromium: Tab reaches the heading of BBC's consent
  dialog, and Enter opens its rows; swb: Tab moves to the page under the
  dialog; a fix is about five lines and a frame input case). "Manage
  options" of BBC's consent dialog starts the privacy manager, whose page is
  not in the fixture (both browsers show a frame of 0 x 0); recording it
  needs the live site. A `TypeError` for a filter without a callable
  `acceptNode` is made in the realm of the running native (Chromium: the
  filter's realm); exceptions while the result of `acceptNode` is converted
  pass without Chromium's prefix of the message. A filter that catches the
  `InvalidStateError` of its own nested call: swb follows the standard;
  Chromium gives `null` at the third call, and a longer form crashes its
  renderer. More than 8 iterators and a chain of 100,000 levels cut node by
  node take quadratic time and end at the task's time limit. The callback
  interface `NodeFilter` makes a prototype object that nothing can reach
  (one per realm that uses it). (M9 feature 15)
- Retired documents (review of 13a, older): a retired same-origin document
  stays scriptable: its `Function` runs (`fn.constructor('return x')()`),
  `getElementById` finds its nodes, and its `History` works. Chromium:
  `TypeError: no access`, `null`, and a `SecurityError`. No leak, because
  the code that holds them has the same origin. (M9 feature 13a review)
- Nodes across documents (rows in `crates/engine/tests/frames/nodes.rs`):
  `IntersectionObserver` with a target of another document gives no entries
  (Chromium: the intersection with the frame's clip; M25 step 3b, ADR 0066
  section 6), a `Document` of a frame as its `root` is a `TypeError`, and a
  target of an observer that moves to another document ends its
  observations (Chromium keeps them); a frame that is `display: none` gives a
  `ResizeObserver` no entry of size 0; a `MutationRecord` of a frame's
  observer that the parent reads has the observer's realm (Chromium: the
  parent's). (M9 feature 12b2)
- Input in frames (measured in the 12b2 review; ADR 0031): no re-entrancy
  rule for focus changes that a `blur` or `focus` listener asks for while a
  change runs (Chromium ignores them; swb fires extra events, and a loop
  across two windows ends at the depth limit after 818 events, Chromium 4);
  `f.focus()` then a click in another frame fires an extra `blur` at `f`;
  `screenX` and `screenY` in a frame are the frame's; the second wheel event
  over a frame at its end goes to the frame (Chromium: the parent).
  Chromium's user activation has more rules (consumption, other origins); no
  measured case needs them. A key press on a page with a frame costs 5.8 K
  instructions more than at the base, focus outside the frame; cause not
  looked for. (M9 feature 12b2)
- Scripts in frames (measured in the 12b2 review): a promise whose prototype
  was replaced with another window's reports at that window (needs a realm
  in `PromiseState`; ADR 0031); a `handleEvent` getter that throws fires no
  `error` (also at the base; Chromium fires one at the window of the
  listener object); `postMessage(x, 'about:blank')` is dropped (Chromium:
  `SyntaxError`); a handler attribute set in a document without scripting
  and then moved to a scripted one compiles and runs (Chromium: `null`); if
  a script in the removal steps moves the target parent into the source, the
  native throws `HierarchyRequestError` with a generic message (the state is
  consistent; Chromium not measured). (M9 feature 12b2)
- Frames, hidden and removed (found in 12b1): after `display: none` on an
  `iframe`, the frame's `getBoundingClientRect`, `offsetWidth` and
  `elementFromPoint` keep the old layout (Chromium: 0, 0, not the element).
  `has_pending_api_fetches` and `deliver_frame_element_events` walk all
  frames each turn once the runtime has a second document: about 240
  instructions per frame per turn (1,000 frames: +29 % per timer task). A
  list of the frames with a realm removes the walks. (M9 feature 12b1)
- Scripts in frames (rows in `crates/engine/tests/frames/scripted.rs`):
  `location.ancestorOrigins` does not exist; `documentElement.clientWidth`
  of a `display: none` frame (0 in Chromium); the interfaces of a retired
  window stay (`w.Event` is gone in Chromium); the parent's `load` inside
  `remove()` of the last loading frame (needs the page's check inside a
  native); order of the global's own names (`undefined` before `Object`);
  the declaration of `getComputedStyle` of another document's element
  belongs to that document's realm (Chromium: the caller's); a frame's
  scroll has no `ScrollSeen` logic; script-created nodes in a frame document
  count against the page's node budget at the end of a task, while the
  document's own limit holds at once. (M9 feature 12b1)
- Input in frames (ADR 0031 section 8): Tab after a removed focused frame
  starts at the first element (Chromium: where the `iframe` was);
  `html:hover` over blank areas, top level and frames; `transform` on an
  `iframe`, and a scroll or layout change of the parent during a press, are
  not followed by the press offset (a drag is off by that distance) and
  `Page::frame_origin`; `:focus-within` on the ancestors of a frame that
  holds the focus; a press in the parent that moves over a frame gives the
  frame no events (Chromium does); focus scrolls the whole `iframe` into
  view, not the element's rectangle; `_blank` and unknown target names
  navigate the source frame (one tab; Chromium opens a new tab). (M9 feature
  11)
- Frames, found in 10a: memory per frame document is about 0.3 MiB for
  an `about:blank` frame (1,000 frames about 300 MiB, cause not measured; a
  shared UA rule index may help). On Ars Technica with JavaScript on, the
  script `7808f320344b6831.js` creates the safeframe `#admrl-sf__test`,
  whose `container.html` is not in the fixture, and listens for its `load`:
  it removes the frame and runs again; the four more requests outside the
  fixture fit its other path (up to 8 tries, then a report to
  succeedscene.com when the safeframe never posts its token); not traced
  further, no fixture test depends on them; find out why Chromium's capture
  has no such request. Sandbox flags apply when the document arrives;
  Chromium's behaviour for a `sandbox` change during a slow load is not
  measured. (M9 feature 10a)
- Frame rendering, found in 10b: `color-scheme` of the top-level document
  (Chromium paints its canvas, text, links and form controls dark; swb
  ignores it there); the other dark defaults in frames (links, controls); a
  burst of frame fonts or images can hit the 64 MiB budget of unread bodies
  and fail where a slower start would load them (throttle the requests of
  frame documents); `unload_face` walks all instances, so destroying many
  frames with many faces costs faces x instances; a `Stylist` and UA rule
  index per frame document keep the 0.3 MiB per frame; `Pixmap::pixel(x, y)`
  does not check `x` against the width (a helper in `backdrop_filter.rs` may
  have the same trap). From the review: a face that unloads and loads again
  is charged a second time against the 256 MiB of fonts (`held`, 16,384
  reloads use it up; today only window resizes across a media query reach
  this; fix it when scripts run in frames); `text` never reuses its `faces`
  and `instances` slots; a frame's list with more pops than pushes would
  damage the parent's clips and layers (the builder cannot make such a list;
  keep the counts at the frame's entry as a floor, or check the balance when
  `list_ends` is built); `prepare_frames` builds display lists for frames
  far outside the viewport (paid once); a frame document with a dark root
  computes its styles twice on every stylist rebuild; with 1,000 frames a
  page can force 2.6 GiB and 4.8 s through the node budget (500 boxes per
  frame, 2.5 million items). The hostile case stays at 250 boxes, because
  `test_hostile.py` caps every case at 2,048 MiB. Revisit `MAX_NODES`. (M9
  feature 10b)
- Engine: history traversal to a fragment. Chromium fires `popstate` before
  the fragment scroll and `hashchange` after it; swb fires both after it.
  Back or forward to a fragment entry that was left at scroll 0 scrolls to
  the fragment in Chromium, not in swb (probe case `history-back-scroll`).
  Chromium focuses a focusable fragment target (`location.hash = '#t1'`);
  swb not checked. (M8 feature 12a)
- Document replacement: `document.open()` and a write without an insertion
  point replace the document in Chromium; swb ignores the call, also on
  frame documents. core-js's `NullProtoObjectViaIFrame` (case `about-blank`
  of `web-frames.json`) needs it only where `Object.create` is missing, and
  no target calls it. (M9 feature 15)
- Engine: `pagehide` and `unload` are not measured against Chromium (the
  probe cannot see a page that was left); Chromium 148 may skip `unload` on
  some navigations. (M8 feature 5c)
- Engine: Chromium's timing of "the end" for `data:` and `about:` documents
  is not measured; swb treats them like files. A file document that waits
  for a style sheet gives a different Chromium order from run to run. (M8 5c
  review)

#### Shadow DOM, custom elements and the top layer

- Shadow DOM, missing APIs: declarative shadow roots made by the parser of the
  page (`<template shadowrootmode>`, html5ever's `attach_declarative_shadow`;
  probe cases `declarative-js-on`, layout `declarative-js-off`; no fixture has
  them; `setHTMLUnsafe`, `parseHTMLUnsafe` and `getHTML` make and write
  them since M26 step 6); `exportparts`; the
  engine's selection and copy in flat tree order (shadow text is not
  selected). (M10, ADR 0036)
- Shadow DOM, found in 5b: `selectstart` goes to the shadow hit node and
  stops at its root; layout dumps (`boxes.rs`) list light elements only;
  1,000 nested hosts exceed `MAX_BOX_DEPTH` (256), so the deepest content
  has no box (probe `nesting-depth`, ADR 0036 section 12). (M10 5b)
- Shadow DOM, found in 5c-1:
  `::slotted()` rules reach at most 256 slots of a pass-through chain
  (`MAX_SLOT_CHAIN`); `@font-face` in shadow sheets is ignored (not measured
  in Chromium). The code that orders the sheets of nested trees
  (`shadow_including_precedes`) builds the path to the document for each
  comparison: 10,000 nested roots with a `<style>` each spend about 4 s
  there (`shadow-host-context-nested-10000`,
  `shadow-slotted-passthrough-10000`). A script that appends 40,000
  `<style>` elements of 1 KB to a document without shadow trees takes about
  25 s (not investigated). A scoped stylist is charged 4 KiB plus 256 bytes
  per rule; a rule with a long selector takes more (up to 10 times; the
  sheet itself is also charged). (M10 5c-1)
- Shadow DOM, found in 5d: `autofocus` is not processed (the focus delegate
  reads it). A focus change restyles and lays out the whole document (about
  0.9 s for 300,000 nodes), so `shadow-tab-scopes-100000` presses Tab 30
  times, not 200. With a `slotchange` listener, the events of a chain of N
  pass-through slots cost N^2 path structs (about 600 instructions each);
  without a listener they cost nothing. The set of listened event types
  never forgets a type and answers yes for all after 4,096 types. Not
  measured in Chromium: the `mouseenter` and `mouseleave` chains and the
  click's common ancestor use flat ancestors (as the `:hover` chain); a host
  that delegates focus, has a `tabindex` and no focusable content is not in
  the Tab order; `focus()` on such a host keeps the focus of a light child
  of the host. `fromElement` and `toElement` of a mouse event made in
  another realm give null for a node of the dispatch's document; reading
  `target` of a held event after its frame's document is gone throws a
  `TypeError`. GitHub: input events raise page-script errors from
  `createTreeWalker` and `getSelection`. (M10 5d)
- Top layer, unimplemented: `interestfor`; the
  `CloseWatcher` interface (the watchers stay internal); `@starting-style`,
  `transition-behavior: allow-discrete` and the `overlay` transition (swb
  now has CSS transitions since M13, but not these); the `interactivity`
  property; the `inert` attribute (the inert style flag of 6e is the place
  for it; see also the focus-fixup item of M20); the `toggle` event of
  `<details>` (the coalesced toggle task of 6a is the mechanism). Not
  copied: under a modal dialog, Chromium's double click on text outside the
  dialog selects a word of the dialog. No target uses these. (M10, ADR 0037
  section 11)
- Top layer, found in 6a: two departures of `popoverTargetElement` and
  `source` (ADR 0037 "6a implementation notes"): an invoker that leaves its
  target's document alone and comes back loses the element that a script set
  (Chromium keeps it); the queued `toggle` event of a show whose `source` is
  an element of another document has `source` null (Chromium keeps the
  element). A removal scans the removed subtree while a popover or dialog is
  in the top layer (300 removals of a 50,000-node subtree: 116 ms without,
  151 ms with one open popover); a counter of showing descendants per
  subtree would remove the scan. (M10 6a)
- Top layer, found in 6b: the engine's selection by the mouse
  (`selection::position_at`) searches only the root's fragments, so text in
  a top-layer box is selected only by select-all; `offsetParent` and
  `offsetTop` of a top-layer element follow its DOM ancestors (not
  measured); a `body` in the top layer (not measured). (M10 6b)
- Top layer, found in 6c: the show loop of nested auto popovers is quadratic
  (10,000, 20,000, 40,000 shows: 272, 1,096, 4,592 ms): each show runs
  `is_connected` in the validity checks and builds the O(depth) event path
  of `beforetoggle`. A Tab press with 10,000 nested open popovers takes 0.85
  s: the focus change restyles and lays out all boxes again (as in the 5d
  item), and `in_closed_details_content` in the rendered test walks the
  ancestors of each node. `watchers.rs`: `destroy` and `contains` scan a
  group and `Vec::remove` shifts the rest, so removing N watchers
  oldest-first is O(N^2) (3 ms for 20,000). A press in the top document with
  the release in an iframe leaves the top document's
  `popover_pointerdown_target` set until the next press (no effect found).
  Not measured in Chromium: the activation of the top-level page across a
  navigation (swb uses the frame rule: kept for the same site). swb sends no
  separate `keydown` for Shift in Shift+A (Chromium does), and the
  automation API has no key for a modifier alone. The cost of input events
  on a page without popovers is not measured. (M10 6c)
- Top layer, found in 6d: a parsed or script-set `open` attribute runs no
  dialog setup steps, so such a dialog has no close watcher: `<dialog open
  closedby=any>` is not closed by Escape or light dismiss (not measured in
  Chromium; `requestClose()` works). The `returnValue` of a prevented
  `requestClose(value)` stays until the next close (as the standard says;
  not measured). The dialog focus of the engine's host without scripts has
  no test. `close-watchers-100000-without-activation` takes 2.5 s (0.45 s in
  6c): its 100,000 `showModal` and `close` pairs each fire two events and
  run the focusing steps. (M10 6d)
- Top layer, found in 6e: `dialog-modal-over-100000-nodes` takes 16.8 s
  (limit 30 s), nearly all of it the whole-document restyle and relayout at
  each focus change (about 0.35 s per Tab press at 100,000 nodes).
  `Document::is_modal_inert` walks the flat ancestors, so `focus_delegate`
  over a deep delegating host under a modal dialog costs O(n x depth) (only
  at a click or `focus()`). Chromium keeps the sequential focus starting
  point at an element after `blur()`; swb restarts at the edge of the
  document (cases `x-dialog-tabindex`, `x-popover-inert-invoker`; older than
  6e). swb does not blur an element that becomes inert while it has the
  focus. (M10 6e)
- Custom elements, missing (ADR 0035; customized built-in elements,
  `ElementInternals`, form-associated custom elements and `:state()` came
  with M26 step 5): scoped registries (`new CustomElementRegistry()`,
  `initialize`, `customElementRegistry`); `moveBefore` and
  `connectedMoveCallback`; `formStateRestoreCallback` is never called. GitHub uses none of them. Found in 4b: a style
  write that changes nothing (`style.color = 'notacolor'`) calls no
  attribute callback (Chromium calls it, with no mutation record);
  `customElements.upgrade(node)` of a node whose own window has the
  definition is not measured (swb does nothing); a generator marker could
  skip the post-body flag test (about 12 instructions) on `[CEReactions]`
  members that cannot run script; page totals under callgrind vary by up to
  30 % (Craigslist, tasks at the time limit), so the page budget of +0.3 %
  needs a measurement without time limits. (M10 4a, 4b)

#### Documents, parsing and scripts

- Ars Technica: the Fides loader sometimes logs "Couldn't apply Fides
  experience ID to body", before any body is read (4 of 60 runs with M22
  step 5.3, 1 of 63 without it; in alternating runs 1 of 40 each). The
  cause is not examined; probably the page's own race of network
  completions against the parser. (M22 step 5.3)
- A CDATA section directly inside `foreignObject` becomes a comment in
  Chromium and text in swb (as the HTML Standard says; no target page has
  it). (M20 step 2)
- Custom parser details: Chromium runs the reactions of the adoption
  agency's first move inside the token, swb after it (html5ever cannot stop
  inside a token); the content that the parser would put into an element
  that a script adopted into another document is dropped, and its custom
  elements are not constructed (Chromium parses into the element in the
  other document); a constructor that adopts `this` into a frame's document
  gives a TypeError (Chromium: NotSupportedError "The result must be in the
  same document"; also in 4a's `createElement`); the `window.onerror`
  message of a `DOMException` that a constructor throws is `Uncaught
  NotFoundError: zz` (Chromium `Uncaught [NotFoundError: zz]`); the parser's
  alias table never shrinks (one entry per construction, bounded by the node
  limit; after the first construction every sink call does a hash lookup);
  `document.open()` or `write()` in a `connectedCallback` during the parse
  is not compared (Chromium never finishes the load). (M10 4c, ADR 0035 "4c
  implementation notes")
- Module scripts, other gaps: an event handler of one document that a script
  of another document calls resolves `import()` against the current
  document's URL (handlers share the number 0; give them one number per
  document); `modulepreload` with an `as` other than `script`: Chromium
  requests the URL and fires `error`, swb fires `error` without a request;
  the `type` of a script
  element is compared without HTML's stripping of ASCII whitespace for
  `module` and `importmap`; `toggleAttribute` and the `Attr` setters do not
  run the processing of a `modulepreload` link. A module that threw reports
  its error once per URL (Chromium: for each element); `a.js` and `a.js#x`
  cost two requests (Chromium one, from its memory cache); Chromium sends
  `Origin` on a same-origin module `GET` too; an uncaught non-`Error` object
  prints `Uncaught Error: obj` in swb (Chromium `[object Object]` in classic
  scripts, `#<Object>` in modules); if the first element of a module URL is
  removed before its turn, the fetched text stays in the module map until
  another element with that URL runs it (bounded by the 256 MiB of held
  script text). Whether the web layer still recognizes a refused module by
  the "not supported yet" prefix is not checked. `swbtools` has three
  near-copies of the probe-case generator (`lazy_cases.py`,
  `cssom_cases.py`, `module_cases.py`). (M10 3b-2, M9 feature 7)
- Lazy images: Chromium decides lazy or eager in a microtask after `src` is
  set, swb when it processes the DOM changes; keyboard scrolling jumps
  (Chromium animates it and loads images on the way); after a failed load, a
  `sizes="auto"` image without a width does not select the 100vw source
  again; `currentSrc` and `complete` of `sizes="auto"` images stay empty and
  false; a page with more than 65,536 images logs the warning of the image
  watch limit. Headless only (no paint per frame): a style change of an
  ancestor that shows a deferred image, and a width change of a loaded
  `sizes="auto"` image, take effect at the next layout, not in the next
  frame. A page with 100,000 images costs 12 s with JavaScript on before any
  scroll, with or without lazy loading (cause not known). (M9 feature 4)
- `engine` load order (BBC): swb fires BBC's `load` event before the Next.js
  hydration, Chromium after it (hydration ends at 364 ms, `load` at 725 to
  845 ms). swb compiles three `_next/static/chunks` scripts after `load`.
  Check whether scripts that a page inserts (webpack chunk loading) delay
  the `load` event as the HTML spec says. (M9 feature 8)
- `object` fallback: an `<object>` with `type` or `data` renders its
  fallback children, Chromium does not (measured: a child `div` has no
  client rect). (M10 6b)
- `web`: `prompt()` does not log its default value with the dialog line
  (compare Chromium's console text first); the `charset=` parameter of XHR
  is split without quote handling, unlike `boundary=` of `fetch` bodies
  (Chromium not measured). (M8 maintenance review; the MIME check before
  `responseXML` is the standard's since M26 step 2)
- Engine: the text of `style` and `title` elements is their descendant text;
  HTML uses the child text content. (M8)
- `link` with the `disabled` attribute still applies (older than M8). (M8)
- `web`: SVG `script` elements. Chromium runs them; html5ever does not pause
  at their end tag. (M8 feature 5c)
- `web`: the `charset` attribute of script elements (HTML uses it when the
  response has no charset). (M8 feature 5c)
- DOM members (ADR 0173), still missing. Window and navigator: `visualViewport`,
  `clientInformation`, `crossOriginIsolated`, `BarProp`, `moveTo` and
  `resizeTo`, `stop`, `webkitRequestAnimationFrame`, `scheduler`,
  `navigator.permissions`, `locks`, `storage.persist`, `userAgentData`,
  `vibrate`, real gamepads (`getGamepads` gives `null`s), `mediaSession`, `wakeLock`, `geolocation`. CSSOM:
  `CSSKeyframesRule.cssRules`, `CSSFontFaceRule.style`, `DOMQuad`. Events:
  `TouchEvent`, `Touch`, `TouchList`. ARIA members with element references.
  The departures of the parts that exist are in the ADR.
- Real sites on 2026-12-23 (30 pages, headless, macOS): duolingo.com and imdb.com
  show their pages now. imdb.com first runs a check of its server, so a picture
  after 4 s can be empty. adobe.com: the first section is 400 px high and white
  below. google.com asks for a captcha.
- HTML parser: Chrome 159 makes a processing instruction of `<?t d>` in HTML
  and serializes it as `<?t d?>`; swb makes a comment, as Chromium 148 did.
- three.js `webgl_loader_gltf.html` (2026-12-24): the page stays empty.
  `UltraHDRLoader` reads the XMP metadata with the XML parser (same
  values as Chrome), then computes 2 million pixels of the environment
  map in one JavaScript task, which ends at the task time limit of 5 s
  ("a body read: terminated: the time limit was exceeded"). A loop like
  the loader's takes 4.6 s in swb. It needs a faster interpreter for
  typed array loops, or the limit must not count this kind of task.
- XML documents (M26 step 2, ADR 0069) differ from Chromium 148 in these
  cases: the messages of the `parsererror` report are swb's (Chromium's are
  libxml2's: "Opening and ending tag mismatch: b line 1 and a"); the
  internal subset of a document type gives no default attributes and no
  comment or processing instruction nodes, and a reference to an entity with
  markup is an error; errors of Namespaces in XML end the document; a start
  tag cut by the end of the text makes no element; elements nest 512 deep
  (Chromium: 5,000 and more, also in `innerHTML`; the parser, the builder
  and the serializer do not recurse, so the XML limit can rise apart from
  the `MAX_TREE_DEPTH` of the HTML parser); each XML `innerHTML` set makes a
  new fragment node (the HTML path reuses one); the document of
  `XMLHttpRequest` has the URL of the window (Chromium: that of the response);
  `XMLSerializer` refuses a node of another document; `setAttributeNS` with
  many attributes is quadratic (100,000 attributes take 20 s);
  `scrollingElement` of a document without a window is `null` (Chromium: the
  document element of an XML document); `domain` of such a document is the
  host of the window (Chromium: not measured on an http page). (M26 step 2)
- Editing (M27 step 4): the caret does not blink;
  Backspace at the start of a paragraph after a table joins it to the last
  cell (Chromium 148 leaves it after the table); in plain text hosts
  Chromium makes a text node for each typed line break and swb keeps one.
- Editing (M27 step 6): a press on a button removes the selection in
  swb; Chromium keeps it (so `execCommand("cut")` in a click handler of a
  button finds nothing). A double click selects a word only inside one inline
  element (`ab<b>cd</b>ef` gives `cd`; Chromium: the whole word). Text
  controls get the result of a composition only, not its events; a script that
  moves the focus ends a composition at its next step, not at the blur;
  `Selection.modify` does nothing in a text control; the address field of Linux shows no
  composition text; `PageUp` and `PageDown` do not move the caret;
  `DataTransferItem.getAsFileSystemHandle` is absent, `webkitGetAsEntry()` gives `null`, and a
  `DataTransfer` whose list is in an input keeps its files when the user picks others (Chrome
  empties it); a copy writes the markup of the
  selection without computed styles; an input event's `dataTransfer` is
  not emptied after the event; a composition in a text control does not apply
  `maxlength` (Chromium keeps what fits). The cost of a motion step grows with the
  text of its paragraph (a step by a character or a word: about 5 µs per KB, by a
  line, a paragraph, a line boundary or a sentence: about 30 µs per KB; 20,000
  steps of each kind in one paragraph of 1 MB end on the time limit, hostile
  case `editing-modify-20000-times-in-one-paragraph-of-1-mb-js-on`), and a line
  step also with the siblings of the ancestors of its paragraph (0.3 ms with
  100,000 siblings): an index from node to fragment and a cache of the lines of
  the last paragraph would end both. A `DataTransfer` holds 1,024 types at most
  (Chromium 148 has no limit, and 100,000 types take it 175 s).
- Editing (M27 step 5): `findString`, `print`, `transpose` and
  `pasteAndMatchStyle` are not supported (Chromium supports them);
  `insertHTML` joins a block that it inserts into the text around it only
  where the fork's cases did (Chromium also takes the content of a lone
  nested block, `<center>`, `<details>` or `<pre>` into the paragraph), and
  does not split the formatting elements around the caret; after a list
  command the caret stays at its character (Chromium: at the start of the
  item); `selectAll` does not give the focus to the host. The lists of
  these departures are `departures.json`, `query_departures.json` and
  `html_departures.json` in `crates/engine/tests/editing/`. A text control
  restores the selection from before the edit on undo, as Chromium 148 does
  (the fork selected the text that came back).
- `web`: `p::-webkit-foo` throws `SyntaxError` (Chromium accepts unknown
  prefixed pseudo-elements); `createHTMLDocument` documents report
  `readyState` `complete` (Chromium: `loading`). Not in the probe. (M8 feature
  6b)
- DOM: html5ever, fragment case with a `table` context: after a `thead`
  start tag, later `tbody`, `tfoot` and `thead` start tags are ignored
  (`t.innerHTML = '<thead><tbody>'` gives one `thead`; Chromium gives
  `thead` and `tbody`). `tbody` or `tfoot` first and the whole-document
  parse are correct, and swb sets up the fragment case as the standard says.
  Report it upstream, or parse such markup another way. (M8 6b review)
- `web`: `baseURI` of a node in a `DOMParser` document with a `base` element
  gives the page URL; Chromium follows the `base` element. (M8 6b review)

#### Web IDL bindings and DOM objects

- `navigator.deviceMemory` has no `[SecureContext]` in swb's IDL
  (`navigator-extensions.idl`, `workers.idl`), where the Device Memory
  specification has it, so swb shows it on origins that are not secure.
  The generator applies `[SecureContext]` since M22 (ADR 0059; `Clipboard`
  has it). Chromium is not measured there. (M20 step 6a)
- `Document` has no named properties (`document.nm` for `img`, `form`, `embed`,
  `object`, `iframe`); the obsolete `name` member exists since M26 step 1 and
  `document.all.m` finds the image. (M20 step 6c)
- Obsolete members and ARIA (M26 step 1): `HTMLMarqueeElement` has only its plain
  members (not `behavior`, `direction`, `loop`, `scrollAmount`, `scrollDelay`,
  `start()`, `stop()`), `HTMLFrameElement` not `contentDocument` and `contentWindow`,
  `Document` not `clear()`, `captureEvents()` and `releaseEvents()` (its colors since M26 step 6), and
  `Element` none of the element-reference ARIA members (`ariaControlsElements`, ...); the ARIA reflection is the string one.
- Declarative roots and view members (M26 step 6, ADR 0036 amendment): `Document.lastModified`
  ignores the `Last-Modified` header; `checkVisibility()` is true for an
  `area` in Chromium and for the content of off-screen `content-visibility:
  auto` boxes with `contentVisibilityAuto` (false in Chromium), and a frame
  with `display: none` has boxes; the carets are only those of the window's
  document and the descent ignores transforms and `display: contents`;
  `setHTMLUnsafe()` in an XML document parses XML (Chromium: HTML);
  `Document.linkColor` restyles existing links (Chromium does not); the
  fragment parser stops at 511 levels (Chromium 512); `disabledFeatures:
  ['shadow']` does not stop a declarative root; no `Element.setHTML()`,
  `Element.part`, `shadowrootcustomelementregistry` and `Document.parseHTML`
  (Sanitizer API); the `x` and `y` of `SVGImageElement` are missing; swb's
  layout did not match Chromium's for `dir=rtl` set by a script on the `html`
  element and for `writing-mode: vertical-rl` in the `x` rows of a dropped
  probe case (separate backlog items of layout, not measured further).
- `document.all`, not copied from Chromium: an element with an empty `id`
  attribute answers `document.all['']`; the same `HTMLCollection` for
  repeated `namedItem` calls with one name (also for the other collections,
  `collections-01`). (M20 step 6c)
- Each named lookup with N matches copies N node ids into a new collection:
  with 100,000 elements that share an id, a lookup takes 0.3 ms, and 2,000
  kept results reach the heap limit (the page stops; no crash). A shared
  list (`Rc<[NodeId]>`) or Chromium's cache per name would remove the copy.
  (M20 step 6c)
- `web`: the `stack` of a `DOMException` that a binding throws is a data
  property (Chromium: an accessor with the same attributes and text).
  (M25 step 3b)
- `web`: overload resolution selects the overload before it converts the
  earlier arguments (Web IDL: after). Observable only for an overload whose
  distinguishing argument is not the first; the IDL files have overloads now
  (`bindings/overload.rs`), but none was checked for this. (M8)
- `web`: `[Reflect]` of `double` (needs the HTML float parser) and of
  element references is not generated. (M8)
- `web`: Chromium lists the attributes of `Event.prototype` and
  `DOMException.prototype` in its own order; swb uses the specifications'
  order. (M8)
- `web`: where Chromium departs from Web IDL §3.9, swb follows Web IDL.
  `Reflect.defineProperty` of a refused index or name answers `true` in
  Chromium; `Object.create(list)[0] = x` writes in Chromium (Web IDL
  refuses); `Object.create(collection).f1 = x` is refused in Chromium (Web
  IDL defines it on the receiver); Chromium's `[[OwnPropertyKeys]]` lists
  stored strings before the names, symbols first for `DOMStringMap`, all
  supported names (also hidden ones such as `length`), and no names for
  `HTMLFormElement`; `storage.getItem = x` makes an own property in Chromium
  (Web IDL: the named setter). Change only if a page depends on one. (M8
  feature 4c1)
- `web`: the message prefixes of exceptions from indexed and named getters
  and from the name enumeration ("Failed to read an indexed property [0]
  from 'X': ") are guesses in Chromium's form; a probe needs an interface
  whose getter throws. (M8)
- `web`, 4c2: `Object.preventExtensions(window)` throws in Chromium (the
  WindowProxy refuses); swb's global object becomes non-extensible. A mark
  like the immutable-prototype one would do (a hook would make the global
  object exotic). (M8)
- `web`, 4c2: the named property visibility algorithm does not skip a named
  properties object on the prototype chain (Web IDL §3.9.7); add it with the
  `WindowProperties` hooks. (M8)
- `web`, 6x: `Location` needs the immutable-prototype mark; Chromium's
  message names it `'[object Location]'`, swb's `object_text` would give
  `#<Location>`. (M8)
- `web`: `Object.getOwnPropertyNames` of `WindowProperties` lists no names
  (as in Chromium, measured); Web IDL with
  `[LegacyUnenumerableNamedProperties]` would list them. (M8)
- DOM strings: `CharacterData.data`, `document.title`, the conversion to
  `DOMString` (`CSS.escape('a\ud800b')`, `style` values), storage keys and
  values hold Rust strings, so a lone surrogate reads back as U+FFFD
  (`t.data = '\ud800'`); Chromium keeps it. A limit of the DOM string type.
  (M8 4c2 review, 7a1 review, 8b)
- `web`: `[Unscopable]` is not generated; Chromium has `Symbol.unscopables`
  on the prototypes of `Element`, `Document`, `DocumentFragment`,
  `CharacterData` and `DocumentType`. (M8 feature 6a)
- `web`: with expandos, `Reflect.ownKeys` of a `NamedNodeMap` lists the
  named properties first (Web IDL); Chromium lists the expandos first. (M8
  feature 6a)
- `web`: Chromium returns the same collection object for the same
  `getElementsBy*` arguments while it lives; swb makes a new one per call,
  and one per `window[name]` read. This needs a weak table keyed by (node,
  kind, arguments). (M8 feature 6b)
- `web`/`engine`: cloneable platform objects other than `DOMException`
  (`DOMRect`, `DOMPoint`, `ImageData`, `Blob`) and the transfer of types
  other than `ArrayBuffer`; `Location.ancestorOrigins` and its own
  `valueOf`; Chromium's percent-encoding of a space in a host and its
  `protocol` changes between special and non-special schemes (swb follows
  the standard); Chromium's text of invalid URLs in `SyntaxError` messages;
  a script's traversal changes the URL after the script's task, Chromium in
  the traversal task (a timer queued after `back()` sees the new URL one
  pump early); Chromium's limit of `history.state` size and its rate
  throttle of history calls are not measured (swb: 4 MiB, 64 pending
  traversals); transient activation is not looked at for `location`
  navigations during the load; `location.search = ''` on a URL with a
  fragment loads a new document in Chromium (swb: same URL, the state
  stays); the `stack` of errors is built at its first read, so an accessor
  `message` runs then, also inside `structuredClone`. (M8 feature 8a1)
- DOM/`web`: a `style` attribute that CSSOM creates is appended to the
  attribute list where the write happens; Chromium appends it when the list
  is first read (`getAttributeNames()` gives `a,b,style` in Chromium,
  `a,style,b` in swb). `getClientRects()` of an inline element with a block
  child lacks Chromium's first zero-size rectangle. (M8 feature 11d)
- `web`: writes to `Attr.nodeValue` and `Attr.textContent` do not change the
  attribute (and so not its handler). Check that a focused element that
  `innerText=` removes is blurred as in Chromium (with `blur` and without
  `focusout`). A termination of the script during the click of a checkbox
  leaves the checkbox toggled. (M8 6d1 review)
- `web`: `Object.getOwnPropertyNames` of an `HTMLCollection` with an expando
  lists the expandos before the named properties; Chromium lists the named
  properties first. (M8 6b review)
- `web`, `element.style`: `grid`, `grid-template`, `mask`, the system fonts,
  multi-layer `background` and a `text-decoration` with a thickness are kept
  as written (their longhands read `""`); whitespace runs in custom
  properties collapse; `lab()` and `oklch()` keep their units as written; no
  `all`; `length` and `item()` cover swb's longhands only. The block of an
  element of another document (template contents, a `DOMParser` document)
  uses the quirks mode of the window's document. (M8 feature 7a1)

#### Other web APIs, viewport and timing

- `IndexedDB` (ADR 0169), the rest: storage buckets, `navigator.storage.getDirectory()`,
  `usageDetails`, `persist()`; the removal of the least used origins when the space is used
  up; `QuotaExceededError` as an interface of its own (Chrome 159); names with lone
  surrogates (the bindings use Rust strings); one lock for all databases, so a long
  request holds up other tabs; a file is not written anew while writers overlap without a
  gap; a database is read into memory whole.

- GitHub, missing APIs (found in the feature 8 diagnosis; no effect on the
  first view): `PerformanceObserver` does not support the type `event`
  (M25 step 3b added `resource`); the page reads these APIs that swb lacks and falls back without
  them: `navigation`, `document.prerendering`,
  `document.wasDiscarded`, `trustedTypes`,
  `SuppressedError`, `navigator.locks`, `serviceWorker`,
  `getInstalledRelatedApps`, `Intl.ListFormat`, `Intl.Locale`,
  `PerformanceEventTiming`, `document.startViewTransition`; `window.open`,
  `stop` and `find` are missing; `screen` is not an `EventTarget`;
  `getClientRects()` of an inline element with inline children gives one
  rectangle (Chromium one per child span); Chromium's React makes three more
  `useId` values (`_r_6_` against swb's `_r_0_`). swb writes no console line
  for a failed resource load (Chromium: "Failed to load resource ...").
  After GitHub's `load` swb runs 16 whole-document style flushes of about 25
  ms (404 ms) and 16 layouts of about 5 ms; Chromium has 32 style
  recalculations in 96 ms and 11 layouts in 26 ms: an incremental restyle
  would save most of it. The pixels that remain: the avatars (image
  resampling), `text-overflow: ellipsis` in the commit message column, glyph
  edges. (M10 feature 8) Resource Timing (M25 step 3b, ADR 0066): the script of a
  worker has no entry in the timeline of its owner, `link` with `rel`
  `prefetch`, `input type=image` and `object` do not load (so
  they have no entries), `modulepreload` has `initiatorType` `script`
  (Chromium: `other`), the entries of virtual time are made at the response,
  and the connection phases are at `fetchStart`. `plog.py moments` request
  times have no swb counterpart. (M22 step 3.1, M20 step 6b, M15 step 6b)
- `web`: no `window.visualViewport` (Chromium has it; a zoom step fires
  its `resize`, and the probe cases of M24 read `width`, `height` and
  `scale`; `crates/automation/tests/zoom.rs` gives the pages a stand-in). `Screen` has no `onchange` or `isExtended`;
  `screen` is the viewport times the zoom (M24 step 3), also in the GUI. The table's `clientWidth` and
  `clientHeight` are not the wrapper box's (Chromium includes the caption).
  (M8 feature 7b1 and its review) `screen.orientation.lock` is missing too
  (the probe rows read it and `visualViewport`; the test defines a stand-in
  for `visualViewport`). (M15 step 5)
- Interfaces that YouTube's scripts test for and swb lacks: `AudioContext`,
  `ClipboardItem` (also no `onclipboardchange`), `DOMError`, `GeolocationPositionError`,
  `IDBKeyRange`, `MediaMetadata`, `Notification`, `OfflineAudioContext`,
  `PressureObserver`, `Profiler`,
  `ReadableStreamBYOBReader`, `SharedWorker`, `SuppressedError`,
  `WebGL2RenderingContext` (M23 adds the last one).
  (M20 step 1; M22 step 4 for `ClipboardItem`; M25 step 3a for
  `CompressionStream` and `DecompressionStream`)
- The interfaces of gamepads: `navigator.getGamepads()` exists (an array
  of four `null`s, only in a secure context, as in Chromium 148), but
  `Gamepad`, `GamepadButton`, `GamepadHapticActuator`, `GamepadEvent` and
  the window handlers `ongamepadconnected` and `ongamepaddisconnected` do
  not (Chromium 148 has them; `tools/probes/script-interfaces.json`, case
  `gamepads`). A page that tests `typeof Gamepad` or sets the handler's
  property sees the difference. (M25 step 3a)
- `console`: Chromium's `context()`, `createTask()` and the accessor
  `memory` are not in swb; `table()` writes its first argument like
  `log()` and draws no table; the time of `timeEnd()` and `timeLog()` is in
  whole milliseconds (`label: 3 ms`). The probe tool cannot read the text
  that Chromium's console shows, so these texts follow the Console Standard
  and Node.js. (M25 step 3a)
- `DecompressionStream`: the reason of an error in the DEFLATE data is always
  "invalid deflate data" (zlib has many: "invalid block type", "invalid
  stored block lengths", ...); `flate2` gives no reason. Parsing the
  DEFLATE blocks in swb would give them. A gzip header longer than 128 KiB
  fails (zlib accepts it; not measured), and the header parse looks at the
  whole stored header again for each input chunk (bounded by the 128 KiB; a
  state machine would make it linear). (M25 step 3a and its review)
- `navigator.deviceMemory` is the constant 32, the value of the machine that
  captured the YouTube fixture (the replayed `next` bodies hold it). A
  fixture captured on another machine needs the same value, or the rule
  must leave out `memoryTotalKbytes`. `downlink` is 10 in swb and 9.3 (it
  varies) in Chromium. (M20 step 6a)
- `navigator.plugins` and `mimeTypes` are empty, as in Chromium's headless
  shell; headful Chrome lists five PDF plugins. Pages that check
  `plugins.length` can take swb for a headless browser. (M9)
- Message ports, found in feature 9: no `MessageEvent.userActivation`
  (`BroadcastChannel` exists since M27 step 3); the port registry is per runtime (the
  frames work makes it page-level, with `Task::PortMessage` going to the
  owner's runtime); `initMessageEvent` with a `source` that is another kind
  of `EventTarget` is not measured; a hanging task count keeps a port alive
  if the document drops its tasks (unload; no effect today). In virtual time
  `performance.now()` does not advance inside a task, so React's scheduler
  never yields after 5 ms (BBC: 3 port messages, Chromium 52); the record of
  `bbc.rs` does not change. GitHub's React scheduler uses `MessageChannel`
  too (survey `github-swb`). (M9 feature 9)
- `web`/`engine`: `window.clientInformation` is missing; `visibilitychange`
  and `document.hidden` do not follow the GUI (a minimized window or a
  hidden tab; the engine needs a `Page::set_visible` that fires the event as
  a task and stops frames); the `visibility-state`, `paint`,
  `largest-contentful-paint`, `layout-shift`, `longtask` and `event`
  performance entry types, and the request phases of the navigation entry
  (times from `net`; Resource Timing has them for resources now), are missing; `PerformanceObserver.supportedEntryTypes`
  should be one frozen array (`[SameObject]` for a static attribute in the
  generator); a `TextDecoder` result above 64 MiB should convert into the
  string in a stream, and `buffer_range` copies and `TextDecoder` builds its
  string before the heap counts the bytes (a peak of 406 MiB for 64 MiB of
  input); `measure()` with the name of an old mark scans the buffer (1.9 ms
  in a full buffer; a map from name to the last mark would make it
  constant); Chromium runs idle callbacks only when the compositor is quiet,
  swb in the first gap after the load (check on a target whether a page's
  idle work comes earlier than in Chromium). (M8 feature 8a2 and review)
- `layout`: a `<select>` and a stretched text field do not take their width
  from their height through an `aspect-ratio` (Chrome: 100x50 for a height of
  50 px and 2/1); `<input type=color>` keeps its height of 27 px in Chrome. (macOS, 2026-12-23, review)
- `web`/`style`: `DOMQuad` and Chromium's `SVGMatrix`, `SVGPoint`,
  `SVGTransform` interfaces are missing. Times do not accept `calc()` (Chromium: `calc(1s + 2s)` is
  `calc(3s)`), timing functions do not accept `linear()`, and matrix strings
  do not accept `calc()`; names in `transition-property` are lower-cased
  only for the properties that swb knows (Chromium knows more). An explicit
  `undefined` between arguments of `scale()` and `rotate()` is a missing
  argument in swb and `NaN` in Chromium. Chromium hangs on `new
  DOMMatrix('perspective(none)')`; swb gives the identity (the
  specification's value). The `-0` results of 3D inverses are not checked
  (the probe tool prints `-0` as `0`). The matrix string parser
  (`transform_list.rs`) repeats the function-name table of
  `properties/transform.rs`; one table could serve both. (M8 feature 11c1)
- `web`/`layout`: `getTotalLength` measures curves with 64 chords (a circle
  with `r=10`: 62.839, Chromium 62.427) and gives 0 for an element that is
  not drawn (Chromium computes it from the attributes, also for `display:
  none` and detached elements). `getBBox` gives 0, 0, 0, 0 for an element
  that swb does not draw: a `rect` in `defs` (Chromium 0, 0, 5, 5 for a 5×5
  one) and a nested `<svg>` and its children (Chromium the box of the nested
  content; swb draws them as part of the outer `<svg>`). SVG `text` has a
  box (M17 step 2), a `<tspan>` has none. No `getCTM`, `getScreenCTM`,
  `createSVGPoint`, `createSVGMatrix`, `getPointAtLength`, `DOMPoint` or
  `DOMMatrix` (no target calls them). (M8 feature 7b2)
- `web`: SVG animated values (`SVGAnimatedLength` and the others, with `x`,
  `width`, `viewBox`, `transform`), the URL members of SVG `a`, the filter
  and animation element interfaces (`SVGFilterElement`, `SVGFE*`,
  `SVGAnimationElement`), `style`, `focus`, `blur` and `on*` on SVG elements
  (6d); MathML elements are plain `Element`; no `Audio` factory; `new
  Image(undefined, 5)` sets no `width` (Chromium `0`); Chromium lists
  `Option`, `Image` and `Audio` in another order among the window's
  properties. (M8 feature 6c2)
- Scroll methods: on an argument conversion error they throw, where
  Chromium returns a rejected promise; a `focus()` scroll is lost if the
  element is removed or hidden before the next geometry read. (M8
  feature 7b1 review)
- `web`/`dom`: `IntersectionObserver` options `scrollMargin`, `delay` and
  `trackVisibility` have no effect and `isVisible` is false; `clip-path` and
  masks do not clip a target; the clips use the transformed border box minus
  the border widths (wrong under scale transforms). `ResizeObserverEntry`
  arrays are not `[SameObject]`; no vertical writing modes; `zoom` is not
  undone. `MutationObserver`: `replaceWith(self)` makes one record (Chromium
  two); the old value of `style` after CSSOM writes is the live text
  (Chromium's is stale); a change through a hook of a legacy platform object
  (`dataset`, `style` setters) queues the delivery microtask at the next
  native call or checkpoint, so its order against promise jobs inside one
  script can differ. `Page::observers_due` copies the scroll offsets at each
  turn while observers exist (a generation counter in the scrollers would
  avoid it). Records past 131,072 in one task are dropped (Chromium delivers
  them all): a registry keeps a Rust copy of each record next to the
  JavaScript objects of the delivery; a `MutationRecord` made on access
  would raise the bound. The SVG geometry properties `x`, `y`, `cx`, `cy`,
  `r`, `rx`, `ry` are not CSS properties in swb (`style.setProperty('x',
  '1')` changes nothing). (M8 feature 9a)

### WebAssembly

- The core 2.0 with vectors, tail calls and exceptions, and the JavaScript API in
  windows and workers, are done (ADR 0170). Left, in the order of their use by
  sites as far as known: threads and shared memories (need `SharedArrayBuffer` and
  cross-origin isolation), the types of the garbage collection proposal, the stack
  switching for promises (`WebAssembly.Suspending`, `promising()`), memories with
  64-bit addresses, more than one memory, `Memory.prototype.toResizableBuffer()` and
  `toFixedLengthBuffer()`, the import of string built-ins.
- Speed: the interpreter needs 2 to 12 times the time of V8 11.3. A compiler to machine
  code needs `unsafe` code and an ADR of its own. (ADR 0170)
- A call between a script and WebAssembly code costs about 0.1 µs, twice a call
  between two scripts. (ADR 0170)
- `Error.prototype.stack` has no lines for the functions of a module (Chromium:
  `wasm://wasm/…:wasm-function[1]:0x20`). (ADR 0170)
- A streaming compilation starts when the whole body is here. (ADR 0170)

### Workers, streams and Web Crypto

#### Workers and messaging

- Dedicated workers are done (M22). Open: Media Source Extensions in
  workers (`MediaSourceHandle`, `MediaSource.handle`; owner, 2026-11-30:
  out of M15; ADR 0057 section 1). Chromium's behaviour for workers is in
  `tools/probes/web-workers.json`, `workers-modules.json` and
  `workers-hls.json`. (M15 backlog, M22)
- Members of Chromium's worker global that swb's lacks: `FontFace`,
  `UserActivation`, `onresourcetimingbufferfull`,
  `MessageEvent.userActivation`. (M22 step 3.1)
- `DOMMatrix` and `DOMRect` cannot be cloned in a message (Chromium takes
  them; player-diagnosis 9.6; also in pages). (M22 step 3.1)
- A message from another thread that arrives during a long task of the page
  is due at the end of that task. A timer that came due during the task
  then runs first; Chromium keeps the order of arrival. (M22 step 3.3)
- `data:` workers: `self.origin` and the origin of their requests are the
  page's origin in Chromium and opaque (`null`) in swb (ADR 0057
  section 11). Give them the origin of their owner if the owner wants it;
  wpt `dedicated-worker-import-data-url` (14 tests) would then pass.
  (M22 steps 3.3, 3.5, 3.6)
- A worker whose `Worker` object was collected and that throws reports only
  to the console. Chromium's rule was not measured. (M22 step 3.3)
- The heap share of the workers (ADR 0057 section 9). A large worker heap
  near the end of the shared 512 MiB can end a small worker at its next
  collection. With many idle workers, one task can add little (64 workers:
  about 7 MiB). What a worker adds in an endless task counts only after the
  task, so workers that start one after the other can pass the total (128
  of them: at most about 2.8 GiB by calculation). A reservation of the part
  that a task may add would close the last point. (M22 step 3.3)
- No test covers a thread that the system refuses to start (the next worker
  in the queue gets its turn, and the `Worker` an `error` event). (M22
  step 3.3)
- Muted errors (HTML): the `error` event of a worker hides the errors of
  scripts of other origins, as in Chromium. Two parts are open: a page's
  classic scripts of other origins are not muted (the event has the message
  and the place instead of `Script error.`), and the rejections of such
  scripts fire `unhandledrejection`, in pages and workers, where Chromium
  fires nothing (case `import-scripts-string-code`). The engine would have
  to note the script of a rejection. (M22 step 3.5)
- While the page itself waits for the network in virtual time and no worker
  does, a worker in the middle of a task stops until the answer comes (the
  rule "tasks go on" holds only for the requests of workers). The place of
  the page's own answers among those of the workers depends on the network.
  (M22 step 3.5)
- A `fetch()` of a worker that the server never answers keeps the answers
  of the other workers in virtual time. (M22 step 3.5)

#### Web Crypto

- `crypto.getRandomValues` with more than 65,536 bytes throws a
  `DOMException`; since a change of the specification it is a
  `QuotaExceededError` object with `quota` and `requested` (9 web platform
  tests; Chromium passes them). (M22 step 1)
- `crypto.subtle`: `generateKey` and `exportKey` for AES and HMAC (each is
  small), JWK, PBKDF2 and HKDF, a `CryptoKey` in `structuredClone` and
  `postMessage`, RSA and ECDSA `verify` (the payment scripts of BBC read
  them and make no call). (M22 step 4)
- `digest` and HMAC copy their input once. A js API that lends the bytes of
  a buffer would save the copy for the largest buffers. (M22 step 4)
- `additionalData`, a long GCM IV and a long HMAC key are hashed in one
  piece, without `check_time()` between slices: 400 MiB delays a worker's
  `terminate()` by about 0.3 s. `buffer_range_with_spare` (and
  `buffer_range` before it) allocates the copy before it charges the heap;
  the allocation is at most the size of a buffer that exists. (M22 step 4
  review)

#### Streams

- `ReadableStream`: Chromium accepts a primitive as the underlying source
  (`new ReadableStream(5)`) and throws a `RangeError` for an unknown `type`;
  swb follows the standard (a `TypeError` for both). No page is known to
  care. (M22 step 5.1)
- The size functions of the strategies are kept per realm for the life of
  the runtime (two functions per realm that ever read `size`). (M22
  step 5.1)
- After a termination in the middle of nested tee steps, the steps that
  waited stay in the list until the next tee step of the runtime. (M22
  step 5.1)
- swb reads the members of `QueuingStrategy`, `UnderlyingSink` and
  `Transformer` in Web IDL's order. Chromium reads `size` before
  `highWaterMark`, `type` and the `*Type` members first, and `start` last.
  (M22 step 5.2)
- A transformer's `cancel` is neither read nor called, as in Chromium 148.
  Follow Chromium when it adds it (WPT `transform-streams/cancel.any.js`:
  1 of 11 in both). (M22 step 5.2)
- `encoding/streams/decode-utf8.any.js` stops at its `SharedArrayBuffer`
  tests (swb has no `SharedArrayBuffer`), so its two tests of transferred
  buffers do not run. (M22 step 5.2)
- When a pipe ends, swb removes it from its signal's list with a linear
  search (at most 65,536 pipes per signal). (M22 step 5.2)

#### Bodies and fetch streaming

- `Blob.text()`, `arrayBuffer()` and `bytes()` settle at once; Chromium
  takes two tasks (probe case `order-late`). The task of `fetch/consume.rs`
  would do it. (M22 step 5.3)
- A resolved promise whose value is a string keeps about 13 bytes of heap
  that a collection does not give back (60,000 `Blob.text()` or
  `new Response().text()` calls with the promise dropped: 0.77 MB);
  `arrayBuffer()` does not. Also with the code before this step. Look at
  the string table or the promise reaction records of the engine. (M22
  step 5.3)
- Each clone of a body counts the whole shared vector in the heap
  (`BodyState::heap_size`, as `BlobBytes` does), so 10,000 clones of a
  1 MiB body reach the heap limit, though the memory is one copy. The same
  for streams over a Blob (`body_source.rs`, `Bytes::heap_size`): nine live
  `blob.stream()` of a 63 MiB Blob reach the 512 MiB limit. (M22
  step 5.3)
- The read of a body (`fetch/consume.rs`) makes short-lived copies of the
  chunks and of the text that the heap charge does not count (about 2 to 3
  times the collected size, which is charged). (M22 step 5.3)
- A `ReadableStream` as a request body (`duplex: 'half'`): Chromium accepts
  it for `new Request`, and its `fetch()` fails over HTTP/1.1. swb throws a
  `TypeError` for both (ADR 0058 section 1). (M22 step 5.3)
- A body from the network has no idle time limit (the whole-body path had
  60 s for the request): the thread of a body whose server stalls waits
  until the server closes. A body in collect mode (unread, read by `text()`
  and the others, cloned, or pinned past 32 streaming bodies) so holds one
  of the 8 places of the API pool, and 8 of them stop every further
  `fetch()` and XHR of the page. A streaming body holds one of 32 streaming
  places, a cancelled one one of 32 detached places. A per-read idle limit
  in the transport (`lost.rs` could carry it) or a time limit for a body
  that nobody reads would close it. (M22 step 6)
- In virtual time a response whose connection breaks in the body fails
  `fetch()` (the loader reads the body whole there); Chromium resolves
  `fetch()` and fails the body. (M22 step 6)
- `stream_decoder` is made for an opaque response too, so more than 4
  codings fail a `no-cors` fetch. Make it only after the response kind is
  known (the loader knows it after `fetch_request_with`). Older than
  step 6 (review N1). (M22 step 6)
- The memory of the decoders (a brotli window of up to 16 MiB per body), of
  the chunks of up to 2 MiB in the heap and of the threads of streaming
  bodies is outside the document's budget: `fetch-endless-slow-readers`
  reaches about 1 GB resident for a budget of 256 MiB (40 bodies). Count
  the decoder window in the reservation, or lower the cap of streaming
  bodies per page (review N3). (M22 step 6)
- After an abort, the stream of a `fetch()` body whose `Response` the page
  dropped (it holds only the stream) errors at its next read, not at the
  abort, so its `reader.closed` without a pending read settles late. The
  signal holds responses weakly (review S2). (M22 step 6)
- The null body statuses (204, 205, 304) give an empty body with a stream,
  as in Chromium 148; the standard says `null` (a web platform test that
  checks it would fail). (M22 step 6)

### WebGL

- WebGL 1 (`getContext('webgl')`, `'experimental-webgl'`,
  `WebGLRenderingContext`) exists since ADR 0180 section 6 (it was not
  in M23). What is open (ADR 0180, step 3):
  - Extensions (ADR 0183 section 1): a WebGL 1 context has 27 on the
    Mac; Chrome 159 lists 39. Not there, besides the formats that the
    Apple renderers lack (BPTC, ASTC, ETC): `WEBGL_multi_draw`,
    `EXT_disjoint_timer_query`, `EXT_clip_control`,
    `EXT_polygon_offset_clamp`, `EXT_texture_mirror_clamp_to_edge`,
    `WEBGL_blend_func_extended`, `WEBGL_polygon_mode`,
    `WEBGL_compressed_texture_etc1`, `WEBGL_compressed_texture_pvrtc`.
  - Floating-point textures of WebGL 1 (ADR 0183 section 1), what is
    left: `copyTexSubImage2D` into a floating-point image of `RGB`,
    `ALPHA`, `LUMINANCE` or `LUMINANCE_ALPHA` is `INVALID_OPERATION`
    (Chrome copies): the driver has it as `RGBA`, so the texture would
    need a swizzle after the copy. OpenGL ES 3.0 itself allows no copies
    between floating-point and normalized images, which WebGL 1 has: a
    Linux driver may refuse them. A draw into several color attachments of which one
    is an `RGB` float texture writes no alpha to the others (the alpha
    mask is one for the draw). Every such image costs four channels of
    memory, also `LUMINANCE` and `ALPHA`. An image of `RGB` or
    `LUMINANCE` floats without data is filled with alpha 1 by uploads in
    parts of 4 MiB.
  - Limits of a WebGL 1 context that differ from Chrome 159 on the same
    machine: 64 combined texture units (32), 31 varying vectors (30),
    points up to 256 or 64 pixels (511), 6 draw buffers with
    `WEBGL_draw_buffers` (8).
  - Chrome has the member `texElementSubImage2D`. Chrome keeps the size
    and the type of a `vertexAttribPointer` call that fails.
  - `texSubImage2D` into a WebGL 2 image of an unsized format: Chrome
    159 on macOS takes only the pairs of the effective format (an image
    of `RGBA` with `UNSIGNED_BYTE` refuses `UNSIGNED_SHORT_4_4_4_4`,
    from a view and from an `ImageData`); swb takes the pairs of OpenGL
    ES 3.0.6 Table 3.3, as Chromium 148 on Linux does.
  - Not measured: the extensions of a context after a loss and a restore
    (no page can lose a context without `WEBGL_lose_context`).
  - A draw of a WebGL 1 context sends two records before and two after
    it for each texture that WebGL 1 does not sample. If a page draws
    much with such textures, keep the state of the units instead.
  - The array check before a draw (`array_bounds.rs`) runs on macOS
    only, for both versions, as Chrome 159 on macOS answers. Measure
    Chromium on Linux with the cases `webgl1-draws`, `buffers-and-ranges`
    and `instanced-calls`, and turn it on there if it answers the same.
  - Linux: the record `PrimitiveRestart` in
    `gl-ffi/src/vertex.rs` (`GL_PRIMITIVE_RESTART_FIXED_INDEX` off for a
    WebGL 1 context) and `gpu_process_webgl1.rs`. A WebGL 2 context
    sends no such record, so the defect "the GPU process on Linux never
    enables `PRIMITIVE_RESTART_FIXED_INDEX`" below stays; with the
    record its fix is one line in `Context::set_version`.
  - The Khronos pages on macOS (2026-12-24, and the same on 2026-12-25 after
    the merge of the original's M23; all 2071 pages of WebGL 1 and
    2, release build on the accelerated renderer; Chrome 159 for
    comparison): 2050 pass. The 21 others, by cause:
    - As in Chrome: `shader-with-double-underscore` fails, and
      `gl-teximage`, `origin-clean-conformance` and
      `oes-draw-buffers-indexed` give no final line.
    - Too slow for the limits of a headless run (5 s for a script, 30 s
      for the long tasks of a document) without a JIT:
      `multisample-corruption`, `out-of-bounds-uniform-array-access`,
      `uninitialized-test-2`, `vertex-id-large-count`.
    - Limits of swb: `context-creation-and-destruction` (1 GiB for the
      drawing buffers of a page), `offscreencanvas-transfer-image-bitmap`
      (both versions: more workers with a context than the 8 channels of
      the GPU process), `khr-parallel-shader-compile` (below).
    - The six pages of `conformance2/wasm` with 16 GiB: no 64-bit memory
      in the WebAssembly engine.
    - `tex-image-svg-image-no-natural-width-and-height` (2 checks,
      below), `texture-video-transparent` (a video with an alpha channel
      is opaque), `tex-image-10bpc` (images are decoded to 8 bits).
  - From the last review (2026-12-24; pages in Chrome 159):
    - A 2D canvas counts as drawn (it gives `texSubImage2D` other formats,
      ADR 0183) in Chrome also after `fillRect` outside the canvas, `save()`
      or `scale()`, and not any more after some `getImageData` calls.
    - `getContext` calls the getters of the options in Chrome also when it
      makes no context (the canvas has one, or an unknown name).
    - A view of a resizable `ArrayBuffer` is a `TypeError` for the uploads in
      Chrome (Web IDL without `[AllowResizable]`); swb takes it.
- From the reviews of the sources of textures and of transform feedback
  (2026-12-24; Chrome 159 is the reference):
  - Animated WebP and APNG images lose the colors under a low alpha in a
    texture without `UNPACK_PREMULTIPLY_ALPHA_WEBGL`, and in an
    `ImageBitmap` with `premultiplyAlpha: 'none'`: the frames of an
    animation exist premultiplied only (`Images::start_animation`). Still
    PNG and WebP images keep them.
  - `drawImage` of a WebGL canvas whose drawing buffer is larger than the
    canvas (`drawingBufferStorage`): swb scales the buffer to the canvas,
    Chrome draws its top left part without scaling.
  - `gl_DepthRange` counts as one uniform vector of a fragment shader,
    Chrome counts three: with 1,022 or 1,023 other vectors swb links the
    program and Chrome does not.
  - SVG images as textures: a side of 16,384 px is `INVALID_VALUE` (over
    the canvas budget; Chrome uploads), and a size that no texture has is
    `INVALID_VALUE` (Chrome: `OUT_OF_MEMORY`).
  - After an upload of an SVG image without a size (`INVALID_VALUE` in
    both), Chrome's texture has a level of 0 by 0 px; in swb the level stays
    as it was (2 checks of the Khronos page
    `tex-image-svg-image-no-natural-width-and-height`).
  - A page that keeps 16 contexts of 2048 by 2048 px reaches its limit of
    1 GiB (`context-creation-and-destruction`, 3 checks): the call is
    `OUT_OF_MEMORY`. Chrome loses the oldest context only by the count.
  - A canvas that moves to another document of the page (`appendChild` into
    the document of an `iframe`) loses its bitmap and its context; Chrome
    keeps both. The move of a node (`web/src/state/moved.rs`) would have to
    take the canvas of the engine, its place in the memory budget and the
    node of its context along (2D and WebGL). Not new: it was so before
    WebGL on macOS. A canvas that transferred its control loses its
    link in the same way: the frames do not show any more, and it takes a
    context.
  - A texture of `WEBGL_depth_texture` in a WebGL 1 context gives a shader
    (d, 0, 0, 1); Chrome gives (d, d, d, 1), as OpenGL ES 2.0 has it for a
    luminance. WebGL 2 is right. The swizzle of the texture would have to be
    set for the contexts of WebGL 1.
  - `compressedTexSubImage2D` with two errors at once gives
    `INVALID_OPERATION`; Chrome gives `INVALID_VALUE`.
  - The prototype of an extension object (`WEBGL_lose_context`) has an own
    property `constructor`; Web IDL and Chrome have none for an interface
    without an interface object.
  - Images with 16 bits for each channel are decoded to 8 bits, also for a
    texture of `RGB10_A2` (`tex-image-10bpc`).
  - The alpha of a VP8 or VP9 video is not decoded
    (`texture-video-transparent`).
  - An SVG image with `foreignObject` and an image of another origin taints
    a canvas in Chrome. swb draws neither of the two and loads nothing for
    them, so nothing leaks; it matters when swb draws `foreignObject`.
- Canvases in messages and workers, WebGL in workers (ADR 0183 section
  3), what is open:
  - The Khronos page
    `conformance/offscreencanvas/offscreencanvas-transfer-image-bitmap`
    (and the one of `conformance2`) stops after 121 passed checks: it
    starts 32 workers that never end, each with one context. swb gives
    the workers of a page 8 channels, and the host has 32 contexts for
    all pages, which the page's own 16 contexts and the workers' fill.
    To pass, a worker without work must give its contexts back when it
    collects them (a collection of all runtimes of the page when the
    host is full), and the page needs more channels.
  - `createImageBitmap` of a canvas without pixels (a size of 0, or a
    detached `OffscreenCanvas`): the error is Chrome's
    (`InvalidStateError`), the message is not ("The image source's
    height is 0." in Chrome 159).
  - An error of a member of `OffscreenCanvasRenderingContext2D` names
    `CanvasRenderingContext2D` in its message.
  - The animation frame callbacks of a worker have a microtask
    checkpoint after each callback (HTML); Chrome 159 runs the
    microtasks after all callbacks of a frame.
  - No `ImageBitmapRenderingContext` (`getContext('bitmaprenderer')` is
    `null`), in windows and in workers.
  - An `OffscreenCanvas` has its bitmap from its creation, also without
    a context and after a transfer (ADR 0167): 100 canvases of 2048 by
    2048 that go to a worker fill its canvas budget before one draw.
    Chrome makes the bitmap with the context.
  - The WebGL limits of ADR 0060 section 6 are per script runtime: a
    page with frames of other agents or with workers (8 channels, 4
    contexts each) can hold all 32 contexts and the 2 GiB of the host,
    and then another page gets no context. A count for the page with
    its frames and workers is missing.
  - A worker in virtual time takes the replies of the GPU process only
    at its tasks: until then the blame state of the host holds its
    oldest request, and an end of the GPU process by another page can
    be blamed on the worker's page.
- Found with the Khronos pages of `conformance/extensions` (ADR 0183;
  the pages that are not named pass, or their extension is not offered):
  - Apple's software renderer keeps reading element 0 of an attribute
    whose divisor went from 1 back to 0 (`vertexAttribDivisor(i, 1)`, an
    instanced draw, `vertexAttribDivisor(i, 0)`, a draw: every vertex
    has the first color; both versions). The accelerated renderer and
    Chrome draw the attribute per vertex. `angle-instanced-arrays` has 4
    failed checks of 168 from it on the software renderer. A way around
    it belongs in `gl-ffi` (`vertex_attrib_divisor`).
  - `khr-parallel-shader-compile`: its shader is longer than the 1 MiB
    that swb takes (ADR 0061), so it does not compile, and the page wants
    a program that compiles for more than 6 frames in the background.
  - `oes-texture-float-with-video`, `oes-texture-half-float-with-video`
    (27 passed, 24 failed each): the colors of the video frames are
    (255, 0, 0) and (0, 255, 0); the pages want those of Chrome's decoder
    (234, 51, 35 and 117, 251, 76). Not looked at: the pages of
    `conformance/textures/video` were not run for comparison.
- An asynchronous present in the GUI: show the previous image when the
  GPU process is late. Now a shader that does not end freezes the window
  for up to the 5 s deadline (ADR 0060 section 4). (M23 step 3)
- Sandboxing of the GPU process (seccomp, namespaces). A filter for a
  driver needs its `ioctl` list, which is code for a vendor (ADR 0060
  section 1). (M23 step 3)
- The compile log has only the first error; Chromium lists all (ADR 0061
  section 6). (M23 step 3)
- A graphics back end for Windows: Linux has EGL and OpenGL ES, macOS has
  CGL and OpenGL 4.1 (ADR 0179). (M23 step 3)
- Not measured in Chromium: a connected canvas that is not painted
  (`display: none`) with `preserveDrawingBuffer: false`; swb presents and
  clears it as any connected canvas (ADR 0060 section 4). (M23 step 3)
- Not measured in Chromium, swb's choice for now: `#line` with an
  expression or a negative value, non-ASCII text in `#error`, a directive
  inside the arguments of a macro call (ADR 0061). (M23 step 4b)
- The recorder of the Khronos verdicts (`swbtools webgl-cts record`)
  records no reflection of uniform blocks and no transform feedback
  varyings. (M23 step 4a; uniform blocks exist since ADR 0180, whose
  recorded reflection is `crates/glsl/tests/data/chrome159-uniform-blocks.json`)
- Uniform buffers (ADR 0180, step 1):
  - macOS: `UNIFORM_BUFFER_OFFSET_ALIGNMENT` is Apple's 256 (Chrome on the
    same machine and Mesa: 16). A page that binds ranges at multiples of
    16 without reading the limit gets `INVALID_VALUE`. The layer could
    copy such a range to an aligned place before a draw.
  - macOS: the check of the uniform blocks asks the driver before every
    draw (3 queries, and about 5 for each block). Keep the block sizes
    and binding points of a program after its link.
  - macOS: a channel that does not keep the rules can read and write the
    padding of a buffer (at most 15 bytes of its own storage) with the
    buffer calls; the browser's side checks the ranges against the size.
  - The order of the errors of a draw is that of Chromium 148 on Linux
    (the mode before the framebuffer and the state). Chrome 159 on macOS
    checks negative values, the framebuffer, the state (with the uniform
    blocks), then the mode. Measure on Linux and follow one of them.
  - A member with `row_major` that is not a matrix: Chrome's log has a
    `WARNING:` line, swb's is empty. Chrome 159 has new words for the
    qualifier order, for repeated qualifiers, for reserved names and for
    redefinitions (24 cases, `SAME_VERDICT` in `crates/glsl/tests/blocks.rs`).
  - The caps of 14 uniform blocks a stage and 45 combined are below
    Chrome's 16 a stage on macOS.
  - `crates/gl-ffi/tests/data/khronos-commands.txt` has five commands
    added by hand; run `swbtools khronos-registry` on Linux and compare.
  - `gpu_process_uniform_blocks.rs`: its expectations for a draw without
    the bytes of a block are for macOS; on Linux it checks only that the
    context lives.
  - `conformance2/glsl3` of the Khronos pages: 60 of 60 pages pass on the
    accelerated renderer and 59 on Apple's software renderer (Chrome 159:
    60; before ADR 0185: 54 on both). On the software renderer
    `texture-bias` has wrong pixels (93 PASS, 14 FAIL lines).
    `conformance/glsl`: 315 of 316 on both renderers;
    `shader-with-double-underscore` fails, in Chrome too.
- Effects in shader expressions (ADR 0185; done for the GLSL 4.10 dialect
  of macOS: `&&`, `||`, `?:`, `.length()`, `inout` arguments), what is
  left:
  - Linux: the driver test `gpu_process_shader_effects.rs` was not
    compiled and not run there. With the GLSL ES 3.00 text it prints the
    shaders whose values differ and checks only that the programs link.
    Run it on llvmpipe; if Mesa gives other values, decide whether that
    dialect needs the statements too (`Effects` is made for the GLSL 4.10
    dialect only, in `Emitter::new`).
  - Chrome 159 on macOS gives other values in 11 of the 138 shaders of
    that test (`CHROME` in the test): an operand writes a variable that
    an operand to its left reads, and Chrome reads it after the write.
    swb follows the specification (§5.8, §6.1.1) and left to right. No
    page is known that depends on it.
  - `.length()` of an object with an effect in an array size, a `case`
    label or a global initializer (`float s[(a = b).length()];`): the
    checker accepts it and the object is not evaluated. Chrome 159
    refuses it as not constant ("array size must be a constant integer
    expression", "case label must be constant", "global variable
    initializers must be constant expressions"). Follow Chrome.
  - An operand without an effect that the emitter writes as a statement
    stays (`a > 0;`); the driver removes it.
- GLSL ES 1.00 (ADR 0180, step 2):
  - Linux (GLSL ES 3.00 dialect): an
    element of a sampler array at a loop index is a helper with one `if`
    for each element when it is the sampler of a texture function; as an
    argument of a user function, or when the array is a member of a
    struct (`u.t[i]`), the link fails with swb's sentence. A
    uniform whose precisions differ between the stages fails the link
    also when one stage does not use it (Mesa fails it; Chrome 159 on
    macOS links it). A fragment color at a loop index (`gl_FragData[i]`,
    `gl_FragColor[i]`) is written through a global that the emitter's
    `main` copies to the outputs; only swb's checker has compiled that
    text. The sequence operator with arrays and `?:` with `void`
    operands are written as they are (GLSL ES 3.00 need not take them;
    `OPTIONAL_IN_ES300` in `crates/glsl/tests/essl1.rs`).
  - Reflection: Chrome lists struct members and samplers after the other
    uniforms; swb lists all in the order of the declarations.
  - Words: Chrome 159 has new words for `#version 310 es` and five other
    rejections (`SAME_VERDICT` in `crates/glsl/tests/essl1.rs`); a struct
    uniform that differs between the stages names the member in Chrome.
  - A fragment shader that only reads `gl_FragColor` cannot draw in
    Chrome (`INVALID_OPERATION`); swb draws.
  - The two three.js target pages (`webgl_shaders_ocean`,
    `webgl_postprocessing_unreal_bloom`) need `EXT_color_buffer_float`
    for a picture; on the software renderer the ocean page ends at the
    GPU process's deadline.
- Shader checker, small differences from Chromium: `(x, y) = 1.0`
  compiles in Chromium (a comma expression as an l-value) and is an error
  in swb (GLSL §5.8); the limit of 1,048,576 private components counts
  `const` arrays, which Chromium does not limit; errors in struct
  definitions carry no place, so a warning before them is dropped from the
  log; not measured: the order of the errors found after the parse, the
  counting at SwiftShader's vertex output limits. (M23 step 4c)
- Static use: Chromium drops statements without effect (`texture(s, p);`
  as a statement, an empty `switch`) before it decides which uniforms are
  active; swb does not, so 7 of 427 Khronos links list one more active
  uniform. Not measured: a vertex shader with more than 32 written
  outputs, the order of link errors across the checks, a vertex output
  and a fragment uniform of one name. The emitted vertex shader gives
  `gl_PointSize` no default value; a page that draws points without
  writing it gets the driver's undefined size (GLSL ES 3.00 §7.1). (M23
  step 4d)
- GPU process, transfers: a canvas read of a drawing buffer over 4096 x
  4096 (more than the 64 MiB read area) gives transparent pixels; an idle
  transfer or read area is not released (no message for it). (M23 step
  5a2; texture uploads over 64 MiB go in parts since step 5b2, buffer
  uploads since step 5b1)
- GPU process, memory: no accounting of its own; texture storage is
  checked against the driver's size limits only (the browser's limits of
  ADR 0060 section 6 come in step 5a3). (M23 step 5a2)
- Blame: a page whose answered request still sits unread in its socket
  looks outstanding and can take the blame for a later page's hang; a fix
  needs the host to read every page's socket. The blame after a driver
  reset is not tested (llvmpipe has no reset). (M23 step 5a2)
- The memory rule of the drawing buffer makes a 5000 x 5000 canvas about
  4940 x 4940; Chromium gives 5000 x 5000. (M23 step 5a3a)
- `getBufferSubData` of a deleted buffer that only a vertex array keeps
  fails (the GPU process reads by id; a read through the bound target
  would work). `COLOR_CLEAR_VALUE` with NaN components: swb keeps NaN,
  Chromium reads 1 for alpha (the others not measured). `STENCIL_REF`
  clamps to 255 also without a stencil buffer (Chromium measured only
  with one). Not measured: the order of `INVALID_VALUE` against
  `INVALID_FRAMEBUFFER_OPERATION` in `clearBuffer*`, and of the stencil
  rule against the attribute checks in the draws. (M23 step 5b1)
- The GPU process has no cap of its own on the object ids of a context
  (buffers, vertex arrays and the others); the browser's caps bound them.
  (M23 step 5b1 review)
- WebGL image uploads: image elements upload from the engine's
  premultiplied pixels, so straight colors lose precision at low alpha
  (keep the decoded straight pixels for WebGL);
  `UNPACK_COLORSPACE_CONVERSION_WEBGL` is kept but changes nothing; the
  2D canvas conversions into `RGBA8UI`, `R11F_G11F_B10F` and `RGB10_A2`
  differ from Chromium's by 1 or 2. Not measured: the order of two errors
  of one texture call outside the probe pairs. (M23 step 5b2)
- WebGL present: `Canvas::frame_pixels` allocates a new zeroed bitmap for
  each presented frame while the document's image holds the last one.
  Keeping the released bitmap for the next frame (two buffers) saves the
  page faults and the zero fill; the canvas budget must then count the
  second bitmap. (M23 step 8c)
- WebGL active uniforms: Chromium lists struct members first and
  samplers last; swb's checker lists them in declaration order
  (`getActiveUniform`, `getUniformIndices`). (M23 step 5b3)
- WebGL queries: 20,000 begin/end pairs of one occlusion query in one
  task lost the context on llvmpipe (the GPU process deadline) before the
  review fix (each result is read once now); after it, the case passed
  once in a debug build. Measure the margin against the deadline in a
  release build before the case goes into the hostile set; the browser
  could also drop the pairs whose results no page can read. (M23 step
  5b3)
- WebGL: `getParameter(RED_BITS)` and the other bit counts give the
  drawing buffer's bits also with a framebuffer object bound. One image
  at two color attachments gives `FRAMEBUFFER_UNSUPPORTED` for every kind
  of attachment; Chromium was measured with layers only. Not measured:
  the order of some pairs of errors (the blit span check against the
  others), a sync made in a callback without commands (swb can signal it
  in a later callback of the same frame). (M23 step 5b3)
- `webglcontextlost` fires only at a canvas of the current document; a
  context of another document is lost without an event. Not measured in
  Chromium: the status message of `webglcontextcreationerror` for causes
  other than the size, and the event of `getContext('webgl')` on a canvas
  with a WebGL 2 context. (M23 step 5a3a)
- `ProgramFailed` has no link number: when a page relinks a program before
  the message of its older link arrives, the new link counts as rejected
  too. (M23 step 5a3b)
- `MAX_ELEMENT_INDEX`: swb gives `INVALID_OPERATION` for an index over
  2^30-1 (WebGL 2); Chromium draws with 2^31-1. (M23 step 5a3b)
- The probe tool's page load times out when the 10 WebGL design cases run
  in one Chromium run (each alone passes). (M23 step 5a3b)
- A program with more than 4,096 uniform names (or 8,192 uniform elements)
  fails to link in swb ("too many uniforms": the caps of the protocol's
  uniform list); Chromium links it when the driver's limits allow.
  (M23 step 5a3b)
- The natural size of a WebGL canvas's image is the drawing buffer's
  size; with a clamped buffer and a non-default `object-fit` the image is
  placed differently from Chromium. A lost context's canvas keeps its
  last frame (not measured in Chromium). Headless runs present each
  canvas that drew at every rendering update, also when no screenshot
  reads it. (M23 step 5a4a)
- The probe cases `preserve-drawing-buffer` and `detached-canvas` need
  `clearColor` and `readPixels` (step 5b); `present-reads` measures the
  same rules with draws. (M23 step 5a4a)
- A GPU process that dies while a page is idle is noticed at the page's
  next task or turn (the GUI's idle wait does not wake on the GPU
  socket); Chromium fires `webglcontextlost` at once. (M23 step 5a4a)
- The GPU process's data limit (`RLIMIT_DATA`: its size after the start
  plus 3 GiB) was measured on the NVIDIA driver (ADR 0060 section 17):
  the voxel page and the memory hostile pages run far under it. Not
  measured: two top-level pages that fill the host's 2 GiB with buffers
  (the NVIDIA driver keeps buffer data in the process, so about 2.1 GiB
  of the 3.09 GiB limit; it needs the GUI with two tabs). (M23 step 5a4b)
- A draw that the driver cannot finish within the deadline loses the
  context and blames the page, also when the page is not hostile but the
  machine is slow (llvmpipe). In virtual time the event loop does not
  wake at the GPU deadline while time jumps. (M23 step 5a4b)
- `readPixels` after `readBuffer(NONE)`: Chromium reads the drawing
  buffer, swb gives `INVALID_OPERATION`; `readPixels` into a pixel pack
  buffer waits for pack buffers (step 5b). The GPU process logs a
  "Broken pipe" warning when a page closes while a reply is on its way
  (could be a debug message). The voxel page's HUD canvas (Canvas 2D)
  differs from Chromium at one grid point by 75. (M23 step 5a4b)
- WebGL on macOS (ADR 0179), what is left (macOS port, 2026-12-24):
  - The canvas frame of a WebGL context goes from the GPU to shared
    memory (a read-back of 16 MB for 2560 x 1600) and then through the
    CPU compositor of the window: 60 frames a second, with about 2.2
    cores of the browser process for a full-window canvas. A path that
    keeps the frame on the GPU (an `IOSurface` that the window shows)
    is the next step for speed.
  - Apple's software renderer draws about one frame of the voxel game
    a second, so the voxel game test takes many minutes on macOS and
    reaches no time limit only on a quiet machine.
  - A scaling blit whose rectangle has a side near 2^31 does not end on
    Apple's software renderer (the deadline ends the GPU process). The
    layer could clip the rectangles to the buffers first.
  - A program of 20 nested functions that each call the one before
    twice takes the accelerated renderer more than the deadline of 5 s
    to compile; the page loses its context and is blamed.
  - A draw of points by a program that does not write `gl_PointSize`
    makes the accelerated renderer fall back to software for that draw.
  - A page that hangs the GPU is blamed (ADR 0179 section 11), but the
    count starts at 0 when it navigates, also to itself; only the limit
    of five ends of the GPU process in a session holds then. Blocking the
    site for some time would be stricter.
  - The probe tool and the hostile runner do not run on macOS as they
    are: they need Python 3.13, `uv` and Playwright's Chromium (not
    installed on the port's machine), the runner reads `/proc` for the
    memory of the child processes, and both give the GPU process the
    environment of llvmpipe. The hostile WebGL cases ran with a scratch
    runner (docs/testing.md, "WebGL on macOS").
  - `tools/swbtools/khronos_registry.py` does not write
    `crates/gl-ffi/tests/data/macos-commands.txt`; its lines were
    written by hand from the SDK headers.
  - The 86 constant-expression shaders of
    `crates/swb/tests/gpu_process_shaders.rs` run on macOS only; they
    could run on llvmpipe too.
  - Apple has deprecated OpenGL. If it is removed, the backend must
    become ANGLE or Metal (ADR 0179 section 1).
- WebGL texture sources (ADR 0181 section 1), what is left (2026-12-24):
  - No `VideoFrame` as a texture source (swb has no WebCodecs).
  - `createImageBitmap` with a resize and `premultiplyAlpha: 'none'`:
    the transparent pixels are black (Chrome keeps their color).
  - Images have 8 bits a channel: a PNG of 16 bits in `RGB10_A2` loses the
    rest (`conformance2/textures/misc/tex-image-10bpc.html`). An AVIF image
    keeps no color under alpha 0 (its decode is premultiplied).
  - A color profile in an image is not read, so
    `UNPACK_COLORSPACE_CONVERSION_WEBGL` changes nothing for one, and an
    `ImageData` of `display-p3` goes unconverted into a texture of `srgb`.
  - A playing video without a box, in a page that makes its first canvas
    after the video began to play: the first read decodes the frame again
    (`Pipeline::refresh_playing_frame`), with a gap in the audio and maybe
    one `waiting`. A live stream cannot do that: its first reads give
    `INVALID_VALUE` until the next frame is converted.
  - `texSubImage3D` with a region outside the texture and larger than
    the source: `INVALID_VALUE` (Chrome: `INVALID_OPERATION`).
- WebGL extensions (ADR 0181 section 2), what is left (2026-12-24):
  - Chrome 159 offers 37 extensions on the Mac, swb 14. Cheap to add:
    `WEBGL_provoking_vertex`, `WEBGL_polygon_mode` (both are OpenGL 4.1
    core calls). They need the shader checker: `WEBGL_multi_draw`
    (`gl_DrawID`: three.js requires the directive
    `GL_ANGLE_multi_draw` in its `BatchedMesh` shaders when the
    extension is there, and uses a uniform when it is not, so the
    extension without the built-in variable would break those pages),
    `WEBGL_clip_cull_distance`,
    `WEBGL_blend_func_extended`, `EXT_conservative_depth`,
    `OES_sample_variables`, `OES_shader_multisample_interpolation`,
    `NV_shader_noperspective_interpolation`. More work:
    `OES_draw_buffers_indexed` (blend state for each draw buffer).
    BPTC, ETC and ASTC textures need a decoder in software on macOS
    (Chrome has one); the code offers them where the driver decodes.
  - A 32-bit float texture of a WebGL 2 context with a `LINEAR` filter
    and without `OES_texture_float_linear` is filtered; in Chrome it is
    incomplete (opaque black). The driver of macOS filters every float
    format, so the draw would have to bind no texture in its place, as a
    draw of a WebGL 1 context does (ADR 0183 section 1).
  - A drawing buffer with `premultipliedAlpha: true` whose color is
    above its alpha (additive drawing with alpha 0): swb cuts the color
    to the alpha when it reads the frame (`premultiply_frame`), so the
    canvas adds nothing to the page behind it and to a 2D canvas; Chrome
    adds the color (probe case `premultiplied-canvas`).
  - The 16-bit normalized formats (`EXT_texture_norm16`): no uploads of
    images, canvases and videos, and no `copyTexImage2D`. Chrome's
    `texStorage2D` takes the formats without the extension.
  - `IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` follow the read
    buffer for float and 16-bit normalized formats; the pair that a
    Linux driver takes for them can differ (then `readPixels` gives the
    driver's error).
  - On Linux the extensions come from the driver's extension string and
    the same tests of formats. It ran on llvmpipe only.
  - `a_small_read_into_a_large_view_writes_only_its_pixel`
    (`crates/engine/tests/webgl.rs`) ran into the time limit of scripts
    once when the 11 tests of the file ran together on the Mac (a loop
    over 62 MiB in a debug build); alone it takes 4.8 s and passes.
- WebGL pixel buffers (ADR 0181 section 3), what is left (2026-12-24):
  - `texImage3D` with `null` while a buffer is bound to
    `PIXEL_UNPACK_BUFFER` is `INVALID_OPERATION` (the specification, and
    Chrome's `texImage2D`); Chrome's `texImage3D` gives no error.
  - The GPU process does not clip the rectangle of a read to the read
    framebuffer (the browser does, for both forms of `readPixels`): a
    compromised page process could read undefined values from outside
    it. The same holds for the read into a view since ADR 0061.
  - The packed 16-bit types of `readPixels` (`5_6_5`, `4_4_4_4`,
    `5_5_5_1`) differ from Chrome by the rounding of the GPU on the
    accelerated renderer (64487 against 64520 for one clear color); the
    software renderer equals Chrome.
  - The pair that `IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` name
    for an integer or small normalized format is the format's own
    (Chrome's). OpenGL 4.1 reads every such pair; an OpenGL ES driver on
    Linux must take only the pair that it names, which can differ: then
    `readPixels` gives the driver's error (seen on llvmpipe: Mesa reads an
    `RGB8` image as `RGBA` only).
  - Mesa takes no `transformFeedbackVaryings` for any program while the bound
    object captures, also when the capture is paused; Apple's driver and Chrome
    on macOS do. A page that makes such a program then gets a capture without
    outputs on Linux.
  - Apple's driver refuses a transfer through a pixel buffer whose last
    row has no padding inside the buffer; the layer splits such a
    transfer (ADR 0181 section 3). The split runs on Linux too, where
    the driver does not need it.
  - An offset of 2^40 in the first form of the probe lost the context in
    Chrome; the cause was not isolated and the case uses small offsets.
  - Apple's accelerated renderer logs "gldCopyBufferSubData: NEEDS
    IMPLEMENTATION" once at the first `glCopyBufferSubData` (seen in a
    run of the driver tests on the GPU). The copies have the right bytes
    in the tests and in the Khronos pages of `conformance2/buffers`.
- WebGL transform feedback (ADR 0181 section 4), what is left
  (2026-12-24):
  - A deleted buffer stays at the binding points of the transform
    feedback objects that are not bound, for the queries (ADR 0181
    section 6; the Khronos page
    `transform_feedback/transform_feedback.html` passes). No capture
    begins with it; in OpenGL ES (appendix D.1.2) and Chrome a capture
    can write into it. To follow them,
    `swb-gl-ffi` must keep a deleted buffer alive in the driver while a
    transform feedback object holds it, and do itself what the driver
    does at a delete (the unbinds of the context and of the bound vertex
    array); the bounds of draws on macOS depend on that state.
  - A program that captures an array, an array element or a member of a
    struct does not link. Chrome on macOS links a member of a struct.
  - `MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS` is 64 (Apple's
    OpenGL 4.1); Chrome has 128.
  - The name of an output in the emitted shader has at most 256 bytes;
    a longer one fails the link.
  - The browser counts the vertices of a draw that the GPU process then
    skips (a program that the driver did not link): later draws of that
    capture are refused earlier than the driver would need. A draw of
    arrays past its vertex buffers is not such a draw any more on macOS:
    the browser refuses it at the call and counts nothing (ADR 0180
    section 6).
  - `swb-gl-ffi`: two runs of the driver tests (of about twelve) hung in
    Apple's software renderer: a `glDrawArrays` of a transform feedback
    test waited in `cvmRequestFunctionPointerArrayWrite` of
    `libCVMSPluginSupport` while every other test thread had ended. The
    tests of that binary now use the driver one after the other on macOS
    (`one_test_at_a_time` in `tests/driver.rs`). The GPU process draws
    on one thread; if it ever draws on more, this must be looked at
    again.
- WebGL drawing buffer and extensions (ADR 0181 section 5), what is left
  (2026-12-24):
  - A `display-p3` drawing buffer is shown as sRGB. An `RGBA16F` drawing buffer is shown clamped to
    [0, 1] (no extended range).
  - `drawingBufferStorage` with a size over the area bound of a drawing
    buffer (2^25 pixels) or over the page's memory gives a smaller
    buffer without an error (ADR 0181 sections 5 and 6). Chrome 159 gave
    the whole 16384 x 16384 buffer in one context and `INVALID_OPERATION`
    in another: its answer follows the memory of the machine.
  - Three extensions of Chrome's list that OpenGL 4.1 could carry are not
    done: `WEBGL_provoking_vertex` (`glProvokingVertex`),
    `WEBGL_polygon_mode` (`glPolygonMode`, `POLYGON_OFFSET_LINE`; the
    GPU process draws nothing itself, so the mode cannot change its own
    work) and `OES_draw_buffers_indexed` (`glEnablei`, `glBlendFunci`,
    `glBlendEquationi`, `glColorMaski`; the blend and mask state of the
    browser side must become one for each draw buffer, with the float
    blend check and the indexed parameters). On Linux each needs an
    extension of the OpenGL ES driver.
  - The extensions that change the shading language
    (`WEBGL_clip_cull_distance`, `WEBGL_blend_func_extended`,
    `OES_sample_variables`, `OES_shader_multisample_interpolation`,
    `NV_shader_noperspective_interpolation`, `EXT_conservative_depth`)
    and `WEBGL_multi_draw` (`gl_DrawID`) need work in the shader checker
    first. three.js draws a `BatchedMesh` in a loop without
    `WEBGL_multi_draw`.
- WebGL copies, blits and framebuffers (ADR 0181 section 6), what is
  left (2026-12-24):
  - `blitFramebuffer` with `NEAREST` and a source point exactly between
    two pixels of the read buffer: the driver chooses the pixel. Chrome
    and Apple's two renderers differ by one pixel there.
  - A capture into a deleted buffer that a transform feedback object
    kept does not begin (the item of transform feedback above).
  - Chrome records the format of a `renderbufferStorageMultisample` that
    fails for too many samples on a renderbuffer without storage. swb
    changes no state.
  - A context has 6 draw buffers (`MAX_DRAW_BUFFERS`; Chrome on the Mac:
    8). Shaders now see 6 in `gl_MaxDrawBuffers` too.
  - Apple's software renderer gives 8 bits of alpha for an `RGB10_A2`
    buffer that is read as `RGBA`, `UNSIGNED_BYTE`, not the 2 bits of
    the format (seen in the blit probes; not followed up, and no page of
    the group depends on it).
  - The clear after each delete of a texture or a renderbuffer on macOS
    (`gl-ffi/src/mac/deletes.rs`) cures a fault of Apple's accelerated
    renderer that no document describes. If a page shows stale pixels
    after it deleted an image that a framebuffer still has, look there
    first.
  - Apple's software renderer only, the same before section 6 (the
    accelerated renderer passes them): the WebGL 2 pages
    `invalidate-framebuffer`, `instanced-arrays` (6 failures),
    `multisampling-fragment-evaluation`, `clipping-wide-points` and
    `tex-srgb-mipmap` (11 failures: the mipmaps that the driver generates
    for an sRGB texture have other values) fail, and
    `rgb-format-support` ends with 17 of 20 checks.
  - None of section 6 was compiled or run on Linux: the shared rules of
    the browser side and of the shader emitter change the answers there
    too, and Mesa's blits and mipmap ranges were not measured.
- WebGL on macOS, found with the tests of the review fixes of ADR 0181
  (2026-12-24): Apple's OpenGL answers `INVALID_OPERATION` to
  `glCompressedTexSubImage2D` for a compressed image at a level above 0
  when level 0 of the texture has a format of pixels (OpenGL ES takes
  it). The page gets the error; the texture is not mipmap complete in
  any case.
- Media, found with the tests of videos whose ranges come from two
  origins (2026-12-24): when a resource fails before its first frame is
  decoded (the response of a later range arrives while the demuxer still
  waits for it), the failure and the first decode race, and a video that
  loses has no frame at all although `readyState` is 4. The tests
  `media_origin.rs` and `webgl_chrome_mac.rs` failed for this when their
  whole file ran (5 of 6 runs with 11 tests in parallel); they now hold
  the later range at the test server until the video was read
  (`Detour::held`), and take 10 s each.
- Found during the macOS port of WebGL, in code of the original
  (2026-12-24): the GPU process on Linux never enables
  `PRIMITIVE_RESTART_FIXED_INDEX`, though WebGL 2 has primitive restart
  always on and the browser's index check assumes it. The emitter of
  `swb-glsl` writes the built-in constants (`gl_MaxDrawBuffers`, ...) by
  name, so the driver's value counts at run time, not the value that
  the checker used. A `switch` whose last statement is a declaration
  that the emitter drops (a struct definition) ends with a label in the
  emitted GLSL ES text, which is an error.

### Media

- A media resource whose byte source fails after the metadata and before the first frame is
  current sends `loadeddata` with `readyState` 2 and shows no frame, also when frames are
  decoded already (`Pipeline::update` returns before it takes one). Measure what Chromium does:
  a server that cuts the body in the first frames. (macOS, 2026-12-24)

#### Media Source Extensions

- `MediaSource.isTypeSupported` answers false for Opus and FLAC in MP4, VP9,
  AV1, WebM, `audio/mpeg`, `audio/aac` and `video/mp2t`, where Chromium
  answers true: swb has a byte stream reader for ISO BMFF with H.264 and
  AAC only. WebM is also in the M15 "Later" list (YouTube). (M15 step 2,
  ADR 0048)
- The bytes of the track buffers come from the page's 512 MiB media budget,
  so several large players on one page get `QuotaExceededError` sooner than
  in Chromium. (M15 step 2, ADR 0048)
- MSE gap that joins two ranges: Chromium joins gaps up to 0.1 s (not
  0.15 s) in Mux's 540p video, whose largest frame lasts 74 ms; swb's rule
  (the largest frame duration of the track) matches 40 ms video and 21.3 ms
  audio exactly but joins only up to 74 ms there. Find the rule with probe
  rows of other frame durations. Mux's segments as they come have no gap.
  (M15 step 3a)
- MSE: audio frames across `appendWindowEnd` (Chromium may trim the end as
  it trims the start; not measured; swb drops the frame), and the message
  of the element's code 4 after `endOfStream()` without an init segment
  (not measured; swb: "MEDIA_ELEMENT_ERROR: Format error"). (M15 step 3a)
- MSE: AV1 (`av01` sample entries with `av1C`) and, on macOS, HEVC (`hvc1`
  and `hev1` with `hvcC`). `isTypeSupported` is false on purpose (ADR 0207,
  ADR 0209).
- Video on macOS: H.264, VP9 and AV1 through the decoders of the system too
  (`crates/media-ffi/src/videotoolbox.rs` has only HEVC): less work for the
  processor and a decode outside of swb's process. (ADR 0209)
- HEVC on macOS: 12 bits, gray, videos with an alpha channel (Chrome shows
  it), parameter sets that change between access points. (ADR 0209)
- AV1 (video and AVIF): a panic inside of `re_rav1d`'s decode ends the
  process, because its interface is that of a C library; on a thread of the
  decoder it leaves the video's thread waiting. No damaged file caused one so
  far. Contain it with a patched crate (`extern "C-unwind"`) or a process for
  the decoder. (ADR 0207 section 5)
- MSE: the limit of 1,000,000 frames per track buffer has no test (it needs
  about 100 MB of frames); the code checks it at the append and in the
  quota. (M15 step 3a)
- MSE: when the audio track leads eviction (a muxed buffer whose video
  track has no GOP), the eviction removes no video frames. (M15 step 3a
  review)
- MSE: each overlap removal recomputes the ranges of the whole touched
  range, so a re-append of Mux's audio over the same times takes 1.3
  million steps (3 tasks). Recompute once at the end of a task (a dirty
  window) to make such appends linear. (M15 step 3a review)
- MSE: eviction (synchronous in `appendBuffer()`) and `remove()` stay
  outside the work budget; they are linear plus one recompute (200,000
  one-frame GOPs: 39 ms; 1,000,000 estimated at 200 ms). When the page
  budget refuses the bytes, a batch can evict more than the one-GOP-at-a-time
  loop did. (M15 step 3a review)
- MSE: a change of `activeSourceBuffers` after playback starts (an active
  buffer removed, or a new buffer that becomes active) does not restart the
  feed; the feed waits on the removed buffer. Restart it with the new
  active set. (M15 step 3b1)
- In virtual time the page's network completions wait while a `MediaSource`
  pipeline decodes, so a page that appends and fetches at the same time
  sees its fetches later (virtual time only). If a test needs the other
  order, make the hold an option of the clock. (M15 step 3b1)
- The feed's first decoder comes from the track's last configuration at
  the open; when the first frames use another one, the pipeline switches at
  the first frame (one decoder open more). (M15 step 3b2)
- Chromium finishes a `remove()` of an ended source 37 ms after the call
  (the source reopens), swb in the call's task; after the 360p choice
  hls.js therefore appends one more audio segment in Chromium. Copy the
  timing only if a page needs that order. (M15 step 3c)
- A real-time run can show the old rendition for one more GOP after a
  switch (the feed copied the GOP before the removal); Chromium's choice
  depends on its read-ahead. Measure Chromium's rule with a probe if a page
  depends on it. (M15 step 3c)

#### Decoding, formats and pipelines

- In the headless replay of the YouTube page (no video data, default build)
  the player shows its error state; its bottom-right icon row sits a few
  pixels lower than in Chromium's replay. Not examined. (M21 step 1)
- Untagged H.264 converts with BT.709 in a `MediaSource` and with BT.601 as
  a file (Chromium, measured at 320 x 240). Measure other sizes, and VP9
  when Media Source Extensions get more codecs. (M15 step 3b1)
- At the end of the data FFmpeg holds two frames of the test stream back
  where Chromium holds one (a seek to 2.0 s waits in swb and ends in
  Chromium). Measure Chromium's rule with a stream without B-frames.
  (M15 step 3b1)
- A frame size that changes in the middle of a stream fires no `resize` and
  does not change `videoWidth` and `videoHeight` (swb reports the declared
  size at the metadata only; frames are drawn into the natural size of the
  metadata, no new layout); Chromium fires `resize` and reports the new size
  (probe `hostile-size-switch-*`). (M14 features 7a, 10a; M15 step 3b2) Two
  size changes inside one pipeline update (A, then B, then A again, with a
  lag of more than one frame) report only the last size, so one `resize`
  fires; Chromium may fire one per frame that it presents (not measured).
  (M15 step 3b2 review)
- FFmpeg's mov demuxer shifts presentation times by the largest negative
  composition offset when there is no edit list (8.5 to 16.7 ms on Mux's
  segments). M14's playback of an MP4 file with negative `ctts` offsets may
  differ from Chromium by that shift; measure with a file in
  `media-frames`. (M15 step 2)
- MP4 and Ogg files with more than 16 streams fail the open (code 4:
  FFmpeg's MOV and Ogg demuxers fail at the 17th stream with `max_streams`
  16); the Matroska demuxer keeps 16. Chromium plays all three 100-stream
  files (probe `media-hostile.json`). A higher `max_streams` (the other
  streams discarded) would play them; measure the cost of the stream
  analysis of 100 streams first. (M14 feature 10a)
- Chromium plays frames up to at least 16384 x 8192 and fails a width of
  16,400 with code 3 after `loadedmetadata`; swb fails above 8192 x 4352
  pixels with code 4 at the metadata. Larger frames need a smaller share
  per run (a queue of 1) or a larger frame budget. (M14 feature 10a)
- Chromium's duration of the Ogg Vorbis and Ogg FLAC test files (2 s) grows
  to 2.567 and 2.508 after a seek to 1.59 s, with about 24 `durationchange`
  events (`ffprobe` and swb: 2.0); probe `media-exit.json` `fmt-ogg-vorbis`,
  `fmt-ogg-flac`. Not Opus. Find what Chromium's Ogg demuxer estimates (a
  longer last page?) before changing swb's duration. (M14 feature 10c)
- `AudioDecoder::flush` (`swb-media` `decode.rs`) keeps the old resampler
  when `Resampler::new` fails (only out of memory), so samples from before
  a seek could follow it; and `Demux::select` maps a failure to `Decode`
  (code 3) where the same call at the open maps it to `NotMedia` (code 4;
  only for a stream index that does not fit a C `int`). (M14 maintenance)
- The orientation of a track in a media source (`tkhd` of its
  initialization segment) is not read: such a video shows as stored. A
  file's is (`Orientation`), from the display matrix.
- Video with alpha (VP8 and VP9 in WebM) shows opaque; matrices other than
  BT.601 and BT.709 (BT.2020, SMPTE 240M) and 10-bit formats have no probe;
  the natural size of a stream with a non-square sample aspect ratio is not
  measured in Chromium. (M14 feature 3)
- Not measured in the M14 diagnosis: the keyboard shortcuts of the default
  controls, HEVC and AV1 files, a headed Chromium (the hour format of the
  time text was measured in feature 9). (M14 feature 1)
- `settle_media` counts a wait for the loader as one of its 256 rounds, so a
  decode that needs more wake-ups stops early (not reachable in the
  tests). (M14 feature 7a)
- A file whose tracks lie further apart than the audio backlog (4 MiB)
  plays with gaps in the audio or frozen video until the reader catches up.
  A demuxer reader per track would play it without gaps; the target pages
  do not need it. In real time, a file whose audio comes far after the
  video gives one `Underrun` and `Resumed` at the start before the threads
  stall on the owner. (M14 feature 5)
- The pipeline watchdog keeps an entry (one wake-up per 10 s) for a
  pipeline whose owner needed data once and then stopped asking while its
  threads wait. It heals a lost wake-up only when all threads of a pipeline
  wait, and only after up to one limit (10 s); a lost wake-up of one thread
  while the other blocks in a source read fails at the plain limit. The
  queues make the known lost wake-ups impossible; the watchdog is a safety
  net. (M14 feature 5)
- The integration test `a_seek_after_the_end_is_pending_until_its_frame_comes`
  catches a seek that is not pending work only through a race; the unit
  test `a_seek_ends_the_stall_on_the_owner` catches it every time. The
  epoch check where the video thread queues a converted frame has no test
  that fails without it (the frame is filtered on every owner path). Key
  `video_end_us` by epoch to make the check redundant. (M14 feature 5)
- With `AudioOutput::External` the demux thread refills the ring only at
  the owner's `update`; the mixer's element must call `update` at least
  every 0.75 s while it plays (the ring holds 1 s), and the real-time
  callback needs a wake-up path to the page thread that does not use a
  condition variable. (M14 feature 5, for feature 8)
- In virtual time one unit of media work goes at a time (strict order), so
  a page with many elements that wait for their threads takes one round
  trip for each; fine for the tests, not measured for 1,000 elements with
  1080p files. (M14 feature 6a)
- When the video and the audio decoder both fail at different places, the
  first to report decides the place of the late failure; a 10 s file
  damaged at 40, 60 or 90 % gave two places 0.02 s apart (19 runs to 1
  under load), the 2 s file at 80 % too (3 of 40). Fix (delta review): the
  failing thread records its place and waits; the owner reports the failure
  at the earlier place when the other decoder has failed, drained or passed
  it, or the pipeline stalls on the owner. A failure without a place (the
  source, the demuxer of a file without audio) comes at the playback
  position and depends on the threads, and in real time the clock may pass
  the place before the failure arrives. (M14 feature 6b)
- Audio decode errors are fatal in swb, as in Chromium for `err-corrupt-mp4`;
  whether some should be concealed is not measured. (M14 feature 6b)

#### Frame budget and painted videos

- An idle `MediaSource` pipeline gives its place to a pipeline that waits
  for one; a file pipeline keeps the 15 s rule. One rule for both? (M15
  step 3b1)
- The frame budget reservation of a pipeline grows at the first larger
  frame and does not shrink after a switch to a smaller size (a page that
  went to 2160p and back to 720p keeps the 2160p share until the run ends).
  (M15 step 3b2)
- With more painted videos than the retained budget holds even as reduced
  copies at their box size (or boxes too large for a copy), frames dropped
  from painted videos come back only when the video is painted again, plays
  or seeks; those videos show their poster or nothing. Chromium shows all
  of them. A reduced frame in a frame document inside a scaled ancestor may
  be drawn enlarged (the box size uses the document's own transforms and
  the device pixel ratio). (M14 feature 10a)
- The retained frame budget (256 MiB) is per document; each frame document
  and each tab adds its own, so the ADR's worst case (about 2.3 GiB) holds
  per document. A bound for the process would cover pages with many frame
  documents and many tabs. (M14 feature 10a)
- FFmpeg's own decoded frames are outside the frame budget (about 0.1 to
  0.3 GiB per run at the size limit with 2 threads); the budget counts
  swb's RGBA pixmaps. The 2-thread rule follows the declared size, so a
  stream that grows past the 4K frame keeps the threads of its declared
  size. (M14 feature 10a)
- A running video whose frames grow in the stream (640 x 360 to 1280 x 720)
  fails with code 3 when the free frame budget is below the new minimum
  (other runs hold the 2 GiB); Chromium plays it. Decoding without
  converting until bytes are free (the `frames_over_budget` path) would
  play it, but the decoder's own frames are outside the budget, so a
  hostile file could hold them (16 declared-16x16 videos each decode
  8192 x 4352 frames on FFmpeg's automatic thread count, 2.0 to 2.2 GiB in
  all); measure before changing. (M14 feature 10a)
- Frame-budget waiters hold their place and cannot suspend, so an `<audio>`
  element can wait behind them (12 playing 4K runs and 4 waiters hold all
  16 places); which run waits depends on the order in which the demux
  threads reach the reservation, not on the FIFO of places (the counts are
  the same on every run in virtual time, the identities are not). (M14
  feature 10a)
- 100 `preload=auto` videos show all their first frames only after about
  100 s: paused pipelines with their frame hold their place for the 15 s
  idle time, so the first frames come in batches of 16 (older than 10a;
  Chromium not measured). (M14 feature 10a)
- A frame whose width is not a multiple of 64 costs 2.8 to 3.5 ms to
  convert at 2558 x 1626 (0.9 ms direct): the padded source 0.5 ms, the copy
  out of the 16 MB scratch 1.1 ms, and cache misses from the second 16 MB
  buffer. Proposal: convert in bands of 64 rows (even start row) into a
  scratch of about 0.6 MB that stays in the L2 cache, and copy each band
  out; local to `ffmpeg.c`. Measured in 10b: the conversion thread is 8.5 to
  8.9 % of a core of the Wikimedia file's 50.8 %; bands would save at most
  5.6 % of a core. The budget (65 %) does not need it. (M14 features 7a,
  10b)
- A playing video in a covered window (`Occluded`) keeps decoding: 11.6 % of
  a core and 12 wake-ups a second for 1080p, as it must when it has sound.
  Chromium's number for a hidden tab with a playing muted video is not
  measured (it may pause the video). Measure it with a probe; pausing a
  muted video of a hidden window is a behavior change (events, ADR). (M14
  feature 10b) A window unmapped by the X client gives swb no event: the
  video plays and converts as for a visible window (40 % of a core, one
  run). (M14 feature 10b)
- A playing video that gets a box has no image until its next frame
  (`Pipeline::set_painted` refreshes only a paused or ended pipeline). (A
  suspended pipeline that gets a box opens again for the quiet seek since
  feature 10a.) (M14 feature 7a) The first converted frame of a video that
  becomes painted while it plays comes after the 6 frames that the pipeline
  queued unpainted (240 ms at 25 fps); the last converted frame shows
  meanwhile. The margin of one viewport hides it for a scroll of up to about
  3,000 px/s. A shorter queue for unpainted pipelines, or a conversion of
  the decoder's frame at `set_painted`, would remove it. (M14 feature 7b)
- A video clipped away by an ancestor (`overflow: hidden`, a carousel),
  covered by other boxes, or at `opacity: 0` counts as painted (it converts
  its frames). (M14 feature 7b)
- Chromium does not start a muted `autoplay` video that is outside the
  viewport (`paused` stays true, no `play`), pauses a playing one that is
  scrolled out (`pause`), and plays it again when it is scrolled back
  (`play`, `playing`; probe `media-frame-loop.json`, three equal runs). swb
  plays such a video wherever it is. The painted flag already knows which
  videos are in view. (M14 feature 7b)

#### Text tracks

- The hero reads text track members 1.3 to 1.6 times as often as in
  Chromium (`cues.length` 309 against 195, `textTracks` 39 against 29) and
  `videoWidth`/`videoHeight` nearly twice as often (30 against 16), while
  its reads of `currentTime` and `paused` are equal. Find the handler that
  runs more often (the events of the element and of the track are the
  same). (M15 step 4a)
- Named character references in cue text: `webvtt.rs` has the six of
  WebVTT, the Latin-1 set and a few typographic names; Chromium decodes
  every HTML named reference. (M15 step 4a)
- A `track` element whose `src` or `kind` changes after its load started is
  not loaded again, and one that moves to another document keeps its record
  in the first (Chromium: not measured). (M15 step 4a)
- The record of a `track` element whose `.track` a script read stays for
  the life of the document (300,000 in a loop: 0.3 s); a weak map by node
  would free it. `HTMLMediaElement.load()` does not reset the text tracks
  (Chromium: not measured). (M15 step 4a)
- A load that ends replaces the cues that `addCue` added before (Chromium:
  not measured). (M15 step 4a)
- The total of cues of one media element is not bounded: 100,000 per track
  times 256 tracks, about 450 bytes per cue with the 4b index (about
  11 GB). Add a cap per element (for example 1,000,000 cues). (M15
  step 4b)
- `getCueById` is linear in the cue count (a loop over 100,000 cues calls
  it 100,000 times). (M15 step 4b)
- A missed cue (zero length, or an end before its start) at the position of
  a seek fires at the next update of playback, which comes at the next cue
  boundary; with no boundary after it, it never fires. Chromium also
  updates at `timeupdate`; not measured for this shape. (M15 step 4b)
- What Chromium does with the active flags when a cue moves to another
  track while active, and at a load of the media element, is not measured
  (swb clears them with no event). (M15 step 4b)
- `media/cues.rs` keeps the entry of a media element that was dropped until
  `Media::clear` (one small entry per element), and `cue_due` assumes rate 1
  (correct while the clock plays every rate at 1; divide by the rate when
  other rates play, see the comment there). (M15 step 4b)
- `fetch('data:...')` has a test since M8 and works; the `<track
  src="data:text/vtt,...">` path (swb: `error`; Chromium: `load`) was
  reported as failing in M15 step 4a. Check it, and answer `data:` URLs in
  `fetch::start_request` as `blob:` URLs are if it still fails. (M15
  step 4a review)

#### Fullscreen

- Fullscreen, not measured in Chromium: the root fullscreen and then a
  child fullscreen with a new user activation (the review's nested cases
  had no new activation, so the second request failed for that reason),
  and an author rule for `html::backdrop`. (M21 step 1)
- Fullscreen during playback on the live YouTube page showed an empty page
  (the owner's try, 2026-12-16): the window went to fullscreen and Esc went
  back, but nothing painted. M21 fixed fullscreen (target 14 accepted);
  recheck on the live page. Playback works live, but no test plays the
  video: the JS-on fixture holds no video data. (M20 owner's try, M21)
- After a click on the native controls' fullscreen button, Chromium keeps
  the button's round background (focus) while the pointer is away; swb
  draws none (`fullscreen-controls.json` row `exit-icon-pixels` compares
  lit and unlit pixels only). (M15 step 5)
- The order of `fullscreenerror` and `fullscreenchange` in a frame's own
  document is not fully measured (the parent's events are). (M15 step 5)
- A frame that entered fullscreen through `webkitRequestFullscreen` and
  then navigates: the parent's change event has the standard name;
  Chromium's name is not measured. (M15 step 5)
- `(display-mode: fullscreen)` in a shadow tree's style sheet does not
  restyle on entry (only the document's stylist is asked
  `uses_display_mode`). (M15 step 5)
- `allow="fullscreen https://x"` with explicit origins counts as allowed for
  every origin; compare the frame's origin with the list. (M15 step 5)
- A window that the desktop takes out of fullscreen takes the page out too;
  untested, because Xvfb `:77` has no window manager. (M15 step 5)
- Entering fullscreen blurs the focused element only in the top-level
  document, not in a frame document. (M15 step 5)
- `fullscreen_due` walks the frame tree with two `Vec`s per frame decision
  on pages with frames (cheap at 100 frames); a page-level count of
  documents with fullscreen work would remove the walk. (M15 step 5)

#### Controls and audio output

- Media `playbackRate` other than 1 does not change the playback (owner,
  2026-11-24); Chromium keeps the pitch, which needs time stretching of the
  audio. `fastSeek`, `preservesPitch` and `defaultPlaybackStartPosition`
  are missing. (M14 features 6b)
- Audio output: a seek cuts the old sound without a fade (a click, 3.9
  times the sine's largest step); a short fade of the discarded part of the
  ring would remove it. (M14 feature 8)
- Audio output: `loop` is not gapless. At each wrap the source leaves (a
  10 ms fade-out), the demuxer seeks to the start, and the new source joins
  with a fade-in and the one-cycle delay: 16 ms of silence per wrap
  (measured on the private daemon with `wav-pcm-s16.wav`). Chromium has no
  gap. A gapless loop would decode the start of the file before the end and
  join the two in the ring. (M14 feature 8)
- Audio output: the device delay on real hardware is measured only by the
  spike (512 frames); the private daemon's null sink reports 0. A
  measurement on the owner's sound card needs the owner. (M14 feature 8)
- A `<video>` with an audio-only file draws an audio-style bar in Chromium
  (the box's width, 54 px high at the bottom, no black fill; timeline 130
  to 230 at 320 px) and takes the clicks there; swb draws the video
  controls (probe `fmt-video-tag-*`). Needs a layout of the controls that
  follows the tracks. (M14 feature 10c)
- The hit band of the audio timeline (32 px high, 16 px past the bar to the
  left, 15.5 px to the right) was measured at a width of 300 px only; probe
  other widths and the band's corners. (M14 feature 10c)
- Media controls: a change of the controls (the time text once a second,
  the thumb, a hover, 60 Hz in a fade) builds the whole display list again
  (0.54 ms at 1,943 elements). Splice the controls' items into the list
  instead. (M14 feature 9)
- Media controls: with the volume slider open, Chromium draws the video
  time as "0:00 0:10" (no slash; the label ends before the pill); swb draws
  "0:00 / 0:10" and the pill covers its end (states `st-muted*`,
  `st-volume-*`, a listed departure). (M14 feature 9)
- Media controls: the time text of an audio file of 1 h or more draws over
  the timeline (layout keeps room for "0:00 / 0:00"); Chromium not measured
  for audio. (M14 feature 9)
- Media controls: the exact fade curve (swb: linear), the loading arc's
  size and turn (not drawn in headless pictures: the damage oracle renders
  twice at different times), the audio thumb, the slider's opening
  (Chromium grows it over about 0.5 s; swb opens it at once), a stream
  whose duration is `Infinity` (no test file with one). The position moves
  in quarter seconds (the thumb steps up to 7 px on a 10 s clip; Chromium
  moves smoothly). (M14 feature 9)
- Media controls: a drag of the timeline that starts in a frame document
  and leaves it; the cursor over the buttons; Chromium's menu popup (a
  click on the picture after a menu click closes the popup there and does
  not play). The video menu dots are 1.67 px in radius (Chromium about
  1.5; kept so that the Wikipedia thumbnail does not change). (M14
  feature 9)
- Media controls: the audio controls are measured only at 300x54; the poster
  clip ignores `overflow: visible`. (The `aspect-ratio` hint of
  `width`/`height` on `<img>`: done in M4 feature 2; the overlay play
  button, spinner, interaction and the video frames: done in M14 and M15.)
  (M3)

#### Byte sources, HLS and live streams

- A late completion of an aborted request of a frame document stays in the
  late list until its time: every request of a frame's client counts as
  awaited (`Page::is_awaited`). Ask the frame document, as for the top
  document. (M15 step 6b review fixes)
- Virtual time gives appends and decodes no page time, so hls.js ends the
  stream 4 s earlier than in Chromium in the `slow` scenario. If a page
  depends on it, give the append tasks a page-time cost (ADR 0048
  section 4). (M15 step 6b)
- A stalled open (no byte) fails with code 3 after the no-progress limit
  (10 s); Chromium fires `stalled` after 3 s and waits without an error
  (also with `play()`, which stays pending). swb fires no `stalled`. Fix:
  the byte source tells the pipeline that it waits for the network (a
  request in flight that got nothing), so the no-progress limit does not
  apply, and the element fires `stalled` after 3 s without progress. Also
  an endless body smaller than one block (the 55 KB test file in a 200
  without a length, then an open connection): since M16 step 2c the bytes
  reach the demuxer (hostile case expectation `2,false,3,1`), but the error
  after 10 s remains; Chromium plays it to 0.88 s and waits. (M14
  feature 10a; M16 step 2c)
- An endless stream of bytes that the demuxer skips (the 2 s test file,
  then MP4 `free` boxes) plays to 1.0 s and waits there (`readyState` 2, no
  error); Chromium plays to 1.98 s and waits. Find where the pipeline
  waits. Memory stays within the byte budget (Chromium reads about 9 GB
  from the local server in a few seconds). (M14 feature 10a)
- A byte source that fails after the open (a `Content-Range` that does not
  fit, a total that changes) ends the stream where the demuxer is, without
  an error event. Chromium fails a shifted range with code 4 and ignores a
  changing total. (M14 feature 10a)
- Native HLS: for a `<video src="*.m3u8">` swb requests the master playlist
  twice and a rendition playlist once (the media loader's probe and the
  open?); Chromium asks once. The failed `src` gives
  `DEMUXER_ERROR_COULD_NOT_OPEN` in swb and `..._COULD_NOT_PARSE` in
  Chromium without `MediaSource` (Chromium parses the playlist natively),
  and swb gives `progress` and `suspend` before `error` where Chromium's
  HLS player gives neither. swb has no native HLS; with `MediaSource`
  (since M15) Video.js uses hls.js, so the hero works. (M15 step 1; M14
  features 1, 6a)
- A byte source that cannot cancel: `cancel` cannot close a connection that
  blocks in a read, and a body from byte 0 has no total time limit, so a
  server that stalls without closing holds a fetch thread (the reader, the
  pool place and, on drop, the budget are freed at once). The stable API of
  ureq 3.4 has no limit for one read; a transport with a per-read timeout
  or a socket shutdown would fix both (`ureq::unversioned` has no
  stability promise). (M14 feature 4)
- A media stream (a 200 without `Range`) holds its pool place for its whole
  life; 16 such streams take the pool. (M14 feature 4)
- The readers of one media handle share the read position; one reader at a
  time is meant to read. (M14 feature 4)
- The media byte source's 2 MiB floor is bounded by the 16 resources that
  run (32 MiB past the page budget), not by the budget. (M14 feature 4)
- The time of `Report::Buffered` depends on the demuxer's read-ahead and is
  not deterministic in virtual time (like network progress). (M14
  feature 5)
- MP3, WAV and Ogg served as a 200 without `Range` have no duration
  (`Infinity`); Chromium knows it from `Content-Length`. Give FFmpeg the
  length of a 200 as its size (`ByteSource` has no size without seeking;
  `swb-media-ffi` makes `seekable` from the size callback). Related (M16
  step 3b2): a stream whose `Content-Length` is a lie (no `Accept-Ranges`)
  gets a finite `duration` (length over the bit rate), `seekable` [0, 0] and
  `networkState` 2 in Chromium; swb treats it as live (`Infinity`). The same
  for a CBR MP3 without a Xing frame served without ranges. (M14 feature
  6a; M16 step 3b2)
- `blob:` URLs of a `Blob` fail to load as media (the engine holds no
  blobs for the media loader; the byte source has
  `MediaResource::from_bytes`); a `blob:` URL of a `MediaSource` works.
  M25 step 2 left it out (ADR 0065 section 2). (M14 feature 6a)
- The byte source turns the read-ahead in seconds into bytes at 1 MiB/s
  until the metadata gives the bit rate. What a file over 1 MiB fetches
  before it is idle, and its `buffered`, depends on when the metadata came,
  so in virtual time a test with such a file is repeatable only if its bit
  rate is 1 MiB/s (a 30 s WAV at 192 KB/s gave 22.9 s or 30 s under load).
  (M14 feature 6a)
- The wait for enough data before `loadeddata` is off in real time, but no
  test fails when it is on: the first 64 KiB block of every test file holds
  the first frame and over 1 s of media. A test needs a high-bit-rate file
  and a body that stalls after the first block (`MediaSite`). (M14
  feature 6a)
- A WAV served over the slow test link (16 KiB per 100 ms) gave no event in
  3 s of real time. Not investigated; FFmpeg's stream analysis at the open
  may read far ahead before the metadata. A slow network may delay
  `loadedmetadata` more than in Chromium. (M14 feature 6a)
- Live audio (M16): garbage between the frames of a live MP3 or ADTS stream
  ends it with a decode error (code 3); a browser may resync and play on.
  Chromium is not measured; the hostile cases expect code 3. (M16
  step 3b1)
- Live audio: a TLS station that ends its stream by closing TCP without
  `close_notify` now waits (a lost connection) instead of ending. Chromium
  is not measured. (M16 step 3b1)
- Live audio: a seek after eviction needs a format that can open in the
  middle (MP3, ADTS); Ogg and other formats with headers give a media
  error. The time of the first cached byte counts the packets' payload
  only, so it is late for containers with overhead. A finite stream without
  ranges that lost its start opens at the cached byte with times from 0.
  (M16 step 3b1)
- Live audio: on a server that ignores `Range`, a user seek that the body
  cannot reach in 10 s at its rate fails at once (before: read and discard
  at the server's pace, bounded by 256 MiB). What the element shows then
  (the pipeline's seek error path) is not checked. A burst of more than
  4 MiB before the pace counts as a fast server (the 256 MiB bound holds).
  An open of such a stream waits 2 s for the rate (Chromium 40 ms). (M16
  step 3b2)
- Live audio: an `ICY` status line on a page or another load (`fetch`) is
  an error as before; Chromium is not measured. Not made: HE-AAC streams, a
  chunked body that ends by a close without its last chunk;
  `canPlayType('audio/x-mpegurl')` is `maybe` in Chromium and `""` in swb
  (HLS, not in M16). (M16 step 3b2)
- Live audio: no reconnect with `Range` after a lost connection. Chromium
  reconnects, but the station answers from its live edge and Chromium's
  position does not move (`docs/live-audio-diagnosis.md` 9.5). (M16
  step 3b1)
- In the probe case `pause-40-catchup`, `canplay` and `playing` after the
  stall have `readyState` 3 and `networkState` 2 in some runs (1 of 3),
  where Chromium has 4 and 1: the resume sees the window full only
  sometimes (a race between the demux thread and the byte source;
  inferred). A departure in `live_compare.py` (`_CATCH_UP`) for now. (M16
  step 3a fix round)

#### Events and element state

- `requestVideoFrameCallback` is missing (also for files). The probe case
  `frames-at-paused-times` needs it; the engine test
  `frames_at_paused_times` checks the same frames without it. (M15
  step 3b1)
- Chromium's own `keys` runs without picture-in-picture differ in the
  `readyState` that the `resize` of key `0` sees (1 or 4); `plog.py same
  --loose` lists it. (M15 step 6a)
- After a stall, Chromium's playhead resumes at the end of the audio given
  to the output (3.968 s; swb 3.879 s) and `resize` comes before `playing`.
  The GUI with sound through the private PipeWire daemon is the same as
  headless (playhead 3.88 s, `resize` 97 to 125 ms after `playing`), so the
  audio output's latency does not change it. Chromium's GUI is not
  measured; the cause is not found. (M15 step 6b)
- Chromium delays the `load` event of a document for a video that stalls
  (3 s in a frame, probe `hostile-stalled-load-event`); swb does not delay
  `load` for media (HTML "delaying the load event" until `loadeddata`).
  (M14 features 10a, 6a)
- `ended` is set only by playback that reaches the end; after a seek to the
  duration Chromium's `ended` is true (HTML: the position is the end and
  the direction is forward), swb's false (probe `fmt-audio-panel-click`).
  The rule may differ by format (only MP4 is probed): measure MP3, Ogg,
  WAV, FLAC, AAC and M4A with `currentTime = duration`. (M14 features 10c,
  6b)
- The members of the media interfaces that M14 leaves out are listed in
  `ABSENT` in `crates/engine/tests/media_exit.rs` (43, each with its reason
  or milestone): for example `preservesPitch`, `controlsList`, `loading`,
  `srcObject`. `getVideoPlaybackQuality()` is not in the IDL either: the
  GUI's frame log (`RUST_LOG=swb::gui=debug`) prints a `media` line with
  the counters of the pipelines instead (`swbtools media-gui` reads them).
  The frames that a real-time page passes over for an unpainted video count
  as shown, not dropped; Chromium's numbers for an offscreen video are not
  measured. (M14 features 10c, 7b)
- Chromium's rows `poster-play-pause-at-start`, `poster-play-and-run` and
  two cases of `frames-color-untagged-bt709-1280x7xx` vary between its runs
  under load; the data holds the variants (a row passes only when swb
  equals one recorded run). (M14 feature 7a)
- `played` after `play()` without a `src` is "0-0" in swb and empty in
  Chromium (row `poster-play-no-src`; its `js` row leaves `played` out).
  (M14 feature 7a)
- The reviewer's row `x-poster-attr-set-after-play` differs by 6 levels at
  one point (not investigated). The row `poster-play-audio-only` (an
  audio-only file in a `<video poster>` after `play()`) is not measured.
  (M14 feature 7a)
- `HAVE_CURRENT_DATA` and `HAVE_FUTURE_DATA` are visible only after an
  underrun in real time (`waiting`, `canplay`, `playing`), with no test (it
  needs a stream that slows down during playback in real time); `progress`
  comes once. (M14 feature 6a)
- Chromium fires a second `suspend` after `canplaythrough` for the 78 KB
  WebM file at `preload=metadata`, and not for the MP4; swb does not. (M14
  feature 6a)
- At `loadedmetadata` Chromium has `currentTime` 0 and the track's duration
  (2.023991) for the MP4 with a start time; swb has the final values
  (1.476009, 3.496145), which Chromium shows 150 ms later. (M14
  feature 6a)
- Probe rows `sel-first-404-then-ok` (one Chromium run of three had a second
  request and a second `progress`) and `fetch-ignore-range-accept-ranges-long`
  (varying request sizes and buffered end) are not stable. (M14
  feature 6a)
- The order of `source` children after insertions and removals around the
  selection pointer follows the HTML text; no Chromium probe row. (M14
  feature 6a)
- `new Audio()` and other detached elements keep their state until the
  table's bound (16,384) drops it; a hook that tells the engine when the
  wrapper is collected would free it earlier (the pipeline suspends after
  15 s of idle). (M14 feature 6b)
- The end time of a media fragment (`#t=1,2`) is not applied; only the
  start. (M14 feature 6b)
- The `play()` promises of an element that a script adopts into another
  document stay pending. (M14 feature 6b)
- `muted` follows the content attribute when the state is created
  (insertion or the first command); Chromium may take it only for
  parser-created elements (`createElement` then `setAttribute('muted')`):
  not probed. (M14 feature 6b)
- A seek clamps to 0 and the duration, not to the start of the timeline (a
  media that starts at 1.5 s seeks to 0). (M14 feature 6b)
- `played` ranges of zero length are probed only for removal, the end and a
  play after a seek to the end. (M14 feature 6b)
- `progress` and `suspend` of the metadata unit see `readyState` 1
  (Chromium 0), and with a `#t=` fragment `currentTime` 1 (Chromium 0).
  Split the unit if a page reads them. (M14 feature 6b)
- Chromium interleaves the events of two elements as its threads decide;
  swb orders them by node. No test compares across elements. (M14
  feature 6b)
- Chromium's `buffered` of the M4A starts at -0.02 (AAC priming); swb's at
  0. (M14 feature 6b)
- The hold of the first-data note during a seek (`Fetch::seek`, the
  `loadeddata` and `seeked` order of a `#t=` fragment) has no test that
  fails without it on an idle machine; `media_states` (`sel-fragment-time`)
  catches it under load. With a late failure and a `#t=` fragment the order
  of `loadeddata` and `seeked` still varies between runs, and a start seek
  that fails fires no `seeked` (Chromium not measured). (M14 feature 6b)

### Network and loading

- `WebSocket` (M27 step 2, ADR 0072) leftovers: the probe tool's case server has no TLS, so
  `ws:` from an `https:` page (the fork's rule, measured by hand in Chrome 159) and the
  `wss:` handshake are not measured in Chromium 148 (a TLS case server with a test
  certificate); `permessage-deflate` (Chromium offers it and accepts a server's answer; swb
  offers no extension); the close frame that swb sends for a server's frame with the code 1005
  or 999 (`tungstenite` answers first) and for invalid UTF-8 in a close frame; `new
  WebSocket('ws://a b/')` (the URL parser; Chromium escapes the space); Chromium 148 sends no
  `Accept-Language` in the handshake, Chrome 159 with a window does, and so does this port;
  SOCKS and HTTPS proxies for sockets, a race of IPv6 and IPv4 addresses, mixed content by
  the ancestors of a frame (no check of mixed content exists for other requests),
  `WebSocketStream`, a look at the "now playing" data of the live 1.fm page.
- `EventSource` and `BroadcastChannel` (M27 step 3, ADR 0072 sections 8 to 10) leftovers: a
  closed `EventSource` ends its TCP connection only when its server sends or closes (a loader
  thread in a blocking read, ADR 0058 section 5; at most 32 detached streams hold threads);
  Chromium fires one `error` at the `EventSource` of a removed frame (swb fires none);
  Chromium ends an event stream with a `charset` other than UTF-8 (measured for
  `iso-8859-1`; the spelling `utf8` and other labels are not measured); a Chromium page can
  have more than 32 open streams (HTTP/2 shares one connection; swb has a thread per stream);
  the structured clone has no `DOMRect`, `DOMPoint` and `DOMMatrix`
  (`bc-clone`), and a `DOMString` name with a lone surrogate becomes U+FFFD
  (`bc-names`); the `EventSource` of a worker in virtual time fails at once.
- `fetch()` and the loads of a page do not block the bad ports of the Fetch
  standard; a `WebSocket` does. (ADR 0165)
- A document in a sandbox that comes from http(s) makes Blob URLs
  `blob:http://...` instead of `blob:null/...`, so it cannot make a worker
  of its own Blob (`SecurityError`). A `srcdoc` document is right. Older
  than M22 step 3.4. Not measured in Chromium. (M22 step 3.4)
- A window that a navigation reuses keeps its secure-context flag (HTML
  "initial about:blank"): a frame that was `about:blank`, got a realm and
  then went to an insecure URL can have the wrong `isSecureContext`. (M22
  step 4)
- Mixed content: an `http:` frame in an `https:` page loads in swb;
  Chromium blocks it. (M22 step 4)
- A top-level navigation of an insecure page to `about:blank` gives a
  document with the page's origin; its `isSecureContext` is that of the page (ADR
  0171); Chromium not measured. `foo.localhost` is secure in swb, as the
  specification allows; Chromium not measured. (M22 step 4 review)
- `engine`: a script or a link can navigate the top-level document to a
  `data:` URL (`is_loadable`); Chromium blocks such navigations. (M8 8a1
  review)
- `net`/`web`/`engine`: `statusText` comes from the server (swb gives the
  canonical phrase of the code); the semantics of `Request.destination`,
  `cache` and `keepalive` (`referrer` and `referrerPolicy` work since M25
  step 1); the HTTP library refuses methods outside the nine
  standard ones and lowercase `patch` (network errors; Chromium sends them);
  Chromium's console line "Failed to load resource: net::ERR_FAILED" after a
  CORS error; virtual time does not advance while a `fetch()` is pending, so
  a timer cannot fire while a server hangs; the property order of
  `Request.prototype` and `Response.prototype`; the preflight cache key has
  no network partition key; the dependents of `AbortSignal.any()` are strong
  references (at most 65,536); dropping a document does not stop the
  requests that already run (their workers finish the read). Found in the
  review: POST and PATCH use a new connection each time (to reuse one, swb
  must know that a connection came from the pool, so that a request that
  failed on it before any response byte can be sent again); the byte budget
  is per document, so the threads of an abandoned document (at most 16)
  count only against that document; the `ReplayFetcher` bodies are checked
  against the budget after the fetch; the per-host queue scan looks at 256
  entries, so more than 256 queued requests to a hung host delay a request
  to a healthy host. Found in the delta review: parallel GETs to Python's
  `http.server` (HTTP/1.0) still fail now and then with "Peer disconnected"
  (3 of 200, 1 of 40 in one of six runs; Chromium none); the cause is not
  known (a closed pooled connection at each retry did not reproduce it in a
  test; the server's listen backlog of 5 against up to 12 connections per
  host in swb is another candidate). A response past the budget fails where
  Chromium would stream it; the budget counts the length of the buffers, not
  their capacity (real memory up to about twice); a cancel starts a
  replacement thread also when the request is about to end; the same-origin
  credentials redirect (A to B to A with credentials in the URL) has a unit
  test but no Chromium probe. (M8 feature 10a and reviews; `Response.body`
  as a stream: done in M22 step 5.3) Origin: swb sends no
  `Origin` header on a same-origin request of mode `cors` (the descendants
  of a module, on pages too); Chromium does (M22 step 3.6). Media requests
  carry no `Origin`; `crossorigin` sets the mode and the credentials
  (M14 feature 4).
- `net`/`web`/`engine`: measure the three jar rules of 8b (creation time on
  replace, `Partitioned` needs `Secure`, `__Host-` with `Domain=<IP>`) and
  the tab rule of scripts for `Set-Cookie` headers (a probe server that
  sends headers); `QuotaExceededError` as its own class (`quota`,
  `requested`); lone surrogates in `DOMString`s (storage keys and values
  become U+FFFD); `Object.keys` of a legacy platform object omits names that
  the prototype hides (Chromium lists them); the text of the opaque-origin
  storage `SecurityError` is not measured; the `localStorage` areas must
  move out of `Page` when swb has tabs or several pages. (M8 feature 8b and
  its review) Other cookie gaps (M2): persistence; `Priority` and `__Http-`
  prefixes; Lax+POST; the redirect-tainted `Origin`; raw bytes in cookie
  values (now re-encoded as UTF-8); Chromium's 30-day protection in global
  eviction.
- `net`/`engine` (M25 step 1, ADR 0064): swb differs from Chromium 148 in
  the referrer and Fetch Metadata where `crates/automation/tests/referrer_probe.rs`
  has rows: a static `import` of a module script or of a module worker names the
  page's (the worker's) URL as its referrer, Chromium the importing module's;
  `<meta name=referrer>` in the middle of a parsed document counts for the
  whole parse step (Chromium: for the elements after it); `crossorigin` on
  `link` makes no CORS request without `integrity` (images, scripts and sheets with
  `integrity` do: ADR 0176); `object` and `embed` load nothing; image maps do
  not work (a click on an `area`); the track of a `video` with
  `preload=none` is not requested; a frame has no session-history
  entries of its own, so a refresh in a frame never adds one. A `data:` URL in
  a top-level refresh is refused (as Chromium), but a script's navigation to one
  is still allowed (the item about `is_loadable`).
- Referrer, storage and cookies of frames (rows in
  `crates/engine/tests/frames/storage.rs`, ADR 0031 "Done (feature 14b)"):
  a link with `target=_top` gives the frame's URL as `document.referrer` since
  M25 step 1 (case `referrer-frame-top-link`); the same of `window.open` in a
  frame is not looked at again since the merge; a window that `window.open` in a frame makes did not report to its
  opener (not looked at further); the initial `about:blank` of a frame under
  a `blob:` document has `""` as its referrer (not measured); an
  `about:blank` that a frame of another origin navigates to has the parent's
  origin, so the parent can read it (Chromium gives it the frame's origin),
  and in a `file:` page a navigated `about:blank` keeps the origin of the
  page (Chromium: another opaque origin); swb has no `about:blank` URL with
  a fragment or a query; a `src` set in the task that inserted the frame
  counts as at the insertion (Chromium: a navigation); an `about:blank`
  child of a `data:` frame has `""` as its referrer (Chromium: the `data:`
  URL, cut); the URL of a navigation's source is read after the task (a
  `replaceState` in the same task shows in the referrer; Chromium reads it
  at the call); credentials in the URL of a navigation: Chromium drops
  them from the document's URL, swb keeps them, and `replaceState` on such a
  page throws; the order of the receivers of `storage` events is the
  document table's (Chromium: it changes between runs), and the event comes
  0.5 ms after the write; a commit fires the events that wait for the old
  document for at most 100 ms and drops the rest (case
  `storage-event-retire`; a long queue is not measured); `has_peers` counts
  retired documents, so a page that made and removed frames pays a scan with
  no result at each write; a write past the budget of waiting events still
  costs 7 to 10 microseconds with 10 to 250 same-origin frames, and a
  receiver with no listener costs what a listening one costs; the `Storage`
  objects of a reused initial `about:blank` window do not stay with the
  window; a frame under a `file:` top level with a `data:` frame has no key
  (fails closed; Chromium's value is not measured); `a.localhost` and
  `c.a.localhost` are other sites in swb and one site in Chromium
  (`crates/net/src/site.rs`): a frame of `c.a.localhost` under `a.localhost`
  loses its cookie writes and its area is partitioned (hosts under other
  unknown top-level domains are not measured; `SameSite=None; Secure` from
  `http://*.localhost` is refused, as `site.rs` documents); the total of 64
  MiB over all keys (ADR 0028 section 16) lets frames take the top level's
  room (15 of 20 origins with 4 MiB each fit, and the top level's own 4 MiB
  does not; Chromium accepted all of them); the message of a `SecurityError`
  of a retired `Storage` object differs for `delete S.k` and
  `JSON.stringify(S)`; a lone surrogate in a value is U+FFFD in the event
  (Chromium keeps it), because the store holds UTF-8. Older than 14b:
  `history.back()` to an earlier document of a frame does not run that
  document again. (M9 feature 14b; a `meta` refresh that the parser or a
  script adds to a frame document after its commit arms its timer since M25
  step 1, ADR 0064)
- `web`/`engine`: an image takes the content of its Blob URL after the
  microtasks of the task and an element that sets a revoked Blob URL gets the image that
  another element loaded (Chromium: after the first microtask, an error).
  (M25 step 2, ADR 0065, rows of
  `crates/automation/tests/blob_sync_probe.rs`) Found in the review, not
  measured: a listener of `readystatechange` 4 of a synchronous request
  that sends another synchronous request makes the outer `send()` throw
  `NetworkError`; while the frame documents have no room for images, every
  image that arrives makes a pass over all blob images (bounded by the image
  budget, but quadratic in the number of images).
- `web`/`engine`: more than one `progress` event for large
  bodies (XHR, `FileReader`) and the XHR `progress` at `readyState` 4; the
  events of `modulepreload` (those of `rel=preload`: done, ADR 0172); `sizes=auto` images fire no
  event, and another source after a viewport change fires no `load`; style
  sheet events in document order and after the script that waited for the
  sheet (Chromium); `FileList`: done, 2026-12-23;
  `FileReaderSync`; `statusText` from the server also for XHR; the parse
  does not yield to the network between inline scripts, so a fast image
  fires its event after `DOMContentLoaded`; `currentSrc` of `<picture>`
  sources only when the engine selects them. Found in the review:
  `Page::stop` leaves XHR objects (and `fetch()` promises) without `abort`
  or `error` events (not measured in Chromium); past 65,536 images in a
  page's life, an evicted finished watch makes `img.complete` false for an
  image outside the document, and the search for room scans all watches when
  few are free; the hostile runner does not capture the page's console, so
  cases cannot check results. (M8 feature 10b and review; XML documents are
  in the XML item; `Blob.stream()` done in M22 step 5.3) swb also loads no
  frame from a `blob:` URL (`iframe.src = URL.createObjectURL(...)`); M25 step 2
  left it out (ADR 0065). (M22
  step 4) Images of `data:` URLs that a script makes (one for each frame of a
  canvas) stay decoded until the document goes, and so do `blob:` images of
  styles (`blob_images.rs` lets the other `blob:` images go).
- Engine: a `link` that is removed and inserted again in another drain
  fetches its sheet again; a small cache of sheet text by URL (as Chromium's
  memory cache) would avoid it. With the HTTP cache (macOS) a fresh sheet
  comes from there. (M8)
- Subresource Integrity and CORS images, the rest (ADR 0176): Ed25519 signatures
  (`ed25519-...`; swb refuses such files); `mask-image` and `shape-outside` of another
  origin need CORS by the standards; an image with an error status fails although its body is
  an image (Chrome shows it).
- HTTP cache and preload, the rest (ADR 0172): `stale-while-revalidate`;
  `Range` requests answered from a stored response (Chrome does); preloads from
  `Link:` headers; `rel=prefetch` in frame documents; a preload link whose
  `media` begins to match when the window changes; Chrome also requests a
  preload link that the script removes at once; the favicon does not use the
  cache; the cache on Linux (needs a profile there). Web fonts load
  without CORS, so their preloads need no `crossorigin` as in Chrome.
- Engine: `traverse_to_post` cancels the loader's requests without clearing
  the old document's request map or forgetting its loading images;
  `start_navigation` does not forget cancelled images. Harmless while the
  old document is replaced at commit. (M8)
- Engine: the loader has no priorities; with the parse in steps, the images
  of one step start before the sheets of the next. Sheets first would load
  pages faster on slow networks. (M8)
- Engine: a preload scanner (ADR 0028 section 8: not in M8). Without it,
  async scripts after a waiting parser load later than in Chromium. (M8
  feature 5c)
- Encoding of a document without a declared encoding (a `file:` page): swb
  decodes it as UTF-8 when the bytes are valid UTF-8
  (`crates/dom/src/encoding.rs`), else windows-1252; Chromium uses
  windows-1252 (`document.characterSet` in the probe). This is the HTML
  sniffing default and changes JS-off rendering of such files, so check the
  fixtures before changing it. (M8 feature 4c2 and 6a review) Open in the
  same M0 item: the charset for `text/*` documents (the `<meta charset>`
  prescan with its 1024-byte limit is done in `crates/dom/src/encoding.rs`);
  keep parsed stylesheets across resizes (only re-evaluate media queries);
  decode images off the UI thread; a fragment link to a `display: none`
  target scrolls to the following content. (M0 review)

### GUI and input

- Editable content (ADR 0168), missing: a blinking caret (text
  fields lack it too), a second caret place at the end of a line that wraps,
  drag and drop of text and files, images that are pasted (`DataTransfer.files` has only what
  scripts add), HTML on the clipboard after a copy, the underline of a composed text,
  compositions with
  their events in text fields (they get the result), `textInput` in text
  fields, spell checking, the commands of Chrome that no standard names
  (`findString`, `transpose`, `fontSizeDelta` and others), `types` of
  `DataTransfer` as one array, `line-break: after-white-space`, `white-space: normal`
  on the text of a `<p>` that a deletion joins to a `pre-wrap` block (its line breaks in
  the markup show then).
- `drawImage` of an `img` of another document (a same-origin frame) throws a `TypeError`;
  Chrome draws it.
- `document.hasFocus()` stays true after a script removed the frame that had the focus; in
  Chrome 159 it is false until the next focus (12 cases of frames that take the focus and
  go: all else is the same, also that a frame of another origin may take it while the user
  types, as the player of Vimeo does on v1.quilljs.com).
- A key in editable content waits for the layout of the whole document, as a change by
  a script does: about 0.25 s in release with 100 000 elements (the editor's part is a few
  milliseconds; measured before ADR 0190, which keeps the layout of what did not change).
- A scroll of the viewport moves the kept pixels (ADR 0044 section 23).
  Still full rasters: a scroll that is no whole number of device px (scales
  such as 1.25), and one whose damage covers more than three quarters of the
  viewport (a fixed box that fills the viewport, a large rotated group that
  its edge cuts). A step takes 1 to 2 ms at least at scale 2, because the
  kept pixels are copied; the window gets every row after a scroll.
  `wheel-burst` on the YouTube page is not measured again. (macOS port)
- Page zoom in the GUI (M24 step 5): the scroll indicators of element
  scroll containers use whole CSS px ranges under a zoom (the display list
  builder does not know the scale). XTEST gives two window events per
  wheel notch on X11, so `gui-zoom` alternates press and release; whether
  a real X11 mouse gives two zoom steps per notch is not known. Chromium's
  rule for Ctrl + wheel with pixel deltas (touchpads) is not measured;
  a Wayland compositor that sends only smooth scroll values (no discrete
  steps) would need several notches per zoom step (the owner's Wayland
  desktop gives one step per notch, 2026-12-26).
  Pointer lock keeps `movementX` in desktop CSS px under a zoom (not
  measured in Chromium). (M24 step 5)
- Page zoom (M24 step 3): `innerWidth` under a zoom: Chromium's value is
  not the rounded CSS width in every case (1164 for 1163.64 and 889 for
  888.89, but 426 for 426.67 and 1706 for 1706.67); swb rounds. Probe
  cases at more zooms and window widths (1000 to 1300) would give the
  rule. A held Ctrl+= gives the page `keydown` and `keypress` with
  `repeat` for each repeat in Chromium; swb gives no `keypress` for a key
  with Ctrl (unchecked for Ctrl + letter). `Page::zoom_wheel` sends the
  `wheel` event to the element under the pointer in the top document
  only, not into a frame; pixel deltas (touchpads) add up per 120 units,
  not measured in Chromium.
- Pointer lock in the GUI (ADR 0062 section 8): no sensitivity or
  acceleration setting (swb's motion is unaccelerated, Chromium's is
  accelerated); a grab that the system ends without a focus change is
  not detected (winit has no event for it); a hidden or minimized window
  keeps the lock until the focus goes. (M23 step 7b)
- The GUI tools on Xvfb (`gui-pointer-lock`, `gui-voxel`) cannot test the
  size and the sign of a mouse look (Xvfb's XTEST pointer is absolute);
  `gui-voxel` compares the window with the GUI's frame only in the pause
  menu, where the world stands still, not in play. (M23 step 8a)
- GUI frames: any DOM change draws one frame, also one that changes no pixel
  (`Page::frame_outdated` looks at the undrained DOM generation, not at the
  new display list); a timer that only changes a hidden element draws each
  time. A comparison of the new display list with the last one before the
  raster would avoid it. (M11 feature 2)
- GUI frames on Wayland: frame pacing (`pre_present_notify`) and the frames
  of a hidden or minimized window were not tested on a real Wayland
  compositor (no GUI runs on the owner's desktop). (M11 feature 2)
- A painted video is two turns of the loop per frame (64 wake-ups a second
  at 30 fps): the due time, then winit's `RedrawRequested` alone 8 to 15
  microseconds later. Drawing in `about_to_wait` instead of
  `request_redraw` gave 34.6 wake-ups a second instead of 64.0 (1080p), 28.9
  instead of 52.5 (Wikimedia), no frame lost, the same CPU and sync; it
  bypasses the compositor's frame callback on Wayland (ADR 0040 section 3),
  which cannot be tested on the development machine, and would be an
  X11-only branch for no measurable gain. A playing video that nobody sees
  wakes 12 to 13 times a second (a batch of three frames, and the
  `timeupdate` points); fewer needs a longer frame queue for unpainted
  pipelines (6 frames now). (M14 features 7b, 10b)
- The changed rows of a video frame are whole window rows (the buffer write
  and the present damage have the window's width: 1280 px for a 640 px
  video); damage rectangles with columns would halve them. (M14
  feature 7b)
- `Window::is_minimized` and `Occluded` are not tested on a real window
  manager (Xvfb has none). Wayland reports neither: the compositor stops
  the frame callbacks, so no frame is drawn, but the videos of a minimized
  window go on converting their frames. (M14 feature 7b)
- GUI on X11: winit reports one wheel notch as two wheel events (the press
  and the release of button 4 or 5), so the page scrolls twice per notch
  under X11. `swbtools gui-latency` allows for it. Wayland is not affected.
  (M11 feature 1)
- The racing game in the GUI: 40 frames per second and one busy core
  (Chromium: 60 and 30 %); 77 % of the main thread's busy time is the
  game's script. A later milestone that speeds up the interpreter can use
  the trace `race-drive` as a measure. The GUI drops winit's synthetic key
  presses after a focus change; no test covers it (it needs a winit event).
  (M18 step 6)
- GUI keys: F11 goes to the page (Chromium toggles fullscreen).
  `ContextMenu` (Chromium fires `contextmenu`) is not in the key table.
  (M19 step 4a)
- No test covers the GUI's wiring of the new paths (`reload_key`, the press
  and release of the middle and right buttons, `refresh_cursor`); the
  `gui_input.rs` tests cover the engine paths under them. A pure helper for
  "reload or not" (handled, repeat, focus in the toolbar) could be
  unit-tested. The sequence `engine_key`, modifiers, `key_down_repeating`
  appears in three places of `gui/mod.rs`. (M19 step 5)
- A button release that the window does not get (focus lost, the pointer
  outside) leaves the press recorded, so later moves go to the page also
  over the toolbar (left, middle and right alike). (M19 step 5)
- After a reload by F5, its `keyup` reaches the new document without a
  `keydown` (harmless). (M19 step 5)
- Wheel in frame documents: a `wheel` in a frame document is still
  dispatched before the scroll (`wheel_in_frames`); the top-level page
  scrolls first when all `wheel` listeners on the path are passive (ADR
  0028). (M13 feature 6)
- Engine: the keys of a `select` fire no `input`
  and `change`; there is no `toggle` event. A
  drag fires no `click` (Chromium fires it at the common ancestor). The
  `offsetX` and `offsetY` of the user's events are relative to the border
  box, not the padding edge, and ignore transforms. `Page::mouse_move`
  hit-tests twice (events and hover). (M8 feature 6d2)
- Engine: the `offsetX` of the user's events is still relative to the border
  box (6d2); the dispatch-time computation of 7b1 (`place_at_target`) could
  serve them too, which changes the expected values of
  `web-input-real.json`. A `focus()` scroll that waits is applied by the
  next geometry query or `scrollX`/`scrollY` read, but `getComputedStyle` of
  a sticky inset does not apply it. `elementFromPoint` hit-tests the whole
  display list per call (240,000 calls on 20,000 elements reach the 5 s
  limit); a spatial index would help if a page needs it. (M8 feature 7b1)
- Engine: only `Page::set_color_scheme` and the probe step `colorScheme`
  change `prefers-color-scheme`; the GUI does not follow the desktop's color
  scheme, and the automation protocol has no method for it. (M8 feature 7b2)
- Engine: one task can block the pump for up to 5 s (the 16 ms budget is
  checked between tasks), and the GUI does not respond for that time (ADR
  0028 section 2). (M8)
- Selection: keyboard focus on a text field does not clear the page
  selection (both are highlighted). (M2 maintenance)
- Selection: the highlight of line ends inside the selection (Chromium
  paints a space-wide box); words across element boundaries for double
  clicks; extend by words after a double click; auto-scroll while dragging
  beyond the viewport; `::selection` styles; `text-transform` in the copied
  text; the tint of selected images (Chromium turns white into the selection
  color; the blend is not a plain alpha overlay). (M1)

- Windows (ADR 0171): a message of `postMessage()` belongs to the frame, not to the document
  that was there at the call: a page that commits in the same turn gets a `"*"` message of
  the page before it.
- Windows of tabs (ADR 0171), what is missing: the whole window for pages of one origin
  (`popup.document.write()`, `opener.callback()`: one runtime for two pages); `MessagePort`s
  and streams in messages to another tab (one port hub for all pages); the copy of
  `sessionStorage` for a new window; `pagehide` and `unload` when a tab closes; windows with
  `width` and `height`; `length` and the frames of another window; the
  `Cross-Origin-Opener-Policy` of redirects and its reports; `open(url, name)` with the name of
  the page's own window, which opens another one; windows that a sandbox opens without
  `allow-popups-to-escape-sandbox`. (macOS port)

### Performance

#### Layout of the changed part (ADR 0190)

- Each layout builds the whole box tree anew, 1 to 4 ms on large pages. With the layout of the changed part only (ADR 0190),
  this is the largest part of a layout that a script asks for. A box tree that keeps the parts without a change of the DOM
  or of a style would need a rule for each kind of change (anonymous boxes, counters, white space between blocks); the
  check mode finds a missing one.
- A web font that arrives lays out the whole page, because any text can use it. A page with eight fonts has eight full
  layouts. The fonts that a text uses are known after shaping, so only their boxes need it.
- In a formatting context with a float, and in columns, the blocks of the flow are not kept (ADR 0190).

#### Pages on their own threads (ADR 0191)

- A process for each page: it needs messages in place of the closures of the orders, the storage, the cookies and the network behind
  messages, and textures that another process can show. A sandbox needs it.
- A change to a tab whose page is busy shows a white page after 150 ms. The last picture of each tab could show in its
  place, at the price of its memory.
- The window of Linux has its page on its own thread. It needs a way to show frames as data (`Compositor`, or the software
  composer with the page area as a picture).
- The script of a closed tab runs until its time limit (up to 28 s). A flag that the interpreter reads could end it at once.
- The window holds the lock of `localStorage` while it writes the profile, a few milliseconds in which a page that uses it waits.
- A page that a client of the automation server waits for while the page is busy does not time out in the server.

#### Kept layers (ADR 0187)

- The pixels of all images stay in memory as long as the page: 96 photos of 12 megapixels hold 4.6 GB. Images far from the
  viewport could go back to their files, as `blob:` images do (`ImageState::Packed`).
- The first frame of an animated image is decoded twice, once on the page thread (ADR 0188 section 3).
- The first drawing of a large SVG background takes 160 to 186 ms at two device px per CSS px. It could be drawn in
  bands, or ahead of the scroll.
- The frames of a video are copied and scaled by the processor before the graphics card gets them. Without the copy most of the core
  that a video of 2561 x 1726 px takes would be free, but each format of planes needs its own shader (ADR 0212).
- An `iframe` and a scroll container inside the page are content of a layer, so a scroll inside them draws and
  waits for the page's script. As layers of their own they would move, and the window could scroll them (ADR 0192).
- A page with content that reads several layers (a blend mode or a `backdrop-filter` across them) is one picture: each frame
  draws, and the window cannot scroll it (ADR 0192). The page of a payment company is one for a part of its length. Such
  content could be a group with what it reads.
- The keys that scroll, the scroll bar and a selection that is dragged to the edge wait for the page (ADR 0192 has the wheel and
  the trackpad only).
- An `iframe` whose content reads the pixels below it (a blend mode) sees only those of its own layer.
- A display faster than 60 Hz gets 60 frames a second, and the grid of the page's frames has no phase in common with the
  display.
- The window of Linux draws as before. `swb_paint::scene` has no part that needs macOS: a compositor for Wayland or OpenGL
  can use it.

#### Style and restyle

- Pages without 3D transforms: the display list build is 0.015 to 0.03 ms
  slower since M28 step 7. A per-style flag for
  `is_transform_containing_block` would remove the cost. (M28 step 7)
- A change of the page width on YouTube (a zoom step, and probably a
  window resize, not measured) takes 0.4 to 2.1 s in the GUI: the page's
  `resize`, `ResizeObserver` and `matchMedia` listeners run 0.4 to 1.6 s
  of script with 20 to 45 forced layouts of about 10 ms each (each is a
  full layout); the steps across 125 and 150 % of a 1280 px window (853
  CSS px) rebuild the page. Chromium needs 68 ms for 100 to 110 %. Find
  where the script time goes (the engine's hot paths, the forced layouts)
  and whether a layout forced by a read can skip unchanged parts (M24
  works item 7; `out/m24/timing-gui/settle20/`; owner, 2026-12-26).
  (M24 step 6c)
- A zoom step on the GitHub fixture runs the full style twice (24 ms
  each, plus layout 5 ms each): once for the zoom, once more after the
  page's own handlers of `resize` or `matchMedia` change something that
  restyles the whole document (Wikipedia runs one pass, YouTube two small
  ones). Find what GitHub's script changes and whether a narrower
  invalidation covers it (M24 timing run, `out/m24/timing/`). (M24 step
  4a)
- A scoped stylist (a shadow tree) is built again for each change of its sheets, and a new order of the cascade layers, other registered
  properties still restyle the document (ADR 0198). None of them cost much on the pages that were measured.
- The copies of `<use>` elements have no query container: `@container` rules do not match in them and `cqw` is the viewport. They
  should have the containers around the `<use>` element. (ADR 0197)
- Dependency index cost: the dependency index takes 9.1 to 9.7 ms on
  GitHub's 27,793 rules after each stylist build (three during GitHub's
  load); a cache of each selector's dependencies with the parsed rule would
  leave only the bucketing. (M11 feature 6) On the YouTube page the index
  build takes 9.9 to 10.0 ms (GitHub 8.4 to 8.9 ms; the limit of ADR 0042 is
  10 ms on GitHub): the next change of the index needs a budget. (M20 step
  7b)
- Pseudo-element matching: the rules of `::before` and `::after` are still
  matched for every element (about 5 % of a GitHub style run), also when no
  rule that matches can set `content`; an index of the pseudo-element rules
  with `sets_content` would skip most of the matching. (M11 feature 4)
- `Styler::new` evaluates all `@media` lists on each targeted restyle (0.12
  ms of a 1.2 ms GitHub pass); a cache per environment would remove it. (M11
  feature 5)
- Full restyles that stay: GitHub's Tab steps (8 of 35 restyles) and two
  typing steps take a full restyle at the early check of the targeted
  restyle (adopted sheets out of date or image sources outdated) after a
  focus change (not examined); a change that restyles nearly every element
  costs 1.3 to 1.7 times a full restyle (hostile cases
  `dom-append-with-layout-1000` and `dom-deep-has-3000`; a switch to the
  full walk when the targeted walk has restyled most elements would bound
  it); stylesheet changes (BBC's CSSOM rule changes on clicks, 9 of 27
  restyles; GitHub's Tab steps) stay full restyles with a stylist rebuild
  (the selectors of the changed rules could be the dependencies of a
  targeted pass); `:defined` changes and shadow changes (an attached shadow
  root, a changed slot assignment, `slot` and slot `name` attributes) stay
  full restyles (none occur on the click steps of the fixtures); Wikipedia's
  interaction steps take a full restyle for counters 19 times (counter
  passes per scope would avoid it). (M11 feature 6)
- Custom properties copy: every element that declares a custom property
  copies its parent's whole map. 1,000 custom properties on `body` and
  50,000 declaring elements take 4.3 GiB; 10,000 go over 8 GiB. A chained or
  persistent map would fix it. Older than 7b. (M10 7b)
- Registry sharing: `Stylist::registry()` builds a new `Arc<Registry>` on
  every pass when an `@property` rule sits inside `@media`, and the equality
  of custom-property maps compares registries by pointer, so such pages get
  no sharing across passes (correct, but slower). (M11 review of feature 4)
- A page that uses `ch` or `ex` computes its styles twice at the first
  layout (a full restyle); a restyle of the elements that used the font
  would be cheaper (not needed for the targets). (M19 step 3)
- BBC performance (the budget is met, none of this is needed for it):
  incremental restyle and layout after `insertRule` (a forced flush restyles
  and lays out the whole page, 7.3 ms on 2,700 elements; style and layout
  are about 105 ms of BBC's 2.79 s); lazy compilation (M7 13f; at most the
  244 ms of the compile). About 85 % of the time is the interpreter's execution of the
  page's scripts: a profile by time, or counters per task kind, would show
  what to speed up. (M9 feature 8)

#### Layout, paint and frames

- Image bands that give the bytes of one pass (M25 step 5, ADR 0068): the general path of a large image in bands of 32 rows is
  3.5 to 4.3 times faster than one pass, but single pixels differ by one
  level (the sample positions round after a translation by the band's
  first row), so the constant `IMAGE_BANDS` is off. A band that adds the
  first row to the pattern's whole transform in an exact way (or samples
  with the row index of the full image) would allow it on.
- The voxel game in the GUI after step 8c (NVIDIA GPU): 49.7 frames per
  second at scale 1, 20.9 at scale 2; the GUI thread is busy all the time.
  Per frame at scale 2: the page's own work about 27 ms (scripts, the
  WebGL calls, the HUD canvas at device size; not split further), the
  render 19 ms. In the render (callgrind, the reproduction
  `voxel_frame_reproduction`): the bilinear WebGL canvas 207 M
  instructions (about 56 per pixel; the `f32` arithmetic gives the
  general path's bytes, so a much cheaper path needs another filter for
  scaled canvases, which changes pixels and needs a comparison with
  Chromium's filter at scale 2), the slot
  gradients 21 M (about 300 instructions per device pixel), rounded boxes
  25 M, rectangles 16 M. Under valgrind the script limits can cut a long
  setup script short, so a profile must check that it draws the right
  frame (the reproduction asserts it). (M23 step 8c)
- The owner's try of the voxel game (Wayland, 1280 x 860, a release
  `webgl` build): after the first 35 s, 21 to 41 frames per second
  (median 31; one second at 12 and one at 18), render median 8.6 ms; in
  the first 30 s of the run only 10 to 18. The
  GUI thread was busy all the time in both parts; the page's own work
  (the `pump` of the frame log) took about 80 % of it in the first 30 s
  and 70 % later, so about 50 ms per frame then against 23 ms. The log
  does not show what the page showed then; the cause in the page's work
  is not measured. (M23 maintenance)
- A Craigslist search page (M8 "Later"): its result grid creates and
  removes about 140,000 elements, and Chromium lays it out 1,119 times while
  it loads and scrolls. Layout is incremental now (ADR 0190), but the box
  tree is not (see "Layout of the changed part"); not measured. Replay of its credentialed
  API requests is missing too. Later list: GPU rasterization if needed.
- The idle YouTube watch page still costs 1.7 frames a second and 7 % of a
  core at rest (Chromium 1.8 %): not diagnosed. Candidates: the event times
  of the invisible animations (the ends of their iterations) and the page's
  own tasks. (M20 step 7c)
- The disc's radius for the rotation-out-of-view test comes from the
  corners of the subtree's bounding box at the current angle: up to 1.41
  times the true radius (and more for nested owners, whose squares fold
  in). Exact corner distances per owner during the walk would make it
  tight. A transition of `transform` keeps the reach `Clip`; a transition
  between two rotations could use the disc too. (M20 step 7c)
- `positioned_ancestor` has no memo: many absolute owners under one long
  chain of static elements walk it each time. (M20 step 7c)
- Cost of the number of background layers: no raster work budget (1,000
  full-viewport translucent layers: 14.7 s linear, 16.5 s radial in a
  screenshot); a radial gradient is shaded again at each draw (no cache of
  the rendered tile; `repeating-radial-gradient-tiny-periods` 6.2 s).
  (M19 step 3)
- The first frame after a map change in the RTS game passes the 5 s task
  limit from 1600 x 900 and stops the game (the owner kept 5 s). A terrain
  chunk is 0.65 s of interpreter (Chromium without JIT 0.33 s); a faster
  interpreter is the only cure within the rules of M19. (M19 step 4b)
- Shadow cache: a cache of whole shadow groups by their display items would
  skip the fill of the shape (3 ms of the game's 21 ms render), the layer
  allocation and the hash. It must charge the path work and the layer
  budgets of the group as a raster without the cache does. (M19 step 5b) The
  other composites of tiny-skia's blend pipeline (a layer with opacity, mask
  groups) could use an integer formula of the same kind, each pinned by an
  exhaustive test. (M19 step 5b)
- A page with more than 128 distinct filter layers in each frame keeps few
  of them (the LRU limit) and pays the hash of each layer. (M19 step 5b)
- SMIL script cost: the clock's `update()` (a new SVG by `innerHTML` in a
  shadow root and its styles) costs 2.7 ms at the 400th call and 5.7 ms at
  the 2,000th in a loop of clicks, with and without the animation elements:
  the cost grows with the number of calls (1,000 clicks 3.8 s, 100,000
  clicks about 10 minutes). Chromium's is flat. Find the growing structure
  (the removed nodes in the arena, a list of owners or records). (M17
  step 3b)
- An attribute change and a style read on a document with 10,000 SVG
  elements cost 0.33 ms each (a loop of 100,000 takes 33 s), also for an
  attribute that nothing reads (`data-x`). (M17 step 3b)
- The clock's frame is a region raster of 0.44 ms. Of it, 255 µs are four
  rings and arcs that lie inside the damage box but do not change: the
  damage is one box per changed group, not the boxes of the changed items.
  Damage per changed SVG item (the second ring's dash end, the markers)
  would save an estimated 100 to 150 µs per frame, about 1 % of a core. A
  skipped path still pays its budget estimate (`plan_path`, about 5 % of the
  raster), so that a region raster draws what a full raster draws. (M17
  step 4c)
- Canvas stroke cost: `canvas-stroke-huge-widths` takes 3.6 s (0.9 s before
  the curve cut): the arcs of a very wide ring are cut into 4,096 chords
  (also an infinite width since step 2c, which clamps the offset to
  `MAX_COORDINATE`). The visible part of such a ring is straight: a cap on
  the offset used for the cut would bring the time back. The stroke of a
  solid circle costs about 37 µs (radius 12; step 2: 25 µs); the dash
  measure is not the cause (2c). Not profiled. (M19 step 2)
- Paint-only frames, remaining layout cases: these changes still lay out: a
  row group or column group whose background appears or goes,
  `::placeholder` changes, colors of a collapsed table, SVG style changes
  that change the opacity layers, two paints, a clip path or a rotation (the
  structure check could derive `layered` again instead). Not in the paint
  table: `visibility` (hit testing and focus caches), `background-image`
  layers (image loads), `border-*-style` (collapsed borders, the native
  look). (M13 feature 4a)
- Paint-only frames, cost: `paint_change` clones the style per changed
  element (about 6 ms per 10,000 changed styles); a per-field compare would
  avoid it. The fragment walk is proportional to the tree (one binary search
  per fragment), not to the changes. `visit_box` calls `Arc::make_mut` on
  every children vector: free while the tree is unshared, a copy of every
  vector if a clone of the tree is ever kept. `BoxFragment::overflow_base`
  (20 bytes) is in every box fragment, although only scroll containers use
  it. A hover in an iframe repaints right, but no test shows that the frame
  document took the paint-only path (the counters are the top-level page's).
  (M13 feature 4a)
- Animation frames of invisible owners: a transform or filter animation
  inside a clipping ancestor that is in view gets every frame, also when the
  element is clipped out; a `visibility` animation gets frames while its box
  is in view and hidden (12 of 13 frames without a pixel change in the frame
  oracle). A tighter test needs the bounds under each keyframe. An owner
  that has a style but never paints (a closed `<details>`, `<defs>`, a shape
  outside the `<svg>` viewport, an empty `display: contents` owner) gets
  frames while an ancestor box is in view. Frame documents have no
  visibility test: an animation in a frame 3,000 px below the viewport gets
  60 frames per second. (M13 feature 3c)
- Frame budgets on videojs: two budgets of the diagnosis are missed (frame
  max 41.8 ms, budget 33; move to frame p90 61 ms, budget 50): the hero
  reveal (opacity and transform over more than half of the viewport) and
  each wheel step are full rasters. Options: a raster cache of layers (ADR
  0044 section 9) for the reveal; a viewport scroll that shifts the kept
  pixels and rasterizes the exposed band. The first paint draws the hero's
  layer while it waits at opacity 0 (GUI 33 to 51 ms; the budget excludes
  the first paint); drawing it in the next frame moves the cost there (about
  33 ms), and every frame below 33 ms needs layers drawn in tiles over
  several frames. The end of the reveal is a full static raster (24 to 27
  ms). Since M28 step 2 (ADR 0075) a wheel step moves the kept pixels, but
  on videojs most steps still draw in full: its masks, transforms and wide
  SVG paths are damage after a scroll. (M13 feature 4b, 4c; M28 step 2)
- Region frames still draw some parts in full: transform layers (layer and
  quad), the coverage of large rounded clips, masks, the blur of large
  filter layers, anti-aliased paths. videojs at the marquee and the bars
  idles at 30 % CPU (4.1 ms per frame); on github-swb a region of 19 % of
  the viewport costs nearly a full raster. Limit these to the parts, or
  cache layers. After a scroll (ADR 0075) at the top of github-swb a
  region frame of a third of the viewport costs about a full raster (5.3
  against 5.2 ms at scale 1 for the first wheel step, with empty raster
  caches in both): both compute the coverage of the two clip paths that
  the viewport cuts (their layer starts at the edge of the viewport, so
  the cached coverage does not fit the next frame; 0.8 ms each) and fill
  the whole ring of the large rounded border (1.2 ms); with the copy of
  the move, the first step takes 0.5 ms longer than a full raster, the
  next steps less. At the marquee each frame also draws the page's
  background image under the opaque card (0.4 ms), restyles (0.35 ms) and
  builds the whole display list (0.35 ms). (M13 feature 4b, 4c; M28 step
  2)
- The scroll damage on pages with a fixed layer that covers the viewport
  (BBC): the walk stops at three quarters of the viewport, but it reaches
  the fixed layer only at the end of the paint order (0.25 ms of a 9 ms
  frame at scale 1). A pass over the top-level fixed groups first (the
  bounds of their items) would stop it at once. (M28 step 2)
- WebSocket: a server that answers the opening handshake with an
  `HTTP/1.0 101` status line: swb fails the connection ("the response of
  the opening handshake has no HTTP/1.1 head"); Chromium 148 accepts it
  (measured with a small local server). RFC 6455 shows `HTTP/1.1`; a
  lenient check would match Chromium. (M28 exit)
- What a scroll of the viewport still draws anew (ADR 0075, M28 step 2):
  paths (rounded corners, SVG icons) whose `f32` coordinates cross a power
  of two between the two offsets (most of the top third of the viewport
  after a wheel step; the bottom band of a rounded border with its top
  band, a border whose sides are filled one by one when its box crosses
  one), images at scales that are not powers of two, linear
  gradients after a horizontal scroll and in the band of 256 rows at the
  top of the viewport, strokes that the raster builds in device px (dashed
  borders, the marks of controls), transforms that are not translations,
  masks and frames. Drawing all of these in bands of the page (as linear
  gradients are) would make them move, at the price of other pixels than
  now for paths and images and a large path drawn once per band. The move
  itself copies the viewport (16 MB at scale 2, about 2 ms): a ring buffer
  of rows would avoid the copy. (M28 step 2)
- Damage margins: `BorderGeometry::edge` snaps the inner edge to at least 1
  px, so a box narrower than its border widths at a fractional scale paints
  1 px outside its border box; the region cull has 2 px of slack for it. The
  +1 px margin of `merge_damage` is not pinned by a test (margin 0 passes
  every oracle). A resampled transform adds a fixed 1 px of damage; a layer
  capped at 4096 x 1024 px has fewer pixels than the device, and no test
  proves the margin covers it (a 6000 x 3400 rotated box passes). A frame
  item is damaged as a whole (its own list is not diffed); the window buffer
  is converted in full each frame (conversion 0.5 ms at 1280 x 900, 3.3 ms
  at 5120 x 1440; Wayland buffers of age 2 get full writes; skipping
  unchanged rows with softbuffer's buffer age is possible if a profile shows
  it matters). (M13 feature 4b, M11 feature 3)
- Composited layers: composited groups draw the layer's edges with another
  resampling than the static path (up to 69 levels on the edges of the hero
  box mid-reveal); Chromium has no sample of a running animation to compare
  with. A composited layer that misses in a region raster is drawn whole
  until it misses three times in a row (`--bench` hover p90 of videojs with
  JS 20.5 to 29.1 ms); more than 256 composited groups thrash the cache;
  mask layers are not cached; the frame documents' cache lives as long as
  the page; a hit does not touch the `VectorCache` entries of its SVG
  images. (M13 feature 4c)
- Transitions cost: 20,000 elements with `*{transition:color}` under an
  animated `body` color cost 92 ms per frame (17 ms without the
  transitions): carry the after-change style in the sharing cache. (M13
  feature 5)
- Style clones in animation: the animated value of each longhand clones the
  whole style once per keyframe (`cascade/animated.rs`, `value_of`), and
  `interpolate::is_interpolable` clones a style per property check (in each
  style change event with transitions); avoiding it needs an interpolation
  API that takes the computed values alone, or two scratch styles per input.
  Measure first. (M13 feature 3b)
- Raster layers (OSM): the isolating layer of the OSM tile pane still costs
  about 2 ms of the 8.8 ms frame (a 1280 x 800 layer is allocated and
  cleared in each frame; a layer buffer kept across frames would remove it);
  a blend group of one item that is not an image (a rectangle, a text run)
  could draw directly as an image does. (M12 feature 5)

#### JavaScript, DOM and bindings

- The interpreter and the collector: handler and animation frame rounds of
  100 to 170 ms, 18 collections of 85 to 117 ms (350 MB live) in the 25 s
  YouTube session; the idle CPU (3 to 6 % against Chromium's 1.1 %) is
  three animation frame callbacks of about 120 ms in 11 s. A full
  collection of the page's heap also pauses the page thread for 20 to 25 ms
  every 4.7 s while a 720p MSE video plays (100 MiB live, about 400,000
  objects, 21 MB/s of garbage from frame callbacks and resize
  observations; 4 dropped frames in 20 s). Fix with an incremental or
  generational collector, or with less garbage per frame. (M20 step 7a;
  M15 step 3c)
- DOM: `element_ids()` (SVG `use` references, layout) still scans the whole
  tree; it could use the id index. (M8 feature 3a)
- DOM: with the id index active, inserting or removing a node with an id or
  with children costs O(depth) (`is_connected`), and the parser's depth
  check is O(depth) when a script moved the open element deep. A script that
  gives ids to the nodes of a 100,000-deep chain while it builds it is
  quadratic until the 5 s task limit stops it. Cache connectedness, or cap
  the depth of script-built trees, if a page needs it. (M8 features 3a and
  6a)
- `web`, 4c2: the cost of legacy platform objects. Every property read on an
  object with named properties converts the key to a string and calls
  `is_supported_name` (also `c.length`); every indexed read calls
  `index_count`; `Object.keys(c)` is O(n²) with the default
  `is_supported_name`; a pair iterator's `next` calls `pair_at` per step.
  Live collections cache their nodes per DOM generation (`childNodes` since
  4c2, the `HTMLCollection` lists since 6a and 6b). (M8)
- `web`: the `window[name]` cache rebuilds with a tree walk at the first
  miss after each DOM change: a loop that changes the DOM and reads a
  missing global is O(n) per step (hostile case
  `window-named-lookups-after-changes-js-on`, 0.35 s for 1,000 × 50,000).
  (M8)
- `web`: any change in the arena invalidates every `childNodes` cache (one
  generation counter); a generation per parent would avoid the rebuild of
  unrelated lists. (M8)
- `web`: a dispatch wraps every node of its path in a JavaScript wrapper,
  also when no node has listeners; the wrappers then live as long as the
  document. `invoke` clones the event type's `String` for each struct of the
  path (an `Rc<str>` avoids it). (M8 5a review)
- Engine, `web`: the journal records changes in documents that nobody
  renders; a loop of 100,000 `DOMParser` calls can fill the journal
  (1,048,576 entries) and force a full walk. Do not journal changes under a
  document other than `NodeId::DOCUMENT`. (M8 feature 6b)
- `web`: a loop `while (l.length > k) l[0].remove()` over a `getElementsBy*`
  list is O(n) per step (its length needs a tree walk; 15,000 removals on
  40,000 nodes: 1.7 s); a loop `root.children[i].innerHTML = ...` walks `i`
  siblings per step, because each change drops the cache. Both need
  invalidation from the journal (or per parent). (M8 6b review)
- `js`/`web`: a native function object costs about 370 B of heap, and the
  bindings make about 2,050 (the getter and setter of each attribute, each
  operation). The `Window` members alone are about 150 KB of the 445 KB of a
  new runtime, and a page that uses the DOM creates `Node`, `Element`,
  `HTMLElement` and `Document` with hundreds more. Options: create the
  accessor functions only when a script reflects them
  (`getOwnPropertyDescriptor`), or a smaller native function object. (M8
  lazy interfaces feature)
- `engine`: `click()` takes time in proportion to the document: 200 clicks
  of detached elements while 2,000 elements are appended take 0.2 s, 1.7 s
  at 8,000 elements (same at a543e9d). (M8 lazy interfaces feature)
- Engine: `element_states(true)` processes the journal and rebuilds the form
  tables at each query whose selector reads form states, so a loop that
  changes the DOM and calls `matches(':checked')` is O(n) per call. Look at
  it with 6c. (M8 6b review)
- `web`, `element.style`: each write serializes the whole block into the
  attribute: 10,000 `setProperty` calls on one element whose block grows to
  10,000 declarations take 3.3 s (quadratic; hostile case
  `many-custom-properties-js-on`). Chromium serializes when the attribute is
  read. Do it if a page needs it. (M8 feature 7a1)
- Allocator: find why mimalloc (2 and 3) peaks at up to 2 GB in the hostile
  cases `xhr-retained-responses-js-on` and
  `xhr-handlers-of-unreferenced-requests-js-on` (60 MiB responses read on
  network threads, freed on the page thread); a fix could allow one
  allocator on all platforms, Windows with MSVC too. jemalloc adds about 35
  MiB of RSS to small pages: try fewer arenas (`narenas`) through
  `JEMALLOC_SYS_WITH_MALLOC_CONF`. The `jsbench` rows `typed: toBase64 of 16
  MiB` and `string: split into 1M one-unit pieces` are 1.4x slower with
  jemalloc (growth of large vectors; not looked at). (M8 feature 11a2, ADR
  0029)

#### Media and memory

- Memory: a page that reads a playing media element every second
  (`buffered`, `seekable`) and handles its events grows swb by 0.3 to 0.5
  MiB a minute, in steps (+9.3 MiB between minutes 10 and 29 in the GUI;
  headless the rise stops after 10 to 20 minutes). A sampler 100 times
  faster does not grow 100 times faster, so it looks like the garbage
  collector's pacing, not a leak; not measured whether the GUI run stops
  rising later. Low priority. (M16 step 4a2)
- Memory: a transient of +12.5 MiB in the glibc heap (the FFmpeg side) at
  about minute 16 of one headless run, gone the next minute; step 4a's GUI
  run had +14 MiB at minute 16 and -9 at 21. Cause not found (valgrind is
  too slow to reach minute 16; no heaptrack). Next tool: a preload shim
  that logs allocations over 4 MiB with a backtrace, on a 20-minute
  headless run. (M16 step 4a2)
- The hero's main thread (owner, 2026-12-02: the large causes do not extend
  M15). The main thread is 98 % busy while the hero plays; this causes the
  known misses of works items 8 and 9 (25 to 35 dropped frames while the
  quality menu opens and closes; the sound up to 118 ms ahead of the
  picture). Numbers and method: `docs/performance.md` "The hero's main
  thread (M15 step 7c1)", "Proposals for later". In the order of the
  saving: (1) style and layout on every page frame: the slider's `style`
  and `aria-valuenow` writes (43 a second) make a full restyle (4.0 ms) and
  a layout (1.6 ms), 24 % of the thread, because the targeted restyle gives
  up with `FullReason::Containers` when a restyled element read a query
  container (the skin's `@container media-root (...)` and `@container not
  style(...)` rules); fix: restyle such an element in the targeted pass
  when the container log holds the current sizes (ADR 0041 section 4 item
  5, ADR 0038 section 6; the oracle tests then need "the same results, no
  fewer reads"); medium, about 4 to 5 ms a present. (2) The video's draw on
  the page thread: 8 ms for a 1080p frame into 1280 x 720, 6 ms more for the
  halving of a 2160p frame; scale on the video thread to the device size of
  the box (axis-aligned box without a mask) so that paint copies 1:1;
  large, about 7 ms a video frame. (3) The overlay raster: the 19 presents
  a second without a new video frame redraw the control bar (1280 x 187 px,
  7.8 ms) because the video under it is drawn again; a layer for the video
  under the page's overlay; large, about 6 ms on those presents. (4) The
  React render of the slider and the time display in the microtask
  checkpoint of each animation frame task: 2.8 ms, 13 % of the thread;
  engine speed. (5) The raster on a thread of its own: half of the hero's
  main thread (14 ms a present); large, an ADR first. (6) Collections on
  the page thread of 20 to 24 ms (two in 12 s while the hero plays, 76 and
  106 MiB live). (M15 step 7c1)
- The 2160p peak memory (works item 10 known miss: +634 to +646 MiB above
  the page, limit 600). Bounded by constants; the parts are in
  `docs/performance.md` "The hero's main thread". Fixes to try, each small
  to medium: four decode threads above 1080p instead of eight (about 50 MB;
  check the throughput at 24 fps); move the bytes of an XHR body into its
  `ArrayBuffer` and collect after a large charge (about 128 MB, ADR 0048
  notes); a safe way to set glibc's arena options for FFmpeg's threads (the
  mappings that are likely glibc arenas hold 320 to 517 MiB at the peak).
  jemalloc's decay at 0 took 106 MiB off the peak but cost more dropped
  frames in one run; at 1000 ms it changed nothing. The heap holds an
  `XMLHttpRequest` body twice (the request's bytes and the `ArrayBuffer`
  that `response` clones): peak resident memory of the quality scenario 997
  MiB, 869 MiB with the bytes moved. The move alone makes
  `xhr-handlers-of-unreferenced-requests-js-on` end at the heap limit: no
  collection is due before a 60 MiB charge crosses the limit, and
  `Heap::check_room` does not collect. Make a large charge (above a tenth
  of the limit) request a collection, then move the bytes at the first
  read of `response`. (M15 steps 7c1, 3c)
- The switches' diagnostic excess of `hero:sync` (period plus draw time)
  was 58.9, 53.2 and 28.1 ms in three runs after M15 step 7c1, against its
  limit of 55 (step 7a's worst of three: 43.6). The limit stays; rerun
  `--suite hero-audio --runs 3 --check` on an idle machine before the limit
  changes. (M15 step 7c1)
- Media, main thread cost: the main thread is the largest CPU cost of a
  playing video: 28 to 31 % of a core for the 1080p file (the page raster
  of every frame, 8.3 to 10.4 ms for a scaled frame in 1280 x 680,
  `full=1`), 35 to 37 % for the Wikimedia file. swb needs 1.7 times (1080p)
  and 2.4 times (Wikimedia) Chromium's CPU. A raster limited to the video's
  rectangle, or a cheaper scaled blit, is the next gain. (M14
  feature 10b)
- Decode time of a real multi-megapixel AVIF photograph: not measured (no
  fixture has one). (M20 step 4a)
- Heap headroom of the YouTube page: with the comments the sampled peak is
  417 MiB against the 90 % mark of 460.8 MiB; after the interactions 21 MiB
  of headroom (peak 439 MiB). If it shrinks: the free arena slots (about
  100 MiB at the level) first; a collection at 75 % of the limit; or a
  larger limit (ADR 0028 section 16). (M20 steps 6a, 6b)

### Robustness and limits

#### Memory, node and budget limits

- A full-page screenshot at its cap of 128 Mpx (512 MiB of RGBA) peaks at
  about 1.1 GiB: the image and about as much again while the PNG is
  encoded (a 30,140 px page in a 256 CSS px wide viewport at scale 5,
  with or without filters; `backdrop-filter-many-in-long-page` at
  `hostile --zoom 5` exceeds its 1 GiB limit). Encode from the strips
  without a second full copy. Headless only: the GUI draws the window.
  (M24 step 6b)
- `hostile --zoom 0.25` and `--zoom 5`: five `inline-svg-*` cases (paint
  budget, opaque fills, separate spans, dashed thin and dashed lines) and
  once `dialog-modal-over-100000-nodes` are inactive (the limit's warning
  does not appear; the cases pass). Check that the paint budgets of
  inline SVG count device pixels at a scale, so that the limit acts at
  every zoom. (M24 step 6b)
- The Canvas 2D budget and its exemption are per runtime: a page with N
  frame documents multiplies the bounds by N (up to `MAX_FRAMES`, 1,000). A
  bound for the whole page would close it. (M19 step 4b)
- `style/src/font_units.rs`: the set of font families whose `ch` and `ex` a
  document used (`FontUnits.used`) is never pruned; a script that sets ever
  new `font-family` names grows it with the document (bounded by the
  script's work, not by a limit). (M19 maintenance)
- A page that really draws more than 2^28 pixels in one task gets nothing drawn and zeros from
  `getImageData` after that point (the work budget of the fix round). The
  reset of a canvas by `width` or `height` (a new bitmap, black for
  `{alpha: false}`) is not counted in the budget. A transform whose product
  overflows draws nothing in swb; Chromium's result and its
  `getTransform()` then are not measured (add a probe case). (M18
  step 2a)
- A removed, unreachable media element keeps its `MediaSource` and track
  buffers until the document goes (an attached `MediaSource` holds its element,
  ADR 0196), so a page that makes many players in a loop fills the 512 MiB
  media budget. The probe
  case `eviction-after-current-time` (nine 150 MiB buffers in one page)
  cannot run in swb for the same reason. (M15 step 3a)
- DOM: the parser can create a few nodes past the node limit (the token at
  hand finishes; at most about the list of active formatting elements). The
  public change functions are exact. (M8)
- Nodes that nothing reaches go between two tasks (ADR 0196), so a loop that
  makes more than 1,048,576 nodes in one task ends with an error; Chromium
  frees them while the loop runs. A document that `document.open()` opened and
  no script closed keeps all its nodes (its parser names open elements).
- `web`: the wrapper of a connected node stays for the document's life (ADR
  0028 section 4); the wrapper vector, the side table and the window name cache are not
  counted in `heap_size`, so the heap limit does not see them (the DOM node
  limit bounds them; the hostile wrapper case reaches 366 MiB RSS). (M8)
- Engine: a script that makes 1,048,576 inline elements needs about 2.1 GB
  for layout and paint; the node limit counts nodes, not boxes. Parser-made
  pages reach the same. (M8 feature 6a)
- Engine: a text node of 50 MB in a visible element costs 3.3 GB and 4 s in
  layout (also through the parser); in a detached element it is cheap. (M8
  feature 6b)
- Memory: inline layout of short words takes about 230 bytes per byte of
  text (1 MiB of `y z y z ...` in one block: about 250 MB, 4 MiB: 940 MB;
  hostile case `content-text-bomb-block`). (M3)
- The parse of scripts (`Runtime::compile`) has no heap check before the
  tree exists; eval code has one since M7 3e. (M6/M7)
- No-GC paths near the heap limit: the rope rebalance and other paths
  reserve with `check_room` and cannot collect, so near the limit they could
  end the script while garbage remains. Since 6a a safepoint also collects
  near the limit, which hides the case; a safepoint before the rebalance
  would remove it. (M7 6a)

#### Time limits, quadratic paths and panics

- `drawImage`'s general path (`crates/canvas/src/image.rs` `bilinear`): `ix
  + 1` overflows for a source coordinate near `i64::MAX` (a debug build
  panics, a release build wraps; the fast path saturates). Use
  `saturating_add` (lines 756 to 773 still use `+ 1`). (M19 step 4b)
- `decode.rs` `mse_info` skips the audio limits of `check_limits` on
  purpose; no hostile case has an AAC configuration with many channels.
  (M15 maintenance review)
- A panic outside `catch_unwind` in `Worker::fetch` (the reservation code)
  would leave `Loader::unsent_requests` one too high, and virtual time
  would then wait in real time until the caller's deadline. No such panic
  is known. (M15 step 6b review)
- Hostile hover cases: hover over a 10,000-deep tree or 100,000 list items
  takes 60 s and 40 s for 100 moves in base and new alike (a full layout per
  change); the cases were reduced to 3,000 and 20,000. The hover cases run 5
  to 25 % slower than the base (`hover-deep-tree-3000` 5.1 against 4.1 s);
  not examined. (M11 feature 5)
- Engine: the Craigslist page's load task needs 3.4 to 3.9 s of CPU time,
  and the task limit (`TASK_TIME_LIMIT`, `crates/web/src/runtime.rs`) is 5 s
  of wall-clock time. On a busy machine the limit stops the page's main
  script, and `compare --js craigslist-posting` drops from 0.9804 to 0.6275.
  Measure the limit in the thread's CPU time, find out why the task needs
  3.4 s, or make `compare` fail when the log has "time limit". (M8 feature
  12c)
- `web`: sequences are capped at 2^24 items; a 10^9-length array-like runs 9
  s (debug build) before the `RangeError`, and each item is recorded in the
  handle scope. A lower cap or a time charge per item would end such scripts
  sooner. (M8)
- Engine: in virtual time, `wait_until_idle` with an endless interval
  advances virtual time as fast as it can until the real time-out; `is_idle`
  lays out on each check (`is_fully_loaded`). (M8)
- `web`: `classList.add` parses the attribute at each call, so 100,000
  single-token calls on one list are quadratic (Chromium too, through the
  serialization). (M8 feature 6a)
- `web`, `dom`: quadratic paths that the 5 s task limit bounds:
  `setAttribute` with many distinct names (a linear search per call; 200,000
  names reach the limit), `isEqualNode` compares attributes in pairs,
  `substringData` finds its offset from the start of the text,
  `DocumentFragment.getElementById` walks the fragment at each call. On a
  page with a parsed form, each removal walks the removed subtree to clear
  the parser's form pointers, so a deep chain taken apart by repeated
  `remove` is quadratic. `DOMTokenList.contains` searches the tokens
  (Chromium too). (M8 6a review)
- Deeply nested `<div>`s: html5ever is quadratic (its scope checks walk the
  stack of open elements). `el.innerHTML = '<div>'.repeat(100000)` takes 13
  s in the fragment parser, the same slow path as the known hostile failure
  `nest-div-100000`; the task time limit does not stop native code. (M8
  feature 6b; M0 review)
- `web`: a native function that does long work in one call must call
  `Runtime::check_time()` after it, since the interpreter's countdown does
  not see it. 7a2 does it for `getComputedStyle` reads and 7b1 for the
  geometry and scroll bindings; check the other bindings that flush or walk
  large structures. (M8 feature 7a2)
- The scope analysis's capture map: check that a crafted script cannot drive
  it into long probe chains (it has the per-process key now). (M6/M7)
- Time charges: property reads, `in` and `[[Set]]` do not charge a step per
  prototype, and creating a closure charges no step per capture. With a 100
  ms limit, `while (true) top.missing;` on a chain of 100,000 objects ran 7
  s (building such a chain with `o.k = v` is quadratic: each set walks the
  chain for setters), and a loop that creates a closure with 60,000 captures
  ran 1.85 s past the limit. The `for`-`in` walk is charged. One step per 64
  captures is enough for closures. (M7 3a and 3e)
- Time charges of string comparisons: `strictly_equal` and `compare_values`
  charge no time for long strings, flat or rope. One comparison of two ropes
  of 2^28 units runs 0.1 to 0.5 s past the deadline. (M7 5a, older)

### Tools and tests

#### Probe tool and compare

- `osm-zagreb` (JavaScript) is not deterministic under `compare --js
  --scale`: its map tiles load or not (pixels 0.45 or 0.99 in two runs in a
  row). `github-swb` at 0.667 (pixels -0.029 page, -0.033 JavaScript) and
  `ars-technica` at 0.5 (pixels -0.023) miss the pixel target of works
  item 6 with equal geometry: not diagnosed. (M24 step 4a)
- The fixtures hold the `srcset` candidates of a 1280 CSS px window at
  scale 1. `compare --scale` and `--width-only` ask for others, which are
  missing, so their plain scores mix the zoom with missing images (the
  scale effect cancels most of it). A capture of the missing candidates per
  scale would make the scores comparable. (M24 step 1c) Since step 4b swb
  asks for Chromium's candidates at the boundary: `compare bbc --scale
  1.5` pixels 0.9347 to 0.8764 from the missing files. (M24 step 4b)
- The probe tool has no `url` key for a case: a case on a live page
  navigates from a local page with an `eval` step. (M20 step 1)
- Tests: `common/probe_rows.rs` `pixels_row` rounds the corner of an area
  half away from zero, the probe tool (Python) half to even;
  `canvas_2d.rs` rounds before the call; the helper should round as the
  tool. (M18 step 2a)
- The probe tool restores a window that a case left in fullscreen when
  Chromium refuses the next viewport size; it could check the window state
  at the start of each case instead. (M15 step 1)
- Probe: swb's full-page screenshot is as wide as the viewport; Chromium's
  covers the horizontal overflow (the probe `pixels` rows of frames wider
  than 800 px need a wide viewport in the tests). Check which is right for
  `Page::screenshot(true)`. (M14 feature 10c)
- Two probe cases of `media-frames.json` (`frames-color-untagged-bt709-content`,
  `frames-color-vp9-webm-range-tv`) have no stored answer in any test, and
  no test runs the `boxes` row of `media-states.json`
  `size-video-no-metadata`; the probe-case checks of the exit test prove
  that each other case has data, not that a test runs it. (M14
  feature 10c)
- A color probe with graded Y'CbCr patches, to find Chromium's conversion of
  BT.709 limited range (a plain FFmpeg conversion differs by up to 13
  levels in saturated colors; the other matrices and ranges by at most 3).
  (M14 feature 1)
- The probe tool's static server has no delay option, so a row of a poster
  during a slow first frame cannot be recorded; a Rust test over a slow
  link covers it. (M14 feature 7a)
- Probe tool limits: `swbtools replay` has an `--init-script` option since
  M9 feature 15a; `reference --js` writes through a symlinked `out` into the
  main tree (the briefs copy the references instead). (M9)
- `compare --js`: Chromium's index wobble of hidden frames did not reproduce
  in three runs of Ars Technica and BBC; check again on an idle machine.
  (M9)
- `reference --js` and `compare` do not record the request order;
  `ars_technica.rs` uses its own recording fetcher. (M9)
- Tests: the probe tool's CORS network has an `Options::Deny` answer that no
  case uses; add a case whose preflight is denied. (M8 maintenance review)
- `swb --eval` with JavaScript off prints an error line per expression; the
  probe contract does not say what a swb without JavaScript does. (M8)
- `web`, probe: the probe tool cannot tell `null` from `undefined` inside
  arrays, so the defaults of `ErrorEvent.error` and
  `PromiseRejectionEvent.reason` are not checked against Chromium (the HTML
  IDL has no default, so `undefined` is expected; swb's answer shows
  `null`). Add a `=== undefined` query. (M8)
- Tools: a fast failure (a 404 or a missing file) cannot be compared in the
  probe: Chromium sees it within the parse task, swb's loader is
  asynchronous. (M8 5c review)
- Tools: the probe's case server speaks HTTP/1.0. Chromium opens at most 6
  connections per host, and its resource scheduler delays async scripts and
  images in the head, so a case must space its delays. (M8 feature 5c)
- Probe cases: the cases of `web-input-real.json` cannot query the URL
  (`location`) and the selection (`getSelection`) after real input, so only
  the Rust tests check them. Add those queries (both members exist now). (M8
  feature 6d2)
- Tools, `compare --full-page`: the covering box of a region is only
  geometry, so it can name a box that is not drawn (the closed `details`
  menu on BBC). Chromium waits a fixed 200 ms after each `--click`; pages
  with timers are not covered. (M5)
- Tools: the Ars full-page score varies between 0.9558 and 0.9966 for
  byte-identical swb output, because Chromium's card placeholder images
  differ between runs. Find out why (it can be the cause of the avatar item
  above). (M5)

#### Replay, capture and fixtures

- The JS-off fixture `youtube-watch` holds four pages of the hidden sign-in
  frame (3.5 MB of its 14 MB); the boxes probably do not change without the
  three pages before the last (not tried). (M20 step 1)
- `RecordingFetcher` and `ExtendingFetcher` still record the plain body
  hash, without `request_body_ignore`. Needed only if swb records a page
  that sends time stamps in its bodies. (M20 step 6a)
- After "description close", swb's replay loads the related list's
  continuation at once (40 lockups); Chromium's replay loads it only at the
  wheel. Cause not studied. (M20 step 6a)
- `compare --js craigslist-search` is 0.0000 geometry (missing 5,309)
  before M20 step 6a too: a fixture or replay problem to look at. (M20
  step 6a)
- The hover preview's frame is not in the record (step 4b tests the frames
  of the same file). (M20 step 6b)
- `capture --hls-all` could also fetch the URLs of a WebVTT file's cues
  (here the page loads `storyboard.jpg` itself; a page that loads it only
  on hover would miss it). The player steps (`tools/player/steps/`) use
  fixed coordinates; a step kind that gives the center of a selector would
  remove them. (M15 step 1)
- `--replay-slow` does not delay the media byte source
  (`Loader::open_media`, `<video src>` files) or CORS preflights;
  Chromium's replay tool delays every request. Add a delay before the first
  read of a `MediaResource` if a target needs a slow file player. A late
  completion counts its delay from its arrival at the page, not from the
  start of the request (the same page time in virtual time). The slow
  replay's parsers differ in what they count: the Python tool counts only
  the requests that are in the fixture, swb every request that the page
  starts (equal for the hero's rules). (M15 step 6b)
- `swbtools capture` cannot record media (large bodies, `Range` answers);
  the real files were downloaded by hand. (M14 feature 1)
- Capture of hover prefetch: Astro prefetches links on hover and focus; a
  page that does this needs step groups for a complete fixture. (M13 feature
  1)
- Replay with animations: with `replay --animations on`, the record after
  the load falls in the middle of the hero reveal, at a time that depends on
  the run; `tools/videojs_records.py` drops it. A record option that waits
  for the page's animations to settle would keep it. (M13 feature 6)
- `just capture` does not quote its URL argument: a URL with `&` breaks in
  the shell. (M12 feature 1)
- Replay cache headers: served responses have no cache headers, so a page
  fetches a URL again on every visit; in a live capture this cost requests
  (`reuse_get` serves a repeated `GET` from its first response). (M12
  feature 1)
- Capture limits: the Overpass service answers a repeated query within a
  minute with 429; a step file must not repeat a query. (M12 feature 1)
- Chromium replay race: the layer-panel thumbnails of the OSM page race with
  the zoom animation in Chromium's replay (5 tiles of group 28 are missing).
  (M12 feature 1)
- `.gitignore`: `/fixtures/js/` does not match a symbolic link, so a
  worktree with `fixtures/js` linked lists it in `git status`. (M12 feature
  1)
- `js-survey` prints the 15 most used members only; the full list is in
  `out/js-survey/NAME/survey.json`. (M12 feature 1)
- Fixture readers: `natural_cmp` (Rust) and `natural_key` (Python) treat
  `01` and `1` as equal, so the replay-pattern fallback picks between two
  such URLs by map order (Rust) or file order (Python). When a URL matches
  several replay patterns, Rust uses only the first pattern and Python tries
  the next one when the first has no entries. No test checks that the two
  readers choose the same entry from one shared manifest. (M12 feature 1)
- `fixtures/pages/osm-zagreb` keeps the site's anonymous `csrf-token` meta
  value (useless without the session cookie, which the fixture does not
  store). (M12 feature 1)
- `frame_oracle` needs `fixtures/js`, which is not committed; without it
  only the JS-off pages are tested. (M11 feature 2)
- Tools: in `swbtools replay`, a click by the selector `#searchInput` fails
  in Playwright after Escape closed Wikipedia's typeahead (the locator finds
  no clickable element); the test clicks a point. Chromium requests `mmv`
  and an analytics POST in some replay runs; swb never does (no record
  depends on it). The `replay` output is one value per line (`--pixels-out`
  also writes the points that a group does not check): the Wikipedia data
  files are 1,766 and 7,140 lines; one line per point and compact rectangles
  would cut them. (M8 feature 12d)
- Fixtures: the wikipedia-web-browser fixture (pushed before the
  substitution rule) holds Wikimedia images under several free licenses
  without a list of their authors and licenses; list them in
  `THIRD_PARTY_NOTICES.md` or run `just substitute` on the fixture. (M4)
- Replay and capture, noise rules: a replay rule that answers the PostHog
  requests of videojs.org (`POST /ph/i/v0/e/`, with retries at changing
  URLs; the fixture lacks them, Chromium sends none because PostHog drops
  headless Chromium as a bot) and the Matomo requests of the OSM page
  (`matomo.php`, 10 per replay, time-based URLs; always missing, console
  errors in both browsers) with 204 would remove the noise in swb's log. The
  exit test of videojs.org lists "PostHog requests that the fixture lacks"
  as a departure: Chromium's page logs PostHog's warning that it drops
  events of a bot; swb's user agent does not look like one, so swb's page
  logs no warning and sends the requests. (M13 feature 1, feature 6; M12
  feature 1) In the M15 step 1 fixtures swb sends two `POST`s to PostHog
  that the videojs fixtures lack; the same rule would remove the two
  warnings (no effect on the page).

#### Automation API and virtual time

- The `click` step of `swb_automation` scrolls the element to the center;
  Playwright's click scrolls less (1504 px against swb's 2044 px for
  "description close"). The test skips the document height and the column
  heights there. (M20 step 6b) The probe runner clicks the center of the
  bounding box; Playwright's `page.click` clicks the first non-empty client
  rectangle (they differ only for wrapped inline elements; M8 feature 12a).
  The click step of `run_steps` does not check what is under the pointer;
  Playwright waits until an overlay (a toast) is gone, so steps that click
  through overlays differ (M8 feature 11c2).
- Five probe cases of the workers do not run in virtual time (`BUSY_WAITS`
  in `crates/engine/tests/workers.rs`): they wait in a loop that reads the
  clock, which takes a minute in all. They are the cases with the most
  messages between a page and a worker that both run. Cases with shorter
  waits would close the gap. (M22 step 3.4)
- The step model is cheap for long straight code: a step of the challenge
  page's hash takes 430 ns and counts as 5 ns of page time, so one second
  of page time takes 170 s with two workers. `swb compare --js` of that
  fixture needs a short settle time, or an answer for `pass-challenge` in
  the fixture. (M22 step 3.4)
- Virtual time: the time per countdown step is a model (ADR 0028 section 7);
  a page that loads too slowly or too fast in `compare --js` may need
  another scale. The long-task budget still counts real time, also in
  virtual time. `compare --js senko-rts` depends on the random map (pixels
  0.75 to 0.998, once geometry 0.72, with one binary): a fixed seed for the
  comparison would make it a measure; look at the game's timers. (M19
  step 4a; M20 step 5)
- Automation: `input.keyDown` of a key that is already held sends `keydown`
  without `repeat` (Playwright sets it). (M18 step 5)
- `xinput.key_event` has no test that the release is sent when the press
  path fails (it needs a fake X display). (M18 maintenance)
- `Page::evaluate` serializes a promise's value when the page loop sees it
  settled, after tasks that came later (Playwright serializes at the
  settlement), so a probe row that logs events into an array that the
  result holds can show later events (`end-of-stream`). (M15 step 3a)
- Automation: a failing step ends the run, so a later group cannot run
  (`--skip` is the work-around). (M12 feature 1)
- `automation`: the Rust `Client` and the Python `automation.py` have no
  helper for `page.waitForIdle`; `compare --click` with JavaScript could use
  it after the clicks. (M8)
- `web`: `ScriptRuntime::evaluate` (used by the `web` tests) sleeps in real
  time when its clock is real; the engine has its own loop. (M8)
- Automation: events (`page.loaded`, `page.navigated`); cancel a pending
  `page.waitForLoad` when its client disconnects. (M1)
- `Page::pump` stops its tasks after 16 ms of real time also in virtual
  time. On a page without workers the place of a frame or of a completion
  among many due tasks then depends on the machine. A budget in page time,
  as for pages with workers, would end that (`PUMP_BUDGET`,
  `page/script.rs`). It can be the cause of the two orders of
  `ars-technica` and of the differences of `senko-rts` under load.
  (M22 step 3.4)
- Virtual time: the first animation frame is due at page time 0 and the
  waits for `load` run no frames, so a request that a `load` handler starts
  races with that frame (thread timing; the `DEPARTURES` row of
  `network_frames.rs`; ADR 0028 "Clocks"). Hold the requests that the `load`
  handler starts too. The frame after an input event runs on the 60 Hz grid,
  up to 16.7 ms after the input; Chromium runs one right after it (only rAF
  time stamps show it). When all requests of the input events have
  completed, virtual time can jump one frame while other requests are in
  flight. (M12 feature 3)
- Pending fetches and idle: `is_idle` does not count pending `fetch()`
  calls, so `wait_until_idle` can return while one runs; `fetch()` calls
  past the six-per-host limit start from completion handlers, so their order
  of completion depends on thread timing. (M12 feature 3)

#### Exit tests and score ratchets

- The fixture oracle `dom_restyle_matches_on_attribute_only_compounds`
  reaches the paths of changes after a removal, but other rules of its page
  mask their bugs (40 seeds did not fail with either path off); the unit
  test and the engine test catch them. A page with one rule per shape would
  make the oracle sharper. (M20 step 7b)
- Not tested: rotating elements in SVG and in frame documents (a frame
  document has no visibility test), and the options of `element.animate`
  (`composite`, `iterationComposite`). `animation-composition` and
  `transform-box` are parsed but not used by layout or paint; when they
  are, the rotation reach must check them (an `add` over a base that is not
  a rotation). (M20 step 7c)
- The JS-off pixel test of the YouTube page (`fixture_scores.rs`) has a
  margin of 75 pixels of 1,024,000 (5,045 differ, 5,120 allowed, the 0.995
  of item 5): a font or paint change can fail it; check the change before
  the bound. (M20 step 8)
- The exit guards check that a named test exists, not what it asserts;
  `avif.rs` `every_file_matches_chromium` accepts 36 checked files of 41
  that match, so up to 5 could start to depart without a failure. (M20
  step 8)
- No test stores Chromium's answers for `flex-whitespace.json`,
  `webkit-line-clamp.json`, `inline-block-baseline-scroll-child.json`,
  `avif-selection.json` and the 26 cases of `animated-behavior.json` (the
  tool compares them; the layout tests and unit tests cover them);
  `object-fit-scaled` has no scaled-frame test. (M20 step 8)
- The boxes inside the consent dialog and its pixels are compared by
  `compare --js` only. (M20 step 8)
- The trace `rts-play` clicks on ground that depends on the random map; a
  seed in the URL would make it exact. The frame rate at scale 2 is not
  measured. The game's own selection by double click and Shift+click was
  not checked on a unit in the window. `rts_game.rs` retries a case that
  reached a script limit (3 times at most, as `race_game.rs`; load-sensitive
  like it), and the `page` reasons of its `DEPARTURES` come from the
  largest points, not from every row. (M19 step 5, step 4a)
- Five entries of the M17 step 1 hostile list have no hostile case (a
  hidden `svg` with 10,000 animations, dashes animated to NaN,
  `stroke-dashoffset` 1e308, `endEvent` listeners, an animated `href` in a
  `use` cycle; unit tests cover parts), nor does `animateTransform` on the
  root `svg`; the cases of SVG replacement and theme clicks run 25,000 and
  1,000 times, not 100,000 (the cost of `update()` grows with the calls,
  see perf). Chromium's console on the clock was never recorded;
  `clock_frames.rs` checks swb's console only. (M17 step 4b)
- `fixtures/scores.json` (the JS-off ratchet) is 0.0001 below the M15-end
  scores for 4 targets (`just update-scores` raises it); the rise of
  ars-technica's JS-on pixels (0.9980 to 0.9990) is not explained. (M16
  step 4b)
- `m16_exit.rs` `answers()` changes every `NaN` and `Infinity` in the
  answers file to `null`, also inside a string (no case has one now).
  `procfs.status_kib` gives 0 for a process that has gone, so
  `procsample.snapshot` reports `rss_mib` 0.0 for it, a false low point (no
  result has one today: the caller skips it). (M16 maintenance review)
- The playhead at a quality-menu click in Chromium varies by up to 4 s
  between runs; `swb_run.py --extras` aligns swb's clicks to the first run
  with waits (`GROUP_EXTRAS` in `tools/player/swb_run.py` holds waits
  derived by hand). A step kind that waits for a playhead would remove the
  numbers. (M15 steps 3c, 6b)
- The real-time quality scenario (where the feed stall showed) is not a
  checked test (timing-dependent, 60 s). The feed unit test covers the
  rule; three runs of `swb_run.py run quality --real` are the manual check.
  (M15 step 3c)
- The reducers of the hero tests (`group_records`, `attribute_changes`,
  `without_id`, `media_calls`, `moments`; one copy each in
  `crates/automation/tests/common/player.rs`) repeat `player_groups` of
  `tools/player/plog.py`. They agree today; a change in one is silent in
  the other. A test that runs both on one small record and compares them
  with one expected file would show it. Python's `round` rounds half to
  even, Rust's `(x * k).round() / k` half away from zero, so a playhead can
  differ in the last digit (up to 0.01 s). (M15 step 6a review, maintenance
  review)
- The test of the hero's time display checks the texts by a rule (the whole
  seconds of the playhead at the last `timeupdate`, 0.26 s tolerance) that
  holds in Chromium's 22 rows, not against Chromium's texts in the same
  state; an exact test needs Chromium's media clock in the runs. The first
  view's pixels are checked only by `compare --js videojs-player` (0.9987);
  a pixel point test of the first frame, as in M13, would pin it in the
  tests. (M15 step 7b2)
- The probe guard of `m15_exit.rs` counts a case of a file run by name when
  its quoted name is anywhere in the test source (a comment counts), and
  cannot see a skip in a test that runs every case in its own loop
  (`fullscreen-controls`, `player-focus`). (M15 step 7b2 review)
- The "media" entries of `videojs-departures.json`: the M13 sequences run
  on the old fixture `fixtures/js/videojs` with media off, so the video
  keeps its default size and the slider and the preview differ. Re-record
  the sequences on `fixtures/js/videojs-player` with media on. (M15
  step 6b)
- Exit test coverage of the player: the exit test has no focus groups for
  the mute button and the volume thumb (the volume popup opens after a delay
  that varies between Chromium runs), the seek thumb and the time toggle
  (not focusable without media in swb), picture-in-picture and fullscreen
  (no such buttons without media). M15's exit test can add them (check
  whether it did). (M13 feature 6)
- Exit test records of OSM: `osm_zagreb_records.py records` runs the three
  Chromium runs one after the other (about 6 min each); the records have few
  rectangles of the pagination and of `dt` and `dd` on the object pages.
  (M12 feature 4)
- BBC hover grid with JavaScript on: only 1 of 240 steps of the `--bench`
  hover grid changes the hover state (65 with JavaScript off). Not examined;
  the consent dialog covers the page in the JS fixture, which may be the
  reason. (M11 feature 1)
- Reach tests of the style invalidation: the fixture oracles pass when the
  reach of the next-sibling combinator or of `:has()` anchors is wrong (only
  the unit table of `reach.rs` catches it). A generated page with rules of
  each shape catches three reach mutations of the review, but not the
  removal bug that the review of feature 6 found (old keys lost across
  drains), because its rules without keys restyle the siblings at every
  removal anyway. Small generated pages with one rule each would test the
  keyed paths alone. (M20 step 7b added unit tests with one rule per case.)
  (M11 feature 5 review)

#### Performance and GUI measurement tools

- The script heap is not in the GUI's frame log (a field of the `thread`
  line would show it in `gui-latency`). The YouTube fixture has `next`
  entries for a viewport of 800 px only; GUI runs at another height need a
  capture at that size. (M20 step 7a)
- `animation-cpu` (Chromium at rest) takes no window size; the swb runs
  were at 1280 x 900. (M20 step 7c)
- `gui-latency` takes the window size from `--window`, not from the
  trace, and its first full frame assumes a toolbar of 40 device pixels:
  at scale 2 (`WINIT_X11_SCALE_FACTOR=2`) it finds none. (M23 step 8b)
- `procsample` `_tree_process_cpu` keys the processes of Chromium's tree by
  PID, so a PID reused during a run merges two processes. The probe tool,
  `layout_refs`, `measure`, `linebreaks` and `font_sizes` start Chromium
  without the offline switches (they load local files or the probe's
  loopback server; a probe case may use another host name on purpose).
  (M16 step 3c)
- Tools: the numbers of `swbtools media-gui` are 8 to 17 % higher with
  another process at 10 % of a core (the second run set of 10b). The limits
  are 26 to 31 % above the worst quiet run, so a regression below about
  30 % passes `--check`. (M14 feature 10b)
- Tools: the runs with sound have no marks (the automation server keeps swb
  silent), so no start or seek times with sound, and the page's state is
  not checked; a debug-only way for the page to hand its marks to the tool
  (for example the `console` log at the debug level) would close it. The
  link watcher of `--audio pw-private` runs `pw-link` 20 times a second for
  10 s at the start of each run (30 % of a core of the tool in that time),
  which loads the machine a little. (M14 feature 10b)
- `swbtools gui-latency`: no screenshot during a trace; 8 to 10 of the 11
  wheel notches of `osm-map` request no frame at once (Leaflet's own
  debounce) (M12 feature 1). The trace starts after `waitForLoad` and a
  fixed settle time, not at the page's first frame; the GUI has no virtual
  time, so the timers of JS fixtures run in real time and their phase
  differs from run to run (M11 feature 1). No trace has frames for the
  toolbar or the status bubble alone (links whose hover changes no page
  pixel) (M11 feature 3). GitHub's header menus open on hover, so a click
  trace on them depends on timing (`github-clicks` does not use them) (M11
  feature 6). The `--json` output has summaries per kind only; the times of
  each event would make the analysis of the slow events a tool run (M11
  feature 7).
- `callgrind` spread: with `--bench 3` the callgrind counts of Ars Technica
  and Craigslist spread widely from run to run at the same commit
  (Craigslist 2.2 to 3.8 G, feature 12b1). Cause not found. Hacker News
  repeats within 0.1 %. Also: the wall times of swb runs fall on a grid of
  about 50 ms (cause not known), so the load-time runs cannot show a smaller
  change (feature 10a). (M9)
- Tools: `snapshot` has no `--js` option (feature 3b used a copy of the
  script). The `parse` stage of `--bench` is bimodal on small pages
  (senko-net 0.06 or 0.09 ms). (M8)
- `jsbench`: the best of 5 runs depends on where collections fall (the real
  source size in 4a made `toLowerCase` +17 % and a regexp row +15 %). A
  collection before each timed run, or the median, would make such rows
  stable. (M8)
- `swbtools perf` does not catch a swb timeout. (M1 maintenance review; the
  `swb --test-fonts` panic is gone with the option)

#### Media tests, CI and dependencies

- hls.js with an encrypted stream now takes the `crypto.subtle` path. No
  fixture covers it (videojs makes no call). (M22 step 4)
- `cargo deny check advisories` (not in `just check`) fails on old findings
  (`rustix`, `serde_json`, `url`, `ttf-parser`) and now also lists `paste`,
  an unmaintained procedural macro of `re_rav1d` (RUSTSEC-2024-0436). (M20
  step 4a)
- Test streams: none has `styp`, `sidx` or `emsg` boxes (Mux's segments
  have none), and the first frame is at 0.08 s (no edit list; a variant at
  0 needs negative composition offsets). Add them if a target needs it. The
  quota probe stream (12.7 MB) is made on request into `out/media-local/`,
  not committed. (M15 step 1)
- `tools/media/generate.py` `entries()` is 360 lines; split it per family
  of files when it next changes (check that the generated set is
  byte-equal). `tools/swbtools/media_gui.py` (1,309 lines): move the
  budgets and checks to `media_budgets.py` when it grows. The `lie-range`
  and `lie-total` rules are written twice (the hostile runner's server and
  the probe server): change both together. (M14 maintenance)
- No test file reaches the path where a demuxer error ends the stream
  (`End::Early` of `tests/files.rs`, which no row expects), and no file has
  an external data reference (a MOV), so the refusal of `io_open` is
  checked only through its callback (`Demuxer::refuses_second_resource`,
  `media-ffi` `tests/boundary.rs`). (M14 feature 3)
- CI: the job `check-media` had not run on GitHub before the commit of M14
  feature 3 (the cache key, the packages, the download and the signature
  check on the runner). Check that it has run since. (M14 feature 3)
- `crates/media/tests/net.rs` does not run under `just media-asan`: with
  `swb-net` linked, `libc` comes before the sanitizer runtime in
  `DT_NEEDED` and the runtime crashes at start. The link order in the build
  script of `swb-media-ffi` would fix it. (M14 feature 4)
- The rule that a reopening after a lost connection keeps counting the
  discarded bytes of its seek (`retried` in `net/src/media/job.rs`) has no
  test; nor has the order of the checks in `Fetch::pending` (a window of
  microseconds). (M14 feature 6a)

#### Unit tests and test262

- `web`, tests: no `sequence<object>`, `sequence` of callbacks, record of
  objects, callback-typed dictionary member, or `Promise` followed by more
  arguments in `test.idl`. (M8)
- The test262 runner recognizes "not supported yet" (module code,
  `import()`, `import.meta`) by the message text of the script error; make
  it a structured field of the compile error. (M6/M7)
- test262 groups `expressions/comma` and `expressions/concatenation` meet
  the rule for `dir` lines and are not in the subset. (M6/M7)
- Tests: `cargo test --release -p swb-layout --test deep_nesting` overflows
  the 2 MiB stack in `grids_nested_in_flex_containers` (also on d8c1a78; the
  debug build of `just test` passes). The browser lays out on the main
  thread (8 MiB) and the hostile case `grid-flex-nesting` passes, but the
  test's 2 MiB claim does not hold for release builds. (M5) Still so at
  d0728222, before and after the changes of M24 step 4a. (M24 step 4a)

- Tests: in the engine test harness (virtual time, no frames) the `ready` of
  one animation can settle after the `finished` of another made in the same
  task; the swb binary gives `ready 0, finished 300`. `script_animations.rs`
  sorts its log. Find why the order differs. (M28 step 3a)

### Flaky tests

- Load-sensitive tests (CLAUDE.md names this item). Tests that failed once
  or a few times under load and passed alone. A new failure of a test in the
  "fixed" list is real until shown otherwise. (M6 to M22)
  - Fixed in M22 step 3.5: `script_location.rs`
    `at_most_sixty_four_traversals_wait_and_reloads_are_one` (the test
    counted requests that the next navigation may cancel: 4 document
    requests where it allows 3; it was the most frequent load-sensitive
    failure, 44 % of runs failed before, 200 of 200 pass now); the browser's
    5 s task limit in tests that compare values (`AgentLimits::for_tests`,
    `ScriptLimits`, `STRESS_TIME`; `range.rs` `probe_cases`,
    `craigslist_posting.rs`, `race_frames.rs`, `race_game.rs` pass beside a
    busy Chrome); `css_transitions.rs` `transition_probe_rows` (the
    animation tests run in virtual time). `videojs_player.rs`
    `the_settings_menu_and_the_mute_button_give_chromiums_states` was a real
    bug, fixed in M15 step 7b2.
  - Still open for all tests below: real-time waits in tests and completions
    in the order of the network threads.
  - `swb-net` `media::tests::a_failed_resource_still_serves_its_cache`
    (found with ADR 0181): on the Mac 9 of 120 runs alone and 1 of 12 runs
    of the whole crate fail before the changes of that ADR, 4 of 60 and 3
    of 12 after them. The test expects exactly the 3 whole
    blocks; the reader can also get the bytes of the block that did not
    complete, before the retry drops them (the same race that
    `a_server_that_always_closes_early_fails_the_resource` allows for).
    It failed once more in the final check of the merged code of ADR
    0181 (the whole crate) and passed alone 3 of 3.
  - `swb-engine` `webgl.rs`
    `a_small_read_into_a_large_view_writes_only_its_pixel` (the 5 s
    time limit of scripts; a loop over 62 MiB in a debug build): failed
    twice on the Mac when the 11 tests of the file ran together (ADR
    0181, sections 2 and 3); alone it takes 5 to 6 s of wall time and
    passes.
  - `craigslist_posting` (5 s task limit; failed once in a full parallel
    workspace run, M8 feature 12b); `test_probe_reads_pixels_in_chromium`
    (`KeyError: 'pixels'`, next to a cargo build);
    `ars_technica_works_with_javascript_on` ("grid settings: active element
    differs"; twice); `network_frames`, `osm_zagreb`, `bbc.rs` and
    `probe_net` module graph (M16 step 2c, load average about 16);
    `media_element.rs`; `rts_game.rs`.
  - Fixed on 2026-12-23 (two tests of `slow_replay.rs`,
    `aborted_stalled_requests_release_their_responses` and
    `an_abort_controller_cancels_a_late_fetch`): the page read the last
    completion before the worker counted it as sent and then waited for ever
    (`Page::late_waits_for_the_count`; 5 of 6 runs on the Mac failed), and
    the second asked for idleness before the
    answer had to be there.
  - Fixed on 2026-12-23: `frame_outdated.rs` `images_and_lazy_images_arrive_later` waits
    for the end of the load, and `media_element.rs`
    `a_missing_preload_reads_ahead_as_metadata_does` allows any read-ahead below 9 s (both
    6 of 6 at a load average of 90).
  - `script_processing.rs` `probe_cases` (`errors-inline-positions` #0, a wait of 400 ms) and
    `swb-js` `date_hostile` `long_strings_to_parse` (a time limit): once each on macOS at load
    averages of 200 to 400; both pass alone.
  - `fetch_network.rs` `an_endless_body_read_by_text_stops_at_the_budget` (the body ended early;
    macOS, once next to two builds; 3 of 3 alone).
  - `indexed_db.rs` `databases_stay_on_the_disk` ("did not settle in time"; twice, macOS, all
    test binaries at once; 3 of 3 and 1 of 1 alone).
  - `media_live.rs` `a_seek_before_the_cached_start_of_a_live_stream_goes_to_the_start_of_buffered`
    (`buffered` and `seekable` are read one after the other while the demux thread moves
    both; macOS, twice under load; 27 of 28 alone).
  - `race_game.rs` and `rts_game.rs` (automation; the state after fewer frames; macOS, load
    averages of 60 to 150; both pass alone); `date_hostile` `long_strings_to_parse` at the
    same time (3 of 3 alone later).
  - `media_source.rs` `mse_buffers_match_chromium` (`buffered-audio-video-mix`, the ready state;
    once at a load average of 120, 3 of 3 alone), and
    `mse_lifecycle_matches_chromium` (`end-of-stream` #2, the ready state; once on macOS
    beside other builds, 3 of 3 alone). Counted on 2026-12-26 on macOS, alone: 86 of 100 pass
    before the merge of the end of M24 and 80 of 100 after it. `readyState` stays 1 for the
    300 ms after `endOfStream()` with an init segment only.
  - `probe_net` `module_graph_probe_cases_match_chromium` (`modulepreload-script` #0: the
    order of two `load` events; 2 of 6 pass at a load average of 90).
  - macOS, 2026-12-23, beside the builds of other agents (load averages of 50 to 400):
    `fetch_network.rs` `an_endless_body_read_by_text_stops_at_the_budget` (3 of 3 alone);
    `frames.rs` `the_deserialization_of_a_message_is_no_long_task_of_its_target` (2 of 3 alone);
    `osm_gaps_limits.rs` `thousands_of_workers_with_large_messages_stay_bounded` and
    `an_element_with_many_attributes_reads_as_nodes` (time limits; 3 of 3 alone)
    The merge of 2026-12-23 at a load average of 20 to 28: the same two, and
    `media_source` `mse_playback_matches_chromium` (`gap-tolerance #0`, `readyState` 1 for 2),
    3 of 3 alone.
  - macOS, 2026-12-23, beside three other builds: `node_iterator.rs`
    `a_million_iterators_made_and_dropped_all_work`, `range.rs`
    `many_ranges_made_and_dropped_and_many_live` and the two tests of `osm_gaps_limits.rs`
    above (the time limit of a task; twice as fast a little later, and as fast as a build
    from before the change); `probe_net` `module_graph_probe_cases_match_chromium`
    (`import-call-base-inserted` #0, the order of two loads) and `network_frames`
    (`fetch-parse` #0); these two pass alone. `network_frames` (`fetch-parse` #0: 1 frame,
    Chromium 0) failed again on 2026-12-24 in the final check of ADR 0181, beside two other
    jobs, and passed alone 3 of 3.
  - macOS, 2026-12-23, six test programs at once: `rts_game`
    `the_strategy_game_matches_chromium_but_the_departures` (16 frames instead of 20) and
    `language_hostile.rs` `locale_compare_of_long_strings` (3.6 s, limit 3 s; 1.5 s alone);
    both pass alone. A second run: `language_hostile.rs`
    `long_digit_strings_parse_in_bounded_memory_and_time` (a deadline; 3 of 3 alone) and the
    two `import-call-base` cases of `probe_net` below (1 of 3 passes at a low load).
  - macOS, 2026-12-24, the check of ADR 0180 step 3 (four test programs at once) beside the
    work of another session, load averages of 120 to 160: `media_live.rs`
    `a_seek_before_the_cached_start_of_a_live_stream_goes_to_the_start_of_buffered` (2 of 3
    alone), `probe_net` `module_graph_probe_cases_match_chromium`
    (`import-call-base-inserted` #0; 3 of 3 alone), `real_input.rs` `probe_cases` (a step
    ran before the script of its page: `flush is not defined`; 3 of 3 alone), and two tests
    of `engine/tests/webgl.rs` that were not in this list:
    `a_small_read_into_a_large_view_writes_only_its_pixel` (the time limit of a script) and
    `query_results_and_syncs_come_in_a_later_task` (its wait of 30 s; alone it takes 18 s on
    Apple's software renderer); both 3 of 3 alone.
  - macOS, 2026-12-24, the tests of images and frames beside two other builds, load averages
    of 120 to 290: `webgl.rs` `a_small_read_into_a_large_view_writes_only_its_pixel` (the time
    limit; 2 of 3 alone). (The test of a video with ranges of two origins failed there as
    well: its video could fail before its first frame was decoded. The server holds the
    second range now until the test lets it go.)
  - macOS, 2026-12-26, the check of the merge of M24 (six test programs at once) beside a
    build: `query_results_and_syncs_come_in_a_later_task` again (its wait of 30 s; 3 of 3
    alone).
  - macOS, 2026-12-26, the check of ADR 0186 (six test programs at once): `probe_net`
    `module_graph_probe_cases_match_chromium` again (3 of 3 alone). `swb-automation`
    `zoom.rs` `srcset_candidates_follow_the_zoom` read the list of requests before the
    network threads had noted them (1 of 3 failed alone); it waits for them now.
  - macOS, 2026-12-29, the check of ADR 0190 (six test programs at once): `slow_replay`
    `after_and_count_choose_the_late_requests` (two requests of one moment in the other
    order) and `date_hostile` `long_strings_to_parse` (3 of 3 alone each), `probe_net`
    `module_graph_probe_cases_match_chromium` again (2 of 3 alone).
  - macOS, 2026-12-30, the check of ADR 0191 (six test programs at once): `date_hostile`
    `long_strings_to_parse` and `webgl.rs` `query_results_and_syncs_come_in_a_later_task` again
    (3 of 3 alone each), `probe_net` `module_graph_probe_cases_match_chromium` again. Its case
    `import-call-base-inserted` fails about every second time on a quiet Mac too (alone with two others:
    7 of 15 with ADR 0191, 9 of 15 before it): it expects two files that are asked for at the same moment to
    arrive in that order, and each has its own network thread.
  - macOS, 2026-12-30, the check of ADR 0194 (six test programs at once): `real_input.rs` `probe_cases`
    again and `tab_order_follows_the_focus_navigation_scopes` (the script of the page had not run yet; 3 of 3
    alone), `probe_net` `module_graph_probe_cases_match_chromium` again (2 of 3 alone).
  - macOS, 2026-12-31, the check of ADR 0198 and ADR 0199 (six test programs at once, beside builds): `media_source`
    `mse_lifecycle_matches_chromium` again (`end-of-stream` #2) and `webgl.rs`
    `query_results_and_syncs_come_in_a_later_task` again (3 of 3 alone each), `probe_net`
    `module_graph_probe_cases_match_chromium` again (`import-call-base-inserted`, `import-call-base-cors-absolute`). And 2026-12-31, the
    check of ADR 0200: `import-call-base-cors-absolute`, `import-call-base-handler-callbacks` (2 of 3 alone). The
    check of ADR 0202, the same day: `import-call-base-inserted` (1 of 3 alone).
  - Linux, 2026-12-25, a container with 10 processors (aarch64), four test programs at once
    beside the media tests, load averages of 10 to 25: 6 of 7,426 tests failed. Five pass 3 of
    3 alone: `swb-js` `language_hostile` `locale_compare_of_long_strings`, `frames`
    `ports_sent_to_the_top_level_count_for_the_frame_that_made_them`,
    `the_deserialization_of_a_message_is_no_long_task_of_its_target` and
    `a_port_message_near_the_limit_leaves_the_top_level_running`, `swb-web` `node_iterator`
    `a_million_iterators_made_and_dropped_all_work`. The sixth is the next item. In the runs before it: `date_hostile`
    `long_strings_to_parse`, and `probe_net` `module_graph_probe_cases_match_chromium`
    (`import-call-base-inserted`; 2 of 3 fail alone, in the original's code too).
  - `gpu_process_flag.rs` `a_default_build_has_no_gpu_process` (Linux, 1 of 3 alone, in the original's code too): the
    process without WebGL can end before the browser sends its `Hello`. Then the error is
    "Broken pipe" and does not name the feature `webgl`. `handshake` in
    `gpu-ipc/src/host/process.rs` can give the same cause in both cases.
  - macOS, 2026-12-24, the tests of ADR 0183 section 3 beside two other builds:
    `engine/tests/webgl.rs` `a_small_read_into_a_large_view_writes_only_its_pixel` again
    (the time limit of a script; 1 of 2 alone, in 4.9 s of the 5 s).
  - macOS, 2026-12-24, the check of ADR 0183 (all engine tests, four programs at a time,
    beside other builds with a load average of 300 to 460): 5 of 2,009 tests failed.
    `a_small_read_into_a_large_view_writes_only_its_pixel` again, 0 of 3 alone at that
    load and 3 of 3 alone at a load average of 110, in 4.56 s each: its loop over 65
    million bytes takes 4.5 to 4.9 s of the 5 s for a script, so it fails whenever the
    machine is busier; the test needs a smaller view or a count in native code.
    `probe_net.rs` `module_graph_probe_cases_match_chromium`
    (`import-call-base-cors-absolute`; 1 of 3 alone). `webgl_chrome_mac.rs`
    `a_video_with_ranges_of_two_origins_is_not_uploaded` (2 of 3 alone) and, not in this
    list before, `media_origin.rs`
    `a_video_from_another_origin_stays_unreadable_after_a_range_of_the_pages_origin`
    (2 of 3 alone; it ends in 0.05 s with `ok` for the reads and `InvalidStateError`
    for `createImageBitmap`: the video has no frame yet at `loadeddata`, so nothing is
    drawn and nothing is read; no pixel of another origin is read, but the test cannot
    tell; the same symptom as the test before it, so probably the wait for the first
    frame in `engine/src/media/frames.rs`; not checked on the commit before ADR 0183).
    Not in this list before:
    `media_controls_timers.rs`
    `hidden_controls_make_a_playing_video_wake_the_loop_no_more_than_the_video_does`
    (50 renders with controls, 48 without, in a window of real time; 3 of 3 alone).
  - `frames` `the_long_tasks_of_frames_leave_the_top_level_running` (time limit of a task;
    once, macOS, 2026-12-23, load average about 100; 3 of 3 alone).
  - `media_frame_loop.rs` `the_frame_decision_sees_a_due_frame_without_a_poll` (macOS,
    beside four other test programs; 2 of 2 alone);
    `workers.rs` `synchronous_requests_of_128_workers_do_not_stop_the_page` (once,
    macOS, beside other test programs and a build; 3 of 3 alone);
    the `swb-net` test `a_failed_resource_still_serves_its_cache` (twice, the second time on
    2026-12-25 in the check of the merge of M23, 3 of 3 alone), macOS;
    `frames` `a_port_message_near_the_limit_leaves_the_top_level_running` (once, macOS,
    load average 25; passes alone); `frames` `the_bytes_of_waiting_events_count` (once,
    macOS, load average 50; passes alone);
    `language_hostile` `costly_number_conversions_in_loops_end_at_the_deadline` and
    `long_digit_strings_parse_in_bounded_memory_and_time`, `swb-style`
    `hostile_class_toggles_among_20000_siblings`, `media_fetch`
    `the_requests_and_states_of_a_load_match_chromium`, and `rts_game` (each once, macOS,
    load average 100; pass alone; the first again at load average 150, 3 of 3 alone).
  - `swb-js` `locale_compare_of_long_strings`, `a_million_iterators…` and `swb-web`
    `an_element_with_many_attributes…`, `many_ranges_made…` (time limits of 1 to 3 s; macOS,
    load average up to 98; they pass on a quieter machine).
  - `swb-web` `thousands_of_workers_with_large_messages…` (time limit; macOS, load average
    32) and `script_animations.rs` `the_most_animations_of_a_page` (100,010 animations in
    one task; macOS, load average 60 to 90): once each, 3 of 3 alone.
  - One run on macOS on 2026-12-24 at a load average of 200 to 400 (another build):
    `hostile_class_toggles_among_20000_siblings`, `the_bytes_of_waiting_events_count` and
    `the_most_animations_of_a_page` again, and `media_frame_loop.rs`
    `a_hidden_window_converts_no_frames` and
    `a_hidden_video_converts_no_frames_and_a_shown_one_does`; 3 of 3 alone.
  - `slow_replay.rs`
    `after_and_count_choose_the_late_requests` (two late completions of
    equal delay in the other order; M20 steps 3a and 8b; M23 step 5a3a
    while an agent built in parallel, 3 of 3 alone; M23 step 8c, 3 of 3
    alone; macOS, 2026-12-29, the check of ADR 0188, 63 of 63 alone, 38 of 40
    with 12 busy processes).
  - `frame_outdated.rs` `images_and_lazy_images_arrive_later` (real-time 50
    ms run after a lazy image; a wait for an idle page would remove the
    race).
  - `slow_replay.rs` `an_abort_controller_cancels_a_late_fetch` (empty log
    or index out of bounds; failed in M16 step 4, M19 step 2, M20 steps 4a
    and 7a, M22 steps 5.1 and 5.3, M23 step 4d; M23 step 9b in `just
    check-media`, and then once in 3 runs alone on a quiet machine; the M23
    closing commit in `just check` (`slow_replay.rs:450`), 3 of 3 alone; the
    M24 step 6 commit and the M24 maintenance in `just check`
    (`slow_replay.rs:450`), 3 of 3 alone each; M26 step 5b in a run of
    `swb-engine` beside a clippy run, 3 of 3 alone; M26 step 7 in a run of
    `swb-engine`, 2 of 3 alone; M27 step 5 in `just check` while an agent
    built, then 1 of 3 and 8 of 10 alone, and 4 of 10 at the step 4 commit
    (the base) under the same load; M28 step 2 in `just
    check-media-no-asan` while two agents built, 1 of 3 alone; M28 step 3a
    in the implementer's `cargo test -p swb-engine` under load; M28 step 7
    in a run of `swb-engine` after a release build, then 0 of 4 alone under
    `cargo test` at once and 4 of 5 and 3 of 3 a minute later; a test that
    waits for the abort's rejection instead of 30 ms of quiet would close
    it), `a_late_frame_document_ends_the_event_loop_wait_by_a_jump` (the
    assertion "no real waiting": the run took more than 4 s of real time
    for 4 s of page time; M28 step 2 in `just check-media-no-asan` while two
    agents built; 3 of 3 alone, each in 0.01 s, so the clock jumps; a bound
    on the real time under load) and
    `after_and_count_choose_the_late_requests` (two late completions of
    equal delay in the other order; M20 steps 3a and 8b; M23 step 5a3a
    while an agent built in parallel, 3 of 3 alone; M23 step 8c, 3 of 3
    alone; M25 step 1 in a run of `swb-engine` and `swb-net`, 3 of 3
    alone). `aborted_stalled_requests_release_their_responses` (the log
    stops at an early wave and the test ends after 20 s; M25 step 2 in
    `just check` and 3 of 3 alone while an agent ran tests (load 7 on 20
    cores), then 3 of 3 pass at load 4; pinned to one CPU with `taskset`
    it fails 5 of 5 at step 1 (816c3a1e) as well as with step 2, so the
    cause is older than step 2: a real-time wait of the stalled network
    threads; M26 step 1 in `just check` at load 9 while an agent built, 3
    of 3 alone; M26 step 5b in `just check` while an agent built, 3 of 3
    alone).
  - `youtube_watch.rs` `the_comments_load_and_match_chromium_through_the_scroll`
    ("description close: comments" at y 244, Chromium 298; the first
    failure of this test, in the M25 step 3b check at load 9.5 on 20 cores;
    then 13 of 13 pass: 3 alone, 3 pinned to one CPU, 3 pinned to two, 4
    runs of the whole binary; cause not found; M28 step 1 in `just check`
    while three agents built: "description close" gave `scrollY` 1734
    (Chromium 495), and the test
    `the_interactions_match_chromium_and_the_heap_stays_below_its_mark`
    failed in the same group; the binary passes 2 of 2 alone; M28 step 4
    the same two tests while two agents built ("description close":
    `scrollY` 549; "scroll to the comments": 1695, Chromium 2195), the
    binary 3 of 3 alone. It failed in 2 of the 2 full checks of M28 so
    far, and in none of the 5 of M27: if it fails in the next check too,
    measure it at 8460f381 and at 58787c54 under the same load).
  - `zoom.rs` `srcset_candidates_follow_the_zoom` (after five zoom steps
    the request of `b.png` was not in the list yet: the fetcher records a
    request on one of the two network threads, and the test reads the list
    without a wait; M28 step 1 in `just check` while three agents built, 3
    of 3 alone). Fix: wait until the request arrives, with a time limit.
  - The hostile case `pointer-lock-motion` (`moves` 1000 of the 2,500:
    the page exits and asks for the lock again at the 1,000th motion, and
    the steps send the later motions while the new lock is pending, so they
    are not motions of a lock; the case sends them without a wait for the
    lock; M26 exit in `just hostile` at load 5 to 7, 3 of 3 alone).
  - `webgl_voxel.rs` `the_voxel_page_loads_and_draws_a_frame` (`just
    check-webgl`; the first animation frame drew nothing: `passes[..2]` on
    a list of 1; the test ran 6.6 s, and its setup runs the page's tasks for
    at most 5 s of real time, `run_due_tasks`, which is the likely cause;
    M26 step 8a while an agent built and tested in parallel, 3 of 3 alone
    in 3.1 s, as on the base commit).
  - `osm_zagreb_matches_chromium_without_webgl` and
    `osm_zagreb_without_the_transport_map_matches_chromium` (the markers
    `#1` and `#2` of `.leaflet-marker-pane`, at equal y, come in the other
    order; once also one sample pixel on a marker; the first failed in 2 of
    2 runs while the `swb-engine` tests ran in parallel, 0 of 4 on an idle
    machine, once in 13 runs in the first review; M13 feature 6 review, M14
    feature 8, M16 step 3b1). Find what orders them by timing. M23 step
    5a3b (the second, with an agent's build and tests in parallel): another
    symptom, 1 of 24 tiles loaded and the map's content off place (845
    problems); 3 of 3 alone. M24 maintenance, the first in `just check`
    (markers `#1` and `#2` swapped, one sample pixel on a marker), 3 of 3
    alone. M26 maintenance, the second in `just check-media`
    (markers `#1` and `#2` swapped), 3 of 3 alone. M28 maintenance, the
    second in `just check-media` (markers `#1` and `#2` swapped), 2 of 3
    alone while another program used about 2.7 cores (load 8.7).
  - `lazy_loading.rs` `lazy_loading_probe_cases_match_chromium` (case
    `scroll-key-end`, M22 step 5.1: the cases run in parallel threads
    against a server that sleeps 30 ms or more per request).
  - `probe_net` `shadow_dom_probe_cases_match_chromium` (`walks-in-shadow` #2; macOS,
    2026-12-23, 2 of 16 times alone at load averages from 80 to 190). The reading of the
    system's certificates in `NetworkFetcher::new()` took most of the 0.2 s of the case; it
    is lazy now, and the case passes;
  - `frames` `ports_sent_to_the_top_level_count_for_the_frame_that_made_them` (fewer than
    30,000 ports in 300 turns; once at the same load, 5 of 5 alone);
  - `frames` `agents::the_budget_of_runtimes` ("no evaluation"; once, macOS, load average 180;
    3 of 3 alone);
  - `probe_net` `module_graph_probe_cases_match_chromium`
    (`import-call-base-inserted`: two module loads in the other order, a 900
    ms timer; failed in a loaded `just check-media` run, then in M14 feature
    7b, M15 step 5 (passed alone), M16 step 3a (`im` before `is`; passed
    alone) and M18 steps 2b and 4; M14 feature 4; often on macOS (four of
    four times alone in a media build during a backup, 2026-12-22; three of
    three alone on 2026-12-23, also with `import-call-base-cors-absolute`,
    where `dep.js` arrives after `load`; both cases failed in runs of older
    commits too; 2026-12-24 alone at a load average of 20, alternately: 1 of 4
    pass, and 1 of 4 with a build of c9304e56; later that day 2 of 3 alone;
    2026-12-26 at a load average of 3, alternately: 1 of 3 pass with ADR 0187, and
    1 of 3 with 6336b9da)).
  - `swb-web` `node_iterator` `a_million_iterators_made_and_dropped_all_work`, and
    `osm_gaps_limits` `thousands_of_workers_with_large_messages_stay_bounded` and
    `an_element_with_many_attributes_reads_as_nodes` (the time limit of scripts; macOS,
    2026-12-23, beside builds with a load average of 40 to 90; each 3 of 3 alone; all
    three again on 2026-12-24 in the check of ADR 0183 at a load average of 110, each 1
    of 1 alone).
  - `media_playback.rs`
    `removal_play_after_a_seek_to_the_end_autoplay_and_pause_during_a_seek_match_chromium`
    (macOS, 2026-12-23, all test binaries at once: a position of 0.5 s instead
    of 1.25 s; passes alone).
  - `swb-media` `pipeline` `seeks_show_the_frame_at_the_target` (once, macOS, during
    another build).
  - `media_frame_loop.rs` `a_video_outside_the_viewport_converts_no_frames`
    (11 frames in one second of real time instead of at least 12, beside
    other tests on macOS; 3 of 3 alone, 2026-12-22).
  - `workers.rs` `synchronous_requests_of_128_workers_do_not_stop_the_page`
    (failed once on macOS in a loaded run, then passed alone 3 of 3 times;
    again on 2026-12-24 in the check of WebGL on macOS, six test programs
    at once: "the places of the requests", 3 of 3 alone; and in the check of ADR 0186
    on 2026-12-26, beside other builds, 2 of 2 alone).
  - `media_element.rs` `a_missing_preload_reads_ahead_as_metadata_does`:
    failed once in the `just check-media-no-asan` of M16 step 3c, 2 of 20
    times alone, and 5 of 30 times on the base commit f7546af: the
    `buffered` ends of the default and the `metadata` element differ by two
    cache blocks (0.125 s) when their read-ahead races, and the test asserts
    "within one block". Fix: wait until both elements suspend, or allow two
    blocks. (M16 step 3a) M25 step 5, in `just check-media`: the two
    `metadata` elements ended at 5.06 and 6.19 s (1.1 s apart, not two
    blocks); alone 1 of 10 fails at step 4 (9a7415f8) and 3 of 10 with
    step 5, with the same values, so the wider race is older than step 5.
    A fix needs more than two blocks of tolerance, or the wait. M27
    maintenance, in `just check-media-no-asan`: the two `metadata` elements
    ended at 6.25 and 5.06 s; 3 of 3 alone.
  - `swb-net` `media::tests::a_failed_resource_still_serves_its_cache`
    (an assertion on the bytes; failed once in the M19 step 5b check, in the
    full checks of M27 step 2, M27 step 3, M27 step 5, M27 step 6 and M27
    step 7, in 3 of the 10 of M28, and 2 of 3 alone under load; fixed in the M28
    maintenance: the test waits, with a time limit, until the request has
    failed and the cache holds the three blocks; 30 of 30 alone. A failure
    of it now is real until shown otherwise).
  - `race_frames.rs` (3 of 5 tests failed in the full check of M19 step 4b:
    the race never started, `Game.screen.race` undefined; passed alone 3 of
    3; four copies at once fail the same 3 tests in about 14 s, also at
    older commits; older than M19 step 4) and `race_game.rs` (script limits;
    `real-keys-menu-letters` in M21 step 2; `real-keys-pause-and-quit` in
    the `just check-media-no-asan` of M28 step 7 while an agent built: the
    cars of the state at other places, 175 against 227; the same code
    passed in `just check` and 1 of 1 alone). Probable cause: the game's boot
    tasks of 1 to 5 s reach the 5 s task limit (not verified); a retry as in
    `race_game.rs`, or a longer time limit for the test's page, would close
    it. `race_game.rs` also takes about 6 minutes of `just check` (each case
    boots the game: 3 s of interpreter in release, more in the test
    profile); near-duplicate cases (`demo-t1`, `demo-t2`, `demo-t5`, the
    three `loading-*` cases, some `drive-*` variants) could go; it retries a
    case that reached a limit; `demo-t75-finish` and `demo-track-4` run only
    in the ignored release test. (M18 step 5)
  - `restyle_oracle.rs` (in `just check`): failed once on the GitHub JS
    fixture and passed in 52 later runs; the JS runs use real-time timers,
    so a rare failure may come back. Its message names the difference
    (`StyleMap::first_difference`). (M11 feature 5)
  - Fixed on 2026-12-23: `crates/automation/tests/focus_fixup.rs`
    `many_focus_changes_end_in_time`. Under load the time limit of 5 s stopped the loop
    between `focus()` and the hiding of the button, and then the button has the focus.
    The test hides it before it asks.
  - `crates/automation/tests/real_input.rs` `probe_cases`, case
    `javascript-link-targets`: gave `click@p` before `ran-s` once under the
    load of `just check`: the task of the `javascript:` URL of one click ran
    after the next click (passed 5 of 5 runs alone). Make the step runner
    run the queued tasks before the next input step, as Chromium does
    between real clicks. (M10 3a-3)
  - `long_digit_strings_parse_in_bounded_memory_and_time` in
    `language_hostile.rs` fails about 1 run in 6 when the whole file runs
    (its tests in parallel): a `while (true) parseInt(d)` or `parseFloat(z)`
    loop over 16M units ends 213 to 243 ms after start, against a 100 ms
    deadline plus 100 ms slack. Alone it passes. The cause is not checked
    yet (the length of one call in the dev profile under load, or the
    granularity of the step charge). The 12a review saw the same with
    `time_limit_object_keys_of_a_big_string_object` in `vm_limits.rs` (a 250
    ms bound) at a load average of 12; it passes alone and with
    `--test-threads=1`. The 13b session saw `long_strings_to_parse` in
    `date_hostile.rs` (`Date.parse('x'.repeat(100_000_000))`) reach its
    deadline while test262 ran on all CPUs. Again in the full check of M19
    step 1b (2026-12-08). The time-limit tests (`2 x deadline + 50 ms`) can
    fail on a loaded machine. M26 step 1: `costly_number_conversions_in_loops_end_at_the_deadline`
    (`while (true) Number.MIN_VALUE.toString(2)` took 77 ms) in `just check`
    at load 9 while an agent built, 3 of 3 alone. M26 step 4:
    `long_digit_strings_parse_in_bounded_memory_and_time` and
    `locale_compare_of_long_strings` (3.1 s) in `just check` at load 15 to
    17 (three agents built), 3 of 3 alone each. M26 step 5a:
    `long_strings_to_parse` (`date_hostile.rs`) in `just check` while two
    agents built, 3 of 3 alone; M28 step 3b the same (0.9 s alone; the step
    changed the collector of `swb-js`, but this test has no host that asks
    for the late phase). (M6/M7 found 2026-10-18,
    also at 788905a)
  - Script time limits in `swb-web` tests under load (M26 step 4, the full
    check at load 15 to 17 while three agents built; step 4 changed none of
    their code): `node_iterator.rs`
    `a_million_iterators_made_and_dropped_all_work` ("the time limit was
    exceeded"; 3 of 3 alone), `osm_gaps_limits.rs`
    `thousands_of_workers_with_large_messages_stay_bounded` (3 of 3 alone)
    and `an_element_with_many_attributes_reads_as_nodes` (20,000
    `setAttribute` calls and the spread of `attributes`, quadratic: 2.4 s
    for the whole test binary at load 8 against the script limit of 5 s;
    2 of 3 alone at load 10 to 15, then 3 of 3 at load 8; M28 step 8 in
    `just check` while an agent built, 3 of 3 alone in 2.4 s).
  - M27 step 2, in `just check-media-no-asan` while two agents built (the
    step changed neither test's code path): `blob_sync_probe.rs`
    `blob_scripts` (case `script-referrer`: the simulated server logged the
    `fetch()` and the `XMLHttpRequest` of one blob script in the other
    order, the order of the network threads; 3 of 3 alone with and without
    media) and `videojs_player.rs`
    `a_slow_replay_stalls_the_hero_and_shows_the_spinner` (other appends
    at 6 s of the slow replay, real-time waits; 3 of 3 alone).
  - `websocket_probe.rs` `handshakes`, case `ws-cross-origin`: the
    `close` event did not come within the case's real-time wait of 3 s
    in the full check of M27 step 4 (the step changed no socket code);
    5 of 5 alone. A longer wait in the probe case would close it.
  - Hostile cases that depend on a quiet machine (the hostile set checks the
    limits in real time): cases of 4 to 5 s are `inactive` beside another
    program with 8 or more busy cores (M22 step 3.5);
    `large-message-to-a-frame-in-a-loop-js-on` (12 messages of 200 MiB in a
    settle of 1.5 s; step 8b of M20 gave it 3 s, and
    `post-message-flood-of-the-parent-js-on` has the same 1.5 s settle and
    can fail the same way); `media-range-lie-start` (real sockets with
    virtual time; passed 13 of 13 alone); `append-focus-loop-js-on` (5.03 s
    of 5 s beside a busy Chrome); `focus-loop-js-on` (slow, 6.09 s of 6 at
    the base too); and under a load average of 45 to 52 (M20 step 4a) 12
    hostile cases with scripts (`shadow-*`, `dom-deep-has-3000`,
    `dom-append-with-layout-1000`, `canvas-*`, two frame cases) and 8 test
    binaries failed on time.
  - On the Mac, beside two other builds (2026-12-24): `webgl_voxel.rs`
    `the_voxel_page_loads_and_draws_a_frame` of `swb-web` (151 of 154
    buffers when its 5 s of real time ended; alone 3.7 s) and
    `webgl_chrome_mac.rs`
    `a_video_with_ranges_of_two_origins_is_not_uploaded` of `swb-engine`
    (`createImageBitmap` of the video: "not usable" for the 10 s that
    the test waits; it failed in 3 of 5 runs of the test program and
    passed alone 2 of 2).
  - On the Mac, beside other builds or 6 test programs at once (the merge
    of M28, 2026-12-30), each passed 3 of 3 alone: `date_hostile`
    `long_strings_to_parse`, `language_hostile`
    `costly_number_conversions_in_loops_end_at_the_deadline` and
    `locale_compare_of_long_strings`, `fetch_network`
    `an_endless_body_read_by_text_stops_at_the_budget` and
    `a_page_that_does_not_read_holds_the_sender_back`, and
    `script_animations` `the_most_animations_of_a_page` (100,010 animations
    within the 5 s of a script; 64,286 when it failed). In the full check
    of the same day only `websocket_probe.rs` `handshakes` (the `close` of
    `ws-cross-origin`; 3 of 3 alone) and `probe_net`
    `module_graph_probe_cases_match_chromium` (the order of two scripts in
    `import-call-base-inserted`; 2 of 3 alone) failed.
  - On the Mac, 6 test programs at once (the check of ADR 0192, 2026-12-30):
    `probe_net` `module_graph_probe_cases_match_chromium` again
    (`import-call-base-cors-absolute` #0; 2 of 3 alone) and `webgl.rs`
    `query_results_and_syncs_come_in_a_later_task` again (3 of 3 alone).
  - On the Mac, 6 test programs at once beside a build in another tree (the
    check of ADR 0195, 2026-12-30): `webgl.rs`
    `query_results_and_syncs_come_in_a_later_task` again.
  - On the Mac, 6 test programs at once beside builds in another tree (the check of ADR 0197, 2026-12-31): `websocket_probe.rs`
    `handshakes` (`ws-cross-origin` without its `close`), `webgl.rs` `query_results_and_syncs_come_in_a_later_task` and
    `language_hostile.rs` `locale_compare_of_long_strings` (3.04 s) again; each passed 9 of 9 alone.
  - The same in the check of ADR 0201 (2026-12-31): `query_results_and_syncs_come_in_a_later_task` again (3 of 3 alone).
  - The same in the check of ADR 0204 (2026-12-31): `query_results_and_syncs_come_in_a_later_task` and
    `locale_compare_of_long_strings` again, `indexed_db.rs` `databases_stay_on_the_disk`, `media_controls_timers.rs`
    `hidden_controls_make_a_playing_video_wake_the_loop_no_more_than_the_video_does` (each 3 of 3 alone), `date_hostile.rs`
    `long_strings_to_parse` (2 of 3 alone, the first beside a build), `voxel_game.rs`
    `the_voxel_game_matches_chromium_on_llvmpipe` (155 of 161 frames; 2 of 2 alone).
  - The same in the check of ADR 0212 (2026-12-31): `websocket_probe.rs` `handshakes` (`ws-cross-origin` without its `close`) and
    `workers.rs` `synchronous_requests_of_128_workers_do_not_stop_the_page` again (3 of 3 alone each), `probe_net`
    `module_graph_probe_cases_match_chromium` again (1 of 3 alone).
  - The hostile case `dialog-modal-over-100000-nodes` failed on its memory
    limit in the full hostile run of the M28 exit: 619 MiB over the limit of
    600 MiB. Alone it passes with 519, 523 and 543 MiB at the same commit
    (518 MiB at the M27 base). The margin alone is 57 MiB at most; cause of
    the higher value in the full run not looked for. (M28 exit)
- `compare --js` of Ars Technica varies from run to run, at the base too
  (pixels 0.9901 or 0.9891, one extra element); cause not looked for. (M9
  feature 12b2)
- `compare --js senko-rts` is bimodal: pixels about 0.75 or about 0.998
  from run to run, the geometry the same. At the final code of M27 (f8377da9)
  6 of 9 runs were low; at the M27 base 4ca064b1, measured with the base's
  binary, 4 of 6 were low; the single run of the M26 exit was high. Cause
  not looked for. Also from run to run:
  `js-super-on-and-off-road` pixels 0.9853 to 0.9858 (its known spread
  0.9852 to 0.9868, M25) and `js-ars-technica` pixels 0.9980 to 0.9990 (one
  extra element or none). (M27 exit)
- `compare --js osm-zagreb` sometimes gives an empty map under load
  (geometry 0.8082, pixels 0.4974, 23 of 25 tile images missing; otherwise
  1.0000 and 0.9982): once in step 8a (the `webgl` build of 240a8f48,
  beside a full `just check`), once in step 9a (the default build of
  a7e2ced6). Step 9c: without added load 0 of 10 runs failed; under 16
  busy processes the build of the M23 plan commit 2c206756 failed 1 of 50
  runs and the one of a7e2ced6 5 of 50 (p = 0.20), so it is older than M23
  and not WebGL code. In a failing run the map container has its full
  box, the style sheets and scripts came before the first tile, and the
  page requests only the first of the 24 tiles; no warning or script error.
  Next: log the engine's image fetches and the page's console in a failing
  run. The test `osm_zagreb` showed the same symptom under load in M23
  step 5a3b. (M23 steps 8a, 9a and 9c)
- Hostile case `canvas-stroke-curve-spans` (16 canvases of 2,100,000
  calls): 4.5 to 4.8 s alone since M19 against the 5 s script limit, so
  under load the limit stops it ("inactive", no "canvas done"): M22 step
  3.4 and M23 step 9a; 3 of 3 alone passed. (M23 step 9a)

### Code quality

#### Workers, streams and engine

- `WorkerGlobalScopeImpl` has 13 methods that only call the `Window` method
  of the same name (`crates/web/src/worker_global.rs`), because
  `workers.idl` declares the members of `WindowOrWorkerGlobalScope` a
  second time. One mixin in the IDL would remove them, but the order of the
  own properties of `Window` would change: compare it with Chromium first.
  (M22 maintenance)
- The late answers of the slow rules are kept twice, for the page
  (`crates/engine/src/page/late.rs`) and for workers
  (`crates/engine/src/workers/network.rs`). Answers due at the same time go
  by request id in the page and by arrival in a worker; one shared list
  needs one rule. (M22 maintenance)
- `fetch/consume.rs` `take_all` and `streams/body_source.rs` `fill` both
  take a part of a network body and handle its four ends, but in different
  order (the stream enqueues the bytes and fails at the next pull; `text()`
  fails at once). One step function would change the number of reads or the
  order of the error. (M22 maintenance)
- Three `match` blocks on the kind of a settlement in the streams code
  fulfil with `undefined`, not with the value, so `streams::settle_as` does
  not cover them; and the "call the page's or the native function" code of
  `streams/sink.rs` and `source.rs` is written per callback. (M22
  maintenance)
- The "not success" blocks of `fetch` and `module_of` in
  `crates/engine/src/workers/script.rs` differ only in their log text.
  (M22 maintenance)
- `anubis_flow.rs` and `engineio_polling.rs` keep their own wait helpers,
  which differ in shape from `common::until` and `common::wait_for`. (M22
  maintenance)
- Three paths still drop the "changed" result of a completion and so ask
  for no hover update: `release_media_held` (`script.rs`) and the two loops
  of the load wait (`loading.rs`). No test shows a difference yet. (M15
  step 7b2 review)

#### Style, paint and canvas

- Scroll damage (M28 step 2, nits of the review of its fix round):
  `paint/src/damage/scroll.rs` has a comment twice (near line 970);
  `Open::new` has a side effect that its name hides; `walk_lists` takes a
  tuple parameter; the unit test of `Covered` does not reach the path of
  more than 64 rectangles (`on_grid`).
- `border-image` (M28 step 6 review): it is not in the `PAINT` table of
  `style/src/paint.rs`, so a change of a border image lays out again
  (correct, only a cost); the `border` shorthand resets the four other
  longhands (slice, width, outset, repeat) of a border image with a copy of
  `RareStyle` each time (`properties/rare.rs`, `apply` returns early for the
  source only): an early return in `update` when the value equals the
  current one, for all properties, would avoid it; the test picks the
  gradient tolerance by the case name (`grad`, `exif`), a field of the probe
  case would be clearer.
- Layout transforms (M28 maintenance, review B): `layout/src/positioned.rs`
  has two transform chains, `style_transform` (f32, `Matrix`; the SVG code
  calls it) and `style_matrix` with `project` (f64, `Matrix4`, since step
  7), and two copies of the sin/cos with exact quarter turns
  (`rotate_matrix` and `exact_sin_cos` against `Matrix4::rotate` and
  `matrix4::sin_cos`; `web/src/matrix.rs` `sin_cos_degrees` is a third, with
  its own rule from the DOMMatrix measurements). Making `style_transform` a
  call of `project(&style_matrix(..))` can change the last f32 bit of 2D
  transforms: try it with `just snapshot` and keep it only if every file is
  byte equal.
- Rare properties (M28 maintenance): the exhaustive list of the rare
  variants in `properties/compute.rs` `apply` stays (it keeps the `match`
  exhaustive for the other properties); `rare::text` repeats
  `x => r.x.as_str().to_owned()` 14 times (a small helper or a macro).
- Probe tests (M28 maintenance): `css_small_features.rs`, `cascade_layers.rs`,
  `container_queries.rs`, `top_layer.rs`, `shadow_rendering.rs`,
  `backdrop_filter.rs` and `css_nesting.rs` keep their own copies of `close`
  and `check_js` (`common/probe_rows.rs` has them since the maintenance; each
  copy differs in its tolerance or its return type, `Option` against `Vec`).
- Display list (M28 maintenance): `box_contents` (109 lines) and `paint_box`
  (111) of `display_list/builder.rs` grew in M28; `builder.rs` has 1,665
  lines after the split of `planes.rs` and `background_layers.rs`.
- Scroll damage (M28 maintenance): `paint/src/damage/scroll.rs` has 1,210
  lines (the tests are in `scroll/tests.rs`); split `Shift` and `Covered`
  (lines 60 to 290) into `damage/shift.rs` when it grows. `scrolled_border`
  (111 lines) and `add_kept` (106) are long.
- The AVIF container reader (`paint/src/avif/container.rs`) and the MSE box
  reader (`media/src/mse/boxes.rs`) both read ISO BMFF box headers and walk
  child boxes. They cannot share code now: `swb-paint` does not depend on
  `swb-media`, and media is a Cargo feature. A small crate with the box
  iterator (the size 0, 1 and `largesize` rules) could serve both; it
  changes the dependency graph. (M20 maintenance)
- `style/src/invalidation/keys.rs`: `ReachMap::candidates_of_keys` copies
  each list that it finds and, in quirks mode, lowercases with an
  allocation; `candidates` does neither. (M20 maintenance)
- Not applied in the M19 maintenance (they change the output, or have no
  simple form): the five rules for the number of steps of an arc or a curve
  (`canvas/src/path.rs` three, `stroke.rs` one, the hairline one) are not
  one rule and are not described in one place; the stop fixup of linear and
  radial gradients shares only the spreading of the stops;
  `FontUnitRatios` (style) and `UnitRatios` (text) are the same struct,
  converted field by field in `layout/src/fonts.rs`; `css_ch_unit.rs`
  `style_row` is a copy of `probe_rows.rs`'s with a px tolerance; the GUI's
  pressed flags as one `[bool; 3]`. (M19 maintenance)
- Two rules for a quarter turn: `swb_canvas::Matrix::rotation` rounds sine
  and cosine below 1e-15 to 0, `swb_web::matrix::sin_cos_degrees` is exact
  at multiples of 90 degrees. Measure `rotate(Math.PI / 2)` and near values
  in Chromium with a probe case before one rule replaces the other (it can
  change values). (M18 maintenance)
- M18 maintenance, not applied (behaviour-neutral): one mapping of the
  generic font families for canvas text and layout (`canvas_2d.rs`
  `font_spec` and `layout/src/fonts.rs`: no crate can hold a shared `From`
  without a new dependency); `race_game.rs`'s pixel and box rows against
  the engine's `common/probe_rows.rs`, the frame loops of `race_frames.rs`
  and `clock_frames.rs`; `m18_exit.rs` doc comments that carry run numbers
  (they belong in the ADR and the devlog); `PIXEL_DEPARTURES` of
  `canvas_2d.rs` as (case, points); the property counts of
  `computed_style.rs`, which every new property changes. (M18
  maintenance)
- Three parsers of path data (`style/src/smil/path.rs`,
  `style/src/properties/path_data.rs`, `layout/src/svg/path.rs`) differ in
  error policy (no effect, a valid prefix draws, invalid), in number text
  and in the segment form; the SMIL one could be built on
  `svgtypes::PathParser`. Two `viewBox` parsers
  (`engine/src/document/resolved.rs` in f64, `layout/src/svg/viewport.rs`
  in f32). Optional pure moves of `style/src/smil/document.rs` and
  `values.rs` (under 1,500 lines). (M17 maintenance review)
- Damage code: `filter_layer::grow` is `Rect::outset` with margins per side,
  but adds the integer margins before the float cast (merging it could
  change a pixel); `Lists::resync_budget` may not need to be a `Cell` (check
  the borrows of `mismatch` and `span`); `paint_generation` hashes the
  `Debug` text of `View`; `media_keys`, `group_ends` and the scratch pixmap
  are per-frame work proportional to the page (0.04 to 0.34 ms measured).
  (M13 feature 4b)
- Maintenance leftovers of M13 (not done): style: one `Copy` struct for the
  six common inputs of the cascade entry points (eight `too_many_arguments`
  allows in `cascade.rs`; touches the engine's call sites);
  `animation/records.rs` (1,480 lines) into the record and the document
  table; the tuple `Styler::animations` as a struct; one helper for the
  getters of `AnimationEvent` and `TransitionEvent`
  (`web/src/events/misc.rs`); the three tests of a property name as text for
  `animation-*` and `transition-*` (`properties/text.rs`,
  `cssom/resolved/longhand.rs`). Paint and engine: `Skipped`, `Budget` and
  `FrameNesting` into `raster/budget.rs` (with accessors; ten files read
  their fields); a `load_animated` and `play_ticks` helper for
  `damage_oracle.rs` and `paint_only_fixtures.rs`; `restyle_check.rs` named
  `check_mode.rs`; `paint_generation` without `format!("{:?}")`; one
  `PageSettings` for the two bools of `gui::run` and `headless::serve`.
  Tests and tools: `--js --virtual-time --settle-ms N` is written 14 times
  in older hostile cases (`core.virtual_run` exists); the default of the
  `animations` flag differs between `swb.replay_options` (off) and the other
  tool functions (on); `reference.load_settled` for `animation_survey.py`.
  The point choice of the two exit-record scripts and `rect_differences` of
  `videojs.rs` and `osm_zagreb.rs` stay separate. (M13 maintenance reviews)
  Style entry points: `compute_styles_with_options` and `Styler::new` take 8
  parameters (`#[allow(clippy::too_many_arguments)]`); an options struct
  would remove it. (M11 review of feature 4)
- Maintenance leftovers of M11 (low value, not done): `restyle_states` is
  only `restyle_targeted` without DOM changes (kept: the callers read
  better); `finish_targeted` is 101 lines (the pass over pseudo-elements and
  ordinals could be a function); the composer's `Rasters` counters are read
  by tests only; the four fields of a pending restyle (`stale_styles`,
  `dom_changes`, `styles_full`, `kept_layout`) are reset in three places and
  could be one struct. (M11 maintenance)
- Web font sources cross from the engine to `text` as strings
  (`"local(NAME)"` is encoded and parsed back in `text/src/web.rs`); give
  the text API a typed source (M4 maintenance review).

#### Web bindings and DOM

- `web/src/dom/lists.rs`: `is_all_named`, `document_collection_has` and
  `named_by_window` hold three similar tests of element names; one table
  could serve them, after a measurement in Chromium of the elements that
  each list takes. `HTMLAllCollectionImpl` repeats the bodies of
  `index_count`, `has_index` and `indexed_getter` of `HTMLCollectionImpl`
  (six one-line bodies). (M20 maintenance)
- `webidl`: the checks accept duplicate enum values, unions of
  indistinguishable members, overloads such as `f(any)` with `f(long)`, a
  repeated `stringifier;` and `1e999`; nesting of about 1,000 levels
  overflows the stack. The IDL files are ours, so these are checks against
  our own mistakes. (M8)
- `web` uses `Runtime::heap_mut` in three places, and its `keep` helper
  repeats `Runtime::keep`. The generated code has long one-line statements;
  `freshness.rs` repeats the stale-file logic of `main.rs`. (M8)
- `webidl`: unions in the web set give two clippy lints in generated code
  (`collapsible_if`, `explicit_auto_deref`); `types.rs` allows them instead
  of the emitter avoiding them. (M8)
- `webidl`: the generator puts a stringifier's `toString` after the
  operations, sorted by ASCII; this matches the one interface measured
  (`DOMTokenList`). Check the next one. (M8 feature 6a)
- One rule for the access of a document to cookies and storage:
  `crates/web/src/cookie.rs`, `storage.rs` and `domain.rs` decide it
  apart. One helper for the checks of a node from another document in
  `crates/web/src/dom/tree_ops.rs`. One error page for the top level and
  frames (the pixels would change). (M9 maintenance)
- Split `tools/swbtools/hostile_cases/dom.py` (1,558 lines);
  `node_iterator::AwayPointers` as a `Place`; one brand-check helper
  that returns a `VmError` for the other 20 copies. (M10 maintenance)

#### Media

- M16 maintenance review, not applied: `crates/net/src/media/tests.rs`
  (1,942 lines) could split into helpers, ranges, live, lost, replay and
  lying servers (test code only). `route.rs` `ReplayRoute::parse` has its
  own loopback test; `site::is_secure` would do, but it also accepts
  `localhost.` (new behaviour). Long functions with clear steps:
  `Shared::check_progress` (105 lines), `Job::work` (113),
  `Element::step_element` (106). `tools/swbtools/media_cpu.py` reads
  `VmRSS` by hand and its `cpu_seconds` repeats `live_cpu.process_table`,
  and `media_gui.snapshot` is a second process sampler beside `procsample`;
  they differ in their keys and in what they do when a process has gone.
  Four `reply` helpers in the engine tests (`live_site.rs`,
  `media_site.rs`, `engineio_polling.rs`, `probe_net.rs`). (M16
  maintenance review)
- `SourceBufferCore::process_frame` and the engine's `mse_buffer_command`
  are long, and `engine/src/media/source.rs` (1,360 lines) could split into
  records, commands and tasks; the parser copies each frame's bytes twice
  (into `ParsedFrame::data`, then into `FrameBytes`). Look at the second
  copy if the packet feed shows it in profiles. (M15 step 3a review)
- `crates/web/src/host.rs` (about 2,100 lines) could move M15's plain types
  (about 300 lines) to `host/` submodules; `mse/buffer.rs` `process_frame`
  and `feed.rs` `fill` (about 120 lines each) could split into steps (low
  value). (M15 maintenance review)
- Media FFI: the C side still fills fields that no Rust code reads
  (`profile`, `level`, the sample format, the packet's DTS, the frame's
  alpha flag and pixel format name, `color_space_raw`); the Rust wrappers
  dropped them. Remove them from `ffmpeg.h`, `ffmpeg.c` and `sys.rs`
  together, with the sanitizers, at the next C change (keep the alpha flag
  if the alpha work of the video-with-alpha item starts first). (M14
  maintenance)
- The test-only API of `swb-media` (`MediaFile` and `file.rs`, the memory
  and file sources, the captured audio, the diagnostics counters) stays: it
  is the in-order reference decode and the tests' window into the
  pipeline. `tests/pipeline_bench.rs` (two ignored measurements on the
  local real files) overlaps `swbtools media-gui`: keep or delete when one
  of them changes. (M14 maintenance)
- The test-only media methods of `Page` go through three layers each; one
  `Page::media_diagnostics()` returning a struct would replace nine of
  them. (M14 maintenance)

#### WebGL, input and tests

- M23 maintenance, not applied (behaviour-neutral, low value): the
  OpenGL ES limits are listed three times (`gpu-ipc/src/limits.rs`
  `LIMITS`, `glsl/src/limits.rs`, the `GL_MAX_*` constants of
  `gl-ffi/src/consts.rs`); `swb-glsl` has no dependencies by design, so
  only the `gl-ffi` and `gpu-ipc` lists could become one. The guard `if
  !self.live() { return; }` is written 135 times in `web/src/webgl/` (a
  macro would save about 270 lines). The departure matcher of the test
  files (`engine/tests/webgl.rs` `covers`, `automation/tests/voxel_game.rs`
  `departs`, with an empty `DEPARTURES` table) could be one helper in
  `tests/common/`. `automation/src/methods.rs` (`press_modifiers`,
  `release_modifiers`) and `steps.rs` (`modified_point_step`) press
  modifiers in the same order with different code. The four modifier
  variants of `engine/src/input.rs` `Key` repeat four arms in every
  `match` (one `Key::Modifier(kind, side)` when more modifier keys come).
  `crates/swb/src/main.rs` `main` is 104 lines. Step labels ("M23 step
  5b3", "step 7b") remain in comments that the review did not list
  (`gpu-ipc/src/message.rs`, `host/channel.rs`, `swb/src/gui/`, canvas,
  paint, the Python tools). (M23 maintenance)
- M24 maintenance, not applied (tests and tools; no behaviour change, but
  each needs a check that the problem texts or a GUI run stay equal):
  the map guards of `m23_exit.rs` and `m24_exit.rs` (`Files`, `claims`,
  `answer_problem`, `cover_problems`, `check_probe`, about 180 lines
  each) could move into `engine/tests/common/exit_guards.rs`;
  `gui_zoom_robust.py` `RobustGui.page_state` and `dpr` repeat
  `Gui.state` and `Gui.scale` (20 call sites, needs a display); the
  zoom key press and the data file reader are written three times in
  `zoom.rs`, `zoom_scale.rs` and `zoom_loading.rs`; `probe_window.py`
  and `probe_server.py` both know which case fields hold placeholders;
  `gui_zoom.py` `zoom_keys` is 91 lines; `image_source/tests.rs` is 1164
  lines, of which about 670 are the `SCALE_CASES` table at 6 lines per
  case. The automation step `x_key_step` waits its `settle` time also
  after `xkeydown` and `xkeyup`, which the Chromium side of the probe
  tool does not (no case shows a difference; a change needs a rerun of
  the held-key cases of `zoom-chromium.json`). (M24 maintenance)
- M24 maintenance, not applied (can change output): the rounding to
  device px and to 1/64 device px is written in about eight forms with
  different epsilons (`engine/src/scrollers.rs`,
  `document/geometry.rs`, `hit_test.rs`, `paint/src/inline_svg.rs`,
  `layout/src/flex.rs`, `inline/shaping.rs`, `style/.../resolved/mod.rs`,
  `computed.rs` `used_line_height`, `fonts.rs`); one family with the
  epsilon as an argument needs `just snapshot` and `zoom_scale.rs`
  equal. The GUI's page viewport (`gui/mod.rs` `update_viewport`: the
  window times `1 / D`) and headless `render_window` (the height
  divided by the scale) differ in the last bit at D ≠ 1 (853.33337
  against 853.33331 at D = 1.5). (M24 maintenance)
- M25 maintenance, not applied (behaviour or a measurement first): one
  unreadable style sheet of another origin hides the Resource Timing
  entries of all CSS loads of the document (`has_unreadable_sheet` in
  `engine/src/document/resource_entries.rs`; not measured in Chromium
  148: a sheet of another origin without CORS with a `url()` image of the
  main origin, then fix or list it in ADR 0066 section 4); the oldest of
  the 4,096 unread `fetch()` bodies loses its entry without a log line
  (`web/src/fetch/network.rs`); the refusal of `about:` URLs in
  `sign_api_request` has no named probe case or unit test; `fetch_blob`
  sends an empty `Content-Type` for a blob without a type (Chromium sends
  none; check with a worker's `fetch()` of a `blob:` URL); three separate
  256 MiB blob budgets (`MAX_BLOB_URL_BYTES` per store, `MAX_BLOB_BODIES`
  per document, `MAX_HELD_BYTES`) add up to 768 MiB for one page (decide
  and name the sum in ADR 0065); `typed_index_get_fast` and
  `typed_number` are both out of line (measure with `vm_bench` whether one
  is enough). (M25 maintenance, review A)
- M25 maintenance, not applied (tests and design, no behaviour change):
  `PerfState`'s hand-written `Default` repeats every field; the network
  test doubles (`automation/tests/common/probe_site.rs` `Sim`,
  `engine/tests/page_refresh.rs`, `probe_net.rs`, `fetch_api.rs`,
  `automation/tests/network_frames.rs`) each have their own `Fetcher`, and
  only `Sim` uses `Request::computed_headers` (share one when a third test
  needs it); a test that fails when a row of the initial-value table
  (`style/src/cssom/resolved/initial.rs`) becomes a property that swb
  parses; a test of the memory estimate of a turned APNG; the three
  gradient variants of the mask layer and of the display list could be
  one `Gradient` with a value enum. (M25 maintenance, reviews A and B)
- M26 maintenance, not applied (no behaviour change, low value now): one
  helper for the seven `if self.has_effects() { ... with_effects ... }`
  draw calls of `swb-canvas`; a split of `canvas/src/text.rs` (1,400
  lines) into the text styles and the drawing; a `resize_canvas` helper
  for the collection and retry of `OffscreenCanvas` sizes; the literal
  `(300, 150)` of `canvas_bitmap.rs` and `texture_bindings.rs` for
  `swb_layout::DEFAULT_OBJECT_SIZE`, which `swb-web` cannot import;
  `BoxMetrics` and `PatternPaint` stay `pub(crate)` (crate signatures use
  them); two files named `numbers.rs` (`engine/src/forms/` and
  `web/src/html/`), and `canvas_size` in `dom/src/microsyntax.rs`, which
  is a rule of the `canvas` element. (M26 maintenance, reviews A and B)

#### JS engine, tools and dependencies

- `examples/heap_bench.rs` is not part of `jsbench`; its `rss()` repeats
  `peak_rss_kib` of `bench.rs`. (M6/M7)
- Maintenance (M7):
  - Left for measurement (hot paths): the line terminator test of the
    regexp matcher (`js-regexp/src/exec.rs`) and the digit value of a
    code unit (five copies: the lexer, the number parser, the regexp
    parser, JSON, URI) could use the `js-text` functions; the
    PromiseResolve sequence of `await` is in five places.
  - ADR 0026 has 3,400 lines; sections 14 and 15 are the record of
    the spike and of M7. A split needs the references by section number
    (roadmap, devlog, code comments) updated.
  - Long files: `bytecode/mod.rs` 1,883 lines (`Insn`; `FunctionCode`
    and the code objects are in `bytecode/code.rs` since the M20
    maintenance), `compiler/expr.rs` 1,421.
  - `general_category_name` and `ScopeTree::dynamic_envs` have only
    test users.
- `cargo doc` warns about intra-doc links in `js/src/object/ops.rs`
  (`[[Get]]`, `[[Set]]`) and a private link in `js-syntax/src/dump.rs`.
  (M6/M7)
- Dependencies (2026-10-18): `ttf-parser` is unmaintained
  (RUSTSEC-2026-0192, informational; no known vulnerability). swb does not
  use it; winit's Wayland title bar (`sctk-adwaita`, through `ab_glyph`)
  does. Options: a winit release without it, or winit without the feature
  `wayland-csd-adwaita` (then a compositor without server-side decorations,
  such as GNOME, shows no title bar). `just check` runs the offline subset
  of `cargo deny`; run `just audit` at each milestone end. (M6/M7)
- Maintenance leftovers of M12 (not done): the split of
  `tools/osm_zagreb_records.py` (the M13 maintenance moved the shared parts
  to `swbtools/exit_records.py`: 1,231 to 890 lines; what stays is the
  page's steps, record script and point choice; its tests load it by path);
  one tokenizer for `path_numbers` (`osm_zagreb.rs`) and `common::numbers`
  (they differ in the sign rule); `run_swb_steps` of the OSM tool and
  `swb.run` (the first streams timed output with a kill timer); a
  `has_blend` flag on `DisplayList` for the frame layer (the item list is
  public and built in 24 places, so a flag could go stale); one parse of
  `viewBox` (svgtypes rejects a zero size, which must disable rendering);
  the cases of `tools/probes/svg-symbol.json` that belong to other features
  (select, flex and grid). (M12 maintenance)
- Editing, text controls (M27 maintenance): the word rule of `TextEdit`
  (`edit.rs`, `word_left` and `word_right`: a word has an alphanumeric) differs
  from that of editable content (`editing/flow.rs`: a full stop or a colon
  between letters is a boundary, measured). Measure Ctrl+Left and Ctrl+Right in
  an `<input>` for `baz.qux` in Chromium 148; if it is one rule, `TextEdit`
  takes the rule of `flow.rs` (a change of behaviour).
- Code quality (M27 maintenance, skipped for cost): `delete::Point` (a place
  named by the node before it) and `flow::Gap` (by the node after it) stay two
  types; one type needs a sibling lookup at the sites of `delete.rs`. The
  `EditKind` lists of `runs_unchanged` and of the command table in
  `editing/commands.rs` differ from the plain edits (only `formats` uses
  `is_plain_edit`); a table of properties per kind would replace them. The three
  socket servers (`probe_socket.py`, `common/probe_socket.rs`,
  `tests/sockets/server.rs`) keep their own handshake and frame code (the pair
  must write one log object; the third cannot share a crate with the others).
  The `Site` helper of the test files is copied in about ten files.

### Later

- Find in page, tabs, bookmarks. (Later)
- An optional ad and tracker blocker (a possible target, ground rules
  2026-10-09). It works with lists of ad and tracker URLs, not by origin.
  Check the licenses of the lists before swb ships or downloads any (ADR
  0003). (Later)
- Clean-room rewrites of the code that swb derived from Chromium (table
  layout column constraints, width distribution, row heights; grid track
  sizing; sticky offsets; two float helpers), from Skia data and from Servo
  (`collapsed_margin.rs`, MPL-2.0). The owner decided in ADR 0021
  (2026-10-08) to keep them with attribution
  (`THIRD_PARTY_NOTICES.md`); they are candidates for a rewrite when the
  project has capacity. The layout tests measured in Chromium would serve
  as the specification. (ADR 0021)
- Hidden frames and lazy frames: rendering throttling of hidden frames;
  `loading="lazy"` frames. (M9 feature 12b1)
- CSP: `frame-ancestors` and `frame-src`, `X-Frame-Options` (they protect a
  framed site from clickjacking; swb has no CSP). (M9)
- Chromium's intervention that blocks written cross-site scripts on slow
  networks. (M9)
