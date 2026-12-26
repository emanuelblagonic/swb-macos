# Ground rules

These are the project owner's requirements. They apply to all work in this
repository. Read them before you start work.

## Roles

- The owner does not read or write code. Claude (the AI agent) writes all code,
  designs the architecture, and maintains the project over time.
- The owner cares about the end result: a usable web browser.
- The owner verifies results from time to time, usually when a target page is
  reported as done. Do not depend on manual verification otherwise.

## Requirements

1. **Technology.** Any language, framework or library is acceptable.
2. **Code quality.** The code must stay maintainable. Refactor when necessary.
   Use tests, linters and other automated quality tools.
3. **Goal.** Real websites must be usable. Official conformance suites (WPT,
   CSS tests) are optional tools, not goals.
4. **Libraries.** General-purpose libraries are allowed: URL parsing, image
   decoding, HTTP, HTML and CSS *syntax* parsing into an in-memory
   representation, and similar. Browser engines (Gecko, WebKit, Blink, Servo)
   and JavaScript engines (V8, SpiderMonkey, QuickJS, Boa, etc.) are not
   allowed. The browser itself must be written in this repository.
5. **License.** The project is MIT-licensed. All dependencies must be
   compatible. See [ADR 0003](adr/0003-dependency-policy.md).
6. **Inspiration.** It is permitted to read other code for ideas. Do not copy
   it. Respect its license. Record every source of inspiration in
   [credits.md](credits.md). Exception since 2026-10-07: agents do not
   read the source of other browsers, rendering engines, JavaScript
   engines or their ports ([ADR 0021](adr/0021-code-derived-from-other-projects.md));
   behaviour is measured in Chromium. The study memos of
   [ADR 0025](adr/0025-javascript-approach.md) are the one route for
   JavaScript engines.
7. **Documentation.** Keep a detailed record in commit messages and in the
   repository: ADRs, plans, analysis, documentation, development log.
8. **Maintenance.** Periodically review the codebase. Remove cruft and simplify.
9. **Testing.** A reliable automated test suite is mandatory. It must run
   locally without third-party services.
10. **Fixtures.** Download target pages and their resources once and keep local
    copies. Iterate and test against the copies, not the live sites.
11. **Targets.** Keep a list of target URLs in [targets.md](targets.md). The
    owner adds targets over time. Only the given page must work, not the whole
    site.
12. **Reference comparison.** Use Playwright (Chromium) to check layout and
    behaviour automatically.
13. **Automation.** The browser must run headless and expose a remote-control
    API, so that tests can drive it (similar in idea to Playwright, not
    wire-compatible).
14. **Platform.** The primary platform is Linux, GNOME, Wayland. Keep the core
    portable so that other platforms are possible later. Platform toolkits are
    acceptable if the dependencies are easy to install.
15. **Review.** Before each commit, a sub-agent with a clean context reviews the
    changes.

## Decisions from the initial Q&A (2026-10-02)

- Initial targets: `https://senko.net/`,
  `https://en.wikipedia.org/wiki/Web_browser`, `https://news.ycombinator.com/`.
- Rust toolchain: installed with rustup. The version is pinned in
  `rust-toolchain.toml`.
- Hosting: public GitHub repository.
- Commits: the owner approves each commit manually. Make coarse commits: one
  commit for a substantial body of work (what would otherwise be one branch).
  At each commit, all tests and lints pass, and the binary is usable for a demo
  or test. Use separate branches for spikes that can fail.
- JavaScript: not in scope until a target needs it. Before adding JS, ask the
  owner whether a third-party JS *parser* (source to AST only) is acceptable.

## Decisions from 2026-10-03

- License exception: the Public Suffix List (MPL-2.0) may be shipped,
  because cookies need it and every normal client (browser) ships it. This is a
  one-off exception, not a precedent: other copyleft dependencies or data
  need a new decision. The license must be documented clearly wherever it
  applies, so that the MIT license of the project does not hide it
  ([ADR 0014](adr/0014-public-suffix-list-license-exception.md)).

## Decisions from 2026-10-09: JavaScript

Details and reasons are in [ADR 0025](adr/0025-javascript-approach.md).

- swb gets its own JavaScript engine. The sources of knowledge are the
  ECMAScript specification, test262, published literature, black-box
  tests in Node.js and Chromium, and study memos. A memo answers specific
  questions from small engines with permissive licenses, without code or
  pseudocode. Sessions that design or implement the engine do not read
  engine source code.
