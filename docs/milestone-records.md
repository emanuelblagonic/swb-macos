# Milestone records

Text from the roadmap at commit 1f701016 (M8 to M22) and 16768761 (M23)
that tests, ADRs and docs cite: the works lists that the owner
confirmed, the "Not in" lists, and the step results and surveys that are
cited by name. Copied without change;
the roadmap keeps a short summary of each milestone. Dates and numbers
are as of the milestone; later changes are in the devlog.

## M8

M8: JavaScript in the browser.

### What works means, per target

What "works" means, per target (the owner confirms this list):

- senko.net: no scripts. With JavaScript on, the same boxes and
  pixels as with JavaScript off and as Chromium with JavaScript on.
- Hacker News (logged out, front page): the same rendering as
  Chromium with JavaScript on; `hn.js` runs at the end of the body
  without errors; its `click` listener on `document` is registered
  and runs on every click; links, the "more" link and the search
  form work as with JavaScript off. The logged-in features (vote
  with XHR, hide with `fetch` and `insertAdjacentHTML`, comment
  collapse) need a session and are not tested in replay; their APIs
  are in features 6 and 10.
- Wikipedia (Web browser article): the rendering of Chromium with
  JavaScript on (the `client-js` styles, the pinned table of contents
  and Appearance panel with their "hide" buttons, the collapse
  chevrons of the table of contents); no script error in replay
  (Chromium has none); and these features:
  1. Appearance: color theme (light, dark, automatic), text size and
     page width, by the radio buttons; the choice is kept in the
     client preference cookie and `localStorage` within the session.
  2. Pin and unpin the table of contents and the Tools and
     Appearance menus (moved between the sidebar and the dropdown).
  3. Collapse and expand the sections of the table of contents.
  4. Collapsible tables and navboxes (`show`/`hide`, by click and by
     keyboard).
  5. The sticky header with search and tools after scrolling down.
  6. Reference previews on hover.
  7. The search box loads its typeahead code on focus; the
     suggestions come from the live API, so they work only on the
     live site (not tested in replay).
  8. Anchors and back/forward (`hashchange`).
  Not in M8: the video player (no media playback; the poster and
  play button may appear, since they are DOM, but nothing plays),
  find-in-page expansion (`beforematch`).
  Load-time budget: the `load` event within 0.7 s (ADR 0028
  section 16: three times Chromium's jitless task time, 217 ms, plus
  the JS-off pipeline time, 37 ms).
- Craigslist posting (a for-sale posting with four photos and a map,
  `craigslist-posting`): with JavaScript off the page shows only the
  title, one sentence and a notice that JavaScript is needed. With
  JavaScript on: the rendering of Chromium with JavaScript on (the
  navigation bar with the area and category links, the toolbar with
  reply, favorite, hide, flag, share, the posting age and print, the
  heading with the price, the main photo, four thumbnails, the map
  with its tiles, the radius circle and the zoom and fullscreen
  buttons, the attributes, the text, the post id row); no script
  error in replay (Chromium has none); and these features:
  1. A click on a thumbnail shows that photo as the main photo (the
     local fixture has the four large photos).
  2. The zoom buttons and a drag move the map (tiles that the
     fixture lacks stay empty, as in Chromium's replay).
  3. The toolbar buttons do in swb what they do in Chromium's replay
     (feature 11 checks each in Chromium first), except the favorite
     button (below).
  4. Reply opens its panel; the contact data comes from a request
     that only the live site answers (not tested in replay).
  The page tests `window.SharedWorker`; without it (swb) the site
  serves its legacy path: ES5 bundles and a JavaScript `Intl`
  (formatjs), because swb has no `Intl` either. Chromium renders
  both paths the same (feature 11, measured with the tool options
  `--no-shared-worker --no-intl`). swb adds neither a `SharedWorker`
  that does not work nor `Intl` in M8.
  The favorites need the site's hidden storage frame (a same-origin
  `iframe` whose script sends `localStorage` data to the page with
  `postMessage`). Frames stay out of M8 (owner, 2026-10-30): in swb
  the "favorites" item of the navigation bar stays visible and the
  favorite button does nothing (a departure, which M9 feature 14b
  removes).
  Load-time budget: the `load` event within 3.65 s on the legacy
  path (three times Chromium's jitless task time on that path,
  1.217 s, plus the JS-off pipeline time, 2 ms; measured on
  2026-10-30). The modern path takes 149 ms in Chromium jitless
  (2026-10-22).

## M9

M9: Ars Technica and BBC with JavaScript, frames.

### What works means, per target

What "works" means, per target (the owner confirmed this list and
the decisions of ADR 0031 on 2026-11-01):

- Ars Technica (front page, `ars-technica` fixture): the rendering
  of Chromium with JavaScript on (the consent dialog "We Care About
  Your Privacy" over the dimmed page); no script error that Chromium
  does not have in replay; and these features:
  1. The consent dialog: "Your Privacy Choices" opens the
     preferences with their tabs; "I accept" sets the consent cookie
     and closes the dialog. (The vendor data is not in the fixture:
     the dialog shows Chromium's error text and enables its buttons
     after the failed request, as in Chromium's replay.)
  2. The sections menu opens and closes by click, Escape and a click
     outside.
  3. The theme switch (Hyperlight, Day & Night, Dark, System) changes
     the colors, the `html` class and the `theme` cookie.
  4. The grid settings dialog (with its blurred backdrop) and the
     sign-in dialog open and close.
  5. The view switcher starts its navigation.
  6. The sticky header hides when the page scrolls down and comes
     back when it scrolls up.
  7. The story times have Chromium's form ("5:59 PM").
  Not tested in replay: the live consent data, sign-in, the classic
  view. The A/B headline variant is random per load in both
  browsers. Load-time budget: the `load` event within 1.74 s.
- BBC (front page, `bbc` fixture): the rendering of Chromium with
  JavaScript on (the client-rendered header with the menu, Register
  and Sign In buttons, the cards with their images, the carousels
  with their arrows, the Sourcepoint consent dialog in its frame and
  the cookie banner); no script error that Chromium does not have in
  replay; and these features:
  1. The consent dialog: "I agree" and "I do not agree" close it;
     "Manage options" opens its settings view.
  2. The cookie banner: "Yes, I agree" closes it and sets the policy
     cookies; "No, take me to settings" follows its link.
  3. The menu button opens the navigation panel (search field, the
     sections expand); Escape and the button close it.
  4. The carousels: Previous and Next slide the row; the arrows turn
     off at the ends.
  5. "Save" opens the "Sign in to save for later" popover; Escape
     closes it.
  6. Register and Sign In navigate to `session.bbc.com`.
  7. The language dropdown opens its list.
  8. Cards that scroll into view show their images.
  Not tested in replay: the consent choice requests, sign-in, the
  video in the cards (no media playback). Load-time budget: the
  `load` event within 4.60 s.
- Craigslist posting (M8 target): the favorites button works through
  the site's storage frame (the M8 departure goes). Done in feature 14b.

## M10

M10: GitHub (github.com/senko/swb).

### What works means

What "works" means (the owner confirmed this list on 2026-11-07), on
the `github-swb` fixture with JavaScript on, logged out, 1280 x 800:

1. The first view renders like Chromium's replay: the header with its
   menus, "Pricing", the search button, Sign in and Sign up; the
   repository header with breadcrumbs, tabs, Watch, Fork and Star; the
   branch selector, the branch and tag counts, "Go to file" and the
   Code button; the latest-commit line (author, message, hash, relative
   time, check icon, commit count); the file list with commit messages
   and relative times; About, Releases and Contributors.
2. The page's scripts run without a console error that Chromium does
   not have (Chromium logs the 404 of `payloads.json`).
3. The header menus open by click and close with Escape.
4. The Code button opens the Clone popover with its HTTPS and GitHub
   CLI tabs; Escape closes it.
5. The branch selector opens its overlay with the filter and the branch
   list; Escape closes it and returns the focus to the button.
6. "Go to file" takes the focus, also by the key `t`.
7. The "..." button of the latest-commit line opens its popover.
8. Watch, Fork, Star, the tabs and the file links navigate (the next
   page is not in the fixture).
9. The relative times have Chromium's text at the page clock.
10. The Tab order and `:focus-visible` after the load equal Chromium's.
11. With JavaScript off, the page renders like Chromium's JS-off
    reference, at scores like the other targets'.
12. The `load` event within the budget.

Not tested in replay: login, the search dialog, the file finder, the
keyboard-shortcut dialog, hover cards, the clipboard, the pages behind
links (the fixture lacks 44 lazily loaded URLs).

## M12

M12: OpenStreetMap (Zagreb, Ban Jelačić Square).

### What works means

What "works" means (owner decisions of 2026-11-17), on the
`osm-zagreb` fixture with JavaScript on, logged out, 1280 x 800:

1. The first view renders like Chromium's replay: the header (logo,
   Edit, the links, the language button, Log In, Sign Up), the search
   and directions forms, the welcome box, the map at zoom 16 around the
   square with the marker, the map controls, the scale and the
   attribution.
2. The page's scripts run without a console error that Chromium does
   not have.
3. The map pans by drag and zooms by wheel, double click, the + and -
   buttons and the keys; the URL hash follows the view; the tiles of
   the new view load.
4. The layer panel opens; the five raster maps (Standard, CyclOSM,
   Cycle Map, Tracestrack Topo, Humanitarian) switch; the overlays "Map
   Notes", "Map Data" and "Public GPS Traces" show at the zooms where
   Chromium shows them. The Transport Map (a vector map) fails as in
   Chromium without WebGL, and the panel then behaves as there; the
   thumbnails of the panel stay empty, as there (owner decision of
   2026-11-18).
5. The map key and the share panel (link, short link, HTML, the marker
   option) open with Chromium's content.
6. The welcome box closes.
7. Search: "Trg bana Jelačića" gives Chromium's results; a result opens
   its object page and moves the map.
8. "Where is this?" gives Chromium's results for the map center.
9. Directions between two places draw the route and list the steps,
   with the recorded answers of one routing service.
10. "Query features": a click on the map lists the nearby and the
    enclosing features (recorded Overpass answers).
11. An object page (node, way, relation) shows its tags and outlines
    its geometry on the map.
12. History and Export open in the sidebar: History lists the
    changesets of the view and outlines them on the map, Export shows
    the area; back and forward return to the previous sidebar.
13. With JavaScript off, the page renders like Chromium's JS-off
    reference, at scores like the other targets'.
14. The `load` event within the budget.

Not in M12: the vector maps (WebGL; backlog), the Transport Map and the
thumbnails of the layer panel (WebGL), dedicated workers that run
scripts and XML documents (the page needs neither; the probe files
keep Chromium's cases), Canvas 2D, `OffscreenCanvas` and
`createImageBitmap`, login and editing (the iD editor, new notes and
comments), "Show my location" (geolocation), downloads (the `.osm`
file of Export, the image export), the language change, the pages
behind the header links (not in the fixture; they only navigate),
print.

## M13

M13: CSS transitions and animations (videojs.org).

### What works means

What "works" means (confirmed by the owner on 2026-11-20), on the
`videojs` fixture, 1280 x 800:

1. The first view after the hero reveal renders like Chromium's
   replay; with JavaScript off like Chromium's JS-off reference.
2. The page's CSS animations (the hero reveal, the marquee, the
   spinner, the growing bars, the shimmer) give Chromium's computed
   values and pixels at sampled times.
3. The hover and focus transitions (links, buttons, the controls of
   the player before play) and the transitions that scripts start
   (the theme menu, the spring at the end of the page) give Chromium's
   values at sampled times, and their events come in Chromium's
   order.
4. The page's scripts run without a console error that Chromium does
   not have, apart from the media errors that M14 and M15 remove.
5. In the GUI the animations run within the frame budget, and the
   endless animations stay within the idle CPU budget.
6. The `load` event within the budget.

Not in M13: playback (M14, M15), the player after a click on play,
`element.animate()` (the page does not call it), scroll-driven
animations, view transitions, anchor positioning (only the highlight
in the player's settings menu uses it).

## M14

M14: Media playback.

### What works means at the end of M14

What "works" means at the end of M14 (confirmed by the owner on
2026-11-24):

1. `<video>` and `<audio>` play the test media of each format, with
   JavaScript on and off. With `controls`, the default controls work by
   mouse: play and pause, seek by click and by drag on the timeline,
   mute, and the time display during playback.
2. Scripts: `play()` and its promise, `pause()`, seeking with
   `currentTime`, `volume`, `muted`, `loop`, `autoplay` and `preload`
   with Chromium's rules, `new Audio()`, `canPlayType`, the ready and
   network states, `duration`, `buffered`, `seekable`, `played`,
   `videoWidth` and `videoHeight`, `MediaError`. Events come in
   Chromium's order, with Chromium's values at sampled points (virtual
   time in tests).
3. A video shows its poster and its frames by Chromium's rules; frames
   at paused times are equal to Chromium's within a tolerance, also
   with `object-fit`, rounded clips and transforms. The natural size
   comes from the stream.
4. In the GUI, audio plays through PipeWire, in sync with the video:
   the frame on screen is at most one frame period from the audio
   clock, also after seeks and over a long playback (measured with a
   trace).
5. Budgets in the GUI (release build): a 1080p 30 fps H.264 video plays
   without dropped frames; CPU and memory stay within budgets that the
   diagnosis sets; after `pause` or `ended` the idle CPU returns to 0.
6. Hostile media (truncated, corrupt, very large frame sizes, endless
   streams, many media elements on one page) do not crash or hang swb,
   and memory stays bounded.
7. Without the `media` feature, swb builds and passes its tests, and
   media elements behave like a Chromium build without codecs:
   `canPlayType` gives `""`, and loading fails with
   `MEDIA_ERR_SRC_NOT_SUPPORTED`.
8. Real files: the Wikipedia video plays after a click on play (JS
   off); Mux's `highest.mp4` and `audio.m4a` play. On videojs.org, the
   media element API exists; the hero player waits for M15.

Not in M14: Media Source Extensions, workers, text tracks, fullscreen
(M15); `playbackRate` other than 1 (Chromium keeps the pitch, which
needs time stretching; the owner moved it to the backlog on
2026-11-24); picture-in-picture (reported as unavailable);
Web Audio, `captureStream()`, `requestVideoFrameCallback()` (M15 checks
whether the player needs it); native HLS; AV1; the overflow menu of the
default controls.

## M15

M15: The videojs.org player.

### What works means at the end of M15

What "works" means at the end of M15 (the owner's list of 2026-11-20 in
testable form, with the numbers of step 1; the owner confirmed the list
on 2026-12-02, after step 7c, with the known misses of steps 7a and 7c
recorded as misses):

1. The hero on videojs.org (JavaScript on, replay of
   `fixtures/js/videojs-player`, which has the whole stream): hls.js
   loads the stream over Media Source Extensions, and the first view
   equals Chromium's (the first frame, the time, the controls; the
   picture-in-picture button is the one expected departure).
2. Play and pause (the button, a click on the video, the keyboard), seek
   by a click and by a drag on the timeline, the time display during
   playback, mute and volume: states, events and frames as in Chromium.
3. The thumbnails over the timeline while the pointer is on it (the
   storyboard track and its image).
4. Fullscreen by the player's button, its key and the API; the button and
   the key leave it. In the GUI the window goes fullscreen and Escape
   leaves it; headless, the container fills the viewport (Chromium's
   headless viewport does not change).
5. The keyboard shortcuts of the player (17 keys and the digits).
6. During playback the controls hide 2.0 s after the last pointer or key
   input, and come back on the next one.
7. The buffering spinner shows while the player waits for data (a slow
   or stalled replay) and goes away when the data comes.
8. Rendition switches (hls.js's own choice under a slow replay, and the
   quality menu) play without a glitch: no stall, no frame at the wrong
   size, no audio gap.
9. Audio in sync with the video over the whole stream, after seeks and
   after rendition switches (the trace of M14 works item 4).
10. Budgets in the GUI (release build) at 1280 x 720: no dropped frames;
    CPU, memory, the time to `canplay`, from `play()` to the first frame
    and of a seek within budgets (step 1 proposes: CPU at most 200 % of
    a core in all threads, at most 600 MiB above the idle page, `canplay`
    within 1.5 s, the first frame within 300 ms, a seek within 500 ms
    playing and 250 ms paused; Chromium: 83 %, 670 MiB, 412 ms, 31 ms,
    260 and 118 ms); step 7 sets the final limits from swb's
    measurements as M14 did. The idle CPU after pause and end returns to
    the page's own. Hostile streams and appends (corrupt and truncated
    segments, segments that never end, appends past the quota) do not
    crash or hang swb, and memory stays bounded.
