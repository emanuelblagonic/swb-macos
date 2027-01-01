# The macOS port

The port of swb to macOS on Apple silicon (`aarch64-apple-darwin`). Measured
on macOS 26.4 with Rust 1.99.

## State

| Part | State |
|------|-------|
| Release build | works, with and without `media` and `webgl` |
| Window | opens, loads and shows pages |
| System fonts | work (Core Text, ADR 0006 "Update (2026-12-22)") |
| JavaScript, headless | works |
| JavaScript in the window | works; on by default in the application, off by default on the command line, as on Linux |
| Application (`swb.app`) | works, for the machine that built it |
| Emoji | in color, with the sizes of Chrome |
| Threads | each page has its own, so a slow page stops neither the window nor the other tabs (ADR 0191) |
| Scrolling | the window moves the kept layers itself, also while a script of the page runs (ADR 0192) |
| Memory of a page | elements that a page removed and that nothing reaches give theirs back (ADR 0196) |
| Styles | a change restyles only what its rules can reach, also in shadow trees (ADR 0197); a sheet that arrives and a query container that changes too (ADR 0198) |
| Rows, columns and grids | flex and grid containers align and size their boxes as Chrome does (ADR 0200), also with size keywords, aspect ratios and percentage heights (ADR 0202) |
| `@scope` | works, with its interface for scripts (ADR 0201) |
| Gradients | the color spaces of CSS Images 4, and the angle toward a corner, as in Chrome 159 (ADR 0206) |
| Math in styles, colors made of other colors | `round()`, `sin()` and the other functions, relative colors, `contrast-color()` (ADR 0208) |
| Animations that follow the scroll offset | `animation-timeline: scroll()` and `view()`, named timelines and ranges (ADR 0210) |
| Entry and exit animations | `@starting-style`; dialogs and popovers stay until their transitions end (ADR 0211) |
| `inert` | the attribute and the property `interactivity` act (ADR 0211) |
| Inline SVG | markers, nested `<svg>`, `switch`, geometry from CSS, `transform-box`, `paint-order` (ADR 0213); gradients, patterns and masks (ADR 0194); `filter` elements, also on boxes of HTML (ADR 0215); `image` elements (ADR 0216); text on paths, its lines, lengths and baselines, and the methods that measure it (ADR 0217) |
| Underlines and other lines of text | place, thickness, styles and gaps around letters as in Chrome 159 (ADR 0218) |
| HTML in SVG | `foreignObject` in inline SVG and in SVG images: labels of diagrams, pages drawn into a canvas (ADR 0225) |
| Images that do not load | an icon, the `alt` text and a frame as in Chrome 159; image buttons show their picture (ADR 0224) |
| Justified text and tabs | `text-align: justify` with `text-align-last` and `text-justify`; tab stops with `tab-size` (ADR 0219) |
| List markers | every predefined counter style, `@counter-style`, `symbols()` and strings, and the triangle of `details` as in Chrome 159 (ADR 0220) |
| Synthetic bold | where and how Chrome 159 makes it; the system says which fonts are bold (ADR 0006, update of 2027-01-01) |
| Text in SVG images | the badges of a README; images with text are drawn by swb itself, with the fonts of the system (ADR 0217) |
| Icons in web components | gradients, masks, clip paths and `<use>` find their elements in the shadow tree (ADR 0204) |
| Web components in the HTML of the server | `<template shadowrootmode>` becomes the shadow root while the page is parsed (ADR 0205) |
| Drawing | kept layers, put together with Metal (ADR 0187); what is new is drawn on 8 cores (ADR 0186); images are decoded on 4 threads (ADR 0188) |
| Keyboard | the keys of macOS (README "Use") |
| Tabs, menu bar, context menu, find in page, zoom, search from the address field, dark mode | work (ADR 0163) |
| History, bookmarks, downloads, cookies and logins that stay | work (ADR 0164) |
| `alert()`, `confirm()`, `prompt()` | ask the user; the third button from the second dialog on stops them |
| `Referer` header, `Referrer-Policy` | sent and followed (ADR 0064) |
| `Sec-Fetch-*` headers | sent (ADR 0064) |
| `WebSocket`, `EventSource`, `BroadcastChannel` | work in pages and workers (ADR 0072, ADR 0165) |
| Sign-in windows (`window.open`, `opener`, messages between tabs) | work (ADR 0171); no real provider was tried |
| `indexedDB` | works in pages and workers; the databases stay in the profile (ADR 0169) |
| WebAssembly | works in pages and workers, with an interpreter (ADR 0170); 2 to 12 times the time of V8 |
| HTTP cache | in the window only (ADR 0172) |
| Animations from scripts, smooth scrolling, scroll snap, 3D transforms, conic gradients, masks, multi-column layout | work (ADR 0076, ADR 0077, ADR 0079, ADR 0175) |
| Gradients, patterns and masks of inline SVG, also masks and clip paths on boxes of HTML | work (ADR 0194) |
| `<select>` | its list opens as a menu of macOS |
| Number, date, time, color and file fields | arrows, entry by parts, the calendar, clock and color panel of macOS; the button of a file field, with `::file-selector-button` (ADR 0195) |
| `contenteditable`, `designMode`, `execCommand` | typing, formatting, undo, clipboard and dead keys work (ADR 0073, ADR 0168); no drag and drop of text, no spell check |
| `<input type=file>` | the panel of macOS; up to 64 MB for a file and 256 MB for a page |
| Sound and video in pages | work in a build with `media` (Core Audio, FFmpeg 9.0.2): MP4, WebM, YouTube, videojs.org and a radio stream were played; AV1 files too (ADR 0207), and HEVC files through the decoders of the system (ADR 0209) |
| WebGL 1 and 2 | work in a build with `webgl` (the application has it): the system's OpenGL 4.1 through a GPU process (ADR 0179). More than the original has: uniform buffers, GLSL ES 1.00 and WebGL 1 (ADR 0180), all texture sources, pixel buffers, transform feedback, the storage of the drawing buffer (ADR 0181), extensions of both versions, `OffscreenCanvas` and dedicated workers (ADR 0183), shader expressions that Apple's compiler gets wrong (ADR 0185) |