- The JavaScript parser is our own. No third-party parser.
- General-purpose libraries at the edges of the engine are allowed under
  ADR 0003, for example number formatting, time zones and
  internationalization.
- Node.js and test262 may be used as test tools. Building the browser and
  `cargo test` must not need them.
- A setting turns JavaScript on or off. With JavaScript off, swb behaves
  exactly as it did before JavaScript support.
- swb runs all scripts of a page, also scripts from other sites (CDNs).
  An optional ad and tracker blocker is a possible later target.
- The user-agent string is Chrome's, with swb's token at the end
  (decided on 2026-10-31, [ADR 0030](adr/0030-user-agent-string.md)).
  Until then the string did not change, with the condition "If browser
  sniffing causes real problems, decide again". Leaflet's map on the
  Craigslist target behaved differently without "Chrome" in the string.

## Decisions from 2026-10-22: JavaScript in the browser

- The first milestone of the engine integration (M8) targets Hacker
  News, Wikipedia (without its video player) and a Craigslist posting
  with JavaScript on: each renders like Chromium with JavaScript on, no
  script error breaks the page, and the JavaScript features of the page
  work. senko.net stays the same. Ars Technica and BBC (their scripts
  are mostly ads), a Craigslist search page and GitHub come later.
  Frames and media playback are not in M8. Stack Overflow is dropped:
  Cloudflare answers headless Chromium and swb with a challenge page.
- Fixtures with JavaScript on contain the sites' scripts. They stay on
  the local machine and are never committed.
- The W3C Software and Document License is allowed for WebIDL data
  files copied from W3C specifications
  ([ADR 0003](adr/0003-dependency-policy.md) update).

## Decisions from 2026-11-01: Ars Technica and BBC with JavaScript

- The next milestone (M9) targets Ars Technica and BBC with JavaScript
  on: each renders like Chromium with JavaScript on, no script error
  breaks the page, and the JavaScript features of the page work.
- Frames are in M9: `iframe` documents render and run their own
  scripts, same-origin and cross-origin, and frames exchange messages
  with `postMessage`. (BBC's consent dialog is a cross-origin frame; the
  Craigslist favorites need a same-origin frame.)
- Media playback stays out of scope.
- Frames also work with JavaScript off. In general: a feature that
  works without JavaScript in other browsers (for example frames or
  media queries) also works in swb with JavaScript off, once swb
  implements it. This refines the decision of 2026-10-09 ("With
  JavaScript off, swb behaves exactly as it did before JavaScript
  support"): JavaScript support itself must not change the JS-off
  behaviour, but new HTML and CSS features apply to both settings. A
  feature that changes a JS-off fixture reports the change and its
  scores, which must not get worse.

## Decisions from 2026-11-07: GitHub

- The next milestone (M10) targets the front page of the repository
  github.com/senko/swb (logged out), with JavaScript on and off. The
  owner confirmed the list of what "works" (`docs/milestone-records.md`, M10).
- The fixture of 2026-10-22 stays. What replay cannot test (login, the
  search dialog, the file finder, the keyboard-shortcut dialog, hover
  cards, the clipboard, the pages behind links) is not in the list, and
  the fixture gets no new capture for it.
- CSS anchor positioning is not in M10 (GitHub tests for it and has a
  fallback); it is a backlog item.
- The rules of M9 apply: JavaScript is off by default, the other targets
  keep their scores with JavaScript on and off, and a new HTML or CSS
  feature applies to both settings.

## Decisions from 2026-11-17: OpenStreetMap

- The next milestone (M12) targets the OpenStreetMap map of Zagreb's
  central square,
  `https://www.openstreetmap.org/?mlat=45.813114&mlon=15.976390#map=16/45.81308/15.97721`
  (logged out), with JavaScript on and off.
- The two vector maps of the layer panel (Shortbread, OpenMapTiles) need
  WebGL; they are not in M12. The six raster maps are. (Changed after
  the diagnosis, 2026-11-18: five raster maps; the Transport Map is a
  vector map, and its group fails as in Chromium without WebGL.)
- The features that call web services (search, "Where is this?",
  directions, "Query features", the object pages) are in M12. Tests use
  answers recorded once from the live services.
- The rules of M9 apply.

## Decisions from 2026-11-20: videojs.org and media playback

- The next target is the front page of `https://videojs.org/`, with
  JavaScript on and off. In scope: CSS transitions and animations, audio
  and video playback, and the media formats that the page and similar
  sites use, free and non-free. The page's player plays an HLS stream
  (H.264 and AAC in fragmented MP4) with hls.js over Media Source
  Extensions; HLS through hls.js is in scope.
- Three milestones: M13 CSS transitions and animations (the page without
  playback), M14 media playback (the media element, media files, audio
  output), M15 the page's player (dedicated workers, Media Source
  Extensions, text tracks, fullscreen).