11. The APIs behind the player behave like Chromium's on the probe files
    of step 1 beyond the page: Media Source Extensions with ISO BMFF
    (events, `buffered`, gaps, overlaps, `timestampOffset`, `mode`,
    append windows, `remove`, the quota and eviction, `endOfStream`,
    `changeType`), WebVTT and text tracks, the Fullscreen API.
12. No script error that Chromium does not have. The other targets keep
    their scores with JavaScript on and off. Without the `media` feature
    swb builds and passes its tests; `MediaSource.isTypeSupported`
    answers false, so the player sets the master playlist as `src` and
    shows its error dialog, as today.

Not in M15: dedicated workers (backlog, owner 2026-11-30), Media Source
Extensions in workers (`MediaSourceHandle`); WebM in Media Source
Extensions, native HLS, AV1, YouTube; `playbackRate` other than 1
(backlog of M14: the keys `>` and `<` and the Speed menu set the value
without an error, and playback stays at 1); picture-in-picture; the
rendering of captions (`::cue`; the page has no captions).

## M16

M16: Live audio streams (1.fm).

### What works means at the end of M16

What "works" means at the end of M16 (confirmed by the owner on
2026-12-03):

1. The station page (JavaScript on, replay of the fixture and of a
   recorded stretch of the stream, served as a live stream: the recorded
   head, the burst, then the bit rate): the first view equals Chromium's
   (now geometry 0.9911, pixels 0.9993); a click on play shows the
   spinner and then the stop button; stop and play again work; as in
   Chromium.
2. No stutter: in the GUI (release build, on the private PipeWire daemon,
   no audible sound) 10 minutes of the live replay play without a gap:
   the record of the output has no underrun, and its samples follow the
   decoded stream without a jump (the gap finder of step 1a checks it).
   The same for the recording without the burst (the bit rate from the
   start; Chromium plays it without a stall) and through a network pause
   of 5 s. On the committed test streams of lower bit rate (96 and 64
   kbit/s) without a burst, no more stalls than Chromium has.
3. From the click to `playing` at most 315 ms with the burst (Chromium
   260 to 267 ms on the recording) and at most 1,920 ms without it
   (Chromium 1,555 ms; step 1b).
4. A network pause longer than the buffered audio (for example 40 s,
   against the lead of 31.6 s that the burst gives): `waiting`, `stalled`
   about 1.1 s later, no `error`, and playback again where it stopped
   when the data comes (Chromium; swb fails such a stream with a media
   error 10 s after its data stopped). The end of the stream by close:
   `durationchange` and `ended`. A lost connection (a reset) is a wait,
   never `ended` (Chromium reconnects; swb ends the stream).
5. 30 minutes of playback (owner, 2026-12-03: 30 minutes against 10
   show a leak): memory minus the byte source's cache is the same at 10
   and 30 minutes (within a few MiB), and the cache stays within its cap
   (64 MiB per element; it keeps played data for seeks back, as Chromium
   does, and at 256 kbit/s fills in about 35 minutes); memory at most
   about 120 MiB above the page (about 32 MiB of the pipeline at 5
   minutes, the full cache, 25 %). The CPU within swb's own measurement
   after the fixes plus 25 % and never above Chromium's process tree (1.9
   %; swb 0.3 to 0.6 % with the stutter, which decoded three quarters of
   the time). `currentTime` follows the audio (rate at least 0.999).
6. The element on a live stream behaves like Chromium's on the probe
   cases of step 1: `duration`, `seekable`, `buffered`, `currentTime`,
   `readyState`, the events (`progress`, `suspend`, `stalled`,
   `waiting`, `playing`), a seek, `volume` and `muted`.
7. Live MP3 and AAC (ADTS) streams in the forms that Icecast and
   Shoutcast servers send play as in item 2 (synthetic test streams; the
   fix of the cause is not specific to 1.fm).
8. Hostile live streams (faster than real time without an end, a stop
   after the head, garbage between frames, many streams at once) do not
   crash or hang swb, and memory stays bounded.
9. No script error that Chromium does not have. The page's Socket.IO
   client opens a WebSocket after the click for the "now playing" data;
   swb has no `WebSocket` for pages, its fallback (HTTP long polling)
   also fails, and it logs `[Socket.IO] Connection error: timeout` about
   every 21 s. The audio does not depend on it. Owner, 2026-12-03: find
   why the polling fails and fix it if the fix is small (then the page
   gets its data by polling, and the error goes); `WebSocket` for pages
   goes to the backlog. Step 2d found that only `WebSocket` fixes it
   (the page's client never tries polling); owner, 2026-12-03: it stays
   in the backlog, and this message and the missing "now playing" data
   are a known miss of M16. The other targets keep their scores with
   JavaScript on and off. Without the `media` feature swb builds and
   passes its tests.

At the end the owner listens to the station in the GUI.

Not in M16: tunein.com and other sites (owner, 2026-12-03); live HLS (a
playlist without an end, through hls.js); the ICY metadata in
the stream (`Icy-MetaData: 1`; Chromium does not ask for it);
`playbackRate` other than 1 (backlog of M14).

## M17

M17: The clock (senko.net/clock).

### Survey of 2026-12-04

Measured on the live pages with swb 80868e5 (release) and Chromium
(Playwright), for the choice of the targets. swb's interpreter takes
about twice the time of V8 without its JIT (`--js-flags=--jitless`): on
the strategy game's per-pixel terrain loop, swb 119 ms per 256×256
block, V8 without JIT 60 ms, V8 with JIT 2.8 ms.

- Clock (target 11): see M17 below.
- Racing game (target 12): a canvas of 480×300 scaled with
  `image-rendering: pixelated`; canvas 2D (`fillRect`, `drawImage`,
  gradients, `globalAlpha`, `globalCompositeOperation`, `clip`, paths,
  `getImageData`/`putImageData`, `imageSmoothingEnabled`, `fillText`
  with the web font "Press Start 2P"); keyboard (`code`: arrows, WASD,
  Enter, Space, Escape); `requestAnimationFrame`. Web Audio (oscillators,
  biquad filters, gain automation, buffer sources), IndexedDB, gamepads,
  `document.fonts` and the wake lock are optional: the scripts test for
  them. Dust Bowl is the default track; Enter starts the race. Script
  time per frame while driving: 0.5 ms with JIT, 6.4 ms without (so
  about 13 ms in swb). The sprites are built in scripts at the start:
  0.6 s with JIT, 2.2 s without (about 4 to 5 s in swb).
- Strategy game (target 13): two canvases (map, minimap) with paths,
  arcs, ellipses, dashes, transforms, gradients, `drawImage`,
  `putImageData`, `fillText`, `toDataURL`; an HTML interface (renders as
  in Chromium now), pointer events, `ResizeObserver`, Google Fonts. The
  terrain is painted pixel by pixel in scripts into cached blocks of
  512×512 px: without JIT the start screen has frames of about 0.3 s
  for about 5.5 s (so about 11 s in swb), and a camera move to a new
  area costs a block. Game frames: 0.3 ms with JIT, 0.6 ms without.
- YouTube (target 14), in order of appearance: `CDATASection` is
  missing, so the ShadyDOM polyfill (`webcomponents-sd.js`) throws and
  the app does not start; with a stub, the page and the consent dialog
  render close to Chromium. About 4 s later the page's script runtime
  passes the heap limit (256 MiB; Chromium reports about 20 MB used) and
  is dropped: cause unknown. The thumbnails are AVIF; `lottie-light`
  needs a canvas 2D context. Playback: Chromium plays this video through
  SABR (POST requests to `videoplayback` with protobuf bodies, answers
  parsed by the player); the format URLs answer 403 to GET. The offer has
  H.264 (144p to 1080p) and AAC, which swb's Media Source Extensions
  accept. Without `ReadableStream` the player uses `XMLHttpRequest` with
  `arraybuffer`. Unknown: BotGuard (the proof-of-origin token) and the
  replay of SABR requests in fixtures.

### M17 plan

What "works" means at the end of M17 (confirmed by the owner on
2026-12-04, without the proposed midnight check):

1. First view with JavaScript on, at fixed times (swb `--now`, the same
   clock in Chromium; several times of day and of the year): the clock
   equals Chromium's (every ring, arc, tick, marker and label at
   Chromium's place; pixels and geometry at the level of the other
   targets).
2. Motion: at page times 1 s, 15 s, 59.5 s and 61 s after the load, and
   across a full hour, the rings and markers equal Chromium's at the
   same page time; the second ring starts again at the full minute.
3. The theme button switches to dark and back as in Chromium.
4. A narrow window (the `max-width: 480px` rule) as in Chromium.
5. In the GUI the clock moves smoothly; swb repaints only the clock, and
   its CPU use is at most Chromium's.
6. With JavaScript off the page renders as in Chromium.
7. SMIL beyond the page, as far as the probe cases of step 1 cover it,
   as in Chromium: `<animate>`, `<set>` and `<animateTransform>` with
   `from`, `to`, `by` and `values`, `dur`, `begin` as an offset
   (negative too), `end`, `repeatCount`, `repeatDur`, `fill`, `calcMode`
   `linear` and `discrete`; numbers, lengths, colors and transforms.
8. Hostile SMIL pages (many animations, a tiny `dur`, a huge
   `repeatCount`, `begin` far in the past or the future, deep nesting)
   do not crash or hang swb. The other targets keep their scores with
   JavaScript on and off; no script error that Chromium does not have.

At the end the owner looks at the clock in the GUI.

Not in M17: `begin` and `end` on events and on other animations
(syncbase), `<animateMotion>`, `calcMode="paced"` and `"spline"`,
`additive` and `accumulate` (unless the probes show them cheap), the
SMIL script API other than the time control of step 3 (`beginElement`,
`endElement` and the other methods of `SVGAnimationElement`),
`<text>` in SVG image files (resvg has no fonts), `<textPath>`, text
selection in SVG.

### Step 1 results (2026-12-04; Chromium 148; method and cases in docs/testing.md, "Probe SVG text, dashes and SMIL")

Fixtures: `fixtures/pages/senko-clock` (JS off, committed: only
`index.html`, since swb does not fetch the script with JavaScript off;
geometry 1.0000, pixels 0.9999 at 80868e5) and `fixtures/js/senko-clock`
(JS on, local). Probe files `svg-text.json` (55 cases), `svg-dash.json` (96),
`smil.json` (311) and `smil-clock.json` (44) with Chromium's answers in
`crates/engine/tests/data/` (three equal runs each, one exception). New
probe keys: `now`, `now_frozen` (a fixed page clock in Chromium and swb) and
`--compact`.