## Build and run

```sh
cargo build --release -p swb --target aarch64-apple-darwin
target/aarch64-apple-darwin/release/swb --js https://senko.net/
```

As an application, for a double click in the Finder:

```sh
just app        # or tools/macos/bundle.sh; makes out/macos/swb.app
```

It installs nothing. Drag `swb.app` to the Applications folder to keep it.

For sound and video, build FFmpeg once before `just app`:

```sh
just ffmpeg     # or tools/ffmpeg/build.sh; downloads 12 MB from ffmpeg.org
```

The script checks the pinned size and SHA-256 of the download and writes only
to `out/ffmpeg/`. `just app` turns on the feature `media` when it finds this
build.

Homebrew is not needed. `just check` does not run on macOS: its recipes need
tools of Linux. `just check-macos text layout` (or `tools/macos/check.sh`) checks the
crates that you change: format, clippy, licenses and their tests. `just
check-macos all` takes every crate that builds on macOS.

WebGL needs no library of ours: `--features webgl` builds on macOS as it is,
and `just app` turns the feature on. `just check-macos` builds with it and
runs the WebGL tests on Apple's software renderer; `just check-macos webgl`
takes the crates of `just check-webgl` (docs/testing.md, "WebGL on macOS").
`SWB_WEBGL_RENDERER=software` (or `accelerated`) names the renderer of the
GPU process; without it the accelerated renderer is first.

## Decisions

- **Font binding**: the crate `core-text` 20.1, not `objc2-core-text`
  (needs `unsafe`) and not a newer `core-text` (second copies of
  `core-graphics` and `core-foundation`). Upgrade it together with winit.
- **Font rules**: those of Chrome on macOS, measured with text widths, not
  the Linux families. Pages look as their authors on a Mac see them.
- **Descriptions from the font files**: Core Text finds the files; the
  shared code of `swb-text` reads weights, styles and names from them.
- **No page text to Core Text**: a font name of a page could make macOS open
  a font download dialog and block the browser. Only installed names go to
  Core Text; the names of the fonts that macOS does not list (Times,
  Courier, rare scripts) come from the system's font files (ADR 0006).
- **Line height**: Times, Helvetica and Courier get Chrome's taller ascent
  (15 % of ascent plus descent), on macOS only (ADR 0006).
- **System font**: its optical size and tracking follow the font size, as in
  Chrome, on macOS only (`text/src/system_ui.rs`, ADR 0006).
  `font-stretch` is its width axis, and `ch` and `ex` follow the size too.
- **`-apple-system`** is no family, as in the installed Chrome: the next name of
  the list counts. Other systems keep it as `system-ui`
  (`APPLE_SYSTEM_IS_GENERIC` in the style crate).