- swb does not write codecs, decoders or demuxers. FFmpeg (libavformat,
  libavcodec, libswscale, libswresample) demuxes, decodes and converts.
  swb writes what the specifications give to the browser: the media
  element, Media Source Extensions (with the segment boundaries of its
  byte stream formats), the media clock, audio and video synchronization,
  and audio output.
- FFmpeg is built from a pinned source release, with only the demuxers
  and decoders that swb needs, without its network code and without its
  GPL parts, and linked statically into the `swb` binary. The result is
  LGPL-2.1 or later (FFmpeg's own H.264 and AAC decoders are LGPL). This
  is an exception to ADR 0003 for builds with media support.
- Audio output uses PipeWire (libpipewire, MIT), linked dynamically.
  Headless mode and tests use a silent output.
- A Cargo feature turns media support on. Without it, swb builds without
  FFmpeg and PipeWire and plays no audio or video. CI builds and tests
  both variants.
- FFmpeg runs in the browser process, without a sandbox.
- Dedicated workers are real: their scripts run in their own runtime on
  another thread.
- Not in scope: DRM (Encrypted Media Extensions), Spotify (its music needs
  DRM). WebAssembly was not in scope in the original; this port has it and
  keeps it (ADR 0170). Native HLS (`<video src="x.m3u8">`, which
  Chromium supports) comes later; until then `canPlayType` answers ""
  for HLS, so that sites use hls.js.
- What "works" means for the player (M15): play and pause; seek by click
  and by drag; the thumbnails over the timeline; the time display; mute
  and volume; fullscreen; the keyboard shortcuts; the controls hide by
  themselves; the buffering spinner; rendition switches without a
  glitch; audio in sync with the video. Picture-in-picture is not in the
  list: swb reports it as unavailable, and Video.js then hides its
  button.
- The rules of M9 apply.

## Decisions from 2026-11-24: media playback (M14)

- The owner confirmed the list of what "works" at the end of M14
  (`docs/milestone-records.md`, M14). It includes three real media files as local
  fixtures: the video of the Wikipedia target (VP8, played with
  JavaScript off) and Mux's `highest.mp4` and `audio.m4a` from
  videojs.org.
- `playbackRate` other than 1 is not in M14 (backlog). Chromium keeps
  the pitch at other rates, which needs time stretching of the audio.

## Decisions from 2026-11-30: the videojs.org player (M15)

- Dedicated workers are not in M15. The diagnosis found that the page
  makes no worker: its build of hls.js transmuxes on the page thread.
  Workers go to the backlog; when swb implements them, the rule of
  2026-11-20 holds (their scripts run in their own runtime on another
  thread). The `Worker` stand-in of M12 stays until then. (M22 replaced
  it with dedicated workers, ADR 0057.)

## Decisions from 2026-12-03: live audio streams (M16)

- M16 is live audio streams. The target is the station page
  https://www.1.fm/station/chilloutlounge (target 10). The owner hears
  the audio stutter in swb there and on other sites with live audio
  (tunein.com and others).
- tunein.com and the other sites are not in M16; the target is the 1.fm
  station.
- The page's "now playing" data comes over Socket.IO, which uses a
  WebSocket in Chromium. swb has no `WebSocket` for pages, and the
  client's fallback (HTTP long polling) fails in swb. M16 finds why the
  polling fails and fixes it if the fix is small; `WebSocket` for pages
  goes to the backlog.
- After step 2d (the polling works in swb, but the page's client never
  tries it; only `WebSocket` would fix it), `WebSocket` for pages stays
  in the backlog. The page's "now playing" data and its Socket.IO
  timeout messages are a known miss of M16.
- The owner confirmed the works list of M16, with 30 minutes of
  playback against 10 for the memory check (works item 5).
- The owner accepted target 9 (videojs.org) after M15.

## Decisions from 2026-12-04: M17 to M21

Measurements of the target pages are in `docs/milestone-records.md` (M17,
"Survey of 2026-12-04").

- The next targets, in this order, each in its own milestone (or more
  than one for a large target). A milestone does not mix targets.
  1. M17: the clock, https://senko.net/clock/ (target 11).
  2. M18: the racing game,
     https://iso3200.net/super-on-and-off-road/ (target 12): start the
     race on the Dust Bowl track and drive. Pauses (slow frames) are
     acceptable. No JIT, and no tuning of the interpreter for it now.
  3. M19: the real-time strategy game,
     https://senko.net/vibecode-bench/2026/rts-opus-5.5.html
     (target 13): start the game, build a few buildings and units.
  4. M20 and M21: the YouTube watch page,
     https://www.youtube.com/watch?v=9RKrSF9d2SE (target 14). M20 is the
     page without playback: the script error that stops the page, the
     script heap limit that the page reaches, the thumbnails (AVIF) and
     the page's canvas animations. M21 is playback. The lowest video
     quality is acceptable, if playback works. If the player protocol
     or YouTube's bot protection make playback impossible, the gains of
     M20 stay.
- The owner confirmed the works list of M17 without the proposed
  midnight check.
- The clock and the strategy game (a single HTML file with its scripts
  inline) are the owner's own pages. Their fixtures with JavaScript on
  may be committed, scripts included.
- The racing game is not free to copy. Its author
  (https://github.com/elkarrde) gave the owner explicit permission to
  include it in this repository with attribution: the author and the
  source (https://iso3200.net/super-on-and-off-road/). Its fixture with
  JavaScript on may be committed with that attribution, in the fixture
  directory and in `THIRD_PARTY_NOTICES.md`. The permission covers this
  repository only; the project's MIT license does not apply to the
  game's files.
- These two items are exceptions to the decision of 2026-10-22
  ("Fixtures with JavaScript on ... are never committed") for these
  three targets only.

## Decisions from 2026-12-07: the clock (M17)

- The owner looked at the clock in the GUI after M17 step 4 ("the clock
  runs great") and accepted target 11.

## Decisions from 2026-12-07: the racing game (M18)

- The owner confirmed the works list of M18 (`docs/milestone-records.md`, "M18 plan"), with
  item 5 (the game in the GUI) without a frame-rate number: the game must
  be playable with the keyboard; slow frames are acceptable.
- The game runs silent in M18: Web Audio is not in scope (the game tests
  for it).

## Decisions from 2026-12-08: the racing game (M18)

- The owner was away during the night of 2026-12-07: M18 steps 1 to 4 were
  made as patches without commits and committed one by one on 2026-12-08
  at the owner's request.
- The owner played the game in the GUI after M18 step 7 and accepted
  target 12.

## Decisions from 2026-12-08: the strategy game (M19)

- The owner confirmed the works list of M19 (`docs/milestone-records.md`, "M19 plan").
- The rule of M18 applies to speed: slow frames are acceptable, also the
  frames while the page paints its terrain in scripts (about 15 s on the
  default map), and the interpreter is not tuned for the game. The frame
  rate and the CPU are measured against Chromium for the record.

## Decisions from 2026-12-09: the strategy game (M19)

- The 5 s limit of one script task stays, also for animation frame
  callbacks. The owner plays in the default window, where the first frame
  after a map change takes about 4 s; from 1600 × 900 on, that frame
  passes the limit and the game stops.
- The owner added step 5b to M19: a cache of rendered box shadows (the
  filter results) in the raster.
- The owner played the game in the GUI after the maintenance of M19 and
  accepted target 13.

## Decisions from 2026-12-10: the YouTube watch page (M20)

- The owner confirmed the works list of M20 (`docs/milestone-records.md`, "M20 plan") after
  step 1: the Lottie animations and the chips of the related list are not
  in it (the page plays no animation and shows no chips to a visitor who
  is not signed in), and the player area keeps swb's error box until M21.
- The script heap (step 3) gets the full fix: function bodies compile at
  their first call, one key index per key list, and a larger heap limit
  (512 MiB per runtime, 1 GiB per page).

## Decisions from 2026-12-16: the YouTube watch page (M20)

- The owner tried the live page in the GUI after the maintenance of M20
  and accepted M20: every action of the works list works. Target 14
  stays in progress for M21 (playback).
- In the same try the video played (play and pause, seek, sound,
  subtitles, theater mode, another audio track, the ads); fullscreen
  during playback showed an empty page.
- M21 is only the fix of fullscreen during playback on the live page.
  No playback fixture and no playback tests: a faithful recording of
  YouTube's video traffic is hard to make. Target 14 is done after the
  fix and the owner's try in the GUI.
- The owner tried fullscreen during playback on the live page after M21
  step 1 ("everything works") and accepted M21. Target 14 is done.

## Decisions from 2026-12-16: workers, streams, crypto (M22), WebGL2 (M23)

- M22 is browser APIs, in this order: workers with their own time
  limits; `crypto.subtle.digest` and `isSecureContext` (the Anubis
  challenge of https://git.kernel.org/ must work then, and M22 can stop
  or split there); stream objects on top of complete bodies; streaming
  in `fetch()`.
- `crypto.subtle` gets only what Anubis, YouTube and the other pages in
  the tests use. The rest of it is out of scope.
- The owner confirmed the works list of M22 (`docs/milestone-records.md`, "M22 plan") and,
  after the survey of step 1, added AES-GCM to it: the script of AWS WAF
  on Ars Technica uses it, and works today only because swb has no
  `crypto.subtle`.
- To pass Cloudflare Turnstile or reCAPTCHA is not a condition of M22.
  After M22 the owner tries pages with these challenges by hand.
- M23, after the owner accepted M22, is WebGL2. swb writes its own WebGL
  layer and its own shader checker: no `mozangle`, and no code from
  Chromium or ANGLE. The system's OpenGL ES driver draws.

## Decisions from 2026-12-20: M22 accepted, the docs

- The owner tried git.kernel.org, YouTube playback and the videojs.org
  player live and accepted target 15; M22 is done.
- Targets 7 (GitHub), 8 (OpenStreetMap) and 10 (1.fm) are accepted.
- The roadmap keeps each done milestone as a short summary; the details
  are in the devlog. The backlog is grouped by area, not by the
  milestone that found an item.
- The target of M23 (WebGL2) is the owner's voxel game,
  https://senko.net/vibecode-bench/2026/voxel-gpt-6.3-astra.html
  (target 16). Web Audio is not in M23: the page runs silent. The
  page's fixtures are committed (the owner's page). The owner confirmed
  the works list of M23 (`docs/milestone-records.md`, "M23 plan").
- swb has no code for a specific GPU or GPU vendor: no drivers and no
  shaders of its own for NVIDIA, AMD, Intel or others. swb calls the
  system's driver only through the standard interfaces (EGL and OpenGL
  ES), so the same code runs on any GPU and on Mesa's software renderer
  (llvmpipe). The page's own shaders go through swb's shader checker
  to the driver. The development machine's NVIDIA GPU and llvmpipe are
  only where swb is tested.

## Decisions from 2026-12-21: the WebGL design (M23)

- The graphics driver runs in a separate GPU process, not in the
  browser process (owner, after M23 step 2). The frame image and the
  commands go through shared memory. A driver crash or an endless
  shader kills only the GPU process; swb restarts it, and the page gets
  `webglcontextlost`. There is no in-process thread version: the tests
  start the GPU process too.
- The owner weighed: the cost per frame (0.01 to 0.06 ms on the GPU with
  shared memory, 1 ms through a pipe), porting (a new graphics back end
  on macOS and Windows in either design), embedding (a thread would be
  simpler), and that Chromium, Firefox and Safari run WebGL in a GPU
  process.

## Decisions from 2026-12-21: the WebGL details (M23 step 3)

- The GPU process is the `swb` binary with a hidden argument (`swb
  --gpu-process`), not a separate binary. There is one GPU process per
  browser. The owner compared: on Linux, Chrome and Firefox start their
  child processes from the same binary with an argument; Safari, and
  both browsers on macOS, use separate helper executables; all three use
  one GPU process per browser.
- `VENDOR` and `RENDERER` give Chromium's strings, "WebKit" and "WebKit
  WebGL": swb sends Chrome's user-agent string (ADR 0030), and no driver
  or GPU names reach a page.
- GLSL ES 1.00 shaders in a WebGL 2 context and uniform blocks are not in
  M23. They go to the backlog.
- Step 5 has two parts: 5a, the voxel page's calls with the full
  validation; 5b, the other WebGL 2 calls that ADR 0060 lists. 5b can
  move to the backlog after 5a.

## Decisions from 2026-12-24: page zoom (M24)

- M24 is page zoom in the GUI, as in Chromium and Firefox: Ctrl+Plus,
  Ctrl+Minus and Ctrl+0 zoom the whole page (text, boxes, images,
  everything), not only the text. M24 has no target page.
- The zoom belongs to the site (the host) and is kept while swb runs,
  not on disk: a restart starts at 100 %. swb keeps no settings file.
- Ctrl + mouse wheel zooms too, as in Chromium.
- When the zoom is not 100 %, the toolbar shows it as a button with the
  percentage at the right end of the address field, as Firefox; a click
  resets the zoom to 100 %.