- Baseline (80868e5): `compare --js senko-clock`: geometry 1.0000, pixels
  0.9965 (the screenshots are 1 s apart in page time). Missing: the minute
  and second rings, the labels ZG, TK and SF, the rotation of the markers
  (the three marker lines stand at the unrotated place). The probe
  `first-view-capture-time`: `ink` 6,553 in Chromium, 5,645 in swb.
  `svg-dash.json` with swb: 25 of 96 cases differ (odd lists on circles, the
  clock's rings, rounded caps with zero dashes, `pathLength`, percentages,
  `vector-effect`, the start of a rounded rectangle); `svg-text.json`: all
  that draw text differ (text is not drawn).
- Test seam: the same `js` queries must run in both browsers, so swb needs
  `pauseAnimations()`, `unpauseAnimations()`, `animationsPaused()`,
  `getCurrentTime()` and `setCurrentTime()` on `SVGSVGElement` (proposal for
  step 3: they are the SMIL script API that the plan leaves out, but they
  are small: a paused flag and a set time on the timeline of the SVG, and
  `smil.json` and `smil-clock.json` have no other way to choose the time;
  `beginElement()` and the others stay out). `unpauseAnimations()` and
  `animationsPaused()` are used by one case each.
- Time origin: each outermost `<svg>` has a timeline that starts at 0 when
  the element is made (the first rendering update after it; a read before it
  gives 0) and runs in real time; a replaced SVG starts again at 0; a
  detached one stays at 0; `display: none` does not stop it. `Date` and the
  SMIL time are independent: `begin="-X s"` puts the animation X seconds
  into its cycle at time 0, so at page time T the phase is `(X + T) mod dur`
  (the clock's `update()` runs at the load, so page time T is SMIL time T within
  one frame and the 10 to 30 ms of the load). A negative `begin` that
  ends before time 0 (`begin=-6s dur=5s fill=freeze`) never shows (not frozen).
- Which value wins: an animation beats the attribute, an author rule, the
  `style` attribute and `:hover`; `!important` (author or inline) beats it;
  `animateTransform` loses to an author `transform` rule. It ends with the
  cascaded value; `fill="freeze"` keeps the last one. `getAttribute()` stays
  at the base; `getComputedStyle()` (also `transform` as `matrix(...)`, `none`
  after the end), `animVal`, `getBBox()`, `getBoundingClientRect()` and hit
  testing show the animated value.
- The clock's elements: `animate` of `stroke-dashoffset` interpolates
  linearly between the two numbers and shows `691.15px` etc. in the computed
  style; with `begin` `-X`, `dur` 60 or 3600 s and `repeatCount="indefinite"`
  it gives dash offset `C * (1 - ((X + t) mod dur) / dur)` (the cases check
  the cycle boundaries: 59.999, 60, 60.001). `animateTransform
  type="rotate"` interpolates the three numbers of `from` and `to` as
  numbers (the angle goes past 360 without a wrap; at 1 s of 86,400 s the matrix
  has `7.2438e-05` at the off-diagonal), so a rotation about a changing
  centre is not a rotation about the end points; a rotate list with two or
  four numbers is invalid (no animation at all); `type` defaults to
  `translate`; `matrix` is not accepted.
- Dash rules (`svg-dash.json`): a list with an odd count is repeated (`10`
  is `10 10`, `10 5 2` is `10 5 2 10 5 2`); a sum of 0, or a list with an
  invalid, negative or non-numeric value, `none`, and `5 0` (gap 0) is a solid line; `0 5`
  with a butt cap draws nothing, with a round or square cap it draws dots;
  commas and spaces both separate; lengths take units, `em`, `%` (of
  sqrt((w^2 + h^2) / 2) of the viewport, so 10 % of a 100 x 20 SVG is 7.2) and `calc()`; the `style` attribute and CSS beat the attribute.
  `stroke-dashoffset` is the distance into the pattern at the start: a
  positive value moves the pattern towards the start (offset 3 with `10 10`
  gives a first dash of 7), a negative one away from it (a gap of 3 first);
  values beyond the pattern length wrap. Dashes follow the user space
  (`scale(2 1)` doubles them; `vector-effect: non-scaling-stroke` keeps them
  in screen units); each subpath starts the pattern again. A `circle` and an `ellipse` start at 3 o'clock
  and go clockwise on the screen (increasing y first); a `rect` starts at its
  top left corner and goes right. The clock's form (`stroke-dasharray` =
  `stroke-dashoffset` = `C`, `rotate(-90,cx,cy)`): the ring is empty at
  offset `C`, grows clockwise from 12 o'clock, and is full at 0. Chromium's
  `getTotalLength()` of a circle is 0.1 % below `2 * pi * r` (690.461 for
  r = 110, 533.208 for r = 85): the dash `C` (from `toFixed(2)`) is longer
  than the path, so a ring at offset 0 is full and every arc ends 0.1 %
  further round (0.6 px at r = 110) than the fraction of `C` suggests.
- Text rules (`svg-text.json`): the default position is `x = 0, y = 0`
  (baseline at the top edge); `getBBox()` of a text has the font's ascent
  plus descent as its height (27 for Liberation Sans 24 px: 22 above the
  baseline, 5 below) and the advance width; `text-anchor` moves the start by
  0, half or all of the width (the advance width, also after `rotate`);
  `dominant-baseline` `auto` and `alphabetic` give the same ink; compared with
  them the text moves down by about 0.25 of the font size for `middle`, 0.375
  for `central`, 0.75 for `hanging`, 0.92 for `text-before-edge` and 0.46
  for `mathematical`, and up by 0.2 for `text-after-edge` and `ideographic`; `text-top`
  and `text-bottom` compute to `auto`; `use-script`, `no-change` and
  `reset-size` draw like `auto`. `system-ui,sans-serif` is Liberation Sans in the test
  fonts. CSS `font` and `font-size` beat the attributes; the `font`
  attribute does nothing; `xml:space="preserve"` and `white-space: pre` keep
  the spaces; text with `fill="none"` is hit only with `pointer-events: all`;
  a `<text>` in `defs` shows through `use`. The clock's label (`font-size` 13, `middle`, `middle`, `ZG`) has
  `getBBox()` 18.06 x 15 and sits in a `g` with the opposite rotation.
- Which parts of SMIL cost little: the list is in docs/testing.md. Not needed
  by the page and left out of step 3 as planned: `paced`, `spline`
  (`keySplines` can use the CSS Bézier), syncbase, `animateMotion`, `min`
  and `max`.
- Hostile cases for step 4 (not files yet):
  - Many: 10,000 `<animate>` on one attribute of one element; 10,000
    elements with one animation each; 100,000 animation elements made by
    `innerHTML`; `begin` lists of 100,000 entries; `values` (and
    `keyTimes`) of 1e6 entries; `d` animation between paths of 1e5
    commands; `points` of 1e6 numbers; 10,000 `<svg>`s with a timeline
    each; one `display:none` `<svg>` with 10,000 animations (no repaint).
  - Tiny and huge numbers: `dur="1e-9s"` with `repeatCount="indefinite"`
    (the phase must cost O(1) per frame, not a loop over the cycles);
    `dur="1e-300s"`; `repeatCount` 1e308 and 9999999999999999999999;
    `repeatDur="1e300s"`; `begin` -1e15 s and -1e308 s with
    `repeatCount="indefinite"`; `begin="1e300s"`;
    `begin="-86400000000.123s"` (float precision of the phase);
    `begin` NaN, INF and -INF; `setCurrentTime` of 1e300, -1e300 and
    1.79e308, then reads.
  - Values: `width` to 1e308 or NaN; `r` of 1e308;
    `stroke-dasharray="0.0001 0.0001"` on a long path (the dash count
    must have a limit); dashes animated to Infinity or NaN;
    `stroke-dashoffset` 1e308; `scale` to 1e154; `rotate` by 1e300
    degrees; matrices that overflow.
  - Structure: 10,000 nested `<g>` each with an `animateTransform`;
    5,000 nested `<svg>`s with animations; `animate` inside `animate`;
    `animate` with `href` to itself or to an ancestor; a circular `use`
    with an animated `href`; animations in `defs`, `symbol`,
    `clipPath`, `mask`, `pattern`, `marker` and `foreignObject` (the
    clock needs none, but they must not crash swb).
  - Mutation: a script that removes the animation element, its target,
    its `<svg>` or the whole host from a timer and from
    `requestAnimationFrame`; listeners for `endEvent` and `repeatEvent`
    (no events in M17; the listeners must do no harm); a script that
    replaces the SVG with `innerHTML` in every frame (the clock's
    `update()`) 100,000 times (the old timelines must be freed);
    `setAttribute` of `dur`, `begin` and `values` 1e5 times in a loop on
    one animation with 1e4 siblings (no quadratic recompute); the theme
    button clicked 100,000 times.
  - Geometry: a `viewBox` animated to 0 or a negative size;
    `animateTransform` on the root `<svg>` or a `<use>` target with a
    singular matrix.

### Step 2 results (2026-12-04; ADR 0050; test `crates/engine/tests/svg_text_dash.rs`)

- Text: `<text>` is a shape drawn as glyph outlines (`FontContext::glyph_outline`,
  `svg/text.rs`): `x`, `y`, `dx`, `dy` (also lists), `text-anchor`,
  `dominant-baseline` (all values that the probes cover), `<tspan>` and `<a>`
  with their own paint and position lists, white space, fonts by attribute
  and CSS, `fill`, `stroke`, `opacity`, transforms, `viewBox` scaling, the
  clip of the `<svg>`, `use` of a `text`, the box (`getBBox()`, the box dump,
  hit testing). New properties `text-anchor`, `dominant-baseline` and
  `vector-effect`; presentation attributes for the font properties,
  `letter-spacing`, `word-spacing`, `text-anchor`, `dominant-baseline`.
- Dashes: the odd-count repetition, the zero, invalid and negative lists, the
  offset (positive, negative, wrapping), the units and percentages, and the
  start point of each shape were right at the base; the step adds `pathLength`
  and `vector-effect: non-scaling-stroke` (the two cases that differed in
  more than anti-aliasing) and makes the offset curves of strokes wider than
  a pixel at the scale of the transform but at least 4 (before: the scale,
  so 1 at the usual size; no upper limit): the clock's ring of r = 85 had 3
  % less ink than Chromium's, now 0.1 % (the same holds for plain strokes of
  curves; in the snapshots of the fixtures and the layout tests only the OSM
  page changed, in 3 pixels by at most 9 of 255). The limit of 100,000 dashes per stroke (solid
  line past it) held for `0.0001 0.0001` on a line of 1e6 px, a circle of r =
  1e5 and stroked text.