- **Fallback**: Times first, then Core Text's list for the first font of the text
  (ADR 0006).
- **Input methods**: text fields, the address field and the find bar show the
  composed text with an underline in the place of the selection
  (`TextEdit::set_composed`); the text itself changes at the end. The window of the
  candidates and the menu of accents get the place of the caret
  (`Page::caret_area`, `App::place_candidates`).
  When the focus leaves, at a click and at another tab the composed text stays and
  the input method starts again. A password field allows keyboard layouts only
  (`swb_macos::allow_only_layouts`), so that no window of candidates shows the
  password. `set_ime_allowed(false)` would do it too, but winit then loses the
  accent of dead keys.
- **Font smoothing**: text is as thick as in Chrome on macOS, where the system
  makes it 15 to 30 % heavier (`text/src/smoothing.rs`, ADR 0006).
  `-webkit-font-smoothing: antialiased` gives plain text. It depends on
  `FontContext::mac_rules`, so tests with the bundled fonts keep their pixels.
- **Positioned boxes on a line**: `text-align` moves a box without offsets that
  starts a line, as in Chrome (ADR 0067). apple.com centers its video so. A line
  next to a float whose position is not known yet, and right-to-left lines,
  still differ.
- **Refresh**: a page follows its own `<meta http-equiv=refresh>` (ADR 0064). A delay of at most 1 s replaces the
  history entry, a longer one adds one, as in Chrome. The header `Refresh`
  counts too, also in frames: the shorter delay wins, then the
  element.
- **Device pixels**: on a Retina screen, line metrics, half leading, border
  widths, text and scroll offsets round to device pixels, as in Chrome. The
  port had its own way for this; since the merge of the original's M24 it uses
  the original's (ADR 0063 section 5), with the rules of Chrome on macOS for
  fonts (ADR 0006, "Device pixels").
- **Zoom**: the zoom of the original (M24) took the place of the port's own.
  The tabs share the zoom of each host and the profile keeps it (ADR 0163).
  A zoom while a page loads goes to the new site once its response head is in,
  as in the original; `HttpClient::fetch` notes that head also for a navigation
  that could be a file to save.
- **List symbols**: `disc`, `circle` and `square` are drawn as shapes with
  Chrome's size and place (`layout/src/list_symbol.rs`). A marker with its
  own `content` stays text.
- **Form controls**: text fields, text areas and selects have Chrome's sizes
  on macOS (`layout/src/control.rs`), and the arrow of a select is thinner.
- **Rules of layout by the font context**: list symbols and the sizes of
  controls follow macOS only with the system fonts
  (`FontContext::mac_rules`), so the layout tests, which use the bundled
  fonts, expect the same numbers on every system.
- **Emoji**: read from the file one by one, not loaded whole (190 MB); ADR
  0006.
- **PingFang**: left out, because its outlines are in the undocumented
  `hvgl` table. Hiragino Sans GB and Heiti TC take its place.
- **`fontconfig_bundled` tests**: not compiled on macOS, because system mode
  does not use fontconfig there.
- **Application**: a script packs the release binary, `Info.plist` and the
  icon (`tools/macos/`). The signature is ad hoc: other machines refuse the
  application. The icon file is made from `icon.svg` (Chrome's screenshot,
  `sips`, `iconutil`).
- **JavaScript in the application**: on, because the Finder passes no options
  and the application is for browsing (`crates/swb/src/bundle.rs`).
- **Keys**: Command takes the place of Ctrl for the browser's shortcuts. The
  page translates the editing and scrolling keys of macOS after their events
  (`crates/engine/src/page/mac_keys.rs`), so scripts see the pressed key.
  Ctrl keeps its meaning from Linux in the page (Ctrl+A selects all), so that
  the tests hold on both systems.
- **Dead keys** come through winit's input method events, which are on only
  on macOS.
- **WebGL**: the GPU process of the original, on the OpenGL 4.1 core profile
  of macOS through CGL, not on EGL and OpenGL ES (ADR 0179). The layer
  `swb-gl-ffi` makes up what OpenGL ES 3.0 has and OpenGL 4.1 lacks, above
  all the bounds check of every draw; the shader checker writes GLSL 4.10;
  shared memory is POSIX shared memory. No ANGLE and no Metal backend: the
  first is a large C++ dependency, the second a new renderer. Apple has
  deprecated OpenGL and still ships it.
