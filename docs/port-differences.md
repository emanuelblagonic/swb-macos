# The macOS port and the original

This repository is a port of [senko/swb](https://github.com/senko/swb) to macOS on Apple
silicon. The original is developed and tested on Linux; this port on macOS 26. The port
started from the original's commit 9de7560f (2026-12-22) and contains its commits up to
5fa4f574 (2026-12-31, the end of its milestone M29).

This page compares the two. "All" in a table means that the code has no condition for a
platform, so a Linux build of this repository has the feature too. Commit hashes are
those of this repository.

## In short

| | Original (Linux) | This port (macOS) |
|---|---|---|
| Window, fonts, keyboard, sound, video, JavaScript | yes | yes |
| WebGL 2 | yes, for EGL and OpenGL ES; off in the default build. Finished on 2026-12-24 for its target page, a voxel game, without the parts in the next column | yes, on the OpenGL 4.1 of macOS (ADR 0179), and more of the interface: uniform buffers, transform feedback, pixel buffers, all texture sources (ADR 0180, 0181) |
| WebGL 1, WebGL extensions, `OffscreenCanvas` with WebGL and in workers | no | yes, the code is for all systems (ADR 0180, 0181, 0183) |
| Pointer lock | yes | yes, from the original |
| Page zoom | yes | yes, from the original; the tabs share the zoom of a host and the profile keeps it; Command keys, no percent button (ADR 0063 section 6) |
| Tabs, history, bookmarks, downloads, menus, find | no | yes, on macOS only |
| `WebSocket`, `EventSource`, `contenteditable`, the rest of the 2D canvas, XML, `FontFace` and more | yes, since its milestones M25 to M27, which took them from this port | yes, now in the original's version |
| CSS nesting, animations of scripts, smooth scrolling, scroll snap, 3D transforms, `border-image`, columns and more | yes, since its milestones M28 and M29, which took them from this port | yes, now in the original's version |
| IndexedDB, WebAssembly, HTTP cache, scroll-driven animations, `@scope` and more | no | yes, on all systems |
| Tested on | Linux | macOS; the checks of the original also on Linux, in a container (2026-12-25, see "What changes on Linux") |

So this is more than a port: the code that only macOS uses is about 3,000 lines without
WebGL and about 4,100 lines for WebGL (with its tests), and most of the branch is new browser features in shared code. A merge into the
original would have to look at each of them, above all at "What changes on Linux" below.

## The port: what macOS needed

| Item | What and where | Difference from Linux | Commit | ADR |
|---|---|---|---|---|
| System fonts | `crates/text/src/source/coretext.rs`, selected in `text/src/source/mod.rs:14` and `context.rs:1011` | Core Text (crate `core-text` 20.1) instead of fontconfig. Before, macOS had no fonts at all | ccc5d334 | 0006 |
| Line height of Times, Helvetica, Courier | `text/src/metrics.rs:190` | +15 % ascent, as Chrome on macOS | 2b70716f | 0006 |
| Optical size and tracking of the system font; `opsz` of web fonts | `text/src/system_ui.rs` | Off on Linux | ebc2fe8f, 88484747 | 0006 |
| Width axis (`font-stretch`), `ch` and `ex` of the system font by size | `text/src/context.rs`, `style/src/font_units.rs` | Off on Linux | c830ee81 | 0006 |
| Fallback by the first font of the text, Times first | `text/src/source/coretext.rs` (`FallbackBase`), `text/src/itemize.rs` | Linux keeps one order for all text | c830ee81 | 0006 |
| `-apple-system` is no family | `style/src/values/mod.rs` (`APPLE_SYSTEM_IS_GENERIC`) | Linux: the system font | c830ee81 | 0006 |
| Composed text in text fields, the address field and the find bar; place of the candidates; no input methods in password fields | `engine/src/edit.rs`, `swb/src/gui/ime.rs` (`place_candidates`, `sync_ime`), `macos/src/input_method.rs` | The code is for all systems. Linux turns input methods on where the page can be edited, macOS always (dead keys), with only keyboard layouts in a password field | c830ee81 | 0168 §7 |
| Emoji in color | `text/src/color_bitmap.rs`, gate `context.rs:776` | Reads Apple's `sbix` pictures. Linux still draws no color glyphs | 975e2978 | 0006 |
| Weight of text | `text/src/smoothing.rs:24` | Thicker outline and coverage curves, only with the system fonts; lighter strokes, and no thickening with `text-rendering: geometricPrecision` (ADR 0217) | ac85ce0d | 0006 |
| Device pixels on Retina | `layout/src/fonts.rs` (`line_metrics`), `text/src/shape.rs` (`css_size`) | The layout at the device scale is the original's (M24). On macOS each line metric is rounded by itself, and the system font keeps the tracking of its CSS size | 975e2978 | 0006, 0063 |
| List symbols, sizes of form controls | `layout/src/list_symbol.rs`, `layout/src/control.rs` (`FontContext::mac_rules`) | Off on Linux and with the test fonts | 975e2978 | 0006 |
| JavaScript in the window | `crates/swb/build.rs` (main stack of 16 MiB), `swb/src/stack.rs:56` (crate `stacker`) | Linux reads `getrlimit`; macOS does not report the real size there | e5c7b93a | 0028 §2 |
| Keys of macOS | `engine/src/page/mac_keys.rs:15`, `web/src/html/activation.rs:488`, `engine/src/page/new_window.rs:160` | Command instead of Ctrl; Option by words; dead keys through input method events (`gui/ime.rs`) | 9a467866 | none (macos-port.md) |
| Application | `tools/macos/bundle.sh`, `Info.plist`, `icon.svg`, `swb.icns`, `swb/src/bundle.rs`, `just app` | Ad-hoc signature: runs only on the Mac that built it. JavaScript is on by default in the application only | 9a467866 | none |
| Sound output | `media-ffi/csrc/coreaudio.c`, chosen in `media-ffi/build.rs` | Core Audio behind the C functions of the PipeWire output; no Rust change of the mixer | 1b6290d9, 0e9cfd24 | 0047 |
| FFmpeg build | `tools/ffmpeg/build.sh` | Works with `shasum`, `sysctl` and the tools of Xcode; same pinned source | 1b6290d9 | 0047 |
| User agent | `net/src/network/mod.rs:44` | `Macintosh; Intel Mac OS X 10_15_7`; the Linux string is the same as before | 1b6290d9 | 0030 |
| Showing frames | `crates/macos/src/surface.rs`, `swb/src/gui/screen.rs` | `IOSurface` buffers instead of softbuffer. The crate has `unsafe` code | ec4716dc | 0162 |
| Large images on several threads | `paint/src/raster/parallel.rs:15` (`IMAGE_BANDS`) | Off on Linux, because single pixels differ by one level | ec4716dc | 0162 |
| WebGL commands that are sent before the script ends | `gpu-ipc/src/host/channel.rs` (`EARLY_FLUSH`) | 64 KiB of records go to a GPU process that has nothing to do. Off on Linux: not measured there | (see git log) | 0179 |
| WebGL 2 | `gl-ffi/src/mac/` (CGL, the bounds check of draws, formats, shared memory, the memory reading), `gpu/src/mac.rs` (memory watch, pages that hang the GPU), `gpu-ipc/src/mac/`, `glsl/src/emit/apple.rs` (GLSL 4.10), `tools/macos/bundle.sh` | The system's OpenGL 4.1 core profile in place of EGL and OpenGL ES 3.0; Linux code unchanged in behaviour, but see "What changes on Linux" | 41ac0dd4, 9ab25cb5, f9a68f32, ed8a7e46 | 0179 |
| Shader expressions with effects | `glsl/src/emit/effects.rs`, `glsl/src/emit/lower.rs` | Apple's GLSL compiler runs the right operand of `&&` and `||` always, does not evaluate the object of `.length()`, evaluates the index of an `inout` argument twice and refuses a `?:` without a result. For the GLSL 4.10 text such an expression is written as statements with temporaries. The GLSL ES 3.00 text of Linux is the same byte for byte | (see git log) | 0185 |

Target: Apple silicon only (`bundle.sh` builds `aarch64-apple-darwin`; `Info.plist` says macOS 11.0, but only macOS 26
was used; older versions were not tried).

## Features that began here and that the original has now

The original took these from this port (its commits of M25 to M29, 2026-12-26 to 2026-12-31; from 71049cec), measured
them again in Chromium 148 and changed them where the measurements differed. Since the merges of 2026-12-29,
2026-12-30 and 2027-01-01 this repository has the original's version of each, with its tests, on all systems. The last column is what this port has
beyond it.

| Feature | ADR of the original | Beyond it in this port |
|---|---|---|
| `Referer`, `Referrer-Policy`, `Sec-Fetch-*`, `Upgrade-Insecure-Requests`, `<meta refresh>` and the header `Refresh` (here on macOS only before) | 0064 | The referrer of a page in a new tab or window (0171) |
| Synchronous `XMLHttpRequest` in a window; `blob:` URLs of images, scripts, modules, style sheets and fonts | 0065 | |
| Resource Timing, `stack` of `DOMException`, observers of elements of other documents | 0066 | Entries of `preload`; the HTTP cache in the numbers (`transferSize`) |
| Rule lookup by the rarest class, Exif orientation, conic gradients and masks, computed values of properties that swb does not support, `text-align` of boxes without offsets, round corners of `<img>` | 0067 | Transition hints of linear gradients, `content-box` backgrounds of the canvas and of tables, rounded masks |
| Drawing on threads | 0068 | Bands of large images and up to 8 threads on macOS (0186) |
| XML documents, the parser, `XMLSerializer`, XPath | 0069, 0070 | |
| The rest of the 2D canvas, `ImageBitmap`, `OffscreenCanvas` | 0071 | WebGL on them (0183), `drawFocusIfNeeded`, dropped canvases give back their memory (0051 §7) |
| `WebSocket`, `EventSource`, `BroadcastChannel` | 0072 | A channel reaches the other tabs; `Accept-Language` in the handshake |
| `contenteditable`, `designMode`, `execCommand`, the clipboard, input methods | 0073 | On macOS: its keys, dead keys, undo in a text control that selects the deleted text, moves by lines from the end of a selection in their direction (`editing/motion.rs`, `RANGE_EDGES`). Composed text in the address field and the find bar |
| `FontFace`, events of `document.fonts` | 0051 | `FontFace.width` |
| Customized built-in elements, `ElementInternals`, `:state()`, `valueAsNumber`, `command`/`commandfor`, `setHTMLUnsafe`, `getHTML`, carets at a point | 0035, 0013 | |
| `CompressionStream`, all methods of `console`, `navigator.getGamepads()`, obsolete reflecting members, `ARIAMixin` | 0058 | |
| CSS nesting, with CSSOM | 0074 | |
| A scroll moves the pixels of the last frame, exactly | 0075 | The window of macOS draws layers instead (0187). A correction for all systems: fixed content inside an element whose opacity is animated could leave old pixels behind (0075, "Update") |
| `Element.animate()` and the Web Animations API | 0076 | The search for lost elements also frees canvases (`web/src/reach.rs`) |
| `aspect-ratio` on controls, flex and grid containers | 0077 | |
| `caret-color`, `scrollbar-color`, `text-align-last`, `quotes`, `paint-order`, `background-blend-mode`, `break-*` and other small properties | 0077 | `font-kerning`; `accent-color` colors the controls of macOS |
| `border-image` | 0077 | |
| 3D transforms, perspective, `backface-visibility` | 0077 | |
| Smooth scrolling, `scrollend`, scroll snap | 0077 | The gestures of a trackpad (0175, "Update"): the page follows the fingers at once and snaps to the nearest position after the gesture. Not tried by hand |
| Multi-column layout (here ADR 0177) | 0079 | `background-origin: content-box` in the pieces of a box; the kept layers (0187), the layout of the changed part (0190) and shadow roots see the pieces |

What a script sees that changed here with the original's version: `navigator.getGamepads()` has four slots, not eight;
`TextMetrics` has no `emHeightAscent` and `emHeightDescent`; `convertToBlob()` settles in a later task; the entry of a
`fetch()` in the timeline comes when its body is read. Since the merge of M28: a smooth scroll starts one frame later; a
turn of a mouse wheel and a key move the page over some frames in the window; after the wheel a container snaps in the
direction of the wheel, not to the nearest position.

## Features that the original does not have

"All" = no platform condition in the code, so Linux gets it too. "Interface all, window macOS" = scripts see the
interface everywhere, but only the macOS window acts, because `gui::BROWSER_UI` (`swb/src/gui/mod.rs:60`, true on macOS only)
turns it on. The list of all `cfg` conditions of the branch was read for this column.

### CSS and drawing

| Feature | Platform | Commit | ADR | Limits |
|---|---|---|---|---|
| `@scope`, `CSSScopeRule`, `@supports at-rule()` | All | e8942e7f | 0201 | `@supports at-rule()` is false for at-rules that swb does not have; the backlog has the rest |
| `accent-color` | Parsed: all. Drawn: macOS (`engine/src/forms/bars.rs:14`) | 88484747 | none | |
| Gradients, patterns, `<mask>` and text in `<clipPath>` of inline SVG; `clip-path: url(#id)` and `mask: url(#id)` on boxes of HTML; `stop-color`, `stop-opacity`, `mask-type` as computed properties | All | 5da47add | 0194 | No `color-interpolation`, no `overflow` of patterns |
| `hyphens: auto`: words divided by the dictionaries of the system, in 21 languages | macOS (`text/src/hyphenation.rs`). Linux has no dictionaries: `auto` acts as `manual` | eccbc2b2 | 0223 | `hyphenate-limit-chars` and the language of the HTTP header do not act |
| Sliders, `<progress>`, `<meter>` as in Chrome; round fields | macOS (`bars::ON`, `paint/src/control.rs:43`, `ua-macos.css`) | 88484747 | none | Parts cannot be styled |

### DOM and web APIs

| Feature | Platform | Commit | ADR | Limits |
|---|---|---|---|---|
| IndexedDB, `navigator.storage.estimate()` | All; files only with a profile, so macOS. Linux: in memory (`gui/mod.rs`, `databases_in_memory`) | 1cc7b51b | 0169 | Files not encrypted; no `persist()` |
| `window.open` with `opener`, messages between tabs, COOP | Interface all, window macOS (`gui/tabs.rs:85`). Linux: `window.open()` gives `null` | 34845d1f, 19c74969 | 0163, 0171 | No `popup.document`; no real sign-in provider was tried |
| Style sheets of `@import`, with `CSSImportRule.styleSheet`; `load` and `error` events of `<style>` elements | All | 657cfd24 | 0193 | No `scope()`; at most 32 levels and 96 MB of rules a document |
| `alert`, `confirm`, `prompt` ask the user | macOS window (`Page::set_dialogs`) | 88484747 | none | Stops all tabs. Linux dismisses them as before |
| List of a `<select>`, `showPicker()` | Interface all, window macOS | 36a3c7df | none | |
| Number, date, time, month, week and color fields: arrows, entry by parts, calendar, clock and color panel; `::-webkit-inner-spin-button`, `::-webkit-calendar-picker-indicator`, `::-webkit-color-swatch` and its wrapper | macOS (`swb_style::FIELD_PARTS`) | cbc7ce85 | 0195 | English texts; no `::-webkit-datetime-edit-…`; a number chooses the month |
| `<input type=file>`, `FileList` | Interface all, window macOS | 36a3c7df | none | 64 MB a file, 256 MB a page; no drop, no `webkitdirectory` |
| `DataTransfer.items`, `DataTransferItemList`, `DataTransferItem`: a script fills `input.files` | All | dc514a27 | none | No `getAsFileSystemHandle`; `webkitGetAsEntry()` gives `null`; 10,000 files; no drag and drop |
| Look of a file field: a button (`::file-selector-button`) and the names beside it | macOS (`swb_style::FIELD_PARTS`) | 9f6a8a67 | 0195 | English texts; the button stays on the left with `dir=rtl` |
| `window.hidden` events of background tabs | Engine all, used by the macOS window | 34845d1f | 0163 | |
| AV1 video in MP4, WebM and Matroska files; `canPlayType` for `av01` | All, with the feature `media` | this commit | 0207 | Not in Media Source Extensions |
| HEVC video in MP4 and Matroska files through the decoders of the system; `canPlayType` for `hvc1` and `hev1` | macOS, with the feature `media` | this commit | 0209 | Not in Media Source Extensions; no alpha channel |

### WebGL (needs the feature `webgl`)

The code is for all systems; on Linux it ran only in the tests, on llvmpipe. The original has WebGL 2 without the rows below.

| Feature | Platform | ADR | Limits |
|---|---|---|---|
| Uniform blocks and uniform buffers | All | 0180 | |
| GLSL ES 1.00 shaders, WebGL 1 with its own interface | All | 0180 | |
| Extensions of both versions: float and half-float textures and render targets, S3TC and RGTC, anisotropic filtering, `WEBGL_lose_context` and others | All; the driver decides which | 0181, 0183 | On macOS no BPTC, ETC, ASTC; no `WEBGL_multi_draw`, no `OES_draw_buffers_indexed` |
| `ImageBitmap`, `OffscreenCanvas`, SVG images, videos as texture sources; colors under alpha, `unpackColorSpace` | All | 0181 | Images with 16 bits for a channel are decoded to 8 |
| Pixel buffer objects, transform feedback, `drawingBufferStorage`, `drawingBufferColorSpace` | All | 0181 | A drawing buffer in Display P3 is shown as sRGB |
| WebGL on `OffscreenCanvas`; `transferControlToOffscreen()`; 2D and WebGL contexts and `requestAnimationFrame` in dedicated workers; `ImageBitmap` and `OffscreenCanvas` in messages | All | 0183 | 8 channels for the workers of a page, 4 contexts for a worker |
| Dropped canvases give back their pixels and contexts before the page goes | All | 0051 §7 | A search when a page is near its limits |

### Network

| Feature | Platform | Commit | ADR | Limits |
|---|---|---|---|---|
| Subresource Integrity; CORS for images and style sheets | All | f244f73e | 0176 | Ed25519 signatures are refused |
| `<link rel=preload>` | All | 7097d25b | 0172 | No `Link:` header |
| HTTP cache (RFC 9111), memory and disk | macOS window (`swb/src/main.rs:449`) | 7097d25b | 0172 | One response for each URL; no `stale-while-revalidate` |
| Downloads | Engine all, macOS window | fa8a1c20 | 0164 | Do not continue after quitting |

### JavaScript, Intl, WebAssembly

| Feature | Platform | Commit | ADR | Limits |
|---|---|---|---|---|
| `Intl.Collator`, `ListFormat`, `Locale`, `PluralRules`, `DisplayNames`, `Segmenter`, `DurationFormat`; new options of the old formats | All | d1bb6ab4, f2bce618 | 0166 | Gregorian calendar only |
| 77 languages in dates, numbers, `toLocaleString`; `localeCompare` with locales | macOS (`js/src/intl/locale.rs:25`, `EXTENDED`) | d1bb6ab4 | 0166 | Default locale stays `en-US` |
| WebAssembly 2.0 with vectors, tail calls, exceptions: an interpreter written here | All | 11e9495f | 0170 | No threads, no GC types. ADR 0170 measured 4 to 10 times slower than V8; docs/macos-port.md says 2 to 12 |

### Browser UI (all macOS, behind `gui::BROWSER_UI`)

- Tabs, menu bar, context menu, find in page, zoom for each site, search with DuckDuckGo from the address field, dark
  mode, automation methods `window.*`: 34845d1f, ADR 0163. Each page has a thread of its own (ADR 0191); VoiceOver does not see the UI.
- Profile: history, bookmarks, cookies, `localStorage`, zoom, last tabs, download list: fa8a1c20, ADR 0164. Files are
  JSON with the mode 0600 and **not encrypted**. No private window.

- Scripts of a tab that stays open: the time of long tasks falls again while time passes, and a task has 15 s, not 5
  (2026-12-24, ADR 0028 section 16; `AgentLimits::for_a_window`). Before, a tab ran no more scripts after 30 s of long
  tasks in all.

### Performance

- A frame is drawn in 16 bands on up to 8 threads: macOS only (`paint/src/raster/bands.rs`, `ON`), ADR 0186. The pixels
  are the same; 2 to 4.5 times as fast on a Retina screen.
- The window keeps the pixels of layers between frames, and the graphics card puts them together (Metal): the window of
  macOS only (`paint/src/scene.rs`, `macos/src/compositor.rs`), ADR 0187. A frame of an animation over the whole window takes
  3 ms, 44 ms before. `SWB_COMPOSITOR=off` draws as before. A large video or canvas has a layer of its own (ADR 0212), so
  that its frames do not draw the page around it: github.com takes 1.1 cores instead of 4.5 to 5.2 while its video plays.
- The page's frames have the rate of the display, up to 60 Hz: the window of macOS only (`Page::set_frame_rate`), ADR 0187.
- The images of a page in a window are decoded on up to 4 threads of their own, with the reduced copies that the first draw
  needs (`net/src/loader/prepare.rs`, `engine/src/image_decode.rs`), and one turn of the window spends about 8 ms on
  responses (`engine/src/page/loading.rs`, `NETWORK_BUDGET`): all systems, ADR 0188. 108 AVIF photos do not stop a scroll
  any more; before, the gaps of a scroll of 5 s came to 5.1 s.
- Each page of the window has a thread of its own, and the window never waits for a page: macOS only (`swb/src/gui/host.rs`,
  `view.rs`), ADR 0191. While a page loads or runs a script, the toolbar and the other tabs work; before, the window stood
  still for 0.6 to 3.5 of the first 8 seconds of large pages. A panic in a page ends that page, not the browser.
  `SWB_PAGE_THREADS=off` runs the pages as on Linux.
- The window scrolls the picture of the page itself, also while a script of the page runs: macOS only
  (`swb/src/gui/scroll.rs`, `engine/src/document/moving.rs`), ADR 0192. On a page whose script works 400 of each 450 ms,
  a scroll of 3.5 s shows 206 frames; 31 when only the page scrolls. `SWB_WINDOW_SCROLL=off` leaves it to the page.
- An image that arrives keeps the layout if the layout read nothing of its size that is different (`layout/src/replaced.rs`,
  `NaturalUses`): all systems, ADR 0189.
- A layout keeps the results of the boxes that are the same (`layout/src/memory.rs`, `same.rs`), and the path data of inline
  SVG stays parsed (`layout/src/svg/mod.rs`, `ParsedPaths`): all systems, ADR 0190. On twelve real pages the layouts after
  the first take a third of the time together.
- The memory of removed nodes comes back when no script reaches them and the engine does not need them (`dom/src/reclaim.rs`,
  `web/src/reach.rs`, `web/src/reclaim.rs`, `engine/src/document/reclaim.rs`): all systems, ADR 0196. In the original a node
  stays until its document goes, and a page that builds its content anew for hours comes to the limit of 1,048,576 nodes.
- A change restyles less (`css/src/selector/reach.rs`, `style/src/invalidation.rs`, `dom/src/noted.rs`,
  `engine/src/document/shadow_styles.rs`): all systems, ADR 0197. In the original a change in a shadow tree, a slot or a custom element
  restyles the document, and rules like `:is(.a, .b)` or `:root:has(…) .x` restyle all that they could reach. On eight real pages the
  styles take 43 % of the time together, and the whole work of the page 82 %.
- A sheet that arrives, changes or goes restyles the elements that its rules match, and a query container that changes those that
  read it (`style/src/stylist/`, `engine/src/document/document_styles.rs`): all systems, ADR 0198. In the original both restyle the
  document, and the first builds all rules again.
- The conditions of JavaScript jump without a Boolean, and a call writes its result where it is used (`js/src/compiler/expr.rs`,
  `js/src/vm/interp.rs`): all systems, ADR 0199. The same results, 6 % less time in the small benchmarks.
- The address of a CSS image is parsed once, not at each use (long `data:` URLs): all systems (`engine/src/resources.rs`,
  `Addresses`).
- Large layers composite on up to 8 threads: all systems, ec4716dc, ADR 0162.
- A rule with several classes is filed under the rarest: all systems, ac85ce0d.
- Certificates load at the first request (`net/src/network/http.rs`, `OnceLock`): all systems, 7097d25b.

## What changes on Linux

This list matters most for a merge into the original.

The checks of the original ran on this code on 2026-12-25, in a container (Ubuntu 24.04, aarch64, Mesa 25.2.8 with
llvmpipe): format, clippy for the four sets of features, cargo-deny, the tests of the workspace (`just test`),
`just test-webgl`, `just test-media`, `just media-asan`, `just tools-check`, `just hostile` and `just hostile-webgl`.
What failed at first and was corrected, and what still fails there, is in the development log. Not checked on Linux:
x86-64, a real GPU, a real desktop session, sound that a person hears, and the tests that need the original's local
fixtures (`fixtures/js/`), which skip without them.

### New behaviour of pages

Every row above with "All". Pages take other code paths now, because feature tests succeed: 46 names more in the list of
globals that the tests know (`web/tests/lazy_interfaces/globals.txt`), among them `indexedDB` and `WebAssembly`.

### Things that worked before and give another result now

- Since the merge of 2026-12-29: an input method that ends a composition without text ends it after all events of the
  same turn (`App::end_composition`), not after each event, so that a result which follows the empty text replaces the
  composed text (`swb/src/gui/ime.rs`).
- An SVG image without a size of its own that a `srcset` picks for 2 device pixels is 300 x 150 px, as in Chrome 159; in
  the original 150 x 75.
- `<script crossorigin>`, `<link rel=stylesheet crossorigin>` and `<img crossorigin>` are CORS requests. Without the
  header of the server they **fail**; before, they loaded (7097d25b, f244f73e; ADR 0172, 0176).
- A file with a wrong `integrity` does not run; before, the attribute was ignored.
- Style sheets of `@import` load and apply (ADR 0193); before, only the layer of the rule counted. `<style>` elements get a
  `load` event. A `<link>` sheet whose type is not `text/css` is empty, except in quirks mode from the page's own origin, and one
  without an encoding has that of the document, not UTF-8; `@charset` counts.
- Shapes and text with a gradient or a pattern show it; before, they had the fallback color or were missing. `<mask>` and text in
  `<clipPath>` act, also on boxes of HTML. A `clip-path` that refers to an element makes a stacking context, also if there is no such
  element. Percentages in a `<clipPath>` refer to its own `<svg>` (ADR 0194).
- A shape of inline SVG or a `clip-path: path()` with points more than 1e7 px away is clipped before it is drawn. Before, points
  beyond about 5e8 px stopped the page, and sometimes the browser (`paint/src/raster/far.rs`).
- A selector with an unknown `::-webkit-…` pseudo-element is valid and matches nothing (`css/src/selector/`, ADR 0195). Before, it
  made the whole rule invalid, also for the other selectors of its list; `selectorText` shows it.
  `CSS.supports('selector(::-webkit-inner-spin-button)')` is true, and `::-webkit-input-placeholder` is another name of
  `::placeholder`.
- `Page::caret_area` counts the place of the text field in its parent. Before, the window of an input method was too far up and to
  the left for a field that does not begin at the corner of its parent.
- Flex and grid containers (ADR 0200): `baseline`, `last baseline`, `safe` and `wrap-reverse` act; before, the items stood at the
  start. A percentage height counts inside flex items with a definite height, and in an image or an inline block that stands
  beside blocks. A form field with a percentage width shrinks in a row. `getComputedStyle` gives `safe` and `last baseline`.
- `min-content`, `max-content`, `fit-content` and `stretch` act in all size properties and in all containers (ADR 0202); before, only in the
  `width` of blocks. An image or a box with a ratio in a row or an area with a definite height takes its width from that height. A box that takes its width from its
  height through its ratio is at least as wide as its content.
- A percentage height is one of the container's height after its `min-height` and `max-height`; a button with a definite height is a base for the boxes in it;
  boxes that fit their contents count pictures with a percentage height or width as Chrome does; a row of a table takes its baseline from the final layout of
  its cells (ADR 0202).
- The resampler of sound starts with an empty channel layout. Before, it freed what the stack happened to hold: a page with sound could stop the browser. The
  original has the same line (`resampler_prepare` in `csrc/ffmpeg.c`).
- `url(#id)` in `fill`, `stroke`, `clip-path` and `mask`, and the `href` of `<use>`, gradients and patterns, find the element in the tree of the element that has the
  declaration, the document or a shadow tree (ADR 0204). Before, they found only elements of the document, also from a shadow tree.
- `<template shadowrootmode>` in a page becomes the shadow root of its parent (ADR 0205); before, it stayed a template. `document.currentScript` is `null`
  for a script in a shadow tree. `::slotted()` does not match a slot that passes its contents on to another slot, only these contents.
- `new FormData(form)` has the entries of a form that is not in the document; before, it was empty. The `form` attribute of a control counts only while the
  control is in a document.
- Radio buttons of a form or a tree outside the document have groups; before, several of a group could be checked. In all groups the newest button wins, as in Chrome (inserted, moved or
  renamed while it is checked, or checked by its attribute); before, the last one in the tree won.
- AV1 files play in a build with `media` (ADR 0207), and `canPlayType` says so. On Linux the decoder runs without its hand-written code, which needs `nasm`; its speed
  there was not measured.
- A form body is at most 512 MB, and the files that a script gives to an input are at most 256 MB together.
- Gradients (ADR 0206): `in <color space>` acts; before, a gradient with it was dropped. Stops that are not legacy colors mix in Oklab, not in sRGB. A line toward a
  corner has the angle that belongs to the box, not 45°. `getComputedStyle` keeps the direction as written and gives the element's color for `currentcolor`; the
  specified text follows Chrome's order. A linear gradient with more than 64 stops is computed by swb and not by tiny-skia: a channel can differ by 2 levels.
- `calc()`, `min()`, `max()` and `clamp()` give angles everywhere, such as in `rotate(calc(3 * 45deg))` (ADR 0206); before, only in conic gradients. Their
  text has canonical units (`calc(1in + 1px)` is `calc(97px)`). `clamp(none, …)`, `NaN` and a calculated percentage in `opacity` are valid.
- Math (ADR 0208): the functions `round()`, `mod()`, `rem()`, `sin()`, `cos()`, `tan()`, `asin()`, `acos()`, `atan()`, `atan2()`, `pow()`, `sqrt()`, `hypot()`, `log()`, `exp()`,
  `abs()`, `sign()` and `progress()`; units that multiply and divide (`calc(100px / 1px)`); numbers and angles that depend on the element. Before, a declaration with one of
  them was dropped. A division by 0 is infinite; before, it was invalid. A calculated number out of the range of its property is the nearest one in it (`flex-grow: calc(-5)`);
  before, it was invalid. A product has at most 256 operators. A font size is at most 10,000 px.
- Colors (ADR 0208): relative colors (`rgb(from red r g b / 20%)`), `alpha()`, `contrast-color()`, `display-p3-linear`, and mixes in mixes with `currentcolor`. `none` in
  `rgb()`, `hsl()` and `hwb()` stays; before, it was 0. Missing components carry over to other color spaces, and the colors of a `color-mix()` are not rounded to 8 bits first, so a
  mix of `hsl()` colors can differ by one level.
- Scroll-driven animations (ADR 0210): `animation-timeline`, `animation-range`, `scroll-timeline`, `view-timeline`, `timeline-scope`, and keyframes in named ranges. Before, such an animation ran
  on the clock, and a rule of `@keyframes` with `entry 0%` was dropped.
- A scroll container that is hidden (`display: none`) or stops to scroll (`overflow: visible`) gets its scroll offset back when it returns (ADR 0210); before, it began at 0.
- Entry and exit transitions (ADR 0211): `@starting-style` acts, and a dialog or popover with a transition of `overlay` stays in the top layer until it ends. An element that
  leaves the document and comes back in one task starts its animations anew. An element that only a transition of `display` shows takes no clicks and no focus.
- The `inert` attribute and `interactivity` act (ADR 0211); before, the attribute was only reflected.
- Inline SVG (ADR 0213): markers, nested `<svg>`, `switch`, `systemLanguage`, `paint-order`, `context-fill`, and `transform-box` (on boxes of HTML too) act; before, such content was missing or in
  another place. `x`, `y`, `cx`, `cy`, `r`, `rx`, `ry` and `d` are properties, and the attributes are hints for them, so a rule wins over an attribute.
- `filter: url(#a)` and the `filter` element act, on SVG elements and on boxes of HTML (ADR 0215); the filter functions act on SVG elements too. Before, both changed nothing.
- The `image` element of inline SVG loads and draws its picture (ADR 0216). The size of an SVG image whose root has `preserveAspectRatio="none"` and not both sizes in absolute units is
  now that of its box, also for `img` and backgrounds. An `img` loses its old picture when a script gives it a source that is broken or takes the source away
  (by its own attributes: a change of a `source` in its `picture` keeps the old picture, as before). `defer` in `preserveAspectRatio` is invalid, so the default acts; before, swb skipped the word.
- Text of inline SVG (ADR 0217) is drawn with the glyph masks of HTML text, where it was filled as a path: its edges change by a few levels, and its metrics are those of the size that is drawn. `textPath`,
  `textLength`, `rotate`, `baseline-shift`, `alignment-baseline`, `text-decoration` and `text-shadow` act. `tspan` elements have boxes, `getBBox()` of a text has the ink of its glyphs, and
  `SVGTextContentElement` has its methods. Turned and stroked masks above 1,024 pixels have half the precision, also those of `-webkit-text-stroke` in HTML.
- SVG images with text show it (ADR 0217). Those images, and images with a background on the root element or with `@media` and `var()` in their styles, are drawn by swb and not by `resvg`.
- `letter-spacing` turns common ligatures off (`fi`), in HTML too, as in Chrome.
- The lines of `text-decoration` (ADR 0218) have the place and the thickness of Chrome's in device pixels and stop around letters: each underline moves by up to two pixels. `text-decoration-style`,
  `-thickness` and `-skip-ink`, `text-underline-offset` and `text-underline-position` act and are reported, lines have shadows, and a block in an underlined inline element is underlined.
- `text-align: justify` and `text-align-last: justify` fill lines, and `text-justify` is a property (ADR 0219). Preserved tabs end at tab stops, `tab-size` acts and takes lengths; before, each tab was a box of 12 px.
  `text-wrap: balance` and `pretty` act below and beside floats too, and one word alone on the last line costs as much as in Chrome, so headings break in other places (ADR 0221). A line that ends at a soft hyphen shows the hyphen, and `hyphenate-character` acts (ADR 0222). The smallest content width counts `text-indent`, and of two plans with the same cost the one with the later breaks wins (ADR 0223). White space that fits at the end of a right-aligned or centered line with a forced end counts in its width.
- The HTML in a `foreignObject` shows, in inline SVG and in SVG images, with boxes, hits and events (ADR 0225); before, its place was empty. Elements of SVG outside of an `<svg>` have no boxes; before, HTML showed their
  text. Links inside SVG elements keep the look of HTML links. `innerText` has the text of SVG `text` elements.
- An image that does not load shows an icon and its `alt` or `title` text, or a frame, in the boxes that Chrome gives it (ADR 0224); before, it was an empty box. `<input type=image>` loads and shows its picture and has
  `load` and `error` events; before, it was a button with a text. `align=middle`, `center`, `bottom` and `absbottom` of images have the lines of Chrome, and the keyword `-webkit-baseline-middle` is known.
  `::before` and `::after` of an `img` have computed styles, and boxes if it failed.
- `list-style-type` and `counter()` take the names of 50 more styles, `symbols()`, and strings act, and `@counter-style` rules define styles (ADR 0220). Before, strings showed nothing and unknown styles were decimal and
  reported as `decimal`. `CSSCounterStyleRule` is a new global name.
- After a script removes an open modal dialog, the page takes clicks again. `user-select: text` reaches the descendants. The close of a dialog clears the focus if nothing
  had it before.
- `@scope` rules act (ADR 0201); before, they were dropped with what is in them. In `@media`, `@layer`, `@supports` and
  `@container` outside of style rules, a rule does not end at `;`: `@media all { a {}; b {} }` has no `b`, as in Chrome.
- A `WeakRef` to a removed element can lose it, and a `FinalizationRegistry` hears of it (ADR 0196). Before, nodes and their
  wrappers lived as long as the document. An observer goes with the last node that it observes.
- `rel=preload` makes requests that did not exist before.
- `background-origin: content-box`; transition hints of linear gradients (ignored before) and radial ones (new curve).
- `font-kerning: none` turns the kerning of a font off; before, it had no effect.
- `img.width` and `img.height` without a box give the natural size, not 0.
- `ua.css` has rules for editing hosts; elements with `contenteditable` take the focus and are edited with the Ctrl keys.
- English `Intl` results of existing calls: `notation: 'compact'` and `dayPeriod` had no effect before and act now.
  `Intl` is created at its first read.

### WebGL (shared files that the port of WebGL changed)

On Linux these changes ran in the tests on llvmpipe, not on a GPU.

- `swb-gl-ffi`: `cfg(target_os = "macos")` hooks in `context.rs`, `vertex.rs`, `images.rs`, `program.rs`, `loader.rs`,
  `shm.rs`, `declarations.rs`, `lib.rs`. One signature changed on all systems: `copy_tex_sub_image_2d` and
  `copy_tex_sub_image_3d` take `&mut self`. A new error value, `Error::OutOfRange`, that only macOS makes.
- `swb-gpu`: a refused draw gives the context `INVALID_OPERATION` (`execute/state.rs`; never happens on Linux); `cfg` lines for
  the memory watch and the test crash.
- `swb-gpu-ipc`: `cfg` hooks in `socket.rs`, `shared.rs`, `host/`; on macOS it depends on `swb-gl-ffi`.
- `swb-glsl`: a new field `Limits::dialect` (default: GLSL ES 3.00, the text of Linux, which the tests show unchanged) and
  `Dialect`; `Info` carries the values of constant calls only for the macOS dialect.
- `swb-automation`: an `eval` step waits for its promise as long as the caller's patience when that is more than 30 s
  (only the game tests give more).
- Uniform blocks and uniform buffers (ADR 0180; new on all systems):
  `swb-glsl` (`sema/blocks.rs`, `link/blocks.rs`, `link/std140.rs`, `emit/blocks.rs` and hooks in the parser, `sema/`,
  `link/`, `emit/`, `types.rs`, `tree.rs`, `limits.rs`: four new limits; `Unsupported::UniformBlocks` is gone, and
  `ActiveUniform` has the new field `block`), `swb-gl-ffi` (`uniform_blocks.rs`, five more functions in `loader.rs`,
  constants, `vertex.rs`: the target `UNIFORM_BUFFER` and, on macOS only, the padded `glBufferData` and the block check
  before a draw; `tests/data/khronos-commands.txt` got its five lines by hand), `swb-gpu-ipc` (`BufferTarget::Uniform`,
  the records `BindUniformBuffer` and `UniformBlockBinding` with the numbers 120 and 121), `swb-gpu` (`execute/`: the
  two records), `swb-web` (`webgl/uniform_buffers.rs`, `uniform_buffer_bindings.rs`, and hunks in `context.rs`,
  `programs.rs`, `draws.rs`, `members.rs`). On Linux `bindBufferRange` goes to the driver at the bind, and the driver's
  robust buffer access guards a block's read; there is no padding. `justfile`: `test-webgl` names the new test program
  `gpu_process_uniform_blocks`.
- GLSL ES 1.00 (ADR 0180 section 5; new on all systems): `swb-glsl`
  (`sema/essl1.rs`, `sema/builtins_essl1.rs`, `emit/essl1.rs`, and hooks in `pp/`, `token.rs`, `parser/`, `sema/`,
  `link/`, `emit/`, `types.rs`, `tree.rs`, `limits.rs`: `Limits::webgl1`, `Limits::extensions`,
  `Limits::token_length`; `Shader::unsupported` is gone, `Shader::version` is new), `swb-web` (`webgl/programs.rs`: no
  own log line for GLSL ES 1.00). Two rules depend on the dialect and so differ between the systems: with the GLSL ES
  3.00 text of Linux, a uniform with different precisions in the two stages fails the link also when one stage does
  not use it, and an element of a sampler array at a loop index is a call of an emitted helper (as the sampler of a
  texture function) or a link error (elsewhere). Rules that changed for GLSL ES 3.00 shaders too, on both systems,
  from measurements in Chrome 159: a function with a return type needs a `return` statement, a fragment input that
  only an uncalled function names needs its vertex output, `float, a;` compiles, the name of a struct is checked after
  its members, a global that a global initializer names counts as used.
- WebGL 1 (ADR 0180 section 6; new on all systems): `swb-web`
  (`webgl/webgl1.rs`, `webgl1_members.rs`, `webgl1_textures.rs`, `webgl1_framebuffers.rs`, `webgl1_extensions.rs`,
  `array_bounds.rs`, and hunks in `html/canvas.rs`, `webgl/mod.rs`, `context.rs`, `bindings.rs`, `object_bindings.rs`,
  `programs.rs`, `framebuffers.rs`, `uploads.rs`, `textures.rs`, `uniforms.rs`, `draws.rs`, `vertex.rs`, `members.rs`;
  `idl/webgl.idl` with `WebGLRenderingContext` and eleven extension interfaces; the generated files of
  `web/src/generated/`), `swb-webidl` (`[LegacyNoInterfaceObject]`, interface names with an underscore, overloads
  with one argument count), `swb-gpu-ipc` (the record `PrimitiveRestart` with the number 122), `swb-gpu` (`execute/`:
  the record; a new renderbuffer is bound once at its creation), `swb-gl-ffi` (`vertex.rs`: on Linux the record turns
  `GL_PRIMITIVE_RESTART_FIXED_INDEX` on or off; on macOS `mac/` keeps the index maxima of both modes), `swb-glsl`
  (`pp/mod.rs`: a late `#extension` directive that disables is an error in a WebGL 1 shader), `swb/Cargo.toml` (the
  test programs `gpu_process_uniform_blocks` and `gpu_process_webgl1` need the feature `webgl`), `justfile`
  (`test-webgl` names `gpu_process_webgl1`). Rules that changed for WebGL 2 contexts too, on both systems, from
  measurements in Chrome 159: `RED_BITS` to `STENCIL_BITS` are those of the bound draw framebuffer. One rule is for
  macOS only (`array_bounds::CHECKED`): a draw that reads past an enabled array is `INVALID_OPERATION` at the call, in
  both versions, as in Chrome 159 on macOS; on Linux the draw runs with the driver's robust buffer access, as the
  recorded answers of Chromium 148 say.
- Tests: a table of macOS values in `engine/tests/webgl.rs` (the Linux values stay), `cfg` parts in the GPU process
  tests of `swb`; `web/tests/webgl.rs` has the macOS answers of the array check as departures on macOS only
  (`refused_on_macos`), and no longer expects `null` from `getContext('webgl')`; `web/tests/lazy_interfaces.rs` counts
  18 WebGL names. The hostile set: the new case `webgl1-hostile-draws` (`tools/swbtools/hostile_cases/webgl1.py`),
  and `webgl-draw-of-2-31-vertices` expects `INVALID_OPERATION` from its
  `drawArrays` call when `navigator.platform` names a Mac.
- Expressions with effects in shaders (ADR 0185; for the GLSL 4.10 dialect only): `swb-glsl` (`emit/effects.rs` and
  `emit/lower.rs` are new, and `emit/mod.rs` makes their analysis for that dialect only; `emit/expr.rs` shows a few
  items to them and builds the text of an index from a new value, `Bound`, with the same result). The GLSL ES 3.00
  text does not change (the unit test `the_text_of_glsl_es_stays`, and the tests of the recorded shaders).
  `swb/Cargo.toml` and `justfile` (`test-webgl`) name the new test program `gpu_process_shader_effects`:
  with the text of Linux it prints the shaders whose values differ from the
  specification's and checks only that the programs link and that the context lives.

### WebGL extensions and texture sources (ADR 0181)

New features in shared code, written on the Mac.

- `Ready` of the GPU protocol has two new fields (the extensions of the driver, the largest anisotropy), so a
  browser and a GPU process of different builds do not fit (the build id already refuses that pair).
- The GPU process tests the driver for the extensions when it starts (`gpu/src/extensions.rs`). On macOS three of
  them are core in OpenGL 4.1; on Linux the code reads the names of the driver's extension string
  (`GL_OES_texture_float_linear`, `GL_EXT_float_blend`, `GL_EXT_depth_clamp`, `GL_EXT_texture_filter_anisotropic`)
  and makes the same test textures.
- A context on Linux now offers extensions too (before: none), and sample counts for float renderbuffer formats.
  Recorded answers of Chromium on llvmpipe that name extensions were not changed; the tests that read them run with
  a recorder in place of a driver (`web/tests/webgl.rs`: two departures changed).
- `justfile`: `test-webgl` runs the new test `gpu_process_compressed`. The extension cases of
  `engine/tests/webgl_chrome_mac.rs` are `cfg(target_os = "macos")`.
- `swb-webidl`: the extended attribute `[LegacyNoInterfaceObject]`. Every generated file changed in its first line
  (the list of IDL files).
- `crates/gl-ffi/tests/data/khronos-commands.txt` was edited by hand (four `glCompressedTex*` lines, and
  `glGetBufferParameteri64v` for the pixel buffers); the tool that writes it needs a download.
- Pixel buffer objects (ADR 0181 section 3): `swb-gl-ffi` binds a buffer to `PIXEL_PACK_BUFFER` or
  `PIXEL_UNPACK_BUFFER` only inside its own functions, and checks every transfer through one against
  `GL_BUFFER_SIZE` before the driver call, on Linux as on macOS (there Mesa would answer `INVALID_OPERATION`
  itself). `BufferTarget` of the protocol has the two targets, and five new commands (131 to 135). `justfile`:
  `test-webgl` runs the new test `gpu_process_pixel_buffers`. On macOS only, an upload from the pixel unpack
  buffer does not let the driver read the buffer: the layer copies the bytes out through a mapping and uploads
  them from memory (`unpack_copy`, `buffer_bytes` in `pixel_buffers.rs`, behind `cfg(target_os = "macos")`;
  Apple's accelerated renderer reads wrong bytes after `glBufferSubData`). Linux keeps the upload from the
  buffer.
- Transform feedback (ADR 0181 section 4): shared code. `swb-gl-ffi` loads 11 more
  functions (`glGenTransformFeedbacks`, `glDeleteTransformFeedbacks`, `glBindTransformFeedback`, the begin, end,
  pause and resume calls, `glTransformFeedbackVaryings`, `glGetTransformFeedbackVarying`, `glBindBufferBase`,
  `glBindBufferRange`; all in OpenGL ES 3.0, hand-added to `khronos-commands.txt`). The layer gives the driver the
  buffers of a capture only between the begin and the end, as ranges that end inside the buffers, and refuses
  itself every draw that OpenGL ES refuses (a draw that does not fit, another mode, a draw with indices): Mesa
  would refuse most of them too, Apple's OpenGL 4.1 does not. `TRANSFORM_FEEDBACK_BUFFER` is a target that the
  layer records only, as the pixel buffer targets. `BufferTarget` and `IdKind` of the protocol have one more
  member each; nine new commands (136 to 144). `vertex.rs`: `target_serial` moved here from `mac/draws.rs` (now
  for all systems). `justfile`: `test-webgl` runs the new test `gpu_process_transform_feedback`. The probe cases
  `tf`, `tf-2`, `tf-3` of `engine/tests/webgl_chrome_mac.rs` are `cfg(target_os = "macos")`.
- Copies, mipmap levels and blits (ADR 0181 section 6). Shared code: the rules of `copyTexImage2D` and
  `copyTexSubImage*` for the float formats (`web/src/webgl/formats.rs`, `uploads.rs`), measured in Chrome on the
  Mac; `GlContext::blit` is new, and the GPU process uses it for the blits of a page. On Linux it is
  `glBlitFramebuffer` as before. macOS only: `gl-ffi/src/mac/levels.rs` (the layer generates
  mipmaps itself when the level range is not the whole chain, and sets the base level again after an image below
  it), `mac/blits.rs` and `mac/blit_math.rs` (the layer does the sRGB conversions of a blit in memory and limits a
  `LINEAR` blit to the pixels inside the read buffer), three more functions in `MacGlFunctions`, and a record of
  the target of each texture. Whether Mesa follows OpenGL ES in these points was not measured.
- Framebuffers, shader constants and deleted buffers (ADR 0181 section 6). Shared code, measured in Chrome on the
  Mac: the queries of `DEPTH_STENCIL_ATTACHMENT` (`web/src/webgl/framebuffers.rs`),
  `renderbufferStorageMultisample` with `DEPTH_STENCIL` (`renderbuffers.rs`), a `drawingBufferStorage` that the
  page cannot pay gives a smaller buffer (`drawing_storage.rs`), a deleted buffer stays at the points of the
  transform feedback objects that are not bound (`transform_feedback.rs`), and the emitter writes every built-in
  constant of a GLSL ES 3.00 shader as its value, in the GLSL ES dialect too (`glsl/src/emit/apple.rs`). macOS
  only: `gl-ffi/src/mac/deletes.rs` (a clear of the layer's own framebuffer after each delete of a texture or a
  renderbuffer, and when the page leaves a framebuffer whose sRGB image it cleared, for two faults of Apple's
  accelerated renderer) and `mac/attachments.rs` (the sizes of attached images that the page deletes).

- The messages of the GPU process have bounds for a process that misbehaves: 1 s for a whole message, 16 MiB for the
  events that the page did not ask for (`gpu-ipc/src/host/wire.rs`, `channel.rs`; ADR 0060 section 11).

### Script

- `a[i] = v` and `a[0] = v` have a short path in the interpreter, and so have the reads of a typed array
  (`js/src/object/element_access.rs`); the results are the same (test `element_writes`, checked against Node.js).

### Media

- A paused video that becomes visible between the decode of its first frame (or of the frame of a seek) and the
  update that shows it gets its pixels; before, it stayed empty until it played (`media/src/pipeline/mod.rs`,
  `newly_painted`).

### WebGL: one extension list (ADR 0183 section 1)

New features in shared code, written on the Mac.

- `swb_gpu_ipc::Extension` has 11 new names (the extensions of ADR 0180; they need nothing of the driver). The
  set is a `u64` in `Ready`, so the message did not change.
- A WebGL 1 context on Linux now offers the extensions of the general table too. Floating-point textures of
  WebGL 1 are stored as `RGBA32F` or `RGBA16F` with pixels that the browser side expands (`web/src/webgl/formats.rs`,
  `uploads.rs`), so the Linux driver gets sized formats of OpenGL ES 3.0 only.
- The IDL interfaces of the extensions have Chrome's class names (`OESVertexArrayObject`); four generated files
  have new names (`web/src/generated/`).
- The GPU process clamps `TEXTURE_BASE_LEVEL` and `TEXTURE_MAX_LEVEL` of an immutable texture
  (`gpu/src/execute/levels.rs`, hunks in `gpu/src/execute/`), on both back ends. On Linux the driver clamps
  itself (OpenGL ES 3.0.6 section 3.8.13); the values that it gets are now the clamped ones.
- Rules that changed for both versions, on both systems (ADR 0183 section 1, "Rules of both versions"): an
  incomplete cube map or a level outside the mipmap range as an attachment, `generateMipmap` of a base level
  without pixels, the feedback loop check,
  `texSubImage2D` from a canvas, the unpack flags with the packed 16-bit types, the pixels of a canvas with
  `premultipliedAlpha: false` as a texture source. Recorded answers of Chromium on llvmpipe were not changed, and
  `web/tests/webgl.rs` and `engine/tests/webgl.rs` pass with them on the Mac.
- `justfile`: `test-webgl` runs the new test `gpu_process_levels`. `engine/tests/webgl_complete.rs` is
  `cfg(target_os = "macos")`; the helpers of `webgl_chrome_mac.rs` moved to `engine/tests/common/webgl_cases.rs`.

### WebGL on `OffscreenCanvas` (ADR 0183 section 2)

New in shared code, written on the Mac. Nothing of it is in the GPU
process or in the driver code: the browser side reads the drawing buffer and resizes it with the messages that it
had.

- `OffscreenCanvas.getContext('webgl' | 'webgl2')` gives a context (`web/src/webgl/offscreen.rs`,
  `web/src/canvas_offscreen.rs`); `gl.canvas` is the union `(HTMLCanvasElement or OffscreenCanvas)` (IDL and three
  generated files). `Task::WebGlContextLost` and `Task::WebGlContextRestore` carry `webgl::Owner`, not a node.
- **Changed behaviour on both systems:** `getContext` of an `OffscreenCanvas` with a string outside
  `OffscreenRenderingContextId` throws a `TypeError` (before: `null`); `webglcontextrestored` is cancelable;
  `drawingBufferWidth` and `drawingBufferHeight` of a lost context are 0; `OffscreenCanvas` has `oncontextlost`
  and `oncontextrestored`. `web/tests/webgl.rs` expects the cancelable event now.
- `swb_canvas::Canvas::encode_allowed_of` is new (the work budget of a JPEG or WebP of a drawing buffer); the
  recorder sink of the tests has the new field `resizes`; the test document of `web/tests/common` has a canvas
  budget.
- `web/tests/webgl_offscreen.rs` runs on both systems (a recorder, no driver). The cases `offscreen-webgl-*` of
  `engine/tests/webgl_complete.rs` are macOS only.

### Canvases in messages and workers, WebGL in workers (ADR 0183 section 3)

New in shared code, written on the Mac. Nothing of it is in the driver
code or in the GPU process.

- An `ImageBitmap` and an `OffscreenCanvas` in a message (`web/src/structured.rs`, `structured/stored.rs`),
  `HTMLCanvasElement.transferControlToOffscreen()`, the placeholder canvas (`canvas/src/placeholder.rs`, new:
  two threads share a slot for the newest frame; `engine/src/document/canvases.rs`), `requestAnimationFrame`
  and rendering updates in a dedicated worker (`engine/src/workers/thread.rs`), the 2D and WebGL contexts of a
  worker (`web/idl/webgl.idl`: `[Exposed=(Window,Worker)]`).
- `swb-gpu-ipc` (`host/mod.rs`, `host/channel.rs`): a page and its workers share a `PageAccount` (the blame
  count); a channel for each worker that uses WebGL (`Channel::of_page`); limits of connected channels (8 for the
  workers of a page, 48 for a host; `HostError::TooManyChannels`). **Changed behaviour on both systems:** the
  49th connected channel of a host is refused in the browser; before, the 65th was refused by the GPU process,
  which the browser took for a crash.
- **Changed behaviour on both systems:** a worker has 4 WebGL contexts and a page 16 (`web/src/webgl/page.rs`);
  a canvas element whose control was transferred has no bitmap of its own; `structuredClone` of a canvas
  detaches it before the clone is made; `IMPLEMENTATION_COLOR_READ_FORMAT` and `_TYPE` are `null` with
  `INVALID_OPERATION` without a readable image; the members of the three extension objects of WebGL 1 make no
  error on a lost context; `getTranslatedShaderSource` keeps the source of the last compile (ADR 0183, "Rules
  of both versions that changed with this work").
- Tests on both systems: `engine/tests/webgl_workers.rs` (a real GPU process; `just test-webgl` names it), `web/tests/structured_clone.rs`, `gpu-ipc/src/host/tests.rs`, the canvas tests of
  the engine. macOS only: the cases of `engine/tests/webgl_complete.rs`. The hostile cases `offscreen-*`
  (`tools/swbtools/hostile_cases/offscreen.py`, 7) are new.
- Rules that changed after a run of all Khronos pages, on both systems, measured in Chrome 159 on macOS
  (probe cases `webgl1-sources`, `webgl1-copies`): in WebGL 1, copies between floating-point and normalized
  images are allowed (OpenGL ES 3.0 itself allows none, so a Linux driver may refuse them),
  color attachments go together when their pixels have the same number of bits, and compressed levels above 0
  need sides that are powers of two; in both versions, `texSubImage2D` takes other formats only from a canvas
  that was drawn on, and `COMPLETION_STATUS_KHR` is true on a lost context.
- Apple's software renderer only: an attribute whose divisor goes from 1 back to 0 is still read at element 0
  (roadmap backlog); the accelerated renderer is right. The heavy three.js pages (`webgl_shaders_ocean`,
  `webgl_gpgpu_water`) reach the 5 s deadline of the GPU process on the software renderer.

### Drawing

- The original's fast paths for images at whole pixels (`paint/src/raster/image_fast.rs`) use up to 6 threads for
  draws from 192 Ki pixels, and draw the opaque frames of videos too. The pixels are the same (its tests, and ours
  for videos).
- The composite of layers from 192 Ki pixels uses up to 8 threads. ADR 0162 says the pixels are the same.
- Drawing on several cores (ADR 0186) is on only on macOS. These parts of it act on Linux too:
  - a composited layer whose content changes in each frame and that has a `backdrop-filter` or a frame inside is
    drawn whole, not only where the damage is (its pixels could be wrong before);
  - a `backdrop-filter` reads the pixels up to the edge of its box, not of the part that is drawn;
  - the pixels of a mask are counted only for the rows of the strip that is drawn;
  - a video on a page with frames is placed at whole device pixels as on other pages (`FrameSource` forwards
    `rounds_size`);
  - the rasterizer takes `&swb_text::Glyphs`, not `&mut FontContext`, and `ImageSource` is `Sync`.
- Kept layers (ADR 0187): `swb_paint::scene` and `Page::render_layers` are there on Linux, but no window uses them. The
  frame oracles (`engine/tests/common/damage.rs`) and `--bench` do, so both do more work.
- The scroll of the window (ADR 0192): `MovingPage`, `Page::wheel_moved` and `Page::draw_ahead` are there on Linux, but no window uses
  them. The scroll indicators of the viewport come from a new function with the same rectangles, and the page counts its
  `wheel` listeners.
- The window of Linux decodes images on other threads too and shares its turns (ADR 0188). The pixels are the same; the
  `load` event of an image comes after its decode, as before, but no longer in the order of the responses. Runs without a
  window are unchanged. Not measured on Linux.
- An image that arrives no longer always drops the layout (ADR 0189). The boxes are the same; there are fewer layouts.
- A layout takes results of the last one (ADR 0190). It is the same as a layout from nothing, except on a page at a limit of
  the work of a layout. Two things make some boxes different from before: the definite height of a container that measures a box does not count inside that box or for the
  columns of a table in it (before, it did or did not, depending on who asked first), and the place of a block or line is
  computed from the content before it, not from its position in the formatting context, which can round to another
  neighbour in the last bit.
- The styles after a change are those of a full computation, as before, but fewer elements are computed (ADR 0197). Three cases were wrong
  before and are right now: a child that a script removes before its parent loses a class that a `:has()` rule reads; the siblings (`+`, `~`)
  of a removed child of a shadow root; and `:focus-within` and `:hover` above a node that leaves a shadow root. One case was wrong in the
  full computation: on a page that ends with a shadow tree, the rules of the page did not apply to the copies of `<use>` elements.
- A running transition goes on when a script removes the rule with `transition`, and `transition: none` ends it, also if other elements
  have the same rules (ADR 0198). Before, such an element took the style of a sibling and showed the end value at once.
- The text of fields and selects ends at the content box, `text-overflow: ellipsis` cuts it, and `::placeholder` has a box to which opacity,
  transforms, background, border, padding, shadow, outline and text decoration apply (`layout/src/control/parts.rs`).
- A text field and a select have the height of a line of their first font, also when the text has characters of another font (Chinese, emoji)
  or the field shows a placeholder with another font, line height or padding;
  the placeholder is on the baseline of the value. A line height that is not greater than the font size (`line-height: 1`) does
  not apply to a text field (`layout/src/control.rs`, measured in Chrome 159). Only on macOS: a select takes a line height only with `appearance: none`.
- A loader that goes ends its threads: the one for navigations stayed before, one for each closed page
  (`net/src/loader.rs`, `Drop`).
- The window reaches its page through `View` and `Host` (`swb/src/gui/`, ADR 0191). On Linux the page stays on the thread of the
  window and each order runs at once, in the place of the call before. The storage, the group of windows and the zoom of
  the hosts have locks now, where they had `RefCell`s. Checked with the compiler only (the code of the window with the conditions
  for macOS turned off), not in a window of Linux.

### Command line, logs, tools

- The frame log has a new field `moved=` between `full=` and `rects=` (`swb/src/gui/framelog.rs`). `tools/swbtools/media_gui.py`
  reads lines with and without it.
- `--bench`: the stage `scroll` renders the damage only; the old meaning is in the new stage `scroll_full`. Old numbers of
  `scroll` cannot be compared (`swb/src/bench.rs`, read by `tools/swbtools/perf.py:89`). The stages `animation_layers` and
  `scroll_layers` and the numbers `layers` and `layers_bytes` are new (ADR 0187).
- The automation server answers a request whose page ended with the error "the page is gone"; before, it closed the connection.
- The text of `--help` for `--js` and the audio option changed. No option was added or removed.
- `.cargo/`, `deny.toml`, `.github/`, `CLAUDE.md`: no change. `justfile`: only the new recipe `app`.
- Hostile set: new groups `editing`, `offscreen` and `webgl1`; `canvas-many` keeps its canvases, because dropped ones
  are freed now. `tools/ffmpeg/build.sh`: other commands for size and checksum, meant to give the same result.

### Linux window

The code of the window was rebuilt around tabs (`gui/mod.rs`, `tabs.rs`, `pointer.rs`, `compose.rs`, `screen.rs`). With
`BROWSER_UI` false it looks and acts as before: toolbar of 40 px, one page, softbuffer. On an X server without
a screen (Xvfb) the first view of a local page, with the toolbar, equals the original's in every pixel, and
`swbtools gui-pointer-lock` and `gui-latency` pass.

### Changed tests

- Most changes remove an entry from a list "swb does not have this" (automation, engine and web tests), because the feature exists now.
- Changed expectation: the test that `strokeText` draws nothing (replaced), `document.fonts` (replaced), `web/tests/performance.rs`.
- Weaker or wider: `web/tests/lazy_interfaces.rs` heap of a new runtime 520,000 to 530,000 bytes;
  `engine/tests/media_element.rs` `buffered` between 3 and 9 s instead of equal within one block; `focus_fixup.rs`; one more
  wait in `slow_replay.rs`.
- `m22_exit.rs`: the counts of departures are 51 and 21 (before 53 and 27).
- `js/tests/builtins_binary.rs`: the NaN bits depend on the processor (`aarch64`).
- `js/tests/builtins_intl.rs`: `other_locales_are_english` runs only outside macOS.
- `engineio_polling.rs` and `onefm.rs` have new expected values, but their fixtures are only on the Linux machine: **never run**.
- Expected values now come from two browsers: Chromium 148 (the original) and Chrome 159 on macOS (the port).

### New dependencies (licenses read in the crates)

| Crate | Where | License |
|---|---|---|
| `icu_collator`, `icu_list`, `icu_locale`, `icu_plurals`, `icu_segmenter` `~2.3` with their data crates, `fixed_decimal` 0.7 (Cargo.toml:60-65) | All systems, `swb-js` | Unicode-3.0 |
| Pulled in by them: `core_maths`, `libm` / `utf16_iter`, `utf_types`, `write16` | All systems | MIT / Apache-2.0 OR MIT |
| `crc32fast` 1.5 (in the tree before) | All systems, `swb-idb` | MIT OR Apache-2.0 |
| `core-text` 20.1, `core-foundation` 0.9 | macOS only | MIT OR Apache-2.0 |
| `stacker` 0.1 with `psm` / `ar_archive_writer`, `object` | macOS only | MIT OR Apache-2.0 / Apache-2.0 WITH LLVM-exception, Apache-2.0 OR MIT |
| `objc2` 0.6, `objc2-*` 0.3, `raw-window-handle` 0.6 (in the tree before), `block2` 0.6 | macOS only | MIT; Zlib OR Apache-2.0 OR MIT |

- New direct uses of crates that were there: `tungstenite` and `rustix` (now always, features `event`, `fs`) in `swb-net`; `flate2` in `swb-js`
  and `swb-web`; `image` in `swb-text`; `serde` in `swb`; `unicode-normalization` in `swb-engine`.
- `softbuffer` moved to "not macOS".
- Updates: `url` 2.5.9, `form_urlencoded` 1.2.3, `rustls-webpki` 0.103.17, `rustix` 1.1.7, `serde_json` 1.0.157, `libc` 0.2.192.
- All licenses are in the allowed list of `deny.toml`. `~2.3` pins ICU4X on purpose (CLDR 48, as Chrome 159).
- Size: the shell `swb-js` grows from 5.0 to 10.7 MB (ADR 0166); the size of `swb` was not measured.
- New profile setting `[profile.dev.package.swb-wasm] opt-level = 3`.

### New threads and requests on Linux

One thread for open sockets, up to 6 for handshakes (`net/src/websocket/mod.rs:63`), one for navigations (front ends with downloads only), one for IndexedDB files
(only with a folder). Limits: 64 sockets a page, 128 a process.

## What the original has on Linux and macOS lacks or does differently

| Topic | State on macOS |
|---|---|
| WebGL (feature `webgl`, crates `gl-ffi`, `gpu`, `gpu-ipc`, `glsl`, GPU process) | Works on another backend (ADR 0179): CGL and OpenGL 4.1 core in place of EGL and OpenGL ES 3.0, a bounds check of every draw in place of robust buffer access, POSIX shared memory in place of sealed memfds, a watch of the physical footprint (5 GiB) in place of `RLIMIT_DATA` (3 GiB), shaders in GLSL 4.10. What a page sees is the same but the driver's limits (16 texture units a stage; Mesa 32; `UNIFORM_BUFFER_OFFSET_ALIGNMENT` 256; Mesa 16) and the differences that ADR 0179 and ADR 0180 list. Uniform buffers: the layer checks the blocks of every draw and keeps the storage of every buffer at a multiple of 16 bytes (ADR 0180 section 4). The tests run on Apple's software renderer in place of llvmpipe; the probe tool, the hostile runner and `just check-webgl` do not run (docs/testing.md, "WebGL on macOS") |
| PipeWire | Replaced by Core Audio. `media-ffi/tests/pipewire.rs` is off; `coreaudio.rs` has 1 test, run by hand |
| Sanitizers (`just media-asan`, part of `just check-media`) | Not usable; the sound output alone was checked by hand |
| `just check` | Not usable (docs/macos-port.md, "Build and run"); test crate by crate |
| `just check-all`, `just t`, `just test-crates`, `just job`, `just wait` (ADR 0078) | Not tried: they need `uv`, and some of them tools of Linux. `just check-macos` takes their place |
| `.claude/settings.json`: a hook of Claude Code that refuses commands that sleep (ADR 0078) | Left out. A hook runs a program of the repository on the machine of whoever works in it, and its advice (`just job`) does not work here. The program itself, `tools/hooks/no_sleep.py`, is in the tree and nothing calls it |
| Memory limit of tests (`.cargo/run-capped`, systemd) | No limit: without systemd the script starts the program directly |
| fontconfig tests (`text/tests/fontconfig_bundled.rs`, 2 tests) | Not compiled |
| Python tools for the window (`gui_latency`, `live_gui`, `media_gui`, `xinput`, `pw_private`, `procfs`) | Made for X11/Xvfb, PipeWire and `/proc`; not tried. Instead: `window.*` of the automation server |
| Input methods | Linux: in text fields and editable content of a page (from the original). macOS: dead keys, and compositions: text fields, the address field and the find bar show the text with an underline, scripts see only the result in a text field |
| Primary selection (middle-click paste source) | Linux only (`gui/mod.rs:1464`) |
| Fonts: PingFang, the fallback of rare characters | Known gaps, see docs/macos-port.md |
| Local fixtures (`fixtures/js/`) | Most are not on the Mac, so tests that need them skip |
| CI | No macOS job; the workflow runs only for `main` and pull requests (`.github/workflows/ci.yml:5`) |