- Probe results: `svg-text.json` 32 of 55 cases equal to Chromium in every
  row, the other 23 with the departures below (the `ink` of text 4 %,
  `getBBox()` 1 px); `svg-dash.json` 93 of 96 equal (the pixel rows within a
  quarter of the coverage on edges; at the probe tool's tolerance of 2 per
  channel 22 of 96 differ, from 25 at the base: the rest are the 1/4 pixel
  resolution of tiny-skia's coverage). Departures of the dashes: the ends of
  the dashes of a circle (Chromium's circle is 0.1 % to 0.16 % shorter, so
  its dashes end up to 0.2 px later; the rings of the clock at 0.25 differ
  at one pixel), `getTotalLength()` of a circle (swb 691.23, Chromium 690.46
  for r = 110) and `getPointAtLength()`.
- The clock's labels: with JavaScript on, `first-view-*` of
  `smil-clock.json` (`ink`, Chromium; swb before, after): equinox 5,376 / 5,267
  / 5,403; solstice noon 5,759 / 5,698 / 5,834; winter 00:30 7,463 / 6,878 /
  7,013; capture time 6,553 / 5,645 / 5,781; leap day noon 6,077 / 5,953 /
  6,091; DST change day 7,347 / 6,696 / 6,830; new year start 3,940 / 3,839 /
  3,973; new year +1 s 3,965 / 3,839 / 3,973; just after midnight 5,891 /
  5,653 / 5,789; last second of the day 8,372 / 5,721 / 5,857; month end 6,591
  / 3,939 / 4,077; sunrise hour 5,742 / 5,661 / 5,797. The labels add about
  135 of ink; the rest of the difference is the minute and second rings and
  the rotation (step 3). The labels sit at the unrotated places until the
  markers rotate (the `<g>` around a label has the counter-rotation, the
  rotation of the marker is SMIL).
- Departures (backlog "Backlog from M17"): `rotate`, `textLength`,
  `textPath`, text decoration, `paint-order`, `baseline-shift`,
  `alignment-baseline`, `direction: rtl`, `font-kerning`, gradients as the
  fill of text, per-element `dominant-baseline` (the first piece gives the
  baseline), a box for `<tspan>`, the text API of `SVGTextContentElement`,
  the ink overhang in the box and the scaled font metrics under a scaling
  transform. Text ink: swb's is about 2 % above Chromium's (HTML text has the
  same difference; unhinted outlines).

### Step 3a results (2026-12-04; ADR 0049; test `crates/engine/tests/smil.rs`)

- `smil-clock.json`: all 44 cases equal to Chromium (numbers within 0.01, the
  boxes of the markers and labels within 1.05 px, ink within 1.5 %, pixels
  within 64). Five pixel points depart: the edges of the glyphs of the labels
  TK and SF (unhinted outlines, ADR 0050). The clock's ink is 1.0 % to 1.3 %
  above Chromium's in every case: swb's strokes of circles have 2 % to 4 %
  more ink each (backlog). The narrow window's label boxes differ by up to 0.8
  px (Chromium measures the font at the scaled size, ADR 0050).
- `smil.json`: 236 of 311 cases equal. The 75 others are the list
  `SMIL_DEPARTURES` of the test, for step 3b: color interpolation (23 cases),
  `additive` and `accumulate` (10), value types (22: `stroke-dasharray`, `d`,
  `points` and text `x` lists, strings that switch at half the duration,
  percentages and mixed units of geometry, `cursor`, `class`, `set` without
  `to`, `viewBox`, paint servers, `switch`, `transform-origin`), timing
  (8: `paced`, `spline`, syncbase, `min`, `max`, conditional processing),
  interfaces (8: the members of `SVGAnimationElement`, `animVal`,
  `getScreenCTM`/`getCTM`, `animateMotion`), geometry as CSS properties (4:
  author rules and `!important` for `width`, `xlink:href`), and one of the
  test's method (no frame between two evaluations).
- The clock: first view, motion at 1 s to 7,200.25 s, the full minute, the
  theme button, `update()`, the narrow window and midnight as in Chromium;
  `compare --js senko-clock` not run (the JS fixture is local). In the frame
  loop (`--frame-loop-ms`, painted frames) the clock draws 60 frames per
  second, each a targeted restyle of 18 elements, a paint-only refresh and a
  damage raster of about 1.3 ms; an SVG without animations draws no frame.
- Hostile cases (`hostile_cases/smil.py`, 8): 10,000 animations on one
  attribute, 100,500 animation elements by `innerHTML` (the limit of 100,000
  acts), tiny durations and huge repeat counts, hostile begins and
  `setCurrentTime()` values, an SVG replaced 25,000 times by a script, 10,000
  `svg` elements, 2,000 nested animated groups, odd structures. The rest of the
  step 1 list (values of 1e6 entries, `d` of 1e5 commands, `begin` lists of
  100,000 entries in a page, `viewBox` animation, mutation loops) is for 3b.
  The whole set (673 cases): 638 ok, 33 skipped (media), the known failure
  `nest-div-100000`, and `color-mix-200000-distinct-colors` over its memory
  limit (1,031 of 1,024 MiB; the same at the base 2d2ace5 on the development
  machine).
- Snapshots of all fixtures and layout tests: unchanged.

### Step 3b results (2026-12-04; ADR 0049 sections 4, 8 and 9; test `crates/engine/tests/smil.rs`)

- `smil.json`: 282 of 311 cases equal (236 at 3a). `smil-clock.json`: 44 of 44
  (also with `TZ=UTC`). New probe file `tools/probes/smil-3b.json` (96 cases,
  three equal runs of Chromium): 91 of 96 equal.
- What changed: typed values (`values.rs`: `Sampled`) and the animation
  sandwich (`additive`, `accumulate`, `by` without `from`); colors (`paint.rs`:
  sRGB, not premultiplied, 8-bit alpha, `currentColor`); lists of numbers
  (`stroke-dasharray`, `points`); path data `d` (`path.rs`, also its computed
  value); keyword switches (`visibility`, `display`, `fill-rule`: at half for
  `from`-`to`, at equal parts for `values`); `set` without `to`; `cursor`;
  `systemLanguage` and `requiredExtensions`; percentages of `width` and
  `height` in `getComputedStyle()` (also of static attributes); the value
  under a `to` or `by` animation read from the `style` attribute, the
  ancestors and the initial values (`underlying_text`).
- Departures of `smil.json` (29, each with a reason in `SMIL_DEPARTURES`): not
  in M17 (`paced` and `spline`, syncbase, `min`, `max`, `animateMotion`, the
  members of `SVGAnimationElement`, `animVal`, `getScreenCTM()`, `viewBox`,
  `class`, `href`, `x` lists of text); no paint servers (`stop-color`,
  `offset`, `gradientTransform`, mask, pattern); CSS geometry properties
  (`rect { width: 50px !important }`); not SMIL (`transform-box: fill-box`, a
  hidden ancestor's box, `switch`); the serialization of a `currentColor`
  mix (`color(srgb ...)` against `rgb(...)`); the test's method (one case).
  Of `smil-3b.json` 5: a color at an exact half of an 8-bit step (Chromium's
  floats), `currentColor` serialization, `inherit` as a color, `flood-color`,
  the `to` value under an author style rule.
- Hostile cases: 11 new in `hostile_cases/smil.py` (19 in all): see
  docs/testing.md. Two findings: a script that sets an attribute of an animation
  element and reads a style at each step on a 10,000-element SVG cost 2.2 ms per
  step, from a layout of the whole SVG that the attribute change dropped
  (the attributes of animation elements are layout-free now: 0.6 ms) and from
  reading all animation elements again at each seek (now the changed one only).
  A generic cost remains (a `data-x` change and a style read cost 0.33 ms
  with 10,000 elements). The whole set (684 cases): 648 ok, 33 skipped
  (media), the known failure `nest-div-100000`, `color-mix-200000-distinct-colors`
  over its memory limit (as at the base), and `append-focus-loop-js-on`, which
  took more than 5 s while a snapshot ran beside it and passes alone (3.4 s,
  the same with the base binary).
- Snapshots of all fixtures and layout tests (390 files): unchanged.
- The clock's frame cost: `--frame-loop-ms 3000` on the clock page, before and
  after: 180 frames, 0.32 s of CPU, equal.

The owner looked at the clock in the GUI on 2026-12-07 and accepted
target 11.

Then the maintenance of M17. Done 2026-12-07: two read-only reviews (the
Rust code of M17 with ADRs 0049, 0050 and 0044 section 18; the tests,
Python tools and testing docs) listed 60 items and no bug in the code to
clean up. One implementer session applied most of them: one
`swb_dom::is_svg_animation_element` for the five lists of animation
element names; one writer and parser of the mixed length `calc(Apx + B%)`;
one 2D matrix product; `style_features` shared by SVG text and inline
text; `cull.rs` uses `swb_layout::bezier`; `Layer::new`, `top_pixmap` and
`ShapeGeometry` constructors for repeated literals;
`paint/src/raster.rs` (1,972 lines) gives its layer types to
`raster/layers.rs` and its free helpers to `raster/geometry.rs` (1,516
left); names (`AnimColor` in `smil/color.rs`, `dominant_baseline_offset`,
`Sampled::Components`, `SvgContent::with_text_shaped`); test-only items
under `#[cfg(test)]`; the tests share `ink_row` and `pixels_row`
(`common/probe_rows.rs`), one constant for the clock's time, and a stale
departure row now fails `svg_text_dash.rs` (two rows were equal and are
gone); `m16_exit.rs` requires `#[test]` as `m17_exit.rs` does; a test that
the probe's copy of the clock's script equals the fixture's; one
`RUNNING` of the hostile cases; docs (ADR 0049 "what holds now" and the
state of each number, ADR 0050, ADR 0044, `architecture.md`, `testing.md`
without the history of step 1). Kept apart (they differ): the unit tables
in f64, the inherited names of the SMIL underlying value, three
`split_numbers` of the tests, the three path data parsers and two `viewBox`
parsers (backlog). Behaviour unchanged: the snapshot of 390 files equals
8e31557's, every score with JavaScript on and off is equal, the 26
hostile SVG text and SMIL cases pass, the `--help` texts are equal, and
`just check` passes.

## M18

M18: The racing game (iso3200.net/super-on-and-off-road).

### M18 plan

What "works" means at the end of M18 (confirmed by the owner on
2026-12-07, without a frame-rate number in item 5):

1. Loading and title: the loading screen (the logo over a spinning tyre)
   and the title screen render as in Chromium: the canvas pixels at fixed
   page times (virtual time, the fixture's clock) equal Chromium's; draws
   of whole pixels exactly, anti-aliased edges and gradients within a small
   tolerance. No script error that Chromium does not have.
2. Menus: Enter and the arrow keys go through the title menu and start a
   race on Dust Bowl as in Chromium (the same screens after the same keys).
3. The race: the frames of the game's demo race at several race times
   (`?demo&t=N`) equal Chromium's: track, cars, effects, the text of the
   HUD in the pixel font.
4. Driving: the arrow keys and WASD steer, accelerate and brake; a fixed
   sequence of keys in virtual time gives the race state of Chromium (the
   positions and the times of the game).
5. In the GUI the game runs and can be played with the keyboard: the canvas
   is scaled crisp to the window as in Chromium, and swb repaints only the
   canvas (no layout in a frame). No frame-rate number (owner); slow
   frames are acceptable, and the interpreter is not tuned for the game.
   Step 6 measures the frame rate and the CPU against Chromium for the
   record.
6. The pixel font in canvas text, loaded through `document.fonts.load` as
   the game asks.
7. With JavaScript off the page renders as in Chromium (the black canvas).
8. Canvas 2D beyond the game, as far as the probe cases of step 1 cover
   it, as in Chromium.
9. Hostile canvas pages (huge canvases, millions of draws, huge
   `getImageData`, `NaN` and infinite arguments, deep `save` stacks, a
   canvas drawn into itself) do not crash or hang swb. The other targets
   keep their scores with JavaScript on and off (their scripts now find a
   2D context); no script error that Chromium does not have.

At the end the owner plays the game in the GUI.

Not in M18: sound (Web Audio: the game runs silent, as in a browser
without it), IndexedDB (the sprite cache and replays), gamepads, touch,
the wake lock, sending records and ghost laps (tests serve the fixture's
recorded answers), WebGL, `OffscreenCanvas`, `createImageBitmap`, and the
parts of Canvas 2D that the game does not use (strokes, shadows, filters,
patterns, `measureText`: M19 needs some of them), except what other
targets need (below).

Change of plan (2026-12-08, found by the full check of step 2a): Ars
Technica's AWS WAF challenge script fingerprints the browser with a 2D
context. Before step 2a `getContext('2d')` was `null` and the script took a
path without a canvas; now it calls `rect` (step 3) and throws in a promise,
a console error that Chromium does not have (works item 9). Such
fingerprints also use text and `toDataURL`, usually `isPointInPath` too.
`isPointInPath` joins step 3 and `toDataURL` (PNG) step 4, as far as the
script needs them; until then `ars_technica.rs` allows that one error
(`CANVAS_GAP_ERRORS`), and the list is empty at the end of M18.

### Step 1 results (2026-12-07; Chromium 148; method and cases in docs/testing.md, "Probe Canvas 2D and the racing game")

Fixtures: `fixtures/pages/super-on-and-off-road` (JavaScript off: all four
scores 1.0000, the black canvas; row in `fixtures/scores.json`) and
`fixtures/js/super-on-and-off-road` (JavaScript on, 22 responses, 500 KB;
committed with `ATTRIBUTION.md` and the font's `OFL.txt`, named in
`.gitignore`, entry in `THIRD_PARTY_NOTICES.md`). The capture needed step
groups (the game asks for `api/records.php` and `api/status.php` after the
9 s load) and a new tool option, `capture --no-writes`, so that no record
reaches the game's server. In the high-score table of the fixture the
players' nicknames are replaced by `PLAYER 01` to `PLAYER 19`.

Probe files (three equal Chromium runs each; answers in
`crates/engine/tests/data`): `tools/probes/canvas-2d.json` (105 cases, 133
queries) and `tools/probes/race-game.json` (49 cases, 211 queries), with
`tools/probes/race-init.js`, the same file in both browsers: frames run only
on request at exact multiples of 1/60 s, `performance.now` is virtual,
`Math.random` seeded, `fetch` rejects, no audio or IndexedDB; swb already
equals Chromium on its `init-script-contract` case. New probe case key
`query` (`?demo&t=N`). Findings that steps 2 to 7 follow (the full list per
API is in the step's notes, `out/m18-patches/notes/step1-notes.md`):

- `fillRect` is anti-aliased by coverage (`(0.5,0.5,1,1)` gives four pixels
  of alpha 64); `clearRect` is not: it rounds its edges to whole pixels (half
  up) and ignores `globalAlpha` and the composite operation. NaN and infinite
  arguments of drawing calls draw nothing and throw nothing; wrong argument
  counts throw TypeError (`drawImage` takes 3, 5, 9 and more than 9); a
  negative size of `fillRect` or `drawImage` is normalized (no mirror).
- `fillStyle` getter: `#rrggbb` when opaque, else `rgba(r, g, b, a)` with
  the alpha rounded to 8 bits and shown with 2 or 3 decimals; invalid
  strings keep the old value; `currentcolor` is the canvas element's
  `color`; `color()`, `lab()` and `oklch()` keep their CSS serialization.
  `globalAlpha` ignores values outside 0..1, NaN and infinity.
- Storage is premultiplied 8 bit: `rgba(10,20,30,0.002)` reads back as
  `00000001`; the round trip of `putImageData` and `getImageData` for every
  alpha is in `imagedata-premultiplied-roundtrip-by-alpha`.
- 26 composite operations plus `clear` (not `plus-lighter`), with an 8 x 8
  table of exact bytes per operation; `fillRect` and `drawImage` agree except
  in 7 non-separable and dodge, burn and soft-light modes. The operations
  that are not bounded by the source (`source-in`, `copy`, ...) also clear
  the destination outside the source, within the clip.
- `drawImage` with smoothing off is nearest neighbour and rounds a
  fractional destination half up; with smoothing on it is bilinear at the
  fractional offset; `imageSmoothingQuality` `low`, `medium` and `high` differ
  when scaling up. A source that is the destination is copied first.
- `getImageData`, `putImageData`, `createImageData`: the errors
  (IndexSizeError for a zero size, TypeError for NaN, RangeError for huge
  sizes without a hang), flipped negative sizes, truncated fractions;
  `putImageData` ignores alpha, operation, transform and clip.
- Paths: `clip` is anti-aliased and nests; `arc` and `ellipse` throw
  IndexSizeError for a negative radius; `fill('bogus')` throws TypeError;
  `save`/`restore` keep everything but the path; non-finite transform
  arguments are ignored; a singular matrix draws nothing. Setting `width` or
  `height`, also to the same value, clears the bitmap and resets all state.
- Gradients are dithered in Chromium (about ±2 per channel along a row): no
  exact equality (tests: about 4 per channel); interpolation is not
  premultiplied; the coordinates are in the transform at fill time.
- Text: an unloaded web font draws the fallback until `document.fonts.load`
  resolves (`check` false before, true after); Press Start 2P at 8, 16, 24
  and 32 px with `textBaseline = 'top'` gives crisp 1-bit glyphs; x is not
  rounded, y is rounded half up; `maxWidth` compresses.
- `image-rendering: pixelated; image-rendering: crisp-edges`: both parse,
  the computed value is the last, both are nearest neighbour (the sample at
  the centre of each device pixel); `auto` is bilinear. The game's `fit()`
  gives scale 2.5 at 1280 x 800 and 1280 x 900 (canvas 1200 x 750).
- The game: loading takes 2 frames of the virtual clock; the title menu
  starts on TRACK; Enter starts a race on Dust Bowl; the countdown is 180
  frames; the demo race ends at about 86 s of race time.
- Limits of the method: keys are synthetic events (one case uses swb's own
  key path); the game runs without its server answers in the probes
  (`compare --js` uses them); no fixed key sequence drives a full lap.
- Baseline (swb d50b6a1): JS off geometry 1.0000, pixels 1.0000; JS on
  (`compare --js`) geometry 0.6667, pixels 0.4589, two uncaught TypeErrors
  (`imageSmoothingEnabled` of `null`), `document.fonts` undefined; under
  `probe --with-swb` 126 of 133 Canvas 2D queries and 206 of 211 game
  queries differ (the 5 equal ones are `init-script-contract`).

### Step 7 results (2026-12-08; ADR 0051 section 16; test `crates/engine/tests/m18_exit.rs`)

- 7a (`measurer`, release build, main at ceee9a34; runs in `out/m18-s7a/`):
  with JavaScript off all 11 targets equal M17 step 4a, and the game's page
  is 1.0000 in all four scores (item 7: the black canvas). With JavaScript
  on all targets equal M17 except `js-ars-technica`, whose pixels are
  0.9990 or 0.9980 from run to run: its A/B headline test picks a variant
  with `Math.random()` (four runs of the same build alternated; known,
  not M18); the game's page: geometry 1.0000, pixels 0.5145 (the
  virtual-time problem of the backlog). The player pages with the media
  build equal M17. Hostile set (712 cases): 677 ok, the known failure
  `nest-div-100000`, 33 skipped (media), and
  `color-mix-200000-distinct-colors` over its memory limit (1,035 of
  1,024 MiB): the code of the end of M17 (d50b6a1) measures 1,033 MiB on
  this machine now (1,022 MiB in M17), so M18 did not cause it; its limit
  is 1,100 MiB now. All 29 canvas cases ok (at most 5.07 s): the 28 of
  `hostile_cases/canvas.py` and the older `canvas-huge-sizes-js-on` of
  `inline_svg.py`. The release
  test of the two slow game cases passed (24.5 s).
- 7b (`implementer`): the exit test, a module per works item with its map
  (tests, probe cases, runs, hostile cases, what no test checks) and guards:
  every named test exists (the release test as `#[ignore]`, its cases equal
  to `EXCLUDED`), each of the 54 cases of `race-game.json` has Chromium's
  answer and an item, each of the 108 cases of `canvas-2d.json` too, the
  28 cases of `hostile_cases/canvas.py` are item 9's list and each of the
  six kinds of item 9 names its cases, `CANVAS_GAP_ERRORS` is empty, the
  game's JS-off score row is 1.0. New gap test: `fixture_scores.rs`
  `the_racing_game_without_javascript_is_chromiums_screenshot` (every pixel
  of the JS-off page within 2 levels of Chromium's screenshot).
- Verdicts: items 1 to 6 and 8 met with listed departures (the edges of
  curves in the canvas; 40 against 60 frames per second and 96 % against
  30.5 % of a core in the GUI; glyph coverage one level off at fractional
  positions and the system fonts; ten sample points on source pixel edges
  at scales the game does not use; the listed Canvas 2D departures), 7
  met, 9 met with an open point: swb's console on the other targets is not
  compared with Chromium's (the tools record none for Chromium). No item
  is missed.
- Review: no must-fix; fixed: the guard of `EXCLUDED` counted only entries
  on several lines, the departures of items 5 and 6 named in full, the
  Ars Technica test's need of the local fixture stated, counts and
  wording.
- The owner played the game in the GUI and accepted target 12
  (2026-12-08; ground rules).

Then the maintenance of M18. Done 2026-12-08: two read-only reviews (the
Rust source of M18 with ADR 0051: 18 items; the tests, Python tools and
docs: 33 items) and one implementer session applied most of them; the
rest is in the backlog ("M18 maintenance, not applied"). No behaviour
change: the snapshot of all fixtures and layout tests equals 93634fd7's,
the 29 canvas hostile cases pass, the help texts of the tools are equal,
and the exact tests of the canvas and the game pass.

## M19

M19: The strategy game.

### M19 plan

What "works" means at the end of M19 (confirmed by the owner on
2026-12-08, with the rule of M18 for speed: slow frames are acceptable,
and the interpreter is not tuned for the game):

1. The interface: with JavaScript off and on, the page renders as in
   Chromium: the top bar, the console, the title card over the darkened
   map (CSS `radial-gradient()`), the help screen; the text of the `ch`
   boxes breaks at Chromium's words.
2. Boot and title: no script error that Chromium does not have; the icons
   (the canvases as data URLs in CSS), the sprites and the map preview
   behind the title card at fixed seeds render as in Chromium: the canvas
   pixels at fixed frames equal Chromium's, draws of whole pixels exactly,
   anti-aliased edges, strokes and gradients within a small tolerance.
3. Strokes: Canvas 2D `stroke`, `strokeRect`, `lineWidth`, `lineCap`,
   `lineJoin`, `miterLimit`, `setLineDash`, `getLineDash` and
   `lineDashOffset` behave as in Chromium in the probe cases (the game's
   forms: lines, rectangles, arcs, ellipses and polygons, widths 0.6 to 16,
   round caps, dashes of 3 to 5 px, under scale transforms; and their
   neighbours), within the tolerance of the M18 fills at curved edges.
4. Start and play with the mouse: "Begin expedition" starts the game;
   click, Shift+click, a box drag and a double click select; a right-click
   on the gold mine and on trees sends the workers to gather, and they
   carry gold and wood to the Town Hall; the Build menu places a Farm and a
   Barracks (placement, cancel with Escape or a right-click); the Town Hall
   trains workers and the Barracks footmen (the queue, the rally point); a
   middle-button drag scrolls. A fixed sequence of inputs in virtual time
   gives Chromium's game state (resources, units, buildings, positions, the
   selection) and the same frames.
5. The minimap and the panels: a click and a drag on the minimap move the
   view, a right-click on it orders the selected units; the selection
   panel, the command card (hotkey letters, tooltips) and the top bar
   (resources, food, surveyed share, idle workers, clock) show what
   Chromium shows after the same inputs.
6. The keyboard: the command hotkeys, the arrows, control groups (Ctrl or
   Alt + digit, digit, twice to jump), `.`, Space, P, F10 and Escape (the
   menu, cancel) behave as in Chromium.
7. In the GUI the owner can start the game, build a few buildings and
   train units with the mouse and the keyboard: the right-click over the
   map shows no swb menu, the cursor follows the game's `cursor`, the
   screen edge scrolls the view. No frame-rate number (owner): slow frames
   are acceptable, also the frames of the terrain phase; the frame rate and
   the CPU are measured against Chromium for the record.
8. Hostile pages with strokes (huge widths, long dash lists and tiny
   dashes, `NaN` and infinite arguments, huge miter limits, paths with
   millions of segments) do not crash or hang swb. The other targets keep
   their scores with JavaScript on and off; no script error that Chromium
   does not have.

At the end the owner plays the game in the GUI.

Not in M19: touch input (the long press, the drag), the end of a game
(surveying all of the map takes long; the end screen renders like the
other overlays), `strokeText` (stays a stub that draws nothing),
`isPointInStroke`, `Path2D`, `roundRect`, `measureText`, `createPattern`,
`conic-gradient()` in CSS (unless step 3 gets it at no cost), and the
Canvas 2D departures of the M18 backlog.

### Step 1 results (2026-12-08; Chromium 148; method and cases in docs/testing.md, "Probe strokes and the strategy game's interface" and "Probe the strategy game")

Fixtures: `fixtures/pages/senko-rts` (JavaScript off: 6 responses; row in
`fixtures/scores.json`) and `fixtures/js/senko-rts` (JavaScript on: 7
responses, 345 KB, named in `.gitignore`); both committed (the owner's
page; the fonts under the OFL in `THIRD_PARTY_NOTICES.md`). The capture
steps (`tools/probes/rts-capture-steps.json`) open the help screen, start
the game and load the font weights that the canvas text needs.

Probe files (three or more byte-identical Chromium runs each; answers in
`crates/engine/tests/data`):

| File | Cases | What |
|---|---|---|
| `canvas-strokes.json` | 29 (1,371 canvases; 30 cases since step 2 added `stroke-close-degenerate`) | widths, caps, joins, the miter limit, dashes, `strokeRect`, arcs, ellipses, curves, transforms, hairlines, styles, the state, clip and composite, extremes |
| `css-radial-gradient.json` | 28 (about 37,000 points) | shapes, sizes, positions, stops, hints, repeating, invalid forms, the overlay |
| `css-ch-unit.json` | 5 | `ch` and `ex` in the page's fonts |
| `rts-interface.json` | 6 | the card's shadow, blur sizes, filters, `#view::after` |
| `rts-game.json` | 35 (223 snapshots) | title, start, selection, gather, build, train, camera, keys, hover, a fast-forward pair |

`tools/probes/rts-init.js` (the same file in both browsers): frames run
only on request at exact multiples of 1/60 s; `performance.now()` is
virtual and advances 3.5 ms per call, so that the chunk loop renders one
chunk per frame; the page's timers run at virtual times; `Math.random` is
seeded; no network. `__state()` gives the game's state as compact JSON,
`__hash` and `__grid` read the canvases, `__snap` records states between
steps, and `__ff(s)` runs the game's frames without drawing (equal to
frames in state and canvas hashes: the pair `ff-frames` / `ff-fast`). The
probe tool gained `html_file` and `html_replace` (a case loads the 180 KB
page from a file) and `animation-cpu --steps` and `--chromium-arg`.

Findings that steps 2 to 6 follow (the full lists are in
`out/m19-patches/notes/step1a-notes.md` and `step1b-notes.md`):

- Strokes: a stroke whose device width is at most 1 is a hairline (an
  anti-aliased line whose alpha is the width); above 1, the anti-aliased
  outline, whose coverage just above 1 differs from the exact area; a
  stroke of width 3 or more equals the fill of its outline byte for byte.
  One `stroke()` is one fill (no double alpha at crossings). The miter
  cutoff is `1 / sin(theta / 2) <= miterLimit`. Zero-length subpaths draw
  dots with round and square caps, except closed ones. The transform at
  `stroke()` time maps the pen and the dashes; the dash pattern restarts
  per subpath; `setLineDash` ignores the whole call for a negative or
  non-finite element; odd lists repeat; dashes below about 1e-6 draw
  nothing. The line values are stored as float32. Chromium draws 1,000,000
  segments in 0.36 s.
- CSS: swb resolves `ch` and `ex` as 0.5 em for every font
  (`crates/style/src/values/length.rs`, `crates/css/src/media.rs`,
  `container.rs`); Chromium uses the advance of "0" (Alegreya Sans 400:
  0.5279 em), so the lede (`52ch`) breaks one word early. CSS gradients
  are dithered and interpolate translucent stops premultiplied. A
  `box-shadow` on a box with a translucent background loses its blur
  beyond about 10 px in swb (the title card). The other parts of the
  interface (the card, buttons, the seed field, filters, the inset shadow
  of `#view::after`, `text-wrap: balance`) equal Chromium's.
- The game: with empty stubs for the stroke calls, every state of the 32
  game cases equals Chromium's except `focus`: after "Begin expedition"
  Chromium's `document.activeElement` is `BODY`, swb keeps the hidden
  button. swb's `key` step has no F1, F10 and Pause, so `keys-menu` and
  `keys-help` stop at the first key. 1 of 110 canvas hashes is equal (no
  strokes).
- Costs in swb (release build, with the stubs): a terrain chunk 0.65 s
  (Chromium 25 ms, without JIT 330 ms); the first frame after a map change
  renders the chunks on the screen at once (1.3 s for 2, 3.8 s for 6 at
  1280 × 800); other frames 14 ms. Two limits decide the cases: the 5 s
  task limit and the 30 s budget of a document's long tasks (ADR 0028),
  which the 36 chunks of the default map almost use up. So the play cases
  use the small map at 800 × 640, and no case waits for all 36 chunks.
- Chromium, for the record (works item 7; headless, the machine not
  quiet): all 36 chunks ready in 0.54 to 0.59 s (without JIT 8.4 to 8.6 s,
  frames of 330 ms); in play 1,801 frames of 16.7 ms in 30 s; the CPU of
  one core 54 % in play (without JIT 61 %), 74 % on the title screen.

Baseline (a1eb351e): JS off, `compare senko-rts` geometry 0.9827, pixels
0.9655 (the overlays' gradient, the `ch` boxes, the card's shadow); JS
on, `compare --js` geometry 0.7067, pixels 0.8424, one console error
(`c.strokeRect is not a function`). `probe --with-swb`: `canvas-strokes`
17 of 29 cases throw; `css-radial-gradient` 34,750 of 37,010 points
differ; `css-ch-unit` 25 of 32 boxes differ; `rts-game` without the stubs
no state is equal.

Work for the next steps: step 2 the strokes; step 3 `radial-gradient()`,
`ch` and `ex` from the font, the shadow of the translucent box; step 4
the speed of the chunk loop (the cases cannot grow without it), `focus`
after a click on a button that the click hides, the F-keys in the `key`
step.

## M20

M20: The YouTube watch page without playback.

### M20 plan

What "works" means at the end of M20 (confirmed by the owner on
2026-12-10, after step 1):

1. With JavaScript on, the first view renders as in Chromium, without the
   video: the consent dialog at the load, which "Reject all" closes; then
   the masthead (logo, search box, Sign in), the title, the channel row
   with the avatar and Subscribe, the buttons with their icons, the
   description, the related list with thumbnails and durations. The
   player area shows swb's error box (playback and the poster with the
   controls are M21). No script error that Chromium does not have.
2. The script heap: the page runs without reaching the limit through the
   load, the interactions of item 4 and 10 minutes without input; swb's
   heap is measured against Chromium's (100 to 120 MB).
3. Images: the AVIF thumbnails, the WebP poster and storyboards and the
   animated WebP preview render as in Chromium.
4. The interaction, from the fixture, behaves as in Chromium: the
   description opens and closes, the comments load after a scroll, the
   "..." menu and the share dialog open, the search box shows
   suggestions, the guide menu opens, a hover on a related thumbnail
   shows its moving preview.
5. With JavaScript off, the page renders as in Chromium (pixels 0.995 at
   the start, not lower).
6. In the GUI the owner can open the live page, close the consent dialog,
   scroll, and open the description and the comments; the frame times
   are measured against Chromium's.
7. Hostile pages (AVIF files that are truncated, huge or malformed;
   scripts that fill the heap under the new limit) do not crash or hang
   swb; the other targets keep their scores with JavaScript on and off.

Not in M20: playback and the player's poster (M21); the Lottie
animations (the page uses Lottie's SVG renderer, and nothing plays for a
visitor who is not signed in; the page's only canvas calls are feature
tests, which Canvas 2D of M18 answers); the chips of the related list
(none for a visitor who is not signed in); sign-in, comment posting,
replies and the sort menu (they need the live network); the 21
interfaces that the page tests for and swb lacks (`ReadableStream`,
`CompressionStream`, `WebAssembly`, `AudioContext` and others), unless
an item above needs one.

Steps (step 1 can change the later steps):

### Step 1a results (2026-12-09; Chromium 148; method in docs/testing.md, "The YouTube watch page (M20 step 1a)")

- Fixtures: `fixtures/pages/youtube-watch` (JavaScript off; 22 entries,
  14 MB, substituted; committed) and `fixtures/js/youtube-watch`
  (JavaScript on; 273 entries, 26 MB, no video data; local). The steps
  of the capture (`tools/probes/youtube-capture-steps.json`, 10 groups:
  "Reject all", the description open and closed, a scroll to the
  comments and back, the "..." menu, the share dialog, the search
  suggestions, the guide menu, a hover on a related thumbnail) all work
  in Chromium's replay. The watch page held the machine's public IP
  address (110 times); the committed fixture has `0.0.0.0` instead.
- Tool changes: `capture --allow-write REGEX` (with `--no-writes`),
  `capture --body-ignore URLREGEX=KEY` and `request_body_ignore` in
  `fixture.json`: the page's `youtubei/v1/next` bodies are gzip JSON
  with a time stamp (`adSignalsInfo`), so a plain body hash never
  matches in replay. Fix: the recorder passes a `POST` body as bytes
  (Playwright encoded a string body again). swb's own replay still
  hashes the plain body, so with JavaScript on the 4 `next` requests
  (comments, the related list's continuation) find no entry: step 6.
- Scores at 9a99a7c6: JavaScript off geometry 1.0000, pixels 0.995;
  JavaScript on (`compare --js`) geometry 0.0000, pixels 0.323
  (Chromium's reference has the consent dialog; swb shows the skeleton).
- With the stand-in `CDATASection`: two `RangeError: Array buffer
  allocation failed` (a listener of `yt-chat-collapsed-changed`), then
  the heap limit after about 4 s. Of 153 interfaces that the page's
  scripts name, 21 are missing in swb (`AudioContext`, `ClipboardItem`,
  `CompressionStream`, `DecompressionStream`, `DOMError`,
  `GeolocationPositionError`, `IDBKeyRange`, `MediaMetadata`,
  `Notification`, `OfflineAudioContext`, `OffscreenCanvas`, `Path2D`,
  `PressureObserver`, `Profiler`, `ReadableStream`,
  `ReadableStreamBYOBReader`, `SharedWorker`, `SuppressedError`,
  `TextDecoderStream`, `WebAssembly`, `WebGL2RenderingContext`); the page
  tests for most of them with `typeof`. The differences of the first
  view (no logo, icons, avatars or thumbnails; no consent dialog) come
  from the dropped runtime; the text layout matches. Two others: the
  description's "more" overlaps its third line, and the "New" badge sits
  left of the related list.
- Chromium: the consent dialog shows at the load (EU); "Reject all" sends
  `POST upgrade_visitor_cookie` and closes it. The page has a hidden
  sign-in frame, an empty chat frame and an `about:blank` frame. Images:
  40 related thumbnails are AVIF behind `.jpg` URLs (also for swb's
  `Accept` header, checked with `curl` on two URLs), the poster and 3
  storyboards are WebP, the hover preview is an animated WebP, 34
  avatars are JPEG, 120 icons are SVG. Lottie uses its SVG renderer (two
  hosts at Subscribe) and plays nothing at the load or on a click on
  Subscribe without sign-in; no canvas element exists, and the only
  `getContext` calls are feature tests. `usedJSHeapSize` with precise
  memory info: 109 MB at 4.8 s, 119 MB at 9.3 s, 101 MB at 64 s. The
  player before playback shows the poster, the play button and the
  control bar. There are no chips in the related list.

### Step 1b results (diagnosis, 2026-12-09)

Method: a census of the script heap after each collection (temporary
instrumentation, not committed), on the survey's recording with the
stand-in `CDATASection`; Chromium through the probe tool on the live page
with precise memory info, the value after `gc()`.

- The runtime of `www.youtube.com` (the top level) reaches the limit. The
  sign-in frame has its own runtime (81 MiB live) and does not change the
  outcome. There is no loop: the app builds the page, and the live data
  levels off at about 250 MiB 7 s after the start (with the limit raised
  for the test). At 256 MiB the runtime ends at about 7 s with 238 MiB
  live (the 90 % rule of ADR 0028).
- Chromium: 92 MiB after `gc()` (100 to 120 MB without it, step 1a),
  level from 3.6 s, 8,870 elements (swb 6,080). Both browsers use the
  ShadyDOM polyfill. swb needs about 2.7 times V8's bytes for this page.
- At the termination: compiled code 73 MiB (31 %; only 10,178 of 62,370
  functions ever ran, with 17.6 MiB of code), objects 97 MiB (41 %; a
  96-byte record per object, 180,000 closures), shapes 27 MiB (15 MiB of
  them are key indexes, one per shape), free arena slots 16 MiB, strings
  12 MiB, cells 6 MiB, tables 7 MiB.
- Not charged: the source text of a script after its top-level code is
  collected (13 MiB here).
- Without the stand-in the heap peaks at 126 MiB after `kevlar_base`
  compiles and stays at 69 MiB.
- Options for step 3, with the savings on this page: lazy compilation of
  function bodies (−52 MiB; `implementer-hard`, an ADR, 2 to 3 sessions);
  one key index per key list instead of one per shape (−13 MiB;
  `implementer`, 1 session); smaller code records (−5 MiB after lazy
  compilation); smaller object records (about −20 MiB, an ADR); a larger
  limit (512 MiB per runtime and 1 GiB per page, with the hostile heap
  cases checked). The recommendation: the first two and the larger limit,
  then a new measurement (about 185 MiB after the two fixes; swb still
  builds fewer elements than Chromium).

### Step 3b results (2026-12-10; ADR 0054)

- Function bodies compile at their first call (ADR 0054; amends ADR 0026
  sections 3, 4 and 8). The compile of a script or module keeps the full
  parse and scope analysis, so all early errors stay at the compile. A
  function whose parent gets code gets a stub, unless one of eight rules
  makes it compile at once: the top level; eval code, `Function` bodies
  and event handlers; functions with or inside a direct `eval`, or
  inside `with`; class constructors and field initializers, and all
  functions in derived constructors; functions called where they are
  defined, and UMD factories; functions with a list of 16,384 elements
  or more, and the functions around them; functions of 32,768 code units
  or more. The first call parses the function's text again below a
  synthetic function that declares the stub's captures in order, in the
  parser context that the first parse recorded, and compiles it.
  `swb-js --eager` and `test262 --eager` turn the stubs off.
- The same code: on the scripts and modules of every JS fixture (211,780
  stubs, `swb-js bench-compile --check-lazy`), each compiled stub gives
  the code of the compile at once: instructions, constants, sites, line
  tables, handlers, captures, names and spans. test262: 41,842 pass, no
  group changed; its stress run on the function groups: 11,229 pass, 0
  fail. `compare --js` of the 16 JS fixtures gives the same scores with
  and without stubs. `vm_bench` does not change (geometric mean 1.003). A
  generated script whose 29,197 functions all run takes 348 ms instead of
  199 ms: each function is parsed twice (the worst case).
- The YouTube page (one binary, stubs against all at once): compiled code
  at the level 37.9 MiB against 79.5 MiB (36,494 stubs that never run
  take 15.7 MiB; 10,515 functions ran); live data without free arena
  slots 216 MiB against 263 MiB; after the compile of `kevlar_base` 84
  MiB against 137 MiB. The counted heap at the level falls less, to 316
  to 320 MiB (317 to 331 MiB): the object arena keeps about 100 MiB of
  free slots after the app's render burst (backlog). The load takes 1.35
  s instead of 1.54 s. Against Chromium's 92 MiB after `gc()` (step 1b),
  swb's 216 MiB of data are 2.3 times (2.7 times before step 3); the 90 %
  mark of the limit (460.8 MiB) leaves 140 MiB above the counted level.
- Load times of the other JS fixtures change by -26 % to +11 %: 1.FM +15
  ms (995 second parses of a React bundle's small functions), GitHub +5
  %, Ars Technica +3 %, BBC -2 %, OpenStreetMap -5 %. Rules 6 (factories)
  and 8 (large functions) remove most second parses of large functions;
  without them OpenStreetMap loaded 21 % slower.
- Deviation (ADR 0054 section 5): a first call deep in native re-entry
  can use up the recursion budget in the second parse of a function that
  nests near the limit (`RangeError` at the call; tested).

### Step 6a results (2026-12-11; tests `crates/automation/tests/youtube_watch.rs`, `crates/net/src/fixture/body_hash/tests.rs`, `tools/tests/test_body_ignore.py`)

- `ReplayFetcher` applies the `request_body_ignore` rule of
  `fixture.json` (`crates/net/src/fixture/body_hash.rs`): the rule is
  written once, in `docs/testing.md`, and implemented in Rust and in
  `tools/swbtools/manifest.py`. 37 shared vectors
  (`crates/net/testdata/body_ignore_vectors.json`) give the same hashes
  on both sides. Bounds: 16 MiB of plain or decompressed body, nesting
  512 deep; a body that does not read keeps the plain hash. The Python
  side now has the same bounds and reads UTF-8 only; the hashes of the
  existing fixtures do not change.
- The `next` requests of the page still differed from Chromium's in two
  members, which come from two interfaces that swb did not have:
  `navigator.connection` (`NetworkInformation`: `effectiveType` `4g`,
  `downlink` 10, `rtt` 0, `saveData` false) and `navigator.deviceMemory`
  (32, the value that Chromium reports on the machine that captured the
  fixture). Probe `tools/probes/web-navigator-connection.json`.
- With them the page loads the comments at the load, as Chromium does
  (20 threads; no scroll is needed). `compare --js youtube-watch`:
  geometry 0.4982 to 0.9843, pixels 0.9405 to 0.9406, missing elements
  1,577 to 7. JS off: 1.0000 / 0.9951, unchanged. The other JS fixtures
  and the snapshots of the JS-off targets: unchanged.
- Test `the_comments_load_and_match_chromium_through_the_scroll` (it
  skips without the local fixture; 26 s): through the capture steps
  (consent, description open and closed, the wheel to the comments, back
  to the top), the boxes of the comments and their first three threads
  are within 0.05 px of Chromium's, with 32 threads after the wheel. The
  data file holds only numbers.
- Heap with the comments: 390 MiB at the level, 417 MiB sampled peak
  (step 3b, without the comments: 316 to 320 MiB). The limit is 512 MiB,
  the 90 % mark 460.8 MiB; the test asserts a peak under 460 MiB. Step
  6b adds the other interactions: the free arena slots (about 100 MiB at
  the level) are the first place to look if the headroom gets small.
- What is left of the first view: the player (32 of the 53 boxes that
  differ most; M21) and the width of the title font (the `h1`, "N
  Comments", the dialog heading; backlog of step 5).
- Review: Python's `repr` rounds a float at an exact decimal tie half to
  even, swb rounded up (`849888528764458.25`); and the nearest text of
  the shortest length can read back as another number at a power of two
  (2^-24). Both fixed; 0 differences against Python in 510,000 floats.
  A plain body had no size bound (16 MiB used 586 MiB). Zero bytes after
  a gzip member are skipped, as Python does.
- The whole hostile set: 737 ok, 1 known failure (`nest-div-100000`),
  33 skipped, as after step 5. Unit tests cover the bodies that the
  page's script controls: a gzip bomb of 64 MiB, damaged gzip, nesting
  100,000 deep, bad JSON.

## M21

M21: YouTube playback, the fullscreen fix.

### M21 plan

Works list:

1. On the live page in the GUI (media build), the player's fullscreen
   button and the key `f` during playback show the video and the
   player's controls in fullscreen, as Chromium does; Esc and the
   button return to the page, which shows as before.
2. A test reproduces the cause on a page in the repository (or, if only
   the page shows it, on the local JS-on fixture) and compares the
   result with Chromium's.
3. The other targets keep their scores; the hostile set passes.
4. The owner's try in the GUI.

## M22

M22: Workers, `crypto.subtle`, streams (git.kernel.org).

### M22 plan

Works list (confirmed by the owner, 2026-12-16):

1. https://git.kernel.org/ in the GUI with JavaScript on: the challenge
   shows its progress, solves itself, and the list of repositories
   shows. A reload and a click on a repository show no new challenge
   while the cookie is valid. Step 1 measures the time; the goal is a
   mean below 30 s at difficulty 5.
2. Dedicated workers behave as in Chromium on the probe cases
   (`web-workers.json`, `workers-modules.json`, `workers-hls.json`; 36
   cases) except for listed departures: classic and module scripts; file,
   Blob and `data:` URLs; `importScripts`; messages with transfer;
   errors; `close` and `terminate`; nested workers; timers, `fetch`,
   `XMLHttpRequest` and Blob URLs in a worker.
3. Workers have their own time limits: a long task of a worker does not
   end at 5 s and does not stop the page, which stays responsive.
   `terminate()`, a navigation and the end of the page stop the thread.
   The number of workers and their memory are limited.
4. `isSecureContext` in pages and workers, and `crypto.subtle` with the
   calls that the pages in the tests use: `digest` (SHA-1, SHA-256,
   SHA-384, SHA-512); `importKey('raw')` for HMAC, AES-CTR and AES-CBC;
   HMAC `sign` and `verify`; AES-CTR and AES-CBC `encrypt` and
   `decrypt`; RSA `verify` with a public key if step 1 finds that BBC
   calls it (it does not: not in M22). Also AES-GCM (`importKey('raw')`,
   `encrypt`, `decrypt`), which Ars Technica calls (owner, 2026-12-16,
   after step 1). The published test vectors pass.
5. `ReadableStream`, `WritableStream`, `TransformStream`, `pipeTo`,
   `pipeThrough`, `tee`, async iteration, the queuing strategies,
   `TextDecoderStream` and `TextEncoderStream`; `body` of `Request` and
   `Response`, and `Blob.stream()`. The chosen subset of the web
   platform tests for streams has a score that must not drop (as
   test262).
6. `fetch()` streams: a page reads the first part of a response before
   its end; `cancel()` and an abort stop the download; a lost connection
   fails the stream; a page that reads slowly does not fill the memory.
7. The other targets keep their scores with JavaScript on and off, and
   their interaction tests pass with the new APIs present.
8. The hostile set passes, with new cases: many workers, endless worker
   loops, message floods between threads, endless streams and endless
   responses.
9. The owner's try in the GUI: git.kernel.org, and again YouTube
   playback and videojs.org on the live pages, whose scripts take new
   paths.

After M22 the owner tries pages with Cloudflare and reCAPTCHA
challenges. The result does not decide about M22; missing APIs that it
finds go to the backlog.

Not in M22: the rest of `crypto.subtle` (key generation and export, key
derivation, elliptic curves, RSA private keys), `SharedWorker`,
service workers, worklets, `SharedArrayBuffer`, `OffscreenCanvas`,
WebAssembly, Media Source Extensions in workers, streams in
`postMessage`, streams as request bodies. Also not in M22, decided by step
1: `CompressionStream` and byte streams (no page breaks without them),
RSA, `ReadableStream.from` (Chromium 148 has none).

### M22 step 1: the survey

Tools and commands: testing.md, "The APIs of M22 and the web platform
tests (M22 step 1)". Chromium is 148 (Playwright 1.60.0).

**The challenge page** (fixture `fixtures/js/git-kernel-org-challenge`,
recorded by swb with its own user agent):

- swb shows the page as Chromium does (22 of 22 boxes within 0.6 px) and
  waits at "Calculating... Speed: 0kH/s": `new Worker` gives the
  stand-in of M12. One difference: the progress bar has an `outline` and
  a `border-radius`; Chromium rounds the outline, swb does not.
- The recorded challenge has one solution below 747,136: nonce 205,090.
  With 2 workers it is found after 102,546 hashes of the first worker, so
  a test has a fixed result.
- The solution goes to `/.within.website/x/cmd/anubis/api/pass-challenge`
  with the time that the page measured, the answer is a redirect back to
  `/` with a cookie, and `/` then gives the list. A fixture holds one
  answer per URL, so the test of the whole flow needs a small server that
  checks the hash and the cookie (step 4). The answer of the live server
  is not recorded: its first cookie has `Secure`, `SameSite=None` and
  `Partitioned`.
- git.kernel.org answers headless Chromium with status 403 because of its
  user agent. Chromium therefore shows the pages only from the fixtures.
- The page waits 10 s for its main script and then loads it again (up to
  4 times), so a slow start of swb would be visible.

**The list page** (fixture `fixtures/js/git-kernel-org`; a client that does
not claim to be a browser gets it without a challenge): `compare --js`
gives geometry 0.2455, size 0.9994, relative 0.9413, pixels 0.9824. The
page looks the same. The cause of the geometry: 755 table rows are 0.01 px
higher in swb, because Chromium rounds the padding (0.1em of 13.33 px) down
to 1/64 px; after 190 rows the sum passes the tolerance of 2 px (backlog).

**The hash rate** (`swb-js` with the recorded worker script, release
build, one thread; the mean of the challenge is 1,048,576 hashes):

| Path of the worker | swb-js | node --jitless | node |
|---|---|---|---|
| SHA-256 in JavaScript (`isSecureContext` false) | 5.0 kH/s (201 µs) | 19 kH/s | 348 kH/s |
| The loop alone, `digest` and `encode` replaced by stubs | 780 kH/s (1.3 µs) | 2,350 kH/s | |

- In JavaScript the challenge would take 105 s on average with 2 workers
  (95 % end within 5 minutes). The goal of 30 s needs `digest`.
- With `digest`, the cost per hash is the loop (1.3 µs), `TextEncoder`,
  the hash of 135 bytes (below 1 µs) and the delivery of one promise. The
  goal leaves 57 µs per hash. A `digest` that resolves its promise with
  one task of the event loop is therefore fast enough if a task costs a
  few µs.

**The APIs that the targets call in Chromium** (the load and the recorded
steps of each fixture; "reads" is a feature test):

| Target | Workers | `crypto.subtle` | Streams |
|---|---|---|---|
| git.kernel.org (challenge) | classic workers from a Blob URL, `postMessage` of an object, `terminate` | `digest` (in the worker) | |
| Ars Technica | reads | `importKey('raw', 32 bytes, AES-GCM)` and `encrypt` (AWS WAF, 4 at the load, 45 with the steps) | axios: `new Request` with a stream body, `body` of a `Response`; reads of `CompressionStream` and `TextDecoderStream` (ads) |
| BBC | | | axios: the same, and `body` and `cancel()` of the request's stream |
| Craigslist | reads `Worker`, `SharedWorker` | | |
| GitHub | a module worker (`/assets-cdn/worker/...`, after a click) | | |
| OpenStreetMap | a classic worker from a Blob URL, 116 messages (MapLibre) | | |
| videojs.org | reads | reads (hls.js) | reads `CompressionStream`; the search dialog's module has a class that extends `TransformStream` |
| YouTube | reads | reads | reads `ReadableStream` (the player, the app) |
| 1.fm, Wikipedia, Hacker News, the owner's pages, the racing game | | | |

What follows for the plan:

- **AES-GCM.** The script of AWS WAF on Ars Technica has its own AES-GCM in
  JavaScript and uses `crypto.subtle` if it has the methods. Tried in
  Chromium's replay: the script gets its token with the whole
  `crypto.subtle` and without any, but not when only AES-GCM is missing
  (`importKey` rejects; there is no second try). A `crypto.subtle` with
  the other methods of works item 4 and no AES-GCM would break what works
  today. The text search for the plan did not see this call in the
  obfuscated script. The owner added AES-GCM to the list (2026-12-16).
- **RSA** is not called: BBC's `verify` is in the payment script of Piano,
  for a storage mode that the page does not use. Not in M22.
- **Byte streams** are not needed: YouTube's player asks for a `byob`
  reader inside `try` and takes the normal reader if there is none.
- **`CompressionStream`** is only tested for; the pages have another path.
- **Request bodies that are streams** stay out. `new Request` and `fetch()`
  must throw for a `ReadableStream` body: axios makes such a request
  inside `try` to test for the feature, and an accepted but unsent body
  would make it stream its uploads.
- The search dialog of videojs.org stops today at the missing
  `TransformStream`.

**The web platform tests**: `just wpt` runs 256 pages (139 files, most of them
in a page and in a worker) in 2 s. Baseline in swb (`tools/wpt/scores.json`):
437 tests pass; in Chromium 4,607. One file crashes Chromium 148
(`streams/piping/error-propagation-backward.any.js`).

## M23

M23: WebGL2 (the voxel game).

### M23 plan

Works list (confirmed by the owner, 2026-12-20):

1. The voxel page in the GUI with JavaScript on, on the NVIDIA GPU: the
   world renders as in Chromium (textured terrain, water, trees, sky with
   sun and stars, shadows, fog, day and night) under the page's HUD.
   Frames at fixed camera positions match Chromium's within a tolerance
   that step 1 sets (GPUs round differently).
2. The game plays as in Chromium: a click starts it; pointer lock
   captures and hides the mouse, mouse look has no edge, and Esc frees
   the mouse and shows the pause menu; move (W, A, S, D, Space), mine,
   place, the hotbar (wheel, digits), inventory, controls, pause; a
   reload keeps the saved world. Step 1 sets the budgets for the start
   time and the frame rate at 1280 x 720 on the NVIDIA GPU (goal: at
   least 30 frames per second after the start).
3. Without a GPU (Mesa's llvmpipe) the page renders the same world,
   slower. The automated tests run there, headless, and compare frames
   with Chromium's.
4. Every shader goes through swb's own GLSL ES 3.00 checker before the
   driver sees it. The checker accepts the page's shaders, rejects
   invalid shaders with a compile status and log as Chromium's, and has
   a score on the shader tests of the Khronos WebGL conformance suite
   (a subset that step 1 chooses; the score must not drop, as test262).
5. Robustness: hostile pages (huge buffers and textures, many contexts,
   very large draws, endless shaders) do not crash or hang swb. Memory
   and draw time have limits. A lost or hung context gives the page
   `webglcontextlost`; the browser keeps running.
6. WebGL is a Cargo feature, as `media` is. Default builds have no
   WebGL and behave as today. The owner decides at the end of M23
   whether the feature is on by default.
7. The other targets keep their scores with JavaScript on and off, in
   builds with and without WebGL. OpenStreetMap (target 8) draws its
   MapLibre thumbnails and vector maps with WebGL; they are measured,
   not required (the Transport Map shows no tiles in Chromium either).
8. The hostile set and the checks pass (`just check`, `just
   check-media`, and the checks of the WebGL build).
9. The owner's try in the GUI.

Not in M23: Web Audio (owner, 2026-12-20); WebGL 1 contexts
(`getContext('webgl')`, GLSL ES 1.00); extensions; `OffscreenCanvas` and
WebGL in workers; WebGPU and WebXR.

Steps:

1. Survey (no change to swb): Chromium's frame time and script time per
   frame, and the time of the world generation, with its JIT and without
   (`--jitless`); frames at fixed camera positions with GPU and with
   SwiftShader; the WebGL calls per frame (a counting wrapper); swb's
   script time with a stub `WebGL2RenderingContext` that does nothing;
   the Khronos conformance suite (license, GLSL ES 3.00 shader tests, the
   subset); the fixtures with JavaScript on and off (committed, as for
   targets 11 and 13: the owner agreed, 2026-12-20).
2. Experiment on a separate branch (no checker): a crate for the EGL
   and OpenGL ES calls (`unsafe`, as `media-ffi`); an off-screen context
   through the EGL device platform (no window), the same code on the
   NVIDIA GPU and on llvmpipe; the
   page's calls only; the frame read back into the canvas image. It
   measures the page's frame time and the cost of the read back, and
   what a hostile page's endless shader (a loop that never ends) does to
   the driver and to swb: on llvmpipe first, on the NVIDIA GPU only with
   the owner's agreement, because a hung GPU can freeze the desktop.
   The owner then decides on the design: the driver in a thread of the
   browser, or in a separate process that can crash alone.
3. ADRs: the WebGL architecture (process or thread, the `unsafe` crate,
   limits, context loss) and the shader checker (GLSL ES 3.00 front end,
   validation, the output to the driver).
4. The shader checker (`implementer-hard`): preprocessor, parser, types,
   the WebGL rules, the output; the conformance subset. Four parts (ADR
   0061):
   - 4a (`implementer`, tools only): `swbtools webgl-cts record`, which
     records every compile and link that Chromium makes on the 60 Khronos
     GLSL ES 3.00 pages (SwiftShader and llvmpipe), with the reflection
     of each linked program; the data file in `crates/glsl/tests/data/`.
     4a and 4b change separate parts and run in parallel; one commit.
   - 4b: the crate `swb-glsl` with the front end (characters, the
     preprocessor, tokens, the parser, the log, the limits, the hostile
     shaders); verdicts of syntax only.
   - 4c: types and the semantic rules, the built-in functions, constant
     folding, the counting, the WebGL rules; the conformance score of
     compile verdicts (status and first error line).
   - 4d: reflection, link and the emitted shaders; the score of link
     verdicts. The test that the driver compiles every emitted shader
     needs the GPU process and comes with step 5a.
5. The WebGL2 context (`implementer-hard`): the calls of the page with
   the validation of the WebGL 2 specification; the other members of
   `WebGL2RenderingContext` exist (step 1 decides which of them work and
   which report an error and log a warning); resources, limits and
   context loss. Two parts (owner, 2026-12-21): 5a, the GPU process and
   the voxel page's calls; 5b, the other calls that ADR 0060 section 10
   lists. 5b can move to the backlog after 5a. 5a has four parts, one
   after the other, each with its own commit (ADR 0060). Everything runs
   on llvmpipe; timing runs and runs on the GPU only with the owner's
   agreement (2026-12-21):
   - 5a1: the crate `swb-gl-ffi` (from the experiment, with the rules of
     ADR 0060 section 8 and the declaration test against the Khronos
     registry) and the protocol of `swb-gpu-ipc` (messages, commands,
     shared files; the codec's hostile tests). No process yet.
   - 5a2: the GPU process (`swb-gpu`, `swb --gpu-process`), `GpuHost`
     (start, handshake, deadline, kill, restart, blame), `just
     check-webgl`, the GPU process tests, and the test that llvmpipe
     compiles and links every shader that the checker emits.
   - 5a3: the IDL gating (`[SwbFeature=webgl]`), `WebGL2RenderingContext`
     in `swb-web` with the validation and shadow state for the voxel
     page's calls, the checker in `compileShader` and `linkProgram`, the
     rule for members that are not done. Two parts (2026-12-22, too large
     for one session): 5a3a, the IDL and its gating, the context object,
     ids, the shadow state, the recorder, the not-done rule, the page's
     state calls and buffers; 5a3b, shaders and programs with the checker,
     uniforms, textures, framebuffers and draws.
   - 5a4: the engine: the present into the canvas bitmap, context loss
     and its events, a `GpuHost` per page; the probe cases of
     `webgl-design.json` and the voxel page's views against Chromium on
     llvmpipe; the WebGL hostile cases.
   - 5b (owner, 2026-12-22: do it now, after a test of 5a on the NVIDIA
     GPU): the other calls of ADR 0060 section 10, in three parts, one
     after the other, each with its own commit:
     - 5b1: the state calls (clear values, masks, depth, stencil, cull,
       blend, scissor, `lineWidth`, `polygonOffset`, `sampleCoverage`,
       `hint`) with their restore at the present, `clearBuffer*`,
       `bufferSubData`, `copyBufferSubData`, `getBufferSubData`, uploads
       over 64 MiB in parts, the current vertex attribute values,
       `vertexAttribIPointer`, `vertexAttribDivisor`, the instanced and
       range draws, vertex array objects.
     - 5b2: textures: the WebGL 2 format and type table, `texImage2D/3D`,
       `texSubImage2D`, `copyTex(Sub)Image*`, the sources
       `HTMLImageElement` and WebGL canvases, the `compressedTex*` rule,
       samplers, `getShaderPrecisionFormat`, the shadow sampler check.
     - 5b3: renderbuffers (with multisample), `framebufferTextureLayer`,
       `blitFramebuffer`, `invalidate(Sub)Framebuffer`,
       `getInternalformatParameter`, queries, sync objects, the fragment
       output types against the color buffers, `getUniformIndices`,
       `getActiveUniforms`.
6. Canvas 2D speed for the page's HUD (added after step 1;
   `implementer-hard`): the hand
   that the page draws in every frame (`drawHand`: a `clearRect` of the
   whole 1280 x 720 canvas and up to 24 rotated `drawImage` calls) costs
   34 to 39 ms in swb. The goal of 30 frames per second (works item 2)
   needs at most 10 ms. Work in the Canvas 2D raster path (`swb-canvas`),
   separate from the WebGL crates.
7. Pointer lock in the GUI and in the engine; key events for a modifier
   key alone (Shift is the page's sprint key; the backlog item of M8
   feature 6d2 says that Shift, Control, Alt and Meta alone fire no key
   events). Two parts:
   - 7a: the engine, the bindings, the automation API, the Chromium
     probes and the hostile cases; the GUI's key mapping of the modifier
     keys (ADR 0062).
   - 7b: the GUI's pointer lock: the cursor grab, the hidden cursor, the
     relative motion of the window, Escape and the loss of focus.
8. The page: comparison with Chromium, budgets, GUI; the other targets.
   Two parts:
   - 8a (agents, llvmpipe only, no times): probe cases of the voxel page
     with the browsers' own pointer lock against Chromium; the voxel page
     in the GUI of a `webgl` build on a private Xvfb (`swbtools
     gui-voxel`); the other targets with JavaScript on and off in the
     default and the `webgl` build (works item 7).
   - 8b (timing runs and the NVIDIA GPU, owner's agreement of
     2026-12-23: right after the 8a commit): the budgets of works item 2
     (headless and in the GUI on a private Xvfb), the ten views on the GPU
     against Chromium `gpu-egl` (works item 1), and the open GPU costs of
     step 5 (the per-draw `glGet`, the zero fill of `texStorage*`).
   - 8c (owner, 2026-12-23, after 8b; `implementer-hard`): the GUI rasters
     the whole page in every frame of the game, about 16 ns a pixel: 14 ms
     at scale 1 (36 frames per second), 61 ms at scale 2 (11 frames per
     second). Fast raster paths for canvas images drawn without scaling
     (an opaque copy, a premultiplied blend), measured at scale 1 and 2
     before the owner's try.
9. Exit test, hostile cases, the owner's try; then the maintenance.
   - 9a (`measurer`): the other targets in the default and the `webgl`
     build of the final code, and the whole hostile set (items 7, 8).
   - 9b (`implementer`): the exit test `m23_exit.rs`.
   - 9c (owner, 2026-12-24: after 9b; `measurer`, about 30 minutes of
     CPU): is the empty OpenStreetMap map of 8a and 9a new in M23?

### M23 step 1: results (2026-12-21)

Details: `docs/testing.md`, "Probe the voxel game (M23 step 1)" and
"Renderers and times of the voxel game (M23 step 1b)"; `docs/js-survey.md`,
"sunvale".

- Fixtures: `fixtures/pages/sunvale` (JavaScript off) and
  `fixtures/js/sunvale` (JavaScript on), committed; one response of
  67 KB, no other resource.
- The probe `tools/probes/voxel-game.json` (11 cases, Chromium's answers
  in `crates/engine/tests/data/voxel-game.json`): 10 fixed views (noon,
  water, trees, far, the sun, sunset, night with stars, under water,
  shadows, a block close by), mine and place, the menus, save and load,
  the resolution drop. Three runs are byte-identical on each renderer.
- WebGL work of the page: a frame in play makes about 450 calls with 48
  indexed draws and uploads 150 to 245 KB (the moving meshes). The first
  frame builds all 49 chunks (12.1 MB of vertex data, 146 draws). Each
  edit of a block rebuilds a chunk and redraws the shadow map of all 49
  chunks (98 draws). At the load: 2 programs, 154 buffers, a texture
  array of 23 layers from 16 x 16 canvases, a 2048 x 2048 depth texture.
- The page also uses (not named in the plan): Canvas 2D `drawImage` with a canvas source and
  transforms (the hand, the item icons), `texSubImage3D` with a canvas
  source, `drawBuffers([NONE])`, depth compare with `LINEAR` filter,
  `KeyboardEvent.code`, `movementX`, `visibilitychange`, the Promise form
  of `requestPointerLock()`.
- Chromium's WebGL renderers, headless, without a window: SwiftShader
  (the default), the GPU through Vulkan, the GPU through EGL and OpenGL
  ES, llvmpipe through EGL. The tools take `--webgl NAME` (`swiftshader`,
  `gpu-vulkan`, `gpu-egl`, `llvmpipe`). The EGL renderers use the drivers
  of swb's planned path, so swb is compared with Chromium on the same
  driver.
- Tolerance for works items 1 and 3: the differences between the four
  renderers (testing.md has the numbers). Eight views: grid mean at most
  0.5, at most 1 % of the values more than 16 away. Water views (the
  sparkle's `sin` of a large argument): grid mean at most 3, at most 7 %
  more than 16 away. No view needs the exact hash. Tighten after swb's
  first runs.
- Chromium's times (1280 x 720, quiet machine, median of 3): with the JIT
  the first frame of the world ends at 0.18 s (Vulkan) to 0.38 s (EGL:
  the link status waits for the driver); without the JIT at 1.1 to 1.3 s.
  On the GPU the page runs at 60 frames per second (callback 0.3 to
  0.5 ms with the JIT, 1.3 to 2.6 ms without).
- swb with a WebGL2 stub that does nothing (release build): the start
  takes 2.45 s (script 0.72 s, world frame 1.74 s: 2.2 times Chromium
  without the JIT, as expected). In play: the page's JavaScript 3 to
  9 ms a frame, `drawHand` (Canvas 2D) 34 to 39 ms, the rest of the
  pipeline 7 ms: 19 to 22 frames per second. The game state equals
  Chromium's in all 70 compared values.
- Budgets (works item 2): the start, from the navigation to the first
  frame of the world, at most 4 s; play at 30 frames per second or more at
  1280 x 720 on the GPU. The interpreter is not the limit; Canvas 2D is
  (step 6).
- The Khronos WebGL conformance suite (commit 39443210): MIT license;
  swb may copy test shaders with the notice. `conformance2/glsl3` has 60
  pages and about 210 cases; only 56 are static compile and link cases.
  Step 4 records Chromium's verdicts instead: it runs the GLSL ES 3.00
  pages in Chromium with a wrapper of the shader calls and keeps every
  (source, compile status, log, link status) that Chromium sees, the
  generated cases included. swb's checker runs on these without a
  browser.

### M23 step 2: results (2026-12-21)

The experiment is on the branch `m23-webgl-experiment` (not merged);
its notes are `docs/m23-webgl-experiment.md` on that branch. All times are medians of 3 runs on
a quiet machine, release build, 1280 x 720.

- Binding: own declarations of 10 EGL, 2 EGL device and 82 OpenGL ES
  functions, loaded at run time with `libloading` (ISC) in a new crate
  `swb-gl-ffi`, the only `unsafe` besides `media-ffi`. The display: the
  surfaceless platform first, then the devices; the first display that
  gives an OpenGL ES 3.0 context wins. No vendor names in code. Both
  drivers give EGL 1.5, OpenGL ES 3.2 and robust buffer access.
- The voxel page runs with real WebGL (no validation, no checker yet):
  in all 10 views the WebGL canvas is bit for bit Chromium's on the same
  driver (the GPU through EGL, and llvmpipe), with the same game state
  and call counts.
- Times on the GPU: the start reaches the first world frame at 2.57 s
  (the stub: 2.45 s; the first EGL display costs 65 to 92 ms); per frame
  the GL calls take 0.15 ms, the read back 0.3 to 2 ms, the copy into the
  canvas 0.2 ms. The Canvas 2D hand still takes 35 to 43 ms (step 6).
- A driver crashed the process: Mesa's `eglInitialize` of the hardware
  device with `LIBGL_ALWAYS_SOFTWARE=1` (segfault).
- An endless shader on llvmpipe: `drawArrays` and `glFlush` return, but
  `glFinish`, `readPixels` and `eglDestroyContext` never return, and a
  second context waits behind it. Only the end of the process stops it.
  Not tested on the GPU.
- Thread or process (the extra cost per frame against a GL thread, on
  the GPU): the frame image through a pipe 0.95 ms (2.35 ms at 1920 x
  1080); through shared memory (`memfd`, `glReadPixels` straight into
  the mapping) 0.06 ms; with the commands in shared memory too 0.01 ms.
- Decision (owner, 2026-12-21; ground rules): a separate GPU process
  with shared memory, no thread version. Step 3 writes the ADRs.