- **Sound**: Core Audio behind the C functions of the PipeWire output, in
  `media-ffi/csrc/coreaudio.c`, not a Rust crate (ADR 0047 "Update
  (2026-12-22)").
- **Window**: the page is divided into layers whose pixels are kept, and Metal
  puts them together with the toolbar (ADR 0187). A video or a canvas is a layer of its own (ADR 0212). Without Metal, frames go to
  the window server in shared memory (ADR 0162).
- **Drawing**: what is new is drawn in bands on 8 cores (ADR 0186).
- **Frames**: the page has the rate of the display, up to 60 Hz (ADR 0187).
- **Threads**: each page has a thread of its own, and the window never waits for a
  page (ADR 0191). A process for each page is the next step of the same way; it is also
  what a sandbox needs. `SWB_PAGE_THREADS=off` runs all pages on the thread of the window, as on Linux.
- **Scrolling**: the window moves the kept layers under the fingers and tells the page how far (ADR 0192), except where a
  listener can cancel the wheel or something else scrolls. `SWB_WINDOW_SCROLL=off` leaves it to the page.
- **Images**: other threads decode them before their load ends, and a turn of the window
  spends about 8 ms on responses, so that images do not stop a scroll (ADR 0188).
- **Browser UI**: tabs, menus and the find bar are on only on macOS, so that
  Linux behaves as before (ADR 0163). What follows a web specification
  (`window.open`, `document.hidden`) is in the engine for all systems, but
  opens windows only where the shell takes them.
- **Profile**: JSON files in `~/Library/Application Support/swb`, cookies not
  encrypted (ADR 0164).
- **Search**: DuckDuckGo (ADR 0163).
- **Sliders, `<progress>`, `<meter>`**: drawn by swb on macOS, with sizes and
  colors measured in Chrome 159 (`forms/bars.rs`, `page/range.rs`). The steps
  of the page keys (a tenth of the range) and the order of `change` and
  `click` at the release were not measured. User-agent rules that only macOS
  has are in `ua-macos.css`.
- **`accent-color`**: all systems parse it; only macOS draws with it.
- **Dialogs of pages**: a system alert that stops the whole application, not
  only its tab, because all tabs run on one thread. The title names the
  origin that asks, also when its tab is not the one in front. "Block
  Dialogs" holds until the tab goes to another site or the user goes to an
  address, back, forward or reloads. Elsewhere,
  and headless, they are dismissed as before.
- **`Referer`, `Sec-Fetch-*` and `Upgrade-Insecure-Requests`**: at first on macOS only, because
  they change what sites see; on all systems since the original has them (ADR 0064).
  facebook.com refuses navigations without them.
- **Features that the original took from this port** (its M25 to M29): since the merge of
  2026-12-29 this repository has the original's version, because it was measured
  again and reviewed there, and one version is easier to keep. What the original left out
  was put back on top of it; docs/port-differences.md has the list.
- **Clipboard**: the page gets Command with C, X and V as keys first (`keydown`, then `copy`,
  `cut` or `paste`), as in Chrome. The window and all tabs share one connection to the
  clipboard (`swb/src/gui/clipboard.rs`).
- **Undo in a text field** selects the text that comes back, as Chrome does on macOS; on Linux
  the selection from before the edit returns, as in Chromium 148.
- **Wheel and trackpad**: since the merge of M28 a notch of a mouse wheel moves the page over some
  frames (ADR 0077 section 13). On macOS only events that count lines are notches; events in
  pixels (a trackpad, a mouse with fine steps) move the page at once, also without phases, so
  that it stays under the fingers (`wheel_notches` in `swb/src/gui/mod.rs`).
- **Languages of `Intl`**: `DateTimeFormat`, `NumberFormat`,
  `RelativeTimeFormat`, `DurationFormat` and the `toLocaleString` methods have
  77 locales on macOS only (`swb_js`: `intl::locale::EXTENDED`), because
  results of existing calls must not change on Linux. The same constant
  gates what else would change there:
  - `localeCompare` uses its `locales` and `options`;
  - `Array.prototype.toLocaleString` and the one of typed arrays pass `locales`
    and `options` to the elements;
  - English numbers with a currency code and no digit have no space (`USDNaN`,
    `-USD∞`; Linux writes `USD NaN`);
  - English compound units without a name of their own use the short forms of
    their parts (`5 MB/s`; Linux writes `5 megabyte-per-second`).

  Set the constant to `true` to have all of it there. On all systems: the other
  constructors with all locales, and the new options of the existing ones
  (`notation`, the rounding options, `formatRange`, and `dayPeriod` of
  `DateTimeFormat`, which had no effect before) (ADR 0166).
- **HTTP cache**: only the window on macOS has one (`make_fetcher` in
  `crates/swb/src/main.rs` calls `NetworkFetcher::with_cache`), in memory and in
  `cache/` of the profile. All other uses (Linux, headless, replay, recording) load
  each file each time, so measurements and tests count the same requests as before.
  Preload links work on all systems, and there `<script crossorigin>` needs the CORS
  header of the server, as the standard says (ADR 0172).
- **Words divided at the ends of lines**: `hyphens: auto` uses the dictionaries of
  the system (ADR 0223), as Chrome does on macOS. The lines are those of Chrome in
  97 of 100 measured texts. Linux has no dictionaries in swb.
- **User agent string**: Chrome's on macOS (ADR 0030 "Update (2026-12-22)").
- **Main stack**: the linker gives the `swb` binary a main stack of 16 MiB
  (`crates/swb/build.rs`), the size of a page thread. `ulimit -s`
  has no effect on such a binary, so its limit is not a check on macOS. Since the
  pages have threads (ADR 0191), this counts only with `SWB_PAGE_THREADS=off`.
- **Stack check**: the crate `stacker` asks the thread for its real stack.
  The limit of 8 MiB stays. Reading the size from the Mach-O header of the
  executable needs no crate, but more code, and it tells what was asked for,
  not what the thread has.

## How JavaScript in the window was checked

The window ran with `--js --remote-port 0`; requests of the automation server
are handled in the window's event loop, on the main thread. A local page
counted three clicks and its timer, ran a microtask, and recursed through
plain calls, `map`, proxies, `toString` and nested parentheses until the
engine's `RangeError`, without a crash; 5,000 nested JSON arrays and 20,000
nested groups of a regular expression parsed. The same
with `ulimit -s 4096`. Wikipedia's scripts ran without a console message.
The pictures come from `page.screenshot`, not from the screen.

No automatic test guards the link setting. By hand, this must print `stacksize 16777216`:

```sh
otool -l target/aarch64-apple-darwin/release/swb | grep stacksize
```

## Not checked

- Linux on x86-64, on a real GPU and in a real desktop session. The checks of
  the original ran in a container on 2026-12-25 (aarch64, llvmpipe;
  docs/port-differences.md, "What changes on Linux"). They did not run again
  after the merges of 2026-12-29, 2026-12-30 and 2027-01-01; only the window code was compiled and linted
  as on Linux.
- The signature of the FFmpeg download: the machine had no `gpg`
  in its `PATH`. The pinned SHA-256 was checked.
- A listener: swb played with sound to the built-in device at 3 % volume, but
  the check is what Core Audio took, not what was heard. Other output devices
  were not tried. The sanitizers ran only over the sound output alone, by
  hand (`just media-asan` is for Linux).
- The hostile-page set on macOS (the Python tools need Linux), its pages for a
  build with media, and the security advisories of cargo-deny (its checks of
  licenses, bans and sources pass).
- WebGL in the window by eye, and on any other Mac than the one of the port
  (Apple silicon, macOS 26).
- The window on the graphics card (ADR 0187): what the glass of the display shows (the checks read the pixels of the
  card), a change of the window size by hand, a minimized or covered window, a real failure of the graphics card, and a display with more than 60 Hz.

## Open problems

Found on the way and not fixed:

- **Stalls in a scroll.** Images do not cause them any more (ADR 0188). What is left: the first drawing of a large SVG
  background, up to 0.2 s. A script that asks for sizes in a loop costs 1 to 3 ms each time on a large page (ADR 0190; 20 ms
  before): the box tree is built anew (roadmap, "Performance").
- **WebGL.** What is open is in the roadmap ("WebGL" in the backlog). What a
  page meets first: no BPTC, ETC and ASTC textures (Apple's OpenGL has none),
  no `WEBGL_multi_draw`, no `OES_draw_buffers_indexed`, 6 draw buffers (Chrome:
  8), no WebGPU. Pages whose scripts compute much for each frame are slow,
  because the JavaScript engine is an interpreter (the aquarium with 5,000
  fish: 26 frames a second, Chrome 61).
- **Small differences at 2 device pixels per CSS pixel** (Retina). Animated
  border widths still snap to whole CSS pixels. With an explicit
  `line-height`, 21 of 240 measured lines with superscripts or subscripts
  differ by one device pixel.
- **Controls.** The parts of sliders and progress bars cannot be styled
  (`::-webkit-slider-thumb`, `::-webkit-progress-bar` and the like). A
  progress bar without a value stands still.
  The texts of date fields are in English, and the pieces of a date cannot be
  styled (`::-webkit-datetime-edit-…`).
- **Keyboard.** A dead key gives scripts no `keydown`. In
  a read-only text field, Command with the left and right arrows moves in the
  history, not in the field.
- **Input methods.** Scripts do not see a composition in a text field: the value
  changes at the end, without composition events. The composed text has one
  underline, not a thicker one for the part that is being converted, and none in
  editable content. Nobody has tried a real input method in the window: that the
  candidates follow the caret, that a click ends the composition also for the input
  method, and that a password field changes to a keyboard layout.
- **`ex` of Times** is 0.4536 em, in Chrome 0.4487 em.
- **Skia** (the font). Its weight axis goes from 0.48 to 3.2, not from 100
  to 900. swb clamps 400 to 3.2, so its text is always black.
- **Color glyphs of web fonts** (COLR, CBDT, SVG) are not drawn, on any
  platform. `text-shadow` on an emoji draws a second emoji, not a shadow.
- **A slow page.** It does not stop the window or the other tabs (ADR 0191), and the wheel and the trackpad scroll it
  while its script runs (ADR 0192). The keys, the scroll bar, and scroll containers and frames inside the page still wait for the
  script.
- **Tabs.** `storage`
  events do not go from tab to tab. The find bar
  marks only the current match. The page does not see the keys that the menu
  bar takes, except those of find, reload and "select all".
- **`Referer`, the rest** (ADR 0064 lists more). The `Origin` header does not depend on the
  policy. `document.referrer` does not follow a policy that a redirect sets
  (the header does), and a worker does not take the policy of its script's
  response. `new Request(url, {referrer})` keeps a referrer of another origin
  in its property; the request does not send it.
- **`Sec-Fetch-*`, the rest.** A request that a style sheet makes counts as one of the
  document, not of the sheet. Navigations of a frame and
  the first one of a new tab never say `Sec-Fetch-User`.
- **Fallback.** Rare characters after the end of Core Text's list, Chinese and
  Indian scripts in the system font, and texts that mix symbols can get another
  font than in Chrome (ADR 0006, update of 2026-12-23).
- **Hoefler Text.** `font-family: "Hoefler Text"` takes the face of its ornaments
  (`Hoefler Text Ornaments.ttf`), so its text comes from the fallback.
- **Names of the system font.** In Chrome, `blinkmacsystemfont` in small letters
  is unknown, and `"system-ui"` in quotes is the system font; in swb it is the
  other way round.
- **Cost of the first fallback.** The first character that the fallback
  order does not have, and the first `local()`, read all installed fonts'
  tables (0.5 s). A character that no font has is looked for in all faces,
  about 0.5 ms for each different character.
- **Leak in `core-text` 20.1.** Each lookup of a family leaves about 3 KB.
  The family cache of the font context limits it to one lookup per name.

## Next steps

WebGL was completed on 2026-12-24 (docs/devlog.md), with nothing half done.
Candidates for the next round:

1. A sandbox: a process for each page instead of a thread (ADR 0191 says what is missing).
2. A person uses the browser for some days: sign-in with a real account, files,
   sound, menus. No automatic check covers these.
3. What pages miss most: the value interfaces of SVG
   (`x.baseVal`), `visualViewport` and `document.open()` after the load.
4. Interfaces that are missing whole (checked with `typeof` on 2026-12-23):
   video calls (`RTCPeerConnection`, `navigator.mediaDevices`), passkeys
   (`navigator.credentials`), `AudioContext`, service workers with `caches` and
   push, `Notification`, `geolocation`, `navigator.locks`, `SharedWorker`,
   `SharedArrayBuffer`, view transitions, `CSS.highlights`, `navigation`,
   `scheduler`, `trustedTypes`, `cookieStore`, speech, `TouchEvent`,
   picture-in-picture, WebGPU.
5. Safety and distribution: all tabs run in one process, cookies
   are not encrypted, there is no sandbox and no signature of a developer, so
   other Macs refuse the application.
6. Large projects: a compiler for JavaScript and WebAssembly, WebGL over Metal if Apple
   removes OpenGL,
   vertical and right-to-left text.
